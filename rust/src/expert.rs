//! The Expert bot and the coach: the networks trained in `training/`.
//!
//! `look` and `parts` must read a game exactly as `training/src/network.c` does, or a network gets
//! something else to see than in its training. `tests/native.rs` compares them.

use crate::cards::{Card, Color, Content, Resource};
use crate::edifice::State;
use crate::game::{Action, Decision, Game, Kind};
use crate::player::Track;
use crate::trade::Payment;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// In the order of the networks and of `web/benchmark.json`.
pub const MODULES: [&str; 7] = [
    "leaders",
    "cities",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];
// The order of these lists is part of what the networks learned.
pub const RESOURCES: [Resource; 7] = [
    Resource::Wood,
    Resource::Stone,
    Resource::Bricks,
    Resource::Ore,
    Resource::Glass,
    Resource::Linen,
    Resource::Paper,
];
pub const COLORS: [Color; 9] = [
    Color::Brown,
    Color::Grey,
    Color::Blue,
    Color::Yellow,
    Color::Red,
    Color::Green,
    Color::Purple,
    Color::Black,
    Color::White,
];
const OLYMPIA: [&str; 3] = ["first-color", "first", "last"];
const STATES: [State; 3] = [State::Open, State::Built, State::Failed];
pub const DECISIONS: [&str; 19] = [
    "draft",
    "tile",
    "recruit",
    "play",
    "last_card",
    "discard_build",
    "leader_build",
    "copy_leader",
    "entomb_leader",
    "loss",
    "victory",
    "penalty",
    "fleet",
    "island",
    "war",
    "naval",
    "give",
    "take",
    "stage",
];
const STAGES_SEEN: usize = 8;

pub const BUILD: usize = 0;
pub const FREE: usize = 1;
pub const STAGE: usize = 2;
pub const SELL: usize = 3;
pub const LAY: usize = 4;
pub const SKIP: usize = 5;
pub const PICK: usize = 6;
pub const JOIN: usize = 1;
pub const SAIL: usize = 2;
pub const FREEZE: usize = 4;

/// The place of every card, board, island and project in the networks' lists.
pub struct Lists {
    pub cards: HashMap<String, usize>,
    pub boards: HashMap<String, usize>,
    pub islands: HashMap<String, usize>,
    pub projects: HashMap<String, usize>,
    pub colors: Vec<Color>,
}

pub fn lists() -> &'static Lists {
    static LISTS: OnceLock<Lists> = OnceLock::new();
    fn order<'a>(names: impl Iterator<Item = &'a String>) -> HashMap<String, usize> {
        let mut places = HashMap::new();
        for name in names {
            let next = places.len();
            places.entry(name.clone()).or_insert(next);
        }
        places
    }
    LISTS.get_or_init(|| {
        let mut all = vec!["base"];
        all.extend(MODULES);
        let content = Content::load(&all);
        let cards = order(content.cards.iter().map(|c| &c.name));
        let mut colors = vec![Color::Brown; cards.len()];
        for card in content.cards.iter().rev() {
            colors[cards[&card.name]] = card.color;
        }
        Lists {
            boards: order(content.wonders.iter().map(|w| &w.name)),
            islands: order(content.islands.iter().map(|c| &c.name)),
            projects: order(content.edifices.iter().map(|e| &e.name)),
            cards,
            colors,
        }
    })
}

/// A move as the C rules write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub kind: usize,
    /// The card, or the answer.
    pub card: i32,
    pub option: usize,
    pub flags: usize,
}

/// All coins, and those for the left and the right neighbor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paid {
    pub total: i32,
    pub left: i32,
    pub right: i32,
    /// Left and right: the players two seats away.
    pub far: [i32; 2],
    /// How many neighbors asked nothing for what they sold.
    pub free: i32,
}

fn paid(pay: &Payment, bank: i32) -> Paid {
    Paid {
        total: bank + pay.total,
        left: pay.left,
        right: pay.right,
        far: pay.far,
        free: pay.free_sides.iter().filter(|free| **free).count() as i32,
    }
}

pub fn question(game: &Game) -> &'static str {
    match game.decision {
        Decision::Choice => game.question,
        decision => decision.name(),
    }
}

fn number(name: &str) -> i32 {
    name.replace('+', "").parse().expect("a number")
}

