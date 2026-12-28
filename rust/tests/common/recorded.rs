//! Answers that the server gave once, kept in `tests/recorded`. A test asks the same again and compares.
//!
//! When a rule or an answer changes on purpose, run the test with `BLESS=1` and look at what changed before you keep it.
#![allow(dead_code)]

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde_json::Value;
use std::cell::RefCell;
use std::fs::{read, write};
use std::io::{Read, Write};

thread_local! {
    /// The answers that `BLESS` replaces: where the old one is, and the new one.
    static NEW: RefCell<Vec<(*const Value, Value)>> = const { RefCell::new(vec![]) };
}

fn blessing() -> bool {
    std::env::var_os("BLESS").is_some()
}

/// Whether this is the recorded answer. The order of keys does not count, nor does the last bit of a fraction,
/// which depends on the computer. `recorded` must be a part of the case, or `BLESS` cannot replace it.
pub fn same(what: &str, ours: &Value, recorded: &Value) -> Result<(), String> {
    let found = compare(what, ours, recorded);
    if found.is_err() && blessing() {
        NEW.with_borrow_mut(|new| new.push((recorded, ours.clone())));
        return Ok(());
    }
    found
}

fn compare(what: &str, ours: &Value, recorded: &Value) -> Result<(), String> {
    match (ours, recorded) {
        (Value::Number(a), Value::Number(b)) if close(a.as_f64(), b.as_f64()) => Ok(()),
        (Value::Object(a), Value::Object(b)) => {
            if let Some(key) = a.keys().find(|key| !b.contains_key(*key)) {
                return Err(format!("{what}: {key} is new"));
            }
            b.iter().try_for_each(|(key, value)| match a.get(key) {
                Some(ours) => compare(&format!("{what} {key}"), ours, value),
                None => Err(format!("{what}: {key} is gone, it was {value}")),
            })
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            let mut pairs = a.iter().zip(b).enumerate();
            pairs.try_for_each(|(k, (a, b))| compare(&format!("{what} {k}"), a, b))
        }
        _ if ours == recorded => Ok(()),
        _ => Err(format!("{what}:\n  now       {ours}\n  recorded  {recorded}")),
    }
}

fn close(a: Option<f64>, b: Option<f64>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return false };
    a == b || a.fract() != 0.0 && (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
}

fn replace(at: &mut Value, new: &mut Vec<(*const Value, Value)>) {
    let place: *const Value = at;
    if let Some(k) = new.iter().position(|(old, _)| *old == place) {
        *at = new.swap_remove(k).1;
        return;
    }
    match at {
        Value::Object(all) => all.values_mut().for_each(|v| replace(v, new)),
        Value::Array(all) => all.iter_mut().for_each(|v| replace(v, new)),
        _ => {}
    }
}

/// Check every case of a recording, several at once.
pub fn each(name: &str, check: impl Fn(&Value) -> Result<(), String> + Sync) {
    let path = format!("{}/tests/recorded/{name}.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
    let mut text = String::new();
    let file = read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    GzDecoder::new(&file[..])
        .read_to_string(&mut text)
        .expect("a packed text");
    let mut cases: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).expect("JSON")).collect();
    assert!(!cases.is_empty());
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let size = cases.len().div_ceil(cores);
    let check = &check;
    let failed: Vec<String> = std::thread::scope(|scope| {
        let part = |cases: &mut [Value]| -> Vec<String> {
            let one = |case: &mut Value| {
                let found = check(case);
                let mut new = NEW.take();
                replace(case, &mut new);
                assert!(
                    new.is_empty(),
                    "an answer without a place in the recording: {:?}",
                    new[0].1
                );
                found.err()
            };
            cases.iter_mut().filter_map(one).collect()
        };
        let parts: Vec<_> = cases
            .chunks_mut(size)
            .map(|cases| scope.spawn(move || part(cases)))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("no crash"))
            .collect()
    });
    let shown = failed[..failed.len().min(6)].join("\n\n");
    assert!(
        failed.is_empty(),
        "{} of {} cases differ\n{shown}",
        failed.len(),
        cases.len()
    );
    if blessing() {
        let mut out = GzEncoder::new(vec![], Compression::best());
        cases.iter().for_each(|case| writeln!(out, "{case}").unwrap());
        write(path, out.finish().unwrap()).unwrap();
    }
}
