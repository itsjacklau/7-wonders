//! Armada: naval construction, taxes, pirates, boardings, islands and naval conflicts.

use crate::common::board::{asked, build, card, give, play, table};
use crate::setup::{begin, end_age, open, room, settle, view, Match};
use seven_wonders::armada::shipyard;
use seven_wonders::cards::{Content, Resource};
use seven_wonders::game::{Action, Cause, Decision, Game, Kind, Source};
use seven_wonders::player::{StepPrice, Track};
use seven_wonders::rng::Rng;
use std::collections::BTreeSet;

const RAW: [Resource; 4] = [Resource::Wood, Resource::Stone, Resource::Ore, Resource::Bricks];

/// A turn at which everyone is Rhodes with the first shipyard.
fn game(seats: usize, age: u8, others: &[&str]) -> Game {
    let mut g = table(&vec!["Rhodes A"; seats], &[others, &["armada"]].concat());
    begin(&mut g, age, 0);
    g.players.iter_mut().for_each(|p| p.shipyard = Some(shipyard(0, false)));
    g
}

fn coins(g: &Game) -> Vec<i32> {
    g.players.iter().map(|p| p.coins).collect()
}

fn fleet(g: &mut Game, seat: usize, track: Track) -> &mut usize {
    &mut g.players[seat].fleets[track as usize]
}

/// Sell a card and move the yellow fleet instead of taking 3 coins.
fn sail_yellow(g: &Game) -> Action {
    Action::new(Kind::Discard, &card(g, "Altar")).sailing()
}

#[test]
fn deck_and_boards() {
    let content = Content::load(&["base", "armada"]);
    let cards = content.cards.iter().filter(|c| c.expansion == "armada");
    assert_eq!((content.islands.len(), cards.count()), (27, 24));
    let boards: Vec<_> = (0..7).map(|k| shipyard(k, false)).collect();
    for (k, board) in boards.iter().enumerate() {
        assert!(board.costs.iter().all(|steps| steps.len() == 6));
        assert!(!boards[..k].contains(board));
    }
}

#[test]
fn printed_boards() {
    let raw = BTreeSet::from(RAW);
    let mut linked = vec![];
    for board in (0..7).map(|k| shipyard(k, false)) {
        linked.push(board.linked.name());
        let units = |track: usize, step: usize| match &board.costs[track][step] {
            StepPrice::Resources(units) => units.clone(),
            StepPrice::Coins(_) => panic!("step {step} of track {track} costs coins"),
        };
        let firsts: BTreeSet<_> = (0..4).map(|track| units(track, 0)[0]).collect();
        assert_eq!(firsts, raw);
        let in_coins = |steps: &&Vec<StepPrice>| matches!(steps[1], StepPrice::Coins(_));
        let paid: Vec<_> = board.costs.iter().filter(in_coins).collect();
        assert_eq!(paid.len(), 1);
        for (step, coins) in [(1, 2), (3, 3), (5, 4)] {
            assert_eq!(paid[0][step], StepPrice::Coins(coins));
        }
        for track in 0..4 {
            let both: BTreeSet<_> = [units(track, 2), units(track, 4)].concat().into_iter().collect();
            assert_eq!(both, raw);
        }
    }
    linked.sort();
    assert_eq!(linked, ["blue", "blue", "green", "green", "red", "red", "yellow"]);
}

#[test]
fn saved_games_keep_their_boards() {
    for (revision, early) in [(5, true), (6, false)] {
        let mut room = room(5, 7, &["armada"]);
        room["rules_revision"] = revision.into();
        let table = open(&room);
        let boards: Vec<_> = table.game.players.iter().map(|p| p.shipyard.clone().unwrap()).collect();
        assert!(
            (0..7).all(|k| boards.contains(&shipyard(k, early))),
            "rules revision {revision}"
        );
    }
}

