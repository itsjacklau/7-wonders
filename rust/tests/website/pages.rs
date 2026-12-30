//! Pages and files, with their headers.

use crate::common::site::{root, Family, Reply};
use crate::Home;
use flate2::read::GzDecoder;
use serde_json::json;
use seven_wonders::server::Site;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const ERROR: &str = "text/plain; charset=utf-8";
const FRESH: Option<&str> = Some("no-cache");
const NEVER: Option<&str> = Some("no-store");
const DAY: Option<&str> = Some("public, max-age=86400, stale-while-revalidate=2592000");
const FOREVER: Option<&str> = Some("public, max-age=31536000, immutable");

/// Send the next requests to another web server for the same rooms.
pub fn move_to(family: &mut Family, web: PathBuf, change: impl FnOnce(&mut Site)) {
    let mut site = Site::new(family.server.clone(), web, family.port);
    change(&mut site);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    family.port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || Arc::new(site).serve(listener));
}

/// Everything that the server sends back to these bytes until it closes.
pub fn raw(port: u16, sent: &str, done: bool) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(sent.as_bytes()).unwrap();
    if done {
        stream.shutdown(Shutdown::Write).unwrap();
    }
    let mut all = vec![];
    let _ = stream.read_to_end(&mut all);
    String::from_utf8_lossy(&all).into()
}

pub fn status(answer: &str) -> &str {
    answer.split(' ').nth(1).unwrap_or("none")
}

fn unpacked(reply: &Reply) -> Vec<u8> {
    let mut plain = vec![];
    GzDecoder::new(&reply.body[..]).read_to_end(&mut plain).unwrap();
    plain
}

/// The address of a file with its version, as the page has it.
fn versioned(family: &Family, name: &str) -> String {
    let html = family.get("/").text();
    let start = html.find(&format!("/{name}?v=")).expect("a link");
    html[start..].split('"').next().unwrap().into()
}

