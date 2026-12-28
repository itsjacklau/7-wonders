//! The review of a finished game finds the same turns as before, and the same gain after playing each to the end.

use serde_json::{json, Value};
use seven_wonders::review::{habits, hints, study};
use seven_wonders::room::Room;
use seven_wonders::table::Table;

mod common;
use common::recorded::{each, same};

fn check(game: &Value) -> Result<(), String> {
    let room: Room = serde_json::from_value(game["room"].clone()).map_err(|e| e.to_string())?;
    let review = Table::open(&room)?.review(json!([]));
    same("habits", &json!(habits(&review)), &game["habits"])?;
    same("hints", &hints(&room, 0)?, &game["hints"])?;
    let mut reports = vec![];
    study(&room, 0, 1, |found| reports.push(found.clone()))?;
    same("study", &json!(reports), &game["reports"])
}

#[test]
fn reviews_as_before() {
    each("review", |game| {
        check(game).map_err(|e| format!("seed {}: {e}", game["seed"]))
    });
}
