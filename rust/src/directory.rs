//! The lobby: its rooms, the games that someone played, and the leaderboards.

use crate::accounts::{Presence, User};
use crate::error::Result;
use crate::lobby::{board_pools, list, people};
use crate::ratings::{champions, counted, elo, mode_of, ranked_expansions, ranked_mode, ranked_rules, truthy, Rating};
use crate::review::habits;
use crate::rooms::{membership, read_json, Changes, Person, Server, Social};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// The title of a practice game that starts in the middle of a finished one.
pub(crate) const ANOTHER_TRY: &str = "Another try";
/// The page about how someone plays looks at this many of their latest games.
const PLAYED: usize = 20;
const MODES: [&str; 2] = ["base", "all"];

/// A whole number, as Python rounds it.
pub(crate) fn whole(value: f64) -> i64 {
    value.round_ties_even() as i64
}

pub(crate) fn or(room: &Value, key: &str, usual: Value) -> Value {
    room.get(key).cloned().unwrap_or(usual)
}

pub(crate) fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// When a game ended, its round and who played: enough to find it again.
fn game_key(result: &Value) -> String {
    let names: Vec<&Value> = list(&result["scores"]).iter().map(|p| &p["name"]).collect();
    json!([result["ended"], result["round"], names]).to_string()
}

/// The rating before and after a game.
fn change(r: &Rating, k: usize) -> Value {
    json!([whole(r.ratings[k] - r.changes[k]), whole(r.ratings[k])])
}

/// By game: the rating of each account before and after it.
type Moved = HashMap<String, HashMap<i64, Value>>;

/// The leaderboard of people after these games, and what each game did.
fn ranking<'a>(results: impl IntoIterator<Item = &'a Value>, social: &Social) -> (Vec<Value>, Moved) {
    struct Leader {
        uid: i64,
        row: Value,
        rating: i64,
        wins: i64,
        /// The place, the number of players or teams, and the points.
        played: Vec<(usize, usize, i64)>,
    }
    let mut leaders: Vec<Leader> = vec![];
    let mut moved = Moved::new();
    for r in elo(results) {
        let scores = list(&r.result["scores"]);
        let accounts = || {
            scores
                .iter()
                .enumerate()
                .filter_map(|(k, p)| Some((k, p, p["uid"].as_i64()?)))
        };
        moved.insert(
            game_key(r.result),
            accounts().map(|(k, _, uid)| (uid, change(&r, k))).collect(),
        );
        for (k, score, uid) in accounts() {
            let at = leaders.iter().position(|l| l.uid == uid).unwrap_or_else(|| {
                leaders.push(Leader {
                    uid,
                    row: json!({}),
                    rating: 0,
                    wins: 0,
                    played: vec![],
                });
                leaders.len() - 1
            });
            let leader = &mut leaders[at];
            leader.rating = whole(r.ratings[k]);
            leader.row = json!({
                "name": score["name"], "avatar": or(score, "avatar", json!(0)), "links": social.links_of(&score["uid"]),
                "agent": social.agents.contains(&uid), "rating": leader.rating, "change": leader.rating - whole(r.ratings[k] - r.changes[k]),
            });
            if let Some((owner, prompt)) = social.owners.get(&uid) {
                leader.row["owner"] = json!(owner);
                leader.row["prompt"] = json!(prompt);
            }
            leader.wins += truthy(&score["won"]) as i64;
            let sides = scores.len() / if score.get("team").is_some() { 2 } else { 1 };
            leader
                .played
                .push((r.places[k], sides, score["vp"].as_i64().unwrap_or(0)));
        }
    }
    let average = |l: &Leader| whole(l.played.iter().map(|p| p.2).sum::<i64>() as f64 / l.played.len() as f64);
    leaders.sort_by_key(|l| (-l.rating, -l.wins, -average(l)));
    let show = |mut l: Leader| {
        l.row["wins"] = json!(l.wins);
        l.row["games"] = json!(l.played.len());
        l.row["best"] = json!(l.played.iter().map(|p| p.2).max());
        l.row["average"] = json!(average(&l));
        l.row["recent"] = l.played.iter().rev().take(5).map(|p| json!(p)).collect();
        l.row
    };
    (leaders.into_iter().map(show).collect(), moved)
}

/// The built-in Expert, also when it looks ahead, and not another network that plays as a bot.
fn is_the_expert(score: &Value) -> bool {
    score["uid"].is_null()
        && (score["strategy"] == "neural" || score["strategy"] == "search")
        && score.get("network").is_none()
}

