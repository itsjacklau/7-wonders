//! What a player can learn from a finished game: the turns where another card was better, and those where theirs was.
//!
//! The trained network only says where to look. Each of those turns is then played to the end many times with both
//! cards, once by bots with different tastes and once by the network. A turn counts only when both find the same card
//! better.

use crate::bots::Bot;
use crate::expert::{advice, think, Champion};
use crate::game::{Action, Decision, Game, Kind, Moves};
use crate::ratings::truthy;
use crate::rng::Rng;
use crate::room::{read_moves, write_move, Logged, Room};
use crate::table::{judged, round, Table};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The turns that are played to the end.
pub const CHECKED: usize = 8;
const HINTS: usize = 3;
/// How much more often the network must play its own favorite before a choice is worth a look.
const GAP: f64 = 0.25;
/// A turn counts from this many points, and when chance alone would rarely give as much.
const POINTS: f64 = 2.0;
const SURE: f64 = 2.0;
/// After this many games a turn that makes no difference is left alone.
const FIRST: usize = 8;
const LONGEST: Duration = Duration::from_secs(600);

/// What each seat did in a finished game: cards sold, cards free through a chain, coins won in trade, points in each
/// Age. `record` is the public log from [`Table::review`]. Nothing for a log from an older version that lacks one of them.
///
/// The first three separate strong bots from weak ones whatever their strategy is, and so do the points of Ages II
/// and III. `tools/benchmark.py` measures what bots reach.
pub fn habits(record: &Value) -> Option<Vec<Value>> {
    record["opening"].as_array()?;
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let number = |v: &Value| v.as_i64().unwrap_or(0);
    let numbers = |v: &Value| list(v).iter().map(number).collect::<Vec<_>>();
    let cities = list(&record["cities"]);
    let totals: Vec<i64> = cities.iter().map(|c| number(&c["score_breakdown"]["total"])).collect();
    let mut seats = vec![(0, 0, 0, vec![]); totals.len()]; // sold, chains, trade, ages
    let mut points: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for event in list(&record["journal"]) {
        points.insert(event["age"].as_i64()?, numbers(&event["points"]));
        for m in list(&event["moves"]) {
            let seat = seats.get_mut(m["seat"].as_u64()? as usize)?;
            seat.0 += (m["kind"] == "discard" && !truthy(&m["sail"])) as i64;
            seat.1 += (m["kind"] == "build" && truthy(&m["chain"])) as i64;
        }
        for trade in list(&event["trades"]) {
            let (buyer, seller, coins) = (number(&trade[0]), number(&trade[1]), number(&trade[2]));
            seats[buyer as usize].2 -= coins;
            seats[seller as usize].2 += coins;
        }
    }
    points.retain(|age, after| *age != 0 && !after.is_empty());
    let mut before: Vec<i64> = numbers(&record["opening"]).iter().map(|c| c.div_euclid(3)).collect();
    let last = points.keys().max().copied();
    for (age, after) in points {
        // What only counts when the game is over, such as an ambition, belongs to the last Age.
        let after = if Some(age) == last { totals.clone() } else { after };
        for ((seat, now), then) in seats.iter_mut().zip(&after).zip(&before) {
            seat.3.push(now - then);
        }
        before = after;
    }
    let told = |(sold, chains, trade, ages)| json!({ "sold": sold, "chains": chains, "trade": trade, "ages": ages });
    Some(seats.into_iter().map(told).collect())
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Bots,
    Network,
}

impl Style {
    fn games(self) -> usize {
        match self {
            Style::Bots => 24,
            Style::Network => 12,
        }
    }
}

/// Play the rest of a game with bots. `seed` deals the later Ages anew and decides what the bots are like.
/// Returns the lead of a seat: its points, with its partner's, less those of the best other side.
fn playout(start: &Start, step: &Logged, style: Style, seed: u32, seat: usize) -> Result<i32, String> {
    let mut chance = Rng::new(seed);
    let tastes = ["adaptive", "adaptive", "greedy", "warlord", "merchant", "scholar"];
    let of = |rng: &Rng| Bot::named(*chance.choice(&tastes), rng.clone()).expect("a level");
    let mut bots: Vec<Bot> = start.seeds.iter().map(of).collect();
    let mut game = start.game.clone();
    game.step(read_moves(&game, step)?)?;
    game.rng = Rng::new(seed);
    while !game.done() {
        let mut moves = Moves::new();
        for i in game.acting() {
            let action = if style == Style::Bots {
                bots[i].choose(&game, i)
            } else {
                sampled(&game, i, &mut chance)
            };
            moves.insert(i, action);
        }
        game.step(moves)?;
    }
    let mut points: Vec<i32> = (0..game.n).map(|i| game.score(i).total()).collect();
    let mut side = seat;
    if game.teams {
        points = points.chunks(2).map(|pair| pair[0] + pair[1]).collect();
        side /= 2;
    }
    let mine = points.remove(side);
    Ok(mine - points.iter().max().expect("another side"))
}