#[test]
fn both_costs_are_paid_together() {
    let mut g = game(4, 1, &[]);
    let altar = build(&g, "Altar").sailing();
    give(&mut g, 2, &["Clay Pool"]); // not a neighbor of seat 0
    assert!(g.payment_options(0, &altar).is_empty()); // needs clay for the blue fleet
    give(&mut g, 1, &["Clay Pool"]);
    play(&mut g, 1, &[(0, altar)]);
    assert_eq!(*fleet(&mut g, 0, Track::Blue), 1);
    assert_eq!((g.players[0].coins, g.players[1].coins), (18, 25));
    assert_eq!(g.score(0).fleet, 1);
}

#[test]
fn a_chain_still_pays_for_the_ship() {
    let mut g = game(4, 3, &[]);
    give(&mut g, 0, &["Altar", "Clay Pool"]);
    let pantheon = build(&g, "Pantheon").sailing();
    play(&mut g, 3, &[(0, pantheon)]);
    assert_eq!((*fleet(&mut g, 0, Track::Blue), g.players[0].coins), (1, 20));
}

#[test]
fn wonder_stage_moves_the_linked_fleet() {
    let mut g = game(4, 1, &[]);
    give(&mut g, 0, &["Lumber Yard", "Sawmill"]);
    let stage = Action::new(Kind::Wonder, &card(&g, "Altar")).staged(0).sailing();
    play(&mut g, 1, &[(0, stage)]);
    assert_eq!(*fleet(&mut g, 0, Track::Red), 1);
    assert_eq!(g.players[0].stages_built.len(), 1);
}

#[test]
fn selling_can_move_the_yellow_fleet() {
    let mut g = game(4, 1, &[]);
    let sale = sail_yellow(&g);
    play(&mut g, 1, &[(0, sale)]);
    assert_eq!(*fleet(&mut g, 0, Track::Yellow), 1);
    assert_eq!((g.players[0].coins, g.players[1].coins), (20, 23));
}

#[test]
fn highest_tax_only_and_levels_protect() {
    let mut g = game(4, 1, &[]);
    *fleet(&mut g, 0, Track::Yellow) = 3; // moves to tax 2 and 4 coins
    *fleet(&mut g, 1, Track::Yellow) = 1; // moves to tax 1 and 2 coins
    let sale = sail_yellow(&g);
    play(&mut g, 1, &[(0, sale.clone()), (1, sale)]);
    assert_eq!(coins(&g), [24, 21, 23 - 2, 23 - 2]);
}

#[test]
fn pirates() {
    let mut g = game(4, 1, &[]);
    *fleet(&mut g, 1, Track::Yellow) = 6;
    *fleet(&mut g, 2, Track::Yellow) = 6;
    let island = card(&g, "Foggy Island");
    g.players[2].islands.push(island);
    let hideout = build(&g, "Pirate Hideout");
    play(&mut g, 1, &[(0, hideout)]);
    assert_eq!(coins(&g), [23, 19, 23, 23]);
}

#[test]
fn tax_can_become_debt_with_cities() {
    let mut g = game(4, 1, &["cities", "leaders"]);
    *fleet(&mut g, 0, Track::Yellow) = 1;
    let sale = sail_yellow(&g);
    play(&mut g, 1, &[(0, sale)]);
    assert_eq!((g.decision, g.acting()), (Decision::Loss, vec![1, 2, 3]));
}

#[test]
fn a_loss_names_the_tax_and_each_pirate() {
    let mut g = game(4, 3, &["cities", "leaders"]);
    *fleet(&mut g, 0, Track::Yellow) = 5; // moves to tax 4
    *fleet(&mut g, 2, Track::Yellow) = 3;
    give(&mut g, 1, &["Lumber Yard", "Glassworks"]);
    let moves = [(0, sail_yellow(&g)), (1, build(&g, "Pirate Crew"))];
    play(&mut g, 3, &moves);
    assert!(g.losses.contains(&(2, 4)));
    let cause = |seat, source| Cause {
        seat,
        source,
        level: Some(2),
        coins: 2,
    };
    let tax = Source::Tax { others: vec![], tax: 4 };
    let crew = Source::Card("Pirate Crew".into());
    assert_eq!(g.loss_causes[2], [cause(0, tax), cause(1, crew)]);
}

