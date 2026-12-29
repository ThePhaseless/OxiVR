//! The thread that looks at the disks and at the running games, keeps the player's data, starts and
//! ends games and runs `--sync`. The window gives it commands and gets a finished view back.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::mem::take;
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::log::{self, write_file};
use oxivr_core::names::STALL_LIMIT;
use oxivr_library::files::{
    Added, HEADSET_LOG, Known, LogLine, Player, end_of_log, log_lines, program_of,
};
use oxivr_library::games::{Game, Scanner, State, added_key};
use oxivr_library::revive::{Found, Old};
use oxivr_library::running::{self, Events, Progress};
use oxivr_library::runtimes::{Runtime, is_same, starter};
use oxivr_library::start::{End, Next, Seen, Wait, plays};
use oxivr_library::texts::{Label, Language, Meta, Problem};
use oxivr_library::{old, openvr, system};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::GetBinaryTypeW;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, INFINITE, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, GetWindowThreadProcessId,
};
use windows::core::HSTRING;
use windows_reactor::{ComponentCompletion, EncodedImage};

use crate::pictures::{BACKDROPS, Pictures};
use crate::sync::{self, DONE, FAILED, NOT_YET};
use crate::window::Message;

/// Windows can lose notices about changes in folders, so we look ourselves.
const PASS: Duration = Duration::from_secs(2);

pub enum Command {
    /// The key of the game and its new name. An empty name brings the found one back.
    Rename(String, String),
    Add(PathBuf),
    Remove(String),
    /// The key, and the manifest of the OpenXR runtime when it is for this one start.
    Start(String, Option<PathBuf>),
    Kill(String),
    /// Starts a game that waits for the headset, without the headset.
    WithoutHeadset(String),
    /// Brings the window of the game to the front.
    Show(String),
    /// Stores the OpenXR runtime of this game, or of all without a key. `None`: the one of Windows.
    Choose(Option<String>, Option<PathBuf>),
    /// Switches the debug mode of all games on or off.
    Debug(bool),
    /// The game whose cover fills the window.
    Open(Option<String>),
    /// A start has come further, or a question about the headset has ended.
    Look,
    /// The launcher of this game has ended.
    Ended {
        key: String,
        code: i32,
        done: usize,
        is_blocked: bool,
    },
    /// Looks for the old program again.
    LookForOld,
    /// The page of the move has opened, or the player closes it.
    MovePage(bool),
    /// Carries out the move that the page shows. The number is the window, here and below.
    Move(Old, isize),
    /// Adds the games of the move. The answer: they are in `player.json`.
    Take(Vec<Found>, Sender<bool>),
    /// The move has ended.
    Moved(Option<Fault>),
    /// Starts the uninstaller of the old program.
    UninstallOld(isize),
    OldNotStarted(String),
    Quit,
}

/// The parts of a move, in their order.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Part {
    Hooks,
    Games,
    SteamVr,
}

/// The step that failed, and why, unless the bar at the top says it.
pub type Fault = (Part, Option<Label>);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Move {
    #[default]
    Offered,
    Running,
    Failed(Fault),
    Done,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Run {
    #[default]
    Idle,
    /// The runtime has no headset yet, so the game has not been started.
    Waiting,
    Going {
        /// How many steps of the start are done.
        done: usize,
        /// It showed a window at some time.
        had_window: bool,
    },
    Failed {
        /// How many steps are done.
        done: usize,
        step: usize,
        reason: Option<String>,
        log: Vec<LogLine>,
        /// The game plays on without OxiVR.
        still_runs: bool,
    },
}

impl Run {
    pub const STARTED: Self = Self::Going {
        done: 0,
        had_window: false,
    };

    /// The game has a process or a launcher of ours, or its start waits for the headset.
    pub fn is_running(&self) -> bool {
        match self {
            Self::Idle => false,
            Self::Waiting | Self::Going { .. } => true,
            Self::Failed { still_runs, .. } => *still_runs,
        }
    }

    /// The player may be playing it already, so ending it needs a second click.
    pub fn is_played(&self) -> bool {
        match *self {
            Self::Waiting => false,
            Self::Going { done, had_window } => plays(done, had_window),
            _ => self.is_running(),
        }
    }
}

/// One game as the window shows it.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    /// By the player, so only the player can remove it.
    pub added: bool,
    pub state: State,
    pub cover: Option<EncodedImage>,
    pub run: Run,
    /// The stored runtime. `None`: the one of Windows.
    pub runtime: Option<PathBuf>,
    /// The stored runtime is another one than the common one.
    pub is_own: bool,
    /// The runtime of the last start, when it was for that one only.
    pub once: Option<PathBuf>,
}

#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    /// All that this computer knows, also the broken ones.
    pub runtimes: Vec<Runtime>,
    /// The runtime of all games without their own. `None`: the one of Windows.
    pub common: Option<PathBuf>,
    /// `None`: nobody can tell.
    pub headset: Option<bool>,
    pub meta: Meta,
    /// What the page of the move shows. `None`: there is nothing of an old program.
    pub old: Option<Old>,
    pub moving: Move,
    /// The page does not open by itself.
    pub is_move_settled: bool,
    /// The debug mode is on.
    pub debug: bool,
    /// This view is the first one after an `Add`.
    pub answered: bool,
    /// What the player must know, each only once.
    pub errors: Vec<String>,
}

/// Runs until `Quit`, after it has carried out every command before that. It sends each `View` to
/// the window.
pub fn run(
    window: ComponentCompletion<Message>,
    language: Language,
    folder: PathBuf,
    sender: Sender<Command>,
    commands: &Receiver<Command>,
) {
    crate::delete_old_logs();
    Worker::new(window, language, folder, sender).run(commands);
}

/// What we remember of a game beside the list.
#[derive(Default)]
struct Memory {
    run: Run,
    /// Our launcher of this game has not ended yet, or its start waits for the headset.
    has_launcher: bool,
    /// When the last start began.
    since: Option<SystemTime>,
    once: Option<PathBuf>,
    /// The player wants this run of the game to end.
    kill: bool,
}

