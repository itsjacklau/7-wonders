//! The promo cards, the Island of Catan and Cédrick & Thomas.

use crate::common::board::{build, card, give, play, table};
use crate::setup::{begin, first, names, open, room, settle, Asked, Match};
use serde_json::{json, Value};
use seven_wonders::cards::{Card, Content, Power, Resource};
use seven_wonders::game::{victory, Action, Decision, Game, Kind, Moves};
use std::collections::BTreeSet;
use std::sync::Arc;

const ALL: [&str; 5] = ["cities", "leaders", "wonderpack", "edifice", "promos"];
const WITH_BABEL: [&str; 6] = ["cities", "leaders", "wonderpack", "edifice", "promos", "babel"];
/// Promos that games before rules revision 5 did not have.
const LATER: [&str; 6] = [
    "Courtesans Guild",
    "Societas Pictorium",
    "Stevie",
    "Esteban",
    "Wil",
    "Nimrod",
];

fn catan() -> Game {
    table(&["Catan A", "Rhodes A", "Giza A"], &ALL)
}

fn great_wall() -> Game {
    table(&["Wall A", "Rhodes A", "Giza A"], &WITH_BABEL)
}

fn cards(g: &Game, names: &[&str]) -> Vec<Arc<Card>> {
    names.iter().map(|name| card(g, name)).collect()
}

fn question(name: &str, options: &[(usize, &[&str])]) -> Asked {
    let texts = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    (
        name.into(),
        options.iter().map(|(i, names)| (*i, texts(names))).collect(),
    )
}

#[test]
fn cards_need_their_expansion() {
    let has = |expansions: &[&str], name: &str| Content::load(expansions).card(name).is_some();
    for name in [
        "Architects Guild",
        "Gamers Guild",
        "Mourners Guild",
        "Societas Pictorium",
    ] {
        assert!(has(&["base", "promos"], name), "{name}");
    }
    let absent = [
        "Shadow Guild",
        "Forgers Guild",
        "Diplomats Guild",
        "Engineers Guild",
        "Louis",
    ];
    let later = LATER.into_iter().filter(|name| *name != "Societas Pictorium");
    for name in absent.into_iter().chain(later) {
        assert!(!has(&["base", "promos"], name), "{name}");
    }
    assert!(!has(&["base", "leaders", "promos"], "Nimrod"));
    assert!(has(&["base", "leaders", "promos", "babel"], "Nimrod"));
    let content = Content::load(&["base", "promos"]);
    assert!(content.wonder("The Island of Catan", "A").is_none());
}

fn free_for_catan(g: &mut Game, name: &str) -> bool {
    g.players[0].coins = 0;
    g.can_build_card(0, &card(g, name))
}

#[test]
fn harbor_works_beside_a_clandestine_wharf() {
    let mut g = catan();
    give(&mut g, 0, &["Sawmill", "West Clandestine Wharf"]);
    assert!(free_for_catan(&mut g, "Apothecary")); // two wood for one loom
}

#[test]
fn guild_points() {
    let mut g = catan();
    give(&mut g, 1, &["Workers Guild", "Sappho"]);
    give(&mut g, 2, &["Spies Guild", "Mint"]);
    g.players[1].tokens = vec![1, 3, -1];
    g.players[2].tokens = vec![5];
    g.players[1].coins = 40;
    g.players[2].coins = 5;
    g.players[0].pawns = [0, 1, 1, 0];
    for (name, points) in [
        ("Architects Guild", 6),
        ("Mourners Guild", 3),
        ("Gamers Guild", 10),
        ("Shadow Guild", 1),
        ("Diplomats Guild", 1),
        ("Forgers Guild", 5),
        ("Engineers Guild", 0),
    ] {
        let before = g.score(0).guilds;
        give(&mut g, 0, &[name]);
        assert_eq!(g.score(0).guilds - before, points, "{name}");
    }
    let found = g.guild_detail(0);
    assert!(found.contains(&("Gamers Guild".into(), 14, 10)));
    let guilds = g.score(0).guilds;
    assert_eq!(found.iter().map(|(_, _, points)| points).sum::<i32>(), guilds);
    g.players[0].pawns[3] = 1; // the Engineers Guild wants a pawn of each Age
    assert_eq!(g.score(0).guilds, guilds + 7);
}

