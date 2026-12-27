//! The bots without a network: Easy, Medium, Hard, and the three with a taste.
//!
//! They use only what their seat may see. The order of every sum is the one of the Python server, because the last
//! bit of a sum can decide between two moves.

use crate::armada::{COINS, END, ISLANDS, POINTS as FLEET, TAX};
use crate::babel::POINTS as TILES;
use crate::cards::{Card, Color, Content, Counted, Effect, Island, Power, Resource, Scope, Slot, Tally};
use crate::expert::sum;
use crate::game::{victory, Action, Decision, Game, Kind};
use crate::leader_values::leader_value;
use crate::offers::Offer;
use crate::player::{made, Built, Track, LEVEL, NAVAL, SILENCED};
use crate::rng::Rng;
use crate::score::symbol_points;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub enum Bot {
    Easy(Box<Rng>),
    Medium,
    Hard(Taste),
}

/// What tells the Hard bot, the Warlord, the Merchant and the Scholar apart.
#[derive(Clone, Copy, Debug)]
pub struct Taste {
    /// For each point of conflict tokens that shields are expected to win.
    front: f64,
    /// Later conflicts can still be contested later.
    front_discount: f64,
    science: f64,
    /// The future of a symbol for a city that collects them.
    science_potential: f64,
    /// Stop after two sets, and do not start in Age III.
    science_rules: bool,
    coin: f64,
    trade: f64,
    production: f64,
    /// Coins beyond this many are worth less.
    coin_hoard: f64,
    coin_hoard_factor: f64,
}

const HARD: Taste = Taste {
    front: 0.9,
    front_discount: 0.6,
    science: 1.0,
    science_potential: 1.2,
    science_rules: true,
    coin: 0.35,
    trade: 0.62,
    production: 0.72,
    coin_hoard: 10.0,
    coin_hoard_factor: 0.6,
};

/// The weights that all of them share.
mod weight {
    pub const POINT: f64 = 0.89;
    /// Each card that this one makes free later.
    pub const CHAIN: f64 = 0.85;
    pub const STAGE: f64 = 0.46;
    /// What it costs to use the free build of this Age.
    pub const FREE_BUILD_USED: f64 = 2.11;
    /// What 3 coins or a stage are worth on the scale of the Leaders.
    pub const LEADER: f64 = 1.05;
    // Powers of the board
    pub const LAST_CARD: f64 = 3.4;
    pub const FREE_BUILD: f64 = 2.0;
    pub const DISCARD_BUILD: f64 = 3.2;
    pub const GUILD_COPY: f64 = 6.9;
    pub const SCIENCE_COPY: f64 = 1.5;
    pub const DIPLOMACY: f64 = 1.5;
    pub const LEADER_POWER: f64 = 0.5;
    /// A resource that the next stages need.
    pub const PLAN: f64 = 5.0;
    /// What the next owner of the hand would do with the card.
    pub const DENY: f64 = 0.1;
    /// Shields for each turn, before a city shows its pace.
    pub const FRONT_PRIOR: f64 = 0.25;
    /// The neighbor who passes the hand sees its cards first in Age III.
    pub const UPSTREAM: f64 = 0.6;
    /// What production is still worth on the last turn.
    pub const PRODUCTION_FLOOR: f64 = 0.15;
    /// What a card loses that nobody else wants, because it comes around again.
    pub const WHEEL: f64 = 0.35;
    pub const COMBO: f64 = 0.5;
    pub const COMBO_FUTURE: f64 = 0.35;
    /// A Leader that is not recruited yet.
    pub const IN_HAND: f64 = 0.5;
    /// A card that a neighbor's guild counts.
    pub const FEED: f64 = 0.15;
    /// How much of the stages that are not built yet counts already.
    pub const STAGE_ODDS: f64 = 0.3;
    pub const PACE_PRIOR: f64 = 0.15;
    /// Own production beyond this many units is worth less.
    pub const ENOUGH: f64 = 4.0;
    pub const SURPLUS: f64 = 0.3;
    /// A resource that no neighbor makes, or that both do.
    pub const UNIQUE: f64 = 0.3;
}

impl Bot {
    /// The bot for a saved level. Only Easy uses the random numbers.
    pub fn named(level: &str, rng: Rng) -> Option<Bot> {
        Some(match level {
            "random" => Bot::Easy(Box::new(rng)),
            "greedy" => Bot::Medium,
            "adaptive" => Bot::Hard(HARD),
            "warlord" => Bot::Hard(Taste {
                front: 2.6,
                front_discount: 0.9,
                science: 0.75,
                science_potential: 0.5,
                ..HARD
            }),
            "merchant" => Bot::Hard(Taste {
                coin: 0.6,
                trade: 1.6,
                coin_hoard: 24.0,
                coin_hoard_factor: 0.9,
                front: 0.5,
                production: 0.5,
                ..HARD
            }),
            "scholar" => Bot::Hard(Taste {
                science: 1.5,
                science_potential: 3.0,
                science_rules: false,
                front: 0.5,
                ..HARD
            }),
            _ => return None,
        })
    }

    pub fn choose(&mut self, game: &Game, seat: usize) -> Action {
        let action = self.pick(game, seat);
        Action {
            freeze: game.prefers_freeze(seat, &action),
            ..action
        }
    }

