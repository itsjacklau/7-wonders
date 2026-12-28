//! Makes a network the Expert for one kind of game, if it is stronger than the one that plays it now:
//!
//!     cargo run --release --example crown -- FILE base|three|all|some [NAME OF THE TRAINER] [--games N] [--output FOLDER]
//!
//! It needs a C compiler. Both networks play thousands of new deals, each one twice with the seats changed over. Only
//! a clear win counts. "all" and "some" stand for several mixes of expansions, and the network may not be weaker in
//! any of them. "three" is the base game with three players, and "base" is the one with more.
//!
//! For a try, `--games` sets the number of deals of each mix, and `--output` takes the new files instead of the game.

mod shared;

use serde_json::{json, Value};
use seven_wonders::arena::inspect;
use seven_wonders::expert::MODULES;
use seven_wonders::rng::Rng;
use seven_wonders::table::round;
use shared::{data, repo, stop};
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "crown FILE base|three|all|some [NAME OF THE TRAINER] [--games N] [--output FOLDER]";
const EVERY: usize = (1 << MODULES.len()) - 1;

struct Kind {
    file: &'static str,
    /// The fewest and the most players.
    players: [usize; 2],
    /// The mixes to test in, as one bit for each expansion, and how many deals of each. The first is the main one.
    mixes: Vec<(usize, usize)>,
    /// Its games on the leaderboard, and how many of those it is, because every number of players is as common.
    board: &'static str,
    share: f64,
    told: &'static str,
}

fn kind(name: &str) -> Option<Kind> {
    let (file, players, mixes, board, share, told) = match name {
        "base" => (
            "expert-base.bin",
            [4, 7],
            vec![(0, 20000)],
            "base",
            0.8,
            "the base game with four or more players",
        ),
        "three" => (
            "expert-three.bin",
            [3, 3],
            vec![(0, 20000)],
            "base",
            0.2,
            "the base game with three players",
        ),
        "all" => {
            let without = (0..MODULES.len())
                .filter(|&i| MODULES[i] != "armada")
                .map(|i| (EVERY ^ 1 << i, 3000));
            let mixes = [(EVERY, 8000)].into_iter().chain(without).collect();
            (
                "expert-all.bin",
                [3, 7],
                mixes,
                "all",
                1.0,
                "five or more expansions with Armada",
            )
        }
        "some" => {
            let mixes = [3, 1, 2, 8, 64, 11, 67, 48, 63].map(|mix| (mix, 3000)).to_vec();
            ("expert.bin", [3, 7], mixes, "some", 1.0, "the other mixes and teams")
        }
        _ => return None,
    };
    Some(Kind {
        file,
        players,
        mixes,
        board,
        share,
        told,
    })
}

fn run(command: &mut Command) -> String {
    let done = command
        .current_dir(repo("training"))
        .output()
        .expect("the program starts");
    if !done.status.success() {
        stop(&String::from_utf8_lossy(&done.stderr));
    }
    String::from_utf8(done.stdout).expect("text")
}

/// How often a seat of the new network finishes ahead, in percent, and how far that can be off.
fn ahead(new: &Path, old: &Path, mix: usize, deals: usize, players: [usize; 2]) -> (f64, f64) {
    let first = Rng::secret().below(1 << 29) + (1 << 30); // deals that no training run or earlier test chose
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() - 1).max(1);
    let numbers = [mix, deals, first, threads, 0, players[0], players[1]].map(|n| n.to_string());
    let text = run(Command::new("./panel").arg(new).arg(old).args(numbers));
    let found = text.split_once(" ahead ").and_then(|(_, rest)| {
        let (share, rest) = rest.split_once("% +-")?;
        Some((share.parse().ok()?, rest.split_whitespace().next()?.parse().ok()?))
    });
    found.unwrap_or_else(|| stop(&format!("panel said: {text}")))
}

fn main() {
    let mut words = shared::Words::read();
    let games = words.number("--games");
    let output = words.option("--output").map(PathBuf::from);
    let words = words.rest();
    let (Some(new), Some(kind), true) = (words.first(), words.get(1).and_then(|name| kind(name)), words.len() < 4)
    else {
        stop(USAGE);
    };
    let new = Path::new(new)
        .canonicalize()
        .unwrap_or_else(|error| stop(&format!("{new}: {error}")));
    let network = std::fs::read(&new).expect("a file");
    if let Err(error) = inspect(&network) {
        stop(&error.to_string());
    }
    run(Command::new("make").args(["-s", "panel"]));
    let old = data(kind.file).canonicalize().expect("the Expert of now");
    let mut results = vec![];
    for &(mix, deals) in &kind.mixes {
        let (share, error) = ahead(&new, &old, mix, games.unwrap_or(deals), kind.players);
        let names: Vec<&str> = (0..MODULES.len())
            .filter(|i| mix >> i & 1 == 1)
            .map(|i| MODULES[i])
            .collect();
        let names = if names.is_empty() {
            "base game".into()
        } else {
            names.join(", ")
        };
        println!("{share:5.1}% ±{error:.1}  {names}");
        results.push((share, error));
    }
    let (share, error) = results[0];
    if share - error <= 50.0 || results.iter().any(|(share, error)| share + error < 50.0) {
        stop("Not clearly stronger, so the Expert stays as it is.");
    }

    let list = std::fs::read_to_string(data("champions.json")).expect("the champions");
    let mut known: Vec<Value> = serde_json::from_str(&list).expect("the champions");
    let last = known.last().expect("an Expert").clone();
    // Three players and more are one kind of game on the leaderboard, and the other games stay as they were.
    let share = 50.0 + (share - 50.0) * kind.share;
    let mut rating = last["rating"].clone();
    let of = |rating: &Value, board: &str| rating[board].as_i64().expect("a rating");
    let more = (400.0 * (share / (100.0 - share)).log10()).round_ties_even() as i64;
    rating[kind.board] = json!(of(&rating, kind.board) + more);
    // The leaderboard of agents draws a base game 3 times in 15 and every expansion 5 times in 15.
    let every = 3 * of(&rating, "base") + 7 * of(&rating, "some") + 5 * of(&rating, "all");
    rating["every"] = json!((every as f64 / 15.0).round_ties_even() as i64);
    let mut since = shared::now("+%Y-%m-%dT%H:%M:%S%z");
    since.insert(since.len() - 2, ':');
    let name = format!("Expert {}", known.len() + 1);
    known.push(json!({
        "name": name, "by": words.get(2).map_or(last["by"].clone(), |by| json!(by)), "since": since, "rating": rating,
        "about": format!("A new network for {}.", kind.told), "ahead": { kind.board: round(share, 2) },
        "deals": { kind.board: games.unwrap_or(kind.mixes[0].1) },
    }));
    let place = |name: &str| output.as_ref().map_or_else(|| data(name), |folder| folder.join(name));
    std::fs::write(place(kind.file), network).expect("a place for the network");
    shared::write(
        &place("champions.json"),
        &format!("{}\n", serde_json::to_string_pretty(&known).expect("JSON")),
    );
    println!(
        "{name} is the new champion, with {} in {}.\n\
         Now fit `chance` in rust/src/expert.rs with training/judge, run the examples benchmark for Leaderboard → \
         Scores and check_rating for the ratings, then the tests, and release it.",
        of(&rating, kind.board),
        kind.told
    );
}
