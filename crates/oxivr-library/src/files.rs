//! Our own files in `%LOCALAPPDATA%\OxiVR`, and what the window shows of the logs.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use oxivr_core::log::DEBUG_LOG;
use serde_json::{Map, Value, json};

use crate::games::Game;
use crate::runtimes::is_same;

/// The log of `--sync`, written anew by each run.
pub const SYNC_LOG: &str = "oxivr-sync.log";

/// Beside `SYNC_LOG`: the one log of all questions about the headset.
pub const HEADSET_LOG: &str = "oxivr-headset.log";

const KNOWN_FILE: &str = "games.json";
const PLAYER_FILE: &str = "player.json";

/// What we remember of a game for the time when its disk is away.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub key: String,
    /// The found name, never the one that the player gave.
    pub name: String,
    pub library: Option<String>,
    pub wide_cover: Option<PathBuf>,
    pub square_cover: Option<PathBuf>,
}

impl From<&Game> for Known {
    fn from(game: &Game) -> Self {
        Self {
            key: game.key.clone(),
            name: game.found_name.clone(),
            library: game.library.clone(),
            wide_cover: game.wide_cover.clone(),
            square_cover: game.square_cover.clone(),
        }
    }
}

impl Known {
    /// Reads `games.json`. It is only a cache, so the caller can log an error and go on without it.
    pub fn load(folder: &Path) -> Result<Vec<Self>, String> {
        let known = |entry: &Value| {
            let optional = |name| entry.get(name).and_then(Value::as_str);
            Some(Self {
                key: text(entry, "key")?,
                name: text(entry, "name")?,
                library: optional("library").map(Into::into),
                wide_cover: optional("wide_cover").map(Into::into),
                square_cover: optional("square_cover").map(Into::into),
            })
        };
        load(folder, KNOWN_FILE, |file| list(file, "games", known))
    }

    /// Only `--sync` calls this.
    pub fn save(folder: &Path, games: &[Self]) -> io::Result<()> {
        let games: Vec<Value> = games
            .iter()
            .map(|game| {
                json!({
                    "key": game.key,
                    "name": game.name,
                    "library": game.library,
                    "wide_cover": game.wide_cover.as_deref().map(Path::to_string_lossy),
                    "square_cover": game.square_cover.as_deref().map(Path::to_string_lossy),
                })
            })
            .collect();
        save(folder, KNOWN_FILE, &json!({ "games": games }))
    }
}

/// An exe that the player added.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub key: String,
    pub path: String,
}

/// What only the player can tell us.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// The player's names by the key of the game.
    pub names: BTreeMap<String, String>,
    pub added: Vec<Added>,
    /// The manifest of the OpenXR runtime for all games. `None`: the one that Windows uses.
    pub runtime: Option<PathBuf>,
    /// The runtimes of single games by their key, for those that differ from `runtime`.
    pub runtimes: BTreeMap<String, Option<PathBuf>>,
    /// The player has answered the offer to move from Revive.
    pub move_settled: bool,
    /// The debug mode for all games.
    pub debug: bool,
}

impl Player {
    /// Reads `player.json`. A missing file is empty data. An error must reach the player, because
    /// going on as if the file were empty would drop the added games.
    pub fn load(folder: &Path) -> Result<Self, String> {
        load(folder, PLAYER_FILE, |file| {
            let names = match file.get("names") {
                None => BTreeMap::new(),
                Some(names) => names
                    .as_object()?
                    .iter()
                    .map(|(key, name)| Some((key.clone(), name.as_str()?.to_owned())))
                    .collect::<Option<_>>()?,
            };
            let added = list(file, "added", |entry| {
                Some(Added {
                    key: text(entry, "key")?,
                    path: text(entry, "path")?,
                })
            })?;
            let runtime = match file.get("runtime") {
                None => None,
                Some(runtime) => path_or_null(runtime)?,
            };
            let runtimes = match file.get("runtimes") {
                None => BTreeMap::new(),
                Some(runtimes) => runtimes
                    .as_object()?
                    .iter()
                    .map(|(key, runtime)| Some((key.clone(), path_or_null(runtime)?)))
                    .collect::<Option<_>>()?,
            };
            let move_settled = match file.get("move_settled") {
                None => false,
                Some(settled) => settled.as_bool()?,
            };
            let debug = match file.get("debug") {
                None => false,
                Some(debug) => debug.as_bool()?,
            };
            Some(Self {
                names,
                added,
                runtime,
                runtimes,
                move_settled,
                debug,
            })
        })
    }

