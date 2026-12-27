//! AI agents get the same answers as in Python: what they see, what they can do and why something does not work.

use serde_json::{json, Value};
use seven_wonders::agents::{respond, Sent};
use seven_wonders::error::Error;
use seven_wonders::rng::Rng;
use seven_wonders::rooms::{guarded, Config, Server};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod common;
use common::folder::Folder;
use common::same;

/// Without what is secret or compared elsewhere.
fn plain(mut answer: Value) -> Value {
    if let Some(all) = answer.as_object_mut() {
        for key in ["pass", "arena", "_cookie", "directoryVersion"] {
            all.shift_remove(key);
        }
    }
    answer
}

#[test]
fn agents_get_the_same_answers_as_in_python() {
    common::compare("python_agents.py", 16, |game| {
        let folder = Folder::new(&format!("agents-{}", game["seed"]));
        let now = Arc::new(Mutex::new(game["start"].as_f64().unwrap()));
        let word = |k: usize| game["settings"][k].as_str().unwrap().to_string();
        let config = Config {
            data: folder.0.clone(),
            expert_bot: word(0),
            coach: word(1),
            owner: word(2),
            build: "test".into(),
            program: PathBuf::new(),
        };
        let (clock, dice) = (now.clone(), Rng::new(game["seed"].as_u64().unwrap() as u32));
        let server = Server::with_world(config, Box::new(move || *clock.lock().unwrap()), Some(dice));
        let (mut token, mut pass, mut turns) = (String::new(), String::new(), HashMap::new());
        // Each server has its own pass, which gives the key of a ranked game.
        let mut keys: HashMap<String, Value> = HashMap::new();
        for (k, step) in game["steps"].as_array().unwrap().iter().enumerate() {
            *now.lock().unwrap() = step["now"].as_f64().unwrap();
            let (path, mut q) = (step["path"].as_str().unwrap(), step["q"].clone());
            let what = format!("game {} step {k} {path} {q}", game["seed"]);
            if path == "api" {
                let answer = match guarded(|| server.api(&q, &token)) {
                    Err(Error::Refused(why)) => json!({ "refused": why }),
                    other => other.map_err(|e| format!("{what}: {e:?}"))?,
                };
                let text = |key: &str| answer[key].as_str().map(str::to_string);
                token = text("_cookie").unwrap_or(token);
                pass = text("pass").unwrap_or(pass);
                same(&what, &plain(answer), &step["answer"])?;
                continue;
            }
            let key = q["key"].as_str().unwrap_or_default().to_string();
            if let Some(own) = keys.get(&key) {
                q["key"] = own.clone();
            }
            if q["turn"] == "now" {
                q["turn"] = json!(turns.get(&key).map_or("?", String::as_str));
            }
            if q["pass"] == "own" {
                q["pass"] = json!(pass);
            }
            if !step["tool"].is_null() {
                let params = json!({ "name": step["tool"], "arguments": q });
                q = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": params });
            }
            let body = q.to_string().into_bytes();
            let sent = if step["get"] == true {
                Sent::Query(q)
            } else {
                Sent::Body(&body)
            };
            let (status, body, kind) = respond(&server, path, sent, "10.0.0.9", "http://here");
            let mut answer = if body.is_empty() || kind == "text/markdown" {
                json!(body)
            } else {
                serde_json::from_str(&body).unwrap()
            };
            if !step["tool"].is_null() && answer["result"].get("isError").is_none() {
                let text = answer["result"]["content"][0]["text"].as_str().map(str::to_string);
                if let Some(text) = text {
                    answer["result"]["content"] = serde_json::from_str(&text).unwrap();
                }
            }
            let tool = answer
                .pointer_mut("/result/content")
                .filter(|v| v.is_object())
                .is_some();
            let inside = if tool {
                &mut answer["result"]["content"]
            } else {
                &mut answer
            };
            let theirs = if tool {
                &step["answer"]["result"]["content"]["key"]
            } else {
                &step["answer"]["key"]
            };
            if let Some(theirs) = theirs
                .as_str()
                .filter(|key| key[..5] == inside["key"].as_str().unwrap_or("?????")[..5])
            {
                keys.insert(theirs.into(), inside["key"].take());
                inside["key"] = json!(theirs);
            }
            if let Some(turn) = inside.as_object_mut().and_then(|all| all.shift_remove("turn")) {
                let key = inside["key"].as_str().map_or(key, str::to_string);
                turns.insert(key, turn.as_str().unwrap().to_string());
            }
            same(
                &what,
                &json!([status, answer]),
                &json!([step["status"], step["answer"]]),
            )?;
        }
        Ok(())
    });
}
