//! What every city scores.

use crate::armada::POINTS as FLEET;
use crate::babel::POINTS as TILES;
use crate::cards::{Card, Color, Counted, Effect, Power, Scope, Tally};
use crate::edifice::combinations;
use crate::game::Game;
use crate::player::{made, Track};
use crate::variants::AMBITION_POINTS;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
    pub military: i32,
    pub treasury: i32,
    pub wonders: i32,
    pub civilian: i32,
    pub commercial: i32,
    pub guilds: i32,
    pub science: i32,
    /// White cards, and Leaders copied with the Courtesans Guild.
    pub leaders: i32,
    /// Black cards.
    pub cities: i32,
    pub fleet: i32,
    pub naval: i32,
    pub islands: i32,
    pub babel: i32,
    /// Projects less their debt, so it can be below 0.
    pub edifices: i32,
    /// The secret goal, in games that have one.
    pub ambitions: Option<i32>,
}

impl Score {
    pub fn parts(&self) -> Vec<(&'static str, i32)> {
        let mut parts = vec![
            ("military", self.military),
            ("treasury", self.treasury),
            ("wonders", self.wonders),
            ("civilian", self.civilian),
            ("commercial", self.commercial),
            ("guilds", self.guilds),
            ("science", self.science),
            ("leaders", self.leaders),
            ("cities", self.cities),
            ("fleet", self.fleet),
            ("naval", self.naval),
            ("islands", self.islands),
            ("babel", self.babel),
            ("edifices", self.edifices),
        ];
        parts.extend(self.ambitions.map(|points| ("ambitions", points)));
        parts
    }

    pub fn total(&self) -> i32 {
        self.parts().iter().map(|(_, points)| points).sum()
    }
}

/// Tablets, gears and compasses.
type Symbols = [i32; 3];

/// Points for symbols: each count squared, and the sets. A wild symbol becomes what scores most.
pub(crate) fn symbol_points(counts: Symbols, wilds: i32, set: i32) -> i32 {
    let score = |t: i32, g: i32, c: i32| t * t + g * g + c * c + set * t.min(g).min(c);
    let splits = (0..=wilds).flat_map(|t| (0..=wilds - t).map(move |g| (t, g, wilds - t - g)));
    splits
        .map(|(t, g, c)| score(counts[0] + t, counts[1] + g, counts[2] + c))
        .max()
        .unwrap_or(0)
}

fn plus(mut counts: Symbols, symbol: usize) -> Symbols {
    counts[symbol] += 1;
    counts
}

fn with(counts: Symbols, extra: &[usize]) -> Symbols {
    extra.iter().fold(counts, |counts, &k| plus(counts, k))
}

fn symbol(power: &Power) -> Option<usize> {
    match power {
        Power::Science { symbol } => Some(*symbol as usize),
        _ => None,
    }
}

/// Symbols to score, and what Aganice took away and Enheduanna doubled in them.
#[derive(Clone, Copy)]
struct Set {
    symbols: Symbols,
    wilds: i32,
    removed: Option<usize>,
    doubled: Option<usize>,
}

/// Where the science points of a city come from. Symbols are 0 for a tablet, 1 for a gear and 2 for a compass.
#[derive(Clone, Debug)]
pub struct Science {
    pub counts: [i32; 3],
    /// The points of each set.
    pub set: i32,
    pub points: i32,
    /// With Aganice: what she replaced by what and the points that this gave, or nothing.
    pub swap: Option<Option<(usize, usize, i32)>>,
    pub doubled: Option<usize>,
    pub copied: Option<Vec<usize>>,
    pub majority: Option<Vec<usize>>,
    /// Symbols of free choice.
    pub free: Vec<usize>,
}

/// The symbols that a city has most of.
fn leading(counts: Symbols) -> impl Iterator<Item = usize> {
    let most = counts.into_iter().max().unwrap_or(0);
    (0..3).filter(move |&k| counts[k] == most)
}

impl Game {
    /// How much a city has of something.
    pub fn count(&self, i: usize, what: Counted) -> i32 {
        let player = &self.players[i];
        let tokens = |is: fn(&&i32) -> bool| player.tokens.iter().filter(is).count() as i32;
        match what {
            Counted::WonderStages => player.stages_built.len() as i32,
            Counted::DefeatTokens => tokens(|t| **t < 0),
            Counted::VictoryTokens => tokens(|t| **t > 0),
            Counted::Tokens => player.tokens.len() as i32,
            Counted::Coins => player.coins / 3,
            Counted::Colors | Counted::ResourceSymbols => 0,
        }
    }