pub fn pick_code(ask: &str, name: &str) -> i32 {
    let place = |list: &HashMap<String, usize>| list[name] as i32;
    match ask {
        "fleet" => Track::ALL.iter().position(|t| t.name() == name).expect("a fleet") as i32,
        "island" => place(&lists().islands),
        "war" | "naval" => matches!(name, "twice" | "stay") as i32,
        "tile" | "loss" | "victory" | "stage" => number(name),
        _ if lists().cards.contains_key(name) => place(&lists().cards),
        _ => number(name),
    }
}

/// Every legal move of a seat once, at its cheapest price.
#[derive(Default)]
pub struct Moves(pub Vec<(Move, Action, Paid)>);

impl Moves {
    fn add(&mut self, kind: usize, card: i32, option: usize, flags: usize, action: Action, paid: Paid) {
        let key = Move {
            kind,
            card,
            option,
            flags,
        };
        match self.0.iter_mut().find(|(m, ..)| *m == key) {
            Some(known) => *known = (key, action, paid),
            None => self.0.push((key, action, paid)),
        }
    }
}

pub fn legal_moves(game: &Game, seat: usize, hand: &[Arc<Card>]) -> Moves {
    let (ask, mut moves) = (question(game), Moves::default());
    if !game.decision.builds() {
        for action in game.legal_actions(seat, hand) {
            let name = action.card.name.clone();
            if ask == "stage" && name == "none" {
                moves.add(SKIP, 0, 0, 0, action, Paid::default());
            } else {
                moves.add(PICK, pick_code(ask, &name), 0, 0, action, Paid::default());
            }
        }
        return moves;
    }
    let player = &game.players[seat];
    let stages = player.stage_options().len();
    let may_sail = player.shipyard.is_some() && game.decision.is_turn();
    let sail = |moves: &mut Moves, kind: usize, card: i32, option: usize, action: Action| {
        if may_sail {
            let (bank, ways) = game.sail_options(seat, &action);
            if let Some(way) = ways.first() {
                moves.add(kind, card, option, SAIL, action, paid(way, bank));
            }
        }
    };
    for action in game.legal_actions(seat, hand) {
        if action.kind == Kind::Skip {
            moves.add(SKIP, 0, 0, 0, action, Paid::default());
            continue;
        }
        let card = action.card.clone();
        let k = lists().cards[&card.name] as i32;
        match action.kind {
            Kind::Build if card.pays_stage() => {
                for option in 0..stages {
                    if let Some(price) = game.card_payment(seat, &card, Some(option)) {
                        moves.add(BUILD, k, option, 0, action.staged(option), paid(&price.pay, price.bank));
                    }
                }
            }
            Kind::Build => {
                let price = game.card_payment(seat, &card, None).expect("a legal build");
                let sailing = action.sailing();
                moves.add(BUILD, k, 0, 0, action, paid(&price.pay, price.bank));
                sail(&mut moves, BUILD, k, 0, sailing);
            }
            Kind::Free => {
                let tax = Paid {
                    total: game.build_tax(&card, false),
                    ..Paid::default()
                };
                let sailing = action.sailing();
                moves.add(FREE, k, 0, 0, action, tax);
                sail(&mut moves, FREE, k, 0, sailing);
            }
            Kind::Wonder => {
                for option in 0..stages {
                    let Some(price) = game.stage_payment(seat, Some(option)) else {
                        continue;
                    };
                    let (action, cost) = (action.staged(option), paid(&price.pay, price.bank));
                    let (joining, sailing) = (action.joining(), action.sailing());
                    moves.add(STAGE, k, option, 0, action, cost);
                    if !game.payment_options(seat, &joining).is_empty() {
                        moves.add(STAGE, k, option, JOIN, joining, cost);
                    }
                    sail(&mut moves, STAGE, k, option, sailing);
                }
            }
            _ => {
                let sailing = action.sailing();
                moves.add(SELL, k, 0, 0, action, Paid::default());
                if may_sail && player.fleets[Track::Yellow as usize] < 6 {
                    moves.add(SELL, k, 0, SAIL, sailing, Paid::default());
                }
            }
        }
    }
    for card in hand {
        for &tile in player.tiles.iter().filter(|&&tile| game.can_lay(seat, tile)) {
            let action = Action::new(Kind::Tower, card).staged(tile as usize);
            let k = lists().cards[&card.name] as i32;
            moves.add(LAY, k, tile as usize, 0, action, Paid::default());
        }
    }
    if game.can_freeze(seat) {
        let frozen = |(m, action, paid): &(Move, Action, Paid)| {
            let flags = m.flags | FREEZE;
            let action = Action {
                freeze: true,
                ..action.clone()
            };
            (Move { flags, ..*m }, action, *paid)
        };
        moves.0.extend(moves.0.iter().map(frozen).collect::<Vec<_>>());
    }
    moves
}

