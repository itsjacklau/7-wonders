//! The ratings of random results are those of Python to the last bit, and the same games count.

use serde_json::{json, Value};
use seven_wonders::ratings::{bot_rating, counted, elo, keep_rules, mode_of, ranked_mode};

mod common;
use common::same;

fn check(all: &Value) -> Result<(), String> {
    let rooms = all["rooms"].as_array().unwrap();
    let since = all["since"].as_f64().unwrap();
    let modes: Vec<_> = rooms.iter().map(ranked_mode).collect();
    same("modes", &json!(modes), &all["modes"])?;
    let mode = |room, results: &[Value]| results.iter().map(|r| mode_of(room, r)).collect::<Vec<_>>();
    let of = |room| {
        let found = counted(room, since);
        json!([found, mode(room, &found)])
    };
    same("counted", &rooms.iter().map(of).collect(), &all["counted"])?;
    let mut kept = rooms.clone();
    kept.iter_mut().for_each(keep_rules);
    same("kept", &json!(kept), &all["kept"])?;
    let results: Vec<Value> = rooms.iter().flat_map(|r| counted(r, since)).collect();
    let moved = elo(&results);
    let show = |r: &seven_wonders::ratings::Rating| json!({ "ended": r.result["ended"], "places": r.places, "ratings": r.ratings, "changes": r.changes });
    same("elo", &moved.iter().map(show).collect(), &all["elo"])?;
    for bot in all["bots"].as_array().unwrap() {
        let (level, n) = (bot[0].as_str().unwrap(), bot[1].as_u64().unwrap() as usize);
        same(
            &format!("bot {bot}"),
            &json!(bot_rating(level, n, bot[2].as_f64())),
            &bot[3],
        )?;
    }
    Ok(())
}

#[test]
fn rates_like_python() {
    common::compare("python_ratings.py", 64, |all| {
        check(all).map_err(|e| format!("seed {}: {e}", all["seed"]))
    });
}
