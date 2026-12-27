//! The requests of a browser: signing in, the lobby, profiles, chat and everything at a table.

use crate::accounts::{self, player_name, Accounts, Uid, User};
use crate::arena;
use crate::directory::or;
use crate::error::{allow, check, refuse, Result};
use crate::lobby::{list, people, text, update};
use crate::ratings::truthy;
use crate::rooms::{make_folder, read_json, room_code, Person, Server};
use caseless::default_case_fold_str as fold;
use serde_json::{json, Value};

/// Goes up together with `web/js/app.js` when the browser protocol changes.
const CLIENT_PROTOCOL: u64 = 2;
/// The requests that are answered with the lobby.
const LISTING: [&str; 10] = [
    "directory",
    "login",
    "register",
    "profile",
    "password",
    "close",
    "reopen",
    "ranks",
    "delete",
    "restore",
];

/// What came of a request about an account.
enum Step {
    Done(Value),
    /// It is about a room, and this is who asks.
    Room(Person),
}

impl Server {
    /// Answer one request. `token` is the session of the browser. `_cookie` in the answer is a new one.
    pub fn api(&self, q: &Value, token: &str) -> Result<Value> {
        make_folder(&self.config.data)?;
        let op = q["op"].as_str().unwrap_or_default();
        // Browsers from before the side picker read the selected side while they draw a new lobby, when it can still
        // be missing. Stop before saving a room.
        let old_form = op == "create" && q.get("as").is_some() && q.get("expert").is_none();
        if old_form || or(q, "clientProtocol", json!(CLIENT_PROTOCOL)) != CLIENT_PROTOCOL {
            return Ok(json!({ "error": "The game was updated. Refresh this tab to continue.", "refresh": true }));
        }
        let mut token = token.to_string();
        if ["register", "login", "logout"].contains(&op) {
            let fresh = accounts::with(&self.config.data, |db| {
                let fresh = if op == "logout" { None } else { Some(db.sign_in(q)?) };
                db.sign_out(&token)?;
                Ok(fresh)
            })?;
            self.accounts_changed(); // a new account can be an agent
            match fresh {
                Some(fresh) => token = fresh,
                None => return Ok(json!({ "signedOut": true, "_cookie": "" })),
            }
        }
        // The first changes a name at every table and the second removes files that others read.
        if op == "profile" {
            let _rooms = self.alone();
            return self.signed_in(q, op, &token);
        }
        let _rooms = self.shared();
        self.signed_in(q, op, &token)
    }

    /// Answer a request that needs an account.
    fn signed_in(&self, q: &Value, op: &str, token: &str) -> Result<Value> {
        let person = match accounts::with(&self.config.data, |db| self.with_account(db, q, op, token))? {
            Step::Done(answer) => return Ok(answer),
            Step::Room(person) => person,
        };
        let new = op == "create" || op == "practice";
        if new || op == "branch" {
            let who = format!("rooms {}", text(Some(&person.id.json())));
            self.throttle(&who, 40, "You opened a lot of games. Try again in ten minutes.")?;
        }
        if op == "branch" {
            return self.play_from(q, &person);
        }
        let code = if new { self.new_code() } else { room_code(q) };
        let mut q = q.clone();
        q["code"] = json!(code);
        self.only_table(&code, || self.room_action(&q, &person))
    }

