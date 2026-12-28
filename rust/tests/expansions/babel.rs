//! Tower of Babel: the tile draft, laying tiles and what each tile changes.

use crate::common::board::{build, card, give, play, table};
use crate::setup::{begin, end_age, first, open, room, view, Match};
use serde_json::{json, Value};
use seven_wonders::cards::Resource;
use seven_wonders::game::{Decision, Game, Kind};
use seven_wonders::offers::Offer;
use seven_wonders::trade::Seller;
use std::collections::BTreeSet;

fn game(seats: usize, age: u8) -> Game {
    let mut g = table(&vec!["Rhodes A"; seats], &["leaders", "cities", "babel"]);
    begin(&mut g, age, 0);
    g
}

fn raise_tiles(g: &mut Game, tiles: &[u8]) {
    g.tower.laid = tiles.iter().map(|&tile| (0, tile)).collect();
    g.raise_tower();
}

/// What seat 0 pays for a card.
fn price(g: &Game, name: &str) -> Option<i32> {
    g.card_payment(0, &card(g, name), None).map(|p| p.bank + p.pay.total)
}

#[test]
fn taxes() {
    for (tile, name) in [(1, "Stockade"), (6, "Altar")] {
        let mut g = game(3, 2);
        give(&mut g, 0, &["Lumber Yard"]);
        let before = price(&g, name).unwrap();
        raise_tiles(&mut g, &[tile]);
        assert_eq!(price(&g, name), Some(before + 2));
        assert_eq!(price(&g, "Tavern"), Some(0));
    }
}

#[test]
fn chain_tax_and_bonus() {
    let mut g = game(3, 2);
    give(&mut g, 0, &["Theater"]);
    assert_eq!(price(&g, "Gardens"), Some(0));
    raise_tiles(&mut g, &[13]);
    assert_eq!(price(&g, "Gardens"), Some(2));
    raise_tiles(&mut g, &[14]);
    let gardens = build(&g, "Gardens");
    play(&mut g, 2, &[(0, gardens)]);
    assert_eq!(g.players[0].coins, 20); // pays 2 and takes 2
}

#[test]
fn a_tax_can_make_a_free_card_too_expensive() {
    let mut g = game(3, 3);
    raise_tiles(&mut g, &[6]);
    g.players[0].coins = 2;
    give(&mut g, 0, &["Altar"]);
    assert_eq!(price(&g, "Pantheon"), None);
}

#[test]
fn free_resources() {
    let mut g = game(3, 1);
    raise_tiles(&mut g, &[2, 15]);
    assert_eq!(price(&g, "Arsenal"), Some(0));
    assert_eq!(g.stage_payment(0, None).unwrap().pay.total, 0);
}

#[test]
fn stage_tax() {
    let mut g = game(3, 3);
    raise_tiles(&mut g, &[15, 16]);
    assert_eq!(g.stage_payment(0, None).unwrap().bank, 3);
}

#[test]
fn coins_instead_of_resources() {
    let mut g = game(3, 3);
    raise_tiles(&mut g, &[8, 23]);
    assert_eq!(price(&g, "Pantheon"), Some(6));
    assert_eq!(price(&g, "Traders Guild"), Some(3));
    give(&mut g, 0, &["Altar"]);
    assert_eq!(price(&g, "Pantheon"), Some(0));
}

#[test]
fn neighbor_chains() {
    let mut g = game(4, 2);
    give(&mut g, 1, &["Theater"]);
    let gardens = card(&g, "Gardens");
    assert_eq!(g.chain_source(0, &gardens), None);
    raise_tiles(&mut g, &[7]);
    assert_eq!(g.chain_source(0, &gardens), Some("Theater"));
    assert_eq!(g.chain_source(3, &gardens), None);
}

#[test]
fn production() {
    let mut g = game(3, 1);
    give(&mut g, 0, &["Lumber Yard", "Sawmill", "Tree Farm", "Caravansery"]);
    let made = |g: &Game| g.players[0].production();
    let slots = made(&g).len();
    raise_tiles(&mut g, &[3]);
    assert_eq!(made(&g).len(), slots - 3);
    raise_tiles(&mut g, &[4]);
    assert_eq!(made(&g).len(), slots - 4);
    raise_tiles(&mut g, &[20]);
    let wood = made(&g)[1];
    assert!(made(&g).iter().filter(|&&slot| slot == wood).count() > 6);
    raise_tiles(&mut g, &[5, 14, 24]); // covers all three
    assert_eq!(made(&g).len(), slots);
}

