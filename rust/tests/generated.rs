//! The files that programs in `examples/` write from the card files must be up to date.
#![allow(clippy::duplicate_mod)] // both use `examples/shared`

#[allow(dead_code)]
#[path = "../examples/card_data.rs"]
mod card_data;
#[allow(dead_code)]
#[path = "../examples/card_tables.rs"]
mod card_tables;

fn check(path: &str, wanted: &str, program: &str) {
    let path = format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"));
    let found = std::fs::read_to_string(&path).expect("a file of this repository");
    assert!(
        found == wanted,
        "{path} is old. Run cargo run --release --example {program}"
    );
}

#[test]
fn tables_are_current() {
    check("training/src/cards.h", &card_tables::tables(), "card_tables");
}

#[test]
fn card_data_is_current() {
    for (name, text) in card_data::files() {
        check(&format!("web/js/{name}"), &text, "card_data");
    }
}
