//! One game as people see it: what each seat may know, the public record of every step, and who acts when.
//!
//! Only [`Table::view`], [`Table::public_view`] and [`Table::review`] go to browsers. Their names and shapes are those
//! that the page reads.

use crate::armada;
use crate::bots::Bot;
use crate::cards::{Card, Color, Content, Cost, Effect, Power, Resource, Slot, Stage};
use crate::edifice::{combinations, Event as ProjectEvent, Lost, PAWNS};
use crate::expert::{self, Advice, Network};
use crate::game::{Action, Cause, Conflict, Decision, Game, Kind, Moves, Source};
use crate::offers::Offer;
use crate::player::{Player, Step as Price, Track, PLENTY};
use crate::ratings::truthy;
use crate::rng::Rng;
use crate::room::{read_moves, write_move, Room, Seat};
use crate::search::Record;
use crate::text::{card_info, effect_lines, plural, resource, sorted, stage_info};
use crate::trade::{Payment, Seller};
use crate::variants::{AMBITION_POINTS, DECREES};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// What the page says about cards whose printed words are short.
const TRADE_HELP: [(&str, &str); 4] = [
    (
        "West Clandestine Wharf",
        "Once per turn, pay 1 less on a purchase from the left",
    ),
    (
        "East Clandestine Wharf",
        "Once per turn, pay 1 less on a purchase from the right",
    ),
    (
        "Smugglers Cache",
        "Pay 1 less when buying a neighbor’s starting board resource",
    ),
    (
        "Hatshepsut",
        "Gain 1 coin per neighbor you buy from each turn, including zero-coin purchases",
    ),
];
const SYMBOLS: [&str; 3] = ["tablet", "gear", "compass"];

fn trade_help(name: &str) -> Option<&'static str> {
    TRADE_HELP
        .iter()
        .find(|(card, _)| *card == name)
        .map(|(_, words)| *words)
}

/// The answers to a named choice: the button, and the log line after "You".
fn answer(question: &str, name: &str) -> (String, String) {
    let (label, said) = match (question, name) {
        ("war", "none") => (
            "No military conflict this Age",
            "called off this Age’s military conflicts",
        ),
        ("war", _) => (
            "Two military conflicts this Age",
            "made this Age’s military conflicts count twice",
        ),
        ("naval", "fight") => ("Join the naval conflict", "joined the naval conflict"),
        ("naval", _) => ("Stay out of the naval conflict", "stayed out of the naval conflict"),
        _ => {
            return (
                format!("Move your {name} fleet"),
                format!("moved the {name} fleet for free"),
            )
        }
    };
    (label.into(), said.into())
}

/// Whether an effect grants this decision.
fn grants(decision: &str, power: &Power) -> bool {
    match (decision, power) {
        ("discard_build", Power::BuildFromDiscard { count, .. })
        | ("leader_build", Power::ExtraRecruit { count })
        | ("entomb_leader", Power::EntombLeader { count })
        | ("copy_leader", Power::CopyLeader { count }) => *count != 0,
        ("war", Power::WarChoice) | ("give" | "take", Power::LeaderSwap) | ("stage", Power::CashStage) => true,
        _ => false,
    }
}

fn names(cards: &[Arc<Card>]) -> Vec<&str> {
    cards.iter().map(|c| c.name.as_str()).collect()
}

fn resources(slot: Slot) -> Vec<&'static str> {
    sorted(slot).map(Resource::name).collect()
}

fn words(effects: &[Effect]) -> String {
    effect_lines(effects).join(", ")
}

/// `value` with so many decimals, as Python rounds it.
pub(crate) fn round(value: f64, decimals: usize) -> f64 {
    format!("{value:.decimals$}").parse().expect("a number")
}

/// The tokens of `a` that are not in `b`, each as often as it is missing there.
fn more(a: &BTreeMap<i32, i32>, b: &BTreeMap<i32, i32>) -> Vec<i32> {
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
    let extra = |k: &i32| (a.get(k).unwrap_or(&0) - b.get(k).unwrap_or(&0)).max(0) as usize;
    keys.into_iter()
        .flat_map(|k| std::iter::repeat_n(*k, extra(k)))
        .collect()
}

fn counted(tokens: &[i32]) -> BTreeMap<i32, i32> {
    let mut counts = BTreeMap::new();
    tokens.iter().for_each(|&t| *counts.entry(t).or_insert(0) += 1);
    counts
}

fn conflict(c: &Conflict, teams: bool) -> Value {
    let mut told = json!({
        "age": c.age, "tokens": c.tokens, "active": c.active, "shields": c.shields, "win": c.win, "lose": c.lose,
        "passed": c.passed,
    });
    if !c.boardings.is_empty() {
        told["boardings"] = json!(c.boardings);
    }
    if teams {
        told["fronts"] = json!(c.fronts);
    }
    told
}

fn project_event(event: &ProjectEvent) -> Value {
    match event {
        ProjectEvent::Built { age, name, seats } => {
            json!({ "kind": "built", "age": age, "name": name, "seats": seats })
        }
        ProjectEvent::Failed { age, name, penalties } => {
            let lost = |(seat, lost): &(usize, Lost)| match lost {
                Lost::Card(name) => json!({ "seat": seat, "card": name }),
                Lost::Coins(coins) => json!({ "seat": seat, "coins": coins }),
                Lost::Tokens(tokens) => json!({ "seat": seat, "tokens": tokens }),
                Lost::Debt(points) => json!({ "seat": seat, "debt": points }),
            };
            let penalties: Vec<_> = penalties.iter().map(lost).collect();
            json!({ "kind": "failed", "age": age, "name": name, "penalties": penalties })
        }
    }
}

fn fleet_event(event: &armada::Event) -> Value {
    match event {
        armada::Event::Moved { seat, fleet, space } => json!({ "seat": seat, "fleet": fleet.name(), "space": space }),
        armada::Event::Settled { seat, island } => json!({ "seat": seat, "island": island }),
        armada::Event::Tolls {
            tax,
            seats,
            pirates,
            paid,
        } => json!({ "tax": tax, "seats": seats, "pirates": pirates, "paid": paid }),
    }
}

fn cause(c: &Cause) -> Value {
    let mut told = json!({ "seat": c.seat, "coins": c.coins });
    match &c.source {
        Source::Card(name) => told["card"] = json!(name),
        Source::Stage(place) => told["stage"] = json!(place),
        Source::Tax { others, tax } => {
            told["others"] = json!(others);
            told["fleet"] = json!("yellow");
            told["tax"] = json!(tax);
        }
    }
    if let Some(level) = c.level {
        told["level"] = json!(level);
    }
    told
}

/// A bot decides for this seat, for good or while its player is away.
pub(crate) fn automatic(player: &Value) -> bool {
    truthy(&player["bot"]) || truthy(&player["away"])
}

/// Every person left, so the game waits instead of bots and AI agents finishing it.
/// At a table that an agent opened, the agents are the ones to wait for.
pub fn deserted(room: &Value) -> bool {
    let players = room["players"].as_array().expect("players");
    let agents_only = truthy(&room["agents_only"]);
    let waits = |p: &Value| automatic(p) || truthy(&p["agent"]) && !agents_only;
    players.iter().any(|p| truthy(&p["away"])) && players.iter().all(waits)
}

/// The choices that the coach and the ratings judge.
pub(crate) fn judged(decision: Decision) -> bool {
    matches!(decision, Decision::Play | Decision::LastCard | Decision::Recruit)
}

/// How long people wait at most for bots that look ahead, when everybody chose before the bots had thought.
const PATIENCE: Duration = Duration::from_millis(700);

/// What a seat's turn needs, worked out while people still choose.
enum Ahead {
    Move(Action),
    Advice(Advice),
}

