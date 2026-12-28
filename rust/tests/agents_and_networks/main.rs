//! AI agents that play through web requests or MCP, the networks that people send, and the board that rates them.

#[path = "../common/mod.rs"]
mod common;

mod accounts;
mod agents;
mod arena;
mod champion;
mod matches;
mod player;

use common::site::Family;
use serde_json::{json, Value};

/// What an agent gets from `/agent/...`. It waits for its turn only when `q` says so. A refusal is in `error`.
fn ask(family: &Family, action: &str, mut q: Value) -> Value {
    if q.get("wait").is_none() {
        q["wait"] = json!(0);
    }
    let reply = family.request("POST", &format!("/agent/{action}"), &[], q.to_string().as_bytes());
    assert!([200, 400].contains(&reply.status), "{action}: {}", reply.text());
    let answer = reply.json();
    assert_eq!(reply.status == 400, answer.get("error").is_some(), "{answer}");
    answer
}

/// Send one numbered choice for the turn in `state`.
fn choose(family: &Family, key: &Value, state: &Value, choice: usize) -> Value {
    ask(
        family,
        "move",
        json!({ "key": key, "turn": state["turn"], "choice": choice }),
    )
}

/// Another server with the same accounts and saves, as after a restart, and the cookie of someone there.
fn restarted(family: &Family, cookie: &str) -> (Family, String) {
    let later = Family::with(|config| config.data = family.folder.0.clone());
    // The name of a cookie has the port of its server in it.
    let cookie = cookie.replacen(&family.port.to_string(), &later.port.to_string(), 1);
    (later, cookie)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap_or_else(|| panic!("not a list: {value}"))
}

/// The refusal in an answer, or nothing.
fn error(answer: &Value) -> &str {
    answer["error"].as_str().unwrap_or_default()
}

#[track_caller]
fn refused(answer: &Value, why: &str) {
    assert!(error(answer).contains(why), "{why:?} is not in {answer}");
}