struct Worker {
    window: ComponentCompletion<Message>,
    language: Language,
    folder: PathBuf,
    /// For the threads that wait for a launcher or a question.
    sender: Sender<Command>,
    scanner: Scanner,
    player: Player,
    /// `player.json` could not be read, so it must be kept before we write a new one.
    broken: bool,
    /// `None` until the first good scan.
    games: Option<Vec<Game>>,
    /// By the key of the game.
    memory: HashMap<String, Memory>,
    pictures: Option<Pictures>,
    /// The open game and the cover that its backdrops were made from.
    open: Option<(String, Option<EncodedImage>)>,
    /// What the window has got.
    sent: Option<View>,
    /// The window waits for the next view, also when nothing changed.
    must_send: bool,
    answered: bool,
    /// The OpenXR loader ignores a chosen runtime in our games.
    is_high: bool,
    schedule: Schedule,
    sync: Option<Child>,
    /// The result of `--sync` that is in the log already.
    logged: Option<i32>,
    headset: Headset,
    question: Option<Question>,
    waiting: Option<Waiting>,
    /// The problems of the last pass, which are in the log already.
    problems: Vec<String>,
    /// The player knows already that the libraries cannot be read.
    unread: bool,
    errors: Vec<String>,
    /// What the last look for the old program offers.
    found: Old,
    /// What the player has agreed to move, until the page closes.
    asked: Option<Old>,
    /// The manifests that `--forget` has removed. SteamVR may write its list later.
    forgotten: Vec<String>,
    moving: Move,
    is_move_page: bool,
    /// Look for the old program as soon as the games are known.
    must_find: bool,
    /// The problems of the last look for the old program.
    old_problems: Vec<String>,
}

impl Worker {
    fn new(
        window: ComponentCompletion<Message>,
        language: Language,
        folder: PathBuf,
        sender: Sender<Command>,
    ) -> Self {
        // Never undone, because the process ends together with this thread.
        let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let pictures = started.ok().and_then(|()| Pictures::new());
        if let Err(e) = &pictures {
            write_file(LOG_ERROR, &format!("no pictures: {e}"));
        }
        let is_high = system::is_high_integrity().unwrap_or_else(|e| {
            write_file(LOG_ERROR, &format!("cannot read my own rights: {e}"));
            false
        });
        let mut worker = Self {
            window,
            language,
            folder,
            sender,
            scanner: Scanner::new(system::describe),
            player: Player::default(),
            broken: false,
            games: None,
            memory: HashMap::new(),
            pictures: pictures.ok(),
            open: None,
            sent: None,
            must_send: false,
            answered: false,
            is_high,
            schedule: Schedule::default(),
            sync: None,
            logged: None,
            headset: Headset::default(),
            question: None,
            waiting: None,
            problems: Vec::new(),
            unread: false,
            errors: Vec::new(),
            found: Old::default(),
            asked: None,
            forgotten: Vec::new(),
            moving: Move::default(),
            is_move_page: false,
            must_find: true,
            old_problems: Vec::new(),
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
            let first = match commands.recv_timeout(PASS) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            for command in first.into_iter().chain(commands.try_iter()) {
                if matches!(command, Command::Quit) {
                    // Only a look ends a game, and no pass comes after this.
                    if self.memory.values().any(|memory| memory.kill) {
                        self.look(&mut Vec::new());
                    }
                    // Ends a question that still runs.
                    self.question = None;
                    return;
                }
                self.apply(command);
            }
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Rename(key, name) => {
                if let Some(game) = self.game(&key) {
                    let name = new_name(&game, &name);
                    self.change(|player| match name {
                        NewName::Same => {}
                        NewName::Found => _ = player.names.remove(&key),
                        NewName::Own(name) => _ = player.names.insert(key, name),
                    });
                }
            }
            Command::Add(exe) => {
                self.answered = true;
                match self.check_added(&exe, &[]) {
                    Ok(added) => _ = self.change(|player| player.added.push(added)),
                    Err(refusal) => self.refused(&exe, refusal),
                }
            }
            Command::Remove(key) => {
                self.change(|player| {
                    if player.added.iter().any(|added| added.key == key) {
                        player.added.retain(|added| added.key != key);
                        player.names.remove(&key);
                        player.runtimes.remove(&key);
                    }
                });
            }
            Command::Start(key, once) => {
                self.must_send = true;
                self.start(key, once);
            }
            Command::Kill(key) => {
                let runs = self.runs(&key);
                if let Some(memory) = self.memory.get_mut(&key) {
                    memory.kill |= runs;
                }
                if self.stops_waiting(&key) {
                    self.ended(&key, 0, 0, false);
                }
            }
            Command::WithoutHeadset(key) => {
                if self.stops_waiting(&key) {
                    self.launch(&key);
                }
            }
            Command::Show(key) => self.show_game(&key),
            Command::Choose(key, file) => {
                self.change(|player| player.choose(key.as_deref(), file));
                if self.is_high {
                    let text = Label::Administrator.text(self.language);
                    self.errors.push(text.to_owned());
                }
            }
            Command::Debug(is_on) => _ = self.change(|player| player.debug = is_on),
            Command::Open(key) => self.open = key.map(|key| (key, None)),
            // The next pass looks.
            Command::Look | Command::Quit => {}
            Command::Ended {
                key,
                code,
                done,
                is_blocked,
            } => self.ended(&key, code, done, is_blocked),
            Command::LookForOld => self.must_find = true,
            Command::MovePage(true) => {
                self.is_move_page = true;
                self.must_find = true;
            }
            Command::MovePage(false) => self.close_move(),
            Command::Move(wanted, owner) => self.start_move(wanted, owner),
            Command::Take(games, reply) => {
                let taken = self.take_games(&games);
                let _ = reply.send(taken);
            }
            Command::Moved(fault) => self.moved(fault),
            Command::UninstallOld(owner) => self.uninstall_old(owner),
            Command::OldNotStarted(text) => self.fail(&text, Label::OldNotStarted),
        }
    }

    fn game(&self, key: &str) -> Option<Game> {
        let mut games = self.games.iter().flatten();
        games.find(|game| game.key == key).cloned()
    }

    /// Asked anew, because the last pass may be two seconds old.
    fn runs(&self, key: &str) -> bool {
        let has_launcher = self.memory.get(key).is_some_and(|m| m.has_launcher);
        has_launcher
            || self
                .game(key)
                .is_some_and(|game| progress_of(&game, &mut Vec::new()).is_some())
    }

    /// Starts the game, unless it runs already.
    fn start(&mut self, key: String, once: Option<PathBuf>) {
        if self.game(&key).is_none() || self.runs(&key) {
            return;
        }
        let used = match self.is_high {
            // Our choice of a runtime would not count, and its client would get our rights.
            true => Ok(None),
            false => self.runtime_of(&key, once.as_deref()),
        };
        let runtime = used
            .inspect_err(|text| write_file(LOG_ERROR, text))
            .ok()
            .flatten();
        let memory = Memory {
            run: Run::STARTED,
            has_launcher: true,
            since: Some(SystemTime::now()),
            once,
            kill: false,
        };
        self.memory.insert(key.clone(), memory);
        // Only one game can have the headset, so the newest start is the one that waits.
        if let Some(old) = self.waiting.take() {
            self.ended(&old.key, 0, 0, false);
        }
        let client = runtime.and_then(|file| {
            // Without the program, for example after SteamVR was uninstalled, it is no known client.
            Some((starter(&file).filter(|program| program.is_file())?, file))
        });
        let Some((starter, runtime)) = client else {
            // The client of this runtime starts with the game, if it can.
            return self.launch(&key);
        };
        // The icon may know already that this runtime has no headset.
        let icon = &self.headset;
        let was_missing = self.question.is_none()
            && icon.passes.is_some()
            && icon.answer != Some(true)
            && icon
                .runtime
                .as_deref()
                .is_some_and(|icon| is_same(icon, &runtime));
        // The icon's one, so that there are never two.
        self.question = None;
        // The pass that follows takes the first look.
        self.waiting = Some(Waiting {
            key,
            runtime,
            starter,
            wait: Wait::new(was_missing),
            since: Instant::now(),
            question: None,
        });
    }