    fn pick(&mut self, game: &Game, seat: usize) -> Action {
        let action = match game.decision {
            Decision::Loss | Decision::Victory => return game.offers(seat).swap_remove(0).action,
            Decision::Choice => return game.answer(seat),
            Decision::Penalty => return best(moves(game, seat), |a| -game.points_lost(seat, &a.card)),
            Decision::Tile => {
                let tile = |a: &Action| a.card.name.parse().expect("a tile");
                return best(moves(game, seat), |a| game.tile_worth(seat, tile(a)));
            }
            _ => self.act(game, seat),
        };
        // The bots do not know the tower, the fleets and the projects, so these come after their choice.
        if game.prefers_tile(seat, &action) {
            let tiles = game.players[seat].tiles.iter().copied();
            let tile = best(tiles, |&t| game.tile_worth(seat, t));
            return Action::new(Kind::Tower, &action.card).staged(tile as usize);
        }
        let same: Vec<Offer> = game
            .offers(seat)
            .into_iter()
            .filter(|o| o.action.kind == action.kind && Arc::ptr_eq(&o.action.card, &action.card))
            .collect();
        if let Some(sailing) = game.prefers_fleet(seat, &same) {
            return sailing;
        }
        if action.kind != Kind::Wonder || game.projects.all.is_empty() {
            return action;
        }
        // Join whenever it can be paid, and do not let Ur take a pawn for a project that already failed.
        let options = game.players[seat].stage_options();
        let worst = |o: &Offer| {
            let (slot, pick) = options[o.action.stage.expect("a stage")];
            let pawns = game.players[seat].slots[slot][pick].effects.iter().filter_map(|e| {
                let Power::ParticipationPawn { age } = e.power else {
                    return None;
                };
                game.project(age).map(|p| p.state as i32)
            });
            (-pawns.sum::<i32>(), !o.action.join, o.cost)
        };
        same.into_iter().min_by_key(worst).expect("a stage to build").action
    }

    /// The choice among the cards themselves.
    pub(crate) fn act(&mut self, game: &Game, seat: usize) -> Action {
        let hand = game.options(seat);
        if let Bot::Hard(taste) = self {
            return Mind::new(game, seat, hand, taste).act();
        }
        let coins = |a: &Action| a.card.cost.coins;
        let legal = game.legal_actions(seat, hand);
        let of = |kind: Kind| legal.iter().filter(move |a| a.kind == kind).cloned();
        match game.decision {
            Decision::Draft | Decision::EntombLeader => return best(legal, coins),
            Decision::Recruit => {
                return if of(Kind::Build).next().is_some() {
                    best(of(Kind::Build), coins)
                } else {
                    best(of(Kind::Discard), |a| -coins(a))
                };
            }
            _ => {}
        }
        if let Bot::Easy(rng) = self {
            return rng.choice(&legal).clone();
        }
        // Medium: the most points and shields right now, and the cheaper of equals.
        let price = |card: &Card| {
            let price = game.card_payment(seat, card, None);
            price.map(|p| p.bank + p.pay.total)
        };
        // The paid builds come first, also among equals.
        let mut builds: Vec<Action> = of(Kind::Build).collect();
        for action in of(Kind::Free) {
            let again = game.decision == Decision::DiscardBuild;
            if again || price(&action.card).is_none_or(|p| p >= 2) {
                match builds.iter_mut().find(|a| a.card.name == action.card.name) {
                    Some(found) => *found = action,
                    None => builds.push(action),
                }
            }
        }
        if builds.is_empty() {
            let wonder = of(Kind::Wonder).next();
            return wonder
                .or_else(|| of(Kind::Discard).next())
                .unwrap_or_else(|| legal[0].clone());
        }
        best(builds, |a| {
            let effects = a.card.effects.iter();
            let points: i32 = effects
                .map(|e| game.victory_points(seat, &e.power) + shields(&e.power))
                .sum();
            (points, -price(&a.card).unwrap_or(0))
        })
    }
}

/// The first of the best, as Python's `max` has it.
fn best<T, K: PartialOrd>(from: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K) -> T {
    let keyed = from.into_iter().map(|x| (key(&x), x));
    let better = |a: (K, T), b: (K, T)| if b.0 > a.0 { b } else { a };
    keyed.reduce(better).expect("something to choose").1
}

fn moves(game: &Game, seat: usize) -> impl Iterator<Item = Action> {
    game.offers(seat).into_iter().map(|o| o.action)
}

fn shields(power: &Power) -> i32 {
    match power {
        Power::Military { shields } => *shields,
        _ => 0,
    }
}

fn is_science(power: &Power) -> bool {
    matches!(power, Power::Science { .. }) || matches!(power, Power::ScienceWild { count } if *count != 0)
}

/// What everyone sees of a city.
struct City {
    shields: i32,
    colors: [i32; 9],
    science: [i32; 3],
    wilds: i32,
    for_sale: Vec<Slot>,
}

/// The Hard bot at one decision.
pub struct Mind<'a> {
    game: &'a Game,
    seat: usize,
    hand: &'a [Arc<Card>],
    taste: &'a Taste,
    cities: Vec<City>,
    /// Units that the city makes each turn.
    production: Vec<Slot>,
    /// Card plays in an Age, and those left in the game with this one.
    per_age: i32,
    left: i32,
    played: i32,
    /// The effects of the stages that are not built yet.
    open_effects: Vec<&'a Power>,
    open_stages: usize,
    /// Resources that these stages need and the city does not make.
    needs: Vec<Resource>,
    /// What the city owns that counts something, and how much it matters.
    payoffs: Vec<(Power, f64)>,
}