pub struct Table {
    pub game: Game,
    /// Every step as it is saved.
    pub log: Vec<Value>,
    /// The public record of every step.
    pub journal: Vec<Value>,
    /// The coins that each seat started with.
    opening: Vec<i32>,
    seats: Vec<Seat>,
    bots: Vec<Bot>,
    /// Seats where another trained network than the Expert plays.
    pub networks: HashMap<usize, Arc<Network>>,
    pub timeouts: BTreeMap<String, Vec<usize>>,
    pub covered: BTreeMap<String, Vec<usize>>,
    ahead: HashMap<usize, Ahead>,
    /// For the bots that look ahead.
    record: Option<Record>,
}

impl Table {
    /// Deal the game of a room and play every saved move.
    pub fn open(room: &Room) -> Result<Table, String> {
        let (game, seeds) = room.deal();
        let bot = |(seat, rng): (&Seat, Rng)| {
            let level = if matches!(seat.strategy.as_str(), "neural" | "search") {
                "adaptive"
            } else {
                &seat.strategy
            };
            Bot::named(level, rng).ok_or_else(|| format!("no bot is called {level}"))
        };
        let mut table = Table {
            opening: game.players.iter().map(|p| p.coins).collect(),
            record: Record::of(&game, room.expert, room.bonus),
            game,
            log: vec![],
            journal: vec![],
            bots: room.players.iter().zip(seeds).map(bot).collect::<Result<_, _>>()?,
            seats: room.players.clone(),
            networks: HashMap::new(),
            timeouts: room.timeouts.clone(),
            covered: room.covered.clone(),
            ahead: HashMap::new(),
        };
        for (k, step) in room.log.iter().enumerate() {
            let moves = read_moves(&table.game, step).map_err(|e| format!("step {k}: {e}"))?;
            table.step(moves).map_err(|e| format!("step {k}: {e}"))?;
        }
        Ok(table)
    }

