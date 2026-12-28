//! Accounts, profiles, the list of rooms and what happens in a room before its game.

use crate::{ask, each, has, keys, list, with, Home};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use seven_wonders::lobby::{draft_offer, draft_seats, start_draft};
use seven_wonders::ratings::ranked_rules;
use seven_wonders::rng::Rng;
use std::collections::BTreeSet;

#[test]
fn accounts() {
    let mut home = Home::new();
    assert_eq!(home.send("create", "", json!({}))["signedOut"], true);
    let host = home.register("Tester");
    assert_eq!(home.lobby(&host)["name"], "Tester");
    home.refused("register", "", json!({ "name": "tester", "password": "test-only" }));
    home.refused("login", "", json!({ "name": "tester", "password": "wrong" }));
    let form = json!({ "title": "Private", "capacity": 3, "mode": "draft", "sides": "B", "pace": "normal" });
    let room = home.open("create", &host, form);
    let guest = home.register("Partner");
    let status = |who: &str| home.lobby(who)["rooms"][0]["status"].clone();
    assert_eq!(home.lobby(&guest)["rooms"][0]["mine"], false);
    assert_eq!(status(&guest), "open");
    home.done("join", &guest, json!({}));
    assert_eq!(home.done("sync", &guest, json!({}))["me"], 1);
    // Nobody can pick before the table is full enough, ready and started.
    assert_eq!((&room["drafting"], &room["offer"]), (&Value::Null, &json!([])));
    let wonders = keys(&room["wonders"]);
    let seat = |who: &str, wonder: &Value| home.send("seat", who, json!({ "wonder": wonder, "side": "B" }));
    let fails = |answer: Value| assert!(answer["error"].is_string(), "{answer}");
    fails(seat(&host, &json!(wonders[0])));
    home.refused("start", &host, json!({}));
    home.done("bot", &host, json!({}));
    home.refused("start", &host, json!({}));
    home.done("ready", &guest, json!({ "ready": true }));
    assert_eq!(status(&host), "full");
    let drafting = home.done("start", &host, json!({}));
    assert_eq!(
        (&drafting["phase"], &drafting["drafting"]),
        (&json!("lobby"), &json!([0, 1]))
    );
    assert_eq!(status(&host), "playing");
    let offer = list(&drafting["offer"]);
    assert_eq!(offer.len(), 3);
    fails(seat(&guest, &offer[1]));
    let other = wonders
        .iter()
        .map(|name| json!(name))
        .find(|name| !offer.contains(name));
    fails(seat(&host, &other.unwrap()));
    seat(&host, &offer[0]);
    let second = home.done("sync", &guest, json!({}))["offer"].clone();
    assert!(!list(&second).contains(&offer[0]));
    home.done("chat", &host, json!({ "message": "Good game" }));
    assert_eq!(home.done("chat", &guest, json!({}))["messages"][0]["body"], "Good game");
    home.send("logout", &guest, json!({}));
    assert_eq!(home.send("sync", &guest, json!({}))["signedOut"], true);
    let back = home.done("login", "", json!({ "name": "PARTNER", "password": "test-only" }));
    let guest = back["cookie"].as_str().unwrap();
    assert_eq!(home.done("sync", guest, json!({}))["me"], 1);
    let started = seat(guest, &second[0]);
    assert_eq!(started["phase"], "playing", "{started}");
    assert!(started["deadline"].as_f64() > started["now"].as_f64());
    assert_eq!(status(&host), "playing");
    home.wait(120.0);
    assert_eq!(home.done("sync", guest, json!({}))["step"], 1); // the clock ran out
}

#[test]
fn change_password() {
    let home = Home::new();
    let here = home.register("Tester");
    let login = |password: &str| home.send("login", "", json!({ "name": "Tester", "password": password }));
    let there = login("test-only")["cookie"].as_str().unwrap().to_string();
    let form = |current: &str, new: &str| json!({ "current": current, "password": new });
    assert!(home
        .refused("password", &here, form("nope", "longer-one"))
        .contains("incorrect"));
    assert!(home
        .refused("password", &here, form("test-only", "short"))
        .contains("8–128"));
    home.lobby(&there);
    home.done("password", &here, form("test-only", "longer-one"));
    home.lobby(&here);
    assert_eq!(home.send("directory", &there, json!({}))["signedOut"], true);
    assert!(login("test-only")["error"].is_string());
    assert!(login("longer-one")["rooms"].is_array());
}

