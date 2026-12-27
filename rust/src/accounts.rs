//! Accounts, sessions, who is online and short chat histories, in `accounts.sqlite`.

use crate::error::{broken, check, refuse, Error, Result};
use crate::lobby::text;
use crate::ratings::truthy;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use caseless::default_case_fold_str as fold;
use regex::Regex;
use rusqlite::types::{Assign, ValueRef};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Params, Row, ToSql};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a session lasts, in seconds.
pub const TTL: i64 = 30 * 86400;
const PROMPT: usize = 4000;
const PORTRAITS: i64 = 55;
const TAKEN: &str = "That player name is taken.";
const TAKEN_LOG_IN: &str = "That player name is taken. Log in or choose another name.";
const WRONG: &str = "Incorrect username or password.";
/// The channel of the lobby chat. The others are rooms.
pub const LOBBY: &str = "";

/// Who someone is: an account, or an AI agent without one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Uid {
    Account(i64),
    Guest(String),
}

impl Uid {
    pub fn json(&self) -> Value {
        match self {
            Uid::Account(id) => json!(id),
            Uid::Guest(id) => json!(id),
        }
    }
}

impl ToSql for Uid {
    fn to_sql(&self, to: Assign) -> rusqlite::Result<()> {
        match self {
            Uid::Account(id) => id.to_sql(to),
            Uid::Guest(id) => id.to_sql(to),
        }
    }
}

/// Someone with an account.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub admin: bool,
    /// The number of a painted portrait or the key of a photo.
    pub avatar: Value,
}

pub fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.expect("a clock after 1970").as_secs_f64()
}

pub(crate) fn seconds() -> i64 {
    now() as i64
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("random numbers from the system");
    bytes
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a text.
pub fn digest(text: &str) -> String {
    hex(&Sha256::digest(text))
}

/// Compare without telling by the time it takes where two secrets differ.
pub(crate) fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (x, y)| all | x ^ y) == 0
}

/// One scrypt takes 32 MB, so a crowd that signs in takes turns.
fn verifier(password: &str, salt: &[u8]) -> Vec<u8> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let mut key = vec![0; 64];
    let cost = scrypt::Params::new(15, 8, 3, 64).expect("fixed numbers");
    scrypt::scrypt(password.as_bytes(), salt, &cost, &mut key).expect("64 bytes");
    key
}

fn check_new(password: &str) -> Result<()> {
    check(
        (8..=128).contains(&password.chars().count()),
        "Choose a password with 8–128 characters.",
    )
}

pub fn player_name(q: &Value) -> Result<String> {
    let name = text(q.get("name")).trim().to_string();
    check(
        is_name(&name, 20),
        "Use 2–20 letters, numbers, spaces, dots, underscores or dashes.",
    )?;
    Ok(name)
}

/// Letters of any language, digits, spaces and a few signs, from two to `most`.
pub(crate) fn is_name(name: &str, most: usize) -> bool {
    (2..=most).contains(&name.chars().count()) && name.chars().all(|c| is_word(c) || " .-".contains(c))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The profiles that a player can link to: the site, its name, its address and what a handle looks like. Only the
/// handle is stored, so a link can never lead anywhere else.
const SITES: [(&str, &str, &str, &str); 4] = [
    ("linkedin", "LinkedIn", r"linkedin\.com/in/", "[A-Za-z0-9_%-]{3,100}"),
    ("x", "X", r"(?:x|twitter)\.com/", "[A-Za-z0-9_]{1,15}"),
    ("instagram", "Instagram", r"instagram\.com/", "[A-Za-z0-9_.]{1,30}"),
    ("github", "GitHub", r"github\.com/", "[A-Za-z0-9-]{1,39}"),
];

/// The handle in what someone typed for one of `SITES`: a name, `@name` or the address of the profile.
fn social_handle(site: usize, typed: &Value) -> Result<String> {
    static FORMS: OnceLock<Vec<Regex>> = OnceLock::new();
    let forms = FORMS.get_or_init(|| {
        let form = |(_, _, address, handle): &(&str, &str, &str, &str)| {
            let start = format!(r"(?i-u:(?:(?:https?://)?(?:[a-z]+\.)?{address}|@)?({handle})/?)");
            Regex::new(&format!(r"\A{start}(?:[?#].*)?\z")).expect("a pattern")
        };
        SITES.iter().map(form).collect()
    });
    if !truthy(typed) {
        return Ok(String::new());
    }
    let typed = text(Some(typed));
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(String::new());
    }
    let title = SITES[site].1;
    match forms[site].captures(typed) {
        Some(found) => Ok(found[1].to_string()),
        None => refuse(format!(
            "Enter your {title} name or the address of your {title} profile."
        )),
    }
}

