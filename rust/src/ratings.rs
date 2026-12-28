//! Who won, which games are ranked and how every game moves the Elo ratings. It only reads finished results.

use crate::directory::number;
use crate::expert::{sum, MODULES};
use crate::lobby::list;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::OnceLock;

pub const BOT_NAMES: [&str; 7] = ["Athena", "Atlas", "Helios", "Iris", "Hermes", "Gaia", "Apollo"];
/// In the order of the rooms and of the leaderboard.
pub const EXPANSIONS: [&str; 7] = [
    "cities",
    "leaders",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];
/// Bots do not learn, so these stay. The Expert has its own in `champions.json`.
const BOTS: [(&str, f64); 6] = [
    ("adaptive", 1640.0),
    ("merchant", 1650.0),
    ("scholar", 1620.0),
    ("warlord", 1640.0),
    ("greedy", 1450.0),
    ("random", 980.0),
];
/// How much stronger the Expert is when it looks ahead, in the base game, with some and with all expansions.
const AHEAD: [(&str, f64); 3] = [("base", 33.0), ("some", 31.0), ("all", 43.0)];
const NEW: f64 = 1500.0;
/// What the quality of the choices counts in someone's first game, and after how many games only results count.
const CHOICES: f64 = 0.4;
const FADED: f64 = 20.0;

#[derive(Clone, Debug, Deserialize)]
pub struct Champion {
    since: String,
    rating: HashMap<String, f64>,
}

/// Every Expert so far, the newest last.
pub fn champions() -> &'static [Champion] {
    static ALL: OnceLock<Vec<Champion>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../../game/champions.json")).expect("champions"))
}

impl Champion {
    /// Its rating in one kind of game: base, some, all, or every.
    pub fn rating(&self, kind: &str) -> f64 {
        self.rating[kind]
    }

    /// When it began to play, in seconds.
    pub fn since(&self) -> f64 {
        seconds(&self.since).expect("a time such as 2026-12-25T13:06:40-05:00")
    }
}

/// A time with its zone, such as `2026-12-25T13:06:40-05:00`, in seconds since 1970.
fn seconds(time: &str) -> Option<f64> {
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let clock = number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?;
    let zone = (number(20, 22)? * 3600 + number(23, 25)? * 60) * if time.as_bytes()[19] == b'-' { -1 } else { 1 };
    // Years that begin in March, so that the extra day of a leap year comes last.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some((days * 86400 + clock - zone) as f64)
}

/// Which kind of game this many expansions make.
pub(crate) fn game_kind(expansions: usize) -> &'static str {
    match expansions {
        0 => "base",
        n if n == MODULES.len() => "all",
        _ => "some",
    }
}

/// The rating of a level of bot with these expansions. `when` is the time of an older game, which had the Expert of
/// that time.
pub fn bot_rating(level: &str, expansions: usize, when: Option<f64>) -> Option<f64> {
    if !matches!(level, "neural" | "search") {
        return BOTS.iter().find(|b| b.0 == level).map(|b| b.1);
    }
    let known = champions();
    let then = known.iter().rfind(|c| when.is_none_or(|w| c.since() <= w));
    let kind = game_kind(expansions);
    let more = AHEAD
        .iter()
        .find(|a| level == "search" && a.0 == kind)
        .map_or(0.0, |a| a.1);
    Some(then.unwrap_or(&known[0]).rating[kind] + more)
}

/// How often someone with this many points more wins, for each time that they lose.
pub(crate) fn odds(points: f64) -> f64 {
    10f64.powf(points / 400.0)
}

/// The seats whose scores count together, for each player: their team's, or only their own.
fn sides(scores: &[Value]) -> Vec<Vec<usize>> {
    let team = |i: usize| scores[i]["team"].as_i64();
    let with = |i: usize| {
        (0..scores.len())
            .filter(|&j| i == j || team(i).is_some() && team(i) == team(j))
            .collect()
    };
    (0..scores.len()).map(with).collect()
}

/// Each player's place in one game, shared by partners. Coins break ties.
pub fn places(scores: &[Value]) -> Vec<usize> {
    let teams = sides(scores);
    let add = |side: &[usize], key: &str| side.iter().map(|&i| scores[i][key].as_i64().unwrap_or(0)).sum::<i64>();
    let ranks: Vec<_> = teams.iter().map(|side| (add(side, "vp"), add(side, "coins"))).collect();
    let place = |(mine, side): (&(i64, i64), &Vec<usize>)| 1 + ranks.iter().filter(|r| *r > mine).count() / side.len();
    ranks.iter().zip(&teams).map(place).collect()
}

/// Who a result counts for. Bots of one level play alike, so they share a rating that stays.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rated {
    User(i64),
    Bot(String),
    Agent(String),
}

pub fn rated_as(score: &Value) -> Rated {
    let name = score["name"].as_str().unwrap_or_default();
    match score["uid"].as_i64() {
        Some(uid) => Rated::User(uid),
        None if BOT_NAMES.contains(&name) => Rated::Bot(score["strategy"].as_str().unwrap_or("adaptive").into()),
        None => Rated::Agent(name.into()),
    }
}

