//! Who won, which games count and how they move the ratings.

use crate::common::site::{root, Family};
use serde_json::{json, Value};
use seven_wonders::arena::expert_digest;
use seven_wonders::ratings::{
    bot_rating, counted, elo, expected_points, is_ranked, keep_rules, mode_of, places, ranked_expansions, ranked_rules,
    rated_as, Rated, BOT_NAMES, EXPANSIONS,
};

/// A finished game from the account, the points and the coins of each player.
fn result(ended: i64, table: &[(i64, i64, i64)]) -> Value {
    let score =
        |&(uid, vp, coins): &(i64, i64, i64)| json!({ "name": uid.to_string(), "uid": uid, "vp": vp, "coins": coins });
    json!({ "scores": table.iter().map(score).collect::<Vec<_>>(), "ended": ended })
}

/// The places, the ratings and the changes of the latest of these games.
fn last(results: &[Value]) -> (Vec<usize>, Vec<f64>, Vec<f64>) {
    let game = elo(results).pop().unwrap();
    (game.places, game.ratings, game.changes)
}

fn near_zero(x: f64) -> bool {
    x.abs() < 1e-6
}

#[test]
fn elo_weighs_opponents_places_and_points() {
    let (_, ratings, changes) = last(&[result(1, &[(1, 50, 3), (2, 50, 3), (3, 50, 3)])]);
    assert_eq!((ratings, changes), (vec![1500.0; 3], vec![0.0; 3]));
    // Coins break a tie, and a clear win moves more than a close one.
    assert_eq!(last(&[result(1, &[(1, 40, 1), (2, 40, 5), (3, -3, 0)])]).0, [2, 1, 3]);
    let [close, clear] = [41, 60].map(|vp| last(&[result(1, &[(1, vp, 0), (2, 40, 0)])]).2);
    assert!(clear[0] > close[0]);
    assert!(near_zero(clear.iter().sum()));
    // The same win is worth more against the stronger player. Games count in the order played.
    let against = |rival: i64| {
        let mut results = vec![result(9, &[(3, 50, 0), (rival, 45, 0)])];
        results.extend((1..6).map(|k| result(k, &[(1, 60, 0), (2, 40, 0)])));
        last(&results).2[0]
    };
    assert!(against(1) > against(2));
}

#[test]
fn bots_of_one_level_share_a_rating_that_stays() {
    for name in BOT_NAMES {
        assert_eq!(
            rated_as(&json!({ "name": name, "uid": null })),
            Rated::Bot("adaptive".into())
        );
    }
    let named = json!({ "name": BOT_NAMES[0], "uid": null, "strategy": "random" });
    assert_eq!(rated_as(&named), Rated::Bot("random".into()));
    // Losing to the Expert costs less than losing to the Hard bot, and beating it earns more.
    let against = |level: &str, mine: i64| {
        let mut game = result(1, &[(1, mine, 0), (0, 50, 0)]);
        game["scores"][1] = json!({ "name": "Athena", "uid": null, "strategy": level, "vp": 50, "coins": 0 });
        last(&[game])
    };
    let (_, ratings, changes) = against("neural", 40);
    assert_eq!((ratings[1], changes[1]), (2000.0, 0.0));
    assert!(against("adaptive", 40).2[0] < changes[0]);
    assert!(against("neural", 60).2[0] > against("adaptive", 60).2[0]);
}

#[test]
fn a_siege_and_practice_have_no_rating() {
    let scores =
        json!([{ "name": "A", "uid": 1, "vp": 40, "won": false }, { "name": "B", "uid": 2, "vp": 30, "won": false }]);
    let mut room = json!({
        "created": 1, "expansions": ranked_expansions("all"), "results": [{ "scores": scores, "ended": 5, "unranked": true }],
    });
    assert!(counted(&room, 0.0).is_empty()); // everyone lost together
    room["results"][0]["scores"][0]["won"] = json!(true);
    let found = counted(&room, 0.0);
    assert_eq!((found.len(), mode_of(&room, &found[0])), (1, Value::Null));
    assert!(counted(&room, 5.0).is_empty()); // the leaderboard was reset after it
    room["solo"] = json!(true);
    assert!(counted(&room, 0.0).is_empty());
}

