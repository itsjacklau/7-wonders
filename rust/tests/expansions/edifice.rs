//! Edifice: joining the project of an Age, its reward and its penalty, and the two Wonders of the expansion.

use crate::common::board::{build, card, give, table};
use crate::setup::{begin, end_age, first, free_stage, names, open, point, room, settle, view, Match};
use serde_json::{json, Value};
use seven_wonders::cards::{Color, Content, Edifice};
use seven_wonders::edifice::{Project, State, PAWNS};
use seven_wonders::game::{Action, Decision, Game, Kind, Moves};
use seven_wonders::offers::Offer;
use seven_wonders::player::Tiles;
use seven_wonders::rng::Rng;
use seven_wonders::text::lobby_boards;
use std::sync::Arc;

fn project(edifice: Arc<Edifice>, pawns: usize) -> Project {
    Project {
        edifice,
        pawns,
        state: State::Open,
    }
}

fn edifice(game: &Game, name: &str) -> Arc<Edifice> {
    let found = game.content.edifices.iter().find(|e| e.name == name);
    found.expect(name).clone()
}

/// A game with these projects in which every stage is free. Everyone has 20 coins.
fn game_with(projects: &[&str], room: Value) -> Match {
    let mut m = Match::new(room);
    m.go_to(Decision::Play);
    let g = &mut m.table.game;
    g.projects.all = projects
        .iter()
        .map(|name| project(edifice(g, name), PAWNS[g.n]))
        .collect();
    for player in &mut g.players {
        player.coins = 20;
        player.slots = vec![vec![free_stage(&[point()])]; player.slots.len()];
    }
    m
}

fn game(first: &str) -> Match {
    game_with(&[first, "Factory", "Agora"], room(5, 3, &["edifice"]))
}

fn joins(offer: &Offer) -> bool {
    offer.action.join
}

fn sells(offer: &Offer) -> bool {
    offer.action.kind == Kind::Discard
}

/// One turn. `joiners` build a stage and join, everyone else sells a card.
fn join(m: &mut Match, joiners: &[usize]) {
    m.turn(|i, offers| first(offers, if joiners.contains(&i) { joins } else { sells }));
}

fn can_join(m: &Match, seat: usize) -> bool {
    m.table.game.offers(seat).iter().any(joins)
}

fn finish_age(m: &mut Match) {
    while m.table.game.age == 1 && m.decision() == Some(Decision::Play) {
        join(m, &[]);
    }
}

fn coins(m: &Match) -> Vec<i32> {
    m.table.game.players.iter().map(|p| p.coins).collect()
}

fn effects(stage: &Value) -> Vec<Value> {
    let choices = stage["choices"].as_array().expect("choices");
    choices.iter().map(|choice| choice["effects"].clone()).collect()
}

#[test]
fn content() {
    let content = Content::load(&["base", "edifice"]);
    for age in 1..=3 {
        assert_eq!(content.edifices.iter().filter(|e| e.age == age).count(), 5);
    }
    for (name, color) in [
        ("Factory", Color::Brown),
        ("Amphitheater", Color::Grey),
        ("Agora", Color::Green),
    ] {
        let edifice = content.edifices.iter().find(|e| e.name == name).unwrap();
        assert_eq!(edifice.penalty.color, Some(color), "{name}");
    }
    let boards = lobby_boards(&content);
    let carthage = &boards["The Harbor of Carthage"];
    let day = effects(&carthage["A"]["stages"][1]);
    assert_eq!((&day[0][0], &day[1][0]), (&json!("+7 Coins"), &json!("1 Shield")));
    let night = effects(&carthage["B"]["stages"][0]);
    assert_eq!(night, [json!(["+7 Coins", "4 Victory pts"]), json!(["2 Shields"])]);
    let ur = &boards["The Ziggurat of Ur"];
    for stage in ur["B"]["stages"].as_array().unwrap() {
        assert_eq!(stage["effects"].as_array().unwrap().len(), 1);
    }
    assert_eq!(effects(&ur["A"]["stages"][1]).len(), 3);
    let others = lobby_boards(&Content::load(&["base", "leaders"]));
    assert!(others.get("The Ziggurat of Ur").is_none());
}

#[test]
fn pawns_per_player_count() {
    for (seats, pawns) in [(3, 2), (4, 3), (5, 3), (6, 4), (7, 5)] {
        let table = open(&room(5, seats, &["edifice"]));
        let projects: Vec<_> = table
            .game
            .projects
            .all
            .iter()
            .map(|p| (p.edifice.age, p.pawns))
            .collect();
        assert_eq!(projects, [(1, pawns), (2, pawns), (3, pawns)]);
    }
}