    /// Only the window calls this, and after a failed `load` only behind `set_aside`.
    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let added: Vec<Value> = self
            .added
            .iter()
            .map(|added| json!({ "key": added.key, "path": added.path }))
            .collect();
        let text =
            |file: &Option<PathBuf>| -> Value { file.as_deref().map(Path::to_string_lossy).into() };
        let runtimes: Map<String, Value> = self
            .runtimes
            .iter()
            .map(|(key, file)| (key.clone(), text(file)))
            .collect();
        let file = json!({
            "names": self.names,
            "added": added,
            "runtime": text(&self.runtime),
            "runtimes": runtimes,
            "move_settled": self.move_settled,
            "debug": self.debug,
        });
        save(folder, PLAYER_FILE, &file)
    }

    /// The runtime of this game: its own one, else the common one. `None`: the one that Windows
    /// uses.
    pub fn used_runtime(&self, key: &str) -> Option<&Path> {
        self.runtimes.get(key).unwrap_or(&self.runtime).as_deref()
    }

    /// Sets the runtime of one game, or the common one without a `key`. A game whose runtime is the
    /// common one follows it from then on.
    pub fn choose(&mut self, key: Option<&str>, file: Option<PathBuf>) {
        let Some(key) = key else {
            self.runtime = file;
            return;
        };
        let is_common = match (&file, &self.runtime) {
            (Some(file), Some(common)) => is_same(file, common),
            (file, common) => file == common,
        };
        if is_common {
            self.runtimes.remove(key);
        } else {
            self.runtimes.insert(key.to_owned(), file);
        }
    }

    /// Keeps a file that could not be loaded as `player.broken.json`, so that nothing is lost.
    pub fn set_aside(folder: &Path) -> io::Result<()> {
        let broken = folder.join("player.broken.json");
        match fs::rename(folder.join(PLAYER_FILE), broken) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// `read` returns `None` when the content has another form than ours.
fn load<T: Default>(
    folder: &Path,
    name: &str,
    read: impl FnOnce(&Map<String, Value>) -> Option<T>,
) -> Result<T, String> {
    let path = folder.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let json =
        crate::manifest::json(&bytes).map_err(|e| format!("{} is broken: {e}", path.display()))?;
    json.as_object()
        .and_then(read)
        .ok_or_else(|| format!("{} is broken: unexpected content", path.display()))
}

fn save(folder: &Path, name: &str, file: &Value) -> io::Result<()> {
    replace(&folder.join(name), &format!("{file:#}\n"))
}

fn text(entry: &Value, name: &str) -> Option<String> {
    entry.get(name)?.as_str().map(str::to_owned)
}

/// The outer `None` means another type.
fn path_or_null(value: &Value) -> Option<Option<PathBuf>> {
    match value {
        Value::Null => Some(None),
        value => value.as_str().map(|path| Some(path.into())),
    }
}

/// A missing list is an empty one.
fn list<T>(
    file: &Map<String, Value>,
    name: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<T>> {
    match file.get(name) {
        None => Some(Vec::new()),
        Some(list) => list.as_array()?.iter().map(read).collect(),
    }
}

/// Writes the whole file or leaves the old one. Does nothing when the content is the same.
///
/// The error `ResourceBusy` means that another program has the old file open right now, so a later
/// try can work.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}.tmp", std::process::id()));
    let written = File::create(&new)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            // Otherwise a power cut could leave an empty file under the final name.
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, path).map_err(busy));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// Windows answers a rename onto an open file with one of two errors.
fn busy(error: io::Error) -> io::Error {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    match error.raw_os_error() {
        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) if cfg!(windows) => {
            io::Error::new(ErrorKind::ResourceBusy, error)
        }
        _ => error,
    }
}

