//! What people do in a room, and what their pages show of it.

use crate::accounts::{self, digest, same_secret, Uid};
use crate::arena;
use crate::directory::{or, ANOTHER_TRY};
use crate::error::{allow, check, refuse, Result};
use crate::lobby::*;
use crate::ratings::{is_ranked, keep_rules, mode_of, places, ranked_mode, truthy};
use crate::review::{habits, hints};
use crate::rng::Rng;
use crate::room::Room;
use crate::rooms::{
    is_code, lock, make_folder, membership, read_json, room_code, write_save, Person, Server, AWAY, NO_ROOM, PING_PAUSE,
};
use crate::table::{automatic, deserted, past_points, round, Table};
use caseless::default_case_fold_str as fold;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::process::Stdio;

/// Choices before their average says something.
const JUDGED: usize = 10;
const REACTIONS: [&str; 6] = ["👏", "🔥", "😮", "😂", "🤝", "🏆"];
const STRATEGIES: [&str; 8] = [
    "random", "greedy", "adaptive", "neural", "search", "warlord", "merchant", "scholar",
];
const GAME_NOT_KEPT: &str = "Only the replay of this game was kept, so its turns cannot be played again.";
const HOST_ONLY: [&str; 8] = [
    "bot", "remove", "shuffle", "up", "strategy", "settings", "start", "rematch",
];
const WAITING_ONLY: [&str; 9] = [
    "bot", "remove", "shuffle", "up", "strategy", "settings", "start", "seat", "ready",
];
const BEFORE_DRAFT: [&str; 4] = ["bot", "settings", "start", "ready"];

/// The network has never seen the house rules, and practice moves no rating.
fn judges_choices(room: &Value) -> bool {
    !["solo", "agents_only", "variants", "teams"]
        .iter()
        .any(|key| truthy(&room[key]))
}

fn is(room: &Value, phases: &[&str]) -> bool {
    phases.iter().any(|phase| room["phase"] == *phase)
}

/// The side of a player before they choose one.
fn open_side(room: &Value) -> Value {
    if room["sides"] == "free" {
        Value::Null
    } else {
        room["sides"].clone()
    }
}

fn remove_key(v: &mut Value, key: &str) -> Option<Value> {
    v.as_object_mut().expect("an object").shift_remove(key)
}

fn no_choices() -> Map<String, Value> {
    Map::new()
}

/// The choices that wait for the last player.
fn pending(room: &Value) -> Map<String, Value> {
    room["pending"].as_object().cloned().unwrap_or_else(no_choices)
}

fn record_result(room: &mut Value, table: &Table, now: f64) {
    let game = &table.game;
    let score = |(i, p): (usize, &Value)| {
        let city = &game.players[i];
        let breakdown = table.breakdown(i);
        let mut score = json!({
            "name": p["name"],
            // Only accounts are ranked.
            "uid": if truthy(&p["agent"]) { &Value::Null } else { &p["uid"] },
            "vp": breakdown["total"], "wonder": city.wonder.name, "side": city.wonder.side, "breakdown": breakdown,
            "science": table.science(i), "debt": city.debt, "edifice_debt": city.edifice_debt.iter().sum::<i32>(),
            "avatar": or(p, "avatar", json!(i)), "coins": city.coins,
        });
        for key in ["strategy", "network"] {
            if let Some(value) = p.get(key).filter(|_| truthy(&p["bot"])) {
                score[key] = value.clone();
            }
        }
        if game.teams {
            score["team"] = json!(i / 2);
        }
        let gaps: Vec<f64> = list(&room["judged"][i.to_string()])
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        if gaps.len() >= JUDGED {
            score["gap"] = json!(round(crate::expert::sum(gaps.iter().copied()) / gaps.len() as f64, 3));
        }
        score
    };
    let mut scores: Vec<Value> = people(room).iter().enumerate().map(score).collect();
    remove_key(room, "judged");
    let number = |p: &Value, key: &str| p[key].as_i64().unwrap_or(0);
    scores.sort_by_key(|p| (-number(p, "vp"), -number(p, "coins")));
    let order = places(&scores);
    for (score, place) in scores.iter_mut().zip(&order) {
        score["won"] = json!(if game.variants.siege {
            game.variants.walls > 0
        } else {
            *place == 1
        });
    }
    if game.teams {
        let mut placed: Vec<(usize, Value)> = order.into_iter().zip(scores).collect();
        placed.sort_by_key(|(place, p)| (*place, number(p, "team")));
        scores = placed.into_iter().map(|p| p.1).collect();
    }
    let player = |(i, p): (usize, &Value)| json!({ "name": p["name"], "avatar": or(p, "avatar", json!(i)) });
    let review = table.review(people(room).iter().enumerate().map(player).collect());
    let mut result = json!({
        "scores": scores, "ended": now as i64, "round": room["round"], "review": true,
        "expansions": list(&room["expansions"])[1..], "variants": or(room, "variants", json!([])),
    });
    if is_ranked(room) {
        result["mode"] = json!(ranked_mode(room));
    } else {
        result["unranked"] = json!(true);
    }
    room["_review"] = review;
    if room.get("results").is_none() {
        room["results"] = json!([]);
    }
    room["results"].as_array_mut().expect("results").push(result);
}

/// The games of this room whose report this person can open. A siege has no rival to compare with.
fn reports(room: &Value, user: &Person) -> Vec<Value> {
    let can = |r: &&Value| {
        let siege = list(&r["variants"]).iter().any(|v| v == "siege");
        truthy(&r["review"]) && !siege && list(&r["scores"]).iter().any(|p| user.is(p))
    };
    list(&room["results"])
        .iter()
        .filter(can)
        .map(|r| r["round"].clone())
        .collect()
}

fn round_of(q: &Value, room: &Value) -> Value {
    or(q, "round", room["round"].clone())
}

/// One request at a table: what was asked, by whom, and the room it changes.
struct Turn<'a> {
    q: &'a Value,
    user: &'a Person,
    code: &'a str,
    room: Value,
    seat: usize,
    now: f64,
}

