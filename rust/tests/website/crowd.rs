//! Many requests at once: no move is lost or made twice, and saves always match the tables.

use crate::{each, list, turn, with, Home};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use seven_wonders::accounts::Uid;
use seven_wonders::ratings::{counted, elo, EXPANSIONS};
use seven_wonders::room::Room;
use seven_wonders::rooms::{Person, AGENT_TABLES};
use seven_wonders::table::Table;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Barrier};
use std::time::Duration;

/// Start all of this at the same moment.
fn together<T: Send>(jobs: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let gate = Barrier::new(jobs);
    std::thread::scope(|scope| {
        let start = |k: usize| {
            let (gate, job) = (&gate, &job);
            scope.spawn(move || {
                gate.wait();
                job(k)
            })
        };
        let all: Vec<_> = (0..jobs).map(start).collect();
        all.into_iter().map(|one| one.join().expect("no crash")).collect()
    })
}

/// Numbers that look random and are the same every time.
fn scramble(n: &mut usize) -> usize {
    *n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *n >> 33
}

impl Home {
    fn at(&self, code: &str, op: &str, who: &str, q: Value) -> Value {
        self.send(op, who, with(json!({ "code": code }), q))
    }

    /// A new game of two people and a bot.
    fn pair(&self, host: &str, guest: &str, options: Value) -> String {
        let form = with(json!({ "capacity": 3, "mode": "random", "sides": "A" }), options);
        let code = self.done("create", host, form)["code"].as_str().unwrap().to_string();
        self.at(&code, "join", guest, json!({}));
        self.at(&code, "bot", host, json!({}));
        self.at(&code, "ready", guest, json!({ "ready": true }));
        assert_eq!(self.at(&code, "start", host, json!({}))["phase"], "playing");
        code
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.0.join(name)
    }

