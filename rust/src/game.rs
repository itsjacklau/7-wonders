//! One game, from the deal to the last score.
//!
//! The game stops at every decision. [`Game::ask`] says who must choose from what, and [`Game::step`] plays the
//! answers and goes on to the next one. What is still to come waits in `steps`, so a game can be copied at any time.
//!
//! Seats are in clockwise order: the left neighbor of seat `i` is `i + 1` and the right one is `i - 1`.

use crate::armada::Fleets;
use crate::babel::Tower;
use crate::cards::{deal_hands, Card, Color, Content, Cost, Effect, Power, Scope};
use crate::edifice::Projects;
use crate::player::{take, Built, Player};
use crate::rng::Rng;
use crate::trade::Payment;
use crate::variants::Variants;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Hand = Vec<Arc<Card>>;
pub type Moves = BTreeMap<usize, Action>;

/// Why the game asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Decision {
    /// Everyone plays a card from the hand.
    Play,
    /// Babylon also plays the last card of an Age.
    LastCard,
    /// Keep one Leader of the hand that goes around.
    Draft,
    /// Play one Leader before an Age.
    Recruit,
    /// Rome: one more Leader, or none.
    LeaderBuild,
    /// Courtesans Guild.
    CopyLeader,
    /// Abu Simbel.
    EntombLeader,
    /// Halicarnassus: a card from the discard pile, or none.
    DiscardBuild,
    /// How many coins to pay. The rest becomes debt.
    Loss,
    /// Which victory token to give back.
    Victory,
    /// Edifice: what to lose when a project fails.
    Penalty,
    /// Babel: keep one tile of the hand that goes around.
    Tile,
    /// One of a few named answers. `Game::question` says to what.
    Choice,
}

impl Decision {
    pub fn name(self) -> &'static str {
        match self {
            Decision::Play => "play",
            Decision::LastCard => "last_card",
            Decision::Draft => "draft",
            Decision::Recruit => "recruit",
            Decision::LeaderBuild => "leader_build",
            Decision::CopyLeader => "copy_leader",
            Decision::EntombLeader => "entomb_leader",
            Decision::DiscardBuild => "discard_build",
            Decision::Loss => "loss",
            Decision::Victory => "victory",
            Decision::Penalty => "penalty",
            Decision::Tile => "tile",
            Decision::Choice => "choice",
        }
    }

    /// The decisions in which a card is played, and not only picked.
    pub fn is_turn(self) -> bool {
        matches!(self, Decision::Play | Decision::LastCard | Decision::Recruit)
    }

    /// The decisions that can put a card in the city, with its price.
    pub(crate) fn builds(self) -> bool {
        self.is_turn() || matches!(self, Decision::DiscardBuild | Decision::LeaderBuild)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Build,
    Wonder,
    Discard,
    Skip,
    Tower,
    Free,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Build,
        Kind::Wonder,
        Kind::Discard,
        Kind::Skip,
        Kind::Tower,
        Kind::Free,
    ];

    pub fn name(self) -> &'static str {
        ["build", "wonder", "discard", "skip", "tower", "free"][self as usize]
    }
}

#[derive(Clone, Debug)]
pub struct Action {
    pub kind: Kind,
    pub card: Arc<Card>,
    /// The coins to the left and the right neighbor. None pays the cheapest way.
    pub payment: Option<(i32, i32)>,
    /// Which of the stages that can be built, or which tile to lay. None builds the first that can be paid.
    pub stage: Option<usize>,
    /// Edifice: join the project of this Age.
    pub join: bool,
    /// Armada: move the fleet too.
    pub sail: bool,
    /// Esteban: nobody passes the hand after this turn.
    pub freeze: bool,
}

impl Action {
    pub fn new(kind: Kind, card: &Arc<Card>) -> Action {
        Action {
            kind,
            card: card.clone(),
            payment: None,
            stage: None,
            join: false,
            sail: false,
            freeze: false,
        }
    }

    pub fn staged(&self, stage: usize) -> Action {
        Action {
            stage: Some(stage),
            ..self.clone()
        }
    }

    pub fn joining(&self) -> Action {
        Action {
            join: true,
            ..self.clone()
        }
    }

    pub fn sailing(&self) -> Action {
        Action {
            sail: true,
            ..self.clone()
        }
    }

    pub fn paying(&self, left: i32, right: i32) -> Action {
        Action {
            payment: Some((left, right)),
            ..self.clone()
        }
    }
}

/// A question to some seats. Each picks one of its cards. Answers that are not cards look like cards too.
#[derive(Clone, Debug)]
pub struct Ask {
    pub kind: Decision,
    pub options: Vec<(usize, Hand)>,
    then: Step,
}

impl Ask {
    pub fn of(&self, seat: usize) -> Option<&Hand> {
        self.options.iter().find(|(i, _)| *i == seat).map(|(_, hand)| hand)
    }
}

/// Why somebody loses coins.
#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub seat: usize,
    pub source: Source,
    /// The commercial level that decided how much.
    pub level: Option<i32>,
    pub coins: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Card(String),
    /// The place on the board, from 1.
    Stage(usize),
    Tax {
        others: Vec<usize>,
        tax: i32,
    },
}

impl Cause {
    pub fn card(seat: usize, name: &str) -> Cause {
        Cause {
            seat,
            source: Source::Card(name.into()),
            level: None,
            coins: 0,
        }
    }
}

/// The military conflict at the end of an Age, for the record.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub age: u8,
    pub tokens: Vec<Vec<i32>>,
    pub active: Vec<usize>,
    pub shields: Vec<i32>,
    pub win: i32,
    pub lose: i32,
    /// Who hands defeats on to the winner.
    pub passed: Vec<usize>,
    pub boardings: Vec<(usize, usize)>,
    pub fronts: Vec<(usize, usize, i32)>,
}

/// What a card or a stage costs its builder.
#[derive(Clone, Debug)]
pub struct Price {
    /// The place on the board and the pick there, for a Wonder stage.
    pub stage: Option<(usize, usize)>,
    pub bank: i32,
    pub pay: Payment,
}

