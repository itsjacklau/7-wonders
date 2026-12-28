//! Games against bots, the coach, bots that think ahead, and the report and review after a game.

use crate::common::site::Family;
use crate::{ask, each, list, turn, with, Home};
use serde::Deserialize;
use serde_json::{json, Value};
use seven_wonders::ratings::EXPANSIONS;
use seven_wonders::room::Room;
use seven_wonders::table::Table;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Ada has finished a practice game for three.
fn finished(options: Value) -> (Home, String, Value) {
    let mut home = Home::of(Family::with(|config| {
        config.program = env!("CARGO_BIN_EXE_seven-wonders").into()
    }));
    let ada = home.register("Ada");
    let view = home.open("practice", &ada, with(json!({ "capacity": 3 }), options));
    let view = home.finish(&ada, view);
    (home, ada, view)
}

fn kept(home: &Home, name: &str) -> PathBuf {
    home.folder.0.join("reviews").join(format!("{}-{name}.json", home.code))
}

#[test]
fn leaving_a_practice_game_ends_it() {
    let mut home = Home::new();
    let host = home.register("Athena");
    home.open("practice", &host, json!({ "capacity": 3 }));
    assert_eq!(home.done("leave", &host, json!({}))["left"], true);
    assert_eq!(home.lobby(&host)["rooms"], json!([]));
    home.refused("sync", &host, json!({}));
}

#[test]
fn coach_helps_only_in_practice() {
    let mut home = Home::new();
    let host = home.register("Athena");
    let form = json!({ "capacity": 5, "strategy": "random", "expansions": ["leaders", "cities"] });
    let view = home.open("practice", &host, form);
    assert_eq!(list(&view["players"]).len(), 5);
    assert_eq!(view["expansions"], json!(["base", "cities", "leaders"]));
    let wonder = &view["players"][view["me"].as_u64().unwrap() as usize]["wonder"];
    let view = home.done("side", &host, json!({ "round": 1, "wonder": wonder, "side": "B" }));
    let (coach, choices) = (&view["coach"], list(&view["actions"]).len() as u64);
    let chance = coach["chance"].as_f64().unwrap();
    assert!(0.0 < chance && chance < 1.0);
    assert_eq!(coach["moves"][0]["index"], view["suggestion"]);
    assert!(list(&coach["moves"])
        .iter()
        .all(|m| m["index"].as_u64().unwrap() < choices));
    let other = home.restarted(|config| config.coach = "none".into());
    let without = ask(&other, "sync", &host, json!({ "code": home.code })).unwrap();
    assert_eq!((&without["phase"], without.get("coach")), (&json!("playing"), None));
    home.refused("practice", &host, json!({ "capacity": 9 }));
    let form = json!({ "title": "Friends", "capacity": 3, "bots": 2, "mode": "random", "sides": "A" });
    let table = home.done("create", &host, form);
    assert_eq!(table["phase"], "playing");
    assert_eq!((table.get("coach"), table.get("suggestion")), (None, None));
}

