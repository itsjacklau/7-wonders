//! Is the deal fair? Counts who gets what in many new games, and fails when a count is too far from even.
//!
//! `DEALS=200000 cargo test --release --test fairness -- --nocapture` counts more of them and prints the results.

use serde_json::json;
use seven_wonders::cards::{deal_hands, Color, Content};
use seven_wonders::rng::Rng;
use seven_wonders::room::{Room, REVISION};
use std::collections::{BTreeMap, HashSet};

mod common;
use common::site::Family;

const ALL: [&str; 7] = [
    "leaders",
    "cities",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];

fn deals() -> usize {
    std::env::var("DEALS").map_or(3000, |n| n.parse().expect("a number"))
}

/// How often each thing came to each place.
#[derive(Default)]
struct Counts(BTreeMap<String, Vec<f64>>);

impl Counts {
    fn add(&mut self, what: &str, place: usize, places: usize) {
        self.0.entry(what.into()).or_insert_with(|| vec![0.0; places])[place] += 1.0;
    }

    /// The chi-square test for "every place is equally likely", as a number of standard deviations. Chance alone
    /// passes 5 about once in a million times.
    fn check(&self, name: &str) {
        let (mut sum, mut free) = (0.0, 0.0);
        for seen in self.0.values() {
            let even = seen.iter().sum::<f64>() / seen.len() as f64;
            sum += seen.iter().map(|n| (n - even).powi(2) / even).sum::<f64>();
            free += seen.len() as f64 - 1.0;
        }
        // Wilson and Hilferty: the cube root of chi-square is almost normal.
        let away = ((sum / free).cbrt() - (1.0 - 2.0 / (9.0 * free))) / (2.0 / (9.0 * free)).sqrt();
        println!(
            "{name}: {} things, {away:+.2} standard deviations from even",
            self.0.len()
        );
        assert!(away < 5.0, "{name} is not even: {away:.1} standard deviations");
    }
}

/// 128 random bits, the same ones in each run.
fn secret(k: usize) -> u128 {
    let mut dice = Rng::from_text(&format!("fairness {k}"));
    u128::from(dice.bits(64)) | u128::from(dice.bits(64)) << 64
}

/// A new game with this secret, as the server starts it.
fn room(seed: u128, players: usize, expansions: &[&str]) -> Room {
    let seat = |i: usize| json!({ "name": i.to_string(), "wonder": "", "side": "A" });
    let room = json!({
        "seed": seed, "expansions": expansions, "rules_revision": REVISION,
        "players": (0..players).map(seat).collect::<Vec<_>>(),
    });
    serde_json::from_value(room).expect("a room")
}

#[test]
fn every_seat_gets_every_card_and_board_equally_often() {
    for (players, expansions) in [(3, &[][..]), (4, &[]), (7, &[]), (5, &ALL)] {
        let (mut cards, mut boards) = (Counts::default(), Counts::default());
        let mut different = HashSet::new();
        for k in 0..deals() / 4 {
            let game = room(secret(k), players, expansions).game().expect("a game");
            for (i, hand) in game.hands.iter().enumerate() {
                hand.iter().for_each(|card| cards.add(&card.name, i, players));
                boards.add(&game.players[i].wonder.name, i, players);
            }
            different.insert(format!(
                "{:?}",
                game.hands.iter().flatten().map(|c| &c.name).collect::<Vec<_>>()
            ));
        }
        assert_eq!(different.len(), deals() / 4, "two games had the same deal");
        let table = format!("{players} players, {} expansions", expansions.len());
        cards.check(&format!("first hands, {table}"));
        boards.check(&format!("Wonders, {table}"));
    }
}

#[test]
fn every_age_is_dealt_evenly() {
    let content = Content::load(&[&["base"], &ALL[..]].concat());
    let mut dice = Rng::from_text("ages");
    for age in 1..=3 {
        let (mut seats, mut chosen) = (Counts::default(), Counts::default());
        for _ in 0..deals() {
            let deck = content.deck(age, 5, &mut dice, 2);
            for (i, hand) in deal_hands(&deck, 5).iter().enumerate() {
                hand.iter().for_each(|card| seats.add(&card.name, i, 5));
            }
            // Which guilds and black cards are in the game.
            for (kind, all) in [
                (
                    "guild",
                    content.cards.iter().filter(|c| c.guild && age == 3).collect::<Vec<_>>(),
                ),
                (
                    "black",
                    content
                        .cards
                        .iter()
                        .filter(|c| c.color == Color::Black && c.age == Some(age))
                        .collect(),
                ),
            ] {
                for card in &deck {
                    if let Some(k) = all.iter().position(|c| c.name == card.name) {
                        chosen.add(kind, k, all.len());
                    }
                }
            }
        }
        seats.check(&format!("hands of Age {age}"));
        chosen.check(&format!("guilds and black cards of Age {age}"));
    }
}

/// The whole way, from the button in the browser to the saved game, with the real secret numbers.
#[test]
fn new_games_draw_secret_numbers() {
    let family = Family::new();
    let ann = family.register("Ann");
    let (mut seeds, mut hands, mut boards) = (HashSet::new(), HashSet::new(), HashSet::new());
    let games = 24;
    let mut ones = 0;
    for _ in 0..games {
        let made = family.send("create", &ann, json!({ "capacity": 5, "mode": "random", "sides": "A" }));
        let code = made["code"].as_str().expect("a code").to_string();
        for _ in 0..4 {
            family.send("bot", &ann, json!({ "code": code }));
        }
        family.send("start", &ann, json!({ "code": code }));
        let open: Room = serde_json::from_value(family.saved(&code)).expect("a game");
        assert_eq!(open.rules_revision, Some(REVISION));
        ones += open.seed.count_ones();
        seeds.insert(open.seed);
        boards.insert(open.players[0].wonder.clone());
        hands.insert(
            open.game().unwrap().hands[0]
                .iter()
                .map(|c| c.name.clone())
                .collect::<Vec<_>>(),
        );
        family.send("leave", &ann, json!({ "code": code }));
    }
    assert_eq!((seeds.len(), hands.len()), (games, games));
    assert!(boards.len() > 3, "only {boards:?}");
    // Half of the 128 bits are ones, give or take: a part that is always the same would show.
    let share = f64::from(ones) / (128 * games) as f64;
    assert!((share - 0.5).abs() < 0.05, "{share}");
}