    /// The manifest of the runtime that a start of this game uses. `None`: Windows has none.
    fn runtime_of(&self, key: &str, once: Option<&Path>) -> Result<Option<PathBuf>, String> {
        match once.or(self.player.used_runtime(key)) {
            Some(file) => Ok(Some(file.to_owned())),
            None => system::default_runtime(),
        }
    }

    /// `true`: this game did wait for the headset.
    fn stops_waiting(&mut self, key: &str) -> bool {
        self.waiting.take_if(|waiting| waiting.key == key).is_some()
    }

    /// Goes on with the start that waits for the headset. Only a yes of the runtime or the player
    /// starts the game here, never an error.
    fn wait_for_headset(&mut self, is_ready: bool, problems: &mut Vec<String>) {
        let Some(mut waiting) = self.waiting.take() else {
            return;
        };
        let key = waiting.key.clone();
        let Some(memory) = self.memory.get_mut(&key) else {
            return;
        };
        if !matches!(memory.run, Run::STARTED | Run::Waiting) {
            // Somebody else has started the game meanwhile, so its own state counts and nothing of
            // this start.
            memory.once = None;
            memory.since = None;
            return self.ended(&key, 0, 0, false);
        }
        let once = memory.once.clone();
        let game = self.game(&key);
        if let Some(problem) = Problem::of(game.as_ref().map(|game| &game.state)) {
            return self.not_started(&key, problem, "see the list of games");
        }
        let used = self.runtime_of(&key, once.as_deref());
        if known(used, problems).is_some_and(|used| !is_same(&used, &waiting.runtime)) {
            // The player has chosen another one meanwhile.
            return self.launch(&key);
        }
        let code = waiting.question.as_mut().and_then(Question::result);
        if code.is_some() {
            waiting.question = None;
        }
        // Without a connected headset SteamVR refuses the question itself, which is a no too.
        let answer = code.map(|code| code == Some(crate::HEADSET_ON));
        let icon = self.headset.runtime.as_deref();
        if let Some(is_connected) = answer
            && icon.is_some_and(|icon| is_same(icon, &waiting.runtime))
        {
            // The icon gets no answer of its own while a start waits or a game runs.
            let code = match is_connected {
                true => crate::HEADSET_ON,
                false => crate::HEADSET_OUT,
            };
            self.headset_answered(Some(&waiting.runtime), Some(code));
        }
        let client_runs = system::client_runs(&waiting.runtime).unwrap_or_else(|e| {
            problems.push(format!("cannot look for {:?}: {e}", waiting.runtime));
            // As if it ran: that neither starts it nor ends the wait.
            true
        });
        let seen = Seen {
            client_runs,
            is_ready,
            is_asking: waiting.question.is_some(),
            answer,
            waited: waiting.since.elapsed(),
        };
        match waiting.wait.next(&seen) {
            Next::Wait => {}
            Next::StartClient => {
                if let Err(e) = start_client(&waiting.starter) {
                    // The wait goes on: the player can start it, or play without the headset.
                    let text = format!("cannot start {}: {e}", waiting.starter.display());
                    self.fail(&text, Label::SteamVrNotStarted);
                }
            }
            Next::Ask => match Question::ask(&waiting.runtime) {
                Ok(question) => {
                    question.wake(self.sender.clone());
                    waiting.question = Some(question);
                }
                Err(e) => problems.push(format!("cannot start --headset: {e}")),
            },
            Next::Play => {
                let seconds = seen.waited.as_secs_f32();
                let text = format!("{key} has a headset after {seconds:.1} s");
                write_file(LOG_INFO, &text);
                return self.launch(&key);
            }
            Next::GiveUp => {
                let text = format!("see {HEADSET_LOG}");
                return self.not_started(&key, Problem::NoHeadset, &text);
            }
        }
        if waiting.wait.was_missing
            && let Some(memory) = self.memory.get_mut(&key)
        {
            memory.run = Run::Waiting;
        }
        self.waiting = Some(waiting);
    }

    /// Ends a start before its launcher.
    fn not_started(&mut self, key: &str, problem: Problem, reason: &str) {
        let text = format!("{key} was not started, {problem:?}: {reason}");
        write_file(LOG_ERROR, &text);
        self.ended(key, problem.code(), 0, false);
    }

    /// Starts the launcher of a game whose `Memory` is ready.
    fn launch(&mut self, key: &str) {
        let Some(memory) = self.memory.get_mut(key) else {
            return;
        };
        memory.run = Run::STARTED;
        let once = memory.once.clone();
        let key = key.to_owned();
        // Our own handles, so that what the start has reached stays known when the game and its
        // launcher are gone. Only the launcher resets them. Without an exe there are none.
        let events = self.game(&key).and_then(|game| {
            running::job_of(&game.exe)
                .and_then(|job| Events::open(&job))
                .inspect_err(|text| write_file(LOG_INFO, &format!("no events of {key}: {text}")))
                .ok()
        });
        let launcher = std::env::current_exe().map(|own| own.with_file_name("oxivr-launch.exe"));
        let child = launcher.and_then(|launcher| {
            let mut program = Program::new(launcher);
            program.args(["--game", &key, "--window"]);
            if let Some(runtime) = once {
                program.arg("--runtime").arg(runtime);
            }
            program.creation_flags(CREATE_NO_WINDOW.0).spawn()
        });
        let problem = match child {
            Ok(child) => {
                // So that the game comes to the front. For every program, because Windows does not
                // take the number of one that has not yet reached user32. Ends with the next input.
                if let Err(e) = unsafe { AllowSetForegroundWindow(ASFW_ANY) } {
                    write_file(LOG_ERROR, &format!("AllowSetForegroundWindow: {e}"));
                }
                let (sender, key) = (self.sender.clone(), key.clone());
                let watcher = thread::Builder::new().spawn(|| watch(child, events, key, sender));
                match watcher {
                    Ok(_) => return,
                    Err(e) => {
                        write_file(LOG_ERROR, &format!("no thread for the start: {e}"));
                        Problem::Windows
                    }
                }
            }
            Err(e) => {
                write_file(LOG_ERROR, &format!("cannot start oxivr-launch.exe: {e}"));
                match e.kind() {
                    ErrorKind::NotFound => Problem::Incomplete,
                    _ => Problem::Windows,
                }
            }
        };
        self.ended(&key, problem.code(), 0, false);
    }

