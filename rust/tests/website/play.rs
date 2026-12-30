//! Games between people: choices, people who leave or go quiet, and what stays afterwards.

use crate::{each, keys, list, turn, Home};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[test]
fn solo_game() {
    let mut home = Home::new();
    let host = home.register("Host");
    let form = |more: Value| crate::with(json!({ "capacity": 4, "mode": "random" }), more);
    for wrong in [
        json!({ "bots": 4 }),
        json!({ "bots": -1 }),
        json!({ "bots": "2" }),
        json!({ "bots": 2, "strategy": "best" }),
    ] {
        home.refused("create", &host, form(wrong));
    }
    assert_eq!(home.lobby(&host)["rooms"], json!([]));
    let game = home.open("create", &host, form(json!({ "bots": 3, "sides": "A" })));
    assert_eq!(
        (&game["phase"], list(&game["hand"]).len(), &game["step"]),
        (&json!("playing"), 7, &json!(0))
    );
    assert_eq!(home.pick(&host)["step"], 1);
}

#[test]
fn a_refresh_waits_for_the_next_change() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open(
        "create",
        &host,
        json!({ "capacity": 3, "mode": "random", "sides": "A" }),
    );
    let version = home.done("join", &guest, json!({}))["version"].as_u64().unwrap();
    std::thread::scope(|scope| {
        let start = Instant::now();
        let news = scope.spawn(|| home.done("sync", &guest, json!({ "version": version, "wait": 8 })));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!news.is_finished());
        // Others are not held up by the waiting request.
        assert_eq!(home.done("bot", &host, json!({}))["version"], version + 1);
        assert_eq!(list(&news.join().unwrap()["players"]).len(), 3);
        assert!(start.elapsed() < Duration::from_secs(5));
    });
    let start = Instant::now();
    let same = home.done("sync", &guest, json!({ "version": version + 1, "wait": 0.3 }));
    assert_eq!(same, json!({ "unchanged": true, "deadline": null }));
    assert!(start.elapsed() > Duration::from_millis(250));
}

#[test]
fn views_follow_pending_picks_and_replay_from_the_save() {
    let (home, [host, guest, third], first) = Home::three(json!({ "sides": "A" }));
    let other = home.done("sync", &guest, json!({}));
    home.pick(&guest);
    let waiting = home.done("sync", &host, json!({}));
    assert_eq!((&waiting["pick"], &waiting["locked"]), (&Value::Null, &json!([1])));
    assert_eq!((&waiting["hand"], waiting.get("suggestion")), (&first["hand"], None));
    let picked = home.done("sync", &guest, json!({}));
    assert_eq!((&picked["pick"], &picked["hand"]), (&json!(0), &other["hand"]));
    home.server.forget_table(&home.code);
    let restored = home.done("sync", &guest, json!({}));
    assert_eq!(
        (&restored["pick"], &restored["actions"]),
        (&json!(0), &picked["actions"])
    );
    home.pick(&third);
    assert_eq!(home.pick(&host)["step"], 1);
    assert!(home.done("sync", &guest, json!({}))["pick"].is_null());
}

/// The server keeps 64 tables in memory. The oldest one leaves, and comes back from its save.
#[test]
fn a_game_goes_on_after_many_others() {
    let mut home = Home::new();
    let [host] = home.people(["Host"]);
    let start = json!({ "mode": "random", "sides": "A" });
    home.with_bots(&host, start.clone());
    home.pick(&host);
    let (first, before) = (home.code.clone(), home.done("sync", &host, json!({})));
    for k in 0..65 {
        if k % 10 == 0 {
            home.wait(601.0); // nobody can open many games at once
        }
        home.with_bots(&host, start.clone());
    }
    home.code = first;
    let after = home.done("sync", &host, json!({}));
    for part in ["round", "step", "hand", "players", "journal"] {
        assert_eq!(after[part], before[part], "{part}");
    }
    home.finish(&host, after);
}

#[test]
fn a_choice_can_change_until_everyone_has_chosen() {
    let (home, people, first) = Home::three(json!({ "sides": "A" }));
    let host = &people[0];
    for index in [1, 0, 2] {
        assert_eq!(home.done("pick", host, turn(&first, index))["pick"], index);
    }
    home.refused("pick", host, turn(&first, 999));
    assert!(home.done("undo", host, turn(&first, 0))["pick"].is_null());
    let mut view = Value::Null;
    for key in &people {
        view = home.done("pick", key, turn(&first, 0));
    }
    assert_eq!(view["step"], 1);
    home.refused("pick", host, turn(&first, 1));
}

