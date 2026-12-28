//! Writes `training/src/cards.h`: every card and board of every expansion for the C rules. Run it after changing a card
//! file, a shipyard or one of the lists that it names:
//!
//!     cargo run --release --example card_tables

mod shared;

use seven_wonders::armada::shipyard;
use seven_wonders::cards::{
    file, Card, Color, Content, Copied, Cost, Counted, Edifice, Effect, Goods, Power, Resource, Scope, Side, Slot,
    Stage, Wonder,
};
use seven_wonders::expert::{lists, COLORS, MODULES, RESOURCES};
use seven_wonders::player::{made, StepPrice, Track, SILENCED};
use seven_wonders::room::{BONUS, EXPERT};
use std::fmt::Display;

/// Cards that the C rules know by name.
const NAMED: [&str; 22] = [
    "Berenice",
    "Nitocris",
    "Telesilla",
    "Arsinoe",
    "Solomon",
    "Octavia",
    "Caligula",
    "Smugglers Cache",
    "West Clandestine Wharf",
    "East Clandestine Wharf",
    "Decorators Guild",
    "Gorgo",
    "Agrippina",
    "Cynisca",
    "Cornelia",
    "Theano",
    "Eurypyle",
    "Phryne",
    "Makeda",
    "Aganice",
    "Enheduanna",
    "Courtesans Guild",
];
/// What the C rules read of every card. A card with any other field is looked at more closely.
const PLAIN: [&str; 8] = [
    "slots", "makes", "science", "shields", "points", "coins", "tallies", "tally",
];

fn join<T: Display>(items: impl IntoIterator<Item = T>, by: &str) -> String {
    items
        .into_iter()
        .map(|item| item.to_string())
        .collect::<Vec<_>>()
        .join(by)
}

/// The number of a resource, a color or an expansion in the lists of the networks.
fn place<T: PartialEq>(list: &[T], item: &T) -> usize {
    list.iter().position(|known| known == item).expect("a known name")
}

fn mask<T: PartialEq>(list: &[T], items: &[T]) -> usize {
    items.iter().map(|item| 1 << place(list, item)).sum()
}

fn slot(slot: Slot) -> usize {
    let has = RESOURCES.iter().enumerate().filter(|(_, r)| slot.has(**r));
    has.map(|(k, _)| 1 << k).sum()
}

fn scope(scope: Scope) -> i32 {
    1 + scope as i32
}

fn side(side: Side) -> i32 {
    1 + side as i32
}