impl Turn<'_> {
    fn people(&self) -> &[Value] {
        people(&self.room)
    }

    fn me(&mut self) -> &mut Value {
        &mut self.room["players"][self.seat]
    }

    /// The seat the host pointed at. Its name must match, because seats can move meanwhile.
    fn named_seat(&self, first: usize) -> Result<usize> {
        let seat = self.q["seat"]
            .as_u64()
            .map(|j| j as usize)
            .filter(|j| (first..self.people().len()).contains(j));
        let seat = seat.filter(|j| self.people()[*j]["name"] == self.q["name"]);
        seat.map_or_else(|| allow(false).map(|_| 0), Ok)
    }

    fn react(&mut self) -> Result<()> {
        allow(is(&self.room, &["playing", "finished"]))?;
        allow(REACTIONS.iter().any(|s| self.q["symbol"] == *s))?;
        let time = |r: &Value| r["time"].as_f64().unwrap_or(0.0);
        let mut recent = list(&self.room["reactions"]).to_vec();
        recent.retain(|r| time(r) > self.now - 4.0);
        let own = |r: &Value| r["seat"] == self.seat;
        check(
            !recent.iter().any(|r| own(r) && time(r) > self.now - 1.5),
            "Give it a moment before reacting again.",
        )?;
        recent.retain(|r| !own(r));
        recent.push(json!({ "seat": self.seat, "symbol": self.q["symbol"], "time": self.now }));
        self.room["reactions"] = json!(recent);
        Ok(())
    }

    fn shuffle(&mut self, dice: &mut Rng) -> Result<()> {
        allow(self.people().len() > 2 && !truthy(&self.room["deal"]))?;
        let before = self.people().to_vec();
        shuffle_seats(&mut self.room, dice);
        if self.people() == before {
            people_mut(&mut self.room)[1..].rotate_left(1);
        }
        Ok(())
    }

    /// Partners sit side by side, so this is how a host makes the teams.
    fn move_up(&mut self) -> Result<()> {
        allow(!truthy(&self.room["deal"]))?;
        let seat = self.named_seat(2)?;
        people_mut(&mut self.room).swap(seat - 1, seat);
        update(&mut self.room, json!({ "reactions": [], "pings": {} }));
        Ok(())
    }

    fn change_settings(&mut self, dice: &mut Rng) -> Result<()> {
        keep_rules(&mut self.room);
        change_options(&mut self.room, &room_options(self.q)?, dice)?;
        if truthy(&self.q["password"]) || self.q["unlock"] == true {
            self.room["password"] = json!(Server::new_secret(self.q, self.code));
        }
        Ok(())
    }

    fn remove(&mut self) -> Result<()> {
        let seat = self.named_seat(1)?;
        people_mut(&mut self.room).remove(seat);
        if truthy(&self.room["deal"]) {
            reset_draft(&mut self.room, Value::Null);
        }
        Ok(())
    }

    fn ready(&mut self) -> Result<()> {
        let chosen = self.room["mode"] != "choice" || truthy(&self.me()["wonder"]);
        check(chosen, "Pick a Wonder first.")?;
        self.me()["ready"] = json!(truthy(&self.q["ready"]));
        Ok(())
    }

    fn undo(&mut self) -> Result<()> {
        self.check_turn()?;
        let seat = self.seat.to_string();
        allow(remove_key(&mut self.room["pending"], &seat).is_some())
    }

    /// The request must be about the turn that is being played now.
    fn check_turn(&self) -> Result<()> {
        let step = list(&self.room["log"]).len();
        let same_round = self.q["round"].is_number() && self.room["round"] == self.q["round"];
        allow(self.room["phase"] == "playing" && same_round && self.q["step"] == step)
    }
}

impl Server {
    // -- the way from the waiting room to the game

    /// Deal the Wonders nobody picked, then let players choose sides if they may.
    fn assign_wonders(&self, code: &str, room: &mut Value) -> Result<()> {
        let boards = boards_of(room);
        let mut left: Vec<&String> = boards
            .keys()
            .filter(|w| people(room).iter().all(|p| p["wonder"] != **w))
            .collect();
        let (free, ranked) = (room["sides"] == "free", truthy(&room["entry"]));
        let sides = room["sides"].clone();
        self.roll(|dice| {
            dice.shuffle(&mut left);
            for p in people_mut(room) {
                if !truthy(&p["wonder"]) {
                    p["wonder"] = json!(left.pop().expect("a Wonder"));
                }
                p["side"] = match free {
                    false => sides.clone(),
                    true if truthy(&p["bot"]) || ranked => json!(dice.choice(&["A", "B"])),
                    true => Value::Null,
                };
            }
        });
        if free && !ranked {
            update(
                room,
                json!({ "phase": "setup", "deal": null, "hands": null, "pings": {}, "deadline": null }),
            );
            return Ok(());
        }
        self.start_play(code, room)
    }

    /// Draw the seats and go on to the Wonders.
    fn begin(&self, code: &str, room: &mut Value) -> Result<()> {
        // Rooms from before this option also get new seats.
        if or(room, "seating", json!("random")) == "random" {
            let draw = if truthy(&room["teams"]) {
                seat_teams
            } else {
                shuffle_seats
            };
            self.roll(|dice| draw(room, dice));
        }
        if room["mode"] == "draft" {
            self.roll(|dice| start_draft(room, dice));
            return Ok(());
        }
        self.assign_wonders(code, room)
    }

    fn clock_start(&self, room: &mut Value, table: &Table) -> Result<()> {
        room["deadline"] = Value::Null;
        if room["phase"] == "finished" {
            record_result(room, table, self.now());
            if truthy(&room["entry"]) {
                arena::count_ranked(&self.config.data, room, table)?;
            }
            return Ok(());
        }
        let (base, per) = match room["pace"].as_str().unwrap_or_default() {
            "days" => (86400.0, 0.0),
            "blitz" => (5.0, 3.0),
            "normal" => (10.0, 5.0),
            "casual" => (30.0, 15.0),
            _ => return Ok(()),
        };
        let game = &table.game;
        let most = game
            .acting()
            .into_iter()
            .map(|i| game.options(i).len())
            .max()
            .unwrap_or(0);
        room["deadline"] = json!(self.now() + base + per * most as f64);
        Ok(())
    }

    fn start_play(&self, code: &str, room: &mut Value) -> Result<()> {
        // So long that nobody can try them all to find the hidden cards.
        let seed = self.roll(|dice| u128::from(dice.bits(64)) | u128::from(dice.bits(64)) << 64);
        let start = json!({
            "phase": "playing", "deal": null, "hands": null, "pings": {}, "reactions": [], "rules_revision": 7,
            "timeouts": {}, "covered": {}, "seed": seed, "log": [], "pending": {},
        });
        update(room, start);
        if judges_choices(room) {
            room["judged"] = json!({}); // how far each choice of each person is from the Expert's, for the rating
        } else {
            remove_key(room, "judged");
        }
        self.clock_start(room, &lock(&*self.live_table(code, room)?))?;
        self.think_soon(code, room);
        Ok(())
    }