/// What everyone can read about an agent's account, and what this person may change.
pub struct AgentAccount {
    pub uid: i64,
    pub name: String,
    pub owner: Option<String>,
    pub prompt: String,
    pub mine: bool,
    pub changes: bool,
}

impl AgentAccount {
    pub fn json(&self) -> Value {
        json!({
            "name": self.name, "owner": self.owner, "prompt": self.prompt, "mine": self.mine, "changes": self.changes,
        })
    }
}

/// How many are online, and how many of them are in a game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Presence {
    pub online: usize,
    pub playing: usize,
}

/// The open database. What it writes stays only after [`Accounts::commit`].
pub struct Accounts {
    pub(crate) db: Connection,
}

/// Do something with the accounts in this folder, and keep what it wrote unless it failed.
pub fn with<T>(folder: &Path, work: impl FnOnce(&Accounts) -> Result<T>) -> Result<T> {
    let accounts = Accounts::open(folder)?;
    let done = work(&accounts)?;
    accounts.commit()?;
    Ok(done)
}

pub(crate) fn column(row: &Row, k: usize) -> rusqlite::Result<Value> {
    Ok(match row.get_ref(k)? {
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(x) => json!(x),
        ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
    })
}

impl Accounts {
    pub fn open(folder: &Path) -> Result<Accounts> {
        let db = Connection::open(folder.join("accounts.sqlite"))?;
        db.busy_timeout(Duration::from_secs(30))?;
        let accounts = Accounts { db };
        if accounts.version()? < 10 {
            accounts.upgrade()?;
        }
        Ok(accounts)
    }

