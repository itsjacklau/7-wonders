//! The arena: networks that people trained, AI agents and the built-in bots play each other, and a rating shows who
//! finishes ahead of whom.
//!
//! A network is a file of numbers, so nothing that someone uploads is ever run as a program. [`play_batch`] plays in
//! a process of its own at the lowest priority.

use crate::accounts::{column, digest, hex, is_name, random, seconds, with, Accounts, User};
use crate::error::{broken, check, refuse, Result};
use crate::expert::{sum, Champion, Network};
use crate::game::Moves;
use crate::lobby::list;
use crate::ratings::{bot_rating, champions, odds, truthy, MODULES};
use crate::rng::Rng;
use crate::table::Table;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use caseless::default_case_fold_str as fold;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rusqlite::{params, Row};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::hash_map::Entry::Vacant;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Each network plays at least this many games.
const GAMES: i64 = 400;
/// Games before the program stops, so that an update of the server never waits long.
pub const BATCH: usize = 10;
/// Networks that one person can have here at a time, and as many agents.
const EACH: usize = 3;
const SENT_A_DAY: i64 = 10;
/// An AI agent needs minutes for a game, so its rating stays less sure.
const AGENT_GAMES: i64 = 30;
/// Games before an entry gets a place, so that one lucky game does not lead the board.
const PLACED: i64 = 10;
/// The newest games that anyone can watch.
const KEPT: i64 = 300;
const MOST: usize = 200;
/// Agents in the table of who finishes ahead of whom, besides the bots.
const COMPARED: usize = 8;
/// A wider hidden layer would take too long for each move.
pub const WIDEST: usize = 512;
/// The built-in bots play along under these numbers. The Expert sits at every table, and its measured rating is the
/// anchor.
const EXPERT: i64 = -1;
const BOTS: [(i64, &str, &str); 3] = [
    (EXPERT, "Expert bot", "neural"),
    (-2, "Hard bot", "adaptive"),
    (-3, "Medium bot", "greedy"),
];
const GONE: &str = "This agent is no longer here.";
const NOT_YOURS: &str = "This agent is not yours or is no longer here.";
const FULL: &str = "The arena is full.";

/// The networks of the Expert, by kind of game.
const FILES: [Champion; 4] = [Champion::All, Champion::Base, Champion::Some, Champion::Three];

fn anchor() -> f64 {
    champions().last().expect("an Expert").rating("every")
}

fn bot(number: i64) -> Option<(&'static str, &'static str)> {
    BOTS.iter().find(|b| b.0 == number).map(|b| (b.1, b.2))
}

/// A whole number, as Python rounds it.
fn whole(value: f64) -> i64 {
    value.round_ties_even() as i64
}

// -- files

fn weights(folder: &Path, number: i64) -> PathBuf {
    folder.join("networks").join(format!("{number}.net"))
}

/// Read a network, or take one of the last few from memory. A number never gets another file.
fn load(path: &Path) -> Result<Arc<Network>> {
    static KNOWN: Mutex<Vec<(PathBuf, Arc<Network>)>> = Mutex::new(vec![]);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = known.iter().position(|k| k.0 == path) {
        let found = known.remove(at);
        known.push(found);
    } else {
        known.push((path.into(), Arc::new(Network::read(&std::fs::read(path)?)?)));
        if known.len() > 8 {
            known.remove(0);
        }
    }
    Ok(known.last().expect("just read").1.clone())
}

/// The networks of the bots at someone's table. The Expert plays for one that was withdrawn.
pub fn seated(folder: &Path, players: &[Value]) -> Result<HashMap<usize, Arc<Network>>> {
    let numbers = players
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, p["network"].as_i64()?)));
    let paths = numbers.map(|(i, number)| (i, weights(folder, number)));
    paths
        .filter(|(_, path)| path.is_file())
        .map(|(i, path)| Ok((i, load(&path)?)))
        .collect()
}

/// How a network file starts: the mark, the inputs, the width of its layers and the outputs.
fn shape(data: &[u8]) -> Option<[i32; 4]> {
    let numbers: Vec<i32> = data
        .as_chunks::<4>()
        .0
        .iter()
        .take(4)
        .map(|b| i32::from_le_bytes(*b))
        .collect();
    numbers.try_into().ok()
}

fn our_shape() -> [i32; 4] {
    shape(Champion::Some.file()).expect("a network of ours")
}

fn size(inputs: usize, hidden: usize, outputs: usize) -> usize {
    16 + 4 * (inputs * hidden + hidden * hidden + hidden * outputs + outputs + 3 * hidden + 1)
}

pub fn largest() -> usize {
    let [_, inputs, _, outputs] = our_shape();
    size(inputs as usize, WIDEST, outputs as usize)
}

fn numbers(data: &[u8]) -> impl Iterator<Item = f32> + Clone + '_ {
    data.as_chunks::<4>().0.iter().skip(4).map(|b| f32::from_le_bytes(*b))
}