#[test]
fn other_games_have_no_projects() {
    let m = Match::new(room(5, 3, &[]));
    assert_eq!(m.view(0)["projects"], json!([]));
    assert!(!can_join(&m, 0));
}

#[test]
fn the_last_pawn_builds_the_edifice() {
    let mut m = game("Money Changer");
    join(&mut m, &[0]);
    let changer = &m.table.game.projects.all[0];
    assert_eq!((changer.pawns, changer.state), (1, State::Open));
    assert_eq!(m.table.game.players[0].coins, 19);
    assert!(!can_join(&m, 0)); // once per Age
    join(&mut m, &[1]);
    assert_eq!(m.table.game.projects.all[0].state, State::Built);
    // Seat 0 sold a card for 3. Both holders gain 4 coins at once.
    assert_eq!(coins(&m), [26, 26, 26]);
    let event = m.last_event();
    assert_eq!(event["edifices"][0]["kind"], "built");
    assert_eq!(event["moves"][1]["join"], json!({ "name": "Money Changer", "cost": 1 }));
    assert!(!can_join(&m, 2)); // nobody can join a finished project
    finish_age(&mut m);
    assert!(m.table.game.players[2].edifice_debt.is_empty());
}

#[test]
fn joining_on_the_same_turn_takes_pawns_from_the_box() {
    let mut m = game("Money Changer");
    join(&mut m, &[0, 1, 2]);
    let changer = &m.table.game.projects.all[0];
    assert_eq!((changer.pawns, changer.state), (0, State::Built));
    assert_eq!(coins(&m), [23, 23, 23]);
}

#[test]
fn cost_must_be_paid_on_top_of_the_stage() {
    let mut m = game("Artisan District");
    m.table.game.players[0].coins = 1;
    assert!(m.table.game.offers(0).iter().any(|o| o.action.kind == Kind::Wonder));
    assert!(!can_join(&m, 0));
}

#[test]
fn failure_costs_a_card_or_a_debt_token() {
    let mut m = game("Belvedere");
    give(&mut m.table.game, 1, &["Lumber Yard"]);
    join(&mut m, &[0]);
    finish_age(&mut m);
    let g = &m.table.game;
    assert_eq!(g.projects.all[0].state, State::Failed);
    let [joined, paid, owes] = &g.players[..] else {
        panic!("three players")
    };
    assert!(joined.edifice_debt.is_empty());
    assert!(paid.cards.is_empty() && paid.edifice_debt.is_empty());
    assert!(names(&g.discard_pile).contains(&"Lumber Yard"));
    assert_eq!(owes.edifice_debt, [2]);
    assert_eq!((g.score(2).edifices, g.score(0).edifices), (-2, 0));
    let events = m.last_event()["edifices"].as_array().unwrap();
    let failed = events.iter().find(|e| e["kind"] == "failed").unwrap();
    let penalties = json!([{ "seat": 1, "card": "Lumber Yard" }, { "seat": 2, "debt": 2 }]);
    assert_eq!(failed["penalties"], penalties);
}

