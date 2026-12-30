//! The same requests at the same moments get the same answers and leave the same files as before.

use rusqlite::Connection;
use serde_json::{json, Value};
use seven_wonders::accounts::Uid;
use seven_wonders::error::{Error, Result};
use seven_wonders::rng::Rng;
use seven_wonders::rooms::{guarded, room_code, Config, Person, Server};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod common;
use common::folder::{Folder, Pause};
use common::recorded::{each, same};

const NAMES: u64 = 5;
const START: f64 = 1_800_000_000.0;

/// Without what the clock of the computer or real chance decides.
fn plain(value: Value) -> Value {
    match value {
        Value::Object(all) => {
            let kept = all
                .into_iter()
                .filter(|(k, _)| !["pass", "sent", "played_at"].contains(&k.as_str()))
                // A room that this request changed has the real time, before the clock of the test.
                .filter(|(k, v)| k != "active" || !v.as_f64().is_some_and(|t| (1e9..START).contains(&t)));
            kept.map(|(k, v)| (k, plain(v))).collect()
        }
        Value::Array(all) => all.into_iter().map(plain).collect(),
        other => other,
    }
}

struct World {
    folder: PathBuf,
    settings: Value,
    now: Arc<Mutex<f64>>,
    server: Server,
    tokens: HashMap<u64, String>,
    versions: HashMap<u64, Value>,
    times: HashMap<PathBuf, SystemTime>,
}

fn started(folder: &Path, settings: &Value, now: &Arc<Mutex<f64>>, dice: Rng) -> Server {
    let word = |k: usize| settings[k].as_str().unwrap().to_string();
    let config = Config {
        data: folder.into(),
        expert_bot: word(0),
        coach: word(1),
        owner: word(2),
        build: "test".into(),
        program: PathBuf::new(),
    };
    let clock = now.clone();
    Server::with_world(config, Box::new(move || *clock.lock().unwrap()), Some(dice))
}

impl World {
    /// A move at step "now" fits any deal: it is on the turn that the table is at, and one of the moves there.
    fn on_this_turn(&mut self, by: u64, q: &Value) -> Result<Value> {
        let mut q = q.clone();
        if q["step"] == "now" {
            let view = self.ask(by, &json!({ "op": "sync", "code": q["code"], "version": null }))?;
            q["step"] = view["step"].clone();
            if let (Some(k), Some(moves)) = (q["index"].as_u64(), view["actions"].as_array()) {
                q["index"] = json!(k % moves.len().max(1) as u64);
            }
        }
        Ok(q)
    }

    fn ask(&mut self, by: u64, q: &Value) -> Result<Value> {
        let q = &self.on_this_turn(by, q)?;
        let token = self.tokens.get(&by).cloned().unwrap_or_default();
        let op = q["op"].as_str().unwrap();
        match op {
            "tick" => {
                self.server.close_empty_rooms()?;
                self.server.erase_old_rooms()?;
            }
            "think" => self.server.think_everywhere()?,
            "restart" => {
                let dice = self.server.dice().unwrap();
                self.server = started(&self.folder, &self.settings, &self.now, dice);
            }
            "admin" => {
                let db = Connection::open(self.folder.join("accounts.sqlite")).unwrap();
                db.execute("INSERT OR IGNORE INTO admins VALUES (?)", [q["id"].as_i64()])
                    .unwrap();
            }
            _ if by >= NAMES => {
                let user = Person {
                    id: Uid::Guest(format!("guest{by}")),
                    name: format!("Guest {by}"),
                    avatar: json!(by),
                    admin: false,
                    agent: true,
                    entry: None,
                    rivals: vec![],
                };
                let new = op == "create" || op == "practice";
                let code = if new { self.server.new_code() } else { room_code(q) };
                let mut q = q.clone();
                q["code"] = json!(code);
                let _rooms = self.server.shared();
                return self.server.only_table(&code, || self.server.room_action(&q, &user));
            }
            _ => {
                let mut q = q.clone();
                if op == "directory" {
                    q["directoryVersion"] = self.versions.get(&by).cloned().unwrap_or_default();
                }
                let mut answer = guarded(|| self.server.api(&q, &token))?;
                let all = answer.as_object_mut().unwrap();
                if let Some(cookie) = all.shift_remove("_cookie") {
                    self.tokens.insert(by, cookie.as_str().unwrap().into());
                }
                if let Some(version) = all.shift_remove("directoryVersion") {
                    self.versions.insert(by, version);
                }
                return Ok(answer);
            }
        }
        Ok(Value::Null)
    }

    /// Every saved file that is new, different or gone. Its time is that of the clock.
    fn changed(&mut self) -> Value {
        let now = UNIX_EPOCH + Duration::from_secs_f64(*self.now.lock().unwrap());
        let (mut found, mut times) = (json!({}), HashMap::new());
        for folder in [self.folder.clone(), self.folder.join("reviews")] {
            for file in fs::read_dir(folder).into_iter().flatten() {
                let path = file.unwrap().path();
                if path.extension().is_none_or(|e| e != "json") {
                    continue;
                }
                let mut time = fs::metadata(&path).unwrap().modified().unwrap();
                if self.times.get(&path) != Some(&time) {
                    fs::File::options()
                        .write(true)
                        .open(&path)
                        .unwrap()
                        .set_modified(now)
                        .unwrap();
                    time = fs::metadata(&path).unwrap().modified().unwrap();
                    found[self.short(&path)] = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                }
                times.insert(path, time);
            }
        }
        for path in self.times.keys().filter(|path| !times.contains_key(*path)) {
            found[self.short(path)] = Value::Null;
        }
        self.times = times;
        found
    }

    fn short(&self, path: &Path) -> String {
        path.strip_prefix(&self.folder).unwrap().to_str().unwrap().into()
    }
}

#[test]
fn everyone_gets_the_same_answers_as_before() {
    each("rooms", |game| {
        let folder = Folder::new(&format!("rooms-{}", game["seed"]));
        let now = Arc::new(Mutex::new(game["start"].as_f64().unwrap()));
        let dice = Rng::new(game["seed"].as_u64().unwrap() as u32);
        let mut world = World {
            folder: folder.0.clone(),
            settings: game["settings"].clone(),
            server: started(&folder.0, &game["settings"], &now, dice),
            now,
            tokens: HashMap::new(),
            versions: HashMap::new(),
            times: HashMap::new(),
        };
        let mut pause = Pause::new();
        for (k, step) in game["steps"].as_array().unwrap().iter().enumerate() {
            pause.keep_online(&folder.file());
            *world.now.lock().unwrap() = step["now"].as_f64().unwrap();
            let answer = match world.ask(step["by"].as_u64().unwrap(), &step["q"]) {
                Ok(answer) => answer,
                Err(Error::Refused(why)) => json!({ "refused": why }),
                Err(Error::Broken(_)) => json!({ "broken": true }),
            };
            let what = format!("game {} step {k} by {} {}", game["seed"], step["by"], step["q"]);
            same(&what, &plain(answer), &step["answer"])?;
            same(&format!("{what} files"), &world.changed(), &step["files"])?;
        }
        Ok(())
    });
}
