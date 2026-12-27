//! The thread that looks at the disks, keeps the player's data and runs `--sync`. The window gives
//! it commands and gets a finished view back.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::log::{self, write_file};
use oxivr_library::files::{Added, Known, Player, log_to_show};
use oxivr_library::games::{Game, Scanner, added_key};
use oxivr_library::system;
use oxivr_library::texts::{
    Facts, Label, Language, Meta, Problem, Runtime, SteamVr, Sync, state_lines, state_name,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::GetBinaryTypeW;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Controls::HIMAGELIST;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HSTRING, Owned};

use crate::pictures::Pictures;
use crate::sync::{self, DONE, FAILED, NOT_YET};

/// Windows can lose notices about changes in folders, so we look ourselves.
const PASS: Duration = Duration::from_secs(2);

/// How much of a log the window shows.
const LOG_END: u64 = 64 * 1024;

/// `SCS_64BIT_BINARY` of the Windows headers.
const BINARY_64_BIT: u32 = 6;

pub enum Command {
    /// The key of the game and its new name. An empty name brings the found one back.
    Rename(String, String),
    Add(PathBuf),
    Remove(String),
    /// The side of a picture in pixels.
    PictureSize(u32),
}

/// One line of the list.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub state: &'static str,
    /// By the player, so only the player can remove it.
    pub added: bool,
}

/// What the window shows. The list and the pictures come only when they changed.
pub struct View {
    pub rows: Option<Vec<Row>>,
    /// One for each row.
    pub images: Option<Owned<HIMAGELIST>>,
    pub lines: [String; 3],
    pub log_name: Option<String>,
    pub log: String,
    /// What the player must know, each only once.
    pub errors: Vec<String>,
}

/// Starts the thread. It sends each `View` to the window as a `Box` in `WM_APP`, and ends when the
/// sender is dropped, after it has carried out every command.
pub fn start(
    window: HWND,
    language: Language,
    side: u32,
) -> Result<(Sender<Command>, JoinHandle<()>), String> {
    let folder = system::data_folder()?;
    let (sender, commands) = channel();
    let window = window.0 as usize;
    let thread = thread::Builder::new()
        .spawn(move || Worker::new(HWND(window as _), language, folder, side).run(&commands))
        .map_err(|e| format!("no thread for the list of games: {e}"))?;
    Ok((sender, thread))
}

struct Worker {
    window: HWND,
    language: Language,
    folder: PathBuf,
    scanner: Scanner,
    player: Player,
    /// `player.json` could not be read, so it must be kept before we write a new one.
    broken: bool,
    /// `None` until the first good scan.
    games: Option<Vec<Game>>,
    rows: Option<Vec<Row>>,
    pictures: Option<Pictures>,
    schedule: Schedule,
    sync: Option<Child>,
    /// The result of `--sync` that is in the log already.
    logged: Option<i32>,
    /// The problems of the last pass, which are in the log already.
    problems: Vec<String>,
    /// The player knows already that the libraries cannot be read.
    unread: bool,
    errors: Vec<String>,
}

impl Worker {
    fn new(window: HWND, language: Language, folder: PathBuf, side: u32) -> Self {
        // Never undone, because the process ends together with this thread.
        let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let pictures = started.ok().and_then(|()| Pictures::new(side));
        if let Err(e) = &pictures {
            write_file(LOG_ERROR, &format!("no pictures: {e}"));
        }
        let mut worker = Self {
            window,
            language,
            folder,
            scanner: Scanner::new(system::describe),
            player: Player::default(),
            broken: false,
            games: None,
            rows: None,
            pictures: pictures.ok(),
            schedule: Schedule::default(),
            sync: None,
            logged: None,
            problems: Vec::new(),
            unread: false,
            errors: Vec::new(),
        };
        match Player::load(&worker.folder) {
            Ok(player) => worker.player = player,
            Err(text) => {
                worker.broken = true;
                worker.fail(&text, Label::BrokenPlayerFile);
            }
        }
        worker
    }

