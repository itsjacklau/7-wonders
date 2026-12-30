//! The web server: the page and its files, and requests from browsers and AI agents.
//!
//! Every connection has a thread, because most of them only wait for the next move.

use crate::accounts::{self, hex, TTL};
use crate::agents::{self, Sent};
use crate::arena;
use crate::error::{check, Error, Result};
use crate::ratings::truthy;
use crate::rooms::{guarded, lock, room_code, Server, HOLD};
use crate::system;
use flate2::write::GzEncoder;
use flate2::Compression;
use percent_encoding::percent_decode_str;
use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Files that rarely change. After a day a browser shows its copy and checks for a new one.
const MEDIA: [&str; 11] = [
    "/art/",
    "/pieces/",
    "/sounds/",
    "/rulebooks/",
    "/voices/",
    "/videos/",
    "/preview.jpg",
    "/logo.png",
    "/favicon.png",
    "/touch-icon.png",
    "/app-icon",
];
/// Inline styles place the art. Scripts only ever come from this server.
const POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
    font-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'";
/// The headers of every answer.
const ALWAYS: [(&str, &str); 6] = [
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
/// How long a connection can stay open without a request.
const IDLE: Duration = Duration::from_secs(600);
const LONGEST_HEAD: usize = 32 * 1024;
/// How many network files may arrive at once.
const UPLOADS: usize = 4;

/// Every page of the site has its own address. The page itself reads which one to show, see `pagePaths` in
/// `web/js/app.js`.
static PAGES: LazyLock<Regex> = LazyLock::new(|| {
    let pages = r"index\.html|create|leaderboard(?:/[\w-]+){0,2}|games|rulebooks|how-to-play(?:/\w+)?|train-an-ai|get-the-app|credits|profile|room/[A-Za-z2-9]{5}(?:/\d{1,4})?";
    regex(&format!("^/(?:{pages})?/?$"))
});
/// What someone sees who opens an address that does not exist.
const LOST: &str = "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'>\
<title>Page not found</title><style>body{margin:20vh auto;max-width:22rem;padding:0 1rem;text-align:center;\
font:16px/1.5 system-ui,sans-serif;color:#1f2733;background:#f4f5f7}a{color:#b8420f}</style>\
<h1>Page not found</h1><p>The address may have a typo.<p><a href=/>Go to the lobby</a></html>\n";
static ASSETS: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:(?:css|js)/)?[\w-]+\.(?:js|css|json)$"));
static LINKS: LazyLock<Regex> = LazyLock::new(|| regex(r#"(href|src)="([\w-]+\.\w+|(?:css|js)/[\w-]+\.(?:css|js))""#));

fn regex(text: &str) -> Regex {
    Regex::new(text).expect("a pattern")
}

/// A script or style sheet, as it is and packed.
struct Asset {
    changed: SystemTime,
    raw: Vec<u8>,
    zipped: Vec<u8>,
    version: String,
}

pub struct Site {
    rooms: Arc<Server>,
    web: PathBuf,
    port: u16,
    /// The main address, such as `https://7wonder.example.com`. Pages at any other name of this server send people
    /// there.
    pub main_address: String,
    /// Azure and a proxy on this computer, such as Tailscale, say who is calling. From anyone else that can be a lie.
    pub behind_proxy: bool,
    /// How long the rest of a request may take to arrive, and an answer to leave.
    pub patience: Duration,
    assets: Mutex<HashMap<String, Arc<Asset>>>,
    uploads: Mutex<usize>,
}

/// Hash every file the site runs from. Open pages reload when it changes. `deploy/azure.py` works out the same.
pub fn build_id(web: &Path, program: &Path) -> io::Result<String> {
    fn files(folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
        for file in fs::read_dir(folder)? {
            let file = file?;
            if file.file_type()?.is_dir() {
                if file.file_name() == "__pycache__" {
                    continue;
                }
                files(&file.path(), found)?;
            } else if !file.file_name().as_encoded_bytes().starts_with(b".") {
                found.push(file.path());
            }
        }
        Ok(())
    }
    let mut all = vec![];
    files(web, &mut all)?;
    all.sort();
    let mut total = Sha256::new_with_prefix(fs::read(program)?);
    for path in all {
        total.update(
            path.strip_prefix(web)
                .expect("a file in it")
                .as_os_str()
                .as_encoded_bytes(),
        );
        total.update(fs::read(&path)?);
    }
    Ok(hex(&total.finalize())[..12].into())
}

fn gzip(data: &[u8], level: u32) -> Vec<u8> {
    let mut packed = GzEncoder::new(vec![], Compression::new(level));
    packed.write_all(data).expect("memory");
    packed.finish().expect("memory")
}

// -- one connection

struct Request {
    method: String,
    /// The address without the part after `?`.
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    /// The size of the body.
    size: usize,
    close: bool,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }

    fn fields(&self) -> Map<String, Value> {
        let fields = form_urlencoded::parse(self.query.as_bytes()).filter(|(_, value)| !value.is_empty());
        fields.map(|(key, value)| (key.into(), json!(value))).collect()
    }

    fn accepts_gzip(&self) -> bool {
        let wanted = |entry: &str| {
            let (coding, how) = entry.split_once(';').unwrap_or((entry, ""));
            let refused = how
                .trim()
                .strip_prefix("q=")
                .is_some_and(|q| q.trim().parse() == Ok(0.0));
            coding.trim().eq_ignore_ascii_case("gzip") && !refused
        };
        self.header("Accept-Encoding")
            .unwrap_or_default()
            .split(',')
            .any(wanted)
    }

    fn is_of(&self, kind: &str) -> bool {
        let sent = self.header("Content-Type").unwrap_or_default();
        sent.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .eq_ignore_ascii_case(kind)
    }
}

/// Read a request. Refuse one whose end is unclear: a proxy could take the rest of it for someone else's request.
fn parse(head: &[u8]) -> std::result::Result<Request, u16> {
    let mut headers = [httparse::EMPTY_HEADER; 100];
    let mut parsed = httparse::Request::new(&mut headers);
    if !parsed.parse(head).is_ok_and(|status| status.is_complete()) {
        return Err(400);
    }
    let text = |value: &[u8]| String::from_utf8_lossy(value).trim().to_string();
    let headers: Vec<_> = parsed
        .headers
        .iter()
        .map(|h| (h.name.to_string(), text(h.value)))
        .collect();
    let all = |name: &str| -> Vec<&str> {
        headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    };
    let size = match all("Content-Length")[..] {
        [] => 0,
        [size] if size.len() <= 12 && size.bytes().all(|b| b.is_ascii_digit()) => size.parse().map_err(|_| 400u16)?,
        _ => return Err(400),
    };
    let method = parsed.method.unwrap_or_default().to_string();
    let clear = all("Transfer-Encoding").is_empty() && all("Host").len() < 2 && (method == "POST" || size == 0);
    if !clear {
        return Err(400);
    }
    if !["GET", "HEAD", "POST"].contains(&method.as_str()) {
        return Err(501);
    }
    let (path, query) = parsed
        .path
        .unwrap_or_default()
        .split_once('?')
        .unwrap_or((parsed.path.unwrap_or_default(), ""));
    let wish = all("Connection").join(",").to_lowercase();
    let keeps = parsed.version == Some(1) || wish.contains("keep-alive");
    let (path, query, close) = (path.into(), query.into(), !keeps || wish.contains("close"));
    Ok(Request {
        method,
        path,
        query,
        size,
        close,
        headers,
    })
}

struct Connection {
    stream: TcpStream,
    peer: IpAddr,
    patience: Duration,
    /// What arrived and was not used yet.
    arrived: Vec<u8>,
}

impl Connection {
    /// Wait for more. False when nothing more comes in time.
    fn more(&mut self, end: Instant) -> bool {
        let left = end.saturating_duration_since(Instant::now());
        let mut block = [0; 16 * 1024];
        if left.is_zero() || self.stream.set_read_timeout(Some(left)).is_err() {
            return false;
        }
        let count = self.stream.read(&mut block).unwrap_or(0);
        self.arrived.extend(&block[..count]);
        count > 0
    }

    /// The next request, or why there is none: a status to answer, or nothing when the caller is gone.
    fn next(&mut self) -> std::result::Result<Request, Option<u16>> {
        if self.arrived.is_empty() && !self.more(Instant::now() + IDLE) {
            return Err(None);
        }
        let end = Instant::now() + self.patience;
        loop {
            if let Some(at) = self.arrived.windows(4).position(|part| part == b"\r\n\r\n") {
                let head: Vec<u8> = self.arrived.drain(..at + 4).collect();
                return parse(&head).map_err(Some);
            }
            if self.arrived.len() > LONGEST_HEAD {
                return Err(Some(431));
            }
            if !self.more(end) {
                return Err(None);
            }
        }
    }

    /// The body of this request. A caller that stops halfway does not hold on to it for long.
    fn body(&mut self, request: &mut Request) -> Vec<u8> {
        let end = Instant::now() + self.patience;
        if request
            .header("Expect")
            .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
        {
            let _ = self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        while self.arrived.len() < request.size && self.more(end) {}
        // What still arrives after a part is not another request.
        request.close |= self.arrived.len() < request.size;
        let size = request.size.min(self.arrived.len());
        request.size = 0;
        self.arrived.drain(..size).collect()
    }
}

// -- answers

enum Body {
    Bytes(Vec<u8>),
    /// The next bytes of a file.
    Part(File, u64),
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Body,
}

impl Answer {
    fn new(status: u16, kind: &str, body: impl Into<Vec<u8>>) -> Answer {
        Answer {
            status,
            headers: vec![("Content-Type", kind.into())],
            body: Body::Bytes(body.into()),
        }
    }

    fn empty(status: u16) -> Answer {
        Answer {
            status,
            headers: vec![],
            body: Body::Bytes(vec![]),
        }
    }

    fn error(status: u16) -> Answer {
        Answer::new(
            status,
            "text/plain; charset=utf-8",
            format!("{status} {}\n", reason(status)),
        )
    }

    fn with(mut self, name: &'static str, value: impl Into<String>) -> Answer {
        self.headers.push((name, value.into()));
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        206 => "Partial Content",
        301 => "Moved Permanently",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

/// A whole text, gzipped if that helps and the caller can read it.
fn reply(request: &Request, status: u16, body: impl Into<Vec<u8>>, kind: &str, cache: &str) -> Answer {
    let (mut body, mut packed) = (body.into(), false);
    if body.len() > 1000 && request.accepts_gzip() {
        (body, packed) = (gzip(&body, 5), true);
    }
    let answer = Answer::new(status, &format!("{kind}; charset=utf-8"), body)
        .with("Cache-Control", cache)
        .with("Vary", "Accept-Encoding");
    if packed {
        return answer.with("Content-Encoding", "gzip");
    }
    answer
}

fn in_json(request: &Request, value: &Value) -> Answer {
    reply(request, 200, value.to_string(), "application/json", "no-store")
}

/// The type of a file by its name.
fn kind_of(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "css" => "text/css",
        "html" => "text/html",
        "jpg" => "image/jpeg",
        "js" => "text/javascript",
        "json" => "application/json",
        "md" => "text/markdown",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "py" => "text/x-python",
        "txt" => "text/plain",
        "vtt" => "text/vtt",
        "wav" => "audio/x-wav",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

// -- the site

impl Site {
    pub fn new(rooms: Arc<Server>, web: PathBuf, port: u16) -> Site {
        let main_address = std::env::var("SITE_ADDRESS").unwrap_or_default();
        Site {
            rooms,
            web,
            port,
            main_address: main_address.trim().trim_end_matches('/').into(),
            behind_proxy: std::env::var_os("WEBSITE_SITE_NAME").is_some(),
            patience: Duration::from_secs(60),
            assets: Mutex::default(),
            uploads: Mutex::default(),
        }
    }

    pub fn serve(self: Arc<Self>, listener: TcpListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(100)); // out of files until some connections end
                continue;
            };
            let site = self.clone();
            // Without room for another thread the caller has to try again.
            let _ = std::thread::Builder::new().spawn(move || site.talk(stream));
        }
    }

    /// Answer every request of one connection.
    fn talk(&self, stream: TcpStream) {
        let Ok(peer) = stream.peer_addr() else { return };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(self.patience));
        let mut connection = Connection {
            stream,
            peer: peer.ip().to_canonical(),
            patience: self.patience,
            arrived: vec![],
        };
        loop {
            let mut request = match connection.next() {
                Ok(request) => request,
                Err(Some(status)) => {
                    let request = Request {
                        method: "GET".into(),
                        path: String::new(),
                        query: String::new(),
                        headers: vec![],
                        size: 0,
                        close: true,
                    };
                    let _ = self.send(&mut connection.stream, &request, Answer::error(status));
                    return;
                }
                Err(None) => return,
            };
            let answer = guarded(|| self.answer(&mut request, &mut connection)).unwrap_or_else(|e| {
                eprintln!("{} {}: {e:?}", request.method, request.path);
                Answer::error(500)
            });
            // A body that nobody read would look like the next request.
            request.close |= request.size > 0 || answer.status == 400;
            if self.send(&mut connection.stream, &request, answer).is_err() || request.close {
                return;
            }
        }
    }

    fn send(&self, stream: &mut TcpStream, request: &Request, answer: Answer) -> io::Result<()> {
        let size = match &answer.body {
            Body::Bytes(bytes) => bytes.len() as u64,
            Body::Part(_, size) => *size,
        };
        let mut head = format!("HTTP/1.1 {} {}\r\n", answer.status, reason(answer.status));
        let mut add = |name: &str, value: &str| head += &format!("{name}: {value}\r\n");
        ALWAYS.iter().for_each(|(name, value)| add(name, value));
        add("Date", &httpdate::fmt_http_date(SystemTime::now()));
        if request.header("X-Forwarded-Proto") == Some("https") {
            add("Strict-Transport-Security", "max-age=31536000");
        }
        let media = MEDIA.iter().any(|start| request.path.starts_with(start));
        if media && [200, 206, 304].contains(&answer.status) {
            add("Cache-Control", "public, max-age=86400, stale-while-revalidate=2592000");
        }
        answer.headers.iter().for_each(|(name, value)| add(name, value));
        if answer.status != 304 {
            add("Content-Length", &size.to_string());
        }
        if request.close {
            add("Connection", "close");
        }
        head += "\r\n";
        let mut data = head.into_bytes();
        if request.method == "HEAD" {
            return stream.write_all(&data);
        }
        match answer.body {
            Body::Bytes(bytes) => {
                data.extend(bytes);
                stream.write_all(&data)
            }
            Body::Part(file, size) => {
                stream.write_all(&data)?;
                io::copy(&mut file.take(size), stream).map(|_| ())
            }
        }
    }

    /// Who sent a request that begins with `head`, over a connection from `peer`.
    pub fn caller(&self, head: &[u8], peer: IpAddr) -> Option<String> {
        Some(self.address(&parse(head).ok()?, peer).0)
    }

    /// The caller's address and the address of this site, also behind a proxy.
    fn address(&self, request: &Request, peer: IpAddr) -> (String, String) {
        let mut client = peer.to_string();
        if self.behind_proxy || peer.is_loopback() {
            // The proxy appends the real address last, and Azure adds the port. Without one it is this computer itself.
            let last = request
                .header("X-Forwarded-For")
                .unwrap_or_default()
                .rsplit(',')
                .next()
                .unwrap_or_default();
            let last = last.trim();
            let bare = last.parse::<std::net::SocketAddr>().map(|a| a.ip().to_string());
            client = bare.unwrap_or_else(|_| last.trim_matches(['[', ']']).into());
        }
        let scheme = if request.header("X-Forwarded-Proto") == Some("https") {
            "https"
        } else {
            "http"
        };
        (
            client,
            format!("{scheme}://{}", request.header("Host").unwrap_or_default()),
        )
    }

    fn answer(&self, request: &mut Request, connection: &mut Connection) -> Result<Answer> {
        if request.method == "POST" {
            return self.post(request, connection);
        }
        let path = request.path.clone();
        if let Some(moved) = self.moved(request) {
            return Ok(moved);
        }
        if path == "/healthz" {
            return Ok(self.health(request));
        }
        if PAGES.is_match(&path) {
            let html = self.page(&self.own_address(request, connection.peer))?;
            let page = reply(request, 200, html, "text/html", "no-cache");
            return Ok(page.with("Content-Security-Policy", POLICY));
        }
        if request.method == "GET" && agents::handles(&path) {
            let (client, base) = self.address(request, connection.peer);
            return Ok(self.to_agent(request, Sent::Query(request.fields().into()), &client, &base));
        }
        if let Some(key) = path.strip_prefix("/photo/") {
            // A new photo gets a new address, so browsers can keep it.
            let image = accounts::with(&self.rooms.config.data, |db| db.photo(key))?;
            let cache = "private, max-age=31536000, immutable";
            let photo = image.map(|image| Answer::new(200, "image/jpeg", image).with("Cache-Control", cache));
            return Ok(photo.unwrap_or_else(|| Answer::error(404)));
        }
        if ASSETS.is_match(&path[1.min(path.len())..]) {
            if let Ok(asset) = self.asset(&path[1..]) {
                return Ok(self.script(request, &asset));
            }
        }
        let answer = self.file(request);
        let opened = request
            .header("Accept")
            .is_some_and(|kinds| kinds.contains("text/html"));
        if answer.status == 404 && opened {
            return Ok(reply(request, 404, LOST, "text/html", "no-store"));
        }
        Ok(answer)
    }

    /// Send a visitor of an old address to the same page at the main one. Agents and open pages can go on at the old
    /// one.
    fn moved(&self, request: &Request) -> Option<Answer> {
        let host = request.header("Host").unwrap_or_default().to_lowercase();
        // A computer that asks by number or as localhost is a health check or the owner.
        let named = host.replace("localhost", "").contains(|c: char| c.is_ascii_lowercase());
        let main = self.main_address.split("://").last().unwrap_or_default();
        if self.main_address.is_empty() || !PAGES.is_match(&request.path) || !named || host == main {
            return None;
        }
        let query = if request.query.is_empty() {
            String::new()
        } else {
            format!("?{}", request.query)
        };
        let to = format!("{}{}{query}", self.main_address, request.path);
        // Without a limit browsers keep a 301 forever.
        Some(
            Answer::empty(301)
                .with("Location", to)
                .with("Cache-Control", "max-age=3600"),
        )
    }

    /// This site's address for the page. A visitor can send any name, so odd ones are left out.
    fn own_address(&self, request: &Request, peer: IpAddr) -> String {
        let host = request.header("Host").unwrap_or_default();
        let plain = |c: char| c.is_ascii_alphanumeric() || "_.-:[]".contains(c);
        if host.is_empty() || !host.chars().all(plain) {
            return String::new();
        }
        self.address(request, peer).1
    }

    fn health(&self, request: &Request) -> Answer {
        let data = &self.rooms.config.data;
        let ready = system::writable(data) && accounts::with(data, |db| db.agents()).is_ok();
        let (status, health) = match ready {
            true => (200, json!({ "status": "ok", "build": self.rooms.config.build })),
            false => (503, json!({ "status": "unavailable" })),
        };
        reply(request, status, health.to_string(), "application/json", "no-store")
    }

    fn asset(&self, name: &str) -> io::Result<Arc<Asset>> {
        let path = self.web.join(name);
        let changed = fs::metadata(&path)?.modified()?;
        if let Some(known) = lock(&self.assets).get(name).filter(|known| known.changed == changed) {
            return Ok(known.clone());
        }
        let raw = fs::read(&path)?;
        let version = hex(&Sha256::digest(&raw))[..12].into();
        let asset = Arc::new(Asset {
            changed,
            zipped: gzip(&raw, 9),
            raw,
            version,
        });
        lock(&self.assets).insert(name.into(), asset.clone());
        Ok(asset)
    }

    /// The page with versioned links, so browsers keep every file until that file changes. `site` is its own address,
    /// which link previews need in full.
    fn page(&self, site: &str) -> Result<String> {
        let asset = self.asset("index.html")?;
        let html = String::from_utf8_lossy(&asset.raw);
        let html = html.replacen("<html", &format!("<html data-build=\"{}\"", self.rooms.config.build), 1);
        // Links start at the root, because the page also opens at addresses such as /leaderboard/agents.
        let link = |found: &Captures| {
            let version = match self.asset(&found[2]) {
                Ok(asset) if found[2].contains('/') => format!("?v={}", asset.version),
                _ => String::new(),
            };
            format!("{}=\"/{}{version}\"", &found[1], &found[2])
        };
        Ok(LINKS.replace_all(&html.replace("{site}", site), link).into())
    }

    fn script(&self, request: &Request, asset: &Asset) -> Answer {
        let newest = request.query == format!("v={}", asset.version);
        let cache = if newest {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let tag = format!("W/\"{}\"", asset.version);
        if request.header("If-None-Match") == Some(&tag) {
            return Answer::empty(304).with("Cache-Control", cache).with("ETag", tag);
        }
        let kind = format!("{}; charset=utf-8", kind_of(Path::new(&request.path)));
        let packed = asset.raw.len() > 1000 && request.accepts_gzip();
        let body = if packed { &asset.zipped } else { &asset.raw };
        let answer = Answer::new(200, &kind, body.clone())
            .with("Cache-Control", cache)
            .with("ETag", tag)
            .with("Vary", "Accept-Encoding");
        if packed {
            return answer.with("Content-Encoding", "gzip");
        }
        answer
    }

    /// A picture, sound or other file of the site, or the part of a video that the browser asks for. Safari plays no
    /// video without parts.
    fn file(&self, request: &Request) -> Answer {
        let Ok(name) = percent_decode_str(&request.path[1.min(request.path.len())..]).decode_utf8() else {
            return Answer::error(404);
        };
        let name = Path::new(name.as_ref());
        // Look before opening anything. On Windows a name can be the address of another computer.
        if !name.components().all(|part| matches!(part, Component::Normal(_))) {
            return Answer::error(404);
        }
        let opened = File::open(self.web.join(name)).and_then(|file| Ok((file.metadata()?, file)));
        let Some((info, mut file)) = opened.ok().filter(|(info, _)| info.is_file()) else {
            return Answer::error(404);
        };
        let (kind, size) = (kind_of(name), info.len());
        let changed = info.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let known = request
            .header("If-Modified-Since")
            .and_then(|date| httpdate::parse_http_date(date).ok());
        if kind == "video/mp4" {
            let asked = request
                .header("Range")
                .and_then(|range| range.strip_prefix("bytes=")?.split_once('-'));
            let asked = asked.and_then(|(first, last)| {
                Some((
                    first.parse::<u64>().ok()?,
                    if last.is_empty() { u64::MAX } else { last.parse().ok()? },
                ))
            });
            if let Some((first, last)) = asked {
                let last = last.min(size.saturating_sub(1));
                if first > last || size == 0 || file.seek(SeekFrom::Start(first)).is_err() {
                    return Answer::empty(416).with("Content-Range", format!("bytes */{size}"));
                }
                return Answer {
                    status: 206,
                    headers: vec![
                        ("Content-Type", kind.into()),
                        ("Accept-Ranges", "bytes".into()),
                        ("Content-Range", format!("bytes {first}-{last}/{size}")),
                    ],
                    body: Body::Part(file, last - first + 1),
                };
            }
        }
        // The date in a header has whole seconds.
        if known.is_some_and(|known| changed < known + Duration::from_secs(1)) {
            return Answer::empty(304);
        }
        Answer {
            status: 200,
            headers: vec![
                ("Content-Type", kind.into()),
                ("Last-Modified", httpdate::fmt_http_date(changed)),
            ],
            body: Body::Part(file, size),
        }
    }

    // -- requests

    fn to_agent(&self, request: &Request, sent: Sent, client: &str, base: &str) -> Answer {
        let (status, body, kind) = agents::respond(&self.rooms, &request.path, sent, client, base);
        reply(request, status, body, kind, "no-store")
    }

    fn post(&self, request: &mut Request, connection: &mut Connection) -> Result<Answer> {
        let (client, origin) = self.address(request, connection.peer);
        let foreign = request.header("Origin").is_some_and(|from| from != origin);
        if agents::handles(&request.path) {
            if foreign {
                return Ok(Answer::error(403));
            }
            if !(1..=8192).contains(&request.size) {
                return Ok(Answer::error(400));
            }
            let body = connection.body(request);
            return Ok(self.to_agent(request, Sent::Body(&body), &client, &origin));
        }
        if request.path == "/api/network" {
            if foreign || !request.is_of("application/octet-stream") {
                return Ok(Answer::error(403));
            }
            let answer = self.receive_network(request, connection)?;
            return Ok(in_json(request, &answer));
        }
        if foreign || request.path != "/api" || !request.query.is_empty() || !request.is_of("application/json") {
            return Ok(Answer::error(403));
        }
        if !(1..=65536).contains(&request.size) {
            return Ok(Answer::error(400));
        }
        let body = connection.body(request);
        let mut result = guarded(|| self.action(&body, &client, &self.session(request)))
            .unwrap_or_else(|e| told(e, "request", "Could not process that move. Refresh to reconnect."));
        let cookie = result.as_object_mut().and_then(|all| all.shift_remove("_cookie"));
        let answer = in_json(request, &result);
        let Some(cookie) = cookie.as_ref().and_then(Value::as_str) else {
            return Ok(answer);
        };
        let age = if cookie.is_empty() { 0 } else { TTL };
        let secure = if origin.starts_with("https") { "; Secure" } else { "" };
        let name = self.cookie();
        let cookie = format!("{name}={cookie}; Path=/api; HttpOnly; SameSite=Strict; Max-Age={age}{secure}");
        Ok(answer.with("Set-Cookie", cookie))
    }

    fn cookie(&self) -> String {
        format!("table7_{}", self.port)
    }

    /// The caller's sign-in from this server's cookie.
    fn session(&self, request: &Request) -> String {
        let name = self.cookie();
        let mut cookies = request
            .header("Cookie")
            .unwrap_or_default()
            .split(';')
            .filter_map(|c| c.split_once('='));
        let own = cookies.find(|(key, _)| key.trim() == name);
        own.map_or_else(String::new, |(_, value)| value.trim().trim_matches('"').into())
    }

    /// Do what a page asks for. One that is up to date can wait for the next change.
    fn action(&self, body: &[u8], client: &str, token: &str) -> Result<Value> {
        let q: Value = serde_json::from_slice(body).unwrap_or_default();
        check(q["op"].is_string(), "Send an action.")?;
        let op = q["op"].as_str().unwrap_or_default();
        if !client.is_empty() && ["register", "login", "password", "link_agent"].contains(&op) {
            self.rooms.throttle_sign_in(client)?;
        }
        let result = self.rooms.api(&q, token)?;
        let wait = q["wait"].as_f64().filter(|wait| *wait > 0.0);
        let Some(wait) = wait.filter(|_| ["sync", "watch"].contains(&op) && truthy(&result["unchanged"])) else {
            return Ok(result);
        };
        let version = q["version"].as_u64().unwrap_or(0);
        self.rooms
            .wait_for_change(&room_code(&q), version, wait.min(HOLD), result["deadline"].as_f64());
        self.rooms.api(&q, token)
    }

    /// A network file for the arena: `POST /api/network?name=...`, with the file as the body.
    fn receive_network(&self, request: &mut Request, connection: &mut Connection) -> Result<Value> {
        if !(1..=arena::largest()).contains(&request.size) {
            let widest = arena::WIDEST;
            let why = format!("This file is not a network, or its layers are wider than {widest}.");
            return Ok(json!({ "error": why }));
        }
        let token = self.session(request);
        // Nothing is read from a caller without an account, or while others are sending.
        if !self.rooms.has_account(&token)? {
            return Ok(json!({ "signedOut": true }));
        }
        {
            let mut busy = lock(&self.uploads);
            if *busy >= UPLOADS {
                return Ok(json!({ "error": "Others are sending a network. Try again in a minute." }));
            }
            *busy += 1;
        }
        let size = request.size;
        let data = connection.body(request);
        *lock(&self.uploads) -= 1;
        let name = request
            .fields()
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let saved = guarded(|| {
            check(data.len() == size, "The file did not arrive completely. Try again.")?;
            self.rooms.receive_network(&token, &name, &data)
        });
        Ok(saved.unwrap_or_else(|e| told(e, "network", "Could not save the network. Try again.")))
    }
}

/// What the page says when a request was not done. The reason of a fault goes only to the log.
fn told(error: Error, what: &str, sorry: &str) -> Value {
    match error {
        Error::Refused(why) => json!({ "error": why }),
        Error::Broken(why) => {
            eprintln!("{what}: {why}");
            json!({ "error": sorry })
        }
    }
}
