//! The review after a game, and the coach during one.

use crate::saved::{bots_from, open, room, turn};
use serde_json::{json, Value};
use seven_wonders::review::{study, verdict};
use seven_wonders::rng::Rng;
use std::collections::BTreeSet;

fn finished() -> Value {
    let mut room = room(4, 4, &[]);
    bots_from(&mut room, 0);
    open(&room).resolve(&mut room).unwrap();
    room["players"][0]["bot"] = json!(false);
    room
}

#[test]
fn it_finds_choices() {
    let room = finished();
    let saved = serde_json::from_value(room.clone()).unwrap();
    let mut told: Vec<Value> = vec![];
    let found = study(&saved, 0, 2, |r| told.push(r.clone())).unwrap();
    let mine = room["log"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["moves"]["0"].is_array());
    assert_eq!(found["total"], json!(mine.count()));
    let of = found["of"].as_u64().unwrap();
    assert!(of > 0, "a game without a doubtful turn shows nothing");
    assert_eq!(
        told.iter().map(|r| r["checked"].as_u64().unwrap()).collect::<Vec<_>>(),
        (0..=of).collect::<Vec<_>>()
    );
    let done: Vec<bool> = told.iter().map(|r| r["done"] == true).collect();
    assert_eq!(done, (0..=of).map(|k| k == of).collect::<Vec<_>>());
    let turns = found["turns"].as_array().unwrap();
    assert!(turns.len() as u64 <= of);
    for turn in turns {
        let hand = turn["hand"].as_array().unwrap();
        assert!(hand.contains(&turn["chose"]["name"]) && hand.contains(&turn["other"]["name"]));
        assert!(turn["gain"].as_f64().unwrap().abs() >= 2.0);
    }
    // The games that it plays out are the same each time.
    assert_eq!(study(&saved, 0, 2, |_| {}).unwrap(), found);
}

#[test]
fn a_turn_counts_only_when_both_ways_of_playing_agree() {
    assert_eq!(verdict(&[(6.0, 1.0), (4.0, 1.0)]), 4.0);
    assert_eq!(verdict(&[(-6.0, 1.0), (-4.0, 1.0)]), -4.0);
    // They disagree, one is not sure, or one finds too little.
    for other in [(-4.0, 1.0), (4.0, 3.0), (1.0, 0.0)] {
        assert_eq!(verdict(&[(6.0, 1.0), other]), 0.0);
    }
}

#[test]
fn later_ages_are_dealt_anew() {
    // A playout gives the game new random numbers. The Ages that are already dealt stay.
    let decks = |seed: u32| {
        let mut room = room(4, 4, &[]);
        let mut table = open(&room);
        turn(&mut table, &mut room, |_, _| 0);
        table.game.rng = Rng::new(seed);
        bots_from(&mut room, 0);
        table.resolve(&mut room).unwrap();
        table.game.decks
    };
    let (one, two) = (decks(1), decks(2));
    assert_eq!((&one[0], &one), (&two[0], &decks(1)));
    assert_ne!(one[1], two[1]);
}

#[test]
fn the_coach_names_a_card_once() {
    for seed in 0..12 {
        let mut room = room(seed, 4, &[]);
        room["players"][0]["wonder"] = json!("The Statue of Zeus in Olympia");
        bots_from(&mut room, 1);
        let mut table = open(&room);
        while !table.game.done() {
            let offers = table.game.offers(0);
            let label = |m: &Value| {
                let offer = &offers[m["index"].as_u64().unwrap() as usize];
                (
                    offer.action.card.name.clone(),
                    offer.cost,
                    offer.action.kind.name() == "wonder",
                )
            };
            let moves = table.coach(0)["moves"].as_array().unwrap().clone();
            assert_eq!(
                moves.iter().map(label).collect::<BTreeSet<_>>().len(),
                moves.len(),
                "seed {seed}"
            );
            turn(&mut table, &mut room, |_, _| 0);
        }
    }
}