/// The fields of an effect in `struct Fx`. Slots and tallies are lists, see [`fx`].
fn fields(power: &Power) -> Vec<(&'static str, i32)> {
    let color = |color: &Color| place(&COLORS, color) as i32;
    let colors = |of: &[Color]| mask(&COLORS, of) as i32;
    match power {
        Power::Production { .. } | Power::MultiProduction { .. } | Power::Tally(_) => vec![],
        Power::Special { power } => match power.as_str() {
            "first-color" => vec![("olympia", 1)],
            "first" => vec![("olympia", 2)],
            "last" => vec![("olympia", 4)],
            "finish" => vec![("finish", 7)],
            _ => vec![],
        },
        // The Wharfs discount the whole purchase instead, and the C rules know them by name.
        Power::Trade {
            category: Goods::Both,
            price: 1,
            ..
        } => vec![],
        Power::Trade {
            side: of,
            category,
            price: 1,
        } => {
            let goods = if *category == Goods::Raw { 15 } else { 112 };
            vec![("trade_side", side(*of)), ("trade_goods", goods)]
        }
        Power::BuildFromDiscard { count: 1, priority } => vec![("discard", 1), ("discard_order", *priority)],
        Power::Debt { amount, scope: of } => vec![("debt", *amount), ("debt_scope", scope(*of))],
        Power::Plunder { amount, scope: of } => vec![("plunder", *amount), ("plunder_scope", scope(*of))],
        Power::Grant { amount, scope: of } => vec![("grant", *amount), ("grant_scope", scope(*of))],
        Power::PlunderPer {
            what,
            amount,
            scope: of,
        } => {
            vec![
                ("per", *amount),
                ("per_what", counted(*what)),
                ("per_scope", scope(*of)),
            ]
        }
        Power::CashDefeats { coins_each } => vec![("cash_defeats", 1 + coins_each)],
        Power::ColorSets { colors: of, vp_each } => vec![("set_colors", colors(of)), ("set_points", *vp_each)],
        Power::BuildIncome {
            coins,
            color: of,
            via_chain,
            after_trade,
        } => vec![
            ("income", *coins),
            ("income_color", of.as_ref().map_or(0, |of| 1 + color(of))),
            ("income_chain", *via_chain as i32),
            ("income_trade", *after_trade as i32),
        ],
        Power::ResourceDiscount { target, amount } => {
            let of = COLORS.iter().position(|c| c.name() == target).unwrap_or(COLORS.len());
            vec![("cheap", 1 + of as i32), ("cheap_units", *amount)]
        }
        Power::BuildFree { colors: of } => vec![("free_colors", colors(of))],
        Power::CoinDiscount {
            colors: of,
            amount,
            neighbours_amount,
        } => {
            assert_eq!(of[..], [Color::White]);
            vec![("leader_off", *amount), ("leader_off_near", *neighbours_amount)]
        }
        Power::TileRewards { coins, vp_each } => vec![("tile_coins", *coins), ("tile_points", *vp_each)],
        Power::AdvanceFleet { fleet, count } => {
            let track = fleet.and_then(Track::of).map_or(0, |track| 1 + track as i32);
            vec![("fleet", track), ("moves", *count)]
        }
        Power::FarTrade { side: of, count } => vec![("far_side", side(*of)), ("far_count", *count)],
        Power::FleetPower { power } => vec![("fleet_power", 1 << *power as i32)],
        // Smugglers Cache, which the C rules know by name.
        Power::StartingResourceDiscount { amount: 1 } => vec![],
        Power::Coins { amount } => vec![("coins", *amount)],
        Power::Military { shields } => vec![("shields", *shields)],
        Power::Science { symbol } => vec![("science", 1 + *symbol as i32)],
        Power::ScienceWild { count } => vec![("wild", *count)],
        Power::VictoryPoints { points } => vec![("points", *points)],
        Power::PlayLastCard => vec![("last", 1)],
        Power::Naval { strength } => vec![("naval", *strength)],
        Power::FreeBuild { count } => vec![("free_builds", *count)],
        Power::CopyGuild { count } => vec![("copy_guild", *count)],
        Power::Diplomacy { count } => vec![("diplomacy", *count)],
        Power::GainToken { value } => vec![("token", *value)],
        Power::ScienceSetBonus { points } => vec![("set_bonus", *points)],
        Power::ScienceCopy { count } => vec![("copy_science", *count)],
        Power::VictoryIncome { coins } => vec![("nero", *coins)],
        Power::RedirectDefeats => vec![("redirect", 1)],
        Power::BankPurchase { count } => vec![("bank", *count)],
        Power::ProduceUnowned => vec![("private_slot", 1)],
        Power::ProduceOwned => vec![("private_slot", 2)],
        Power::LeaderDraw { count } => vec![("draw_leaders", *count)],
        Power::ExtraRecruit { count } => vec![("recruit", *count)],
        Power::CopyLeader { count } => vec![("copy_leader", *count)],
        Power::EntombLeader { count } => vec![("bury", *count)],
        Power::BuriedColor { vp_each, .. } => vec![("under", *vp_each)],
        Power::ParticipationPawn { age } => vec![("pawn", *age as i32)],
        Power::RepeatGuild { count } => vec![("repeat_guild", *count)],
        Power::ColorVariety { vp_each } => vec![("variety", *vp_each)],
        Power::PawnSet { points } => vec![("pawn_set", *points)],
        Power::FewerVictories { points } => vec![("fewer", *points)],
        Power::Harbor => vec![("harbor", 1)],
        Power::WarChoice => vec![("war_choice", 1)],
        Power::LeaderSwap => vec![("swap", 1)],
        Power::CashStage => vec![("stevie", 1)],
        Power::FreezePassing => vec![("freeze", 1)],
        Power::Boarding { side: of } => vec![("board", if *of == Side::Left { 2 } else { -2 })],
        Power::Pirates => vec![("pirates", 1)],
        Power::DrawIsland { level } => vec![("island", *level as i32)],
        Power::ScienceMajority => vec![("majority", 1)],
        Power::CommercialPoints { vp_each } => vec![("level_points", *vp_each)],
        Power::IslandPoints { vp_each } => vec![("island_points", *vp_each)],
        Power::BestColor => vec![("best_color", 1)],
        other => panic!("the C rules have no {other:?}"),
    }
}

fn counted(what: Counted) -> i32 {
    1 + what as i32
}