/// A move as often as the network would play it.
fn sampled(game: &Game, i: usize, chance: &mut Rng) -> Action {
    let mut moves = think(game, i, game.options(i), Champion::of(game).network()).moves;
    let top = moves.iter().map(|m| m.1).fold(f64::NEG_INFINITY, f64::max);
    let mut sum = 0.0;
    let sums: Vec<f64> = moves
        .iter()
        .map(|m| {
            sum += (m.1 - top).exp();
            sum
        })
        .collect();
    let at = chance.fraction() * sum;
    let k = sums.partition_point(|&s| s <= at).min(moves.len() - 1);
    moves.swap_remove(k).0
}

/// The game before one step, and the random numbers of its bots.
struct Start {
    game: Game,
    seeds: Vec<Rng>,
}

/// How many points of lead the other move brings over the one that was played, and how sure that is.
fn compare(start: &Start, step: &Logged, seat: usize, other: &Value, style: Style) -> Result<(f64, f64), String> {
    let mut changed = step.clone();
    let other = other.as_array().expect("a saved move").clone();
    changed.moves.insert(seat.to_string(), other);
    let mut gains: Vec<i32> = vec![];
    let mean = |gains: &[i32]| f64::from(gains.iter().sum::<i32>()) / gains.len() as f64;
    for seed in 0..style.games() as u32 {
        // Both games get the same later cards and the same bots, so only the move differs.
        gains.push(playout(start, &changed, style, seed, seat)? - playout(start, step, style, seed, seat)?);
        if gains.len() == FIRST && mean(&gains).abs() < POINTS / 2.0 {
            break;
        }
    }
    let (n, sum) = (gains.len() as f64, f64::from(gains.iter().sum::<i32>()));
    let squares = f64::from(gains.iter().map(|g| g * g).sum::<i32>());
    let deviation = ((n * squares - sum * sum) / (n * (n - 1.0))).sqrt();
    Ok((mean(&gains), deviation / n.sqrt()))
}

/// The smaller of both gains when they agree on which move was better, or 0.
fn verdict(results: &[(f64, f64)]) -> f64 {
    for sign in [1.0, -1.0] {
        if results
            .iter()
            .all(|(gain, error)| sign * gain >= (SURE * error).max(POINTS))
        {
            return sign * results.iter().map(|r| r.0.abs()).fold(f64::INFINITY, f64::min);
        }
    }
    0.0
}

/// A turn where the network would have done something else.
struct Doubt {
    gap: f64,
    turn: Value,
    /// Its own move.
    other: Value,
    start: Start,
}

struct Doubts {
    turns: Vec<Doubt>,
    agreed: usize,
    total: usize,
}

