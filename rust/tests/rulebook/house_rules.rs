//! Quick games, ambitions, decrees and the siege.

use crate::common::site::root;
use crate::saved::{bots_from, open, room, set, view};
use serde_json::{json, Map, Value};
use seven_wonders::cards::Color;
use seven_wonders::lobby::room_options;
use seven_wonders::player::Built;
use seven_wonders::ratings::EXPANSIONS;
use seven_wonders::table::Table;
use seven_wonders::variants::AMBITION_POINTS;
use std::collections::BTreeSet;

fn bots(variants: &[&str], seats: usize, seed: u64, expansions: &[&str]) -> (Value, Table) {
    let mut room = room(seed, seats, expansions);
    bots_from(&mut room, 0);
    room["variants"] = json!(variants);
    let table = open(&room);
    (room, table)
}

fn finished(variants: &[&str], seed: u64) -> Table {
    let (mut room, mut table) = bots(variants, 4, seed, &[]);
    table.resolve(&mut room).unwrap();
    table
}

#[test]
fn the_page_knows_which_expansions_a_rule_excludes() {
    let source = std::fs::read_to_string(root().join("web/js/modes.js")).unwrap();
    let line = source
        .lines()
        .find_map(|line| line.strip_prefix("const clash = "))
        .unwrap();
    let found = regex::Regex::new(r"(\w+):")
        .unwrap()
        .replace_all(line.trim_end_matches(';'), "\"$1\":")
        .to_string();
    let clash: Value = serde_json::from_str(&found).unwrap();
    for rule in ["quick", "ambitions", "decrees", "siege"] {
        for expansion in EXPANSIONS {
            let refused = room_options(&json!({ "variants": [rule], "expansions": [expansion] })).is_err();
            let told = clash[rule]
                .as_array()
                .is_some_and(|all| all.contains(&json!(expansion)));
            assert_eq!(refused, told, "{rule} with {expansion}");
        }
    }
}

#[test]
fn a_plain_game_is_untouched() {
    let table = finished(&[], 1);
    assert_eq!(table.game.score(0).ambitions, None);
    let seen = view(&table, 0);
    let told = json!([seen["last_age"], seen["ambition"], seen["decrees"], seen["siege"]]);
    assert_eq!(told, json!([3, null, [], null]));
}

#[test]
fn quick_ends_after_the_second_age() {
    let game = finished(&["quick"], 1).game;
    assert_eq!((game.done(), game.age, game.conflicts.len()), (true, 2, 2));
}

#[test]
fn an_ambition_is_secret_and_scores_at_the_end() {
    for seed in 0..6 {
        let (mut room, mut table) = bots(&["ambitions"], 4, seed, &[]);
        let seen = view(&table, 1);
        assert_eq!(seen["ambition"]["name"], table.game.ambition(1).name);
        assert_eq!(seen["ambitions"], Value::Null);
        assert_eq!(table.public_view(1, &Map::new())["ambition"], Value::Null);
        assert_eq!(table.game.score(1).ambitions, Some(0));
        table.resolve(&mut room).unwrap();
        for (i, goal) in view(&table, 0)["ambitions"].as_array().unwrap().iter().enumerate() {
            let points = if goal["met"] == true { AMBITION_POINTS } else { 0 };
            assert_eq!(table.game.score(i).ambitions, Some(points));
        }
        let totals: Vec<_> = (0..4).map(|i| table.game.score(i).total()).collect();
        assert_eq!(table.journal.last().unwrap()["points"], json!(totals));
    }
}

#[test]
fn everyone_has_a_different_goal_at_a_full_table() {
    let goals = bots(&["ambitions"], 7, 1, &[]).1.game.variants.goals;
    assert_eq!(goals.into_iter().collect::<BTreeSet<_>>().len(), 7);
}

#[test]
fn decrees_are_known_one_age_ahead() {
    let table = bots(&["decrees"], 4, 1, &[]).1;
    let known = view(&table, 0)["decrees"].as_array().unwrap().clone();
    assert_eq!(known.iter().map(|d| &d["age"]).collect::<Vec<_>>(), [&json!(2)]);
    assert_eq!(table.game.variants.decrees.len(), 2); // for Ages II and III
}

#[test]
fn what_each_decree_does() {
    let with = |decree: &'static str| {
        let (room, mut table) = bots(&["decrees"], 4, 3, &[]);
        table.game.variants.decrees = vec![decree; 2];
        (room, table)
    };
    let played = |decree| {
        let (mut room, mut table) = with(decree);
        table.resolve(&mut room).unwrap();
        table
    };
    let table = played("harvest");
    let ends = table.journal.iter().filter(|e| e["age"] == 1 && e["turn"] == 6);
    let changes = ends.flat_map(|e| e["changes"].as_array().unwrap());
    assert!(changes.filter_map(|c| c["income"].as_i64()).sum::<i64>() >= 16); // 4 coins for each of four players

    let won = |table: &Table, from: u8| -> Vec<i32> {
        let conflicts = table.game.conflicts.iter().filter(|c| c.age >= from);
        conflicts.flat_map(|c| c.tokens.concat()).collect()
    };
    assert!(won(&played("truce"), 2).iter().all(|&token| token > 0));
    assert!(won(&played("glory"), 1)
        .iter()
        .all(|token| [-1, 1, 5, 7].contains(token)));

    for (decree, blue, red, stage) in [("festival", 2, 0, 0), ("levy", 0, 2, 0), ("builders", 0, 0, 3)] {
        let mut game = with(decree).1.game;
        game.age = 2;
        let coins = |color| {
            game.build_coins(
                0,
                &Built {
                    color,
                    via_chain: false,
                    neighbors_traded: 0,
                },
            )
        };
        assert_eq!(
            [Some(Color::Blue), Some(Color::Red), None].map(coins),
            [blue, red, stage],
            "{decree}"
        );
    }
}

#[test]
fn the_siege_replaces_conflicts_and_counts_neighbors() {
    let game = finished(&["siege"], 2).game;
    let sieges = &game.variants.sieges;
    assert!(game.conflicts.is_empty());
    assert_eq!(sieges.iter().map(|s| s.age).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(game.players.iter().all(|p| p.tokens.len() == 3));
    let fallen = sieges.iter().flat_map(|s| &s.held).filter(|held| !**held).count();
    assert_eq!(game.variants.walls, 6usize.saturating_sub(fallen));
    for i in 0..4 {
        let near = [1, 3].map(|k| game.players[(i + k) % 4].shields() / 2);
        assert_eq!(game.siege_defense(i), game.players[i].shields() + near[0] + near[1]);
    }
}

#[test]
fn saved_games_with_house_rules_open_again() {
    for variants in [
        &["quick", "ambitions", "decrees"][..],
        &["siege", "decrees"],
        &["ambitions", "decrees", "siege"],
    ] {
        let (mut room, _) = bots(variants, 4, 9, &["leaders"]);
        set(&mut room, json!({ "purse": 3, "rules_revision": 6 }));
        let mut table = open(&room);
        assert_eq!(table.game.players[0].coins, table.game.players[1].coins + 3);
        table.resolve(&mut room).unwrap();
        let again = open(&room);
        assert!(again.game.done());
        assert_eq!(view(&again, 0), view(&table, 0));
    }
}

#[test]
fn every_character_plays_whole_games() {
    for level in ["warlord", "merchant", "scholar"] {
        let (mut room, _) = bots(&[], 4, 1, &["leaders", "cities"]);
        room["players"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .for_each(|p| p["strategy"] = json!(level));
        let mut table = open(&room);
        table.resolve(&mut room).unwrap();
        assert!(table.game.done(), "{level}");
    }
}