/// One `struct Fx` with everything that a card, stage, reward or island does.
fn fx(effects: &[Effect]) -> String {
    let mut found: Vec<(&str, String)> = vec![];
    let (mut slots, mut tallies) = (vec![], vec![]);
    for effect in effects {
        slots.extend(made(&effect.power).into_iter().map(slot));
        if let Power::Tally(t) = &effect.power {
            let good = t.resource.map_or(0, |r| 1 << place(&RESOURCES, &r));
            let numbers = [
                t.coins_each,
                t.vp_each,
                t.limit.unwrap_or(0),
                t.token_value.unwrap_or(0),
                good,
            ];
            let (what, of, colors) = (counted(t.what), scope(t.scope), mask(&COLORS, &t.colors));
            tallies.push(format!("{{{what}, {of}, {colors}, {}}}", join(numbers, ", ")));
        }
        for (name, value) in fields(&effect.power) {
            assert!(found.iter().all(|(known, _)| *known != name), "{name} twice");
            found.push((name, value.to_string()));
        }
    }
    assert!(slots.len() <= 2 && tallies.len() <= 2);
    for (count, list, of) in [
        ("slots", "makes", slots.iter().map(usize::to_string).collect()),
        ("tallies", "tally", tallies),
    ] {
        let of: Vec<String> = of;
        if !of.is_empty() {
            found.extend([(count, of.len().to_string()), (list, format!("{{{}}}", join(of, ", ")))]);
        }
    }
    found.retain(|(_, value)| value != "0");
    if found.iter().any(|(name, _)| !PLAIN.contains(name)) {
        found.push(("special", "1".into()));
    }
    if found.is_empty() {
        return "{0}".into();
    }
    format!(
        "{{{}}}",
        join(found.iter().map(|(name, value)| format!(".{name} = {value}")), ", ")
    )
}

fn cost(cost: &Cost) -> String {
    let each = |(r, n): &(Resource, i32)| std::iter::repeat_n(place(&RESOURCES, r), *n as usize);
    let units: Vec<usize> = cost.resources.iter().flat_map(each).collect();
    let listed = if units.is_empty() {
        "0".into()
    } else {
        join(&units, ", ")
    };
    format!("{}, {}, {{{listed}}}", cost.coins, units.len())
}

/// The expansions that something needs, one bit for each.
fn need<'a>(modules: impl IntoIterator<Item = &'a str>) -> usize {
    let bit = |m: &str| 1 << place(&MODULES, &m);
    modules
        .into_iter()
        .filter(|m| *m != "base")
        .fold(0, |bits, m| bits | bit(m))
}

fn board(wonder: &Wonder, need: usize) -> String {
    let copies = wonder.stages.iter().map(|s| match &s.copy {
        Some((of, Copied::Stage(n))) => format!("{{{}, {n}}}", side(*of)),
        Some((of, Copied::Last)) => format!("{{{}, 0}}", side(*of)),
        None => "{0, 0}".into(),
    });
    let stage = |s: &Stage| format!("{{{}, {}}}", cost(&s.cost), fx(&s.effects));
    let forms = wonder
        .stages
        .iter()
        .map(|s| format!("{{{}}}", join(s.forms().iter().map(stage), ", ")));
    let counts = wonder
        .stages
        .iter()
        .map(|s| if s.copy.is_some() { 0 } else { s.forms().len() });
    assert!(wonder.stages.len() <= 4 && wonder.stages.iter().all(|s| s.forms().len() <= 3));
    format!(
        "{{{need}, {}, {}, {}, {}, {}, {{{}}}, {{{}}},\n   {{{}}}}}",
        wonder.starting_resource.map_or(0, |r| 1 << place(&RESOURCES, &r)),
        wonder.stages.len(),
        wonder.any_order as u8,
        wonder.extra_coins,
        fx(&wonder.effects),
        join(counts, ", "),
        join(copies, ", "),
        join(forms, ",\n    ")
    )
}

fn project(e: &Edifice) -> String {
    let p = &e.penalty;
    let color = p.color.map_or(0, |c| 1 + place(&COLORS, &c));
    format!(
        "  {{{}, {}, {color}, {}, {}, {}}}, /* {} */",
        e.age,
        e.cost,
        p.coins,
        p.tokens,
        fx(&e.effects),
        e.name
    )
}

fn yard(k: usize) -> String {
    let yard = shipyard(k, false);
    let step = |step: &StepPrice| match step {
        StepPrice::Coins(coins) => format!("{{{coins}, 0}}"),
        StepPrice::Resources(all) => {
            let bits = |k: usize| all.get(k).map_or(0, |r| 1 << place(&RESOURCES, r));
            format!("{{0, {}, {}}}", bits(0), bits(1))
        }
    };
    let tracks = yard
        .costs
        .iter()
        .map(|track| format!("{{{}}}", join(track.iter().map(step), ", ")));
    format!("  {{{}, {{{}}}}},", yard.linked as usize, join(tracks, ", "))
}

