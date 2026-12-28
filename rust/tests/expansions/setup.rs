//! Turns that a test sets up by hand, and whole games at a table.

use crate::common::board::asked;
use serde_json::{json, Map, Value};
use seven_wonders::cards::{Card, Effect, Power, Stage};
use seven_wonders::game::{Action, Decision, Game, Kind, Moves};
use seven_wonders::offers::Offer;
use seven_wonders::table::Table;
use std::sync::Arc;

pub fn names(cards: &[Arc<Card>]) -> Vec<&str> {
    cards.iter().map(|c| c.name.as_str()).collect()
}

/// Begin this turn of an Age with cards that no test looks at. Turn 5 is the last one.
pub fn begin(game: &mut Game, age: u8, turn: usize) {
    let of_age = game.content.cards.iter().filter(|c| c.age == Some(age));
    let hand: Vec<_> = of_age.take(7 - turn).cloned().collect();
    game.go_to_turn(age, turn, vec![hand; game.n]);
}

/// The last turn of an Age and what comes after it. Seats without a move sell a card.
pub fn end_age(game: &mut Game, age: u8, moves: &[(usize, Action)]) {
    begin(game, age, 5);
    let mut hands = game.hands.clone();
    for (seat, action) in moves {
        hands[*seat][0] = action.card.clone();
    }
    game.go_to_turn(age, 5, hands);
    let mut all: Moves = (0..game.n)
        .map(|i| (i, Action::new(Kind::Discard, &game.hands[i][1])))
        .collect();
    all.extend(moves.iter().cloned());
    game.step(all).expect("legal moves");
}

/// A question and what each asked seat could answer.
pub type Asked = (String, Vec<(usize, Vec<String>)>);

/// Answer every question before the next turn, by name and in order. When no answers are left, each seat takes its first option.
pub fn settle(game: &mut Game, answers: &[&str]) -> Vec<Asked> {
    let (mut answers, mut questions) = (answers.iter(), vec![]);
    while let Some(kind) = game.ask.as_ref().map(|ask| ask.kind).filter(|kind| !kind.is_turn()) {
        let question = if kind == Decision::Choice {
            game.question
        } else {
            kind.name()
        };
        questions.push((question.to_string(), asked(game)));
        let mut pick = |i: usize| {
            let mut legal = game.legal_actions(i, game.options(i)).into_iter();
            let found = match answers.next() {
                Some(name) => legal.find(|a| a.card.name == *name),
                None => legal.next(),
            };
            (i, found.expect("an option"))
        };
        let moves = game.acting().into_iter().map(&mut pick).collect();
        game.step(moves).expect("a legal answer");
    }
    questions
}

/// A stage that costs nothing, so that a test decides who can build.
pub fn free_stage(effects: &[Effect]) -> Arc<Stage> {
    Arc::new(Stage {
        cost: Default::default(),
        effects: effects.to_vec(),
        copy: None,
        choices: vec![],
    })
}

pub fn point() -> Effect {
    Effect {
        power: Power::VictoryPoints { points: 1 },
        description: None,
    }
}

/// A room that plays. Every seat is a person with a random Wonder. The base game is always in it.
pub fn room(seed: u64, seats: usize, expansions: &[&str]) -> Value {
    let player = |i: usize| json!({ "name": i.to_string(), "wonder": "", "side": "A", "bot": false });
    let expansions = [&["base"], expansions].concat();
    json!({
        "seed": seed, "rules_revision": 7, "log": [], "pending": {}, "phase": "playing", "expansions": expansions,
        "players": (0..seats).map(player).collect::<Vec<_>>(),
    })
}

pub fn open(room: &Value) -> Table {
    Table::open(&serde_json::from_value(room.clone()).expect("a room")).expect("a game")
}

pub fn view(table: &Table, seat: usize) -> Value {
    table.view(seat, &Map::new())
}

/// A room and its table.
pub struct Match {
    pub room: Value,
    pub table: Table,
}

impl Match {
    pub fn new(room: Value) -> Match {
        let table = open(&room);
        Match { room, table }
    }

    pub fn view(&self, seat: usize) -> Value {
        view(&self.table, seat)
    }

    pub fn decision(&self) -> Option<Decision> {
        self.table.game.ask.as_ref().map(|ask| ask.kind)
    }

    /// One decision. `pick` says which of its offers each person takes. The bots choose for themselves.
    pub fn turn(&mut self, mut pick: impl FnMut(usize, &[Offer]) -> usize) {
        for i in self.table.game.acting() {
            if self.room["players"][i]["bot"] == false {
                self.room["pending"][i.to_string()] = json!(pick(i, &self.table.game.offers(i)));
            }
        }
        self.table.resolve(&mut self.room).expect("legal moves");
    }

    /// Everyone takes the first offer until this decision.
    pub fn go_to(&mut self, decision: Decision) {
        while self.decision() != Some(decision) {
            assert!(!self.table.game.done(), "the game never asks for {}", decision.name());
            self.turn(|_, _| 0);
        }
    }

    pub fn last_event(&self) -> &Value {
        self.table.journal.last().expect("a step")
    }
}

/// The place of the first offer like this.
pub fn first(offers: &[Offer], like: impl Fn(&Offer) -> bool) -> usize {
    offers.iter().position(like).expect("such an offer")
}