#[test]
fn portraits_of_named_accounts() {
    let home = Home::new();
    let host = home.register("Athena");
    let shown = home.lobby(&host)["avatar"].clone();
    let found = home.done("portraits", &host, json!({ "names": ["athena", "Nobody"] }));
    assert_eq!(found["portraits"], json!({ "athena": shown }));
    home.refused("portraits", &host, json!({ "names": "athena" }));
}

#[test]
fn an_account_says_who_plays_with_it() {
    let home = Home::new();
    let ada = home.register("Ada");
    assert_eq!(home.lobby(&ada)["agent"], false);
    let save = |more| home.done("profile", &ada, with(json!({ "name": "Ada", "avatar": 1 }), more))["agent"].clone();
    assert_eq!(save(json!({ "agent": true })), true);
    assert_eq!(save(json!({ "avatar": 2 })), true); // older programs leave it out
}

#[test]
fn directory_poll_is_private_and_invalidates_on_writes() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open("create", &host, json!({}));
    // Every 30 seconds the lobby is new anyway, so begin right after that.
    home.wait(31.0 - home.server.now() % 30.0);
    let version = home.lobby(&host)["directoryVersion"].clone();
    let poll = |who| home.done("directory", who, json!({ "directoryVersion": version }));
    assert_eq!(poll(&host), json!({ "unchanged": true, "online": 2, "playing": 0 }));
    assert_eq!(poll(&guest)["rooms"][0]["mine"], false);
    home.done("join", &guest, json!({}));
    assert_eq!(poll(&host)["rooms"][0]["count"], 2);
    home.done("chat", &host, json!({ "message": "Hello" }));
    home.done("chat", &guest, json!({ "message": "Hi" }));
    let all = home.done("chat", &host, json!({}))["messages"].clone();
    let latest = home.done("chat", &host, json!({ "latest": true }));
    assert_eq!((list(&all).len(), &latest["messages"]), (2, &json!([all[1]])));
}

#[test]
fn the_lobby_chat_shows_what_was_said_while_you_were_online() {
    let home = Home::new();
    let (owner, early) = (home.admin("Owner"), home.register("Early"));
    let say = |who: &str, message: &str| home.done("chat", who, json!({ "message": message }));
    let said = |who: &str| each(&home.done("chat", who, json!({}))["messages"], "body");
    say(&early, "Before");
    let late = home.register("Late");
    assert_eq!(
        [said(&owner), said(&early), said(&late)],
        [json!(["Before"]), json!(["Before"]), json!([])]
    );
    assert_eq!(
        home.done("chat", &late, json!({ "latest": true }))["messages"],
        json!([])
    );
    say(&late, "Hello");
    let both = json!(["Before", "Hello"]);
    assert_eq!(
        [said(&owner), said(&early), said(&late)],
        [both.clone(), both.clone(), json!(["Hello"])]
    );
    // Early closes the page.
    let db = home.database();
    db.execute(
        "UPDATE sessions SET seen=0 WHERE uid=(SELECT id FROM users WHERE name='Early')",
        [],
    )
    .unwrap();
    say(&late, "Gone?");
    let all = json!(["Before", "Hello", "Gone?"]);
    assert_eq!([said(&owner), said(&early)], [all.clone(), both]);
    // A server can name its owner. Then other admins see no more than anyone else.
    assert_eq!(home.done("chat", &owner, json!({}))["everything"], true);
    let other = home.restarted(|config| config.owner = "999".into());
    assert_eq!(ask(&other, "chat", &owner, json!({})).unwrap()["everything"], false);
    // Messages from before this rule.
    db.execute("UPDATE messages SET readers=NULL", []).unwrap();
    assert_eq!([said(&owner), said(&early)], [all, json!(["Before"])]);
    // The lobby keeps everything. A room keeps its newest 60 messages.
    for k in 0..70 {
        say(&late, &k.to_string());
    }
    assert_eq!([list(&said(&owner)).len(), list(&said(&late)).len()], [73, 60]);
}