    /// The launcher of this game is gone. The game may live on without it.
    fn ended(&mut self, key: &str, code: i32, done: usize, is_blocked: bool) {
        let game = self.game(key);
        let Some(memory) = self.memory.get_mut(key) else {
            return;
        };
        memory.has_launcher = false;
        let progress = |game: &Game| progress_of(game, &mut Vec::new());
        if game.as_ref().and_then(progress).is_some() {
            return;
        }
        let had_window = matches!(
            memory.run,
            Run::Going {
                had_window: true,
                ..
            }
        );
        let end = End {
            code,
            done,
            is_blocked,
            had_window,
            was_killed: take(&mut memory.kill),
        };
        let since = memory.since;
        let run = match end.failed_step() {
            None => Run::Idle,
            Some(step) => {
                let problem = match is_blocked && done < 2 {
                    true => Some(Problem::Blocked),
                    false => end.problem(),
                };
                let name = game.map(|game| game.name).unwrap_or_default();
                Run::Failed {
                    // Nothing has begun without the headset.
                    done: match problem {
                        Some(Problem::NoHeadset) => 0,
                        _ => step,
                    },
                    step,
                    reason: problem.map(|problem| problem.text(&name, self.language)),
                    log: lines_since(since.unwrap_or_else(SystemTime::now)),
                    still_runs: false,
                }
            }
        };
        if let Some(memory) = self.memory.get_mut(key) {
            memory.run = run;
        }
    }

    fn show_game(&mut self, key: &str) {
        let Some(game) = self.game(key) else {
            return;
        };
        let shown = running::job_of(&game.exe).and_then(|name| {
            let job = running::open_job(&name).map_err(|e| format!("cannot open the job: {e}"))?;
            match job {
                Some(job) => running::show_window(*job, &game.folder),
                None => Ok(false),
            }
        });
        match shown {
            Ok(true) => {}
            Ok(false) => {
                let text = Label::NoWindow.text(self.language);
                self.errors.push(text.to_owned());
            }
            Err(text) => self.fail(&text, Label::NoWindow),
        }
    }

    /// Looks at every game that may run, and ends those that the player wants to end.
    fn look(&mut self, problems: &mut Vec<String>) {
        let games = self.games.as_deref().unwrap_or_default();
        let known: HashSet<&str> = games.iter().map(|game| game.key.as_str()).collect();
        self.memory
            .retain(|key, memory| memory.has_launcher || known.contains(key.as_str()));
        let mut refused = Vec::new();
        for game in games {
            let memory = self.memory.entry(game.key.clone()).or_default();
            // First, so that what follows already tells the result.
            if memory.kill
                && let Err(text) = running::job_of(&game.exe)
                    .and_then(|job| running::end_programs(&job, &game.folder))
            {
                refused.push(format!("cannot end {}: {text}", game.key));
                memory.kill = false;
            }
            let progress = progress_of(game, problems);
            if progress.is_none() && !memory.has_launcher {
                // The wish was for this run only.
                memory.kill = false;
            }
            let was_running = memory.run.is_running();
            memory.run = next_run(take(&mut memory.run), memory.has_launcher, progress, || {
                let since = memory.since.unwrap_or_else(|| SystemTime::now() - 2 * PASS);
                let reason = Problem::Blocked.text(&game.name, self.language);
                (reason, lines_since(since))
            });
            if !was_running && memory.run.is_running() {
                // Somebody else has started it, so nothing of our last start counts.
                memory.once = None;
                memory.since = None;
            }
        }
        for text in refused {
            self.fail(&text, Label::NotKilled);
        }
    }

    /// Changes the player's data, but only together with the file. `false`: the file could not be
    /// written, and nothing has changed.
    fn change(&mut self, change: impl FnOnce(&mut Player)) -> bool {
        let mut player = self.player.clone();
        change(&mut player);
        if player == self.player {
            return true;
        }
        let kept = match self.broken {
            true => Player::set_aside(&self.folder),
            false => Ok(()),
        };
        match kept.and_then(|()| player.save(&self.folder)) {
            Ok(()) => {
                self.player = player;
                self.broken = false;
                true
            }
            Err(e) => {
                let text = format!("cannot write player.json: {e}");
                self.fail(&text, Label::PlayerFileNotSaved);
                false
            }
        }
    }

    /// Whether the player can add this program. `accepted` are others that come with it.
    fn check_added(&self, exe: &Path, accepted: &[(Found, Added)]) -> Result<Added, Refusal> {
        let no_program =
            |reason: &dyn std::fmt::Display| Refusal::NoProgram(cannot_add(exe, reason));
        let mut kind = 0;
        unsafe { GetBinaryTypeW(&HSTRING::from(exe), &mut kind) }.map_err(|e| no_program(&e))?;
        match kind {
            system::BINARY_64_BIT => {}
            system::BINARY_32_BIT => return Err(Refusal::Not64Bit),
            // Any file named .exe that Windows cannot read counts as a program for DOS.
            _ => return Err(no_program(&format!("a program of kind {kind}"))),
        }
        let path = exe.to_str().ok_or_else(|| no_program(&"not Unicode"))?;
        let id = system::file_id(exe).map_err(|e| no_program(&e))?;
        let added = Added {
            key: added_key(path),
            path: path.to_owned(),
        };
        // The list shows a game of an earlier command only after the next pass, so both are asked.
        let mut listed = self.games.iter().flatten().map(|game| game.exe.as_path());
        let accepted = accepted.iter().map(|(_, added)| added);
        let own = self.player.added.iter().chain(accepted);
        let mut own = own.map(|added| Path::new(&added.path));
        let is_same = |other: &Path| system::file_id(other).is_ok_and(|other| other == id);
        if listed.any(is_same) || own.any(is_same) {
            return Err(Refusal::Listed);
        }
        Ok(added)
    }

    /// Tells the player why this program was not added.
    fn refused(&mut self, exe: &Path, refusal: Refusal) {
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        self.errors.push(match refusal {
            Refusal::Listed => Label::AlreadyListed.text(self.language).to_owned(),
            Refusal::Not64Bit => Problem::Not64Bit.text(&name, self.language),
            Refusal::NoProgram(text) => {
                write_file(LOG_ERROR, &text);
                Problem::NotAProgram.text(&name, self.language)
            }
        });
    }

    /// The games of the old program that the list does not have yet, each only once.
    fn addable(&self, found: &[Found], problems: &mut Vec<String>) -> Vec<(Found, Added)> {
        let mut games = Vec::new();
        for game in found {
            let exe = Path::new(&game.path);
            match self.check_added(exe, &games) {
                Ok(added) => games.push((game.clone(), added)),
                Err(Refusal::Listed) => {}
                Err(Refusal::Not64Bit) => problems.push(cannot_add(exe, &"not for 64 bits")),
                Err(Refusal::NoProgram(text)) => problems.push(text),
            }
        }
        games
    }

