//! What cards, stages and costs do, in words. The page shows these lines as they are.

use crate::cards::{
    Card, Content, Copied, Cost, Counted, Effect, Goods, Island, Power, Resource, Scope, Side, Slot, Stage, Symbol,
};
use serde_json::{json, Value};

/// The words on the printed cards.
pub fn resource(r: Resource) -> &'static str {
    ["Wood", "Stone", "Ore", "Clay", "Glass", "Loom", "Papyrus"][r as usize]
}

/// Resources in the order of their names in the card files.
pub(crate) fn sorted(slot: Slot) -> impl Iterator<Item = Resource> {
    use Resource::*;
    let all = [Bricks, Glass, Linen, Ore, Paper, Stone, Wood];
    all.into_iter().filter(move |&r| slot.has(r))
}

fn any_of(resources: impl IntoIterator<Item = Resource>) -> String {
    let slot: Slot = resources.into_iter().collect();
    let of = |raw: bool| {
        Resource::ALL
            .into_iter()
            .filter(|r| r.is_raw() == raw)
            .collect::<Slot>()
    };
    if slot == of(true) {
        "Any raw material".into()
    } else if slot == of(false) {
        "Any manufactured good".into()
    } else {
        sorted(slot).map(resource).collect::<Vec<_>>().join(" / ")
    }
}

fn side(of: Side) -> &'static str {
    match of {
        Side::Left => "left",
        Side::Right => "right",
        Side::Both => "both",
    }
}

fn scope(of: Scope) -> &'static str {
    match of {
        Scope::Own => "self",
        Scope::Neighbours => "neighbours",
        Scope::Both => "both",
        Scope::Others => "others",
    }
}

pub(crate) fn plural(n: i32) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn describe(effect: &Effect) -> String {
    // Some effects always have the same words, whatever the card file says.
    match &effect.power {
        Power::Military { shields } => format!("{shields} Shield{}", plural(*shields)),
        Power::Science { symbol } => match symbol {
            Symbol::Tablet => "Tablet",
            Symbol::Gear => "Gear",
            Symbol::Compass => "Compass",
        }
        .into(),
        Power::ScienceWild { .. } => "Any science".into(),
        Power::VictoryPoints { points } => format!("{points} Victory pts"),
        Power::Coins { amount } => format!("+{amount} Coins"),
        Power::Trade {
            side: from,
            category,
            price,
        } => {
            let goods = match category {
                Goods::Raw => "raw",
                Goods::Manufactured => "manufactured",
                Goods::Both => "both",
            };
            format!("Buy {goods} ({}) {price}c", side(*from))
        }
        Power::Debt { amount, scope: whose } => format!("{amount} debt ({})", scope(*whose)),
        Power::Diplomacy { count: 1 } => "Diplomacy".into(),
        Power::Diplomacy { count } => format!("Diplomacy x{count}"),
        Power::Plunder { amount, scope: whose } => format!("others -{amount}c ({})", scope(*whose)),
        Power::Grant { amount, scope: whose } => format!("others +{amount}c ({})", scope(*whose)),
        Power::GainToken { value } => format!("+war token ({value})"),
        Power::Naval { strength } => format!("{strength} naval strength"),
        Power::AdvanceFleet { fleet: Some(fleet), .. } => format!("Move your {} fleet 1 space for free", fleet.name()),
        Power::AdvanceFleet { count: 1, .. } => "Move a fleet of your choice 1 space for free".into(),
        Power::AdvanceFleet { count, .. } => format!("Move {count} different fleets 1 space each for free"),
        Power::Boarding { side: to } => {
            format!(
                "Also fight the player two seats to your {} at the end of this Age",
                side(*to)
            )
        }
        Power::Pirates => "Everyone else loses coins equal to their commercial level".into(),
        Power::DrawIsland { level } => format!("Take a random level {level} island"),
        Power::FarTrade { side: to, count } => format!(
            "{} per turn, buy 1 resource for 1 coin from the player two seats to your {}",
            if *count == 1 { "Once" } else { "Twice" },
            side(*to)
        ),
        Power::ScienceMajority => "One more of the science symbol you have most of".into(),
        Power::FleetPower { power } => match power {
            Island::Immune => "Taxes and pirates cost you nothing",
            Island::SitOut => "You can stay out of naval battles",
            Island::Discount => "Every fleet move you pay for costs 1 resource less",
            Island::Income => "Gain 1 coin whenever one of your fleets moves",
            Island::FreeFleet => "Each Wonder stage moves a fleet of your choice for free",
        }
        .into(),
        Power::CommercialPoints { vp_each } => format!("{vp_each} points for each commercial level you have"),
        Power::IslandPoints { vp_each } => format!("{vp_each} points for each island you have"),
        Power::BestColor => "1 point for each card of the color you have most of".into(),
        Power::PlayLastCard => "Play the last card of each Age".into(),
        Power::FreeBuild { .. } => "Once per Age: build a card for free".into(),
        Power::BuildFromDiscard { .. } => "Build a discarded card for free".into(),
        Power::CopyGuild { .. } => "Copy a neighbour's guild".into(),
        Power::Tally(t) if t.what != Counted::ResourceSymbols => {
            let mut colors: Vec<_> = t.colors.iter().map(|c| c.name()).collect();
            colors.sort();
            let target = match t.what {
                _ if !colors.is_empty() => colors.join("/"),
                Counted::Colors => "colors".into(),
                Counted::WonderStages => "wonder stages".into(),
                Counted::DefeatTokens => "defeat tokens".into(),
                Counted::Tokens => "tokens".into(),
                Counted::VictoryTokens => "victory tokens".into(),
                Counted::Coins => "coins".into(),
                Counted::ResourceSymbols => unreachable!("these have their own words"),
            };
            let points = (t.vp_each != 0).then(|| format!("{} VP", t.vp_each));
            let coins = (t.coins_each != 0).then(|| format!("{}c", t.coins_each));
            let amounts: Vec<_> = points.into_iter().chain(coins).collect();
            let whose = match t.scope {
                Scope::Own => "you",
                Scope::Neighbours => "neighbours",
                Scope::Both => "you + neighbours",
                Scope::Others => "all others",
            };
            let most = t.limit.map(|n| format!(", up to {n}")).unwrap_or_default();
            format!("{} / {target} ({whose}){most}", amounts.join(" +"))
        }
        _ => match (&effect.description, &effect.power) {
            (Some(words), _) => words.clone(),
            (None, Power::BuildIncome { .. }) => "Build income".into(),
            (None, power) => panic!("the card file has no words for {power:?}"),
        },
    }
}