    // -- whom the table waits for

    /// Seats whose player still has to decide something.
    fn waiting_for(&self, code: &str, room: &Value) -> Result<Vec<usize>> {
        let people = people(room);
        if room["phase"] == "setup" {
            let open = |j: &usize| !automatic(&people[*j]) && !truthy(&people[*j]["side"]);
            return Ok((0..people.len()).filter(open).collect());
        }
        if room["phase"] != "playing" {
            return Ok(vec![]);
        }
        let mut acting = lock(&*self.live_table(code, room)?).game.acting();
        acting.retain(|&j| !automatic(&people[j]) && room["pending"].get(j.to_string()).is_none());
        Ok(acting)
    }

    /// Everyone the table waits for, also before the game. These seats can be pinged.
    fn undecided(&self, code: &str, room: &Value) -> Result<Vec<usize>> {
        if let Some(seats) = draft_seats(room) {
            return Ok(seats);
        }
        if room["phase"] == "lobby" {
            let open = |p: &Value| !truthy(&p["ready"]) || room["mode"] == "choice" && !truthy(&p["wonder"]);
            return Ok((1..people(room).len()).filter(|&j| open(&people(room)[j])).collect());
        }
        self.waiting_for(code, room)
    }

    /// Move on if nobody present still has to decide. Bots cover absent players.
    fn carry_on(&self, code: &str, room: &mut Value) -> Result<()> {
        if !self.waiting_for(code, room)?.is_empty() || deserted(room) {
            return Ok(());
        }
        if room["phase"] == "setup" {
            self.roll(|dice| {
                for p in people_mut(room).iter_mut().filter(|p| !truthy(&p["side"])) {
                    p["side"] = json!(dice.choice(&["A", "B"]));
                }
            });
            self.start_play(code, room)?;
        }
        let table = self.live_table(code, room)?;
        let mut table = lock(&table);
        let steps = table.log.len();
        table.resolve(room)?;
        room["pings"] = json!({});
        if table.log.len() != steps {
            self.clock_start(room, &table)?;
            self.think_soon(code, room);
        }
        Ok(())
    }

    /// Keep whose turn it is with the room, so that the lobby can say so without opening every game.
    fn note_turns(&self, code: &str, room: &mut Value) -> Result<()> {
        if room["pace"] == "days" {
            let on = is(room, &["setup", "playing"]);
            room["turn_of"] = json!(if on { self.waiting_for(code, room)? } else { vec![] });
        }
        Ok(())
    }

    /// Let bots play for those who went quiet while the table waits for them.
    fn cover_absent(&self, t: &mut Turn) -> Result<()> {
        // A game over several days waits for its players until the clock runs out.
        if t.room["pace"] == "days" && t.room["phase"] == "playing" {
            return Ok(());
        }
        let mut gone = self.waiting_for(t.code, &t.room)?;
        gone.retain(|&j| t.now - self.last_seen(t.code, &t.people()[j]).unwrap_or(0.0) > AWAY);
        if gone.is_empty() {
            return Ok(());
        }
        for j in gone {
            t.room["players"][j]["away"] = json!("offline");
        }
        self.carry_on(t.code, &mut t.room)?;
        self.store_room(t.code, &mut t.room)
    }

    /// Choose for everyone who let the clock run out. Returns whether it did.
    fn end_overdue_turn(&self, t: &mut Turn) -> Result<bool> {
        let overdue = t.room["deadline"].as_f64().is_some_and(|d| d != 0.0 && d <= t.now);
        if t.room["phase"] != "playing" || !overdue {
            return Ok(false);
        }
        let late = self.waiting_for(t.code, &t.room)?;
        if !late.is_empty() {
            let table = self.live_table(t.code, &t.room)?;
            let mut table = lock(&table);
            for &j in &late {
                t.room["pending"][j.to_string()] = json!(table.on_timeout(j));
            }
            if t.room.get("timeouts").is_none() {
                t.room["timeouts"] = json!({});
            }
            let step = table.log.len().to_string();
            t.room["timeouts"][&step] = json!(late);
            table.timeouts.insert(step, late);
        }
        self.carry_on(t.code, &mut t.room)?;
        self.note_turns(t.code, &mut t.room)?;
        self.store_room(t.code, &mut t.room)?;
        Ok(true)
    }

    // -- actions

    fn ping(&self, t: &mut Turn) -> Result<()> {
        let seat = t.q["seat"].as_u64().map(|j| j as usize).filter(|j| *j != t.seat);
        let waits = seat.filter(|j| self.undecided(t.code, &t.room).is_ok_and(|all| all.contains(j)));
        let Some(seat) = waits else {
            return refuse("Already done.");
        };
        if t.room.get("pings").is_none() {
            t.room["pings"] = json!({});
        }
        let last = t.room["pings"][seat.to_string()]["time"].as_f64().unwrap_or(0.0);
        check(last < t.now - PING_PAUSE, "Pinged a moment ago. Give it a little time.")?;
        let by = t.me()["name"].clone();
        t.room["pings"][seat.to_string()] = json!({ "by": by, "time": t.now });
        Ok(())
    }

    fn leave(&self, t: &mut Turn) -> Result<Value> {
        check(
            !truthy(&t.room["entry"]),
            "A ranked game cannot be left. Play it to the end.",
        )?;
        if truthy(&t.room["solo"]) {
            // Nobody else plays here, so leaving a practice game ends it.
            t.room["phase"] = json!("closed");
        } else if is(&t.room, &["setup", "playing"]) {
            t.me()["away"] = json!("left");
            self.carry_on(t.code, &mut t.room)?;
        } else if t.room["phase"] != "lobby" {
            return refuse("This game is over.");
        } else if t.seat == 0 {
            t.room["phase"] = json!("closed");
        } else {
            people_mut(&mut t.room).remove(t.seat);
            if truthy(&t.room["deal"]) {
                reset_draft(&mut t.room, Value::Null);
            }
        }
        self.note_turns(t.code, &mut t.room)?;
        self.store_room(t.code, &mut t.room)?;
        Ok(json!({ "left": true }))
    }