    /// What the page of the move shows.
    fn old(&self) -> Option<&Old> {
        let old = self.asked.as_ref().unwrap_or(&self.found);
        (old.has_changes() || old.uninstaller.is_some()).then_some(old)
    }

    /// Looks for the old program. After an error the last result stays.
    fn find_old(&mut self) {
        let mut problems = Vec::new();
        match old::find(&mut problems) {
            Ok(mut found) => {
                let games = self.addable(&found.games, &mut problems);
                found.games = games.into_iter().map(|(game, _)| game).collect();
                leave_out(&mut found.manifests, &mut self.forgotten);
                self.found = found;
            }
            Err(text) => problems.push(text),
        }
        self.old_problems = problems;
    }

    fn start_move(&mut self, wanted: Old, owner: isize) {
        if self.moving == Move::Running {
            return;
        }
        self.must_send = true;
        self.asked = Some(wanted.clone());
        self.moving = Move::Running;
        let sender = self.sender.clone();
        let thread = thread::Builder::new().spawn(move || {
            let fault = carry_out(&wanted, owner, &sender).err();
            let _ = sender.send(Command::Moved(fault));
        });
        if let Err(e) = thread {
            write_file(LOG_ERROR, &format!("no thread for the move: {e}"));
            let text = crate::with_log(&e.to_string(), self.language);
            self.errors.push(text);
            self.moved(Some((Part::Hooks, None)));
        }
    }

    fn take_games(&mut self, games: &[Found]) -> bool {
        let mut problems = Vec::new();
        let games = self.addable(games, &mut problems);
        for problem in problems {
            write_file(LOG_ERROR, &problem);
        }
        self.change(|player| {
            for (found, added) in games {
                if let Some(name) = found.name {
                    player.names.insert(added.key.clone(), name);
                }
                player.added.push(added);
            }
        })
    }

    fn moved(&mut self, fault: Option<Fault>) {
        self.must_find = true;
        self.moving = match fault {
            Some(fault) => Move::Failed(fault),
            None => {
                let asked = self.asked.iter();
                let manifests = asked.flat_map(|asked| asked.manifests.iter().cloned());
                self.forgotten.extend(manifests);
                self.change(|player| player.move_settled = true);
                Move::Done
            }
        };
    }

    fn close_move(&mut self) {
        if self.moving == Move::Running {
            return;
        }
        // Closing a page must not push a `player.json` aside that could not be read.
        if self.old().is_some() && !self.broken {
            self.change(|player| player.move_settled = true);
        }
        self.is_move_page = false;
        self.must_find = true;
        self.asked = None;
        self.moving = Move::Offered;
    }

    fn uninstall_old(&mut self, owner: isize) {
        let Some(program) = self.old().and_then(|old| old.uninstaller.clone()) else {
            return;
        };
        let sender = self.sender.clone();
        // The question of Windows holds it up.
        let thread = thread::Builder::new().spawn(move || {
            if let Err(text) = old::uninstall(&program, owner) {
                let _ = sender.send(Command::OldNotStarted(text));
            }
        });
        if let Err(e) = thread {
            let text = format!("no thread for the uninstaller: {e}");
            self.fail(&text, Label::OldNotStarted);
        }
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
        self.look(&mut problems);
        let steamvr_runs = known(system::steamvr_runs(), &mut problems);
        self.run_sync(changed, steamvr_runs);
        self.wait_for_headset(steamvr_runs, &mut problems);

        let chosen = self.player.runtimes.values().chain([&self.player.runtime]);
        let once = self.memory.values().map(|memory| &memory.once);
        let in_use: Vec<PathBuf> = chosen.chain(once).flatten().cloned().collect();
        let runtimes = known(system::runtimes(&in_use), &mut problems);
        self.ask_for_headset(&runtimes, &mut problems);
        let meta = known(system::meta(), &mut problems);
        // Without the list, games of a library would be offered too.
        let is_shown = self.is_move_page && self.asked.is_none();
        if self.games.is_some() && (take(&mut self.must_find) || changed || is_shown) {
            self.find_old();
        }
        problems.extend(self.old_problems.iter().cloned());
        for problem in problems.iter().filter(|p| !self.problems.contains(p)) {
            write_file(LOG_ERROR, problem);
        }
        self.problems = problems;

        let view = View {
            rows: self.rows(&runtimes),
            common: self.player.runtime.clone(),
            runtimes,
            headset: self.headset.answer,
            meta,
            old: self.old().cloned(),
            moving: self.moving.clone(),
            // The page must not open again and again while nobody can store the answer.
            is_move_settled: self.player.move_settled || self.broken,
            debug: self.player.debug,
            ..View::default()
        };
        let must_send = take(&mut self.must_send) | self.answered | !self.errors.is_empty();
        if must_send || self.sent.as_ref() != Some(&view) {
            let new = View {
                answered: take(&mut self.answered),
                errors: take(&mut self.errors),
                ..view.clone()
            };
            self.sent = Some(view);
            // The window may be gone already. Then `Quit` comes next.
            let _ = self.window.clone().complete(Message::View(new));
        }
        self.send_backdrops();
    }

    fn rows(&mut self, runtimes: &[Runtime]) -> Vec<Row> {
        let file = |chosen: Option<&Path>| match chosen {
            Some(file) => Some(file.to_owned()),
            None => {
                let mut all = runtimes.iter();
                all.find(|r| r.is_default).map(|r| r.file.clone())
            }
        };
        let player = &self.player;
        let common = file(player.runtime.as_deref());
        let games = self.games.iter().flatten();
        let rows = games.map(|game| {
            let memory = self.memory.get(&game.key);
            let runtime = player.used_runtime(&game.key);
            let is_common = match (file(runtime), &common) {
                (Some(own), Some(common)) => is_same(&own, common),
                (own, common) => own == *common,
            };
            Row {
                key: game.key.clone(),
                name: game.name.clone(),
                added: game.library.is_none(),
                state: game.state.clone(),
                cover: self.pictures.as_mut().and_then(|p| p.cover(game)),
                run: memory.map(|m| m.run.clone()).unwrap_or_default(),
                runtime: runtime.map(Path::to_owned),
                is_own: !is_common,
                once: memory.and_then(|m| m.once.clone()),
            }
        });
        rows.collect()
    }