/// What comes next. The variants that end in an answer are waited for with [`Ask`].
#[derive(Clone, Debug)]
pub enum Step {
    Start,
    Draft(usize),
    Drafted(usize),
    Shipyards,
    DealTiles,
    Tiles,
    TilesKept,
    Age(u8),
    Recruit,
    Recruited,
    AfterRecruit,
    Deal,
    Turn(usize),
    Played(usize),
    AfterTurn(usize),
    LastPlayed,
    Leftovers,
    Pass(usize),
    EndAge,
    Projects,
    Penalized,
    War,
    WarAnswered,
    Conflict,
    Naval,
    NavalAnswered,
    EndTurn,
    MoreToSettle,
    Settle,
    TokenChosen,
    Losses,
    LossPaid,
    Flush,
    Fleets,
    FleetAsk(Vec<Chosen>),
    FleetMoved(Vec<Chosen>),
    Explore {
        level: u8,
        explorers: Vec<(u8, usize)>,
    },
    Explored {
        level: u8,
        explorers: Vec<(u8, usize)>,
        offers: Vec<(usize, Hand)>,
    },
    Powers,
    DiscardBuilds {
        progress: bool,
    },
    DiscardBuilt {
        seat: usize,
        progress: bool,
    },
    SeatPowers {
        seat: usize,
        part: Part,
        progress: bool,
    },
    Entombed(usize),
    Copied(usize),
    CashStage {
        seat: usize,
        card: Arc<Card>,
    },
    CashAnswered {
        seat: usize,
        card: Arc<Card>,
    },
    Given {
        seat: usize,
        givers: Vec<usize>,
    },
    Taken {
        seat: usize,
        givers: Vec<usize>,
        given: Hand,
    },
    TakenStage {
        action: Action,
        givers: Vec<usize>,
        given: Hand,
    },
    Redraw {
        givers: Vec<usize>,
        given: Hand,
    },
    ExtraLeader {
        seat: usize,
        progress: bool,
    },
}

/// The fleets that a seat picks for its free moves.
#[derive(Clone, Debug)]
pub struct Chosen {
    pub seat: usize,
    pub count: usize,
    pub moved: Vec<usize>,
}

/// The powers of a seat, in the order in which they are settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Entomb,
    Copy,
    Swap,
    Recruit,
}

/// Where a build from the discard pile comes from decides its order (Wonder Pack FAQ).
/// The stages of a board use their own order: Halicarnassus is 0 and the Great Wall 1.
const COPIED_STAGE: i32 = 2;
const CARD: i32 = 3;
const COPIED_LEADER: i32 = 4;

pub const NO_LEADER: &str = "No extra Leader";
pub const NO_DISCARD: &str = "No discarded card";

#[derive(Clone)]
pub struct Game {
    pub players: Vec<Player>,
    pub n: usize,
    pub expansions: Vec<String>,
    pub content: Arc<Content>,
    pub rng: Rng,
    /// The rules that a saved game started with. 7 is the newest.
    pub revision: u8,
    /// Seats 0 and 1, 2 and 3, 4 and 5 play as partners.
    pub teams: bool,
    pub age: u8,
    pub turn: usize,
    pub last_turn: usize,
    pub finished: bool,
    pub decision: Decision,
    pub question: &'static str,
    pub hands: Vec<Hand>,
    kept: Vec<Hand>,
    pub discard_pile: Hand,
    /// Leaders that nobody was dealt. They are drawn from the end.
    pub leader_box: Hand,
    /// Esteban: the hands stay where they are after this turn.
    pub frozen_passing: bool,
    /// Coins that seats must pay or take as debt, and what for.
    pub losses: Vec<(usize, i32)>,
    pub loss_causes: Vec<Vec<Cause>>,
    pub token_choices: Vec<(usize, Vec<i32>)>,
    telesilla: Option<usize>,
    /// Coins from one seat to another.
    pub transfers: Vec<(usize, usize, i32)>,
    pub conflicts: Vec<Conflict>,
    /// Powers that had nothing to choose from.
    pub unused_powers: Vec<(usize, &'static str)>,
    /// Effects on other cities, until everybody has played.
    pending: Vec<(usize, Power, Cause)>,
    /// Coins for builds, until everybody has played. None pays at once.
    payouts: Option<Vec<(usize, Power)>>,
    pub projects: Projects,
    pub tower: Tower,
    pub fleets: Fleets,
    pub variants: Variants,
    /// The names of the cards of each Age so far, in the order of the deal.
    pub decks: Vec<Vec<String>>,
    steps: Vec<Step>,
    pub ask: Option<Ask>,
}

impl Game {
    /// Deal a game and stop at the first decision. Each setup is a name, a Wonder and its side.
    pub fn new(setups: &[(String, String, String)], expansions: &[&str], content: Arc<Content>, seed: u128) -> Game {
        let coins = if expansions.contains(&"leaders") { 6 } else { 3 };
        let wonder = |name: &str, side: &str| content.wonder(name, side).expect("a known Wonder").clone();
        let mut players: Vec<Player> = setups
            .iter()
            .map(|(name, w, side)| Player::new(name, wonder(w, side), coins))
            .collect();
        let n = players.len();
        for i in 0..n {
            let (left, right) = (
                players[(i + 1) % n].wonder.clone(),
                players[(i + n - 1) % n].wonder.clone(),
            );
            players[i].resolve_slots(&left, &right);
        }
        let mut game = Game {
            players,
            n,
            expansions: expansions.iter().map(|&e| e.into()).collect(),
            content,
            rng: Rng::new(seed),
            revision: crate::room::REVISION,
            teams: false,
            age: 0,
            turn: 0,
            last_turn: 5,
            finished: false,
            decision: Decision::Play,
            question: "",
            hands: vec![],
            kept: vec![vec![]; n],
            discard_pile: vec![],
            leader_box: vec![],
            frozen_passing: false,
            losses: vec![],
            loss_causes: vec![vec![]; n],
            token_choices: vec![],
            telesilla: None,
            transfers: vec![],
            conflicts: vec![],
            unused_powers: vec![],
            pending: vec![],
            payouts: None,
            projects: Projects::default(),
            tower: Tower::default(),
            fleets: Fleets::default(),
            variants: Variants::default(),
            decks: vec![],
            steps: vec![Step::Start],
            ask: None,
        };
        game.run().expect("the deal is legal");
        game
    }

    /// Play the rules that a saved game started with.
    pub fn set_revision(&mut self, revision: u8) {
        self.revision = revision;
        self.players.iter_mut().for_each(|p| p.copies_by_name = revision >= 7);
    }

    pub fn has(&self, expansion: &str) -> bool {
        self.expansions.iter().any(|e| e == expansion)
    }

    pub fn left(&self, i: usize) -> usize {
        (i + 1) % self.n
    }

    pub fn right(&self, i: usize) -> usize {
        (i + self.n - 1) % self.n
    }

    pub fn at(&self, i: usize, offset: isize) -> usize {
        (i as isize + offset).rem_euclid(self.n as isize) as usize
    }

    /// The neighbors that a seat fights. In teams the one that is no partner counts twice.
    pub fn fronts(&self, i: usize) -> [usize; 2] {
        match (self.teams, i % 2) {
            (false, _) => [self.left(i), self.right(i)],
            (true, 1) => [self.left(i); 2],
            (true, _) => [self.right(i); 2],
        }
    }

    pub fn cities(&self, i: usize, scope: Scope) -> Vec<usize> {
        match scope {
            Scope::Own => vec![i],
            Scope::Neighbours => vec![self.left(i), self.right(i)],
            Scope::Both => vec![i, self.left(i), self.right(i)],
            Scope::Others => (0..self.n).filter(|&j| j != i).collect(),
        }
    }

    /// The seats that must choose now.
    pub fn acting(&self) -> Vec<usize> {
        self.ask
            .iter()
            .flat_map(|ask| ask.options.iter().map(|(i, _)| *i))
            .collect()
    }

