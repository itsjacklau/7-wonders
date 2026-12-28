//! A game as a room saves it: its settings, the seed and every move. That is enough to build it again.

use crate::cards::{Color, Content};
use crate::game::{Action, Game, Kind, Moves};
use crate::rng::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Leaders of the expert set, those that come with Cities, and promos that games before revision 5 did not have.
pub const EXPERT: [&str; 15] = [
    "Hatshepsut",
    "Tomyris",
    "Aganice",
    "Enheduanna",
    "Gorgo",
    "Cynisca",
    "Agrippina",
    "Nitocris",
    "Berenice",
    "Telesilla",
    "Cornelia",
    "Theano",
    "Eurypyle",
    "Phryne",
    "Makeda",
];
pub const BONUS: [&str; 6] = ["Darius", "Diocletian", "Caligula", "Octavia", "Aspasia", "Arsinoe"];
const LATER_PROMOS: [&str; 6] = [
    "Courtesans Guild",
    "Societas Pictorium",
    "Stevie",
    "Esteban",
    "Wil",
    "Nimrod",
];

#[derive(Clone, Debug, Deserialize)]
pub struct Seat {
    pub name: String,
    /// Empty is a random one.
    pub wonder: String,
    pub side: String,
    #[serde(default)]
    pub bot: bool,
    /// The level of the bot that plays here, or that covers for a person who is away.
    #[serde(default = "hard")]
    pub strategy: String,
}

fn hard() -> String {
    "adaptive".into()
}

/// One saved decision.
#[derive(Clone, Debug, Deserialize)]
pub struct Logged {
    pub decision: String,
    /// By seat: the kind, the card and the choices that came with it.
    pub moves: BTreeMap<String, Vec<Value>>,
}

/// The rules of a new game. A saved one keeps the revision that it started with.
pub const REVISION: u8 = 8;

#[derive(Clone, Debug, Deserialize)]
pub struct Room {
    pub seed: u128,
    pub expansions: Vec<String>,
    pub players: Vec<Seat>,
    #[serde(default)]
    pub log: Vec<Logged>,
    pub rules_revision: Option<u8>,
    #[serde(default)]
    pub teams: bool,
    #[serde(default)]
    pub variants: Vec<String>,
    #[serde(default = "yes")]
    pub expert: bool,
    #[serde(default = "yes")]
    pub bonus: bool,
    /// Extra coins of the first seat, in games of the former campaign.
    #[serde(default)]
    pub purse: i32,
    /// By step: the seats whose time ran out, and those that a bot covered.
    #[serde(default)]
    pub timeouts: BTreeMap<String, Vec<usize>>,
    #[serde(default)]
    pub covered: BTreeMap<String, Vec<usize>>,
}

fn yes() -> bool {
    true
}

impl Room {
    /// The rules that the game started with. The oldest saves do not say.
    pub fn revision(&self) -> u8 {
        self.rules_revision.unwrap_or(if self.log.is_empty() { 7 } else { 1 })
    }

    /// Deal the game again and play every saved move.
    pub fn game(&self) -> Result<Game, String> {
        let mut game = self.deal().0;
        for (k, step) in self.log.iter().enumerate() {
            let moves = read_moves(&game, step).map_err(|e| format!("step {k}: {e}"))?;
            game.step(moves).map_err(|e| format!("step {k}: {e}"))?;
        }
        Ok(game)
    }