    fn version(&self) -> Result<i64> {
        Ok(self.db.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// Make the tables, or add what an older version of the server did not have.
    fn upgrade(&self) -> Result<()> {
        self.db.execute_batch(include_str!("accounts.sql"))?;
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let columns = [
            ("networks", "expert", "INT NOT NULL DEFAULT 0"), // it started from the Expert
            ("networks", "agent", "TEXT"),                    // the digest of its pass, only for an AI agent
            ("networks", "prompt", "TEXT NOT NULL DEFAULT ''"), // what its owner tells an AI agent, for everyone to read
            ("users", "agent", "INT NOT NULL DEFAULT 0"),       // an AI agent plays with this account
            ("messages", "readers", "TEXT"),                    // who was online when it was sent, only in the lobby
        ];
        for (table, name, kind) in columns {
            let sql = "SELECT 1 FROM pragma_table_info(?) WHERE name=?";
            if !self.any(sql, [table, name])? {
                self.db
                    .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind}"))?;
            }
        }
        if self.version()? < 6 {
            self.db.execute_batch(include_str!("older_games.sql"))?; // nobody else was faster
        }
        self.db.execute_batch("PRAGMA user_version = 10; COMMIT")?;
        Ok(())
    }

    /// Nobody else can write from now until the commit, so that two requests count one after the other.
    pub fn begin(&self) -> Result<()> {
        Ok(self.db.execute_batch("BEGIN IMMEDIATE")?)
    }

    /// Others cannot write from the first change until this.
    pub fn commit(&self) -> Result<()> {
        if !self.db.is_autocommit() {
            self.db.execute_batch("COMMIT")?;
        }
        Ok(())
    }

    /// Change something, together with all other changes until the next commit.
    pub(crate) fn write(&self, sql: &str, with: impl Params) -> rusqlite::Result<usize> {
        if self.db.is_autocommit() {
            self.db.execute_batch("BEGIN")?;
        }
        self.db.prepare_cached(sql)?.execute(with)
    }

    pub(crate) fn one<T>(
        &self,
        sql: &str,
        with: impl Params,
        read: impl FnOnce(&Row) -> rusqlite::Result<T>,
    ) -> Result<Option<T>> {
        Ok(self.db.query_row(sql, with, read).optional()?)
    }

    pub(crate) fn all<T>(
        &self,
        sql: &str,
        with: impl Params,
        read: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut asked = self.db.prepare(sql)?;
        let found = asked.query_map(with, read)?.collect::<rusqlite::Result<_>>()?;
        Ok(found)
    }

    pub(crate) fn any(&self, sql: &str, with: impl Params) -> Result<bool> {
        Ok(self.one(sql, with, |_| Ok(()))?.is_some())
    }

    pub fn get(&self, key: &str) -> Result<Option<Value>> {
        self.one("SELECT value FROM settings WHERE key=?", [key], |r| column(r, 0))
    }

    pub fn put(&self, key: &str, value: impl ToSql) -> Result<()> {
        self.write("INSERT OR REPLACE INTO settings VALUES (?,?)", params![key, value])?;
        Ok(())
    }

    /// Since when the leaderboard counts games, in seconds.
    pub fn ranks_since(&self) -> Result<f64> {
        Ok(self.get("ranks_since")?.and_then(|v| v.as_f64()).unwrap_or(0.0))
    }

    fn knows(&self, uid: i64, password: Option<&Value>) -> Result<bool> {
        let sql = "SELECT salt, verifier FROM users WHERE id=?";
        let row = self.one(sql, [uid], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        let Some((salt, known)) = row else {
            return broken("no such account");
        };
        Ok(same_secret(&verifier(&text(password), &salt), &known))
    }

    /// Give an account a new password. Nobody else is signed out.
    pub(crate) fn set_password(&self, uid: i64, password: &str) -> Result<()> {
        let salt: [u8; 16] = random();
        let sql = "UPDATE users SET salt=?, verifier=? WHERE id=?";
        self.write(sql, params![salt, verifier(password, &salt), uid])?;
        Ok(())
    }

    /// Every account: its number, its name and whether it is an admin.
    pub fn everyone(&self) -> Result<Vec<(i64, String, bool)>> {
        let sql = "SELECT id, name, id IN (SELECT uid FROM admins) FROM users ORDER BY id";
        self.all(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    }

    fn named(&self, name: &str) -> Result<(i64, String)> {
        let sql = "SELECT id, name FROM users WHERE normalized=?";
        match self.one(sql, [fold(name)], |r| Ok((r.get(0)?, r.get(1)?)))? {
            Some(found) => Ok(found),
            None => refuse(format!("There is no account named {name}.")),
        }
    }

    pub fn make_admin(&self, name: &str) -> Result<String> {
        let (id, name) = self.named(name)?;
        self.write("INSERT OR IGNORE INTO admins VALUES (?)", [id])?;
        Ok(name)
    }

    /// Give someone a new password, by chance. They have to sign in again.
    pub fn new_password(&self, name: &str) -> Result<(String, String)> {
        let (id, name) = self.named(name)?;
        let password = URL_SAFE_NO_PAD.encode(random::<9>());
        self.set_password(id, &password)?;
        self.write("DELETE FROM sessions WHERE uid=?", [id])?;
        Ok((name, password))
    }

    /// Other devices are signed out, in case someone else knew the old password.
    pub fn change_password(&self, user: &User, token: &str, q: &Value) -> Result<()> {
        check(
            self.knows(user.id, q.get("current"))?,
            "Your current password is incorrect.",
        )?;
        let password = text(q.get("password"));
        check_new(&password)?;
        self.set_password(user.id, &password)?;
        self.write(
            "DELETE FROM sessions WHERE uid=? AND hash!=?",
            params![user.id, digest(token)],
        )?;
        Ok(())
    }

    /// Log in or register. Returns the token of the new session.
    pub fn sign_in(&self, q: &Value) -> Result<String> {
        let name = player_name(q)?;
        let password = text(q.get("password"));
        let register = q["op"] == "register";
        if register {
            check_new(&password)?;
        }
        let sql = "SELECT id, salt, verifier FROM users WHERE normalized=?";
        let read = |r: &Row| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, Vec<u8>>(2)?));
        let known = self.one(sql, [fold(&name)], read)?;
        check(!register || known.is_none(), TAKEN_LOG_IN)?;
        // An unknown name takes as long as a wrong password, so that nobody can find out who has an account.
        let salt = known.as_ref().map_or_else(|| random::<16>().to_vec(), |k| k.1.clone());
        let key = verifier(&password, &salt);
        let uid = if register {
            let sql = "INSERT INTO users(name,normalized,salt,verifier,agent) VALUES(?,?,?,?,?)";
            self.unless_taken(
                sql,
                params![name, fold(&name), salt, key, q["agent"] == true],
                TAKEN_LOG_IN,
            )?;
            self.db.last_insert_rowid()
        } else {
            match known {
                Some((uid, _, verifier)) if same_secret(&key, &verifier) => uid,
                _ => return refuse(WRONG),
            }
        };
        let (token, now) = (URL_SAFE_NO_PAD.encode(random::<32>()), seconds());
        self.write("DELETE FROM sessions WHERE expires<=?", [now])?;
        let sql = "INSERT INTO sessions VALUES(?,?,?,?,0)";
        self.write(sql, params![digest(&token), uid, now + TTL, now])?;
        Ok(token)
    }

    /// Write a name, which someone else can have taken since the check.
    fn unless_taken(&self, sql: &str, with: impl Params, message: &str) -> Result<()> {
        match self.write(sql, with) {
            Err(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => refuse(message),
            done => done.map(|_| ()).map_err(Error::from),
        }
    }

    pub fn sign_out(&self, token: &str) -> Result<()> {
        self.write("DELETE FROM sessions WHERE hash=?", [digest(token)])?;
        Ok(())
    }

    pub fn identify(&self, token: &str) -> Result<Option<User>> {
        if token.is_empty() {
            return Ok(None);
        }
        let sql = "SELECT id, name, id IN (SELECT uid FROM admins) FROM users JOIN sessions ON users.id=uid
            WHERE hash=? AND expires>?";
        let read = |r: &Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
        let Some((id, name, admin)) = self.one(sql, params![digest(token), seconds()], read)? else {
            return Ok(None);
        };
        let avatar = self.portrait(id)?;
        Ok(Some(User {
            id,
            name,
            admin,
            avatar,
        }))
    }

    fn portrait(&self, uid: i64) -> Result<Value> {
        let own = self.one("SELECT avatar FROM portraits WHERE uid=?", [uid], |r| column(r, 0))?;
        Ok(own.unwrap_or_else(|| json!(uid % PORTRAITS)))
    }

    /// The portrait of each named account. The leaderboard shows the same ones.
    pub fn portraits(&self, names: &[&str]) -> Result<Value> {
        let mut found = Map::new();
        for name in names {
            let sql = "SELECT id FROM users WHERE normalized=?";
            if let Some(uid) = self.one(sql, [fold(name)], |r| r.get(0))? {
                found.insert(name.to_string(), self.portrait(uid)?);
            }
        }
        Ok(found.into())
    }

    /// Use a painted portrait (a number) or an uploaded photo (the key of its address). Returns which.
    pub fn set_portrait(&self, user: &User, q: &Value) -> Result<Value> {
        let mut choice = q["avatar"].clone();
        let mut image = None;
        if truthy(&q["photo"]) {
            let sent = STANDARD.decode(text(q.get("photo"))).unwrap_or_default();
            // The page has already cut the photo to a small square JPEG.
            check(
                sent.starts_with(b"\xff\xd8\xff") && sent.len() <= 45000,
                "Choose another photo.",
            )?;
            choice = json!(format!("p{}", hex(&random::<12>())));
            image = Some(sent);
        } else if choice != user.avatar {
            let painted = choice.as_i64().is_some_and(|n| (0..PORTRAITS).contains(&n));
            check(painted, "Choose a portrait.")?;
        }
        if choice != user.avatar {
            self.write("DELETE FROM photos WHERE uid=?", [user.id])?;
            let sql = "INSERT OR REPLACE INTO portraits VALUES (?,?)";
            match choice.as_i64() {
                Some(number) => self.write(sql, params![user.id, number])?,
                None => self.write(sql, params![user.id, choice.as_str()])?,
            };
        }
        if let Some(image) = image {
            let sql = "INSERT INTO photos VALUES (?,?,?)";
            self.write(sql, params![choice.as_str(), user.id, image])?;
        }
        Ok(choice)
    }

    pub fn photo(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.one("SELECT image FROM photos WHERE key=?", [key], |r| r.get(0))
    }

    pub fn rename(&self, user: &User, name: &str) -> Result<()> {
        let sql = "SELECT 1 FROM users WHERE normalized=? AND id!=?";
        check(!self.any(sql, params![fold(name), user.id])?, TAKEN)?;
        let sql = "UPDATE users SET name=?, normalized=? WHERE id=?";
        self.unless_taken(sql, params![name, fold(name), user.id], TAKEN)
    }

    pub fn set_links(&self, user: &User, links: &Value) -> Result<()> {
        check(links.is_object(), "Check your profile links.")?;
        for (k, (site, ..)) in SITES.iter().enumerate() {
            let handle = social_handle(k, &links[site])?;
            self.write("DELETE FROM links WHERE uid=? AND site=?", params![user.id, site])?;
            if !handle.is_empty() {
                self.write("INSERT INTO links VALUES (?,?,?)", params![user.id, site, handle])?;
            }
        }
        Ok(())
    }

    /// `{site: handle}` for everyone who added a link.
    pub fn all_links(&self) -> Result<BTreeMap<i64, Value>> {
        let mut links = BTreeMap::new();
        let sql = "SELECT uid, site, handle FROM links ORDER BY uid, site";
        let read = |r: &Row| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?));
        for (uid, site, handle) in self.all(sql, [], read)? {
            links.entry(uid).or_insert_with(|| json!({}))[site] = json!(handle);
        }
        Ok(links)
    }