    fn with_account(&self, db: &Accounts, q: &Value, op: &str, token: &str) -> Result<Step> {
        let Some(mut user) = db.identify(token)? else {
            return Ok(Step::Done(json!({ "signedOut": true })));
        };
        // Pages from an older version also reload, so screens match the rules.
        if truthy(&q["as"]) && (q["as"] != user.name || q["build"] != self.config.build) {
            return Ok(Step::Done(json!({ "accountChanged": true })));
        }
        let at_table = ["sync", "pick", "undo", "chat"].contains(&op);
        db.seen(token, at_table && q["playing"] == true)?;
        // Others cannot write to the accounts until this is saved.
        db.commit()?;
        match op {
            "profile" => {
                self.save_profile(q, &user, db)?;
                db.commit()?;
                self.accounts_changed();
                user = db.identify(token)?.ok_or_else(|| "signed out meanwhile".to_string())?;
            }
            "password" => db.change_password(&user, token, q)?,
            "close" => self.close_room(q, &user)?,
            "reopen" => self.reopen_room(q, &user)?,
            "ranks" => {
                check(user.admin, "Only an admin can reset the leaderboard.")?;
                db.put("ranks_since", if q["undo"] == true { 0 } else { self.now() as i64 })?;
            }
            "delete" | "restore" => self.manage_room(q, &user)?,
            _ => {}
        }
        if LISTING.contains(&op) {
            db.commit()?;
            return self.lobby(db, q, op, token, &user).map(Step::Done);
        }
        let me = Person::from(&user);
        Ok(Step::Done(match op {
            "portraits" => {
                let names: Option<Vec<&str>> = list(&q["names"]).iter().map(Value::as_str).collect();
                let names = names.filter(|names| q["names"].is_array() && names.len() <= 7);
                allow(names.is_some())?;
                json!({ "portraits": db.portraits(&names.unwrap_or_default())? })
            }
            "arena" | "withdraw" | "network" | "match" => self.arena_request(db, q, op, &user)?,
            "agent_account" | "agent_prompt" | "link_agent" | "unlink_agent" => self.about_agent(db, q, op, &user)?,
            "agent" => {
                let word = match q.get("id") {
                    Some(id) => arena::renew(db, &user, id)?,
                    None => arena::enter(db, &user, &text(q.get("name")), &q["prompt"])?,
                };
                db.commit()?;
                json!({ "pass": word, "arena": arena::standings(db, &user, &[])? })
            }
            "played" => json!({ "played": self.played_lately(&user)? }),
            "chat" => self.chat(db, q, &user, &me)?,
            _ => return Ok(Step::Room(me)),
        }))
    }

    /// The lobby, or that nothing in it changed.
    fn lobby(&self, db: &Accounts, q: &Value, op: &str, token: &str, user: &User) -> Result<Value> {
        let (since, social, stats) = (db.ranks_since()?, self.social()?, db.presence()?);
        let agent = social.agents.contains(&user.id);
        let owners: Vec<_> = social.owners.iter().collect();
        // Empty rooms can age out without a save. Look at them again at least every 30 seconds.
        let version = self.version_of(json!([
            [user.id, user.name, user.admin, user.avatar],
            since,
            social.links.iter().collect::<Vec<_>>(),
            social.agents,
            owners,
            (self.now() / 30.0) as i64,
        ]));
        if op == "directory" && q["directoryVersion"] == version {
            return Ok(json!({ "unchanged": true, "online": stats.online, "playing": stats.playing }));
        }
        let mut result = self.directory(user, stats, since)?;
        let me = Person::from(user);
        let more = json!({
            "directoryVersion": version, "expert_bot": self.may_use_expert(&me),
            "coach": Server::named_in(&self.config.coach, &me), "avatar": user.avatar,
            "links": social.links_of(&json!(user.id)), "agent": agent, "agents": db.agents_of(user)?,
        });
        update(&mut result, more);
        if op == "login" || op == "register" {
            result["_cookie"] = json!(token);
        }
        Ok(result)
    }

    fn chat(&self, db: &Accounts, q: &Value, user: &User, me: &Person) -> Result<Value> {
        let mut channel = text(q.get("code"));
        if !channel.is_empty() {
            channel = self.chat_channel(&channel, me, q["team"] == true)?;
        }
        let uid = Uid::Account(user.id);
        if !q["message"].is_null() {
            let who = format!("chat {}", user.id);
            self.throttle(&who, 100, "You sent a lot of messages. Try again in a few minutes.")?;
            db.say(&uid, &channel, &q["message"])?;
        }
        let everything = self.owns_server(user);
        let limit = match () {
            _ if q["latest"] == true => 1,
            _ if everything && channel.is_empty() => 500,
            _ => 60,
        };
        Ok(json!({ "messages": db.chat(&uid, &channel, limit, everything)?, "everything": everything }))
    }

    /// Show how all networks do, one of them, or a game they played. Or withdraw one.
    fn arena_request(&self, db: &Accounts, q: &Value, op: &str, user: &User) -> Result<Value> {
        match op {
            "network" => return Ok(json!({ "network": arena::profile(db, user, &q["id"])? })),
            "match" => return Ok(json!({ "review": arena::replay(db, &q["id"])? })),
            "withdraw" => {
                arena::withdraw(db, &self.config.data, user, &q["id"])?;
                db.commit()?;
            }
            _ => {}
        }
        Ok(json!({ "arena": arena::standings(db, user, list(&q["compare"]))? }))
    }

