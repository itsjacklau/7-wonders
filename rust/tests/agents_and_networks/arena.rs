//! Networks that people send: what is accepted, how they play, and how they are rated.

use crate::common::folder::rows;
use crate::common::site::{Family, Reply};
use crate::{ask, choose, error, list, refused, restarted};
use serde_json::{json, Value};
use seven_wonders::accounts::with;
use seven_wonders::arena::{draw_table, margins, play_batch, rate, seated, waiting, WIDEST};
use seven_wonders::expert::Champion;
use seven_wonders::ratings::champions;
use seven_wonders::rng::Rng;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::LN_10;
use std::path::PathBuf;
use std::process::Command;

/// Games that a network plays, networks or agents that one person can have here, and networks they can send in a day.
const GAMES: i64 = 400;
const EACH: u32 = 3;
const SENT_A_DAY: u32 = 10;

/// Around zero, most of them close to it.
fn normal(rng: &mut Rng) -> f64 {
    (0..12).map(|_| rng.fraction()).sum::<f64>() - 6.0
}

fn bytes(numbers: impl Iterator<Item = f32>) -> Vec<u8> {
    numbers.flat_map(f32::to_le_bytes).collect()
}

fn header() -> [i32; 4] {
    let file = Champion::Some.file();
    [0, 4, 8, 12].map(|at| i32::from_le_bytes(file[at..at + 4].try_into().unwrap()))
}

fn head(numbers: [i32; 4]) -> Vec<u8> {
    numbers.into_iter().flat_map(i32::to_le_bytes).collect()
}

/// A small network with random numbers.
fn network(seed: u32) -> Vec<u8> {
    let ([mark, inputs, _, outputs], hidden, mut rng) = (header(), 4, Rng::new(seed));
    let count = inputs * hidden + hidden * hidden + hidden * outputs + outputs + 3 * hidden + 1;
    let numbers = bytes((0..count).map(|_| (0.1 * normal(&mut rng)) as f32));
    [head([mark, inputs, hidden, outputs]), numbers].concat()
}

fn post(family: &Family, cookie: &str, name: &str, data: &[u8], more: &[(&str, &str)]) -> Reply {
    let mut headers = vec![("Cookie", cookie)];
    if !more.iter().any(|h| h.0 == "Content-Type") {
        headers.push(("Content-Type", "application/octet-stream"));
    }
    headers.extend(more);
    let name: String = form_urlencoded::byte_serialize(name.as_bytes()).collect();
    family.request("POST", &format!("/api/network?name={name}"), &headers, data)
}

fn submit(family: &Family, cookie: &str, name: &str, data: &[u8]) -> Value {
    post(family, cookie, name, data, &[]).json()
}

/// Send a network that is accepted. Returns its number.
fn sent(family: &Family, cookie: &str, name: &str, data: &[u8]) -> i64 {
    let answer = submit(family, cookie, name, data);
    answer["sent"]
        .as_i64()
        .unwrap_or_else(|| panic!("{name}: {}", error(&answer)))
}

/// The board as someone sees it.
fn board(family: &Family, cookie: &str) -> Vec<Value> {
    list(&family.send("arena", cookie, json!({}))["arena"]["networks"]).to_vec()
}

fn row(family: &Family, cookie: &str, name: &str) -> Value {
    let found = board(family, cookie).into_iter().find(|n| n["name"] == name);
    found.unwrap_or_else(|| panic!("{name} is not on the board"))
}

fn about(family: &Family, cookie: &str, id: &Value) -> Value {
    family.send("network", cookie, json!({ "id": id }))["network"].take()
}

fn play(family: &Family, games: usize) -> usize {
    play_batch(&family.folder.0, games, Rng::new(5u32)).unwrap()
}

fn waits(family: &Family) -> bool {
    waiting(&family.folder.0).unwrap()
}

fn change(family: &Family, sql: &str) {
    family.database().execute_batch(sql).unwrap();
}