    pub fn options(&self, seat: usize) -> &[Arc<Card>] {
        self.ask.as_ref().and_then(|ask| ask.of(seat)).map_or(&[], |hand| hand)
    }

    pub fn done(&self) -> bool {
        self.ask.is_none()
    }

    /// Play one action for each acting seat.
    pub fn step(&mut self, moves: Moves) -> Result<(), String> {
        let ask = self.ask.as_ref().ok_or("the game is over")?;
        let mut acting = self.acting();
        acting.sort();
        if !moves.keys().eq(&acting) {
            return Err(format!("expected moves for seats {acting:?}"));
        }
        for (&seat, action) in &moves {
            let hand = ask.of(seat).expect("an acting seat");
            let (kind, name) = (action.kind, &action.card.name);
            let legal = match kind {
                Kind::Tower => {
                    hand.iter().any(|c| c.name == *name) && action.stage.is_some_and(|t| self.can_lay(seat, t as u8))
                }
                _ => self
                    .legal_actions(seat, hand)
                    .iter()
                    .any(|a| a.kind == kind && a.card.name == *name),
            };
            if !legal {
                return Err(format!("seat {seat}: {} {name} is not legal", kind.name()));
            }
        }
        let ask = self.ask.take().expect("the question above");
        self.answered(ask.then, moves)?;
        self.run()
    }

    /// Go to a turn with these hands. A test can then look at one situation without the game before it.
    pub fn go_to_turn(&mut self, age: u8, turn: usize, hands: Vec<Hand>) {
        if self.has("armada") && self.players[0].shipyard.is_none() {
            self.deal_shipyards();
        }
        self.steps.clear();
        self.ask = None;
        self.age = age;
        self.last_turn = turn + hands[0].len() - 2;
        self.hands = hands;
        self.steps.push(Step::Turn(turn));
        self.run().expect("a turn");
    }

    fn run(&mut self) -> Result<(), String> {
        while self.ask.is_none() {
            let Some(step) = self.steps.pop() else { break };
            self.go(step)?;
        }
        Ok(())
    }

    /// Do these next, in this order.
    pub(crate) fn then<const N: usize>(&mut self, steps: [Step; N]) {
        self.steps.extend(steps.into_iter().rev());
    }

    pub(crate) fn asks(&mut self, kind: Decision, options: Vec<(usize, Hand)>, then: Step) {
        self.decision = kind;
        self.ask = Some(Ask { kind, options, then });
    }

    /// Ask for one of a few named answers.
    pub(crate) fn asks_name(&mut self, question: &'static str, options: Vec<(usize, Vec<String>)>, then: Step) {
        self.question = question;
        let named = |names: Vec<String>| names.iter().map(|name| named(name, Color::Yellow)).collect();
        let options = options.into_iter().map(|(i, names)| (i, named(names))).collect();
        self.asks(Decision::Choice, options, then);
    }

    fn go(&mut self, step: Step) -> Result<(), String> {
        match step {
            Step::Start => {
                self.choose_projects();
                if self.has("leaders") {
                    let (hands, rest) = self.content.deal_leaders(self.n, &mut self.rng);
                    self.leader_box = rest;
                    self.hands = hands;
                    self.then([Step::Draft(0)]);
                } else {
                    self.then([Step::Shipyards]);
                }
            }
            Step::Draft(round) => {
                self.turn = round;
                let options = self.hands.iter().cloned().enumerate().collect();
                self.asks(Decision::Draft, options, Step::Drafted(round));
            }
            Step::Shipyards => {
                self.deal_shipyards();
                self.then([if self.has("babel") {
                    Step::DealTiles
                } else {
                    Step::Age(1)
                }]);
            }
            Step::DealTiles => self.deal_tiles(),
            Step::Tiles => self.ask_tiles(),
            Step::Age(age) => {
                if age > self.variants.last_age {
                    self.finished = true;
                    self.steps.clear();
                    return Ok(());
                }
                self.age = age;
                self.then([Step::Recruit, Step::Deal, Step::Turn(0)]);
            }
            Step::Recruit => {
                if !self.has("leaders") {
                    return Ok(());
                }
                self.turn = 0;
                let hands = self.players.iter().map(|p| p.leaders_hand.clone()).enumerate();
                let seats: Vec<_> = hands.filter(|(_, hand)| !hand.is_empty()).collect();
                if seats.is_empty() {
                    self.decision = Decision::Play;
                } else {
                    self.asks(Decision::Recruit, seats, Step::Recruited);
                }
            }
            Step::AfterRecruit => {
                self.raise_tower();
                if self.age == 3 && self.revision >= 4 {
                    let rome = |p: &Player| p.wonder.name == "The Colosseum of Rome" && p.wonder.side == "B";
                    self.players
                        .iter_mut()
                        .filter(|p| !rome(p))
                        .for_each(|p| p.leaders_hand.clear());
                }
                self.decision = Decision::Play;
            }
            Step::Deal => {
                let deck = self.content.clone().deck(self.age, self.n, &mut self.rng, 2);
                self.decks.push(deck.iter().map(|c| c.name.clone()).collect());
                self.hands = deal_hands(&deck, self.n);
                self.players.iter_mut().for_each(|p| p.free_builds_used = 0);
                self.begin_decree();
                self.last_turn = self.hands[0].len() - 2;
            }
            Step::Turn(turn) => {
                self.turn = turn;
                let options = self.hands.iter().cloned().enumerate().collect();
                self.asks(Decision::Play, options, Step::Played(turn));
            }
            Step::AfterTurn(turn) => {
                self.then([Step::EndTurn, Step::Pass(turn)]);
                if turn == self.last_turn {
                    let playing = |i: &usize| !self.hands[*i].is_empty() && self.players[*i].plays_last_card();
                    let last: Vec<_> = (0..self.n)
                        .filter(playing)
                        .map(|i| (i, self.hands[i].clone()))
                        .collect();
                    self.then([Step::Leftovers]);
                    if !last.is_empty() {
                        self.asks(Decision::LastCard, last, Step::LastPlayed);
                    }
                }
            }
            Step::Leftovers => {
                for hand in &mut self.hands {
                    self.discard_pile.append(hand);
                }
            }
            Step::Pass(turn) => {
                self.raise_tower();
                if !self.frozen_passing {
                    self.pass(self.age != 2);
                }
                self.frozen_passing = false;
                self.then([if turn < self.last_turn {
                    Step::Turn(turn + 1)
                } else {
                    Step::EndAge
                }]);
            }
            Step::EndAge => {
                self.decision = Decision::Play;
                self.then([Step::Projects, Step::War, Step::Naval, Step::Age(self.age + 1)]);
            }
            Step::Projects => self.end_project(),
            Step::War => {
                let seats: Vec<usize> = (0..self.n)
                    .filter(|&i| self.players[i].chooses_war && self.players[i].has_war_choice())
                    .collect();
                self.players.iter_mut().for_each(|p| p.chooses_war = false);
                if seats.is_empty() {
                    self.then([Step::Conflict]);
                } else {
                    let answers = || vec!["none".to_string(), "twice".to_string()];
                    self.asks_name(
                        "war",
                        seats.into_iter().map(|i| (i, answers())).collect(),
                        Step::WarAnswered,
                    );
                }
            }
            Step::Conflict => self.resolve_conflict(),
            Step::Naval => self.start_naval(),
            Step::EndTurn => self.then([Step::Fleets, Step::Powers, Step::MoreToSettle]),
            Step::MoreToSettle => {
                if self.fleets_owed() {
                    self.then([Step::EndTurn]);
                } else {
                    self.take_tolls();
                }
            }
            Step::Settle => {
                self.then([Step::Losses]);
                if !self.token_choices.is_empty() {
                    let cards = |values: &Vec<i32>| values.iter().map(|v| named(&v.to_string(), Color::Red)).collect();
                    let options = self
                        .token_choices
                        .iter()
                        .map(|(i, values)| (*i, cards(values)))
                        .collect();
                    self.asks(Decision::Victory, options, Step::TokenChosen);
                }
            }
            Step::Losses => {
                let mut options = vec![];
                for &(i, owed) in &self.losses {
                    let most = owed.min(self.players[i].coins);
                    if most > 0 {
                        let cards = (0..=most)
                            .rev()
                            .map(|coins| named(&coins.to_string(), Color::Black))
                            .collect();
                        options.push((i, cards));
                    } else {
                        self.players[i].debt += owed;
                    }
                }
                if options.is_empty() {
                    self.clear_losses();
                } else {
                    self.asks(Decision::Loss, options, Step::LossPaid);
                }
            }
            Step::Flush => self.flush(),
            Step::Fleets => self.start_fleets(),
            Step::FleetAsk(chosen) => self.ask_fleets(chosen),
            Step::Explore { level, explorers } => self.explore(level, explorers),
            Step::Powers => self.then([Step::DiscardBuilds { progress: false }]),
            Step::DiscardBuilds { progress } => self.ask_discard_build(progress),
            Step::SeatPowers { seat, part, progress } => self.settle_power(seat, part, progress),
            Step::CashStage { seat, card } => {
                let affordable = (0..self.players[seat].stage_options().len())
                    .filter(|&k| self.cash_price(seat, Some(k)) <= self.players[seat].coins);
                let mut names: Vec<String> = affordable.map(|k| k.to_string()).collect();
                names.push("none".into());
                self.asks_name("stage", vec![(seat, names)], Step::CashAnswered { seat, card });
            }
            Step::Redraw { givers, mut given } => {
                for i in givers {
                    if let Some(card) = self.leader_box.pop() {
                        self.players[i].leaders_hand.push(card);
                    }
                }
                given.append(&mut self.leader_box); // under the pile, so nobody draws them back
                self.leader_box = given;
            }
            waiting => unreachable!("{waiting:?} needs an answer"),
        }
        Ok(())
    }