#[test]
fn pinging_the_player_everyone_waits_for() {
    let (home, [host, guest, third], _) = Home::three(json!({ "sides": "A" }));
    home.pick(&host);
    assert_eq!(home.pick(&guest)["waiting"], json!([2]));
    home.refused("ping", &host, json!({ "seat": 1 }));
    assert!(home.done("ping", &host, json!({ "seat": 2 }))["ping"].is_null());
    home.refused("ping", &guest, json!({ "seat": 2 }));
    assert_eq!(home.done("sync", &third, json!({}))["ping"]["by"], "Host");
    home.wait(11.0);
    home.done("ping", &guest, json!({ "seat": 2 }));
    let view = home.pick(&third);
    assert_eq!((&view["waiting"], &view["ping"]), (&json!([0, 1, 2]), &Value::Null));
}

#[test]
fn bot_covers_for_a_player_who_leaves() {
    let (home, [host, guest, third], _) = Home::three(json!({ "sides": "A" }));
    home.pick(&guest);
    home.pick(&third);
    // The host was the last to decide, so leaving moves the game on.
    assert_eq!(home.done("leave", &host, json!({}))["left"], true);
    let view = home.done("sync", &guest, json!({}));
    assert_eq!(
        (&view["step"], &view["journal"][0]["covered"]),
        (&json!(1), &json!([0]))
    );
    assert_eq!(view["players"][0]["away"], "left");
    home.pick(&guest);
    assert_eq!(home.pick(&third)["step"], 2);
    // A page left open keeps polling, but only opening the game takes the seat back.
    home.done("sync", &host, json!({ "version": 0 }));
    assert_eq!(home.done("sync", &guest, json!({}))["players"][0]["away"], "left");
    assert_eq!(home.done("sync", &host, json!({}))["back"], true);
    home.pick(&guest);
    assert_eq!(home.pick(&third)["step"], 2);
    assert_eq!(home.pick(&host)["step"], 3);
    // Restoring the save keeps the record of what the bot played.
    home.server.forget_table(&home.code);
    let journal = &home.done("sync", &guest, json!({}))["journal"];
    assert_eq!(each(journal, "covered"), json!([[0], [0], []]));
}

#[test]
fn bot_covers_for_an_offline_player() {
    let (home, [host, guest, third], _) = Home::three(json!({ "sides": "A" }));
    home.pick(&guest);
    home.pick(&third);
    home.only_these_stay([&guest, &third]);
    let view = home.done("sync", &guest, json!({}));
    assert_eq!(
        (&view["step"], &view["players"][0]["away"]),
        (&json!(1), &json!("offline"))
    );
    assert_eq!(view["players"][2].get("away"), None);
    // An open page that reconnects gets the seat back by itself.
    let back = home.done("sync", &host, json!({ "version": view["version"] }));
    assert_eq!((&back["back"], back["players"][0].get("away")), (&json!(true), None));
}

#[test]
fn everyone_gets_time_to_return_to_a_quiet_game() {
    let (home, [_, guest, third], _) = Home::three(json!({ "sides": "A" }));
    let away = || each(&home.done("sync", &guest, json!({}))["players"], "away");
    home.wait(9999.0);
    assert_eq!(away(), json!([null, null, null]));
    // Someone who stays away while others are here is covered.
    home.only_these_stay([&guest, &third]);
    assert_eq!(away(), json!(["offline", null, null]));
}

#[test]
fn game_waits_when_everyone_leaves() {
    let (home, people, _) = Home::three(json!({ "sides": "A", "pace": "blitz" }));
    for key in &people {
        home.done("leave", key, json!({}));
    }
    let room = home.room();
    assert_eq!((&room["phase"], &room["log"]), (&json!("playing"), &json!([])));
    home.wait(600.0); // the clock ran out long ago
    let view = home.done("sync", &people[1], json!({}));
    assert_eq!(view["step"], 0);
    assert!(view["deadline"].as_f64() > view["now"].as_f64());
    home.finish(&people[1], view);
    home.done("sync", &people[0], json!({}));
    let next = home.done("rematch", &people[0], json!({}));
    assert_eq!(each(&next["players"], "name"), json!(["Host", "Guest"]));
}

#[test]
fn rematch_deals_a_new_game() {
    let (home, [host, guest, third], view) = Home::three(json!({ "sides": "A" }));
    let others = [&guest, &third];
    for key in others {
        home.done("leave", key, json!({}));
    }
    home.finish(&host, view);
    for key in others {
        home.done("sync", key, json!({}));
    }
    home.done("rematch", &host, json!({}));
    for key in others {
        home.done("ready", key, json!({ "ready": true }));
    }
    let view = home.done("start", &host, json!({}));
    assert_eq!(
        [&view["phase"], &view["step"], &view["round"]],
        [&json!("playing"), &json!(0), &json!(2)]
    );
}

