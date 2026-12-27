//! Random games of every expansion, house rule and rules revision go move for move as in Python.
//! After each step the choices, their prices, the cities, the scores and what each seat sees must be the same.
//!
//! `GAMES=5000 cargo test --release --test games` plays more of them, and `FIRST` starts at another seed.
//! Every bot must choose the same in one seat of each step. In every seventh game, or in all of them with `EXPERT=1`, the Expert must also think the same.

use serde_json::{json, Value};
use seven_wonders::bots::{values, Bot};
use seven_wonders::cards::Card;
use seven_wonders::expert::{advice, choose, think, Champion};
use seven_wonders::game::{Action, Game, Moves};
use seven_wonders::offers::Offer;
use seven_wonders::rng::Rng;
use seven_wonders::room::Room;
use seven_wonders::table::{past_points, Table};
use std::sync::Arc;

mod common;
use common::same;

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

/// Every number of the Expert, to the last bit.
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

/// The move of every bot, and for the Hard ones the value of each move to the last bit.
fn bots(game: &Game, i: usize, turn: usize, python: &Value) -> Value {
    let levels = python["levels"].as_object().unwrap();
    let found = levels.iter().map(|(level, theirs)| {
        let mut bot = Bot::named(level, Rng::new(turn as u64)).expect("a level");
        let a = bot.choose(game, i);
        let shown = json!([a.kind.name(), a.card.name, a.payment, a.stage, a.join, a.sail, a.freeze]);
        let values = if theirs[1].is_null() {
            Value::Null
        } else {
            json!(values(level, game, i))
        };
        (level.clone(), json!([shown, values]))
    });
    let levels: serde_json::Map<_, _> = found.collect();
    let hint = python["hint"].is_u64().then(|| game.practice_hint(i));
    json!({ "seat": i, "levels": levels, "hint": hint })
}

/// What some seats and somebody who only watches see.
fn seen(at: &str, table: &Table, python: &Value) -> Result<(), String> {
    let pending = python["pending"].as_object().unwrap();
    let (seats, views) = (python["seats"].as_array().unwrap(), python["views"].as_array().unwrap());
    for (k, (seat, theirs)) in seats.iter().zip(views).enumerate() {
        let i = seat.as_u64().unwrap() as usize;
        let mut ours = if k == 2 || table.game.done() && k == 1 {
            table.public_view(i, pending)
        } else {
            table.view(i, pending)
        };
        if theirs.get("journal").is_none() {
            let view = ours.as_object_mut().unwrap();
            view.retain(|key, _| !["journal", "recent", "events"].contains(&key.as_str()));
        }
        same(&format!("{at}: view {k} of seat {i}"), &ours, theirs)?;
    }
    if let Some(&i) = table.game.acting().first() {
        same(
            &format!("{at}: timeout"),
            &json!(table.on_timeout(i)),
            &python["timeout"],
        )?;
    }
    Ok(())
}

fn replay(game: &Value) -> Result<(), String> {
    let revision = &game["revision"];
    let mut room: Room = serde_json::from_value(game["room"].clone()).map_err(|e| e.to_string())?;
    let log = std::mem::take(&mut room.log);
    let mut table = Table::open(&room)?;
    for (k, step) in game["steps"].as_array().unwrap().iter().enumerate() {
        let g = &table.game;
        let ask = g.ask.as_ref().ok_or(format!("step {k}: our game is over"))?;
        let at = format!(
            "seed {} (rules {revision}) step {k}, {} {}",
            game["seed"], step["decision"], step["question"]
        );
        same(
            &at,
            &json!([ask.kind.name(), g.age, g.turn]),
            &json!([step["decision"], step["age"], step["turn"]]),
        )?;
        let mut moves = Moves::new();
        for (seat, offers) in step["offers"].as_object().unwrap() {
            let i: usize = seat.parse().unwrap();
            let ours = g.offers(i);
            let shown: Value = ours.iter().map(offer).collect();
            same(
                &format!("{at}: offers of seat {i} (cards {:?})", names(&g.players[i].cards)),
                &shown,
                offers,
            )?;
            let pick = step["moves"][seat].as_u64().unwrap() as usize;
            moves.insert(i, ours[pick].action.clone());
        }
        if let Some(seat) = step["expert"]["seat"].as_u64() {
            let i = seat as usize;
            same(&format!("{at}: Expert"), &expert(g, i, &moves[&i]), &step["expert"])?;
            same(&format!("{at}: coach"), &table.coach(i), &step["coach"])?;
        }
        seen(&at, &table, &step["seen"])?;
        let seat = step["bots"]["seat"].as_u64().unwrap() as usize;
        same(
            &format!("{at}: bots of seat {seat}"),
            &bots(g, seat, k, &step["bots"]),
            &step["bots"],
        )?;
        let played: Vec<_> = moves
            .iter()
            .map(|(i, a)| format!("{i}: {} {}", a.kind.name(), a.card.name))
            .collect();
        let at = format!("{at}, after {played:?}");
        table.step(moves).map_err(|e| format!("{at}: {e}"))?;
        let g = &table.game;
        for i in 0..g.n {
            same(&format!("{at}: city {i}"), &city(g, i), &step["cities"][i])?;
        }
        shared(g)
            .iter()
            .try_for_each(|(key, ours)| same(&format!("{at}: {key}"), ours, &step[*key]))?;
    }
    let at = format!("seed {} (rules {revision})", game["seed"]);
    if !table.game.done() {
        return Err(format!("{at}: our game goes on"));
    }
    seen(&at, &table, &game["end"])?;
    same("winner", &json!(table.game.winner()), &game["winner"])?;
    let players = game["review"]["players"].clone();
    same(&format!("{at}: review"), &table.review(players), &game["review"])?;
    if game["past"] != "unknown" {
        same(
            &format!("{at}: past points"),
            &json!(past_points(&game["review"])),
            &game["past"],
        )?;
    }
    same(&format!("{at}: log"), &json!(table.log), &game["room"]["log"])?;
    room.log = log;
    let saved = Table::open(&room).map_err(|e| format!("{at}, saved room: {e}"))?;
    same(
        &format!("{at}: saved room"),
        &json!(saved.journal),
        &json!(table.journal),
    )
}

#[test]
fn plays_like_python() {
    common::compare("python_games.py", 256, replay);
}