#[test]
fn upgrade_before_draft_creation() {
    let home = Home::new();
    let host = home.register("Tester");
    let old = json!({ "as": "Tester", "mode": "draft", "sides": "free" });
    assert_eq!(home.send("create", &host, old.clone())["refresh"], true);
    let expansions = json!(["cities", "leaders", "wonderpack"]);
    let more = json!({ "build": "test", "expert": true, "bonus": true, "expansions": expansions });
    let current = with(old, more);
    let protocol = |number: u64| with(current.clone(), json!({ "clientProtocol": number }));
    assert_eq!(home.send("create", &host, protocol(1))["refresh"], true);
    assert_eq!(home.lobby(&host)["rooms"], json!([]));
    // The page and the server have the same number.
    assert!(home.get("/js/app.js").text().contains("const clientProtocol = 2;"));
    let view = home.done("create", &host, protocol(2));
    assert_eq!(
        (&view["players"][0]["side"], &view["drafting"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(keys(&view["wonders"]).len(), 14);
    assert_eq!(list(&home.lobby(&host)["rooms"]).len(), 1);
}

#[test]
fn everyone_drafts_at_the_same_time() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Owner", "Guest"]);
    home.open("create", &host, json!({ "mode": "draft", "capacity": 3, "sides": "A" }));
    home.done("join", &guest, json!({}));
    home.done("bot", &host, json!({}));
    home.done("ready", &guest, json!({ "ready": true }));
    let first = home.done("start", &host, json!({}));
    let second = home.done("sync", &guest, json!({}));
    assert_eq!(
        [&first["drafting"], &second["drafting"]],
        [&json!([0, 1]), &json!([0, 1])]
    );
    let (mine, theirs) = (list(&first["offer"]), list(&second["offer"]));
    assert_eq!((mine.len(), theirs.len()), (3, 3));
    assert!(mine.iter().all(|wonder| !theirs.contains(wonder)));
    home.refused("seat", &host, json!({ "wonder": theirs[0] }));
    // A pick stays private and open to change until the last person has chosen.
    for wonder in &mine[..2] {
        let view = home.done("seat", &host, json!({ "wonder": wonder }));
        assert_eq!([&view["drafting"], &view["waiting"]], [&json!([1]), &json!([1])]);
        assert_eq!(view["players"][0]["wonder"], *wonder);
        assert_eq!(home.done("sync", &guest, json!({}))["players"][0]["wonder"], "");
    }
    let done = home.done("seat", &guest, json!({ "wonder": theirs[2] }));
    assert_eq!(done["phase"], "playing");
    assert_eq!(
        each(&done["players"], "wonder").as_array().unwrap()[..2],
        [mine[1].clone(), theirs[2].clone()]
    );
    assert!(!done.to_string().contains("hands"));
}

#[test]
fn full_table_draft() {
    let players = vec![json!({ "bot": false, "wonder": "" }); 7];
    let mut room = json!({ "mode": "draft", "expansions": ["base"], "deal": "seed", "players": players });
    start_draft(&mut room, &mut Rng::new(1u64));
    // Seven Wonders are too few for seven private hands, so they pick in turn.
    assert!(room["hands"].is_null());
    let (mut sizes, mut wonders) = (vec![], BTreeSet::new());
    for seat in 0..7 {
        assert_eq!(draft_seats(&room), Some(vec![seat]));
        let offer = draft_offer(&room, seat);
        sizes.push(offer.len());
        room["players"][seat]["wonder"] = json!(offer[0]);
        wonders.insert(offer[0].clone());
    }
    assert_eq!((sizes, wonders.len()), (vec![3, 3, 3, 3, 3, 2, 1], 7));
}

#[test]
fn leaving_restarts_the_draft() {
    let mut home = Home::new();
    let [host, guest, third] = home.people(["Host", "Guest", "Third"]);
    home.open("create", &host, json!({ "mode": "draft", "capacity": 5 }));
    for key in [&guest, &third] {
        home.done("join", key, json!({}));
        home.done("ready", key, json!({ "ready": true }));
    }
    let offer = home.done("start", &host, json!({}))["offer"].clone();
    for op in ["bot", "start"] {
        home.refused(op, &host, json!({}));
    }
    home.refused("join", &home.register("Late"), json!({}));
    home.done("seat", &host, json!({ "wonder": offer[0], "side": "A" }));
    home.done("leave", &third, json!({}));
    let view = home.done("sync", &host, json!({}));
    assert_eq!((&view["phase"], &view["drafting"]), (&json!("lobby"), &Value::Null));
    assert_eq!(each(&view["players"], "wonder"), json!(["", ""]));
    home.refused("start", &host, json!({}));
    home.done("bot", &host, json!({}));
    assert_eq!(home.done("start", &host, json!({}))["drafting"], json!([0, 1]));
}

#[test]
fn every_game_draws_new_seats() {
    let mut home = Home::new();
    let host = home.register("Host");
    let mut form = json!({ "sides": "A", "capacity": 5, "seating": "random" });
    home.open("create", &host, form.clone());
    let joined: Vec<Value> = (0..4)
        .map(|_| each(&home.done("bot", &host, json!({}))["players"], "name"))
        .collect();
    let (joined, waiting) = (&joined[3], home.room());
    let sorted = |names: &Value| -> BTreeSet<String> { list(names).iter().map(Value::to_string).collect() };
    let mut drawn = BTreeSet::new();
    for _ in 0..30 {
        home.put_back(&waiting);
        let view = home.done("start", &host, json!({}));
        let order = each(&view["players"], "name");
        assert_eq!((&view["me"], sorted(&order)), (&json!(0), sorted(joined)));
        assert_eq!(order, each(&view["cities"], "name"));
        drawn.insert(order.to_string());
    }
    assert!(drawn.len() > 8, "{drawn:?}");
    home.put_back(&waiting);
    form["seating"] = json!("fixed");
    home.done("settings", &host, form);
    assert_eq!(each(&home.done("start", &host, json!({}))["players"], "name"), *joined);
}

#[test]
fn a_waiting_room_closes_when_everyone_is_gone() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open("create", &host, json!({ "mode": "random" }));
    home.done("join", &guest, json!({}));
    home.wait(601.0);
    home.done("sync", &guest, json!({}));
    home.server.close_empty_rooms().unwrap();
    assert_eq!(home.done("sync", &host, json!({}))["phase"], "lobby");
    home.wait(601.0);
    // A restart counts as a visit, because the server forgot who was there.
    home.restarted(|_| {}).close_empty_rooms().unwrap();
    assert_eq!(home.room()["phase"], "lobby");
    home.server.close_empty_rooms().unwrap();
    assert!(home.refused("sync", &host, json!({})).contains("nobody was in it"));
    assert_eq!(home.lobby(&host)["rooms"], json!([]));
}

#[test]
fn leave() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open("create", &host, json!({}));
    home.done("join", &guest, json!({}));
    assert_eq!(home.done("leave", &guest, json!({}))["left"], true);
    assert_eq!(list(&home.done("sync", &host, json!({}))["players"]).len(), 1);
    assert_eq!(home.done("leave", &host, json!({}))["left"], true);
    assert_eq!(home.lobby(&guest)["rooms"], json!([]));
}