    fn answered(&mut self, step: Step, moves: Moves) -> Result<(), String> {
        let one = moves.values().next().cloned().expect("an answer");
        let name = one.card.name.clone();
        if self.decision == Decision::Choice {
            self.decision = Decision::Play;
        }
        match step {
            Step::Drafted(round) => {
                for (&i, action) in &moves {
                    let card = take(&mut self.hands[i], &action.card.name).expect("a card of the hand");
                    self.kept[i].push(card);
                }
                self.pass(self.revision < 4);
                if self.hands[0].is_empty() {
                    for (player, cards) in self.players.iter_mut().zip(std::mem::take(&mut self.kept)) {
                        player.leaders_hand = cards;
                    }
                    self.decision = Decision::Play;
                    self.then([Step::Shipyards]);
                } else {
                    self.then([Step::Draft(round + 1)]);
                }
            }
            Step::TilesKept => self.keep_tiles(moves),
            Step::Recruited => {
                for (&i, action) in &moves {
                    take(&mut self.players[i].leaders_hand, &action.card.name);
                }
                self.resolve(moves, false, false)?;
                self.then([Step::Settle, Step::EndTurn, Step::AfterRecruit]);
            }
            Step::Played(turn) => {
                self.resolve(moves, true, false)?;
                self.then([Step::Settle, Step::AfterTurn(turn)]);
            }
            Step::LastPlayed => {
                self.resolve(moves, true, false)?;
                self.then([Step::Settle]);
            }
            Step::Penalized => self.suffer_penalties(moves),
            Step::WarAnswered => {
                if moves.values().all(|m| m.card.name != "none") {
                    self.then([Step::Conflict, Step::Conflict]);
                }
            }
            Step::NavalAnswered => {
                let staying = moves
                    .iter()
                    .filter(|(_, m)| m.card.name == "stay")
                    .map(|(&i, _)| i)
                    .collect();
                self.fight_at_sea(staying);
            }
            Step::TokenChosen => {
                for (&i, action) in &moves {
                    remove_token(&mut self.players[i].tokens, action.card.name.parse().expect("a token"));
                }
                self.token_choices.clear();
            }
            Step::LossPaid => {
                for (&i, action) in &moves {
                    let paid: i32 = action.card.name.parse().expect("coins");
                    let owed = self.losses.iter().find(|(j, _)| *j == i).expect("a loss").1;
                    self.players[i].coins -= paid;
                    self.players[i].debt += owed - paid;
                }
                self.clear_losses();
            }
            Step::FleetMoved(chosen) => self.move_fleets(chosen, moves),
            Step::Explored {
                level,
                explorers,
                offers,
            } => self.settle_explorers(level, explorers, offers, moves),
            Step::DiscardBuilt { seat, progress } => {
                if one.kind == Kind::Skip {
                    self.players[seat].pending_discard_builds -= 1;
                    self.then([Step::DiscardBuilds { progress }]);
                } else {
                    self.resolve(moves, false, false)?;
                    self.then([Step::Settle, Step::DiscardBuilds { progress: true }]);
                }
            }
            Step::Entombed(seat) => {
                let player = &mut self.players[seat];
                let card = player.remove_card(&name).expect("a Leader of the city");
                player.entombed.push(card);
                self.then([Step::SeatPowers {
                    seat,
                    part: Part::Entomb,
                    progress: true,
                }]);
            }
            Step::Copied(seat) => {
                let card = one.card;
                self.players[seat].copied_leaders.push(card.clone());
                if self.revision >= 7 {
                    self.lead(seat, &card.name);
                }
                self.activate(
                    seat,
                    &card.effects,
                    Some(COPIED_LEADER),
                    Cause::card(seat, "Courtesans Guild"),
                );
                self.then([
                    Step::Flush,
                    Step::Settle,
                    Step::SeatPowers {
                        seat,
                        part: Part::Copy,
                        progress: true,
                    },
                ]);
                if card.pays_stage() {
                    let copies = |c: &&Arc<Card>| c.effects.iter().any(|e| matches!(e.power, Power::CopyLeader { .. }));
                    let card = self.players[seat]
                        .cards
                        .iter()
                        .find(copies)
                        .expect("the Courtesans Guild")
                        .clone();
                    self.then([Step::CashStage { seat, card }]);
                }
            }
            Step::CashAnswered { seat, card } => {
                if let Ok(option) = name.parse::<usize>() {
                    let stage = self.players[seat].stage_options()[option];
                    self.players[seat].coins -= self.cash_price(seat, Some(option));
                    self.build_stage(seat, stage, &card, &Payment::default());
                }
            }
            Step::Given { seat, givers } => {
                let mut given = vec![];
                for (&i, action) in &moves {
                    given.extend(take(&mut self.players[i].leaders_hand, &action.card.name));
                }
                let stages = !self.players[seat].stage_options().is_empty();
                let names: Vec<_> = given
                    .iter()
                    .filter(|c| stages || !c.pays_stage())
                    .map(|c| c.name.clone())
                    .collect();
                if names.is_empty() {
                    self.then([Step::Redraw { givers, given }]);
                } else {
                    self.asks_name("take", vec![(seat, names)], Step::Taken { seat, givers, given });
                }
            }
            Step::Taken {
                seat,
                givers,
                mut given,
            } => {
                let action = Action::new(Kind::Build, &take(&mut given, &name).expect("a given Leader"));
                let stages = self.players[seat].stage_options().len();
                if action.card.pays_stage() && stages > 1 {
                    let names = (0..stages).map(|k| k.to_string()).collect();
                    self.asks_name("stage", vec![(seat, names)], Step::TakenStage { action, givers, given });
                } else {
                    self.resolve(Moves::from([(seat, action)]), false, true)?;
                    self.then([Step::Settle, Step::Redraw { givers, given }]);
                }
            }
            Step::TakenStage { action, givers, given } => {
                let seat = *moves.keys().next().expect("an answer");
                let action = action.staged(name.parse().expect("a stage"));
                self.resolve(Moves::from([(seat, action)]), false, true)?;
                self.then([Step::Settle, Step::Redraw { givers, given }]);
            }
            Step::ExtraLeader { seat, progress } => {
                let next = |progress| Step::SeatPowers {
                    seat,
                    part: Part::Recruit,
                    progress,
                };
                if one.kind == Kind::Skip {
                    self.then([next(progress)]);
                } else {
                    take(&mut self.players[seat].leaders_hand, &name);
                    self.resolve(moves, false, false)?;
                    self.then([Step::Settle, next(true)]);
                }
            }
            other => unreachable!("{other:?} asks nothing"),
        }
        Ok(())
    }

