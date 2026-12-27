//! One city: its Wonder, cards, coins and tokens, and what all of its effects add up to.

use crate::cards::{Card, Color, Copied, Edifice, Goods, Island, Power, Resource, Side, Slot, Stage, Wonder};
use crate::trade::Seller;
use std::sync::Arc;

/// Armada: what the red and the yellow track give on each space.
pub const NAVAL: [i32; 7] = [0, 1, 2, 3, 4, 5, 8];
pub const LEVEL: [i32; 7] = [0, 1, 1, 2, 2, 3, 4];
/// Babel tile 4.
pub const SILENCED: [&str; 5] = [
    "East Trading Post",
    "West Trading Post",
    "Marketplace",
    "Caravansery",
    "Forum",
];
/// Babel tiles that give everyone one resource per turn.
const SHARED: [(u8, &[Resource]); 3] = [
    (17, &[Resource::Wood, Resource::Stone]),
    (18, &[Resource::Bricks, Resource::Ore]),
    (21, &[Resource::Glass, Resource::Linen, Resource::Paper]),
];
/// Babel tile 20: more of one resource than any cost asks for.
pub const PLENTY: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Red,
    Yellow,
    Blue,
    Green,
}

impl Track {
    pub const ALL: [Track; 4] = [Track::Red, Track::Yellow, Track::Blue, Track::Green];