#[test]
fn far_trade() {
    let mut g = game(5, 1, &[]);
    give(&mut g, 0, &["Eastern Emporium"]);
    give(&mut g, 3, &["Ore Vein", "Foundry"]);
    let pay = &g.ways(0, &[(Resource::Ore, 2)], 0)[0]; // Rhodes makes one of them
    assert_eq!((pay.total, pay.far), (1, [0, 1]));
    assert!(g.ways(1, &[(Resource::Ore, 4)], 0).is_empty());
}

#[test]
fn exploring_alone_and_together() {
    for (seats, offer) in [(1, 4), (2, 4), (3, 3)] {
        let mut g = game(4, 1, &[]);
        for i in 0..seats {
            *fleet(&mut g, i, Track::Green) = 1;
            g.players[i].pending_fleets.push(1);
        }
        play(&mut g, 1, &[]);
        let questions = settle(&mut g, &vec!["green"; seats]);
        let (question, islands) = &questions[1];
        assert_eq!((question.as_str(), islands.len()), ("island", seats));
        assert!(islands.iter().all(|(_, cards)| cards.len() == offer));
        let different: BTreeSet<_> = islands.iter().flat_map(|(_, cards)| cards).collect();
        assert_eq!(different.len(), seats * offer);
    }
}

#[test]
fn free_moves_of_different_fleets() {
    let mut g = game(4, 1, &[]);
    g.fleets.islands[1] = vec![card(&g, "Torrential Island")];
    *fleet(&mut g, 0, Track::Green) = 1;
    g.players[0].pending_fleets.push(1);
    play(&mut g, 1, &[]);
    let questions = settle(&mut g, &["green", "Torrential Island", "green", "blue", "yellow"]);
    let options: Vec<_> = questions[2..].iter().map(|(_, asked)| asked[0].1.len()).collect();
    assert_eq!(options, [4, 3, 2]);
    assert_eq!(g.players[0].fleets, [0, 1, 1, 3]);
}

#[test]
fn island_powers() {
    let mut g = game(4, 1, &[]);
    let settle_on = |g: &mut Game, name: &str| {
        let island = card(g, name);
        g.players[0].islands.push(island);
    };
    settle_on(&mut g, "Ancient Island");
    assert_eq!(g.payment_options(0, &build(&g, "Altar").sailing()).len(), 1); // clay is waived
    settle_on(&mut g, "Wonderous Island");
    let sale = sail_yellow(&g);
    play(&mut g, 1, &[(0, sale)]);
    assert_eq!(g.players[0].coins, 21);
    settle_on(&mut g, "Sheltered Island");
    assert_eq!(g.score(0).islands, 6);
}

#[test]
fn science_majority() {
    let mut g = game(4, 1, &[]);
    give(
        &mut g,
        0,
        &["Workshop", "Apothecary", "Dispensary", "Cabinet of Explorers"],
    );
    assert_eq!(g.score(0).science, 3 * 3 + 1);
}

#[test]
fn guilds_stop_at_ten() {
    let mut g = game(3, 3, &[]);
    for i in [1, 2] {
        give(&mut g, i, &["Lumber Yard", "Stone Pit", "Clay Pool", "Ore Vein"]);
        give(&mut g, i, &["Sawmill", "Quarry", "Brickyard", "Foundry"]);
    }
    give(&mut g, 0, &["Workers Guild"]);
    assert_eq!(g.score(0).guilds, 10);
}

#[test]
fn naval_places() {
    let cases: [(&[usize], &[&[i32]]); 5] = [
        (&[4, 2, 1, 0], &[&[5], &[3], &[], &[-2]]),
        (&[3, 3, 1, 0], &[&[3], &[3], &[], &[-2]]),
        (&[3, 1, 1, 0], &[&[5], &[], &[], &[-2]]),
        (&[3, 1, 0, 0], &[&[5], &[3], &[-2], &[-2]]),
        (&[2, 2, 2], &[&[], &[], &[]]),
    ];
    for (strength, tokens) in cases {
        let mut g = game(strength.len(), 2, &[]);
        for (i, &steps) in strength.iter().enumerate() {
            *fleet(&mut g, i, Track::Red) = steps;
        }
        end_age(&mut g, 2, &[]);
        let won: Vec<_> = g.players.iter().map(|p| &p.naval_tokens[..]).collect();
        assert_eq!(won, tokens, "{strength:?}");
    }
}