    /// The accounts that an AI agent plays with. The arena has its own agents.
    pub fn agents(&self) -> Result<BTreeSet<i64>> {
        let all = self.all("SELECT id FROM users WHERE agent", [], |r| r.get(0))?;
        Ok(all.into_iter().collect())
    }

    pub fn set_agent(&self, user: &User, agent: bool) -> Result<()> {
        self.write("UPDATE users SET agent=? WHERE id=?", params![agent, user.id])?;
        Ok(())
    }

    /// By account of an agent: the name of the person it plays for, and whether its prompt can be read.
    pub fn agent_owners(&self) -> Result<BTreeMap<i64, (Option<String>, bool)>> {
        let sql = "SELECT uid, owner.name, prompt <> '' FROM agent_accounts
            JOIN users AS agent ON agent.id=uid AND agent.agent LEFT JOIN users AS owner ON owner.id=owner";
        let all = self.all(sql, [], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(all.into_iter().collect())
    }

    /// The names of the agents that play for someone.
    pub fn agents_of(&self, user: &User) -> Result<Vec<String>> {
        let sql = "SELECT name FROM agent_accounts JOIN users ON id=uid AND agent WHERE owner=? ORDER BY name";
        self.all(sql, [user.id], |r| r.get(0))
    }

    pub fn agent_account(&self, user: &User, name: &str) -> Result<AgentAccount> {
        let sql = "SELECT users.id, users.name, agent_accounts.owner, prompt, person.name FROM users
            LEFT JOIN agent_accounts ON uid=users.id LEFT JOIN users AS person ON person.id=agent_accounts.owner
            WHERE users.normalized=? AND users.agent";
        let read = |r: &Row| {
            let (uid, owner): (i64, Option<i64>) = (r.get(0)?, r.get(2)?);
            let mine = uid == user.id || owner == Some(user.id);
            Ok(AgentAccount {
                uid,
                name: r.get(1)?,
                owner: r.get(4)?,
                prompt: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                mine,
                changes: mine || user.admin,
            })
        };
        match self.one(sql, [fold(name)], read)? {
            Some(agent) => Ok(agent),
            None => refuse("This is not an agent's account. Its owner can choose Agent under Edit profile."),
        }
    }

    /// Say who an agent's account plays for. Its password proves that it is yours. An admin can name the person
    /// instead.
    pub fn link_agent(&self, user: &User, q: &Value) -> Result<()> {
        let agent = self.agent_account(user, &text(q.get("name")))?;
        let mut owner = user.id;
        if user.admin && truthy(&q["owner"]) {
            let sql = "SELECT id FROM users WHERE normalized=? AND NOT agent";
            match self.one(sql, [fold(text(q.get("owner")).trim())], |r| r.get(0))? {
                Some(found) => owner = found,
                None => return refuse("No person here has that name."),
            }
        } else {
            check(self.knows(agent.uid, q.get("password"))?, WRONG)?;
            if let Some(name) = agent.owner.filter(|_| !agent.mine) {
                return refuse(format!("It already plays for {name}, who can unlink it."));
            }
        }
        check(
            !self.any("SELECT 1 FROM users WHERE id=? AND agent", [owner])?,
            "Log in with your own account, not with an agent's.",
        )?;
        let sql = "INSERT INTO agent_accounts (uid, owner) VALUES (?,?)
            ON CONFLICT (uid) DO UPDATE SET owner=excluded.owner";
        self.write(sql, [agent.uid, owner])?;
        Ok(())
    }

    pub fn unlink_agent(&self, user: &User, name: &str) -> Result<()> {
        let agent = self.agent_account(user, name)?;
        check(agent.changes, "Only its owner can unlink this agent.")?;
        self.write("UPDATE agent_accounts SET owner=NULL WHERE uid=?", [agent.uid])?;
        Ok(())
    }

    /// A prompt that everyone can read. It is refused when it has a pass in it that works.
    pub fn agent_prompt(&self, sent: &Value) -> Result<String> {
        let sent = if truthy(sent) { text(Some(sent)) } else { String::new() };
        let prompt = sent.replace("\r\n", "\n").trim().to_string();
        let letters: Vec<char> = prompt.chars().collect();
        check(letters.len() <= PROMPT, "A prompt can have up to 4,000 characters.")?;
        let words = letters
            .windows(24)
            .filter(|w| w.iter().all(|&c| is_word(c) || c == '-'));
        for word in words.map(|w| w.iter().collect::<String>()).collect::<BTreeSet<_>>() {
            check(
                !self.any("SELECT 1 FROM networks WHERE agent=?", [digest(&word)])?,
                "Your agent's pass is in this text. Take it out, because everyone can read the prompt.",
            )?;
        }
        Ok(prompt)
    }

    pub fn set_agent_prompt(&self, user: &User, name: &str, sent: &Value) -> Result<()> {
        let agent = self.agent_account(user, name)?;
        check(agent.changes, "Only its owner can change this prompt.")?;
        let sql = "INSERT INTO agent_accounts (uid, prompt) VALUES (?,?)
            ON CONFLICT (uid) DO UPDATE SET prompt=excluded.prompt";
        self.write(sql, params![agent.uid, self.agent_prompt(sent)?])?;
        Ok(())
    }

    /// Note that a page is in touch.
    pub fn seen(&self, token: &str, playing: bool) -> Result<()> {
        let now = seconds();
        let sql = "UPDATE sessions SET seen=?,playing=? WHERE hash=? AND (seen<? OR playing!=?)";
        self.write(sql, params![now, playing, digest(token), now - 6, playing])?;
        Ok(())
    }

    /// Everyone whose page was in touch within 35 seconds, and whether they are in a game.
    fn online(&self) -> Result<BTreeMap<i64, bool>> {
        let now = seconds();
        let sql = "SELECT uid, max(playing) FROM sessions WHERE seen>? AND expires>? GROUP BY uid";
        let all = self.all(sql, [now - 35, now], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(all.into_iter().collect())
    }

    pub fn presence(&self) -> Result<Presence> {
        let users = self.online()?;
        Ok(Presence {
            online: users.len(),
            playing: users.values().filter(|playing| **playing).count(),
        })
    }

    /// The name that messages of an AI agent without an account have.
    pub fn set_guest(&self, uid: &Uid, name: &str) -> Result<()> {
        self.write("INSERT OR REPLACE INTO guests VALUES (?,?)", params![uid, name])?;
        Ok(())
    }

    pub fn say(&self, uid: &Uid, channel: &str, body: &Value) -> Result<()> {
        let body = text(Some(body));
        let body = body.trim();
        check(
            (1..=300).contains(&body.chars().count()),
            "Write a message of up to 300 characters.",
        )?;
        let (mut readers, mut kept) = (None, 60);
        if channel == LOBBY {
            readers = Some(json!(self.online()?.keys().collect::<Vec<_>>()).to_string());
            kept = 5000;
        }
        let sql = "INSERT INTO messages(channel,uid,body,sent,readers) VALUES(?,?,?,?,?)";
        self.write(sql, params![channel, uid, body, seconds(), readers])?;
        let sql = "DELETE FROM messages WHERE channel=?1 AND id NOT IN
            (SELECT id FROM messages WHERE channel=?1 ORDER BY id DESC LIMIT ?2)";
        self.write(sql, params![channel, kept])?;
        Ok(())
    }

    /// The newest messages, the last one at the end. Without `everything` the lobby shows only what was said while
    /// this user was online.
    pub fn chat(&self, uid: &Uid, channel: &str, limit: usize, everything: bool) -> Result<Vec<Value>> {
        let sql = "SELECT COALESCE(users.name, guests.name) AS name, body, sent FROM messages
            LEFT JOIN users ON users.id=messages.uid LEFT JOIN guests ON guests.uid=messages.uid
            WHERE channel=?1 AND COALESCE(users.name, guests.name) IS NOT NULL
            AND (?2 OR messages.uid=?3 OR EXISTS (SELECT 1 FROM json_each(readers) WHERE value=?3))
            ORDER BY messages.id DESC LIMIT ?4";
        let read = |r: &Row| Ok(json!({ "name": column(r, 0)?, "body": column(r, 1)?, "sent": column(r, 2)? }));
        let all = everything || channel != LOBBY;
        let mut found = self.all(sql, params![channel, all, uid, limit as i64], read)?;
        found.reverse();
        Ok(found)
    }
}
