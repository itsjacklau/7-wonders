//! What someone could try against a server: requests that hide another one, guessing, flooding and lying about their
//! address.

use crate::common::site::{root, Family};
use crate::pages::{raw, status};
use crate::Home;
use serde_json::json;
use seven_wonders::arena;
use seven_wonders::server::Site;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn a_request_cannot_hide_another_one() {
    let family = Family::new();
    let hidden = "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n";
    let size = hidden.len();
    let file = "Content-Type: application/octet-stream\r\n";
    for (start, code) in [
        (
            format!("GET /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n"),
            "400",
        ),
        (
            format!("HEAD /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n"),
            "400",
        ),
        (
            "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n".into(),
            "400",
        ),
        (
            format!("POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nContent-Length: {size}\r\n\r\n"),
            "400",
        ),
        (
            "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: +4\r\n\r\n".into(),
            "400",
        ),
        ("GET /robots.txt HTTP/1.1\r\nHost: x\r\nHost: y\r\n\r\n".into(), "400"),
        // The body of a request that is refused stays unread, so the connection ends.
        (
            format!("POST /other HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n"),
            "403",
        ),
        (
            format!("POST /api/network HTTP/1.1\r\nHost: x\r\n{file}Content-Length: {size}\r\n\r\n"),
            "200",
        ),
    ] {
        let answer = raw(family.port, &format!("{start}{hidden}"), false);
        assert_eq!(
            (answer.matches("HTTP/1.1 ").count(), status(&answer)),
            (1, code),
            "{start}"
        );
    }
    let two = raw(family.port, &format!("{hidden}{hidden}"), true);
    assert_eq!(two.matches("HTTP/1.1 200").count(), 2); // one after the other is fine
}

/// Whoever stops halfway through a request loses the connection, and nobody else has to wait for them.
#[test]
fn a_stalled_request_is_dropped() {
    let family = Family::new();
    let mut site = Site::new(family.server.clone(), root().join("web"), 1);
    site.patience = Duration::from_millis(500);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || Arc::new(site).serve(listener));
    let half = "POST /api HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 50\r\n\r\n{";
    std::thread::scope(|scope| {
        for (sent, code) in [("GET /healthz HTTP/1.1\r\nHost:", "none"), (half, "200")] {
            scope.spawn(move || {
                let start = Instant::now();
                let answer = raw(port, sent, false);
                let took = start.elapsed();
                assert_eq!(status(&answer), code, "{sent}: {answer}");
                assert!(
                    took >= Duration::from_millis(500) && took < Duration::from_secs(10),
                    "{took:?}"
                );
            });
        }
        assert_eq!(
            status(&raw(port, "GET /healthz HTTP/1.0\r\nHost: x\r\n\r\n", false)),
            "200"
        );
    });
}

#[test]
fn a_password_cannot_be_guessed() {
    let mut home = Home::new();
    let [host, guest, other] = home.people(["Host", "Guest", "Other"]);
    home.open("create", &host, json!({ "capacity": 3, "password": "secret" }));
    let (wrong, right) = (json!({ "password": "wrong" }), json!({ "password": "secret" }));
    for op in ["join", "watch"].repeat(5) {
        assert!(home.refused(op, &guest, wrong.clone()).contains("Incorrect"));
    }
    assert!(home.refused("join", &guest, right.clone()).contains("Too many wrong"));
    assert_eq!(home.done("join", &other, right.clone())["me"], 1);
    home.wait(601.0);
    assert_eq!(home.done("join", &guest, right)["me"], 2);
}

#[test]
fn nobody_can_lie_about_their_address() {
    let family = Family::new();
    let mut site = Site::new(family.server.clone(), root().join("web"), 1);
    let two = "1.1.1.1, 203.0.113.9:4000";
    for (azure, peer, sent, found) in [
        (false, "192.168.1.7", two, "192.168.1.7"),
        (false, "127.0.0.1", two, "203.0.113.9"),
        (true, "169.254.1.1", two, "203.0.113.9"),
        (false, "127.0.0.1", "[fd7a::1]:80", "fd7a::1"),
        (false, "127.0.0.1", "[fd7a::1]", "fd7a::1"),
        (false, "127.0.0.1", "fd7a::1", "fd7a::1"),
        (false, "127.0.0.1", "100.64.0.1", "100.64.0.1"),
        (false, "127.0.0.1", "", ""),
    ] {
        site.behind_proxy = azure;
        let head = format!("GET / HTTP/1.1\r\nHost: x\r\nX-Forwarded-For: {sent}\r\n\r\n");
        let caller = site.caller(head.as_bytes(), peer.parse().unwrap());
        assert_eq!(caller.as_deref(), Some(found), "{sent} from {peer}");
    }
}

