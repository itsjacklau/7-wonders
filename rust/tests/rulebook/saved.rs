//! Games that start from a saved room, as the server keeps them.

use serde_json::{json, Map, Value};
use seven_wonders::game::{Decision, Kind};
use seven_wonders::table::Table;

/// A room of people whose boards the seed picks. The base game is always in it.
pub fn room(seed: u64, seats: usize, expansions: &[&str]) -> Value {
    let person = |i: usize| json!({ "name": i.to_string(), "uid": i + 1, "wonder": "", "side": "A", "bot": false });
    let expansions = [&["base"], expansions].concat();
    json!({
        "seed": seed, "log": [], "pending": {}, "phase": "playing", "round": 1, "rules_revision": 7,
        "expansions": expansions, "players": (0..seats).map(person).collect::<Vec<_>>(),
    })
}

pub fn set(room: &mut Value, changes: Value) {
    for (key, value) in changes.as_object().expect("changes") {
        room[key] = value.clone();
    }
}

/// Everyone from this seat on is a bot.
pub fn bots_from(room: &mut Value, first: usize) {
    let players = room["players"].as_array_mut().expect("players");
    players.iter_mut().skip(first).for_each(|p| p["bot"] = json!(true));
}

pub fn open(room: &Value) -> Table {
    Table::open(&serde_json::from_value(room.clone()).expect("a room")).expect("a legal game")
}

pub fn view(table: &Table, seat: usize) -> Value {
    table.view(seat, &Map::new())
}

/// Every person at the table chooses, and the game goes on to the next choice of a person.
pub fn turn(table: &mut Table, room: &mut Value, mut choose: impl FnMut(&Table, usize) -> usize) {
    for i in table.game.acting() {
        if room["players"][i]["bot"] != true {
            room["pending"][i.to_string()] = json!(choose(table, i));
        }
    }
    table.resolve(room).expect("legal moves");
}

pub fn finish(table: &mut Table, room: &mut Value, mut choose: impl FnMut(&Table, usize) -> usize) {
    while !table.game.done() {
        turn(table, room, &mut choose);
    }
}

/// Play until seat 0 of four faces this decision. The others are bots, and seat 0 builds stages whenever it can.
pub fn reach(wonder: &str, decision: Decision, expansions: &[&str]) -> (Value, Table) {
    let mut room = room(0, 4, expansions);
    let players = room["players"].as_array_mut().expect("players");
    players.iter_mut().for_each(|p| p["side"] = json!("B"));
    players[0]["wonder"] = json!(wonder);
    bots_from(&mut room, 1);
    let mut table = open(&room);
    let eager = |table: &Table, i: usize| {
        let offers = table.game.offers(i);
        let first = |kind: Kind| offers.iter().position(|o| o.action.kind == kind);
        let build = || first(Kind::Build).filter(|_| table.game.decision != Decision::Recruit);
        first(Kind::Wonder).or_else(build).unwrap_or(offers.len() - 1)
    };
    table.resolve(&mut room).expect("bots that start");
    while table.game.decision != decision || table.game.options(0).is_empty() {
        assert!(!table.game.done(), "the decision never came up");
        turn(&mut table, &mut room, eager);
    }
    (room, table)
}
