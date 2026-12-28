//! Rules of the base game, Cities and Leaders, one situation at a time.

use crate::common::board::{answer, asked, build, card, give, play, table};
use seven_wonders::cards::{Color, Content, Power, Resource};
use seven_wonders::game::{Action, Decision, Game, Kind, Moves};
use seven_wonders::rng::Rng;
use seven_wonders::text::effect_lines;

const THREE: [&str; 3] = ["Giza A", "Babylon A", "Rhodes A"];

fn cities_and_leaders() -> Game {
    table(&THREE, &["cities", "leaders"])
}

fn coins(game: &Game) -> Vec<i32> {
    game.players.iter().map(|p| p.coins).collect()
}

pub fn tokens(game: &Game) -> Vec<Vec<i32>> {
    game.players.iter().map(|p| p.tokens.clone()).collect()
}

/// Put the first stages of a board in a city without paying for them.
pub fn raise(game: &mut Game, seat: usize, board: &str, count: usize) {
    let (city, side) = board.rsplit_once(' ').expect("a city and a side");
    let mut boards = game.content.wonders.iter();
    let wonder = boards
        .find(|w| w.name.ends_with(city) && w.side == side)
        .expect(board)
        .clone();
    let under = card(game, "Altar");
    let player = &mut game.players[seat];
    for (slot, stage) in wonder.stages.iter().enumerate().take(count) {
        player.stages_built.push(stage.clone().into());
        player.built_slots.push(slot);
        player.built_variants.push(0);
        player.stage_cards.push(under.clone());
    }
}

/// Play the last turn of an Age, in which everyone sells a card for 3 coins, and the conflict after it.
pub fn end_age(game: &mut Game, age: u8) {
    let spare = card(game, "Altar");
    game.go_to_turn(age, 5, vec![vec![spare.clone(); 2]; game.n]);
    let moves: Moves = (0..game.n).map(|i| (i, Action::new(Kind::Discard, &spare))).collect();
    game.step(moves).expect("everyone may sell");
}

#[test]
fn second_edition() {
    let content = Content::load(&["base"]);
    for (seats, age) in (3..8).flat_map(|n| (1..4).map(move |age| (n, age))) {
        assert_eq!(content.deck(age, seats, &mut Rng::new(1u32), 2).len(), 7 * seats);
    }
    assert_eq!(content.cards.iter().filter(|c| c.guild).count(), 10);
    for name in ["Castrum", "Ludus", "Decorators Guild"] {
        assert!(content.card(name).is_some(), "{name}");
    }
    assert!(content.card("Pawnshop").is_none());
    assert_eq!(
        content.card("Laboratory").unwrap().chain_enables,
        ["Siege Workshop", "Observatory"]
    );
    for name in ["Well", "Theater", "Altar", "Baths"] {
        let effect = &content.card(name).unwrap().effects[0].power;
        assert_eq!(*effect, Power::VictoryPoints { points: 3 }, "{name}");
    }
    assert_eq!(
        Content::load(&["base", "cities", "leaders", "wonderpack"])
            .wonders
            .len(),
        28
    );
}

#[test]
fn a_stage_keeps_its_words_when_it_is_built() {
    let mut g = table(&["Stonehenge B", "Giza A", "Rhodes A"], &["wonderpack"]);
    raise(&mut g, 0, "Stonehenge B", 1);
    give(&mut g, 0, &["Clay Pool", "Brickyard", "Press"]);
    let stage = Action::new(Kind::Wonder, &card(&g, "Baths")).staged(0);
    play(&mut g, 1, &[(0, stage)]);
    let (built, printed) = (&g.players[0].stages_built[1], &g.players[0].wonder.stages[1]);
    // The stage remembers the color of the card under it, and does not tell.
    assert!(matches!(
        built.effects[0].power,
        Power::BuriedColor {
            color: Some(Color::Blue),
            ..
        }
    ));
    assert_eq!(effect_lines(&built.effects), effect_lines(&printed.effects));
}

