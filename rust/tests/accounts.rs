//! The same requests about accounts get the same answers as before and leave the same tables. The server can also go
//! on with a file of the Python server that this one replaced.

use rusqlite::Connection;
use serde_json::{json, Value};
use seven_wonders::accounts::{digest, player_name, with, Accounts, Uid, User};
use seven_wonders::error::{Error, Result};
use std::path::Path;

mod common;
use common::folder::{rows, Folder, Pause};
use common::recorded::{each, same};

/// The key of a photo is random.
fn portrait(avatar: &Value) -> Value {
    if avatar.is_string() {
        json!("photo")
    } else {
        avatar.clone()
    }
}

fn shown(user: Option<User>) -> Value {
    user.map_or(
        Value::Null,
        |u| json!({ "id": u.id, "name": u.name, "admin": u.admin, "avatar": portrait(&u.avatar) }),
    )
}

fn pairs<T: serde::Serialize>(all: impl IntoIterator<Item = (i64, T)>) -> Value {
    all.into_iter().map(|(uid, what)| json!([uid, what])).collect()
}

fn answer(a: &Accounts, q: &Value, sessions: &mut Vec<String>) -> Result<Value> {
    let op = q["op"].as_str().unwrap();
    if ["register", "login"].contains(&op) {
        sessions.push(a.sign_in(q)?);
        return Ok(shown(a.identify(sessions.last().unwrap())?));
    }
    let token = &sessions[q["by"].as_u64().unwrap() as usize];
    if op == "logout" {
        a.sign_out(token)?;
        return Ok(Value::Null);
    }
    let Some(user) = a.identify(token)? else {
        return Ok(Value::Null);
    };
    let (text, name) = (|key: &str| q[key].as_str().unwrap(), q["name"].as_str().unwrap());
    let done = |_: ()| Value::Null;
    Ok(match op {
        "identify" => shown(Some(user)),
        "password" => a.change_password(&user, token, q).map(done)?,
        "portrait" => portrait(&a.set_portrait(&user, q)?),
        "rename" => a.rename(&user, &player_name(q)?).map(done)?,
        "links" => {
            a.set_links(&user, &q["links"])?;
            pairs(a.all_links()?)
        }
        "agent" => a.set_agent(&user, q["agent"] == true).map(done)?,
        "agents" => json!([a.agents()?, pairs(a.agent_owners()?)]),
        "account" => a.agent_account(&user, name)?.json(),
        "link" => a.link_agent(&user, q).map(done)?,
        "unlink" => a.unlink_agent(&user, name).map(done)?,
        "prompt" => a.set_agent_prompt(&user, name, &q["prompt"]).map(done)?,
        "seen" => a.seen(token, q["playing"] == true).map(done)?,
        "presence" => {
            let here = a.presence()?;
            json!({ "online": here.online, "playing": here.playing })
        }
        "say" => {
            let guest = Uid::Guest("agent:1".into());
            let who = if q["guest"] == true {
                guest
            } else {
                Uid::Account(user.id)
            };
            a.say(&who, text("channel"), &q["body"]).map(done)?
        }
        "chat" => {
            let limit = q["limit"].as_u64().unwrap() as usize;
            let found = a.chat(&Uid::Account(user.id), text("channel"), limit, q["everything"] == true)?;
            found.iter().map(|m| json!([m["name"], m["body"]])).collect()
        }
        "guest" => a.set_guest(&Uid::Guest("agent:1".into()), name).map(done)?,
        "put" => {
            match q["value"].as_i64() {
                Some(n) => a.put("ranks_since", n)?,
                None => a.put("ranks_since", text("value"))?,
            }
            a.get("ranks_since")?.unwrap()
        }
        "portraits" => {
            let names: Vec<&str> = q["names"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let found = a.portraits(&names)?;
            found
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, a)| (name.clone(), portrait(a)))
                .collect()
        }
        other => panic!("{other}"),
    })
}

fn check(all: &Value) -> std::result::Result<(), String> {
    let folder = Folder::new(&all["seed"].to_string());
    folder.save(&all["start"]);
    let path: &Path = &folder.0;
    let words = |e: Error| format!("{e:?}");
    with(path, |_| Ok(())).map_err(words)?;
    let db = Connection::open(folder.file()).unwrap();
    let pass = digest("AbCdEfGhIjKlMnOpQrStUv-_");
    let sql = "INSERT INTO networks (id, uid, name, digest, agent) VALUES (9, 1, 'Agent', 'agent 9', ?)";
    db.execute(sql, [pass]).unwrap();
    db.execute("INSERT INTO admins VALUES (2)", []).unwrap();
    let (mut sessions, mut pause) = (vec![], Pause::new());
    for (k, step) in all["steps"].as_array().unwrap().iter().enumerate() {
        pause.keep_online(&folder.file());
        let ours = match with(path, |a| answer(a, &step[0], &mut sessions)) {
            Ok(got) => json!({ "ok": got }),
            Err(Error::Refused(why)) => json!({ "refused": why }),
            Err(Error::Broken(why)) => return Err(format!("step {k} {}: {why}", step[0])),
        };
        same(&format!("step {k} {}", step[0]), &ours, &step[1])?;
    }
    for table in all["tables"].as_array().unwrap() {
        let sql = table[0].as_str().unwrap();
        same(sql, &rows(&db, sql), &table[1])?;
    }
    // Go on with Python's file: everyone is still signed in, and their passwords work.
    drop(db);
    folder.save(&all["file"]);
    let tokens = all["sessions"].as_array().unwrap().iter().filter_map(Value::as_str);
    let users = with(path, |a| {
        tokens
            .map(|token| Ok(shown(a.identify(token)?)))
            .collect::<Result<Value>>()
    });
    same("sessions of Python", &users.map_err(words)?, &all["users"])
}

#[test]
fn keeps_accounts_as_before() {
    each("accounts", |all| {
        check(all).map_err(|e| format!("seed {}: {e}", all["seed"]))
    });
}
