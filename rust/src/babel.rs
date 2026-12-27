//! The Tower of Babel expansion: tiles that change the rules for everyone.
//!
//! Before Age I every player drafts three of the 24 tiles. Discarding a card lays one of them. New tiles are placed
//! at the end of the turn, the lowest number first, and cover the oldest once the board is full.

use crate::cards::Color;
use crate::game::{named, victory, Action, Decision, Game, Moves, Step};
use crate::player::{Built, Tiles};

/// The points for the tiles that a player laid.
pub const POINTS: [i32; 4] = [0, 2, 5, 10];

#[derive(Clone, Debug, Default)]
pub struct Tower {
    /// The seat and the tile, in the order of placing.
    pub placed: Vec<(usize, u8)>,
    /// What each turn added.
    pub events: Vec<Vec<(usize, u8)>>,
    /// The tiles of this turn, still face down.
    laid: Vec<(usize, u8)>,
    pub(crate) hands: Vec<Vec<u8>>,
}

impl Game {
    pub fn tower_spaces(&self) -> usize {
        if self.n <= 4 {
            3
        } else {
            4
        }
    }

    /// The tiles that apply now, the oldest first.
    pub fn visible_tiles(&self) -> Vec<u8> {
        let placed = &self.tower.placed;
        placed[placed.len().saturating_sub(self.tower_spaces())..]
            .iter()
            .map(|&(_, tile)| tile)
            .collect()
    }

    pub(crate) fn deal_tiles(&mut self) {
        let all: Vec<u8> = (1..=24).collect();
        let dealt = self.rng.sample(&all, 3 * self.n);
        self.tower.hands = dealt.chunks(3).map(<[u8]>::to_vec).collect();
        self.tower.hands.iter_mut().for_each(|hand| hand.sort());
        self.age = 0;
        self.then([Step::Tiles]);
    }

    pub(crate) fn ask_tiles(&mut self) {
        let hands = &mut self.tower.hands;
        if hands[0].len() > 1 {
            self.turn = 3 - hands[0].len();
            let cards = |hand: &Vec<u8>| {
                hand.iter()
                    .map(|tile| named(&tile.to_string(), Color::Yellow))
                    .collect()
            };
            let options = hands.iter().map(cards).enumerate().collect();
            return self.asks(Decision::Tile, options, Step::TilesKept);
        }
        for (player, hand) in self.players.iter_mut().zip(std::mem::take(hands)) {
            player.tiles.extend(hand);
            player.tiles.sort();
        }
        self.decision = Decision::Play;
        self.then([Step::Age(1)]);
    }

    pub(crate) fn keep_tiles(&mut self, moves: Moves) {
        for (i, action) in moves {
            let tile: u8 = action.card.name.parse().expect("a tile");
            self.tower.hands[i].retain(|&t| t != tile);
            self.players[i].tiles.push(tile);
        }
        self.tower.hands.rotate_left(1);
        self.then([Step::Tiles]);
    }

    pub fn can_lay(&self, i: usize, tile: u8) -> bool {
        self.decision.is_turn() && self.players[i].tiles.contains(&tile)
    }

    pub(crate) fn lay_tile(&mut self, i: usize, action: &Action) {
        let tile = action.stage.expect("a tile") as u8;
        let player = &mut self.players[i];
        player.tiles.retain(|&t| t != tile);
        player.tiles_laid += 1;
        self.gain(i, self.players[i].tile_income());
        self.tower.laid.push((i, tile));
        self.throw_away(&action.card);
    }

    /// Show the tiles of this turn.
    pub(crate) fn raise_tower(&mut self) {
        if self.tower.laid.is_empty() {
            return;
        }
        let mut placed = std::mem::take(&mut self.tower.laid);
        placed.sort_by_key(|&(_, tile)| tile);
        self.tower.placed.extend(&placed);
        self.tower.events.push(placed);
        let tiles = Tiles(self.visible_tiles().iter().fold(0, |bits, tile| bits | 1 << tile));
        self.players.iter_mut().for_each(|p| p.tower = tiles);
    }

    pub fn tile(&self, number: u8) -> bool {
        self.players[0].tower.has(number)
    }

    /// The coins that the tower gives for a build.
    pub(crate) fn tower_bonus(&self, built: &Built) -> i32 {
        let age = self.age as i32;
        let when = |is: bool, coins: i32| if is { coins } else { 0 };
        when(built.color == Some(Color::Blue) && self.tile(5), age)
            + when(built.via_chain && self.tile(14), age)
            + when(built.color == Some(Color::Purple) && self.tile(24), 5)
    }

    /// The victory token of an Age, 0 if the tower takes it away.
    pub(crate) fn victory_value(&self, age: u8) -> i32 {
        match age - self.tile(19) as u8 {
            0 => 0,
            age => victory(age),
        }
    }
}