/// Open the accounts as the server does, which brings an older file up to date.
fn upgrade(family: &Family) {
    with(&family.folder.0, |_| Ok(())).unwrap();
}

fn anchor() -> f64 {
    champions().last().unwrap().rating("every")
}

fn file(family: &Family, number: i64) -> PathBuf {
    family.folder.0.join(format!("networks/{number}.net"))
}

#[test]
fn only_complete_networks_of_this_version() {
    let family = Family::new();
    let ann = family.register("Ann");
    let (good, [mark, inputs, _, outputs]) = (network(0), header());
    let with_head = |numbers| [head(numbers), good[16..].to_vec()].concat();
    let cut = good.len() - 4;
    for (data, reason) in [
        (b"PK".to_vec(), "not a network"),
        (vec![b'x'; 5000], "not a network"),
        (with_head([mark, inputs - 1, 4, outputs]), "another version"),
        (with_head([mark, inputs, WIDEST as i32 + 1, outputs]), "wide"),
        (good[..cut].to_vec(), "incomplete"),
        ([&good[..], &[0; 4]].concat(), "incomplete"),
        ([&good[..cut], &f32::NAN.to_le_bytes()].concat(), "not finite"),
        (Champion::Some.file().to_vec(), "Expert bot itself"),
    ] {
        refused(&submit(&family, &ann, "Mine", &data), reason);
    }
    for name in ["", "x", &"a".repeat(25), "<b>hi</b>", "expert BOT"] {
        let answer = submit(&family, &ann, name, &good);
        assert!(answer.get("error").is_some(), "{name}: {answer}");
    }
    assert_eq!(submit(&family, "cookie=wrong", "Mine", &good)["signedOut"], true);
    assert!(!family.folder.0.join("networks").exists());
}

#[test]
fn a_network_that_started_from_the_expert() {
    let family = Family::new();
    let (ann, data, mut rng) = (family.register("Ann"), Champion::Some.file(), Rng::new(1u32));
    let numbers = data[16..]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
    let further = bytes(numbers.clone().map(|x| x * (1.0 + 0.05 * normal(&mut rng)) as f32));
    let own = bytes(numbers.clone().map(|_| (0.05 * normal(&mut rng)) as f32));
    let zeros = vec![0; data.len() - 16];
    for (name, numbers, expert) in [("Further", further, true), ("Own", own, false), ("Zeros", zeros, false)] {
        sent(&family, &ann, name, &[&data[..16], &numbers].concat());
        assert_eq!(row(&family, &ann, name)["expert"], expert, "{name}");
    }
}

#[test]
fn an_older_database_gets_the_new_column() {
    let family = Family::new();
    upgrade(&family);
    change(
        &family,
        "ALTER TABLE networks DROP COLUMN expert; PRAGMA user_version = 4",
    );
    for _ in 0..2 {
        upgrade(&family);
        let found = rows(&family.database(), "SELECT count(*), max(expert) FROM networks");
        assert_eq!(found, json!([[3, 0]]));
    }
}

#[test]
fn sending_and_withdrawing() {
    let family = Family::new();
    let [ann, ben] = ["Ann", "Ben"].map(|name| family.register(name));
    let numbers: Vec<i64> = (0..EACH)
        .map(|k| sent(&family, &ann, &format!("Net {k}"), &network(k)))
        .collect();
    let first = numbers[0];
    let withdraw = |who: &str, id: Value| family.send("withdraw", who, json!({ "id": id }));
    refused(&submit(&family, &ann, "More", &network(9)), "Withdraw one");
    refused(&submit(&family, &ben, "Copy", &network(0)), "already here");
    refused(&submit(&family, &ben, "net 0", &network(9)), "has that name");
    refused(&withdraw(&ben, json!(first)), "not yours");
    for wrong in [json!(-1), json!("1"), json!(null), json!(true), json!(999)] {
        refused(&withdraw(&ben, wrong), "not yours");
    }
    assert!(file(&family, first).is_file());
    let left = withdraw(&ann, json!(first));
    assert!(list(&left["arena"]["networks"]).iter().all(|n| n["name"] != "Net 0"));
    assert!(!file(&family, first).exists());
    refused(&submit(&family, &ben, "Copy", &network(0)), "Someone else");
    // The same file comes back with its results.
    assert_eq!(sent(&family, &ann, "Again", &network(0)), first);
    assert_eq!(row(&family, &ann, "Again")["mine"], true);
    assert_eq!(row(&family, &ben, "Again")["mine"], false);
    change(&family, "UPDATE networks SET active=0 WHERE uid IS NOT NULL");
    for k in 20..20 + SENT_A_DAY - EACH {
        let number = sent(&family, &ann, "Daily", &network(k));
        withdraw(&ann, json!(number));
    }
    refused(&submit(&family, &ann, "Daily", &network(99)), "a day");
}

