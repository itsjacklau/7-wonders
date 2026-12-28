//! What only an admin can do: delete, restore and close rooms, and start the leaderboard again.

use crate::{consent, each, list, Home};
use serde_json::{json, Value};

const DAY: f64 = 86400.0;

fn seconds_left(home: &Home) -> f64 {
    home.room()["deadline"].as_f64().unwrap() - home.server.now()
}

#[test]
fn an_admin_can_reset_the_leaderboard() {
    let mut home = Home::new();
    let (admin, guest) = (home.admin("Admin"), home.register("Guest"));
    home.open("create", &guest, json!({ "sides": "A" }));
    let uid = home.room()["players"][0]["uid"].clone();
    let result = |ended: i64, round: u8| json!({ "scores": [{ "name": "Guest", "uid": uid, "vp": 50, "won": true }], "ended": ended, "round": round });
    home.rewrite(|room| room["results"] = json!([result(1000, 1)]));
    assert_eq!(list(&home.lobby(&guest)["leaders"]).len(), 1);
    home.refused("ranks", &guest, json!({}));
    let cleared = home.done("ranks", &admin, json!({}));
    let since = cleared["ranks_since"].as_f64().unwrap() as i64;
    assert!(cleared["leaders"] == json!([]) && since > 1000);
    let later = home.lobby(&guest);
    assert_eq!((&later["leaders"], list(&later["records"]).len()), (&json!([]), 1));
    home.rewrite(|room| room["results"] = json!([result(1000, 1), result(since + 1, 2)]));
    assert_eq!(home.lobby(&guest)["leaders"][0]["games"], 1);
    let undone = home.done("ranks", &admin, json!({ "undo": true }));
    assert_eq!(undone["leaders"][0]["games"], 2);
}

#[test]
fn only_an_admin_deletes_games() {
    let mut home = Home::new();
    let (admin, host) = (home.admin("Admin"), home.register("Host"));
    let view = home.with_bots(&host, json!({ "sides": "A" }));
    home.finish(&host, view);
    assert!(home.lobby(&host)["rooms"][0]["manage"].is_null());
    let room = home.lobby(&admin)["rooms"][0].clone();
    assert_eq!((&room["mine"], &room["manage"]["results"]), (&json!(false), &json!(1)));
    for op in ["delete", "restore"] {
        assert!(home.refused(op, &host, consent(&room)).contains("Only an admin"));
    }
    assert_eq!(home.done("delete", &admin, consent(&room))["leaders"], json!([]));
    let after = home.lobby(&host);
    for key in ["rooms", "records", "deleted"] {
        assert_eq!(after[key], json!([]), "{key}");
    }
}

#[test]
fn delete_and_restore() {
    let mut home = Home::new();
    let (host, guest) = (home.admin("Owner"), home.register("Guest"));
    home.open("create", &host, json!({ "sides": "A", "pace": "normal" }));
    let first = home.lobby(&host)["rooms"][0].clone();
    home.done("join", &guest, json!({}));
    assert!(home.lobby(&guest)["rooms"][0]["manage"].is_null());
    assert!(home
        .refused("delete", &host, consent(&first))
        .contains("This room changed"));
    home.done("bot", &host, json!({}));
    home.done("ready", &guest, json!({ "ready": true }));
    let start = home.done("start", &host, json!({}));
    home.done("chat", &host, json!({ "message": "Room only" }));
    let mut form = json!({ "created": first["created"], "version": start["version"] });
    assert!(home.refused("delete", &host, form.clone()).contains("Type DELETE"));
    form["confirm"] = json!("DELETE");
    home.refused("delete", &guest, form.clone());
    let trash = home.done("delete", &host, form);
    assert_eq!(
        (&trash["rooms"], &trash["deleted"][0]["code"]),
        (&json!([]), &json!(home.code))
    );
    let form = consent(&trash["deleted"][0]);
    assert_eq!(home.lobby(&guest)["deleted"], json!([]));
    for op in ["restore", "sync", "inspect", "chat", "join", "pick"] {
        home.refused(op, &guest, form.clone());
    }
    home.refused("sync", &host, json!({}));
    home.wait(60.0);
    let back = home.done("restore", &host, form);
    assert_eq!(
        (&back["deleted"], &back["rooms"][0]["code"]),
        (&json!([]), &json!(home.code))
    );
    let resumed = home.done("sync", &host, json!({}));
    assert_eq!(resumed["hand"], start["hand"]);
    assert!(resumed["deadline"].as_f64() > start["deadline"].as_f64());
    assert_eq!(home.done("chat", &guest, json!({}))["messages"][0]["body"], "Room only");
}