    fn run(mut self, commands: &Receiver<Command>) {
        loop {
            self.pass();
            match commands.recv_timeout(PASS) {
                Ok(command) => self.apply(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            commands.try_iter().for_each(|command| self.apply(command));
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Rename(key, name) => {
                let games = self.games.as_deref().unwrap_or_default();
                if let Some(game) = games.iter().find(|game| game.key == key) {
                    let name = new_name(game, &name);
                    self.change(|player| match name {
                        NewName::Same => {}
                        NewName::Found => _ = player.names.remove(&key),
                        NewName::Own(name) => _ = player.names.insert(key, name),
                    });
                }
            }
            Command::Add(exe) => match self.check_added(&exe) {
                Ok(added) => self.change(|player| player.added.push(added)),
                Err(text) => self.errors.push(text),
            },
            Command::Remove(key) => self.change(|player| {
                if player.added.iter().any(|added| added.key == key) {
                    player.added.retain(|added| added.key != key);
                    player.names.remove(&key);
                }
            }),
            Command::PictureSize(side) => {
                if let Some(pictures) = &mut self.pictures {
                    pictures.set_side(side);
                }
            }
        }
    }

    /// Changes the player's data, but only together with the file.
    fn change(&mut self, change: impl FnOnce(&mut Player)) {
        let mut player = self.player.clone();
        change(&mut player);
        if player == self.player {
            return;
        }
        let kept = match self.broken {
            true => Player::set_aside(&self.folder),
            false => Ok(()),
        };
        match kept.and_then(|()| player.save(&self.folder)) {
            Ok(()) => {
                self.player = player;
                self.broken = false;
            }
            Err(e) => {
                let text = format!("cannot write player.json: {e}");
                self.fail(&text, Label::PlayerFileNotSaved);
            }
        }
    }

    /// The error is a text for the player.
    fn check_added(&self, exe: &Path) -> Result<Added, String> {
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        let no_program = |reason: &dyn std::fmt::Display| {
            write_file(
                LOG_ERROR,
                &format!("cannot add {}: {reason}", exe.display()),
            );
            Problem::NotAProgram.text(&name, self.language)
        };
        let mut kind = 0;
        unsafe { GetBinaryTypeW(&HSTRING::from(exe), &mut kind) }.map_err(|e| no_program(&e))?;
        if kind != BINARY_64_BIT {
            return Err(Problem::Not64Bit.text(&name, self.language));
        }
        let path = exe.to_str().ok_or_else(|| no_program(&"not Unicode"))?;
        let id = system::file_id(exe).map_err(|e| no_program(&e))?;
        let added = Added {
            key: added_key(path),
            path: path.to_owned(),
        };
        // The list shows a game of an earlier command only after the next pass, so both are asked.
        let mut listed = self.games.iter().flatten().map(|game| game.exe.as_path());
        let mut own = self.player.added.iter().map(|added| Path::new(&added.path));
        let is_same = |other: &Path| system::file_id(other).is_ok_and(|other| other == id);
        if listed.any(is_same) || own.any(is_same) {
            return Err(Label::AlreadyListed.text(self.language).to_owned());
        }
        Ok(added)
    }

    /// Logs the reason and tells the player where it is.
    fn fail(&mut self, reason: &str, text: Label) {
        write_file(LOG_ERROR, reason);
        let text = text.text(self.language);
        self.errors.push(crate::with_log(text, self.language));
    }

    /// Looks at everything anew and shows it.
    fn pass(&mut self) {
        let mut problems = Vec::new();
        let changed = self.scan(&mut problems);
        let mut facts = facts(&mut problems);
        self.run_sync(changed, facts.steamvr == SteamVr::Running);
        facts.sync = self.schedule.sync();
        for problem in problems.iter().filter(|p| !self.problems.contains(p)) {
            write_file(LOG_ERROR, problem);
        }
        self.problems = problems;

        let games = self.games.as_deref().unwrap_or_default();
        let rows: Vec<Row> = games.iter().map(|game| self.row(game)).collect();
        let images = self.pictures.as_mut().and_then(|p| p.list(games));
        let rows = (self.rows.as_ref() != Some(&rows)).then_some(rows);
        if rows.is_some() {
            self.rows.clone_from(&rows);
        }
        let log_name = shown_log(facts.sync == Sync::Failed);
        let log = log_name.as_deref().map(log_end).unwrap_or_default();
        let view = Box::into_raw(Box::new(View {
            rows,
            images,
            lines: state_lines(&facts, self.language),
            log_name,
            log,
            errors: std::mem::take(&mut self.errors),
        }));
        let sent =
            unsafe { PostMessageW(Some(self.window), WM_APP, WPARAM(0), LPARAM(view as isize)) };
        if sent.is_err() {
            // SAFETY: nobody has got the pointer.
            drop(unsafe { Box::from_raw(view) });
        }
    }

    /// Builds the list of games. `true` when it is another one than before.
    fn scan(&mut self, problems: &mut Vec<String>) -> bool {
        // Again each time: a game that `--sync` has found since then must stay when its disk goes.
        let known = Known::load(&self.folder).unwrap_or_else(|text| {
            problems.push(text);
            Vec::new()
        });
        match sync::scan(&mut self.scanner, &known, &self.player) {
            Ok(scan) => {
                self.unread = false;
                problems.extend(scan.problems);
                let changed = self.games.as_ref() != Some(&scan.games);
                self.games = Some(scan.games);
                changed
            }
            Err(text) => {
                if !std::mem::replace(&mut self.unread, true) {
                    self.fail(&text, Label::LibrariesNotRead);
                }
                false
            }
        }
    }

    fn row(&self, game: &Game) -> Row {
        Row {
            key: game.key.clone(),
            name: game.name.clone(),
            state: state_name(&game.state, self.language),
            added: game.library.is_none(),
        }
    }

    /// Takes the result of a `--sync` that has ended, and starts the next one when it is time.
    fn run_sync(&mut self, changed: bool, steamvr_runs: bool) {
        if let Some(child) = &mut self.sync {
            let result = match child.try_wait() {
                Ok(None) => None,
                Ok(Some(status)) => Some(status.code().unwrap_or(FAILED)),
                Err(e) => {
                    write_file(LOG_ERROR, &format!("cannot wait for --sync: {e}"));
                    Some(FAILED)
                }
            };
            if let Some(result) = result {
                self.sync = None;
                self.sync_ended(result);
            }
        }
        if self
            .schedule
            .is_due(changed, steamvr_runs, self.sync.is_some())
        {
            let started = std::env::current_exe()
                .and_then(|own| Program::new(own).arg("--sync").spawn())
                .map(|child| self.sync = Some(child));
            if let Err(e) = started {
                write_file(LOG_ERROR, &format!("cannot start --sync: {e}"));
                self.sync_ended(FAILED);
            }
        }
    }

    fn sync_ended(&mut self, result: i32) {
        self.schedule.result = Some(result);
        if self.logged.replace(result) != Some(result) {
            let level = match result {
                DONE | NOT_YET => LOG_INFO,
                _ => LOG_ERROR,
            };
            write_file(level, &format!("--sync ended with {result}"));
        }
    }
}

/// When `--sync` runs, and what its last result means.
#[derive(Default)]
struct Schedule {
    /// Something changed since the last start of `--sync`.
    wanted: bool,
    /// SteamVR ran at the last pass.
    steamvr_ran: bool,
    /// The last exit code since SteamVR started.
    result: Option<i32>,
}

impl Schedule {
    /// Called once in each pass. `true` means that `--sync` starts now.
    fn is_due(&mut self, changed: bool, steamvr_runs: bool, still_runs: bool) -> bool {
        if steamvr_runs && !self.steamvr_ran {
            self.wanted = true;
            // The old result says nothing about this SteamVR.
            self.result = None;
        }
        self.steamvr_ran = steamvr_runs;
        self.wanted |= changed;
        if still_runs {
            return false;
        }
        let again = steamvr_runs && self.result == Some(NOT_YET);
        std::mem::take(&mut self.wanted) || again
    }

    fn sync(&self) -> Sync {
        match self.result {
            Some(DONE) => Sync::Done,
            None | Some(NOT_YET) if self.steamvr_ran => Sync::Waiting,
            None | Some(NOT_YET) => Sync::Done,
            Some(_) => Sync::Failed,
        }
    }
}

enum NewName {
    Same,
    Found,
    Own(String),
}

fn new_name(game: &Game, text: &str) -> NewName {
    let text = text.trim();
    if text.is_empty() || text == game.found_name {
        NewName::Found
    } else if text == game.name {
        NewName::Same
    } else {
        NewName::Own(text.to_owned())
    }
}

/// The state of the computer, without the result of `--sync`.
fn facts(problems: &mut Vec<String>) -> Facts {
    fn known<T>(fact: Result<T, String>, other: T, problems: &mut Vec<String>) -> T {
        fact.unwrap_or_else(|text| {
            problems.push(text);
            other
        })
    }
    Facts {
        steamvr: known(system::steamvr(), SteamVr::Missing, problems),
        runtime: known(system::runtime(), Runtime::None, problems),
        meta: known(system::meta(), Meta::Missing, problems),
        sync: Sync::Done,
    }
}

/// The name of the log that helps the player most.
fn shown_log(sync_failed: bool) -> Option<String> {
    let folder = log::folder()?;
    let logs = fs::read_dir(&folder)
        .ok()?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            // The times in the list of a folder are old while a file is open.
            let time = fs::metadata(folder.join(&name)).ok()?.modified().ok()?;
            Some((name, time))
        })
        .collect();
    let has_error = |name: &str| {
        let log = fs::read(folder.join(name)).unwrap_or_default();
        has_error(&String::from_utf8_lossy(&log))
    };
    log_to_show(logs, &crate::own_name(), sync_failed, has_error)
}

