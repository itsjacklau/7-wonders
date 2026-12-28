//! Random whole games: what must hold in every game, whatever people do.
//!
//! `GAMES=2000 cargo test --release --test rulebook whole_games` plays more of them.

use crate::saved::{bots_from, open, room, view};
use serde_json::{json, Map, Value};
use seven_wonders::cards::Content;
use seven_wonders::expert::MODULES;
use seven_wonders::game::{Decision, Kind};
use seven_wonders::rng::Rng;
use seven_wonders::table::{past_points, Table};
use std::collections::BTreeSet;

/// What some games together have shown, so that no card, board or question is left out.
#[derive(Default)]
struct Seen {
    boards: BTreeSet<(String, String)>,
    cards: BTreeSet<String>,
    asked: BTreeSet<&'static str>,
    done: BTreeSet<&'static str>,
    /// Logs that got their points back.
    rebuilt: usize,
}

fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| panic!("no number: {v}"))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |all| all)
}

fn check_scores(seen: &Value) {
    for city in list(&seen["cities"]) {
        let (score, science) = (&city["score_breakdown"], &city["science_detail"]);
        let parts = score.as_object().unwrap().iter().filter(|(key, _)| *key != "total");
        assert_eq!(
            number(&score["total"]),
            parts.map(|(_, points)| number(points)).sum::<i64>()
        );
        assert_eq!(city["score"], score["total"]);
        let counts: Vec<i64> = science["counts"].as_object().unwrap().values().map(number).collect();
        let points = counts.iter().map(|n| n * n).sum::<i64>() + number(&science["sets"]) * number(&science["bonus"]);
        assert_eq!(
            (number(&science["points"]), number(&score["science"])),
            (points, points)
        );
        // Every symbol counted has a source: printed, copied, doubled or a free choice.
        let extra =
            list(&science["copied"]).len() + list(&science["free"]).len() + science["doubled"].is_string() as usize;
        assert!(counts.iter().sum::<i64>() >= extra as i64);
        if let [from, to, gain] = list(&science["swap"]) {
            assert!(number(gain) > 0 && from != to);
        }
        assert_eq!(
            number(&score["military"]),
            list(&city["tokens"]).iter().map(number).sum::<i64>()
        );
        assert_eq!(
            number(&score["treasury"]),
            number(&city["coins"]) / 3 - number(&city["debt"])
        );
        if score["edifices"].is_number() {
            assert!(number(&score["edifices"]) >= -number(&city["edifice_debt"]));
        }
        let stages = list(&city["board"]["stages"]);
        assert_eq!(
            number(&city["stages_built"]) as usize,
            stages.iter().filter(|s| s["built"] == true).count()
        );
        for stage in stages {
            // Only the back of the card under a stage is told.
            assert_eq!(stage["built"] == true, stage.get("back").is_some());
            assert!(
                stage["built"] == false || [json!(1), json!(2), json!(3), json!("leader")].contains(&stage["back"])
            );
        }
    }
}

/// What a seat may not know: the hands of others, their tiles and their Leaders.
fn check_secrets(table: &Table, seat: usize, seen: &Value) {
    let game = &table.game;
    let named = |v: &Value| {
        list(v)
            .iter()
            .map(|name| name.as_str().unwrap().to_string())
            .collect::<BTreeSet<_>>()
    };
    let mut open: BTreeSet<String> = named(&seen["hand"]);
    open.extend(named(&seen["reserve"]));
    if game.decision == Decision::Choice {
        open.extend(game.options(seat).iter().map(|c| c.name.clone()));
    }
    let public: BTreeSet<String> = game
        .players
        .iter()
        .flat_map(|p| p.cards.iter().chain(&p.islands))
        .map(|c| c.name.clone())
        .collect();
    open.extend(public.iter().cloned());
    let told = |v: &Value| v["cards"].as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
    assert!(told(seen).is_subset(&open), "{:?}", told(seen).difference(&open));
    if seen["tower"].is_object() {
        assert_eq!(seen["tower"]["mine"], json!(game.players[seat].tiles));
    }
    let watched = table.public_view(seat, &Map::new());
    assert!(told(&watched).is_subset(&public));
    for key in ["hand", "actions", "reserve", "causes"] {
        assert_eq!(watched[key], json!([]), "{key}");
    }
    assert!(watched["shown"].is_null() && watched["ambition"].is_null());
    // There is one of each Leader, so the name of one that others hold must not be anywhere.
    let (seen, watched) = (seen.to_string(), watched.to_string());
    for (i, player) in game.players.iter().enumerate() {
        for leader in &player.leaders_hand {
            let name = format!("\"{}\"", leader.name);
            assert!(
                i == seat || open.contains(&leader.name) || !seen.contains(&name),
                "{seat} sees {name}"
            );
            assert!(
                public.contains(&leader.name) || !watched.contains(&name),
                "everyone sees {name}"
            );
        }
    }
}