    /// The game before the first move, and the random numbers of the bot in each seat.
    pub(crate) fn deal(&self) -> (Game, Vec<Rng>) {
        let revision = self.revision();
        let mut expansions = vec!["base"];
        for name in &self.expansions {
            if !expansions.contains(&name.as_str()) {
                expansions.push(name);
            }
        }
        let mut content = Content::load(&expansions);
        content.early_shipyards = revision < 6;
        if revision < 7 {
            content.restore("before_revision_7");
        }
        content.cards.retain(|c| {
            let of = |names: &[&str]| names.contains(&c.name.as_str());
            (self.expert || !of(&EXPERT)) && (self.bonus || !of(&BONUS)) && (revision >= 5 || !of(&LATER_PROMOS))
        });
        // The order of these draws is part of every saved game.
        let mut rng = Rng::new(self.seed);
        let old_pool = revision < 4 && !expansions.contains(&"wonderpack");
        let mut pool: Vec<&str> = vec![];
        for wonder in &content.wonders {
            let name = wonder.name.as_str();
            let taken = self.players.iter().any(|p| p.wonder == name);
            if !pool.contains(&name) && !taken && !(old_pool && name == "Abu Simbel") {
                pool.push(name);
            }
        }
        rng.shuffle(&mut pool);
        let mut setups = vec![];
        for seat in &self.players {
            let wonder = if seat.wonder.is_empty() {
                pool.pop().expect("a Wonder").into()
            } else {
                seat.wonder.clone()
            };
            setups.push((seat.name.clone(), wonder, seat.side.clone()));
        }
        let bot = |i: usize| {
            // Seat 0 draws no number. Saved games were dealt that way.
            if i == 0 {
                Rng::new(self.seed)
            } else {
                Rng::from_fraction(rng.fraction())
            }
        };
        let bots = (0..self.players.len()).map(bot).collect();
        // Games before revision 8 have one of two billion deals. Someone who knows their own hand could try them all.
        let seed = if revision < 8 {
            rng.below(1 << 31) as u128
        } else {
            u128::from(rng.bits(64)) | u128::from(rng.bits(64)) << 64
        };
        let mut game = Game::new(&setups, &expansions, Arc::new(content), seed);
        game.set_revision(revision);
        game.teams = self.teams;
        game.set_variants(&self.variants.iter().map(String::as_str).collect::<Vec<_>>(), self.seed);
        game.players[0].coins += self.purse;
        (game, bots)
    }
}

pub(crate) fn read_moves(game: &Game, step: &Logged) -> Result<Moves, String> {
    let ask = game.ask.as_ref().ok_or("the game is over")?;
    if ask.kind.name() != step.decision {
        return Err(format!(
            "the game asks for {} and not {}",
            ask.kind.name(),
            step.decision
        ));
    }
    let mut moves = Moves::new();
    for (seat, saved) in &step.moves {
        let seat: usize = seat.parse().map_err(|_| "not a seat")?;
        let action = read_move(game, seat, saved).ok_or_else(|| format!("seat {seat} cannot play {saved:?}"))?;
        moves.insert(seat, action);
    }
    Ok(moves)
}

/// How a move is saved. `read_move` reads it.
pub(crate) fn write_move(action: &Action) -> Value {
    let mut saved = vec![json!(action.kind.name()), json!(action.card.name)];
    if action.payment.is_some() || action.stage.is_some() {
        let (left, right) = action.payment.unzip();
        saved.extend([json!(left), json!(right)]);
    }
    saved.extend(action.stage.map(|stage| json!(stage)));
    if action.join {
        saved.resize(5, Value::Null);
        saved.push(json!("join"));
    }
    saved.extend(action.sail.then(|| json!("sail")));
    saved.extend(action.freeze.then(|| json!("freeze")));
    Value::Array(saved)
}

/// A saved move: the kind and the card, then the coins to the left and right neighbor, the stage or the tile,
/// `join`, `sail` and `freeze`.
fn read_move(game: &Game, seat: usize, saved: &[Value]) -> Option<Action> {
    let mut saved = saved.to_vec();
    let mut ends_with = |word: &str| {
        let is = saved.last().is_some_and(|v| v == word) && saved.len() > 2;
        if is {
            saved.pop();
        }
        is
    };
    let (freeze, sail, join) = (ends_with("freeze"), ends_with("sail"), ends_with("join"));
    let number = |k: usize| saved.get(k).and_then(Value::as_i64);
    let kind = Kind::ALL.into_iter().find(|k| saved[0] == k.name())?;
    let hand = game.options(seat);
    let card = match kind {
        Kind::Skip => crate::game::named(saved[1].as_str()?, Color::White),
        _ => hand.iter().find(|c| saved[1] == c.name)?.clone(),
    };
    Some(Action {
        kind,
        card,
        payment: number(2)
            .zip(number(3))
            .map(|(left, right)| (left as i32, right as i32)),
        stage: number(4).map(|n| n as usize),
        join,
        sail,
        freeze,
    })
}
