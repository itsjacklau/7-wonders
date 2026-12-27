//! The same networks and the same dice make the same games, ratings and tables as in Python.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rusqlite::Connection;
use serde_json::{json, Value};
use seven_wonders::accounts::{with, User};
use seven_wonders::arena::*;
use seven_wonders::error::{Error, Result};
use seven_wonders::rng::Rng;
use std::path::Path;

mod common;
use common::folder::{rows, Folder};
use common::same;

fn plain(value: Value) -> Value {
    match value {
        Value::Object(all) => {
            let kept = all.into_iter().filter(|(k, _)| k != "played" && k != "sent");
            kept.map(|(k, v)| (k, plain(v))).collect()
        }
        Value::Array(all) => all.into_iter().map(plain).collect(),
        other => other,
    }
}

fn answer(folder: &Path, q: &Value) -> Result<Value> {
    let (op, id) = (q["op"].as_str().unwrap(), &q["id"]);
    let dice = || Rng::new(q["seed"].as_u64().unwrap() as u32);
    match op {
        "play" => return Ok(json!(play_batch(folder, 1, dice())?)),
        "waiting" => return Ok(json!(waiting(folder)?)),
        _ => {}
    }
    let number = q["user"].as_i64().unwrap() + 1;
    let user = User {
        id: number,
        name: String::new(),
        admin: number == 3,
        avatar: Value::Null,
    };
    let name = q["name"].as_str().unwrap();
    let done = |_: ()| Value::Null;
    with(folder, |db| {
        Ok(match op {
            "submit" => {
                let data = STANDARD.decode(q["file"].as_str().unwrap()).unwrap();
                json!(submit(db, folder, &user, name, &data)?)
            }
            "enter" => json!(enter(db, &user, name, &q["prompt"])?.len()),
            "renew" => json!(renew(db, &user, id)?.len()),
            "withdraw" => withdraw(db, folder, &user, id).map(done)?,
            "prompt" => set_prompt(db, &user, id, &q["prompt"]).map(done)?,
            "name_of" => json!(name_of(db, id)?),
            "standings" => standings(db, &user, q["compare"].as_array().unwrap())?,
            "profile" => profile(db, &user, id)?,
            "matches" if id.is_string() => json!([]),
            "matches" => json!(matches(db, 3, id.as_i64())?),
            "replay" => replay(db, id)?,
            "ranked" => json!(ranked_table(db, q["entry"].as_i64().unwrap(), &mut dice())?),
            "abandoned" => count_abandoned(db, &q["room"]).map(done)?,
            "sql" => {
                let db = Connection::open(folder.join("accounts.sqlite"))?;
                for line in q["sql"].as_array().unwrap() {
                    db.execute(line.as_str().unwrap(), [])?;
                }
                Value::Null
            }
            other => panic!("{other}"),
        })
    })
}

fn check(all: &Value) -> std::result::Result<(), String> {
    let folder = Folder::new(&format!("arena-{}", all["seed"]));
    folder.save(&all["start"]);
    for (k, step) in all["steps"].as_array().unwrap().iter().enumerate() {
        let mut q = step[0].clone();
        let ours = match answer(&folder.0, &q) {
            Ok(got) => json!({ "ok": plain(got) }),
            Err(Error::Refused(why)) => json!({ "refused": why }),
            Err(Error::Broken(why)) => return Err(format!("step {k} {}: {why}", q["op"])),
        };
        q["file"] = Value::Null;
        same(&format!("step {k} {q}"), &ours, &step[1])?;
    }
    let db = Connection::open(folder.file()).unwrap();
    for table in all["tables"].as_array().unwrap() {
        let sql = table[0].as_str().unwrap();
        same(sql, &rows(&db, sql), &table[1])?;
    }
    let mut files: Vec<String> = std::fs::read_dir(folder.0.join("networks")).map_or(vec![], |all| {
        all.map(|f| f.unwrap().file_name().into_string().unwrap()).collect()
    });
    files.sort();
    same("files", &json!(files), &all["files"])
}

#[test]
fn rates_networks_like_python() {
    common::compare("python_arena.py", 16, |all| {
        check(all).map_err(|e| format!("seed {}: {e}", all["seed"]))
    });
}
