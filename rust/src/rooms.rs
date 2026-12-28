//! What the server knows: the rooms and their saves, the tables in memory, and who is there.
//!
//! A room is one JSON file, written after every move. It stays JSON here, so that what an older or newer version
//! wrote in it is kept. `actions.rs` changes rooms and `directory.rs` lists them.

use crate::accounts::{self, digest, hex, same_secret, Accounts, Uid, User};
use crate::arena;
use crate::error::{allow, check, refuse, Error, Result};
use crate::lobby::{list, people, text};
use crate::ratings::truthy;
use crate::rng::Rng;
use crate::room::Room;
use crate::system;
use crate::table::Table;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::Sha256;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_TABLES: usize = 64;
/// A bot covers for someone whose page was silent for so many seconds.
pub(crate) const AWAY: f64 = 180.0;
/// The longest a browser's request waits for a change, in seconds.
pub const HOLD: f64 = 20.0;
/// Seconds before the same player can be pinged again.
pub(crate) const PING_PAUSE: f64 = 10.0;
/// A waiting room closes after so many seconds with nobody in it.
const EMPTY: f64 = 600.0;
/// Tables opened by AI agents: how many can be in use, the idle seconds before one no longer counts, and before it is
/// erased.
pub const AGENT_TABLES: usize = 40;
const AGENT_TABLES_IDLE: f64 = 3600.0;
const AGENT_TABLES_KEPT: f64 = 86400.0;
/// How many seconds an admin can restore a deleted room before it is erased.
const DELETED_KEPT: f64 = 30.0 * 86400.0;
/// First everyone gets the new table. Then the bots begin to think.
const THINK_AFTER: Duration = Duration::from_millis(500);
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub(crate) const NO_ROOM: &str = "No game found with that code.";
const SIGN_INS: &str = "Too many sign-in attempts. Try again in ten minutes.";

/// How this server was started.
pub struct Config {
    /// The folder with the accounts and saves.
    pub data: PathBuf,
    /// Who can add the trained bot: `everyone` or account numbers such as `1,4`.
    pub expert_bot: String,
    /// The same for the coach and the review of your choices, which show what the Expert would do.
    pub coach: String,
    /// The account number of whoever runs this server. Without it every admin counts as the owner.
    pub owner: String,
    /// Changes with every version. Open pages reload when it does.
    pub build: String,
    /// This program, which also works out reviews and arena games in processes of their own.
    pub program: PathBuf,
}

/// Whoever asks: someone with an account, or an AI agent with only a seat.
#[derive(Clone, Debug)]
pub struct Person {
    pub id: Uid,
    pub name: String,
    pub avatar: Value,
    pub admin: bool,
    pub agent: bool,
    /// The number in the arena of an agent that opens a ranked game, and the bots it plays against.
    pub entry: Option<i64>,
    pub rivals: Vec<Value>,
}

impl From<&User> for Person {
    fn from(user: &User) -> Self {
        Person {
            id: Uid::Account(user.id),
            name: user.name.clone(),
            avatar: user.avatar.clone(),
            admin: user.admin,
            agent: false,
            entry: None,
            rivals: vec![],
        }
    }
}

impl Person {
    pub(crate) fn is(&self, player: &Value) -> bool {
        match &self.id {
            Uid::Account(id) => player["uid"].as_i64() == Some(*id),
            Uid::Guest(id) => player["uid"].as_str() == Some(id),
        }
    }
}

/// Everyone's profile links, which accounts are agents and whom these play for.
pub(crate) struct Social {
    pub links: BTreeMap<i64, Value>,
    pub agents: BTreeSet<i64>,
    pub owners: BTreeMap<i64, (Option<String>, bool)>,
}

impl Social {
    pub fn links_of(&self, uid: &Value) -> Value {
        let own = uid.as_i64().and_then(|id| self.links.get(&id));
        own.cloned().unwrap_or(json!({}))
    }
}

/// By name: the rating before and after a game.
pub(crate) type Changes = Map<String, Value>;