/// The program that wrote `<program>-<process id>.log`.
pub fn program_of(log: &str) -> Option<&str> {
    let (program, id) = log.strip_suffix(".log")?.rsplit_once('-')?;
    let is_id = !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit());
    (is_id && !program.is_empty()).then_some(program)
}

/// How many logs of single processes stay.
const KEPT_LOGS: usize = 50;

/// The logs to delete: all of single processes but the newest, and the logs of the debug mode without
/// a log beside them. `logs` are names with their times, in any order.
pub fn old_logs(mut logs: Vec<(String, SystemTime)>) -> Vec<String> {
    let beside = |name: &str| Some(format!("{}.log", name.strip_suffix(DEBUG_LOG)?));
    let debug = logs
        .iter()
        .filter_map(|(name, _)| Some((name.clone(), beside(name)?)));
    let mut debug: Vec<_> = debug.collect();
    logs.retain(|(name, _)| program_of(name).is_some());
    logs.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
    let old = logs.split_off(logs.len().min(KEPT_LOGS));
    debug.retain(|(_, log)| program_of(log).is_some() && logs.iter().all(|kept| kept.0 != *log));
    old.into_iter()
        .map(|(name, _)| name)
        .chain(debug.into_iter().map(|(name, _)| name))
        .collect()
}

/// How much of a log is ever read. A game may write a log of any size.
const LOG_END: u64 = 64 * 1024;

/// The end of a log: whole lines, or the end of a line that is longer than that.
pub fn end_of_log(log: &Path) -> io::Result<String> {
    let mut file = File::open(log)?;
    let start = file.metadata()?.len().saturating_sub(LOG_END);
    file.seek(SeekFrom::Start(start))?;
    let mut end = Vec::new();
    // A game may write faster than we read.
    file.take(LOG_END).read_to_end(&mut end)?;
    let mut end = end.as_slice();
    if start > 0 {
        let first_line = end.iter().position(|&c| c == b'\n').map(|i| &end[i + 1..]);
        end = match first_line.filter(|rest| !rest.is_empty()) {
            Some(rest) => rest,
            None => {
                // The last bytes of a cut character.
                let cut = end.iter().take_while(|&&c| c & 0xc0 == 0x80).count();
                &end[cut..]
            }
        };
    }
    Ok(String::from_utf8_lossy(end).into_owned())
}

/// One line of a log, as the player sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    /// `HH:MM:SS` in local time.
    pub time: String,
    pub text: String,
    pub is_error: bool,
}

/// How many lines of the logs the window shows.
const SHOWN_LINES: usize = 200;

/// The last lines of all these logs in one order. `start` is the second of the UTC day when the
/// start began, `zone` the minutes to add for local time.
pub fn log_lines(logs: &[String], start: u32, zone: i32) -> Vec<LogLine> {
    const DAY: i64 = 86_400_000;
    let start = i64::from(start) * 1000;
    let mut lines = Vec::new();
    for log in logs {
        // A line in another form belongs to the message before it.
        let (mut time, mut is_error) = (start, false);
        for line in log.lines() {
            let text = match entry(line) {
                Some((of_line, level, text)) => {
                    (time, is_error) = (of_line, level == "error");
                    text
                }
                None => line,
            };
            // The logs have no date, so a time counts as the one nearest to the start: at most
            // half a day before or after it. That gives the order over midnight.
            let since_start = (time - start + DAY / 2).rem_euclid(DAY) - DAY / 2;
            lines.push((since_start, time, text, is_error));
        }
    }
    lines.sort_by_key(|(since_start, ..)| *since_start);
    let skipped = lines.len().saturating_sub(SHOWN_LINES);
    let shown = lines.into_iter().skip(skipped);
    shown
        .map(|(_, time, text, is_error)| {
            let local = (time + i64::from(zone) * 60_000).rem_euclid(DAY) / 1000;
            LogLine {
                time: format!(
                    "{:02}:{:02}:{:02}",
                    local / 3600,
                    local / 60 % 60,
                    local % 60
                ),
                text: text.to_owned(),
                is_error,
            }
        })
        .collect()
}