    pub(crate) fn metric(&self, i: usize, tally: &Tally) -> i32 {
        let player = &self.players[i];
        let cards = player.cards.iter().filter(|c| tally.colors.contains(&c.color));
        match (tally.what, tally.token_value, tally.resource) {
            (Counted::Colors, ..) => cards.count() as i32,
            (Counted::ResourceSymbols, _, Some(resource)) => {
                let slots = cards.flat_map(|c| &c.effects).flat_map(|e| made(&e.power));
                slots.filter(|slot| slot.has(resource)).count() as i32
            }
            (Counted::VictoryTokens, Some(value), _) => player.tokens.iter().filter(|&&t| t == value).count() as i32,
            (what, ..) => self.count(i, what),
        }
    }

    pub fn tally(&self, i: usize, tally: &Tally) -> i32 {
        self.cities(i, tally.scope)
            .into_iter()
            .map(|j| self.metric(j, tally))
            .sum()
    }

    /// The points of one effect, before a limit that is printed on the card.
    pub fn uncapped_points(&self, i: usize, power: &Power) -> i32 {
        let player = &self.players[i];
        match power {
            Power::VictoryPoints { points } => *points,
            Power::Tally(tally) if tally.vp_each != 0 => tally.vp_each * self.tally(i, tally),
            Power::BuriedColor {
                vp_each,
                scope,
                color: Some(color),
            } if self.finished => {
                let cities = self.cities(i, *scope).into_iter();
                vp_each * cities.map(|j| self.players[j].colored(*color)).sum::<i32>()
            }
            Power::ColorSets { colors, vp_each } => {
                vp_each * colors.iter().map(|&c| player.colored(c)).min().unwrap_or(0)
            }
            Power::ColorVariety { vp_each } => {
                let has = |c: &&Color| **c != Color::White && player.colored(**c) > 0;
                vp_each * Color::ALL.iter().filter(has).count() as i32
            }
            Power::PawnSet { points } if player.pawns[1..].iter().all(|&n| n > 0) => *points,
            Power::FewerVictories { points } => (points - self.count(i, Counted::VictoryTokens)).max(0),
            Power::TileRewards { vp_each, .. } => vp_each * player.tiles_laid as i32,
            Power::CommercialPoints { vp_each } => vp_each * player.commercial_level(),
            Power::IslandPoints { vp_each } => vp_each * player.islands.len() as i32,
            Power::BestColor => {
                let colors = Color::ALL.into_iter().filter(|&c| c != Color::White);
                colors.map(|c| player.colored(c)).max().unwrap_or(0)
            }
            _ => 0,
        }
    }

    pub fn victory_points(&self, i: usize, power: &Power) -> i32 {
        let points = self.uncapped_points(i, power);
        match power {
            Power::Tally(Tally { limit: Some(limit), .. }) => points.min(*limit),
            _ => points,
        }
    }

    fn points(&self, i: usize, effects: &[Effect]) -> i32 {
        effects.iter().map(|e| self.victory_points(i, &e.power)).sum()
    }

    /// The Decorators Guild scores for a complete Wonder.
    fn decorated(&self, i: usize) -> bool {
        self.players[i].stages_built.len() == self.players[i].slots.len()
    }