#[test]
fn solo_practice_is_private_and_unranked() {
    let mut home = Home::new();
    let [host, other] = home.people(["Athena", "Guest"]);
    let mut view = home.open("practice", &host, json!({}));
    assert_eq!((&view["solo"], &view["phase"]), (&json!(true), &json!("playing")));
    assert_eq!(view["expansions"], json!(["base"]));
    assert_eq!(each(&view["players"], "strategy"), json!([null, "greedy", "greedy"]));
    let names = each(&view["players"], "name");
    let [a, b, c] = list(&names) else { panic!("{names}") };
    assert!(a != b && b != c && a != c); // also when a person has the name of a bot
    assert_eq!(home.lobby(&other)["rooms"], json!([]));
    home.refused("inspect", &other, json!({}));
    home.refused("join", &other, json!({}));
    let same = home.done("sync", &host, json!({}));
    assert_eq!(
        [&same["hand"], &same["suggestion"]],
        [&view["hand"], &view["suggestion"]]
    );
    while view["phase"] == "playing" {
        let choice = &view["actions"][view["suggestion"].as_u64().unwrap() as usize];
        assert!(list(&view["hand"]).contains(&choice["name"]) && view["pick"].is_null());
        view = home.done("pick", &host, turn(&view, choice["index"].as_u64().unwrap() as usize));
    }
    assert_eq!((&view["phase"], view.get("suggestion")), (&json!("finished"), None));
    let lobby = home.lobby(&host);
    assert_eq!((&lobby["leaders"], list(&lobby["records"]).len()), (&json!([]), 1));
    let replay = home.done("review", &host, json!({ "round": 1 }));
    assert_eq!(replay["review"]["journal"], view["journal"]);
    let again = home.done("rematch", &host, json!({}));
    assert_eq!(
        [&again["phase"], &again["round"], &again["solo"]],
        [&json!("playing"), &json!(2), &json!(true)]
    );
}

#[test]
fn games_of_the_former_campaign_and_challenge_can_still_be_played() {
    for (extra, coins) in [
        (json!({ "daily": { "day": "2026-12-25", "seed": 7 } }), 0),
        (json!({ "campaign": { "chapter": 1 }, "purse": 3 }), 3),
    ] {
        let mut home = Home::new();
        let ada = home.register("Ada");
        home.open("practice", &ada, json!({ "capacity": 3 }));
        home.rewrite(|room| *room = with(room.take(), extra));
        let view = home.done("sync", &ada, json!({}));
        let opening = |view: &Value| [0, 1].map(|seat| view["opening"][seat].as_i64().unwrap());
        assert_eq!(opening(&view), [3 + coins, 3]);
        home.finish(&ada, view);
        let again = home.done("rematch", &ada, json!({}));
        assert_eq!((&again["phase"], opening(&again)), (&json!("playing"), [3, 3]));
        home.refused("daily", &ada, json!({}));
    }
}

#[test]
fn another_try_starts_at_your_choice_and_changes_nothing_else() {
    let (mut home, ada, _) = finished(json!({}));
    let ben = home.register("Ben");
    let before = home.room();
    // A bot with an uploaded network keeps it.
    home.rewrite(|room| {
        room["players"][1] = with(room["players"][1].take(), json!({ "strategy": "neural", "network": 7 }))
    });
    let saved = home.room();
    home.refused("branch", &ben, json!({ "step": 7 }));
    home.refused("branch", &ada, json!({ "step": 999 }));
    let old = home.code.clone();
    // Its file is gone, so only the seats can be compared here.
    let answer = home.send("branch", &ada, json!({ "step": 7 }));
    let copy = std::fs::read_dir(&home.folder.0).unwrap().filter_map(|file| {
        let name = file.unwrap().file_name().into_string().unwrap();
        name.strip_suffix(".json").filter(|code| *code != old).map(String::from)
    });
    let copy: Vec<String> = copy.collect();
    assert_eq!(copy.len(), 1, "{answer}");
    assert_eq!(
        each(&home.saved(&copy[0])["players"], "network"),
        json!([null, 7, null])
    );
    assert_eq!(home.room(), saved);
    home.put_back(&before);
    let again = home.open("branch", &ada, json!({ "step": 7 }));
    assert_eq!(
        [&again["step"], &again["solo"], &again["phase"]],
        [&json!(7), &json!(true), &json!("playing")]
    );
    assert_ne!(home.code, old);
    assert_eq!(home.saved(&old), before);
    home.refused("branch", &ada, json!({ "step": 0 })); // this one is not over
    home.finish(&ada, again);
}

