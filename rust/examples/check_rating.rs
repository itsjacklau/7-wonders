//! Does the leaderboard find the true order of players? Run it after changing `elo` in `src/ratings.rs` or the Expert:
//!
//!     cargo run --release --example check_rating -- [--games 2000] [--output FILE]
//!
//! Made-up people of 24 different strengths play real games. Half of them never use the network, so they have a style
//! of their own. `choices.json` then keeps which rating goes with how far someone's choices are from the Expert's. It
//! prints how well the order of the ratings after a few games matches the order of strength in other games (1 is
//! perfect), with and without the quality of the choices.

mod shared;

use serde_json::{json, Value};
use seven_wonders::arena::{ahead_of, expert_digest};
use seven_wonders::bots::Bot;
use seven_wonders::expert::{advice, choose, MODULES};
use seven_wonders::game::Moves;
use seven_wonders::ratings::{bot_rating, elo, judge_with};
use seven_wonders::rng::Rng;
use std::collections::HashMap;

/// Each person plays like the first bot this often, and otherwise like the second. The first is the Hard bot.
const PEOPLE: [(&str, &str, f64); 24] = [
    ("adaptive", "greedy", 1.0),
    ("adaptive", "greedy", 0.75),
    ("adaptive", "greedy", 0.5),
    ("adaptive", "greedy", 0.25),
    ("adaptive", "greedy", 0.0),
    ("greedy", "random", 0.85),
    ("greedy", "random", 0.7),
    ("greedy", "random", 0.5),
    ("merchant", "random", 0.9),
    ("scholar", "random", 0.9),
    ("warlord", "random", 0.8),
    ("adaptive", "random", 0.8),
    ("neural", "adaptive", 1.0),
    ("neural", "adaptive", 0.7),
    ("neural", "adaptive", 0.4),
    ("neural", "random", 0.95),
    ("neural", "random", 0.9),
    ("neural", "random", 0.85),
    ("neural", "random", 0.8),
    ("neural", "random", 0.7),
    ("neural", "random", 0.6),
    ("neural", "greedy", 0.8),
    ("neural", "greedy", 0.6),
    ("neural", "greedy", 0.3),
];
/// The first of them that use a style of their own.
const OWN_STYLE: usize = 12;
/// Games of each person before a look at the ratings, and how many times that is tried.
const AFTER: [usize; 4] = [3, 5, 10, 20];
const SEASONS: u64 = 60;

struct Score {
    person: usize,
    reached: (i32, i32),
    /// How far the choices were from the Expert's on average.
    gap: f64,
}

struct Game {
    scores: Vec<Score>,
    expansions: &'static [&'static str],
}

fn mean(values: impl IntoIterator<Item = f64>) -> f64 {
    let values: Vec<f64> = values.into_iter().collect();
    values.iter().sum::<f64>() / values.len() as f64
}

fn game(seed: usize) -> Game {
    let mut rng = Rng::new(seed as u64);
    let players = shared::between(&mut rng, 3, 7);
    let who = rng.sample(&(0..PEOPLE.len()).collect::<Vec<_>>(), players);
    let expansions: &[&str] = if seed % 2 == 1 { &[] } else { &MODULES };
    let seats: Vec<_> = who.iter().map(|_| (*rng.choice(&["A", "B"]), "adaptive")).collect();
    let mut game = shared::deal(seed, expansions, &seats).game;
    let mut bots: Vec<HashMap<&str, Bot>> = vec![];
    for _ in &who {
        let names = PEOPLE.iter().flat_map(|p| [p.0, p.1]).filter(|name| *name != "neural");
        let bot = |name| {
            (
                name,
                Bot::named(name, Rng::from_fraction(rng.fraction())).expect("a known bot"),
            )
        };
        bots.push(names.map(bot).collect());
    }
    let mut gaps = vec![vec![]; who.len()];
    while !game.done() {
        let mut moves = Moves::new();
        for i in game.acting() {
            let (often, other, share) = PEOPLE[who[i]];
            let style = if rng.fraction() < share { often } else { other };
            let action = match bots[i].get_mut(style) {
                Some(bot) => bot.choose(&game, i),
                None => choose(&game, i, game.options(i), None),
            };
            if game.decision.is_turn() {
                gaps[i].extend(advice(&game, i, game.options(i)).gap(&action));
            }
            moves.insert(i, action);
        }
        game.step(moves).expect("legal moves");
    }
    let score = |((i, &person), gaps): ((usize, &usize), Vec<f64>)| Score {
        person,
        reached: (game.score(i).total(), game.players[i].coins),
        gap: mean(gaps),
    };
    Game {
        scores: who.iter().enumerate().zip(gaps).map(score).collect(),
        expansions,
    }
}