    pub fn name(self) -> &'static str {
        ["red", "yellow", "blue", "green"][self as usize]
    }

    pub fn of(color: Color) -> Option<Track> {
        Track::ALL.into_iter().find(|t| t.name() == color.name())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Coins(i32),
    Resources(Vec<Resource>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shipyard {
    /// The price of each step, by track.
    pub costs: [Vec<Step>; 4],
    /// The fleet that moves with Wonder stages.
    pub linked: Track,
    /// The place among the printed boards. The first early board is also a printed one.
    pub printed: Option<usize>,
}

/// The Tower of Babel tiles that apply now, one bit for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tiles(pub u32);

impl Tiles {
    pub fn has(self, tile: u8) -> bool {
        self.0 >> tile & 1 == 1
    }
}

/// What the owner just built, for the effects that pay for it.
#[derive(Clone, Copy, Debug)]
pub struct Built {
    /// None is a Wonder stage.
    pub color: Option<Color>,
    pub via_chain: bool,
    pub neighbors_traded: i32,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub name: String,
    pub wonder: Arc<Wonder>,
    pub coins: i32,
    pub cards: Vec<Arc<Card>>,
    /// Each stage of the board as the stages it may be: one, or several where the builder picks.
    pub slots: Vec<Vec<Arc<Stage>>>,
    pub stages_built: Vec<Arc<Stage>>,
    /// The board place, the pick there and the card under each built stage, in the order of building.
    pub built_slots: Vec<usize>,
    pub built_variants: Vec<usize>,
    pub stage_cards: Vec<Arc<Card>>,
    /// Abu Simbel: Leaders that lost their power.
    pub entombed: Vec<Arc<Card>>,
    pub tokens: Vec<i32>,
    pub debt: i32,
    pub diplomacy: i32,
    pub leaders_hand: Vec<Arc<Card>>,
    pub copied_leaders: Vec<Arc<Card>>,
    /// Copied Leaders also work by name. Games before rules revision 7 did not have that.
    pub copies_by_name: bool,
    pub free_builds_used: i32,
    /// The order of each build from the discard pile that is still owed.
    pub discard_builds: Vec<i32>,
    pub pending_discard_builds: i32,
    pub pending_recruits: i32,
    pub pending_copies: i32,
    pub pending_swaps: i32,
    pub pending_entombs: i32,
    /// Esteban: the one freeze is used.
    pub froze: bool,
    /// Cédrick & Thomas joined this Age.
    pub chooses_war: bool,
    /// The Age, turn and decision in which Berenice last added a coin.
    pub bonus_stamp: Option<(u8, usize, crate::game::Decision)>,
    pub tiles: Vec<u8>,
    pub tiles_laid: usize,
    pub tower: Tiles,
    pub shipyard: Option<Arc<Shipyard>>,
    pub fleets: [usize; 4],
    pub islands: Vec<Arc<Card>>,
    pub naval_tokens: Vec<i32>,
    pub boarded_by: Vec<usize>,
    /// How many different fleets each free move that is still owed may move.
    pub pending_fleets: Vec<i32>,
    /// Edifice pawns by Age. The first is unused.
    pub pawns: [usize; 4],
    pub joined: [bool; 4],
    /// Rewards, one for each pawn.
    pub edifices: Vec<Arc<Edifice>>,
    pub edifice_debt: Vec<i32>,
}

impl Player {
    pub fn new(name: &str, wonder: Arc<Wonder>, coins: i32) -> Player {
        Player {
            name: name.into(),
            coins: coins + wonder.extra_coins,
            slots: wonder
                .stages
                .iter()
                .map(|s| s.forms().iter().cloned().map(Arc::new).collect())
                .collect(),
            wonder,
            cards: vec![],
            stages_built: vec![],
            built_slots: vec![],
            built_variants: vec![],
            stage_cards: vec![],
            entombed: vec![],
            tokens: vec![],
            debt: 0,
            diplomacy: 0,
            leaders_hand: vec![],
            copied_leaders: vec![],
            copies_by_name: true,
            free_builds_used: 0,
            discard_builds: vec![],
            pending_discard_builds: 0,
            pending_recruits: 0,
            pending_copies: 0,
            pending_swaps: 0,
            pending_entombs: 0,
            froze: false,
            chooses_war: false,
            bonus_stamp: None,
            tiles: vec![],
            tiles_laid: 0,
            tower: Tiles::default(),
            shipyard: None,
            fleets: [0; 4],
            islands: vec![],
            naval_tokens: vec![],
            boarded_by: vec![],
            pending_fleets: vec![],
            pawns: [0; 4],
            joined: [false; 4],
            edifices: vec![],
            edifice_debt: vec![],
        }
    }

    /// Turn the stages that the Manneken Pis copies into those of the neighbors.
    pub fn resolve_slots(&mut self, left: &Wonder, right: &Wonder) {
        for (slot, stage) in self.slots.iter_mut().zip(&self.wonder.stages) {
            if let Some((side, which)) = &stage.copy {
                let which: &Copied = which;
                let from = if *side == Side::Left { left } else { right };
                *slot = from.stages_to_copy(which).into_iter().map(Arc::new).collect();
            }
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.cards.iter().any(|c| c.name == name)
    }

    /// Whether a Leader's power works here, recruited or copied.
    pub fn leads(&self, name: &str) -> bool {
        self.has(name) || self.copies_by_name && self.copied_leaders.iter().any(|c| c.name == name)
    }

    pub fn remove_card(&mut self, name: &str) -> Option<Arc<Card>> {
        take(&mut self.cards, name)
    }

    pub fn colored(&self, color: Color) -> i32 {
        self.cards.iter().filter(|c| c.color == color).count() as i32
    }

    /// The board places that can be built now: the next one, or all that are open where the order is free.
    fn open_slots(&self) -> Vec<usize> {
        let open = |k: &usize| self.slots.get(*k).is_some_and(|slot| !slot.is_empty());
        if self.wonder.any_order {
            return (0..self.slots.len())
                .filter(|k| !self.built_slots.contains(k))
                .filter(open)
                .collect();
        }
        Some(self.built_slots.len()).filter(open).into_iter().collect()
    }

    /// The place and the pick of each stage that can be built now.
    pub fn stage_options(&self) -> Vec<(usize, usize)> {
        self.open_slots()
            .into_iter()
            .flat_map(|k| (0..self.slots[k].len()).map(move |v| (k, v)))
            .collect()
    }

    pub fn powers(&self) -> impl Iterator<Item = &Power> {
        self.wonder
            .effects
            .iter()
            .chain(self.cards.iter().flat_map(|c| &c.effects))
            .chain(self.stages_built.iter().flat_map(|s| &s.effects))
            .chain(self.copied_leaders.iter().flat_map(|c| &c.effects))
            .chain(self.edifices.iter().flat_map(|e| &e.effects))
            .chain(self.islands.iter().flat_map(|c| &c.effects))
            .map(|e| &e.power)
    }

    fn sum(&self, of: impl Fn(&Power) -> i32) -> i32 {
        self.powers().map(of).sum()
    }

    fn any(&self, is: impl Fn(&Power) -> bool) -> bool {
        self.powers().any(is)
    }

    pub fn shields(&self) -> i32 {
        self.sum(|p| {
            if let Power::Military { shields } = p {
                *shields
            } else {
                0
            }
        })
    }

    /// Tablets, gears and compasses.
    pub fn science(&self) -> [i32; 3] {
        let mut counts = [0; 3];
        for power in self.powers() {
            if let Power::Science { symbol } = power {
                counts[*symbol as usize] += 1;
            }
        }
        counts
    }

    pub fn science_wilds(&self) -> i32 {
        self.sum(|p| {
            if let Power::ScienceWild { count } = p {
                *count
            } else {
                0
            }
        })
    }

    pub fn science_set_bonus(&self) -> i32 {
        self.sum(|p| {
            if let Power::ScienceSetBonus { points } = p {
                *points
            } else {
                0
            }
        })
    }

    pub fn science_copies(&self) -> i32 {
        self.sum(|p| {
            if let Power::ScienceCopy { count } = p {
                *count
            } else {
                0
            }
        })
    }

    pub fn science_majorities(&self) -> i32 {
        self.sum(|p| (*p == Power::ScienceMajority) as i32)
    }

    pub fn guild_copies(&self) -> i32 {
        self.sum(|p| if let Power::CopyGuild { count } = p { *count } else { 0 })
    }

    pub fn guild_repeats(&self) -> i32 {
        self.sum(|p| {
            if let Power::RepeatGuild { count } = p {
                *count
            } else {
                0
            }
        })
    }

    pub fn plays_last_card(&self) -> bool {
        self.any(|p| *p == Power::PlayLastCard)
    }

    pub fn free_builds_left(&self) -> i32 {
        self.sum(|p| if let Power::FreeBuild { count } = p { *count } else { 0 }) - self.free_builds_used
    }

    pub fn coins_per_victory(&self) -> i32 {
        self.sum(|p| {
            if let Power::VictoryIncome { coins } = p {
                *coins
            } else {
                0
            }
        })
    }

    pub fn redirects_defeats(&self) -> bool {
        self.any(|p| *p == Power::RedirectDefeats)
    }

    pub fn freezes(&self) -> bool {
        self.any(|p| *p == Power::FreezePassing)
    }

    pub fn has_war_choice(&self) -> bool {
        self.any(|p| *p == Power::WarChoice)
    }

    pub fn tile_income(&self) -> i32 {
        self.sum(|p| {
            if let Power::TileRewards { coins, .. } = p {
                *coins
            } else {
                0
            }
        })
    }

    pub fn bank_purchases(&self) -> i32 {
        self.sum(|p| {
            if let Power::BankPurchase { count } = p {
                *count
            } else {
                0
            }
        })
    }

    /// Resources that need not be paid for cards of a color, or for a Wonder stage.
    pub fn resource_discount(&self, color: Option<Color>) -> usize {
        let wanted = color.map_or("wonder", Color::name);
        let of = |p: &Power| match p {
            Power::ResourceDiscount { target, amount } if target == wanted => *amount,
            _ => 0,
        };
        self.sum(of).max(0) as usize
    }

    pub fn builds_free(&self, card: &Card) -> bool {
        self.any(|p| matches!(p, Power::BuildFree { colors } if colors.contains(&card.color)))
    }

    pub fn coin_discount(&self, color: Color) -> i32 {
        self.sum(|p| match p {
            Power::CoinDiscount { colors, amount, .. } if colors.contains(&color) => *amount,
            _ => 0,
        })
    }

    pub fn neighbor_coin_discount(&self, color: Color) -> i32 {
        self.sum(|p| match p {
            Power::CoinDiscount {
                colors,
                neighbours_amount,
                ..
            } if colors.contains(&color) => *neighbours_amount,
            _ => 0,
        })
    }

    pub fn build_income(&self, built: &Built) -> i32 {
        self.sum(|p| match p {
            Power::BuildIncome {
                coins,
                color,
                via_chain,
                after_trade,
            } => {
                if color.is_some() && *color != built.color || *via_chain && !built.via_chain {
                    0
                } else if *after_trade {
                    coins * built.neighbors_traded
                } else {
                    *coins
                }
            }
            _ => 0,
        })
    }

    pub fn commercial_level(&self) -> i32 {
        LEVEL[self.fleets[Track::Yellow as usize]]
    }

    pub fn naval(&self) -> i32 {
        let full = |track: Track| (self.fleets[track as usize] == 6) as i32;
        NAVAL[self.fleets[Track::Red as usize]]
            + 2 * full(Track::Yellow)
            + full(Track::Blue)
            + self.sum(|p| {
                if let Power::Naval { strength } = p {
                    *strength
                } else {
                    0
                }
            })
    }

    pub fn island_powers(&self, wanted: Island) -> i32 {
        self.sum(|p| matches!(p, Power::FleetPower { power } if *power == wanted) as i32)
    }

    /// Sellers two seats away, with the number of purchases there each turn.
    pub fn far_trades(&self) -> Vec<(Seller, usize)> {
        let mut found: Vec<(Seller, usize)> = vec![];
        for power in self.powers() {
            if let Power::FarTrade { side, count } = power {
                let seller = if *side == Side::Left {
                    Seller::FarLeft
                } else {
                    Seller::FarRight
                };
                match found.iter_mut().find(|(s, _)| *s == seller) {
                    Some((_, n)) => *n += *count as usize,
                    None => found.push((seller, *count as usize)),
                }
            }
        }
        found
    }

    fn works(&self, card: &Card) -> bool {
        !(self.tower.has(4) && SILENCED.contains(&card.name.as_str()))
    }

    /// Whether the tower stops the card that this power is printed on.
    fn silent(&self, power: &Power) -> bool {
        let on = |c: &Arc<Card>| c.effects.iter().any(|e| std::ptr::eq(&e.power, power));
        self.tower.has(4) && self.cards.iter().any(|c| !self.works(c) && on(c))
    }

    /// What a card makes, as the tower changes it.
    pub fn card_slots(&self, card: &Card) -> Vec<Slot> {
        let slots: Vec<Slot> = card.effects.iter().flat_map(|e| made(&e.power)).collect();
        if card.color != Color::Brown || slots.is_empty() {
            return if self.works(card) { slots } else { vec![] };
        }
        let single = slots.len() == 1 && slots[0].single();
        if self.tower.has(3) && !single {
            return vec![];
        }
        if self.tower.has(20) && single {
            return vec![slots[0]; PLENTY];
        }
        slots
    }

    fn start(&self) -> Vec<Slot> {
        self.wonder
            .starting_resource
            .into_iter()
            .map(|r| Slot::from_iter([r]))
            .collect()
    }

    /// Everything the city makes, one unit for each slot.
    pub fn production(&self) -> Vec<Slot> {
        let mut slots = self.start();
        slots.extend(self.wonder.effects.iter().flat_map(|e| made(&e.power)));
        slots.extend(self.cards.iter().flat_map(|c| self.card_slots(c)));
        slots.extend(
            self.stages_built
                .iter()
                .flat_map(|s| &s.effects)
                .flat_map(|e| made(&e.power)),
        );
        slots.extend(
            self.copied_leaders
                .iter()
                .flat_map(|c| &c.effects)
                .flat_map(|e| made(&e.power)),
        );
        slots.extend(
            self.edifices
                .iter()
                .flat_map(|x| &x.effects)
                .flat_map(|e| made(&e.power)),
        );
        slots.extend(
            self.islands
                .iter()
                .flat_map(|c| &c.effects)
                .flat_map(|e| made(&e.power)),
        );
        slots
    }

    /// What neighbors may buy: the board's own resource, and brown and gray cards.
    pub fn for_sale(&self) -> Vec<Slot> {
        let mut slots = self.start();
        slots.extend(
            self.cards
                .iter()
                .filter(|c| c.color.tradeable())
                .flat_map(|c| self.card_slots(c)),
        );
        slots
    }

    /// What the city makes that is not on a card: the Black Market, the Secret Warehouse and the tower.
    pub fn private_production(&self) -> Vec<Slot> {
        let basic = self
            .cards
            .iter()
            .filter(|c| c.color.tradeable())
            .flat_map(|c| &c.effects);
        let made = basic
            .flat_map(|e| made(&e.power))
            .chain(self.start())
            .fold(0, |bits, slot| bits | slot.0);
        let extra = |p: &Power| match p {
            Power::ProduceUnowned => Slot::ANY.0 & !made,
            Power::ProduceOwned => made,
            _ => 0,
        };
        let mut slots: Vec<Slot> = self.powers().map(extra).filter(|&bits| bits != 0).map(Slot).collect();
        let shared = SHARED.iter().filter(|(tile, _)| self.tower.has(*tile));
        slots.extend(shared.map(|(_, resources)| resources.iter().copied().collect::<Slot>()));
        slots
    }

    fn price_change(&self, resource: Resource) -> i32 {
        let (less, more) = if resource.is_raw() { (11, 12) } else { (9, 10) };
        self.tower.has(more) as i32 - self.tower.has(less) as i32
    }

    /// The coins for one resource of a neighbor. `plain` leaves out what the Cities cards take off,
    /// because that depends on the slot or on the whole purchase.
    pub fn price(&self, seller: Seller, resource: Resource, plain: bool) -> i32 {
        let side = if seller == Seller::Left {
            Side::Left
        } else {
            Side::Right
        };
        let mut price = 2;
        let mut off = 0;
        for power in self.powers() {
            match power {
                Power::Trade {
                    side: at,
                    category,
                    price: asked,
                } => {
                    let goods = match category {
                        Goods::Both => !plain,
                        Goods::Raw => resource.is_raw(),
                        Goods::Manufactured => !resource.is_raw(),
                    };
                    if goods && (*at == Side::Both || *at == side) && !self.silent(power) {
                        price = price.min(*asked);
                    }
                }
                Power::StartingResourceDiscount { amount } if !plain => {
                    off += if self.wonder.starting_resource == Some(resource) {
                        *amount
                    } else {
                        0
                    };
                }
                _ => {}
            }
        }
        (price + self.price_change(resource) - off).max(0)
    }
}

/// The units that an effect makes each turn.
pub fn made(power: &Power) -> Vec<Slot> {
    match power {
        Power::Production { resources, choice } => vec![resources.iter().chain(choice).copied().collect()],
        Power::MultiProduction { slots } => slots.iter().map(|s| s.iter().copied().collect()).collect(),
        _ => vec![],
    }
}

/// Take the first card with this name out of a list.
pub fn take(cards: &mut Vec<Arc<Card>>, name: &str) -> Option<Arc<Card>> {
    cards.iter().position(|c| c.name == name).map(|k| cards.remove(k))
}