#[test]
fn bots_that_think_ahead_choose_the_same() {
    let everything = [&["base"][..], &EXPANSIONS].concat();
    for (strategy, expansions) in [
        ("neural", &["base"][..]),
        ("neural", &everything[..]),
        ("adaptive", &everything[..]),
    ] {
        let play = |ahead: bool| {
            let player = |i: usize| {
                let level = if i > 0 { strategy } else { "adaptive" };
                json!({ "name": i.to_string(), "bot": i > 0, "strategy": level, "wonder": "", "side": "A" })
            };
            let mut room = json!({
                "players": (0..4).map(player).collect::<Vec<_>>(), "seed": 1, "expansions": expansions, "log": [],
                "pending": {}, "rules_revision": 6, "variants": [], "judged": {}, "phase": "playing",
            });
            let mut table = Table::open(&Room::deserialize(&room).unwrap()).unwrap();
            table.resolve(&mut room).unwrap();
            while room["phase"] == "playing" {
                let mut thoughts = 0;
                while ahead && table.think_ahead(true) {
                    thoughts += 1;
                }
                let bots = table.game.acting().iter().filter(|i| **i > 0).count();
                assert!(!ahead || thoughts >= bots);
                room["pending"]["0"] = json!(0);
                table.resolve(&mut room).unwrap();
            }
            assert!(!table.think_ahead(true));
            (room["log"].clone(), room["judged"].clone())
        };
        let (now, before) = (play(false), play(true));
        assert!(now == before, "{strategy} {expansions:?}");
        assert!(!list(&now.1["0"]).is_empty());
    }
}

#[test]
fn the_server_thinks_ahead_at_a_table_that_waits() {
    let mut home = Home::new();
    let ada = home.register("Ada");
    let view = home.open("practice", &ada, json!({ "capacity": 3 }));
    let think = |home: &Home| home.server.think(&home.code, false).unwrap();
    assert_eq!([think(&home), think(&home), think(&home)], [true, true, false]); // two bots
    assert_eq!(home.pick(&ada)["step"], view["step"].as_u64().unwrap() + 1);
    assert_eq!([think(&home), think(&home), think(&home)], [true, true, false]);
    assert!(!home.server.think("NOONE", true).unwrap());
    // It also does so by itself, soon after a turn began.
    home.server.start_work();
    home.open("practice", &ada, json!({ "capacity": 3 }));
    std::thread::sleep(Duration::from_secs(3));
    assert!(!think(&home));
}

#[test]
fn every_game_of_a_room_keeps_its_report() {
    let (home, ada, view) = finished(json!({}));
    let ben = home.register("Ben");
    let first = json!({ "round": 1, "step": 7 });
    let hints = home.done("hints", &ada, first.clone())["hints"].clone();
    // The game is still on the table.
    assert_eq!(home.done("report", &ada, first.clone())["room"]["code"], home.code);
    let again = home.done("rematch", &ada, json!({}));
    assert_eq!(home.finish(&ada, again)["reports"], json!([1, 2]));
    let report = || home.done("report", &ada, first.clone())["report"].clone();
    let found = report();
    for key in ["journal", "habits", "me", "round", "expansions", "ratings"] {
        assert_eq!(found[key], view[key], "{key}");
    }
    let points = |view: &Value| each(&view["cities"], "score_breakdown");
    assert_eq!(points(&found), points(&view));
    assert_eq!([&found["kept"], &found["reviewable"]], [&json!(true), &json!(true)]);
    assert_eq!(found.get("seed"), None);
    assert_eq!(home.done("hints", &ada, first.clone())["hints"], hints);
    assert_eq!(home.done("branch", &ada, first.clone())["step"], 7);
    for op in ["report", "hints", "costly", "branch"] {
        home.refused(op, &ben, first.clone());
        home.refused(op, &ada, json!({ "round": 3, "step": 7 }));
    }
    // Rematches before version 1.51 kept only the replay, and the hints if someone had seen them.
    std::fs::remove_file(kept(&home, "1-game")).unwrap();
    let found = report();
    assert_eq!([&found["kept"], &found["reviewable"]], [&json!(false), &json!(true)]);
    assert_eq!(home.done("hints", &ada, first.clone())["hints"], hints);
    for op in ["costly", "branch"] {
        home.refused(op, &ada, first.clone());
    }
    std::fs::remove_file(kept(&home, "1-hints-0")).unwrap();
    assert_eq!(report()["reviewable"], false);
    home.refused("hints", &ada, first);
}