impl Server {
    /// When the last game ended, or the last change of a room that still goes on. A new name also saves finished rooms.
    fn last_played(&self, code: &str, room: &Value) -> Result<f64> {
        let over = room["phase"] == "finished" || room["phase"] == "closed";
        match list(&room["results"]).last().filter(|_| over) {
            Some(result) => Ok(number(&result["ended"])),
            None => self.last_change(code),
        }
    }

    /// What the lobby tells about a room.
    pub(crate) fn summarize(&self, room: &Value, code: &str, user: &Person) -> Result<Value> {
        let players = people(room);
        let seat = membership(room, user);
        let results = list(&room["results"]).len();
        let status = match room["phase"].as_str().unwrap_or_default() {
            "setup" => "playing",
            "lobby" if truthy(&room["deal"]) => "playing",
            "lobby" if players.len() as u64 >= room["capacity"].as_u64().unwrap_or(0) => "full",
            "lobby" => "open",
            other => other,
        };
        let manage = json!({ "version": room["version"], "results": results, "reopen": room.get("before").is_some() });
        let mut info = json!({
            "title": room["title"], "created": room["created"], "capacity": room["capacity"],
            "expansions": room["expansions"], "mode": room["mode"], "sides": room["sides"], "pace": room["pace"],
            "code": code, "host": players[0]["name"], "count": players.len(), "mine": seat.is_some(),
            "manage": if user.admin { manage } else { Value::Null },
            "locked": truthy(&room["password"]), "status": status, "solo": or(room, "solo", json!(false)),
            "teams": or(room, "teams", json!(false)), "variants": or(room, "variants", json!([])),
            "ranked": ranked_mode(room),
            "turn": seat.is_some_and(|seat| list(&room["turn_of"]).iter().any(|j| *j == seat)),
        });
        if seat.is_some() || user.admin {
            let others = players.iter().filter(|p| !p["uid"].is_null() && !user.is(p));
            let more = json!({
                "people": others.map(|p| &p["name"]).collect::<Vec<_>>(),
                "bots": players.iter().filter(|p| truthy(&p["bot"])).count(),
                "round": or(room, "round", json!(1)), "finished": results, "closed": room["closed"],
                // To five minutes, so that the page is not drawn again after every move.
                "active": (self.last_played(code, room)? / 300.0).floor() as i64 * 300,
            });
            crate::lobby::update(&mut info, more);
        }
        Ok(info)
    }

    /// By name: the rating before and after the game that ended then in this room. Enter [`Server::shared`] first.
    pub(crate) fn rating_changes(&self, code: &str, ended: &Value, since: f64) -> Result<Option<Arc<Changes>>> {
        let ended = number(ended);
        let key = (code.to_string(), ended.to_bits(), since.to_bits());
        if let Some(known) = self.known_changes(&key) {
            return Ok(known);
        }
        let mut results = vec![];
        for (other, room) in self.every_room()? {
            let mut found = counted(&room, since);
            found.retain(|r| number(&r["ended"]) <= ended);
            for result in &mut found {
                result["here"] = json!(other == code && number(&result["ended"]) == ended);
            }
            results.extend(found);
        }
        let by_name = |r: &Rating| {
            let name = |p: &Value| p["name"].as_str().unwrap_or_default().to_string();
            let scores = list(&r.result["scores"]).iter().enumerate();
            Arc::new(scores.map(|(k, p)| (name(p), change(r, k))).collect::<Changes>())
        };
        let found = elo(&results).iter().find(|r| r.result["here"] == true).map(by_name);
        self.keep_changes(key, found.clone());
        Ok(found)
    }