#[test]
fn louis_loses_a_point_per_victory() {
    let mut g = catan();
    give(&mut g, 0, &["Louis"]);
    assert_eq!(g.score(0).leaders, 7);
    g.players[0].tokens = vec![1, 5, -1];
    assert_eq!(g.score(0).leaders, 5);
}

#[test]
fn harbor_trades_two_equal_resources_once() {
    let mut g = catan();
    assert!(!free_for_catan(&mut g, "Baths"));
    assert!(!free_for_catan(&mut g, "Apothecary"));
    give(&mut g, 0, &["Sawmill"]); // two wood
    assert!(free_for_catan(&mut g, "Apothecary")); // one loom
                                                   // Four wood trade for one resource a turn, never two.
    give(&mut g, 0, &["Tree Farm", "Forest Cave"]);
    assert!(!free_for_catan(&mut g, "Traders Guild"));
}

#[test]
fn harbor_needs_brown_or_grey_cards() {
    let mut g = catan();
    give(&mut g, 0, &["Caravansery", "Lumber Yard"]);
    assert!(!free_for_catan(&mut g, "Apothecary"));
}

#[test]
fn harbor_payment_menu_matches_the_cheapest() {
    let mut g = catan();
    give(&mut g, 0, &["Sawmill"]);
    give(&mut g, 1, &["Loom"]);
    let apothecary = build(&g, "Apothecary");
    assert_eq!(g.card_payment(0, &apothecary.card, None).unwrap().pay.total, 0);
    assert_eq!(g.payment_options(0, &apothecary)[0].total, 0);
}

/// Go on to the moment before Age I at which everyone plays a Leader.
fn go_to_recruit(g: &mut Game) {
    while g.ask.as_ref().unwrap().kind != Decision::Recruit {
        let legal = |i: usize| g.legal_actions(i, g.options(i)).swap_remove(0);
        let moves: Moves = g.acting().into_iter().map(|i| (i, legal(i))).collect();
        g.step(moves).expect("legal moves");
    }
}

/// One seat recruits a Leader, whatever was in its hand. Returns the questions that follow, answered in order by name.
fn recruit(g: &mut Game, seat: usize, leader: Action, answers: &[&str]) -> Vec<Asked> {
    go_to_recruit(g);
    g.ask.as_mut().unwrap().options = vec![(seat, vec![leader.card.clone()])];
    g.step(Moves::from([(seat, leader)])).expect("a legal Leader");
    settle(g, answers)
}

#[test]
fn the_guild_is_named_when_the_leader_it_copied_asks() {
    let mut m = Match::new(room(1, 3, &ALL));
    let g = &mut m.table.game;
    give(g, 1, &["Stevie"]);
    give(g, 0, &["Lumber Yard", "Clay Pool", "Glassworks", "Loom"]);
    g.players[0].coins = 20;
    let guild = card(g, "Courtesans Guild");
    g.go_to_turn(3, 0, vec![vec![guild; 7]; 3]);
    m.turn(|i, offers| {
        let kind = if i == 0 { Kind::Build } else { Kind::Discard };
        first(offers, |o| o.action.kind == kind)
    });
    assert_eq!(m.decision(), Some(Decision::CopyLeader));
    m.turn(|_, offers| first(offers, |o| o.action.card.name == "Stevie"));
    assert_eq!((m.decision(), m.table.game.question), (Some(Decision::Choice), "stage"));
    assert_eq!(m.view(0)["causes"], json!([{ "seat": 0, "card": "Courtesans Guild" }]));
}

#[test]
fn costs() {
    let g = great_wall();
    for (name, coins) in [("Esteban", 5), ("Wil", 3), ("Nimrod", 3)] {
        assert_eq!(card(&g, name).cost.coins, coins, "{name}");
    }
    use Resource::*;
    let guild = [(Wood, 1), (Bricks, 1), (Glass, 1), (Linen, 1)];
    for (name, cost) in [
        ("Courtesans Guild", &guild[..]),
        ("Societas Pictorium", &[(Wood, 1), (Stone, 2), (Bricks, 2)]),
    ] {
        let mut resources = card(&g, name).cost.resources.clone();
        resources.sort();
        assert_eq!(resources, cost, "{name}");
    }
}

#[test]
fn societas_counts_the_colors_of_age_cards() {
    let mut g = great_wall();
    give(
        &mut g,
        0,
        &["Altar", "Theater", "Barracks", "Sappho", "Societas Pictorium"],
    );
    assert_eq!(g.score(0).guilds, 3); // blue, red and purple
}

