//! The log file of this process, `%LOCALAPPDATA%\OxiVR\logs\<exe name>-<pid>.log`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::abi::{LOG_DEBUG, LOG_ERROR, LOG_INFO};

static FILE: OnceLock<Option<File>> = OnceLock::new();

/// The folder of all log files. It may not exist yet.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"OxiVR\logs"))
}

/// Empties the file with this name in the log folder and takes it for every line of this process.
/// Call it before the first line, because later the file is already chosen.
pub fn use_file(name: &str) {
    FILE.get_or_init(|| {
        let folder = folder()?;
        fs::create_dir_all(&folder).ok()?;
        File::create(folder.join(name)).ok()
    });
}

/// Writes one line with one of the `LOG_` levels. The first call opens the file. A log that cannot
/// be written is ignored, because it must never make a game's call fail.
pub fn write_file(level: i32, text: &str) {
    if let Some(mut file) = FILE.get_or_init(open).as_ref() {
        // One write call per line, so lines of several threads do not mix.
        let _ = file.write_all(line(level, text).as_bytes());
    }
}

fn open() -> Option<File> {
    let folder = folder()?;
    fs::create_dir_all(&folder).ok()?;
    let mut name = OsString::from(std::env::current_exe().ok()?.file_stem()?);
    name.push(format!("-{}.log", std::process::id()));
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(name))
        .ok()
}

fn line(level: i32, text: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs();
    let level = match level {
        LOG_DEBUG => "debug".to_owned(),
        LOG_INFO => "info".to_owned(),
        LOG_ERROR => "error".to_owned(),
        other => format!("level {other}"),
    };
    format!(
        "{:02}:{:02}:{:02}.{:03} UTC {:?} {level}: {text}\n",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        now.subsec_millis(),
        thread::current().id(),
    )
}