#[test]
fn finished_games_keep_their_kind_when_the_room_changes() {
    let scores =
        json!([{ "name": "A", "uid": 1, "vp": 1, "won": true }, { "name": "B", "uid": 2, "vp": 1, "won": false }]);
    let old = json!({
        "created": 1, "expansions": ranked_expansions("all"), "results": [{ "scores": scores, "ended": 5, "round": 1 }],
    });
    for change in [
        json!({ "ranked": false }),
        json!({ "ranked": true, "expansions": ["base"] }),
        json!({ "ranked": false, "variants": ["quick"] }),
    ] {
        let mut room = old.clone();
        keep_rules(&mut room);
        crate::saved::set(&mut room, change);
        keep_rules(&mut room);
        let found = counted(&room, 0.0);
        assert_eq!((found.len(), mode_of(&room, &found[0])), (1, json!("all")));
        assert_eq!(
            (&found[0]["expansions"], &found[0]["variants"]),
            (&json!(EXPANSIONS), &json!([]))
        );
    }
}

#[test]
fn scores_above_the_reference_raise_a_rating() {
    // People who only play each other still find their level from their points.
    let rated = |points: i64, variants: Value| {
        let game = |k: i64| {
            let mut game = result(k, &[(1, points, 0), (2, points, 1), (3, points, 2)]);
            crate::saved::set(&mut game, json!({ "expansions": [], "variants": variants }));
            game
        };
        let results: Vec<Value> = (0..20).map(game).collect();
        last(&results).1.iter().sum::<f64>() / 3.0
    };
    let [low, middle, high] = [30, 50, 70].map(|points| rated(points, json!([])));
    assert!(high > middle + 50.0 && middle > low + 50.0, "{low} {middle} {high}");
    assert!(near_zero(rated(70, json!(["quick"])) - 1500.0)); // house rules change what points mean
}

#[test]
fn reference_scores_belong_to_the_expert() {
    let text = std::fs::read(root().join("web/benchmark.json")).unwrap();
    let saved: Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(
        saved["network"],
        expert_digest(),
        "The Expert changed. Measure the reference scores again."
    );
    for (kind, expansions) in [("base", vec![]), ("all", EXPANSIONS.map(|e| json!(e)).to_vec())] {
        // What Leaderboard → Scores draws.
        for part in ["levels", "winning", "sources", "pace", "first", "colors", "wonders"] {
            assert!(saved[kind].get(part).is_some(), "{kind} {part}");
        }
        for age in ["1", "2", "3"] {
            assert!(
                saved[kind]["first"][age].as_array().is_some_and(|all| !all.is_empty()),
                "{kind} {age}"
            );
        }
        for (level, scores) in saved[kind]["levels"].as_object().unwrap() {
            let rating = bot_rating(level, expansions.len(), None).unwrap();
            let expected = expected_points(&expansions, 5, rating);
            assert!(
                (expected - scores[0].as_f64().unwrap()).abs() < 9.0,
                "{kind} {level}: {expected}"
            );
        }
    }
}

#[test]
fn older_rooms_count_as_they_did() {
    assert!(is_ranked(&json!({})));
    for room in [
        json!({ "variants": ["quick"] }),
        json!({ "solo": true }),
        json!({ "ranked": true, "solo": true }),
    ] {
        assert!(!is_ranked(&room), "{room}");
    }
    // Then every mix of expansions was ranked. A game counts for the mode it matches.
    let mut every = EXPANSIONS.to_vec();
    every.push("base");
    every.reverse();
    for (expansions, mode) in [
        (vec!["base"], json!("base")),
        (every, json!("all")),
        (vec!["base", "leaders"], Value::Null),
    ] {
        assert_eq!(mode_of(&json!({ "expansions": expansions }), &json!({})), mode);
    }
    assert_eq!(
        mode_of(&json!({ "expansions": ["base"] }), &json!({ "unranked": true })),
        Value::Null
    );
}

fn finish(family: &Family, who: &str, mut seen: Value) -> Value {
    while seen["phase"] == "playing" {
        let pick = json!({ "code": seen["code"], "round": seen["round"], "step": seen["step"], "index": 0 });
        seen = family.send("pick", who, pick);
        assert!(seen.get("error").is_none(), "{seen}");
    }
    seen
}

fn games(rows: &Value) -> i64 {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| r["games"].as_i64().unwrap())
        .sum()
}

#[test]
fn games_with_house_rules_count_only_under_all_games() {
    let family = Family::new();
    let ada = family.register("Ada");
    let wanted = json!({ "capacity": 3, "bots": 2, "mode": "random", "sides": "A", "variants": ["quick"] });
    let code = family.send("create", &ada, wanted)["code"].clone();
    let seen = finish(
        &family,
        &ada,
        family.send("sync", &ada, json!({ "code": code, "version": null })),
    );
    assert_eq!(seen["phase"], "finished");
    let listing = family.send("directory", &ada, json!({}));
    assert_eq!(listing["ranked_leaders"], json!({ "base": [], "all": [] }));
    assert_eq!(listing["records"].as_array().unwrap().len(), 1);
    assert_eq!(
        listing["records"][0]["rating"],
        json!([1500, listing["leaders"][0]["rating"]])
    );
    let began = seen["ratings"].as_array().unwrap().iter().filter(|r| r[0] == 1500);
    assert_eq!(began.count(), 1); // the person, and not the bots
}

