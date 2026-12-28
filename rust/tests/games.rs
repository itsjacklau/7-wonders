//! Random games of every expansion, house rule and rules revision go as they went before.
//!
//! The dice of a seed make the room and choose the moves. After each step the test looks at the choices and their
//! prices, the cities and scores, what each seat sees, what every bot would do and what the Expert thinks. The
//! recording has a short mark for each of these, so a failure names the seed, the turn and the part that changed.

use serde_json::{json, Value};
use seven_wonders::bots::{values, Bot};
use seven_wonders::cards::Card;
use seven_wonders::expert::{advice, choose, think, Champion};
use seven_wonders::game::{Action, Game, Moves};
use seven_wonders::offers::Offer;
use seven_wonders::rng::Rng;
use seven_wonders::room::Room;
use seven_wonders::table::{past_points, Table};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const MODULES: [&str; 7] = [
    "leaders",
    "cities",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];
/// Each with the expansions that it excludes.
const HOUSE_RULES: [(&str, &[&str]); 4] = [
    ("quick", &["edifice", "babel", "armada"]),
    ("ambitions", &[]),
    ("decrees", &[]),
    ("siege", &["cities", "babel", "armada"]),
];
const LEVELS: [&str; 6] = ["random", "greedy", "adaptive", "warlord", "merchant", "scholar"];

mod common;
use common::recorded::{each, same};

fn names(cards: &[Arc<Card>]) -> Vec<&str> {
    cards.iter().map(|c| c.name.as_str()).collect()
}

fn offer(o: &Offer) -> Value {
    let pay = o.pay.clone().unwrap_or_default();
    let goods: Vec<_> = pay.goods.iter().map(|(s, r)| [s.name(), r.name()]).collect();
    let (a, sail) = (&o.action, o.sail.map(|t| t.name()));
    json!([
        a.kind.name(),
        a.card.name,
        o.place,
        o.cost,
        pay.left,
        pay.right,
        pay.far,
        goods,
        o.chain,
        o.tax,
        o.join,
        o.gain,
        o.tile,
        sail,
        a.freeze,
        a.stage
    ])
}

fn city(game: &Game, i: usize) -> Value {
    let (p, score) = (&game.players[i], game.score(i));
    json!({
        "cards": names(&p.cards), "coins": p.coins, "debt": p.debt, "edifice_debt": p.edifice_debt,
        "diplomacy": p.diplomacy, "tokens": p.tokens, "stages": p.built_slots, "picks": p.built_variants,
        "under": names(&p.stage_cards), "entombed": names(&p.entombed), "leaders": names(&p.leaders_hand),
        "copied": names(&p.copied_leaders), "fleets": p.fleets, "islands": names(&p.islands),
        "naval": p.naval_tokens, "tiles": p.tiles, "pawns": p.pawns[1..],
        "edifices": p.edifices.iter().map(|e| &e.name).collect::<Vec<_>>(), "shields": p.shields(),
        "strength": p.naval(), "score": score.parts().into_iter().collect::<std::collections::BTreeMap<_, _>>(),
        "total": score.total(),
    })
}

fn shared(game: &Game) -> Vec<(&'static str, Value)> {
    let wars = game
        .conflicts
        .iter()
        .map(|w| json!([w.tokens, w.active, w.win, w.lose, w.passed, w.boardings, w.fronts]));
    let sieges = game
        .variants
        .sieges
        .iter()
        .map(|s| json!([s.strength, s.defense, s.held, s.walls]));
    vec![
        ("discard", json!(names(&game.discard_pile))),
        ("transfers", json!(game.transfers.len())),
        ("unused", json!(game.unused_powers)),
        ("tower", json!(game.tower.placed)),
        ("wars", wars.collect()),
        (
            "battles",
            game.fleets
                .battles
                .iter()
                .map(|b| json!([b.strength, b.tokens, b.active]))
                .collect(),
        ),
        ("sieges", sieges.collect()),
        ("fleet_events", json!(game.fleets.events.len())),
        (
            "projects",
            game.projects.all.iter().map(|p| json!(p.state.name())).collect(),
        ),
    ]
}

/// Every number of the Expert.
fn expert(game: &Game, i: usize, action: &Action) -> Value {
    let show = |a: &Action| json!([a.kind.name(), a.card.name, a.stage, a.join, a.sail, a.freeze]);
    let hand = game.options(i);
    let (thought, known) = (
        think(game, i, hand, Champion::of(game).network()),
        advice(game, i, hand),
    );
    let (moves, scores): (Vec<Value>, Vec<f64>) = thought.moves.iter().map(|(a, s)| (show(a), s)).unzip();
    let (shares, order): (Vec<f64>, Vec<Value>) = known.shares.iter().map(|(s, a)| (s, show(a))).unzip();
    json!({
        "seat": i, "moves": moves, "scores": scores, "value": thought.value, "best": show(&choose(game, i, hand, None)),
        "shares": shares, "order": order, "chance": known.chance, "gap": known.gap(action),
    })
}

/// The move of every bot, and for the Hard ones the value of each move.
fn bots(game: &Game, i: usize, turn: usize) -> Value {
    let level = |level: &&str| {
        let a = Bot::named(level, Rng::new(turn as u64))
            .expect("a level")
            .choose(game, i);
        let shown = json!([a.kind.name(), a.card.name, a.payment, a.stage, a.join, a.sail, a.freeze]);
        json!([level, shown, values(level, game, i)])
    };
    let kind = game.ask.as_ref().expect("a question").kind.name();
    let hint = ["play", "last_card", "discard_build"]
        .contains(&kind)
        .then(|| game.practice_hint(i));
    json!([LEVELS.iter().map(level).collect::<Vec<_>>(), hint])
}

