//! Lets networks and the bots of the site play real online games against each other:
//!
//!     cargo run --release --example match_networks -- PLAYER [PLAYER ...] [--games 100] [--expansions mixed]
//!         [--output games.jsonl]
//!
//! A player is a network file, or expert, hard, medium or easy. The first one sits at every table and the others fill
//! the rest. Without others it plays Hard bots. The games are those of the site's leaderboard, unless `--expansions`
//! says otherwise: all, base, or names such as leaders,cities. `--output` also writes every game, with all its moves
//! and scores, as one line of JSON. `training/versus` is faster for two networks, but it has no bots, and it does not
//! check a file as the site does.

mod shared;

use serde_json::{json, Value};
use seven_wonders::arena::{ahead_of, draw_expansions, inspect, kinds, reached};
use seven_wonders::expert::{Network, MODULES};
use seven_wonders::rng::Rng;
use shared::stop;
use std::path::Path;
use std::sync::Arc;

const LEVELS: [(&str, &str); 4] = [
    ("expert", "neural"),
    ("hard", "adaptive"),
    ("medium", "greedy"),
    ("easy", "random"),
];
const KINDS: [(&str, &str); 5] = [
    ("base", "base game"),
    ("some", "some expansions"),
    ("all", "all expansions"),
    ("few", "3-4 players"),
    ("many", "5-7 players"),
];

struct Player {
    name: String,
    level: &'static str,
    network: Option<Arc<Network>>,
}

fn player(name: String) -> Player {
    if let Some((_, level)) = LEVELS.iter().find(|l| l.0 == name) {
        return Player {
            name,
            level,
            network: None,
        };
    }
    let Ok(data) = std::fs::read(&name) else {
        stop(&format!("{name} is neither a file nor expert, hard, medium or easy."));
    };
    // The same check as on the site.
    if let Err(error) = inspect(&data) {
        stop(&format!("{name}: {error}"));
    }
    let network = Network::read(&data).unwrap_or_else(|error| stop(&format!("{name}: {error}")));
    Player {
        name,
        level: "neural",
        network: Some(Arc::new(network)),
    }
}

/// Who sat where, what each reached, the kinds that the game counts for, and the whole game if it is wanted.
struct Played {
    seats: Vec<usize>,
    reached: Vec<(i32, i32)>,
    kinds: [&'static str; 2],
    record: Option<Value>,
}

fn play(players: &[Player], expansions: Option<&[&'static str]>, whole: bool, seed: usize) -> Played {
    let mut rng = Rng::new(seed as u64);
    let mut seats = vec![0];
    seats.extend((0..2 + seed % 5).map(|_| 1 + rng.below(players.len() - 1)));
    rng.shuffle(&mut seats);
    let mix = draw_expansions(&mut rng);
    let expansions = expansions.unwrap_or(&mix);
    let bots: Vec<_> = seats
        .iter()
        .map(|&k| (players[k].level, players[k].network.clone()))
        .collect();
    let table = shared::play(&bots, expansions, seed, |_, _| ());
    let name =
        |k: &usize| json!({ "name": Path::new(&players[*k].name).file_name().map(|name| name.to_string_lossy()) });
    Played {
        reached: reached(&table),
        kinds: kinds(expansions.len(), seats.len()),
        record: whole.then(|| table.review(seats.iter().map(name).collect())),
        seats,
    }
}

/// How often, from a list of 1 for ahead, 0 for behind and a half for equal.
fn share(seen: &[f64]) -> String {
    let (games, part) = (seen.len() as f64, seen.iter().sum::<f64>() / seen.len() as f64);
    let margin = 196.0 * (part * (1.0 - part) / games).sqrt();
    format!("{:.0}% of the time, ±{margin:.0}", 100.0 * part)
}

fn main() {
    let mut words = shared::Words::read();
    let games = words.number("--games").unwrap_or(100);
    let output = words.option("--output");
    let wanted = words.option("--expansions").unwrap_or("mixed".into());
    let mut names = words.rest();
    match names.len() {
        0 => stop("Name a network file, or expert, hard, medium or easy."),
        1 => names.push("hard".into()),
        _ => {}
    }
    let known = |name: &str| MODULES.into_iter().find(|m| *m == name);
    let expansions: Option<Vec<&str>> = match wanted.as_str() {
        "mixed" => None,
        "all" => Some(MODULES.to_vec()),
        "base" => Some(vec![]),
        list => Some(
            list.split(',')
                .map(|name| known(name).unwrap_or_else(|| stop(&format!("There is no expansion {name}."))))
                .collect(),
        ),
    };
    let players: Vec<Player> = names.into_iter().map(player).collect();
    let all = shared::parallel(games.max(1), |seed| {
        play(&players, expansions.as_deref(), output.is_some(), seed)
    });
    if let Some(path) = output {
        let lines = all
            .iter()
            .filter_map(|game| game.record.as_ref())
            .map(|record| format!("{record}\n"));
        shared::write(Path::new(&path), &lines.collect::<String>());
    }

    let (mut wins, mut fair, mut points) = (0, 0.0, 0);
    let mut ahead: Vec<Vec<f64>> = players.iter().map(|_| vec![]).collect();
    let mut by_kind = KINDS.map(|_| vec![]);
    for game in &all {
        let me = game.seats.iter().position(|&k| k == 0).expect("the first player");
        let mine = game.reached[me];
        wins += game.reached.iter().all(|other| mine >= *other) as usize;
        fair += 1.0 / game.seats.len() as f64;
        points += mine.0;
        for (&k, &other) in game.seats.iter().zip(&game.reached).filter(|(k, _)| **k != 0) {
            let result = ahead_of(mine, other);
            ahead[k].push(result);
            let counts = KINDS
                .iter()
                .zip(&mut by_kind)
                .filter(|(kind, _)| game.kinds.contains(&kind.0));
            counts.for_each(|(_, seen)| seen.push(result));
        }
    }
    let games = all.len() as f64;
    println!(
        "{} won {wins} of {games} games ({:.0}%, an equal player would win {:.0}%), with {:.1} points on average.",
        players[0].name,
        100.0 * wins as f64 / games,
        100.0 * fair / games,
        f64::from(points) / games
    );
    for (player, seen) in players.iter().zip(&ahead).filter(|(_, seen)| !seen.is_empty()) {
        println!("  finished ahead of {} {}", player.name, share(seen));
    }
    println!("By kind of game, against all of them:");
    for ((_, name), seen) in KINDS.iter().zip(&by_kind).filter(|(_, seen)| !seen.is_empty()) {
        println!("  {name:16} {}", share(seen));
    }
}