#[test]
fn they_play_and_are_rated() {
    let family = Family::new();
    let ann = family.register("Ann");
    sent(&family, &ann, "Chance", &network(1));
    sent(&family, &ann, "Luck", &network(2));
    assert!(waits(&family));
    assert_eq!(row(&family, &ann, "Chance")["rating"], Value::Null);
    assert_eq!(play(&family, 4), 4);
    assert_eq!(row(&family, &ann, "Expert bot")["rating"], anchor());
    for name in ["Chance", "Luck"] {
        let row = row(&family, &ann, name);
        let number = |key: &str| row[key].as_f64().unwrap();
        assert!(number("games") >= 2.0 && number("rating") < anchor(), "{row}");
        assert!(number("ahead") < 50.0 && number("margin") > 100.0, "{row}");
    }

    // Anyone can look at a network and watch its games.
    let chance = row(&family, &ann, "Chance");
    let (about, games) = (about(&family, &ann, &chance["id"]), chance["games"].as_u64().unwrap());
    let expert = list(&about["against"])
        .iter()
        .find(|n| n["name"] == "Expert bot")
        .unwrap();
    assert_eq!(expert["games"], games);
    assert_eq!(list(&about["matches"]).len() as u64, games);
    for group in [&["base", "some", "all"][..], &["few", "many"]] {
        let of = |kind: &&str| about["kinds"][kind]["games"].as_u64().unwrap_or(0);
        assert_eq!(group.iter().map(of).sum::<u64>(), games, "{group:?}");
    }
    // An older server's games are counted in the same way.
    let kinds = || rows(&family.database(), "SELECT * FROM network_kinds ORDER BY id, kind");
    let counted = kinds();
    change(&family, "DROP TABLE network_kinds; PRAGMA user_version = 5");
    for _ in 0..2 {
        upgrade(&family);
        assert_eq!(kinds(), counted);
    }
    for game in list(&family.send("arena", &ann, json!({}))["arena"]["matches"]) {
        let review = family.send("match", &ann, json!({ "id": game["id"] }))["review"].take();
        let seats = list(&game["seats"]);
        let told: BTreeMap<_, _> = seats.iter().map(|s| (s["name"].as_str(), &s["points"])).collect();
        let both = list(&review["players"]).iter().zip(list(&review["cities"]));
        let points: BTreeMap<_, _> = both
            .map(|(p, c)| (p["name"].as_str(), &c["score_breakdown"]["total"]))
            .collect();
        assert_eq!(points, told);
        assert_eq!((&seats[0]["place"], &review["me"]), (&json!(1), &json!(-1)));
        assert!(!list(&review["journal"]).is_empty());
    }
    for op in ["network", "match"] {
        for wrong in [json!(999), json!("1"), json!(null), json!(true)] {
            refused(&family.send(op, &ann, json!({ "id": wrong })), "no longer here");
        }
    }
    assert_eq!(family.send("match", "", json!({ "id": 1 }))["signedOut"], true);

    change(&family, &format!("UPDATE networks SET games={GAMES} WHERE id>0"));
    assert!(!waits(&family));
    assert_eq!(play(&family, 1), 0);
    // They meet a new Expert without a new network to wake them, and play everything again.
    change(&family, "UPDATE settings SET value='an older one' WHERE key='expert'");
    assert!(waits(&family));
    assert_eq!(play(&family, 1), 1);
    assert!(row(&family, &ann, "Chance")["games"].as_i64().unwrap() <= 1);
}