#[test]
fn delete_restore_and_erase_history() {
    let mut home = Home::new();
    let host = home.admin("Owner");
    home.open("create", &host, json!({}));
    let keep = home.code.clone();
    home.done("chat", &host, json!({ "message": "Keep this" }));
    let view = home.with_bots(&host, json!({ "sides": "A" }));
    home.done("chat", &host, json!({ "message": "Remove this" }));
    home.finish(&host, view);
    home.done("rematch", &host, json!({}));
    let view = home.done("start", &host, json!({}));
    home.finish(&host, view);
    let before = home.lobby(&host);
    let own = |rooms: &Value| {
        list(rooms)
            .iter()
            .find(|room| room["code"] == home.code)
            .unwrap()
            .clone()
    };
    let room = own(&before["rooms"]);
    assert_eq!(room["manage"]["results"], 2);
    let trash = home.done("delete", &host, consent(&room));
    assert_eq!([&trash["records"], &trash["leaders"]], [&json!([]), &json!([])]);
    home.refused("review", &host, json!({ "round": 1 }));
    let back = home.done("restore", &host, consent(&trash["deleted"][0]));
    assert_eq!(
        [&back["records"], &back["leaders"]],
        [&before["records"], &before["leaders"]]
    );
    let review = home.done("review", &host, json!({ "round": 2 }));
    assert!(!list(&review["review"]["journal"]).is_empty());
    home.done("delete", &host, consent(&own(&back["rooms"])));
    let path = home.folder.0.join(format!("{}.json", home.code));
    let reviews = || {
        let files = std::fs::read_dir(home.folder.0.join("reviews")).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.starts_with(&home.code)).count()
    };
    home.wait(29.0 * DAY);
    home.server.erase_old_rooms().unwrap();
    assert!(path.exists() && reviews() > 0);
    home.wait(2.0 * DAY);
    home.server.erase_old_rooms().unwrap();
    assert!(!path.exists() && reviews() == 0);
    let erased = home.lobby(&host);
    assert_eq!(
        (each(&erased["rooms"], "code"), &erased["deleted"]),
        (json!([keep]), &json!([]))
    );
    let left = crate::common::folder::rows(&home.database(), "SELECT channel, body FROM messages");
    assert_eq!(left, json!([[keep, "Keep this"]]));
}

#[test]
fn an_admin_can_close_any_room() {
    let (mut home, [host, ..], before) = Home::three(json!({ "sides": "A" }));
    let boss = home.register("Boss");
    assert_eq!(home.lobby(&boss)["admin"], false);
    assert!(home.refused("close", &boss, json!({})).contains("Only an admin"));
    let sql = "INSERT INTO admins SELECT id FROM users WHERE name='Boss'";
    home.database().execute(sql, []).unwrap();
    home.wait(601.0);
    assert_eq!(list(&home.lobby(&boss)["rooms"]).len(), 1);
    let hub = home.done("close", &boss, json!({}));
    let room = &hub["rooms"][0];
    assert_eq!(hub["admin"], true);
    assert_eq!(
        (&room["status"], &room["manage"]["reopen"]),
        (&json!("closed"), &json!(true))
    );
    assert_eq!(home.lobby(&host)["rooms"], json!([]));
    assert!(home.refused("sync", &host, json!({})).contains("An admin closed"));
    assert!(home.refused("close", &boss, json!({})).contains("already over"));
    assert!(home.refused("reopen", &host, json!({})).contains("Only an admin"));
    assert_eq!(list(&home.done("reopen", &boss, json!({}))["rooms"]).len(), 1);
    let again = home.done("sync", &host, json!({}));
    for key in ["phase", "step", "cities"] {
        assert_eq!(again[key], before[key], "{key}");
    }
    assert!(home.refused("reopen", &boss, json!({})).contains("cannot be reopened"));
    home.code = "../ab".into();
    assert!(home.refused("close", &boss, json!({})).contains("not found"));
}

#[test]
fn a_reopened_game_keeps_the_time_that_was_left() {
    let (home, _, _) = Home::three(json!({ "sides": "A", "pace": "normal" }));
    let boss = home.admin("Boss");
    let left = seconds_left(&home);
    home.done("close", &boss, json!({}));
    home.wait(3600.0);
    home.done("reopen", &boss, json!({}));
    assert!((seconds_left(&home) - left).abs() < 2.0);
}

#[test]
fn a_game_that_was_closed_and_deleted_keeps_its_time() {
    let (home, _, _) = Home::three(json!({ "sides": "A", "pace": "normal" }));
    let boss = home.admin("Boss");
    let left = seconds_left(&home);
    for op in ["close", "delete", "restore", "reopen"] {
        let room = home.room();
        let form = json!({ "confirm": "DELETE", "created": room["created"], "version": room["version"] });
        home.done(op, &boss, form);
        home.wait(DAY);
    }
    home.wait(-DAY);
    assert!((seconds_left(&home) - left).abs() < 2.0);
}

#[test]
fn a_restored_waiting_room_stays_open() {
    let mut home = Home::new();
    let boss = home.admin("Boss");
    home.open("create", &boss, json!({}));
    for (op, from, to) in [("delete", "rooms", "deleted"), ("restore", "deleted", "rooms")] {
        let row = home.lobby(&boss)[from][0].clone();
        home.wait(601.0);
        let hub = home.done(op, &boss, consent(&row));
        home.server.close_empty_rooms().unwrap();
        assert_eq!(each(&hub[to], "code"), json!([home.code]));
    }
    assert_eq!(home.lobby(&boss)["rooms"][0]["status"], "open");
}