    pub(crate) fn pass(&mut self, left: bool) {
        if left {
            self.hands.rotate_right(1);
        } else {
            self.hands.rotate_left(1);
        }
    }

    // -- the simultaneous moves of a turn

    /// Play the moves of a decision. The prices are fixed before anyone builds, and the coins for builds come
    /// after everyone has built. `free` builds without paying (Wil).
    fn resolve(&mut self, moves: Moves, from_hands: bool, free: bool) -> Result<(), String> {
        let unpaid = |i: usize, what: &str| format!("seat {i} cannot pay for {what}");
        for (&i, action) in &moves {
            if action.freeze {
                if !self.can_freeze(i) {
                    return Err(format!("seat {i} cannot freeze the hands"));
                }
                self.players[i].froze = true;
                self.frozen_passing = true;
            }
        }
        let mut prices: BTreeMap<usize, Price> = BTreeMap::new();
        for (&i, action) in &moves {
            let name = &action.card.name;
            if action.sail && action.kind != Kind::Discard {
                let (bank, ways) = self.sail_options(i, action);
                let pay = match action.payment {
                    None => ways.into_iter().next(),
                    Some(split) => ways.into_iter().find(|p| (p.left, p.right) == split),
                };
                let stage =
                    (action.kind == Kind::Wonder).then(|| self.players[i].stage_options()[action.stage.unwrap_or(0)]);
                prices.insert(
                    i,
                    Price {
                        stage,
                        bank,
                        pay: pay.ok_or_else(|| unpaid(i, name))?,
                    },
                );
            } else if matches!(action.kind, Kind::Build | Kind::Wonder) {
                let price = match action.kind {
                    _ if free => Some(Price {
                        stage: None,
                        bank: 0,
                        pay: Payment::default(),
                    }),
                    Kind::Build => self.card_payment(i, &action.card, action.stage),
                    _ => self.stage_payment(i, action.stage),
                };
                let mut price = price.ok_or_else(|| unpaid(i, name))?;
                if let Some(split) = action.payment {
                    let ways = self.payment_options(i, action);
                    price.pay = ways
                        .into_iter()
                        .find(|p| (p.left, p.right) == split)
                        .ok_or_else(|| unpaid(i, name))?;
                }
                if action.join && self.payment_options(i, action).is_empty() {
                    return Err(format!("seat {i} cannot join the project"));
                }
                prices.insert(i, price);
            }
        }
        self.payouts = Some(vec![]);
        for (&i, action) in &moves {
            if from_hands {
                take(&mut self.hands[i], &action.card.name);
            }
            let fleet = if action.sail { self.fleet_for(i, action) } else { None };
            self.play(i, action, prices.remove(&i))?;
            if let Some(track) = fleet {
                self.advance(i, track);
            }
        }
        for (i, power) in self.payouts.take().expect("the payouts of this turn") {
            self.gain(i, self.coins_on_build(i, &power));
        }
        self.finish_projects();
        self.flush();
        Ok(())
    }

    fn play(&mut self, i: usize, action: &Action, price: Option<Price>) -> Result<(), String> {
        let card = &action.card;
        match action.kind {
            Kind::Build => self.build_card(i, card, price.expect("a price"), action.stage),
            Kind::Wonder => {
                let price = price.expect("a price");
                self.settle(i, price.bank, &price.pay);
                self.build_stage(i, price.stage.expect("a stage"), card, &price.pay);
                if action.join {
                    self.join(i);
                }
            }
            Kind::Tower => self.lay_tile(i, action),
            Kind::Discard => {
                if action.sail {
                    self.advance(i, crate::player::Track::Yellow);
                } else {
                    self.gain(i, 3);
                }
                self.throw_away(card);
            }
            Kind::Free => return self.build_free(i, card, price),
            Kind::Skip => return Err("nothing to skip".into()),
        }
        Ok(())
    }

    /// Leaders go back to the box, and not to the discard pile.
    pub(crate) fn throw_away(&mut self, card: &Arc<Card>) {
        if card.color != Color::White {
            self.discard_pile.push(card.clone());
        }
    }

