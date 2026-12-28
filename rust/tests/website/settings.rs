//! Every option of a room starts a game, with real actions of the lobby.

use crate::common::site::Family;
use crate::{each, keys, list};
use serde::Deserialize;
use serde_json::{json, Value};
use seven_wonders::accounts::Uid;
use seven_wonders::cards::Color;
use seven_wonders::lobby::lobby_boards;
use seven_wonders::ratings::EXPANSIONS;
use seven_wonders::room::Room;
use seven_wonders::rooms::{Person, Server};
use seven_wonders::table::Table;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

const MODES: [(&str, usize); 5] = [("random", 0), ("pick", 0), ("draft", 0), ("choice", 2), ("choice", 3)];
const SIDES: [&str; 3] = ["A", "B", "free"];
const PACES: [&str; 4] = ["off", "normal", "casual", "blitz"];
const LEVELS: [&str; 3] = ["random", "greedy", "adaptive"];

/// Open a room, fill it with bots and start it. Every 24th game is played to its end.
fn check_room(server: &Server, seats: usize, expansions: &[&str], (mode, width): (&str, usize), trial: usize) {
    // The other options take turns. Their numbers have no common factor with those of the loops.
    let (side, pace) = (SIDES[trial % 3], PACES[trial / 3 % 4]);
    let leaders = expansions.contains(&"leaders");
    let (expert, bonus) = (trial % 2 == 0, trial / 2 % 2 == 0);
    let user = Person {
        id: Uid::Account(1),
        name: "Host".into(),
        avatar: json!(2),
        admin: false,
        agent: false,
        entry: None,
        rivals: vec![],
    };
    let code = server.new_code();
    let about = format!("{seats} seats, {expansions:?}, {mode} {width}, side {side}, {pace}, {expert}, {bonus}");
    let send = |op: &str, q: Value| {
        let q = crate::with(json!({ "op": op, "code": code }), q);
        server
            .room_action(&q, &user)
            .unwrap_or_else(|why| panic!("{op}: {why}: {about}"))
    };
    let form = json!({
        "capacity": seats, "mode": mode, "expansions": expansions, "choice_count": width, "sides": side, "pace": pace,
        "expert": expert, "bonus": bonus,
    });
    let mut view = send("create", form);
    if mode == "pick" || mode == "choice" {
        view = send("seat", json!({ "wonder": keys(&view["wonders"])[0] }));
    }
    for _ in 1..seats {
        view = send("bot", json!({}));
    }
    for (seat, player) in list(&view["players"].clone()).iter().enumerate().skip(1) {
        let level = LEVELS[(seat + trial) % 3];
        view = send(
            "strategy",
            json!({ "seat": seat, "name": player["name"], "strategy": level }),
        );
    }
    let before = view["players"].clone();
    let after = send("shuffle", json!({}))["players"].clone();
    assert!(before[0] == after[0] && before != after, "{about}");
    view = send("start", json!({}));
    if mode == "draft" {
        assert_eq!(
            (&view["phase"], &view["drafting"]),
            (&json!("lobby"), &json!([0])),
            "{about}"
        );
        view = send("seat", json!({ "wonder": view["offer"][0] }));
    }
    if side == "free" {
        assert_eq!(view["phase"], "setup", "{about}");
        assert!(view.get("hand").is_none() && view["deadline"].is_null(), "{about}");
        view = send(
            "side",
            json!({ "wonder": view["players"][0]["wonder"], "round": 1, "side": "B" }),
        );
    }
    let cities = list(&view["cities"]);
    let wonders: BTreeSet<String> = cities.iter().map(|city| city["wonder"].to_string()).collect();
    assert_eq!(wonders.len(), seats, "{about}");
    let sides = each(&view["cities"], "wonder_side");
    if side == "free" {
        assert_eq!(sides[0], "B", "{about}");
    } else {
        assert!(list(&sides).iter().all(|shown| shown == side), "{about}");
    }
    assert_eq!(view["deadline"].is_f64(), pace != "off", "{about}");
    let decision = match () {
        _ if leaders => "draft",
        _ if expansions.contains(&"babel") => "tile",
        _ => "play",
    };
    assert_eq!(view["decision"], decision, "{about}");
    server.forget_table(&code);
    let path = server.config.data.join(format!("{code}.json"));
    let mut room: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    if !leaders && trial % 24 != 0 {
        return;
    }
    let mut table = Table::open(&Room::deserialize(&room).unwrap()).unwrap();
    if leaders {
        // Nimrod needs Babel, and the bonus Leaders need Cities.
        let promos = (5 + expansions.contains(&"babel") as usize) * expansions.contains(&"promos") as usize;
        let bonus = 6 * (bonus && expansions.contains(&"cities")) as usize;
        let dealt = table
            .game
            .content
            .cards
            .iter()
            .filter(|c| c.color == Color::White)
            .count();
        assert_eq!(dealt, 34 + 15 * expert as usize + bonus + promos, "{about}");
    }
    if trial % 24 == 0 {
        while !table.game.done() {
            if table.game.acting().contains(&0) {
                room["pending"]["0"] = json!(0);
            }
            table.resolve(&mut room).unwrap();
        }
        assert_eq!(room["phase"], "finished", "{about}");
    }
}

#[test]
fn every_room_setting_starts_a_game() {
    let mut rooms = vec![];
    for mix in 0..1 << EXPANSIONS.len() {
        let expansions: Vec<&str> = (0..EXPANSIONS.len())
            .filter(|k| mix >> k & 1 == 1)
            .map(|k| EXPANSIONS[k])
            .collect();
        let boards = lobby_boards(&[&["base"], &expansions[..]].concat()).len();
        for seats in 3..=7 {
            for mode in MODES.into_iter().filter(|(_, width)| width * seats <= boards) {
                rooms.push((seats, expansions.clone(), mode));
            }
        }
    }
    let (family, next) = (Family::new(), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                let Some((seats, expansions, mode)) = rooms.get(k) else {
                    return;
                };
                check_room(&family.server, *seats, expansions, *mode, k);
            });
        }
    });
    assert!(rooms.len() > 2500, "{}", rooms.len());
}
