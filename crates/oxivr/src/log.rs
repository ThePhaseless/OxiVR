//! The log file `%LOCALAPPDATA%\OxiVR\logs\<exe name>-<pid>.log`, and the log callback of the game.

use std::ffi::{CString, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use oxivr_core::abi::{LOG_DEBUG, LOG_ERROR, LOG_INFO, LogCallback};

/// The callback of the game with the thread that calls it. Many lines are written while a lock is
/// held, and the callback may call LibOVR, so it never runs on the thread that writes.
pub struct GameLog {
    lines: Sender<(i32, CString)>,
    thread: JoinHandle<()>,
}

/// Locked only for a moment and below every other lock.
static GAME: Mutex<Option<GameLog>> = Mutex::new(None);

fn game() -> MutexGuard<'static, Option<GameLog>> {
    // The panic hook writes too, so a poisoned lock must not panic.
    GAME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From here on `write` also gives each line to the game.
pub fn start_callback(callback: LogCallback, user_data: usize) {
    let (lines, queue) = channel::<(i32, CString)>();
    let thread = thread::Builder::new().spawn(move || {
        for (level, text) in queue {
            // SAFETY: the game promises that its callback works until `ovr_Shutdown` returns.
            unsafe { callback(user_data, level, text.as_ptr()) };
        }
    });
    match thread {
        Ok(thread) => *game() = Some(GameLog { lines, thread }),
        Err(error) => write_file(
            LOG_ERROR,
            &format!("no thread for the log callback: {error}"),
        ),
    }
}

/// Later lines no longer reach the callback. The caller must `finish` it.
pub fn take_callback() -> Option<GameLog> {
    game().take()
}

impl GameLog {
    /// Returns when the callback has got every line. Call it without any lock, because the callback
    /// may wait for one.
    pub fn finish(self) {
        drop(self.lines);
        // The callback itself may end the library, and a thread cannot wait for itself.
        if self.thread.thread().id() != thread::current().id() {
            let _ = self.thread.join();
        }
    }
}

/// Writes one line with one of the `LOG_` levels to the file and to the callback of the game.
pub fn write(level: i32, text: &str) {
    write_file(level, text);
    if let Some(game) = &*game() {
        let text = CString::new(text.replace(['\0', '\n'], " ")).unwrap_or_default();
        let _ = game.lines.send((level, text));
    }
}

/// Writes one line to the file only. The first call opens the file. A log that cannot be written is
/// ignored, because it must never make a game's call fail.
pub fn write_file(level: i32, text: &str) {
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
        thread::current().id(),
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char};
    use std::sync::Arc;
    use std::sync::mpsc::Receiver;
    use std::thread::ThreadId;
    use std::time::Duration;

    use super::*;

    /// Lines of other tests in this process have another start.
    const MARK: &str = "callback test: ";

    struct Heard {
        lines: Mutex<Vec<(ThreadId, i32, String)>>,
        noted: Sender<()>,
    }

    impl Heard {
        fn new() -> (Arc<Self>, Receiver<()>) {
            let (noted, wait) = channel();
            let lines = Mutex::default();
            (Arc::new(Self { lines, noted }), wait)
        }

        /// The text behind `MARK`.
        unsafe fn note(user_data: usize, level: i32, text: *const c_char) -> Option<String> {
            let heard = unsafe { &*(user_data as *const Self) };
            let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap();
            let text = text.strip_prefix(MARK)?.to_owned();
            let line = (thread::current().id(), level, text.clone());
            heard.lines.lock().unwrap().push(line);
            let _ = heard.noted.send(());
            Some(text)
        }

        fn texts(&self) -> Vec<(i32, String)> {
            let lines = self.lines.lock().unwrap();
            lines.iter().map(|line| (line.1, line.2.clone())).collect()
        }
    }

    unsafe extern "C" fn slow(user_data: usize, level: i32, text: *const c_char) {
        thread::sleep(Duration::from_millis(5));
        unsafe { Heard::note(user_data, level, text) };
    }

    unsafe extern "C" fn ends_itself(user_data: usize, level: i32, text: *const c_char) {
        if unsafe { Heard::note(user_data, level, text) }.as_deref() == Some("end") {
            take_callback().unwrap().finish();
            unsafe { Heard::note(user_data, level, c"callback test: ended".as_ptr()) };
        }
    }

    /// One test, because the process has one callback.
    #[test]
    fn callback_of_the_game() {
        let say = |level, text: &str| write(level, &format!("{MARK}{text}"));

        let (heard, _wait) = Heard::new();
        start_callback(slow, Arc::as_ptr(&heard) as usize);
        for i in 0..10 {
            say(i % 3, &i.to_string());
        }
        write_file(LOG_ERROR, &format!("{MARK}only for the file"));
        say(LOG_ERROR, "a\0b\nc");
        take_callback().unwrap().finish();
        // `finish` has waited for all of them, and nothing comes later.
        let mut expected: Vec<_> = (0..10).map(|i| (i % 3, i.to_string())).collect();
        expected.push((LOG_ERROR, "a b c".to_owned()));
        assert_eq!(heard.texts(), expected);
        say(LOG_ERROR, "too late");
        assert!(take_callback().is_none());
        assert_eq!(heard.texts(), expected);
        let lines = heard.lines.lock().unwrap();
        assert_ne!(lines[0].0, thread::current().id());
        assert!(lines.iter().all(|line| line.0 == lines[0].0));

        let (heard, wait) = Heard::new();
        // Never freed, because nobody waits for this thread.
        start_callback(ends_itself, Arc::into_raw(heard.clone()) as usize);
        say(LOG_INFO, "end");
        for _ in 0..2 {
            wait.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        let expected = ["end", "ended"].map(|text| (LOG_INFO, text.to_owned()));
        assert_eq!(heard.texts(), expected);
    }
}