/// The width of the network's layers, or why it cannot play.
pub fn inspect(data: &[u8]) -> Result<usize> {
    let [mark, inputs, _, outputs] = our_shape();
    let Some([_, its_inputs, hidden, its_outputs]) = shape(data).filter(|s| s[0] == mark) else {
        return refuse("This file is not a network. Choose the file that the training wrote, such as my.net.");
    };
    check(
        (its_inputs, its_outputs) == (inputs, outputs),
        "This network was trained for another version of the game. Get the newest training kit and train again.",
    )?;
    if !(1..=WIDEST as i32).contains(&hidden) {
        return refuse(format!(
            "Layers can be up to {WIDEST} wide here. This network has {hidden}."
        ));
    }
    let hidden = hidden as usize;
    check(
        data.len() == size(inputs as usize, hidden, outputs as usize),
        "This file is incomplete. Copy it again after the training has stopped.",
    )?;
    check(
        numbers(data).all(f32::is_finite),
        "This network contains numbers that are not finite, so it cannot play. Train it again with a lower --rate.",
    )?;
    Ok(hidden)
}

/// Whether a network is the Expert, trained further. Its numbers then still point the same way.
///
/// After a minute of more training the likeness is 0.997. Networks that learned from nothing stay below 0.7.
fn from_expert(data: &[u8]) -> bool {
    let dot = |a: &[u8], b: &[u8]| {
        numbers(a)
            .zip(numbers(b))
            .map(|(x, y)| x as f64 * y as f64)
            .sum::<f64>()
    };
    FILES.iter().map(|c| c.file()).any(|expert| {
        let size = || (dot(data, data) * dot(expert, expert)).sqrt();
        data[..16] == expert[..16] && size() > 0.0 && dot(data, expert) / size() > 0.9
    })
}

/// Changes when any of the Expert's networks does.
fn expert_digest() -> &'static str {
    static DIGEST: OnceLock<String> = OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut all = Sha256::new();
        FILES.iter().for_each(|c| all.update(c.file()));
        hex(&all.finalize())
    })
}

// -- entries

struct Entry {
    id: i64,
    uid: Option<i64>,
    name: String,
    hidden: Value,
    sent: Value,
    games: i64,
    rating: f64,
    active: bool,
    expert: bool,
    agent: bool,
    prompt: String,
}

const ENTRY: &str = "networks.id, networks.uid, networks.name, hidden, sent, games, rating, active, expert, \
                     networks.agent IS NOT NULL, prompt";

fn entry(r: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        uid: r.get(1)?,
        name: r.get(2)?,
        hidden: column(r, 3)?,
        sent: column(r, 4)?,
        games: r.get(5)?,
        rating: r.get(6)?,
        active: r.get(7)?,
        expert: r.get(8)?,
        agent: r.get(9)?,
        prompt: r.get(10)?,
    })
}

impl Entry {
    /// How many games its rating should rest on.
    fn target(&self) -> i64 {
        if self.agent {
            AGENT_GAMES
        } else {
            GAMES
        }
    }
}

/// An entry that is on the board, by the number that a page sent.
fn find(db: &Accounts, number: &Value, more: &str) -> Result<Option<Entry>> {
    let Some(number) = number.as_i64() else { return Ok(None) };
    let sql = format!("SELECT {ENTRY} FROM networks WHERE id=? AND active {more}");
    db.one(&sql, [number], entry)
}

/// Those on the board without the bots.
fn active(db: &Accounts) -> Result<Vec<Entry>> {
    db.all(
        &format!("SELECT {ENTRY} FROM networks WHERE active AND id>0"),
        [],
        entry,
    )
}

fn clean_name(name: &str, most: usize) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if !is_name(&name, most) {
        return refuse(format!(
            "Name your agent with 2–{most} letters, numbers, spaces, dots, underscores or dashes."
        ));
    }
    Ok(name)
}

fn check_free(name: &str, active: &[Entry]) -> Result<()> {
    let mut taken = active.iter().map(|n| n.name.as_str()).chain(BOTS.map(|b| b.1));
    check(!taken.any(|n| fold(n) == fold(name)), "Another agent has that name.")
}

/// The next free number. The bots have those below 0, so SQLite would start at 0 by itself.
fn next_number(db: &Accounts) -> Result<i64> {
    let last = db.one("SELECT max(id) FROM networks", [], |r| r.get::<_, i64>(0))?;
    Ok(1 + last.unwrap_or(0).max(0))
}

