//! The C rules in `training/src`, where the networks learn and the Master bot looks ahead, must be the rules here.
//! `GAMES=2000` compares more games.

use serde_json::json;
use seven_wonders::expert::{legal_moves, lists, look, parts, starts, think, Move, Moves, Network, Paid};
use seven_wonders::expert::{BUILD, DECISIONS, FREE, LAY, MODULES, PICK, STAGE};
use seven_wonders::game::{self, Decision, Game};
use seven_wonders::rng::Rng;
use seven_wonders::room::Room;
use seven_wonders::search::{Code, Record, Setup, Step};
use seven_wonders::table::Table;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, CStr, CString};
use std::sync::OnceLock;

/// `Price` in `rules.h`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Price {
    cost: i16,
    left: i8,
    right: i8,
    far: [i8; 2],
    free: i8,
}

// From `training/src/api.c` and `rules.c`, and the last one from `src/search.c`.
extern "C" {
    fn rules_size() -> c_int;
    fn rules_start(game: *mut u64, setup: *const Setup);
    fn rules_ask(game: *const u64) -> c_int;
    fn rules_asked(game: *const u64) -> c_int;
    fn rules_moves(game: *mut u64, seat: c_int, moves: *mut Code, prices: *mut Price) -> c_int;
    fn rules_step(game: *mut u64, moves: *const Code);
    fn rules_score(game: *mut u64, seat: c_int, points: *mut c_int);
    fn rules_place(game: *mut u64, seat: c_int) -> c_int;
    fn rules_state(game: *const u64, seat: c_int, state: *mut c_int);
    fn rules_think(
        game: *mut u64,
        seat: c_int,
        net: *const c_char,
        x: *mut f32,
        parts: *mut u16,
        scores: *mut f32,
    ) -> c_int;
    fn rules_random_net(path: *const c_char, hidden: c_int, seed: u64) -> c_int;
    fn imagine(game: *mut u64, seat: c_int, seed: u64);
    fn site_islands(game: *mut u64, step: *const Step);
}

const MOST: usize = 1024; // `MOVES` in rules.h
const PIECES: usize = 6;

/// What the network sees in C, the parts of each move and its score.
struct Sight {
    x: Vec<f32>,
    parts: Vec<u16>,
    scores: Vec<f32>,
}

/// A game in C.
#[derive(Clone, PartialEq)]
struct Native(Vec<u64>);

// SAFETY, for all of these: the game has the size that C asks for, and every list has the length of the one in C.
impl Native {
    fn new(setup: &Setup) -> Native {
        let mut game = vec![0; unsafe { rules_size() } as usize / 8 + 1];
        unsafe { rules_start(game.as_mut_ptr(), setup) };
        Native(game)
    }

    /// The question and the seats that must answer it, one bit for each.
    fn asks(&self) -> (usize, usize) {
        let game = self.0.as_ptr();
        unsafe { (rules_ask(game) as usize, rules_asked(game) as usize) }
    }

    fn moves(&mut self, seat: usize) -> Vec<(Move, Paid)> {
        let (mut moves, mut prices) = ([Code::default(); MOST], [Price::default(); MOST]);
        let game = self.0.as_mut_ptr();
        let count = unsafe { rules_moves(game, seat as c_int, moves.as_mut_ptr(), prices.as_mut_ptr()) };
        let read = |(m, p): (&Code, &Price)| {
            let paid = Paid {
                total: p.cost.into(),
                left: p.left.into(),
                right: p.right.into(),
                far: p.far.map(i32::from),
                free: p.free.into(),
            };
            (read_code(m), paid)
        };
        moves.iter().zip(&prices).take(count as usize).map(read).collect()
    }

    fn state(&self, seat: usize) -> [i32; 16] {
        let mut state = [0; 16];
        unsafe { rules_state(self.0.as_ptr(), seat as c_int, state.as_mut_ptr()) };
        state
    }

    fn think(&mut self, seat: usize) -> Sight {
        let mut sight = Sight {
            x: vec![0.0; 4096],
            parts: vec![0; PIECES * MOST],
            scores: vec![0.0; MOST],
        };
        let (x, parts, scores) = (
            sight.x.as_mut_ptr(),
            sight.parts.as_mut_ptr(),
            sight.scores.as_mut_ptr(),
        );
        let count = unsafe {
            rules_think(
                self.0.as_mut_ptr(),
                seat as c_int,
                network().0.as_ptr(),
                x,
                parts,
                scores,
            )
        };
        sight.parts.truncate(PIECES * count as usize);
        sight.scores.truncate(count as usize);
        sight
    }