/// What is only in memory. Never held for slow work.
#[derive(Default)]
struct Memory {
    /// The tables of the rooms that were used last, the newest at the end.
    tables: Vec<(String, Arc<Mutex<Table>>)>,
    attempts: HashMap<String, Vec<f64>>,
    /// When each player last contacted each room.
    seen: HashMap<(String, String), f64>,
    /// Who watches each game without a seat, and when their page last asked.
    watchers: HashMap<String, BTreeMap<String, f64>>,
    changes: HashMap<(String, u64, u64), Option<Arc<Changes>>>,
    /// Changes when a room in the lobby is saved or removed.
    epoch: u64,
}

type Stamp = (u64, i64, i64, u64);

/// A table with a new turn: when to start, the room and whether its choices are judged.
type Thought = (Instant, String, bool);

/// Locks are taken in this order: `rooms`, then one room with [`Server::only_table`], then any of the others.
pub struct Server {
    pub config: Config,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    dice: Option<Mutex<Rng>>,
    pub(crate) started: f64,
    /// Many requests share it. One job that must have every room to itself holds it alone.
    rooms: RwLock<()>,
    table_locks: Mutex<HashMap<String, Weak<Mutex<()>>>>,
    memory: Mutex<Memory>,
    social: Mutex<Option<Arc<Social>>>,
    /// Finished reads of room files, so that the lobby only opens files that changed.
    saved: Mutex<HashMap<String, (Stamp, Arc<Value>)>>,
    /// The newest version of each room saved since the start, or nothing for one that was erased.
    versions: Mutex<HashMap<String, Option<u64>>>,
    changed: Condvar,
    /// The one review that is being worked out: its file and its process.
    pub(crate) checking: Mutex<Option<(PathBuf, Child)>>,
    thoughts: Sender<Thought>,
    waiting_thoughts: Mutex<Option<Receiver<Thought>>>,
    /// Rings when a network arrives.
    referee: (Mutex<bool>, Condvar),
}

/// A lock also stays good after a request failed while it held it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Do something, and tell a crash like any other failure.
pub fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(Error::Broken("the request crashed".into())))
}

fn modified(path: &Path) -> Result<f64> {
    let time = fs::metadata(path)?.modified()?;
    Ok(time.duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()))
}

pub(crate) fn make_folder(path: &Path) -> Result<()> {
    Ok(system::make_folder(path)?)
}

pub(crate) fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// Write a file in full before it takes the place of the old one.
///
/// On a network drive the swap can fail while someone else reads the old file, and even remove it. So try again for a
/// moment. If it never works, [`has_save`] finds the new copy.
pub(crate) fn write_save(path: &Path, data: &Value) -> Result<()> {
    let new = path.with_extension("tmp");
    fs::write(&new, data.to_string())?;
    for pause in [50, 100, 200, 400, 800, 0] {
        match fs::rename(&new, path) {
            Ok(()) => return Ok(()),
            Err(_) if path.is_file() && !new.exists() => return Ok(()), // has_save was faster
            Err(e) if pause == 0 => return Err(e.into()),
            Err(_) => std::thread::sleep(Duration::from_millis(pause)),
        }
    }
    unreachable!("the last try returns")
}

/// Whether a room is saved. Puts back a save that got lost in a swap.
fn has_save(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }
    let new = path.with_extension("tmp");
    // Either there is none, it is not complete, or someone else just put it back.
    if read_json(&new).is_err() || fs::rename(&new, path).is_err() {
        return path.is_file();
    }
    eprintln!(
        "Put back the save of room {}.",
        path.file_stem().unwrap_or_default().display()
    );
    true
}

pub(crate) fn is_code(code: &str) -> bool {
    code.len() == 5
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || (b'2'..=b'9').contains(&b))
}

/// The code of a room in a request.
pub fn room_code(q: &Value) -> String {
    text(q.get("code")).trim().to_uppercase()
}

/// How a room's password is saved.
fn secret(password: &str, code: &str) -> String {
    if password.is_empty() {
        return String::new();
    }
    let key = pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(password.as_bytes(), code.as_bytes(), 300_000);
    hex(&key)
}

pub(crate) fn membership(room: &Value, user: &Person) -> Option<usize> {
    people(room).iter().position(|p| user.is(p))
}

fn uid_key(player: &Value) -> String {
    player["uid"].to_string()
}