    fn strategy(&self, q: &Value, user: &Person) -> Result<Value> {
        let level = or(q, "strategy", json!("adaptive"));
        allow(STRATEGIES.iter().any(|s| level == *s))?;
        check(
            !(level == "neural" || level == "search") || self.may_use_expert(user),
            "This bot is not open to everyone on this server. Choose another level.",
        )?;
        Ok(level)
    }

    fn change_bot(&self, t: &mut Turn) -> Result<()> {
        let seat = t.named_seat(1)?;
        allow(truthy(&t.people()[seat]["bot"]))?;
        t.room["players"][seat]["strategy"] = self.strategy(t.q, t.user)?;
        Ok(())
    }

    fn take_wonder(&self, t: &mut Turn) -> Result<()> {
        let boards = boards_of(&t.room);
        let (name, side) = (t.q["wonder"].clone(), &t.q["side"]);
        let sides = t.room["sides"].clone();
        allow(side.is_null() || (*side == "A" || *side == "B") && (sides == "free" || sides == *side))?;
        let named = name.as_str().unwrap_or_default();
        if t.me()["wonder"] != name {
            allow(t.room["mode"] != "random")?;
            if t.room["mode"] == "choice" {
                check(
                    offered_boards(&t.room, t.seat).contains_key(named),
                    "That Wonder is unavailable. Choose from your current offer.",
                )?;
            }
            if t.room["mode"] == "draft" {
                let offer = draft_offer(&t.room, t.seat);
                check(!offer.is_empty(), "Wait for your Wonder pick.")?;
                check(
                    offer.iter().any(|w| w == named),
                    "Pick one of the Wonders you were dealt.",
                )?;
            }
        }
        let mut others = t.people().iter().enumerate().filter(|(j, _)| *j != t.seat);
        check(
            name == "" || boards.contains_key(named) && others.all(|(_, p)| p["wonder"] != name),
            "Wonder already taken.",
        )?;
        let open = open_side(&t.room);
        update(t.me(), json!({ "wonder": name, "side": open }));
        match draft_seats(&t.room) {
            None => {
                let ready = always_ready(t.me());
                t.me()["ready"] = json!(ready);
                Ok(())
            }
            Some(left) if left.is_empty() => self.assign_wonders(t.code, &mut t.room),
            Some(_) => Ok(()),
        }
    }

    fn start(&self, t: &mut Turn) -> Result<()> {
        let people = t.people();
        check(
            t.room["mode"] != "choice" || people.iter().all(|p| truthy(&p["bot"]) || truthy(&p["wonder"])),
            "Everyone must choose a Wonder before starting.",
        )?;
        check(
            people.len() >= 3 && people[1..].iter().all(|p| truthy(&p["ready"])),
            "Wait for at least three players and all guests to be ready.",
        )?;
        check(
            !truthy(&t.room["teams"]) || TEAM_SEATS.contains(&people.len()),
            "Teams need 4 or 6 players.",
        )?;
        self.begin(t.code, &mut t.room)
    }

    fn choose_side(&self, t: &mut Turn) -> Result<()> {
        let (round, wonder, side) = (&t.q["round"], &t.q["wonder"], &t.q["side"]);
        check(
            t.room["phase"] == "setup"
                && t.room["round"] == *round
                && t.people()[t.seat]["wonder"] == *wonder
                && (*side == "A" || *side == "B"),
            "Choose a side of your current Wonder.",
        )?;
        t.me()["side"] = side.clone();
        self.carry_on(t.code, &mut t.room)
    }

    fn pick(&self, t: &mut Turn) -> Result<()> {
        t.check_turn()?;
        let most = lock(&*self.live_table(t.code, &t.room)?).game.offers(t.seat).len();
        // A new pick replaces the old one until the last player has chosen.
        allow(t.q["index"].as_u64().is_some_and(|k| (k as usize) < most))?;
        t.room["pending"][t.seat.to_string()] = t.q["index"].clone();
        self.carry_on(t.code, &mut t.room)
    }

    fn rematch(&self, t: &mut Turn) -> Result<()> {
        allow(t.room["phase"] == "finished")?;
        keep_rules(&mut t.room);
        if t.room.get("ranked").is_none() {
            t.room["ranked"] = json!(false); // an older room can have any rules
        }
        // The next game replaces this one in the room. Its report still needs it, to play a turn again.
        let number = t.room["round"].as_i64().unwrap_or(1);
        let path = self.game_path(t.code, number);
        make_folder(path.parent().expect("a folder"))?;
        let mut kept = t.room.clone();
        remove_key(&mut kept, "results");
        write_save(&path, &kept)?;
        remove_key(&mut t.room, "purse"); // coins from a campaign, which the game had for a while
        let next = json!({ "phase": "lobby", "reactions": [], "log": [], "pending": {}, "round": number + 1 });
        update(&mut t.room, next);
        let open = open_side(&t.room);
        let players = people_mut(&mut t.room);
        players.retain(|p| p["away"] != "left");
        for p in players {
            remove_key(p, "away");
            let ready = always_ready(p);
            update(p, json!({ "ready": ready, "wonder": "", "side": open }));
        }
        if t.room["mode"] == "choice" {
            self.roll(|dice| deal_wonders(&mut t.room, dice))?;
        }
        self.forget_table(t.code);
        if truthy(&t.room["solo"]) {
            self.assign_wonders(t.code, &mut t.room)?;
        }
        Ok(())
    }

    // -- new rooms and seats

    /// The form of Play against bots, as a request to create a room.
    fn practice_options(&self, q: &Value) -> Result<Value> {
        let (seats, expansions) = (or(q, "capacity", json!(3)), or(q, "expansions", json!([])));
        let count = seats.as_u64().unwrap_or(0);
        allow((3..=7).contains(&count))?;
        let mut title = "Practice against bots".to_string();
        if !q["network"].is_null() {
            let name = accounts::with(&self.config.data, |db| arena::name_of(db, &q["network"]))?;
            title = format!("Practice against {name}").chars().take(36).collect();
        }
        Ok(json!({
            "op": "create", "code": q["code"], "title": title, "capacity": seats, "mode": "random",
            "seating": "fixed", "bots": count - 1, "sides": if truthy(&expansions) { "free" } else { "A" },
            "strategy": or(q, "strategy", json!("greedy")), "expansions": expansions, "network": q["network"],
            "variants": or(q, "variants", json!([])),
        }))
    }