/// A seat that has the resources builds the Courtesans Guild in Age III.
fn build_courtesans(g: &mut Game, seat: usize, answers: &[&str]) -> Vec<Asked> {
    give(g, seat, &["Lumber Yard", "Clay Pool", "Glassworks", "Loom"]);
    let guild = build(g, "Courtesans Guild");
    play(g, 3, &[(seat, guild)]);
    settle(g, answers)
}

#[test]
fn courtesans_copy_a_neighbors_leader_but_never_esteban() {
    let mut g = great_wall();
    give(&mut g, 1, &["Esteban", "Sappho"]);
    give(&mut g, 2, &["Caesar"]);
    let asked = build_courtesans(&mut g, 0, &["Caesar"]);
    assert_eq!(asked, [question("copy_leader", &[(0, &["Sappho", "Caesar"])])]);
    assert_eq!(g.players[0].shields(), 2);
    give(&mut g, 1, &["Diplomats Guild"]);
    assert_eq!(g.score(1).guilds, 1); // Caesar himself, not the copy
}

/// Everyone sells a card, and then seat 0 copies a Leader that seat 1 has.
fn copy(g: &mut Game, name: &str) {
    give(g, 1, &[name]);
    g.players[0].pending_copies = 1;
    play(g, 1, &[]);
    settle(g, &[name]);
}

#[test]
fn a_copied_leader_works_like_a_recruited_one() {
    let mut g = great_wall();
    g.players[0].tokens = vec![3, 3];
    let mut points = 0;
    for (name, more) in [("Gorgo", 3), ("Cynisca", 6), ("Agrippina", 7)] {
        copy(&mut g, name);
        points += more;
        assert_eq!(g.score(0).leaders, points, "{name}");
    }
    give(&mut g, 0, &["Sappho"]); // worth 2, and Agrippina is no longer alone
    assert_eq!(g.score(0).leaders, 3 + 6 + 2);
    g.players[0].coins = 50;
    copy(&mut g, "Makeda");
    assert_eq!(g.score(0).leaders, 3 + 6 + 2 + 5);
    assert!(g.players[1].copied_leaders.is_empty());
}

#[test]
fn a_copied_leader_acts_at_once() {
    let mut g = great_wall();
    copy(&mut g, "Nitocris");
    assert_eq!(g.players[0].tokens, [victory(1)]);
    copy(&mut g, "Berenice");
    let coins = g.players[0].coins;
    play(&mut g, 1, &[]);
    assert_eq!(g.players[0].coins, coins + 4); // one more than the 3 for the card
    g.players[2].tokens = vec![-1];
    let before = [1, 2].map(|i| g.players[i].coins);
    copy(&mut g, "Arsinoe");
    let after = [1, 2].map(|i| g.players[i].coins);
    assert_eq!(after, before.map(|coins| coins + 3 - 1)); // the sale, and 1 coin lost in Age I
}

#[test]
fn stevie_pays_for_the_chosen_stage() {
    let mut g = great_wall();
    let prices: Vec<_> = (0..g.players[0].stage_options().len())
        .map(|k| g.cash_price(0, Some(k)))
        .collect();
    let (least, most) = (*prices.iter().min().unwrap(), *prices.iter().max().unwrap());
    assert!(most > least);
    let k = prices.iter().position(|&price| price == most).unwrap();
    let stevie = build(&g, "Stevie");
    let bank = |g: &Game, stage| g.card_payment(0, &stevie.card, stage).map(|price| price.bank);
    assert_eq!((bank(&g, Some(k)), bank(&g, None)), (Some(most), Some(least)));
    g.players[0].coins = least - 1;
    assert_eq!(bank(&g, None), None);
    g.players[0].coins = 20;
    recruit(&mut g, 0, stevie.staged(k), &[]);
    let player = &g.players[0];
    assert_eq!(
        (&player.built_slots[..], names(&player.stage_cards)),
        (&[k][..], vec!["Stevie"])
    );
    let coins = |power: &Power| {
        if let Power::Coins { amount } = power {
            *amount
        } else {
            0
        }
    };
    let given: i32 = player.stages_built[0].effects.iter().map(|e| coins(&e.power)).sum();
    assert_eq!(player.coins, 20 - most + given);
    assert!(player.has("Stevie")); // still a Leader for the Diplomats Guild
}

