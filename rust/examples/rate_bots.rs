//! How strong is each level of bot? Run it after changing a bot, and copy the result to `BOTS` in `src/ratings.rs`:
//!
//!     cargo run --release --example rate_bots -- [--games 1800]
//!
//! Bots of every level play at tables with the Expert, which has its rating in `champions.json`. The others get the
//! rating with which they gain as much as they lose under `elo` in `src/ratings.rs`.

mod shared;

use seven_wonders::arena::{ahead_of, draw_expansions, reached};
use seven_wonders::ratings::{bot_rating, champions};
use seven_wonders::rng::Rng;

const LEVELS: [&str; 7] = [
    "neural", "adaptive", "merchant", "scholar", "warlord", "greedy", "random",
];

/// Each seat's level, as its place in the list, and what it reached.
type Seats = Vec<(usize, (i32, i32))>;

fn game(seed: usize) -> Seats {
    let mut rng = Rng::new(seed as u64);
    let rivals = shared::between(&mut rng, 2, 5);
    let mut levels = vec![0];
    levels.extend((0..rivals).map(|_| (rng.fraction() * LEVELS.len() as f64) as usize));
    rng.shuffle(&mut levels);
    let players: Vec<_> = levels.iter().map(|&level| (LEVELS[level], None)).collect();
    let table = shared::play(&players, &draw_expansions(&mut rng), seed, |_, _| ());
    levels.into_iter().zip(reached(&table)).collect()
}

fn rate(games: &[Seats], anchor: f64) -> [f64; LEVELS.len()] {
    let mut met = [[0.0; LEVELS.len()]; LEVELS.len()];
    let mut won = [0.0; LEVELS.len()];
    for table in games {
        let points: i32 = table.iter().map(|(_, (points, _))| points).sum();
        let reach = 0.8 * (f64::from(points) / table.len() as f64).max(1.0);
        for (i, &(a, mine)) in table.iter().enumerate() {
            for &(b, other) in table.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, seat)| seat) {
                let margin = 0.5 + f64::from(mine.0 - other.0) / reach;
                met[a][b] += 1.0;
                won[a] += (ahead_of(mine, other) + margin.clamp(0.0, 1.0)) / 2.0;
            }
        }
    }
    let mut ratings = [anchor; LEVELS.len()];
    for _ in 0..500 {
        for a in 1..LEVELS.len() {
            let chance = |b: usize| 1.0 / (1.0 + 10f64.powf((ratings[b] - ratings[a]) / 400.0));
            let expected: f64 = (0..LEVELS.len()).map(|b| met[a][b] * chance(b)).sum();
            let games: f64 = met[a].iter().sum();
            ratings[a] += 400.0 * (won[a] - expected) / games.max(1.0);
        }
    }
    ratings
}

fn main() {
    let mut words = shared::Words::read();
    let games = words.number("--games").unwrap_or(1800);
    words.end();
    let anchor = champions().last().expect("an Expert").rating("every");
    let ratings = rate(&shared::parallel(games, game), anchor);
    let mut rows: Vec<_> = LEVELS.iter().zip(ratings).collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (level, rating) in rows {
        let now = if *level == "neural" {
            Some(anchor)
        } else {
            bot_rating(level, 0, None)
        };
        println!("{level:10}{rating:6.0}   now {}", now.expect("a level"));
    }
}