    fn new_room(&self, q: &Value, user: &Person, code: &str) -> Result<Value> {
        let mut room = json!({
            "created": self.now(), "deadline": null, "phase": "lobby", "players": [], "version": 0, "round": 1,
            "password": Server::new_secret(q, code),
        });
        update(&mut room, room_options(q)?);
        if user.agent {
            room["agents_only"] = json!(true);
        }
        if let Some(entry) = user.entry {
            room["entry"] = json!(entry);
        }
        if room["mode"] == "choice" {
            self.roll(|dice| deal_wonders(&mut room, dice))?;
        }
        Ok(room)
    }

    /// The bots that a new room starts with.
    fn first_bots(&self, room: &mut Value, q: &Value, user: &Person, practice: bool) -> Result<()> {
        let bots = q["bots"].as_u64().unwrap_or(0);
        allow((1..room["capacity"].as_u64().unwrap_or(0)).contains(&bots))?;
        for k in 0..bots as usize {
            let with = if user.entry.is_some() {
                user.rivals[k].clone()
            } else if practice && truthy(&q["network"]) {
                json!({ "strategy": "neural", "network": q["network"] })
            } else {
                json!({ "strategy": self.strategy(q, user)? })
            };
            self.roll(|dice| add_bot(room, with, dice))?;
        }
        Ok(())
    }

    // -- finished games

    /// The replay of one finished game, for the people who played it.
    fn saved_replay(&self, code: &str, room: &Value, user: &Person, number: &Value) -> Result<Value> {
        let played =
            |r: &Value| r["round"] == *number && truthy(&r["review"]) && list(&r["scores"]).iter().any(|p| user.is(p));
        check(
            number.is_i64() && list(&room["results"]).iter().any(played),
            "No replay is available for you.",
        )?;
        let path = self.review_path(&format!("{code}-{number}"));
        check(path.is_file(), "This replay was not saved.")?;
        let mut saved = read_json(&path)?;
        // Logs saved before version 1.9 have no points for each step.
        if list(&saved["journal"])
            .last()
            .is_some_and(|e| e.get("points").is_none())
        {
            // An old log can name something that has changed since.
            let rebuilt = std::panic::catch_unwind(|| past_points(&saved))
                .ok()
                .flatten()
                .unwrap_or_default();
            for (event, points) in saved["journal"].as_array_mut().expect("a list").iter_mut().zip(rebuilt) {
                event["points"] = json!(points);
            }
        }
        Ok(saved)
    }

    /// The room as it was when that game ended. Nothing if it had a rematch before version 1.51, which kept only the
    /// replay.
    fn finished_game(&self, code: &str, room: &Value, number: &Value) -> Result<Option<Value>> {
        if room["phase"] == "finished" && room["round"] == *number {
            return Ok(Some(room.clone()));
        }
        let path = number
            .as_i64()
            .map(|n| self.game_path(code, n))
            .filter(|path| path.is_file());
        path.map(|path| read_json(&path)).transpose()
    }

    /// A finished game with what its report needs beside the replay. The game that is still on the table opens there.
    fn game_report(&self, code: &str, room: &Value, user: &Person, number: &Value) -> Result<Value> {
        if room["phase"] == "finished" && room["round"] == *number && membership(room, user).is_some() {
            return Ok(json!({ "room": self.summarize(room, code, user)? }));
        }
        let open = reports(room, user);
        check(open.contains(number), "No report is available for you.")?;
        let mut report = self.saved_replay(code, room, user, number)?;
        let result = list(&room["results"])
            .iter()
            .find(|r| r["round"] == *number)
            .expect("checked above");
        let score_of = |p: &Value| list(&result["scores"]).iter().rfind(|s| s["name"] == p["name"]);
        let scores: Option<Vec<&Value>> = list(&report["players"]).iter().map(score_of).collect();
        let scores = scores.ok_or_else(|| "a player without a score".to_string())?;
        let seat = scores
            .iter()
            .position(|p| user.is(p))
            .ok_or_else(|| "nobody's report".to_string())?;
        let game = self.finished_game(code, room, number)?;
        let since = accounts::with(&self.config.data, |db| db.ranks_since())?;
        let changes = self.rating_changes(code, &result["ended"], since)?;
        let habits = habits(&report);
        let known = self.review_path(&format!("{code}-{number}-choices-{seat}"));
        let seen = self.review_path(&format!("{code}-{number}-hints-{seat}"));
        for (k, s) in scores.iter().enumerate() {
            report["players"][k]["bot"] = json!(s.get("strategy").is_some());
            report["players"][k]["strategy"] = s["strategy"].clone();
            report["cities"][k]["science_detail"] = s["science"].clone();
        }
        let expansions = [&[json!("base")], list(&result["expansions"])].concat();
        let rating = |p: &&Value| changes.as_ref().and_then(|c| c.get(p["name"].as_str()?)).cloned();
        let more = json!({
            "code": code, "round": number, "title": room["title"], "me": seat, "solo": or(room, "solo", json!(false)),
            "expansions": expansions,
            "variants": or(result, "variants", json!([])), "ranked": mode_of(room, result), "ended": result["ended"],
            "habits": habits, "ratings": scores.iter().map(rating).collect::<Vec<_>>(), "reports": open,
            "kept": game.is_some(),
            "reviewable": self.may_check_choices(result, user) && (game.is_some() || seen.is_file()),
            "choices_started": known.is_file() && (game.is_some() || truthy(&read_json(&known)?["done"])),
        });
        update(&mut report, more);
        Ok(json!({ "report": report }))
    }

    /// A player's own choices in a finished game: the turns the network doubts at once, or what they cost once that is
    /// worked out.
    fn look_again(&self, op: &str, code: &str, room: &Value, user: &Person, number: &Value) -> Result<Value> {
        check(
            Server::named_in(&self.config.coach, user),
            "The review uses the Expert bot, which is not open to everyone on this server.",
        )?;
        let game = self.finished_game(code, room, number)?;
        let seat = if let Some(game) = &game {
            let Some(seat) = membership(game, user) else {
                return refuse("You did not play this game.");
            };
            check(
                self.may_check_choices(game, user),
                "A siege is played together, so there is no rival to compare your choices with.",
            )?;
            seat
        } else {
            check(
                reports(room, user).contains(number),
                "The review opens when the game is over.",
            )?;
            let report = self.game_report(code, room, user, number)?;
            report["report"]["me"].as_u64().unwrap_or(0) as usize
        };
        let found = if op == "hints" {
            self.quick_look(code, game.as_ref(), number, seat)?
        } else {
            self.choices_checked(code, game.as_ref(), number, seat)?
        };
        Ok(json!({ op: found, "code": code }))
    }

