//! People without a seat can follow a game, and never learn what the players hold.

use crate::common::site::root;
use crate::{keys, list, turn, with, Home};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const SECRET: [&str; 7] = [
    "hand",
    "actions",
    "reserve",
    "causes",
    "hints",
    "outlook",
    "blocked_stages",
];

/// A table of Host, Guest and a bot, and Friend who has no seat.
fn table(options: Value) -> (Home, [String; 3]) {
    let mut home = Home::new();
    let people = home.people(["Host", "Guest", "Friend"]);
    let password = options["password"].clone();
    home.open(
        "create",
        &people[0],
        with(json!({ "capacity": 3, "sides": "A" }), options),
    );
    home.done(
        "join",
        &people[1],
        json!({ "password": password.as_str().unwrap_or("") }),
    );
    home.done("bot", &people[0], json!({}));
    home.done("ready", &people[1], json!({ "ready": true }));
    (home, people)
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(all) => all.is_empty(),
        Value::Object(all) => all.is_empty(),
        other => *other == false,
    }
}

#[test]
fn a_whole_game() {
    let (home, [host, guest, friend]) =
        table(json!({ "expansions": ["leaders", "cities", "babel", "armada", "edifice"] }));
    assert!(home.refused("watch", &friend, json!({})).contains("Nobody is playing"));
    home.done("start", &host, json!({}));
    let mut steps = 0;
    while home.done("sync", &host, json!({}))["phase"] == "playing" {
        for seat in 0..3 {
            let view = home.done("watch", &friend, json!({ "seat": seat }));
            assert_eq!(
                (&view["me"], &view["watching"], &view["pick"]),
                (&json!(seat), &json!(true), &Value::Null)
            );
            for key in SECRET {
                assert!(empty(&view[key]), "{key}: {}", view[key]);
            }
            assert!(empty(&view["tower"]["mine"]));
            let mut shown = BTreeSet::new();
            for city in list(&view["cities"]) {
                shown.extend(list(&city["cards"]).iter().filter_map(Value::as_str));
                let islands = city["shipyard"]["islands"].as_array();
                shown.extend(islands.into_iter().flatten().filter_map(Value::as_str));
            }
            let cards = keys(&view["cards"]);
            assert!(
                cards.iter().all(|name| shown.contains(name.as_str())),
                "{cards:?} {shown:?}"
            );
        }
        assert_eq!(home.done("sync", &host, json!({}))["watchers"], json!(["Friend"]));
        for who in [&host, &guest] {
            let view = home.done("sync", who, json!({}));
            if view["phase"] == "playing" && !empty(&view["actions"]) && view["pick"].is_null() {
                home.done("pick", who, turn(&view, steps % list(&view["actions"]).len()));
            }
        }
        steps += 1;
    }
    let end = home.done("watch", &friend, json!({}));
    assert_eq!(end["phase"], "finished");
    assert!(!end["players"].to_string().contains("uid"));
    // Who closed the page is gone from the list after a while.
    home.wait(40.0);
    assert_eq!(home.done("sync", &host, json!({}))["watchers"], json!([]));
}

#[test]
fn only_with_the_password_and_without_a_move() {
    let (home, [host, guest, friend]) = table(json!({ "password": "olive" }));
    home.done("start", &host, json!({}));
    assert!(home.refused("watch", &friend, json!({})).contains("password"));
    let olive = |more: Value| with(json!({ "password": "olive" }), more);
    let view = home.done("watch", &friend, olive(json!({})));
    let same = home.done("watch", &friend, olive(json!({ "version": view["version"] })));
    assert_eq!(same["unchanged"], true);
    let move_ = json!({ "step": 0, "round": 1, "index": 0 });
    assert!(home.refused("pick", &friend, move_).contains("no longer have a seat"));
    for seat in [json!(-1), json!(3), json!("0"), json!(true)] {
        home.refused("watch", &friend, olive(json!({ "seat": seat })));
    }
    // A player who watches gets their own seat back.
    assert_eq!(home.done("watch", &guest, json!({}))["watching"], false);
}

#[test]
fn every_leader_who_speaks_has_a_voice() {
    let web = root().join("web");
    let read = |name: &str| std::fs::read_to_string(web.join(name)).unwrap();
    let source = read("js/voices.js");
    let lines = &source[source.find('{').unwrap()..=source.rfind('}').unwrap()];
    let lines: Value = serde_json::from_str(lines).unwrap();
    let catalog = read("js/card-data.js");
    let mut spoken = BTreeSet::new();
    for name in keys(&lines) {
        assert!(catalog.contains(&json!(name).to_string()), "{name}");
        let letters = name.to_lowercase();
        spoken.insert(letters.chars().filter(char::is_ascii_lowercase).collect::<String>());
    }
    let files = std::fs::read_dir(web.join("voices"))
        .unwrap()
        .map(|file| file.unwrap().path());
    let files = files.filter(|path| path.extension().is_some_and(|kind| kind == "mp3"));
    let voices: BTreeSet<String> = files
        .map(|path| path.file_stem().unwrap().to_str().unwrap().into())
        .collect();
    assert_eq!(spoken, voices);
}
