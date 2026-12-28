//! AI agents sit down with a room code and play through web requests or MCP.

use crate::common::site::Family;
use crate::{ask, choose, list, refused};
use serde_json::{json, Map, Value};
use seven_wonders::agents::event_text;
use std::collections::BTreeSet;
use std::fs::File;
use std::time::{Duration, Instant, UNIX_EPOCH};

/// A table for three with a person as its host.
struct Table {
    family: Family,
    host: String,
    code: String,
}

impl Table {
    fn new(options: Value) -> Table {
        Table::at(Family::new(), options)
    }

    fn at(family: Family, options: Value) -> Table {
        let host = family.register("Host");
        let mut q = json!({ "capacity": 3, "sides": "A" });
        q.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        let code = family.send("create", &host, q)["code"].as_str().unwrap().into();
        Table { family, host, code }
    }

    /// What the host does.
    fn send(&self, op: &str, mut q: Value) -> Value {
        q["code"] = json!(self.code);
        self.family.send(op, &self.host, q)
    }

    fn sync(&self) -> Value {
        self.send("sync", json!({}))
    }

    fn bot(&self) -> Value {
        self.send("bot", json!({}))
    }

    fn start(&self) -> Value {
        self.send("start", json!({}))
    }

    fn pick(&self, step: &Value) -> Value {
        self.send("pick", json!({ "index": 0, "round": 1, "step": step }))
    }

    fn join(&self, name: &str) -> Value {
        ask(&self.family, "join", json!({ "room": self.code, "name": name }))
    }

    fn state(&self, agent: &Value) -> Value {
        ask(&self.family, "state", json!({ "key": agent["key"] }))
    }

    fn choose(&self, agent: &Value, state: &Value, choice: usize) -> Value {
        choose(&self.family, &agent["key"], state, choice)
    }
}

fn random() -> Table {
    Table::new(json!({ "mode": "random" }))
}

/// One MCP request. Returns the result or the error.
fn tool(family: &Family, method: &str, params: Value) -> Value {
    let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
    let mut answer = family.request("POST", "/mcp", &[], body.to_string().as_bytes()).json();
    assert_eq!(answer["id"], 7);
    let part = if answer.get("result").is_some() {
        "result"
    } else {
        "error"
    };
    answer[part].take()
}