/// What a seat is asked and offered.
fn check_question(table: &Table, seat: usize, seen: &mut Seen) {
    let game = &table.game;
    let hand: Vec<&str> = game.options(seat).iter().map(|c| c.name.as_str()).collect();
    let shown = view(table, seat);
    match game.decision {
        // A penalty takes one of your cards, or a pair of tokens such as "3+5".
        Decision::Penalty => {
            let cards: Vec<_> = hand.iter().filter(|name| !name.contains('+')).collect();
            assert_eq!(shown["hand"], json!(cards));
        }
        Decision::Loss | Decision::Victory | Decision::Choice | Decision::Tile => assert_eq!(shown["hand"], json!([])),
        _ => seen.cards.extend(hand.iter().map(|name| name.to_string())),
    }
    if game.decision == Decision::Loss {
        let (asked, causes) = (&shown["actions"][0], list(&shown["causes"]));
        let owed: i64 = causes.iter().map(|c| number(&c["coins"])).sum();
        assert_eq!(owed, number(&asked["value"]) + number(&asked["debt"]));
    }
    if game.decision == Decision::Play {
        let extra = game.has("cities") as usize + game.has("armada") as usize;
        assert_eq!(hand.len(), 7 + extra - game.turn);
        assert_eq!(shown["hand"], json!(hand)); // also when two of its cards are the same
        if hand.iter().collect::<BTreeSet<_>>().len() < hand.len() {
            seen.done.insert("two copies in a hand");
        }
    }
    check_secrets(table, seat, &shown);
}

/// A move at random, but with more builds and stages than a die would give.
fn pick(table: &Table, seat: usize, dice: &mut Rng, seen: &mut Seen) -> usize {
    let mut offers = table.game.offers(seat);
    assert!(!offers.is_empty(), "nothing to choose");
    let kind = match dice.below(100) {
        0..54 => Kind::Build,
        54..76 => Kind::Wonder,
        76..89 => Kind::Free,
        89..93 => Kind::Discard,
        _ => Kind::Tower,
    };
    let of = |fits: &dyn Fn(Kind) -> bool| -> Vec<usize> {
        (0..offers.len()).filter(|&k| fits(offers[k].action.kind)).collect()
    };
    let wanted = [
        of(&|k| k == kind),
        of(&|k| !matches!(k, Kind::Discard | Kind::Tower)),
        of(&|_| true),
    ];
    let index = *dice.choice(wanted.iter().find(|all| !all.is_empty()).unwrap());
    let chosen = offers.swap_remove(index).action;
    seen.done.insert(chosen.kind.name());
    for (what, is) in [
        ("a fleet sailed", chosen.sail),
        ("a project joined", chosen.join),
        ("hands frozen", chosen.freeze),
    ] {
        if is {
            seen.done.insert(what);
        }
    }
    index
}

