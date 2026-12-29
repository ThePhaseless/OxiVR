//! The log file of this process, `%LOCALAPPDATA%\OxiVR\logs\<exe name>-<pid>.log`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::abi::{LOG_DEBUG, LOG_ERROR, LOG_INFO};

/// The end of the name of the log that the debug mode writes beside the ordinary one.
pub const DEBUG_LOG: &str = ".debug.log";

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
    if let Some(mut file) = FILE.get_or_init(|| open(".log")).as_ref() {
        // One write call per line, so lines of several threads do not mix.
        let _ = file.write_all(line(level, text).as_bytes());
    }
}

/// Opens the log of this process whose name has this end.
pub fn open(end: &str) -> Option<File> {
    let folder = folder()?;
    fs::create_dir_all(&folder).ok()?;
    let mut name = OsString::from(std::env::current_exe().ok()?.file_stem()?);
    name.push(format!("-{}{end}", std::process::id()));
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(name))
        .ok()
}

/// One whole line, with the time and the thread of this moment.
pub fn line(level: i32, text: &str) -> String {
    let level = match level {
        LOG_DEBUG => "debug".to_owned(),
        LOG_INFO => "info".to_owned(),
        LOG_ERROR => "error".to_owned(),
        other => format!("level {other}"),
    };
    let user = std::env::var("USERPROFILE").unwrap_or_default();
    format!(
        "{} UTC {:?} {level}: {}\n",
        clock(SystemTime::now()),
        thread::current().id(),
        without_user(text, &user),
    )
}

/// The time of the day in UTC.
pub fn clock(time: SystemTime) -> String {
    let time = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = time.as_secs();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        time.subsec_millis(),
    )
}

/// The folder of the user has their name in it, and players show their logs to others.
fn without_user(text: &str, folder: &str) -> String {
    if folder.is_empty() {
        return text.to_owned();
    }
    // Games write paths with either slash. Only ASCII changes, so every letter stays in its place.
    let plain = |text: &str| text.to_ascii_lowercase().replace('/', "\\");
    let mut text = text.to_owned();
    // `{:?}` doubles the backslashes of a path.
    for folder in [plain(folder), plain(folder).replace('\\', r"\\")] {
        let mut clean = String::new();
        let mut end = 0;
        for (start, found) in plain(&text).match_indices(&folder) {
            clean += &text[end..start];
            clean += "%USERPROFILE%";
            end = start + found.len();
        }
        text = clean + &text[end..];
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_name_of_the_user_stays_out() {
        for (text, clean) in [
            ("", ""),
            (r"D:\Games\a.exe", r"D:\Games\a.exe"),
            (
                r"żółć C:\Users\Zoë\a.exe, c:\users\zoë\b.exe",
                r"żółć %USERPROFILE%\a.exe, %USERPROFILE%\b.exe",
            ),
            ("C:/Users/Zoë/AppData/a.txt", "%USERPROFILE%/AppData/a.txt"),
            (
                r#"["C:\\Users\\Zoë\\a.exe"], C:\Users\Zoë\b.exe"#,
                r#"["%USERPROFILE%\\a.exe"], %USERPROFILE%\b.exe"#,
            ),
        ] {
            assert_eq!(without_user(text, r"C:\Users\Zoë"), clean);
            assert_eq!(without_user(text, ""), text);
        }
    }

    #[test]
    fn time_of_day() {
        let at = |ms| clock(UNIX_EPOCH + Duration::from_millis(ms));
        assert_eq!(at(0), "00:00:00.000");
        assert_eq!(at(3 * 86_400_000 + 45_296_789), "12:34:56.789");
    }
}
