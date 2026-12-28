//! What the server answers to browsers.

#[path = "../common/mod.rs"]
mod common;

mod admins;
mod crowd;
mod lobby;
mod pages;
mod play;
mod practice;
mod security;
mod settings;
mod teams;
mod watch;

use common::site::Family;
use serde_json::{json, Value};
use seven_wonders::error::Result;
use seven_wonders::rooms::{Config, Server};
use std::ops::Deref;

/// A server and the code of the room that the test is about, which every request names.
struct Home {
    family: Family,
    code: String,
}

impl Deref for Home {
    type Target = Family;

    fn deref(&self) -> &Family {
        &self.family
    }
}

/// `object` with the fields of `more`.
fn with(mut object: Value, more: Value) -> Value {
    let all = more.as_object().expect("an object").clone();
    object.as_object_mut().expect("an object").extend(all);
    object
}

impl Home {
    fn new() -> Home {
        Home::of(Family::new())
    }

    fn of(family: Family) -> Home {
        Home {
            family,
            code: String::new(),
        }
    }

    fn send(&self, op: &str, who: &str, q: Value) -> Value {
        self.family.send(op, who, with(json!({ "code": self.code }), q))
    }

    /// Why the server refuses this.
    fn refused(&self, op: &str, who: &str, q: Value) -> String {
        let answer = self.send(op, who, q);
        answer["error"]
            .as_str()
            .unwrap_or_else(|| panic!("{op}: {answer}"))
            .into()
    }

    /// Something that must work.
    fn done(&self, op: &str, who: &str, q: Value) -> Value {
        let answer = self.send(op, who, q);
        let fine = answer.get("error").is_none() && answer.get("signedOut").is_none();
        assert!(fine, "{op}: {answer}");
        answer
    }

    /// Open a room, or a practice game, that the next requests are about.
    fn open(&mut self, op: &str, who: &str, q: Value) -> Value {
        let room = self.done(op, who, q);
        self.code = room["code"].as_str().expect("a code").into();
        room
    }

    fn people<const N: usize>(&self, names: [&str; N]) -> [String; N] {
        names.map(|name| self.register(name))
    }

    /// Three people who have just started a game. The first one is the host.
    fn three(options: Value) -> (Home, [String; 3], Value) {
        let mut home = Home::new();
        let keys = home.people(["Host", "Guest", "Third"]);
        home.open("create", &keys[0], with(json!({ "mode": "random" }), options));
        for key in &keys[1..] {
            home.done("join", key, json!({}));
            home.done("ready", key, json!({ "ready": true }));
        }
        let view = home.done("start", &keys[0], json!({}));
        (home, keys, view)
    }

    /// One person and two bots in a game.
    fn with_bots(&mut self, host: &str, options: Value) -> Value {
        self.open("create", host, options);
        self.done("bot", host, json!({}));
        self.done("bot", host, json!({}));
        self.done("start", host, json!({}))
    }

    /// Take the first choice.
    fn pick(&self, who: &str) -> Value {
        let view = self.done("sync", who, json!({}));
        self.done("pick", who, turn(&view, 0))
    }

    /// Take the first choice until the game is over. Nobody else has to choose.
    fn finish(&self, who: &str, mut view: Value) -> Value {
        while view["phase"] == "playing" {
            assert!(view["step"].as_u64().unwrap() < 90);
            view = self.done("pick", who, turn(&view, 0));
        }
        assert_eq!(view["phase"], "finished");
        view
    }

    /// This server started again, perhaps with other settings. It takes requests with [`ask`].
    fn restarted(&self, change: impl FnOnce(&mut Config)) -> Server {
        let was = &self.server.config;
        let mut config = Config {
            data: was.data.clone(),
            expert_bot: was.expert_bot.clone(),
            coach: was.coach.clone(),
            owner: was.owner.clone(),
            build: was.build.clone(),
            program: was.program.clone(),
        };
        change(&mut config);
        let ahead = self.ahead.clone();
        let clock = move || seven_wonders::accounts::now() + *ahead.lock().unwrap();
        Server::with_world(config, Box::new(clock), None)
    }

    /// Two pages stay open for so long that everyone else counts as away.
    fn only_these_stay(&self, here: [&str; 2]) {
        for _ in 0..2 {
            self.wait(100.0);
            for who in here {
                self.done("sync", who, json!({ "version": 0 }));
            }
        }
    }

    fn lobby(&self, who: &str) -> Value {
        self.done("directory", who, json!({}))
    }

    fn room(&self) -> Value {
        self.saved(&self.code)
    }

    /// Change the save, as an older version could have left it.
    fn rewrite(&self, change: impl FnOnce(&mut Value)) {
        let mut room = self.room();
        change(&mut room);
        self.put_back(&room);
    }

    fn put_back(&self, room: &Value) {
        let path = self.folder.0.join(format!("{}.json", self.code));
        std::fs::write(path, room.to_string()).unwrap();
        self.server.forget_table(&self.code);
    }
}

/// A request from this browser to a server without a web address.
fn ask(server: &Server, op: &str, who: &str, q: Value) -> Result<Value> {
    let token = who.split_once('=').expect("a cookie").1;
    server.api(&with(q, json!({ "op": op })), token)
}

/// A choice in the turn that `view` shows.
fn turn(view: &Value, index: usize) -> Value {
    json!({ "round": view["round"], "step": view["step"], "index": index })
}

fn list(v: &Value) -> &[Value] {
    v.as_array().unwrap_or_else(|| panic!("no list: {v}"))
}

/// One field of every item.
fn each(all: &Value, key: &str) -> Value {
    list(all).iter().map(|one| one[key].clone()).collect()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object()
        .unwrap_or_else(|| panic!("no object: {v}"))
        .keys()
        .cloned()
        .collect()
}

fn has(v: &Value, word: &str) -> bool {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).contains(word)
}

/// What an admin sends to delete or restore this room of the lobby.
fn consent(room: &Value) -> Value {
    json!({ "confirm": "DELETE", "created": room["created"], "version": room["manage"]["version"] })
}
