//! Cards, Wonders and projects, read from the files in `game/cards/`, and the decks made of them.

use crate::rng::Rng;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Brown,
    Grey,
    Blue,
    Yellow,
    Red,
    Green,
    Purple,
    White,
    Black,
}

impl Color {
    pub const ALL: [Color; 9] = [
        Color::Brown,
        Color::Grey,
        Color::Blue,
        Color::Yellow,
        Color::Red,
        Color::Green,
        Color::Purple,
        Color::White,
        Color::Black,
    ];

    pub fn name(self) -> &'static str {
        [
            "brown", "grey", "blue", "yellow", "red", "green", "purple", "white", "black",
        ][self as usize]
    }

    /// Whether neighbors may buy what these cards make.
    pub fn tradeable(self) -> bool {
        matches!(self, Color::Brown | Color::Grey)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Wood,
    Stone,
    Ore,
    Bricks,
    Glass,
    Linen,
    Paper,
}

impl Resource {
    pub const ALL: [Resource; 7] = [
        Resource::Wood,
        Resource::Stone,
        Resource::Ore,
        Resource::Bricks,
        Resource::Glass,
        Resource::Linen,
        Resource::Paper,
    ];

    pub fn name(self) -> &'static str {
        ["wood", "stone", "ore", "bricks", "glass", "linen", "paper"][self as usize]
    }

    pub fn is_raw(self) -> bool {
        self as usize <= Resource::Bricks as usize
    }
}

/// One unit of any of these resources, one bit for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Slot(pub u8);

impl Slot {
    pub const ANY: Slot = Slot(0x7f);

    pub fn has(self, resource: Resource) -> bool {
        self.0 >> resource as u8 & 1 == 1
    }

    pub fn single(self) -> bool {
        self.0.count_ones() == 1
    }
}