#[test]
fn reference_ephesus_score() {
    let mut g = table(&["Ephesus B", "Babylon A", "Rhodes A"], &[]);
    g.players[0].coins = 10;
    g.players[0].tokens = vec![1, -1, -1, -1, -1];
    give(
        &mut g,
        0,
        &[
            "Stone Pit",
            "Clay Pit",
            "Scriptorium",
            "Workshop",
            "Lumber Yard",
            "Barracks",
            "Library",
        ],
    );
    give(
        &mut g,
        0,
        &[
            "Laboratory",
            "Vineyard",
            "Dispensary",
            "School",
            "Lodge",
            "University",
            "Academy",
        ],
    );
    give(&mut g, 0, &["Observatory", "Craftsmen Guild"]);
    give(&mut g, 1, &["Press", "Glassworks", "Loom"]);
    raise(&mut g, 0, "Ephesus B", 2);
    assert_eq!(g.science_detail(0).counts, [4, 3, 3]);
    let s = g.score(0);
    let parts = [s.science, s.guilds, s.wonders, s.treasury, s.military, s.total()];
    assert_eq!(parts, [55, 6, 5, 3, -3, 66]);
}

#[test]
fn science_shows_what_flexible_symbols_count_as() {
    let mut g = cities_and_leaders();
    give(
        &mut g,
        0,
        &[
            "Pigeonhole",
            "Scriptorium",
            "Library",
            "Laboratory",
            "School",
            "Aristotle",
        ],
    );
    give(&mut g, 0, &["University", "Observatory", "Academy", "Study"]);
    assert_eq!(g.science_detail(0).points, 36);
    give(&mut g, 0, &["Aganice"]);
    // Four tablets, two gears and two compasses are the best eight symbols.
    let (gear, compass) = (1, 2);
    let detail = g.science_detail(0);
    assert_eq!((detail.points, detail.swap), (44, Some(Some((gear, compass, 8)))));
    assert_eq!(detail.copied, Some(vec![]));
    give(&mut g, 1, &["Dispensary"]);
    assert_eq!(g.science_detail(0).copied, Some(vec![compass]));
    let mut empty = cities_and_leaders();
    give(&mut empty, 0, &["Enheduanna"]);
    assert_eq!(empty.science_detail(0).points, 0);
}

#[test]
fn reference_babylon_science() {
    let mut g = table(&["Babylon B", "Giza A", "Rhodes A"], &["cities", "leaders"]);
    give(
        &mut g,
        0,
        &[
            "Workshop",
            "Library",
            "Laboratory",
            "Dispensary",
            "Study",
            "Academy",
            "University",
        ],
    );
    raise(&mut g, 0, "Babylon B", 9);
    assert!(g.players[0].plays_last_card());
    assert_eq!(g.score(0).science, 38);
}

#[test]
fn free_purchase_counts_for_hatshepsut() {
    let mut g = cities_and_leaders();
    give(
        &mut g,
        0,
        &["West Trading Post", "West Clandestine Wharf", "Hatshepsut"],
    );
    give(&mut g, 1, &["Lumber Yard"]);
    let stockade = build(&g, "Stockade");
    play(&mut g, 1, &[(0, stockade)]);
    assert_eq!(g.transfers, [(0, 1, 0)]);
    assert_eq!(coins(&g)[..2], [21, 23]);
}

#[test]
fn berenice_once_on_multiple_grants() {
    let mut g = cities_and_leaders();
    give(&mut g, 1, &["Berenice"]);
    let customs = build(&g, "Customs");
    play(&mut g, 1, &[(0, customs.clone()), (2, customs)]);
    assert_eq!(g.players[1].coins, 20 + 3 + 1 + 1 + 1); // a sale, two grants and one coin from Berenice
}

#[test]
fn gains_before_telesilla() {
    for first in [0, 1] {
        let mut g = cities_and_leaders();
        let (telesilla, nitocris) = (build(&g, "Telesilla"), build(&g, "Nitocris"));
        play(&mut g, 1, &[(first, telesilla), (1 - first, nitocris)]);
        assert!(g.players[1 - first].tokens.is_empty());
    }
}

#[test]
fn discard_priority() {
    let mut g = cities_and_leaders();
    let (solomon, agency) = (build(&g, "Solomon"), build(&g, "Forging Agency"));
    play(&mut g, 2, &[(1, solomon), (0, agency)]);
    assert_eq!((g.decision, g.acting()), (Decision::DiscardBuild, vec![1]));
}