#[test]
fn every_address_has_its_kind_of_answer() {
    let family = Family::new();
    let wrong: Vec<String> = [
        ("/", 200, HTML, FRESH),
        ("/index.html", 200, HTML, FRESH),
        ("/leaderboard/agents", 200, HTML, FRESH),
        ("/leaderboard/agents/ranked-all", 200, HTML, FRESH),
        ("/leaderboard/scores", 200, HTML, FRESH),
        ("/how-to-play/edifice", 200, HTML, FRESH),
        ("/room/ABCDE", 200, HTML, FRESH),
        ("/room/ABCDE/2", 200, HTML, FRESH),
        ("/room/abc", 404, ERROR, None),
        ("/leaderboard/a/b/c", 404, ERROR, None),
        ("/games/x", 404, ERROR, None),
        ("/nothing", 404, ERROR, None),
        ("/nothing.js", 404, ERROR, None),
        ("/js/nothing.js", 404, ERROR, None),
        ("/css/", 404, ERROR, None),
        ("/art/", 404, ERROR, None),
        ("/art/none.webp", 404, ERROR, None),
        ("/art/%zz", 404, ERROR, None),
        ("/../README.md", 404, ERROR, None),
        ("/..%2fREADME.md", 404, ERROR, None),
        ("/%2e%2e/README.md", 404, ERROR, None),
        ("//evil.com/", 404, ERROR, None),
        ("/api", 404, ERROR, None),
        ("/photo/x", 404, ERROR, None),
        ("/healthz", 200, JSON, NEVER),
        ("/healthz?x=1", 200, JSON, NEVER),
        ("/js/app.js", 200, SCRIPT, FRESH),
        ("/js/app.js?v=old", 200, SCRIPT, FRESH),
        ("/css/base.css", 200, "text/css; charset=utf-8", FRESH),
        ("/manifest.json", 200, JSON, FRESH),
        ("/benchmark.json", 200, JSON, FRESH),
        ("/robots.txt", 200, "text/plain", None),
        ("/play_agent.py", 200, "text/x-python", None),
        ("/logo.png", 200, "image/png", DAY),
        ("/favicon.png", 200, "image/png", DAY),
        ("/preview.jpg?v=3", 200, "image/jpeg", DAY),
        ("/art/faces.webp", 200, "image/webp", DAY),
        ("/sounds/bell.wav", 200, "audio/x-wav", DAY),
        ("/agent.md", 200, "text/markdown; charset=utf-8", NEVER),
        ("/agent/state", 400, JSON, NEVER),
        ("/agent/dance", 404, JSON, NEVER),
        ("/mcp", 405, JSON, NEVER),
    ]
    .into_iter()
    .filter_map(|(path, status, kind, cache)| {
        let reply = family.get(path);
        let found = (
            reply.status,
            reply.header("Content-Type"),
            reply.header("Cache-Control"),
        );
        let policy = reply.header("Content-Security-Policy").is_some();
        let fits = found == (status, Some(kind), cache) && policy == (kind == HTML);
        (!fits).then(|| format!("{path}: {found:?}, policy {policy}"))
    })
    .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_person_at_a_wrong_address_gets_a_way_back() {
    let family = Family::new();
    let accept = [("Accept", "text/html,application/xhtml+xml,*/*;q=0.8")];
    let reply = family.request("GET", "/nothing", &accept, b"");
    assert_eq!((reply.status, reply.header("Content-Type")), (404, Some(HTML)));
    assert!(reply.text().contains("<a href=/>"));
}

#[test]
fn every_page_has_an_address() {
    let family = Family::new();
    let script = std::fs::read_to_string(root().join("web/js/app.js")).unwrap();
    let paths = script
        .split("const pagePaths = {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    let paths: Vec<&str> = paths.split('"').skip(1).step_by(2).collect();
    assert!(paths.len() > 8, "{paths:?}");
    for path in paths {
        let page = family.get(path);
        assert_eq!((page.status, page.header("Content-Type")), (200, Some(HTML)), "{path}");
        assert!(page.text().contains("src=\"/js/app.js?v="), "{path}");
    }
}

#[test]
fn every_answer_has_the_security_headers() {
    let family = Family::new();
    let always = [
        ("Server", "7Wonders"),
        ("X-Robots-Tag", "noindex"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "same-origin"),
        (
            "Permissions-Policy",
            "camera=(), microphone=(), geolocation=(), payment=()",
        ),
        ("Cross-Origin-Opener-Policy", "same-origin"),
    ];
    let requests = [
        ("GET", "/"),
        ("HEAD", "/"),
        ("GET", "/js/app.js"),
        ("GET", "/robots.txt"),
        ("GET", "/nothing"),
        ("GET", "/healthz"),
        ("GET", "/agent.md"),
        ("POST", "/api"),
        ("DELETE", "/"),
    ];
    for (method, path) in requests {
        for (proto, strict) in [("http", None), ("https", Some("max-age=31536000"))] {
            let reply = family.request(method, path, &[("X-Forwarded-Proto", proto)], b"");
            for (name, value) in always {
                assert_eq!(reply.header(name), Some(value), "{method} {path} {name}");
            }
            assert!(reply.header("Date").is_some_and(|date| date.ends_with(" GMT")));
            // Plain HTTP at home. A request that is refused unread says nothing about its headers.
            let strict = strict.filter(|_| method != "DELETE");
            assert_eq!(reply.header("Strict-Transport-Security"), strict, "{method} {path}");
        }
    }
    assert_eq!(
        family.get("/").header("Content-Security-Policy"),
        Some(
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
             object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'"
        )
    );
}

#[test]
fn files_are_packed_and_kept() {
    let family = Family::new();
    let raw = std::fs::read(root().join("web/js/app.js")).unwrap();
    let address = versioned(&family, "js/app.js");
    let packs = [("Accept-Encoding", "br, gzip")];
    let packed = family.request("GET", &address, &packs, b"");
    assert_eq!(unpacked(&packed), raw);
    let headers = ["Content-Encoding", "Vary", "Cache-Control"].map(|name| packed.header(name));
    assert_eq!(headers, [Some("gzip"), Some("Accept-Encoding"), FOREVER]);
    let head = family.request("HEAD", &address, &packs, b"");
    let size = packed.body.len().to_string();
    assert_eq!(
        (head.header("Content-Length"), head.body.len()),
        (Some(size.as_str()), 0)
    );
    let plain = family.request("GET", &address, &[("Accept-Encoding", "gzip;q=0")], b"");
    assert_eq!((plain.header("Content-Encoding"), &plain.body), (None, &raw));
    // An address with another version may be an old page, so its answer is never kept.
    for address in ["/js/app.js", "/js/app.js?v=old"] {
        let reply = family.get(address);
        assert_eq!((reply.header("Cache-Control"), &reply.body), (FRESH, &raw));
    }
    let version = address.split("?v=").nth(1).unwrap();
    let tag = format!("W/\"{version}\"");
    assert_eq!(packed.header("ETag"), Some(tag.as_str()));
    let known = family.request("GET", "/js/app.js", &[("If-None-Match", &tag)], b"");
    assert_eq!(
        (known.status, known.header("Content-Length"), known.body.len()),
        (304, None, 0)
    );
    // Answers of the API and pages are packed too, and small ones are not.
    let headers = [
        packs[0],
        ("Content-Type", "application/json"),
        ("Cookie", &family.register("Host")),
    ];
    let lobby = family.request("POST", "/api", &headers, b"{\"op\":\"directory\"}");
    assert_eq!(lobby.header("Cache-Control"), NEVER);
    assert!(String::from_utf8(unpacked(&lobby)).unwrap().contains("\"rooms\""));
    let page = family.request("GET", "/", &packs, b"");
    assert_eq!(unpacked(&page), family.get("/").body);
    assert_eq!(
        family
            .request("GET", "/healthz", &packs, b"")
            .header("Content-Encoding"),
        None
    );
}

#[test]
fn a_browser_that_has_a_file_does_not_get_it_again() {
    let family = Family::new();
    let ask = |method, path, since: &str| family.request(method, path, &[("If-Modified-Since", since)], b"");
    let later = "Fri, 31 Dec 2100 00:00:00 GMT";
    for (path, cache) in [("/art/faces.webp", DAY), ("/robots.txt", None)] {
        let full = family.get(path);
        let changed = full.header("Last-Modified").expect("a date");
        for since in [later, changed] {
            let reply = ask("GET", path, since);
            assert_eq!((reply.status, reply.body.len()), (304, 0), "{path}");
            assert_eq!(reply.header("Cache-Control"), cache, "{path}");
        }
        assert_eq!(ask("GET", path, "Thu, 01 Jan 2015 00:00:00 GMT").status, 200);
        assert_eq!(ask("GET", path, "yesterday").status, 200);
        let head = family.request("HEAD", path, &[], b"");
        let size = full.body.len().to_string();
        assert_eq!(
            (head.header("Content-Length"), head.body.len()),
            (Some(size.as_str()), 0)
        );
    }
    // The page and scripts have versions instead.
    for path in ["/", "/js/app.js"] {
        assert_eq!(ask("GET", path, later).status, 200);
    }
}

/// The open-source copy of the site lacks some of these files, so this site has its own.
#[test]
fn every_kind_of_file_has_its_type() {
    let mut family = Family::new();
    let web = family.folder.0.join("web");
    let files = [
        ("rulebooks/a.pdf", "application/pdf"),
        ("sounds/a.mp3", "audio/mpeg"),
        ("sounds/a.wav", "audio/x-wav"),
        ("voices/a.mp3", "audio/mpeg"),
        ("videos/a.mp4", "video/mp4"),
        ("videos/a.vtt", "text/vtt"),
        ("pieces/a.webp", "image/webp"),
        ("art/a.jpg", "image/jpeg"),
        ("art/a b.png", "image/png"),
    ];
    for (name, _) in files {
        let path = web.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, name).unwrap();
    }
    move_to(&mut family, web, |_| {});
    for (name, kind) in files {
        let reply = family.get(&format!("/{}", name.replace(' ', "%20")));
        let found = (reply.header("Content-Type"), reply.header("Cache-Control"));
        assert_eq!((found, reply.text()), ((Some(kind), DAY), name.into()));
    }
}

#[test]
fn a_browser_can_ask_for_part_of_a_video() {
    let mut family = Family::new();
    let web = family.folder.0.join("web");
    std::fs::create_dir_all(web.join("videos")).unwrap();
    let film: Vec<u8> = (0..100).collect();
    for name in ["a.mp4", "a.mp3"] {
        std::fs::write(web.join("videos").join(name), &film).unwrap();
    }
    move_to(&mut family, web, |_| {});
    let part = |path, asked| {
        let reply = family.request("GET", path, &[("Range", asked)], b"");
        let range = reply.header("Content-Range").unwrap_or_default().to_string();
        (reply.status, range, reply.body)
    };
    for (asked, status, range, body) in [
        ("bytes=0-1", 206, "bytes 0-1/100", &film[..2]),
        ("bytes=98-", 206, "bytes 98-99/100", &film[98..]),
        ("bytes=90-99999999999", 206, "bytes 90-99/100", &film[90..]),
        ("bytes=100-", 416, "bytes */100", &[]),
        ("bytes=9-3", 416, "bytes */100", &[]),
        ("bytes=-5", 200, "", &film),
        ("x", 200, "", &film),
    ] {
        assert_eq!(
            part("/videos/a.mp4", asked),
            (status, range.into(), body.to_vec()),
            "{asked}"
        );
    }
    assert_eq!(part("/videos/a.mp3", "bytes=0-1"), (200, String::new(), film.clone()));
    let first = family.request("GET", "/videos/a.mp4", &[("Range", "bytes=0-1")], b"");
    let headers = ["Accept-Ranges", "Content-Type", "Content-Length", "Cache-Control"].map(|name| first.header(name));
    assert_eq!(headers, [Some("bytes"), Some("video/mp4"), Some("2"), DAY]);
}

#[test]
fn what_the_server_takes_in() {
    let family = Family::new();
    let host = format!("127.0.0.1:{}", family.port);
    let (own, secure) = (format!("http://{host}"), format!("https://{host}"));
    let kind = ("Content-Type", "application/json");
    let file = ("Content-Type", "application/octet-stream");
    let spaces = " ".repeat(9000);
    let lobby = "{\"op\":\"directory\"}";
    let signed_out = "{\"signedOut\":true}";
    let no_action = "{\"error\":\"Send an action.\"}";
    let cases: &[(&str, &[(&str, &str)], &str, u16, &str)] = &[
        ("/api", &[kind], lobby, 200, signed_out),
        (
            "/api",
            &[("Content-Type", "application/json; charset=utf-8")],
            lobby,
            200,
            signed_out,
        ),
        ("/api", &[kind], "{\"op\":\"logout\"}", 200, signed_out),
        ("/api", &[kind], "{}", 200, no_action),
        ("/api", &[kind], "[]", 200, no_action),
        ("/api", &[kind], "{\"op\":5}", 200, no_action),
        ("/api", &[kind], "", 400, ""),
        ("/api", &[], "{}", 403, ""),
        ("/api?x=1", &[kind], "{}", 403, ""),
        ("/other", &[kind], "{}", 403, ""),
        ("/api", &[kind, ("Origin", "http://evil.com")], lobby, 403, ""),
        ("/api", &[kind, ("Origin", &own)], lobby, 200, signed_out),
        // Behind a proxy with HTTPS the page has another address.
        (
            "/api",
            &[kind, ("Origin", &own), ("X-Forwarded-Proto", "https")],
            lobby,
            403,
            "",
        ),
        (
            "/api",
            &[kind, ("Origin", &secure), ("X-Forwarded-Proto", "https")],
            lobby,
            200,
            signed_out,
        ),
        ("/agent/join", &[("Origin", "http://evil.com")], "{}", 403, ""),
        ("/agent/join", &[], "", 400, ""),
        ("/agent/create", &[], &spaces, 400, ""),
        (
            "/mcp",
            &[],
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}",
            200,
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}",
        ),
        ("/mcp", &[], "{\"method\":\"ping\"}", 202, ""),
        ("/api/network?name=x", &[file], "abc", 200, signed_out),
        ("/api/network?name=x", &[kind], "abc", 403, ""),
    ];
    for (path, headers, body, status, answer) in cases {
        let reply = family.request("POST", path, headers, body.as_bytes());
        assert_eq!(reply.status, *status, "{path} {headers:?} {body}");
        if *status < 300 {
            assert_eq!(reply.text().trim(), *answer, "{path} {body}");
        }
    }
    let agent = family.request("POST", "/agent/join", &[], b"{}");
    assert_eq!((agent.status, agent.json()["error"].is_string()), (400, true));
    let answer = |text: &str| raw(family.port, &format!("{text}\r\nHost: x\r\n\r\n"), true);
    let old = answer("GET /healthz HTTP/1.0");
    assert!(
        status(&old) == "200" && old.contains("\r\nConnection: close\r\n"),
        "{old}"
    );
    assert_eq!(status(&answer("DELETE / HTTP/1.1")), "501");
    assert_eq!(status(&answer("nonsense")), "400");
    // A head that does not end.
    assert_eq!(
        status(&raw(family.port, &format!("GET /{}", "x".repeat(32 * 1024 - 4)), false)),
        "431"
    );
}