/// The time in milliseconds, the level and the text of a line that `oxivr_core::log` wrote.
fn entry(line: &str) -> Option<(i64, &str, &str)> {
    let (time, rest) = line.split_once(" UTC ThreadId(")?;
    let (level, text) = rest.split_once(") ")?.1.split_once(": ")?;
    let mut parts = time.split([':', '.']).map(|part| part.parse::<u32>().ok());
    let mut part = |limit| parts.next()?.filter(|part| *part < limit).map(i64::from);
    let time = ((part(24)? * 60 + part(60)?) * 60 + part(60)?) * 1000 + part(1000)?;
    Some((time, level, text))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::temp::Temp;

    #[test]
    fn known_games_come_back() {
        let folder = Temp::new("known");
        assert_eq!(Known::load(&folder), Ok(vec![]));
        let games = [
            Known {
                key: "oxivr.game.a".to_owned(),
                name: "Żółw 测试".to_owned(),
                library: Some("id".to_owned()),
                wide_cover: Some("wide.png".into()),
                square_cover: None,
            },
            Known {
                key: "oxivr.added.b".to_owned(),
                name: "B".to_owned(),
                library: None,
                wide_cover: None,
                square_cover: Some("square.jpg".into()),
            },
        ];
        Known::save(&folder, &games).unwrap();
        assert_eq!(Known::load(&folder).unwrap(), games);

        for text in ["", "[]", r#"{"games":1}"#, r#"{"games":[{"key":"a"}]}"#] {
            folder.write(KNOWN_FILE, text);
            assert!(Known::load(&folder).is_err(), "{text}");
        }
    }

    #[test]
    fn player_data_comes_back() {
        let folder = Temp::new("player");
        assert_eq!(Player::load(&folder), Ok(Player::default()));
        let player = Player {
            names: BTreeMap::from([("oxivr.game.a".to_owned(), "Моя игра".to_owned())]),
            added: vec![Added {
                key: "oxivr.added.b".to_owned(),
                path: r"D:\gry ż\b.exe".to_owned(),
            }],
            runtime: Some(r"C:\ż\a.json".into()),
            runtimes: BTreeMap::from([
                ("oxivr.added.b".to_owned(), None),
                ("oxivr.game.a".to_owned(), Some("b.json".into())),
            ]),
            move_settled: true,
            debug: true,
        };
        player.save(&folder).unwrap();
        assert_eq!(Player::load(&folder), Ok(player));
        for text in ["\u{feff}{}", r#"{"names":{},"added":[],"runtime":null}"#] {
            folder.write(PLAYER_FILE, text);
            assert_eq!(Player::load(&folder), Ok(Player::default()));
        }
    }

    #[test]
    fn chosen_runtimes() {
        let mut player = Player::default();
        let used = |player: &Player, key: &str| player.used_runtime(key).map(Path::to_owned);
        let [a, b] = ["C:/a.json", "C:/b.json"].map(|file| Some(PathBuf::from(file)));

        assert_eq!(used(&player, "x"), None);
        player.choose(None, a.clone());
        player.choose(Some("x"), b.clone());
        assert_eq!(used(&player, "x"), b);
        assert_eq!(used(&player, "y"), a);

        // Windows' default is a choice of its own while the common one is another.
        player.choose(Some("x"), None);
        assert_eq!(used(&player, "x"), None);
        assert_eq!(player.runtimes.len(), 1);

        // The common one is no choice of its own, in any spelling.
        player.choose(Some("x"), Some("c:/A.json".into()));
        assert_eq!(player.runtimes, BTreeMap::new());
        player.choose(None, None);
        assert_eq!(used(&player, "x"), None);
        player.choose(Some("x"), b);
        player.choose(Some("x"), None);
        assert_eq!(player, Player::default());
    }

    #[test]
    fn broken_player_data_is_kept() {
        let folder = Temp::new("broken-player");
        Player::set_aside(&folder).unwrap();
        for text in [
            "",
            "null",
            r#"{"names":[]}"#,
            r#"{"names":{"a":1}}"#,
            r#"{"added":[{"key":"a"}]}"#,
            r#"{"runtime":1}"#,
            r#"{"runtimes":[]}"#,
            r#"{"runtimes":{"a":1}}"#,
            r#"{"move_settled":1}"#,
            r#"{"debug":1}"#,
            r#"{"names":{"a":"b"#,
        ] {
            folder.write(PLAYER_FILE, text);
            assert!(Player::load(&folder).is_err(), "{text}");
            Player::set_aside(&folder).unwrap();
            assert_eq!(Player::load(&folder), Ok(Player::default()));
            let kept = fs::read_to_string(folder.join("player.broken.json"));
            assert_eq!(kept.unwrap(), text);
        }
    }

    #[test]
    fn replaces_a_file() {
        let folder = Temp::new("replace");
        let path = folder.join("new folder").join("a.json");
        for text in ["one", "ż", ""] {
            replace(&path, text).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        replace(&path, "").unwrap();
        let time = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(time(&path), old, "the same content is not written again");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);

        // A folder with content cannot be replaced, and no half of the work stays.
        folder.write("taken/file", "");
        assert!(replace(&folder.join("taken"), "text").is_err());
        assert_eq!(fs::read_dir(&*folder).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn an_open_file_is_busy() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = Temp::new("busy");
        let path = folder.write("a.json", "old");
        let open = File::options().read(true).share_mode(0).open(&path);
        let error = replace(&path, "new").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ResourceBusy, "{error}");
        drop(open.unwrap());
        replace(&path, "new").unwrap();
    }

    #[test]
    fn logs_of_single_processes() {
        assert_eq!(program_of("my-game-22.log"), Some("my-game"));
        for name in [
            SYNC_LOG,
            HEADSET_LOG,
            "a.log",
            "a-.log",
            "-1.log",
            "a-1.txt",
            "a-1.debug.log",
        ] {
            assert_eq!(program_of(name), None, "{name}");
        }
    }

    #[test]
    fn old_logs_go() {
        let at = |second| SystemTime::UNIX_EPOCH + Duration::from_secs(second);
        // The higher the id, the newer the log.
        let games = |ids: std::ops::Range<u64>| -> Vec<_> {
            ids.map(|id| (format!("game-{id}.log"), at(id))).collect()
        };
        assert_eq!(old_logs(vec![]), Vec::<String>::new());
        assert_eq!(old_logs(games(1..51)), Vec::<String>::new());

        let mut logs = games(1..53);
        logs.rotate_left(20);
        for name in [SYNC_LOG, HEADSET_LOG, "game.log", "game-x.log", "notes.txt"] {
            logs.push((name.to_owned(), at(0)));
        }
        // Those of the debug mode go with the log beside them, and do not count.
        for name in ["game-1", "game-2", "game-3", "game-52", "game-99", "notes"] {
            logs.push((format!("{name}.debug.log"), at(99)));
        }
        assert_eq!(
            old_logs(logs),
            [
                "game-2.log",
                "game-1.log",
                "game-1.debug.log",
                "game-2.debug.log",
                "game-99.debug.log",
            ]
        );
    }

    #[test]
    fn only_the_end_of_a_log_is_read() {
        let folder = Temp::new("end-of-log");
        let end = |text: &str| end_of_log(&folder.write("a.log", text)).unwrap();
        assert_eq!(end(""), "");
        assert_eq!(end("cut\nż\n"), "cut\nż\n");

        let line = "żółw, line of a long log\n";
        let long = end(&line.repeat(200_000));
        assert!(long.len() <= LOG_END as usize && long.len() > LOG_END as usize - line.len());
        assert!(long.lines().all(|other| other == line.trim_end()));

        // One line that is longer than all we read, cut inside of a character.
        for last in ["", "\n", "x", "x\n"] {
            let long = end(&("first\n".to_owned() + &"ż".repeat(100_000) + last));
            assert!(long.starts_with('ż') && long.ends_with(last), "{last:?}");
            assert!(long.len() > LOG_END as usize - 2);
        }
        assert!(end_of_log(&folder.join("missing.log")).is_err());
    }

    fn lines(logs: &[&str], start: u32, zone: i32) -> Vec<(String, String, bool)> {
        let logs: Vec<String> = logs.iter().map(|log| log.to_string()).collect();
        let lines = log_lines(&logs, start, zone).into_iter();
        lines.map(|l| (l.time, l.text, l.is_error)).collect()
    }

    fn line(time: &str, text: &str, is_error: bool) -> (String, String, bool) {
        (time.to_owned(), text.to_owned(), is_error)
    }

    #[test]
    fn lines_of_two_logs() {
        let game = "10:00:01.100 UTC ThreadId(1) info: a: b) c: d\n\
                    10:00:01.300 UTC ThreadId(12) error: first\nsecond ż\n\
                    10:00:03.000 UTC ThreadId(1) level 7: e\n";
        let launcher = "cut\n10:00:01.200 UTC ThreadId(1) debug: f\r\n\
                        25:00:00.000 UTC ThreadId(1) info: g\n\
                        10:00:02.000 UTC ThreadId(1) info: exit code (0) error: none";
        assert_eq!(
            lines(&[game, launcher], 36_000, 0),
            [
                line("10:00:00", "cut", false),
                line("10:00:01", "a: b) c: d", false),
                line("10:00:01", "f", false),
                line("10:00:01", "25:00:00.000 UTC ThreadId(1) info: g", false),
                line("10:00:01", "first", true),
                line("10:00:01", "second ż", true),
                line("10:00:02", "exit code (0) error: none", false),
                line("10:00:03", "e", false),
            ]
        );
        assert_eq!(lines(&[], 0, 0), []);
    }

    #[test]
    fn lines_over_midnight_in_local_time() {
        let before = "23:59:59.900 UTC ThreadId(1) info: a\n";
        let after = "00:00:00.100 UTC ThreadId(1) info: b\n";
        for (zone, times) in [
            (0, ["23:59:59", "00:00:00"]),
            (60, ["00:59:59", "01:00:00"]),
            (-210, ["20:29:59", "20:30:00"]),
            (345, ["05:44:59", "05:45:00"]),
        ] {
            assert_eq!(
                lines(&[after, before], 86_399, zone),
                [line(times[0], "a", false), line(times[1], "b", false)]
            );
        }
    }

    #[test]
    fn lines_from_before_the_start_come_first() {
        let starter = "10:00:07.000 UTC ThreadId(1) info: old\n\
                       10:01:00.000 UTC ThreadId(1) error: why\n";
        assert_eq!(
            lines(&[starter], 36_058, 0),
            [
                line("10:00:07", "old", false),
                line("10:01:00", "why", true)
            ]
        );
        // The start was just after midnight.
        let starter = "23:59:59.000 UTC ThreadId(1) info: old\n\
                       00:00:02.000 UTC ThreadId(1) error: why\n";
        assert_eq!(
            lines(&[starter], 1, 0),
            [
                line("23:59:59", "old", false),
                line("00:00:02", "why", true)
            ]
        );

        // Another game that runs has a long log and has just written to it again.
        let other = "09:00:00.000 UTC ThreadId(1) info: other\n".repeat(SHOWN_LINES + 5)
            + "10:00:05.000 UTC ThreadId(1) info: other\n";
        let shown = lines(
            &[&other, "10:00:06.000 UTC ThreadId(1) error: why"],
            36_000,
            0,
        );
        assert_eq!(shown.len(), SHOWN_LINES);
        assert_eq!(shown.last(), Some(&line("10:00:06", "why", true)));
    }

    #[test]
    fn only_the_last_lines() {
        let log: String = (0..SHOWN_LINES + 5)
            .map(|i| format!("10:00:{:02}.000 UTC ThreadId(1) info: {i}\n", i / 10))
            .collect();
        let lines = lines(&[&log], 36_000, 0);
        assert_eq!(lines.len(), SHOWN_LINES);
        assert_eq!(lines[0].1, "5");
        assert_eq!(lines.last().unwrap().1, "204");
    }
}
