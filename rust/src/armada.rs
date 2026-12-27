//! The Armada expansion: four fleets per player, naval conflicts, taxes, boardings and islands.
//!
//! Building a red, yellow, blue or green card, or a Wonder stage, may include a naval construction. Its cost is added
//! to the price, and the fleet of that color moves one space on the player's shipyard.

use crate::cards::{Card, Cost, Island, Power, Resource, Side};
use crate::edifice::combinations;
use crate::game::{Action, Cause, Chosen, Decision, Game, Hand, Kind, Moves, Source, Step};
use crate::player::{take, Shipyard, Step as Price, Track};
use crate::trade::{keep_cheaper, undominated, Payment};
use std::sync::Arc;

/// Spaces after the start.
pub const END: usize = 6;
/// What each space gives, from the start space on: the yellow, the blue and the green track.
pub const COINS: [i32; 7] = [0, 0, 2, 3, 4, 5, 0];
pub const TAX: [i32; 7] = [0, 0, 1, 0, 2, 0, 4];
pub const POINTS: [i32; 7] = [0, 1, 2, 4, 6, 8, 10];
/// The level to explore.
pub const ISLANDS: [u8; 7] = [0, 0, 1, 0, 2, 0, 3];
/// Naval victory tokens by Age. The last place loses 1, 2 or 3.
const FIRST: [i32; 4] = [0, 3, 5, 7];
const SECOND: [i32; 4] = [0, 1, 3, 5];

/// The boards of the second edition: the linked fleet, then the red, yellow, blue and green track.
/// Each step is a number of coins, or one letter for each resource: C is clay and L is linen.
const SHIPYARDS: [(Track, [&str; 4]); 7] = [
    (
        Track::Red,
        ["W P SC SG WO GL", "S L WO CP SC GP", "C G SO OL WC PL", "O 2 WC 3 SO 4"],
    ),
    (
        Track::Red,
        ["S P SC CL WO GL", "O G WO OP CS PG", "W L CO SG WS PL", "C 2 WS 3 CO 4"],
    ),
    (
        Track::Yellow,
        ["O L CW WP SO GP", "C G SO OG WC LP", "W P CO SL WS GL", "S 2 WS 3 CO 4"],
    ),
    (
        Track::Blue,
        ["C L WO WG CS GP", "O G CS CP WO PL", "W P SO OL WC GL", "S 2 WC 3 SO 4"],
    ),
    (
        Track::Blue,
        ["S G WO CL CS PG", "W P CS OG WO GL", "O L WC WP SO PL", "C 2 SO 3 WC 4"],
    ),
    (
        Track::Green,
        ["C G SO WG WC PL", "O L WC SP SO GL", "S P WO CL CS PG", "W 2 CS 3 WO 4"],
    ),
    (
        Track::Green,
        ["O G WS WL OC PL", "S L OC SP WS GP", "C P SC CG WO GL", "W 2 WO 3 SC 4"],
    ),
];