impl<'a> Mind<'a> {
    pub fn new(game: &'a Game, seat: usize, hand: &'a [Arc<Card>], taste: &'a Taste) -> Mind<'a> {
        let city = |i: usize| City {
            shields: game.players[i].shields(),
            colors: Color::ALL.map(|c| game.players[i].colored(c)),
            science: game.players[i].science(),
            wilds: game.players[i].science_wilds(),
            for_sale: game.players[i].for_sale(),
        };
        let player = &game.players[seat];
        let per_age = if game.has("cities") { 7 } else { 6 };
        let (age, others) = (game.age.max(1) as i32, (hand.len() as i32 - 1).max(1));
        let this_age = if game.decision == Decision::Play {
            others
        } else {
            (per_age - game.turn as i32).max(1)
        };
        let mut production = player.production();
        production.extend(player.private_production());
        let built = |k: &usize| player.built_slots.contains(k);
        let open: Vec<usize> = (0..player.slots.len()).filter(|k| !built(k)).collect();
        let stages: Vec<_> = open.iter().filter_map(|&k| player.slots[k].first()).collect();
        let needs = Resource::ALL.into_iter().filter(|r| {
            let costs = stages.iter().flat_map(|s| &s.cost.resources);
            let most = costs.filter(|(needed, _)| needed == r).map(|(_, n)| *n).max();
            most.unwrap_or(0) > production.iter().filter(|slot| slot.has(*r)).count() as i32
        });
        let mut mind = Mind {
            game,
            seat,
            hand,
            taste,
            cities: (0..game.n).map(city).collect(),
            needs: needs.collect(),
            production,
            per_age,
            left: this_age + per_age * (3 - age).max(0),
            played: (age - 1) * per_age + (per_age - others).max(0),
            open_effects: stages.iter().flat_map(|s| &s.effects).map(|e| &e.power).collect(),
            open_stages: open.len(),
            payoffs: vec![],
        };
        let counting = |effects: &[Effect]| {
            let powers = effects.iter().map(|e| e.power.clone());
            powers.filter(counts).map(|p| (p, 1.0)).collect::<Vec<_>>()
        };
        let owned = player.cards.iter().chain(&player.copied_leaders);
        mind.payoffs.extend(printed(game, owned).into_iter().map(|p| (p, 1.0)));
        mind.payoffs.extend(counting(&player.wonder.effects));
        for k in 0..player.slots.len() {
            if let Some(at) = player.built_slots.iter().position(|&slot| slot == k) {
                mind.payoffs.extend(counting(&player.stages_built[at].effects));
            }
        }
        let held = printed(game, player.leaders_hand.iter());
        mind.payoffs.extend(held.into_iter().map(|p| (p, weight::IN_HAND)));
        mind
    }

    fn me(&self) -> &City {
        &self.cities[self.seat]
    }

    fn neighbors(&self) -> [&City; 2] {
        [self.game.left(self.seat), self.game.right(self.seat)].map(|i| &self.cities[i])
    }

    fn rivals(&self) -> impl Iterator<Item = &City> {
        let others = self.cities.iter().enumerate().filter(|(i, _)| *i != self.seat);
        others.map(|(_, city)| city)
    }

    fn points(&self, power: &Power) -> f64 {
        f64::from(self.game.victory_points(self.seat, power))
    }

    pub fn act(&self) -> Action {
        let legal = self.game.legal_actions(self.seat, self.hand);
        let leader = |a: &Action| leader_value(&a.card.name);
        match self.game.decision {
            Decision::Draft => return best(legal, leader),
            Decision::EntombLeader => return best(legal, |a| f64::from(2 * a.card.cost.coins) - leader(a)),
            Decision::Recruit => return self.recruit(legal),
            Decision::LeaderBuild | Decision::CopyLeader if legal.iter().any(|a| a.kind == Kind::Build) => {
                return best(legal.into_iter().filter(|a| a.kind == Kind::Build), leader);
            }
            _ => {}
        }
        best(self.values(legal), |(_, value)| *value).0
    }

    /// The best Leader, unless a stage or 3 coins are worth more. Then the worst Leader goes.
    fn recruit(&self, legal: Vec<Action>) -> Action {
        let value = |a: &Action| match a.kind {
            Kind::Build => weight::LEADER + leader_value(&a.card.name),
            Kind::Wonder => self.stage_value(),
            _ => 3.0 * self.taste.coin,
        };
        let most = legal.iter().map(value).fold(f64::NEG_INFINITY, f64::max);
        best(legal.into_iter().filter(|a| value(a) == most), |a| {
            leader_value(&a.card.name) * if a.kind == Kind::Build { 1.0 } else { -1.0 }
        })
    }

    /// Every move that is not a discard, and what it is worth. With discards only, what the next city would want.
    pub fn values(&self, legal: Vec<Action>) -> Vec<(Action, f64)> {
        let (discards, moves): (Vec<_>, Vec<_>) = legal.into_iter().partition(|a| a.kind == Kind::Discard);
        if moves.is_empty() {
            return discards
                .into_iter()
                .map(|a| {
                    let value = self.denial(&a.card);
                    (a, value)
                })
                .collect();
        }
        let stage = self.stage_value();
        let value = |a: &Action| match a.kind {
            Kind::Skip => 0.0,
            Kind::Wonder => stage + self.denial(&a.card),
            kind => {
                let (mut value, price) = self.card_value(&a.card);
                if kind == Kind::Free {
                    let again = self.game.decision == Decision::DiscardBuild;
                    let used = if again { 0.0 } else { weight::FREE_BUILD_USED };
                    value += price * self.taste.coin - used;
                }
                value -= value.max(0.0) * self.wheel(&a.card);
                value + self.denial(&a.card)
            }
        };
        moves
            .into_iter()
            .map(|a| {
                let value = value(&a);
                (a, value)
            })
            .collect()
    }

    /// How much a city would want a card.
    fn appeal(&self, card: &Card, city: &City) -> f64 {
        let mut appeal = f64::from(city.colors[card.color as usize]);
        for e in &card.effects {
            appeal += self.points(&e.power) * 0.5;
            appeal += f64::from(shields(&e.power)) * 1.5;
            match e.power {
                Power::Science { .. } => appeal += 3.0 + f64::from(city.science.iter().sum::<i32>()),
                Power::ScienceWild { count } if count != 0 => appeal += 3.0,
                _ => {}
            }
        }
        appeal
    }

    /// What it is worth to keep a card from the next owner of this hand.
    fn denial(&self, card: &Card) -> f64 {
        if self.game.decision != Decision::Play {
            return 0.0;
        }
        let next = self.neighbors()[(self.game.age == 2) as usize];
        weight::DENY * self.appeal(card, next)
    }

    /// The part of a card's value to give up because the card comes around again.
    fn wheel(&self, card: &Card) -> f64 {
        if self.game.decision != Decision::Play || self.hand.len() <= self.game.n {
            return 0.0;
        }
        let contest = self.rivals().map(|c| self.appeal(card, c)).fold(0.0, f64::max);
        weight::WHEEL * (1.0 - contest / 3.0).max(0.0)
    }

    /// The value of a card, and its price in coins.
    fn card_value(&self, card: &Card) -> (f64, f64) {
        let paid = self.game.card_payment(self.seat, card, None);
        let price = paid.as_ref().map_or(0.0, |p| f64::from(p.bank + p.pay.total));
        let chains = weight::CHAIN * card.chain_enables.len() as f64;
        let mut value = self.effects_value(&card.effects);
        value += chains;
        value -= price * self.taste.coin;
        for slot in card.effects.iter().flat_map(|e| made(&e.power)) {
            if self.needs.iter().any(|&r| slot.has(r)) {
                value += weight::PLAN;
            }
        }
        let later = f64::from((3 - self.game.age.max(1) as i32).max(0)) / 2.0; // a chain pays off in a later Age
        value -= chains * (1.0 - later);
        let chained = paid.is_some() && self.game.chain_source(self.seat, card).is_some();
        let traded = paid.is_some_and(|p| p.pay.traded() != 0);
        (value + self.adds(card, chained, traded) + self.future(card), price)
    }

    /// The value of the next stage.
    fn stage_value(&self) -> f64 {
        let player = &self.game.players[self.seat];
        let paid = self.game.stage_payment(self.seat, None).and_then(|p| p.stage);
        let Some((slot, pick)) = paid.or_else(|| player.stage_options().first().copied()) else {
            return f64::NEG_INFINITY;
        };
        let mut more = 0.0;
        for (power, weight) in &self.payoffs {
            if let Power::Tally(t) = power {
                if t.what == Counted::WonderStages && matches!(t.scope, Scope::Own | Scope::Both) {
                    more += weight * f64::from(t.vp_each) * weight::POINT;
                }
            }
        }
        weight::STAGE + self.effects_value(&player.slots[slot][pick].effects) + weight::COMBO * more
    }

    fn effects_value(&self, effects: &[Effect]) -> f64 {
        let taste = self.taste;
        let phase = {
            let total = 3 * self.per_age;
            let left = self.left.min(total);
            weight::PRODUCTION_FLOOR
                + (1.0 - weight::PRODUCTION_FLOOR) * f64::from(left - 1) / f64::from((total - 1).max(1))
        };
        let (mut value, mut arms) = (0.0, 0);
        for Effect { power, .. } in effects {
            value += self.points(power) * weight::POINT;
            arms += shields(power);
            value += self.coin_value(f64::from(self.game.coins_on_build(self.seat, power)));
            let slots = made(power);
            if !slots.is_empty() {
                value += taste.production * phase * self.scarcity(&slots);
            }
            if matches!(power, Power::Trade { .. }) {
                value += taste.trade * phase;
            }
        }
        if arms != 0 {
            value += taste.front * self.front_gain(f64::from(arms));
        }
        value += self.science_gain(effects) * taste.science;
        if effects.iter().any(|e| is_science(&e.power)) {
            value += taste.science_potential * self.science_potential();
        }
        value + self.power_value(effects)
    }

    fn coin_value(&self, coins: f64) -> f64 {
        let taste = self.taste;
        let room = (taste.coin_hoard - f64::from(self.game.players[self.seat].coins)).max(0.0);
        let plain = coins.min(room);
        (plain + (coins - plain) * taste.coin_hoard_factor) * taste.coin
    }

    /// Units of production: more for what no neighbor sells, less for a city that makes enough.
    fn scarcity(&self, slots: &[Slot]) -> f64 {
        let mut total = 0.0;
        for slot in slots {
            let sells = |city: &&City| city.for_sale.iter().any(|s| s.0 & slot.0 != 0);
            let sellers = self.neighbors().iter().filter(|c| sells(c)).count();
            total += 1.0 + weight::UNIQUE * (1.0 - sellers as f64);
        }
        let surplus = (self.production.len() as f64 - weight::ENOUGH).max(0.0);
        total / (1.0 + weight::SURPLUS * surplus)
    }

    /// The conflict tokens to expect from more shields, over all conflicts that are still to come.
    fn front_gain(&self, extra: f64) -> f64 {
        let (game, others) = (self.game, (self.hand.len() as i32 - 1).max(0));
        let age = (game.age as i32).clamp(1, 3);
        let turns = f64::from(self.per_age);
        let pace = |city: &City| {
            (f64::from(city.shields) + weight::FRONT_PRIOR * turns) / f64::from(self.played + self.per_age)
        };
        let planned = weight::STAGE_ODDS * f64::from(self.open_effects.iter().map(|p| shields(p)).sum::<i32>());
        // Conflicts matter most at a small table.
        let profile = [1.25, 1.15, 1.0, 0.75, 0.6].get(game.n - 3).copied().unwrap_or(1.0);
        // Before the cards of an Age are dealt, the Python bots take the other neighbor for the one who passes to them.
        let dealt = game.decks.len() >= game.age as usize;
        let upstream = if dealt {
            game.right(self.seat)
        } else {
            game.left(self.seat)
        };
        let mut gain = 0.0;
        for i in game.fronts(self.seat) {
            let (me, rival) = (self.me(), &self.cities[i]);
            let mut weight = 1.0 + (profile - 1.0);
            if game.age == 3 && i == upstream {
                weight *= weight::UPSTREAM;
            }
            for a in age..=3 {
                let until = f64::from((a - age) * self.per_age + others);
                let theirs = f64::from(rival.shields) + pace(rival) * until;
                let share = (until / f64::from((self.left - 1).max(1))).min(1.0);
                let mine = f64::from(me.shields) + pace(me) * until + planned * share;
                gain += weight
                    * self.taste.front_discount.powi(a - age)
                    * (tokens(mine + extra, theirs, a) - tokens(mine, theirs, a));
            }
        }
        gain
    }

    /// The points that symbols add now.
    fn science_gain(&self, effects: &[Effect]) -> f64 {
        let (mut after, mut wilds) = (self.me().science, 0);
        for e in effects {
            match e.power {
                Power::Science { symbol } => after[symbol as usize] += 1,
                Power::ScienceWild { count } => wilds += count,
                _ => {}
            }
        }
        f64::from(symbol_points(after, wilds, 7) - symbol_points(self.me().science, 0, 7))
    }

    fn science_potential(&self) -> f64 {
        let me = self.me();
        let mut mine = f64::from(me.science.iter().sum::<i32>() + me.wilds);
        mine += weight::STAGE_ODDS * self.open_effects.iter().filter(|p| is_science(p)).count() as f64;
        if self.taste.science_rules {
            let sets = me.science.into_iter().min().unwrap_or(0) + me.wilds;
            if sets >= 2 || self.game.age >= 3 && mine < 2.0 {
                return 0.0;
            }
        }
        let green: i32 = self.rivals().map(|c| c.colors[Color::Green as usize]).sum();
        let rivals = f64::from(green) / (self.game.n - 1) as f64;
        let future = f64::from(self.left - 1) / f64::from(3 * self.per_age);
        future * mine.min(4.0) / (1.0 + rivals)
    }

    /// Powers that score nothing by themselves.
    fn power_value(&self, effects: &[Effect]) -> f64 {
        let game = self.game;
        let ages = f64::from((4 - game.age.max(1) as i32).max(1));
        let mut value = 0.0;
        for e in effects {
            value += match e.power {
                Power::PlayLastCard => weight::LAST_CARD * ages,
                Power::FreeBuild { count } => weight::FREE_BUILD * ages * f64::from(count),
                Power::BuildFromDiscard { count, .. } => {
                    let pile = (game.discard_pile.len() as f64 / 8.0).min(1.0);
                    weight::DISCARD_BUILD * (0.4 + 0.6 * pile) * f64::from(count)
                }
                Power::CopyGuild { count } => {
                    let guilds = self.neighbors().iter().any(|c| c.colors[Color::Purple as usize] > 0);
                    let odds = match game.age {
                        _ if guilds => 1.0,
                        ..3 => 0.6,
                        _ => 0.3,
                    };
                    weight::GUILD_COPY * odds * f64::from(count)
                }
                Power::ScienceCopy { count } => weight::SCIENCE_COPY * f64::from(count),
                Power::LeaderDraw { count } => weight::LEADER_POWER * (f64::from(count) / 4.0),
                Power::ExtraRecruit { count } | Power::CopyLeader { count } => weight::LEADER_POWER * f64::from(count),
                Power::Diplomacy { .. } => {
                    let fronts = game.fronts(self.seat);
                    let stronger = fronts.iter().filter(|&&i| self.cities[i].shields > self.me().shields);
                    weight::DIPLOMACY * (0.5 + stronger.count() as f64)
                }
                _ => 0.0,
            };
        }
        value
    }

    /// What a card adds to what the city already owns, less what it gives to a neighbor's guild.
    fn adds(&self, card: &Card, chained: bool, traded: bool) -> f64 {
        let mut value = 0.0;
        for (power, weight) in &self.payoffs {
            match power {
                Power::Tally(t)
                    if t.what == Counted::Colors
                        && matches!(t.scope, Scope::Own | Scope::Both)
                        && t.colors.contains(&card.color) =>
                {
                    value += weight * f64::from(t.vp_each) * weight::POINT;
                }
                Power::BuildIncome {
                    coins,
                    color: Some(color),
                    via_chain,
                    after_trade,
                } if *color == card.color && (chained || !via_chain) && (traded || !after_trade) => {
                    value += weight * f64::from(*coins) * self.taste.coin;
                }
                Power::ColorSets { colors, vp_each } if colors.contains(&card.color) => {
                    let has = |c: &Color| self.me().colors[*c as usize];
                    let completes = Some(has(&card.color)) == colors.iter().map(has).min();
                    value += weight * f64::from(*vp_each) * weight::POINT * if completes { 1.0 } else { 0.2 };
                }
                _ => {}
            }
        }
        for i in [self.game.left(self.seat), self.game.right(self.seat)] {
            for power in printed(self.game, self.game.players[i].cards.iter()) {
                let Power::Tally(t) = power else { continue };
                if t.what == Counted::Colors
                    && matches!(t.scope, Scope::Neighbours | Scope::Both)
                    && t.colors.contains(&card.color)
                {
                    value -= weight::FEED * f64::from(t.vp_each) * weight::POINT;
                }
            }
        }
        weight::COMBO * value
    }

    /// Cards of some colors that a city will still add, at its pace so far.
    fn pace(&self, city: &City, colors: &[Color]) -> f64 {
        let has: i32 = colors.iter().map(|&c| city.colors[c as usize]).sum();
        let rate =
            (f64::from(has) + weight::PACE_PRIOR * f64::from(self.per_age)) / f64::from(self.played + self.per_age);
        rate * f64::from((self.left - 1).max(0))
    }

    /// What a card that counts something will still gain.
    fn future(&self, card: &Card) -> f64 {
        let mut value = 0.0;
        for e in &card.effects {
            match &e.power {
                Power::Tally(t) if matches!(t.what, Counted::Colors | Counted::WonderStages) => {
                    let own = matches!(t.scope, Scope::Own | Scope::Both);
                    let near = matches!(t.scope, Scope::Neighbours | Scope::Both);
                    let (left, right) = (self.game.left(self.seat), self.game.right(self.seat));
                    let units = if t.what == Counted::Colors {
                        let seats = own.then_some(self.seat).into_iter();
                        let seats = seats.chain(near.then_some([left, right]).into_iter().flatten());
                        sum(seats.map(|i| self.pace(&self.cities[i], &t.colors)))
                    } else {
                        let mut units = 0.0;
                        if own {
                            units += weight::STAGE_ODDS * self.open_stages as f64;
                        }
                        let open = |i: usize| {
                            let p = &self.game.players[i];
                            p.wonder.stages.len().saturating_sub(p.stages_built.len()) as f64
                        };
                        let near = near.then_some([left, right]).into_iter().flatten();
                        units + sum(near.map(|i| weight::STAGE_ODDS * open(i)))
                    };
                    value += f64::from(t.vp_each) * units * weight::POINT;
                }
                Power::BuildIncome { coins, color, .. } => {
                    let units = match color {
                        Some(color) => self.pace(self.me(), &[*color]),
                        None => 0.8 * f64::from((self.left - 1).max(0)),
                    };
                    value += f64::from(*coins) * units * self.taste.coin;
                }
                _ => {}
            }
        }
        weight::COMBO_FUTURE * value
    }
}

/// The effects that pay for each of something.
fn counts(power: &Power) -> bool {
    matches!(
        power,
        Power::Tally(_) | Power::BuildIncome { .. } | Power::ColorSets { .. }
    )
}

type Catalog = Arc<HashMap<String, Arc<Card>>>;

/// The effects of cards that pay for each of something. The bots read the newest cards, also in a game with older ones.
fn printed<'c>(game: &Game, cards: impl Iterator<Item = &'c Arc<Card>>) -> Vec<Power> {
    static KNOWN: Mutex<Vec<(Vec<String>, Catalog)>> = Mutex::new(vec![]);
    let of = |card: &Card| -> Vec<Power> {
        let powers = card.effects.iter().map(|e| &e.power);
        powers.filter(|p| counts(p)).cloned().collect()
    };
    if game.revision >= 7 {
        return cards.flat_map(|c| of(c)).collect();
    }
    let mut known = KNOWN.lock().expect("no crash");
    let at = known
        .iter()
        .position(|(e, _)| *e == game.expansions)
        .unwrap_or_else(|| {
            let names: Vec<&str> = game.expansions.iter().map(String::as_str).collect();
            let all = Content::load(&names).cards.into_iter();
            known.push((
                game.expansions.clone(),
                Arc::new(all.map(|c| (c.name.clone(), c)).collect()),
            ));
            known.len() - 1
        });
    let catalog = known[at].1.clone();
    drop(known);
    cards.filter_map(|c| catalog.get(&c.name)).flat_map(|c| of(c)).collect()
}

