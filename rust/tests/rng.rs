//! The same numbers as Python, asked from Python itself.

use serde_json::Value;
use seven_wonders::rng::Rng;

mod common;

#[test]
fn draws_what_python_draws() {
    let cases = common::python("python_random.py").as_array().unwrap().clone();
    assert!(cases.len() > 50);
    for case in cases {
        let seed = &case["seed"];
        let mut rng = match seed {
            Value::String(text) => Rng::from_text(text),
            Value::Object(_) => Rng::new(seed["whole"].as_str().unwrap().parse::<u128>().unwrap()),
            _ => Rng::from_fraction(seed.as_f64().unwrap()),
        };
        let same = |name: &str, found: Value| assert_eq!(case[name], found, "{name} with seed {seed}");
        same("fractions", (0..3).map(|_| rng.fraction()).collect());
        same(
            "bits",
            [1, 7, 31, 32, 33, 53, 64].iter().map(|&k| rng.bits(k)).collect(),
        );
        same(
            "below",
            [1, 2, 3, 7, 49, 1 << 31].iter().map(|&n| rng.below(n)).collect(),
        );
        let mut deck: Vec<usize> = (0..52).collect();
        rng.shuffle(&mut deck);
        same("deck", deck.into());
        for sample in case["samples"].as_array().unwrap() {
            let (n, k) = (
                sample[0].as_u64().unwrap() as usize,
                sample[1].as_u64().unwrap() as usize,
            );
            let all: Vec<usize> = (0..n).collect();
            assert_eq!(
                sample[2],
                Value::from(rng.sample(&all, k)),
                "{k} of {n} with seed {seed}"
            );
        }
        same("choice", (*rng.choice(&(0..17).collect::<Vec<usize>>())).into());
        same("later", (0..700).map(|_| rng.fraction()).last().unwrap().into());
    }
}
