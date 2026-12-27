//! Our own files in `%LOCALAPPDATA%\OxiVR`, and the choice of the log that the window shows.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::games::Game;

/// The log of `--sync`, written anew by each run.
pub const SYNC_LOG: &str = "oxivr-sync.log";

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
            Some(Self { names, added })
        })
    }

    /// Only the window calls this, and after a failed `load` only behind `set_aside`.
    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let added: Vec<Value> = self
            .added
            .iter()
            .map(|added| json!({ "key": added.key, "path": added.path }))
            .collect();
        let file = json!({ "names": self.names, "added": added });
        save(folder, PLAYER_FILE, &file)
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

/// The log that helps the player most. `logs` are names with their times, in any order. `own` is
/// the name of the window's exe without `.exe`.
pub fn log_to_show(
    mut logs: Vec<(String, SystemTime)>,
    own: &str,
    sync_failed: bool,
    has_error: impl Fn(&str) -> bool,
) -> Option<String> {
    if sync_failed && logs.iter().any(|(name, _)| name == SYNC_LOG) {
        return Some(SYNC_LOG.to_owned());
    }
    logs.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
    logs.into_iter()
        .map(|(name, _)| name)
        .find(|name| match program_of(name) {
            None => false,
            Some(program) if program == own => false,
            // The launcher writes its last line after the game has ended, so its log is newer than
            // the game's. It matters only when it says what went wrong.
            Some("oxivr-launch") => has_error(name),
            Some(_) => true,
        })
}

/// The program that wrote `<program>-<process id>.log`.
fn program_of(log: &str) -> Option<&str> {
    let (program, id) = log.strip_suffix(".log")?.rsplit_once('-')?;
    let is_id = !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit());
    is_id.then_some(program)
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
        };
        player.save(&folder).unwrap();
        assert_eq!(Player::load(&folder), Ok(player));
        folder.write(PLAYER_FILE, "\u{feff}{}");
        assert_eq!(Player::load(&folder), Ok(Player::default()));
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
    fn which_log() {
        // The first name is the oldest.
        let show = |names: &[&str], sync_failed, with_error: &str| {
            let mut logs: Vec<_> = (1..)
                .zip(names)
                .map(|(i, name)| {
                    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(i);
                    (name.to_string(), time)
                })
                .collect();
            let forwards = log_to_show(logs.clone(), "oxivr", sync_failed, |n| n == with_error);
            logs.reverse();
            let backwards = log_to_show(logs, "oxivr", sync_failed, |n| n == with_error);
            assert_eq!(forwards, backwards);
            forwards
        };
        let game = "oxivr-testgame-1.log";
        let launcher = "oxivr-launch-1.log";
        let own = "oxivr-7.log";

        assert_eq!(show(&[], false, ""), None);
        assert_eq!(show(&[], true, ""), None);
        assert_eq!(show(&[game, launcher, own], false, "").unwrap(), game);
        assert_eq!(show(&[game, launcher], false, launcher).unwrap(), launcher);
        assert_eq!(show(&[launcher, game], false, launcher).unwrap(), game);
        assert_eq!(show(&[launcher, own], false, ""), None);
        assert_eq!(
            show(&["a-1.log", "my-game-22.log"], false, "").unwrap(),
            "my-game-22.log"
        );
        assert_eq!(show(&[game, SYNC_LOG], false, "").unwrap(), game);
        assert_eq!(show(&[SYNC_LOG, game], true, "").unwrap(), SYNC_LOG);
        assert_eq!(show(&[game], true, "").unwrap(), game);
        assert_eq!(
            show(
                &["a.log", "a-.log", "a-1.txt", "a-x1.log", SYNC_LOG],
                false,
                ""
            ),
            None
        );
    }
}
