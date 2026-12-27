//! The same requests with the same random numbers leave the same waiting rooms as in Python.

use serde_json::{json, Value};
use seven_wonders::error::Error;
use seven_wonders::lobby::*;
use seven_wonders::rng::Rng;

mod common;
use common::same;

fn act(room: &mut Value, step: &Value, dice: &mut Rng) -> Result<(), Error> {
    let given = &step["given"];
    match step["op"].as_str().unwrap() {
        "bot" => add_bot(room, given.clone(), dice)?,
        "join" => {
            let players = room["players"].as_array_mut().unwrap();
            players.push(given.clone());
            let last = players.len() - 1;
            assign_packet(room, last, None);
        }
        "options" => change_options(room, given, dice)?,
        "shuffle" => shuffle_seats(room, dice),
        "teams" => seat_teams(room, dice),
        "deal" => deal_wonders(room, dice)?,
        "draft" => start_draft(room, dice),
        "reset" => reset_draft(room, Value::Null),
        "take" => room["players"][given[0].as_u64().unwrap() as usize]["wonder"] = given[1].clone(),
        "leave" => {
            room["players"]
                .as_array_mut()
                .unwrap()
                .remove(given.as_u64().unwrap() as usize);
        }
        "look" => {}
        other => panic!("{other}"),
    }
    Ok(())
}

fn check(all: &Value) -> Result<(), String> {
    for form in all["forms"].as_array().unwrap() {
        let ours = match room_options(&form[0]) {
            Ok(options) => json!({ "ok": options }),
            Err(Error::Refused(why)) => json!({ "refused": why }),
            Err(Error::Broken(_)) => json!("broken"),
        };
        same(&format!("form {}", form[0]), &ours, &form[1])?;
    }
    if !all["pools"].is_null() {
        same("pools", board_pools(), &all["pools"])?;
        let every = [
            "base",
            "cities",
            "leaders",
            "wonderpack",
            "edifice",
            "promos",
            "babel",
            "armada",
        ];
        same("boards", &json!(*lobby_boards(&every)), &all["boards"])?;
    }
    let mut dice = Rng::new(all["seed"].as_u64().unwrap() as u32);
    let mut room = all["start"].clone();
    for (k, step) in all["steps"].as_array().unwrap().iter().enumerate() {
        let what = format!("step {k} {} {}", step["op"], step["given"]);
        let mut next = room.clone();
        let answer = match act(&mut next, step, &mut dice) {
            Ok(()) => {
                room = next;
                Value::Null
            }
            Err(Error::Refused(why)) => json!(why),
            Err(Error::Broken(why)) => return Err(format!("{what}: {why}")),
        };
        same(&format!("{what} answer"), &answer, &step["answer"])?;
        same(&what, &room, &step["room"])?;
        same(
            &format!("{what} drafting"),
            &json!(draft_seats(&room)),
            &step["drafting"],
        )?;
        let seats = 0..room["players"].as_array().unwrap().len();
        let offers: Vec<_> = seats.clone().map(|i| draft_offer(&room, i)).collect();
        same(&format!("{what} offers"), &json!(offers), &step["offers"])?;
        let boards: Vec<Vec<String>> = seats
            .map(|i| offered_boards(&room, i).keys().cloned().collect())
            .collect();
        same(&format!("{what} boards"), &json!(boards), &step["boards"])?;
    }
    Ok(())
}

#[test]
fn waits_like_python() {
    common::compare("python_lobby.py", 160, |all| {
        check(all).map_err(|e| format!("seed {}: {e}", all["seed"]))
    });
}
