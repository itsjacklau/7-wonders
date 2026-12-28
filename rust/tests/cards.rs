//! Every mix of expansions has the same cards as before, in the same words, and the same seed deals the same hands.

use serde_json::{json, Value};
use seven_wonders::cards::{deal_hands, Card, Content, Copied, Cost, Power, Resource, Side, Slot, Stage};
use seven_wonders::rng::Rng;
use seven_wonders::text::{card_info, effect_lines, lobby_boards};
use std::sync::Arc;

mod common;
use common::recorded::{each, same};

fn cost(c: &Cost) -> Value {
    json!([
        c.coins,
        c.resources
            .iter()
            .map(|(r, n)| json!([r.name(), n]))
            .collect::<Vec<_>>()
    ])
}

fn card(c: &Arc<Card>) -> Value {
    let sorted = |slot: Slot| {
        let mut names: Vec<_> = Resource::ALL
            .into_iter()
            .filter(|&r| slot.has(r))
            .map(Resource::name)
            .collect();
        names.sort();
        names
    };
    let slots: Vec<_> = c
        .effects
        .iter()
        .flat_map(|e| match &e.power {
            Power::Production { resources, choice } => vec![resources.iter().chain(choice).copied().collect()],
            Power::MultiProduction { slots } => slots.iter().map(|s| s.iter().copied().collect()).collect(),
            _ => vec![],
        })
        .map(sorted)
        .collect();
    json!([
        c.name,
        c.color.name(),
        cost(&c.cost),
        c.age,
        c.expansion,
        c.effects.len(),
        c.pays_stage(),
        slots
    ])
}

fn stage(s: &Stage) -> Value {
    let copy = s.copy.as_ref().map(|(side, which)| {
        let side = if *side == Side::Left { "left" } else { "right" };
        match which {
            Copied::Last => json!([side, "last"]),
            Copied::Stage(n) => json!([side, n]),
        }
    });
    json!([cost(&s.cost), s.effects.len(), copy, s.choices.len()])
}

fn names(hands: &[Vec<Arc<Card>>]) -> Value {
    hands
        .iter()
        .map(|hand| hand.iter().map(|c| json!(c.name)).collect::<Value>())
        .collect()
}

#[test]
fn has_the_same_cards_and_deals_them_the_same() {
    each("cards", |case| {
        let mix = case["mix"].as_u64().unwrap() as usize;
        let expansions: Vec<&str> = case["expansions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.as_str().unwrap())
            .collect();
        let mut content = Content::load(&expansions);
        if case["old"] == true {
            content.restore("before_revision_7");
        }
        let what = |part: &str| format!("{part} of {expansions:?}");
        same(
            &what("cards"),
            &content.cards.iter().map(card).collect(),
            &case["cards"],
        )?;
        same(
            &what("islands"),
            &content.islands.iter().map(card).collect(),
            &case["islands"],
        )?;
        let wonders = content.wonders.iter().map(|w| {
            let stages: Vec<_> = w.stages.iter().map(stage).collect();
            json!([w.name, w.side, stages, w.any_order, w.extra_coins])
        });
        same(&what("wonders"), &wonders.collect(), &case["wonders"])?;
        let edifices = content.edifices.iter();
        let edifices = edifices.map(|e| json!([e.name, e.age, e.cost, e.penalty.coins, e.penalty.tokens]));
        same(&what("edifices"), &edifices.collect(), &case["edifices"])?;
        let cards = content.cards.iter().chain(&content.islands).map(|c| card_info(c));
        let projects = content.edifices.iter().map(|e| json!(effect_lines(&e.effects)));
        same(&what("words"), &cards.chain(projects).collect(), &case["words"])?;
        if case["old"] != true {
            // As text, because the lobby shows the Wonders in this order.
            same(
                &what("boards"),
                &json!(lobby_boards(&content).to_string()),
                &case["boards"],
            )?;
        }
        let deals = (3..8).map(|players| {
            let mut rng = Rng::new((mix * 10 + players) as u64);
            let mut deal = vec![];
            if expansions.contains(&"leaders") {
                let (mut hands, left) = content.deal_leaders(players, &mut rng);
                hands.push(left);
                deal.push(names(&hands));
            }
            for age in 1..=3 {
                deal.push(names(&deal_hands(&content.deck(age, players, &mut rng, 2), players)));
            }
            json!(deal)
        });
        same(&what("deals"), &deals.collect(), &case["deals"])
    });
}
