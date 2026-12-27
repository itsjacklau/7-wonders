//! Build saved rooms again and print what every city scores: `replay ROOM.json ...`

use seven_wonders::room::Room;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("a file");
        let room: Room = serde_json::from_str(&text).expect("a room");
        let start = std::time::Instant::now();
        let scores = room
            .game()
            .map(|g| (0..g.n).map(|i| g.score(i).total()).collect::<Vec<_>>());
        let name = path.rsplit('/').next().unwrap_or(&path);
        println!(
            "{name} {:?} {} moves {:.1} ms",
            scores,
            room.log.len(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
}
