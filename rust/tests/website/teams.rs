//! Teams through the browser's requests.

use crate::{consent, each, list, with, Home};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[test]
fn only_with_armada_at_four_or_six() {
    let mut home = Home::new();
    let host = home.register("Host");
    let armada = json!({ "expansions": ["armada"] });
    let four = with(armada.clone(), json!({ "capacity": 4 }));
    for options in [
        json!({ "capacity": 4 }),
        with(armada.clone(), json!({ "capacity": 5 })),
        armada,
    ] {
        let why = home.refused("create", &host, with(options, json!({ "teams": true })));
        assert!(why.contains("Teams need"), "{why}");
    }
    assert_eq!(home.open("create", &host, four.clone())["teams"], false);
    let teams = with(four, json!({ "teams": true }));
    assert_eq!(home.done("settings", &host, teams)["teams"], true);
    home.done("bot", &host, json!({}));
    home.done("bot", &host, json!({}));
    assert_eq!(home.refused("start", &host, json!({})), "Teams need 4 or 6 players.");
}

fn options(seats: usize) -> Value {
    json!({ "capacity": seats, "mode": "random", "sides": "A", "expansions": ["armada"], "teams": true })
}

#[test]
fn partners_chat_in_private() {
    let mut home = Home::new();
    let names = ["Host", "Ann", "Ben", "Cleo"];
    let people = home.people(names);
    home.open("create", &people[0], options(4));
    for who in &people[1..] {
        home.done("join", who, json!({}));
        home.done("ready", who, json!({ "ready": true }));
    }
    let team = |message: &str| json!({ "team": true, "message": message });
    home.refused("chat", &people[0], team("too early"));
    let started = home.done("start", &people[0], json!({}));
    let key = |name: &Value| &people[names.iter().position(|n| name == n).unwrap()];
    let players = each(&started["players"], "name");
    let seats: Vec<&String> = list(&players).iter().map(key).collect();
    home.done("chat", seats[2], team("war?"));
    let read = |who: &String| each(&home.done("chat", who, json!({ "team": true }))["messages"], "body");
    let said: Vec<Value> = seats.into_iter().map(read).collect();
    assert_eq!(said, [json!([]), json!([]), json!(["war?"]), json!(["war?"])]);
    assert_eq!(home.done("chat", &people[0], json!({}))["messages"], json!([]));
    home.refused("chat", &home.register("Stranger"), json!({ "team": true }));
    // The chat of partners goes away with the room.
    let boss = home.admin("Boss");
    home.done("delete", &boss, consent(&home.lobby(&boss)["rooms"][0]));
    let count = || {
        let sql = "SELECT count(*) FROM messages";
        home.database().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(count(), 1);
    home.wait(31.0 * 86400.0);
    home.server.erase_old_rooms().unwrap();
    assert_eq!(count(), 0);
}

#[test]
fn seats_move_as_teams() {
    let mut home = Home::new();
    let host = home.register("Host");
    let mut room = home.open("create", &host, options(6));
    for _ in 0..5 {
        room = home.done("bot", &host, json!({}));
    }
    let mut names = list(&each(&room["players"], "name")).to_vec();
    let moved = home.done("up", &host, json!({ "seat": 2, "name": names[2] }));
    names.swap(1, 2);
    assert_eq!(each(&moved["players"], "name"), json!(names));
    home.refused("up", &host, json!({ "seat": 1, "name": names[1] }));
    let started = home.done("start", &host, json!({}));
    let started = list(&each(&started["players"], "name")).to_vec();
    let pairs = |names: &[Value]| -> BTreeSet<BTreeSet<String>> {
        names
            .chunks(2)
            .map(|pair| pair.iter().map(Value::to_string).collect())
            .collect()
    };
    assert_eq!((&started[..2], pairs(&started)), (&names[..2], pairs(&names)));
}