#[test]
fn host_changes_the_options_of_a_waiting_room() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open("create", &host, json!({ "mode": "pick", "capacity": 4 }));
    let form = |q: Value| with(json!({ "title": "Night game", "mode": "pick" }), q);
    home.done("join", &guest, json!({ "password": "" }));
    let wonders = keys(&home.done("sync", &host, json!({}))["wonders"]);
    let giza = wonders.iter().find(|name| name.contains("Giza")).unwrap();
    home.done("seat", &guest, json!({ "wonder": giza }));
    home.done("ready", &guest, json!({ "ready": true }));
    assert!(home
        .refused("settings", &guest, form(json!({})))
        .contains("Only the host"));
    let change = |q: Value| home.done("settings", &host, form(q));
    let refused = |q: Value| home.refused("settings", &host, form(q));
    // A new name or more seats leave everyone ready. New rules do not.
    let view = change(json!({ "capacity": 5 }));
    assert_eq!((&view["title"], &view["capacity"]), (&json!("Night game"), &json!(5)));
    assert_eq!(view["players"][1]["ready"], true);
    let view = change(json!({ "capacity": 5, "sides": "B", "expansions": ["cities"], "pace": "casual" }));
    let player = &view["players"][1];
    assert_eq!(
        [&player["ready"], &player["wonder"], &player["side"]],
        [&json!(false), &json!(giza), &json!("B")]
    );
    assert!(keys(&view["wonders"]).iter().any(|name| name.contains("Petra")));
    home.done("bot", &host, json!({}));
    home.done("bot", &host, json!({}));
    assert!(refused(json!({ "capacity": 3 })).contains("4 players are here"));
    // A private offer deals new Wonders and drops the old picks.
    let offer = |count: u64| json!({ "capacity": 4, "mode": "choice", "choice_count": count });
    let view = change(with(offer(2), json!({ "expansions": ["cities"] })));
    assert_eq!(
        (keys(&view["wonders"]).len(), &view["players"][0]["wonder"]),
        (2, &json!(""))
    );
    assert!(refused(offer(3)).contains("Not enough"));
    assert_eq!(home.done("sync", &host, json!({}))["choice_count"], 2);
    let random = |more: Value| change(with(json!({ "mode": "random", "capacity": 4 }), more));
    let view = random(json!({ "password": "sesame" }));
    assert_eq!((view.get("choice_count"), &view["locked"]), (None, &json!(true)));
    let third = home.register("Third");
    home.done(
        "remove",
        &host,
        json!({ "seat": 3, "name": view["players"][3]["name"] }),
    );
    assert!(home.refused("join", &third, json!({})).contains("Incorrect"));
    assert_eq!(random(json!({}))["locked"], true);
    assert_eq!(random(json!({ "unlock": true }))["locked"], false);
    home.done("join", &third, json!({}));
    for key in [&guest, &third] {
        home.done("ready", key, json!({ "ready": true }));
    }
    assert_eq!(home.done("start", &host, json!({}))["phase"], "setup");
}