/// Give an agent a place on the board. Returns its pass.
fn enter(family: &Family, cookie: &str, name: &str) -> String {
    let answer = family.send("agent", cookie, json!({ "name": name }));
    answer["pass"].as_str().unwrap_or_else(|| panic!("{answer}")).into()
}

/// The next ranked game of an agent, or the one that is not over yet.
fn next(family: &Family, pass: &str) -> Value {
    ask(family, "ranked", json!({ "pass": pass }))
}

/// An agent plays its ranked game with the first legal move.
fn ranked(family: &Family, pass: &str, moves: usize) -> Value {
    let mut game = next(family, pass);
    let (key, room) = (game["key"].clone(), game["room"].clone());
    for _ in 0..moves {
        if game["phase"] == "finished" {
            break;
        }
        game = choose(family, &key, &game, 1);
    }
    game["key"] = key;
    game["room"] = room;
    game
}

#[test]
fn an_agent_plays_ranked_games() {
    let family = Family::new();
    let [ann, ben] = ["Ann", "Ben"].map(|name| family.register(name));
    let pass = enter(&family, &ann, "Astra");
    let saved = rows(&family.database(), "SELECT * FROM networks").to_string();
    assert!(saved.contains("Astra") && !saved.contains(&pass));
    // The server cannot play for an agent.
    assert!(!waits(&family));
    assert_eq!(play(&family, 1), 0);
    refused(&next(&family, "wrong"), "pass does not work");
    let first = ranked(&family, &pass, 1);
    // The same game goes on until it is over, and it cannot be left.
    let again = next(&family, &pass);
    assert_eq!([&again["room"], &again["key"]], [&first["room"], &first["key"]]);
    refused(&ask(&family, "leave", json!({ "key": first["key"] })), "cannot be left");
    assert_eq!(row(&family, &ben, "Astra")["rating"], Value::Null);
    assert_eq!(ranked(&family, &pass, 400)["phase"], "finished");
    let row = row(&family, &ann, "Astra");
    let seen = json!([row["games"], row["agent"], row["mine"], row["placed"]]);
    assert_eq!(seen, json!([1, true, true, false]));
    let about = about(&family, &ben, &row["id"]);
    assert!(list(&about["against"]).iter().any(|n| n["name"] == "Expert bot"));
    let game = json!({ "id": about["matches"][0]["id"] });
    assert_eq!(family.send("match", &ben, game)["review"]["me"], -1);
    assert_ne!(next(&family, &pass)["room"], first["room"]);
    assert_eq!(family.send("directory", &ann, json!({}))["leaders"], json!([]));
}

#[test]
fn an_abandoned_ranked_game_is_a_loss() {
    let family = Family::new();
    let ann = family.register("Ann");
    sent(&family, &ann, "Chance", &network(1));
    let game = ranked(&family, &enter(&family, &ann, "Astra"), 3);
    let path = family.folder.0.join(format!("{}.json", game["room"].as_str().unwrap()));
    assert!(path.exists());
    family.wait(86500.0);
    family.server.erase_old_rooms().unwrap();
    assert!(!path.exists());
    let lost = row(&family, &ann, "Astra");
    assert_eq!([&lost["games"], &lost["ahead"]], [1, 0]);
    assert!(lost["rating"].as_f64().unwrap() < anchor());
    // The others did not finish a game.
    assert_eq!(row(&family, &ann, "Expert bot")["games"], 0);
}