    fn decision(&self) -> &'static str {
        self.game.ask.as_ref().map_or("finished", |ask| ask.kind.name())
    }

    fn asks(&self, any: &[Decision]) -> bool {
        self.game.ask.as_ref().is_some_and(|ask| any.contains(&ask.kind))
    }

    /// A card of this game by its name. Of one that is in two Ages, the later.
    fn card(&self, name: &str) -> Option<&Arc<Card>> {
        let content = &self.game.content;
        content.cards.iter().chain(&content.islands).rfind(|c| c.name == name)
    }

    /// The place on the board and the stage of an option of a seat.
    fn stage(&self, i: usize, option: usize) -> (usize, &Stage) {
        let player = &self.game.players[i];
        let (slot, pick) = player.stage_options()[option];
        (slot, &player.slots[slot][pick])
    }

    // -- who moves

    /// The move of a bot in this seat. In a hurry it does not look ahead.
    pub(crate) fn choose(&mut self, i: usize, hurry: bool) -> Action {
        if self.seats[i].bot && self.seats[i].strategy == "neural" {
            let other = self.networks.get(&i).map(Arc::as_ref);
            return expert::choose(&self.game, i, self.game.options(i), other);
        }
        if self.seats[i].bot && self.seats[i].strategy == "search" {
            let found = self
                .record
                .as_ref()
                .filter(|_| !hurry)
                .and_then(|record| record.choose(&self.game, i));
            return found.unwrap_or_else(|| expert::choose(&self.game, i, self.game.options(i), None));
        }
        self.bots[i].choose(&self.game, i)
    }

    /// The option taken when the clock runs out: never spend coins on an optional Leader.
    pub fn on_timeout(&self, i: usize) -> usize {
        if self.asks(&[Decision::LeaderBuild]) {
            self.game.offers(i).len() - 1
        } else {
            0
        }
    }

    /// Work out one thing that the end of this turn needs, while people still choose. False when nothing is left.
    ///
    /// Nobody's choice depends on what others choose in the same turn, so it is the same now as later.
    pub fn think_ahead(&mut self, judge: bool) -> bool {
        let judge = judge && self.game.ask.as_ref().is_some_and(|ask| judged(ask.kind));
        let open = |i: &usize| !self.ahead.contains_key(i) && (self.seats[*i].bot || judge);
        let Some(i) = self.game.acting().into_iter().find(open) else {
            return false;
        };
        let found = if self.seats[i].bot {
            Ahead::Move(self.choose(i, false))
        } else {
            Ahead::Advice(expert::advice(&self.game, i, self.game.options(i)))
        };
        self.ahead.insert(i, found);
        true
    }

    /// Play on until a person must choose, with the choices that wait in the room.
    pub fn resolve(&mut self, room: &mut Value) -> Result<(), String> {
        let started = Instant::now();
        while !self.game.done() {
            let acting = self.game.acting();
            let people = room["players"].as_array().expect("players");
            let picks: Vec<(usize, Option<usize>)> = acting
                .iter()
                .map(|&i| (i, room["pending"][i.to_string()].as_u64().map(|k| k as usize)))
                .collect();
            let free: Vec<usize> = picks.iter().filter(|p| p.1.is_none()).map(|p| p.0).collect();
            if deserted(room) || free.iter().any(|&i| !automatic(&people[i])) {
                break;
            }
            let step = self.log.len().to_string();
            let covered: Vec<usize> = free.into_iter().filter(|&i| !truthy(&people[i]["bot"])).collect();
            if !covered.is_empty() {
                self.covered.insert(step.clone(), covered);
            }
            let mut moves = Moves::new();
            for &(i, pick) in &picks {
                let action = match pick {
                    Some(k) => self.game.offers(i).into_iter().nth(k).ok_or("no such option")?.action,
                    None => match self.ahead.remove(&i) {
                        Some(Ahead::Move(action)) => action,
                        _ => self.choose(i, started.elapsed() > PATIENCE),
                    },
                };
                moves.insert(i, action);
            }
            if room["judged"].is_object() && judged(self.game.decision) {
                let late = self.timeouts.get(&step);
                for (i, _) in picks.iter().filter(|(_, pick)| pick.is_some()) {
                    if late.is_some_and(|seats| seats.contains(i)) {
                        continue;
                    }
                    let gap = match self.ahead.get(i) {
                        Some(Ahead::Advice(known)) => known.gap(&moves[i]),
                        _ => expert::advice(&self.game, *i, self.game.options(*i)).gap(&moves[i]),
                    };
                    if let Some(gap) = gap {
                        let list = &mut room["judged"][i.to_string()];
                        if list.is_null() {
                            *list = json!([]);
                        }
                        list.as_array_mut().expect("a list").push(json!(round(gap, 3)));
                    }
                }
            }
            self.step(moves)?;
            room["pending"] = json!({});
        }
        room["log"] = json!(self.log);
        room["covered"] = json!(self.covered);
        if self.game.done() {
            room["phase"] = json!("finished");
        }
        Ok(())
    }

    // -- the record

    /// Play one decision and write down what everyone can see of it.
    pub fn step(&mut self, moves: Moves) -> Result<(), String> {
        self.ahead.clear();
        let g = &self.game;
        let kind = g.ask.as_ref().ok_or("the game is over")?.kind;
        let (age, turn) = (g.age, g.turn + 1);
        let past = [
            g.transfers.len(),
            g.conflicts.len(),
            g.projects.events.len(),
            g.unused_powers.len(),
            g.tower.events.len(),
            g.fleets.events.len(),
            g.fleets.battles.len(),
            g.discard_pile.len(),
        ];
        let before = g.players.clone();
        let told: Vec<Value> = moves.iter().flat_map(|(&i, a)| self.public_moves(i, a)).collect();
        let saved: Map<String, Value> = moves.iter().map(|(i, a)| (i.to_string(), write_move(a))).collect();
        let record = self.record.as_mut();
        record.into_iter().for_each(|record| record.note(&self.game, &moves));
        self.game.step(moves)?;
        self.log.push(json!({ "decision": kind.name(), "moves": saved }));

        let g = &self.game;
        let trades = &g.transfers[past[0]..];
        let conflicts = &g.conflicts[past[1]..];
        let label = if kind == Decision::Play {
            String::new()
        } else {
            let word = |w: &str| w[..1].to_uppercase() + &w[1..];
            kind.name().split('_').map(word).collect::<Vec<_>>().join(" ")
        };
        let mut event = json!({
            "age": age, "turn": turn, "main": matches!(kind, Decision::Play | Decision::Recruit), "label": label,
            "trades": trades, "conflicts": conflicts.iter().map(|c| conflict(c, g.teams)).collect::<Vec<_>>(),
            "step": self.log.len(),
        });
        let mut add = |key: &str, found: Vec<Value>| {
            if !found.is_empty() {
                event[key] = Value::Array(found);
            }
        };
        let projects = &g.projects.events[past[2]..];
        add("edifices", projects.iter().map(project_event).collect());
        add("unused", g.unused_powers[past[3]..].iter().map(|u| json!(u)).collect());
        add(
            "tower",
            g.tower.events[past[4]..].iter().flatten().map(|t| json!(t)).collect(),
        );
        let fleets = &g.fleets.events[past[5]..];
        add("fleets", fleets.iter().map(fleet_event).collect());
        let battle = |b: &armada::Battle| json!({ "age": b.age, "strength": b.strength, "tokens": b.tokens, "active": b.active });
        add("naval", g.fleets.battles[past[6]..].iter().map(battle).collect());

        // What each balance changed for a known reason. The rest is income. A purchase that was both paid and
        // received in one turn must not look like income.
        let mut net = vec![0; g.n];
        for &(buyer, seller, coins) in trades {
            net[buyer] -= coins;
            net[seller] += coins;
        }
        for m in &told {
            let number = |v: &Value| v.as_i64().unwrap_or(0) as i32;
            let seat = m["seat"].as_u64().expect("a seat") as usize;
            net[seat] -= number(&m["bank"]) + number(&m["join"]["cost"]);
            if m["kind"] == "loss" {
                net[seat] -= number(&m["value"]);
            }
        }
        for project in projects {
            if let ProjectEvent::Failed { penalties, .. } = project {
                for (seat, lost) in penalties {
                    net[*seat] -= if let Lost::Coins(coins) = lost { *coins } else { 0 };
                }
            }
        }
        for toll in fleets {
            if let armada::Event::Tolls { paid, .. } = toll {
                paid.iter().for_each(|&(i, coins)| net[i] -= coins);
            }
        }
        let owed = |p: &Player| p.edifice_debt.iter().sum::<i32>();
        let mut changes = vec![];
        for (i, (p, was)) in g.players.iter().zip(&before).enumerate() {
            let mut change = json!({ "seat": i });
            let income = p.coins - was.coins - net[i];
            let mut note = |key: &str, amount: i32| {
                if amount != 0 {
                    change[key] = json!(amount);
                }
            };
            note("income", income);
            note("debt", p.debt - was.debt);
            note("edifice_debt", owed(p) - owed(was));
            let (tokens, mut current, mut diplomacy) = (counted(&was.tokens), counted(&p.tokens), was.diplomacy);
            for c in conflicts {
                c.tokens[i].iter().for_each(|&t| *current.entry(t).or_insert(0) -= 1);
                diplomacy -= !c.active.contains(&i) as i32;
            }
            note("diplomacy", p.diplomacy - diplomacy);
            for (key, tokens) in [
                ("gained", more(&current, &tokens)),
                ("returned", more(&tokens, &current)),
            ] {
                if !tokens.is_empty() {
                    change[key] = json!(tokens);
                }
            }
            if p.coins != was.coins || income != 0 || net[i] != 0 {
                change["balance"] = json!(p.coins);
            }
            if change.as_object().expect("a change").len() > 1 {
                changes.push(change);
            }
        }
        let step = (self.log.len() - 1).to_string();
        let seats = |of: &BTreeMap<String, Vec<usize>>| of.get(&step).cloned().unwrap_or_default();
        event["decision"] = json!(kind.name());
        event["moves"] = json!(told);
        event["changes"] = json!(changes);
        event["timeout"] = json!(seats(&self.timeouts));
        event["covered"] = json!(seats(&self.covered));
        event["pile"] = json!(g.discard_pile.len());
        event["pile_delta"] = json!(g.discard_pile.len() as i64 - past[7] as i64);
        event["points"] = (0..g.n).map(|i| json!(g.score(i).total())).collect();
        self.journal.push(event);
        Ok(())
    }

    /// One entry, and a second one for the Wonder stage that comes with Stevie.
    fn public_moves(&self, i: usize, action: &Action) -> Vec<Value> {
        let (g, card) = (&self.game, &action.card);
        let mut moves = vec![self.public_move(i, action)];
        if action.freeze {
            moves[0]["freeze"] = json!(true);
        }
        if action.kind == Kind::Build
            && card.pays_stage()
            && matches!(g.decision, Decision::Recruit | Decision::LeaderBuild)
        {
            let options = 0..g.players[i].stage_options().len();
            let cheapest = || {
                options
                    .min_by_key(|&k| g.cash_price(i, Some(k)))
                    .expect("an open stage")
            };
            moves.push(self.stage_move(i, action.stage.unwrap_or_else(cheapest), 0));
        }
        let taken = g.decision == Decision::Choice && g.question == "take";
        if taken && self.card(&card.name).is_some_and(|c| c.pays_stage()) && g.players[i].stage_options().len() == 1 {
            moves.push(self.stage_move(i, 0, 0));
        }
        moves
    }

    /// The log entry of a Wonder stage that Stevie builds.
    fn stage_move(&self, i: usize, option: usize, bank: i32) -> Value {
        let (slot, stage) = self.stage(i, option);
        json!({ "seat": i, "kind": "wonder", "stage": slot + 1, "bank": bank, "effects": effect_lines(&stage.effects) })
    }

    /// Only what can be seen once the whole decision is played.
    fn public_move(&self, i: usize, action: &Action) -> Value {
        let (g, card, kind) = (&self.game, &action.card, action.kind);
        let (name, decision) = (card.name.as_str(), g.decision.name());
        let number = || name.parse::<i32>().expect("a number");
        match g.decision {
            Decision::Draft => return json!({ "seat": i, "kind": "draft" }),
            Decision::Tile => return json!({ "seat": i, "kind": "tile" }),
            // The tile stays face down until the turn ends.
            _ if kind == Kind::Tower => return json!({ "seat": i, "kind": "tower" }),
            Decision::Victory | Decision::Loss => return json!({ "seat": i, "kind": decision, "value": number() }),
            Decision::Penalty if g.players[i].cards.iter().any(|c| Arc::ptr_eq(c, card)) => {
                return json!({ "seat": i, "kind": decision, "name": name })
            }
            Decision::Penalty => {
                let tokens: Vec<i32> = name.split('+').map(|t| t.parse().expect("a token")).collect();
                return json!({ "seat": i, "kind": decision, "tokens": tokens });
            }
            Decision::CopyLeader | Decision::EntombLeader => {
                return json!({ "seat": i, "kind": decision, "name": name })
            }
            Decision::Choice => {
                return match g.question {
                    "island" => json!({ "seat": i, "kind": decision, "name": name, "said": "chose" }),
                    "give" => json!({ "seat": i, "kind": decision, "said": "gave up a Leader" }),
                    "take" => {
                        let effects = effect_lines(&self.card(name).expect("a Leader").effects);
                        json!({ "seat": i, "kind": "free", "name": name, "effects": effects })
                    }
                    "stage" if name == "none" => {
                        json!({ "seat": i, "kind": decision, "said": "built no Wonder stage" })
                    }
                    "stage" => {
                        let option = number() as usize;
                        let paid = g.options(i).iter().any(|c| c.name == "none");
                        self.stage_move(i, option, if paid { g.cash_price(i, Some(option)) } else { 0 })
                    }
                    question => json!({ "seat": i, "kind": decision, "said": answer(question, name).1 }),
                }
            }
            _ => {}
        }
        let mut data = json!({ "seat": i, "kind": kind.name() });
        if action.sail {
            data["sail"] = json!(g.fleet_for(i, action).unwrap_or(Track::Yellow).name());
        }
        if matches!(kind, Kind::Discard | Kind::Skip) {
            return data;
        }
        let (mut bank, mut pay) = (0, Payment::default());
        if kind == Kind::Wonder {
            let (slot, pick) = match g.stage_payment(i, action.stage) {
                Some(price) if !action.sail => {
                    (bank, pay) = (price.bank, price.pay);
                    price.stage.expect("a stage")
                }
                _ => g.players[i].stage_options()[action.stage.unwrap_or(0)],
            };
            data["stage"] = json!(slot + 1);
            data["effects"] = json!(effect_lines(&g.players[i].slots[slot][pick].effects));
            if action.join {
                let project = &g.project(g.age).expect("a project").edifice;
                data["join"] = json!({ "name": project.name, "cost": project.cost });
            }
        } else {
            data["name"] = json!(name);
            let help = trade_help(name).filter(|_| g.revision >= 4);
            data["effects"] = help.map_or_else(|| json!(effect_lines(&card.effects)), |words| json!([words]));
            if kind == Kind::Free {
                bank = g.build_tax(card, false);
            } else {
                if !action.sail {
                    let price = g.card_payment(i, card, action.stage).expect("a legal build");
                    (bank, pay) = (price.bank, price.pay);
                }
                let chain = g.chain_source(i, card);
                data["chain"] = json!(chain);
                if chain.is_none() && g.players[i].builds_free(card) {
                    data["ability"] = json!(true);
                }
            }
        }
        if action.sail {
            let (coins, ways) = g.sail_options(i, action);
            bank = coins;
            pay = ways.into_iter().next().expect("a way to pay");
        }
        if let Some(split) = action.payment {
            let ways = g.payment_options(i, action).into_iter();
            pay = ways
                .into_iter()
                .find(|p| (p.left, p.right) == split)
                .expect("an offered payment");
        }
        bank += pay.total - pay.traded() - pay.far.iter().sum::<i32>();
        if kind != Kind::Free || action.sail || bank != 0 {
            data["bank"] = json!(bank);
        }
        data
    }

    /// The cards or Wonder stages behind the seat's special decision, as the log names them.
    fn causes(&self, i: usize) -> Vec<Value> {
        let g = &self.game;
        let decision = match g.decision {
            Decision::Loss => return g.loss_causes[i].iter().map(cause).collect(),
            Decision::Choice => g.question,
            other => other.name(),
        };
        let others = matches!(decision, "victory" | "give");
        for event in self.journal.iter().rev().take_while(|e| e["age"] == g.age) {
            let asks = |m: &&Value| {
                let (seat, kind) = (m["seat"].as_u64().expect("a seat") as usize, m["kind"].as_str());
                if (seat == i) == others || !matches!(kind, Some("build" | "free" | "wonder")) {
                    return false;
                }
                let player = &g.players[seat];
                let any = |effects: &[Effect]| effects.iter().any(|e| grants(decision, &e.power));
                if decision == "victory" {
                    m["name"] == "Telesilla"
                } else if kind == Some("wonder") {
                    let slot = m["stage"].as_u64().expect("a stage") as usize - 1;
                    let at = player
                        .built_slots
                        .iter()
                        .position(|&s| s == slot)
                        .expect("a built stage");
                    any(&player.stages_built[at].effects)
                } else {
                    // The Courtesans Guild asks for the Leader that it copied.
                    let name = m["name"].as_str().expect("a card");
                    let copied = player.copied_leaders.iter().filter(|_| name == "Courtesans Guild");
                    self.card(name).into_iter().chain(copied).any(|c| any(&c.effects))
                }
            };
            let short = |m: &Value| match m["kind"] == "wonder" {
                true => json!({ "seat": m["seat"], "stage": m["stage"] }),
                false => json!({ "seat": m["seat"], "card": m["name"] }),
            };
            let moves = event["moves"].as_array().expect("moves");
            let found: Vec<Value> = moves.iter().filter(asks).map(short).collect();
            if !found.is_empty() {
                return found;
            }
        }
        vec![]
    }

    /// The public record of a finished game, for its replay. `players` holds the name and the avatar of each seat.
    ///
    /// Seats must keep their order for the trades. There are no private hands, draft picks, seeds or account numbers.
    pub fn review(&self, players: Value) -> Value {
        let g = &self.game;
        let city = |(i, p): (usize, &Player)| {
            let mut city = json!({
                "name": p.name, "wonder": p.wonder.name, "wonder_side": p.wonder.side, "coins": p.coins, "debt": p.debt,
                "edifice_debt": p.edifice_debt.iter().sum::<i32>(), "score_breakdown": self.breakdown(i),
                "cards": names(&p.cards), "stages": p.built_slots.iter().map(|k| k + 1).collect::<Vec<_>>(),
            });
            if let Some(shipyard) = self.shipyard(i) {
                city["shipyard"] = shipyard;
            }
            city
        };
        json!({
            "phase": "finished", "opening": self.opening, "journal": self.journal,
            "draft_direction": if g.revision >= 4 { "right" } else { "left" }, "teams": g.teams, "players": players,
            "cities": g.players.iter().enumerate().map(city).collect::<Vec<_>>(),
        })
    }

    // -- the coach

    /// The option that a Medium bot would take, paid the cheapest way.
    pub fn practice_hint(&self, i: usize) -> usize {
        let pick = Bot::Medium.act(&self.game, i);
        let same = |o: &(usize, Offer)| o.1.action.kind == pick.kind && o.1.action.card.name == pick.card.name;
        let offers = self.game.offers(i).into_iter().enumerate().filter(same);
        offers.min_by_key(|(_, o)| o.cost).expect("an offered move").0
    }

    /// What the Expert would do in this seat, best first, and the chance of the seat to win.
    pub fn coach(&self, i: usize) -> Value {
        let g = &self.game;
        let (known, offers) = (expert::advice(g, i, g.options(i)), g.offers(i));
        let key = |a: &Action| (a.kind, a.card.name.clone(), a.stage, a.join, a.sail, a.freeze);
        let mut found: Vec<(_, usize, f64)> = vec![];
        for (share, action) in &known.shares {
            let same = offers.iter().enumerate().filter(|(_, o)| key(&o.action) == key(action));
            let (index, offer) = same.min_by_key(|(_, o)| o.cost).expect("an offered move");
            // A card that costs nothing anyway is one choice, with or without a free build. Keep the free build.
            let free = offer.action.kind == Kind::Free && offer.cost == 0;
            let kind = if free { Kind::Build } else { offer.action.kind };
            let price = if kind == Kind::Build { offer.cost } else { 0 };
            let choice = (price, key(&Action { kind, ..action.clone() }));
            match found.iter_mut().find(|f| f.0 == choice) {
                Some((_, at, sum)) => {
                    *sum += share;
                    if offer.action.kind == Kind::Build {
                        *at = index;
                    }
                }
                None => found.push((choice, index, *share)),
            }
        }
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        let shown = found
            .iter()
            .take(3)
            .enumerate()
            .take_while(|(k, f)| *k == 0 || f.2 >= 0.03);
        let moves: Vec<_> = shown
            .map(|(_, (_, index, share))| json!({ "index": index, "share": round(*share, 2) }))
            .collect();
        json!({ "chance": round(known.chance, 2).clamp(0.01, 0.99), "moves": moves })
    }

    // -- what a seat sees

    pub(crate) fn breakdown(&self, i: usize) -> Value {
        let score = self.game.score(i);
        let mut parts: Map<String, Value> = score.parts().into_iter().map(|(k, v)| (k.into(), json!(v))).collect();
        parts.insert("total".into(), json!(score.total()));
        Value::Object(parts)
    }

    /// A seat's Armada board: what each step costs, and everything that it won at sea.
    fn shipyard(&self, i: usize) -> Option<Value> {
        let p = &self.game.players[i];
        let shipyard = p.shipyard.as_ref()?;
        let by_track = |of: &dyn Fn(Track) -> Value| -> Map<String, Value> {
            Track::ALL.into_iter().map(|t| (t.name().into(), of(t))).collect()
        };
        let price = |step: &Price| match step {
            Price::Coins(coins) => json!(coins),
            Price::Resources(units) => units.iter().map(|r| r.name()).collect(),
        };
        Some(json!({
            "fleets": by_track(&|t| json!(p.fleets[t as usize])),
            "linked": shipyard.linked.name(),
            // Wonder stages move a fleet of choice, so none can be paid for.
            "free_fleets": p.island_powers(crate::cards::Island::FreeFleet) > 0,
            "costs": by_track(&|t| shipyard.costs[t as usize].iter().map(price).collect()),
            "naval": p.naval(), "level": p.commercial_level(), "tokens": p.naval_tokens, "islands": names(&p.islands),
            "boarded": p.boarded_by,
        }))
    }

    pub(crate) fn science(&self, i: usize) -> Value {
        let s = self.game.science_detail(i);
        let of = |symbols: &[usize]| symbols.iter().map(|&k| SYMBOLS[k]).collect::<Vec<_>>();
        let counts: Map<String, Value> = SYMBOLS
            .iter()
            .zip(s.counts)
            .map(|(k, n)| (k.to_string(), json!(n)))
            .collect();
        let sets = s.counts.iter().min();
        let mut detail = json!({ "counts": counts, "sets": sets, "bonus": s.set, "points": s.points });
        if let Some(swap) = s.swap {
            detail["swap"] = swap.map_or(json!([]), |(from, to, gain)| json!([SYMBOLS[from], SYMBOLS[to], gain]));
        }
        if let Some(k) = s.doubled {
            detail["doubled"] = json!(SYMBOLS[k]);
        }
        let free = (!s.free.is_empty()).then_some(s.free);
        for (key, symbols) in [("copied", s.copied), ("majority", s.majority), ("free", free)] {
            if let Some(symbols) = symbols {
                detail[key] = json!(of(&symbols));
            }
        }
        detail
    }

    /// Everything that is public about a city.
    fn city(&self, i: usize) -> Value {
        let g = &self.game;
        let p = &g.players[i];
        let mut made = p.production();
        let score = self.breakdown(i);
        made.extend(p.private_production().into_iter().filter(|slot| slot.0 != 0));
        // Tile 20 gives more of a resource than anything asks for, so the page shows it once.
        let count = |slot: &Slot| made.iter().filter(|s| *s == slot).count();
        let plenty: BTreeSet<&str> = made
            .iter()
            .filter(|s| count(s) >= PLENTY)
            .map(|s| resources(*s)[0])
            .collect();
        let shown = |slots: &[Slot]| {
            let once = |(k, slot): &(usize, &Slot)| {
                !slot.single() || !plenty.contains(resources(**slot)[0]) || !slots[..*k].contains(slot)
            };
            let slots = slots.iter().enumerate().filter(once);
            slots.map(|(_, slot)| resources(*slot)).collect::<Vec<_>>()
        };
        let by_color = Color::ALL.into_iter().map(|c| (c.name(), p.colored(c)));
        let by_symbol = SYMBOLS.into_iter().zip(p.science());
        let some = |counts: &mut dyn Iterator<Item = (&'static str, i32)>| -> Map<String, Value> {
            counts
                .filter(|(_, n)| *n > 0)
                .map(|(k, n)| (k.into(), json!(n)))
                .collect()
        };
        let guild =
            |(name, counts, points): (String, i32, i32)| json!({ "name": name, "counts": counts, "points": points });
        let slots: Vec<_> = p.built_slots.iter().zip(&p.built_variants).collect();
        let mut city = json!({
            "seat": i, "name": p.name, "coins": p.coins, "wonder": p.wonder.name, "wonder_side": p.wonder.side,
            "stages_built": p.stages_built.len(), "stages_total": p.wonder.stages.len(), "shields": p.shields(),
            "cards": names(&p.cards), "cards_by_color": some(&mut by_color.into_iter()),
            "science": some(&mut by_symbol.into_iter()), "score": score["total"], "tokens": p.tokens, "debt": p.debt,
            "diplomacy": p.diplomacy, "science_wilds": p.science_wilds(), "production": shown(&made),
            "trade_production": shown(&p.for_sale()), "score_breakdown": score, "copied_leaders": names(&p.copied_leaders),
            "stage_slots": slots, "science_detail": self.science(i),
            "guild_detail": g.guild_detail(i).into_iter().map(guild).collect::<Vec<_>>(), "board": self.board(i),
            "plenty": plenty, "tiles_laid": p.tiles_laid, "edifice_debt": p.edifice_debt.iter().sum::<i32>(),
            "passes_defeats": p.redirects_defeats(),
        });
        if let Some(shipyard) = self.shipyard(i) {
            city["shipyard"] = shipyard;
        }
        city
    }

    fn board(&self, i: usize) -> Value {
        let p = &self.game.players[i];
        let mut stages: Vec<Value> = vec![];
        for (k, forms) in p.slots.iter().enumerate() {
            let built = p.built_slots.iter().position(|&slot| slot == k);
            let forms: Vec<Stage> = match built {
                Some(at) => vec![(*p.stages_built[at]).clone()],
                None => forms.iter().map(|s| (**s).clone()).collect(),
            };
            let mut stage = if forms.is_empty() {
                json!({ "cost": "?", "effects": [] })
            } else {
                stage_info(&forms)
            };
            stage["index"] = json!(k + 1);
            stage["built"] = json!(built.is_some());
            if let Some(at) = built {
                // Only the back of the card under it, and never which card it is.
                let buried = &p.stage_cards[at];
                stage["back"] = match buried.color {
                    Color::White => json!("leader"),
                    _ => json!(buried.age.unwrap_or(3)),
                };
            }
            stages.push(stage);
        }
        let mut powers = effect_lines(&p.wonder.effects);
        if p.wonder.any_order {
            powers.push("Its stages may be built in any order.".into());
        }
        json!({
            "seat": i, "title": p.wonder.name, "powers": powers, "stages": stages,
            "produces": p.wonder.starting_resource.map_or("nothing", resource),
        })
    }

    /// One offered move as the page gets it.
    fn action(&self, i: usize, index: usize, offer: &Offer, paid: bool) -> Value {
        let (g, a) = (&self.game, &offer.action);
        let (name, kind) = (a.card.name.as_str(), a.kind);
        let pay = offer.pay.clone().unwrap_or_default();
        let detail = if offer.place > 0 {
            words(&self.stage(i, a.stage.expect("a stage")).1.effects)
        } else if offer.chain {
            "Chain".into()
        } else {
            String::new()
        };
        let mut data = json!({
            "index": index, "name": name, "kind": kind.name(), "stage": offer.place, "cost": offer.cost,
            "left": pay.left, "right": pay.right, "detail": detail,
        });
        if pay.far != [0, 0] {
            data["far"] = json!(pay.far);
        }
        if !pay.goods.is_empty() {
            data["goods"] = pay.goods.iter().map(|(s, r)| json!([s.name(), r.name()])).collect();
            if pay.goods.iter().any(|(s, _)| *s == Seller::Bank) {
                data["bank"] = json!(pay.total - pay.traded() - pay.far.iter().sum::<i32>());
            }
        }
        if offer.tax != 0 {
            data["tax"] = json!(offer.tax);
        }
        if offer.join != 0 {
            data["join"] = json!(offer.join);
        }
        for (key, value) in [
            ("gain", offer.gain.map(|n| json!(n))),
            ("tile", offer.tile.map(|n| json!(n))),
            ("sail", offer.sail.map(|t| json!(t.name()))),
        ] {
            if let Some(value) = value {
                data[key] = value;
            }
        }
        let number = || name.parse::<i32>().expect("a number");
        match g.decision {
            Decision::Loss | Decision::Victory => {
                let owed = || g.losses.iter().find(|(j, _)| *j == i).expect("a loss").1 - number();
                data["kind"] = json!(g.decision.name());
                data["value"] = json!(number());
                data["debt"] = json!(if g.decision == Decision::Loss { owed() } else { 0 });
            }
            Decision::Tile => {
                data["kind"] = json!("tile");
                data["tile"] = json!(number());
            }
            Decision::Choice => {
                data["kind"] = json!("choice");
                data["label"] = match g.question {
                    "island" | "give" | "take" => {
                        data["effects"] = json!(effect_lines(&self.card(name).expect("a card").effects));
                        json!(name)
                    }
                    "stage" => json!(self.stage_label(i, name, paid)),
                    question => json!(answer(question, name).0),
                };
            }
            Decision::EntombLeader => {
                let coins = a.card.cost.coins;
                data["points"] = json!(2 * if coins == 0 { 3 } else { coins });
            }
            Decision::Penalty => {
                data["kind"] = json!("penalty");
                data["loses"] = json!(g.points_lost(i, &a.card));
                if self.card(name).is_none() {
                    data["tokens"] = name
                        .split('+')
                        .map(|t| json!(t.parse::<i32>().expect("a token")))
                        .collect();
                }
            }
            _ => {}
        }
        data
    }

    fn stage_label(&self, i: usize, option: &str, paid: bool) -> String {
        let Ok(option) = option.parse() else {
            return "Build no stage".into();
        };
        let (slot, stage) = self.stage(i, option);
        let coins = self.game.cash_price(i, Some(option));
        let price = if paid {
            format!(" for {coins} coin{}", plural(coins))
        } else {
            String::new()
        };
        format!("Build stage {}{price}: {}", slot + 1, words(&stage.effects))
    }

    /// Whether and how a card can be built, for its label in the hand.
    fn build_hint(&self, i: usize, card: &Card, offers: &[Offer]) -> Value {
        let g = &self.game;
        let player = &g.players[i];
        let builds = offers
            .iter()
            .filter(|o| matches!(o.action.kind, Kind::Build | Kind::Free) && o.action.card.name == card.name);
        if let Some(o) = builds.min_by_key(|o| o.cost) {
            let reason = if o.chain && o.place == 0 {
                "chain"
            } else {
                o.action.kind.name()
            };
            let (left, right) = o.pay.as_ref().map_or((0, 0), |p| (p.left, p.right));
            return json!({ "reason": reason, "cost": o.cost, "left": left, "right": right });
        }
        if player.has(&card.name) {
            return json!({ "reason": "owned" });
        }
        if card.pays_stage() && player.stage_options().is_empty() {
            return json!({ "reason": "complete" });
        }
        let chained = g.chain_source(i, card).is_some();
        if chained || player.builds_free(card) {
            let tax = g.build_tax(card, chained);
            return json!({ "reason": "coins", "missing": [], "cost": tax, "short": tax - player.coins });
        }
        let (price, bank) = g.card_price(i, card, None);
        self.shortage(i, &price, player.resource_discount(Some(card.color)), bank)
    }

    /// Why the open stages cannot be built. They are never in the list of moves.
    fn blocked_stages(&self, i: usize) -> Vec<Value> {
        let g = &self.game;
        let player = &g.players[i];
        let options = player.stage_options();
        if options.is_empty() {
            let complete = player.stages_built.len() == player.slots.len();
            return vec![json!({ "reason": if complete { "complete" } else { "unavailable" } })];
        }
        let mut hints = vec![];
        for (k, &(slot, pick)) in options.iter().enumerate() {
            if g.stage_payment(i, Some(k)).is_some() {
                continue;
            }
            let stage = &player.slots[slot][pick];
            let (price, bank) = g.stage_price(&stage.cost);
            let mut hint = self.shortage(i, &price, player.resource_discount(None), bank);
            hint["stage"] = json!(slot + 1);
            // A copied stage can be one of several in the same place.
            if options.iter().filter(|o| o.0 == slot).count() > 1 {
                hint["variant"] = json!(words(&stage.effects));
            }
            hints.push(hint);
        }
        hints
    }

    /// The fewest resources that are missing. A slot of several resources pays for one unit only.
    fn shortage(&self, i: usize, price: &Cost, waivers: usize, bank: i32) -> Value {
        let units: Vec<Resource> = price
            .resources
            .iter()
            .flat_map(|&(r, n)| std::iter::repeat_n(r, n as usize))
            .collect();
        for count in 0..=units.len() {
            let pays = |missing: Vec<Resource>| {
                let left = |&(r, n): &(Resource, i32)| (r, n - missing.iter().filter(|&&m| m == r).count() as i32);
                let resources = price.resources.iter().map(left).filter(|(_, n)| *n > 0).collect();
                let pay = self.game.cheapest(i, &Cost { coins: 0, resources }, waivers)?;
                let missing: Vec<&str> = missing.iter().map(|r| r.name()).collect();
                Some((bank + pay.total, missing))
            };
            if let Some((cost, missing)) = combinations(&units, count).into_iter().filter_map(pays).min() {
                let reason = if count > 0 { "resources" } else { "coins" };
                let short = (cost - self.game.players[i].coins).max(0);
                return json!({ "reason": reason, "missing": missing, "cost": cost, "short": short });
            }
        }
        json!({ "reason": "unavailable" })
    }

    fn outlook(&self, i: usize, card: &Arc<Card>) -> Value {
        let Some(o) = self.game.outlook(i, card) else {
            return Value::Null;
        };
        let mut told = json!({ "points": o.points, "coins": o.coins, "science": o.science, "shields": o.shields });
        if o.ends_agrippina {
            told["ends"] = json!("Agrippina");
        }
        if let Some(counts) = o.counts {
            let counts: Map<String, Value> = counts.into_iter().map(|(j, n)| (j.to_string(), json!(n))).collect();
            told["counts"] = Value::Object(counts);
        }
        told
    }

    /// The Edifice projects, one for each Age. `holders` counts the pawns of each seat.
    pub fn projects(&self) -> Vec<Value> {
        let g = &self.game;
        let project = |p: &crate::edifice::Project| {
            let (e, penalty) = (&p.edifice, &p.edifice.penalty);
            let penalty = match penalty.color {
                Some(color) => json!({ "color": color.name() }),
                None if penalty.coins != 0 => json!({ "coins": penalty.coins }),
                None => json!({ "tokens": penalty.tokens }),
            };
            let holders: Vec<usize> = g.players.iter().map(|p| p.pawns[e.age as usize]).collect();
            json!({
                "name": e.name, "age": e.age, "cost": e.cost, "reward": effect_lines(&e.effects), "penalty": penalty,
                "pawns": p.pawns, "total": PAWNS[g.n], "state": p.state.name(), "holders": holders,
            })
        };
        g.projects.all.iter().map(project).collect()
    }

    /// The house rules. Only seat `i` sees its goal before the end.
    fn variants(&self, i: usize) -> Vec<(&'static str, Value)> {
        let (g, v) = (&self.game, &self.game.variants);
        let ambition = |i: usize| {
            let a = g.ambition(i);
            json!({ "name": a.name, "text": a.text, "now": a.now, "target": a.target, "met": a.met(), "points": AMBITION_POINTS })
        };
        let known = |(age, _): &(u8, &&str)| g.done() || *age <= g.age.max(1) + 1;
        let decree = |(age, key): (u8, &&str)| {
            let (_, name, text) = DECREES.iter().find(|d| d.0 == *key).expect("a decree");
            json!({ "age": age, "name": name, "text": text })
        };
        let siege = || {
            let next = (v.sieges.len() as u8 + 1).min(v.last_age);
            let past = v.sieges.iter().map(
                |s| json!({ "age": s.age, "strength": s.strength, "defense": s.defense, "held": s.held, "walls": s.walls }),
            );
            let defense: Vec<i32> = (0..g.n).map(|i| g.siege_defense(i)).collect();
            json!({
                "walls": v.walls, "strength": g.siege_strength(next), "age": next, "defense": defense,
                "past": past.collect::<Vec<_>>(),
            })
        };
        let goals = !v.goals.is_empty();
        let on = [
            ("quick", v.quick),
            ("ambitions", goals),
            ("decrees", !v.decrees.is_empty()),
            ("siege", v.siege),
        ];
        vec![
            ("variants", on.iter().filter(|o| o.1).map(|o| json!(o.0)).collect()),
            ("last_age", json!(v.last_age)),
            ("ambition", if goals { ambition(i) } else { Value::Null }),
            (
                "ambitions",
                if goals && g.done() {
                    (0..g.n).map(ambition).collect()
                } else {
                    Value::Null
                },
            ),
            ("decrees", (2u8..).zip(&v.decrees).filter(known).map(decree).collect()),
            ("siege", if v.siege { siege() } else { Value::Null }),
        ]
    }

    /// The Leaders that a seat holds but has not recruited, or has drafted so far.
    fn reserve(&self, i: usize) -> Vec<String> {
        if self.asks(&[Decision::Draft]) {
            let drafts = self.log.iter().filter(|step| step["decision"] == "draft");
            let pick = |step: &Value| step["moves"][i.to_string()][1].as_str().expect("a Leader").into();
            return drafts.map(pick).collect();
        }
        let hand = &self.game.players[i].leaders_hand;
        hand.iter().map(|c| c.name.clone()).collect()
    }

    /// A card as the page shows it here.
    fn card_info(&self, card: &Card) -> Value {
        let mut info = card_info(card);
        let revision = self.game.revision;
        let island = self.game.content.islands.iter().any(|c| c.name == card.name);
        let text = info["text"].as_array_mut().expect("lines");
        if let Some(help) = trade_help(&card.name).filter(|_| revision > 1) {
            text.truncate(1);
            text.push(json!(help));
        }
        if card.color == Color::White && card.cost.coins == 0 {
            text[0] = json!(if card.pays_stage() {
                "Cost: 1 coin for each resource of the Wonder stage"
            } else {
                "Cost: 1 coin per Age"
            });
        }
        if island {
            text.remove(0); // an island has no price
            info["color"] = json!("island");
        }
        info
    }

    /// The last moves in a few words, and the public events of each step, the newest first.
    fn recent(&self) -> (Vec<Value>, Vec<Value>) {
        let own = ["entomb_leader", "copy_leader", "loss", "victory", "penalty", "choice"];
        let (mut recent, mut events) = (vec![], vec![]);
        for (step, event) in self.log.iter().zip(&self.journal).rev() {
            let decision = step["decision"].as_str().expect("a decision");
            if matches!(decision, "draft" | "tile") {
                continue;
            }
            let short = |(i, a): (&String, &Value)| {
                let named = a[0] == "build" || a[0] == "free";
                let kind = if own.contains(&decision) {
                    json!(decision)
                } else {
                    a[0].clone()
                };
                json!([
                    i.parse::<usize>().expect("a seat"),
                    kind,
                    if named { a[1].clone() } else { json!("") }
                ])
            };
            recent.push(step["moves"].as_object().expect("moves").iter().map(short).collect());
            let mut event = event.clone();
            let private = [
                "decision",
                "moves",
                "changes",
                "timeout",
                "covered",
                "pile",
                "pile_delta",
                "points",
            ];
            event
                .as_object_mut()
                .expect("an event")
                .retain(|key, _| !private.contains(&key.as_str()));
            events.push(event);
        }
        (recent, events)
    }

    /// Everything that seat `i` may know. `pending` holds the choices of this turn, by seat.
    pub fn view(&self, i: usize, pending: &Map<String, Value>) -> Value {
        let g = &self.game;
        let turn = self.asks(&[Decision::Play, Decision::LastCard, Decision::Recruit]);
        let builds = turn || self.asks(&[Decision::LeaderBuild]);
        let mut offers = g.offers(i);
        // The page adds the number of moves to an index to freeze the hands as well.
        offers.retain(|o| !o.action.freeze);
        let paid = offers.iter().any(|o| o.action.card.name == "none");
        let shown = offers.iter().enumerate();
        let actions: Vec<Value> = shown.map(|(k, o)| self.action(i, k, o, paid)).collect();
        let whole_hand = turn || self.asks(&[Decision::Draft]);
        let mut hand: Vec<String> = vec![];
        if !offers.is_empty() && whole_hand {
            // Two copies of a card are two cards. A search of the discard pile offers each name once.
            hand = g.options(i).iter().map(|c| c.name.clone()).collect();
        } else if !self.asks(&[Decision::Loss, Decision::Victory, Decision::Tile, Decision::Choice]) {
            let penalty = self.asks(&[Decision::Penalty]);
            for o in offers.iter().filter(|o| o.action.kind != Kind::Skip) {
                let name = &o.action.card.name;
                if penalty && self.card(name).is_some() || !penalty && !hand.contains(name) {
                    hand.push(name.clone());
                }
            }
        }
        let different: BTreeSet<&String> = hand.iter().collect();
        let each = |of: &dyn Fn(&Arc<Card>) -> Value| -> Map<String, Value> {
            let card = |name: &&String| self.card(name).expect("a card of the hand");
            different
                .iter()
                .map(|name| (name.to_string(), of(card(name))))
                .collect()
        };
        let hints = if builds {
            each(&|c| self.build_hint(i, c, &offers))
        } else {
            Map::new()
        };
        let looks = builds || self.asks(&[Decision::DiscardBuild]);
        let outlook = if looks {
            each(&|c| self.outlook(i, c))
        } else {
            Map::new()
        };

        let reserve = self.reserve(i);
        let partner = g.teams.then_some(i ^ 1);
        // Partners may show each other their cards and Leaders. Tiles stay hidden.
        let partners = partner.filter(|_| !g.done()).map(|j| {
            let shares = self.asks(&[Decision::Play, Decision::LastCard, Decision::Draft]);
            let hand = if shares { names(g.options(j)) } else { vec![] };
            (hand, self.reserve(j))
        });
        let mut visible: BTreeSet<&str> = hand.iter().chain(&reserve).map(String::as_str).collect();
        if let Some((hand, reserve)) = &partners {
            visible.extend(hand.iter().copied().chain(reserve.iter().map(String::as_str)));
        }
        visible.extend(
            g.players
                .iter()
                .flat_map(|p| p.cards.iter().chain(&p.islands))
                .map(|c| c.name.as_str()),
        );
        if self.asks(&[Decision::Choice]) && matches!(g.question, "island" | "give" | "take") {
            visible.extend(names(g.options(i)));
        }
        let known = |name: &&str| {
            (
                name.to_string(),
                self.card_info(self.card(name).expect("a card of this game")),
            )
        };
        let cards: Map<String, Value> = visible.iter().map(known).collect();
        let prices = |seat: usize, side: Seller| -> Map<String, Value> {
            let sold = g.players[seat]
                .for_sale()
                .into_iter()
                .fold(0, |bits, slot| bits | slot.0);
            let price = |r: Resource| (r.name().to_string(), json!(g.players[i].price(side, r, true)));
            sorted(Slot(sold)).map(price).collect()
        };
        let tower = g.has("babel").then(|| {
            let active = g.visible_tiles();
            json!({ "spaces": g.tower_spaces(), "laid": g.tower.placed, "active": active, "mine": g.players[i].tiles })
        });
        let (recent, events) = self.recent();
        let (win, lose) = g.war_worth(g.age.max(1));
        let last_two = self.asks(&[Decision::Play]) && hand.len() == 2 && g.players[i].plays_last_card();
        let blocked = if turn && !hand.is_empty() {
            self.blocked_stages(i)
        } else {
            vec![]
        };
        let locked: Vec<usize> = pending.keys().map(|j| j.parse().expect("a seat")).collect();
        let mut view = json!({
            "cities": (0..g.n).map(|j| self.city(j)).collect::<Vec<_>>(),
            "can_freeze": !actions.is_empty() && g.can_freeze(i),
            "causes": if actions.is_empty() { vec![] } else { self.causes(i) },
            "actions": actions, "cards": cards, "hand": hand, "reserve": reserve, "partner": partner,
            "shown": partners.as_ref().map(|(hand, reserve)| json!({ "hand": hand, "reserve": reserve })),
            "age": g.age, "turn": g.turn + 1, "step": self.log.len(), "projects": self.projects(), "tower": tower,
            "can_join": self.asks(&[Decision::Play, Decision::LastCard]) && g.join_cost(i).is_some(),
            "recent": recent, "journal": self.journal, "opening": self.opening, "discard_size": g.discard_pile.len(),
            "extra_card": last_two, "current_chains": g.revision >= 4,
            "draft_direction": if g.revision >= 4 { "right" } else { "left" }, "events": events, "hints": hints,
            "outlook": outlook,
            "prices": { "left": prices(g.left(i), Seller::Left), "right": prices(g.right(i), Seller::Right) },
            "war": { "win": win, "lose": lose }, "blocked_stages": blocked, "acting": g.acting(),
            "decision": self.decision(), "question": if self.asks(&[Decision::Choice]) { g.question } else { "" },
            "locked": locked, "pick": pending.get(&i.to_string()),
        });
        for (key, value) in self.variants(i) {
            view[key] = value;
        }
        view
    }

    /// What anyone at the table can see, from the side of seat `i`, for people who only watch.
    pub fn public_view(&self, i: usize, pending: &Map<String, Value>) -> Value {
        let mut view = self.view(i, pending);
        for key in ["actions", "hand", "reserve", "causes", "blocked_stages"] {
            view[key] = json!([]);
        }
        for key in ["hints", "outlook"] {
            view[key] = json!({});
        }
        for key in ["can_freeze", "can_join", "extra_card"] {
            view[key] = json!(false);
        }
        for key in ["ambition", "partner", "shown", "pick"] {
            view[key] = Value::Null;
        }
        let cities = self.game.players.iter();
        let public: BTreeSet<&str> = cities
            .flat_map(|p| p.cards.iter().chain(&p.islands))
            .map(|c| c.name.as_str())
            .collect();
        let cards = view["cards"].as_object_mut().expect("cards");
        cards.retain(|name, _| public.contains(name.as_str()));
        if view["tower"].is_object() {
            view["tower"]["mine"] = json!([]);
        }
        view
    }
}