#[test]
fn stevie_needs_a_stage_to_build() {
    let mut g = great_wall();
    let stevie = card(&g, "Stevie");
    assert!(g.card_payment(1, &stevie, None).is_some());
    g.players[1].built_slots = (0..g.players[1].slots.len()).collect();
    assert!(g.card_payment(1, &stevie, None).is_none());
}

#[test]
fn stevie_ignores_architects() {
    let mut g = great_wall();
    give(&mut g, 1, &["Imhotep"]);
    assert_eq!(g.cash_price(1, None), 2);
    let stevie = build(&g, "Stevie");
    recruit(&mut g, 1, stevie, &[]);
    assert_eq!((g.players[1].coins, g.players[1].stages_built.len()), (18, 1));
}

#[test]
fn a_copied_stevie_builds_a_stage_or_not() {
    for (answer, coins, stages) in [("0", 18, 1), ("none", 20, 0)] {
        let mut g = great_wall();
        give(&mut g, 0, &["Stevie"]);
        let asked = build_courtesans(&mut g, 1, &["Stevie", answer]);
        let questions: Vec<_> = asked.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(questions, ["copy_leader", "stage"]);
        assert_eq!((g.players[1].coins, g.players[1].stages_built.len()), (coins, stages));
    }
}

#[test]
fn wil() {
    let mut g = great_wall();
    go_to_recruit(&mut g);
    let hands: [&[&str]; 3] = [&["Plato"], &["Caesar", "Midas"], &["Sappho", "Nero"]];
    for (i, hand) in hands.iter().enumerate() {
        g.players[i].leaders_hand = cards(&g, hand);
    }
    g.leader_box = cards(&g, &["Varro", "Euclid", "Bilkis"]);
    let wil = build(&g, "Wil");
    let asked = recruit(&mut g, 0, wil, &["Midas", "Nero", "Nero"]);
    let give = question("give", &[(1, hands[1]), (2, hands[2])]);
    assert_eq!(asked, [give, question("take", &[(0, &["Midas", "Nero"])])]);
    assert_eq!(names(&g.players[0].cards), ["Wil", "Nero"]);
    assert_eq!(g.players[0].coins, 17); // Nero was free
    let left: Vec<_> = g.players.iter().map(|p| names(&p.leaders_hand)).collect();
    assert_eq!(
        left,
        [vec!["Plato"], vec!["Caesar", "Bilkis"], vec!["Sappho", "Euclid"]]
    );
    assert_eq!(names(&g.leader_box), ["Midas", "Varro"]);
}

#[test]
fn wil_asks_opponents_not_the_partner() {
    let mut g = table(&["Rhodes A"; 4], &["leaders", "promos", "armada"]);
    g.teams = true;
    let wil = build(&g, "Wil");
    let asked = recruit(&mut g, 2, wil, &[]);
    let seats: Vec<_> = asked[0].1.iter().map(|(i, _)| *i).collect();
    assert_eq!((asked[0].0.as_str(), seats), ("give", vec![0, 1]));
}

#[test]
fn nimrod() {
    let mut g = great_wall();
    g.players[0].tiles = vec![5, 7];
    let altar = card(&g, "Altar");
    let lay = |tile: usize| Action::new(Kind::Tower, &altar).staged(tile);
    play(&mut g, 1, &[(0, lay(5))]);
    assert_eq!(g.players[0].coins, 20);
    give(&mut g, 0, &["Nimrod"]);
    play(&mut g, 1, &[(0, lay(7))]);
    assert_eq!((g.players[0].coins, g.score(0).leaders), (23, 2));
}

/// The hands of all seats, before and after a turn in which seat 0 takes this offer and the others their first.
fn pass(m: &mut Match, pick: usize) -> [Vec<BTreeSet<String>>; 2] {
    let hands = |m: &Match| {
        let hand = |i: usize| serde_json::from_value(m.view(i)["hand"].clone()).unwrap();
        (0..3).map(hand).collect::<Vec<BTreeSet<String>>>()
    };
    let before = hands(m);
    m.turn(|i, _| if i == 0 { pick } else { 0 });
    [before, hands(m)]
}