#[test]
fn agents_and_their_passes() {
    let family = Family::new();
    let [ann, ben] = ["Ann", "Ben"].map(|name| family.register(name));
    let agent = |who: &str, q: Value| family.send("agent", who, q);
    let first = enter(&family, &ann, "Astra");
    let id = row(&family, &ann, "Astra")["id"].clone();
    refused(&agent(&ben, json!({ "name": "astra" })), "has that name");
    refused(&submit(&family, &ben, "Astra", &network(0)), "has that name");
    for name in ["", "x", &"a".repeat(21), "<b>", "expert BOT"] {
        let answer = agent(&ann, json!({ "name": name }));
        assert!(answer.get("error").is_some(), "{name}: {answer}");
    }
    refused(&agent(&ben, json!({ "id": id })), "not yours");
    for wrong in [json!(null), json!("1"), json!(true), json!(-1), json!(99)] {
        refused(&agent(&ann, json!({ "id": wrong })), "not yours");
    }
    let practice = json!({ "network": id, "capacity": 3, "expansions": [] });
    refused(&family.send("practice", &ann, practice), "no longer here");
    let second = agent(&ann, json!({ "id": id }))["pass"].as_str().unwrap().to_string();
    refused(&next(&family, &first), "pass does not work");
    assert_eq!(ranked(&family, &second, 400)["phase"], "finished");
    // Entering again after withdrawing does not wipe the results.
    family.send("withdraw", &ann, json!({ "id": id }));
    refused(&next(&family, &second), "pass does not work");
    enter(&family, &ann, "astra");
    let back = row(&family, &ann, "astra");
    assert_eq!([&back["id"], &back["games"]], [&id, &json!(1)]);
    for k in 1..EACH {
        enter(&family, &ann, &format!("More {k}"));
    }
    refused(&agent(&ann, json!({ "name": "Too many" })), "Withdraw one");
    sent(&family, &ann, "Net", &network(0)); // networks have their own limit
}

#[test]
fn new_entries_stand_below() {
    let family = Family::new();
    let ann = family.register("Ann");
    let names = |rows: &[Value]| json!(rows.iter().map(|n| &n["name"]).collect::<Vec<_>>());
    assert_eq!(
        names(&board(&family, &ann)),
        json!(["Expert bot", "Hard bot", "Medium bot"])
    );
    enter(&family, &ann, "Lucky");
    enter(&family, &ann, "Steady");
    let enough = family.send("arena", &ann, json!({}))["arena"]["until_placed"].clone();
    change(
        &family,
        &format!(
            "UPDATE networks SET games=1, rating=2900 WHERE name='Lucky';
            UPDATE networks SET games={enough}, rating=1200 WHERE name='Steady';
            INSERT INTO network_pairs VALUES (-1,1,1,0.5), (-1,2,1,0.5)"
        ),
    );
    let rows = board(&family, &ann);
    assert_eq!(names(&rows[3..]), json!(["Steady", "Lucky"]));
    let placed: Vec<_> = rows.iter().map(|n| n["placed"] == true).collect();
    assert_eq!(placed, [true, true, true, true, false]);
}

#[test]
fn goals_and_versions() {
    let family = Family::new();
    let [ann, ben] = ["Ann", "Ben"].map(|name| family.register(name));
    let first = sent(&family, &ann, "First", &network(0));
    let second = sent(&family, &ann, "Second", &network(1));
    let rival = sent(&family, &ben, "Rival", &network(5));
    change(
        &family,
        &format!(
            "INSERT INTO network_pairs VALUES (-1,{first},400,250), (-1,{second},400,100), (-1,{rival},399,20);
            UPDATE networks SET games=400, rating=1900 WHERE id={first};
            UPDATE networks SET games=400, rating=2190 WHERE id={second};
            UPDATE networks SET games=399, rating=2500 WHERE id={rival}"
        ),
    );
    // Second is surely stronger than the Expert. Rival still has a game to play.
    for (name, champion, passed) in [
        ("First", false, json!("Hard bot")),
        ("Second", true, json!("Expert bot")),
        ("Rival", false, json!(null)),
    ] {
        let row = row(&family, &ann, name);
        assert_eq!(
            (&row["champion"], &row["passed"]),
            (&json!(champion), &passed),
            "{name}"
        );
    }
    change(&family, &format!("UPDATE networks SET rating=1990 WHERE id={second}"));
    assert_eq!(row(&family, &ann, "Second")["champion"], false); // the Expert is still ahead
    family.send("withdraw", &ann, json!({ "id": first }));
    // Only Ann sees the version that she withdrew.
    for (who, names) in [(&ann, &["First", "Second"][..]), (&ben, &["Second"])] {
        let about = about(&family, who, &json!(second));
        let found: Vec<_> = list(&about["versions"])
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert_eq!(found, names);
    }
    assert_eq!(about(&family, &ann, &json!(-1))["versions"], json!([]));
}

