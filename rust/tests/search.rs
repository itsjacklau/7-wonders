//! The Master bot copies each table into the C rules. In random games of every kind the copy must always be the same
//! as the table, and give a move that is legal there. `GAMES=2000` plays more of them.

use serde_json::json;
use seven_wonders::game::Moves;
use seven_wonders::rng::Rng;
use seven_wonders::room::Room;
use seven_wonders::search::Record;
use seven_wonders::table::Table;

const MODULES: [&str; 7] = [
    "leaders",
    "cities",
    "wonderpack",
    "edifice",
    "promos",
    "babel",
    "armada",
];

/// Random moves with every way to pay, and at some decisions what the bot would do.
fn play(seed: u64) -> usize {
    let mut chance = Rng::new(seed);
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
    let mut game = Table::open(&room).expect("a deal").game;
    let mut record = Record::of(&game, expert, bonus).expect("the usual rules");
    let mut asked = 0;
    while !game.done() {
        let mut found = Moves::new();
        let mut moves = Moves::new();
        let at = format!(
            "seed {seed}, Age {} turn {}, {:?} {}",
            game.age, game.turn, game.decision, game.question
        );
        for i in game.acting() {
            moves.insert(i, chance.choice(&game.offers(i)).action.clone());
            if chance.fraction() < 0.1 {
                found.insert(
                    i,
                    record
                        .choose(&game, i)
                        .unwrap_or_else(|| panic!("{at}: the copy differs")),
                );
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

#[test]
fn the_copy_is_always_the_table() {
    let games: u64 = std::env::var("GAMES").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
    let threads = 4;
    let asked: usize = std::thread::scope(|s| {
        let runs: Vec<_> = (0..threads)
            .map(|t| s.spawn(move || (t..games).step_by(threads as usize).map(play).sum::<usize>()))
            .collect();
        runs.into_iter().map(|run| run.join().expect("no game differs")).sum()
    });
    assert!(asked > 5 * games as usize);
}