impl Server {
    pub fn new(config: Config) -> Server {
        Server::with_world(config, Box::new(accounts::now), None)
    }

    /// A server with a clock and dice of its own, so that a test can repeat what happens.
    pub fn with_world(config: Config, clock: Box<dyn Fn() -> f64 + Send + Sync>, dice: Option<Rng>) -> Server {
        let (thoughts, waiting) = channel();
        Server {
            started: clock(),
            config,
            clock,
            dice: dice.map(Mutex::new),
            rooms: RwLock::new(()),
            table_locks: Mutex::default(),
            memory: Mutex::default(),
            social: Mutex::default(),
            saved: Mutex::default(),
            versions: Mutex::default(),
            changed: Condvar::new(),
            checking: Mutex::default(),
            thoughts,
            waiting_thoughts: Mutex::new(Some(waiting)),
            referee: Default::default(),
        }
    }

    pub fn now(&self) -> f64 {
        (self.clock)()
    }

    /// Use random numbers that nobody can work out.
    pub(crate) fn roll<T>(&self, use_dice: impl FnOnce(&mut Rng) -> T) -> T {
        match &self.dice {
            Some(dice) => use_dice(&mut lock(dice)),
            None => use_dice(&mut Rng::secret()),
        }
    }

    // -- locks

    /// Enter with many others, before anything with rooms.
    pub fn shared(&self) -> RwLockReadGuard<'_, ()> {
        self.rooms.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Have every room to yourself.
    pub fn alone(&self) -> RwLockWriteGuard<'_, ()> {
        self.rooms.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Let one request at a time change this room. Enter [`Server::shared`] first.
    pub fn only_table<T>(&self, code: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let own = {
            let mut locks = lock(&self.table_locks);
            match locks.get(code).and_then(Weak::upgrade) {
                Some(own) => own,
                None => {
                    locks.retain(|_, l| l.strong_count() > 0);
                    let own = Arc::default();
                    locks.insert(code.into(), Arc::downgrade(&own));
                    own
                }
            }
        };
        let _turn = lock(&own);
        let done = guarded(work);
        if matches!(done, Err(Error::Broken(_))) {
            // The table may be ahead of its save, so read it from the save next time.
            self.forget_table(code);
        }
        done
    }

    /// Limit how often `who` can do something in ten minutes. Without `count` this one is only checked.
    fn limit(&self, who: &str, most: usize, message: &str, count: bool) -> Result<()> {
        let now = self.now();
        let mut memory = lock(&self.memory);
        memory
            .attempts
            .retain(|_, times| times.last().is_some_and(|t| *t >= now - 600.0));
        let mut recent = memory.attempts.get(who).cloned().unwrap_or_default();
        recent.retain(|t| *t > now - 600.0);
        check(recent.len() < most, message)?;
        if count {
            recent.push(now);
            memory.attempts.insert(who.into(), recent);
        }
        Ok(())
    }

    pub fn throttle(&self, who: &str, most: usize, message: &str) -> Result<()> {
        self.limit(who, most, message, true)
    }

    /// Sign-ins from one address, since each one runs scrypt and they take turns.
    pub fn throttle_sign_in(&self, who: &str) -> Result<()> {
        self.throttle(who, 20, SIGN_INS)
    }

    /// Let in who knows the room's password. Someone who keeps guessing has to wait.
    pub(crate) fn check_password(&self, q: &Value, code: &str, room: &Value, user: &Person) -> Result<()> {
        let who = format!("password {code} {}", text(Some(&user.id.json())));
        let guesses = |count| self.limit(&who, 10, "Too many wrong passwords. Try again in ten minutes.", count);
        guesses(false)?;
        let known = room["password"].as_str().unwrap_or_default();
        if !same_secret(secret(&text(q.get("password")), code).as_bytes(), known.as_bytes()) {
            guesses(true)?;
            return refuse("Incorrect room password.");
        }
        Ok(())
    }

    /// The password of a new or changed room, as it is saved.
    pub(crate) fn new_secret(q: &Value, code: &str) -> String {
        secret(&text(q.get("password")), code)
    }

    // -- saves

    pub(crate) fn save_path(&self, code: &str) -> PathBuf {
        self.config.data.join(format!("{code}.json"))
    }