#[test]
fn the_program_that_the_server_starts() {
    let family = Family::new();
    sent(&family, &family.register("Ann"), "Chance", &network(1));
    play(&family, 0); // meets the Expert
    change(&family, &format!("UPDATE networks SET games={GAMES}-1 WHERE id>0"));
    let program = env!("CARGO_BIN_EXE_seven-wonders");
    let done = Command::new(program)
        .arg("arena")
        .arg(&family.folder.0)
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert_eq!(
        serde_json::from_slice::<Value>(&done.stdout).unwrap(),
        json!({ "played": 1 })
    );
    assert!(!waits(&family));
}

/// The site keeps 300 games.
#[test]
fn only_the_newest_games_are_kept() {
    let family = Family::new();
    sent(&family, &family.register("Ann"), "Chance", &network(1));
    play(&family, 2);
    change(&family, "UPDATE network_games SET id=301 WHERE id=2");
    play(&family, 1);
    let kept = rows(&family.database(), "SELECT id FROM network_games");
    assert_eq!(kept, json!([[301], [302]]));
}

#[test]
fn tables() {
    let mut rng = Rng::new(3u32);
    let counts: Vec<(i64, i64)> = (-3..0).map(|n| (n, 0)).chain((1..=8).map(|n| (n, n))).collect();
    let mut sizes = BTreeSet::new();
    for _ in 0..300 {
        let seats = draw_table(&counts, &mut rng, None).unwrap();
        sizes.insert(seats.len());
        assert_eq!(seats.iter().collect::<BTreeSet<_>>().len(), seats.len());
        // The Expert sits at every table, and so does the network with the fewest games.
        assert!(seats.contains(&1) && seats.contains(&-1), "{seats:?}");
    }
    assert_eq!(sizes, BTreeSet::from([3, 4, 5, 6, 7]));
    let few = draw_table(&[(-1, 9), (-2, 9), (-3, 9), (4, 0)], &mut rng, None).unwrap();
    assert!([3, 4].contains(&few.len()), "{few:?}");
}

#[test]
fn ratings_find_the_true_strengths() {
    let truth = [(-1, anchor()), (1, 2200.0), (2, 1800.0), (3, 1500.0)];
    let mut pairs = vec![];
    for (i, &(a, x)) in truth.iter().enumerate() {
        for &(b, y) in &truth[i + 1..] {
            pairs.push((a, b, 4000, 4000.0 / (1.0 + 10f64.powf((y - x) / 400.0))));
        }
    }
    let truth = HashMap::from(truth);
    for (n, rating) in rate(&pairs, &HashMap::new()) {
        assert!((rating - truth[&n]).abs() < 5.0, "{n}: {rating}");
    }
    // Losing or winning everything still gives a number.
    let one = |ahead: f64| {
        let ratings: HashMap<i64, f64> = rate(&[(-1, 1, 200, ahead)], &HashMap::new()).into_iter().collect();
        ratings[&1]
    };
    let (lost, won) = (one(200.0), one(0.0));
    assert!((500.0..1300.0).contains(&lost), "{lost}");
    assert!((2700.0..3500.0).contains(&won), "{won}");
}