/// The token to expect from a conflict, with some doubt about the shields.
fn tokens(mine: f64, theirs: f64, age: i32) -> f64 {
    let odds = |gap: f64| 1.0 / (1.0 + (-gap).exp());
    odds(mine - theirs - 0.5) * f64::from(victory(age as u8)) + -odds(theirs - mine - 0.5)
}

/// What a card would give a seat right now.
#[derive(Clone, Debug)]
pub struct Outlook {
    pub points: i32,
    pub coins: i32,
    /// The science points before and after.
    pub science: [i32; 2],
    pub shields: i32,
    /// Agrippina scores only while she is the only Leader, and this would be the second one.
    pub ends_agrippina: bool,
    /// What the card counts, by seat.
    pub counts: Option<Vec<(usize, i32)>>,
}

/// The parts of a move that the bots add to their choice of a card.
impl Game {
    pub fn outlook(&self, i: usize, card: &Arc<Card>) -> Option<Outlook> {
        if self.players[i].has(&card.name) {
            return None;
        }
        let paid = if self.decision == Decision::DiscardBuild {
            None
        } else {
            self.card_payment(i, card, None)
        };
        let built = Built {
            color: Some(card.color),
            via_chain: paid.is_some() && self.chain_source(i, card).is_some(),
            neighbors_traded: paid.map_or(0, |p| self.sellers(&p.pay)),
        };
        let mut then = self.clone();
        then.players[i].cards.push(card.clone());
        let powers = || card.effects.iter().map(|e| &e.power);
        let mut coins = powers().map(|p| then.coins_on_build(i, p)).sum::<i32>() + then.build_coins(i, &built);
        let player = &mut then.players[i];
        let mut token = |player: &mut crate::player::Player, value: i32| {
            player.tokens.push(value);
            coins += if value > 0 { player.coins_per_victory() } else { 0 };
        };
        for power in powers() {
            match power {
                Power::GainToken { value } => token(player, *value),
                Power::CashDefeats { coins_each } => {
                    let defeats = player.tokens.iter().filter(|&&t| t < 0).count() as i32;
                    player.coins += coins_each * defeats;
                    player.tokens.retain(|&t| t >= 0);
                }
                _ => {}
            }
        }
        if card.name == "Nitocris" {
            token(player, victory(self.age));
        }
        if card.name == "Telesilla" {
            player.tokens.retain(|&t| t > 0);
        }
        coins += player.coins - self.players[i].coins;
        player.coins = self.players[i].coins;
        let (before, after) = (self.score(i), then.score(i));
        let leaders: Vec<_> = then.players[i]
            .cards
            .iter()
            .filter(|c| c.color == Color::White)
            .collect();
        let tally = powers().find_map(|p| if let Power::Tally(tally) = p { Some(tally) } else { None });
        let counts = |tally: &Tally| {
            let cities = then.cities(i, tally.scope).into_iter();
            cities.map(|j| (j, then.metric(j, tally))).collect()
        };
        Some(Outlook {
            points: after.total() - before.total(),
            coins: coins + (coins > 0 && then.extra_coin(i)) as i32,
            science: [before.science, after.science],
            shields: then.players[i].shields() - self.players[i].shields(),
            ends_agrippina: leaders.len() == 2 && leaders[0].name == "Agrippina",
            counts: tally.map(counts),
        })
    }

