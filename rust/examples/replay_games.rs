//! Prints random games with every city after each step, for `tests/replay.mjs`, which runs it: `replay_games GAMES`

mod shared;

use serde_json::{json, Map, Value};
use seven_wonders::expert::MODULES;
use seven_wonders::game::Decision;
use seven_wonders::player::{Player, Track};
use seven_wonders::rng::Rng;
use seven_wonders::table::Table;

fn cities(table: &Table) -> Value {
    let city = |p: &Player| {
        let mut tokens = p.tokens.clone();
        let mut stages: Vec<usize> = p.built_slots.iter().map(|k| k + 1).collect();
        tokens.sort();
        stages.sort();
        let fleet = |t: &Track| (t.name().to_string(), json!(p.fleets[*t as usize]));
        json!({
            "cards": p.cards.iter().map(|c| &c.name).collect::<Vec<_>>(), "coins": p.coins, "debt": p.debt,
            "edifice_debt": p.edifice_debt.iter().sum::<i32>(), "diplomacy": p.diplomacy, "tokens": tokens,
            "stages": stages, "fleets": Track::ALL.iter().map(fleet).collect::<Map<_, _>>(),
            "islands": p.islands.iter().map(|c| &c.name).collect::<Vec<_>>(), "naval": p.naval_tokens,
        })
    };
    table.game.players.iter().map(city).collect()
}

fn play(seed: usize) -> Value {
    let (mut rng, n) = (Rng::new(seed as u64), 3 + seed % 5);
    let picked = |(k, _): &(usize, &str)| seed.is_multiple_of(3) || seed >> k & 1 == 1;
    let mut expansions = vec!["base"];
    expansions.extend(MODULES.into_iter().enumerate().filter(picked).map(|(_, m)| m));
    // Teams only change even-sized Armada tables, so half of those play in teams.
    let teams = expansions.contains(&"armada") && matches!(n, 4 | 6) && seed.is_multiple_of(2);
    let seat =
        |i: usize| json!({ "name": format!("P{i}"), "wonder": "", "side": rng.choice(&["A", "B"]), "bot": false });
    let players: Vec<Value> = (0..n).map(seat).collect();
    let mut room = json!({
        "seed": seed, "log": [], "pending": {}, "phase": "playing", "expansions": expansions, "teams": teams,
        "players": players,
    });
    let mut table = Table::open(&serde_json::from_value(room.clone()).expect("a room")).expect("a deal");
    let mut after = vec![];
    while !table.game.done() {
        let secret = matches!(table.game.decision, Decision::Draft | Decision::Tile);
        for i in table.game.acting() {
            room["pending"][i.to_string()] = json!(rng.below(table.game.offers(i).len()));
        }
        table.resolve(&mut room).expect("legal moves");
        if !secret {
            after.push(cities(&table));
        }
    }
    let mut view = table.view(0, &Map::new());
    let mut game = json!({
        "seed": seed, "after": after, "phase": room["phase"], "players": room["players"], "teams": teams,
    });
    for key in ["opening", "journal", "draft_direction", "cities"] {
        game[key] = view[key].take();
    }
    game
}

fn main() {
    let words = shared::Words::read().rest();
    let games = words
        .first()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| shared::stop("replay_games GAMES"));
    println!("{}", Value::from(shared::parallel(games, play)));
}