// ---- what the network sees ----

/// The numbers of the first layer, in their order.
#[derive(Default)]
struct Sight(Vec<f64>);

impl Sight {
    fn add(&mut self, value: i32, unit: i32) {
        self.0.push(value as f64 / unit as f64);
    }

    fn flag(&mut self, is: bool) {
        self.0.push(is as i32 as f64);
    }

    /// `size` flags, of which these are set.
    fn one_of(&mut self, size: usize, places: impl IntoIterator<Item = usize>) {
        let start = self.0.len();
        self.0.resize(start + size, 0.0);
        for place in places.into_iter().filter(|&p| p < size) {
            self.0[start + place] = 1.0;
        }
    }

    fn city(&mut self, game: &Game, i: usize, score: i32) {
        let p = &game.players[i];
        self.add(score, 30);
        self.add(p.coins.min(60), 10);
        self.add(p.shields(), 5);
        self.add(p.tokens.iter().filter(|&&t| t > 0).sum(), 10);
        self.add(p.tokens.iter().filter(|&&t| t < 0).count() as i32, 3);
        p.science().into_iter().for_each(|n| self.add(n, 3));
        let built = p.stages_built.len() as i32;
        self.add(p.science_wilds(), 1);
        self.add(built, 3);
        self.add(p.slots.len() as i32 - built, 3);
        COLORS.into_iter().for_each(|c| self.add(p.colored(c), 4));
        let mut made = p.production();
        made.extend(p.private_production());
        for slots in [made, p.for_sale()] {
            for r in RESOURCES {
                let count = slots.iter().filter(|slot| slot.has(r)).count() as i32;
                self.add(count.min(6), 2);
            }
        }
        let boards = &lists().boards;
        self.one_of(
            2 * boards.len(),
            [2 * boards[&p.wonder.name] + (p.wonder.side == "B") as usize],
        );
        for wanted in OLYMPIA {
            let is = |p: &crate::cards::Power| matches!(p, crate::cards::Power::Special { power } if power == wanted);
            self.flag(p.powers().any(is));
        }
        self.flag(p.plays_last_card());
        self.flag(p.free_builds_left() > 0);
        self.add(p.debt, 5);
        self.add(p.diplomacy, 1);
        self.add(p.naval(), 5);
        p.fleets.iter().for_each(|&space| self.add(space as i32, 6));
        self.add(p.islands.len() as i32, 3);
        self.add(p.tiles_laid as i32, 3);
        self.add(p.tiles.len() as i32, 3);
        let leaders = if game.decision == Decision::Draft {
            0
        } else {
            p.leaders_hand.len()
        };
        self.add(leaders as i32, 4);
        p.pawns[1..].iter().for_each(|&n| self.add(n as i32, 1));
        self.add(p.naval_tokens.iter().sum(), 10);
    }
}