    pub(crate) fn review_path(&self, name: &str) -> PathBuf {
        self.config.data.join("reviews").join(format!("{name}.json"))
    }

    /// The game as it was when it ended, which a rematch replaced in the room.
    pub(crate) fn game_path(&self, code: &str, number: i64) -> PathBuf {
        self.review_path(&format!("{code}-{number}-game"))
    }

    /// The public log of a finished game.
    pub(crate) fn log_path(&self, code: &str, number: &Value) -> PathBuf {
        self.review_path(&format!("{code}-{number}"))
    }

    /// The turns of a seat that are worth another look.
    pub(crate) fn hints_path(&self, code: &str, number: &Value, seat: usize) -> PathBuf {
        self.review_path(&format!("{code}-{number}-hints-{seat}"))
    }

    /// What the choices of a seat cost.
    pub(crate) fn choices_path(&self, code: &str, number: &Value, seat: usize) -> PathBuf {
        self.review_path(&format!("{code}-{number}-choices-{seat}"))
    }

    pub(crate) fn has_room(&self, code: &str) -> bool {
        has_save(&self.save_path(code))
    }

    pub(crate) fn last_change(&self, code: &str) -> Result<f64> {
        modified(&self.save_path(code))
    }

    pub fn saved_room(&self, code: &str, missing: &str) -> Result<Value> {
        check(is_code(code) && self.has_room(code), missing)?;
        read_json(&self.save_path(code))
    }

    pub(crate) fn store_room(&self, code: &str, room: &mut Value) -> Result<()> {
        if let Some(review) = room.as_object_mut().expect("a room").shift_remove("_review") {
            let path = self.log_path(code, &room["round"]);
            make_folder(path.parent().expect("a folder"))?;
            write_save(&path, &review)?;
        }
        let version = room["version"].as_u64().unwrap_or(0) + 1;
        room["version"] = json!(version);
        write_save(&self.save_path(code), room)?;
        self.room_changed(code, Some(version), !truthy(&room["agents_only"]));
        Ok(())
    }

    fn room_changed(&self, code: &str, version: Option<u64>, listed: bool) {
        lock(&self.versions).insert(code.into(), version);
        if listed {
            lock(&self.memory).epoch += 1;
        }
        self.changed.notify_all();
    }

    pub(crate) fn epoch(&self) -> u64 {
        lock(&self.memory).epoch
    }

    /// Wait until the room has a newer version, its clock runs out or the time is up.
    ///
    /// Call it without any lock, so that others can act.
    pub fn wait_for_change(&self, code: &str, version: u64, seconds: f64, deadline: Option<f64>) {
        // A game that everyone left stays past its deadline, so always wait a moment.
        let most = deadline.map_or(seconds, |d| seconds.min((d - self.now()).max(1.0)));
        let same = |versions: &mut HashMap<String, Option<u64>>| {
            versions.get(code).is_none_or(|known| *known == Some(version))
        };
        let wait = Duration::from_secs_f64(most.max(0.0));
        let _ = self.changed.wait_timeout_while(lock(&self.versions), wait, same);
    }

    /// Every room, by code. Only for reading, since unchanged rooms are shared.
    ///
    /// Enter [`Server::shared`] first, so that no file disappears meanwhile.
    pub fn every_room(&self) -> Result<Vec<(String, Arc<Value>)>> {
        // By code, so that games that ended in the same second always count in the same order.
        let mut codes = BTreeSet::new();
        for file in fs::read_dir(&self.config.data)? {
            let path = file?.path();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let kind = path.extension().and_then(|s| s.to_str());
            let is_save = kind == Some("json") || kind == Some("tmp") && self.has_room(stem);
            if stem.chars().count() == 5 && is_save {
                codes.insert(stem.to_string());
            }
        }
        let known = lock(&self.saved).clone();
        let mut found = HashMap::new();
        let mut rooms = vec![];
        for code in codes {
            let path = self.save_path(&code);
            let info = fs::metadata(&path)?;
            let stamp = system::stamp(&info);
            let room = match known.get(&code) {
                Some((then, room)) if *then == stamp => room.clone(),
                _ => Arc::new(read_json(&path)?),
            };
            found.insert(code.clone(), (stamp, room.clone()));
            rooms.push((code, room));
        }
        *lock(&self.saved) = found;
        Ok(rooms)
    }