    fn build_card(&mut self, i: usize, card: &Arc<Card>, price: Price, option: Option<usize>) {
        let via_chain = self.chain_source(i, card).is_some();
        self.settle(i, price.bank, &price.pay);
        self.players[i].cards.push(card.clone());
        self.lead(i, &card.name);
        let source = if self.revision >= 4 && card.name == "Solomon" {
            -2
        } else {
            CARD
        };
        self.activate(i, &card.effects, Some(source), Cause::card(i, &card.name));
        let neighbors_traded = self.sellers(&price.pay);
        self.income(
            i,
            &Built {
                color: Some(card.color),
                via_chain,
                neighbors_traded,
            },
        );
        if card.pays_stage() {
            let option = option.unwrap_or_else(|| self.cheapest_stage(i));
            self.build_stage(i, self.players[i].stage_options()[option], card, &price.pay);
        }
    }

    /// The stage that Stevie builds when the move does not name one.
    pub(crate) fn cheapest_stage(&self, i: usize) -> usize {
        let options = 0..self.players[i].stage_options().len();
        options
            .min_by_key(|&k| self.cash_price(i, Some(k)))
            .expect("an open stage")
    }

    /// Build from the discard pile, or from the hand without paying (Olympia).
    fn build_free(&mut self, i: usize, card: &Arc<Card>, price: Option<Price>) -> Result<(), String> {
        if self.players[i].has(&card.name) {
            return Err(format!("seat {i} already has {}", card.name));
        }
        if self.decision == Decision::DiscardBuild {
            take(&mut self.discard_pile, &card.name).ok_or("the card is not in the discard pile")?;
            self.players[i].pending_discard_builds -= 1;
        } else {
            if !self.can_build_free(i, card) {
                return Err(format!("seat {i} has no free build for {}", card.name));
            }
            self.players[i].free_builds_used += !self.always_free(i, card) as i32;
        }
        match price {
            Some(price) => self.settle(i, price.bank, &price.pay),
            None => self.players[i].coins -= self.build_tax(card, false),
        }
        self.players[i].cards.push(card.clone());
        self.activate(i, &card.effects, Some(CARD), Cause::card(i, &card.name));
        self.income(
            i,
            &Built {
                color: Some(card.color),
                via_chain: false,
                neighbors_traded: 0,
            },
        );
        Ok(())
    }

    /// Put a stage that is paid for on the board, with the card under it.
    pub(crate) fn build_stage(&mut self, i: usize, (slot, variant): (usize, usize), card: &Arc<Card>, pay: &Payment) {
        let mut stage = self.players[i].slots[slot][variant].clone();
        if stage
            .effects
            .iter()
            .any(|e| matches!(e.power, Power::BuriedColor { .. }))
        {
            Arc::make_mut(&mut stage).effects.iter_mut().for_each(|e| {
                if let Power::BuriedColor { color, .. } = &mut e.power {
                    *color = Some(card.color);
                }
            });
        }
        let player = &mut self.players[i];
        player.built_slots.push(slot);
        player.built_variants.push(variant);
        player.stages_built.push(stage.clone());
        player.stage_cards.push(card.clone());
        if player.leads("Octavia") {
            self.gain(i, 2);
            self.pending.push((i, plunder(1), Cause::card(i, "Octavia")));
        }
        if self.players[i].island_powers(crate::cards::Island::FreeFleet) > 0 {
            self.players[i].pending_fleets.push(1);
        }
        let copied = self.players[i].wonder.stages[slot].copy.is_some();
        let cause = Cause {
            seat: i,
            source: Source::Stage(slot + 1),
            level: None,
            coins: 0,
        };
        self.activate(i, &stage.effects, copied.then_some(COPIED_STAGE), cause);
        let neighbors_traded = self.sellers(pay);
        self.income(
            i,
            &Built {
                color: None,
                via_chain: false,
                neighbors_traded,
            },
        );
    }

    /// How many neighbors a payment bought from (Hatshepsut).
    pub(crate) fn sellers(&self, pay: &Payment) -> i32 {
        let free = pay.free_sides.iter().filter(|&&f| f).count() as i32;
        pay.sides() + if self.revision >= 4 { free } else { 0 }
    }

    fn settle(&mut self, i: usize, bank: i32, pay: &Payment) {
        let (left, right) = (self.left(i), self.right(i));
        for (to, coins) in [(left, pay.left), (right, pay.right)] {
            if coins != 0 {
                self.transfers.push((i, to, coins));
            }
        }
        for (offset, coins) in [(2, pay.far[0]), (-2, pay.far[1])] {
            if coins != 0 {
                let to = self.at(i, offset);
                self.transfers.push((i, to, coins));
                self.players[to].coins += coins;
            }
        }
        if self.revision >= 4 {
            for (to, free) in [(left, pay.free_sides[0]), (right, pay.free_sides[1])] {
                if free {
                    self.transfers.push((i, to, 0));
                }
            }
        }
        self.players[i].coins -= bank + pay.total;
        self.players[left].coins += pay.left;
        self.players[right].coins += pay.right;
    }

    /// What some Leaders do at once, recruited or copied.
    fn lead(&mut self, i: usize, name: &str) {
        match name {
            "Nitocris" => {
                self.players[i].tokens.push(victory(self.age));
                if self.revision > 1 {
                    self.gain(i, self.players[i].coins_per_victory());
                }
            }
            "Telesilla" if self.revision >= 4 => self.telesilla = Some(i),
            "Telesilla" => self.return_tokens(i),
            "Arsinoe" => self.pending.push((i, plunder(self.age as i32), Cause::card(i, name))),
            _ => {}
        }
    }

    fn income(&mut self, i: usize, built: &Built) {
        self.gain(i, self.build_coins(i, built));
    }

    /// The coins that come with a build.
    pub fn build_coins(&self, i: usize, built: &Built) -> i32 {
        self.players[i].build_income(built) + self.tower_bonus(built) + self.decree_bonus(built.color)
    }

    pub(crate) fn gain(&mut self, i: usize, coins: i32) {
        if coins != 0 && self.extra_coin(i) {
            self.players[i].coins += 1;
            self.players[i].bonus_stamp = Some((self.age, self.turn, self.decision));
        }
        self.players[i].coins += coins;
    }

    /// Whether Berenice still adds a coin to the next gain of this turn.
    pub fn extra_coin(&self, i: usize) -> bool {
        let player = &self.players[i];
        player.bonus_stamp != Some((self.age, self.turn, self.decision)) && player.leads("Berenice")
    }