#[test]
fn the_margin_holds_the_true_strength() {
    let mut inside = vec![];
    for season in 0..60u32 {
        let mut rng = Rng::new(season);
        let mut truth = HashMap::from([(-1, anchor()), (-2, 1500.0), (-3, 1200.0)]);
        truth.extend((1..6).map(|k| (k, 1500.0 + 700.0 * rng.fraction())));
        let mut counts: Vec<(i64, i64)> = [-1, -2, -3, 1, 2, 3, 4, 5].map(|n| (n, 0)).into();
        let mut pairs: BTreeMap<(i64, i64), (i64, f64)> = BTreeMap::new();
        while counts.iter().any(|c| c.0 > 0 && c.1 < GAMES) {
            let mut seats = draw_table(&counts, &mut rng, None).unwrap();
            seats.sort();
            // With this kind of luck, every pair at the table follows the rating formula exactly.
            let mut luck = |s: &i64| truth[s] * LN_10 / 400.0 - (-rng.fraction().ln()).ln();
            let reached: Vec<f64> = seats.iter().map(&mut luck).collect();
            for i in 0..seats.len() {
                for j in i + 1..seats.len() {
                    let pair = pairs.entry((seats[i], seats[j])).or_default();
                    pair.0 += 1;
                    pair.1 += f64::from(u8::from(reached[i] > reached[j]));
                }
            }
            counts
                .iter_mut()
                .filter(|c| seats.contains(&c.0))
                .for_each(|c| c.1 += 1);
        }
        let pairs: Vec<_> = pairs
            .into_iter()
            .map(|((a, b), (games, ahead))| (a, b, games, ahead))
            .collect();
        let ratings: HashMap<i64, f64> = rate(&pairs, &HashMap::new()).into_iter().collect();
        let margins = margins(&pairs, &ratings);
        for k in 1..6 {
            assert!((20.0..50.0).contains(&margins[&k]), "{margins:?}");
            inside.push((ratings[&k] - truth[&k]).abs() < margins[&k]);
        }
    }
    let share = inside.iter().filter(|x| **x).count() as f64 / inside.len() as f64;
    assert!((0.94..0.99).contains(&share), "{share}");
}

#[test]
fn a_practice_game_against_one() {
    let family = Family::new();
    let [ann, ben] = ["Ann", "Ben"].map(|name| family.register(name));
    let number = sent(&family, &ann, "Chance", &network(1));
    let practice = |id: i64| family.send("practice", &ben, json!({ "capacity": 4, "network": id }));
    let view = practice(number);
    assert_eq!(view["title"], "Practice against Chance");
    let code = view["code"].as_str().unwrap();
    let players = family.saved(code)["players"].clone();
    let networks = || seated(&family.folder.0, list(&players)).unwrap().len();
    assert_eq!(networks(), 3);
    refused(&practice(-1), "no longer here");
    // Without its file the Expert takes over, also after a restart.
    family.send("withdraw", &ann, json!({ "id": number }));
    assert_eq!(networks(), 0);
    let (later, ben) = restarted(&family, &ben);
    let view = later.send("sync", &ben, json!({ "code": code }));
    let pick = json!({ "code": code, "step": view["step"], "round": view["round"], "index": 0 });
    let moved = later.send("pick", &ben, pick);
    assert!(moved["step"].as_i64() > view["step"].as_i64(), "{moved}");
}

#[test]
fn over_http() {
    let family = Family::new();
    let (ann, data) = (family.register("Ann"), network(0));
    let send = |more: &[(&str, &str)]| post(&family, &ann, "Net one", &data, more);
    assert_eq!(send(&[("Origin", "https://elsewhere.example")]).status, 403);
    assert_eq!(send(&[("Content-Type", "text/plain")]).status, 403);
    assert_eq!(submit(&family, "", "Net one", &data)["signedOut"], true);
    // The real answer comes after the one that asks for the file.
    let both = send(&[("Expect", "100-continue")]);
    assert_eq!(both.status, 100);
    assert!(both.text().starts_with("HTTP/1.1 200 ") && both.text().contains(r#""sent":1"#));
    refused(&submit(&family, &ann, "Net one", &data), "already here");
}