    pub fn score(&self, i: usize) -> Score {
        let p = &self.players[i];
        let mut s = Score {
            military: p.tokens.iter().sum(),
            treasury: p.coins.div_euclid(3) - p.debt,
            wonders: p.stages_built.iter().map(|stage| self.points(i, &stage.effects)).sum(),
            babel: TILES[p.tiles_laid],
            edifices: p.edifices.iter().map(|x| self.points(i, &x.effects)).sum::<i32>()
                - p.edifice_debt.iter().sum::<i32>(),
            ..Score::default()
        };
        let worth = |card: &Arc<Card>| if card.cost.coins == 0 { 3 } else { card.cost.coins };
        s.wonders += p.entombed.iter().map(|card| 2 * worth(card)).sum::<i32>();
        let (copied, repeated, symbols, wilds) = self.extra_guilds(i);
        s.guilds += copied;
        s.edifices += repeated;
        for card in &p.cards {
            let mut points = self.points(i, &card.effects);
            if card.color == Color::Purple && p.shipyard.is_some() {
                points = points.min(10);
            }
            *match card.color {
                Color::Blue => &mut s.civilian,
                Color::Purple => &mut s.guilds,
                Color::White => &mut s.leaders,
                Color::Black => &mut s.cities,
                _ => &mut s.commercial,
            } += points;
        }
        s.leaders += p
            .copied_leaders
            .iter()
            .map(|card| self.points(i, &card.effects))
            .sum::<i32>();
        if p.has("Decorators Guild") && self.decorated(i) {
            s.guilds += 7;
        }
        if p.shipyard.is_some() {
            s.fleet = FLEET[p.fleets[Track::Blue as usize]];
            s.naval = p.naval_tokens.iter().sum();
            s.islands = p.islands.iter().map(|card| self.points(i, &card.effects)).sum();
        }
        s.science = self.science_points(i, symbols, wilds);
        s.leaders += self.leader_points(i);
        if !self.variants.goals.is_empty() {
            s.ambitions = Some(if self.finished && self.ambition(i).met() {
                AMBITION_POINTS
            } else {
                0
            });
        }
        s
    }

    /// The seat with the most points, and then the most coins. Partners add theirs up.
    pub fn winner(&self) -> usize {
        let key = |i: usize| {
            let seats = if self.teams { vec![i, i ^ 1] } else { vec![i] };
            let sum = |of: &dyn Fn(usize) -> i32| seats.iter().map(|&k| of(k)).sum::<i32>();
            (sum(&|k| self.score(k).total()), sum(&|k| self.players[k].coins))
        };
        (0..self.n).rev().max_by_key(|&i| key(i)).expect("a player")
    }

    /// Leaders that score by name.
    fn leader_points(&self, i: usize) -> i32 {
        let p = &self.players[i];
        if !p.cards.iter().chain(&p.copied_leaders).any(|c| c.color == Color::White) {
            return 0;
        }
        let mut points = 0;
        if p.leads("Gorgo") {
            points += [1, 3, 5]
                .map(|v| v * (p.tokens.iter().filter(|&&t| t == v).count() as i32 / 2))
                .iter()
                .sum::<i32>();
        }
        if p.leads("Agrippina") && !p.cards.iter().any(|c| c.color == Color::White && c.name != "Agrippina") {
            points += 7;
        }
        if p.leads("Cynisca") && !p.tokens.contains(&-1) {
            points += 6;
        }
        let most = [
            ("Cornelia", Some(Color::Yellow)),
            ("Theano", Some(Color::Green)),
            ("Eurypyle", Some(Color::Red)),
            ("Phryne", Some(Color::Blue)),
            ("Makeda", None),
        ];
        for (name, color) in most {
            let count = |j: usize| color.map_or(self.players[j].coins, |c| self.players[j].colored(c));
            if p.leads(name) && count(i) > count(self.left(i)).max(count(self.right(i))) {
                points += 5;
            }
        }
        points
    }

    /// The points of guilds that are copied from a neighbor and of own ones that count again, and the symbols with theirs.
    fn extra_guilds(&self, i: usize) -> (i32, i32, Symbols, i32) {
        let p = &self.players[i];
        let (mut symbols, mut wilds) = (p.science(), p.science_wilds());
        let (mut copied, mut repeated) = (0, 0);
        if p.guild_copies() > 0 {
            let near = self
                .cities(i, Scope::Neighbours)
                .into_iter()
                .flat_map(|j| &self.players[j].cards);
            let others = near.filter(|c| c.color == Color::Purple && !p.has(&c.name)).collect();
            copied = self.best_guilds(i, others, p.guild_copies(), &mut symbols, &mut wilds);
        }
        if p.guild_repeats() > 0 {
            let own = p.cards.iter().filter(|c| c.color == Color::Purple).collect();
            repeated = self.best_guilds(i, own, p.guild_repeats(), &mut symbols, &mut wilds);
        }
        (copied, repeated, symbols, wilds)
    }