#[test]
fn losing_a_card_never_shows_the_price_of_building_it() {
    let mut m = game_with(&["Belvedere"], room(5, 3, &["edifice", "babel"]));
    // No printed project takes blue cards in Age I, but those are the ones that tile 6 makes more expensive.
    let project = &mut m.table.game.projects.all[0];
    Arc::make_mut(&mut project.edifice).penalty.color = Some(Color::Blue);
    give(&mut m.table.game, 1, &["Altar", "Theater"]);
    join(&mut m, &[0]);
    finish_age(&mut m);
    assert_eq!(
        (m.decision(), m.table.game.acting()),
        (Some(Decision::Penalty), vec![1])
    );
    m.table.game.players.iter_mut().for_each(|p| p.tower = Tiles(1 << 6));
    assert_eq!(m.table.game.build_tax(&card(&m.table.game, "Altar"), false), 1);
    let costs: Vec<_> = m.view(1)["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["cost"].clone())
        .collect();
    assert_eq!(costs, [0, 0]);
    let before = m.table.game.players[1].coins;
    m.turn(|_, _| 1);
    assert_eq!(m.table.game.players[1].coins, before);
}

#[test]
fn the_player_chooses_which_card_to_lose() {
    let mut m = game("Belvedere");
    give(&mut m.table.game, 1, &["Lumber Yard", "Stone Pit"]);
    join(&mut m, &[0]);
    finish_age(&mut m);
    assert_eq!(
        (m.decision(), m.table.game.acting()),
        (Some(Decision::Penalty), vec![1])
    );
    let chooser = m.view(1);
    assert_eq!(chooser["hand"], json!(["Lumber Yard", "Stone Pit"]));
    assert!(chooser["actions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["kind"] == "penalty"));
    assert_eq!(m.view(0)["hand"], json!([]));
    assert!(m.table.game.conflicts.is_empty()); // they wait until the penalty is paid
    m.turn(|_, _| 1);
    let g = &m.table.game;
    assert_eq!(names(&g.players[1].cards), ["Lumber Yard"]);
    assert_eq!((g.conflicts.len(), g.age, m.decision()), (1, 2, Some(Decision::Play)));
}

/// Three times Rhodes with one project, and stages that cost and give nothing.
fn one_project(name: &str, pawns: usize) -> Game {
    let mut g = table(&["Rhodes A"; 3], &["edifice"]);
    g.players[0].slots = vec![vec![free_stage(&[])]; 3];
    g.projects.all = vec![project(edifice(&g, name), pawns)];
    g
}

#[test]
fn coins_are_never_paid_in_part() {
    let mut g = one_project("Money Changer", 2);
    g.players[0].coins = 1;
    let altar = build(&g, "Altar");
    end_age(&mut g, 1, &[(0, altar)]);
    assert_eq!((g.players[0].coins, &g.players[0].edifice_debt[..]), (1, &[2][..]));
    assert_eq!((g.players[1].coins, g.players[1].edifice_debt.len()), (23 - 2, 0));
}

#[test]
fn tokens_are_never_paid_in_part() {
    let mut g = one_project("Concentric Castle", 2);
    g.players[0].tokens = vec![1, 3, 3, -1];
    g.players[1].tokens = vec![1, -1];
    end_age(&mut g, 3, &[]);
    let asked = settle(&mut g, &["1+3"]);
    let options = vec![(0, vec!["1+3".to_string(), "3+3".to_string()])];
    assert_eq!(asked, [("penalty".to_string(), options)]);
    g.players[0].tokens.sort();
    assert_eq!(g.players[0].tokens, [-1, 3]);
    assert_eq!(
        (&g.players[1].tokens[..], &g.players[1].edifice_debt[..]),
        (&[1, -1][..], &[5][..])
    );
}

/// Seat 0 builds its first stage and takes the last pawn of this project. Returns the points that the Edifice brings.
fn gain(g: &mut Game, name: &str) -> i32 {
    let before = g.score(0).edifices;
    g.projects.all = vec![project(edifice(g, name), 1)];
    let player = &mut g.players[0];
    player.joined = [false; 4];
    player.pawns = [0; 4];
    player.coins = 20;
    player.stages_built.clear();
    player.built_slots.clear();
    begin(g, g.projects.all[0].edifice.age, 0);
    let mut moves: Moves = (0..g.n)
        .map(|i| (i, Action::new(Kind::Discard, &g.hands[i][0])))
        .collect();
    moves.insert(0, Action::new(Kind::Wonder, &g.hands[0][0]).staged(0).joining());
    g.step(moves).expect("legal moves");
    g.score(0).edifices - before
}

#[test]
fn rewards() {
    let mut g = one_project("Archives", 1);
    give(&mut g, 0, &["Lumber Yard", "Loom", "Altar"]);
    g.players[0].tokens = vec![1, -1, -1];
    for (name, points) in [("Archives", 3), ("Artisan District", 2), ("Amphitheater", 1)] {
        assert_eq!(gain(&mut g, name), points, "{name}");
    }
    let shields = g.players[0].shields();
    gain(&mut g, "Curtain Wall");
    assert_eq!(g.players[0].shields(), shields + 1);
    gain(&mut g, "Military School");
    g.players[0].tokens.sort();
    assert_eq!(g.players[0].tokens, [1, 5]);
    give(&mut g, 0, &["Workers Guild"]);
    give(&mut g, 1, &["Lumber Yard"]);
    let guilds = g.score(0).guilds;
    assert!(guilds > 0);
    assert_eq!(gain(&mut g, "Agora"), guilds);
    assert_eq!(g.score(0).guilds, guilds);
    assert_eq!(gain(&mut g, "Belvedere"), 1); // the stage of this turn
}

#[test]
fn ur_takes_pawns_from_the_box() {
    let mut room = room(5, 3, &["edifice"]);
    room["players"][0]["wonder"] = json!("The Ziggurat of Ur");
    let mut m = game_with(&["Money Changer", "Factory", "Agora"], room);
    let g = &mut m.table.game;
    let pawn = free_stage(&g.players[0].wonder.stages[1].forms()[0].effects);
    g.players[0].slots[0] = vec![pawn.clone()];
    g.players[2].slots[0] = vec![pawn];
    join(&mut m, &[0]);
    // One pawn from the stage and one for joining. Only the second leaves the card.
    let g = &m.table.game;
    assert_eq!((g.players[0].pawns[1], g.projects.all[0].pawns), (2, 1));
    join(&mut m, &[1]);
    assert_eq!(m.table.game.players[0].coins, 20 - 1 + 3 + 2 * 4);
    // A pawn taken after the Edifice is built is rewarded at once.
    let before = m.table.game.players[2].coins;
    let stage = |o: &Offer| o.action.kind == Kind::Wonder;
    m.turn(|i, offers| {
        if i == 2 {
            first(offers, stage)
        } else {
            first(offers, sells)
        }
    });
    assert_eq!(m.table.game.players[2].coins, before + 4);
}

#[test]
fn carthage_keeps_one_of_two_effects() {
    let mut room = room(5, 3, &["edifice"]);
    room["players"][0]["wonder"] = json!("The Harbor of Carthage");
    let mut m = game_with(&["Money Changer", "Factory", "Agora"], room);
    let carthage = &mut m.table.game.players[0];
    let choices = carthage.wonder.stages[1].forms();
    carthage.slots[1] = choices.iter().map(|stage| free_stage(&stage.effects)).collect();
    let build_stage = |m: &mut Match, option: usize| {
        let like = |o: &Offer| o.action.kind == Kind::Wonder && !joins(o) && o.action.stage == Some(option);
        m.turn(|i, offers| {
            if i == 0 {
                first(offers, like)
            } else {
                first(offers, sells)
            }
        });
    };
    build_stage(&mut m, 0);
    let offered = m.view(0);
    let stages = offered["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "wonder");
    let mut details: Vec<_> = stages.map(|a| a["detail"].as_str().unwrap()).collect();
    details.sort();
    details.dedup();
    assert_eq!(details, ["+7 Coins, 2 Victory pts", "1 Shield, 2 Victory pts"]);
    build_stage(&mut m, 1);
    assert_eq!(m.table.game.players[0].shields(), 1);
    let stage = &m.view(0)["cities"][0]["board"]["stages"][1];
    assert_eq!(stage["effects"], json!(["1 Shield", "2 Victory pts"]));
    assert!(stage.get("choices").is_none());
}

#[test]
fn random_games_replay() {
    let extras: [&[&str]; 4] = [
        &["leaders", "edifice"],
        &["cities", "edifice"],
        &["wonderpack", "edifice"],
        &["leaders", "cities", "wonderpack", "edifice"],
    ];
    let mut joined = 0;
    for seed in 0..12 {
        let mut rng = Rng::new(seed as u64);
        let mut room = room(seed as u64, 3 + seed % 5, extras[seed % 4]);
        for (i, player) in room["players"].as_array_mut().unwrap().iter_mut().enumerate() {
            player["side"] = json!(rng.choice(&["A", "B"]));
            player["bot"] = json!(i > 1);
        }
        let mut m = Match::new(room);
        while !m.table.game.done() {
            m.turn(|_, offers| {
                let joining: Vec<_> = (0..offers.len()).filter(|&k| joins(&offers[k])).collect();
                if joining.is_empty() {
                    rng.below(offers.len())
                } else {
                    *rng.choice(&joining)
                }
            });
            assert!(m.table.game.players.iter().all(|p| p.coins >= 0));
        }
        joined += m
            .table
            .game
            .players
            .iter()
            .map(|p| p.pawns.iter().sum::<usize>())
            .sum::<usize>();
        let end = m.view(0);
        for city in end["cities"].as_array().unwrap() {
            let score = city["score_breakdown"].as_object().unwrap();
            let parts = score.iter().filter(|(key, _)| *key != "total");
            let sum: i64 = parts.map(|(_, points)| points.as_i64().unwrap()).sum();
            assert_eq!(score["total"], sum);
        }
        assert_eq!(end, view(&open(&m.room), 0), "seed {seed}");
    }
    assert!(joined > 30, "{joined}");
}