    /// A bot keeps its hand once, when a second card in it is worth many points right now.
    fn prefers_freeze(&self, i: usize, action: &Action) -> bool {
        let second = |c: &&Arc<Card>| !Arc::ptr_eq(c, &action.card) && self.can_build_card(i, c);
        let good = |c: &Arc<Card>| self.outlook(i, c).is_some_and(|gain| gain.points >= 5);
        self.can_freeze(i) && self.options(i).iter().filter(second).any(good)
    }

    /// The points that an Edifice penalty takes: those of a card, or of the military tokens that it names.
    pub(crate) fn points_lost(&self, i: usize, card: &Arc<Card>) -> i32 {
        let Some(at) = self.players[i].cards.iter().position(|c| Arc::ptr_eq(c, card)) else {
            let tokens = card.name.split('+').map(|t| t.parse::<i32>().expect("a token"));
            return tokens.sum();
        };
        let mut then = self.clone();
        then.players[i].cards.remove(at);
        self.score(i).total() - then.score(i).total()
    }

    /// The same move with a fleet, if that is worth more than its price in coins.
    fn prefers_fleet(&self, i: usize, same: &[Offer]) -> Option<Action> {
        let sails = same.iter().filter(|o| o.sail.is_some());
        let sail = sails.min_by_key(|o| o.cost)?;
        let plain = same.iter().filter(|o| o.sail.is_none()).map(|o| o.cost).min();
        let extra = if sail.action.kind == Kind::Discard {
            3
        } else {
            sail.cost - plain.expect("the move without a fleet")
        };
        let worth = self.fleet_worth(i, sail.sail.expect("a fleet"));
        (worth > f64::from(extra) / 3.0).then(|| sail.action.clone())
    }