    // -- memory

    /// The table of a room in play, from memory or played again from its save.
    pub(crate) fn live_table(&self, code: &str, room: &Value) -> Result<Arc<Mutex<Table>>> {
        {
            let tables = &mut lock(&self.memory).tables;
            if let Some(at) = tables.iter().position(|t| t.0 == code) {
                let found = tables.remove(at);
                tables.push(found);
                return Ok(tables[tables.len() - 1].1.clone());
            }
        }
        // Replaying a long game is slow, so only this room waits for it.
        let mut table = Table::open(&Room::deserialize(room)?)?;
        table.networks = arena::seated(&self.config.data, people(room))?;
        let table = Arc::new(Mutex::new(table));
        let tables = &mut lock(&self.memory).tables;
        tables.push((code.into(), table.clone()));
        if tables.len() > MAX_TABLES {
            tables.remove(0);
        }
        Ok(table)
    }

    /// The next request reads the table from its save, as after a restart.
    pub fn forget_table(&self, code: &str) {
        lock(&self.memory).tables.retain(|t| t.0 != code);
    }

    /// After a quiet spell or a restart, everyone gets the full time to return.
    pub(crate) fn note_contact(&self, code: &str, people: &[Value], user: &Person, now: f64) {
        let seen = &mut lock(&self.memory).seen;
        let keys: Vec<_> = people.iter().map(|p| (code.to_string(), uid_key(p))).collect();
        let quiet = keys.iter().all(|k| now - seen.get(k).unwrap_or(&0.0) > AWAY);
        for (key, player) in keys.into_iter().zip(people) {
            if quiet || user.is(player) {
                seen.insert(key, now);
            }
        }
    }

    /// Count everyone as just seen, or the room closes as empty right away.
    pub(crate) fn give_time_to_return(&self, code: &str, room: &Value) {
        let now = self.now();
        let seen = &mut lock(&self.memory).seen;
        seen.extend(people(room).iter().map(|p| ((code.to_string(), uid_key(p)), now)));
    }

    /// When a player last contacted a room.
    pub(crate) fn last_seen(&self, code: &str, player: &Value) -> Option<f64> {
        lock(&self.memory)
            .seen
            .get(&(code.to_string(), uid_key(player)))
            .copied()
    }

    /// Who watches this game now. Every page asks again within `HOLD` seconds.
    pub(crate) fn note_watcher(&self, code: &str, name: Option<&str>) -> Vec<String> {
        let now = self.now();
        let watchers = &mut lock(&self.memory).watchers;
        let mut here = watchers.remove(code).unwrap_or_default();
        here.retain(|_, last| now - *last < HOLD + 15.0);
        here.extend(name.map(|name| (name.to_string(), now)));
        let names = here.keys().cloned().collect();
        if !here.is_empty() {
            watchers.insert(code.into(), here);
        }
        names
    }

    pub(crate) fn known_changes(&self, key: &(String, u64, u64)) -> Option<Option<Arc<Changes>>> {
        lock(&self.memory).changes.get(key).cloned()
    }

    pub(crate) fn keep_changes(&self, key: (String, u64, u64), found: Option<Arc<Changes>>) {
        let known = &mut lock(&self.memory).changes;
        if known.len() >= 64 {
            known.clear();
        }
        known.insert(key, found);
    }

    pub(crate) fn forget_changes(&self) {
        lock(&self.memory).changes.clear();
    }

    /// Read once, and again after a change.
    pub(crate) fn social(&self) -> Result<Arc<Social>> {
        let mut known = lock(&self.social);
        if let Some(social) = &*known {
            return Ok(social.clone());
        }
        let read = |db: &Accounts| {
            Ok(Social {
                links: db.all_links()?,
                agents: db.agents()?,
                owners: db.agent_owners()?,
            })
        };
        let social = Arc::new(accounts::with(&self.config.data, read)?);
        *known = Some(social.clone());
        Ok(social)
    }

    pub(crate) fn accounts_changed(&self) {
        *lock(&self.social) = None;
    }

