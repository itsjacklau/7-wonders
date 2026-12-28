//! The Master bot: the Expert's network with a look ahead before each move.
//!
//! The search is the one of `training/src/search.c`, because the C rules play a game about a hundred times as fast as
//! the ones here. It plays the table's own game again there, checks that both agree, and deals every card that the seat
//! cannot see once more before it looks at anything.

use crate::expert::{legal_moves, lists, pick_code, question, Champion, Move, DECISIONS, MODULES};
use crate::expert::{BUILD, FREE, FREEZE, JOIN, LAY, PICK, SAIL, SELL, SKIP, STAGE};
use crate::game::{Action, Decision, Game, Kind, Moves};
use std::ffi::c_int;
use std::sync::OnceLock;

/// How many times each good move is played out. Four times as many were not clearly stronger.
const GAMES: c_int = 32;
const SEATS: usize = 7;
const SHIPYARDS_DEALT: c_int = 1;
const TILES_DEALT: c_int = 2;

/// `Setup` in `training/src/rules.h`: everything that chance decides before the first move.
#[repr(C)]
#[derive(Clone)]
pub struct Setup {
    n: u8,
    modules: u8,
    options: u8,
    wonder: [u8; SEATS],
    night: [u8; SEATS],
    leader: [[u8; 4]; SEATS],
    leaders_left: u8,
    leader_box: [u8; 80],
    project: [u8; 3],
    yard: [u8; SEATS],
    isles: [u8; 3],
    isle: [[u8; 9]; 3],
    tile: [[u8; 3]; SEATS],
    hands: u8,
    deck: [[u8; 63]; 3],
    rng: u64,
}

/// `Move` there.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Code {
    pub kind: u8,
    pub card: u8,
    pub option: u8,
    pub flags: u8,
}

/// `Step` in `search.c`: a decision, how the table looked before it, and what each seat chose.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Step {
    pub ask: u8,
    pub asked: u8,
    isles: [u8; 3],
    isle: [[u8; 9]; 3],
    offers: [u8; SEATS],
    offer: [[u8; 9]; SEATS],
    coins: [i16; SEATS],
    debt: [i16; SEATS],
    /// What each seat gets more or less than when everyone pays the cheapest way, as C does.
    extra: [i16; SEATS],
    pub code: [Code; SEATS],
}

/// A network in C. It is never changed or freed.
struct Net(*mut std::ffi::c_void);
unsafe impl Send for Net {}
unsafe impl Sync for Net {}

extern "C" {
    fn site_network(numbers: *const f32, hidden: c_int) -> *mut std::ffi::c_void;
    #[allow(clippy::too_many_arguments)]
    fn site_search(
        net: *const std::ffi::c_void,
        known: *const Setup,
        dealt: c_int,
        decks: c_int,
        step: *const Step,
        steps: c_int,
        seat: c_int,
        games: c_int,
        seed: u64,
        best: *mut Code,
    ) -> c_int;
}

fn network(of: Champion) -> &'static Net {
    static NETS: [OnceLock<Net>; 4] = [const { OnceLock::new() }; 4];
    NETS[of as usize].get_or_init(|| {
        let words = of.file().as_chunks::<4>().0;
        let hidden = u32::from_le_bytes(words[2]) as c_int;
        let numbers: Vec<f32> = words[4..].iter().map(|w| f32::from_le_bytes(*w)).collect();
        // SAFETY: `Network::read` has checked this file, so it has all the numbers that a network of this size needs.
        Net(unsafe { site_network(numbers.as_ptr(), hidden) })
    })
}

/// Whether this processor can run the search, see `build.rs`.
fn supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// A table's game in the words of the C rules: how it was dealt, and every decision so far.
#[derive(Clone)]
pub struct Record {
    known: Setup,
    dealt: c_int,
    steps: Vec<Step>,
}

fn fill(to: &mut [u8], from: impl Iterator<Item = usize>) {
    to.iter_mut().zip(from).for_each(|(to, k)| *to = k as u8);
}

