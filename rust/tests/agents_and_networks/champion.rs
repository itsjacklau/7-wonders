//! The Expert plays every kind of game with its strongest network, and each champion is on record.

use crate::common::site::Family;
use crate::list;
use serde_json::{json, Value};
use seven_wonders::arena::{inspect, play_batch};
use seven_wonders::directory::is_the_expert;
use seven_wonders::expert::{Champion, MODULES};
use seven_wonders::ratings::{bot_rating, champions, elo};
use seven_wonders::rng::Rng;
use seven_wonders::table::Table;

#[test]
fn each_kind_of_game_has_its_network() {
    let kind = |expansions: &[&str], teams: bool, players: usize| {
        let seat = |i| json!({ "name": format!("P{i}"), "wonder": "", "side": "A", "bot": true, "strategy": "random" });
        let players: Vec<Value> = (0..players).map(seat).collect();
        let expansions = [&["base"], expansions].concat();
        let room = json!({ "seed": 1, "expansions": expansions, "players": players });
        let mut table = Table::open(&serde_json::from_value(room).unwrap()).unwrap();
        table.game.teams = teams;
        Champion::of(&table.game)
    };
    for (expansions, teams, players, champion) in [
        (&[][..], false, 5, Champion::Base),
        (&["leaders"], false, 5, Champion::Some),
        (&MODULES, false, 5, Champion::All),
        (&MODULES, true, 5, Champion::Some),
        (&MODULES[2..], false, 5, Champion::All),
        (&MODULES[..6], false, 5, Champion::Some),
        (&MODULES[3..], false, 5, Champion::Some),
        (&[], false, 3, Champion::Three),
        (&[], false, 4, Champion::Base),
        (&["leaders"], false, 3, Champion::Some),
    ] {
        assert_eq!(
            kind(expansions, teams, players),
            champion,
            "{expansions:?} {teams} {players}"
        );
    }
    for champion in [Champion::Base, Champion::All, Champion::Some, Champion::Three] {
        assert_eq!(inspect(champion.file()).unwrap(), 512, "{champion:?}");
    }
}

#[test]
fn ratings_only_go_up_and_the_first_stays() {
    let (known, kinds) = (champions(), ["base", "some", "all", "every"]);
    assert_eq!(kinds.map(|kind| known[0].rating(kind)), [2000.0; 4]);
    for (before, after) in known.iter().zip(&known[1..]) {
        assert!(before.since() < after.since());
        assert!(after.rating("every") > before.rating("every"));
        for kind in kinds {
            assert!(after.rating(kind) >= before.rating(kind), "{kind}");
        }
    }
}

#[test]
fn an_older_game_counts_with_the_expert_of_its_time() {
    let [first, last] = [&champions()[0], champions().last().unwrap()];
    assert_eq!(bot_rating("neural", 0, Some(first.since())), Some(2000.0));
    assert_eq!(bot_rating("neural", 0, Some(last.since())), Some(last.rating("base")));
    let gain = |ended: f64| {
        let scores = json!([
            { "name": "Ann", "uid": 1, "vp": 60, "coins": 1, "won": true },
            { "name": "Atlas", "strategy": "neural", "vp": 50, "coins": 1, "won": false },
        ]);
        elo([&json!({ "scores": scores, "ended": ended, "expansions": [] })])[0].changes[0]
    };
    assert!(gain(last.since()) > gain(first.since()));
}

#[test]
fn networks_play_again_after_a_new_expert() {
    let family = Family::new();
    // A batch without games only looks whether the Expert is a new one.
    let meet = || play_batch(&family.folder.0, 0, Rng::new(1u32)).unwrap();
    meet();
    let db = family.database();
    for (id, agent) in [(1, None), (2, Some("digest"))] {
        let sql = "INSERT INTO networks (id,uid,name,digest,hidden,sent,agent,games,rating) VALUES (?1,1,?2,?1,1,0,?3,30,1900)";
        db.execute(sql, (id, format!("n{id}"), agent)).unwrap();
        db.execute("INSERT INTO network_pairs VALUES (-1,?,1,0)", [id]).unwrap();
    }
    let games = || {
        let sql = "SELECT group_concat(games) FROM (SELECT games FROM networks WHERE id>0 ORDER BY id)";
        db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
    };
    meet();
    assert_eq!(games(), "30,30");
    db.execute("UPDATE settings SET value='an older one' WHERE key='expert'", [])
        .unwrap();
    meet();
    // An agent needs minutes for a game, so it keeps its own.
    assert_eq!(games(), "0,30");
    let pairs: String = db
        .query_row("SELECT group_concat(a || ' ' || b) FROM network_pairs", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(pairs, "-1 2");
}

#[test]
fn the_coach_can_stay_with_the_owner() {
    let family = Family::with(|config| config.coach = "2".into());
    for (name, coach) in [("Ann", false), ("Owner", true)] {
        let lobby = family.send("directory", &family.register(name), json!({}));
        assert_eq!(
            (&lobby["expert_bot"], &lobby["coach"]),
            (&json!(true), &json!(coach)),
            "{name}"
        );
    }
}

#[test]
fn only_the_expert_counts_as_the_champion() {
    let scores = json!([
        { "name": "Atlas", "strategy": "neural" },
        { "name": "Atlas", "strategy": "search" }, // the Expert that looks ahead
        { "name": "Ann", "uid": 1 },
        { "name": "Atlas", "strategy": "adaptive" },
        { "name": "Atlas", "strategy": "neural", "network": 3 },
    ]);
    let found: Vec<bool> = list(&scores).iter().map(is_the_expert).collect();
    assert_eq!(found, [true, true, false, false, false]);
}