/// Boards of games before rules revision 6: the first one with its resources and its link moved on by `k`.
fn shipyard(k: usize, early: bool) -> Arc<Shipyard> {
    let (linked, tracks) = if early {
        (Track::ALL[k % 4], SHIPYARDS[0].1)
    } else {
        SHIPYARDS[k]
    };
    let moved = if early { k } else { 0 };
    let resource = |letter: char| {
        let raw = [Resource::Wood, Resource::Stone, Resource::Bricks, Resource::Ore];
        let made = [Resource::Glass, Resource::Linen, Resource::Paper];
        match "WSCO".find(letter) {
            Some(n) => raw[(n + moved) % 4],
            None => made[("GLP".find(letter).expect("a resource") + moved) % 3],
        }
    };
    let step = |step: &str| match step.parse() {
        Ok(coins) => Price::Coins(coins),
        Err(_) => Price::Resources(step.chars().map(resource).collect()),
    };
    Arc::new(Shipyard {
        costs: tracks.map(|track| track.split(' ').map(step).collect()),
        linked,
        printed: (!early || k == 0).then_some(k),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Moved {
        seat: usize,
        fleet: Track,
        space: usize,
    },
    Settled {
        seat: usize,
        island: String,
    },
    Tolls {
        tax: i32,
        seats: Vec<usize>,
        pirates: Vec<usize>,
        paid: Vec<(usize, i32)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battle {
    pub age: u8,
    pub strength: Vec<i32>,
    pub tokens: Vec<Vec<i32>>,
    pub active: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Fleets {
    /// By level. The first is unused.
    pub islands: [Hand; 4],
    pub battles: Vec<Battle>,
    pub events: Vec<Event>,
    /// This turn: the level and the seat, and the coins and the seat.
    explorers: Vec<(u8, usize)>,
    taxes: Vec<(i32, usize)>,
    pirates: Vec<Cause>,
}

impl Game {
    pub(crate) fn deal_shipyards(&mut self) {
        let content = self.content.clone();
        if content.islands.is_empty() {
            return;
        }
        let boards = self.rng.sample(&[0, 1, 2, 3, 4, 5, 6], self.n);
        for (player, k) in self.players.iter_mut().zip(boards) {
            player.shipyard = Some(shipyard(k, content.early_shipyards));
        }
        for level in 1..=3u8 {
            let mut deck: Hand = content
                .islands
                .iter()
                .filter(|c| c.age == Some(level))
                .cloned()
                .collect();
            self.rng.shuffle(&mut deck);
            self.fleets.islands[level as usize] = deck;
        }
    }

    // -- naval construction

    /// The fleet that a naval construction with this action would move.
    pub fn fleet_for(&self, i: usize, action: &Action) -> Option<Track> {
        let player = &self.players[i];
        let shipyard = player.shipyard.as_ref().filter(|_| self.decision.is_turn())?;
        let track = match action.kind {
            Kind::Wonder if player.island_powers(Island::FreeFleet) > 0 => return None,
            Kind::Wonder => shipyard.linked,
            Kind::Build | Kind::Free => Track::of(action.card.color)?,
            _ => return None,
        };
        (player.fleets[track as usize] < END).then_some(track)
    }

    /// What the next step costs. With a discount there is one entry for each resource that may be left out.
    fn naval_costs(&self, i: usize, track: Track) -> Vec<Cost> {
        let player = &self.players[i];
        let shipyard = player.shipyard.as_ref().expect("a shipyard");
        match &shipyard.costs[track as usize][player.fleets[track as usize]] {
            Price::Coins(coins) => vec![Cost {
                coins: *coins,
                resources: vec![],
            }],
            Price::Resources(units) => {
                let costs = without(units.clone(), player.island_powers(Island::Discount) as usize);
                costs
                    .into_iter()
                    .map(|resources| Cost { coins: 0, resources })
                    .collect()
            }
        }
    }

    /// The coins to the bank, and the ways to pay for a build and its naval construction together.
    pub fn sail_options(&self, i: usize, action: &Action) -> (i32, Vec<Payment>) {
        let Some(track) = self.fleet_for(i, action).filter(|_| !action.join) else {
            return (0, vec![]);
        };
        let (player, card) = (&self.players[i], &action.card);
        let chained = self.chain_source(i, card).is_some();
        let (base, coins, waivers) = match action.kind {
            Kind::Wonder => {
                let Some(&(slot, pick)) = player.stage_options().get(action.stage.unwrap_or(0)) else {
                    return (0, vec![]);
                };
                let (cost, coins) = self.stage_price(&player.slots[slot][pick].cost);
                (cost, coins, player.resource_discount(None))
            }
            Kind::Free => (Cost::default(), self.build_tax(card, false), 0),
            _ if chained || player.builds_free(card) => (Cost::default(), self.build_tax(card, chained), 0),
            _ => {
                let (cost, coins) = self.card_price(i, card, None);
                (cost, coins, player.resource_discount(Some(card.color)))
            }
        };
        let units = |cost: &Cost| {
            cost.resources
                .iter()
                .flat_map(|&(r, n)| vec![r; n as usize])
                .collect::<Vec<_>>()
        };
        let naval = self.naval_costs(i, track);
        let mut found = vec![];
        for step in &naval {
            for own in without(units(&base), waivers) {
                let mut needs = own;
                step.resources.iter().for_each(|&(r, n)| add(&mut needs, r, n));
                let ways = if needs.is_empty() {
                    vec![Payment::default()]
                } else {
                    self.ways(i, &needs, 0)
                };
                for pay in ways {
                    if coins + step.coins + pay.total <= player.coins {
                        keep_cheaper(&mut found, pay);
                    }
                }
            }
        }
        (coins + naval[0].coins, undominated(found))
    }

    // -- moving fleets

    /// Move a fleet one space and take what the space gives.
    pub(crate) fn advance(&mut self, i: usize, track: Track) {
        let player = &mut self.players[i];
        if player.shipyard.is_none() || player.fleets[track as usize] >= END {
            return;
        }
        player.fleets[track as usize] += 1;
        let space = player.fleets[track as usize];
        self.fleets.events.push(Event::Moved {
            seat: i,
            fleet: track,
            space,
        });
        self.gain(i, self.players[i].island_powers(Island::Income));
        if track == Track::Yellow {
            self.gain(i, COINS[space]);
            if TAX[space] > 0 {
                self.fleets.taxes.push((TAX[space], i));
            }
        }
        if track == Track::Green && ISLANDS[space] > 0 {
            self.fleets.explorers.push((ISLANDS[space], i));
        }
    }

    pub(crate) fn activate_fleet(&mut self, i: usize, power: &Power, cause: &Cause) {
        if self.players[i].shipyard.is_none() {
            return;
        }
        match power {
            Power::AdvanceFleet { fleet: Some(color), .. } => self.advance(i, Track::of(*color).expect("a track")),
            Power::AdvanceFleet { count, .. } if *count > 0 => self.players[i].pending_fleets.push(*count),
            Power::Boarding { side } => {
                let target = self.at(i, if *side == Side::Left { 2 } else { -2 });
                self.players[target].boarded_by.push(i);
            }
            Power::Pirates => self.fleets.pirates.push(cause.clone()),
            Power::DrawIsland { level } => {
                if let Some(card) = self.fleets.islands[*level as usize].pop() {
                    self.settle_island(i, card);
                }
            }
            _ => {}
        }
    }

    fn settle_island(&mut self, i: usize, card: Arc<Card>) {
        self.players[i].islands.push(card.clone());
        self.fleets.events.push(Event::Settled {
            seat: i,
            island: card.name.clone(),
        });
        self.activate(i, &card.effects, None, Cause::card(i, &card.name));
    }

    pub(crate) fn fleets_owed(&self) -> bool {
        !self.fleets.explorers.is_empty() || self.players.iter().any(|p| !p.pending_fleets.is_empty())
    }

    /// Free moves of a fleet of choice, then the islands, until nothing is owed.
    pub(crate) fn start_fleets(&mut self) {
        if !self.fleets_owed() {
            return;
        }
        let mut chosen = vec![];
        for (seat, player) in self.players.iter_mut().enumerate() {
            if !player.pending_fleets.is_empty() {
                let count = player.pending_fleets.remove(0) as usize;
                chosen.push(Chosen {
                    seat,
                    count,
                    moved: vec![],
                });
            }
        }
        self.then([Step::FleetAsk(chosen), Step::Fleets]);
    }

    pub(crate) fn ask_fleets(&mut self, chosen: Vec<Chosen>) {
        let mut options = vec![];
        for Chosen { seat, count, moved } in &chosen {
            let open = |t: &Track| self.players[*seat].fleets[*t as usize] < END && !moved.contains(&(*t as usize));
            let names: Vec<String> = Track::ALL.into_iter().filter(open).map(|t| t.name().into()).collect();
            if moved.len() < *count && !names.is_empty() {
                options.push((*seat, names));
            }
        }
        if !options.is_empty() {
            self.asks_name("fleet", options, Step::FleetMoved(chosen));
        } else if self.players.iter().all(|p| p.pending_fleets.is_empty()) {
            let explorers = std::mem::take(&mut self.fleets.explorers);
            self.then([Step::Explore { level: 1, explorers }]);
        }
    }

    pub(crate) fn move_fleets(&mut self, mut chosen: Vec<Chosen>, moves: Moves) {
        for (i, action) in moves {
            let track = Track::ALL
                .into_iter()
                .find(|t| t.name() == action.card.name)
                .expect("a track");
            chosen
                .iter_mut()
                .filter(|c| c.seat == i)
                .for_each(|c| c.moved.push(track as usize));
            self.advance(i, track);
        }
        self.then([Step::FleetAsk(chosen)]);
    }

    /// Everyone who reached this level picks one of a few islands.
    pub(crate) fn explore(&mut self, level: u8, explorers: Vec<(u8, usize)>) {
        if level > 3 {
            return;
        }
        let seats: Vec<usize> = explorers
            .iter()
            .filter(|(at, _)| *at == level)
            .map(|&(_, i)| i)
            .collect();
        let deck = &mut self.fleets.islands[level as usize];
        let share = match seats.len() {
            0 => 0,
            1 => deck.len().min(4),
            many => deck.len() / many,
        };
        if share == 0 {
            return self.then([Step::Explore {
                level: level + 1,
                explorers,
            }]);
        }
        let mut draw = || (0..share).filter_map(|_| deck.pop()).collect::<Hand>();
        let offers: Vec<(usize, Hand)> = seats.into_iter().map(|i| (i, draw())).collect();
        let names = |cards: &Hand| cards.iter().map(|c| c.name.clone()).collect();
        let options = offers.iter().map(|(i, cards)| (*i, names(cards))).collect();
        self.asks_name(
            "island",
            options,
            Step::Explored {
                level,
                explorers,
                offers,
            },
        );
    }

    pub(crate) fn settle_explorers(
        &mut self,
        level: u8,
        explorers: Vec<(u8, usize)>,
        mut offers: Vec<(usize, Hand)>,
        moves: Moves,
    ) {
        for (i, action) in moves {
            let offer = &mut offers.iter_mut().find(|(seat, _)| *seat == i).expect("an offer").1;
            let card = take(offer, &action.card.name).expect("an island of the offer");
            self.settle_island(i, card);
        }
        let deck = &mut self.fleets.islands[level as usize];
        deck.extend(offers.into_iter().flat_map(|(_, cards)| cards));
        self.rng.shuffle(deck);
        self.then([Step::Explore {
            level: level + 1,
            explorers,
        }]);
    }

    /// The end of a turn: the highest tax, then the pirates. Commercial levels count as they are now.
    pub(crate) fn take_tolls(&mut self) {
        let taxes = std::mem::take(&mut self.fleets.taxes);
        let pirates = std::mem::take(&mut self.fleets.pirates);
        if taxes.is_empty() && pirates.is_empty() {
            return;
        }
        let top = taxes.iter().map(|&(tax, _)| tax).max().unwrap_or(0);
        let mut owners: Vec<usize> = taxes.iter().filter(|(tax, _)| *tax == top).map(|&(_, i)| i).collect();
        owners.sort();
        owners.dedup();
        let mut paid = vec![];
        for i in 0..self.n {
            let player = &self.players[i];
            if player.shipyard.is_none() || player.island_powers(Island::Immune) > 0 {
                continue;
            }
            let level = player.commercial_level();
            let mut tolls = vec![];
            if top > level && !owners.contains(&i) {
                let source = Source::Tax {
                    others: owners[1..].to_vec(),
                    tax: top,
                };
                tolls.push((
                    top - level,
                    Cause {
                        seat: owners[0],
                        source,
                        level: Some(level),
                        coins: 0,
                    },
                ));
            }
            if level > 0 {
                let others = pirates.iter().filter(|cause| cause.seat != i);
                tolls.extend(others.map(|cause| {
                    (
                        level,
                        Cause {
                            level: Some(level),
                            ..cause.clone()
                        },
                    )
                }));
            }
            if self.has("cities") {
                tolls.iter().for_each(|(coins, cause)| self.owe(i, *coins, cause));
            } else {
                let owed = tolls.iter().map(|(coins, _)| coins).sum::<i32>().min(player.coins);
                if owed > 0 {
                    self.players[i].coins -= owed;
                    paid.push((i, owed));
                }
            }
        }
        let pirates = pirates.iter().map(|cause| cause.seat).collect();
        self.fleets.events.push(Event::Tolls {
            tax: top,
            seats: owners,
            pirates,
            paid,
        });
        self.then([Step::Settle]);
    }

    // -- conflicts

    /// Each pair that fights because of a boarding, once.
    pub(crate) fn boardings(&self) -> Vec<(usize, usize)> {
        let by = |(i, p): (usize, &crate::player::Player)| {
            p.boarded_by
                .iter()
                .filter(|&&j| j != i)
                .map(|&j| (i.min(j), i.max(j)))
                .collect::<Vec<_>>()
        };
        let mut pairs: Vec<_> = self.players.iter().enumerate().flat_map(by).collect();
        pairs.sort();
        pairs.dedup();
        pairs
    }

    pub(crate) fn start_naval(&mut self) {
        self.players.iter_mut().for_each(|p| p.boarded_by.clear());
        if self.players.iter().any(|p| p.shipyard.is_none()) {
            return;
        }
        let may_stay = |i: &usize| self.players[*i].island_powers(Island::SitOut) > 0;
        let away: Vec<usize> = (0..self.n).filter(may_stay).collect();
        if away.is_empty() {
            return self.fight_at_sea(vec![]);
        }
        let answers = || vec!["fight".to_string(), "stay".to_string()];
        self.asks_name(
            "naval",
            away.into_iter().map(|i| (i, answers())).collect(),
            Step::NavalAnswered,
        );
    }

    /// The naval conflict at the end of an Age: the last place, then the first and the second.
    pub(crate) fn fight_at_sea(&mut self, absent: Vec<usize>) {
        let age = self.age as usize;
        let strength: Vec<i32> = self.players.iter().map(|p| p.naval()).collect();
        let active: Vec<usize> = (0..self.n).filter(|i| !absent.contains(i)).collect();
        let mut ranks: Vec<i32> = active.iter().map(|&i| strength[i]).collect();
        ranks.sort_by(|a, b| b.cmp(a));
        ranks.dedup();
        let place = |rank: i32| {
            active
                .iter()
                .copied()
                .filter(|&i| strength[i] == rank)
                .collect::<Vec<_>>()
        };
        let mut tokens = vec![vec![]; self.n];
        if ranks.len() > 1 {
            place(ranks[ranks.len() - 1])
                .into_iter()
                .for_each(|i| tokens[i].push(-(age as i32)));
            let first = place(ranks[0]);
            if first.len() > 1 {
                first.into_iter().for_each(|i| tokens[i].push(SECOND[age]));
            } else {
                tokens[first[0]].push(FIRST[age]);
                let second = place(ranks[1]);
                if ranks.len() > 2 && second.len() == 1 {
                    tokens[second[0]].push(SECOND[age]);
                }
            }
        }
        for (player, won) in self.players.iter_mut().zip(&tokens) {
            player.naval_tokens.extend(won);
        }
        self.fleets.battles.push(Battle {
            age: self.age,
            strength,
            tokens,
            active,
        });
        self.decision = Decision::Play;
    }
}

fn add(needs: &mut Vec<(Resource, i32)>, resource: Resource, count: i32) {
    match needs.iter_mut().find(|(r, _)| *r == resource) {
        Some((_, n)) => *n += count,
        None => needs.push((resource, count)),
    }
}

/// The resources with `count` units left out, in every different way.
fn without(mut units: Vec<Resource>, count: usize) -> Vec<Vec<(Resource, i32)>> {
    units.sort_by_key(|r| r.name());
    let keep = units.len().saturating_sub(count);
    let counted = |pick: Vec<Resource>| {
        let mut needs = vec![];
        pick.into_iter().for_each(|r| add(&mut needs, r, 1));
        needs
    };
    combinations(&units, keep).into_iter().map(counted).collect()
}
