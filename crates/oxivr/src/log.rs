//! The log file: `%LOCALAPPDATA%\OxiVR\logs\<exe name>-<pid>.log`.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use oxivr_core::abi::{LOG_DEBUG, LOG_ERROR, LOG_INFO};

/// Writes one line with one of the `LOG_` levels. The first call opens the file. A log that cannot be
/// written is ignored, because it must never make a game's call fail.
pub fn write(level: i32, text: &str) {
    static FILE: OnceLock<Option<File>> = OnceLock::new();
    if let Some(mut file) = FILE.get_or_init(open).as_ref() {
        // One write call per line, so lines of several threads do not mix.
        let _ = file.write_all(line(level, text).as_bytes());
    }
}

/// Logs a message one time per process. Takes a level and `format!` arguments.
#[macro_export]
macro_rules! once {
    ($level:expr, $($text:tt)+) => {{
        static ONCE: ::std::sync::Once = ::std::sync::Once::new();
        ONCE.call_once(|| $crate::log::write($level, &::std::format!($($text)+)));
    }};
}

fn open() -> Option<File> {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"OxiVR\logs");
    std::fs::create_dir_all(&folder).ok()?;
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
        std::thread::current().id(),
    )
}