    pub fn new_code(&self) -> String {
        loop {
            let letter = |dice: &mut Rng| *dice.choice(ALPHABET) as char;
            let code: String = self.roll(|dice| (0..5).map(|_| letter(dice)).collect());
            if !self.save_path(&code).exists() {
                return code;
            }
        }
    }

    // -- rooms that end

    /// Nobody has had this room open for a while. A restart counts as a visit.
    ///
    /// An AI agent only counts at a table that an agent opened.
    pub(crate) fn empty(&self, code: &str, room: &Value) -> bool {
        let counts = |p: &&Value| truthy(&room["agents_only"]) || !truthy(&p["agent"]);
        let visits = people(room)
            .iter()
            .filter(counts)
            .map(|p| self.last_seen(code, p).unwrap_or(self.started));
        let last = visits.reduce(f64::max).unwrap_or(self.started);
        self.now() - last > EMPTY
    }

    pub fn close_empty_rooms(&self) -> Result<()> {
        let abandoned = |code: &str, room: &Value| {
            room.get("deleted_at").is_none() && room["phase"] == "lobby" && self.empty(code, room)
        };
        let _rooms = self.shared();
        for (code, room) in self.every_room()? {
            if !abandoned(&code, &room) {
                continue;
            }
            self.only_table(&code, || {
                let mut room = read_json(&self.save_path(&code))?;
                // Someone may have come back since.
                if abandoned(&code, &room) {
                    room["phase"] = json!("closed");
                    room["closed"] = json!("empty");
                    self.store_room(&code, &mut room)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Remove a room for good, with its reviews and chat. Call it with every room to yourself.
    fn erase_room(&self, code: &str, db: &Accounts, listed: bool) -> Result<()> {
        let sql = "DELETE FROM messages WHERE channel=? OR channel LIKE ?";
        db.write(sql, [code, &format!("{code}:%")])?;
        let ours = |path: &Path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{code}-")))
        };
        if let Some((path, process)) = &mut *lock(&self.checking) {
            if ours(path) {
                let _ = process.kill();
                let _ = process.wait();
            }
        }
        for file in fs::read_dir(self.config.data.join("reviews")).into_iter().flatten() {
            let path = file?.path();
            if ours(&path) {
                fs::remove_file(path)?;
            }
        }
        let path = self.save_path(code);
        fs::remove_file(&path)?;
        let _ = fs::remove_file(path.with_extension("tmp"));
        self.forget_table(code);
        self.forget_changes();
        self.room_changed(code, None, listed);
        Ok(())
    }

    /// How many tables of AI agents are in use. The ranked ones have their own limit, so nobody can take their places.
    pub fn agent_tables(&self, ranked: bool) -> Result<usize> {
        let mut count = 0;
        for (code, room) in self.every_room()? {
            let fits = truthy(&room["agents_only"]) && truthy(&room["entry"]) == ranked && room["phase"] != "finished";
            count += (fits && self.now() - self.last_change(&code)? < AGENT_TABLES_IDLE) as usize;
        }
        Ok(count)
    }

    /// Erase deleted rooms after 30 days, and tables of agents a day after their last move.
    pub fn erase_old_rooms(&self) -> Result<()> {
        let old = || -> Result<Vec<String>> {
            let mut found = vec![];
            for (code, room) in self.every_room()? {
                let past = match room.get("deleted_at") {
                    Some(at) => self.now() - at.as_f64().unwrap_or(0.0) > DELETED_KEPT,
                    None => truthy(&room["agents_only"]) && self.now() - self.last_change(&code)? > AGENT_TABLES_KEPT,
                };
                if past {
                    found.push(code);
                }
            }
            Ok(found)
        };
        let some = {
            let _rooms = self.shared();
            !old()?.is_empty()
        };
        if !some {
            return Ok(());
        }
        let _rooms = self.alone();
        accounts::with(&self.config.data, |db| {
            for code in old()? {
                let room = read_json(&self.save_path(&code))?;
                if truthy(&room["entry"]) && room["phase"] != "finished" {
                    arena::count_abandoned(db, &room)?;
                }
                self.erase_room(&code, db, !truthy(&room["agents_only"]))?;
            }
            Ok(())
        })
    }

    pub(crate) fn close_room(&self, q: &Value, user: &User) -> Result<()> {
        check(user.admin, "Only an admin can close other rooms.")?;
        let code = text(q.get("code"));
        self.only_table(&code, || {
            let mut room = self.saved_room(&code, "Room not found.")?;
            let over = room["phase"] == "closed" || room["phase"] == "finished";
            check(!over, "This room is already over.")?;
            room["before"] = json!([room["phase"], self.now()]);
            room["phase"] = json!("closed");
            room["closed"] = json!("admin");
            self.forget_table(&code);
            self.store_room(&code, &mut room)
        })
    }

    /// Undo [`Server::close_room`]. The game goes on where it stopped, with the time that was left.
    pub(crate) fn reopen_room(&self, q: &Value, user: &User) -> Result<()> {
        check(user.admin, "Only an admin can reopen a room.")?;
        let code = text(q.get("code"));
        self.only_table(&code, || {
            let mut room = self.saved_room(&code, "Room not found.")?;
            let can = room["phase"] == "closed" && room.get("before").is_some() && room.get("deleted_at").is_none();
            check(can, "This room cannot be reopened.")?;
            let keys = room.as_object_mut().expect("a room");
            keys.shift_remove("closed");
            let before = keys.shift_remove("before").unwrap_or_default();
            room["phase"] = before[0].clone();
            self.move_deadline(&mut room, &before[1]);
            self.give_time_to_return(&code, &room);
            self.forget_table(&code);
            self.store_room(&code, &mut room)
        })
    }

    /// Give a game that stood still the time that was left when it stopped.
    fn move_deadline(&self, room: &mut Value, stopped: &Value) {
        if let (Some(deadline), Some(stopped)) = (room["deadline"].as_f64(), stopped.as_f64()) {
            room["deadline"] = json!(self.now() + (deadline - stopped).max(0.0));
        }
    }

    /// Delete or restore a room. Only an admin can, and not from a page that is behind.
    pub(crate) fn manage_room(&self, q: &Value, user: &User) -> Result<()> {
        check(user.admin, "Only an admin can delete or restore games.")?;
        let code = text(q.get("code"));
        self.only_table(&code, || {
            let mut room = self.saved_room(&code, "This room no longer exists.")?;
            let same = |key: &str| room[key] == q[key] || room[key].as_f64() == q[key].as_f64();
            check(
                same("created") && same("version"),
                "This room changed. Close this dialog and try again.",
            )?;
            if q["op"] == "delete" {
                check(q["confirm"] == "DELETE", "Type DELETE to confirm.")?;
                allow(room.get("deleted_at").is_none())?;
                room["deleted_at"] = json!(self.now());
            } else {
                let removed = room.as_object_mut().expect("a room").shift_remove("deleted_at");
                let Some(removed) = removed else {
                    return refuse("Only deleted games can be restored.");
                };
                if room.get("before").is_none() {
                    self.move_deadline(&mut room, &removed); // the clock of a closed game stopped before
                }
                self.give_time_to_return(&code, &room);
            }
            self.store_room(&code, &mut room)?;
            self.forget_changes();
            self.forget_table(&code);
            Ok(())
        })
    }

    // -- work beside the requests

    pub(crate) fn think_soon(&self, code: &str, room: &Value) {
        if room["phase"] == "playing" {
            let judged = room.get("judged").is_some();
            let _ = self.thoughts.send((Instant::now() + THINK_AFTER, code.into(), judged));
        }
    }

    /// One choice at one table. The room is free again after each. False when there is nothing left to work out.
    pub fn think(&self, code: &str, judged: bool) -> Result<bool> {
        let _rooms = self.shared();
        self.only_table(code, || {
            let table = lock(&self.memory)
                .tables
                .iter()
                .find(|t| t.0 == code)
                .map(|t| t.1.clone());
            Ok(table.is_some_and(|table| lock(&table).think_ahead(judged)))
        })
    }

    /// One choice at every table in memory.
    pub fn think_everywhere(&self) -> Result<()> {
        let codes: Vec<String> = lock(&self.memory).tables.iter().map(|t| t.0.clone()).collect();
        codes.iter().try_for_each(|code| self.think(code, true).map(|_| ()))
    }

    /// The random numbers of a test, to go on with them after a restart.
    pub fn dice(&self) -> Option<Rng> {
        self.dice.as_ref().map(|dice| lock(dice).clone())
    }

    /// Let the bots choose while people still think, so that nobody waits for them.
    fn keep_thinking_ahead(&self) {
        let waiting = lock(&self.waiting_thoughts).take().expect("only one thread thinks");
        for (due, code, judged) in waiting {
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            loop {
                match self.think(&code, judged) {
                    Ok(true) => std::thread::sleep(Duration::from_millis(1)), // requests come first
                    Ok(false) => break,
                    Err(e) => {
                        eprintln!("thinking ahead in room {code}: {e:?}"); // the turn then works it out by itself
                        break;
                    }
                }
            }
        }
    }

    fn keep_closing_empty_rooms(&self) {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            for done in [guarded(|| self.close_empty_rooms()), guarded(|| self.erase_old_rooms())] {
                if let Err(e) = done {
                    eprintln!("closing rooms: {e:?}");
                }
            }
        }
    }

    pub(crate) fn ring_referee(&self) {
        *lock(&self.referee.0) = true;
        self.referee.1.notify_all();
    }

    /// Let the arena play in a process of its own, so that it never slows down the people here.
    fn keep_playing_networks(&self) {
        loop {
            *lock(&self.referee.0) = false;
            let played = guarded(|| {
                while arena::waiting(&self.config.data)? {
                    let mut game = self.beside(19, "arena", &self.config.data);
                    let done = game.stdin(Stdio::null()).stdout(Stdio::null()).status()?;
                    if !done.success() {
                        return Err(Error::Broken(format!("the arena stopped with {done}")));
                    }
                }
                Ok(())
            });
            if let Err(e) = played {
                eprintln!("{e:?}");
                std::thread::sleep(Duration::from_secs(60));
                continue;
            }
            let silent = |rung: &mut bool| !*rung;
            drop(self.referee.1.wait_while(lock(&self.referee.0), silent));
        }
    }

    /// This program again, for slow work. The games at the table come first.
    pub(crate) fn beside(&self, nice: u8, job: &str, path: &Path) -> Command {
        let mut command = system::behind(nice, &self.config.program);
        command.arg(job).arg(path);
        command
    }

    /// Start the work that goes on without a request.
    pub fn start_work(self: &Arc<Self>) {
        for work in [
            Server::keep_closing_empty_rooms,
            Server::keep_playing_networks,
            Server::keep_thinking_ahead,
        ] {
            let server = self.clone();
            std::thread::spawn(move || work(&server));
        }
    }

    /// Whether a setting such as `everyone` or `1,4` names this person.
    pub(crate) fn named_in(setting: &str, user: &Person) -> bool {
        let Uid::Account(id) = &user.id else {
            return setting == "everyone";
        };
        setting == "everyone" || setting.split(',').any(|n| n.trim() == id.to_string())
    }

    pub(crate) fn may_use_expert(&self, user: &Person) -> bool {
        Server::named_in(&self.config.expert_bot, user)
    }

    /// The coach. The network has never seen the house rules.
    pub(crate) fn may_ask_expert(&self, room: &Value, user: &Person) -> bool {
        Server::named_in(&self.config.coach, user) && !truthy(&room["variants"])
    }

    /// After a game its turns are played out under its own rules, so house rules are fine. A siege has no rival to
    /// compare with.
    pub(crate) fn may_check_choices(&self, room: &Value, user: &Person) -> bool {
        Server::named_in(&self.config.coach, user) && !list(&room["variants"]).iter().any(|v| v == "siege")
    }

    /// Only the owner sees what was said in the lobby while they were away.
    pub(crate) fn owns_server(&self, user: &User) -> bool {
        if self.config.owner.is_empty() {
            user.admin
        } else {
            self.config.owner == user.id.to_string()
        }
    }

    /// Changes when the list of rooms or anything in it does.
    pub(crate) fn version_of(&self, parts: Value) -> String {
        digest(&json!([self.started, self.epoch(), parts]).to_string())[..20].into()
    }
}