/// Everyone's strength on the scale of Elo from many games, see `rate` in `src/arena.rs`.
fn strength(games: &[&Game]) -> Vec<f64> {
    let mut met = [[0.0; PEOPLE.len()]; PEOPLE.len()];
    let mut won = [0.0; PEOPLE.len()];
    for g in games {
        for a in &g.scores {
            for b in g.scores.iter().filter(|b| b.person != a.person) {
                met[a.person][b.person] += 1.0;
                won[a.person] += ahead_of(a.reached, b.reached);
            }
        }
    }
    let mut found = [1.0; PEOPLE.len()];
    for _ in 0..300 {
        for p in 0..found.len() {
            let games: f64 = met[p].iter().zip(&found).map(|(n, other)| n / (found[p] + other)).sum();
            found[p] = (won[p] + 0.5) / (1.0 / (found[p] + 1.0) + games);
        }
    }
    let hard = bot_rating("adaptive", 0, None).expect("a known level");
    found.iter().map(|s| hard + 400.0 * (s / found[0]).log10()).collect()
}

/// The rating that goes with a gap, as the line through everyone's average: where it starts, and its slope.
fn choices(games: &[&Game]) -> [i64; 2] {
    let of = |p: usize| {
        games
            .iter()
            .flat_map(|g| &g.scores)
            .filter(move |s| s.person == p)
            .map(|s| s.gap)
    };
    let gaps: Vec<f64> = (0..PEOPLE.len()).map(|p| mean(of(p))).collect();
    let ratings = strength(games);
    let (x0, y0) = (mean(gaps.iter().copied()), mean(ratings.iter().copied()));
    let both: f64 = gaps.iter().zip(&ratings).map(|(x, y)| (x - x0) * (y - y0)).sum();
    let slope = both / gaps.iter().map(|x| (x - x0).powi(2)).sum::<f64>();
    [y0 - slope * x0, slope].map(|v| v.round_ties_even() as i64)
}

/// Spearman's rank correlation.
fn agreement(a: &[f64], b: &[f64]) -> f64 {
    let ranks = |of: &[f64]| -> Vec<usize> { of.iter().map(|x| of.iter().filter(|y| *y < x).count()).collect() };
    let apart = ranks(a)
        .into_iter()
        .zip(ranks(b))
        .map(|(a, b)| a.abs_diff(b).pow(2) as f64);
    let n = a.len() as f64;
    1.0 - 6.0 * apart.sum::<f64>() / (n * (n * n - 1.0))
}

/// How well the ratings of the first `people` match their strength, for each number in [`AFTER`].
fn season(games: &[&Game], strength: &[f64], people: usize, seed: u64, with_choices: bool) -> [f64; AFTER.len()] {
    AFTER.map(|each| {
        let wanted = (each as f64 * PEOPLE.len() as f64 / 5.0).round_ties_even() as usize;
        let drawn = Rng::new(seed).sample(games, wanted.min(games.len()));
        let score = |s: &Score| {
            let gap = with_choices.then_some(s.gap);
            json!({ "uid": s.person, "name": s.person.to_string(), "vp": s.reached.0, "coins": s.reached.1, "gap": gap })
        };
        let result = |(k, g): (usize, &&Game)| {
            let scores: Vec<Value> = g.scores.iter().map(score).collect();
            json!({ "ended": k, "expansions": g.expansions, "scores": scores })
        };
        let results: Vec<Value> = drawn.iter().enumerate().map(result).collect();
        let mut ratings = [1500.0; PEOPLE.len()];
        for (rating, g) in elo(&results).iter().zip(&drawn) {
            g.scores.iter().zip(&rating.ratings).for_each(|(s, after)| ratings[s.person] = *after);
        }
        agreement(&strength[..people], &ratings[..people])
    })
}

fn main() {
    let mut words = shared::Words::read();
    let count = words.number("--games").unwrap_or(2000);
    let output = words
        .option("--output")
        .map_or_else(|| shared::data("choices.json"), Into::into);
    words.end();
    let played = shared::parallel(count, game);
    let (base, all): (Vec<&Game>, Vec<&Game>) = played.iter().partition(|g| g.expansions.is_empty());
    let [of_base, of_all] = [&base, &all].map(|games| choices(games));
    let found = json!({ "network": expert_digest(), "games": count, "base": of_base, "all": of_all });
    let spaced = found.to_string().replace("\":", "\": ").replace(',', ", ");
    shared::write(&output, &format!("{spaced}\n"));
    judge_with(found);

    println!("{:34} {}", "games each", AFTER.map(|n| format!("{n:>5}")).join(" "));
    for (kind, games) in [("base", base), ("all", all)] {
        // Strength is measured in other games than the ones that are rated.
        let (rated, others) = games.split_at(games.len() / 2);
        let strength = strength(others);
        for (name, people) in [("everyone", PEOPLE.len()), ("own style", OWN_STYLE)] {
            for with_choices in [false, true] {
                let rows: Vec<_> = (0..SEASONS)
                    .map(|k| season(rated, &strength, people, k, with_choices))
                    .collect();
                let average = |k: usize| format!("{:5.2}", mean(rows.iter().map(|row| row[k])));
                let what = format!(
                    "{kind}, {name}, {} choices",
                    if with_choices { "with" } else { "without" }
                );
                println!("{what:34} {}", [0, 1, 2, 3].map(average).join(" "));
            }
        }
    }
}