    /// Play one seat until the game ends, sending every move twice as a double click does.
    fn play_out(&self, who: &str, code: &str, mut luck: usize) -> Value {
        loop {
            let view = self.at(code, "sync", who, json!({}));
            if view["phase"] != "playing" {
                return view;
            }
            let choices = list(&view["actions"]).len();
            if choices == 0 || !view["pick"].is_null() {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let choice = turn(&view, scramble(&mut luck) % choices);
            let answers = [0; 2].map(|_| self.at(code, "pick", who, choice.clone()));
            assert_eq!(answers[0].get("error"), None);
            if answers[0]["step"] == view["step"] {
                assert_eq!(answers[0]["pick"], choice["index"]);
            }
        }
    }
}

#[test]
fn games_played_at_once_match_their_saves() {
    let home = Home::new();
    let people = home.people(["Ann", "Ben", "Cleo", "Dan"]);
    let mixes = [
        json!([]),
        json!(["leaders", "cities"]),
        json!(EXPANSIONS),
        json!(["armada"]),
    ];
    // Everyone also sits at a second table.
    let codes: Vec<String> = (0..4)
        .map(|i| home.pair(&people[i], &people[(i + 1) % 4], json!({ "expansions": mixes[i] })))
        .collect();
    for code in &codes {
        // Rooms from before ranked games count with any expansions.
        let mut room = home.saved(code);
        room.as_object_mut().unwrap().shift_remove("ranked");
        std::fs::write(home.file(&format!("{code}.json")), room.to_string()).unwrap();
    }
    let done = AtomicBool::new(false);
    let views = std::thread::scope(|scope| {
        scope.spawn(|| {
            // Meanwhile someone looks at the lobby, and tables leave the memory.
            while !done.load(Ordering::Relaxed) {
                home.lobby(&people[0]);
                for code in &codes {
                    home.saved(code);
                    home.server.forget_table(code);
                }
            }
        });
        let views = together(8, |k| home.play_out(&people[(k / 2 + k % 2) % 4], &codes[k / 2], k));
        done.store(true, Ordering::Relaxed);
        views
    });
    for (i, code) in codes.iter().enumerate() {
        let room = home.saved(code);
        assert_eq!(views[2 * i]["journal"], views[2 * i + 1]["journal"]);
        let table = Table::open(&Room::deserialize(&room).unwrap()).unwrap();
        assert_eq!(table.view(0, &Map::new())["journal"], views[2 * i]["journal"]);
        assert_eq!((list(&room["results"]).len(), &room["pending"]), (1, &json!({})));
    }
    // Four games that ended at about the same time all count, once each.
    let leaders = home.lobby(&people[0])["leaders"].clone();
    assert_eq!(
        list(&leaders)
            .iter()
            .map(|row| row["games"].as_u64().unwrap())
            .sum::<u64>(),
        8
    );
    let sorted: BTreeSet<&String> = codes.iter().collect();
    let results: Vec<Value> = sorted
        .into_iter()
        .flat_map(|code| counted(&home.saved(code), 0.0))
        .collect();
    let mut expected = BTreeMap::new();
    for game in elo(&results) {
        for (score, rating) in list(&game.result["scores"]).iter().zip(&game.ratings) {
            if !score["uid"].is_null() {
                expected.insert(score["name"].to_string(), rating.round_ties_even() as i64);
            }
        }
    }
    let shown = list(&leaders)
        .iter()
        .map(|row| (row["name"].to_string(), row["rating"].as_i64().unwrap()));
    assert_eq!(shown.collect::<BTreeMap<_, _>>(), expected);
}

#[test]
fn the_last_seats_go_to_one_person_each() {
    let mut home = Home::new();
    let people: Vec<String> = (0..10).map(|i| home.register(&format!("Player {i}"))).collect();
    home.open("create", &people[0], json!({ "capacity": 5, "mode": "random" }));
    let answers = together(9, |k| home.send("join", &people[k + 1], json!({})));
    let seats: Vec<u64> = answers.iter().filter_map(|answer| answer["me"].as_u64()).collect();
    assert_eq!((seats.len(), seats.iter().collect::<BTreeSet<_>>().len()), (4, 4));
    assert_eq!(home.room()["version"], 5);
    together(9, |k| home.send("leave", &people[k + 1], json!({})));
    assert_eq!(each(&home.room()["players"], "name"), json!(["Player 0"]));
}

#[test]
fn one_name_is_registered_once() {
    let home = Home::new();
    let form = json!({ "name": "Ann", "password": "test-only" });
    let answers = together(4, |_| home.send("register", "", form.clone()));
    assert_eq!(answers.iter().filter(|answer| answer.get("error").is_none()).count(), 1);
}

#[test]
fn agents_cannot_open_more_tables_than_allowed() {
    let home = Home::new();
    let opened = together(8, |k| {
        let form = json!({ "name": "Bot", "players": 3 }).to_string();
        // Each from an address of its own, because one can only open 20.
        let open = |n: usize| {
            let from = format!("203.0.113.{}", k * 10 + n);
            home.request("POST", "/agent/create", &[("X-Forwarded-For", &from)], form.as_bytes())
        };
        let replies: Vec<_> = (0..6).map(open).collect();
        let refused = replies.iter().filter(|reply| reply.status != 200);
        refused.for_each(|reply| assert!(reply.text().contains("Too many agent games"), "{}", reply.text()));
        replies.iter().filter(|reply| reply.status == 200).count()
    });
    assert_eq!(opened.iter().sum::<usize>(), AGENT_TABLES);
}

#[test]
fn a_slow_table_holds_up_nobody_else() {
    let home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let [slow, quick] = [0; 2].map(|_| home.pair(&host, &guest, json!({})));
    let first = json!({ "step": 0, "round": 1, "index": 0 });
    let (entered, inside) = mpsc::channel();
    let (release, held) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let (home, slow) = (&home, &slow);
        scope.spawn(move || {
            let _rooms = home.server.shared();
            let work = || {
                entered.send(()).unwrap();
                let _ = held.recv_timeout(Duration::from_secs(20));
                Ok(())
            };
            home.server.only_table(slow, work).unwrap();
        });
        inside.recv_timeout(Duration::from_secs(10)).unwrap();
        home.at(&quick, "pick", &guest, first.clone());
        assert_eq!(home.at(&quick, "pick", &host, first.clone())["step"], 1);
        home.lobby(&guest);
        home.done("login", "", json!({ "name": "Guest", "password": "test-only" }));
        // The same table waits its turn, so nobody sees or saves half of a move.
        let late = scope.spawn(|| home.at(slow, "sync", &guest, json!({})));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!late.is_finished());
        release.send(()).unwrap();
        assert_eq!(late.join().unwrap()["step"], 0);
    });
}

