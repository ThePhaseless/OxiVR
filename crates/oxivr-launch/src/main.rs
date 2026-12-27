//! `oxivr-launch.exe <game.exe> [arguments]` starts a game with `oxivr.dll` in its process.
//! `oxivr-launch.exe --game <key>` does the same with a game from the list of OxiVR.

#[cfg(windows)]
fn main() {
    std::process::exit(launch::run());
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod launch {
    use std::ffi::OsString;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::thread::{self, JoinHandle};

    use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
    use oxivr_core::log;
    use oxivr_core::names::{
        GAME_FOLDER, GAME_JOB, STALL_LIMIT, after_first_argument, blocked_event, game_job,
        in_folder,
    };
    use oxivr_inject::{image_path, inject};
    use oxivr_library::files::{Known, Player};
    use oxivr_library::games::{Program, Scanner, State};
    use oxivr_library::openvr::{Connection, SteamVr};
    use oxivr_library::system;
    use oxivr_library::texts::{self, Language, Problem};
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_ELEVATION_REQUIRED,
        ERROR_SHARING_VIOLATION, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM, SetLastError,
        WAIT_EVENT, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::GetBinaryTypeW;
    use windows::Win32::System::Environment::GetCommandLineW;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, CreateEventW, CreateProcessW, GetExitCodeProcess, INFINITE, OpenProcess,
        PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, ResumeThread,
        STARTUPINFOW, TerminateProcess, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        MB_ICONERROR, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW, SW_RESTORE,
        SetForegroundWindow, ShowWindowAsync,
    };
    use windows::core::{BOOL, Error, HSTRING, Owned, PWSTR};

    /// `SCS_64BIT_BINARY` of the Windows headers.
    const BINARY_64_BIT: u32 = 6;

    /// SteamVR's variable for the key of the app that it starts.
    const STEAMVR_KEY: &str = "STEAMVR_APPKEY";

    /// Who asked for the start, and how the player hears about it.
    struct Caller {
        /// The key behind `--game`. `None`: the player typed the path of the exe.
        key: Option<String>,
        /// The name of the game in messages.
        name: String,
        from_steamvr: bool,
        language: Language,
    }

    /// Why no game was started. `reason` is for the log.
    struct Failure {
        problem: Problem,
        reason: String,
    }

    impl Failure {
        fn new(problem: Problem, reason: impl Into<String>) -> Self {
            let reason = reason.into();
            Self { problem, reason }
        }

        fn windows(reason: impl Into<String>) -> Self {
            Self::new(Problem::Windows, reason)
        }
    }

    struct Target {
        exe: PathBuf,
        /// Programs in this folder belong to the game.
        folder: PathBuf,
        /// The raw rest of the command line.
        arguments: Vec<u16>,
    }

    /// A game that runs.
    struct Started {
        process: Owned<HANDLE>,
        job: Owned<HANDLE>,
        blocked: Owned<HANDLE>,
        folder: PathBuf,
    }

    /// Starts the game and returns its exit code, after every program from its folder has ended.
    pub fn run() -> i32 {
        let mut arguments = std::env::args_os().skip(1);
        let (first, second) = (arguments.next(), arguments.next());
        let key = match (first, second) {
            (Some(first), Some(key)) if first == "--game" && arguments.next().is_none() => {
                Some(key.to_string_lossy().into_owned())
            }
            (Some(first), _) if first != "--game" => None,
            _ => {
                let usage = "usage: oxivr-launch.exe <game.exe> [arguments]\n       \
                             oxivr-launch.exe --game <key>";
                log::write_file(LOG_ERROR, "wrong arguments");
                print_error(usage);
                return 1;
            }
        };
        let mut caller = Caller {
            name: key.clone().unwrap_or_default(),
            from_steamvr: key.as_deref().is_some_and(prepare_environment),
            key,
            language: system::language(),
        };

        let started = match start(&mut caller) {
            Ok(Some(started)) => started,
            Ok(None) => {
                release_steamvr(&caller);
                return 0;
            }
            Err(Failure { problem, reason }) => {
                let is_error = problem != Problem::Running;
                let level = if is_error { LOG_ERROR } else { LOG_INFO };
                log::write_file(level, &format!("the game was not started: {reason}"));
                release_steamvr(&caller);
                if caller.key.is_some() {
                    message_box(problem, &caller.name, caller.language);
                } else {
                    print_error(&problem.text(&caller.name, caller.language));
                    print_error(&reason);
                }
                return i32::from(is_error);
            }
        };

        let mut watch = Watch {
            caller: &caller,
            blocked: *started.blocked,
            was_blocked: false,
            message: None,
        };
        // The game did run, so from here on errors go only to the log.
        let code = watch.wait_for_game(&started).unwrap_or_else(|text| {
            log::write_file(LOG_ERROR, &text);
            1
        });
        let Watch {
            was_blocked,
            message,
            ..
        } = watch;
        // Before anything that can take long, so that the game can be started again.
        drop(started);
        if was_blocked {
            release_steamvr(&caller);
        }
        if let Some(message) = message {
            let _ = message.join();
        }
        code as i32
    }

    /// Sets what the game inherits from us. Returns whether SteamVR started us.
    fn prepare_environment(key: &str) -> bool {
        let given = std::env::var_os(STEAMVR_KEY);
        let from_steamvr = given.as_deref().is_some_and(|given| given == key);
        log::write_file(
            LOG_INFO,
            &match &given {
                Some(given) => format!("SteamVR gave the key {}", given.display()),
                None => "no key from SteamVR".to_owned(),
            },
        );
        // Without a running SteamVR the key must go, because one that the game starts would
        // inherit it.
        let set = !from_steamvr
            && system::steamvr_runs().unwrap_or_else(|text| {
                log::write_file(LOG_INFO, &text);
                false
            });
        // SAFETY: this process has only one thread until the message of `Watch::tell`.
        unsafe {
            std::env::remove_var("SteamAppId");
            std::env::remove_var("SteamGameId");
            if set {
                std::env::set_var(STEAMVR_KEY, key);
            } else if !from_steamvr {
                std::env::remove_var(STEAMVR_KEY);
            }
        }
        from_steamvr
    }

    /// Starts the game. `None`: it runs already, and its window is now in front.
    fn start(caller: &mut Caller) -> Result<Option<Started>, Failure> {
        let target = match caller.key.clone() {
            Some(key) => listed_game(&key, &mut caller.name)?,
            None => typed_game(&mut caller.name)?,
        };
        let Target { exe, folder, .. } = &target;
        log::write_file(LOG_INFO, &format!("the game is {}", exe.display()));

        let dll = std::env::current_exe()
            .map_err(|e| Failure::windows(format!("cannot find my own folder: {e}")))?
            .with_file_name("oxivr.dll");
        if !dll.is_file() {
            let reason = format!("{} is missing", dll.display());
            return Err(Failure::new(Problem::Incomplete, reason));
        }
        check_program(exe)?;

        let id = system::file_id(exe)
            .map_err(|e| Failure::windows(format!("cannot open {}: {e}", exe.display())))?;
        let name = game_job(id.0, id.1);
        let job = match create_job(&name).map_err(Failure::windows)? {
            Job::New(job) => job,
            Job::Exists(job) => {
                let shown = match &job {
                    Some(job) => show_window(**job, folder).unwrap_or_else(|text| {
                        log::write_file(LOG_INFO, &text);
                        false
                    }),
                    None => false,
                };
                if shown {
                    log::write_file(
                        LOG_INFO,
                        "the game already runs; its window is in front now",
                    );
                    return Ok(None);
                }
                let reason = "the game already runs, but has no window";
                return Err(Failure::new(Problem::Running, reason));
            }
        };
        // SAFETY: the new handle belongs only to us.
        let blocked = unsafe {
            CreateEventW(None, true, false, &HSTRING::from(blocked_event(&name)))
                .map(|h| Owned::new(h))
        }
        .map_err(|e| Failure::windows(failed("CreateEventW", e)))?;
        // SAFETY: this process has only one thread until the message of `Watch::tell`.
        unsafe {
            std::env::set_var(GAME_JOB, &name);
            std::env::set_var(GAME_FOLDER, folder);
        }

        let new = create_suspended(&target)?;
        // SAFETY: the new handles belong only to us.
        let (process, thread) = unsafe { (Owned::new(new.hProcess), Owned::new(new.hThread)) };
        let resumed = inject(*process, new.dwProcessId, &HSTRING::from(&*dll))
            .map_err(|text| Failure::new(Problem::Blocked, text))
            .and_then(|()| {
                unsafe { AssignProcessToJobObject(*job, *process) }
                    .map_err(|e| Failure::windows(failed("AssignProcessToJobObject", e)))
            })
            .and_then(|()| match unsafe { ResumeThread(*thread) } {
                u32::MAX => Err(Failure::windows(failed(
                    "ResumeThread",
                    Error::from_thread(),
                ))),
                _ => Ok(()),
            });
        if let Err(failure) = resumed {
            // OxiVR in the process may hold the job, so the next start needs its real end.
            unsafe {
                let _ = TerminateProcess(*process, 1);
                WaitForSingleObject(*process, STALL_LIMIT.as_millis() as u32);
            }
            return Err(failure);
        }
        Ok(Some(Started {
            process,
            job,
            blocked,
            folder: target.folder,
        }))
    }

    /// Finds the game anew, so an old entry in SteamVR still works after a move or an update.
    fn listed_game(key: &str, name: &mut String) -> Result<Target, Failure> {
        log::write_file(LOG_INFO, &format!("the key is {key}"));
        let folder = system::data_folder().map_err(Failure::windows)?;
        let known = Known::load(&folder).unwrap_or_else(|text| {
            log::write_file(LOG_INFO, &text);
            Vec::new()
        });
        let known_name = known.iter().find(|known| known.key == key);
        if let Some(known) = known_name {
            name.clone_from(&known.name);
        }
        let is_added = key.starts_with("oxivr.added.");
        let player = match Player::load(&folder) {
            Ok(player) => player,
            // The window, where the message sends the player, explains the broken file.
            Err(text) if is_added => return Err(Failure::new(Problem::NotListed, text)),
            Err(text) => {
                log::write_file(LOG_INFO, &text);
                Player::default()
            }
        };
        if let Some(own) = player.names.get(key) {
            name.clone_from(own);
        }
        let (libraries, problems) = if is_added {
            Default::default()
        } else {
            system::libraries().map_err(Failure::windows)?
        };

        let mut scan = Scanner::new(|_| Program::default()).scan(&libraries, None, &known, &player);
        scan.problems.extend(problems);
        let game = scan.games.into_iter().find(|game| game.key == key);
        if let Some(game) = &game
            && known_name.is_none()
        {
            name.clone_from(&game.name);
        }
        let problem = match game.as_ref().map(|game| &game.state) {
            Some(State::Ready) => None,
            Some(State::Away) => Some(Problem::Away),
            Some(State::Updating) => Some(Problem::Updating),
            Some(State::FileMissing) => Some(Problem::FileMissing),
            Some(State::Not64Bit) => Some(Problem::Not64Bit),
            None => Some(Problem::NotListed),
        };
        match (game, problem) {
            (Some(game), None) => Ok(Target {
                exe: game.exe,
                folder: game.folder,
                arguments: game.arguments.encode_utf16().collect(),
            }),
            (game, problem) => {
                for text in scan.problems {
                    log::write_file(LOG_INFO, &text);
                }
                let exe = game.map(|game| game.exe).unwrap_or_default();
                let problem = problem.unwrap_or(Problem::NotListed);
                let reason = format!("{problem:?} {}", exe.display());
                Err(Failure::new(problem, reason.trim_end()))
            }
        }
    }

    /// The game whose path is our first argument.
    fn typed_game(name: &mut String) -> Result<Target, Failure> {
        let typed = PathBuf::from(std::env::args_os().nth(1).unwrap_or_default());
        *name = typed
            .file_name()
            .unwrap_or(typed.as_os_str())
            .to_string_lossy()
            .into_owned();
        let exe = std::path::absolute(&typed).map_err(|e| {
            let reason = format!("bad game path {}: {e}", typed.display());
            Failure::new(Problem::FileMissing, reason)
        })?;
        // Skip our own name and the game's path; the rest stays exactly as typed.
        let raw = unsafe { GetCommandLineW() };
        let arguments = after_first_argument(after_first_argument(unsafe { raw.as_wide() }));
        Ok(Target {
            folder: exe.parent().unwrap_or(&exe).to_owned(),
            exe,
            arguments: arguments.to_owned(),
        })
    }

    fn check_program(exe: &Path) -> Result<(), Failure> {
        if !exe.is_file() {
            let reason = format!("there is no file {}", exe.display());
            return Err(Failure::new(Problem::FileMissing, reason));
        }
        let mut kind = 0;
        unsafe { GetBinaryTypeW(&HSTRING::from(exe), &mut kind) }.map_err(|e| {
            // A file that we may not read now says nothing about its content.
            let locked = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION];
            if locked.iter().any(|error| e.code() == error.to_hresult()) {
                Failure::windows(format!("cannot read {}: {e}", exe.display()))
            } else {
                let reason = format!("{} is not a program: {e}", exe.display());
                Failure::new(Problem::NotAProgram, reason)
            }
        })?;
        if kind != BINARY_64_BIT {
            let reason = format!("{} is not a 64-bit program", exe.display());
            return Err(Failure::new(Problem::Not64Bit, reason));
        }
        Ok(())
    }

    fn create_suspended(target: &Target) -> Result<PROCESS_INFORMATION, Failure> {
        let game = &target.exe;
        let application = HSTRING::from(game.as_path());
        let mut command_line: Vec<u16> = Vec::new();
        command_line.push(b'"'.into());
        command_line.extend_from_slice(&application);
        command_line.extend("\" ".encode_utf16());
        command_line.extend_from_slice(&target.arguments);
        command_line.push(0);

        let folder = HSTRING::from(game.parent().unwrap_or(game));
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                &application,
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                // The game keeps the output that our caller redirected.
                true,
                CREATE_SUSPENDED,
                None,
                &folder,
                &startup,
                &mut process,
            )
        }
        .map_err(|e| {
            let problem = if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() {
                Problem::NeedsAdministrator
            } else {
                Problem::Windows
            };
            Failure::new(problem, format!("cannot start {}: {e}", game.display()))
        })?;
        Ok(process)
    }

    enum Job {
        New(Owned<HANDLE>),
        /// The game runs. `None`: with more rights than we have.
        Exists(Option<Owned<HANDLE>>),
    }

    /// Makes the job of the game, which Windows then also gives to every process that the game
    /// starts. Closing the job ends none of them. Its name exists as long as the game runs.
    fn create_job(name: &str) -> Result<Job, String> {
        let name = HSTRING::from(name);
        // SAFETY: the new handle belongs only to us.
        let (job, error) = unsafe {
            SetLastError(ERROR_SUCCESS);
            let job = CreateJobObjectW(None, &name);
            (job.map(|h| Owned::new(h)), GetLastError())
        };
        let job = match job {
            Ok(job) if error == ERROR_ALREADY_EXISTS => return Ok(Job::Exists(Some(job))),
            Ok(job) => job,
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return Ok(Job::Exists(None));
            }
            Err(e) => return Err(failed("CreateJobObjectW", e)),
        };
        // Without this limit, a game that starts a process outside of its job would fail.
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        unsafe {
            SetInformationJobObject(
                *job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        }
        .map_err(|e| failed("SetInformationJobObject", e))?;
        Ok(Job::New(job))
    }

    /// Waits for the end of the game.
    struct Watch<'a> {
        caller: &'a Caller,
        /// The event for a program of the game that runs without OxiVR.
        blocked: HANDLE,
        was_blocked: bool,
        message: Option<JoinHandle<()>>,
    }

    impl Watch<'_> {
        /// Returns the exit code of the first process, after all programs of the game have ended.
        fn wait_for_game(&mut self, game: &Started) -> Result<u32, String> {
            self.wait_for_end(*game.process)?;
            let mut code = 0;
            unsafe { GetExitCodeProcess(*game.process, &mut code) }
                .map_err(|e| failed("GetExitCodeProcess", e))?;
            if let Err(text) = self.wait_for_children(game) {
                log::write_file(LOG_ERROR, &text);
            }
            log::write_file(LOG_INFO, &format!("the game ended with exit code {code}"));
            Ok(code)
        }

        /// Waits until no program from the game's folder is in the job. Others, such as a VR
        /// runtime or a browser that the game started, do not count.
        fn wait_for_children(&mut self, game: &Started) -> Result<(), String> {
            while let Some((_, process)) = programs(*game.job, &game.folder)?.first() {
                self.wait_for_end(**process)?;
            }
            // From programs that came and went while we waited for another one.
            if !self.was_blocked && unsafe { WaitForSingleObject(self.blocked, 0) } == WAIT_OBJECT_0
            {
                self.tell();
            }
            Ok(())
        }

        fn wait_for_end(&mut self, process: HANDLE) -> Result<(), String> {
            const PROCESS_ENDED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
            if !self.was_blocked {
                // Windows names the first one that is set, so the event is seen also when the
                // process has ended right after it.
                let handles = [self.blocked, process];
                match unsafe { WaitForMultipleObjects(&handles, false, INFINITE) } {
                    WAIT_OBJECT_0 => self.tell(),
                    PROCESS_ENDED => return Ok(()),
                    _ => return Err(failed("waiting for the game", Error::from_thread())),
                }
            }
            match unsafe { WaitForSingleObject(process, INFINITE) } {
                WAIT_OBJECT_0 => Ok(()),
                _ => Err(failed("waiting for the game", Error::from_thread())),
            }
        }

        /// Tells the player that OxiVR is not in the game, while the game goes on.
        fn tell(&mut self) {
            self.was_blocked = true;
            // No error of ours. As one, the window would show this log and not the one it names.
            log::write_file(
                LOG_INFO,
                "a program of the game runs without OxiVR; the reason is in the log of the \
                 program that started it",
            );
            let (name, language) = (self.caller.name.clone(), self.caller.language);
            if self.caller.key.is_none() {
                print_error(&Problem::Blocked.text(&name, language));
                return;
            }
            // In a thread of its own, because an open message must not hide the end of the game.
            let show = move || message_box(Problem::Blocked, &name, language);
            match thread::Builder::new().spawn(show) {
                Ok(thread) => self.message = Some(thread),
                Err(e) => log::write_file(LOG_ERROR, &format!("cannot show the message: {e}")),
            }
        }
    }

    /// The programs from the game's folder in the job. The open handles keep the ids valid.
    fn programs(job: HANDLE, folder: &Path) -> Result<Vec<(u32, Owned<HANDLE>)>, String> {
        let open = |id| {
            let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            // SAFETY: the new handle belongs only to us.
            let process = unsafe { OpenProcess(rights, false, id).map(|h| Owned::new(h)) }.ok()?;
            in_folder(&image_path(*process).ok()?, folder).then_some((id, process))
        };
        Ok(processes(job)?.into_iter().filter_map(open).collect())
    }

    /// The ids of all processes in the job.
    fn processes(job: HANDLE) -> Result<Vec<u32>, String> {
        /// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for more than one id.
        #[repr(C)]
        struct List {
            assigned: u32,
            listed: u32,
            ids: [usize; 1024],
        }
        let mut list = List {
            assigned: 0,
            listed: 0,
            ids: [0; 1024],
        };
        unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of::<List>() as u32,
                None,
            )
        }
        .map_err(|e| failed("QueryInformationJobObject", e))?;
        let ids = list.ids.iter().take(list.listed as usize);
        Ok(ids.map(|&id| id as u32).collect())
    }

    /// Brings the window of the running game to the front. `false`: it has none.
    fn show_window(job: HANDLE, folder: &Path) -> Result<bool, String> {
        struct Search {
            ids: Vec<u32>,
            found: Option<HWND>,
        }
        unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
            // SAFETY: `EnumWindows` below passes this pointer, and nobody else uses it meanwhile.
            let search = unsafe { &mut *(search.0 as *mut Search) };
            let mut id = 0;
            let fits = unsafe {
                GetWindowThreadProcessId(window, Some(&mut id));
                search.ids.contains(&id)
                    && IsWindowVisible(window).as_bool()
                    && GetWindow(window, GW_OWNER).is_err()
            };
            if fits {
                search.found = Some(window);
            }
            // The first one is the uppermost.
            BOOL::from(!fits)
        }

        let programs = programs(job, folder)?;
        let mut search = Search {
            ids: programs.iter().map(|(id, _)| *id).collect(),
            found: None,
        };
        let result = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
        // Stopping at a found window counts as an error too.
        let Some(window) = search.found else {
            return result.map(|()| false).map_err(|e| failed("EnumWindows", e));
        };
        unsafe {
            if IsIconic(window).as_bool() {
                // Does not wait for a game that hangs.
                let _ = ShowWindowAsync(window, SW_RESTORE);
            }
            if !SetForegroundWindow(window).as_bool() {
                log::write_file(
                    LOG_INFO,
                    "Windows did not let the game's window to the front",
                );
            }
        }
        Ok(true)
    }

    /// Ends SteamVR's wait for the game, when SteamVR started us.
    fn release_steamvr(caller: &Caller) {
        let (Some(key), true) = (&caller.key, caller.from_steamvr) else {
            return;
        };
        let result = match SteamVr::connect() {
            Ok(Connection::Ready(steamvr)) => steamvr.cancel(key),
            Ok(Connection::NotYet(text)) | Err(text) => Err(text),
        };
        let text = match result {
            Ok(()) => "SteamVR no longer waits for the game".to_owned(),
            Err(text) => format!("SteamVR may still wait for the game: {text}"),
        };
        log::write_file(LOG_INFO, &text);
    }

    /// Returns when the player has closed the message.
    fn message_box(problem: Problem, game: &str, language: Language) {
        let mut text = problem.text(game, language);
        if let Some(log) = log_path() {
            text.push_str("\n\n");
            text.push_str(&texts::log_hint(&log.to_string_lossy(), language));
        }
        let icon = match problem {
            Problem::Running => MB_ICONINFORMATION,
            _ => MB_ICONERROR,
        };
        let style = icon | MB_SETFOREGROUND | MB_TOPMOST;
        let (text, title) = (HSTRING::from(text), HSTRING::from(texts::TITLE));
        if unsafe { MessageBoxW(None, &text, &title, style) }.0 == 0 {
            let text = failed("MessageBoxW", Error::from_thread());
            log::write_file(LOG_ERROR, &text);
        }
    }

    /// The file that `log::write_file` writes to.
    fn log_path() -> Option<PathBuf> {
        let mut name = OsString::from(std::env::current_exe().ok()?.file_stem()?);
        name.push(format!("-{}.log", std::process::id()));
        Some(log::folder()?.join(name))
    }

    /// Unlike `eprintln!`, it does not panic when nobody reads the output any more.
    fn print_error(text: &str) {
        let _ = writeln!(std::io::stderr(), "oxivr-launch: {text}");
    }

    fn failed(step: &str, error: Error) -> String {
        format!("{step} failed: {error}")
    }

    #[cfg(test)]
    mod tests {
        use std::os::windows::io::AsRawHandle;
        use std::process::{Command, Stdio};

        use super::*;

        #[test]
        fn a_job_name_is_taken_until_it_is_closed() {
            let name = format!(r"Local\OxiVR-test-{}", std::process::id());
            let first = create_job(&name).ok();
            assert!(matches!(first, Some(Job::New(_))));
            let second = create_job(&name).ok();
            assert!(matches!(second, Some(Job::Exists(Some(_)))));
            drop((first, second));
            assert!(matches!(create_job(&name), Ok(Job::New(_))));
        }

        #[test]
        fn only_programs_of_the_folder_count() {
            let Ok(Job::New(job)) = create_job(&format!(r"Local\OxiVR-p-{}", std::process::id()))
            else {
                panic!("no new job");
            };
            let mut child = Command::new("ping")
                .args(["-n", "60", "127.0.0.1"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            unsafe { AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle())) }.unwrap();
            let exe = image_path(HANDLE(child.as_raw_handle())).unwrap();
            let ids = |folder: &Path| -> Vec<u32> {
                let programs = programs(*job, folder).unwrap();
                programs.into_iter().map(|(id, _)| id).collect()
            };
            let (inside, outside) = (ids(exe.parent().unwrap()), ids(&std::env::temp_dir()));
            child.kill().unwrap();
            child.wait().unwrap();
            assert_eq!(inside, [child.id()]);
            assert!(outside.is_empty());
        }
    }
}
