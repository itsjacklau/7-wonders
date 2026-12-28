//! What do good scores look like? Run it after changing a bot, the Expert's network or a rule that changes points:
//!
//!     cargo run --release --example benchmark -- [--games 8000] [--output FILE]
//!
//! `web/benchmark.json` keeps what the bots show in these games: the points that each strength scores in each kind of
//! game, which the ratings use as a reference (see `expected_points` in `src/ratings.rs`), and what the page
//! Leaderboard → Scores shows. Three games in eight are between bots of all levels and the others between Experts
//! only. With very few games some numbers have nothing to rest on, and it stops.

mod shared;

use serde_json::{json, Map, Value};
use seven_wonders::arena::{ahead_of, draw_expansions, expert_digest};
use seven_wonders::cards::Color;
use seven_wonders::expert::MODULES;
use seven_wonders::game::Kind;
use seven_wonders::ratings::{bot_rating, features};
use seven_wonders::review::habits;
use seven_wonders::rng::Rng;
use seven_wonders::table::round;
use std::collections::{BTreeMap, BTreeSet};

/// Cards of one color. More count as this many.
const MOST: usize = 8;
/// Cities or hands before a number says something.
const ENOUGH: usize = 60;
const LEVELS: [&str; 4] = ["neural", "adaptive", "greedy", "random"];

