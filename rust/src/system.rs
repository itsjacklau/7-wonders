//! What Windows does in another way than Mac and Linux.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Make a folder that only its owner can open. On Windows the folder around it decides that.
pub fn make_folder(path: &Path) -> io::Result<()> {
    let mut folder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.recursive(true).create(path)
}

/// Whether this program may add files to a folder.
#[cfg(unix)]
pub(crate) fn writable(folder: &Path) -> bool {
    let folder = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).expect("a path");
    // SAFETY: the text ends with a zero and lives longer than the call.
    unsafe { libc::access(folder.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}
#[cfg(windows)]
pub(crate) fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!("{}.probe", std::process::id()));
    fs::write(&probe, "").is_ok() && fs::remove_file(probe).is_ok()
}

/// Changes whenever a file does.
#[cfg(unix)]
pub(crate) fn stamp(file: &Metadata) -> (u64, i64, i64, u64) {
    use std::os::unix::fs::MetadataExt;
    (file.ino(), file.mtime(), file.mtime_nsec(), file.size())
}
#[cfg(windows)]
pub(crate) fn stamp(file: &Metadata) -> (u64, i64, i64, u64) {
    use std::os::windows::fs::MetadataExt;
    (file.creation_time(), file.last_write_time() as i64, 0, file.file_size())
}

/// A program that lets others go first. `nice` goes up to 19, which only takes what nobody else needs.
#[cfg(unix)]
pub(crate) fn behind(nice: u8, program: &Path) -> Command {
    let mut command = Command::new("nice");
    command.args(["-n", &nice.to_string()]).arg(program);
    command
}
#[cfg(windows)]
pub(crate) fn behind(nice: u8, program: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    const IDLE: u32 = 0x40;
    const BELOW_NORMAL: u32 = 0x4000;
    let mut command = Command::new(program);
    command.creation_flags(if nice == 19 { IDLE } else { BELOW_NORMAL });
    command
}

/// The full path. Windows would add a prefix that other programs do not understand.
pub fn full(path: &Path) -> io::Result<PathBuf> {
    if cfg!(windows) {
        return std::path::absolute(path);
    }
    path.canonicalize()
}

/// Open an address in the browser.
pub fn open(address: &str) -> io::Result<()> {
    let opener = match std::env::consts::OS {
        "macos" => "open",
        "windows" => "explorer",
        _ => "xdg-open",
    };
    Command::new(opener).arg(address).spawn().map(|_| ())
}