#[test]
fn a_ranked_room_keeps_its_rules_until_the_host_makes_it_normal() {
    let mut home = Home::new();
    let ada = home.register("Ada");
    home.open("create", &ada, json!({ "ranked": true, "capacity": 4 }));
    let form = json!({ "capacity": 5, "expansions": [], "variants": ["quick"], "mode": "pick" });
    home.done("settings", &ada, with(form.clone(), json!({ "ranked": true })));
    let room = home.room();
    for (key, value) in ranked_rules().as_object().unwrap() {
        assert_eq!(room[key], *value, "{key}");
    }
    assert_eq!((&room["capacity"], list(&room["expansions"]).len()), (&json!(5), 8));
    let view = home.done("settings", &ada, form);
    assert_eq!(
        (&view["ranked"], &home.room()["variants"]),
        (&Value::Null, &json!(["quick"]))
    );
}

#[test]
fn house_rules_that_do_not_fit_are_refused() {
    let home = Home::new();
    let ada = home.register("Ada");
    for (rule, expansion) in [("quick", "edifice"), ("siege", "cities"), ("siege", "armada")] {
        let form = json!({ "capacity": 4, "mode": "random", "variants": [rule], "expansions": [expansion] });
        assert!(home.refused("create", &ada, form).contains("house rules"));
    }
}

// -- names and portraits

#[test]
fn portraits_and_reactions() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let form = |name: &str, avatar: Value| json!({ "name": name, "avatar": avatar });
    assert_eq!(home.done("profile", &host, form("Host", json!(8)))["avatar"], 8);
    let unknown = format!("p{}", "0".repeat(24));
    for wrong in [json!(55), json!(-1), json!(true), json!(unknown), json!("../server.py")] {
        home.refused("profile", &guest, form("Guest", wrong));
    }
    home.open("create", &host, json!({ "sides": "A" }));
    assert_eq!(home.done("join", &guest, json!({}))["players"][0]["avatar"], 8);
    home.done("bot", &host, json!({}));
    home.done("ready", &guest, json!({ "ready": true }));
    let start = home.done("start", &host, json!({}));
    home.refused("react", &guest, json!({ "symbol": "<script>" }));
    home.done("react", &guest, json!({ "symbol": "👏" }));
    let reply = home.done("sync", &host, json!({ "version": start["version"] }));
    let reaction = &reply["reactions"][0];
    assert_eq!((&reaction["symbol"], &reaction["seat"]), (&json!("👏"), &json!(1)));
    assert_eq!([&start["hand"], &start["step"]], [&reply["hand"], &reply["step"]]);
    home.refused("react", &guest, json!({ "symbol": "👏" }));
    home.wait(5.0);
    assert_eq!(home.done("sync", &host, json!({}))["reactions"], json!([]));
    home.done("react", &guest, json!({ "symbol": "👏" }));
}