    /// Read or change what everyone can read about an agent: whom it plays for and its prompt. `id` is one in the
    /// arena, `name` an account.
    fn about_agent(&self, db: &Accounts, q: &Value, op: &str, user: &User) -> Result<Value> {
        let name = text(q.get("name"));
        match op {
            "agent_prompt" if q.get("id").is_some() => {
                arena::set_prompt(db, user, &q["id"], &q["prompt"])?;
                db.commit()?;
                return Ok(json!({ "arena": arena::standings(db, user, &[])? }));
            }
            "agent_prompt" => db.set_agent_prompt(user, &name, &q["prompt"])?,
            "link_agent" => {
                let who = format!("link {}", user.id);
                self.throttle(&who, 10, "Too many sign-in attempts. Try again in ten minutes.")?;
                db.link_agent(user, q)?;
            }
            "unlink_agent" => db.unlink_agent(user, &name)?,
            _ => {}
        }
        if op != "agent_account" {
            db.commit()?;
            self.accounts_changed();
        }
        Ok(json!({ "account": db.agent_account(user, &name)?.json() }))
    }

    pub fn has_account(&self, token: &str) -> Result<bool> {
        accounts::with(&self.config.data, |db| Ok(db.identify(token)?.is_some()))
    }

    /// Someone sends a network file to the arena.
    pub fn receive_network(&self, token: &str, name: &str, data: &[u8]) -> Result<Value> {
        accounts::with(&self.config.data, |db| {
            let Some(user) = db.identify(token)? else {
                return Ok(json!({ "signedOut": true }));
            };
            let number = arena::submit(db, &self.config.data, &user, name, data)?;
            db.commit()?;
            self.ring_referee();
            Ok(json!({ "sent": number, "arena": arena::standings(db, &user, &[])? }))
        })
    }

    /// A new name or portrait also replaces the old one at every table and in finished games.
    ///
    /// Call it with every room to yourself.
    fn save_profile(&self, q: &Value, user: &User, db: &Accounts) -> Result<()> {
        let (name, me) = (player_name(q)?, Person::from(user));
        let mut mine = vec![];
        for (code, room) in self.every_room()? {
            let results = || list(&room["results"]).iter().map(|r| list(&r["scores"]));
            let seated = people(&room).iter().any(|p| me.is(p));
            if !seated && !results().flatten().any(|p| me.is(p)) {
                continue;
            }
            // A finished game knows its players by name, so two of them can never have the same one.
            let mut rivals: Vec<&Value> = results()
                .filter(|scores| scores.iter().any(|p| me.is(p)))
                .flatten()
                .collect();
            if seated && room["phase"] != "closed" {
                rivals.extend(people(&room));
            }
            let same = |p: &&Value| !me.is(p) && fold(p["name"].as_str().unwrap_or("")) == fold(&name);
            if name != user.name && rivals.iter().any(same) {
                return refuse(format!("Someone in room {code} already uses that name."));
            }
            mine.push((code, room));
        }
        db.rename(user, &name)?;
        let avatar = db.set_portrait(user, q)?;
        if let Some(links) = q.get("links") {
            db.set_links(user, links)?; // programs written before the links existed leave them out
        }
        if let Some(agent) = q["agent"].as_bool() {
            db.set_agent(user, agent)?;
        }
        if name == user.name && avatar == user.avatar {
            return Ok(());
        }
        self.forget_changes();
        let rename = |p: &mut Value| update(p, json!({ "name": name, "avatar": avatar }));
        for (code, room) in mine {
            let mut room = (*room).clone(); // the others keep the original
            for result in room
                .get_mut("results")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                let path = self.review_path(&format!("{code}-{}", result["round"]));
                let own = result["scores"]
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                    .filter(|p| me.is(p));
                for score in own {
                    if path.is_file() {
                        let mut saved = read_json(&path)?;
                        for k in 0..list(&saved["players"]).len() {
                            if saved["players"][k]["name"] == score["name"] {
                                rename(&mut saved["players"][k]);
                                saved["cities"][k]["name"] = json!(name);
                            }
                        }
                        std::fs::write(&path, saved.to_string())?;
                    }
                    rename(score);
                }
            }
            for p in room["players"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .filter(|p| me.is(p))
            {
                rename(p);
            }
            self.store_room(&code, &mut room)?;
            self.forget_table(&code);
        }
        Ok(())
    }
}
