//! Writes `web/js/card-data.js` and `web/js/card-prints.js`, what the page knows about every card, Wonder, project and
//! island. Run it after changing a card file or the words in `src/text.rs`:
//!
//!     cargo run --release --example card_data

mod shared;

use serde_json::{json, Map, Value};
use seven_wonders::armada::{COINS, ISLANDS, POINTS, TAX};
use seven_wonders::cards::{file, Card, Color, Content, Edifice};
use seven_wonders::player::{LEVEL, NAVAL};
use seven_wonders::room::{BONUS, EXPERT};
use seven_wonders::table::trade_help;
use seven_wonders::text::{cost_text, effect_lines, lobby_boards};
use shared::ascii;
use std::path::PathBuf;

const MODULES: [&str; 8] = [
    "base",
    "cities",
    "leaders",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];
/// What the tiles of the Tower of Babel do.
const TILES: [&str; 24] = [
    "Pay 1 coin per Age to build a red card",
    "Red cards cost no resources",
    "Brown cards with two symbols do not work",
    "Trading Posts, Marketplace, Caravansery and Forum do not work",
    "Take 1 coin per Age when you build a blue card",
    "Pay 1 coin per Age to build a blue card",
    "You can also use the chains of your neighbors",
    "Blue cards cost 1 coin per resource instead of the resources",
    "Glass, loom and papyrus from neighbors cost 1 coin less",
    "Glass, loom and papyrus from neighbors cost 1 coin more",
    "Wood, stone, clay and ore from neighbors cost 1 coin less",
    "Wood, stone, clay and ore from neighbors cost 1 coin more",
    "Pay 1 coin per Age to build with a chain",
    "Take 1 coin per Age when you build with a chain",
    "Wonder stages cost no resources",
    "Pay 1 coin per Age to build a Wonder stage",
    "Everyone has 1 extra wood or stone each turn",
    "Everyone has 1 extra clay or ore each turn",
    "Victory tokens are one Age lower: 5 becomes 3, 3 becomes 1, 1 becomes nothing",
    "Brown cards with one symbol make as many as you need",
    "Everyone has 1 extra glass, loom or papyrus each turn",
    "Defeat tokens count twice",
    "Guilds cost 1 coin per resource instead of the resources",
    "Take 5 coins when you build a guild",
];

/// What is printed on each card, from the files as they are.
fn prints() -> Map<String, Value> {
    let mut prints = Map::new();
    for module in ["base", "cities", "leaders", "promos", "armada"] {
        let data = file(module);
        let lists = [&data["cards"], &data["islands"]]
            .into_iter()
            .filter_map(Value::as_array);
        for card in lists.flatten() {
            let cost = card["cost"]["resources"].as_object().into_iter().flatten();
            let units =
                cost.flat_map(|(name, n)| std::iter::repeat_n(json!(name), n.as_u64().expect("a number") as usize));
            let mut print = json!({
                "cost": units.collect::<Vec<_>>(), "coins": card["cost"]["coins"], "requires": card["chain_requires"],
                "chains": card["chain_enables"], "players": card["at_players"][0], "effects": card["effects"],
            });
            let empty = |v: &Value| v.is_null() || v == 0 || v.as_array().is_some_and(Vec::is_empty);
            print.as_object_mut().expect("a print").retain(|_, value| !empty(value));
            prints.entry(card["name"].as_str().expect("a name")).or_insert(print);
        }
    }
    prints
}

/// What the Guide says about a card. `deals` is filled for each Age in which it appears.
fn told(card: &Card) -> Value {
    let (leader, name) = (card.color == Color::White, card.name.as_str());
    let price = match leader && card.cost.coins == 0 {
        true if card.pays_stage() => "1 coin for each resource of the Wonder stage".into(),
        true => "1 coin per Age".into(),
        false => cost_text(&card.cost),
    };
    let group = match name {
        _ if !leader => "",
        _ if EXPERT.contains(&name) => "Expert",
        _ if BONUS.contains(&name) => "Cities bonus",
        _ => "Standard",
    };
    let mut text = vec![format!("Cost: {price}")];
    text.extend(trade_help(name).map_or_else(|| effect_lines(&card.effects), |words| vec![words.into()]));
    json!({ "color": card.color.name(), "group": group, "expansion": card.expansion, "text": text, "deals": [] })
}

fn project(e: &Edifice) -> Value {
    let p = &e.penalty;
    let penalty = match p.color {
        Some(color) => json!({ "color": color.name() }),
        None if p.coins > 0 => json!({ "coins": p.coins }),
        None => json!({ "tokens": p.tokens }),
    };
    json!({
        "name": e.name, "age": e.age, "cost": e.cost, "reward": effect_lines(&e.effects), "penalty": penalty,
        "state": "built",
    })
}

/// The whole Guide. It has every card there is, and never what a game dealt.
fn guide() -> Value {
    let content = Content::load(&MODULES);
    let mut cards = Map::new();
    for card in &content.cards {
        let info = cards.entry(&card.name).or_insert_with(|| told(card));
        if card.age.is_some() || card.guild {
            let deal = json!({ "age": card.age.unwrap_or(3), "players": card.at_players });
            info["deals"].as_array_mut().expect("a list").push(deal);
        }
    }
    let island = |c: &Card| json!({ "color": "island", "expansion": "armada", "level": c.age, "text": effect_lines(&c.effects) });
    let islands: Map<_, _> = content.islands.iter().map(|c| (c.name.clone(), island(c))).collect();
    let tiles: Map<_, _> = (1..)
        .zip(TILES)
        .map(|(k, text): (i32, _)| (k.to_string(), json!(text)))
        .collect();
    json!({
        "cards": cards, "wonders": lobby_boards(&content),
        "edifices": content.edifices.iter().map(|e| project(e)).collect::<Vec<_>>(), "tiles": tiles, "islands": islands,
        // What each space of a shipyard gives, from the start space on.
        "fleets": { "naval": NAVAL, "coins": COINS, "tax": TAX, "level": LEVEL, "points": POINTS, "islands": ISLANDS },
    })
}

/// Both files, each with its name.
pub fn files() -> [(&'static str, String); 2] {
    let note = "// Generated by rust/examples/card_data.rs";
    let lines: String = prints()
        .iter()
        .map(|(name, print)| format!("  {}: {},\n", ascii(name), ascii(print)))
        .collect();
    [
        (
            "card-data.js",
            format!("{note}\nconst catalogData = {};\n", ascii(&guide())),
        ),
        ("card-prints.js", format!("{note}\nconst prints = {{\n{lines}}};\n")),
    ]
}

fn main() {
    let folder = shared::Words::read().option("--output");
    let folder = folder.map_or_else(|| shared::repo("web/js"), PathBuf::from);
    files()
        .iter()
        .for_each(|(name, text)| shared::write(&folder.join(name), text));
}
