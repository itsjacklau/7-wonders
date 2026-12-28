//! Tables that a test sets up by hand, to look at one rule.
#![allow(dead_code)]

use seven_wonders::cards::{Card, Content};
use seven_wonders::game::{Action, Decision, Game, Kind, Moves};
use std::sync::Arc;

/// A table with these boards, such as `"Rhodes A"`, before its first turn. Everyone has 20 coins. The base game is always in it.
pub fn table(boards: &[&str], expansions: &[&str]) -> Game {
    let expansions = &[&["base"], expansions].concat()[..];
    let content = Arc::new(Content::load(expansions));
    let setup = |(i, board): (usize, &&str)| {
        let (city, side) = board.rsplit_once(' ').expect("a city and a side");
        let wonder = content
            .wonders
            .iter()
            .find(|w| w.name.ends_with(city) && w.side == side);
        (i.to_string(), wonder.expect(board).name.clone(), side.to_string())
    };
    let setups: Vec<_> = boards.iter().enumerate().map(setup).collect();
    let mut game = Game::new(&setups, expansions, content, 1);
    game.players.iter_mut().for_each(|p| p.coins = 20);
    game
}

pub fn card(game: &Game, name: &str) -> Arc<Card> {
    let content = &game.content;
    let island = || content.islands.iter().find(|c| c.name == name);
    content.card(name).or_else(island).expect(name).clone()
}

/// Put cards in a city without paying for them.
pub fn give(game: &mut Game, seat: usize, names: &[&str]) {
    for name in names {
        let card = card(game, name);
        game.players[seat].cards.push(card);
    }
}

pub fn build(game: &Game, name: &str) -> Action {
    Action::new(Kind::Build, &card(game, name))
}

/// Begin the first turn of an Age in which each of these seats does this. The others sell a card.
/// The game then stops at its next question.
pub fn play(game: &mut Game, age: u8, moves: &[(usize, Action)]) {
    let spare: Vec<_> = game
        .content
        .cards
        .iter()
        .filter(|c| c.age == Some(age))
        .take(7)
        .cloned()
        .collect();
    let mut hands = vec![spare; game.n];
    for (seat, action) in moves {
        hands[*seat][0] = action.card.clone();
    }
    game.go_to_turn(age, 0, hands);
    let sells = |i: usize| Action::new(Kind::Discard, &game.hands[i][1]);
    let mut all: Moves = (0..game.n).map(|i| (i, sells(i))).collect();
    all.extend(moves.iter().map(|(i, action)| (*i, action.clone())));
    game.step(all).expect("legal moves");
}

/// What each asked seat can answer now.
pub fn asked(game: &Game) -> Vec<(usize, Vec<String>)> {
    let ask = game.ask.iter().flat_map(|ask| &ask.options);
    ask.map(|(i, cards)| (*i, cards.iter().map(|c| c.name.clone()).collect()))
        .collect()
}

/// Answer the question of the game by name. A seat that is left out takes its first option.
pub fn answer(game: &mut Game, answers: &[(usize, &str)]) {
    let free = !matches!(game.decision, Decision::Play | Decision::Recruit | Decision::LastCard);
    let kind = if free { Kind::Free } else { Kind::Build };
    let pick = |i: usize| {
        let wanted = answers.iter().find(|(seat, _)| *seat == i).map(|(_, name)| *name);
        let hand = game.options(i);
        let card = wanted.map_or(hand.first(), |name| hand.iter().find(|c| c.name == name));
        (i, Action::new(kind, card.expect("an option")))
    };
    let moves: Moves = game.acting().into_iter().map(pick).collect();
    game.step(moves).expect("a legal answer");
}