/// Play the game again and compare each of the seat's choices with the network's, the largest difference first.
///
/// With `show`, each turn also has what the seat saw, so that the page can say what speaks for each card.
fn doubtful_turns(room: &Room, seat: usize, show: bool) -> Result<Doubts, String> {
    let mut table = Table::open(&Room {
        log: vec![],
        timeouts: BTreeMap::new(),
        covered: BTreeMap::new(),
        rules_revision: Some(room.revision()),
        ..room.clone()
    })?;
    let skipped = |k: usize| {
        let has = |of: &BTreeMap<String, Vec<usize>>| of.get(&k.to_string()).is_some_and(|seats| seats.contains(&seat));
        has(&room.timeouts) || has(&room.covered)
    };
    let kind = |k: Kind| if k == Kind::Free { "build" } else { k.name() };
    let (mut turns, mut agreed, mut total) = (vec![], 0, 0);
    for (k, step) in room.log.iter().enumerate() {
        let moves = read_moves(&table.game, step).map_err(|e| format!("step {k}: {e}"))?;
        let game = &table.game;
        let asked = game.ask.as_ref().map_or(Decision::Play, |ask| ask.kind);
        if let Some(chosen) = moves.get(&seat).filter(|_| judged(asked) && !skipped(k)) {
            let mut shares: Vec<((&str, String), f64, Action)> = vec![];
            for (share, action) in advice(game, seat, game.options(seat)).shares {
                let key = (kind(action.kind), action.card.name.clone());
                match shares.iter_mut().find(|s| s.0 == key) {
                    Some(found) => found.1 += share,
                    None => shares.push((key, share, action)),
                }
            }
            let mine = (kind(chosen.kind), chosen.card.name.clone());
            let share = shares.iter().find(|s| s.0 == mine).map_or(0.0, |s| s.1);
            let first_best = |a: ((&'static str, String), f64, Action), b: ((&'static str, String), f64, Action)| {
                if b.1 > a.1 {
                    b
                } else {
                    a
                }
            };
            let (best, most, action) = shares.into_iter().reduce(first_best).expect("a legal move");
            total += 1;
            agreed += (mine == best) as usize;
            if mine != best && most - share >= GAP {
                let hand: Vec<&str> = game.options(seat).iter().map(|c| c.name.as_str()).collect();
                let mut turn = json!({
                    "step": k, "age": game.age, "turn": game.turn + 1, "decision": step.decision, "hand": hand,
                    "chose": { "kind": mine.0, "name": mine.1 }, "other": { "kind": best.0, "name": best.1 },
                });
                if show {
                    let view = table.view(seat, &Map::new());
                    turn["seen"] = ["cities", "age", "turn", "war"]
                        .into_iter()
                        .map(|key| (key.to_string(), view[key].clone()))
                        .collect();
                    let outlook = |name: &String| (name.clone(), view["outlook"][name].clone());
                    turn["seen"]["outlook"] = [&mine.1, &best.1].into_iter().map(outlook).collect();
                }
                turns.push(Doubt {
                    gap: most - share,
                    turn,
                    other: write_move(&action),
                    start: Start {
                        game: game.clone(),
                        seeds: room.deal().1,
                    },
                });
            }
        }
        table.step(moves).map_err(|e| format!("step {k}: {e}"))?;
    }
    turns.sort_by(|a, b| b.gap.total_cmp(&a.gap));
    Ok(Doubts { turns, agreed, total })
}

/// The turns where the network disagreed most, at once and without proof. [`study`] finds out what they cost.
pub fn hints(room: &Room, seat: usize) -> Result<Value, String> {
    let found = doubtful_turns(room, seat, true)?;
    let turns: Vec<Value> = found.turns.into_iter().take(HINTS).map(|d| d.turn).collect();
    Ok(json!({ "agreed": found.agreed, "total": found.total, "turns": turns }))
}

/// Check the `most` doubtful turns one by one. `report` gets everything known so far after each.
pub fn study(room: &Room, seat: usize, most: usize, mut report: impl FnMut(&Value)) -> Result<Value, String> {
    let mut found = doubtful_turns(room, seat, false)?;
    found.turns.truncate(most);
    let of = found.turns.len();
    let mut result = json!({
        "agreed": found.agreed, "total": found.total, "checked": 0, "of": of, "turns": [], "done": of == 0,
    });
    report(&result);
    let began = Instant::now();
    for (k, doubt) in found.turns.into_iter().enumerate() {
        let step = &room.log[doubt.turn["step"].as_u64().expect("a step") as usize];
        let mut results = vec![compare(&doubt.start, step, seat, &doubt.other, Style::Bots)?];
        // The network is slower, and only needed when it could confirm something.
        if verdict(&results) != 0.0 {
            results.push(compare(&doubt.start, step, seat, &doubt.other, Style::Network)?);
            let gain = verdict(&results);
            if gain != 0.0 {
                let mut turn = doubt.turn;
                turn["gain"] = json!(round(gain, 1));
                turn["found"] = results.iter().map(|r| json!(round(r.0, 1))).collect();
                result["turns"].as_array_mut().expect("turns").push(turn);
            }
        }
        let late = began.elapsed() > LONGEST;
        result["checked"] = json!(k + 1);
        result["done"] = json!(late || k + 1 == of);
        report(&result);
        if late {
            break;
        }
    }
    Ok(result)
}
