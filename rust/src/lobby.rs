//! A waiting room before the game: its options, seats, bots, and who gets which Wonder.
//!
//! Every function changes the room it is given, which stays the JSON of its save. `dice` are the random numbers:
//! [`Rng::secret`], so that nobody can work them out.

use crate::cards::Content;
use crate::error::{allow, broken, check, Result};
use crate::ratings::{ranked_expansions, ranked_rules, truthy, BOT_NAMES, EXPANSIONS};
use crate::rng::Rng;
use crate::text;
use caseless::default_case_fold_str as fold;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

const VARIANTS: [&str; 4] = ["quick", "ambitions", "decrees", "siege"];
/// Partners sit in seats 1-2, 3-4 and 5-6.
pub const TEAM_SEATS: [usize; 2] = [4, 6];
const PORTRAITS: usize = 55;

/// Expansions that a house rule cannot use. `clash` in `web/js/modes.js` has the same list for the page.
fn clashes(variant: &str) -> &'static [&'static str] {
    match variant {
        "quick" => &["edifice", "babel", "armada"],
        "siege" => &["cities", "babel", "armada"],
        _ => &[],
    }
}

pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn words(v: &Value) -> Vec<&str> {
    list(v).iter().filter_map(Value::as_str).collect()
}

/// What someone sent, as text.
pub(crate) fn text(v: Option<&Value>) -> String {
    match v {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "None".into(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn people(room: &Value) -> &[Value] {
    list(&room["players"])
}

pub(crate) fn people_mut(room: &mut Value) -> &mut Vec<Value> {
    room["players"].as_array_mut().expect("players")
}

pub(crate) fn update(room: &mut Value, with: Value) {
    let Value::Object(with) = with else {
        panic!("not an object")
    };
    room.as_object_mut().expect("an object").extend(with);
}

fn capacity(room: &Value) -> usize {
    room["capacity"].as_u64().unwrap_or(0) as usize
}

/// Both sides of every Wonder with these expansions, by name in the order of the box.
pub fn lobby_boards(expansions: &[&str]) -> Arc<Map<String, Value>> {
    type Known = Mutex<HashMap<String, Arc<Map<String, Value>>>>;
    static KNOWN: OnceLock<Known> = OnceLock::new();
    let mut known = KNOWN.get_or_init(Known::default).lock().expect("the boards");
    let read = || match text::lobby_boards(&Content::load(expansions)) {
        Value::Object(boards) => Arc::new(boards),
        _ => unreachable!("boards by name"),
    };
    known.entry(expansions.join(",")).or_insert_with(read).clone()
}

pub(crate) fn boards_of(room: &Value) -> Arc<Map<String, Value>> {
    lobby_boards(&words(&room["expansions"]))
}

/// Read the options of the create form, which the host can also change later.
pub fn room_options(q: &Value) -> Result<Value> {
    let mut q = q.clone();
    let ranked = match &q["ranked"] {
        Value::Bool(true) => Some("all".to_string()), // programs from before the base game was ranked send true
        other if truthy(other) => Some(text(Some(other))),
        _ => None,
    };
    if let Some(mode) = &ranked {
        let expansions = ranked_expansions(mode);
        check(expansions.is_some(), "Choose the base game or all expansions.")?;
        update(&mut q, ranked_rules());
        q["expansions"] = json!(expansions);
    }
    let get = |key: &str, usual: Value| q.get(key).cloned().unwrap_or(usual);
    let one_of = |key: &str, usual: &str, all: &[&str]| -> Result<Value> {
        let value = get(key, json!(usual));
        allow(all.iter().any(|a| value == *a))?;
        Ok(value)
    };
    let mode = one_of("mode", "pick", &["random", "pick", "draft", "choice"])?;
    let sides = one_of("sides", "free", &["free", "A", "B"])?;
    let pace = one_of("pace", "off", &["off", "blitz", "normal", "casual", "days"])?;
    let seating = one_of("seating", "random", &["random", "fixed"])?;
    let mut seats = get("capacity", json!(7)).as_u64().unwrap_or(0) as usize;
    allow((3..=7).contains(&seats))?;
    let asked = |key: &str| match q.get(key) {
        None => Ok(vec![]),
        Some(Value::Array(all)) => Ok(all.clone()),
        Some(other) => broken(format!("{key}: {other}")),
    };
    let chosen = asked("expansions")?;
    let mut expansions = vec!["base"];
    expansions.extend(EXPANSIONS.iter().filter(|e| chosen.iter().any(|c| c == *e)));
    let title: String = text(q.get("title")).trim().chars().take(36).collect();
    let choices = if mode == "choice" {
        let count = get("choice_count", json!(2)).as_u64().unwrap_or(0) as usize;
        check([2, 3].contains(&count), "Choose two or three Wonders.")?;
        if q.get("capacity").is_none() {
            seats = (lobby_boards(&expansions).len() / count).min(7);
        }
        Some(count)
    } else {
        None
    };
    let teams = q["teams"] == true;
    check(
        !teams || expansions.contains(&"armada") && TEAM_SEATS.contains(&seats),
        "Teams need Armada and 4 or 6 seats.",
    )?;
    let chosen = asked("variants")?;
    let variants: Vec<&str> = VARIANTS.into_iter().filter(|v| chosen.iter().any(|c| c == v)).collect();
    check(
        !variants
            .iter()
            .any(|v| clashes(v).iter().any(|e| expansions.contains(e))),
        "One of the house rules does not work with these expansions.",
    )?;
    let mut options = json!({
        "title": if title.is_empty() { "Family game" } else { &title },
        "ranked": ranked.is_some(),
        "capacity": seats,
        "mode": mode,
        "expert": get("expert", json!(true)) == true,
        "bonus": get("bonus", json!(true)) == true,
        "sides": sides,
        "pace": pace,
        "seating": seating,
        "expansions": expansions,
        "teams": teams,
        "variants": variants,
    });
    if let Some(count) = choices {
        options["choice_count"] = json!(count);
    }
    Ok(options)
}

/// The names of the Wonders for every mix of expansions, also of those that need several.
pub fn board_pools() -> &'static Value {
    static POOLS: OnceLock<Value> = OnceLock::new();
    POOLS.get_or_init(|| {
        let pool = |mix: u32| {
            let with = |k: &usize| mix >> k & 1 == 1;
            let modules: Vec<&str> = (0..EXPANSIONS.len()).filter(with).map(|k| EXPANSIONS[k]).collect();
            let boards = lobby_boards(&[&["base"], modules.as_slice()].concat());
            let mut key = modules;
            key.sort_unstable();
            (key.join(","), json!(boards.keys().collect::<Vec<_>>()))
        };
        (0..1 << EXPANSIONS.len()).map(pool).collect::<Map<_, _>>().into()
    })
}

/// Reserve Wonders for every seat, also for the open ones.
pub fn deal_wonders(room: &mut Value, dice: &mut Rng) -> Result<()> {
    let boards = boards_of(room);
    let mut names: Vec<&String> = boards.keys().collect();
    let (width, seats) = (room["choice_count"].as_u64().unwrap_or(2) as usize, capacity(room));
    check(
        names.len() >= width * seats,
        "Not enough Wonders. Reduce seats or choices, or enable more expansions.",
    )?;
    dice.shuffle(&mut names);
    room["packets"] = names.chunks(width).take(seats).map(|packet| json!(packet)).collect();
    for k in 0..people(room).len() {
        assign_packet(room, k, Some(k));
    }
    Ok(())
}

/// Give a player the Wonders of a slot, or of a free one, so that nobody else's choices move.
pub fn assign_packet(room: &mut Value, player: usize, slot: Option<usize>) {
    if room["mode"] != "choice" {
        return;
    }
    let free = || {
        let others = people(room).iter().enumerate().filter(|(j, _)| *j != player);
        let used: Vec<_> = others.map(|(_, p)| p["packet"].as_u64()).collect();
        (0..).find(|&n| !used.contains(&Some(n as u64))).expect("a slot")
    };
    let slot = slot.unwrap_or_else(free);
    let first = room["packets"][slot][0].clone();
    let me = &mut room["players"][player];
    me["packet"] = json!(slot);
    if truthy(&me["bot"]) {
        me["wonder"] = first;
    }
}

pub fn offered_boards(room: &Value, player: usize) -> Map<String, Value> {
    let boards = boards_of(room);
    if room["mode"] != "choice" {
        return (*boards).clone();
    }
    let packet = room["players"][player]["packet"].as_u64().unwrap_or(0) as usize;
    let offered = words(&room["packets"][packet]);
    offered
        .into_iter()
        .map(|name| (name.to_string(), boards[name].clone()))
        .collect()
}

/// Reactions and pings name seats by number, so they end when seats move.
pub(crate) fn forget_seats(room: &mut Value) {
    update(room, json!({ "reactions": [], "pings": {} }));
}

/// Give everyone new neighbors. The host stays first, which changes nothing in a circle.
pub fn shuffle_seats(room: &mut Value, dice: &mut Rng) {
    dice.shuffle(&mut people_mut(room)[1..]);
    forget_seats(room);
}

/// Move whole teams around the table, so that partners still sit side by side.
pub fn seat_teams(room: &mut Value, dice: &mut Rng) {
    let mut teams: Vec<Vec<Value>> = people(room)[2..].chunks(2).map(<[Value]>::to_vec).collect();
    teams.iter_mut().for_each(|team| dice.shuffle(team));
    dice.shuffle(&mut teams);
    people_mut(room).splice(2.., teams.into_iter().flatten());
    forget_seats(room);
}

/// A portrait that nobody at this table has.
pub fn free_portrait(people: &[Value]) -> usize {
    let used = |n: &usize| people.iter().any(|p| p["avatar"].as_u64() == Some(*n as u64));
    let mut all = (0..PORTRAITS).map(|k| (people.len() * 9 + 2 + k) % PORTRAITS);
    all.find(|n| !used(n)).expect("a portrait")
}

fn side(room: &Value, dice: &mut Rng) -> Value {
    if room["sides"] == "free" {
        json!(dice.choice(&["A", "B"]))
    } else {
        room["sides"].clone()
    }
}

/// `with` is its level, and its network if it plays with one from the arena.
pub fn add_bot(room: &mut Value, with: Value, dice: &mut Rng) -> Result<()> {
    allow(people(room).len() < capacity(room))?;
    let taken = |name: &str| {
        people(room)
            .iter()
            .any(|p| fold(p["name"].as_str().unwrap_or("")) == fold(name))
    };
    let Some(name) = BOT_NAMES.into_iter().find(|name| !taken(name)) else {
        return broken("every name of a bot is taken");
    };
    let mut bot = json!({
        "name": name, "bot": true, "avatar": free_portrait(people(room)), "wonder": "", "side": side(room, dice),
        "ready": true,
    });
    update(&mut bot, with);
    people_mut(room).push(bot);
    assign_packet(room, people(room).len() - 1, None);
    Ok(())
}

/// Bots and AI agents never have to press Ready.
pub fn always_ready(player: &Value) -> bool {
    truthy(&player["bot"]) || truthy(&player["agent"])
}

/// Apply new options to a waiting room, keeping the choices that still hold.
pub fn change_options(room: &mut Value, options: &Value, dice: &mut Rng) -> Result<()> {
    for (key, usual) in [("teams", json!(false)), ("variants", json!([]))] {
        if room.get(key).is_none() {
            room[key] = usual; // rooms from before these options
        }
    }
    let here = people(room).len();
    check(
        capacity(options) >= here,
        &format!("{here} players are here. Remove someone before lowering the seats."),
    )?;
    let keys = options.as_object().expect("options").keys().map(String::as_str);
    let changed: BTreeSet<&str> = keys
        .chain(["choice_count"])
        .filter(|&k| options[k] != room[k])
        .collect();
    room.as_object_mut().expect("a room").shift_remove("choice_count");
    update(room, options.clone());
    let boards = boards_of(room);
    for k in 0..here {
        let is_bot = truthy(&room["players"][k]["bot"]);
        let sides = room["sides"].clone();
        let new_side = changed.contains("sides").then(|| {
            let drawn = is_bot.then(|| dice.choice(&["A", "B"]));
            if sides == "free" {
                json!(drawn)
            } else {
                sides
            }
        });
        let p = &mut room["players"][k];
        if changed.contains("mode") || !boards.contains_key(p["wonder"].as_str().unwrap_or("")) {
            p["wonder"] = json!("");
        }
        if let Some(side) = new_side {
            p["side"] = side;
        }
        // Guests agreed to the old rules, so ask them again.
        if changed.iter().any(|k| !["title", "capacity"].contains(k)) {
            p["ready"] = json!(always_ready(p));
        }
    }
    if room["mode"] != "choice" {
        room.as_object_mut().expect("a room").shift_remove("packets");
        for p in people_mut(room) {
            p.as_object_mut().expect("a player").shift_remove("packet");
        }
    } else if ["mode", "expansions", "choice_count", "capacity"]
        .iter()
        .any(|k| changed.contains(k))
    {
        for p in people_mut(room) {
            let ready = always_ready(p);
            update(p, json!({ "wonder": "", "ready": ready }));
        }
        deal_wonders(room, dice)?;
    }
    Ok(())
}

/// Deal every person their own Wonders, so that all can choose at the same time.
///
/// With fewer than two Wonders per person, players choose one after another instead.
pub fn start_draft(room: &mut Value, dice: &mut Rng) {
    reset_draft(room, json!(format!("{:016x}", dice.bits(64))));
    let is_person = |k: &usize| !truthy(&room["players"][*k]["bot"]);
    let seats: Vec<usize> = (0..people(room).len()).filter(is_person).collect();
    let boards = boards_of(room);
    let mut names: Vec<&String> = boards.keys().collect();
    let width = (names.len() / seats.len()).min(3);
    if width > 1 {
        dice.shuffle(&mut names);
        let hand = |(seat, hand): (&usize, &[&String])| (seat.to_string(), json!(hand));
        room["hands"] = seats.iter().zip(names.chunks(width)).map(hand).collect();
    }
}

/// The seats that choose a Wonder now, or `None` without a draft. Only a draft has a `deal`.
pub fn draft_seats(room: &Value) -> Option<Vec<usize>> {
    if !truthy(&room["deal"]) {
        return None;
    }
    let left = |(_, p): &(usize, &Value)| !truthy(&p["bot"]) && !truthy(&p["wonder"]);
    let mut left: Vec<usize> = people(room).iter().enumerate().filter(left).map(|(k, _)| k).collect();
    if !truthy(&room["hands"]) {
        left.truncate(1);
    }
    Some(left)
}

/// The Wonders this seat can keep now, the same on every request.
pub fn draft_offer(room: &Value, seat: usize) -> Vec<String> {
    let named = |names: Vec<&str>| names.into_iter().map(String::from).collect();
    if truthy(&room["hands"]) {
        return named(words(&room["hands"][seat.to_string()]));
    }
    if !draft_seats(room).is_some_and(|seats| seats.contains(&seat)) {
        return vec![];
    }
    let boards = boards_of(room);
    let mut deal: Vec<&str> = boards.keys().map(String::as_str).collect();
    deal.sort_unstable();
    Rng::from_text(&format!("{}:{seat}", room["deal"].as_str().unwrap_or_default())).shuffle(&mut deal);
    deal.retain(|w| people(room).iter().all(|p| p["wonder"] != *w));
    deal.truncate(3);
    named(deal)
}

/// Take someone out of a waiting room. Without them the draft starts over.
pub(crate) fn give_up_seat(room: &mut Value, seat: usize) {
    people_mut(room).remove(seat);
    if truthy(&room["deal"]) {
        reset_draft(room, Value::Null);
    }
}

pub fn reset_draft(room: &mut Value, deal: Value) {
    update(room, json!({ "deal": deal, "hands": null, "pings": {} }));
    people_mut(room).iter_mut().for_each(|p| p["wonder"] = json!(""));
}