#[test]
fn shared_resources_are_private() {
    let mut g = game(3, 1);
    let for_sale = g.players[0].for_sale();
    raise_tiles(&mut g, &[17, 18, 21]);
    let private = g.players[0].private_production();
    let mut sizes: Vec<_> = private.iter().map(|slot| slot.0.count_ones()).collect();
    sizes.sort();
    assert_eq!(sizes, [2, 2, 3]);
    assert_eq!(g.players[0].for_sale(), for_sale);
}

#[test]
fn trade_prices() {
    let mut g = game(3, 1);
    let price = |g: &Game, resource| g.players[0].price(Seller::Left, resource, true);
    for (tiles, both) in [(&[9, 11][..], 1), (&[10, 12, 1], 3)] {
        raise_tiles(&mut g, tiles);
        assert_eq!((price(&g, Resource::Glass), price(&g, Resource::Wood)), (both, both));
    }
    give(&mut g, 0, &["Marketplace"]);
    // The Marketplace asks 1. Tile 9 takes 1 off, tile 10 adds 1, and tile 4 stops the Marketplace.
    for (tiles, glass) in [(&[9][..], 1), (&[1, 2, 9], 0), (&[4], 1)] {
        raise_tiles(&mut g, tiles);
        assert_eq!(price(&g, Resource::Glass), glass, "{tiles:?}");
    }
}

#[test]
fn bonuses() {
    let mut g = game(3, 3);
    raise_tiles(&mut g, &[5, 8, 24]);
    let pantheon = build(&g, "Pantheon");
    play(&mut g, 3, &[(0, pantheon)]);
    assert_eq!(g.players[0].coins, 20 - 6 + 3);
}

#[test]
fn war() {
    for (tile, won, lost) in [(19, 3, vec![-1]), (22, 5, vec![-1, -1])] {
        let mut g = game(3, 3);
        give(&mut g, 0, &["Arsenal"]);
        raise_tiles(&mut g, &[tile]);
        end_age(&mut g, 3, &[]);
        assert_eq!(g.players[0].tokens, [won, won]);
        assert_eq!(g.players[1].tokens, lost);
    }
}

/// A game right after the draft of the tiles.
fn drafted(seats: usize) -> Match {
    let mut m = Match::new(room(4, seats, &["babel"]));
    while m.decision() == Some(Decision::Tile) {
        assert_eq!(m.view(0)["hand"], json!([]));
        m.turn(|_, _| 0);
    }
    m
}

fn tower(offer: &Offer) -> bool {
    offer.action.kind == Kind::Tower
}

fn numbers(list: &Value) -> Vec<u64> {
    list.as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect()
}

#[test]
fn draft_gives_everyone_three_different_tiles() {
    let m = drafted(7);
    let players = &m.table.game.players;
    assert!(players.iter().all(|p| p.tiles.len() == 3));
    let different: BTreeSet<_> = players.iter().flat_map(|p| &p.tiles).collect();
    assert_eq!(different.len(), 21);
}

#[test]
fn laying_covers_the_oldest_in_number_order() {
    for (seats, spaces) in [(4, 3), (5, 4)] {
        let mut m = drafted(seats);
        let before = m.table.game.players[0].coins;
        m.turn(|_, offers| first(offers, tower));
        let view_0 = m.view(0);
        let placed = &view_0["tower"]["laid"];
        let laid: Vec<_> = placed
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t[1].as_u64().unwrap())
            .collect();
        assert_eq!(laid.len(), seats);
        assert!(laid.is_sorted());
        assert_eq!(numbers(&view_0["tower"]["active"]), laid[seats - spaces..]);
        assert_eq!(view_0["discard_size"], seats);
        assert_eq!(view_0["cities"][0]["coins"], before);
        assert_eq!(view_0["cities"][0]["score_breakdown"]["babel"], 2);
        assert_eq!(m.last_event()["tower"], *placed);
        assert_eq!(view(&open(&m.room), 0), view_0);
    }
}

#[test]
fn hands_stay_private() {
    let m = drafted(5);
    let [mine, theirs] = [0, 1].map(|i| numbers(&m.view(i)["tower"]["mine"]));
    assert!(mine.iter().all(|tile| !theirs.contains(tile)));
    for told in m
        .table
        .journal
        .iter()
        .flat_map(|event| event["moves"].as_array().unwrap())
    {
        assert_eq!(*told, json!({ "seat": told["seat"], "kind": "tile" }));
    }
}

#[test]
fn bots_use_the_tower() {
    let mut room = room(4, 5, &["babel"]);
    for player in &mut room["players"].as_array_mut().unwrap()[1..] {
        player["bot"] = json!(true);
        player["strategy"] = json!("adaptive");
    }
    let mut m = Match::new(room);
    while !m.table.game.done() {
        m.turn(|_, _| 0);
    }
    assert!(m.table.game.players[1..].iter().any(|p| p.tiles_laid > 0));
}