#[test]
fn every_game_counts_and_ranked_games_count_twice() {
    let family = Family::new();
    let ada = family.register("Ada");
    let mut finals = vec![];
    for ranked in [Value::Null, json!("base"), json!("all")] {
        let wanted = json!({
            "capacity": 3, "bots": 2, "mode": "random", "sides": "A", "expansions": ["leaders"], "variants": ["ambitions"],
            "seating": "fixed", "ranked": ranked, "title": "Mine", "pace": "days",
        });
        let code = family.send("create", &ada, wanted)["code"]
            .as_str()
            .unwrap()
            .to_string();
        // A ranked room keeps its name, size and timer, and gets the rules of its mode.
        let room = family.saved(&code);
        let same = ranked_rules()
            .as_object()
            .unwrap()
            .iter()
            .all(|(key, rule)| room[key] == *rule);
        assert_eq!(same, ranked != Value::Null);
        let mode = ranked.as_str().and_then(ranked_expansions);
        assert_eq!(room["expansions"], json!(mode.unwrap_or(vec!["base", "leaders"])));
        assert_eq!(
            json!([room["title"], room["capacity"], room["pace"]]),
            json!(["Mine", 3, "days"])
        );
        let mut seen = family.send("sync", &ada, json!({ "code": code, "version": null }));
        if ranked != Value::Null {
            seen = family.send("seat", &ada, json!({ "code": code, "wonder": seen["offer"][0] }));
            let wonder = &seen["players"][seen["me"].as_u64().unwrap() as usize]["wonder"];
            seen = family.send(
                "side",
                &ada,
                json!({ "code": code, "round": 1, "wonder": wonder, "side": "A" }),
            );
        }
        let seen = finish(&family, &ada, seen);
        assert_eq!((&seen["phase"], &seen["ranked"]), (&json!("finished"), &ranked));
        finals.push((code, ranked));
        let listing = family.send("directory", &ada, json!({}));
        assert_eq!(games(&listing["leaders"]), finals.len() as i64);
        for mode in ["base", "all"] {
            let played = finals.iter().any(|(_, ranked)| ranked == mode) as i64;
            assert_eq!(games(&listing["ranked_leaders"][mode]), played, "{mode}");
        }
    }
    let listing = family.send("directory", &ada, json!({}));
    let mut told: Vec<_> = listing["records"].as_array().unwrap().iter().collect();
    told.sort_by_key(|r| finals.iter().position(|(code, _)| r["code"] == *code));
    let told: Vec<_> = told
        .iter()
        .map(|r| (r["code"].as_str().unwrap().to_string(), r["ranked"].clone()))
        .collect();
    assert_eq!(told, finals);
}

/// Partners sit side by side: seats 0 and 1, 2 and 3, 4 and 5.
fn team_scores(table: &[(i64, i64)]) -> Vec<Value> {
    let score = |(i, (vp, coins)): (usize, &(i64, i64))| json!({ "name": i.to_string(), "uid": i, "vp": vp, "coins": coins, "team": i / 2 });
    table.iter().enumerate().map(score).collect()
}

#[test]
fn places_of_teams() {
    for (table, wanted) in [
        (&[(70, 0), (30, 0), (52, 0), (50, 0)][..], &[2, 2, 1, 1][..]),
        (&[(50, 3), (50, 0), (60, 0), (40, 2)], &[1, 1, 2, 2]),
        (
            &[(50, 3), (50, 0), (60, 1), (40, 2), (9, 9), (9, 9)],
            &[1, 1, 1, 1, 3, 3],
        ),
    ] {
        assert_eq!(places(&team_scores(table)), wanted);
    }
}

#[test]
fn partners_gain_the_same_rating() {
    let scores = team_scores(&[(70, 0), (30, 0), (50, 0), (40, 0)]);
    let (order, _, changes) = last(&[json!({ "scores": scores, "ended": 1 })]);
    assert_eq!(order, [1, 1, 2, 2]);
    assert_eq!((changes[0], changes[2]), (changes[1], changes[3]));
    assert!(changes[0] > 0.0 && near_zero(changes.iter().sum()));
}