    /// Roughly the points of one more space on a track.
    fn fleet_worth(&self, i: usize, track: Track) -> f64 {
        let player = &self.players[i];
        let now = player.fleets[track as usize];
        if now == END {
            return 0.0;
        }
        let gain = f64::from(player.island_powers(Island::Income)) / 3.0;
        let step = |of: &[i32; 7]| f64::from(of[now + 1] - of[now]);
        match track {
            Track::Red => gain + 1.5 * step(&NAVAL),
            Track::Yellow => {
                let (coins, tax) = (f64::from(COINS[now + 1]), f64::from(TAX[now + 1]));
                gain + coins / 3.0 + tax / 2.0 + f64::from(LEVEL[now + 1]) - f64::from(LEVEL[now])
            }
            Track::Blue => gain + f64::from(FLEET[now + 1]) - f64::from(FLEET[now]),
            Track::Green => {
                let level = ISLANDS[now + 1..].iter().find(|&&level| level > 0);
                gain + 1.0 + f64::from(*level.expect("an island ahead")) / 2.0
            }
        }
    }

    /// The points of an island now, and roughly what it gives later.
    fn island_worth(&self, i: usize, name: &str) -> f64 {
        let card = self.content.islands.iter().find(|c| c.name == name).expect("an island");
        let mut then = self.clone();
        then.players[i].islands.push(card.clone());
        let mut gain = f64::from(then.score(i).total() - self.score(i).total());
        for Effect { power, .. } in &card.effects {
            gain += match power {
                Power::Naval { strength } => 1.5 * f64::from(*strength),
                Power::AdvanceFleet { fleet, count } => 1.5 * f64::from(count + fleet.is_some() as i32),
                Power::Military { shields } => 1.5 * f64::from(*shields),
                Power::FleetPower { .. } | Power::Special { .. } => 2.0,
                power if !made(power).is_empty() => 3.0,
                _ => 0.0,
            };
        }
        gain
    }