/// The score of every seat after each step of a saved game whose log has none.
///
/// The public log builds the cities again. None if they do not end on the recorded scores, as when Stonehenge
/// scores for a card that the log keeps secret.
pub fn past_points(review: &Value) -> Option<Vec<Vec<i32>>> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let all = ["base", "leaders", "cities", "wonderpack", "edifice", "promos"];
    let content = CONTENT.get_or_init(|| Arc::new(Content::load(&all)));
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let number = |v: &Value| v.as_i64().unwrap_or(0) as i32;
    let seat = |v: &Value| v.as_u64().map(|i| i as usize);
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let cities = list(&review["cities"]);
    let setups: Vec<_> = cities
        .iter()
        .map(|c| (text(&c["name"]), text(&c["wonder"]), text(&c["wonder_side"])))
        .collect();
    if setups
        .iter()
        .any(|(_, wonder, side)| content.wonder(wonder, side).is_none())
    {
        return None;
    }
    let mut game = Game::new(&setups, &["base"], content.clone(), 0);
    let mut built: HashMap<i32, Arc<crate::cards::Edifice>> = HashMap::new();
    let mut points = vec![];
    for (p, coins) in game.players.iter_mut().zip(list(&review["opening"])) {
        p.coins = number(&coins);
    }
    for event in list(&review["journal"]) {
        for m in list(&event["moves"]) {
            let p = game.players.get_mut(seat(&m["seat"])?)?;
            let name = text(&m["name"]);
            match m["kind"].as_str()? {
                "build" | "free" => p.cards.push(content.card(&name)?.clone()),
                "copy_leader" => p.copied_leaders.push(content.card(&name)?.clone()),
                "entomb_leader" => {
                    let card = p.remove_card(&name)?;
                    p.entombed.push(card);
                }
                "penalty" if !name.is_empty() => _ = p.remove_card(&name)?,
                "wonder" => {
                    let slot = seat(&m["stage"])?.checked_sub(1)?;
                    let forms = p.slots.get(slot)?;
                    let same = forms.iter().find(|s| json!(effect_lines(&s.effects)) == m["effects"]);
                    let stage = same.or(forms.first())?.clone();
                    p.pawns[seat(&event["age"])?] += m["join"].is_object() as usize;
                    p.built_slots.push(slot);
                    for effect in &stage.effects {
                        if let Power::ParticipationPawn { age } = effect.power {
                            p.pawns[age as usize] += 1;
                            p.edifices.extend(built.get(&(age as i32)).cloned());
                        }
                    }
                    p.stages_built.push(stage);
                }
                _ => {}
            }
        }
        for project in list(&event["edifices"]) {
            if project["kind"] == "built" {
                let edifice = content.edifices.iter().find(|e| project["name"] == e.name)?;
                built.insert(number(&project["age"]), edifice.clone());
                for i in list(&project["seats"]) {
                    game.players.get_mut(seat(&i)?)?.edifices.push(edifice.clone());
                }
            }
            for loss in list(&project["penalties"]) {
                if let Some(name) = loss["card"].as_str() {
                    game.players.get_mut(seat(&loss["seat"])?)?.remove_card(name)?;
                }
            }
        }
        for conflict in list(&event["conflicts"]) {
            for (p, tokens) in game.players.iter_mut().zip(list(&conflict["tokens"])) {
                p.tokens.extend(list(&tokens).iter().map(number));
            }
        }
        for change in list(&event["changes"]) {
            let p = game.players.get_mut(seat(&change["seat"])?)?;
            p.coins = change["balance"].as_i64().map_or(p.coins, |coins| coins as i32);
            p.debt += number(&change["debt"]);
            p.edifice_debt.push(number(&change["edifice_debt"]));
            p.tokens.extend(list(&change["gained"]).iter().map(number));
            for token in list(&change["returned"]) {
                crate::game::remove_token(&mut p.tokens, number(&token));
            }
        }
        points.push((0..game.n).map(|i| game.score(i).total()).collect::<Vec<_>>());
    }
    let last: Vec<i32> = (0..game.n).map(|i| game.score(i).total()).collect();
    let recorded: Vec<i32> = cities.iter().map(|c| number(&c["score_breakdown"]["total"])).collect();
    (last == recorded).then_some(points)
}