#[test]
fn page_names_its_own_address_for_link_previews() {
    let family = Family::new();
    let html = family.get("/").text();
    let preview = |site: &str| format!("<meta property=\"og:image\" content=\"{site}/preview.jpg?v=3\" />");
    assert!(html.contains(&preview(&format!("http://127.0.0.1:{}", family.port))));
    assert!(!html.contains("{site}"));
    let named = [("Host", "play.example.com"), ("X-Forwarded-Proto", "https")];
    let html = family.request("GET", "/", &named, b"").text();
    assert!(html.contains(&preview("https://play.example.com")));
    let odd = family.request("GET", "/", &[("Host", "x\"><script>")], b"");
    assert!(odd.status == 200 && !odd.text().contains("x\"><script>"));
}

#[test]
fn an_old_address_leads_to_the_new_one() {
    let mut family = Family::new();
    let (old, new) = ("old.example.net", "new.example.com");
    let ask = |family: &Family, method: &str, path: &str, host: &str| {
        let reply = family.request(method, path, &[("Host", host)], b"");
        let headers = ["Location", "Cache-Control"].map(|name| reply.header(name).map(String::from));
        (reply.status, headers)
    };
    assert_eq!(ask(&family, "GET", "/", old).0, 200);
    move_to(&mut family, root().join("web"), |site| {
        site.main_address = format!("https://{new}")
    });
    for (method, path) in [("GET", "/"), ("HEAD", "/"), ("GET", "/leaderboard?from=x")] {
        // Without a limit browsers keep it forever.
        let to = [Some(format!("https://{new}{path}")), Some("max-age=3600".into())];
        assert_eq!(ask(&family, method, path, old), (301, to));
    }
    for (path, host) in [
        ("/", new),
        ("/", "127.0.0.1:80"),
        ("/", "localhost:4173"),
        ("/healthz", old),
        ("/agent.md", old),
        ("/js/app.js", old),
    ] {
        let (status, [to, _]) = ask(&family, "GET", path, host);
        assert_eq!((status, to), (200, None), "{path} at {host}");
    }
    // The API still answers, for tables that are open at the old address.
    let headers = [("Host", old), ("Content-Type", "application/json")];
    assert_eq!(family.request("POST", "/api", &headers, b"{\"op\":\"me\"}").status, 200);
}

#[test]
fn old_pages_reload() {
    let home = Home::new();
    let host = home.register("Host");
    let html = home.get("/").text();
    assert!(html.contains("<html data-build=\"test\""));
    assert_eq!(
        home.send("directory", &host, json!({ "as": "Host" }))["accountChanged"],
        true
    );
    assert_eq!(
        home.send("directory", &host, json!({ "as": "Other", "build": "test" }))["accountChanged"],
        true
    );
    let current = home.done("directory", &host, json!({ "as": "Host", "build": "test" }));
    assert!(current["rooms"].is_array());
    assert_eq!(home.get("/healthz").json(), json!({ "status": "ok", "build": "test" }));
}

#[cfg(unix)]
#[test]
fn the_health_check_fails_when_nothing_can_be_saved() {
    use std::os::unix::fs::PermissionsExt;
    let family = Family::new();
    family.register("Host");
    let allow = |mode| std::fs::set_permissions(&family.folder.0, PermissionsExt::from_mode(mode)).unwrap();
    allow(0o500);
    let reply = family.get("/healthz");
    allow(0o700);
    assert_eq!((reply.status, reply.json()), (503, json!({ "status": "unavailable" })));
    assert_eq!(family.get("/healthz").status, 200);
}