/// Seat 0 boards the player two seats to its right in the last turn of Age I, and seat 3 is a diplomat.
fn board(seats: usize) -> Game {
    let mut g = game(seats, 1, &[]);
    give(&mut g, 1, &["Press"]);
    g.players[3].diplomacy = 1;
    let pontoon = build(&g, "Pontoon");
    end_age(&mut g, 1, &[(0, pontoon)]);
    g
}

#[test]
fn boarding_adds_one_fight() {
    let g = board(5);
    assert_eq!(g.conflicts[0].boardings, [(0, 3)]);
    assert_eq!(g.players[3].tokens, [-1]); // diplomacy does not help against a boarding
}

#[test]
fn a_boarding_counts_even_between_neighbors_by_diplomacy() {
    let g = board(4); // seats 0 and 2 meet around the diplomat too
    assert_eq!(g.players[2].tokens, [-1, -1]);
}

/// Every kind of fleet move is offered, and a reload builds the same table again.
#[test]
fn a_saved_game_keeps_its_fleets() {
    let (mut used, mut questions) = (BTreeSet::new(), BTreeSet::new());
    for seed in 0..6 {
        let others: &[&str] = if seed % 2 == 1 {
            &["cities", "armada"]
        } else {
            &["armada"]
        };
        let (mut m, mut rng) = (Match::new(room(seed, 4, others)), Rng::new(seed));
        while !m.table.game.done() {
            if m.decision() == Some(Decision::Choice) {
                questions.insert(m.table.game.question);
            }
            m.turn(|_, offers| {
                let sails: Vec<_> = (0..offers.len()).filter(|&k| offers[k].sail.is_some()).collect();
                if sails.is_empty() {
                    return rng.below(offers.len());
                }
                let pick = *rng.choice(&sails);
                used.insert(offers[pick].action.kind.name());
                pick
            });
        }
        assert_eq!(m.view(0), view(&open(&m.room), 0), "seed {seed}");
    }
    assert!(
        ["build", "wonder", "discard"].iter().all(|kind| used.contains(kind)),
        "{used:?}"
    );
    assert!(
        ["fleet", "island"].iter().all(|q| questions.contains(q)),
        "{questions:?}"
    );
}

#[test]
fn only_the_explorer_sees_the_islands() {
    let mut m = Match::new(room(3, 4, &["armada"]));
    let mut step = 0;
    while !(m.decision() == Some(Decision::Choice) && m.table.game.question == "island") {
        m.turn(|_, offers| {
            let green = offers.iter().position(|o| o.sail == Some(Track::Green));
            green.unwrap_or(step % offers.len())
        });
        step += 1;
    }
    let offers = asked(&m.table.game);
    let (seat, islands) = &offers[0];
    assert!(!islands.is_empty());
    let own = m.view(*seat);
    assert!(own["actions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| islands.iter().any(|name| a["name"] == **name)));
    for other in (0..4).filter(|i| offers.iter().all(|(seat, _)| seat != i)) {
        let seen = m.view(other);
        assert!(islands.iter().all(|name| seen["cards"].get(name).is_none()));
    }
}

/// Tolls and far trades have their own lines, so they never show up as income.
#[test]
fn the_log_accounts_for_every_coin() {
    let mut m = Match::new(room(11, 4, &["armada"]));
    while !m.table.game.done() {
        m.turn(|_, offers| offers.iter().position(|o| o.sail.is_some()).unwrap_or(0));
    }
    let mut tolls = 0;
    for event in &m.table.journal {
        let fleets = event["fleets"].as_array().into_iter().flatten();
        let paid: Vec<_> = fleets
            .flat_map(|toll| toll["paid"].as_array().into_iter().flatten())
            .collect();
        tolls += paid.len();
        for change in event["changes"].as_array().unwrap() {
            let pays = paid.iter().any(|toll| toll[0] == change["seat"]);
            assert!(!pays || change["income"].as_i64().unwrap_or(0) >= 0, "{event}");
        }
    }
    assert!(tolls > 0);
}