    /// The same game, with everything that this seat cannot see dealt again.
    fn imagined(&self, seat: usize, seed: u64) -> Native {
        let mut other = self.clone();
        unsafe { imagine(other.0.as_mut_ptr(), seat as c_int, seed) };
        other
    }

    fn points(&mut self, seat: usize) -> [i32; 15] {
        let mut points = [0; 15];
        unsafe { rules_score(self.0.as_mut_ptr(), seat as c_int, points.as_mut_ptr()) };
        points
    }
}

fn read_code(code: &Code) -> Move {
    Move {
        kind: code.kind.into(),
        card: code.card.into(),
        option: code.option.into(),
        flags: code.flags.into(),
    }
}

/// A small network with random numbers, as a file for C and read here.
fn network() -> &'static (CString, Network) {
    static NET: OnceLock<(CString, Network)> = OnceLock::new();
    NET.get_or_init(|| {
        let path = concat!(env!("CARGO_TARGET_TMPDIR"), "/random.net");
        let name = CString::new(path).expect("a path");
        // SAFETY: the name ends with a zero.
        assert_eq!(unsafe { rules_random_net(CStr::as_ptr(&name), 16, 5) }, 1);
        let network = Network::read(&std::fs::read(path).expect("the file")).expect("a network");
        (name, network)
    })
}

/// A new game with random expansions and options, and its record for C. A third of them have every expansion.
fn deal(seed: u64, chance: &mut Rng) -> (Game, Record) {
    let n = 3 + seed as usize % 5;
    let mut coin = |share: f64| chance.fraction() < share;
    let expansions: Vec<&str> = MODULES
        .into_iter()
        .filter(|_| seed.is_multiple_of(3) || coin(0.5))
        .collect();
    let (expert, bonus, teams) = (coin(0.8), coin(0.8), n % 2 == 0 && coin(0.4));
    let seat = |i: usize| json!({ "name": format!("P{i}"), "wonder": "", "side": if (seed as usize + i) % 2 == 0 { "A" } else { "B" }, "bot": true, "strategy": "search" });
    let room: Room = serde_json::from_value(json!({
        "seed": seed, "log": [], "pending": {}, "phase": "playing", "expansions": expansions, "expert": expert,
        "bonus": bonus, "teams": teams, "players": (0..n).map(seat).collect::<Vec<_>>(),
    }))
    .expect("a room");
    let game = Table::open(&room).expect("a deal").game;
    let record = Record::of(&game, expert, bonus).expect("the usual rules");
    (game, record)
}

fn place(game: &Game) -> String {
    format!(
        "{} players, {}, Age {} turn {}, {:?} {}",
        game.n,
        game.expansions.join("+"),
        game.age,
        game.turn,
        game.decision,
        game.question
    )
}

/// Random, but more often a build, a stage or a power, which is where the rules are.
fn pick(chance: &mut Rng, legal: &Moves, rare: bool) -> usize {
    let places = |fits: &dyn Fn(&Move) -> bool| (0..legal.0.len()).filter(|&k| fits(&legal.0[k].0)).collect::<Vec<_>>();
    // What these do together almost never happens by chance.
    let wanted = ["Stevie", "Wil", "Courtesans Guild"].map(|name| lists().cards[name] as i32);
    let rare = places(&|m| rare && matches!(m.kind, BUILD | PICK) && wanted.contains(&m.card));
    let good = places(&|m| matches!(m.kind, BUILD | FREE | STAGE | LAY | PICK));
    let special = places(&|m| m.flags != 0 && matches!(m.kind, BUILD | FREE | STAGE | LAY | PICK));
    if !rare.is_empty() {
        *chance.choice(&rare)
    } else if !special.is_empty() && chance.fraction() < 0.4 {
        *chance.choice(&special)
    } else if !good.is_empty() && chance.fraction() < 0.9 {
        *chance.choice(&good)
    } else {
        chance.below(legal.0.len())
    }
}