#[test]
fn social_profiles() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    home.open("create", &host, json!({}));
    home.done("join", &guest, json!({}));
    let jack = |more: Value| with(json!({ "name": "Jack", "avatar": 3 }), more);
    let typed = json!({ "linkedin": "https://www.linkedin.com/in/some-one/?trk=x", "x": "@some_one", "github": "" });
    let links = json!({ "linkedin": "some-one", "x": "some_one" });
    assert_eq!(
        home.done("profile", &host, jack(json!({ "links": typed })))["links"],
        links
    );
    // A change of name alone keeps them, and an empty field removes one.
    assert_eq!(home.done("profile", &host, jack(json!({})))["links"], links);
    assert_eq!(
        each(&home.done("sync", &guest, json!({}))["players"], "links"),
        json!([links, {}])
    );
    let one = json!({ "x": "some_one" });
    assert_eq!(home.done("profile", &host, jack(json!({ "links": one })))["links"], one);
    // Only the handle of a known site is ever kept.
    for wrong in [
        "javascript:alert(1)",
        "https://evil.example/in/me",
        "a b",
        "\"><script>",
        "https://x.com.evil.example/me",
    ] {
        for site in ["linkedin", "x", "instagram", "github"] {
            home.refused("profile", &host, jack(json!({ "links": { site: wrong } })));
        }
    }
    home.refused("profile", &host, jack(json!({ "links": "x" })));
}

#[test]
fn profile_photo() {
    let mut home = Home::new();
    let host = home.register("Host");
    let photo = [&[0xff, 0xd8, 0xff][..], &(0..=255).collect::<Vec<u8>>().repeat(90)].concat();
    let form = |image: &[u8]| json!({ "name": "Host", "photo": STANDARD.encode(image) });
    let large = [&[0xff, 0xd8, 0xff][..], &[0; 46000]].concat();
    for wrong in [&b"<svg onload=alert(1)>"[..], &large] {
        home.refused("profile", &host, form(wrong));
    }
    let key = home.done("profile", &host, form(&photo))["avatar"].clone();
    let address = format!("/photo/{}", key.as_str().unwrap());
    let shown = home.get(&address);
    assert_eq!((shown.status, shown.header("Content-Type")), (200, Some("image/jpeg")));
    assert_eq!(
        shown.header("Cache-Control"),
        Some("private, max-age=31536000, immutable")
    );
    assert_eq!(shown.body, photo);
    // A new name alone keeps the photo.
    let hub = home.done("profile", &host, json!({ "name": "Jack", "avatar": key }));
    assert_eq!((&hub["name"], &hub["avatar"]), (&json!("Jack"), &key));
    assert_eq!(home.open("create", &host, json!({}))["players"][0]["avatar"], key);
    // A painted portrait replaces the photo, which is then gone.
    home.done("profile", &host, json!({ "name": "Jack", "avatar": 3 }));
    assert_eq!(home.get(&address).status, 404);
    assert_eq!(home.done("sync", &host, json!({}))["players"][0]["avatar"], 3);
}

#[test]
fn rename() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let form = |name: &Value| json!({ "name": name, "avatar": 1 });
    home.refused("profile", &guest, form(&json!("hOST")));
    home.refused("profile", &guest, form(&json!("<b>")));
    home.open("create", &host, json!({ "sides": "A", "mode": "random" }));
    home.done("join", &guest, json!({}));
    let bot = home.done("bot", &host, json!({}))["players"][2]["name"].clone();
    home.refused("profile", &guest, form(&bot));
    assert_eq!(home.lobby(&guest)["name"], "Guest");
    home.done("ready", &guest, json!({ "ready": true }));
    home.done("start", &host, json!({}));
    while home.done("sync", &host, json!({}))["phase"] == "playing" {
        for key in [&host, &guest] {
            let view = home.done("sync", key, json!({}));
            if list(&view["waiting"]).contains(&view["me"]) {
                home.pick(key);
            }
        }
    }
    let renamed = home.done("profile", &guest, json!({ "name": "Elaine", "avatar": 5 }));
    assert_eq!(renamed["name"], "Elaine");
    let view = home.done("sync", &host, json!({}));
    assert_eq!(each(&view["players"], "name"), json!(["Host", "Elaine", bot]));
    assert_eq!(view["cities"][1]["name"], "Elaine");
    let record = &home.lobby(&guest)["records"][0];
    assert_eq!(record["round"], 1);
    assert!(list(&each(&record["scores"], "name")).contains(&json!("Elaine")));
    let review = &home.done("review", &guest, json!({ "round": 1 }))["review"];
    assert_eq!(review["players"][1], json!({ "name": "Elaine", "avatar": 5 }));
    assert_eq!(review["cities"][1]["name"], "Elaine");
    let login = |name: &str| home.send("login", "", json!({ "name": name, "password": "test-only" }));
    assert!(login("Guest")["error"].is_string());
    assert!(login("elaine")["cookie"].is_string());
}

