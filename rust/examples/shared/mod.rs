//! What several of these programs need.
#![allow(dead_code)]

use serde_json::{json, Value};
use seven_wonders::expert::Network;
use seven_wonders::game::Moves;
use seven_wonders::rng::Rng;
use seven_wonders::table::Table;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The folder with the networks, the champions and the choices.
const DATA: &str = "game";

/// A file or folder of this repository.
pub fn repo(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name)
}

pub fn data(name: &str) -> PathBuf {
    repo(DATA).join(name)
}

pub fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// What stands on the command line, with `--name VALUE` anywhere.
pub struct Words(Vec<String>);

impl Words {
    pub fn read() -> Words {
        Words(std::env::args().skip(1).collect())
    }

    pub fn option(&mut self, name: &str) -> Option<String> {
        let at = self.0.iter().position(|word| word == name)?;
        let mut found = self.0.drain(at..(at + 2).min(self.0.len()));
        Some(found.nth(1).unwrap_or_else(|| stop(&format!("{name} needs a value"))))
    }

    pub fn number(&mut self, name: &str) -> Option<usize> {
        let read = |word: String| word.parse().unwrap_or_else(|_| stop(&format!("{name} needs a number")));
        self.option(name).map(read)
    }

    /// The words that are left. Nothing else may start with two dashes.
    pub fn rest(self) -> Vec<String> {
        if let Some(word) = self.0.iter().find(|word| word.starts_with("--")) {
            stop(&format!("There is no option {word}"));
        }
        self.0
    }

    pub fn end(self) {
        if let Some(word) = self.rest().first() {
            stop(&format!("What is {word}?"));
        }
    }
}

pub fn stop(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

/// Play games 0, 1, 2 and so on with all processors but one. Everything else on this computer goes first.
pub fn parallel<T: Send>(games: usize, play: impl Fn(usize) -> T + Sync) -> Vec<T> {
    // SAFETY: it only changes the priority of this program.
    #[cfg(unix)]
    unsafe {
        libc::nice(15);
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get() - 1).max(1);
    let next = AtomicUsize::new(0);
    let work = || {
        let numbers = std::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)).filter(|k| *k < games));
        numbers.map(|k| (k, play(k))).collect::<Vec<_>>()
    };
    let mut played: Vec<(usize, T)> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        all.into_iter().flat_map(|w| w.join().expect("no crash")).collect()
    });
    played.sort_by_key(|(k, _)| *k);
    played.into_iter().map(|(_, found)| found).collect()
}

/// A number from `from` to `to`, both included.
pub fn between(rng: &mut Rng, from: usize, to: usize) -> usize {
    from + rng.below(to - from + 1)
}

/// A table of bots, before the first move. Each seat has a side and a level.
pub fn deal(seed: usize, expansions: &[&str], seats: &[(&str, &str)]) -> Table {
    let seat = |(i, (side, level)): (usize, &(&str, &str))| json!({ "name": format!("P{i}"), "wonder": "", "side": side, "bot": true, "strategy": level });
    let players: Vec<Value> = seats.iter().enumerate().map(seat).collect();
    let expansions = [&["base"], expansions].concat();
    let room = json!({ "seed": seed, "expansions": expansions, "players": players });
    Table::open(&serde_json::from_value(room).expect("a room")).expect("a deal")
}

/// One whole game of bots, each with a level and perhaps a network of its own. `watch` gets everyone's moves before
/// each step.
pub fn play(
    players: &[(&str, Option<Arc<Network>>)],
    expansions: &[&str],
    seed: usize,
    mut watch: impl FnMut(&Table, &Moves),
) -> Table {
    let mut rng = Rng::new(seed as u64);
    let seats: Vec<_> = players.iter().map(|p| (*rng.choice(&["A", "B"]), p.0)).collect();
    let mut table = deal(seed, expansions, &seats);
    let networks = players.iter().enumerate();
    table.networks = networks.filter_map(|(i, p)| Some((i, p.1.clone()?))).collect();
    while !table.game.done() {
        let acting = table.game.acting().into_iter();
        let moves: Moves = acting.map(|i| (i, table.choose(i, false))).collect();
        watch(&table, &moves);
        table.step(moves).expect("legal moves");
    }
    table
}

/// Now, in the words of the program `date`.
pub fn now(format: &str) -> String {
    let told = std::process::Command::new("date").arg(format).output();
    String::from_utf8(told.expect("the program date").stdout)
        .expect("text")
        .trim()
        .into()
}

/// JSON with every other letter as `\u....`, so that a page reads it the same in any encoding.
pub fn ascii(value: &impl serde::Serialize) -> String {
    let mut out = String::new();
    for c in serde_json::to_string(value).expect("JSON").chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let units = c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|unit| format!("\\u{unit:04x}"))
                .collect::<String>();
            out += &units;
        }
    }
    out
}
