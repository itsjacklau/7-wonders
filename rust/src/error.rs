//! Why a request was not done.

/// `Refused` has words for the person who asked. `Broken` is for the log, and they only read that it did not work.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Refused(String),
    Broken(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (Error::Refused(why) | Error::Broken(why)) = self;
        f.write_str(why)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub fn refuse<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Refused(message.into()))
}

pub fn check(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        refuse(message)
    }
}

/// For a page that is behind, or a request that no page of ours sends.
pub fn allow(ok: bool) -> Result<()> {
    check(
        ok,
        "That did not work, because something changed. Look again and choose.",
    )
}

pub fn broken<T>(what: impl std::fmt::Display) -> Result<T> {
    Err(Error::Broken(what.to_string()))
}

macro_rules! broken_from {
    ($($kind:ty),*) => {
        $(impl From<$kind> for Error {
            fn from(e: $kind) -> Self {
                Error::Broken(e.to_string())
            }
        })*
    };
}
broken_from!(std::io::Error, serde_json::Error, rusqlite::Error, String);