/// Add someone's network, or bring back one that they withdrew. Its games start soon after. Returns its number.
pub fn submit(db: &Accounts, folder: &Path, user: &User, name: &str, data: &[u8]) -> Result<i64> {
    let name = clean_name(name, 24)?;
    let hidden = inspect(data)?;
    check(
        !FILES.iter().any(|c| c.file() == data),
        "This is the Expert bot itself. Train it further, then send your own version.",
    )?;
    let mark = hex(&Sha256::digest(data));
    db.begin()?;
    let now = seconds();
    let known = db.one(&format!("SELECT {ENTRY} FROM networks WHERE digest=?"), [&mark], entry)?;
    if let Some(known) = &known {
        check(!known.active, "This network is already here.")?;
        check(known.uid == Some(user.id), "Someone else sent this network before.")?;
    }
    let here = active(db)?;
    if here.iter().filter(|n| n.uid == Some(user.id) && !n.agent).count() >= EACH {
        return refuse(format!("You have {EACH} networks here. Withdraw one first."));
    }
    check(here.len() < MOST, FULL)?;
    check_free(&name, &here)?;
    let sql = "SELECT count(*) FROM networks WHERE uid=? AND sent>? AND agent IS NULL";
    if db
        .one(sql, [user.id, now - 86400], |r| r.get::<_, i64>(0))?
        .unwrap_or(0)
        >= SENT_A_DAY
    {
        return refuse(format!("You can send {SENT_A_DAY} networks a day. Try again tomorrow."));
    }
    let number = match known {
        Some(known) => {
            let sql = "UPDATE networks SET name=?, sent=?, active=1 WHERE id=?";
            db.write(sql, params![name, now, known.id])?;
            known.id
        }
        None => {
            let number = next_number(db)?;
            let sql = "INSERT INTO networks (id,uid,name,digest,hidden,sent,expert) VALUES (?,?,?,?,?,?,?)";
            db.write(
                sql,
                params![number, user.id, name, mark, hidden as i64, now, from_expert(data)],
            )?;
            number
        }
    };
    let path = weights(folder, number);
    std::fs::create_dir_all(path.parent().expect("a folder"))?;
    std::fs::write(path, data)?;
    Ok(number)
}

/// The secret an agent plays its ranked games with. Only its digest is kept.
fn new_pass(db: &Accounts, number: i64) -> Result<String> {
    let word = URL_SAFE_NO_PAD.encode(random::<18>());
    db.write("UPDATE networks SET agent=? WHERE id=?", params![digest(&word), number])?;
    Ok(word)
}

/// Give someone's AI agent a place on the board. Returns its pass. A withdrawn one comes back with its results.
pub fn enter(db: &Accounts, user: &User, name: &str, prompt: &Value) -> Result<String> {
    let name = clean_name(name, 20)?;
    db.begin()?;
    let here = active(db)?;
    if here.iter().filter(|n| n.uid == Some(user.id) && n.agent).count() >= EACH {
        return refuse(format!("You have {EACH} agents here. Withdraw one first."));
    }
    check(here.len() < MOST, FULL)?;
    check_free(&name, &here)?;
    let prompt = db.agent_prompt(prompt)?;
    let sql = format!("SELECT {ENTRY} FROM networks WHERE uid=? AND agent IS NOT NULL");
    let known = db
        .all(&sql, [user.id], entry)?
        .into_iter()
        .find(|n| fold(&n.name) == fold(&name));
    let number = match known {
        Some(known) => {
            db.write(
                "UPDATE networks SET active=1, name=? WHERE id=?",
                params![name, known.id],
            )?;
            known.id
        }
        None => {
            let number = next_number(db)?;
            let sql = "INSERT INTO networks (id,uid,name,digest,sent) VALUES (?,?,?,?,?)";
            db.write(
                sql,
                params![number, user.id, name, format!("agent {number}"), seconds()],
            )?;
            number
        }
    };
    if !prompt.is_empty() {
        db.write("UPDATE networks SET prompt=? WHERE id=?", params![prompt, number])?;
    }
    new_pass(db, number)
}

pub fn set_prompt(db: &Accounts, user: &User, number: &Value, sent: &Value) -> Result<()> {
    let found = find(db, number, "AND agent IS NOT NULL")?;
    let Some(found) = found.filter(|n| n.uid == Some(user.id) || user.admin) else {
        return refuse(NOT_YOURS);
    };
    db.write(
        "UPDATE networks SET prompt=? WHERE id=?",
        params![db.agent_prompt(sent)?, found.id],
    )?;
    Ok(())
}

/// A new pass for someone's own agent. The old one stops working.
pub fn renew(db: &Accounts, user: &User, number: &Value) -> Result<String> {
    match find(db, number, "AND agent IS NOT NULL")?.filter(|n| n.uid == Some(user.id)) {
        Some(found) => new_pass(db, found.id),
        None => refuse(NOT_YOURS),
    }
}

/// The number and the name of the agent that a pass belongs to.
pub fn holder(db: &Accounts, word: &str) -> Result<(i64, String)> {
    let sql = "SELECT id, name FROM networks WHERE active AND agent=?";
    match db.one(sql, [digest(word)], |r| Ok((r.get(0)?, r.get(1)?)))? {
        Some(found) => Ok(found),
        None => refuse("This pass does not work. Ask your owner for a new one from Leaderboard → Agents."),
    }
}