    /// Gives the window what stands behind the open game, again when its cover changes.
    fn send_backdrops(&mut self) {
        let Some((key, made_from)) = &mut self.open else {
            return;
        };
        let mut rows = self.sent.iter().flat_map(|view| &view.rows);
        let cover = rows.find(|row| row.key == *key).map(|row| &row.cover);
        let Some(Some(cover)) = cover.filter(|cover| *cover != made_from) else {
            return;
        };
        *made_from = Some(cover.clone());
        let mut games = self.games.iter().flatten();
        let game = games.find(|game| game.key == *key);
        let pictures: Option<[EncodedImage; BACKDROPS]> = game
            .zip(self.pictures.as_mut())
            .and_then(|(game, pictures)| pictures.backdrops(game));
        if let Some(pictures) = pictures {
            let message = Message::Backdrop(key.clone(), pictures);
            let _ = self.window.clone().complete(message);
        }
    }

    /// Takes the answer of the last question about the headset, and asks the next one when it is
    /// time.
    fn ask_for_headset(&mut self, runtimes: &[Runtime], problems: &mut Vec<String>) {
        let common = self.player.runtime.as_deref();
        let runtime = runtimes
            .iter()
            .find(|r| common.map_or(r.is_default, |common| is_same(&r.file, common)))
            .filter(|runtime| runtime.library.is_some() && !self.is_high)
            .map(|runtime| runtime.file.as_path());
        if self.question.as_ref().map(|q| q.runtime.as_path()) != runtime {
            // Its answer would be about another runtime.
            self.question = None;
        }
        if let Some(code) = self.question.as_mut().and_then(Question::result) {
            self.question = None;
            self.headset_answered(runtime, code);
        }
        let now = Now {
            runtime,
            client_runs: runtime.is_some_and(|runtime| {
                let runs = system::client_runs(runtime);
                known(
                    runs.map_err(|e| format!("cannot look for {runtime:?}: {e}")),
                    problems,
                )
            }),
            game_runs: self.memory.values().any(|memory| memory.run.is_running()),
            is_active: is_active(),
            is_asking: self.question.is_some(),
        };
        if self.headset.is_due(&now)
            && let Some(runtime) = runtime
        {
            match Question::ask(runtime) {
                Ok(question) => self.question = Some(question),
                Err(e) => {
                    write_file(LOG_ERROR, &format!("cannot start --headset: {e}"));
                    self.headset_answered(Some(runtime), None);
                }
            }
        }
    }

    fn headset_answered(&mut self, runtime: Option<&Path>, code: Option<i32>) {
        if self.headset.takes(code) {
            let (level, answer) = match self.headset.answer {
                Some(true) => (LOG_INFO, "a headset is connected".to_owned()),
                Some(false) => (LOG_INFO, "no headset is connected".to_owned()),
                None => {
                    let text = format!("the question failed ({code:?}), see {HEADSET_LOG}");
                    (LOG_ERROR, text)
                }
            };
            let runtime = runtime.unwrap_or(Path::new("")).display();
            write_file(level, &format!("{runtime}: {answer}"));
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
            if level == LOG_ERROR {
                let text = Label::SyncFailed.text(self.language);
                self.errors.push(crate::with_log(text, self.language));
            }
        }
    }
}

/// Why a program cannot be added.
enum Refusal {
    Listed,
    Not64Bit,
    /// With the line for the log.
    NoProgram(String),
}

fn cannot_add(exe: &Path, reason: &dyn std::fmt::Display) -> String {
    format!("cannot add {}: {reason}", exe.display())
}

/// Takes the forgotten ones out of what SteamVR lists. One that has left the list is not forgotten
/// any more, so that it is offered when it comes back.
fn leave_out(manifests: &mut Vec<String>, forgotten: &mut Vec<String>) {
    forgotten.retain(|path| manifests.contains(path));
    manifests.retain(|path| !forgotten.contains(path));
}

/// Carries out the move step by step. Each step skips what is done already, so the whole can be
/// repeated.
fn carry_out(wanted: &Old, owner: isize, worker: &Sender<Command>) -> Result<(), Fault> {
    let log = |text: String| write_file(LOG_ERROR, &text);
    if !wanted.manifests.is_empty() {
        match openvr::is_elevated() {
            // SteamVR would refuse the last step, so there is no first one.
            Ok(true) => return Err((Part::SteamVr, Some(Label::StartNormally))),
            Ok(false) => {}
            Err(text) => log(text),
        }
    }
    // First, because it is the only one that the player can still refuse.
    if !wanted.hooks.is_empty() {
        old::remove_hooks(&wanted.hooks, owner).map_err(|text| {
            log(text);
            (Part::Hooks, Some(Label::HooksStay))
        })?;
    }
    if !wanted.games.is_empty() {
        let (reply, answer) = channel();
        let _ = worker.send(Command::Take(wanted.games.clone(), reply));
        if answer.recv() != Ok(true) {
            return Err((Part::Games, None));
        }
    }
    if !wanted.manifests.is_empty() {
        let ended = std::env::current_exe().and_then(|own| {
            let mut program = Program::new(own);
            program.arg("--forget").args(&wanted.manifests).status()
        });
        let reason = match ended {
            Ok(status) if status.code() == Some(DONE) => return Ok(()),
            Ok(status) => {
                log(format!("--forget ended with {status}"));
                match status.code() {
                    Some(NOT_YET) => Label::SteamVrSilent,
                    _ => Label::SteamVrKeeps,
                }
            }
            Err(e) => {
                log(format!("cannot start --forget: {e}"));
                Label::SteamVrKeeps
            }
        };
        return Err((Part::SteamVr, Some(reason)));
    }
    Ok(())
}

/// When `--sync` runs.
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
}

/// The number of SteamVR in Steam.
const STEAMVR_APP: &str = "250820";

/// The start that waits for the headset.
struct Waiting {
    key: String,
    /// The manifest of its runtime.
    runtime: PathBuf,
    /// The program that starts the client of that runtime.
    starter: PathBuf,
    wait: Wait,
    since: Instant,
    question: Option<Question>,
}

/// Starts SteamVR, the only client that we know, and does not wait for it. A wireless headset needs
/// Steam too, and `starter` does not start it, so Steam starts SteamVR where there is one.
fn start_client(starter: &Path) -> std::io::Result<()> {
    let steam = system::steam().unwrap_or_else(|text| {
        write_file(LOG_ERROR, &text);
        None
    });
    if let Some(steam) = steam {
        match start_program(&steam, &["-silent", "-applaunch", STEAMVR_APP]) {
            Ok(()) => return Ok(()),
            Err(e) => write_file(LOG_ERROR, &format!("cannot start {}: {e}", steam.display())),
        }
    }
    start_program(starter, &[])
}

fn start_program(file: &Path, arguments: &[&str]) -> std::io::Result<()> {
    let text = format!("OxiVR starts {} {}", file.display(), arguments.join(" "));
    write_file(LOG_INFO, text.trim_end());
    let mut program = Program::new(file);
    // Our own folder would stay in use as long as the client runs.
    program
        .args(arguments)
        .current_dir(file.parent().unwrap_or(file));
    program.spawn().map(drop)
}

/// One `--headset` that runs. It is ended when nobody waits for its answer any more.
struct Question {
    runtime: PathBuf,
    child: Child,
    since: Instant,
}