#[test]
fn corrected_chains() {
    let mut g = cities_and_leaders();
    give(&mut g, 0, &["Library", "Dispensary"]);
    give(&mut g, 1, &["Courthouse", "Stables"]);
    for (source, old, name) in [("Library", "Courthouse", "Senate"), ("Dispensary", "Stables", "Arena")] {
        let wanted = card(&g, name);
        g.set_revision(7);
        assert_eq!(
            (g.chain_source(0, &wanted), g.chain_source(1, &wanted)),
            (Some(source), None)
        );
        assert_eq!(g.card_payment(0, &wanted, None).unwrap().pay.total, 0);
        g.set_revision(3); // the chains of the first edition
        assert_eq!(
            (g.chain_source(0, &wanted), g.chain_source(1, &wanted)),
            (None, Some(old))
        );
    }
}

#[test]
fn diplomacy_one_duel_or_none() {
    let mut g = cities_and_leaders();
    g.players[0].diplomacy = 2;
    give(&mut g, 1, &["Barracks"]);
    end_age(&mut g, 2);
    assert_eq!(tokens(&g), [vec![], vec![3], vec![-1]]);
    g.players[1].diplomacy = 1;
    end_age(&mut g, 3);
    assert_eq!(tokens(&g), [vec![], vec![3], vec![-1]]);
    assert!(g.players.iter().all(|p| p.diplomacy == 0));
}

#[test]
fn discounts_on_purchases() {
    // Giza buys two wood from Babylon: one from the Lumber Yard and one from the board.
    for (cards, price) in [
        (&["West Clandestine Wharf"][..], 3), // once per trade
        (&["West Clandestine Wharf", "West Trading Post"], 1),
        (&["Smugglers Cache"], 3), // only what the board makes
    ] {
        let mut g = cities_and_leaders();
        give(&mut g, 0, cards);
        give(&mut g, 1, &["Lumber Yard"]);
        assert_eq!(g.ways(0, &[(Resource::Wood, 2)], 0)[0].left, price, "{cards:?}");
    }
}

#[test]
fn grant_paid_before_loss() {
    let mut g = cities_and_leaders();
    g.set_revision(2); // before players chose what to pay
    g.players[2].coins = 0;
    let moves = [
        (0, build(&g, "Hideout")),
        (1, build(&g, "Customs")),
        (2, build(&g, "Lumber Yard")),
    ];
    play(&mut g, 1, &moves);
    assert_eq!((g.players[2].coins, g.players[2].debt), (0, 0));
}

#[test]
fn victory_token_activates_nero() {
    let mut g = cities_and_leaders();
    give(&mut g, 0, &["Nero"]);
    let nitocris = build(&g, "Nitocris");
    play(&mut g, 1, &[(0, nitocris)]);
    assert_eq!((&g.players[0].tokens[..], g.players[0].coins), (&[1][..], 21)); // she costs 1 coin and Nero pays 2
}

#[test]
fn voluntary_debt_and_automatic_shortfall() {
    let mut g = cities_and_leaders();
    g.players[2].coins = 0;
    give(&mut g, 0, &["Lumber Yard", "Glassworks"]);
    let moves = [(0, build(&g, "Lair")), (2, build(&g, "Lumber Yard"))];
    play(&mut g, 2, &moves);
    assert_eq!(g.decision, Decision::Loss);
    assert_eq!(asked(&g), [(1, vec!["2".into(), "1".into(), "0".into()])]); // seat 2 has nothing to choose
    answer(&mut g, &[(1, "1")]);
    let after = |i: usize| (g.players[i].coins, g.players[i].debt);
    assert_eq!((after(1), after(2)), ((22, 1), (0, 2)));
}

#[test]
fn return_a_chosen_victory() {
    let mut g = cities_and_leaders();
    for (i, had) in [vec![-1, 3, -1], vec![-1, 1, 3, 1], vec![1, 1]].into_iter().enumerate() {
        g.players[i].tokens = had;
    }
    let telesilla = build(&g, "Telesilla");
    play(&mut g, 1, &[(0, telesilla)]);
    assert_eq!(g.decision, Decision::Victory);
    assert_eq!(asked(&g), [(1, vec!["1".into(), "3".into()])]);
    answer(&mut g, &[(1, "3")]);
    assert_eq!(tokens(&g), [vec![3], vec![-1, 1, 1], vec![1]]);
}