impl FromIterator<Resource> for Slot {
    fn from_iter<I: IntoIterator<Item = Resource>>(resources: I) -> Self {
        Slot(resources.into_iter().fold(0, |bits, r| bits | 1 << r as u8))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symbol {
    Tablet,
    Gear,
    Compass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goods {
    Raw,
    Manufactured,
    Both,
}

/// Whose city an effect looks at or changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[serde(rename = "self")]
    Own,
    Neighbours,
    Both,
    Others,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Counted {
    Colors,
    WonderStages,
    DefeatTokens,
    Tokens,
    VictoryTokens,
    Coins,
    ResourceSymbols,
}

/// What a card, a Wonder stage or a project does. The names are those in the JSON files.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[rustfmt::skip]
pub enum Power {
    Production { #[serde(default)] resources: Vec<Resource>, #[serde(default)] choice: Vec<Resource> },
    MultiProduction { slots: Vec<Vec<Resource>> },
    Coins { amount: i32 },
    Military { shields: i32 },
    Science { symbol: Symbol },
    ScienceWild { #[serde(default = "one")] count: i32 },
    Trade { #[serde(default = "both_sides")] side: Side, #[serde(default = "all_goods")] category: Goods, #[serde(default = "one")] price: i32 },
    VictoryPoints { points: i32 },
    Tally(Tally),
    Special { power: String },
    Debt { amount: i32, #[serde(default = "own")] scope: Scope },
    Diplomacy { #[serde(default = "one")] count: i32 },
    Plunder { amount: i32, #[serde(default = "others")] scope: Scope },
    Grant { amount: i32, #[serde(default = "others")] scope: Scope },
    GainToken { value: i32 },
    PlayLastCard,
    FreeBuild { #[serde(default = "one")] count: i32 },
    BuildFromDiscard { #[serde(default = "one")] count: i32, #[serde(default)] priority: i32 },
    CopyGuild { #[serde(default = "one")] count: i32 },
    ColorSets { colors: Vec<Color>, vp_each: i32 },
    ScienceSetBonus { #[serde(default = "three")] points: i32 },
    ScienceCopy { #[serde(default = "one")] count: i32 },
    BuildIncome { coins: i32, color: Option<Color>, #[serde(default)] via_chain: bool, #[serde(default)] after_trade: bool },
    VictoryIncome { #[serde(default = "two")] coins: i32 },
    RedirectDefeats,
    ResourceDiscount { target: String, #[serde(default = "one")] amount: i32 },
    BuildFree { colors: Vec<Color> },
    BankPurchase { #[serde(default = "one")] count: i32 },
    ProduceUnowned,
    ProduceOwned,
    StartingResourceDiscount { #[serde(default = "one")] amount: i32 },
    CashDefeats { #[serde(default = "two")] coins_each: i32 },
    PlunderPer { what: Counted, #[serde(default = "one")] amount: i32, #[serde(default = "others")] scope: Scope },
    CoinDiscount { colors: Vec<Color>, #[serde(default)] amount: i32, #[serde(default)] neighbours_amount: i32 },
    LeaderDraw { #[serde(default = "four")] count: i32 },
    ExtraRecruit { #[serde(default = "one")] count: i32 },
    CopyLeader { #[serde(default = "one")] count: i32 },
    /// Stonehenge remembers the color of the card under its stage.
    BuriedColor { #[serde(default = "one")] vp_each: i32, #[serde(default = "neighbours")] scope: Scope, #[serde(skip)] color: Option<Color> },
    EntombLeader { #[serde(default = "one")] count: i32 },
    ParticipationPawn { age: u8 },
    RepeatGuild { #[serde(default = "one")] count: i32 },
    ColorVariety { #[serde(default = "one")] vp_each: i32 },
    PawnSet { points: i32 },
    FewerVictories { points: i32 },
    LeaderSwap,
    CashStage,
    FreezePassing,
    TileRewards { coins: i32, vp_each: i32 },
    Harbor,
    WarChoice,
    Naval { strength: i32 },
    AdvanceFleet { #[serde(default)] fleet: Option<Color>, #[serde(default)] count: i32 },
    Boarding { side: Side },
    Pirates,
    DrawIsland { level: u8 },
    FarTrade { side: Side, #[serde(default = "one")] count: i32 },
    ScienceMajority,
    FleetPower { power: Island },
    CommercialPoints { #[serde(default = "two")] vp_each: i32 },
    IslandPoints { #[serde(default = "two")] vp_each: i32 },
    BestColor,
}

/// Points and coins for each of something in some cities.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tally {
    pub what: Counted,
    pub scope: Scope,
    #[serde(default)]
    pub colors: Vec<Color>,
    #[serde(default)]
    pub coins_each: i32,
    #[serde(default)]
    pub vp_each: i32,
    pub token_value: Option<i32>,
    pub resource: Option<Resource>,
    pub limit: Option<i32>,
}

/// The lasting powers of islands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Island {
    Immune,
    SitOut,
    Discount,
    Income,
    FreeFleet,
}

fn one() -> i32 {
    1
}
fn two() -> i32 {
    2
}
fn three() -> i32 {
    3
}
fn four() -> i32 {
    4
}
fn both_sides() -> Side {
    Side::Both
}
fn all_goods() -> Goods {
    Goods::Both
}
fn own() -> Scope {
    Scope::Own
}
fn others() -> Scope {
    Scope::Others
}
fn neighbours() -> Scope {
    Scope::Neighbours
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Effect {
    #[serde(flatten)]
    pub power: Power,
    /// The words on the card, where the file has some.
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "CostSpec")]
pub struct Cost {
    pub coins: i32,
    /// In the order of the file, which is also the order in which a price is worked out.
    pub resources: Vec<(Resource, i32)>,
}

#[derive(Deserialize)]
struct CostSpec {
    #[serde(default)]
    coins: i32,
    #[serde(default)]
    resources: Map<String, Value>,
}

impl From<CostSpec> for Cost {
    fn from(spec: CostSpec) -> Self {
        let named = |name: &str| {
            *Resource::ALL
                .iter()
                .find(|r| r.name() == name)
                .expect("a known resource")
        };
        let resources = spec
            .resources
            .iter()
            .map(|(name, n)| (named(name), n.as_i64().expect("a number") as i32))
            .collect();
        Cost {
            coins: spec.coins,
            resources,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Card {
    pub name: String,
    pub color: Color,
    #[serde(default, deserialize_with = "or_nothing")]
    pub cost: Cost,
    #[serde(default)]
    pub effects: Vec<Effect>,
    pub chain_requires: Option<String>,
    #[serde(default)]
    pub chain_enables: Vec<String>,
    pub age: Option<u8>,
    #[serde(default)]
    pub expansion: String,
    /// The player counts at which one more copy joins the deck.
    #[serde(default)]
    pub at_players: Vec<usize>,
    #[serde(default)]
    pub guild: bool,
}

/// Some files write `null` for a card that is free.
fn or_nothing<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Cost, D::Error> {
    Ok(Option::<Cost>::deserialize(from)?.unwrap_or_default())
}

impl Card {
    pub fn copies(&self, players: usize) -> usize {
        self.at_players.iter().filter(|&&n| n <= players).count()
    }

    /// Stevie, who builds a Wonder stage for coins.
    pub fn pays_stage(&self) -> bool {
        self.effects.iter().any(|e| e.power == Power::CashStage)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Copied {
    Stage(usize),
    Last,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub cost: Cost,
    pub effects: Vec<Effect>,
    /// The Manneken Pis builds a stage of a neighbor.
    pub copy: Option<(Side, Copied)>,
    /// The builder picks one of these for good (Carthage, Ur).
    pub choices: Vec<Stage>,
}

impl Stage {
    pub fn forms(&self) -> &[Stage] {
        if self.choices.is_empty() {
            std::slice::from_ref(self)
        } else {
            &self.choices
        }
    }

    fn read(spec: &Value, outer: Option<&Value>) -> Stage {
        let cost = spec.get("cost").or(outer).cloned().unwrap_or(Value::Null);
        if let Some(choices) = spec["choices"].as_array() {
            let choices: Vec<Stage> = choices.iter().map(|c| Stage::read(c, Some(&cost))).collect();
            return Stage {
                cost: choices[0].cost.clone(),
                effects: choices[0].effects.clone(),
                copy: None,
                choices,
            };
        }
        Stage {
            cost: read::<Option<Cost>>(&cost).unwrap_or_default(),
            effects: spec.get("effects").map(read).unwrap_or_default(),
            copy: spec.get("copy").map(|c| {
                let which = c["stage"].as_u64().map_or(Copied::Last, |n| Copied::Stage(n as usize));
                (read(&c["side"]), which)
            }),
            choices: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wonder {
    pub name: String,
    pub side: String,
    pub starting_resource: Option<Resource>,
    pub stages: Vec<Stage>,
    pub effects: Vec<Effect>,
    pub any_order: bool,
    pub extra_coins: i32,
    pub requires: Vec<String>,
}

impl Wonder {
    fn read(spec: &Value) -> Wonder {
        Wonder {
            name: read(&spec["name"]),
            side: spec["side"].as_str().unwrap_or("A").into(),
            starting_resource: read(&spec["starting_resource"]),
            stages: spec["stages"]
                .as_array()
                .expect("stages")
                .iter()
                .map(|s| Stage::read(s, None))
                .collect(),
            effects: spec.get("effects").map(read).unwrap_or_default(),
            any_order: spec["any_order"].as_bool().unwrap_or(false),
            extra_coins: spec["extra_coins"].as_i64().unwrap_or(0) as i32,
            requires: spec.get("requires").map(read).unwrap_or_default(),
        }
    }

    /// What a neighbor's copy of a stage may be. On a board built in any order, its owner picks.
    pub fn stages_to_copy(&self, which: &Copied) -> Vec<Stage> {
        if self.any_order {
            return self
                .stages
                .iter()
                .filter(|s| s.copy.is_none())
                .flat_map(|s| s.forms().to_vec())
                .collect();
        }
        let k = match which {
            Copied::Last => self.stages.len(),
            Copied::Stage(n) => *n,
        };
        match k.checked_sub(1).and_then(|k| self.stages.get(k)) {
            Some(stage) if stage.copy.is_none() => stage.forms().to_vec(),
            _ => vec![],
        }
    }
}

/// What a player without a pawn loses when a project fails.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Penalty {
    pub color: Option<Color>,
    #[serde(default)]
    pub coins: i32,
    #[serde(default)]
    pub tokens: usize,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Edifice {
    pub name: String,
    pub age: u8,
    pub cost: i32,
    pub effects: Vec<Effect>,
    pub penalty: Penalty,
}

fn read<T: serde::de::DeserializeOwned>(from: &Value) -> T {
    serde_json::from_value(from.clone()).unwrap_or_else(|e| panic!("{e} in {from}"))
}

/// The card file of an expansion as it is, also for the programs in `examples/`.
pub fn file(expansion: &str) -> Value {
    macro_rules! data {
        ($($name:literal)*) => {
            match expansion {
                $($name => include_str!(concat!("../../game/cards/", $name, ".json")),)*
                _ => panic!("unknown expansion {expansion}"),
            }
        };
    }
    let text = data!("base" "leaders" "cities" "wonderpack" "edifice" "promos" "babel" "armada" "before_revision_7");
    serde_json::from_str(text).expect("a card file")
}

fn list<'a>(raw: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    raw[key].as_array().into_iter().flatten()
}

fn read_card(spec: &Value, expansion: &str) -> Arc<Card> {
    let mut card: Card = read(spec);
    if card.expansion.is_empty() {
        card.expansion = expansion.into();
    }
    Arc::new(card)
}

/// Everything that a game with some expansions can use.
#[derive(Clone, Debug, Default)]
pub struct Content {
    pub cards: Vec<Arc<Card>>,
    pub wonders: Vec<Arc<Wonder>>,
    pub edifices: Vec<Arc<Edifice>>,
    /// Armada. Their Age is the level.
    pub islands: Vec<Arc<Card>>,
    /// Deal the shipyards that games had before the printed ones were known.
    pub early_shipyards: bool,
}

impl Content {
    pub fn load(expansions: &[&str]) -> Content {
        let has = |name: &str| expansions.contains(&name);
        let all = |spec: &Value| list(spec, "requires").all(|name| has(name.as_str().unwrap()));
        let mut found = Content::default();
        for &expansion in expansions {
            let raw = file(expansion);
            found
                .wonders
                .extend(list(&raw, "wonders").map(|w| Arc::new(Wonder::read(w))));
            found
                .islands
                .extend(list(&raw, "islands").map(|c| read_card(c, expansion)));
            found.edifices.extend(list(&raw, "edifices").map(|e| Arc::new(read(e))));
            let used = |c: &&Value| (c["bonus"] != true || has("cities")) && all(c);
            found
                .cards
                .extend(list(&raw, "cards").filter(used).map(|c| read_card(c, expansion)));
        }
        // Abu Simbel comes with Leaders too.
        if has("leaders") && !has("wonderpack") {
            let raw = file("wonderpack");
            let abu = list(&raw, "wonders").filter(|w| w["name"] == "Abu Simbel");
            found.wonders.extend(abu.map(|w| Arc::new(Wonder::read(w))));
        }
        found.wonders.retain(|w| w.requires.iter().all(|name| has(name)));
        found
    }

    /// Put back what games before rules revision 7 were dealt.
    pub fn restore(&mut self, expansion: &str) {
        let raw = file(expansion);
        for spec in list(&raw, "cards") {
            let old = read_card(spec, "");
            self.cards
                .iter_mut()
                .filter(|c| c.name == old.name)
                .for_each(|c| *c = old.clone());
        }
        for old in list(&raw, "wonders").map(|w| Arc::new(Wonder::read(w))) {
            let same = |w: &&mut Arc<Wonder>| (&w.name, &w.side) == (&old.name, &old.side);
            self.wonders.iter_mut().filter(same).for_each(|w| *w = old.clone());
        }
        for old in list(&raw, "edifices").map(|e| Arc::new(read::<Edifice>(e))) {
            self.edifices
                .iter_mut()
                .filter(|e| e.name == old.name)
                .for_each(|e| *e = old.clone());
        }
    }

    pub fn wonder(&self, name: &str, side: &str) -> Option<&Arc<Wonder>> {
        self.wonders.iter().find(|w| w.name == name && w.side == side)
    }

    pub fn card(&self, name: &str) -> Option<&Arc<Card>> {
        self.cards.iter().find(|c| c.name == name)
    }

    /// The shuffled deck of an Age. The order of every draw matters: it is part of the saved game.
    pub fn deck(&self, age: u8, players: usize, rng: &mut Rng, extra_guilds: usize) -> Vec<Arc<Card>> {
        let mut deck = vec![];
        for card in &self.cards {
            let apart = card.guild || matches!(card.color, Color::White | Color::Black) || card.expansion == "armada";
            if !apart && card.age == Some(age) {
                deck.extend(std::iter::repeat_n(card, card.copies(players)).cloned());
            }
        }
        let mut draw = |from: Vec<Arc<Card>>, wanted: usize| {
            deck.extend(if wanted >= from.len() {
                from
            } else {
                rng.sample(&from, wanted)
            })
        };
        let these = |fits: &dyn Fn(&Card) -> bool| self.cards.iter().filter(|c| fits(c)).cloned().collect::<Vec<_>>();
        if age == 3 {
            draw(these(&|c| c.guild), players + extra_guilds);
        }
        draw(
            these(&|c| c.expansion == "armada" && c.age == Some(age) && c.copies(players) > 0),
            players,
        );
        draw(these(&|c| c.color == Color::Black && c.age == Some(age)), players);
        rng.shuffle(&mut deck);
        deck
    }

    /// Four Leaders for each seat to draft from, and the rest, which is drawn from its end.
    pub fn deal_leaders(&self, players: usize, rng: &mut Rng) -> (Vec<Vec<Arc<Card>>>, Vec<Arc<Card>>) {
        let mut deck: Vec<_> = self.cards.iter().filter(|c| c.color == Color::White).cloned().collect();
        rng.shuffle(&mut deck);
        let hands = (0..players)
            .map(|_| (0..4).map(|_| deck.pop().expect("enough Leaders")).collect())
            .collect();
        (hands, deck)
    }
}

/// Equal hands. What is left over stays out of the game.
pub fn deal_hands(deck: &[Arc<Card>], players: usize) -> Vec<Vec<Arc<Card>>> {
    let size = deck.len() / players;
    deck.chunks(size).take(players).map(<[_]>::to_vec).collect()
}