/// What this seat may know, as numbers. No other hand and no hidden card is read.
pub fn look(game: &Game, seat: usize, moves: &Moves) -> Vec<f64> {
    let (n, me, lists) = (game.n, &game.players[seat], lists());
    let scores: Vec<i32> = (0..n).map(|i| game.score(i).total()).collect();
    let mut x = Sight::default();
    for i in [seat, game.left(seat), game.right(seat)] {
        x.city(game, i, scores[i]);
    }
    for k in 2..6 {
        if k > n - 2 {
            x.one_of(9, []);
            continue;
        }
        let i = (seat + k) % n;
        let p = &game.players[i];
        x.flag(true);
        x.add(scores[i], 30);
        x.add(p.coins.min(60), 10);
        x.add(p.shields(), 5);
        x.add(p.stages_built.len() as i32, 3);
        x.add(p.science().iter().sum(), 6);
        x.add(p.naval(), 5);
        x.add(p.fleets[Track::Yellow as usize] as i32, 6);
        x.flag(game.teams && i == seat ^ 1);
    }
    let [mut own, mut hand, mut can, mut cost] = std::array::from_fn(|_| vec![0.0; lists.cards.len()]);
    let mut stages = [0.0; 2 * STAGES_SEEN];
    me.cards.iter().for_each(|c| own[lists.cards[&c.name]] = 1.0);
    me.leaders_hand.iter().for_each(|c| hand[lists.cards[&c.name]] = 0.5);
    for (m, _, paid) in moves.0.iter().filter(|(m, ..)| m.kind < SKIP && m.flags == 0) {
        let (c, price) = (m.card as usize, paid.total as f64 / 5.0);
        hand[c] = 1.0;
        if m.kind == BUILD {
            cost[c] = if can[c] == 1.0 { price.min(cost[c]) } else { price };
        }
        if matches!(m.kind, BUILD | FREE) {
            can[c] = 1.0;
        }
        if m.kind == STAGE && m.option < STAGES_SEEN {
            stages[2 * m.option] = 1.0;
            stages[2 * m.option + 1] = price;
        }
    }
    [own, hand, can, cost].iter().for_each(|list| x.0.extend(list));
    x.0.extend(stages);
    let ask = question(game);
    x.one_of(19, DECISIONS.iter().position(|&d| d == ask));
    x.one_of(3, (game.age as usize).checked_sub(1));
    x.one_of(8, [game.turn]);
    x.one_of(5, [n - 3]);
    MODULES.into_iter().for_each(|m| x.flag(game.has(m)));
    x.flag(game.teams);
    x.flag(game.teams && seat & 1 == 0);
    let loss = game
        .losses
        .iter()
        .find(|(i, _)| *i == seat)
        .map_or(0, |(_, coins)| *coins);
    x.add(if game.decision == Decision::Loss { loss } else { 0 }, 10);
    x.one_of(25, game.visible_tiles().into_iter().map(usize::from));
    x.one_of(25, me.tiles.iter().map(|&tile| tile as usize));
    x.one_of(lists.islands.len(), me.islands.iter().map(|c| lists.islands[&c.name]));
    let projects = &game.projects.all;
    x.one_of(
        lists.projects.len(),
        projects.iter().map(|p| lists.projects[&p.edifice.name]),
    );
    for p in projects {
        x.one_of(3, STATES.iter().position(|&s| s == p.state));
        x.add(p.pawns as i32, 5);
    }
    x.one_of(4 * (3 - projects.len()), []);
    x.one_of(7, me.shipyard.as_ref().and_then(|s| s.printed));
    x.flag(me.joined[game.age as usize]);
    x.0
}

// ---- the parts of a move, see network.h ----

pub struct Starts {
    take: usize,
    give: usize,
    action: usize,
    choice: usize,
    tile_laid: usize,
    tile_kept: usize,
    sails: usize,
    fleet: usize,
    island: usize,
    cost: usize,
    pays: usize,
    loss: usize,
    victory: usize,
    war: usize,
    /// The last one, with two parts.
    pub naval: usize,
}

/// Where each kind of part begins in the network's list.
pub fn starts() -> Starts {
    let (cards, mut at) = (lists().cards.len(), 0);
    let mut next = |size: usize| {
        at += size;
        at - size
    };
    Starts {
        take: next(cards),
        give: next(cards),
        action: next(56),
        choice: next(16),
        tile_laid: next(25),
        tile_kept: next(25),
        sails: next(4),
        fleet: next(4),
        island: next(lists().islands.len()),
        cost: next(16),
        pays: next(4),
        loss: next(16),
        victory: next(16),
        war: next(2),
        naval: next(2),
    }
}

/// The parts that a move is made of. The score of a move is the sum of theirs.
pub fn parts(game: &Game, m: &Move, paid: &Paid, at: &Starts) -> Vec<usize> {
    let card = m.card as usize;
    let mut out = vec![at.action + m.kind * 8 + m.flags];
    if m.kind == PICK {
        out.push(match question(game) {
            "draft" | "copy_leader" | "take" => at.take + card,
            "entomb_leader" | "give" => at.give + card,
            "tile" => at.tile_kept + card,
            "stage" => at.choice + card,
            "loss" => at.loss + card.min(15),
            "victory" => at.victory + card / 2,
            "penalty" => {
                let penalty = &game.project(game.age).expect("a project").edifice.penalty;
                match penalty.color {
                    Some(_) => at.give + card,
                    None => at.victory + 4 + card / 10 / 2 * 3 + card % 10 / 2,
                }
            }
            "fleet" => at.fleet + card,
            "island" => at.island + card,
            "war" => at.war + card,
            "naval" => at.naval + card,
            other => panic!("the Expert does not know the question {other}"),
        });
        return out;
    }
    if m.kind == SKIP {
        return out;
    }
    let card_at = if matches!(m.kind, BUILD | FREE) {
        at.take
    } else {
        at.give
    };
    out.push(card_at + card);
    out.push(if m.kind == LAY {
        at.tile_laid + m.option
    } else {
        at.cost + paid.total.min(15) as usize
    });
    if m.kind == STAGE {
        out.push(at.choice + m.option);
    }
    if paid.left != 0 || paid.right != 0 {
        out.push(at.pays + (paid.left > 0) as usize + 2 * (paid.right > 0) as usize);
    }
    if m.flags & SAIL != 0 && m.kind != STAGE {
        let track = match m.kind {
            SELL => Track::Yellow,
            _ => Track::of(lists().colors[card]).expect("a card with a fleet"),
        };
        out.push(at.sails + track as usize);
    }
    out
}