    /// Start the effects of something that was just built. `source` orders builds from the discard pile;
    /// None is a stage of the own board.
    pub(crate) fn activate(&mut self, i: usize, effects: &[Effect], source: Option<i32>, cause: Cause) {
        for Effect { power, .. } in effects {
            self.activate_fleet(i, power, &cause);
            match &mut self.payouts {
                Some(later) if matches!(power, Power::Coins { .. } | Power::Tally(_)) => later.push((i, power.clone())),
                Some(_) => {}
                None => self.gain(i, self.coins_on_build(i, power)),
            }
            let player = &mut self.players[i];
            match power {
                Power::BuildFromDiscard { count, priority } => {
                    player.pending_discard_builds += count;
                    let order = source.unwrap_or(*priority);
                    player
                        .discard_builds
                        .extend(std::iter::repeat_n(order, *count as usize));
                }
                Power::WarChoice => player.chooses_war = true,
                Power::EntombLeader { count } => player.pending_entombs += count,
                Power::ExtraRecruit { count } => player.pending_recruits += count,
                Power::CopyLeader { count } => player.pending_copies += count,
                Power::LeaderSwap => player.pending_swaps += 1,
                Power::ParticipationPawn { age } => self.take_pawn(i, *age),
                Power::LeaderDraw { count } => {
                    let drawn = (0..*count).filter_map(|_| self.leader_box.pop());
                    player.leaders_hand.extend(drawn);
                }
                Power::Debt { .. }
                | Power::Diplomacy { .. }
                | Power::Plunder { .. }
                | Power::PlunderPer { .. }
                | Power::Grant { .. }
                | Power::GainToken { .. }
                | Power::CashDefeats { .. } => self.pending.push((i, power.clone(), cause.clone())),
                _ => {}
            }
        }
    }

    pub(crate) fn coins_on_build(&self, i: usize, power: &Power) -> i32 {
        match power {
            Power::Coins { amount } => *amount,
            Power::Tally(tally) if tally.coins_each != 0 => tally.coins_each * self.tally(i, tally),
            _ => 0,
        }
    }

    // -- effects on other cities

    /// Telesilla: her owner loses the defeat tokens, and everyone else a victory token.
    fn return_tokens(&mut self, i: usize) {
        for j in 0..self.n {
            let tokens = &mut self.players[j].tokens;
            if j == i {
                tokens.retain(|&t| t > 0);
                continue;
            }
            let mut choices: Vec<i32> = tokens.iter().copied().filter(|&t| t > 0).collect();
            choices.sort();
            choices.dedup();
            if self.revision >= 3 && choices.len() > 1 {
                self.token_choices.retain(|(seat, _)| *seat != j);
                self.token_choices.push((j, choices));
            } else if let Some(&lowest) = choices.first() {
                remove_token(tokens, lowest);
            }
        }
    }

    pub(crate) fn owe(&mut self, i: usize, coins: i32, cause: &Cause) {
        match self.losses.iter_mut().find(|(j, _)| *j == i) {
            Some((_, owed)) => *owed += coins,
            None => self.losses.push((i, coins)),
        }
        self.loss_causes[i].push(Cause { coins, ..cause.clone() });
    }

    fn clear_losses(&mut self) {
        self.losses.clear();
        self.loss_causes.iter_mut().for_each(Vec::clear);
    }

    /// The effects on other cities at the end of a turn: first what they gain, then what they lose.
    fn flush(&mut self) {
        let mut pending = std::mem::take(&mut self.pending);
        if self.revision > 1 {
            pending.sort_by_key(|(_, power, _)| matches!(power, Power::Plunder { .. } | Power::PlunderPer { .. }));
        }
        for (i, power, cause) in pending {
            match power {
                Power::Debt { amount, scope } => {
                    self.cities(i, scope)
                        .into_iter()
                        .for_each(|j| self.players[j].debt += amount);
                }
                Power::Diplomacy { count } => self.players[i].diplomacy += count,
                Power::Plunder { amount, scope } => {
                    for j in self.cities(i, scope) {
                        self.lose(j, amount, &cause);
                    }
                }
                Power::PlunderPer { what, amount, scope } => {
                    for j in self.cities(i, scope) {
                        self.lose(j, amount * self.count(j, what), &cause);
                    }
                }
                Power::Grant { amount, scope } => {
                    for j in self.cities(i, scope) {
                        self.grant(j, amount);
                    }
                }
                Power::GainToken { value } => {
                    self.players[i].tokens.push(value);
                    if value > 0 {
                        self.grant(i, self.players[i].coins_per_victory());
                    }
                }
                Power::CashDefeats { coins_each } => {
                    let defeats = self.players[i].tokens.iter().filter(|&&t| t < 0).count() as i32;
                    self.players[i].tokens.retain(|&t| t >= 0);
                    self.grant(i, coins_each * defeats);
                }
                _ => unreachable!("only effects on other cities wait"),
            }
        }
        if let Some(i) = self.telesilla.take() {
            self.return_tokens(i);
        }
    }

    fn grant(&mut self, i: usize, coins: i32) {
        if self.revision >= 4 {
            self.gain(i, coins);
        } else {
            self.players[i].coins += coins;
        }
    }

    /// Lose coins. With Cities the player says how much of it becomes debt.
    fn lose(&mut self, i: usize, coins: i32, cause: &Cause) {
        let debt = self.has("cities");
        if debt && self.revision >= 3 {
            if coins != 0 {
                self.owe(i, coins, cause);
            }
            return;
        }
        let paid = coins.min(self.players[i].coins);
        self.players[i].coins -= paid;
        self.players[i].debt += if debt { coins - paid } else { 0 };
    }

    // -- powers that ask at the end of a turn

    fn ask_discard_build(&mut self, progress: bool) {
        loop {
            let first = |i: usize| (self.players[i].discard_builds.iter().min().copied().unwrap_or(0), i);
            let owed = (0..self.n)
                .filter(|&i| self.players[i].pending_discard_builds > 0)
                .map(first)
                .min();
            let Some((order, seat)) = owed else { break };
            let has = |c: &&Arc<Card>| !self.players[seat].has(&c.name);
            let options: Hand = self.discard_pile.iter().filter(has).cloned().collect();
            let player = &mut self.players[seat];
            if options.is_empty() {
                self.unused_powers.push((seat, Decision::DiscardBuild.name()));
                player.pending_discard_builds = 0;
                player.discard_builds.clear();
                continue;
            }
            remove_token(&mut player.discard_builds, order);
            return self.asks(
                Decision::DiscardBuild,
                vec![(seat, options)],
                Step::DiscardBuilt { seat, progress },
            );
        }
        self.then([Step::SeatPowers {
            seat: 0,
            part: Part::Entomb,
            progress,
        }]);
    }