impl Question {
    /// A process of its own, because the libraries of a runtime can crash and never leave.
    fn ask(runtime: &Path) -> std::io::Result<Self> {
        let mut program = Program::new(std::env::current_exe()?);
        program.arg("--headset").env("XR_RUNTIME_JSON", runtime);
        Ok(Self {
            runtime: runtime.to_owned(),
            child: program.spawn()?,
            since: Instant::now(),
        })
    }

    /// Lets the worker look as soon as the answer is there. Without that the next pass finds it.
    fn wake(&self, worker: Sender<Command>) {
        let wake = self
            .child
            .as_handle()
            .try_clone_to_owned()
            .and_then(|process| {
                let wait = move || {
                    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), INFINITE) };
                    let _ = worker.send(Command::Look);
                };
                thread::Builder::new().spawn(wait)
            });
        if let Err(e) = wake {
            write_file(LOG_ERROR, &format!("no thread for the question: {e}"));
        }
    }

    /// `None`: it still runs. The inner `None`: it has no exit code.
    fn result(&mut self) -> Option<Option<i32>> {
        match self.child.try_wait() {
            Ok(None) if self.since.elapsed() < STALL_LIMIT => None,
            Ok(status) => Some(status.and_then(|status| status.code())),
            Err(_) => Some(None),
        }
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        // Fails when it has ended already.
        let _ = self.child.kill();
    }
}

/// What decides whether to ask for the headset.
struct Now<'a> {
    /// The common runtime, if it can be asked.
    runtime: Option<&'a Path>,
    client_runs: bool,
    /// One of our games.
    game_runs: bool,
    /// The player looks at our window. A question might disturb another program of the runtime.
    is_active: bool,
    is_asking: bool,
}

/// When we ask for the headset, and what we know of it.
#[derive(Default)]
struct Headset {
    /// The passes since the last question. `None`: the next one is due as soon as it is allowed.
    passes: Option<u32>,
    answer: Option<bool>,
    /// The runtime that `answer` is about.
    runtime: Option<PathBuf>,
    /// The answer that is in the log already. The outer `None`: none is.
    logged: Option<Option<bool>>,
}

impl Headset {
    /// So many passes lie between two questions.
    const EVERY: u32 = 5;

    /// Called once in each pass. `true` means that the question starts now.
    fn is_due(&mut self, now: &Now) -> bool {
        if self.runtime.as_deref() != now.runtime {
            *self = Self {
                runtime: now.runtime.map(Path::to_owned),
                ..Self::default()
            };
        }
        let passes = self.passes.take();
        if now.runtime.is_none() || now.game_runs {
            // While a game runs, the last answer stays.
            return false;
        }
        if !now.client_runs {
            // Asking would start it.
            self.answer = None;
            return false;
        }
        if !now.is_active {
            return false;
        }
        let passes = passes.map_or(Self::EVERY, |passes| passes + 1);
        let is_due = passes >= Self::EVERY && !now.is_asking;
        self.passes = Some(if is_due { 0 } else { passes });
        is_due
    }

    /// Takes the exit code of `--headset`. `true`: this belongs into the log, because it is another
    /// answer than the last one there.
    fn takes(&mut self, code: Option<i32>) -> bool {
        self.answer = match code {
            Some(crate::HEADSET_ON) => Some(true),
            Some(crate::HEADSET_OUT) => Some(false),
            _ => None,
        };
        self.logged.replace(self.answer) != Some(self.answer)
    }
}

/// Is one of our windows the one that the player uses?
fn is_active() -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    process == std::process::id()
}

/// Waits for the launcher and tells the worker each time when its game has come a step further.
fn watch(mut launcher: Child, events: Option<Events>, key: String, sender: Sender<Command>) {
    let mut handles = vec![HANDLE(launcher.as_raw_handle())];
    if let Some(events) = &events {
        handles.extend(events.stages.iter().chain([&events.blocked]).map(|e| **e));
    }
    loop {
        let signalled = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let index = signalled.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        // The first one is the launcher. A larger number is an error, and then only its end counts.
        if index == 0 || index >= handles.len() {
            break;
        }
        handles.remove(index);
        let _ = sender.send(Command::Look);
    }
    let code = match launcher.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            write_file(LOG_ERROR, &format!("cannot wait for the launcher: {e}"));
            1
        }
    };
    let (done, is_blocked) = events
        .as_ref()
        .map_or((0, false), |events| (events.done(), events.is_blocked()));
    // Before the worker hears of the end: the names must be gone when the next start opens them.
    drop(events);
    let _ = sender.send(Command::Ended {
        key,
        code,
        done,
        is_blocked,
    });
}

/// `None`: the game does not run.
fn progress_of(game: &Game, problems: &mut Vec<String>) -> Option<Progress> {
    if game.state != State::Ready {
        return None;
    }
    running::progress(&game.exe, &game.folder).unwrap_or_else(|text| {
        problems.push(text);
        None
    })
}

/// The state of a game after a look. `blocked` gives the reason and the log of a game that runs
/// without OxiVR.
fn next_run(
    old: Run,
    has_launcher: bool,
    progress: Option<Progress>,
    blocked: impl FnOnce() -> (String, Vec<LogLine>),
) -> Run {
    match (progress, old) {
        (Some(progress), old) if progress.is_blocked && progress.done < 2 => {
            if matches!(old, Run::Failed { still_runs, .. } if still_runs) {
                return old;
            }
            let (reason, log) = blocked();
            Run::Failed {
                done: 1,
                step: 1,
                reason: Some(reason),
                log,
                still_runs: true,
            }
        }
        (Some(progress), old) => {
            let had_window = matches!(old, Run::Going { had_window, .. } if had_window);
            Run::Going {
                done: progress.done,
                had_window: progress.has_window || had_window,
            }
        }
        // `Ended` says how it went.
        (None, old) if has_launcher => old,
        // Nobody knows its exit code.
        (None, old) if old.is_running() => Run::Idle,
        (None, old) => old,
    }
}

/// The end of every log that was written since then, without our own ones.
fn lines_since(since: SystemTime) -> Vec<LogLine> {
    let folder = log::folder().unwrap_or_default();
    let own = crate::own_name();
    let logs = fs::read_dir(&folder).into_iter().flatten().flatten();
    let logs = logs.filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        program_of(&name).filter(|program| *program != own)?;
        let path = folder.join(&name);
        // The times in the list of a folder are old while a file is open.
        let time = fs::metadata(&path).ok()?.modified().ok()?;
        let read = || end_of_log(&path).unwrap_or_else(|e| format!("{name}: {e}"));
        (time >= since).then(read)
    });
    let logs: Vec<String> = logs.collect();
    let start = since.duration_since(UNIX_EPOCH).unwrap_or_default();
    let start = (start.as_secs() % 86_400) as u32;
    log_lines(&logs, start, system::minutes_from_utc())
}