/// Take a network off the board and delete its file. Its results stay, because they also rate the others.
pub fn withdraw(db: &Accounts, folder: &Path, user: &User, number: &Value) -> Result<()> {
    let found = find(db, number, "AND id>0")?;
    let Some(found) = found.filter(|n| n.uid == Some(user.id) || user.admin) else {
        return refuse(NOT_YOURS);
    };
    db.write("UPDATE networks SET active=0 WHERE id=?", [found.id])?;
    match std::fs::remove_file(weights(folder, found.id)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// The name of a network that someone wants to practice against.
pub fn name_of(db: &Accounts, number: &Value) -> Result<String> {
    match find(db, number, "AND id>0 AND agent IS NULL")? {
        Some(found) => Ok(found.name),
        None => refuse(GONE),
    }
}

// -- ratings

/// `(a, b, their games, how often a finished ahead of b)`. A tie counts half.
type Pair = (i64, i64, i64, f64);

fn pairs(db: &Accounts) -> Result<Vec<Pair>> {
    let read = |r: &Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
    db.all("SELECT a,b,games,ahead FROM network_pairs", [], read)
}

fn ratings(db: &Accounts) -> Result<HashMap<i64, f64>> {
    let all = db.all("SELECT id,rating FROM networks", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(all.into_iter().collect())
}

/// New ratings from every pair, starting from the old ones.
///
/// This is the Bradley-Terry model, which Elo follows game by game. Networks do not change, so all of their games
/// count the same and their order does not matter. One imagined draw against the Expert keeps the rating of a network
/// that lost every game finite.
pub fn rate(pairs: &[Pair], ratings: &HashMap<i64, f64>) -> Vec<(i64, f64)> {
    struct Met {
        id: i64,
        won: f64,
        games: Vec<(usize, f64)>,
    }
    let mut met: Vec<Met> = vec![];
    for &(a, b, games, ahead) in pairs {
        let games = games as f64;
        let [i, j] = [a, b].map(|id| {
            met.iter().position(|m| m.id == id).unwrap_or_else(|| {
                met.push(Met {
                    id,
                    won: 0.0,
                    games: vec![],
                });
                met.len() - 1
            })
        });
        met[i].games.push((j, games));
        met[j].games.push((i, games));
        met[i].won += ahead;
        met[j].won += games - ahead;
    }
    let old = |m: &Met| ratings.get(&m.id).unwrap_or(&anchor()) - anchor();
    let mut strength: Vec<f64> = met
        .iter()
        .map(|m| if m.id == EXPERT { 1.0 } else { odds(old(m)) })
        .collect();
    for _ in 0..500 {
        let mut most: f64 = 0.0;
        for (n, m) in met.iter().enumerate().filter(|(_, m)| m.id != EXPERT) {
            let mine = strength[n];
            let share = sum(m.games.iter().map(|&(other, games)| games / (mine + strength[other])));
            strength[n] = (m.won + 0.5) / (1.0 / (mine + 1.0) + share);
            most = most.max((strength[n] / mine - 1.0).abs());
        }
        if most < 1e-5 {
            break;
        }
    }
    let rating = |(m, s): (&Met, f64)| (m.id, anchor() + 400.0 * s.log10());
    met.iter().zip(strength).map(rating).collect()
}

/// How far each rating can be from the true strength: at least 19 times out of 20 it is closer than this.
///
/// A game between equals says the most, a sure win almost nothing. The factor 1.6 is for what the players of one table
/// have in common, and for the ratings of the others, which are not exact either.
pub fn margins(pairs: &[Pair], ratings: &HashMap<i64, f64>) -> HashMap<i64, f64> {
    let mut known: HashMap<i64, f64> = HashMap::new();
    for &(a, b, games, _) in pairs {
        let chance = 1.0 / (1.0 + odds(ratings[&b] - ratings[&a]));
        for n in [a, b] {
            *known.entry(n).or_insert(0.0) += games as f64 * chance * (1.0 - chance);
        }
    }
    let margin = |k: f64| 1.96 * 1.6 * 400.0 / std::f64::consts::LN_10 / (k + 0.25).sqrt();
    known.into_iter().map(|(n, k)| (n, margin(k))).collect()
}

/// The two kinds that a game counts for: its mix of expansions and the size of its table.
fn kinds(expansions: usize, players: usize) -> [&'static str; 2] {
    let mix = match expansions {
        0 => "base",
        n if n == MODULES.len() => "all",
        _ => "some",
    };
    [mix, if players < 5 { "few" } else { "many" }]
}

/// The strongest built-in bot that an entry is surely stronger than, once it has played its games.
fn passed(row: &Entry, margin: f64, bots: &[(&'static str, f64)]) -> Option<&'static str> {
    if row.id < 0 || row.games < row.target() {
        return None;
    }
    let below = bots.iter().filter(|b| row.rating - margin > b.1);
    below.max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0))).map(|b| b.0)
}

fn percent(ahead: f64, games: i64) -> i64 {
    whole(100.0 * ahead / games as f64)
}

/// Everything the page shows, the highest rating first. New entries stand below until they have played enough.
///
/// `met` is only about the bots, the best few, this person's own and those in `compare`, because pairs grow with the
/// square of the agents.
pub fn standings(db: &Accounts, user: &User, compare: &[Value]) -> Result<Value> {
    let pairs = pairs(db)?;
    let mut against: HashMap<i64, i64> = HashMap::new();
    for &(a, b, games, ahead) in &pairs {
        if a == EXPERT {
            against.insert(b, percent(games as f64 - ahead, games));
        } else if b == EXPERT {
            against.insert(a, percent(ahead, games));
        }
    }
    let margin = margins(&pairs, &ratings(db)?);
    let sql = format!(
        "SELECT {ENTRY}, users.name, COALESCE(portraits.avatar, users.id % 55) FROM networks
        LEFT JOIN users ON users.id=networks.uid LEFT JOIN portraits ON portraits.uid=networks.uid
        WHERE active AND (networks.id<0 OR users.id IS NOT NULL) ORDER BY rating DESC, sent"
    );
    let mut rows = db.all(&sql, [], |r| Ok((entry(r)?, column(r, 11)?, column(r, 12)?)))?;
    let shown = |n: &Entry| match bot(n.id) {
        _ if n.games > 0 => Some(n.rating),
        Some(_) if n.id == EXPERT => Some(anchor()),
        Some((_, level)) => bot_rating(level, 0, None),
        None => None,
    };
    let named = |(n, ..): &(Entry, Value, Value)| Some((bot(n.id)?.0, shown(n)?));
    let bots: Vec<(&str, f64)> = rows.iter().filter_map(named).collect();
    let modes = mode_ratings(db)?;
    // The best one, if it is above the Expert.
    let best = |n: &&Entry| n.id > 0 && n.games >= n.target() && n.rating > anchor();
    let champion = rows.iter().map(|r| &r.0).find(best).map(|n| n.id);
    let waits = |n: &Entry| n.id > 0 && n.games < PLACED;
    rows.sort_by(|(a, ..), (b, ..)| {
        let rating = |n: &Entry| shown(n).unwrap_or(0.0);
        waits(a).cmp(&waits(b)).then(rating(b).total_cmp(&rating(a)))
    });
    let entries = || rows.iter().map(|r| &r.0);
    let mut near: BTreeSet<i64> = entries()
        .filter(|n| n.id < 0 || n.uid == Some(user.id))
        .map(|n| n.id)
        .collect();
    near.extend(
        entries()
            .filter(|n| n.id > 0 && n.games > 0)
            .take(COMPARED)
            .map(|n| n.id),
    );
    near.extend(compare.iter().take(COMPARED).filter_map(Value::as_i64));
    let close = |p: &&Pair| p.2 > 0 && near.contains(&p.0) && near.contains(&p.1);
    let met: Vec<Value> = pairs
        .iter()
        .filter(close)
        .map(|&(a, b, games, ahead)| json!([a, b, games, percent(ahead, games)]))
        .collect();
    let show = |(n, owner, avatar): &(Entry, Value, Value)| {
        let known = margin.get(&n.id).filter(|_| n.games > 0 && n.id != EXPERT);
        json!({
            "id": n.id, "name": n.name, "owner": owner, "avatar": avatar, "bot": n.id < 0,
            "mine": n.uid == Some(user.id), "expert": n.expert, "hidden": n.hidden, "games": n.games,
            "rating": shown(n).map(whole), "margin": known.map(|m| whole(*m)), "ahead": against.get(&n.id),
            "modes": modes.get(&n.id).unwrap_or(&json!({})), "agent": n.agent, "prompt": !n.prompt.is_empty(),
            "target": n.target(), "placed": !waits(n), "champion": Some(n.id) == champion,
            "passed": passed(n, *margin.get(&n.id).unwrap_or(&0.0), &bots),
        })
    };
    Ok(json!({
        "networks": rows.iter().map(show).collect::<Vec<_>>(), "met": met, "matches": matches(db, 8, None)?,
        "target": GAMES, "agent_games": AGENT_GAMES, "until_placed": PLACED, "each": EACH, "widest": WIDEST,
        "largest": largest(),
    }))
}

/// By number: the rating, its margin and the games in base games and in those with every expansion, from the games
/// against the Expert, who sits at every table.
///
/// One imagined draw keeps the rating of an entry that lost every game finite, as in [`rate`].
fn mode_ratings(db: &Accounts) -> Result<BTreeMap<i64, Value>> {
    let sql = "SELECT id,kind,games,ahead FROM network_kinds WHERE kind IN ('base','all')";
    let read = |r: &Row| {
        Ok((
            r.get(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    };
    let expert = champions().last().expect("an Expert");
    let mut found = BTreeMap::new();
    for (id, kind, games, ahead) in db.all(sql, [], read)? {
        let share = (ahead + 0.5) / (games as f64 + 1.0);
        let known = games as f64 * share * (1.0 - share) + 0.25;
        found.entry(id).or_insert_with(|| json!({}))[&kind] = json!({
            "rating": whole(expert.rating(&kind) + 400.0 * (share / (1.0 - share)).log10()),
            "games": games,
            "margin": whole(1.96 * 400.0 / std::f64::consts::LN_10 / known.sqrt()),
        });
    }
    Ok(found)
}

/// The newest games, or those of one network, with every seat from first to last.
pub fn matches(db: &Accounts, most: usize, number: Option<i64>) -> Result<Vec<Value>> {
    let mut asked = db
        .db
        .prepare("SELECT id,played,expansions,seats FROM network_games ORDER BY id DESC")?;
    let mut rows = asked.query([])?;
    let mut found = vec![];
    while let Some(r) = rows.next()? {
        let mut seats: Vec<Value> = serde_json::from_str(&r.get::<_, String>(3)?)?;
        if number.is_none_or(|n| seats.iter().any(|s| s["id"] == n)) {
            seats.sort_by_key(|s| s["place"].as_i64());
            let expansions: Value = serde_json::from_str(&r.get::<_, String>(2)?)?;
            let (id, played) = (column(r, 0)?, column(r, 1)?);
            found.push(json!({ "id": id, "played": played, "expansions": expansions, "seats": seats }));
        }
        if found.len() == most {
            break;
        }
    }
    Ok(found)
}

/// Everything one person sent, the oldest first. Only they see what they withdrew.
fn versions(db: &Accounts, user: &User, uid: i64) -> Result<Vec<Value>> {
    let margin = margins(&pairs(db)?, &ratings(db)?);
    let sql = format!("SELECT {ENTRY} FROM networks WHERE uid=? AND (active OR uid=?) ORDER BY id");
    let show = |n: Entry| {
        json!({
            "name": n.name, "rating": (n.games > 0).then(|| whole(n.rating)),
            "margin": whole(*margin.get(&n.id).unwrap_or(&0.0)), "games": n.games, "sent": n.sent, "active": n.active,
        })
    };
    Ok(db.all(&sql, [uid, user.id], entry)?.into_iter().map(show).collect())
}

/// How one network, or a built-in bot, does against each of the others and in each kind of game.
pub fn profile(db: &Accounts, user: &User, number: &Value) -> Result<Value> {
    let Some(row) = find(db, number, "")? else {
        return refuse(GONE);
    };
    let mut against = vec![];
    for (a, b, games, ahead) in pairs(db)?.into_iter().filter(|p| p.0 == row.id || p.1 == row.id) {
        let (other, ahead) = if a == row.id {
            (b, ahead)
        } else {
            (a, games as f64 - ahead)
        };
        if let Some(other) = find(db, &json!(other), "")? {
            let told = json!({ "name": other.name, "games": games, "ahead": percent(ahead, games) });
            against.push((other.rating, told));
        }
    }
    against.sort_by(|a, b| b.0.total_cmp(&a.0));
    let sql = "SELECT kind, games, ahead FROM network_kinds WHERE id=?";
    let read = |r: &Row| {
        let games = r.get(1)?;
        Ok((r.get(0)?, json!({ "games": games, "ahead": percent(r.get(2)?, games) })))
    };
    let kinds: Map<String, Value> = db.all(sql, [row.id], read)?.into_iter().collect();
    let versions = row.uid.map_or(Ok(vec![]), |uid| versions(db, user, uid))?;
    Ok(json!({
        "id": row.id, "name": row.name, "prompt": row.prompt,
        "against": against.into_iter().map(|a| a.1).collect::<Vec<_>>(), "matches": matches(db, 10, Some(row.id))?,
        "kinds": kinds, "versions": versions,
    }))
}

/// The public log of a game that is still kept.
pub fn replay(db: &Accounts, number: &Value) -> Result<Value> {
    let sql = "SELECT review FROM network_games WHERE id=?";
    let packed = number
        .as_i64()
        .map(|n| db.one(sql, [n], |r| r.get::<_, Vec<u8>>(0)))
        .transpose()?
        .flatten();
    let Some(packed) = packed else {
        return refuse(format!("This game is no longer here. The site keeps the last {KEPT}."));
    };
    let mut review = String::new();
    ZlibDecoder::new(&packed[..]).read_to_string(&mut review)?;
    Ok(serde_json::from_str(&review)?)
}

// -- games

/// Whether a network still has games to play, or a new Expert to meet.
pub fn waiting(folder: &Path) -> Result<bool> {
    with(folder, |db| {
        let sql = "SELECT min(games) FROM networks WHERE active AND id>0 AND agent IS NULL";
        let fewest = db.one(sql, [], |r| r.get::<_, Option<i64>>(0))?.flatten();
        Ok(fewest.is_some_and(|n| n < GAMES) || fewest.is_some() && !met_expert(db)?)
    })
}

fn met_expert(db: &Accounts) -> Result<bool> {
    Ok(db.get("expert")?.is_some_and(|v| v == expert_digest()))
}

/// The next table: `first` or the network with the fewest games, the Expert, and others by chance. `counts` has the
/// games of each number.
fn draw_table(counts: &[(i64, i64)], rng: &mut Rng, first: Option<i64>) -> Option<Vec<i64>> {
    let fewest = || {
        counts
            .iter()
            .filter(|c| c.0 > 0)
            .min_by_key(|c| (c.1, c.0))
            .map(|c| c.0)
    };
    let first = first.or_else(fewest)?;
    let others: Vec<i64> = counts
        .iter()
        .map(|c| c.0)
        .filter(|n| ![first, EXPERT].contains(n))
        .collect();
    let count = 1 + rng.below(others.len().min(5));
    let mut seats = vec![first, EXPERT];
    seats.extend(rng.sample(&others, count));
    rng.shuffle(&mut seats);
    Some(seats)
}

/// The mix that networks train on: a fifth base games, a third with every expansion, and the rest by chance.
fn draw_expansions(rng: &mut Rng) -> Vec<&'static str> {
    match rng.below(15) {
        0..3 => vec![],
        3..8 => MODULES.to_vec(),
        _ => MODULES.into_iter().filter(|_| rng.fraction() < 0.5).collect(),
    }
}

/// Play one whole game and return its finished table. Each player is a level and perhaps a network.
fn play(players: &[(&str, Option<Arc<Network>>)], expansions: &[&str], seed: u32) -> Result<Table> {
    let mut rng = Rng::new(seed);
    let seat = |(i, (level, _)): (usize, &(&str, Option<Arc<Network>>))| json!({ "name": format!("P{i}"), "wonder": "", "side": rng.choice(&["A", "B"]), "bot": true, "strategy": level });
    let seats: Vec<Value> = players.iter().enumerate().map(seat).collect();
    let expansions = [&["base"], expansions].concat();
    let room = json!({ "seed": seed, "expansions": expansions, "players": seats });
    let mut table = Table::open(&serde_json::from_value(room)?)?;
    table.networks = players
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, p.1.clone()?)))
        .collect();
    while !table.game.done() {
        let moves: Moves = table
            .game
            .acting()
            .into_iter()
            .map(|i| (i, table.choose(i, false)))
            .collect();
        table.step(moves)?;
    }
    Ok(table)
}

/// What each seat reached, to compare: points, then coins.
fn reached(table: &Table) -> Vec<(i32, i32)> {
    let players = table.game.players.iter().enumerate();
    players.map(|(i, p)| (table.game.score(i).total(), p.coins)).collect()
}

/// 1 when `x` is more, 0 when it is less and a half when they are equal.
fn ahead_of(x: (i32, i32), y: (i32, i32)) -> f64 {
    match x.cmp(&y) {
        std::cmp::Ordering::Greater => 1.0,
        std::cmp::Ordering::Equal => 0.5,
        std::cmp::Ordering::Less => 0.0,
    }
}

/// One more game of these two. `ahead` is how often a finished ahead of b.
fn count_pair(db: &Accounts, a: i64, b: i64, ahead: f64) -> Result<()> {
    let (a, b, ahead) = if a > b { (b, a, 1.0 - ahead) } else { (a, b, ahead) };
    db.write("INSERT OR IGNORE INTO network_pairs VALUES (?,?,0,0)", [a, b])?;
    let sql = "UPDATE network_pairs SET games=games+1, ahead=ahead+? WHERE a=? AND b=?";
    db.write(sql, params![ahead, a, b])?;
    Ok(())
}

fn count_kinds(db: &Accounts, number: i64, names: [&str; 2], ahead: f64) -> Result<()> {
    for kind in names {
        let sql = "INSERT INTO network_kinds VALUES (?,?,1,?)
            ON CONFLICT (id,kind) DO UPDATE SET games=games+1, ahead=ahead+excluded.ahead";
        db.write(sql, params![number, kind, ahead])?;
    }
    Ok(())
}

fn count_game(db: &Accounts, number: i64) -> Result<()> {
    db.write("UPDATE networks SET games=games+1 WHERE id=?", [number])?;
    Ok(())
}

fn record(db: &Accounts, seats: &[i64], results: &[(i32, i32)], expansions: usize) -> Result<()> {
    for i in 0..seats.len() {
        for j in i + 1..seats.len() {
            count_pair(db, seats[i], seats[j], ahead_of(results[i], results[j]))?;
        }
    }
    let expert = results[seats
        .iter()
        .position(|&n| n == EXPERT)
        .expect("the Expert sits at every table")];
    for (&n, &mine) in seats.iter().zip(results).filter(|(n, _)| **n != EXPERT) {
        count_kinds(db, n, kinds(expansions, seats.len()), ahead_of(mine, expert))?;
    }
    seats.iter().try_for_each(|&n| count_game(db, n))?;
    update_ratings(db)
}

fn update_ratings(db: &Accounts) -> Result<()> {
    for (n, rating) in rate(&pairs(db)?, &ratings(db)?) {
        db.write("UPDATE networks SET rating=? WHERE id=?", params![rating, n])?;
    }
    Ok(())
}

/// Save the game for people to watch, and let go of the oldest.
fn keep(db: &Accounts, seats: &[i64], results: &[(i32, i32)], table: &Table, expansions: &Value) -> Result<()> {
    let sql = "SELECT networks.id, networks.name, COALESCE(portraits.avatar, networks.uid % 55) FROM networks
        LEFT JOIN portraits USING (uid)";
    let known: HashMap<i64, (String, Value)> = db
        .all(sql, [], |r| Ok((r.get(0)?, (r.get(1)?, column(r, 2)?))))?
        .into_iter()
        .collect();
    let row = |(n, mine): (&i64, &(i32, i32))| {
        let place = 1 + results.iter().filter(|other| *other > mine).count();
        json!({ "id": n, "name": known[n].0, "points": mine.0, "place": place })
    };
    let rows: Vec<Value> = seats.iter().zip(results).map(row).collect();
    let player = |n: &i64| {
        let avatar = if *n > 0 { known[n].1.clone() } else { json!(-n) };
        json!({ "name": known[n].0, "avatar": avatar })
    };
    let mut review = table.review(seats.iter().map(player).collect());
    review["me"] = json!(-1); // nobody who watches sits at this table, whatever a network is called
    for (k, n) in seats.iter().enumerate() {
        review["cities"][k]["name"] = json!(known[n].0);
    }
    let mut packed = ZlibEncoder::new(vec![], flate2::Compression::default());
    packed.write_all(review.to_string().as_bytes())?;
    let sql = "INSERT INTO network_games (played,expansions,seats,review) VALUES (?,?,?,?)";
    let (expansions, rows) = (expansions.to_string(), json!(rows).to_string());
    db.write(sql, params![seconds(), expansions, rows, packed.finish()?])?;
    db.write(
        "DELETE FROM network_games WHERE id<=?",
        [db.db.last_insert_rowid() - KEPT],
    )?;
    Ok(())
}

/// The rivals and the expansions of an agent's next ranked game, drawn like those of a network.
pub fn ranked_table(db: &Accounts, number: i64, rng: &mut Rng) -> Result<(Vec<Value>, Vec<&'static str>)> {
    let sql = "SELECT id,games FROM networks WHERE active AND (agent IS NULL OR id=?)";
    let counts = db.all(sql, [number], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let seats = draw_table(&counts, rng, Some(number)).expect("a first seat");
    let rival = |n: &i64| match bot(*n) {
        Some((_, level)) => json!({ "strategy": level }),
        None => json!({ "strategy": "neural", "network": n }),
    };
    let rivals = seats.iter().filter(|n| **n != number).map(rival).collect();
    Ok((rivals, draw_expansions(rng)))
}

/// Who sits at an agent's ranked table, in seat order.
fn numbers_at(room: &Value) -> Result<Vec<i64>> {
    let number = |p: &Value| match p["network"].as_i64() {
        _ if !truthy(&p["bot"]) => room["entry"].as_i64(),
        Some(network) => Some(network),
        None => BOTS.iter().find(|b| p["strategy"] == b.2).map(|b| b.0),
    };
    let all: Option<Vec<i64>> = list(&room["players"]).iter().map(number).collect();
    all.map_or_else(|| broken("a ranked table with someone unknown"), Ok)
}

fn mix(room: &Value) -> Value {
    json!(list(&room["expansions"])[1..])
}

/// An agent finished a ranked game.
pub fn count_ranked(folder: &Path, room: &Value, table: &Table) -> Result<()> {
    let (seats, results, expansions) = (numbers_at(room)?, reached(table), mix(room));
    with(folder, |db| {
        db.begin()?;
        record(db, &seats, &results, list(&expansions).len())?;
        keep(db, &seats, &results, table, &expansions)
    })
}

/// An agent never finished a ranked game, so it finished behind everyone. Its rivals learn nothing about each other.
pub fn count_abandoned(db: &Accounts, room: &Value) -> Result<()> {
    let seats = numbers_at(room)?;
    let Some(me) = room["entry"].as_i64() else {
        return broken("not a ranked table");
    };
    for n in seats.iter().filter(|n| **n != me) {
        count_pair(db, me, *n, 0.0)?;
    }
    count_kinds(db, me, kinds(list(&mix(room)).len(), seats.len()), 0.0)?;
    count_game(db, me)?;
    update_ratings(db)
}

/// After a new Expert the networks play all their games again. An agent needs minutes for a game, so it keeps its own.
fn meet_new_expert(db: &Accounts) -> Result<()> {
    if met_expert(db)? {
        return Ok(());
    }
    db.put("expert", expert_digest())?;
    const OLD: &str = "SELECT id FROM networks WHERE id>0 AND agent IS NULL";
    if db.any(&format!("{OLD} AND games>0"), [])? {
        db.write(
            &format!("DELETE FROM network_pairs WHERE a IN ({OLD}) OR b IN ({OLD})"),
            [],
        )?;
        db.write(&format!("DELETE FROM network_kinds WHERE id IN ({OLD})"), [])?;
        let sql = "UPDATE networks SET games=0, rating=? WHERE id>0 AND agent IS NULL";
        db.write(sql, [anchor()])?;
        update_ratings(db)?;
    }
    Ok(())
}

/// Play the next games and save each one. Returns how many were played.
pub fn play_batch(folder: &Path, games: usize, mut rng: Rng) -> Result<usize> {
    with(folder, meet_new_expert)?;
    let mut networks: HashMap<i64, Arc<Network>> = HashMap::new();
    let mut played = 0;
    'games: while played < games {
        let sql = "SELECT id,games FROM networks WHERE active AND agent IS NULL"; // agents play on their own
        let counts: Vec<(i64, i64)> = with(folder, |db| db.all(sql, [], |r| Ok((r.get(0)?, r.get(1)?))))?;
        if counts.iter().all(|c| c.0 < 0 || c.1 >= GAMES) {
            break;
        }
        let seats = draw_table(&counts, &mut rng, None).expect("a network");
        for &n in seats.iter().filter(|n| **n > 0) {
            let Vacant(free) = networks.entry(n) else { continue };
            match std::fs::read(weights(folder, n)) {
                Ok(data) => free.insert(Arc::new(Network::read(&data)?)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue 'games, // withdrawn a moment ago
                Err(e) => return Err(e.into()),
            };
        }
        let expansions = draw_expansions(&mut rng);
        let player = |n: &i64| (bot(*n).map_or("neural", |b| b.1), networks.get(n).cloned());
        let players: Vec<_> = seats.iter().map(player).collect();
        let table = play(&players, &expansions, rng.bits(31) as u32)?;
        let results = reached(&table);
        with(folder, |db| {
            db.begin()?;
            record(db, &seats, &results, expansions.len())?;
            keep(db, &seats, &results, &table, &json!(expansions))
        })?;
        played += 1;
    }
    Ok(played)
}