/// What C tells about a seat, see `rules_state`.
fn state(game: &Game, seat: usize) -> [i32; 16] {
    let p = &game.players[seat];
    let tokens = |value: i32| p.tokens.iter().filter(|t| **t == value).count() as i32;
    let fleet = |track: usize| p.fleets[track] as i32;
    let of = |count: usize| count as i32;
    [
        p.coins,
        p.debt,
        tokens(-1),
        tokens(1),
        tokens(3),
        tokens(5),
        p.diplomacy,
        of(p.cards.len()),
        of(p.stages_built.len()),
        of(p.tiles_laid),
        fleet(0),
        fleet(1),
        fleet(2),
        fleet(3),
        of(p.islands.len()),
        of(p.leaders_hand.len()),
    ]
}

/// What the network sees, the parts of each move and the scores.
fn compare_sight(game: &Game, native: &mut Native, seat: usize, legal: &Moves, order: &[(Move, Paid)], at: &str) {
    let (sight, at_part) = (native.think(seat), starts());
    let no_part = at_part.naval + 2;
    for (k, (ours, theirs)) in look(game, seat, legal).into_iter().zip(&sight.x).enumerate() {
        assert!(
            (ours - f64::from(*theirs)).abs() < 1e-4,
            "{at}: input {k} is {ours}, in C {theirs}"
        );
    }
    let scores = think(game, seat, game.options(seat), &network().1).moves;
    for ((m, _, paid), (_, score)) in legal.0.iter().zip(scores) {
        let k = order.iter().position(|(other, _)| other == m).expect("the same moves");
        let mut ours = parts(game, m, paid, &at_part);
        let theirs = sight.parts[PIECES * k..][..PIECES]
            .iter()
            .map(|&part| usize::from(part));
        let mut theirs: Vec<usize> = theirs.filter(|&part| part != no_part).collect();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs, "{at}: the parts of {m:?}, here and in C");
        let other = f64::from(sight.scores[k]);
        assert!(
            (score - other).abs() < 1e-2,
            "{at}: {m:?} is worth {score}, in C {other}"
        );
    }
}

/// The search plays on with other hidden cards. The seat must not be able to tell the difference.
fn compare_imagined(native: &mut Native, seat: usize, seed: u64, at: &str) {
    let mut other = native.imagined(seat, seed * 1000);
    let (real, imagined) = (native.think(seat), other.think(seat));
    assert!(
        (real.x, real.parts) == (imagined.x, imagined.parts),
        "{at}: an imagined game looks different"
    );
    // Imagined from the real table or from an imagined one, it must be the same game. So it depends on nothing hidden.
    let same = native.imagined(seat, seed) == other.imagined(seat, seed);
    assert!(same, "{at}: the imagined game depends on hidden cards");
}