/// What `effects` do, a line for each effect or resource.
pub fn effect_lines(effects: &[Effect]) -> Vec<String> {
    let line = |e: &Effect| match &e.power {
        Power::Production { resources, choice } => vec![any_of(resources.iter().chain(choice).copied())],
        Power::MultiProduction { slots } => slots.iter().map(|s| any_of(s.iter().copied())).collect(),
        _ => vec![describe(e)],
    };
    effects.iter().flat_map(line).collect()
}

/// A cost such as `2 coins, 2 Stone, 1 Glass`, or `free`.
pub fn cost_text(cost: &Cost) -> String {
    let mut parts = vec![];
    if cost.coins != 0 {
        parts.push(format!("{} coin{}", cost.coins, plural(cost.coins)));
    }
    let mut resources = cost.resources.clone();
    resources.sort_by_key(|(r, _)| r.name());
    parts.extend(resources.iter().map(|(r, n)| format!("{n} {}", resource(*r))));
    if parts.is_empty() {
        "free".into()
    } else {
        parts.join(", ")
    }
}

/// The color and Age of a card, and what it says line by line.
pub fn card_info(card: &Card) -> Value {
    let mut text = vec![format!("Cost: {}", cost_text(&card.cost))];
    text.extend(effect_lines(&card.effects));
    text.extend(card.chain_requires.iter().map(|name| format!("Free if you own {name}")));
    if !card.chain_enables.is_empty() {
        text.push(format!("Unlocks {}", card.chain_enables.join(", ")));
    }
    json!({ "name": card.name, "title": card.name, "color": card.color.name(), "age": card.age, "text": text })
}

/// The cost and effects of a stage. `choices` appears when its builder picks one of several.
pub fn stage_info(forms: &[Stage]) -> Value {
    let one = |s: &Stage| json!({ "cost": cost_text(&s.cost), "effects": effect_lines(&s.effects) });
    let mut info = one(&forms[0]);
    if forms.len() > 1 {
        info["choices"] = forms.iter().map(one).collect();
    }
    info
}

/// Both sides of every Wonder that a game with these cards can deal, for the lobby.
pub fn lobby_boards(content: &Content) -> Value {
    let mut boards = json!({});
    for w in &content.wonders {
        let stage = |s: &Stage| {
            let Some((from, which)) = &s.copy else {
                return stage_info(s.forms());
            };
            let which = match which {
                Copied::Last => "last stage".into(),
                Copied::Stage(n) => format!("stage {n}"),
            };
            let words = format!("Copy {} neighbor’s {which}", side(*from));
            json!({ "cost": "Same cost", "effects": [words] })
        };
        if boards[&w.name].is_null() {
            boards[&w.name] = json!({});
        }
        boards[&w.name][&w.side] = json!({
            "stages": w.stages.iter().map(stage).collect::<Vec<_>>(),
            "powers": effect_lines(&w.effects),
            "produces": w.starting_resource.map_or("No resource", resource),
        });
    }
    boards
}