#[test]
fn esteban_freezes_one_pass() {
    let mut m = Match::new(room(8, 3, &["leaders", "promos"]));
    m.go_to(Decision::Play);
    give(&mut m.table.game, 0, &["Esteban"]);
    let view = m.view(0);
    assert_eq!(view["can_freeze"], true);
    assert_eq!(m.view(1)["can_freeze"], false);
    let [before, after] = pass(&mut m, view["actions"].as_array().unwrap().len());
    assert!(before
        .iter()
        .zip(&after)
        .all(|(before, after)| after.is_subset(before) && after != before));
    let saved = m.room["log"].as_array().unwrap().last().unwrap()["moves"]["0"]
        .as_array()
        .unwrap();
    assert_eq!(saved.last(), Some(&json!("freeze")));
    assert_eq!(m.last_event()["moves"][0]["freeze"], true);
    assert_eq!(m.view(0)["can_freeze"], false); // once per game
    let [before, after] = pass(&mut m, 0);
    assert!(after[1].is_subset(&before[0]) && after[1] != before[0]);
}

#[test]
fn no_freeze_on_the_last_turn() {
    let mut g = great_wall();
    give(&mut g, 0, &["Esteban"]);
    for (turn, allowed) in [(4, true), (5, false)] {
        begin(&mut g, 1, turn);
        assert_eq!(g.can_freeze(0), allowed, "turn {turn}");
    }
    let sell = |i: usize| Action::new(Kind::Discard, &g.hands[i][0]);
    let mut moves: Moves = (0..3).map(|i| (i, sell(i))).collect();
    moves.get_mut(&0).unwrap().freeze = true;
    assert!(g.step(moves).unwrap_err().contains("cannot freeze"));
}

#[test]
fn older_saves_are_dealt_without_them() {
    let mut saved = room(3, 5, &WITH_BABEL);
    let has = |room: &Value, name: &str| open(room).game.content.card(name).is_some();
    assert!(LATER.iter().all(|name| has(&saved, name)));
    saved["rules_revision"] = json!(4);
    assert!(!LATER.iter().any(|name| has(&saved, name)));
}

/// Whole games in which bots play every promo, and each save replays to the same scores.
#[test]
fn bots_play_them() {
    let mut courtesans = false;
    for seed in 0..6 {
        let mut room = room(seed, 7, &WITH_BABEL);
        for player in room["players"].as_array_mut().unwrap() {
            player["bot"] = json!(true);
        }
        let mut m = Match::new(room);
        m.turn(|_, _| unreachable!("only bots play"));
        assert!(m.table.game.done());
        let mut moves = m
            .table
            .journal
            .iter()
            .flat_map(|event| event["moves"].as_array().unwrap());
        courtesans |= moves.any(|told| told["name"] == "Courtesans Guild");
        let again = open(&m.room);
        for i in 0..7 {
            assert_eq!(
                again.game.score(i).parts(),
                m.table.game.score(i).parts(),
                "seed {seed}"
            );
        }
    }
    assert!(courtesans);
}

/// Seat 0 recruits Cédrick & Thomas before Age I and gives this answer at its end. Returns the conflicts of that Age.
fn wars(answer: usize) -> Vec<Vec<Vec<i32>>> {
    let mut m = Match::new(room(3, 3, &["leaders", "promos"]));
    m.go_to(Decision::Recruit);
    let g = &mut m.table.game;
    let leader = card(g, "Cédrick & Thomas");
    g.ask.as_mut().unwrap().options[0].1 = vec![leader];
    m.go_to(Decision::Choice);
    let view = m.view(0);
    assert_eq!((&view["question"], &view["hand"]), (&json!("war"), &json!([])));
    let labels: Vec<_> = view["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["label"].as_str().unwrap())
        .collect();
    assert!(labels.len() == 2 && labels.iter().all(|label| !label.is_empty()));
    assert_eq!(m.view(1)["actions"], json!([]));
    m.turn(|_, _| answer);
    let moves = m
        .table
        .journal
        .iter()
        .flat_map(|event| event["moves"].as_array().unwrap());
    let said: Vec<_> = moves
        .filter(|told| told["kind"] == "choice")
        .map(|told| &told["said"])
        .collect();
    assert!(said.len() == 1 && said[0].is_string());
    let conflicts = m.table.game.conflicts.iter().filter(|c| c.age == 1);
    conflicts.map(|c| c.tokens.clone()).collect()
}

#[test]
fn no_war() {
    assert!(wars(0).is_empty());
}

#[test]
fn two_wars() {
    let wars = wars(1);
    assert_eq!(wars.len(), 2);
    assert_eq!(wars[0], wars[1]);
}
