//! Rooms with bots, people who leave and clocks that run out are played on as in Python: the same moves in the same
//! steps, the same record, and the same judgement of what people chose.
//!
//! `GAMES=500 cargo test --release --test tables` plays more of them, and `FIRST` starts at another seed.

use serde_json::{json, Value};
use seven_wonders::room::Room;
use seven_wonders::table::{deserted, past_points, Table};

mod common;

fn replay(game: &Value, turn_ahead: bool) -> Result<(), String> {
    let mut room = game["start"].clone();
    let open: Room = serde_json::from_value(room.clone()).map_err(|e| e.to_string())?;
    let mut table = Table::open(&open)?;
    table.resolve(&mut room)?;
    for turn in game["turns"].as_array().unwrap() {
        for (player, away) in room["players"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(turn["away"].as_array().unwrap())
        {
            player["away"] = away.clone();
        }
        // It must not matter whether the bots thought ahead.
        while turn_ahead && table.think_ahead(true) {}
        room["pending"] = turn["pending"].clone();
        table.timeouts = serde_json::from_value(turn["timeouts"].clone()).unwrap();
        if deserted(&room) {
            return Err("everybody left".into());
        }
        table.resolve(&mut room)?;
        common::same("steps", &json!(table.log.len()), &turn["steps"])?;
    }
    for key in ["log", "covered", "judged", "phase"] {
        common::same(key, &room[key], &game[key])?;
    }
    common::same("review", &table.review(json!([])), &game["review"])?;
    if game["past"] == "unknown" {
        return Ok(());
    }
    common::same("past points", &json!(past_points(&game["review"])), &game["past"])
}

#[test]
fn plays_on_like_python() {
    common::compare("python_tables.py", 64, |game| {
        let ahead = game["seed"].as_u64().unwrap() % 2 == 0;
        replay(game, ahead).map_err(|e| format!("seed {}: {e}", game["seed"]))
    });
}
