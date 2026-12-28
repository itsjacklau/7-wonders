//! What a card promises before it is built.

use crate::common::board::{card, give, table};
use seven_wonders::bots::Outlook;
use seven_wonders::cards::Resource;
use seven_wonders::game::{Game, Kind};
use seven_wonders::player::Tiles;
use seven_wonders::trade::Seller;

const BOARDS: [&str; 3] = ["Rhodes A", "Alexandria A", "Ephesus A"];

fn look(game: &Game, name: &str) -> Outlook {
    game.outlook(0, &card(game, name))
        .expect("a card that the city does not have")
}

#[test]
fn outlook_matches_building_the_card() {
    let mut g = table(&BOARDS, &["leaders", "cities"]);
    g.age = 1;
    give(&mut g, 0, &["Lumber Yard", "Apothecary"]);
    give(&mut g, 1, &["Stone Pit", "Clay Pool"]);
    give(&mut g, 2, &["Ore Vein"]);
    assert_eq!(look(&g, "Workers Guild").points, 3);
    assert_eq!(look(&g, "Workers Guild").counts, Some(vec![(1, 2), (2, 1)]));
    assert_eq!(look(&g, "Vineyard").coins, 4);
    assert_eq!(look(&g, "Dispensary").science, [1, 4]);
    assert_eq!(look(&g, "Walls").shields, 2);
    assert!(g.outlook(0, &card(&g, "Lumber Yard")).is_none());
    // Looking changes nothing.
    assert_eq!((g.players[0].cards.len(), g.score(0).science), (2, 1));
    let price = |g: &Game| g.players[0].price(Seller::Left, Resource::Stone, true);
    assert_eq!(price(&g), 2);
    give(&mut g, 0, &["West Trading Post"]);
    assert_eq!(price(&g), 1);
}

#[test]
fn a_card_promises_everything_it_gives() {
    let mut g = table(&BOARDS, &["leaders", "cities", "babel"]);
    let blue = card(&g, "Altar");
    g.go_to_turn(1, 0, vec![vec![blue; 7]; 3]);
    assert_eq!(look(&g, "Raider Camp").points, 1);
    g.players[0].tokens = vec![-1, -1];
    assert_eq!((look(&g, "Memorial").points, look(&g, "Memorial").coins), (2, 4));
    assert_eq!(look(&g, "Telesilla").points, 2);
    assert_eq!(g.players[0].tokens, [-1, -1]);
    assert_eq!(look(&g, "Nitocris").points, 1);
    give(&mut g, 0, &["Xenophon"]);
    assert_eq!(look(&g, "Tavern").coins, 7);
    let sale = |g: &Game| {
        g.offers(0)
            .into_iter()
            .find(|o| o.action.kind == Kind::Discard)
            .unwrap()
            .gain
    };
    assert_eq!(sale(&g), Some(3));
    give(&mut g, 0, &["Berenice"]);
    assert_eq!((look(&g, "Tavern").coins, sale(&g)), (8, Some(4)));
    // Babel changes what a conflict is worth, and what a free card costs.
    assert_eq!(g.war_worth(3), (5, 1));
    g.players
        .iter_mut()
        .for_each(|p| p.tower = Tiles(1 << 6 | 1 << 19 | 1 << 22));
    assert_eq!((g.war_worth(3), g.war_worth(1)), ((3, 2), (0, 2)));
    let offers: Vec<_> = (0..3)
        .flat_map(|i| g.offers(i))
        .filter(|o| o.action.kind == Kind::Build)
        .collect();
    assert!(!offers.is_empty() && offers.iter().all(|o| o.tax == 1));
}