/// Behind a proxy with HTTPS only its own page may ask, and sign-ins are counted for the address it names.
#[test]
fn https_proxy() {
    let family = Family::new();
    let call = |op: &str, origin: &str, from: &str| {
        let headers = [
            ("Content-Type", "application/json"),
            ("Host", "table.example"),
            ("Origin", origin),
            ("X-Forwarded-Proto", "https"),
            ("X-Forwarded-For", from),
        ];
        let body = json!({ "op": op, "name": "Host", "password": "test-only" });
        family.request("POST", "/api", &headers, body.to_string().as_bytes())
    };
    let (own, from) = ("https://table.example", "1.1.1.1, 203.0.113.9:4000");
    for origin in ["http://table.example", "https://other.example"] {
        assert_eq!(call("login", origin, from).status, 403);
    }
    let first = call("register", own, from);
    let cookie = first.header("Set-Cookie").expect("a cookie");
    let port = family.port;
    assert!(cookie.starts_with(&format!("table7_{port}=")), "{cookie}");
    let rules = "; Path=/api; HttpOnly; SameSite=Strict; Max-Age=2592000; Secure";
    assert!(cookie.ends_with(rules), "{cookie}");
    for _ in 0..19 {
        assert!(call("login", own, from).json().get("error").is_none());
    }
    // Another name for the first address changes nothing. Someone else can still sign in.
    let refused = call("login", own, "2.2.2.2, 203.0.113.9:5000").json();
    assert!(refused["error"].as_str().unwrap().contains("Too many"), "{refused}");
    assert!(call("login", own, "203.0.113.10").json().get("error").is_none());
}

#[test]
fn one_account_cannot_flood_the_server() {
    let mut home = Home::new();
    let [host, other] = home.people(["Host", "Other"]);
    for _ in 0..40 {
        home.open("create", &host, json!({ "capacity": 3 }));
    }
    for op in ["create", "practice", "branch"] {
        assert!(
            home.refused(op, &host, json!({ "capacity": 3 }))
                .contains("a lot of games"),
            "{op}"
        );
    }
    home.done("create", &other, json!({ "capacity": 3 }));
    for _ in 0..100 {
        home.done("chat", &host, json!({ "message": "Hi" }));
    }
    assert!(home
        .refused("chat", &host, json!({ "message": "Hi" }))
        .contains("a lot of messages"));
    let read = home.done("chat", &host, json!({})); // reading goes on
    assert_eq!(read["messages"].as_array().unwrap().len(), 60);
    home.wait(601.0);
    home.done("create", &host, json!({ "capacity": 3 }));
    home.done("chat", &host, json!({ "message": "Hi" }));
}

#[test]
fn the_lobby_chat_does_not_grow_forever() {
    let home = Home::new();
    let host = home.register("Host");
    let db = home.database();
    let fill = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5010)
        INSERT INTO messages(channel,uid,body,sent) SELECT '',users.id,i,0 FROM n,users";
    assert_eq!(db.execute(fill, []).unwrap(), 5010);
    home.done("chat", &host, json!({ "message": "last" }));
    let count = "SELECT count(*) FROM messages";
    assert_eq!(db.query_row(count, [], |row| row.get::<_, i64>(0)).unwrap(), 5000);
}

#[test]
fn an_upload_without_an_account_is_not_read() {
    let family = Family::new();
    let start = |size: usize| {
        let kind = "Content-Type: application/octet-stream";
        format!("POST /api/network?name=x HTTP/1.1\r\nHost: x\r\n{kind}\r\nContent-Length: {size}\r\n\r\n")
    };
    let begun = Instant::now();
    assert!(raw(family.port, &start(arena::largest()), false).contains("signedOut"));
    assert!(raw(family.port, &start(arena::largest() + 1), false).contains("not a network"));
    assert!(begun.elapsed() < Duration::from_secs(4)); // it did not wait for the file
}

#[test]
fn a_body_that_stops_halfway_is_let_go() {
    let family = Family::new();
    let head = "POST /api HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n{";
    let begun = Instant::now();
    let answer = raw(family.port, head, true);
    assert!(
        answer.contains("Send an action.") && answer.contains("\r\nConnection: close\r\n"),
        "{answer}"
    );
    assert!(begun.elapsed() < Duration::from_secs(4));
}

#[test]
fn the_seed_of_a_game_is_too_long_to_guess() {
    let mut home = Home::new();
    let host = home.register("Host");
    home.open("practice", &host, json!({ "capacity": 3 }));
    assert!(home.room()["seed"].to_string().parse::<u128>().unwrap() > 1 << 90);
}