struct Seat {
    level: &'static str,
    board: (String, String),
    /// Points and coins, to compare.
    reached: (i32, i32),
    parts: Vec<(&'static str, i32)>,
    /// Cards sold, cards free through a chain, coins won in trade, points of Ages II and III.
    habits: Vec<i64>,
    /// Points at the end of each Age.
    pace: Vec<i64>,
    /// Cards of each color, and stages.
    built: BTreeMap<&'static str, usize>,
}

struct Game {
    mixed: bool,
    expansions: Vec<&'static str>,
    seats: Vec<Seat>,
    /// The Age, the cards of a first hand and the one that was built from it.
    first: Vec<(u8, BTreeSet<String>, Option<String>)>,
}

fn game(seed: usize) -> Game {
    let mut rng = Rng::new(seed as u64);
    let mixed = seed % 8 < 3;
    let players = shared::between(&mut rng, 3, 7);
    let expansions = draw_expansions(&mut rng);
    let levels: Vec<_> = (0..players)
        .map(|_| if mixed { *rng.choice(&LEVELS) } else { LEVELS[0] })
        .collect();
    let mut known = BTreeSet::new();
    let mut first = vec![];
    let bots: Vec<_> = levels.iter().map(|level| (*level, None)).collect();
    let table = shared::play(&bots, &expansions, seed, |table, moves| {
        let age = table.game.age;
        for (&i, action) in moves.iter().filter(|_| !mixed) {
            // Leaders are chosen before the Age.
            let cards = table.game.options(i).iter().filter(|c| c.color != Color::White);
            let hand: BTreeSet<String> = cards.map(|c| c.name.clone()).collect();
            if !hand.is_empty() && known.insert((i, age)) {
                first.push((
                    age,
                    hand,
                    (action.kind == Kind::Build).then(|| action.card.name.clone()),
                ));
            }
        }
    });
    let did = habits(&table.review(json!([]))).expect("a whole record");
    let seat = |((i, p), did): ((usize, &seven_wonders::player::Player), &Value)| {
        let number = |v: &Value| v.as_i64().expect("a number");
        let ages: Vec<i64> = did["ages"].as_array().expect("a list").iter().map(number).collect();
        let score = table.game.score(i);
        let mut points = i64::from(score.total()) - ages.iter().sum::<i64>(); // the coins of the start are worth points too
        let mut built = BTreeMap::from([("stages", p.stages_built.len())]);
        p.cards
            .iter()
            .for_each(|c| *built.entry(c.color.name()).or_insert(0) += 1);
        Seat {
            level: levels[i],
            board: (p.wonder.name.clone(), p.wonder.side.clone()),
            reached: (score.total(), p.coins),
            parts: score.parts(),
            habits: ["sold", "chains", "trade"]
                .map(|key| number(&did[key]))
                .into_iter()
                .chain(ages[1..].to_vec())
                .collect(),
            pace: ages
                .iter()
                .map(|more| {
                    points += more;
                    points
                })
                .collect(),
            built,
        }
    };
    let seats = table.game.players.iter().enumerate().zip(&did).map(seat).collect();
    Game {
        mixed,
        expansions,
        seats,
        first,
    }
}

/// The numbers that make `rows` add up to `values` as closely as possible.
fn least_squares(rows: &[Vec<f64>], values: &[f64]) -> Vec<f64> {
    let size = rows[0].len();
    let sum = |of: &dyn Fn(&[f64], f64) -> f64| rows.iter().zip(values).map(|(r, v)| of(r, *v)).sum::<f64>();
    let line = |i: usize| {
        let mut line: Vec<f64> = (0..size)
            .map(|j| sum(&|r, _| r[i] * r[j]) + if i == j { 1e-6 } else { 0.0 })
            .collect();
        line.push(sum(&|r, v| r[i] * v));
        line
    };
    let mut grid: Vec<Vec<f64>> = (0..size).map(line).collect();
    for i in 0..size {
        let best = (i..size)
            .max_by(|a, b| grid[*a][i].abs().total_cmp(&grid[*b][i].abs()))
            .expect("a row");
        grid.swap(i, best);
        let used = grid[i].clone();
        for row in grid.iter_mut().enumerate().filter(|(r, _)| *r != i).map(|(_, row)| row) {
            let factor = row[i] / used[i];
            row.iter_mut().zip(&used).for_each(|(x, y)| *x -= factor * y);
        }
    }
    (0..size).map(|i| grid[i][size] / grid[i][i]).collect()
}

fn mean(values: impl IntoIterator<Item = i64>) -> f64 {
    let values: Vec<i64> = values.into_iter().collect();
    if values.is_empty() {
        shared::stop("These are too few games for every number.");
    }
    values.iter().sum::<i64>() as f64 / values.len() as f64
}

fn whole(value: f64) -> i64 {
    value.round_ties_even() as i64
}

/// With one decimal, and none for an average that is a whole number.
fn short(value: f64) -> Value {
    if value.fract() == 0.0 {
        json!(value as i64)
    } else {
        json!(round(value, 1))
    }
}

/// How many games there were for each name and how often it was ahead, in the order in which they came.
struct Ahead<K>(Vec<(K, usize, f64)>);

impl<K: PartialEq> Ahead<K> {
    fn of(results: impl IntoIterator<Item = (K, f64)>) -> Ahead<K> {
        let mut all: Vec<(K, usize, f64)> = vec![];
        for (name, share) in results {
            match all.iter_mut().find(|known| known.0 == name) {
                Some(known) => (known.1, known.2) = (known.1 + 1, known.2 + share),
                None => all.push((name, 1, share)),
            }
        }
        Ahead(all)
    }

    /// The name, the games, and how often it was ahead in percent.
    fn rows(self) -> impl Iterator<Item = (K, usize, f64)> {
        self.0
            .into_iter()
            .map(|(name, games, won)| (name, games, round(100.0 * won / games as f64, 1)))
    }
}

/// Every two seats of each table, both ways around.
fn pairs<'a>(tables: &[&'a Game]) -> impl Iterator<Item = (&'a Seat, &'a Seat)> {
    let tables = tables.to_vec();
    tables.into_iter().flat_map(|g| {
        let all = g.seats.iter().enumerate();
        all.flat_map(|(i, a)| {
            g.seats
                .iter()
                .enumerate()
                .filter(move |(j, _)| *j != i)
                .map(move |(_, b)| (a, b))
        })
    })
}

fn ahead(a: &Seat, b: &Seat) -> f64 {
    ahead_of(a.reached, b.reached)
}