    fn settle_power(&mut self, seat: usize, part: Part, progress: bool) {
        if seat == self.n {
            if progress {
                self.then([Step::Powers]);
            } else {
                self.decision = Decision::Play;
            }
            return;
        }
        let player = &mut self.players[seat];
        let (owed, next) = match part {
            Part::Entomb => (&mut player.pending_entombs, (seat, Part::Copy)),
            Part::Copy => (&mut player.pending_copies, (seat, Part::Swap)),
            Part::Swap => (&mut player.pending_swaps, (seat, Part::Recruit)),
            Part::Recruit => (&mut player.pending_recruits, (seat + 1, Part::Entomb)),
        };
        if *owed <= 0 {
            return self.then([Step::SeatPowers {
                seat: next.0,
                part: next.1,
                progress,
            }]);
        }
        *owed -= 1;
        let leaders = |i: usize| self.players[i].cards.iter().filter(|c| c.color == Color::White);
        let unused = match part {
            Part::Entomb => {
                let options: Hand = leaders(seat).cloned().collect();
                if !options.is_empty() {
                    return self.asks(Decision::EntombLeader, vec![(seat, options)], Step::Entombed(seat));
                }
                Decision::EntombLeader.name()
            }
            Part::Copy => {
                let near = [self.left(seat), self.right(seat)];
                let copied = |c: &&Arc<Card>| self.can_copy(seat, c);
                let options: Hand = near.into_iter().flat_map(leaders).filter(copied).cloned().collect();
                if !options.is_empty() {
                    return self.asks(Decision::CopyLeader, vec![(seat, options)], Step::Copied(seat));
                }
                Decision::CopyLeader.name()
            }
            Part::Swap => {
                let gives = |&j: &usize| {
                    j != seat && !self.players[j].leaders_hand.is_empty() && !(self.teams && j == seat ^ 1)
                };
                let givers: Vec<usize> = (0..self.n).filter(gives).collect();
                self.then([Step::SeatPowers {
                    seat,
                    part,
                    progress: true,
                }]);
                if givers.is_empty() {
                    self.unused_powers.push((seat, "give"));
                } else {
                    let names = |j: usize| self.players[j].leaders_hand.iter().map(|c| c.name.clone()).collect();
                    let options = givers.iter().map(|&j| (j, names(j))).collect();
                    self.asks_name("give", options, Step::Given { seat, givers });
                }
                return;
            }
            Part::Recruit => {
                self.decision = Decision::LeaderBuild;
                let hand = self.players[seat].leaders_hand.clone();
                if hand.iter().any(|c| self.can_build_card(seat, c)) {
                    return self.asks(
                        Decision::LeaderBuild,
                        vec![(seat, hand)],
                        Step::ExtraLeader { seat, progress },
                    );
                }
                Decision::LeaderBuild.name()
            }
        };
        self.unused_powers.push((seat, unused));
        self.then([Step::SeatPowers { seat, part, progress }]);
    }

    /// Esteban cannot be copied, and Stevie only by a player who can pay for a stage.
    fn can_copy(&self, i: usize, leader: &Card) -> bool {
        if leader.pays_stage() {
            return !self.players[i].stage_options().is_empty() && self.cash_price(i, None) <= self.players[i].coins;
        }
        !leader.effects.iter().any(|e| e.power == Power::FreezePassing)
    }

    /// Esteban works once, and not on the last turn of an Age, after which no hand is passed.
    pub fn can_freeze(&self, i: usize) -> bool {
        let player = &self.players[i];
        self.decision == Decision::Play && !player.froze && self.turn < self.last_turn && player.freezes()
    }

    // -- military

    /// The points of a victory token, and how many defeat tokens a loss costs.
    pub fn war_worth(&self, age: u8) -> (i32, i32) {
        let mut win = self.victory_value(age);
        if win != 0 && self.decree() == "glory" {
            win += 2;
        }
        (
            win,
            if self.decree() == "truce" {
                0
            } else {
                1 + self.tile(22) as i32
            },
        )
    }

    fn resolve_conflict(&mut self) {
        if self.variants.siege {
            return self.resolve_siege();
        }
        let n = self.n;
        let prior: Vec<usize> = self.players.iter().map(|p| p.tokens.len()).collect();
        let (win, lose) = self.war_worth(self.age);
        let shields: Vec<i32> = self.players.iter().map(Player::shields).collect();
        // A diplomat stays out, and the players on both sides of it fight each other.
        let active: Vec<usize> = (0..n).filter(|&i| self.players[i].diplomacy <= 0).collect();
        self.players
            .iter_mut()
            .filter(|p| p.diplomacy > 0)
            .for_each(|p| p.diplomacy -= 1);
        let mut fights: BTreeMap<(usize, usize), i32> = BTreeMap::new(); // tokens that each pair fights for, both ways
        let mut fronts = vec![];
        if self.teams {
            // Diplomacy works for its owner only, so it takes away one of the two tokens of the pair.
            for i in (1..n).step_by(2) {
                let j = (i + 1) % n;
                let tokens = active.contains(&i) as i32 + active.contains(&j) as i32;
                if tokens > 0 {
                    fronts.push((i, j));
                    fights.insert((i, j), tokens);
                    fights.insert((j, i), tokens);
                }
            }
        } else {
            for (k, &i) in active.iter().enumerate() {
                for j in [
                    active[(k + 1) % active.len()],
                    active[(k + active.len() - 1) % active.len()],
                ] {
                    if i != j {
                        fights.insert((i, j), 1);
                    }
                }
            }
        }
        let mut boardings = self.boardings();
        if self.revision < 7 {
            boardings.retain(|pair| !fights.contains_key(pair));
        }
        for &(i, j) in &boardings {
            let more = fights.get(&(i, j)).map_or(1, |tokens| tokens + 1);
            fights.insert((i, j), more);
            fights.insert((j, i), more);
        }
        for (&(i, j), &tokens) in &fights {
            if shields[i] > shields[j] {
                if win == 0 {
                    continue;
                }
                self.players[i].tokens.extend(std::iter::repeat_n(win, tokens as usize));
                let coins = self.players[i].coins_per_victory();
                if self.revision >= 4 {
                    self.gain(i, tokens * coins);
                } else {
                    self.players[i].coins += coins;
                }
            } else if shields[i] < shields[j] {
                // Tomyris hands her defeats to the winner.
                let loser = if self.players[i].redirects_defeats() { j } else { i };
                self.players[loser]
                    .tokens
                    .extend(std::iter::repeat_n(-1, (lose * tokens) as usize));
            }
        }
        self.conflicts.push(Conflict {
            age: self.age,
            tokens: self
                .players
                .iter()
                .zip(prior)
                .map(|(p, k)| p.tokens[k.min(p.tokens.len())..].to_vec())
                .collect(),
            active,
            shields,
            win,
            lose,
            passed: (0..n).filter(|&i| self.players[i].redirects_defeats()).collect(),
            fronts: fronts.into_iter().map(|(i, j)| (i, j, fights[&(i, j)])).collect(),
            boardings,
        });
    }
}

/// An answer that looks like a card.
pub fn named(name: &str, color: Color) -> Arc<Card> {
    Arc::new(Card {
        name: name.into(),
        color,
        cost: Cost::default(),
        effects: vec![],
        chain_requires: None,
        chain_enables: vec![],
        age: None,
        expansion: String::new(),
        at_players: vec![],
        guild: false,
    })
}

/// The points of a military victory in an Age.
pub fn victory(age: u8) -> i32 {
    2 * age as i32 - 1
}

fn plunder(amount: i32) -> Power {
    Power::Plunder {
        amount,
        scope: Scope::Others,
    }
}

pub(crate) fn remove_token(tokens: &mut Vec<i32>, value: i32) {
    if let Some(k) = tokens.iter().position(|&t| t == value) {
        tokens.remove(k);
    }
}
