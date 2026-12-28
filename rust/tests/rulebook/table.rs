//! What a seat sees and can choose in a game that comes from a saved room.

use crate::rules::raise;
use crate::saved::{bots_from, finish, open, reach, room, set, turn, view};
use serde_json::{json, Value};
use seven_wonders::cards::{Power, Scope};
use seven_wonders::game::{Decision, Kind};
use seven_wonders::table::Table;
use std::collections::BTreeSet;

fn first(table: &Table, seat: usize, kind: Kind, name: &str) -> usize {
    let offers = table.game.offers(seat);
    let same =
        |o: &seven_wonders::offers::Offer| o.action.kind == kind && [&o.action.card.name[..], ""].contains(&name);
    offers.iter().position(same).expect("an offer")
}

#[test]
fn extra_leader_is_optional() {
    // Rome's Night stages let you recruit another Leader. You may also keep them all.
    let (mut room, mut table) = reach("The Colosseum of Rome", Decision::LeaderBuild, &["leaders"]);
    let of = |table: &Table| {
        let p = &table.game.players[0];
        (p.coins, p.cards.clone(), p.leaders_hand.clone())
    };
    let (before, seen) = (of(&table), view(&table, 0));
    let actions = seen["actions"].as_array().unwrap();
    let (skip, builds) = actions.split_last().unwrap();
    assert_eq!(skip["kind"], "skip");
    assert!(builds.iter().all(|a| a["kind"] == "build"));
    let named: BTreeSet<_> = builds.iter().map(|a| a["name"].as_str()).collect();
    assert_eq!(
        seen["hand"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<BTreeSet<_>>(),
        named
    );
    let step = table.journal.len();
    turn(&mut table, &mut room, |_, _| builds.len());
    assert!(table.journal[step]["moves"]
        .as_array()
        .unwrap()
        .contains(&json!({ "seat": 0, "kind": "skip" })));
    assert_eq!(of(&table), before);
    assert_eq!(view(&open(&room), 0), view(&table, 0));
}

#[test]
fn discard_build_is_optional() {
    let (mut room, mut table) = reach("The Mausoleum of Halicarnassus", Decision::DiscardBuild, &[]);
    let seen = view(&table, 0);
    let skip = seen["actions"].as_array().unwrap().len() - 1;
    assert_eq!(seen["actions"][skip]["kind"], "skip");
    assert!(!seen["hand"]
        .as_array()
        .unwrap()
        .contains(&seen["actions"][skip]["name"]));
    assert!(seen["causes"][0]["stage"].is_number());
    let (cards, pile) = (table.game.players[0].cards.clone(), table.game.discard_pile.clone());
    let step = table.journal.len();
    turn(&mut table, &mut room, |_, _| skip);
    assert_eq!(table.journal[step]["moves"], json!([{ "seat": 0, "kind": "skip" }]));
    assert_eq!(table.game.players[0].cards[..cards.len()], cards);
    assert_eq!(table.game.discard_pile[..pile.len()], pile);
    assert_eq!(view(&open(&room), 0), view(&table, 0));
}

#[test]
fn timeout_never_buys_an_extra_leader() {
    let (_, table) = reach("The Colosseum of Rome", Decision::LeaderBuild, &["leaders"]);
    assert_eq!(table.game.offers(0)[table.on_timeout(0)].action.kind, Kind::Skip);
}

#[test]
fn leader_deck_direction_and_secrecy() {
    for (revision, neighbor) in [(3, 1), (4, 2)] {
        let mut room = room(11, 3, &["leaders", "cities"]);
        set(
            &mut room,
            json!({ "expert": false, "bonus": false, "rules_revision": revision }),
        );
        let mut table = open(&room);
        let leaders = table.game.content.cards.iter().filter(|c| c.color.name() == "white");
        assert_eq!(leaders.count(), 34);
        let hand = view(&table, 0)["hand"].as_array().unwrap().clone();
        turn(&mut table, &mut room, |_, _| 0);
        let seen = view(&table, neighbor);
        assert_eq!(seen["hand"].as_array().unwrap()[..], hand[1..]);
        for (i, told) in seen["journal"][0]["moves"].as_array().unwrap().iter().enumerate() {
            assert_eq!(*told, json!({ "seat": i, "kind": "draft" })); // not which Leader
        }
        assert_eq!(view(&table, 0), view(&open(&room), 0));
    }
}

#[test]
fn saved_games_keep_the_values_they_started_with() {
    for (revision, whose, points, shields) in [(6, Scope::Others, 2, 3), (7, Scope::Neighbours, 4, 2)] {
        let mut room = room(3, 4, &["cities", "edifice"]);
        room["rules_revision"] = json!(revision);
        let content = open(&room).game.content;
        let dive = &content.card("Dive").unwrap().effects[1].power;
        assert!(matches!(dive, Power::Grant { scope, .. } if *scope == whose));
        let byzantium = content.wonder("The Hagia Sophia of Byzantium", "A").unwrap();
        assert_eq!(byzantium.stages[1].effects[1].power, Power::VictoryPoints { points });
        let castle = content.edifices.iter().find(|e| e.name == "Concentric Castle").unwrap();
        assert_eq!(castle.effects[0].power, Power::Military { shields });
    }
}

#[test]
fn discard_one_copy_pass_the_other() {
    let mut room = room(0, 4, &[]);
    let mut table = open(&room);
    let copies = |table: &Table, i: usize| {
        let hand = view(table, i)["hand"].as_array().unwrap().clone();
        hand.iter().filter(|name| *name == "Scriptorium").count()
    };
    assert_eq!(copies(&table, 0), 2);
    turn(&mut table, &mut room, |t, i| {
        first(t, i, Kind::Discard, if i == 0 { "Scriptorium" } else { "" })
    });
    assert_eq!(copies(&table, 1), 1);
}

#[test]
fn wonder_shortfall_and_legal_actions() {
    let mut start = room(1, 3, &[]);
    for (i, wonder) in [
        "The Lighthouse of Alexandria",
        "The Pyramids of Giza",
        "The Colossus of Rhodes",
    ]
    .iter()
    .enumerate()
    {
        start["players"][i]["wonder"] = json!(wonder);
    }
    let stages = |seen: &Value| {
        let mut found = seen["actions"].as_array().unwrap().clone();
        found.retain(|a| a["kind"] == "wonder");
        found
    };
    // Alexandria needs two stones. Giza can sell only one.
    let seen = view(&open(&start), 0);
    assert_eq!(seen["blocked_stages"][0]["missing"], json!(["stone"]));
    assert!(stages(&seen).is_empty());
    for coins in [1, 2] {
        let (mut room, mut table) = (start.clone(), open(&start));
        table.game.players[0].coins = coins;
        turn(&mut table, &mut room, |t, i| match i {
            0 => first(t, 0, Kind::Build, "Stone Pit"),
            _ => first(t, i, Kind::Discard, ""),
        });
        let seen = view(&table, 0);
        if coins == 1 {
            assert!(stages(&seen).is_empty());
            let why = json!([{ "stage": 1, "reason": "coins", "short": 1, "cost": 2, "missing": [] }]);
            assert_eq!(seen["blocked_stages"], why);
        } else {
            assert_eq!(seen["blocked_stages"], json!([]));
            assert!(!stages(&seen).is_empty() && stages(&seen).iter().all(|a| a["cost"] == 2));
        }
    }
    let mut table = open(&start);
    raise(&mut table.game, 0, "Alexandria A", 9);
    assert_eq!(view(&table, 0)["blocked_stages"], json!([{ "reason": "complete" }]));
}

#[test]
fn missing_owned_and_trade_hints() {
    let mut table = open(&room(0, 4, &[]));
    let hint = |table: &Table| view(table, 0)["hints"]["Scriptorium"].clone();
    let card = |table: &Table, name: &str| table.game.content.card(name).unwrap().clone();
    assert_eq!(hint(&table)["missing"], json!(["paper"]));
    let press = card(&table, "Press");
    table.game.players[1].cards.push(press);
    table.game.players[0].coins = 1;
    assert_eq!(
        (&hint(&table)["reason"], &hint(&table)["short"]),
        (&json!("coins"), &json!(1))
    );
    table.game.players[0].coins = 3;
    assert_eq!((&hint(&table)["cost"], &hint(&table)["left"]), (&json!(2), &json!(2)));
    let scriptorium = card(&table, "Scriptorium");
    table.game.players[0].cards.push(scriptorium);
    assert_eq!(hint(&table), json!({ "reason": "owned" }));
}

#[test]
fn old_rules_and_replay() {
    let mut room = room(9, 4, &["cities", "leaders"]);
    room["rules_revision"] = json!(2);
    bots_from(&mut room, 1);
    let mut table = open(&room);
    finish(&mut table, &mut room, |t, _| {
        assert!(!matches!(t.game.decision, Decision::Loss | Decision::Victory)); // nobody was asked then
        0
    });
    assert_eq!(view(&table, 0), view(&open(&room), 0));
}

#[test]
fn hands_go_to_the_neighbor_the_table_names() {
    let mut room = room(11, 5, &["leaders", "cities"]);
    let mut table = open(&room);
    let mut last: Option<((Decision, u8), usize, Vec<Vec<String>>)> = None;
    let mut passed = BTreeSet::new();
    while !table.game.done() {
        let (seen, decision, age) = (view(&table, 0), table.game.decision, table.game.age);
        if matches!(decision, Decision::Play | Decision::Draft) {
            let hand = |i: usize| -> Vec<String> { serde_json::from_value(view(&table, i)["hand"].clone()).unwrap() };
            let hands: Vec<_> = (0..5).map(hand).collect();
            let same = last
                .as_ref()
                .filter(|l| l.0 == (decision, age) && table.game.turn > l.1);
            if let Some((_, _, before)) = same {
                let right = if decision == Decision::Draft {
                    seen["draft_direction"] == "right"
                } else {
                    age == 2
                };
                for (i, before) in before.iter().enumerate() {
                    // The seat after yours is on your left.
                    let now = &hands[if right { i + 4 } else { i + 1 } % 5];
                    assert_eq!(now.len(), before.len() - 1);
                    assert!(now.iter().all(|name| before.contains(name)));
                }
                passed.insert((decision.name(), age, right));
            }
            last = Some(((decision, age), table.game.turn, hands));
        }
        turn(&mut table, &mut room, |_, _| 0);
    }
    let all = [
        ("draft", 0, true),
        ("play", 1, false),
        ("play", 2, true),
        ("play", 3, false),
    ];
    assert_eq!(passed, BTreeSet::from(all));
}