    /// The turns of a seat that are worth another look. Worked out once, in well under a second.
    fn quick_look(&self, code: &str, game: Option<&Value>, number: &Value, seat: usize) -> Result<Value> {
        let path = self.review_path(&format!("{code}-{number}-hints-{seat}"));
        if !path.is_file() {
            let Some(game) = game else { return refuse(GAME_NOT_KEPT) };
            make_folder(path.parent().expect("a folder"))?;
            std::fs::write(&path, hints(&Room::deserialize(game)?, seat)?.to_string())?;
        }
        read_json(&path)
    }

    /// What is known so far about a seat's choices. The first call starts the work, which goes on in its own process.
    fn choices_checked(&self, code: &str, game: Option<&Value>, number: &Value, seat: usize) -> Result<Value> {
        let path = self.review_path(&format!("{code}-{number}-choices-{seat}"));
        let mut checking = lock(&self.checking);
        if let Some((_, process)) = &mut *checking {
            if process.try_wait()?.is_some() {
                *checking = None;
            }
        }
        let known = if path.is_file() { Some(read_json(&path)?) } else { None };
        let on = checking.as_ref().is_some_and(|c| c.0 == path);
        if on || known.as_ref().is_some_and(|k| truthy(&k["done"])) {
            return Ok(known.unwrap_or(json!({ "done": false })));
        }
        let Some(game) = game else { return refuse(GAME_NOT_KEPT) };
        if checking.is_some() {
            return Ok(json!({ "done": false, "waiting": true }));
        }
        make_folder(path.parent().expect("a folder"))?;
        let mut work = self.beside(15, "review", &path);
        let mut process = work.stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
        let pipe = process.stdin.take().expect("a pipe");
        *checking = Some((path, process));
        drop(checking);
        serde_json::to_writer(pipe, &json!([game, seat]))?;
        Ok(json!({ "done": false }))
    }

    /// A practice game that starts at one of your own choices in a finished game. Bots take the other seats.
    pub(crate) fn play_from(&self, q: &Value, user: &Person) -> Result<Value> {
        let source = room_code(q);
        let room = self.only_table(&source, || self.saved_room(&source, NO_ROOM))?;
        let old = self.finished_game(&source, &room, &round_of(q, &room))?;
        let own = old.and_then(|old| membership(&old, user).map(|seat| (old, seat)));
        let Some((old, seat)) = own.filter(|_| room.get("deleted_at").is_none()) else {
            return refuse("You can only replay your own finished games.");
        };
        let log = list(&old["log"]);
        let step = q["step"].as_u64().map(|k| k as usize);
        let step = step.filter(|k| log.get(*k).is_some_and(|s| s["moves"].get(seat.to_string()).is_some()));
        let Some(step) = step else {
            return refuse("You had nothing to choose at that moment.");
        };
        let player = |(i, p): (usize, &Value)| {
            let mut seated = json!({
                "name": p["name"], "avatar": p["avatar"], "wonder": p["wonder"], "side": p["side"], "ready": true,
                "bot": i != seat,
            });
            if i == seat {
                update(
                    &mut seated,
                    json!({ "uid": user.id.json(), "name": user.name, "avatar": user.avatar }),
                );
                return seated;
            }
            let level = if truthy(&p["bot"]) {
                or(p, "strategy", json!("adaptive"))
            } else {
                json!("adaptive")
            };
            seated["strategy"] = level;
            if truthy(&p["network"]) {
                seated["network"] = p["network"].clone();
            }
            seated
        };
        let players: Vec<Value> = people(&old).iter().enumerate().map(player).collect();
        let kept = [
            "capacity",
            "mode",
            "sides",
            "expert",
            "bonus",
            "expansions",
            "seating",
            "teams",
            "variants",
            "purse",
            "rules_revision",
            "seed",
            "password",
        ];
        let kept = kept
            .iter()
            .filter_map(|key| Some((key.to_string(), old.get(key)?.clone())));
        let mut room = Value::Object(kept.collect());
        let start = json!({
            "title": ANOTHER_TRY, "created": self.now(), "deadline": null, "phase": "playing", "players": players,
            "version": 0, "round": 1, "pace": "off", "solo": true, "deal": null, "hands": null, "pings": {},
            "reactions": [], "timeouts": {}, "covered": {}, "log": log[..step], "pending": {},
        });
        update(&mut room, start);
        let code = self.new_code();
        self.only_table(&code, || {
            self.store_room(&code, &mut room)?;
            self.room_action(&json!({ "op": "sync", "code": code, "version": null }), user)
        })
    }

    /// The room's chat, or the one two partners share for one game. Only seated people and agents can use them.
    pub(crate) fn chat_channel(&self, code: &str, user: &Person, team: bool) -> Result<String> {
        let room = self.saved_room(code, NO_ROOM)?;
        let seat = membership(&room, user).filter(|_| room.get("deleted_at").is_none());
        let Some(seat) = seat else {
            return allow(false).map(|_| String::new());
        };
        if !team {
            return Ok(code.into());
        }
        // Seats can still change in the lobby, and a rematch can make new teams.
        check(
            truthy(&room["teams"]) && is(&room, &["setup", "playing", "finished"]),
            "Only partners in a team game can use this chat.",
        )?;
        Ok(format!("{code}:{}:{}", room["round"], seat / 2))
    }

    // -- one request at a table

