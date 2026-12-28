//! A server of its own for a test, and what a browser sends to it.
#![allow(dead_code)]

use super::folder::Folder;
use rusqlite::Connection;
use serde_json::{json, Value};
use seven_wonders::rooms::{Config, Server};
use seven_wonders::server::Site;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().into()
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("JSON")
    }
}

pub struct Family {
    pub folder: Folder,
    pub port: u16,
    pub server: Arc<Server>,
    /// Seconds that the clock of the server is ahead.
    pub ahead: Arc<Mutex<f64>>,
}

impl Family {
    pub fn new() -> Family {
        Family::with(|_| {})
    }

    /// A server with other settings, such as who may use the Expert.
    pub fn with(change: impl FnOnce(&mut Config)) -> Family {
        let folder = Folder::new(&format!("family-{}", FOLDERS.fetch_add(1, Ordering::Relaxed)));
        let mut config = Config {
            data: folder.0.clone(),
            expert_bot: "everyone".into(),
            coach: "everyone".into(),
            owner: String::new(),
            build: "test".into(),
            program: PathBuf::new(),
        };
        change(&mut config);
        let ahead = Arc::new(Mutex::new(0.0));
        let clock = ahead.clone();
        let time = move || seven_wonders::accounts::now() + *clock.lock().unwrap();
        let server = Arc::new(Server::with_world(config, Box::new(time), None));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let site = Arc::new(Site::new(server.clone(), root().join("web"), port));
        std::thread::spawn(move || site.serve(listener));
        Family {
            folder,
            port,
            server,
            ahead,
        }
    }

    /// Any request. The body of an answer comes as it was sent.
    pub fn request(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("host")) {
            head += &format!("Host: 127.0.0.1:{}\r\n", self.port);
        }
        for (name, value) in headers {
            head += &format!("{name}: {value}\r\n");
        }
        stream.write_all((head + "\r\n").as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut all = vec![];
        let _ = stream.read_to_end(&mut all);
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
        let head = String::from_utf8_lossy(&all[..end]).to_string();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        let headers = lines.filter_map(|line| line.split_once(": "));
        Reply {
            status,
            headers: headers.map(|(k, v)| (k.into(), v.into())).collect(),
            body: all[end + 4..].to_vec(),
        }
    }

    pub fn get(&self, path: &str) -> Reply {
        self.request("GET", path, &[], b"")
    }

    /// What the page asks: `send("sync", &ann, json!({"code": code}))`. A refusal is in `error`, a new sign-in in `cookie`.
    pub fn send(&self, op: &str, cookie: &str, mut q: Value) -> Value {
        q["op"] = json!(op);
        if ["create", "settings"].contains(&op) && q.get("seating").is_none() {
            q["seating"] = json!("fixed"); // tests name seats by number
        }
        let headers = [("Content-Type", "application/json"), ("Cookie", cookie)];
        let reply = self.request("POST", "/api", &headers, q.to_string().as_bytes());
        assert_eq!(reply.status, 200, "{op}: {}", reply.text());
        let mut answer = reply.json();
        if let Some(cookie) = reply.header("Set-Cookie") {
            answer["cookie"] = json!(cookie.split(';').next());
        }
        answer
    }

    /// A new account. Returns what its browser keeps.
    pub fn register(&self, name: &str) -> String {
        let answer = self.send("register", "", json!({ "name": name, "password": "test-only" }));
        answer["cookie"].as_str().unwrap_or_else(|| panic!("{answer}")).into()
    }

    pub fn admin(&self, name: &str) -> String {
        let cookie = self.register(name);
        let sql = "INSERT INTO admins SELECT id FROM users WHERE name=?";
        self.database().execute(sql, [name]).unwrap();
        cookie
    }

    pub fn database(&self) -> Connection {
        Connection::open(self.folder.file()).unwrap()
    }

    /// Let time pass for the server.
    pub fn wait(&self, seconds: f64) {
        *self.ahead.lock().unwrap() += seconds;
    }

    /// The saved room, as it is in its file.
    pub fn saved(&self, code: &str) -> Value {
        let text = std::fs::read(self.folder.0.join(format!("{code}.json"))).expect("a saved room");
        serde_json::from_slice(&text).expect("JSON")
    }
}