/// Does the log hold a line with the level "error"? The level follows the id of the thread.
fn has_error(log: &str) -> bool {
    log.lines().any(|line| {
        let level = line.split_once(") ").map(|(_, rest)| rest);
        level.is_some_and(|rest| rest.starts_with("error: "))
    })
}

fn log_end(name: &str) -> String {
    let read = || -> io::Result<Vec<u8>> {
        let mut file = File::open(log::folder().unwrap_or_default().join(name))?;
        let start = file.metadata()?.len().saturating_sub(LOG_END);
        file.seek(SeekFrom::Start(start))?;
        let mut end = Vec::new();
        // A game may write faster than we read.
        file.take(2 * LOG_END).read_to_end(&mut end)?;
        if start > 0 {
            // The first line is cut.
            let line = end.iter().position(|&c| c == b'\n').map_or(0, |i| i + 1);
            end.drain(..line);
        }
        Ok(end)
    };
    match read() {
        Ok(end) => for_edit(&String::from_utf8_lossy(&end)),
        Err(e) => e.to_string(),
    }
}

/// An edit control wants `\r\n` and stops at a zero.
fn for_edit(text: &str) -> String {
    text.replace('\r', "")
        .replace('\n', "\r\n")
        .replace('\0', " ")
}

#[cfg(test)]
mod tests {
    use oxivr_library::games::State;