/// Everyone leaves, and the host returns. Whoever had chosen before must not choose again.
#[test]
fn returning_moves_the_game_on() {
    for (options, step) in [(json!({ "sides": "A" }), 1), (json!({}), 0)] {
        let (home, people, view) = Home::three(options);
        if view["phase"] == "setup" {
            let wonder = &keys(&view["wonders"])[0];
            home.done("side", &people[0], json!({ "round": 1, "wonder": wonder, "side": "A" }));
        } else {
            home.pick(&people[0]);
        }
        for key in &people {
            home.done("leave", key, json!({}));
        }
        let view = home.done("sync", &people[0], json!({}));
        assert_eq!((&view["phase"], &view["step"]), (&json!("playing"), &json!(step)));
    }
}

#[test]
fn an_empty_game_is_kept_for_its_players() {
    let (home, [host, ..], _) = Home::three(json!({ "sides": "A" }));
    let other = home.register("Other");
    let rooms = |who: &str| list(&home.lobby(who)["rooms"]).len();
    assert_eq!(rooms(&other), 1);
    home.wait(601.0);
    home.server.close_empty_rooms().unwrap();
    assert_eq!((rooms(&other), rooms(&host)), (0, 1));
    assert_eq!(home.done("sync", &host, json!({}))["phase"], "playing");
}

#[test]
fn leaving_while_choosing_sides() {
    let (home, [host, guest, third], view) = Home::three(json!({}));
    assert_eq!(view["phase"], "setup");
    for key in [&host, &third] {
        let wonder = keys(&home.done("sync", key, json!({}))["wonders"]).remove(0);
        home.done("side", key, json!({ "round": 1, "wonder": wonder, "side": "B" }));
    }
    home.done("leave", &guest, json!({}));
    let view = home.done("sync", &host, json!({}));
    assert_eq!(view["phase"], "playing");
    let sides = [0, 2].map(|seat| &view["cities"][seat]["wonder_side"]);
    assert_eq!(sides, ["B", "B"]);
}

#[test]
fn random_setup() {
    let mut home = Home::new();
    let host = home.register("Solo");
    let setup = home.with_bots(&host, json!({ "mode": "random", "pace": "blitz" }));
    assert_eq!((&setup["chosen"], &setup["deadline"]), (&json!([1, 2]), &Value::Null));
    let wonders = each(&setup["players"], "wonder");
    let [a, b, c] = list(&wonders) else { panic!("{wonders}") };
    assert!(a != b && b != c && a != c);
    let view = home.done("side", &host, json!({ "wonder": a, "side": "B", "round": 1 }));
    assert_eq!(view["cities"][0]["wonder_side"], "B");
    assert!(view["deadline"].is_f64());
    let end = home.finish(&host, view);
    home.done("rematch", &host, json!({}));
    let replay = home.done("review", &host, json!({ "round": 1 }))["review"].clone();
    assert_eq!(replay["journal"], end["journal"]);
    for secret in ["seed", "log", "pending", "hand", "reserve"] {
        assert_eq!(replay.get(secret), None, "{secret}");
    }
    let outsider = home.register("Outsider");
    home.refused("review", &outsider, json!({ "round": 1 }));
    assert_eq!(home.lobby(&outsider)["records"], json!([]));
    let setup = home.done("start", &host, json!({}));
    let player = &setup["players"][0];
    assert!(player["side"].is_null());
    home.refused(
        "side",
        &host,
        json!({ "round": 1, "wonder": player["wonder"], "side": "A" }),
    );
}