#[test]
fn a_failed_save_leaves_the_table_as_it_was() {
    let home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let code = home.pair(&host, &guest, json!({}));
    let first = json!({ "step": 0, "round": 1, "index": 0 });
    home.at(&code, "pick", &guest, first.clone());
    // The new copy cannot be written, because a folder has its name.
    let blocked = home.file(&format!("{code}.tmp"));
    std::fs::create_dir(&blocked).unwrap();
    let failed = home.at(&code, "pick", &host, first.clone());
    assert_eq!(failed["error"], "Could not process that move. Refresh to reconnect.");
    std::fs::remove_dir(&blocked).unwrap();
    let view = home.at(&code, "sync", &host, json!({}));
    assert_eq!(
        [&view["step"], &view["pick"], &view["locked"]],
        [&json!(0), &Value::Null, &json!([1])]
    );
    assert_eq!(home.at(&code, "pick", &host, first)["step"], 1);
}

/// A network drive can be busy for a moment, and even remove the old save.
#[cfg(unix)]
#[test]
fn a_save_that_fails_halfway_is_not_lost() {
    use std::os::unix::fs::PermissionsExt;
    let mut home = Home::new();
    let [ada, bo] = home.people(["Ada", "Bo"]);
    home.code = home.pair(&ada, &bo, json!({}));
    let (path, new) = (
        home.file(&format!("{}.json", home.code)),
        home.file(&format!("{}.tmp", home.code)),
    );
    // Nobody can swap files in this folder. The accounts need that too, so these moves skip the sign-in.
    let lock = |on: bool| {
        let mode = if on { 0o500 } else { 0o700 };
        std::fs::set_permissions(&home.folder.0, PermissionsExt::from_mode(mode)).unwrap();
    };
    let pick = |seat: usize| {
        let player = &home.room()["players"][seat];
        let user = Person {
            id: Uid::Account(player["uid"].as_i64().unwrap()),
            name: player["name"].as_str().unwrap().into(),
            avatar: player["avatar"].clone(),
            admin: false,
            agent: false,
            entry: None,
            rivals: vec![],
        };
        let q = json!({ "op": "pick", "code": home.code, "step": 0, "round": 1, "index": 0 });
        let _rooms = home.server.shared();
        home.server
            .only_table(&home.code, || home.server.room_action(&q, &user))
    };
    std::fs::write(&new, "").unwrap();
    lock(true);
    let first = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(120));
            lock(false);
        });
        pick(0)
    });
    assert_eq!(first.unwrap()["pick"], 0);
    assert!(path.is_file() && !new.exists());

    // It stays busy. The move is in the new copy, so the game comes back with it.
    std::fs::write(&new, "").unwrap();
    lock(true);
    let second = pick(1);
    lock(false);
    assert!(second.is_err());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(each(&home.lobby(&ada)["rooms"], "code"), json!([home.code]));
    std::fs::rename(&path, &new).unwrap();
    let view = home.done("sync", &ada, json!({}));
    assert_eq!((&view["phase"], &view["step"]), (&json!("playing"), &json!(1)));

    // A copy that was not written in full does not count as a save.
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&new, "{\"phase\": \"pla").unwrap();
    assert!(home.refused("sync", &ada, json!({})).contains("No game found"));
}