/// The sum of fractions, which carries what each addition rounds away.
pub(crate) fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0f64, 0.0f64);
    for x in values {
        let next = total + x;
        lost += if total.abs() >= x.abs() {
            (total - next) + x
        } else {
            (x - next) + total
        };
        total = next;
    }
    total + lost
}

/// Rows of weights, one after the other.
struct Block {
    width: usize,
    numbers: Vec<f32>,
}

impl Block {
    fn row(&self, k: usize) -> &[f32] {
        &self.numbers[k * self.width..(k + 1) * self.width]
    }
}

pub struct Network {
    first: Block,
    first_bias: Block,
    second: Block,
    second_bias: Block,
    parts: Block,
    parts_bias: Block,
    worth: Block,
    worth_bias: Block,
}

impl Network {
    pub fn read(data: &[u8]) -> Result<Network, String> {
        let mut words = data.as_chunks::<4>().0.iter().copied();
        let mut size = || words.next().map_or(0, u32::from_le_bytes) as usize;
        let (magic, inputs, hidden, outputs) = (size(), size(), size(), size());
        if magic != 0x5737_4E33 {
            return Err("this file is not a network".into());
        }
        let mut block = |rows: usize, width: usize| {
            let numbers: Vec<f32> = words.by_ref().take(rows * width).map(f32::from_le_bytes).collect();
            if numbers.len() < rows * width {
                return Err("this network is too short".to_string());
            }
            Ok(Block { width, numbers })
        };
        Ok(Network {
            first: block(inputs, hidden)?,
            first_bias: block(1, hidden)?,
            second: block(hidden, hidden)?,
            second_bias: block(1, hidden)?,
            parts: block(outputs, hidden)?,
            parts_bias: block(1, outputs)?,
            worth: block(1, hidden)?,
            worth_bias: block(1, 1)?,
        })
    }

    fn layer(x: &[f64], rows: &Block, bias: &Block) -> Vec<f64> {
        let mut out: Vec<f64> = bias.numbers.iter().map(|&b| b as f64).collect();
        for (k, &value) in x.iter().enumerate().filter(|(_, &value)| value != 0.0) {
            for (sum, &weight) in out.iter_mut().zip(rows.row(k)) {
                *sum += value * weight as f64;
            }
        }
        out.iter_mut().for_each(|v| *v = if *v > 0.0 { *v } else { 0.0 });
        out
    }

    /// The score of each move, given as a list of its parts, and how good the seat's position is.
    fn scores(&self, x: &[f64], moves: &[Vec<usize>]) -> (Vec<f64>, f64) {
        let h = Network::layer(
            &Network::layer(x, &self.first, &self.first_bias),
            &self.second,
            &self.second_bias,
        );
        let dot = |row: &[f32]| sum(h.iter().zip(row).map(|(&a, &b)| a * b as f64));
        let mut known: HashMap<usize, f64> = HashMap::new();
        let mut worth = |k: usize| {
            let bias = self.parts_bias.numbers[k] as f64;
            *known.entry(k).or_insert_with(|| bias + dot(self.parts.row(k)))
        };
        let scores = moves
            .iter()
            .map(|parts| sum(parts.iter().map(|&k| worth(k)).collect::<Vec<_>>().into_iter()))
            .collect();
        (scores, self.worth_bias.numbers[0] as f64 + dot(&self.worth.numbers))
    }
}

/// The Expert is four networks, and each one plays the games in which it is the strongest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Champion {
    Base,
    All,
    Some,
    Three,
}

impl Champion {
    /// Measured for every mix: `training/expert.md` has the results.
    pub fn of(game: &Game) -> Champion {
        let modules = game.expansions.iter().filter(|m| *m != "base").count();
        match modules {
            _ if game.teams => Champion::Some,
            0 if game.players.len() == 3 => Champion::Three,
            0 => Champion::Base,
            5.. if game.has("armada") => Champion::All,
            _ => Champion::Some,
        }
    }