#[test]
fn nobody_takes_a_name_from_a_finished_game() {
    let mut home = Home::new();
    let host = home.register("Host");
    let view = home.with_bots(&host, json!({ "sides": "A" }));
    let bot = view["players"][1]["name"].clone();
    home.finish(&host, view);
    home.done("rematch", &host, json!({}));
    let report = || home.done("report", &host, json!({ "round": 1 }))["report"].clone();
    assert!(report()["ratings"][0].is_array());
    home.done("remove", &host, json!({ "seat": 1, "name": bot }));
    let form = |name: &Value| json!({ "name": name, "avatar": 1 });
    assert!(home
        .refused("profile", &host, form(&bot))
        .contains("already uses that name"));
    home.done("profile", &host, form(&json!("Someone else")));
    let report = report();
    assert_eq!(report["players"][0]["name"], "Someone else");
    assert!(report["ratings"][0].is_array()); // also under the new name
    home.rewrite(|room| {
        room["phase"] = json!("finished");
        room["round"] = json!(1);
        room["results"][0]["ended"] = json!(3000);
    });
    // The last game was then, and not when the new name was saved.
    assert_eq!(home.lobby(&host)["rooms"][0]["active"], 3000);
}

// -- private offers of Wonders

#[test]
fn exclusive_wonders() {
    let mut home = Home::new();
    let people: Vec<String> = (0..7).map(|i| home.register(&format!("Player{i}"))).collect();
    let pools = home.lobby(&people[0])["board_pools"].clone();
    let size = |mix: &str| list(&pools[mix]).len();
    assert_eq!((size(""), size("cities,leaders,wonderpack")), (7, 14));
    // Its powers need Leaders.
    assert!(list(&pools["leaders,wonderpack"]).contains(&json!("Abu Simbel")));
    assert!(!list(&pools["wonderpack"]).contains(&json!("Abu Simbel")));
    for (count, seats) in [(1, 3), (2, 4), (3, 3), (4, 3)] {
        let form = json!({ "mode": "choice", "choice_count": count, "capacity": seats });
        home.refused("create", &people[0], form);
    }
    let expansions = json!(["leaders", "cities", "wonderpack"]);
    let form = json!({ "mode": "choice", "capacity": 7, "choice_count": 2, "expansions": expansions });
    home.open("create", &people[0], form);
    std::thread::scope(|scope| {
        for key in &people[1..] {
            let home = &home;
            scope.spawn(move || home.done("join", key, json!({})));
        }
    });
    let views: Vec<Value> = people.iter().map(|key| home.done("sync", key, json!({}))).collect();
    let choices: Vec<Vec<String>> = views.iter().map(|view| keys(&view["wonders"])).collect();
    assert!(choices.iter().all(|offer| offer.len() == 2));
    assert_eq!(choices.iter().flatten().collect::<BTreeSet<_>>().len(), 14);
    assert!(!views[0].to_string().contains("packet"));
    home.refused("ready", &people[1], json!({ "ready": true }));
    home.refused("start", &people[0], json!({}));
    let seat = |wonder: &str, side: &str| json!({ "wonder": wonder, "side": side });
    home.refused("seat", &people[1], seat(&choices[0][1], "B"));
    for (i, key) in people.iter().enumerate() {
        home.done("seat", key, seat(&choices[i][0], "A"));
        if i > 0 {
            home.done("ready", key, json!({ "ready": true }));
        }
    }
    home.done("seat", &people[0], seat(&choices[0][1], "B"));
    for (i, key) in people.iter().enumerate() {
        let view = home.done("sync", key, json!({}));
        assert_eq!(keys(&view["wonders"]), choices[i]);
        for (j, player) in list(&view["players"]).iter().enumerate() {
            let hidden = player["wonder"] == "" && player["side"].is_null();
            assert!(hidden || view["me"] == j, "{player}");
        }
    }
    let game = home.choose_sides(&people);
    let city = &game["cities"][0];
    assert_eq!(
        (&city["wonder"], &city["wonder_side"]),
        (&json!(choices[0][1]), &json!("B"))
    );
    let dealt = each(&game["cities"], "wonder");
    assert_eq!(
        list(&dealt).iter().map(Value::to_string).collect::<BTreeSet<_>>().len(),
        7
    );
}