/// Notes a problem and goes on with the empty value.
fn known<T: Default>(fact: Result<T, String>, problems: &mut Vec<String>) -> T {
    fact.unwrap_or_else(|text| {
        problems.push(text);
        T::default()
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_sync_runs() {
        let mut schedule = Schedule::default();
        // The first pass always finds another list than before.
        assert!(schedule.is_due(true, false, false));
        assert!(!schedule.is_due(false, false, true));
        schedule.result = Some(NOT_YET);
        assert!(
            !schedule.is_due(false, false, false),
            "SteamVR does not run"
        );

        assert!(schedule.is_due(false, true, false), "SteamVR has started");
        schedule.result = Some(NOT_YET);
        assert!(schedule.is_due(false, true, false), "once in each pass");
        assert!(!schedule.is_due(false, true, true), "never two at once");
        schedule.result = Some(DONE);
        assert!(!schedule.is_due(false, true, false));

        assert!(schedule.is_due(true, true, false));
        assert!(!schedule.is_due(true, true, true), "never two at once");
        schedule.result = Some(FAILED);
        assert!(
            schedule.is_due(false, true, false),
            "the change is not lost"
        );
        assert!(
            !schedule.is_due(false, true, false),
            "a failure is not repeated"
        );
        assert!(!schedule.is_due(false, false, false));
        assert!(
            schedule.is_due(false, true, false),
            "SteamVR has started again"
        );
    }

    #[test]
    fn a_forgotten_manifest_can_come_back() {
        let paths = |paths: &[&str]| paths.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        let mut forgotten = paths(&["a", "b"]);
        let mut offered = |listed: &[&str]| {
            let mut manifests = paths(listed);
            leave_out(&mut manifests, &mut forgotten);
            manifests
        };
        assert_eq!(offered(&["a", "b", "c"]), ["c"], "SteamVR's list is old");
        assert!(offered(&["a"]).is_empty());
        assert_eq!(offered(&["a", "b"]), ["b"], "it had left the list");
        assert!(offered(&[]).is_empty());
        assert_eq!(offered(&["a"]), ["a"]);
    }

    fn now(runtime: &str) -> Now<'_> {
        Now {
            runtime: Some(Path::new(runtime)),
            client_runs: true,
            game_runs: false,
            is_active: true,
            is_asking: false,
        }
    }

    #[test]
    fn when_we_ask_for_the_headset() {
        let mut headset = Headset::default();
        let usual = now("a");
        assert!(headset.is_due(&usual), "at once");
        let passes = (0..12).filter(|_| headset.is_due(&usual)).count();
        assert_eq!(passes, 2, "every fifth pass");
        assert!(headset.is_due(&now("b")), "another runtime");
        assert!(!headset.is_due(&now("b")));

        for pause in [
            Now {
                client_runs: false,
                ..now("b")
            },
            Now {
                is_active: false,
                ..now("b")
            },
            Now {
                game_runs: true,
                ..now("b")
            },
        ] {
            assert!((0..12).all(|_| !headset.is_due(&pause)));
            assert!(headset.is_due(&now("b")), "at once after it");
            assert!(!headset.is_due(&now("b")));
        }
        let asking = Now {
            is_asking: true,
            ..now("b")
        };
        assert!((0..12).all(|_| !headset.is_due(&asking)), "never two");
        assert!(headset.is_due(&now("b")));
        let broken = Now {
            runtime: None,
            ..now("")
        };
        assert!((0..12).all(|_| !headset.is_due(&broken)));
    }

    #[test]
    fn answers_about_the_headset() {
        let mut headset = Headset::default();
        headset.is_due(&now("a"));
        assert!(headset.takes(Some(0)));
        assert_eq!(headset.answer, Some(true));
        assert!(!headset.takes(Some(0)), "one line for the same answer");
        assert!(headset.takes(Some(1)));
        assert_eq!(headset.answer, Some(false));
        let game = Now {
            game_runs: true,
            client_runs: false,
            ..now("a")
        };
        headset.is_due(&game);
        assert_eq!(headset.answer, Some(false), "it stays during a game");

        assert!(headset.takes(Some(2)));
        assert_eq!(headset.answer, None);
        // A crash, and one that was ended.
        assert!(!headset.takes(Some(-1_073_741_819)));
        assert!(!headset.takes(None), "three failures are one line");
        assert!(headset.takes(Some(0)));
        assert!(headset.takes(None), "a failure after a good answer");
        headset.is_due(&now("b"));
        assert!(headset.takes(None), "a failure of another runtime");

        assert!(headset.takes(Some(0)));
        let without_client = Now {
            client_runs: false,
            ..now("b")
        };
        headset.is_due(&without_client);
        assert_eq!(headset.answer, None);
    }

    #[test]
    fn a_game_from_look_to_look() {
        let progress = |done, is_blocked, has_window| {
            Some(Progress {
                done,
                is_blocked,
                has_window,
            })
        };
        let going = |done, had_window| Run::Going { done, had_window };
        let failed = |still_runs| Run::Failed {
            done: 1,
            step: 1,
            reason: Some("why".to_owned()),
            log: Vec::new(),
            still_runs,
        };
        let next = |old: Run, has_launcher, progress| {
            next_run(old, has_launcher, progress, || {
                ("why".to_owned(), Vec::new())
            })
        };

        let run = next(Run::STARTED, true, None);
        assert_eq!(run, Run::STARTED, "the launcher has not made the game yet");
        let run = next(run, true, progress(1, false, true));
        assert_eq!(run, going(1, true));
        let run = next(run, true, progress(2, false, false));
        assert_eq!(run, going(2, true), "it had a window");
        // The launcher tells the end of its game itself.
        assert_eq!(next(run.clone(), true, None), run);
        // Without a launcher, nobody can tell how it went.
        assert_eq!(next(run, false, None), Run::Idle);

        // A game that somebody else started, after a run that failed.
        let run = next(failed(false), false, progress(1, false, false));
        assert_eq!(run, going(1, false));
        assert_eq!(next(failed(false), false, None), failed(false));

        let run = next(Run::STARTED, true, progress(1, true, true));
        assert_eq!(run, failed(true));
        assert!(run.is_running() && run.is_played());
        assert_eq!(next(run.clone(), true, progress(1, true, false)), run);
        assert_eq!(next(run, false, None), Run::Idle);
        // Another program of the game was blocked, but the game has OxiVR.
        let run = next(Run::STARTED, true, progress(2, true, false));
        assert_eq!(run, going(2, false));
        assert!(!run.is_played() && !failed(false).is_running());
        // Kill ends a wait with one click.
        let run = next(Run::Waiting, true, None);
        assert_eq!(run, Run::Waiting);
        assert!(run.is_running() && !run.is_played());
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
}