/// An action as a move of the C rules.
fn code(game: &Game, seat: usize, action: &Action) -> Code {
    let (name, ask) = (action.card.name.as_str(), question(game));
    if action.kind == Kind::Skip || ask == "stage" && name == "none" {
        return Code {
            kind: SKIP as u8,
            ..Code::default()
        };
    }
    if !game.decision.builds() {
        let card = pick_code(ask, name) as u8;
        return Code {
            kind: PICK as u8,
            card,
            ..Code::default()
        };
    }
    let first = |can: &dyn Fn(usize) -> bool| (0..game.players[seat].stage_options().len()).find(|&k| can(k));
    let (kind, option) = match action.kind {
        Kind::Build if action.card.pays_stage() => {
            let can = |k| game.card_payment(seat, &action.card, Some(k)).is_some();
            (BUILD, action.stage.or_else(|| first(&can)))
        }
        Kind::Build => (BUILD, None),
        Kind::Free => (FREE, None),
        Kind::Wonder => {
            let can = |k| game.stage_payment(seat, Some(k)).is_some();
            (STAGE, action.stage.or_else(|| first(&can)))
        }
        Kind::Tower => (LAY, action.stage),
        _ => (SELL, None),
    };
    let flags = [(action.join, JOIN), (action.sail, SAIL), (action.freeze, FREEZE)];
    Code {
        kind: kind as u8,
        card: lists().cards[name] as u8,
        option: option.unwrap_or(0) as u8,
        flags: flags.iter().filter(|(is, _)| *is).map(|(_, flag)| *flag as u8).sum(),
    }
}

impl Record {
    /// Of a game that was just dealt. None where the bot cannot look ahead: with house rules, and by the rules of before.
    pub fn of(game: &Game, expert: bool, bonus: bool) -> Option<Record> {
        let (lists, v) = (lists(), &game.variants);
        let changed =
            v.quick || v.siege || v.last_age != 3 || v.walls > 0 || !v.goals.is_empty() || !v.decrees.is_empty();
        if changed || game.revision != 7 || !supported() {
            return None;
        }
        let modules = MODULES
            .iter()
            .enumerate()
            .filter(|(_, m)| game.has(m))
            .map(|(k, _)| 1 << k);
        let mut known = Setup {
            n: game.n as u8,
            modules: modules.sum(),
            options: game.teams as u8 + 2 * expert as u8 + 4 * bonus as u8,
            wonder: [0; SEATS],
            night: [0; SEATS],
            leader: [[0; 4]; SEATS],
            leaders_left: game.leader_box.len() as u8,
            leader_box: [0; 80],
            project: [0; 3],
            yard: [0; SEATS],
            isles: [0; 3],
            isle: [[0; 9]; 3],
            tile: [[0; 3]; SEATS],
            hands: 0,
            deck: [[0; 63]; 3],
            rng: 0,
        };
        fill(
            &mut known.wonder,
            game.players.iter().map(|p| lists.boards[&p.wonder.name]),
        );
        fill(
            &mut known.night,
            game.players.iter().map(|p| (p.wonder.side == "B") as usize),
        );
        fill(
            &mut known.leader_box,
            game.leader_box.iter().map(|c| lists.cards[&c.name]),
        );
        fill(
            &mut known.project,
            game.projects.all.iter().map(|p| lists.projects[&p.edifice.name]),
        );
        if game.has("leaders") {
            for (to, hand) in known.leader.iter_mut().zip(&game.hands) {
                fill(to, hand.iter().map(|c| lists.cards[&c.name]));
            }
        }
        Some(Record {
            known,
            dealt: 0,
            steps: vec![],
        })
    }