#[test]
fn two_requests_can_put_a_save_back_at_once() {
    let home = Home::new();
    let (path, new) = (home.file("ABCDE.json"), home.file("ABCDE.tmp"));
    for _ in 0..50 {
        let _ = std::fs::remove_file(&path);
        std::fs::write(&new, "{\"phase\": \"lobby\"}").unwrap();
        let found = together(4, |_| home.server.saved_room("ABCDE", "gone").unwrap()["phase"].clone());
        assert_eq!(found, ["lobby"; 4]);
    }
}

#[test]
fn deleting_renaming_and_waiting_during_play() {
    let home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let admin = home.admin("Admin");
    let codes: Vec<String> = (0..6).map(|_| home.pair(&host, &guest, json!({}))).collect();
    let (gone, kept) = codes.split_at(2);
    let stop = AtomicBool::new(false);
    let going = || !stop.load(Ordering::Relaxed);
    let player = |who: &str, mut luck: usize| {
        while going() {
            let code = &codes[scramble(&mut luck) % 6];
            let view = home.at(code, "sync", who, json!({}));
            let choices = view["actions"].as_array().map_or(0, Vec::len);
            if choices > 0 && view["pick"].is_null() {
                home.at(code, "pick", who, turn(&view, 0));
            }
            home.at(code, "chat", who, json!({ "message": "Hello" }));
        }
    };
    let names = || {
        for i in 0..12 {
            home.done("profile", &guest, json!({ "name": format!("Guest {i}"), "avatar": i }));
        }
    };
    let deletions = || {
        for code in gone {
            for op in ["delete", "restore", "delete"] {
                // The room can change between reading its version and sending it.
                let sent = || {
                    let room = home.saved(code);
                    let form = json!({ "confirm": "DELETE", "created": room["created"], "version": room["version"] });
                    home.at(code, op, &admin, form).get("error").is_none()
                };
                while !sent() {}
            }
        }
        home.wait(31.0 * 86400.0); // their 30 days are over
        while gone.iter().any(|code| home.file(&format!("{code}.json")).exists()) {
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    std::thread::scope(|scope| {
        for (k, who) in [&host, &guest, &host, &guest].into_iter().enumerate() {
            let player = &player;
            scope.spawn(move || player(who, k));
        }
        for code in &codes {
            let (home, host) = (&home, &host);
            // The answer comes when the room changes or disappears.
            scope.spawn(move || {
                while going() {
                    let view = home.at(code, "sync", host, json!({}));
                    if view.get("error").is_some() {
                        return;
                    }
                    home.at(code, "sync", host, json!({ "version": view["version"], "wait": 1 }));
                }
            });
        }
        scope.spawn(|| {
            while going() {
                home.server.close_empty_rooms().unwrap();
                home.server.erase_old_rooms().unwrap();
                home.lobby(&admin);
            }
        });
        let changes = [scope.spawn(names), scope.spawn(deletions)];
        let done = changes.map(|change| change.join());
        stop.store(true, Ordering::Relaxed);
        done.into_iter().for_each(|change| change.expect("no crash"));
    });
    let files = std::fs::read_dir(&home.folder.0)
        .unwrap()
        .map(|file| file.unwrap().path());
    let left = files.filter(|path| path.extension().is_some_and(|kind| kind == "json"));
    let left: BTreeSet<String> = left
        .map(|path| path.file_stem().unwrap().to_str().unwrap().into())
        .collect();
    assert_eq!(left, kept.iter().cloned().collect());
    for code in kept {
        let room = home.saved(code);
        assert_eq!(room["players"][1]["name"], "Guest 11");
        let view = home.at(code, "sync", &host, json!({}));
        assert_eq!(view["step"], list(&room["log"]).len());
        home.server.forget_table(code);
        assert_eq!(home.at(code, "sync", &host, json!({}))["journal"], view["journal"]);
    }
    let channels = crate::common::folder::rows(&home.database(), "SELECT DISTINCT channel FROM messages");
    assert!(
        list(&channels)
            .iter()
            .all(|row| left.contains(row[0].as_str().unwrap())),
        "{channels}"
    );
}