/// What two seats and somebody who only watches see.
fn views(table: &Table, seat: usize) -> Value {
    let acting = table.game.acting();
    let pending = acting.iter().skip(1).map(|i| (i.to_string(), json!(0))).collect();
    let last = acting.last().copied().unwrap_or(0);
    let timeout = acting.first().map(|&i| table.on_timeout(i));
    let seen = [
        table.view(seat, &pending),
        table.view(last, &pending),
        table.public_view(seat, &pending),
    ];
    json!([seen, timeout])
}

/// Six letters for all of this. Fractions count to six digits, because the last ones depend on the computer.
fn mark(all: &Value) -> Value {
    fn feed(v: &Value, into: &mut Sha256) {
        match v {
            Value::Array(all) => {
                into.update(b"[");
                all.iter().for_each(|v| feed(v, into));
                into.update(b"]");
            }
            Value::Object(all) => {
                into.update(b"{");
                for (key, v) in all {
                    into.update(key);
                    into.update(b":");
                    feed(v, into);
                }
                into.update(b"}");
            }
            Value::Number(n) => match n.as_f64() {
                Some(f) if f.fract() != 0.0 => into.update(format!("{f:.5e},")),
                _ => into.update(format!("{n},")),
            },
            other => into.update(format!("{other},")),
        }
    }
    let mut hash = Sha256::new();
    feed(all, &mut hash);
    json!(hash.finalize()[..3]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>())
}

/// A room with any mix of expansions, house rules and revisions of the rules. Half of the rooms have the newest rules.
fn room(seed: u64, dice: &mut Rng) -> Value {
    let revision = *dice.choice(&[7, 7, 7, 7, 7, 7, 1, 2, 3, 4, 5, 6]);
    let mixed = |k: usize| seed % 3 == 0 || seed >> k & 1 == 1;
    let expansions: Vec<&str> = (0..MODULES.len()).filter(|&k| mixed(k)).map(|k| MODULES[k]).collect();
    let fits = |clash: &[&str]| !clash.iter().any(|name| expansions.contains(name));
    let mut variants = vec![];
    for (name, clash) in HOUSE_RULES {
        if dice.below(10) < 3 && fits(clash) {
            variants.push(name);
        }
    }
    let n = 3 + seed as usize % 5;
    let seat = |i: usize, side: &str| json!({ "name": format!("P{i}"), "wonder": "", "side": side, "bot": false });
    let players: Vec<_> = (0..n).map(|i| seat(i, dice.choice::<&str>(&["A", "B"]))).collect();
    json!({
        "seed": seed, "log": [], "pending": {}, "phase": "playing", "expansions": expansions, "variants": variants,
        "rules_revision": revision, "teams": (n == 4 || n == 6) && dice.below(10) < 4, "timeouts": { "3": [0] },
        "covered": { "5": [1, 2] }, "expert": seed % 11 != 0, "bonus": seed % 13 != 0, "players": players,
    })
}

fn play(seed: u64) -> Result<Value, String> {
    let mut dice = Rng::new(seed);
    let mut room: Room = serde_json::from_value(room(seed, &mut dice)).map_err(|e| e.to_string())?;
    let mut table = Table::open(&room)?;
    let mut turns = vec![];
    while !table.game.done() {
        let (g, k) = (&table.game, turns.len());
        let acting = g.acting();
        let (mut moves, mut offers) = (Moves::new(), vec![]);
        for &i in &acting {
            let own = g.offers(i);
            offers.push(own.iter().map(offer).collect::<Value>());
            // Prefer to build something, or random players own little.
            let builds: Vec<_> = own
                .iter()
                .filter(|o| !["discard", "skip"].contains(&o.action.kind.name()))
                .collect();
            let chosen = if !builds.is_empty() && dice.below(10) < 8 {
                dice.choice(&builds).action.clone()
            } else {
                dice.choice(&own).action.clone()
            };
            moves.insert(i, chosen);
        }
        let ask = g.ask.as_ref().expect("a question");
        let mut turn = json!({
            "at": format!("{} {}.{}", ask.kind.name(), g.age, g.turn), "offers": mark(&json!(offers)),
            "views": mark(&views(&table, (seed as usize + k) % g.n)), "bots": mark(&bots(g, acting[acting.len() - 1 - k % acting.len()], k)),
        });
        if seed % 7 == 0 {
            let i = acting[k % acting.len()];
            turn["expert"] = mark(&json!([expert(g, i, &moves[&i]), table.coach(i)]));
        }
        table.step(moves).map_err(|e| format!("turn {k}: {e}"))?;
        let g = &table.game;
        turn["cities"] = mark(&(0..g.n).map(|i| city(g, i)).collect());
        turn["table"] = mark(&shared(g).into_iter().map(|(_, v)| v).collect());
        turns.push(turn);
    }
    let review = table.review(json!([]));
    let played = json!({
        "turns": turns, "winner": table.game.winner(), "totals": (0..table.game.n).map(|i| table.game.score(i).total()).collect::<Vec<_>>(),
        "views": mark(&views(&table, 0)), "review": mark(&review), "past": mark(&json!(past_points(&review))),
    });
    // The saved room gives the same game.
    room.log = serde_json::from_value(json!(table.log)).map_err(|e| e.to_string())?;
    let saved = Table::open(&room).map_err(|e| format!("saved room: {e}"))?;
    if json!(saved.journal) != json!(table.journal) || views(&saved, 0) != views(&table, 0) {
        return Err("the saved room is another game".into());
    }
    Ok(played)
}

#[test]
fn plays_as_before() {
    each("games", |case| {
        let what = format!("seed {}", case["seed"]);
        let played = play(case["seed"].as_u64().unwrap()).map_err(|e| format!("{what}: {e}"))?;
        same(&what, &played, &case["game"])
    });
}