    /// Its file, as the training wrote it.
    pub fn file(self) -> &'static [u8] {
        match self {
            Champion::Base => include_bytes!("../../game/expert-base.bin"),
            Champion::All => include_bytes!("../../game/expert-all.bin"),
            Champion::Some => include_bytes!("../../game/expert.bin"),
            Champion::Three => include_bytes!("../../game/expert-three.bin"),
        }
    }

    pub fn network(self) -> &'static Network {
        static NETWORKS: [OnceLock<Network>; 4] = [const { OnceLock::new() }; 4];
        NETWORKS[self as usize].get_or_init(|| Network::read(self.file()).expect("a network of ours"))
    }

    /// From a seat's value to its chance to win: `training/judge` fitted these on games of each network against itself.
    fn chance(self, value: f64, players: usize) -> f64 {
        let (start, worth, rivals) = match self {
            Champion::Some => (-0.111, 2.590, -1.261),
            Champion::Base => (-0.142, 2.935, -1.407),
            Champion::All => (-0.228, 2.286, -1.172),
            Champion::Three => (-0.954, 2.573, 0.0),
        };
        1.0 / (1.0 + (-(start + worth * value + rivals * ((players - 1) as f64).ln())).exp())
    }
}

/// What a network makes of a decision.
pub struct Thought {
    /// Every legal move at its cheapest price, and its score.
    pub moves: Vec<(Action, f64)>,
    /// How good it finds the position.
    pub value: f64,
}

pub fn think(game: &Game, seat: usize, hand: &[Arc<Card>], network: &Network) -> Thought {
    let (moves, at) = (legal_moves(game, seat, hand), starts());
    let made: Vec<Vec<usize>> = moves.0.iter().map(|(m, _, paid)| parts(game, m, paid, &at)).collect();
    let (scores, value) = network.scores(&look(game, seat, &moves), &made);
    Thought {
        moves: moves.0.into_iter().map(|(_, action, _)| action).zip(scores).collect(),
        value,
    }
}

/// The move that the Expert likes most, as an action that pays the cheapest way.
pub fn choose(game: &Game, seat: usize, hand: &[Arc<Card>], other: Option<&Network>) -> Action {
    let thought = think(game, seat, hand, other.unwrap_or_else(|| Champion::of(game).network()));
    let first_best = |best: (Action, f64), next: (Action, f64)| if next.1 > best.1 { next } else { best };
    thought.moves.into_iter().reduce(first_best).expect("a legal move").0
}

/// For the coach and the ratings.
pub struct Advice {
    /// How often the Expert would play each move, best first.
    pub shares: Vec<(f64, Action)>,
    /// The chance to win at a table of equally good players.
    pub chance: f64,
}

pub fn advice(game: &Game, seat: usize, hand: &[Arc<Card>]) -> Advice {
    let champion = Champion::of(game);
    let Thought { moves, value } = think(game, seat, hand, champion.network());
    let top = moves.iter().map(|(_, score)| *score).fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = moves.iter().map(|(_, score)| (score - top).exp()).collect();
    let all = sum(weights.iter().copied());
    let mut shares: Vec<(f64, Action)> = weights
        .iter()
        .map(|w| w / all)
        .zip(moves.into_iter().map(|m| m.0))
        .collect();
    shares.sort_by(|a, b| b.0.total_cmp(&a.0));
    Advice {
        shares,
        chance: champion.chance(value, game.n),
    }
}

/// Building for free or for a price is one choice here, and so is every way to pay.
fn same_move(a: &Action, b: &Action) -> bool {
    let kind = |k: Kind| if k == Kind::Free { Kind::Build } else { k };
    kind(a.kind) == kind(b.kind) && a.card.name == b.card.name
}

impl Advice {
    /// How far a choice is from the Expert's, from 0 for the same one to 1 for one it would never make.
    /// None where there was no choice.
    pub fn gap(&self, action: &Action) -> Option<f64> {
        let mut shares: Vec<(&Action, f64)> = vec![];
        for (share, action) in &self.shares {
            match shares.iter_mut().find(|(a, _)| same_move(a, action)) {
                Some((_, sum)) => *sum += share,
                None => shares.push((action, *share)),
            }
        }
        let mine = shares.iter().find(|(a, _)| same_move(a, action)).map_or(0.0, |s| s.1);
        let top = shares.iter().map(|s| s.1).fold(0.0, f64::max);
        (shares.len() > 1).then_some(top - mine)
    }
}