/// What the points of one player depend on. `examples/benchmark.rs` measures how much each of these counts.
pub fn features(expansions: &[&str], players: usize, rating: f64) -> Vec<f64> {
    let strength = (rating - 1700.0) / 400.0;
    let mut parts = vec![1.0];
    parts.extend(MODULES.map(|m| f64::from(expansions.contains(&m) as u8)));
    parts.extend([
        players as f64 - 5.0,
        strength,
        strength * expansions.len() as f64 / MODULES.len() as f64,
    ]);
    parts
}

/// The points that someone with this rating scores on average, from the bots of `web/benchmark.json`.
pub fn expected_points(expansions: &[Value], players: usize, rating: f64) -> f64 {
    static POINTS: OnceLock<Vec<f64>> = OnceLock::new();
    let points = POINTS.get_or_init(|| {
        let all: Value = serde_json::from_str(include_str!("../../web/benchmark.json")).expect("the benchmark");
        list(&all["points"]).iter().map(number).collect()
    });
    let expansions: Vec<&str> = expansions.iter().filter_map(Value::as_str).collect();
    let parts = features(&expansions, players, rating);
    sum(points.iter().zip(parts).map(|(a, b)| a * b))
}

static JUDGED: OnceLock<Value> = OnceLock::new();

/// Use these numbers instead of the ones in `choices.json`, before the first rating. For `examples/check_rating.rs`.
pub fn judge_with(choices: Value) {
    JUDGED.set(choices).expect("no rating so far");
}

/// How strong a player is whose choices are this far from the Expert's on average.
pub fn choices_rating(expansions: usize, gap: f64) -> f64 {
    let judged =
        JUDGED.get_or_init(|| serde_json::from_str(include_str!("../../game/choices.json")).expect("the choices"));
    let [base, every] = ["base", "all"].map(|kind| number(&judged[kind][0]) + number(&judged[kind][1]) * gap);
    base + (every - base) * (expansions as f64 / MODULES.len() as f64)
}

/// One game with the place of every player, their rating after it and the change.
#[derive(Clone, Debug)]
pub struct Rating<'a> {
    pub result: &'a Value,
    pub places: Vec<usize>,
    pub ratings: Vec<f64>,
    pub changes: Vec<f64>,
}

/// Rate each game, oldest first.
///
/// A third of each rating is who finished ahead, a third is by how many points, which is full at 40% of the table
/// average, and a third is how the points compare with [`expected_points`]. The first two are a match against each
/// opponent. The last one tells how strong a group is that only plays each other. It is left out when house rules
/// change what points mean. In someone's first games the quality of their choices counts too, because luck hides it in
/// a few results. After `FADED` games only results count, since a good player with a style unlike the
/// Expert's would stay too low. A new rating moves fast to find its level, and each game moves it less, down to a
/// fifth of that. Bots keep their measured rating. Partners share one result and do not play against each other.
/// `examples/check_rating.rs` shows how well this finds the true order.
pub fn elo<'a>(results: impl IntoIterator<Item = &'a Value>) -> Vec<Rating<'a>> {
    let mut known: HashMap<Rated, (f64, u32)> = HashMap::new();
    let mut rated = vec![];
    let mut results: Vec<&Value> = results.into_iter().collect();
    results.sort_by(|a, b| number(&a["ended"]).total_cmp(&number(&b["ended"])));
    for result in results {
        let (scores, expansions) = (list(&result["scores"]), list(&result["expansions"]));
        let keys: Vec<Rated> = scores.iter().map(rated_as).collect();
        let (order, teams) = (places(scores), sides(scores));
        let vp = |i: usize| number(&scores[i]["vp"]);
        let reach = 0.8 * ((0..scores.len()).map(vp).sum::<f64>() / scores.len() as f64).max(1.0);
        for key in &keys {
            if let Rated::Bot(level) = key {
                let rating = bot_rating(level, expansions.len(), Some(number(&result["ended"])));
                known.entry(key.clone()).or_insert((NEW, 0)).0 = rating.unwrap_or(NEW);
            }
            known.entry(key.clone()).or_insert((NEW, 0));
        }
        let average = |of: &dyn Fn(usize) -> f64| -> Vec<f64> {
            let each = |side: &Vec<usize>| side.iter().map(|&i| of(i)).sum::<f64>() / side.len() as f64;
            teams.iter().map(each).collect()
        };
        let before = average(&|i| known[&keys[i]].0);
        let points = average(&vp);
        let change = |(i, key): (usize, &Rated)| {
            if matches!(key, Rated::Bot(_)) {
                return 0.0;
            }
            let games = f64::from(known[key].1);
            let mut surplus = 0.0;
            for j in (0..keys.len()).filter(|j| !teams[i].contains(j)) {
                let won = match order[i].cmp(&order[j]) {
                    std::cmp::Ordering::Less => 1.0,
                    std::cmp::Ordering::Equal => 0.5,
                    std::cmp::Ordering::Greater => 0.0,
                };
                let margin = 0.5 + (points[i] - points[j]) / reach;
                let expected = 1.0 / (1.0 + odds(before[j] - before[i]));
                surplus += (won + margin.clamp(0.0, 1.0)) / 2.0 - expected;
            }
            surplus /= (keys.len() - teams[i].len()).max(1) as f64;
            let plain = result["expansions"].is_array() && list(&result["variants"]).is_empty();
            if plain {
                let above = (points[i] - expected_points(expansions, scores.len(), before[i])) / reach;
                surplus = (2.0 * surplus + above.clamp(-0.5, 0.5)) / 3.0;
                let weight = CHOICES * (1.0 - games / FADED).max(0.0);
                if let Some(gap) = scores[i]["gap"].as_f64().filter(|_| weight > 0.0) {
                    let better = (choices_rating(expansions.len(), gap) - before[i]) / 400.0;
                    surplus += weight * (better.clamp(-0.5, 0.5) - surplus);
                }
            }
            (800.0 / (10.0 + games)).max(16.0) * surplus
        };
        let changes: Vec<f64> = keys.iter().enumerate().map(change).collect();
        for (key, change) in keys.iter().zip(&changes) {
            let (rating, games) = known.get_mut(key).expect("a rating");
            *rating += change;
            *games += 1;
        }
        rated.push(Rating {
            result,
            places: order,
            ratings: keys.iter().map(|key| known[key].0).collect(),
            changes,
        });
    }
    rated
}