/// What a tool of the MCP server says.
fn call(family: &Family, name: &str, arguments: Value) -> Value {
    let answer = tool(family, "tools/call", json!({ "name": name, "arguments": arguments }));
    serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn tiles(moves: &[Value]) -> BTreeSet<String> {
    moves.iter().map(|m| m["tile"].to_string()).collect()
}

#[test]
fn expert_bots() {
    let table = Table::new(json!({ "mode": "random", "expansions": [] }));
    let name = table.bot()["players"][1]["name"].clone();
    let room = table.send("strategy", json!({ "seat": 1, "name": name, "strategy": "neural" }));
    assert_eq!(room["players"][1]["strategy"], "neural");
    let settings = json!({ "capacity": 3, "sides": "A", "mode": "random", "expansions": ["cities"] });
    assert_eq!(table.send("settings", settings)["players"][1]["strategy"], "neural");
    let options = json!({ "name": "Claude", "level": "expert", "players": 3, "expansions": ["cities", "leaders"] });
    let mut game = ask(&table.family, "create", options);
    let key = game["key"].clone();
    for _ in 0..40 {
        if game["phase"] == "finished" {
            break;
        }
        game = choose(&table.family, &key, &game, 1);
    }
    assert_eq!(game["phase"], "finished");
}

#[test]
fn expert_for_the_owner() {
    for (setting, open) in [("everyone", true), ("1", true), ("2, 11", false)] {
        let family = Family::with(|config| config.expert_bot = setting.into());
        let table = Table::at(family, json!({ "mode": "random" })); // the host has account 1
        let name = table.bot()["players"][1]["name"].clone();
        assert_eq!(table.sync()["expert_bot"], open, "{setting}");
        let room = table.send("strategy", json!({ "seat": 1, "name": name, "strategy": "neural" }));
        if open {
            assert_eq!(room["players"][1]["strategy"], "neural", "{setting}");
        } else {
            refused(&room, "not open to everyone");
            let own = ask(&table.family, "create", json!({ "name": "Claude", "level": "expert" }));
            refused(&own, "not open to everyone");
        }
    }
}

#[test]
fn join_and_play() {
    let table = random();
    // The whole room link works too.
    let link = format!("http://127.0.0.1:{}/#{}", table.family.port, table.code.to_lowercase());
    let agent = ask(&table.family, "join", json!({ "room": link, "name": "Claude" }));
    assert_eq!(agent["your_turn"], false);
    table.bot();
    let seat = table.sync()["players"][1].clone();
    assert_eq!([&seat["agent"], &seat["ready"]], [true, true]);
    assert!(seat["bot"] != true && seat.get("uid").is_none(), "{seat}");
    // Only a digest of its key is saved.
    let saved = table.family.saved(&table.code).to_string();
    assert!(!saved.contains(agent["key"].as_str().unwrap()));
    // The table waits for the agent like for anyone else.
    assert_eq!(table.start()["step"], 0);
    table.pick(&json!(0));
    assert_eq!(table.sync()["step"], 0);
    let state = table.state(&agent);
    assert_eq!(state["your_turn"], true);
    assert_eq!(list(&state["hand"]).len(), 7);
    let neighbors = [&state["left"]["seat"], &state["right"]["seat"]];
    assert_eq!(neighbors, ["your left neighbor", "your right neighbor"]);
    for (k, choice) in list(&state["choices"]).iter().enumerate() {
        assert!(
            choice.as_str().unwrap().starts_with(&format!("{}. ", k + 1)),
            "{choice}"
        );
    }
    refused(&table.choose(&agent, &json!({ "turn": "old" }), 1), "moved on");
    refused(&table.choose(&agent, &state, 99), "choice from 1");
    // The same fields work in an address.
    let (key, turn) = (agent["key"].as_str().unwrap(), state["turn"].as_str().unwrap());
    let address = format!("/agent/move?key={key}&turn={turn}&choice=1&wait=0");
    let after = table.family.get(&address).json();
    assert_eq!(after["turn_number"], 2, "{after}");
    let news = list(&after["recent"]).last().unwrap();
    assert!(news.as_str().unwrap().contains("Claude"), "{news}");
    assert_eq!(table.sync()["step"], 1);
}

#[test]
fn sees_only_its_own_hand() {
    let table = random();
    let agent = table.join("Claude");
    table.bot();
    let view = table.start();
    let state = table.state(&agent);
    let (mine, text) = (list(&state["hand"]), state.to_string());
    for card in list(&view["hand"])
        .iter()
        .filter(|c| !mine.iter().any(|m| m["card"] == **c))
    {
        let card = card.as_str().unwrap();
        // A card may still be named as something one of the agent's cards unlocks.
        assert!(!text.contains(&format!(r#""card":"{card}""#)), "{card}");
        assert!(!text.contains(&format!("Discard {card} ")), "{card}");
    }
}

#[test]
fn a_bot_sees_no_hidden_cards() {
    let family = Family::new();
    let options =
        json!({ "name": "Lyra", "players": 5, "expansions": ["leaders", "cities", "armada"], "format": "structured" });
    let mut state = ask(&family, "create", options);
    let key = state["key"].clone();
    while state["phase"] != "finished" {
        assert_eq!(state["your_turn"], true, "{state}");
        if state["phase"] == "playing" {
            for city in [&state["left"], &state["right"]]
                .into_iter()
                .chain(list(&state["others"]))
            {
                assert!(city.is_object() && city.get("hand").is_none(), "{city}");
            }
        }
        let last = &list(&state["moves"]).last().unwrap()["choice"];
        let q = json!({ "key": key, "turn": state["turn"], "choice": last, "format": "structured" });
        state = ask(&family, "move", q);
    }
}

#[test]
fn drafts_wonders_and_sides() {
    let table = Table::new(json!({ "mode": "draft", "sides": "free" }));
    let agent = table.join("Claude");
    table.bot();
    let offer = table.start()["offer"].clone();
    let state = table.state(&agent);
    assert_eq!((&state["your_turn"], list(&state["choices"]).len()), (&json!(true), 3));
    let waiting = table.choose(&agent, &state, 2);
    assert!(
        waiting["your_turn"] == false && waiting.get("choices").is_none(),
        "{waiting}"
    );
    let message = waiting["message"].as_str().unwrap();
    assert!(message.contains("waiting for Host"), "{message}");
    table.send("seat", json!({ "wonder": offer[0] }));
    let state = table.state(&agent);
    assert_eq!((&state["phase"], list(&state["choices"]).len()), (&json!("setup"), 2));
    assert!(table.choose(&agent, &state, 2).get("choices").is_none());
    assert_eq!(table.family.saved(&table.code)["players"][1]["side"], "B");
}

#[test]
fn mcp() {
    let table = random();
    let family = &table.family;
    let hello = tool(family, "initialize", json!({ "protocolVersion": "2025-03-26" }));
    assert_eq!(hello["protocolVersion"], "2025-03-26");
    let tools = tool(family, "tools/list", json!({}));
    let names: BTreeSet<_> = list(&tools["tools"])
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    let known = [
        "create_game",
        "join_game",
        "play_ranked",
        "game_state",
        "make_move",
        "look_up_cards",
        "say",
        "leave_game",
    ];
    assert_eq!(names, BTreeSet::from(known));
    let joined = call(family, "join_game", json!({ "room": table.code, "name": "Codex" }));
    call(family, "say", json!({ "key": joined["key"], "message": "Hello" }));
    let state = call(family, "game_state", json!({ "key": joined["key"], "wait": 0 }));
    assert_eq!(state["chat"], json!(["Codex: Hello"]));
    let wrong = json!({ "key": joined["key"], "turn": "x", "choice": 1 });
    let failed = tool(family, "tools/call", json!({ "name": "make_move", "arguments": wrong }));
    assert_eq!(failed["isError"], true);
    assert_eq!(tool(family, "nope", json!({}))["code"], -32601);
    let note = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(family.request("POST", "/mcp", &[], note).status, 202);
}

/// An agent can play a whole game against bots without a person.
#[test]
fn a_table_of_its_own() {
    let family = Family::new();
    let options = json!({ "name": "Claude", "players": 3, "level": "easy", "expansions": ["leaders"] });
    let mut state = ask(&family, "create", options);
    let (code, key) = (state["room"].as_str().unwrap().to_string(), state["key"].clone());
    let mut picks = 0;
    while state["phase"] != "finished" {
        assert_eq!(state["your_turn"], true, "{}", state["message"]);
        state = choose(&family, &key, &state, 1);
        picks += 1;
    }
    assert!(picks > 18);
    assert_eq!(list(&state["scores"]).len(), 3);
    assert!(!state["message"].as_str().unwrap().contains("rematch"));
    // People neither see the table nor get in, and it does not count for the leaderboard.
    let person = family.register("Person");
    let lobby = family.send("directory", &person, json!({}));
    assert_eq!([&lobby["rooms"], &lobby["leaders"]], [&json!([]), &json!([])]);
    assert!(family
        .send("join", &person, json!({ "code": code }))
        .get("error")
        .is_some());
    let path = family.folder.0.join(format!("{code}.json"));
    family.server.erase_old_rooms().unwrap();
    assert!(path.exists());
    family.wait(86500.0);
    family.server.erase_old_rooms().unwrap();
    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(family.folder.0.join("reviews")).unwrap().count(), 0);
}

#[test]
fn agent_tables_wake_players_without_invalidating_the_human_lobby() {
    let family = Family::new();
    let person = family.register("Observer");
    // The lobby also gets another version every 30 seconds, so begin right after one.
    family.wait(30.0 - family.server.now() % 30.0);
    let version = family.send("directory", &person, json!({}))["directoryVersion"].clone();
    let unchanged = || {
        let lobby = family.send("directory", &person, json!({ "directoryVersion": version }));
        assert_eq!(lobby["unchanged"], true);
    };
    let first = ask(&family, "create", json!({ "name": "Lyra", "players": 3, "bots": 1 }));
    let code = first["room"].as_str().unwrap();
    std::thread::scope(|scope| {
        let news = scope.spawn(|| ask(&family, "state", json!({ "key": first["key"], "wait": 20 })));
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        ask(&family, "join", json!({ "room": code, "name": "Vega" }));
        assert_eq!(news.join().unwrap()["your_turn"], true);
        assert!(start.elapsed() < Duration::from_secs(5));
    });
    unchanged();
    let path = family.folder.0.join(format!("{code}.json"));
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH)
        .unwrap();
    family.server.erase_old_rooms().unwrap();
    assert!(!path.exists());
    unchanged();
}

/// The log also has moves without a card.
#[test]
fn a_declined_build_is_told() {
    let event = json!({ "age": 1, "turn": 1, "moves": [{ "seat": 0, "kind": "skip" }], "trades": [], "conflicts": [] });
    let told = event_text(&json!({ "players": [{ "name": "Host" }] }), &event);
    assert_eq!(told, "Age I, turn 1: Host declined an optional build.");
}

#[test]
fn agents_play_each_other() {
    let family = Family::new();
    let first = ask(&family, "create", json!({ "name": "One", "players": 3, "bots": 1 }));
    assert!(first["message"].as_str().unwrap().contains("1 seat free"), "{first}");
    let person = family.register("Person");
    let answer = family.send("join", &person, json!({ "code": first["room"] }));
    assert!(answer.get("error").is_some());
    let second = ask(&family, "join", json!({ "room": first["room"], "name": "Two" }));
    let state = |key: &Value| ask(&family, "state", json!({ "key": key }));
    for _ in 0..3 {
        for (name, key) in [("One", &first["key"]), ("Two", &second["key"])] {
            let state = state(key);
            assert_eq!(state["your_turn"], true);
            if state["phase"] == "playing" {
                assert_eq!(state["you"]["player"], name);
            }
            choose(&family, key, &state, 1);
        }
    }
    // When one agent goes silent, a bot covers for it and the other plays on.
    family.wait(100.0);
    state(&first["key"]);
    family.wait(100.0);
    let now = state(&first["key"]);
    let after = choose(&family, &first["key"], &now, 1);
    let turn = now["turn_number"].as_i64().unwrap();
    assert_eq!(after["turn_number"], turn + 1);
}

#[test]
fn table_options() {
    let family = Family::new();
    for (field, wrong) in [
        ("players", json!(8)),
        ("players", json!("x")),
        ("bots", json!(4)),
        ("level", json!("max")),
        ("expansions", json!(["chess"])),
    ] {
        let mut q = json!({ "name": "Claude" });
        q[field] = wrong;
        refused(&ask(&family, "create", q), &format!("Send {field}"));
    }
    let saves = || {
        let files = std::fs::read_dir(&family.folder.0).unwrap().map(|f| f.unwrap().path());
        files
            .filter(|f| f.extension().is_some_and(|e| e == "json"))
            .collect::<Vec<_>>()
    };
    assert!(saves().is_empty());
    // The same fields work in an address.
    let address = "/agent/create?name=Claude&players=5&bots=4&expansions=cities,leaders";
    let made = family.get(address).json();
    assert!(made.get("key").is_some(), "{made}");
    // Forty tables of agents can be open at a time.
    let save = &saves()[0];
    for k in 0..39u8 {
        let code = ["AAAA", "BBBB"][k as usize / 26].to_string() + &((b'A' + k % 26) as char).to_string();
        std::fs::copy(save, family.folder.0.join(format!("{code}.json"))).unwrap();
    }
    refused(&ask(&family, "create", json!({ "name": "Claude" })), "Too many");
}

#[test]
fn look_up_cards() {
    let family = Family::new();
    let key = ask(&family, "create", json!({ "name": "Claude", "players": 3, "bots": 1 }))["key"].clone();
    let cards = |more: Value| {
        let mut q = json!({ "key": key });
        q.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let found = ask(&family, "cards", q);
        let lines = list(&found["cards"])
            .iter()
            .map(|line| line.as_str().unwrap().to_string());
        lines.collect::<Vec<_>>()
    };
    let green = cards(json!({ "age": 1, "color": "green" }));
    assert_eq!(green.len(), 3);
    assert!(green.iter().all(|line| line.contains("green, Age I)")), "{green:?}");
    assert_eq!(cards(json!({ "search": "Philosophers Guild" })).len(), 1);
    // Leaders and Cities are not in this game.
    let other = |line: &&String| line.contains("(white") || line.contains("(black");
    assert_eq!(cards(json!({})).iter().find(other), None);
}

#[test]
fn a_waiting_agent_hears_at_once() {
    let table = random();
    let agent = table.join("Claude");
    table.bot();
    std::thread::scope(|scope| {
        let q = json!({ "key": agent["key"], "wait": 20 });
        let waiting = scope.spawn(|| ask(&table.family, "state", q));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished());
        let start = Instant::now();
        table.start();
        assert_eq!(waiting.join().unwrap()["your_turn"], true);
        assert!(start.elapsed() < Duration::from_secs(5));
    });
}

#[test]
fn guards() {
    let table = Table::new(json!({ "mode": "random", "password": "secret" }));
    let join = |room: &str, name: &str, password: &str| {
        let q = json!({ "room": room, "name": name, "password": password });
        ask(&table.family, "join", q)
    };
    refused(&join(&table.code, "Claude", ""), "password");
    let agent = join(&table.code, "Claude", "secret");
    for wrong in [
        join("ABCDE", "Claude", ""),
        join(&table.code, "<b>", "secret"),
        join(&table.code, "claude", "secret"),
        table.state(&json!({ "key": format!("{}-guess", table.code) })),
        table.state(&json!({ "key": "../accounts" })),
    ] {
        assert!(wrong.get("error").is_some(), "{wrong}");
    }
    // The host can send an agent away, and then its key is worth nothing.
    table.send("remove", json!({ "seat": 1, "name": "Claude" }));
    refused(&table.state(&agent), "no longer");
}

#[test]
fn agents_are_not_ranked_and_do_not_keep_a_game_going_alone() {
    let table = random();
    let agent = table.join("Claude");
    table.bot();
    table.start();
    table.send("leave", json!({}));
    table.choose(&agent, &table.state(&agent), 1);
    // The person left, so the table waits for them.
    assert_eq!(table.family.saved(&table.code)["log"], json!([]));
    table.sync();
    let mut view = table.pick(&json!(0));
    assert_eq!(view["step"], 1);
    while view["phase"] != "finished" {
        let state = table.state(&agent);
        if state["your_turn"] == true {
            table.choose(&agent, &state, 1);
        }
        view = table.sync();
        if view["phase"] == "playing" && view["pick"].is_null() && !list(&view["actions"]).is_empty() {
            view = table.pick(&view["step"]);
        }
    }
    let saved = table.family.saved(&table.code);
    let ids: Map<String, Value> = list(&saved["results"][0]["scores"])
        .iter()
        .map(|s| (s["name"].as_str().unwrap().into(), s["uid"].clone()))
        .collect();
    assert_eq!((&ids["Claude"], &ids["Host"]), (&Value::Null, &json!(1)));
}

#[test]
fn guide() {
    let family = Family::new();
    let text = family.get("/agent.md").text();
    assert!(text.contains(&format!("http://127.0.0.1:{}/agent/join", family.port)));
    assert!(!text.contains("{BASE}"));
}

#[test]
fn structured_moves_match_numbered_choices() {
    let table = Table::new(json!({ "mode": "choice" }));
    let q = json!({ "room": table.code, "name": "Lyra", "format": "structured" });
    let seat = ask(&table.family, "join", q);
    let numbers = |state: &Value| {
        list(&state["moves"])
            .iter()
            .map(|m| m["choice"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(&seat), [1, 2]);
    let own = seat["wonders"].as_object().unwrap();
    for m in list(&seat["moves"]) {
        assert!(own.contains_key(m["wonder"].as_str().unwrap()), "{m}");
    }
    table.bot();
    let view = table.sync();
    let offer = view["wonders"].as_object().unwrap();
    assert!(offer.keys().all(|wonder| !own.contains_key(wonder)));
    table.send("seat", json!({ "wonder": offer.keys().next() }));
    table.choose(&seat, &seat, 1);
    table.start();
    let normal = table.state(&seat);
    let q = json!({ "key": seat["key"], "format": "structured", "wait": 0 });
    let data = call(&table.family, "game_state", q);
    assert_eq!(data["turn"], normal["turn"]);
    let count = list(&normal["choices"]).len();
    assert_eq!(numbers(&data), (1..=count).map(|k| json!(k)).collect::<Vec<_>>());
    assert!(list(&data["moves"]).iter().all(|m| m.get("index").is_none()));
    let moved = table.choose(&seat, &data, 1);
    assert_eq!(moved["your_turn"], false);
    assert!(moved.get("choices").is_none());
}

#[test]
fn an_agent_sees_its_partner_and_the_team_result() {
    let family = Family::new();
    let options = json!({ "name": "Lyra", "players": 4, "expansions": ["armada"], "teams": true });
    let mut seat = ask(&family, "create", options);
    let key = seat["key"].clone();
    seat = choose(&family, &key, &seat, 1); // the side of the board
    assert_eq!(seat["left"]["seat"], "your left neighbor and partner");
    assert_eq!(seat["right"]["seat"], "your right neighbor");
    assert_eq!(seat["partner"]["name"], seat["left"]["player"]);
    assert_eq!(list(&seat["partner"]["hand"]).len(), 8);
    while seat["phase"] != "finished" {
        seat = choose(&family, &key, &seat, 1);
    }
    assert_eq!((list(&seat["teams"]).len(), list(&seat["winners"]).len() % 2), (2, 0));
}

#[test]
fn babel_moves_use_only_the_agents_tiles() {
    let table = Table::new(json!({ "mode": "random", "expansions": ["babel"] }));
    let agent = table.join("Lyra");
    table.bot();
    let mut view = table.start();
    let look = || {
        ask(
            &table.family,
            "state",
            json!({ "key": agent["key"], "format": "structured" }),
        )
    };
    while view["decision"] == "tile" {
        let draft = look();
        let moves = list(&draft["moves"]);
        assert!(tiles(moves).is_disjoint(&tiles(list(&view["actions"]))));
        assert!(
            moves.iter().all(|m| m["rule"].as_str().is_some_and(|r| !r.is_empty())),
            "{draft}"
        );
        table.choose(&agent, &draft, 1);
        view = table.pick(&view["step"]);
    }
    let state = look();
    let moves = list(&state["moves"]).iter().filter(|m| m["kind"] == "tower");
    let tower: Vec<Value> = moves.cloned().collect();
    let own = state["babel"]["your_tiles"].as_object().unwrap();
    assert_eq!(tiles(&tower), own.keys().cloned().collect());
    assert_eq!(own.len(), 3);
    let hosts = list(&view["tower"]["mine"]);
    assert!(tower.iter().all(|m| !hosts.contains(&m["tile"])));
    table.choose(&agent, &state, tower[0]["choice"].as_u64().unwrap() as usize);
    view = table.pick(&view["step"]);
    let laid = list(&view["tower"]["laid"]);
    assert!(laid.contains(&json!([1, tower[0]["tile"]])), "{laid:?}");
}