#[test]
fn exclusive_replacement_and_rematch() {
    let mut home = Home::new();
    let [host, guest] = home.people(["Host", "Guest"]);
    let form = json!({ "mode": "choice", "choice_count": 3, "capacity": 3, "expansions": ["cities"], "sides": "B" });
    let first = keys(&home.open("create", &host, form)["wonders"]);
    assert_eq!(first.len(), 3);
    home.refused("seat", &host, json!({ "wonder": first[0], "side": "A" }));
    home.done("seat", &host, json!({ "wonder": first[0], "side": "B" }));
    let offer = home.done("join", &guest, json!({}))["wonders"].clone();
    home.done("bot", &host, json!({}));
    home.done("leave", &guest, json!({}));
    assert_eq!(home.done("join", &guest, json!({}))["wonders"], offer);
    assert_eq!(keys(&home.done("sync", &host, json!({}))["wonders"]), first);
    home.done("remove", &host, json!({ "seat": 2, "name": "Guest" }));
    home.done("bot", &host, json!({}));
    let game = home.done("start", &host, json!({}));
    let dealt = each(&game["cities"], "wonder");
    let dealt: BTreeSet<&str> = list(&dealt).iter().filter_map(Value::as_str).collect();
    assert_eq!(dealt.len(), 3);
    assert!(first[1..].iter().all(|passed| !dealt.contains(passed.as_str())));
    home.finish(&host, game);
    let lobby = home.done("rematch", &host, json!({}));
    let wonders = keys(&lobby["wonders"]);
    assert_eq!((&lobby["round"], wonders.len()), (&json!(2), 3));
    assert_eq!(lobby["players"][0]["wonder"], "");
    home.refused("start", &host, json!({}));
    home.done("seat", &host, json!({ "wonder": wonders[0], "side": "B" }));
    assert_eq!(home.done("start", &host, json!({}))["phase"], "playing");
}

impl Home {
    /// Start the game and let everyone choose a side, the host last. Returns what the host then sees.
    pub fn choose_sides(&self, people: &[String]) -> Value {
        let setup = self.done("start", &people[0], json!({}));
        assert_eq!((&setup["phase"], setup.get("hand")), (&json!("setup"), None));
        assert_eq!((&setup["deadline"], &setup["chosen"]), (&Value::Null, &json!([])));
        let mut game = setup;
        for (i, key) in people.iter().enumerate().rev() {
            let view = self.done("sync", key, json!({}));
            let seat = view["me"].as_u64().unwrap() as usize;
            let wonder = view["players"][seat]["wonder"].as_str().unwrap();
            assert_eq!(keys(&view["wonders"]), [wonder]);
            assert!(list(&each(&view["players"], "side")).iter().all(Value::is_null));
            let form = |round: u8, wonder: &str, side: &str| json!({ "round": round, "wonder": wonder, "side": side });
            for wrong in [form(0, wonder, "B"), form(1, "wrong", "A"), form(1, wonder, "X")] {
                self.refused("side", key, wrong);
            }
            game = self.done("side", key, form(1, wonder, if i > 0 { "A" } else { "B" }));
            if i > 0 {
                assert_eq!((&game["phase"], game.get("cards")), (&json!("setup"), None));
                let chosen = &self.done("sync", key, json!({}))["chosen"];
                assert!(list(chosen).contains(&json!(seat)));
            }
        }
        assert!(has(&game["phase"], "playing"));
        game
    }
}