    /// Score some of these guilds as if they were built here (again). Each time take the one that gives most,
    /// with what its symbols add.
    fn best_guilds(
        &self,
        i: usize,
        mut from: Vec<&Arc<Card>>,
        count: i32,
        symbols: &mut Symbols,
        wilds: &mut i32,
    ) -> i32 {
        let mut total = 0;
        for _ in 0..count {
            let now = self.science_points(i, *symbols, *wilds);
            let mut best: Option<(i32, i32, usize, Symbols, i32)> = None;
            for (k, card) in from.iter().enumerate() {
                let mut points = self.points(i, &card.effects);
                if card.name == "Decorators Guild" && self.decorated(i) {
                    points += 7;
                }
                if self.players[i].shipyard.is_some() {
                    points = points.min(10);
                }
                let (mut with, mut free) = (*symbols, *wilds);
                for effect in &card.effects {
                    match effect.power {
                        Power::Science { symbol } => with[symbol as usize] += 1,
                        Power::ScienceWild { count } => free += count,
                        _ => {}
                    }
                }
                let gain = points + self.science_points(i, with, free) - now;
                if best.is_none_or(|b| gain > b.0) {
                    best = Some((gain, points, k, with, free));
                }
            }
            let Some((_, points, k, with, free)) = best else { break };
            from.remove(k);
            total += points;
            (*symbols, *wilds) = (with, free);
        }
        total
    }

    /// Armada: one more of the leading symbol for each such effect. Of a tie, the one that scores most.
    fn majorities(&self, i: usize, symbols: Symbols, wilds: i32) -> Symbols {
        let mut ways = vec![symbols];
        for _ in 0..self.players[i].science_majorities() {
            ways = ways
                .into_iter()
                .flat_map(|s| leading(s).map(move |k| plus(s, k)))
                .collect();
        }
        if ways.len() == 1 {
            return ways[0];
        }
        let points: Vec<i32> = ways.iter().map(|&s| self.settled_points(i, s, wilds)).collect();
        let best = points.iter().max().expect("a way");
        ways[points.iter().position(|p| p == best).expect("a way")]
    }

    fn science_points(&self, i: usize, symbols: Symbols, wilds: i32) -> i32 {
        self.settled_points(i, self.majorities(i, symbols, wilds), wilds)
    }

    fn settled_points(&self, i: usize, symbols: Symbols, wilds: i32) -> i32 {
        let (sets, copies) = (self.science_sets(i, symbols, wilds, [0, 1, 2]), self.copied_symbols(i));
        let set = 7 + self.players[i].science_set_bonus();
        let all = sets.iter().flat_map(|s| copies.iter().map(move |extra| (s, extra)));
        all.map(|(s, extra)| symbol_points(with(s.symbols, extra), s.wilds, set))
            .max()
            .unwrap_or(0)
    }

    /// The symbols that a city can score with: as they are, and as Aganice and Enheduanna change them.
    /// `order` is the order in which the city got its symbols. It decides between equal sets.
    fn science_sets(&self, i: usize, symbols: Symbols, wilds: i32, order: [usize; 3]) -> Vec<Set> {
        let p = &self.players[i];
        let plain = Set {
            symbols,
            wilds,
            removed: None,
            doubled: None,
        };
        let mut sets = vec![plain];
        if p.leads("Aganice") {
            for k in order.into_iter().filter(|&k| symbols[k] > 0) {
                let mut less = symbols;
                less[k] -= 1;
                sets.push(Set {
                    symbols: less,
                    wilds: wilds + 1,
                    removed: Some(k),
                    doubled: None,
                });
            }
        }
        if p.leads("Enheduanna") && (symbols != [0; 3] || wilds > 0 || p.science_copies() > 0) {
            let double = |s: Set| {
                leading(s.symbols).map(move |k| Set {
                    symbols: plus(s.symbols, k),
                    doubled: Some(k),
                    ..s
                })
            };
            sets = sets.into_iter().flat_map(double).collect();
        }
        sets
    }