    /// One action at the table `q["code"]`. Hold that table with [`Server::only_table`].
    pub fn room_action(&self, q: &Value, user: &Person) -> Result<Value> {
        let practice = q["op"] == "practice";
        let form;
        let q = if practice {
            form = self.practice_options(q)?;
            &form
        } else {
            q
        };
        let mut op = q["op"].as_str().unwrap_or_default();
        let code = room_code(q);
        check(is_code(&code), "Enter the five-character room code.")?;
        let mut room = if op == "create" {
            check(!self.has_room(&code), "Could not open a room. Try again.")?;
            self.new_room(q, user, &code)?
        } else {
            self.saved_room(&code, NO_ROOM)?
        };
        check(room.get("deleted_at").is_none(), "This game was deleted.")?;
        if room.get("created").is_none() {
            let usual = json!({
                "created": self.last_change(&code)?, "capacity": 7, "mode": "pick", "sides": "free", "pace": "off",
                "deadline": null,
            });
            update(&mut room, usual);
        }
        match op {
            "review" => return Ok(json!({ "review": self.saved_replay(&code, &room, user, &q["round"])? })),
            "report" => return self.game_report(&code, &room, user, &q["round"]),
            "hints" | "costly" => return self.look_again(op, &code, &room, user, &round_of(q, &room)),
            _ => {}
        }
        let why = match room["closed"].as_str() {
            Some("empty") => "This room closed because nobody was in it for 10 minutes.",
            Some("admin") => "An admin closed this room.",
            _ => "The host closed this game.",
        };
        check(room["phase"] != "closed", why)?;
        let mut seat = membership(&room, user);
        if seat.is_none() && truthy(&q["legacy"]) {
            seat = claim_old_seat(&mut room, user, &text(q.get("legacy")));
            if seat.is_some() {
                self.store_room(&code, &mut room)?;
            }
        }
        check(
            !truthy(&room["solo"]) || seat.is_some() || user.admin,
            "This is a practice game against bots.",
        )?;
        if op == "inspect" {
            return Ok(json!({ "room": self.summarize(&room, &code, user)? }));
        }
        if (op == "join" || op == "watch") && seat.is_some() {
            op = "sync";
        }
        if op == "watch" {
            return self.watch_game(q, &code, &room, user);
        }
        if op == "create" || op == "join" {
            if op == "join" {
                self.check_password(q, &code, &room, user)?;
            }
            take_seat(&mut room, user)?;
            if practice {
                room["solo"] = json!(true);
            }
            if op == "create" && truthy(&q["bots"]) {
                self.first_bots(&mut room, q, user, practice)?;
            }
            // With only bots or agents in the other seats there is nobody to wait for.
            let full = room["capacity"] == people(&room).len();
            if full && (op == "create" || truthy(&room["agents_only"])) {
                self.begin(&code, &mut room)?;
            }
            seat = membership(&room, user); // the seats may have just been drawn
        }
        let Some(seat) = seat else {
            return refuse("You no longer have a seat here. Return to the lobby.");
        };
        let mut turn = Turn {
            q,
            user,
            code: &code,
            room,
            seat,
            now: self.now(),
        };
        self.note_contact(&code, turn.people(), user, turn.now);
        // An open page polls with its version. Opening the room again sends none.
        let away = turn.me()["away"].clone();
        if truthy(&away) && (away == "offline" || q["version"].is_null()) {
            let paused = deserted(&turn.room);
            remove_key(turn.me(), "away");
            if paused {
                if turn.room["phase"] == "playing" {
                    let table = self.live_table(&code, &turn.room)?;
                    self.clock_start(&mut turn.room, &lock(&*table))?;
                }
                self.carry_on(&code, &mut turn.room)?;
            }
            op = if op == "sync" { "back" } else { op };
        }
        self.cover_absent(&mut turn)?;
        if self.end_overdue_turn(&mut turn)? {
            op = "sync";
        }
        if op == "sync" && turn.me()["avatar"] != user.avatar {
            turn.me()["avatar"] = user.avatar.clone();
            op = "portrait";
        }
        if op == "sync" && q["version"].is_number() && turn.room["version"] == q["version"] {
            return Ok(json!({ "unchanged": true, "deadline": turn.room["deadline"] }));
        }
        let quiet = ["create", "join", "sync", "portrait", "back"]; // they only ask for the table, or are done
        let alone = ["side", "pick", "undo", "react", "ping", "leave"];
        allow([&HOST_ONLY[..], &WAITING_ONLY, &quiet, &alone].concat().contains(&op))?;
        check(!HOST_ONLY.contains(&op) || seat == 0, "Only the host can do this.")?;
        allow(!WAITING_ONLY.contains(&op) || turn.room["phase"] == "lobby")?;
        let drafting = truthy(&turn.room["deal"]);
        check(
            !BEFORE_DRAFT.contains(&op) || !drafting,
            "The Wonder draft has started.",
        )?;
        let t = &mut turn;
        match op {
            "bot" => self.roll(|dice| add_bot(&mut t.room, json!({}), dice))?,
            "shuffle" => self.roll(|dice| t.shuffle(dice))?,
            "up" => t.move_up()?,
            "settings" => self.roll(|dice| t.change_settings(dice))?,
            "strategy" => self.change_bot(t)?,
            "remove" => t.remove()?,
            "seat" => self.take_wonder(t)?,
            "ready" => t.ready()?,
            "start" => self.start(t)?,
            "side" => self.choose_side(t)?,
            "pick" => self.pick(t)?,
            "undo" => t.undo()?,
            "rematch" => self.rematch(t)?,
            "react" => t.react()?,
            "ping" => self.ping(t)?,
            "leave" => return self.leave(t),
            _ => {}
        }
        if op != "sync" {
            self.note_turns(&code, &mut turn.room)?;
            self.store_room(&code, &mut turn.room)?;
        }
        self.room_view(&code, &turn.room, seat, user, op)
    }

    /// The table as everyone sees it, for someone without a seat. It never shows a hand.
    fn watch_game(&self, q: &Value, code: &str, room: &Value, user: &Person) -> Result<Value> {
        self.check_password(q, code, room, user)?;
        check(
            is(room, &["playing", "finished"]),
            "Nobody is playing here yet. Try again when the game has started.",
        )?;
        let seat = or(q, "seat", json!(0)).as_u64().map(|k| k as usize);
        let Some(seat) = seat.filter(|k| *k < people(room).len()) else {
            return allow(false).map(|_| Value::Null);
        };
        self.note_watcher(code, Some(&user.name));
        if q["version"].is_number() && room["version"] == q["version"] {
            return Ok(json!({ "unchanged": true, "deadline": room["deadline"] }));
        }
        self.room_view(code, room, seat, user, "watch")
    }