fn play(seed: u64, seen: &mut Seen) {
    let mut dice = Rng::new(seed);
    let expansions: Vec<&str> = (0..MODULES.len())
        .filter(|k| (seed / 5) >> k & 1 == 1)
        .map(|k| MODULES[k])
        .collect();
    let mut room = room(seed, 3 + seed as usize % 5, &expansions);
    for player in room["players"].as_array_mut().unwrap() {
        player["side"] = json!(*dice.choice(&["A", "B"]));
    }
    let mut table = open(&room);
    let boards = table
        .game
        .players
        .iter()
        .map(|p| (p.wonder.name.clone(), p.wonder.side.clone()));
    seen.boards.extend(boards);
    let mut turns = [0; 4];
    while !table.game.done() {
        assert!(table.log.len() < 200, "the game does not end");
        seen.asked.insert(table.game.decision.name());
        turns[table.game.age as usize] += (table.game.decision == Decision::Play) as usize;
        // Views are slow, so each step looks at one of the seats that must choose.
        let acting = table.game.acting();
        check_question(&table, acting[table.log.len() % acting.len()], seen);
        for i in acting {
            room["pending"][i.to_string()] = json!(pick(&table, i, &mut dice, seen));
        }
        table.resolve(&mut room).unwrap();
        for p in &table.game.players {
            assert!(p.coins >= 0);
            assert_eq!(
                p.cards.iter().map(|c| &c.name).collect::<BTreeSet<_>>().len(),
                p.cards.len(),
                "a card twice"
            );
        }
    }
    let each = 6 + table.game.has("cities") as usize + table.game.has("armada") as usize;
    assert_eq!(turns, [0, each, each, each]);
    let last = view(&table, 0);
    assert_eq!(
        (&room["phase"], &last["decision"]),
        (&json!("finished"), &json!("finished"))
    );
    check_scores(&last);
    if seed % 9 == 0 {
        assert_eq!(last, view(&open(&room), 0), "the saved game plays differently");
    }
    // Logs have kept their points since before Babel and Armada.
    if !table.game.has("babel") && !table.game.has("armada") {
        let mut old = table.review(json!([]));
        let events = old["journal"].as_array_mut().unwrap();
        let points: Vec<Value> = events.iter_mut().map(|e| e["points"].take()).collect();
        match past_points(&old) {
            Some(found) => {
                assert_eq!(json!(found), json!(points));
                seen.rebuilt += 1;
            }
            // Only a card buried under Stonehenge stays unknown.
            None => assert!(table
                .game
                .players
                .iter()
                .any(|p| p.wonder.name == "Stonehenge" && p.wonder.side == "B")),
        }
    }
}

#[test]
fn random_games_keep_the_rules() {
    let games: u64 = std::env::var("GAMES").map_or(400, |n| n.parse().expect("a number"));
    let parts = 8;
    let part = |k: u64| {
        let mut seen = Seen::default();
        for seed in (k..games).step_by(parts as usize) {
            let run = std::panic::AssertUnwindSafe(|| play(seed, &mut seen));
            if let Err(why) = std::panic::catch_unwind(run) {
                eprintln!("seed {seed} fails");
                std::panic::resume_unwind(why);
            }
        }
        seen
    };
    let mut all = Seen::default();
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..parts).map(|k| scope.spawn(move || part(k))).collect();
        for run in runs {
            let seen = run.join().expect("every game holds");
            all.boards.extend(seen.boards);
            all.cards.extend(seen.cards);
            all.asked.extend(seen.asked);
            all.done.extend(seen.done);
            all.rebuilt += seen.rebuilt;
        }
    });
    let content = Content::load(&[&["base"], &MODULES[..]].concat());
    let boards: BTreeSet<_> = content
        .wonders
        .iter()
        .map(|w| (w.name.clone(), w.side.clone()))
        .collect();
    let cards: BTreeSet<_> = content.cards.iter().map(|c| c.name.clone()).collect();
    assert_eq!(
        boards.symmetric_difference(&all.boards).collect::<Vec<_>>(),
        Vec::<&(String, String)>::new()
    );
    assert_eq!(
        cards.symmetric_difference(&all.cards).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
    assert!(all.asked.contains("penalty"), "{:?}", all.asked);
    for what in [
        "two copies in a hand",
        "a fleet sailed",
        "a project joined",
        "hands frozen",
        "tower",
        "free",
        "skip",
    ] {
        assert!(all.done.contains(what), "no game had {what}");
    }
    assert!(all.rebuilt > 20, "{}", all.rebuilt);
}

#[test]
fn bots_and_replay() {
    for seed in 0..10 {
        let expansions = if seed >= 5 {
            &["cities", "leaders", "wonderpack"][..]
        } else {
            &[]
        };
        let mut room = room(seed, 3 + seed as usize % 5, expansions);
        for (i, player) in room["players"].as_array_mut().unwrap().iter_mut().enumerate() {
            player["side"] = json!(["A", "B"][(i + seed as usize) % 2]);
        }
        bots_from(&mut room, 1);
        let mut table = open(&room);
        crate::saved::finish(&mut table, &mut room, |_, _| 0);
        assert!(table.log.len() < 80);
        let last = view(&table, 0);
        check_scores(&last);
        assert_eq!(last, view(&open(&room), 0));
    }
}
