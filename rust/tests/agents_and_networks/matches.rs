//! Agents play whole games at one table with a person and bots, all through the public interface.

use crate::common::site::Family;
use crate::player::{command, Player};
use crate::{list, restarted};
use serde_json::{json, Value};
use seven_wonders::lobby::lobby_boards;
use seven_wonders::ratings::EXPANSIONS;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

struct Match<'a> {
    seats: usize,
    expansions: Vec<&'a str>,
    mode: &'a str,
    sides: &'a str,
    agents: &'a [&'a str],
}

fn nothing(value: &Value) -> bool {
    match value {
        Value::Array(all) => all.is_empty(),
        Value::Object(all) => all.is_empty(),
        other => other.is_null() || other == false || other == "",
    }
}

/// Play one game to its end. The person always takes the first choice. Returns their last view.
fn play_match(family: &Family, host: &str, game: &Match) -> Value {
    let room = json!({ "capacity": game.seats, "expansions": game.expansions, "mode": game.mode, "sides": game.sides });
    let code = family.send("create", host, room)["code"].clone();
    let send = |op: &str, mut q: Value| {
        q["code"] = code.clone();
        let view = family.send(op, host, q);
        assert!(view.get("error").is_none(), "{op}: {view}");
        view
    };
    for _ in 0..game.seats - 1 - game.agents.len() {
        send("bot", json!({}));
    }
    let link = format!("http://127.0.0.1:{}/#{}", family.port, code.as_str().unwrap());
    let start = |name: &&str| Player::start(command(family).args([link.as_str(), "--name", name]));
    let mut players: Vec<Player> = game.agents.iter().map(start).collect();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut view = send("sync", json!({}));
    while view["phase"] != "finished" {
        assert!(
            Instant::now() < deadline,
            "waiting in {} at step {}",
            view["phase"],
            view["step"]
        );
        players.iter_mut().for_each(Player::check);
        let (phase, me) = (view["phase"].as_str().unwrap(), &view["players"][0]);
        let drafting = view["drafting"].as_array();
        view = match phase {
            "lobby" if game.mode == "choice" && nothing(&me["wonder"]) => {
                let first = view["wonders"].as_object().unwrap().keys().next();
                send("seat", json!({ "wonder": first }))
            }
            "lobby" if drafting.is_some_and(|seats| seats.contains(&json!(0))) => {
                send("seat", json!({ "wonder": view["offer"][0] }))
            }
            "lobby"
                if drafting.is_none() && list(&view["players"]).len() == game.seats && nothing(&view["waiting"]) =>
            {
                send("start", json!({}))
            }
            "setup" if nothing(&me["side"]) => send("side", json!({ "round": 1, "wonder": me["wonder"], "side": "B" })),
            "playing" if !nothing(&view["actions"]) && view["pick"].is_null() => {
                send("pick", json!({ "index": 0, "step": view["step"], "round": 1 }))
            }
            _ => {
                std::thread::sleep(Duration::from_millis(10));
                send("sync", json!({}))
            }
        };
    }
    // The agents read the same points and winners as the person. Coins break ties.
    let total = |c: &Value| c["score_breakdown"]["total"].as_i64().unwrap();
    let reached = |c: &Value| (total(c), c["coins"].as_i64().unwrap());
    let cities = list(&view["cities"]);
    let best = cities.iter().map(reached).max();
    let winners: Vec<&Value> = cities
        .iter()
        .filter(|c| Some(reached(c)) == best)
        .map(|c| &c["name"])
        .collect();
    let scores: BTreeSet<_> = cities.iter().map(|c| (c["name"].to_string(), total(c))).collect();
    for player in players {
        let result = player.finish();
        assert_eq!(result["winners"], json!(winners));
        let told = list(&result["scores"]).iter();
        let told: BTreeSet<_> = told
            .map(|s| (s["player"].to_string(), s["total"].as_i64().unwrap()))
            .collect();
        assert_eq!(told, scores);
    }
    for event in list(&view["journal"]) {
        assert!(nothing(&event["covered"]) && nothing(&event["timeout"]), "{event}");
    }
    view
}

#[test]
fn a_sample_agent_finishes_with_people_and_bots() {
    let family = Family::new();
    let host = family.register("Host");
    let game = Match {
        seats: 3,
        expansions: EXPANSIONS.to_vec(),
        mode: "draft",
        sides: "free",
        agents: &["Lyra"],
    };
    let view = play_match(&family, &host, &game);
    assert!(list(&view["journal"]).iter().any(|e| e["decision"] == "draft"));
    let names: BTreeSet<_> = list(&view["players"])
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["Lyra", "Host", "Athena"]));
}

/// `GAMES=200 cargo test --release --test agents_and_networks one_or_two_agents` plays many more.
#[test]
fn one_or_two_agents_play_every_kind_of_table() {
    let games = std::env::var("GAMES").map_or(5, |n| n.parse().expect("a number"));
    let family = Family::new();
    let host = family.register("Host");
    let mut first = None;
    for i in 0..games {
        // Five seat counts and all mixes of expansions take turns, each at its own pace.
        let seats = 3 + i % 5;
        let expansions: Vec<&str> = (0..7).filter(|j| i & (1 << j) == 0).map(|j| EXPANSIONS[j]).collect();
        let boards = lobby_boards(&[&["base"], &expansions[..]].concat()).len();
        let game = Match {
            seats,
            mode: if i % 4 == 0 && 2 * seats <= boards {
                "choice"
            } else {
                ["draft", "random", "pick"][i % 3]
            },
            sides: ["free", "A", "B"][i / 3 % 3],
            agents: if seats >= 4 && i % 2 == 1 {
                &["Lyra", "Vega"]
            } else {
                &["Lyra"]
            },
            expansions,
        };
        println!(
            "game {i}: {seats} seats, {}, side {}, {:?}",
            game.mode, game.sides, game.expansions
        );
        let view = play_match(&family, &host, &game);
        first.get_or_insert(view);
    }
    // Another server plays the first game again from its save and gets the same log.
    let first = first.expect("a game");
    let (later, host) = restarted(&family, &host);
    let again = later.send("sync", &host, json!({ "code": first["code"] }));
    assert_eq!(again["journal"], first["journal"]);
}