    /// Whether a bot lays a tile instead of its move.
    fn prefers_tile(&self, i: usize, action: &Action) -> bool {
        let player = &self.players[i];
        if player.tiles.is_empty() || !self.can_lay(i, player.tiles[0]) {
            return false;
        }
        if action.kind == Kind::Discard {
            return player.coins > 1 || self.age == 3; // 3 coins are worth 1 point, a tile at least 2
        }
        if self.age < 3 || action.kind != Kind::Build || action.card.color == Color::Red {
            return false;
        }
        let gain = self.outlook(i, &action.card).expect("a new card");
        let paid = self.card_payment(i, &action.card, None).expect("a legal build");
        // Later tiles score more, so count on as many as there are turns for.
        let more = player.tiles.len().min(self.last_turn - self.turn + 1);
        let worth = f64::from(TILES[player.tiles_laid + more] - TILES[player.tiles_laid]) / more as f64;
        worth > f64::from(gain.points) + f64::from(gain.coins - paid.bank - paid.pay.total) / 3.0
    }

    /// How much more a tile helps this seat than the average opponent.
    fn tile_worth(&self, seat: usize, tile: u8) -> f64 {
        let gain = |i: usize| {
            let p = &self.players[i];
            let count = |n: usize| n as i32;
            let wars = |sign: i32| {
                let fronts = self.fronts(i).into_iter();
                count(
                    fronts
                        .filter(|&j| (p.shields() - self.players[j].shields()).signum() == sign)
                        .count(),
                )
            };
            let single = || {
                let of = |c: &Card| c.effects.iter().flat_map(|e| made(&e.power)).collect::<Vec<_>>();
                let one = |c: &&Arc<Card>| c.color == Color::Brown && matches!(of(c)[..], [slot] if slot.single());
                count(p.cards.iter().filter(one).count())
            };
            match tile {
                3 => single() - p.colored(Color::Brown),
                4 => -count(p.cards.iter().filter(|c| SILENCED.contains(&c.name.as_str())).count()),
                9 | 11 => -count(p.production().len()),
                10 | 12 => count(p.production().len()),
                15 => count(p.slots.len()) - count(p.stages_built.len()),
                16 => count(p.stages_built.len()) - count(p.slots.len()),
                19 => -wars(1),
                20 => single(),
                22 => -wars(-1),
                _ => 0,
            }
        };
        let others: Vec<i32> = (0..self.n)
            .filter(|&i| i != seat && !(self.teams && i == seat ^ 1))
            .map(gain)
            .collect();
        f64::from(gain(seat)) - f64::from(others.iter().sum::<i32>()) / others.len() as f64
    }