/// What the Hard bot and the Expert do at tables of all levels.
fn typical(games: &[&Game]) -> Value {
    let average = |level: &str| -> Value {
        let seats = || {
            games
                .iter()
                .filter(|g| g.mixed)
                .flat_map(|g| &g.seats)
                .filter(|s| s.level == level)
        };
        (0..5).map(|k| short(mean(seats().map(|s| s.habits[k])))).collect()
    };
    json!({ "adaptive": average("adaptive"), "neural": average("neural") })
}

/// For each color, and for stages: how many, the seats with that many, and how often such a city finishes ahead of a
/// rival in percent.
fn by_number(tables: &[&Game]) -> Value {
    let seats = || tables.iter().flat_map(|g| &g.seats);
    let colors: BTreeSet<&str> = seats().flat_map(|s| s.built.keys().copied()).collect();
    let mut found: BTreeMap<(&str, usize), (usize, f64)> = BTreeMap::new();
    for g in tables {
        for (i, mine) in g.seats.iter().enumerate() {
            let rivals = g.seats.iter().enumerate().filter(|(j, _)| *j != i);
            let share = rivals.map(|(_, s)| ahead(mine, s)).sum::<f64>() / (g.seats.len() - 1) as f64;
            for color in &colors {
                let count = mine.built.get(color).copied().unwrap_or(0).min(MOST);
                let cell = found.entry((color, count)).or_default();
                *cell = (cell.0 + 1, cell.1 + share);
            }
        }
    }
    let rows = |color: &&str| -> Value {
        let cells = found
            .range((*color, 0)..=(*color, MOST))
            .filter(|(_, (seats, _))| *seats >= ENOUGH);
        cells
            .map(|((_, n), (seats, won))| json!([n, seats, whole(100.0 * won / *seats as f64)]))
            .collect()
    };
    Value::Object(colors.iter().map(|color| (color.to_string(), rows(color))).collect())
}

/// For each Age the cards that the Expert builds most often from its first hand: the name, how often in percent, and
/// the hands.
fn first_picks(games: &[&Game]) -> Value {
    let hands = games.iter().flat_map(|g| &g.first);
    let each = |(age, hand, built): &'_ (u8, BTreeSet<String>, Option<String>)| {
        let result = |name: &String| ((*age, name.clone()), (Some(name) == built.as_ref()) as u8 as f64);
        hand.iter().map(result).collect::<Vec<_>>()
    };
    let mut cards = Ahead::of(hands.flat_map(each)).0;
    cards.retain(|(_, hands, _)| *hands >= ENOUGH);
    let share = |(_, hands, built): &(_, usize, f64)| built / *hands as f64;
    cards.sort_by(|a, b| share(b).total_cmp(&share(a)));
    let best = |age: u8| -> Value {
        let of_age = cards.iter().filter(|card| card.0 .0 == age).take(8);
        of_age
            .map(|card| json!([card.0 .1, whole(100.0 * share(card)), card.1]))
            .collect()
    };
    json!({ "1": best(1), "2": best(2), "3": best(3) })
}

/// The average, and where the middle half of the scores begins and ends.
fn spread(mut points: Vec<i64>) -> Value {
    points.sort();
    let average = whole(mean(points.iter().copied()));
    let quarter = |k: usize| {
        let at = k * (points.len() + 1);
        let j = (at / 4).clamp(1, points.len() - 1);
        let rest = at as i64 - 4 * j as i64;
        whole((points[j - 1] * (4 - rest) + points[j] * rest) as f64 / 4.0)
    };
    json!([average, quarter(1), quarter(3)])
}