    /// The symbols that the masks can copy, once for each different choice. Without masks there is one empty choice.
    fn copied_symbols(&self, i: usize) -> Vec<Vec<usize>> {
        let copies = self.players[i].science_copies() as usize;
        if copies == 0 {
            return vec![vec![]];
        }
        // Each copy takes the symbol of a different green card next door.
        let near = self
            .cities(i, Scope::Neighbours)
            .into_iter()
            .flat_map(|j| &self.players[j].cards);
        let green = near.filter(|c| c.color == Color::Green).flat_map(|c| &c.effects);
        let mut pool: Vec<usize> = green.filter_map(|e| symbol(&e.power)).collect();
        pool.sort();
        combinations(&pool, copies.min(pool.len()))
    }

    /// What each guild in a city counts, and what it scores after the limit of 10.
    pub fn guild_detail(&self, i: usize) -> Vec<(String, i32, i32)> {
        let p = &self.players[i];
        let mut found = vec![];
        for card in p.cards.iter().filter(|c| c.color == Color::Purple) {
            let mut counts = card
                .effects
                .iter()
                .map(|e| self.uncapped_points(i, &e.power))
                .sum::<i32>();
            let mut points = self.points(i, &card.effects);
            if p.shipyard.is_some() {
                points = points.min(10);
            }
            if card.name == "Decorators Guild" && self.decorated(i) {
                (counts, points) = (counts + 7, points + 7);
            }
            if counts != 0 {
                found.push((card.name.clone(), counts, points));
            }
        }
        found
    }

    /// Where the science points of a city come from.
    pub fn science_detail(&self, i: usize) -> Science {
        let p = &self.players[i];
        let mut order: Vec<usize> = vec![];
        for k in p.powers().filter_map(symbol).chain(0..3) {
            if !order.contains(&k) {
                order.push(k);
            }
        }
        let order: [usize; 3] = order.try_into().expect("three symbols");
        let (_, _, printed, wilds) = self.extra_guilds(i);
        let symbols = self.majorities(i, printed, wilds);
        let set = 7 + p.science_set_bonus();
        let score = |c: Symbols| c.iter().map(|n| n * n).sum::<i32>() + set * c.iter().min().expect("three");
        let mut scored = vec![];
        for s in self.science_sets(i, symbols, wilds, order) {
            let mut best: Option<(i32, Symbols, Vec<usize>)> = None;
            for extra in self.copied_symbols(i) {
                let counts = with(s.symbols, &extra);
                for t in 0..=s.wilds {
                    for g in 0..=s.wilds - t {
                        let counts = [counts[0] + t, counts[1] + g, counts[2] + s.wilds - t - g];
                        let points = score(counts);
                        if best.as_ref().is_none_or(|b| (points, counts) > (b.0, b.1)) {
                            best = Some((points, counts, extra.clone()));
                        }
                    }
                }
            }
            let (points, counts, copied) = best.expect("a way to count");
            scored.push((s, points, counts, copied));
        }
        let plain = scored.iter().filter(|s| s.0.removed.is_none()).map(|s| s.1).max();
        let first_best = |a: (Set, i32, Symbols, Vec<usize>), b: (Set, i32, Symbols, Vec<usize>)| {
            if b.1 > a.1 {
                b
            } else {
                a
            }
        };
        let (chosen, points, counts, copied) = scored.into_iter().reduce(first_best).expect("a set");
        // Whatever the printed, copied and doubled symbols leave open was a free choice.
        let mut fixed = with(symbols, &copied);
        chosen.doubled.into_iter().for_each(|k| fixed[k] += 1);
        chosen.removed.into_iter().for_each(|k| fixed[k] -= 1);
        let open = |k: usize| std::iter::repeat_n(k, (counts[k] - fixed[k]).max(0) as usize);
        let mut free: Vec<usize> = (0..3).flat_map(open).collect();
        let swap = (p.leads("Aganice") && symbols != [0; 3]).then(|| {
            let removed = chosen.removed?;
            let at = free.iter().position(|&k| k != removed)?;
            Some((
                removed,
                free.remove(at),
                points - plain.expect("the set without a change"),
            ))
        });
        let more = |k: usize| std::iter::repeat_n(k, (symbols[k] - printed[k]) as usize);
        Science {
            counts,
            set,
            points,
            swap,
            doubled: chosen.doubled,
            copied: (p.science_copies() > 0).then_some(copied),
            majority: (p.science_majorities() > 0).then(|| order.into_iter().flat_map(more).collect()),
            free,
        }
    }
}