    /// Everything the page of seat `i` shows.
    fn room_view(&self, code: &str, room: &Value, i: usize, user: &Person, op: &str) -> Result<Value> {
        let (people, watching, finished) = (people(room), op == "watch", room["phase"] == "finished");
        let (waiting, social, now) = (self.undecided(code, room)?, self.social()?, self.now());
        let ping = room["pings"][i.to_string()].clone();
        let own_report = finished && !watching;
        let choices = || self.review_path(&format!("{code}-{}-choices-{i}", room["round"]));
        let recent = |r: &&Value| r["time"].as_f64().unwrap_or(0.0) > now - 4.0;
        let player = |p: &Value| {
            let mut shown = p.clone();
            for key in ["key", "uid", "packet"] {
                remove_key(&mut shown, key);
            }
            shown["links"] = social.links_of(&p["uid"]);
            shown
        };
        let mut view = json!({
            "title": room["title"], "phase": room["phase"], "expansions": room["expansions"], "version": room["version"],
            "round": room["round"], "capacity": room["capacity"], "mode": room["mode"], "sides": room["sides"],
            "pace": room["pace"], "deadline": room["deadline"], "code": code, "me": i, "back": op == "back",
            "solo": or(room, "solo", json!(false)), "waiting": waiting,
            "ping": if waiting.contains(&i) && !watching { ping } else { Value::Null },
            "watching": watching, "watchers": self.note_watcher(code, None), "drafting": draft_seats(room),
            // The others only learn which Wonder was kept, never what was passed over.
            "offer": draft_offer(room, i), "together": truthy(&room["hands"]), "expert": or(room, "expert", json!(true)),
            "expert_bot": self.may_use_expert(user), "bonus": or(room, "bonus", json!(true)),
            "seating": or(room, "seating", json!("random")), "teams": or(room, "teams", json!(false)),
            "variants": or(room, "variants", json!([])), "ranked": ranked_mode(room),
            "reviewable": own_report && self.may_check_choices(room, user),
            "choices_started": own_report && choices().is_file(),
            "reports": if own_report { reports(room, user) } else { vec![] },
            "agents_only": truthy(&room["agents_only"]), "now": now,
            "reactions": list(&room["reactions"]).iter().filter(recent).collect::<Vec<_>>(),
            "players": people.iter().map(player).collect::<Vec<_>>(),
        });
        let mut hide = |keys: &[&str], as_: Value| {
            for (_, seat) in view["players"]
                .as_array_mut()
                .expect("players")
                .iter_mut()
                .enumerate()
                .filter(|s| s.0 != i)
            {
                keys.iter().for_each(|key| seat[key] = as_.clone());
            }
        };
        if room["phase"] == "lobby" {
            // Picks made at the same time stay private while they can still change.
            if room["mode"] == "choice" || truthy(&room["hands"]) {
                hide(&["wonder"], json!(""));
                hide(&["side"], Value::Null);
            }
            view["locked"] = json!(truthy(&room["password"]));
            view["wonders"] = offered_boards(room, i).into();
            if room["mode"] == "choice" {
                view["choice_count"] = room["choice_count"].clone();
            }
            return Ok(view);
        }
        if room["phase"] == "setup" {
            hide(&["side"], Value::Null);
            let mine = people[i]["wonder"].as_str().unwrap_or_default();
            view["wonders"] = json!({ mine: boards_of(room)[mine] });
            let chosen = (0..people.len()).filter(|&j| truthy(&people[j]["side"]));
            view["chosen"] = chosen.collect();
            return Ok(view);
        }
        let table = self.live_table(code, room)?;
        let table = lock(&table);
        let seen = if watching {
            table.public_view(i, &pending(room))
        } else {
            table.view(i, &pending(room))
        };
        update(&mut view, seen);
        if finished {
            view["habits"] = json!(habits(&view));
        }
        if watching {
            return Ok(view);
        }
        if let Some(result) = list(&room["results"]).last().filter(|_| finished) {
            let since = accounts::with(&self.config.data, |db| db.ranks_since())?;
            let changes = self.rating_changes(code, &result["ended"], since)?;
            let rating = |p: &Value| changes.as_ref().and_then(|c| c.get(p["name"].as_str()?)).cloned();
            view["ratings"] = people.iter().map(|p| json!(rating(p))).collect();
        }
        // Practice games only, so that nobody has help against other people.
        if truthy(&view["solo"]) && truthy(&view["hand"]) && truthy(&view["actions"]) {
            if self.may_ask_expert(room, user) {
                view["coach"] = table.coach(i);
                view["suggestion"] = view["coach"]["moves"][0]["index"].clone();
            } else if ["play", "last_card", "discard_build"]
                .iter()
                .any(|d| view["decision"] == *d)
            {
                view["suggestion"] = json!(table.practice_hint(i));
            }
        }
        Ok(view)
    }
}

/// Bind a browser from before accounts to its own seat.
fn claim_old_seat(room: &mut Value, user: &Person, key: &str) -> Option<usize> {
    let mark = digest(key);
    let own = |p: &Value| {
        p["key"]
            .as_str()
            .is_some_and(|k| !k.is_empty() && same_secret(k.as_bytes(), mark.as_bytes()))
    };
    let seat = people(room).iter().position(own)?;
    let player = &mut room["players"][seat];
    remove_key(player, "key");
    player["uid"] = user.id.json();
    Some(seat)
}

fn take_seat(room: &mut Value, user: &Person) -> Result<()> {
    let here = people(room);
    let free = (here.len() as u64) < room["capacity"].as_u64().unwrap_or(0);
    check(
        room["phase"] == "lobby" && !truthy(&room["deal"]) && free,
        "This game has started or is full.",
    )?;
    check(
        user.agent || !truthy(&room["agents_only"]),
        "This game is only for AI agents.",
    )?;
    let taken = here
        .iter()
        .any(|p| fold(p["name"].as_str().unwrap_or("")) == fold(&user.name));
    check(!user.name.is_empty() && !taken, "Choose a unique player name.")?;
    for k in 0..here.len() {
        let p = &people(room)[k];
        if truthy(&p["bot"]) && p["avatar"] == user.avatar {
            room["players"][k]["avatar"] = json!(free_portrait(people(room)));
        }
    }
    let mut player = json!({
        "name": user.name, "uid": user.id.json(), "avatar": user.avatar, "bot": false, "wonder": "",
        "side": open_side(room), "ready": user.agent,
    });
    if matches!(user.id, Uid::Guest(_)) || user.agent {
        player["agent"] = json!(true);
    }
    people_mut(room).push(player);
    assign_packet(room, people(room).len() - 1, None);
    Ok(())
}