#[test]
fn four_people() {
    let mut home = Home::new();
    let people = home.people(["User A", "User B", "User C", "User D"]);
    let form = json!({ "password": "test-only", "expansions": ["leaders", "cities"] });
    let host = home.open("create", &people[0], form);
    home.rewrite(|room| {
        room.as_object_mut().unwrap().shift_remove("ranked"); // a room from before ranked games
    });
    home.refused("join", &people[1], json!({ "password": "bad" }));
    assert_eq!(home.send("sync", "bad", json!({}))["signedOut"], true);
    for key in &people[1..] {
        home.done("join", key, json!({ "password": "test-only" }));
    }
    home.refused("start", &people[1], json!({}));
    home.refused("start", &people[0], json!({}));
    let wonder = &keys(&host["wonders"])[0];
    home.done("seat", &people[0], json!({ "wonder": wonder, "side": "B" }));
    home.refused("seat", &people[1], json!({ "wonder": wonder, "side": "A" }));
    for key in &people[1..] {
        home.done("ready", key, json!({ "ready": true }));
    }
    let mut view = home.choose_sides(&people);
    assert_eq!(
        (&view["decision"], &view["cities"][0]["wonder_side"]),
        (&json!("draft"), &json!("B"))
    );
    let guest = home.done("sync", &people[1], json!({}));
    let known = keys(&view["cards"]);
    assert!(list(&guest["hand"])
        .iter()
        .all(|card| !known.contains(&card.as_str().unwrap().into())));
    for secret in ["seed", "password", "log", "token", "pending"] {
        assert_eq!(guest.get(secret), None, "{secret}");
    }
    assert!(list(&guest["players"]).iter().all(|player| player.get("key").is_none()));
    home.done("pick", &people[0], turn(&view, 0));
    let seen = home.done("sync", &people[1], json!({})).to_string();
    assert!(!seen.contains(view["hand"][0].as_str().unwrap()));
    home.server.forget_table(&home.code);
    assert_eq!(home.done("sync", &people[0], json!({}))["pick"], 0);
    assert!(home.done("undo", &people[0], turn(&view, 0))["pick"].is_null());
    while view["phase"] == "playing" {
        let step = view["step"].as_u64().unwrap();
        assert!(step < 80);
        // Everyone chooses at the same moment.
        std::thread::scope(|scope| {
            for seat in list(&view["acting"]) {
                let (home, key, choice) = (&home, &people[seat.as_u64().unwrap() as usize], turn(&view, 0));
                scope.spawn(move || home.done("pick", key, choice));
            }
        });
        view = home.done("sync", &people[0], json!({}));
        assert!(view["step"].as_u64().unwrap() > step);
        if step == 0 {
            home.refused("pick", &people[0], json!({ "index": 0, "step": 0, "round": 1 }));
        }
    }
    assert_eq!((&view["phase"], &view["age"]), (&json!("finished"), &json!(3)));
    assert_eq!(list(&view["cities"]).len(), 4);
    let lobby = home.lobby(&people[2]);
    assert_eq!((list(&lobby["records"]).len(), list(&lobby["leaders"]).len()), (1, 4));
    for row in list(&lobby["leaders"]) {
        assert_eq!(row["wins"], (row["recent"][0][0] == 1) as u8);
    }
    let record = home.lobby(&people[0])["records"][0].clone();
    for score in list(&record["scores"]) {
        assert_eq!(score["breakdown"]["total"], score["vp"]);
        assert_eq!(score["science"]["points"], score["breakdown"]["science"]);
    }
    assert_eq!(home.done("rematch", &people[0], json!({}))["round"], 2);
    assert_eq!(home.lobby(&people[0])["records"][0], record);
    assert_eq!(home.done("sync", &people[1], json!({}))["phase"], "lobby");
}

#[test]
fn a_game_over_days_waits_for_its_players() {
    let mut home = Home::new();
    let [ada, ben] = home.people(["Ada", "Ben"]);
    let form = json!({ "capacity": 3, "bots": 1, "mode": "random", "sides": "A", "pace": "days" });
    home.open("create", &ada, form);
    home.done("join", &ben, json!({}));
    home.done("ready", &ben, json!({ "ready": true }));
    let view = home.done("start", &ada, json!({}));
    assert!(view["deadline"].as_f64().unwrap() > home.server.now() + 80000.0);
    let turns = || [&ada, &ben].map(|who| home.lobby(who)["rooms"][0]["turn"] == true);
    assert_eq!(turns(), [true, true]);
    home.pick(&ada);
    assert_eq!(turns(), [false, true]);
    home.only_these_stay([&ada, &ada]);
    let view = home.done("sync", &ada, json!({}));
    assert_eq!(
        (&view["step"], each(&view["players"], "away")),
        (&json!(0), json!([null, null, null]))
    );
    home.wait(86400.0);
    assert_eq!(home.done("sync", &ada, json!({}))["step"], 1);
}

/// The quality of someone's choices counts in the rating of their first games.
#[test]
fn a_finished_game_keeps_how_good_the_choices_were() {
    let mut home = Home::new();
    let host = home.register("Host");
    let form = json!({ "capacity": 3, "sides": "A", "mode": "random", "expansions": [] });
    let mut view = home.with_bots(&host, form);
    while view["phase"] == "playing" {
        assert_eq!(view.get("judged"), None);
        view = home.pick(&host);
    }
    let room = home.room();
    for score in list(&room["results"][0]["scores"]) {
        assert_eq!(score.get("gap").is_some(), !score["uid"].is_null(), "{score}");
    }
    assert_eq!(room.get("judged"), None);
}