/// The rules of every ranked game, so that ratings compare like with like. The host still chooses the name, the
/// password, the number of players and the timer.
pub fn ranked_rules() -> Value {
    json!({
        "mode": "draft", "sides": "free", "seating": "random", "expert": true, "bonus": true, "teams": false,
        "variants": [],
    })
}

/// The expansions of a ranked mode.
pub fn ranked_expansions(mode: &str) -> Option<Vec<&'static str>> {
    match mode {
        "base" => Some(vec!["base"]),
        "all" => Some(["base"].into_iter().chain(EXPANSIONS).collect()),
        _ => None,
    }
}

/// The leaderboard that the games of this room count for. Older rooms had any mix of expansions.
pub fn ranked_mode(room: &Value) -> Option<&'static str> {
    let has = |e: &&str| list(&room["expansions"]).iter().any(|x| x == e);
    let same = |mode: &&str| {
        let wanted = ranked_expansions(mode).expect("a mode");
        wanted.iter().all(has) && list(&room["expansions"]).iter().all(|e| wanted.iter().any(|w| e == w))
    };
    ["base", "all"].into_iter().find(same).filter(|_| is_ranked(room))
}

/// Whether something in a room is there and says more than nothing: not null, false, 0 or empty.
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(is) => *is,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Whether the games of this room move the ratings. Rooms from before this option were ranked without house rules.
pub fn is_ranked(room: &Value) -> bool {
    if truthy(&room["solo"]) || truthy(&room["agents_only"]) {
        return false;
    }
    room.get("ranked").map_or_else(|| !truthy(&room["variants"]), truthy)
}

/// The ranked mode of one finished game. Before version 1.41 a game did not save it.
pub fn mode_of(room: &Value, result: &Value) -> Value {
    if truthy(&result["unranked"]) {
        return Value::Null;
    }
    result.get("mode").cloned().unwrap_or_else(|| json!(ranked_mode(room)))
}

/// The results of a room that move the ratings. [`mode_of`] tells which of them are ranked.
///
/// In a siege everyone wins or loses together, so it says nothing about who plays better.
pub fn counted(room: &Value, since: f64) -> Vec<Value> {
    let gone = room.get("created").is_none() || room.get("deleted_at").is_some();
    if gone || truthy(&room["solo"]) || truthy(&room["agents_only"]) {
        return vec![];
    }
    let together = |scores: &[Value]| scores.len() > 1 && scores.iter().all(|p| p["won"] == scores[0]["won"]);
    let counts = |r: &&Value| number(&r["ended"]) > since && !together(list(&r["scores"]));
    let mut found: Vec<Value> = list(&room["results"]).iter().filter(counts).cloned().collect();
    found.iter_mut().for_each(|r| add_rules(room, r));
    found
}

/// Before version 1.41 a game did not save its rules, so the room tells them.
fn add_rules(room: &Value, result: &mut Value) {
    let variants = room.get("variants").cloned().unwrap_or(json!([]));
    for (key, value) in [
        ("expansions", json!(list(&room["expansions"])[1..])),
        ("variants", variants),
    ] {
        if result.get(key).is_none() {
            result[key] = value;
        }
    }
}

/// Write the rules of the finished games into their results, before the room gets other rules.
pub fn keep_rules(room: &mut Value) {
    let mut results = room.get_mut("results").map(Value::take).unwrap_or_default();
    for result in results.as_array_mut().into_iter().flatten() {
        if result.get("expansions").is_none() {
            result["mode"] = mode_of(room, result);
            result["expansions"] = json!(list(&room["expansions"])[1..]);
            result["variants"] = room.get("variants").cloned().unwrap_or(json!([]));
        }
    }
    if !results.is_null() {
        room["results"] = results;
    }
}