/// Play one game here, then the same moves in C. Returns which questions came up, one bit for each.
fn compare(seed: u64) -> u32 {
    let mut chance = Rng::new(seed);
    let (mut game, mut record) = deal(seed, &mut chance);
    let mut past: Vec<(Game, BTreeMap<usize, Moves>)> = vec![];
    while !game.done() {
        let (mut legal, mut moves) = (BTreeMap::new(), game::Moves::new());
        let mut chosen = vec![];
        for i in game.acting() {
            let all = legal_moves(&game, i, game.options(i));
            let (code, action, _) = &all.0[pick(&mut chance, &all, seed % 4 == 2)];
            chosen.push((i, *code));
            moves.insert(i, action.clone());
            legal.insert(i, all);
        }
        record.note(&game, &moves);
        let noted = record.steps().last().expect("this step");
        for (i, code) in chosen {
            assert_eq!(
                read_code(&noted.code[i]),
                code,
                "seed {seed}, seat {i}: {}",
                place(&game)
            );
        }
        past.push((game.clone(), legal));
        game.step(moves).expect("legal moves");
    }

    let (mut native, mut seen) = (Native::new(&record.setup(&game)), 0);
    for (k, ((then, legal), step)) in past.iter().zip(record.steps()).enumerate() {
        let at = format!("seed {seed}, decision {k}, {}", place(then));
        assert_eq!(
            native.asks(),
            (step.ask.into(), step.asked.into()),
            "{at}: who C asks and what"
        );
        // SAFETY: both are of this game.
        unsafe { site_islands(native.0.as_mut_ptr(), step) };
        for i in 0..then.n {
            let mut state_there = native.state(i);
            if then.decision == Decision::Draft {
                state_there[15] = 0; // here the drafted Leaders come at the end of the draft
            }
            assert_eq!(state(then, i), state_there, "{at}, seat {i}: here and in C");
        }
        for (&i, legal) in legal {
            let at = format!("{at}, seat {i} ({})", then.players[i].wonder.name);
            let there = native.moves(i);
            let ours = legal.0.iter().map(|(m, _, paid)| (*m, *paid));
            for (m, paid) in ours {
                let other = there.iter().find(|(other, _)| *other == m).map(|(_, paid)| *paid);
                assert_eq!(Some(paid), other, "{at}: the price of {m:?}, here and in C");
            }
            assert_eq!(legal.0.len(), there.len(), "{at}: C has more moves");
            match seed % 4 {
                0 => compare_sight(then, &mut native, i, legal, &there, &at),
                1 => compare_imagined(&mut native, i, seed + k as u64, &at),
                _ => {}
            }
        }
        seen |= 1 << step.ask;
        // SAFETY: there is a move for each of the seven seats.
        unsafe { rules_step(native.0.as_mut_ptr(), step.code.as_ptr()) };
    }
    assert_eq!(native.asks().1, 0, "seed {seed}: the C game goes on");
    for i in 0..game.n {
        let score = game.score(i);
        let mut ours: Vec<i32> = score.parts().iter().map(|part| part.1).collect();
        ours.push(score.total());
        assert_eq!(ours, native.points(i), "seed {seed}, seat {i}: {:?}", score.parts());
    }
    // SAFETY: the winner is one of the seats.
    let place = unsafe { rules_place(native.0.as_mut_ptr(), game.winner() as c_int) };
    assert_eq!(place, 0, "seed {seed}: another winner");
    seen
}

/// `usual` games, or `GAMES`, and what each one returns.
fn all<T: Send>(usual: u64, play: impl Fn(u64) -> T + Sync) -> Vec<T> {
    let games = std::env::var("GAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(usual);
    let (threads, play) = (4, &play);
    std::thread::scope(|s| {
        let part = |t: u64| s.spawn(move || (t..games).step_by(threads).map(play).collect::<Vec<_>>());
        let runs: Vec<_> = (0..threads as u64).map(part).collect();
        runs.into_iter()
            .flat_map(|run| run.join().expect("no game differs"))
            .collect()
    })
}

#[test]
fn every_decision_matches() {
    let seen = all(160, compare);
    if seen.len() >= 160 {
        let seen = seen.into_iter().fold(0, |all, one| all | one);
        let missing: Vec<_> = (0..DECISIONS.len())
            .filter(|k| seen >> k & 1 == 0)
            .map(|k| DECISIONS[k])
            .collect();
        assert!(missing.is_empty(), "these questions never came up: {missing:?}");
    }
}

#[test]
fn two_cities_that_board_each_other_fight_once_more() {
    compare(114); // such a game
}

/// Random moves with every way to pay, and at some decisions what the Master bot would do.
fn search(seed: u64) -> usize {
    let mut chance = Rng::new(seed);
    let (mut game, mut record) = deal(seed, &mut chance);
    let mut asked = 0;
    while !game.done() {
        let (mut found, mut moves) = (game::Moves::new(), game::Moves::new());
        let at = format!("seed {seed}, {}", place(&game));
        for i in game.acting() {
            moves.insert(i, chance.choice(&game.offers(i)).action.clone());
            if chance.fraction() < 0.1 {
                let action = record.choose(&game, i);
                found.insert(i, action.unwrap_or_else(|| panic!("{at}: the copy differs")));
            }
        }
        asked += found.len();
        for (i, action) in found {
            let mut then = moves.clone();
            then.insert(i, action);
            game.clone().step(then).unwrap_or_else(|e| panic!("{at}: {e}"));
        }
        record.note(&game, &moves);
        game.step(moves).expect("legal moves");
    }
    asked
}

/// The Master bot copies each table into the C rules. The copy must always be the same as the table, also when people
/// pay in another way than the cheapest, and give a move that is legal there.
#[test]
fn the_copy_is_always_the_table() {
    let asked = all(60, search);
    assert!(asked.iter().sum::<usize>() > 5 * asked.len());
}
