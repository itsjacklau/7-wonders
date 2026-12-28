//! The team variant of Armada: partners in seats 1 and 2, 3 and 4, 5 and 6.

use crate::common::board::{build, card, give, play, table};
use crate::rules::{end_age, raise, tokens};
use crate::saved::{bots_from, finish, open, room, turn, view};
use serde_json::{json, Value};
use seven_wonders::actions::record_result;
use seven_wonders::armada::shipyard;
use seven_wonders::game::{Action, Decision, Game, Kind};
use seven_wonders::player::Track;
use seven_wonders::rng::Rng;
use seven_wonders::table::Table;

fn team_game(shields: &[usize], diplomats: &[usize], expansions: &[&str]) -> Game {
    let mut g = table(&vec!["Rhodes A"; shields.len()], expansions);
    g.teams = true;
    for (i, &count) in shields.iter().enumerate() {
        g.players[i].shipyard = Some(shipyard(0, false));
        give(&mut g, i, &["Barracks", "Stockade", "Guard Tower"][..count]);
    }
    diplomats.iter().for_each(|&i| g.players[i].diplomacy = 1);
    g
}

/// The tokens after the conflict of Age II.
fn war(mut g: Game) -> Vec<Vec<i32>> {
    end_age(&mut g, 2);
    tokens(&g)
}

#[test]
fn who_fights_whom() {
    let (won, lost, none) = (vec![3, 3], vec![-1, -1], vec![]);
    for (shields, diplomats, wanted) in [
        // Two tokens against the opposing neighbor only: 1 and 2, 3 and 0. Partners never fight.
        ([3, 0, 1, 1], &[][..], [&won, &lost, &won, &lost]),
        ([3, 1, 1, 0], &[], [&won, &none, &none, &lost]),
        // Diplomacy takes one token away and works for its owner only.
        ([1, 1, 0, 0], &[1], [&won, &vec![3], &vec![-1], &lost]),
        ([1, 1, 0, 0], &[1, 2], [&won, &none, &none, &lost]),
    ] {
        let found = war(team_game(&shields, diplomats, &["armada"]));
        assert_eq!(found.iter().collect::<Vec<_>>(), wanted, "{shields:?} {diplomats:?}");
    }
    let mut g = team_game(&[1, 1, 0, 0], &[1], &["armada"]);
    end_age(&mut g, 2);
    assert_eq!(g.players[1].diplomacy, 0);
}

#[test]
fn six_players() {
    let mut g = team_game(&[1, 0, 1, 0, 0, 0], &[], &["armada"]);
    end_age(&mut g, 2);
    assert_eq!(
        tokens(&g),
        [vec![3, 3], vec![-1, -1], vec![3, 3], vec![], vec![], vec![-1, -1]]
    );
    assert_eq!(g.conflicts[0].fronts, [(1, 2, 2), (3, 4, 2), (5, 0, 2)]);
}

#[test]
fn a_boarding_gives_one_token() {
    let mut g = team_game(&[1, 0, 0, 1], &[], &["armada"]);
    g.players[2].boarded_by.push(0);
    assert_eq!(war(g), [vec![3], vec![], vec![-1], vec![]]);
}

#[test]
fn nero_is_paid_for_both_tokens() {
    let mut g = team_game(&[1, 0, 0, 0], &[], &["leaders", "armada"]);
    give(&mut g, 0, &["Nero"]);
    end_age(&mut g, 2);
    assert_eq!(g.players[0].coins, 20 + 3 + 2 * 2); // the sale of the last turn, and 2 coins for each token
}

#[test]
fn chains_must_be_used() {
    let mut g = team_game(&[0; 4], &[], &["armada"]);
    give(&mut g, 0, &["Altar"]);
    raise(&mut g, 0, "Olympia A", 9);
    let hand = vec![card(&g, "Pantheon"), card(&g, "Arsenal")];
    g.go_to_turn(3, 0, vec![hand.clone(); 4]);
    let can = |k: usize, kind: Kind| g.legal_actions(0, &hand[k..=k]).iter().any(|a| a.kind == kind);
    assert!(can(0, Kind::Build) && !can(0, Kind::Free)); // Olympia's free build is not for the Pantheon after the Altar
    assert!(can(1, Kind::Free));
}

#[test]
fn own_resources_come_first() {
    let mut g = team_game(&[0; 4], &[], &["armada"]);
    give(&mut g, 1, &["Clay Pool", "Lumber Yard", "Glassworks"]);
    give(&mut g, 0, &["Clay Pool"]);
    let ways = g.payment_options(0, &build(&g, "Temple"));
    assert_eq!(ways.iter().map(|p| p.total).collect::<Vec<_>>(), [4]); // no clay from the partner
}