    /// How the table looks before a decision.
    fn look(&mut self, game: &Game) -> Step {
        let islands = |cards: &[std::sync::Arc<crate::cards::Card>], to: &mut [u8]| {
            fill(to, cards.iter().map(|c| lists().islands[&c.name]));
            cards.len() as u8
        };
        let mut step = Step::default();
        for level in 0..3 {
            step.isles[level] = islands(&game.fleets.islands[level + 1], &mut step.isle[level]);
        }
        if self.dealt & SHIPYARDS_DEALT == 0 && game.players[0].shipyard.is_some() {
            self.dealt |= SHIPYARDS_DEALT;
            (self.known.isles, self.known.isle) = (step.isles, step.isle);
            let yards = game
                .players
                .iter()
                .map(|p| p.shipyard.as_ref().and_then(|s| s.printed).unwrap_or(0));
            fill(&mut self.known.yard, yards);
        }
        if self.dealt & TILES_DEALT == 0 && game.decision == Decision::Tile {
            self.dealt |= TILES_DEALT;
            for (to, hand) in self.known.tile.iter_mut().zip(&game.tower.hands) {
                fill(to, hand.iter().map(|&t| t as usize));
            }
        }
        step.ask = DECISIONS
            .iter()
            .position(|d| *d == question(game))
            .expect("a known question") as u8;
        for i in 0..game.n {
            (step.coins[i], step.debt[i]) = (game.players[i].coins as i16, game.players[i].debt as i16);
        }
        for i in game.acting() {
            step.asked |= 1 << i;
            if question(game) == "island" {
                step.offers[i] = islands(game.options(i), &mut step.offer[i]);
            }
        }
        step
    }

    /// Call this with the moves of each decision before they are played.
    pub fn note(&mut self, game: &Game, moves: &Moves) {
        let mut step = self.look(game);
        for (&i, action) in moves {
            step.code[i] = code(game, i, action);
            let Some(split) = action.payment else { continue };
            let ways = game.payment_options(i, action);
            let usual = match action.kind {
                _ if action.sail => ways.first().cloned(),
                Kind::Build => game.card_payment(i, &action.card, action.stage).map(|p| p.pay),
                _ => game.stage_payment(i, action.stage).map(|p| p.pay),
            };
            let chosen = ways.into_iter().find(|way| (way.left, way.right) == split);
            for (way, sign) in chosen
                .iter()
                .map(|way| (way, 1))
                .chain(usual.iter().map(|way| (way, -1)))
            {
                let paid = [
                    (i, -way.total),
                    (game.left(i), way.left),
                    (game.right(i), way.right),
                    (game.at(i, 2), way.far[0]),
                    (game.at(i, -2), way.far[1]),
                ];
                paid.iter()
                    .for_each(|&(to, coins)| step.extra[to] += (sign * coins) as i16);
            }
        }
        self.steps.push(step);
    }

    /// Every decision so far.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Everything that chance has decided so far.
    pub fn setup(&self, game: &Game) -> Setup {
        let mut known = self.known.clone();
        for (to, deck) in known.deck.iter_mut().zip(&game.decks) {
            known.hands = (deck.len() / game.n) as u8;
            fill(to, deck.iter().map(|name| lists().cards[name]));
        }
        known
    }

    /// What the Master plays. None if the copy is not the same as the table. In 4,000 games with random moves that
    /// happened once: a city could just pay for its card while somebody chose not to buy there.
    pub fn choose(&self, game: &Game, seat: usize) -> Option<Action> {
        let mut now = self.clone();
        let last = now.look(game);
        now.steps.push(last);
        let mut best = Code::default();
        let seed = (now.steps.len() * SEATS + seat) as u64;
        // SAFETY: the types are the same as in C, every list has the length given here, and the C side only writes `best`.
        let found = unsafe {
            site_search(
                network(Champion::of(game)).0,
                &now.setup(game),
                now.dealt,
                game.decks.len() as c_int,
                now.steps.as_ptr(),
                now.steps.len() as c_int,
                seat as c_int,
                GAMES,
                seed,
                &mut best,
            )
        };
        let moves = legal_moves(game, seat, game.options(seat)).0;
        let wanted = Move {
            kind: best.kind as usize,
            card: best.card as i32,
            option: best.option as usize,
            flags: best.flags as usize,
        };
        let same = found as usize == moves.len();
        moves.into_iter().find(|(m, ..)| same && *m == wanted).map(|m| m.1)
    }
}