/// What one kind of game shows: base games or games with every expansion.
fn summary(games: &[&Game]) -> Value {
    let (mixed, expert): (Vec<&Game>, Vec<&Game>) = games.iter().partition(|g| g.mixed);
    let points = |level: &str| {
        let seats = mixed.iter().flat_map(|g| &g.seats).filter(|s| s.level == level);
        spread(seats.map(|s| s.reached.0.into()).collect())
    };
    // The first of the best, and everyone else.
    let (mut winners, mut others): (Vec<&Seat>, Vec<&Seat>) = (vec![], vec![]);
    for g in &expert {
        let best = g.seats.iter().map(|s| s.reached).max().expect("seats");
        let winner = g.seats.iter().position(|s| s.reached == best).expect("the best");
        winners.push(&g.seats[winner]);
        others.extend(g.seats.iter().enumerate().filter(|(i, _)| *i != winner).map(|(_, s)| s));
    }
    let of_both = |value: &dyn Fn(&Seat) -> i64| [&winners, &others].map(|group| mean(group.iter().map(|s| value(s))));
    let winning = |n: usize| {
        let tables = winners.iter().zip(&expert).filter(|(_, g)| g.seats.len() == n);
        (
            n.to_string(),
            json!(whole(mean(tables.map(|(w, _)| w.reached.0.into())))),
        )
    };
    let source = |k: usize| {
        (
            winners[0].parts[k].0.into(),
            json!(of_both(&|s| s.parts[k].1.into()).map(short)),
        )
    };
    let against = pairs(&mixed).filter(|(a, b)| a.level != b.level);
    let levels = Ahead::of(against.map(|(a, b)| ((a.level, b.level), ahead(a, b))));
    let mut boards: Vec<_> = Ahead::of(pairs(&expert).map(|(a, b)| (&a.board, ahead(a, b))))
        .rows()
        .collect();
    boards.sort_by(|a, b| b.2.total_cmp(&a.2));
    let paces: Vec<_> = (0..3).map(|age| of_both(&|s| s.pace[age]).map(whole)).collect();
    let pace = |group: usize| paces.iter().map(|both| both[group]).collect::<Vec<_>>();
    json!({
        "games": games.len(),
        "levels": LEVELS.iter().map(|level| (level.to_string(), points(level))).collect::<Map<_, _>>(),
        "ahead": levels.rows().map(|((a, b), n, won)| (format!("{a} {b}"), json!([n, won]))).collect::<Map<_, _>>(),
        "winning": (3..8).map(winning).collect::<Map<_, _>>(),
        "sources": (0..14).map(source).collect::<Map<_, _>>(),
        "colors": by_number(&expert),
        "first": first_picks(&expert),
        // Points at the end of each Age: of those who win, and of the others.
        "pace": [pace(0), pace(1)],
        "wonders": boards.iter().map(|((name, side), n, won)| json!([name, side, n, won])).collect::<Vec<_>>(),
    })
}

fn benchmark(games: &[Game]) -> Value {
    let (mut rows, mut points) = (vec![], vec![]);
    for g in games.iter().filter(|g| g.mixed) {
        for s in &g.seats {
            let rating = bot_rating(s.level, g.expansions.len(), None).expect("a known level");
            rows.push(features(&g.expansions, g.seats.len(), rating));
            points.push(s.reached.0.into());
        }
    }
    let of = |fits: &dyn Fn(usize) -> bool| games.iter().filter(|g| fits(g.expansions.len())).collect::<Vec<_>>();
    let (base, all) = (of(&|n| n == 0), of(&|n| n == MODULES.len()));
    let some = of(&|n| (1..MODULES.len()).contains(&n));
    json!({
        "made": shared::now("+%Y-%m-%d"), "network": expert_digest(), "games": games.len(),
        "points": least_squares(&rows, &points).into_iter().map(|x| round(x, 2)).collect::<Vec<_>>(),
        "habits": { "base": typical(&base), "some": typical(&some), "all": typical(&all) },
        "base": summary(&base), "all": summary(&all),
    })
}

fn main() {
    let mut words = shared::Words::read();
    let games = words.number("--games").unwrap_or(8000);
    let output = words
        .option("--output")
        .map_or_else(|| shared::repo("web/benchmark.json"), Into::into);
    words.end();
    let played = shared::parallel(games, game);
    shared::write(&output, &(shared::ascii(&benchmark(&played)) + "\n"));
}