#[test]
fn taxes_reach_the_partner() {
    let mut g = team_game(&[0; 4], &[], &["armada"]);
    g.players[0].fleets[Track::Yellow as usize] = 1;
    let sale = Action::new(Kind::Discard, &card(&g, "Altar")).sailing(); // moves the yellow fleet
    play(&mut g, 1, &[(0, sale)]);
    let others: Vec<_> = g.players[1..].iter().map(|p| p.coins).collect();
    assert_eq!(others, [20 + 3 - 1; 3]);
}

#[test]
fn the_team_total_wins() {
    let mut g = team_game(&[0; 4], &[], &["armada"]);
    for (player, coins) in g.players.iter_mut().zip([0, 30, 9, 24]) {
        player.coins = coins;
    }
    assert!([2, 3].contains(&g.winner())); // 11 points against 10, though seat 1 has the most
}

#[test]
fn normal_games_keep_their_wars() {
    let mut g = team_game(&[3, 0, 1, 1], &[], &["armada"]);
    g.teams = false;
    end_age(&mut g, 2);
    assert_eq!(tokens(&g), [vec![3, 3], vec![-1, -1], vec![3], vec![-1]]);
    assert!(g.conflicts[0].fronts.is_empty());
}

/// A whole game in teams between bots, with random moves from the first seat.
fn finished(seed: u64, seats: usize, expansions: &[&str]) -> (Value, Table) {
    let mut room = room(seed, seats, expansions);
    room["teams"] = json!(true);
    (1..seats)
        .step_by(2)
        .for_each(|i| room["players"][i]["side"] = json!("B"));
    bots_from(&mut room, 1);
    let (mut table, mut dice) = (open(&room), Rng::new(seed));
    finish(&mut table, &mut room, |t, i| dice.below(t.game.offers(i).len()));
    (room, table)
}

#[test]
fn bots_finish_and_saves_replay() {
    let every = [
        "cities",
        "leaders",
        "wonderpack",
        "edifice",
        "promos",
        "babel",
        "armada",
    ];
    for (seed, seats, expansions) in [
        (1, 4, &["armada"][..]),
        (2, 6, &["armada"]),
        (3, 6, &every),
        (4, 4, &every),
    ] {
        let (room, table) = finished(seed, seats, expansions);
        assert_eq!(view(&open(&room), 0), view(&table, 0));
        let fronts = table.game.conflicts.iter().flat_map(|war| &war.fronts);
        assert!(fronts.clone().count() > 0 && fronts.clone().all(|(i, j, _)| i / 2 != j / 2));
    }
}

#[test]
fn partners_see_each_others_hands_and_nobody_elses() {
    let mut room = room(5, 4, &["leaders", "babel", "armada"]);
    room["teams"] = json!(true);
    let mut table = open(&room);
    while table.game.age < 2 {
        let views: Vec<Value> = (0..4).map(|i| view(&table, i)).collect();
        for (i, seen) in views.iter().enumerate() {
            let mate = &views[i ^ 1];
            assert_eq!(seen["partner"], json!(i ^ 1));
            assert_eq!(
                seen["shown"].as_object().unwrap().keys().collect::<Vec<_>>(),
                ["hand", "reserve"]
            );
            assert_eq!(seen["shown"]["reserve"], mate["reserve"]);
            if matches!(table.game.decision, Decision::Play | Decision::Draft) {
                assert_eq!(seen["shown"]["hand"], mate["hand"]);
            }
            // Tiles stay hidden, also from the partner.
            let tiles = &mate["tower"]["mine"];
            assert!(*tiles == json!([]) || !seen.to_string().contains(&format!("\"mine\":{tiles}")));
        }
        turn(&mut table, &mut room, |_, _| 0);
    }
}

#[test]
fn other_games_show_no_partner() {
    let seen = view(&open(&room(5, 4, &["armada"])), 0);
    assert_eq!((&seen["partner"], &seen["shown"]), (&Value::Null, &Value::Null));
}

#[test]
fn the_record_lists_teams_together() {
    let (mut room, table) = finished(7, 6, &["armada"]);
    record_result(&mut room, &table, 1.0);
    let scores = room["results"][0]["scores"].as_array().unwrap();
    let total = |pair: &[Value]| pair.iter().map(|p| p["vp"].as_i64().unwrap()).sum::<i64>();
    let totals: Vec<_> = scores.chunks(2).map(total).collect();
    assert!(totals.is_sorted_by(|a, b| a >= b), "{totals:?}");
    assert!(scores.chunks(2).all(|pair| pair[0]["team"] == pair[1]["team"]));
    assert!(scores[..2].iter().all(|p| p["won"] == true));
    assert_eq!(room["_review"]["teams"], true);
}
