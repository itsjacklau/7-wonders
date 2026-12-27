//! A folder with a database, for the tests that change one.
#![allow(dead_code)]

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::PathBuf;

pub fn rows(db: &Connection, sql: &str) -> Value {
    let mut asked = db.prepare(sql).unwrap();
    let columns = asked.column_count();
    let cell = |v: ValueRef| match v {
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(x) => json!(x),
        ValueRef::Text(s) => json!(std::str::from_utf8(s).unwrap()),
        _ => Value::Null,
    };
    let row = |r: &rusqlite::Row| Ok((0..columns).map(|k| cell(r.get_ref(k).unwrap())).collect::<Value>());
    asked.query_map([], row).unwrap().map(|r| r.unwrap()).collect()
}

/// An own folder for one comparison, which goes away with it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("seven-wonders-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn save(&self, file: &Value) {
        if let Some(file) = file.as_str() {
            std::fs::write(self.file(), STANDARD.decode(file).unwrap()).unwrap();
        }
    }

    pub fn file(&self) -> PathBuf {
        self.0.join("accounts.sqlite")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
