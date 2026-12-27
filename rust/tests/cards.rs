//! Every mix of expansions has the same cards as in Python, in the same words, and the same seed deals the same hands.

use serde_json::{json, Value};
use seven_wonders::cards::{deal_hands, Card, Content, Copied, Cost, Power, Resource, Side, Slot, Stage};
use seven_wonders::rng::Rng;
use seven_wonders::text::{card_info, effect_lines, lobby_boards};
use std::sync::Arc;

mod common;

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
fn has_the_cards_of_python_and_deals_them_the_same() {
    let cases = common::python("python_cards.py");
    assert_eq!(cases.as_array().unwrap().len(), 128);
    for (mix, case) in cases.as_array().unwrap().iter().enumerate() {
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
        assert_eq!(
            case["cards"],
            content.cards.iter().map(card).collect::<Value>(),
            "{expansions:?}"
        );
        assert_eq!(case["islands"], content.islands.iter().map(card).collect::<Value>());
        let wonders = content.wonders.iter().map(|w| {
            json!([
                w.name,
                w.side,
                w.stages.iter().map(stage).collect::<Vec<_>>(),
                w.any_order,
                w.extra_coins
            ])
        });
        assert_eq!(case["wonders"], wonders.collect::<Value>(), "{expansions:?}");
        let edifices = content
            .edifices
            .iter()
            .map(|e| json!([e.name, e.age, e.cost, e.penalty.coins, e.penalty.tokens]));
        assert_eq!(case["edifices"], edifices.collect::<Value>());
        let cards = content.cards.iter().chain(&content.islands).map(|c| card_info(c));
        let projects = content.edifices.iter().map(|e| json!(effect_lines(&e.effects)));
        for (ours, python) in cards.chain(projects).zip(case["words"].as_array().unwrap()) {
            assert_eq!(&ours, python, "{expansions:?}");
        }
        if let Some(boards) = case["boards"].as_str() {
            // As text, because the lobby shows the Wonders in this order.
            let python: Value = serde_json::from_str(boards).unwrap();
            assert_eq!(lobby_boards(&content).to_string(), python.to_string(), "{expansions:?}");
        }
        for players in 3..8 {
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
            assert_eq!(
                case["deals"][players - 3],
                json!(deal),
                "{expansions:?} with {players} players"
            );
        }
    }
}