#[test]
fn the_review_runs_beside_the_server_and_keeps_its_result() {
    let (mut home, ada, view) = finished(json!({ "variants": ["ambitions"] }));
    let (ben, boss) = (home.register("Ben"), home.admin("Boss"));
    assert_eq!(view["reviewable"], true);
    let costly = |home: &Home| home.done("costly", &ada, json!({}))["costly"].clone();
    assert_eq!(costly(&home), json!({ "done": false }));
    let (path, begun) = (kept(&home, "1-choices-0"), Instant::now());
    while !path.is_file() && begun.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(costly(&home)["total"], 18);
    home.refused("costly", &ben, json!({}));
    // An admin deletes the room. After its 30 days the work stops and nothing of it is left.
    let room = home.lobby(&boss)["rooms"][0].clone();
    home.done("delete", &boss, crate::consent(&room));
    home.wait(31.0 * 86400.0);
    home.server.erase_old_rooms().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!path.exists());
    // A result that is there is not worked out again.
    let view = home.open("practice", &ada, json!({ "capacity": 3 }));
    assert_eq!(home.finish(&ada, view)["choices_started"], false);
    let done = json!({ "done": true, "turns": [] });
    std::fs::write(kept(&home, "1-choices-0"), done.to_string()).unwrap();
    assert_eq!(costly(&home), done);
    assert_eq!(home.done("sync", &ada, json!({}))["choices_started"], true);
}

#[test]
fn the_review_points_at_turns_at_once_and_only_for_that_player() {
    let (home, ada, view) = finished(json!({}));
    let ben = home.register("Ben");
    let hints = || home.done("hints", &ada, json!({}))["hints"].clone();
    let found = hints();
    assert_eq!(found["total"], 18);
    assert!(list(&found["turns"]).len() <= 3);
    for turn in list(&found["turns"]) {
        assert_ne!(turn["chose"], turn["other"]);
        assert!(list(&turn["hand"]).contains(&turn["chose"]["name"]));
        for key in ["cities", "age", "turn", "war", "outlook"] {
            assert!(turn["seen"].get(key).is_some(), "{key}");
        }
    }
    assert_eq!(hints(), found);
    home.refused("hints", &ben, json!({}));
    let habits = list(&view["habits"]);
    let number = |v: &Value| v.as_i64().unwrap();
    assert_eq!(habits.iter().map(|h| number(&h["trade"])).sum::<i64>(), 0); // what one pays, another gets
    for (seat, habit) in habits.iter().enumerate() {
        let moves = list(&view["journal"]).iter().flat_map(|event| list(&event["moves"]));
        let sold = moves.filter(|m| m["kind"] == "discard" && m["seat"] == seat).count();
        assert_eq!(habit["sold"], sold);
        let ages: i64 = list(&habit["ages"]).iter().map(number).sum();
        let total = number(&view["cities"][seat]["score_breakdown"]["total"]);
        assert_eq!(ages + number(&view["opening"][seat]) / 3, total);
    }
    let played = home.done("played", &ada, json!({}))["played"].clone();
    for (key, value) in habits[0].as_object().unwrap() {
        assert_eq!(played[0][key], *value, "{key}");
    }
    assert_eq!(home.done("played", &ben, json!({}))["played"], json!([]));
}

#[test]
fn the_review_follows_the_expert_setting() {
    let (home, ada, _) = finished(json!({}));
    let other = home.restarted(|config| config.coach = "999".into());
    for op in ["costly", "hints"] {
        let why = ask(&other, op, &ada, json!({ "code": home.code })).unwrap_err();
        assert!(why.to_string().contains("not open to everyone"), "{why}");
    }
}