    use super::*;

    #[test]
    fn when_sync_runs() {
        let mut schedule = Schedule::default();
        // The first pass always finds another list than before.
        assert!(schedule.is_due(true, false, false));
        assert!(!schedule.is_due(false, false, true));
        schedule.result = Some(NOT_YET);
        assert!(schedule.sync() == Sync::Done);
        assert!(
            !schedule.is_due(false, false, false),
            "SteamVR does not run"
        );

        assert!(schedule.is_due(false, true, false), "SteamVR has started");
        assert!(schedule.sync() == Sync::Waiting);
        schedule.result = Some(NOT_YET);
        assert!(schedule.sync() == Sync::Waiting);
        assert!(schedule.is_due(false, true, false), "once in each pass");
        assert!(!schedule.is_due(false, true, true), "never two at once");
        schedule.result = Some(DONE);
        assert!(schedule.sync() == Sync::Done);
        assert!(!schedule.is_due(false, true, false));

        assert!(schedule.is_due(true, true, false));
        assert!(!schedule.is_due(true, true, true), "never two at once");
        schedule.result = Some(FAILED);
        assert!(schedule.sync() == Sync::Failed);
        assert!(
            schedule.is_due(false, true, false),
            "the change is not lost"
        );
        assert!(
            !schedule.is_due(false, true, false),
            "a failure is not repeated"
        );
        assert!(!schedule.is_due(false, false, false));
        assert!(schedule.sync() == Sync::Failed);
        assert!(
            schedule.is_due(false, true, false),
            "SteamVR has started again"
        );
        // A crash of `--sync`.
        schedule.result = Some(-1_073_741_819);
        assert!(schedule.sync() == Sync::Failed);
    }

    #[test]
    fn names_of_the_player() {
        let game = Game {
            key: String::new(),
            name: "Mine".to_owned(),
            found_name: "Found".to_owned(),
            state: State::Ready,
            exe: PathBuf::new(),
            arguments: String::new(),
            folder: PathBuf::new(),
            library: None,
            wide_cover: None,
            square_cover: None,
        };
        for text in ["", "  ", "Found", " Found "] {
            assert!(matches!(new_name(&game, text), NewName::Found), "{text}");
        }
        assert!(matches!(new_name(&game, "Mine "), NewName::Same));
        assert!(matches!(new_name(&game, " Żółw "), NewName::Own(name) if name == "Żółw"));
    }

    #[test]
    fn errors_in_a_log() {
        assert!(has_error(
            "12:00:00.000 UTC ThreadId(1) info: a\n12:00:00.001 UTC ThreadId(12) error: b\n"
        ));
        assert!(!has_error(
            "12:00:00.000 UTC ThreadId(1) info: exit code (0) error: none\n"
        ));
        assert!(!has_error(""));
    }

    #[test]
    fn text_for_the_log_field() {
        assert_eq!(for_edit("a\nb\r\nc\0d"), "a\r\nb\r\nc d");
    }
}