    /// Rooms and rankings. The leaderboards count games that ended after `since`.
    pub(crate) fn directory(&self, user: &User, stats: Presence, since: f64) -> Result<Value> {
        let (me, social) = (Person::from(user), self.social()?);
        let (mut rooms, mut deleted, mut records, mut rated) = (vec![], vec![], vec![], vec![]);
        let newest = champions().last().expect("an Expert").since();
        let (mut played, mut won) = (0, 0);
        for (code, room) in self.every_room()? {
            // Tables without people do not belong in the lobby.
            if room.get("created").is_none() || truthy(&room["agents_only"]) {
                continue;
            }
            let mut info = self.summarize(&room, &code, &me)?;
            let mine = info["mine"] == true;
            if truthy(&room["solo"]) && !mine && !user.admin {
                continue;
            }
            if let Some(at) = room.get("deleted_at") {
                if user.admin {
                    info["deleted_at"] = at.clone();
                    deleted.push(info);
                }
                continue;
            }
            let shown = if room["phase"] == "closed" {
                user.admin && (truthy(&room["results"]) || room.get("before").is_some())
            } else {
                mine || user.admin || room["phase"] != "finished" && !self.empty(&code, &room)
            };
            if shown {
                rooms.push(info);
            }
            for result in list(&room["results"]) {
                let scores = list(&result["scores"]);
                let new = number(&result["ended"]) >= newest && room["title"] != ANOTHER_TRY;
                if new && !truthy(&result["variants"]) && scores.iter().any(is_the_expert) {
                    let is_person = |p: &&Value| p["uid"].as_i64().is_some_and(|uid| !social.agents.contains(&uid));
                    played += scores.iter().filter(is_person).count();
                    won += scores.iter().filter(is_person).filter(|p| truthy(&p["won"])).count();
                }
                if scores.iter().any(|p| me.is(p)) {
                    let mut record = json!({
                        "title": room["title"], "code": code, "solo": or(&room, "solo", json!(false)),
                        "ranked": mode_of(&room, result),
                    });
                    crate::lobby::update(&mut record, result.clone());
                    records.push((game_key(result), record));
                }
            }
            rated.extend(counted(&room, since).into_iter().map(|r| (mode_of(&room, &r), r)));
        }
        let (leaders, moved) = ranking(rated.iter().map(|(_, r)| r), &social);
        let own = |(key, mut record): (String, Value)| {
            record["rating"] = json!(moved.get(&key).and_then(|game| game.get(&user.id)));
            record
        };
        let mut records: Vec<Value> = records.into_iter().map(own).collect();
        let newest_first =
            |all: &mut Vec<Value>, key: &str| all.sort_by(|a, b| number(&b[key]).total_cmp(&number(&a[key])));
        newest_first(&mut rooms, "created");
        newest_first(&mut deleted, "deleted_at");
        newest_first(&mut records, "ended");
        let rules = |mode: &str| {
            let mut rules = ranked_rules();
            rules["expansions"] = json!(ranked_expansions(mode));
            (mode.to_string(), rules)
        };
        let board = |mode: &str| {
            let results = rated.iter().filter(|(of, _)| of == mode).map(|(_, r)| r);
            (mode.to_string(), json!(ranking(results, &social).0))
        };
        Ok(json!({
            "name": user.name, "admin": user.admin, "board_pools": board_pools(),
            "ranked_rules": MODES.map(rules).into_iter().collect::<Map<_, _>>(),
            "rooms": rooms, "deleted": deleted, "records": records, "leaders": leaders,
            "ranked_leaders": MODES.map(board).into_iter().collect::<Map<_, _>>(), "ranks_since": since, "champions": champion_list().clone(),
            "against_champion": { "played": played, "won": won }, "online": stats.online, "playing": stats.playing,
        }))
    }

    /// What this person did in each of their latest games, the newest first.
    pub(crate) fn played_lately(&self, user: &User) -> Result<Vec<Value>> {
        let me = Person::from(user);
        let mut games = vec![];
        for (code, room) in self.every_room()? {
            if room.get("deleted_at").is_some() {
                continue;
            }
            for result in list(&room["results"]) {
                let seat = list(&result["scores"]).iter().find(|p| me.is(p));
                if let Some(seat) = seat.filter(|_| truthy(&result["review"]) && !truthy(&result["variants"])) {
                    games.push((code.clone(), result.clone(), seat.clone()));
                }
            }
        }
        games.sort_by(|a, b| number(&b.1["ended"]).total_cmp(&number(&a.1["ended"])));
        let did = |(code, result, seat): &(String, Value, Value)| {
            let saved = read_json(&self.log_path(code, &result["round"])).ok()?;
            let at = list(&saved["players"]).iter().position(|p| p["name"] == seat["name"])?;
            let mut found = habits(&saved)?.into_iter().nth(at)?;
            found["ended"] = result["ended"].clone();
            found["points"] = seat["vp"].clone();
            found["expansions"] = result["expansions"].clone();
            Some(found)
        };
        // A log from an older version can lack something.
        Ok(games.iter().take(PLAYED).filter_map(did).collect())
    }
}

/// Every Expert so far for the page, with the time in seconds.
fn champion_list() -> &'static Value {
    static ALL: OnceLock<Value> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Value =
            serde_json::from_str(include_str!("../../seven_wonders/champions.json")).expect("champions");
        for (champion, known) in all.as_array_mut().expect("a list").iter_mut().zip(champions()) {
            champion["since"] = json!(known.since());
        }
        all
    })
}
