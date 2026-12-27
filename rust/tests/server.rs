//! The Rust and the Python web server give the same answers to the same requests, byte for byte what a browser sees.

use serde_json::{json, Value};
use seven_wonders::rooms::{Config, Server};
use seven_wonders::server::Site;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

mod common;
use common::folder::Folder;

struct Both {
    ports: [u16; 2],
    python: Child,
    _folders: [Folder; 2],
}

impl Drop for Both {
    fn drop(&mut self) {
        let _ = self.python.kill();
        let _ = self.python.wait();
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().into()
}

fn both(name: &str) -> Both {
    let folders = [
        Folder::new(&format!("{name}-ours")),
        Folder::new(&format!("{name}-python")),
    ];
    let config = Config {
        data: folders[0].0.clone(),
        expert_bot: "everyone".into(),
        coach: "everyone".into(),
        owner: String::new(),
        build: "BUILD".into(),
        program: PathBuf::new(),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let site = Arc::new(Site::new(Arc::new(Server::new(config)), root().join("web"), port));
    std::thread::spawn(move || site.serve(listener));
    let start = "import sys, pathlib
from seven_wonders import rooms, server
rooms.DATA = pathlib.Path(sys.argv[1]); server.BUILD = rooms.BUILD = 'BUILD'
http = server.Server(('127.0.0.1', 0), server.Handler); print(http.server_port, flush=True); http.serve_forever()";
    let mut python = Command::new(std::env::var("PYTHON").unwrap_or("python3".into()))
        .args(["-S", "-c", start])
        .arg(&folders[1].0)
        .current_dir(root())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(python.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    Both {
        ports: [port, line.trim().parse().unwrap()],
        python,
        _folders: folders,
    }
}

/// Everything that a server sends back until it closes, or has nothing more to say.
fn talk(port: u16, sent: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(sent).unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut all = vec![];
    let _ = stream.read_to_end(&mut all);
    all
}

/// The status, the headers that matter and the body, unpacked.
fn answer(all: &[u8], port: u16) -> Value {
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
    let head = String::from_utf8_lossy(&all[..end]).replace(&format!(":{port}"), ":PORT");
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().to_string();
    let mut headers: Vec<String> = lines
        .map(|line| line.replace("Content-type:", "Content-Type:"))
        .collect();
    let packed = headers.iter().any(|h| h == "Content-Encoding: gzip");
    let mut body = all[end + 4..].to_vec();
    if packed {
        let mut plain = vec![];
        flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut plain).unwrap();
        body = plain;
    }
    // Each server has its own port.
    if let Ok(text) = std::str::from_utf8(&body) {
        body = text.replace(&format!(":{port}"), ":PORT").into();
    }
    let value = serde_json::from_slice::<Value>(&body).ok().filter(|v| v.is_object());
    // An error page has its own words, and gzip or JSON with other spaces another size.
    let failed = status.as_bytes()[0] > b'3' && status != "416";
    let own = ["Connection", "Date", "Server", "Set-Cookie"];
    let sizes = ["Content-Length", "Content-Type"];
    headers.retain(|h| {
        let name = h.split(':').next().unwrap();
        !own.contains(&name)
            && !(name == "Content-Length" && (packed || value.is_some()))
            && !(failed && sizes.contains(&name))
    });
    headers.sort();
    if let Some(value) = value {
        return json!([status, headers, value]);
    }
    if failed {
        body.clear();
    }
    let text =
        String::from_utf8(body).unwrap_or_else(|e| format!("{} bytes {:?}", e.as_bytes().len(), &e.as_bytes()[..20]));
    json!([status, headers, text])
}

#[test]
fn pages_and_files_are_the_same() {
    let both = both("pages");
    let plain = [
        "/",
        "/index.html",
        "/leaderboard/agents",
        "/room/ABCDE/2",
        "/room/abc",
        "/how-to-play/base",
        "/nothing",
        "/css/",
        "/..%2fREADME.md",
        "/../README.md",
        "/%2e%2e/README.md",
        "/healthz",
        "/js/app.js",
        "/css/base.css",
        "/js/nothing.js",
        "/manifest.json",
        "/robots.txt",
        "/logo.png",
        "/favicon.png",
        "/play_agent.py",
        "/agent.md",
        "/agent/state",
        "/agent/dance",
        "/mcp",
        "/photo/x",
        "/benchmark.json",
        "//evil.com/",
        "/api",
        "/healthz?x=1",
        "/art/%zz",
    ];
    let videos = files("videos", "mp4");
    let film = videos.clone().or_else(|| files("sounds", "mp3")).expect("a sound");
    let mut requests: Vec<String> = vec![];
    let found = [
        files("art", "jpg"),
        files("rulebooks", "pdf"),
        files("sounds", "mp3"),
        videos,
        files("videos", "vtt"),
        files("css", "css"),
    ];
    for path in plain.iter().map(|p| p.to_string()).chain(found.into_iter().flatten()) {
        for how in [
            "",
            "Accept-Encoding: br, gzip\r\n",
            "X-Forwarded-Proto: https\r\nAccept-Encoding: gzip;q=0\r\n",
        ] {
            requests.push(format!("GET {path} HTTP/1.1\r\nHost: here:PORT\r\n{how}\r\n"));
        }
        if !path.starts_with("/healthz") {
            requests.push(format!("HEAD {path} HTTP/1.1\r\nHost: here:PORT\r\n\r\n"));
        }
        requests.push(format!(
            "GET {path} HTTP/1.1\r\nHost: here:PORT\r\nIf-Modified-Since: Fri, 31 Dec 2100 00:00:00 GMT\r\n\r\n"
        ));
    }
    for range in [
        "bytes=0-1",
        "bytes=5-",
        "bytes=-5",
        "bytes=99999999999-",
        "bytes=9-3",
        "bytes=0-99999999999",
        "x",
    ] {
        requests.push(format!(
            "GET {film} HTTP/1.1\r\nHost: here:PORT\r\nRange: {range}\r\n\r\n"
        ));
    }
    let post = |path: &str, headers: &str, body: &str| {
        format!(
            "POST {path} HTTP/1.1\r\nHost: here:PORT\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let kind = "Content-Type: application/json\r\n";
    for body in [
        "{}",
        "[]",
        "{\"op\":5}",
        "{\"op\":\"directory\"}",
        "{\"op\":\"logout\"}",
        "{\"op\":\"login\",\"name\":\"Ann\",\"password\":\"nothing right\"}",
        "",
    ] {
        requests.push(post("/api", kind, body));
    }
    requests.extend([
        post("/api", "", "{}"),
        post("/api?x=1", kind, "{}"),
        post("/other", kind, "{}"),
        post(
            "/api",
            &format!("{kind}Origin: http://evil.com\r\n"),
            "{\"op\":\"directory\"}",
        ),
        post(
            "/api",
            &format!("{kind}Origin: http://here:PORT\r\n"),
            "{\"op\":\"directory\"}",
        ),
        post(
            "/api",
            &format!("{kind}Origin: http://here:PORT\r\nX-Forwarded-Proto: https\r\n"),
            "{\"op\":\"directory\"}",
        ),
        post(
            "/api",
            "Content-Type: application/json; charset=utf-8\r\n",
            "{\"op\":\"directory\"}",
        ),
        post("/agent/join", "Origin: http://evil.com\r\n", "{}"),
        post("/agent/join", "", "{}"),
        post("/agent/join", "", ""),
        post("/agent/create", "", &" ".repeat(9000)),
        post("/mcp", "", "{\"id\":1,\"method\":\"ping\"}"),
        post("/mcp", "", "{\"method\":\"ping\"}"),
        post(
            "/api/network?name=x",
            "Content-Type: application/octet-stream\r\n",
            "abc",
        ),
        post("/api/network?name=x", kind, "abc"),
        "GET /healthz HTTP/1.0\r\nHost: here:PORT\r\n\r\n".into(),
        "DELETE / HTTP/1.1\r\nHost: here\r\n\r\n".into(),
        "GET /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello".into(),
        "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n".into(),
        "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nContent-Length: 4\r\n\r\n".into(),
        "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: +4\r\n\r\n".into(),
    ]);
    let mut wrong = vec![];
    for request in requests {
        let [ours, python] = both
            .ports
            .map(|port| answer(&talk(port, request.replace("PORT", &port.to_string()).as_bytes()), port));
        if let Err(why) = common::same(&request, &ours, &python) {
            wrong.push(why.chars().take(700).collect::<String>());
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong[..wrong.len().min(12)].join("\n\n")
    );
}

/// The first file of a kind in a folder of the site. The open-source copy lacks some of them.
fn files(folder: &str, kind: &str) -> Option<String> {
    let all = std::fs::read_dir(root().join("web").join(folder)).ok()?;
    let mut names: Vec<_> = all.map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    Some(format!("/{folder}/{}", names.iter().find(|n| n.ends_with(kind))?))
}

#[test]
fn one_request_never_becomes_two() {
    let both = both("requests");
    let [port, _] = both.ports;
    let hidden = "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n";
    let count = |sent: &str| {
        String::from_utf8_lossy(&talk(port, sent.as_bytes()))
            .matches("HTTP/1.1 ")
            .count()
    };
    let size = hidden.len();
    for start in [
        format!("GET /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n"),
        "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n".into(),
        format!("POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nContent-Length: {size}\r\n\r\n"),
        format!("POST /other HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n"),
        format!("POST /api/network HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\n\r\n"),
    ] {
        assert_eq!(count(&format!("{start}{hidden}")), 1, "{start}");
    }
    assert_eq!(count(&format!("{hidden}{hidden}")), 2); // one after the other is fine
}
