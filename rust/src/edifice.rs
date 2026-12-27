//! The Edifice expansion: one shared project per Age.
//!
//! Whoever builds a Wonder stage may also pay to join the project, once per Age, and takes a pawn. The last pawn
//! completes it and rewards everyone with a pawn. A project that is open at the end of its Age fails, and the
//! players without a pawn lose something.

use crate::cards::{Color, Edifice, Penalty};
use crate::game::{named, remove_token, Cause, Decision, Game, Hand, Moves, Step};
use std::sync::Arc;

/// Pawns on each project, by the number of players.
pub const PAWNS: [usize; 8] = [0, 0, 2, 2, 3, 3, 4, 5];
/// The points lost when a penalty cannot be paid, by Age.
const DEBT: [i32; 4] = [0, 2, 3, 5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Failed,
    Open,
    Built,
}

impl State {
    pub fn name(self) -> &'static str {
        ["failed", "open", "built"][self as usize]
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub edifice: Arc<Edifice>,
    /// Still on the card.
    pub pawns: usize,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lost {
    Card(String),
    Coins(i32),
    Tokens(Vec<i32>),
    Debt(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Built {
        age: u8,
        name: String,
        seats: Vec<usize>,
    },
    Failed {
        age: u8,
        name: String,
        penalties: Vec<(usize, Lost)>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Projects {
    pub all: Vec<Project>,
    pub events: Vec<Event>,
}

impl Game {
    pub(crate) fn choose_projects(&mut self) {
        let content = self.content.clone();
        if content.edifices.is_empty() {
            return;
        }
        for age in 1..=3 {
            let these: Vec<_> = content.edifices.iter().filter(|e| e.age == age).collect();
            let edifice = (*self.rng.choice(&these)).clone();
            self.projects.all.push(Project {
                edifice,
                pawns: PAWNS[self.n],
                state: State::Open,
            });
        }
    }

    pub fn project(&self, age: u8) -> Option<&Project> {
        self.projects.all.iter().find(|p| p.edifice.age == age)
    }

    fn project_mut(&mut self) -> Option<&mut Project> {
        let age = self.age;
        self.projects.all.iter_mut().find(|p| p.edifice.age == age)
    }

    /// What it costs a seat to join this Age's project. None if it cannot.
    pub fn join_cost(&self, i: usize) -> Option<i32> {
        let project = self.project(self.age)?;
        let open = project.state == State::Open && project.pawns > 0 && !self.players[i].joined[self.age as usize];
        open.then_some(project.edifice.cost)
    }

    pub(crate) fn join(&mut self, i: usize) {
        let project = self.project_mut().expect("a project");
        project.pawns = project.pawns.saturating_sub(1); // the box has pawns for players who join on the same turn
        let cost = project.edifice.cost;
        self.players[i].coins -= cost;
        self.players[i].joined[self.age as usize] = true;
        self.take_pawn(i, self.age);
    }

    pub(crate) fn take_pawn(&mut self, i: usize, age: u8) {
        self.players[i].pawns[age as usize] += 1;
        let built = self
            .project(age)
            .filter(|p| p.state == State::Built)
            .map(|p| p.edifice.clone());
        if let Some(edifice) = built {
            self.reward(i, &edifice);
        }
    }

    fn reward(&mut self, i: usize, edifice: &Arc<Edifice>) {
        self.players[i].edifices.push(edifice.clone());
        self.activate(i, &edifice.effects, None, Cause::card(i, &edifice.name));
    }

    pub(crate) fn finish_projects(&mut self) {
        for k in 0..self.projects.all.len() {
            let project = &mut self.projects.all[k];
            if project.state != State::Open || project.pawns > 0 {
                continue;
            }
            project.state = State::Built;
            let edifice = project.edifice.clone();
            let pawns = |i: usize| self.players[i].pawns[edifice.age as usize];
            let seats: Vec<usize> = (0..self.n).flat_map(|i| std::iter::repeat_n(i, pawns(i))).collect();
            let (age, name) = (edifice.age, edifice.name.clone());
            self.projects.events.push(Event::Built {
                age,
                name,
                seats: seats.clone(),
            });
            for i in seats {
                self.reward(i, &edifice);
            }
        }
    }

    /// The end of an Age, before the military conflicts: a project that is not complete fails.
    pub(crate) fn end_project(&mut self) {
        let age = self.age;
        let Some(project) = self.project_mut().filter(|p| p.state == State::Open) else {
            return;
        };
        project.state = State::Failed;
        let edifice = project.edifice.clone();
        let (mut penalties, mut choices) = (vec![], vec![]);
        for i in 0..self.n {
            if self.players[i].pawns[age as usize] > 0 {
                continue;
            }
            let mut options = self.penalty_options(i, &edifice.penalty);
            match options.len() {
                0 => {
                    self.players[i].edifice_debt.push(DEBT[age as usize]);
                    penalties.push((i, Lost::Debt(DEBT[age as usize])));
                }
                1 => penalties.push((i, self.suffer(i, &edifice.penalty, &options.remove(0).name))),
                _ => choices.push((i, options)),
            }
        }
        self.projects.events.push(Event::Failed {
            age,
            name: edifice.name.clone(),
            penalties,
        });
        if choices.is_empty() {
            self.decision = Decision::Play;
        } else {
            self.asks(Decision::Penalty, choices, Step::Penalized);
        }
    }

    pub(crate) fn suffer_penalties(&mut self, moves: Moves) {
        let penalty = self.project(self.age).expect("a project").edifice.penalty.clone();
        for (i, action) in moves {
            self.suffer(i, &penalty, &action.card.name);
        }
        self.decision = Decision::Play;
    }

    /// The ways in which a player can pay a penalty in full.
    fn penalty_options(&self, i: usize, penalty: &Penalty) -> Hand {
        let player = &self.players[i];
        if let Some(color) = penalty.color {
            return player.cards.iter().filter(|c| c.color == color).cloned().collect();
        }
        if penalty.coins > 0 {
            let paid = (player.coins >= penalty.coins).then(|| named(&penalty.coins.to_string(), Color::Black));
            return paid.into_iter().collect();
        }
        let mut won: Vec<i32> = player.tokens.iter().copied().filter(|&t| t > 0).collect();
        won.sort();
        let names = combinations(&won, penalty.tokens).into_iter();
        let name = |pick: Vec<i32>| pick.iter().map(i32::to_string).collect::<Vec<_>>().join("+");
        names.map(|pick| named(&name(pick), Color::Red)).collect()
    }

    fn suffer(&mut self, i: usize, penalty: &Penalty, choice: &str) -> Lost {
        let player = &mut self.players[i];
        if penalty.color.is_some() {
            let card = player.remove_card(choice).expect("a card of the city");
            self.discard_pile.push(card);
            return Lost::Card(choice.into());
        }
        if penalty.coins > 0 {
            player.coins -= penalty.coins;
            return Lost::Coins(penalty.coins);
        }
        let tokens: Vec<i32> = choice.split('+').map(|v| v.parse().expect("a token")).collect();
        tokens.iter().for_each(|&value| remove_token(&mut player.tokens, value));
        Lost::Tokens(tokens)
    }
}

/// Every different pick of `count` items, in the order of their places.
pub fn combinations<T: Copy + PartialEq>(items: &[T], count: usize) -> Vec<Vec<T>> {
    fn pick<T: Copy + PartialEq>(rest: &[T], count: usize, taken: &mut Vec<T>, found: &mut Vec<Vec<T>>) {
        if count == 0 {
            if !found.contains(taken) {
                found.push(taken.clone());
            }
            return;
        }
        for k in 0..(rest.len() + 1).saturating_sub(count) {
            taken.push(rest[k]);
            pick(&rest[k + 1..], count - 1, taken, found);
            taken.pop();
        }
    }
    let mut found = vec![];
    pick(items, count, &mut vec![], &mut found);
    found
}