    /// A bot's pick among named answers.
    fn answer(&self, seat: usize) -> Action {
        let moves: Vec<Action> = moves(self, seat).collect();
        let named = |name: &str| {
            let found = moves.iter().find(|a| a.card.name == name);
            found.expect("an answer").clone()
        };
        let track = |name: &str| Track::ALL.into_iter().find(|t| t.name() == name).expect("a fleet");
        let me = &self.players[seat];
        match self.question {
            "fleet" => best(moves, |a| self.fleet_worth(seat, track(&a.card.name))),
            "island" => best(moves, |a| self.island_worth(seat, &a.card.name)),
            "naval" => {
                let mut others = (0..self.n).filter(|&i| i != seat);
                let last = others.all(|i| me.naval() < self.players[i].naval());
                named(if last { "stay" } else { "fight" })
            }
            "give" => best(moves, |a| -leader_value(&a.card.name)),
            "take" => best(moves, |a| leader_value(&a.card.name)),
            "stage" => moves[0].clone(),
            _ => {
                let (win, lose) = self.war_worth(self.age);
                let gain = |i: usize| match me.shields() - self.players[i].shields() {
                    1.. => win,
                    0 => 0,
                    _ => -lose,
                };
                let all: i32 = self.fronts(seat).into_iter().map(gain).sum();
                named(if all > 0 { "twice" } else { "none" })
            }
        }
    }

    /// What Medium would do, as the cheapest of the offered moves.
    pub fn practice_hint(&self, seat: usize) -> usize {
        let pick = Bot::Medium.act(self, seat);
        let offers = self.offers(seat).into_iter().enumerate();
        let same = offers.filter(|(_, o)| o.action.kind == pick.kind && o.action.card.name == pick.card.name);
        same.min_by_key(|(_, o)| o.cost).expect("a legal move").0
    }
}

/// What a Hard bot makes of each move, in the order of the legal ones. Empty for the other bots.
pub fn values(level: &str, game: &Game, seat: usize) -> Vec<f64> {
    let Some(Bot::Hard(taste)) = Bot::named(level, Rng::new(0u64)) else {
        return vec![];
    };
    let hand = game.options(seat);
    let values = Mind::new(game, seat, hand, &taste).values(game.legal_actions(seat, hand));
    values.into_iter().map(|(_, value)| value).collect()
}
