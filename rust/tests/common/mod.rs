pub mod folder;

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// Give every line that a Python script in this folder prints to `take`, as soon as it is there.
#[allow(dead_code)]
pub fn each_line(script: &str, args: &[String], mut take: impl FnMut(Value)) {
    let program = std::env::var("PYTHON").unwrap_or("python3".into());
    let path = format!("{}/tests/{script}", env!("CARGO_MANIFEST_DIR"));
    let mut run = Command::new(program)
        .arg("-S")
        .arg(path)
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .expect("Python runs");
    for line in BufReader::new(run.stdout.take().expect("a pipe")).lines() {
        take(serde_json::from_str(&line.expect("text")).expect("JSON"));
    }
    assert!(run.wait().expect("an end").success(), "{script} {args:?} failed");
}

#[allow(dead_code)]
pub fn lines(script: &str, args: &[String]) -> Vec<Value> {
    let mut all = vec![];
    each_line(script, args, |line| all.push(line));
    all
}

#[allow(dead_code)]
pub fn python(script: &str) -> Value {
    lines(script, &[]).remove(0)
}

/// Where two JSON values first differ. The order of keys does not count.
#[allow(dead_code)]
pub fn same(what: &str, ours: &Value, python: &Value) -> Result<(), String> {
    if ours == python {
        return Ok(());
    }
    match (ours, python) {
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => Ok(()), // Python writes 4.0 as 4 here and there
        (Value::Object(a), Value::Object(b)) => {
            if let Some(key) = a.keys().find(|key| !b.contains_key(*key)) {
                return Err(format!("{what}: Python has no {key}"));
            }
            b.iter().try_for_each(|(key, value)| match a.get(key) {
                Some(ours) => same(&format!("{what} {key}"), ours, value),
                None => Err(format!("{what}: ours has no {key}, Python {value}")),
            })
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .enumerate()
            .try_for_each(|(k, (a, b))| same(&format!("{what} {k}"), a, b)),
        _ => Err(format!("{what}:\n  ours   {ours}\n  Python {python}")),
    }
}

/// Compare every game that a Python script plays, in several parts at once. `GAMES` and `FIRST` pick others.
#[allow(dead_code)]
pub fn compare(script: &str, usual: usize, check: impl Fn(&Value) -> Result<(), String> + Sync) {
    let number = |name: &str, usual: usize| std::env::var(name).map_or(usual, |n| n.parse().expect("a number"));
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let (first, games, parts) = (number("FIRST", 0), number("GAMES", usual), cores);
    let failed: Vec<String> = std::thread::scope(|scope| {
        let part = |k: usize| {
            let size = games.div_ceil(parts);
            let args = [first + k * size, size].map(|n| n.to_string());
            let mut failed = vec![];
            each_line(script, &args, |game| failed.extend(check(&game).err()));
            failed
        };
        let all: Vec<_> = (0..parts).map(|k| scope.spawn(move || part(k))).collect();
        all.into_iter()
            .flat_map(|part| part.join().expect("no crash"))
            .collect()
    });
    assert!(
        failed.is_empty(),
        "{} of {games} games differ\n{}",
        failed.len(),
        failed[..failed.len().min(6)].join("\n\n")
    );
}