/// The whole of `cards.h`.
pub fn tables() -> String {
    let modules = [&["base"], &MODULES[..]].concat();
    let content = Content::load(&modules);
    // With every expansion nothing is left out, so each entry of the files is one of the content, in the same order.
    let entries = |key: &'static str| {
        let list = |m: &'static str| {
            file(m)[key]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |e| (m, e))
        };
        modules.iter().copied().flat_map(list).collect::<Vec<_>>()
    };
    let requires =
        |of: &serde_json::Value| serde_json::from_value::<Vec<String>>(of["requires"].clone()).unwrap_or_default();

    let places = &lists().cards;
    let (mut cards, mut deals): (Vec<(&Card, usize)>, _) = (vec![], vec![]); // deals: Age, card, players needed
    for (card, (module, entry)) in content.cards.iter().zip(entries("cards")) {
        let k = places[&card.name];
        if k == cards.len() {
            let more = requires(&entry);
            let cities = (entry["bonus"] == true).then_some("cities");
            cards.push((
                card,
                need(more.iter().map(String::as_str).chain([module]).chain(cities)),
            ));
        }
        if !card.guild && !matches!(card.color, Color::White | Color::Black) {
            let age = card.age.expect("an Age");
            deals.extend(
                card.at_players
                    .iter()
                    .map(|players| format!("{{{age}, {k}, {players}}}")),
            );
        }
    }
    let mut boards: Vec<(&str, usize, [String; 2])> = vec![];
    for (wonder, (module, _)) in content.wonders.iter().zip(entries("wonders")) {
        let known = boards.iter().position(|b| b.0 == wonder.name).unwrap_or_else(|| {
            // Abu Simbel belongs to Leaders, although its data is in the Wonder Pack.
            let module = (wonder.name != "Abu Simbel").then_some(module);
            let needs = need(wonder.requires.iter().map(String::as_str).chain(module));
            boards.push((&wonder.name, needs, Default::default()));
            boards.len() - 1
        });
        boards[known].2[(wonder.side == "B") as usize] = board(wonder, boards[known].1);
    }
    // `rules.h` names the first two and `network.h` the rest.
    let sizes = [cards.len(), boards.len(), content.edifices.len(), content.islands.len()];
    assert_eq!(sizes, [213, 18, 15, 27]);

    let card = |(k, (c, need)): (usize, &(&Card, usize))| {
        let mut opens = [0u64; 4];
        for n in c.chain_enables.iter().filter_map(|name| places.get(name)) {
            opens[n >> 6] |= 1 << (n & 63);
        }
        let known = |names: &[&str]| names.contains(&c.name.as_str()) as u8;
        format!(
            "  {{{}, {}, {need}, {}, {}, {}, {}, {}, {{{}}}, {}}}, /* {k} {} */",
            place(&COLORS, &c.color),
            c.age.unwrap_or(0),
            c.guild as u8,
            known(&EXPERT),
            known(&BONUS),
            known(&SILENCED),
            cost(&c.cost),
            join(opens.map(|bits| format!("{bits}ull")), ", "),
            fx(&c.effects),
            c.name
        )
    };
    let named = NAMED.map(|name| format!("C_{} = {}", name.to_uppercase().replace(' ', "_"), places[name]));
    let mut out = vec![
        "/* Made by `cargo run --release --example card_tables` in rust/. Do not edit. */".into(),
        format!(
            "enum {{ ISLES = {}, PROJECTS = {}, DEALS = {} }};",
            sizes[3],
            sizes[2],
            deals.len()
        ),
        format!("enum {{ {} }};", join(named, ", ")),
        "static const Card CARD[CARDS] = {".into(),
    ];
    out.extend(cards.iter().enumerate().map(card));
    out.push("};".into());
    out.push(format!(
        "static const uint8_t DEAL[DEALS][3] = {{{}}};",
        join(deals, ", ")
    ));
    out.push("static const struct { uint8_t level; Fx fx; } ISLE[ISLES] = {".into());
    let isle = |c: &Card| {
        format!(
            "  {{{}, {}}}, /* {} */",
            c.age.expect("a level"),
            fx(&c.effects),
            c.name
        )
    };
    out.extend(content.islands.iter().map(|c| isle(c)));
    out.extend(["};".into(), "static const Project PROJECT[PROJECTS] = {".into()]);
    out.extend(content.edifices.iter().map(|e| project(e)));
    out.extend(["};".into(), "static const Board BOARD[BOARDS][2] = {".into()]);
    out.extend(
        boards
            .iter()
            .map(|(name, _, sides)| format!("  {{{}}}, /* {name} */", join(sides, ",\n   "))),
    );
    let note = "/* the linked fleet; each step's coins, or its one or two resources as bits */";
    out.extend(["};".into(), format!("static const Yard YARD[7] = {{ {note}")]);
    out.extend((0..7).map(yard));
    out.push("};\n".into());
    out.join("\n")
}

fn main() {
    let output = shared::Words::read().option("--output");
    let path = output.map_or_else(|| shared::repo("training/src/cards.h"), Into::into);
    shared::write(&path, &tables());
}
