//! Complete games with the Python file that the site gives to invited agents.

use crate::common::site::Family;
use crate::list;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

/// The player as someone downloads it from this server.
pub fn command(family: &Family) -> Command {
    let file = family.folder.0.join("play_agent.py");
    if !file.exists() {
        let reply = family.get("/play_agent.py");
        assert_eq!(reply.status, 200);
        std::fs::write(&file, reply.body).unwrap();
    }
    let mut command = Command::new(std::env::var("PYTHON").unwrap_or("python3".into()));
    command
        .arg("-IS")
        .arg(file)
        .arg("--json")
        .current_dir(&family.folder.0)
        .stdin(Stdio::null());
    command
}

/// A player that is still in its game. It stops when the test does.
pub struct Player {
    child: Child,
    progress: BufReader<std::process::ChildStderr>,
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Player {
    pub fn start(command: &mut Command) -> Player {
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Python runs");
        let progress = BufReader::new(child.stderr.take().unwrap());
        Player { child, progress }
    }

    /// Fail right away when it stopped with an error.
    pub fn check(&mut self) {
        if self.child.try_wait().unwrap().is_some_and(|end| !end.success()) {
            let mut said = String::new();
            let _ = self.progress.read_to_string(&mut said);
            panic!("the player stopped: {said}");
        }
    }

    /// Wait until it says something with this pattern, and return that part.
    fn hear(&mut self, pattern: &str) -> String {
        let (pattern, mut line) = (Regex::new(pattern).unwrap(), String::new());
        while self.progress.read_line(&mut line).unwrap() > 0 {
            if let Some(found) = pattern.find(&line) {
                return found.as_str().into();
            }
            line.clear();
        }
        panic!("the player never said {pattern}");
    }

    /// The scores and the winners. The key of its seat stays secret.
    pub fn finish(mut self) -> Value {
        let (mut said, mut result) = (String::new(), String::new());
        self.progress.read_to_string(&mut said).unwrap();
        self.child.stdout.take().unwrap().read_to_string(&mut result).unwrap();
        assert!(self.child.wait().unwrap().success(), "{said}");
        let key = Regex::new(r"[A-Z2-9]{5}-[\w-]{20,}").unwrap();
        assert!(!key.is_match(&said) && !key.is_match(&result), "{said}{result}");
        serde_json::from_str(&result).expect("JSON")
    }
}

fn address(family: &Family) -> String {
    format!("http://127.0.0.1:{}", family.port)
}

/// The rooms that are saved, by their files.
fn saves(family: &Family) -> Vec<String> {
    let files = std::fs::read_dir(&family.folder.0).unwrap();
    let names = files.map(|f| f.unwrap().file_name().into_string().unwrap());
    names
        .filter_map(|n| Some(n.strip_suffix(".json").filter(|c| c.len() == 5)?.into()))
        .collect()
}

fn names<'a>(all: impl IntoIterator<Item = &'a Value>, key: &str) -> BTreeSet<&'a str> {
    all.into_iter().map(|p| p[key].as_str().unwrap()).collect()
}

#[test]
fn downloaded_player_can_start_without_a_host() {
    let family = Family::new();
    let args = ["--players", "3", "--level", "easy", "--expansions", "leaders", "babel"];
    let result = Player::start(command(&family).args(["--create", &address(&family)]).args(args)).finish();
    let keys: Vec<_> = result.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["winners", "scores"]);
    let [code] = &saves(&family)[..] else {
        panic!("one room")
    };
    let room = family.saved(code);
    assert_eq!(room["phase"], "finished");
    let modules: BTreeSet<_> = list(&room["expansions"]).iter().map(|e| e.as_str().unwrap()).collect();
    assert_eq!(modules, BTreeSet::from(["base", "leaders", "babel"]));
    let bots = list(&room["players"]).iter().filter(|p| p["bot"] == true);
    assert_eq!(bots.map(|p| &p["strategy"]).collect::<Vec<_>>(), ["random", "random"]);
    let scores = list(&room["results"][0]["scores"]);
    let winners = scores.iter().filter(|p| p["won"] == true);
    assert_eq!(
        names(winners, "name"),
        list(&result["winners"]).iter().map(|w| w.as_str().unwrap()).collect()
    );
    let told = list(&result["scores"]).iter();
    let told: BTreeSet<_> = told.map(|s| (s["player"].as_str(), s["total"].as_i64())).collect();
    assert_eq!(
        told,
        scores.iter().map(|p| (p["name"].as_str(), p["vp"].as_i64())).collect()
    );
}

#[test]
fn another_agent_can_join_from_the_printed_link() {
    let family = Family::new();
    let args = ["--create", &address(&family), "--players", "3", "--bots", "1"];
    let mut creator = Player::start(command(&family).args(args));
    let invite = creator.hear(&format!(r"{}/room/[A-Z2-9]{{5}}\b", regex::escape(&address(&family))));
    let guest = Player::start(command(&family).args([&invite, "--name", "Vega"])).finish();
    assert_eq!(creator.finish(), guest);
    let names = names(list(&guest["scores"]), "player");
    assert!(names.is_superset(&BTreeSet::from(["Lyra", "Vega"])), "{names:?}");
}

/// Read one request from the player, or its answer.
fn message(stream: &mut TcpStream) -> Vec<u8> {
    let (mut all, mut block) = (vec![], [0; 4096]);
    loop {
        if let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&all[..end]).to_lowercase();
            let size = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok());
            if all.len() >= end + 4 + size.unwrap_or(0) {
                return all;
            }
        }
        let count = stream.read(&mut block).unwrap();
        assert!(count > 0, "a message that ends too early");
        all.extend(&block[..count]);
    }
}

/// Between the player and the server, someone loses the answer to the first move.
#[test]
fn lost_move_response_does_not_repeat_the_move() {
    let family = Family::new();
    let between = TcpListener::bind("127.0.0.1:0").unwrap();
    let (port, address) = (family.port, format!("http://{}", between.local_addr().unwrap()));
    let turns = Arc::new(Mutex::new(vec![]));
    let sent = turns.clone();
    std::thread::spawn(move || {
        for player in between.incoming() {
            let mut player = player.unwrap();
            let request = message(&mut player);
            let mut server = TcpStream::connect(("127.0.0.1", port)).unwrap();
            server.write_all(&request).unwrap();
            let answer = message(&mut server);
            if request.starts_with(b"POST /agent/move ") {
                let body = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                let q: Value = serde_json::from_slice(&request[body..]).unwrap();
                let mut turns = sent.lock().unwrap();
                turns.push(q["turn"].to_string());
                if turns.len() == 1 {
                    continue; // closes the connection
                }
            }
            player.write_all(&answer).unwrap();
        }
    });
    let result = Player::start(command(&family).args(["--create", &address])).finish();
    assert_eq!(list(&result["scores"]).len(), 4);
    let turns = turns.lock().unwrap();
    assert!(turns.len() > 17);
    assert_eq!(turns.len(), turns.iter().collect::<BTreeSet<_>>().len());
}

#[test]
fn rejects_invalid_combinations_before_opening_a_seat() {
    let family = Family::new();
    let address = address(&family);
    let link = format!("{address}/#ABCDE");
    for args in [
        &["--create", &address, "--locked"][..],
        &["--create", &address, "--bots", "4"],
        &["--create", &link],
        &[&link, "--level", "easy"],
    ] {
        let done = command(&family).args(args).output().unwrap();
        assert!(!done.status.success(), "{args:?}");
    }
    assert_eq!(json!(saves(&family)), json!([]));
}
