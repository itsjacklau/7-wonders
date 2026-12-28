//! How good someone's choices are counts in the rating of their first games.

use crate::saved::{finish, open, room, turn};
use serde_json::{json, Value};
use seven_wonders::actions::{judges_choices, record_result};
use seven_wonders::arena::expert_digest;
use seven_wonders::expert;
use seven_wonders::ratings::{choices_rating, elo};
use seven_wonders::table::Table;

fn like_the_expert(table: &Table, i: usize) -> usize {
    let best = expert::choose(&table.game, i, table.game.options(i), None);
    let offers = table.game.offers(i);
    let same = |o: &seven_wonders::offers::Offer| o.action.kind == best.kind && o.action.card.name == best.card.name;
    offers.iter().position(same).expect("an offered move")
}

#[test]
fn the_experts_own_choices_are_no_distance_away() {
    let mut room = room(5, 3, &[]);
    room["judged"] = json!({});
    let mut table = open(&room);
    finish(&mut table, &mut room, |t, i| {
        if i == 0 {
            like_the_expert(t, i)
        } else {
            t.game.offers(i).len() - 1
        }
    });
    record_result(&mut room, &table, 1.0);
    for score in room["results"][0]["scores"].as_array().unwrap() {
        let gap = score["gap"].as_f64().expect("a gap for everyone");
        assert!(if score["uid"] == 1 { gap < 0.02 } else { gap > 0.4 }, "{score}");
    }
    assert!(room.get("judged").is_none());
}

#[test]
fn moves_of_the_timer_and_of_bots_are_left_out() {
    let mut room = room(5, 3, &[]);
    room["judged"] = json!({});
    room["timeouts"] = json!({ "0": [1] });
    room["players"][2]["bot"] = json!(true);
    turn(&mut open(&room), &mut room, |_, _| 0);
    assert_eq!(room["judged"].as_object().unwrap().keys().collect::<Vec<_>>(), ["0"]);
}

#[test]
fn only_games_that_the_network_knows_are_judged() {
    assert!(judges_choices(&json!({})));
    for (rule, value) in [
        ("solo", json!(true)),
        ("agents_only", json!(true)),
        ("variants", json!(["quick"])),
        ("teams", json!(true)),
    ] {
        assert!(!judges_choices(&json!({ rule: value })), "{rule}");
    }
    let mut room = room(5, 3, &[]);
    turn(&mut open(&room), &mut room, |_, _| 0);
    assert!(room["judged"].is_null());
}

#[test]
fn good_choices_count_first_and_then_fade() {
    let rated = |games: usize, gap: Option<f64>| {
        let mut scores =
            json!([{ "name": "a", "uid": 1, "vp": 50, "coins": 0 }, { "name": "b", "uid": 2, "vp": 50, "coins": 0 }]);
        if let Some(gap) = gap {
            scores[0]["gap"] = json!(gap);
        }
        let results: Vec<Value> = (0..games)
            .map(|k| json!({ "scores": scores, "ended": k, "expansions": [] }))
            .collect();
        elo(&results).last().unwrap().ratings[0]
    };
    assert!(rated(1, Some(0.0)) > rated(1, None));
    assert!(rated(1, Some(0.9)) < rated(1, None));
    let [early, late] = [5, 120].map(|games| rated(games, Some(0.0)) - rated(games, None));
    assert!(early > 1.5 * late, "{early} {late}");
}

#[test]
fn the_scale_belongs_to_the_expert() {
    let saved: Value = serde_json::from_str(include_str!("../../../game/choices.json")).unwrap();
    assert_eq!(
        saved["network"],
        expert_digest(),
        "The Expert changed. Measure the scale of the choices again."
    );
    for (expansions, kind) in [(0, "base"), (expert::MODULES.len(), "all")] {
        assert!((choices_rating(expansions, 0.0) - saved[kind][0].as_f64().unwrap()).abs() < 1e-6);
        assert!(choices_rating(expansions, 0.1) > choices_rating(expansions, 0.5) + 200.0);
    }
}
