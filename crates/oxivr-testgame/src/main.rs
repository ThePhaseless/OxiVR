//! A small LibOVR game that checks the library it gets and writes a report.
//!
//! It knows only LibOVR. It does not know which library answers, or which runtime is behind it.

// The parts without Windows calls are also built for the unit tests on other systems.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod answers;
#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod d3d11;
#[cfg(windows)]
mod d3d12;
#[cfg(any(windows, test))]
mod geometry;
#[cfg(windows)]
mod graphics;
#[cfg(windows)]
mod libovr;
#[cfg(windows)]
mod loss;
#[cfg(any(windows, test))]
mod measure;
#[cfg(windows)]
mod opengl;
#[cfg(windows)]
mod picture;
#[cfg(windows)]
mod plain;
#[cfg(windows)]
mod play;
#[cfg(any(windows, test))]
mod report;
#[cfg(windows)]
mod room;
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod space;
#[cfg(windows)]
mod stencil;
#[cfg(windows)]
mod user;
#[cfg(windows)]
mod vulkan;

#[cfg(windows)]
fn main() {
    let raw = unsafe { windows::Win32::System::Environment::GetCommandLineW() };
    let code = match options::as_user(unsafe { raw.as_wide() }) {
        Some(command) => user::run(command),
        None => run(),
    };
    std::process::exit(code.unwrap_or_else(|text| {
        eprintln!("oxivr-testgame: {text}");
        2
    }));
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn run() -> Result<i32, String> {
    let own = std::env::current_exe().map_err(|e| format!("my own path: {e}"))?;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let is_steam = own.file_name().is_some_and(|name| name == "steam.exe");
    if is_steam && arguments != ["-silent", "-applaunch", "250820"] {
        return Err(format!("Steam does not start SteamVR with {arguments:?}"));
    }
    if is_steam || own.file_name().is_some_and(|name| name == "vrstartup.exe") {
        return starts::server(&own).map(|()| 0);
    }
    let options = options::parse(&arguments)?;
    match options.mode {
        options::Mode::ProbeGpu => Ok(d3d11::probe()),
        _ if options.starts > 0 => starts::next(&options, &arguments).map(|()| 0),
        options::Mode::Plain => plain::run(&options),
        _ => Ok(start(&options, &arguments)),
    }
}

#[cfg(windows)]
fn start(options: &options::Options, arguments: &[String]) -> i32 {
    let groups: Vec<_> = checks::groups(options.graphics)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    if let Some(name) = options.group.as_deref()
        && !groups.contains(&name)
    {
        eprintln!("oxivr-testgame: unknown group {name}, there are {groups:?}");
        return 2;
    }
    match &options.mode {
        options::Mode::Measure(file) => measure::run(options, file, &groups, arguments),
        _ => play(options, arguments),
    }
}

/// Runs a suite or one of the rooms for a person. Exit code: 0 no failure, 1 failures, 2 could not start.
#[cfg(windows)]
fn play(options: &options::Options, arguments: &[String]) -> i32 {
    let mut report = report::Report::new(arguments, options.minor);
    report.gentle = options.gentle;
    report.set("graphics", options.graphics.name().into());
    if let Some(code) = options.child_code {
        report.group = "starts";
        report.equal("exit code of a 32-bit program", starts::CHILD_CODE, code);
    }
    if let Some(id) = options.left_running {
        report.sample("left_running", id.into());
    }
    let started = match libovr::open(options, &mut report) {
        Some(library) => {
            match options.mode {
                options::Mode::Suite(suite) => checks::run(suite, options, &library, &mut report),
                options::Mode::Room => {
                    // Beside the report, or in the current folder.
                    let beside = options.report.as_deref().unwrap_or("".as_ref());
                    let picture = beside.with_file_name("mirror.bmp");
                    room::run(library.api, options.minor, &picture, &mut report);
                }
                options::Mode::Play => play::run(library.api, options.minor, &mut report),
                _ => scene::run(library.api, options.minor, &mut report),
            }
            true
        }
        None => false,
    };
    if let Err(e) = report.write(options.report.as_deref()) {
        eprintln!("oxivr-testgame: cannot write the report: {e}");
        return 2;
    }
    match (started, report.failures) {
        (false, _) => 2,
        (true, 0) => 0,
        (true, _) => 1,
    }
}

/// `--starts <n>`: the game behind a chain of small starter programs.
#[cfg(windows)]
mod starts {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Environment::GetCommandLineA;
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CreateProcessA, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOA,
    };
    use windows::core::{PCSTR, PSTR};

    use crate::options::Options;

    /// What the 32-bit program returns.
    pub const CHILD_CODE: i32 = 7;

    /// Starts this program again with one start less. The options are added at the end, where they
    /// replace the ones before.
    pub fn next(options: &Options, arguments: &[String]) -> Result<(), String> {
        let n = options.starts;
        let mut more = vec!["--starts".to_owned(), (n - 1).to_string()];
        if n == 1 {
            let code = Command::new(r"C:\Windows\SysWOW64\cmd.exe")
                .args(["/c", "exit", &CHILD_CODE.to_string()])
                .status()
                .map_err(|e| format!("cannot start the 32-bit cmd.exe: {e}"))?
                .code()
                .unwrap_or(-1);
            more.extend(["--child-code".to_owned(), code.to_string()]);
            // Like a browser that a game opens: a 64-bit program from another folder. It gets no
            // handle and no console of ours, so nobody who reads our output waits for it.
            let ping = br"C:\Windows\System32\PING.EXE -n 120 127.0.0.1";
            let id = create_ansi(ping, false, CREATE_NO_WINDOW)?;
            more.extend(["--left-running".to_owned(), id.to_string()]);
            if let Some(file) = &options.hide {
                // Windows allows this also for a library that is loaded.
                let mut hidden = file.clone().into_os_string();
                hidden.push(".hidden");
                std::fs::rename(file, hidden)
                    .map_err(|e| format!("cannot rename {}: {e}", file.display()))?;
            }
        }
        if n % 2 == 1 {
            // This is CreateProcessW.
            let program = std::env::current_exe().map_err(|e| format!("my own path: {e}"))?;
            Command::new(program)
                .args(arguments)
                .args(more)
                .spawn()
                .map_err(|e| format!("cannot start myself: {e}"))?;
        } else {
            let typed = unsafe { GetCommandLineA() };
            let typed = unsafe { typed.as_bytes() };
            let line = [typed, b" ", more.join(" ").as_bytes()].concat();
            create_ansi(&line, true, PROCESS_CREATION_FLAGS(0))?;
        }
        Ok(())
    }

    /// In a made-up SteamVR: starts the server beside `vrstartup.exe` or the made-up Steam.
    pub fn server(own: &Path) -> Result<(), String> {
        Command::new(own.with_file_name("vrserver.exe"))
            .args(["--plain", "--hidden"])
            // Our console would stay open as long as the server runs.
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map(drop)
            .map_err(|e| format!("cannot start vrserver.exe: {e}"))
    }

    /// Returns the process id.
    fn create_ansi(
        line: &[u8],
        inherit: bool,
        flags: PROCESS_CREATION_FLAGS,
    ) -> Result<u32, String> {
        let mut text = [line, b"\0"].concat();
        let startup = STARTUPINFOA {
            cb: size_of::<STARTUPINFOA>() as u32,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessA(
                PCSTR::null(),
                Some(PSTR(text.as_mut_ptr())),
                None,
                None,
                inherit,
                flags,
                None,
                PCSTR::null(),
                &startup,
                &mut process,
            )
            .map_err(|e| format!("CreateProcessA {}: {e}", String::from_utf8_lossy(line)))?;
            let _ = CloseHandle(process.hThread);
            let _ = CloseHandle(process.hProcess);
        }
        Ok(process.dwProcessId)
    }
}

#[cfg(any(windows, test))]
mod options {
    use std::path::PathBuf;

    use oxivr_core::names::after_first_argument;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Suite {
        Load,
        Core,
        Picture,
        Room,
        StaleIndex,
        VisibleGated,
        AlwaysSending,
        NoHeadset,
        Follow,
        Vibrate,
        DisplayLost,
        SessionLost,
        RuntimeGone,
        RuntimeGoneShutdown,
    }

    #[derive(Debug, PartialEq)]
    pub enum Mode {
        Suite(Suite),
        Scene,
        Room,
        Play,
        /// A game without LibOVR, or with only the first steps of one.
        Plain,
        ProbeGpu,
        /// Compares the library with the original's rules and writes the answers to this file.
        Measure(PathBuf),
    }

    /// The graphics API of the game.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Graphics {
        D3D11,
        D3D12,
        OpenGl,
        Vulkan,
        /// A game that does not ask LibOVR for the extensions it needs.
        VulkanNoExtensions,
    }

    impl Graphics {
        const ALL: [Self; 5] = [
            Self::D3D11,
            Self::D3D12,
            Self::OpenGl,
            Self::Vulkan,
            Self::VulkanNoExtensions,
        ];

        pub fn name(self) -> &'static str {
            match self {
                Self::D3D11 => "d3d11",
                Self::D3D12 => "d3d12",
                Self::OpenGl => "opengl",
                Self::Vulkan => "vulkan",
                Self::VulkanNoExtensions => "vulkan-no-extensions",
            }
        }
    }

    /// How far a game of `--plain` goes with LibOVR.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Reach {
        Library,
        Session,
        Picture,
    }

    #[derive(Debug, PartialEq)]
    pub struct Options {
        pub mode: Mode,
        pub graphics: Graphics,
        pub minor: u32,
        /// Without it the report goes to stdout.
        pub report: Option<PathBuf>,
        /// Time limit of the suites that run until `ShouldQuit`.
        pub seconds: u64,
        pub check_signature: bool,
        /// Load exactly this file instead of the one that a game finds.
        pub library: Option<PathBuf>,
        /// Only this group of the suite `core`.
        pub group: Option<String>,
        /// Leave out what the measuring mode must not do to Meta's library; see `Report::allows`.
        pub gentle: bool,
        /// How many times the program starts itself before it does its work.
        pub starts: u32,
        /// Given by the starter before: the exit code of its 32-bit program.
        pub child_code: Option<i32>,
        /// Given by the starter before: the process id of a program that still runs.
        pub left_running: Option<u32>,
        /// The last starter renames this file to `<file>.hidden` before it starts the game.
        pub hide: Option<PathBuf>,
        /// Only for `--plain`: do the steps up to this one.
        pub reach: Option<Reach>,
        /// Only for `--plain`: the window exists, but nobody sees it.
        pub hidden: bool,
        /// Only for `--plain`: end at once with this code, without a window.
        pub exit: Option<i32>,
    }

    /// The raw command line behind `--as-user`, which counts only as the first argument.
    pub fn as_user(raw: &[u16]) -> Option<&[u16]> {
        let arguments = after_first_argument(raw);
        let command = after_first_argument(arguments);
        let first = String::from_utf16_lossy(&arguments[..arguments.len() - command.len()]);
        (first.trim_end() == "--as-user").then_some(command)
    }

    pub fn parse(arguments: &[String]) -> Result<Options, String> {
        let (mut auto, mut scene, mut room) = (false, false, false);
        let (mut play, mut plain, mut probe_gpu) = (false, false, false);
        let (mut suite, mut measure) = (None, None);
        let mut options = Options {
            mode: Mode::Scene,
            graphics: Graphics::D3D11,
            minor: 64,
            report: None,
            seconds: 10,
            check_signature: false,
            library: None,
            group: None,
            gentle: false,
            starts: 0,
            child_code: None,
            left_running: None,
            hide: None,
            reach: None,
            hidden: false,
            exit: None,
        };
        let mut rest = arguments.iter();
        while let Some(name) = rest.next() {
            // The next argument is the value, also when it starts with `-`.
            let mut value = || rest.next().ok_or_else(|| format!("{name} needs a value"));
            match name.as_str() {
                "--auto" => auto = true,
                "--scene" => scene = true,
                "--room" => room = true,
                "--play" => play = true,
                "--plain" => plain = true,
                "--probe-gpu" => probe_gpu = true,
                "--check-signature" => options.check_signature = true,
                "--gentle" => options.gentle = true,
                "--library" => options.library = Some(value()?.into()),
                "--group" => options.group = Some(value()?.clone()),
                "--measure" => measure = Some(value()?.into()),
                "--suite" => suite = Some(parse_suite(value()?)?),
                "--graphics" => {
                    let value = value()?;
                    let named = Graphics::ALL.into_iter().find(|api| api.name() == value);
                    options.graphics = named.ok_or_else(|| format!("unknown graphics {value}"))?;
                }
                "--minor" => options.minor = number(name, value()?)?,
                "--seconds" => options.seconds = number(name, value()?)?,
                "--starts" => options.starts = number(name, value()?)?,
                "--child-code" => options.child_code = Some(number(name, value()?)?),
                "--left-running" => options.left_running = Some(number(name, value()?)?),
                "--hide" => options.hide = Some(value()?.into()),
                "--reach" => {
                    options.reach = Some(match value()?.as_str() {
                        "library" => Reach::Library,
                        "session" => Reach::Session,
                        "picture" => Reach::Picture,
                        other => return Err(format!("unknown step {other}")),
                    });
                }
                "--hidden" => options.hidden = true,
                "--exit" => options.exit = Some(number(name, value()?)?),
                "--report" => options.report = Some(value()?.into()),
                // No effect: the text only appears in `arguments` of the report.
                "--echo" => {
                    value()?;
                }
                _ => return Err(format!("unknown option {name}")),
            }
        }
        options.mode = match (auto, scene, room, play, plain, probe_gpu, measure, suite) {
            (true, false, false, false, false, false, None, Some(suite)) => Mode::Suite(suite),
            (false, true, false, false, false, false, None, None) => Mode::Scene,
            (false, false, true, false, false, false, None, None) => Mode::Room,
            (false, false, false, true, false, false, None, None) => Mode::Play,
            (false, false, false, false, true, false, None, None) => Mode::Plain,
            (false, false, false, false, false, true, None, None) => Mode::ProbeGpu,
            (false, false, false, false, false, false, Some(file), None) => Mode::Measure(file),
            _ => {
                return Err(
                    "use --auto --suite <name>, --scene, --room, --play, --plain, --probe-gpu \
                            or --measure <file>"
                        .into(),
                );
            }
        };
        if (options.group.is_some() || options.gentle) && options.mode != Mode::Suite(Suite::Core) {
            return Err("--group and --gentle need the suite core".into());
        }
        if (options.reach.is_some() || options.hidden || options.exit.is_some())
            && options.mode != Mode::Plain
        {
            return Err("--reach, --hidden and --exit need --plain".into());
        }
        if options.mode == Mode::Suite(Suite::Follow) && options.report.is_none() {
            return Err("the suite follow needs --report".into());
        }
        Ok(options)
    }

    fn parse_suite(name: &str) -> Result<Suite, String> {
        Ok(match name {
            "load" => Suite::Load,
            "core" => Suite::Core,
            "picture" => Suite::Picture,
            "room" => Suite::Room,
            "stale-index" => Suite::StaleIndex,
            "visible-gated" => Suite::VisibleGated,
            "always-sending" => Suite::AlwaysSending,
            "no-headset" => Suite::NoHeadset,
            "follow" => Suite::Follow,
            "vibrate" => Suite::Vibrate,
            "display-lost" => Suite::DisplayLost,
            "session-lost" => Suite::SessionLost,
            "runtime-gone" => Suite::RuntimeGone,
            "runtime-gone-shutdown" => Suite::RuntimeGoneShutdown,
            _ => return Err(format!("unknown suite {name}")),
        })
    }

    fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T, String> {
        value
            .parse()
            .map_err(|_| format!("{name} needs a number, not {value}"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn parse_line(line: &[&str]) -> Result<Options, String> {
            parse(&line.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        }

        #[test]
        fn suite_with_all_options() {
            let line = [
                "--auto",
                "--suite",
                "visible-gated",
                "--minor",
                "37",
                "--report",
                "a b.json",
                "--seconds",
                "150",
                "--graphics",
                "vulkan-no-extensions",
                "--check-signature",
                "--echo",
                "--scene",
                "--echo",
                "say \"hi\"",
            ];
            assert_eq!(
                parse_line(&line),
                Ok(Options {
                    mode: Mode::Suite(Suite::VisibleGated),
                    graphics: Graphics::VulkanNoExtensions,
                    minor: 37,
                    report: Some("a b.json".into()),
                    seconds: 150,
                    check_signature: true,
                    library: None,
                    group: None,
                    gentle: false,
                    starts: 0,
                    child_code: None,
                    left_running: None,
                    hide: None,
                    reach: None,
                    hidden: false,
                    exit: None,
                })
            );
        }

        #[test]
        fn starters_add_their_options_at_the_end() {
            let line = ["--scene", "--starts", "2"];
            assert_eq!(parse_line(&line).unwrap().starts, 2);
            let more = ["--starts", "0", "--child-code", "7", "--left-running", "99"];
            let options = parse_line(&[&line[..], &more].concat()).unwrap();
            assert_eq!(options.starts, 0);
            assert_eq!(options.child_code, Some(7));
            assert_eq!(options.left_running, Some(99));
        }

        #[test]
        fn a_game_without_libovr_behind_a_starter() {
            let line = ["--plain", "--starts", "1", "--hide", "C:\\x y\\oxivr.dll"];
            let options = parse_line(&line).unwrap();
            assert_eq!(options.mode, Mode::Plain);
            assert_eq!(options.starts, 1);
            assert_eq!(options.hide, Some("C:\\x y\\oxivr.dll".into()));
            assert_eq!(parse_line(&["--plain"]).unwrap().hide, None);
        }

        #[test]
        fn a_game_of_the_window_tests() {
            let options = parse_line(&["--plain"]).unwrap();
            assert_eq!(
                (options.reach, options.hidden, options.exit),
                (None, false, None)
            );
            for (name, reach) in [
                ("library", Reach::Library),
                ("session", Reach::Session),
                ("picture", Reach::Picture),
            ] {
                let options = parse_line(&["--plain", "--reach", name, "--hidden"]).unwrap();
                assert_eq!(options.mode, Mode::Plain);
                assert_eq!((options.reach, options.hidden), (Some(reach), true));
            }
            let options = parse_line(&["--plain", "--exit", "12"]).unwrap();
            assert_eq!(options.exit, Some(12));
        }

        #[test]
        fn a_program_as_an_ordinary_user() {
            let command = |line: &str| {
                let raw: Vec<u16> = line.encode_utf16().collect();
                as_user(&raw).map(String::from_utf16_lossy)
            };
            for (line, expected) in [
                (
                    r#"t.exe --as-user "C:\x y\a.exe" -v "say \"hi\"" "#,
                    r#""C:\x y\a.exe" -v "say \"hi\"" "#,
                ),
                (r#""C:\x y\t.exe"  --as-user  a.exe"#, "a.exe"),
                ("t.exe --as-user", ""),
            ] {
                assert_eq!(command(line).as_deref(), Some(expected), "{line}");
            }
            for line in [
                "t.exe",
                "t.exe --as-users a.exe",
                "t.exe --plain --as-user a.exe",
            ] {
                assert_eq!(command(line), None, "{line}");
            }
        }

        #[test]
        fn measuring() {
            let line = ["--measure", "a b.txt", "--library", "C:\\x y.dll"];
            let options = parse_line(&line).unwrap();
            assert_eq!(options.mode, Mode::Measure("a b.txt".into()));
            assert_eq!(options.library, Some("C:\\x y.dll".into()));
            assert!(!options.gentle);

            let one = ["--auto", "--suite", "core", "--group", "vulkan: NULL"];
            let options = parse_line(&[&one[..], &["--gentle"]].concat()).unwrap();
            assert_eq!(options.mode, Mode::Suite(Suite::Core));
            assert_eq!(options.group.as_deref(), Some("vulkan: NULL"));
            assert!(options.gentle);
        }

        #[test]
        fn other_modes() {
            let picture = parse_line(&["--auto", "--suite", "picture"]).unwrap();
            assert_eq!(picture.mode, Mode::Suite(Suite::Picture));
            let room = parse_line(&["--auto", "--suite", "room"]).unwrap();
            assert_eq!(room.mode, Mode::Suite(Suite::Room));
            let vibrate = parse_line(&["--auto", "--suite", "vibrate"]).unwrap();
            assert_eq!(vibrate.mode, Mode::Suite(Suite::Vibrate));
            for (name, suite) in [
                ("display-lost", Suite::DisplayLost),
                ("session-lost", Suite::SessionLost),
                ("runtime-gone", Suite::RuntimeGone),
                ("runtime-gone-shutdown", Suite::RuntimeGoneShutdown),
            ] {
                let options = parse_line(&["--auto", "--suite", name]).unwrap();
                assert_eq!(options.mode, Mode::Suite(suite));
            }
            assert_eq!(parse_line(&["--room"]).unwrap().mode, Mode::Room);
            assert_eq!(parse_line(&["--play"]).unwrap().mode, Mode::Play);
            assert_eq!(parse_line(&["--scene"]).unwrap().mode, Mode::Scene);
            assert_eq!(parse_line(&["--probe-gpu"]).unwrap().mode, Mode::ProbeGpu);
        }

        #[test]
        fn graphics_apis() {
            let graphics = |line: &[&str]| parse_line(line).unwrap().graphics;
            assert_eq!(graphics(&["--room"]), Graphics::D3D11);
            for (name, expected) in [
                ("d3d11", Graphics::D3D11),
                ("d3d12", Graphics::D3D12),
                ("opengl", Graphics::OpenGl),
                ("vulkan", Graphics::Vulkan),
            ] {
                assert_eq!(graphics(&["--room", "--graphics", name]), expected);
            }
        }

        #[test]
        fn bad_lines_are_refused() {
            for line in [
                &[][..],
                &["--auto"],
                &["--suite", "core"],
                &["--auto", "--suite", "other"],
                &["--auto", "--suite", "core", "--echo"],
                &["--auto", "--suite", "core", "--minor", "x"],
                &["--scene", "--starts", "-1"],
                &["--auto", "--suite", "core", "--scene"],
                &["--auto", "--suite", "room", "--room"],
                &["--scene", "--room"],
                &["--room", "--play"],
                &["--plain", "--scene"],
                &["--plain", "--starts", "1", "--hide"],
                &["--plain", "--reach"],
                &["--plain", "--reach", "Library"],
                &["--plain", "--exit", "x"],
                &["--scene", "--reach", "library"],
                &["--scene", "--hidden"],
                &["--scene", "--exit", "0"],
                // Only the first argument may ask for another user.
                &["--plain", "--as-user", "a.exe"],
                &["--auto", "--suite", "follow"],
                &["--scene", "--unknown"],
                &["--measure"],
                &["--measure", "a.txt", "--scene"],
                &["--measure", "a.txt", "--auto", "--suite", "core"],
                &["--measure", "a.txt", "--group", "time"],
                &["--measure", "a.txt", "--gentle"],
                &["--scene", "--gentle"],
                &["--auto", "--suite", "picture", "--group", "time"],
                &["--auto", "--suite", "core", "--group"],
                &["--scene", "--library"],
                &["--scene", "word"],
                &["--scene", "--graphics"],
                &["--scene", "--graphics", "D3D11"],
            ] {
                assert!(parse_line(line).is_err(), "{line:?}");
            }
        }
    }
}

/// The geometry a game needs: poses, the projection and places in the picture.
#[cfg(any(windows, test))]
mod math {
    use oxivr_core::abi::{FovPort, Octilinear, Posef, Quatf, Recti, Sizei, Vector3f};

    /// By rows, for column vectors.
    pub type Matrix = [[f32; 4]; 4];

    fn multiply(a: Quatf, b: Quatf) -> Quatf {
        Quatf {
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        }
    }

    fn conjugate(q: Quatf) -> Quatf {
        Quatf {
            x: -q.x,
            y: -q.y,
            z: -q.z,
            w: q.w,
        }
    }

    pub fn rotate(q: Quatf, v: Vector3f) -> Vector3f {
        let pure = Quatf {
            x: v.x,
            y: v.y,
            z: v.z,
            w: 0.0,
        };
        let r = multiply(multiply(q, pure), conjugate(q));
        Vector3f {
            x: r.x,
            y: r.y,
            z: r.z,
        }
    }

    /// The pose `child`, given relative to `parent`, in the space of `parent`.
    pub fn compose(parent: Posef, child: Posef) -> Posef {
        let moved = rotate(parent.orientation, child.position);
        Posef {
            orientation: multiply(parent.orientation, child.orientation),
            position: Vector3f {
                x: parent.position.x + moved.x,
                y: parent.position.y + moved.y,
                z: parent.position.z + moved.z,
            },
        }
    }

    pub fn invert(pose: Posef) -> Posef {
        let orientation = conjugate(pose.orientation);
        let p = rotate(orientation, pose.position);
        Posef {
            orientation,
            position: Vector3f {
                x: -p.x,
                y: -p.y,
                z: -p.z,
            },
        }
    }

    /// Scales first, then applies the pose.
    pub fn matrix(pose: Posef, scale: Vector3f) -> Matrix {
        let axis = |x, y, z| rotate(pose.orientation, Vector3f { x, y, z });
        let (x, y, z) = (
            axis(scale.x, 0.0, 0.0),
            axis(0.0, scale.y, 0.0),
            axis(0.0, 0.0, scale.z),
        );
        let p = pose.position;
        [
            [x.x, y.x, z.x, p.x],
            [x.y, y.y, z.y, p.y],
            [x.z, y.z, z.z, p.z],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// Direct3D projection of a view that looks along -Z.
    pub fn projection(fov: FovPort, near: f32, far: f32) -> Matrix {
        let (width, height, depth) = (fov.left + fov.right, fov.up + fov.down, far - near);
        [
            [2.0 / width, 0.0, (fov.right - fov.left) / width, 0.0],
            [0.0, 2.0 / height, (fov.up - fov.down) / height, 0.0],
            [0.0, 0.0, -far / depth, -near * far / depth],
            [0.0, 0.0, -1.0, 0.0],
        ]
    }

    pub fn product(a: Matrix, b: Matrix) -> Matrix {
        std::array::from_fn(|row| {
            std::array::from_fn(|column| (0..4).map(|i| a[row][i] * b[i][column]).sum())
        })
    }

    /// Left, top, right and bottom pixel of a square of 0.06 x 0.06 tangent units. `centre` is
    /// given in tangents to the right of and above the view direction.
    pub fn square(fov: FovPort, size: Sizei, centre: [f32; 2]) -> [i32; 4] {
        let x = |tan: f32| ((fov.left + tan) / (fov.left + fov.right) * size.w as f32) as i32;
        let y = |tan: f32| ((fov.up - tan) / (fov.up + fov.down) * size.h as f32) as i32;
        let [right, up] = centre;
        [x(right - 0.03), y(up + 0.03), x(right + 0.03), y(up - 0.03)]
    }

    // The way of a point from a layer to a pixel of the mirror texture. The library follows rays
    // the other way.

    pub const fn at(x: f32, y: f32, z: f32) -> Posef {
        Posef {
            position: Vector3f { x, y, z },
            ..Posef::IDENTITY
        }
    }

    /// A turn to the left about the vertical axis.
    pub fn yaw(degrees: f32) -> Posef {
        let (y, w) = (degrees.to_radians() / 2.0).sin_cos();
        let orientation = Quatf {
            y,
            w,
            ..Default::default()
        };
        Posef {
            orientation,
            ..Posef::IDENTITY
        }
    }

    /// A turn upwards about the axis to the right.
    pub fn pitch(degrees: f32) -> Posef {
        let (x, w) = (degrees.to_radians() / 2.0).sin_cos();
        let orientation = Quatf {
            x,
            w,
            ..Default::default()
        };
        Posef {
            orientation,
            ..Posef::IDENTITY
        }
    }

    /// The pose that the point between the eyes has when the player looks straight ahead: the head
    /// turns about the neck until only its yaw is left.
    pub fn level(eyes: Posef) -> Posef {
        let ahead = rotate(
            eyes.orientation,
            Vector3f {
                x: 0.0,
                y: 0.0,
                z: -1.0,
            },
        );
        let heading = yaw((-ahead.x).atan2(-ahead.z).to_degrees());
        let neck = Posef {
            position: compose(eyes, at(0.0, -0.075, 0.0805)).position,
            ..heading
        };
        compose(neck, at(0.0, 0.075, -0.0805))
    }

    /// The tangents to the right of and above the view direction at which a view sees a point.
    pub fn tangent(view: Posef, point: Vector3f) -> [f32; 2] {
        let p = compose(invert(view), at(point.x, point.y, point.z)).position;
        [p.x / -p.z, p.y / -p.z]
    }

    /// The tangents at a part of a view: 0, 0 is the upper left corner and 1, 1 the lower right.
    pub fn tangent_at(fov: FovPort, [u, v]: [f32; 2]) -> [f32; 2] {
        [
            u * (fov.left + fov.right) - fov.left,
            fov.up - v * (fov.up + fov.down),
        ]
    }

    /// The pixel of a picture that shows a view in the rectangle `part`.
    pub fn pixel(fov: FovPort, part: Recti, [right, up]: [f32; 2]) -> [i32; 2] {
        let x = (fov.left + right) / (fov.left + fov.right) * part.size.w as f32;
        let y = (fov.up - up) / (fov.up + fov.down) * part.size.h as f32;
        [part.pos.x + x.floor() as i32, part.pos.y + y.floor() as i32]
    }

    /// The part of a view that fills a picture of another shape without bars.
    pub fn crop(fov: FovPort, size: Sizei) -> FovPort {
        let wanted = size.w as f32 / size.h as f32;
        let own = (fov.left + fov.right) / (fov.up + fov.down);
        let (across, along) = ((wanted / own).min(1.0), (own / wanted).min(1.0));
        FovPort {
            up: fov.up * along,
            down: fov.down * along,
            left: fov.left * across,
            right: fov.right * across,
        }
    }

    /// The point of a quad at a part of its picture.
    pub fn quad_point(centre: Posef, [width, height]: [f32; 2], [u, v]: [f32; 2]) -> Vector3f {
        compose(centre, at((u - 0.5) * width, (0.5 - v) * height, 0.0)).position
    }

    /// The point of a cylinder at a part of its picture.
    pub fn cylinder_point(
        centre: Posef,
        radius: f32,
        angle: f32,
        aspect: f32,
        [u, v]: [f32; 2],
    ) -> Vector3f {
        let (sin, cos) = ((u - 0.5) * angle).sin_cos();
        let height = radius * angle / aspect;
        let place = at(radius * sin, (0.5 - v) * height, -radius * cos);
        compose(centre, place).position
    }

    /// The texel, counted from the corner of the viewport, that an octilinear layer shows at a
    /// place in clip coordinates.
    pub fn octilinear(layout: &Octilinear, [x, y]: [f32; 2]) -> [f32; 2] {
        let (warp_x, size_x) = if x < 0.0 {
            (layout.warp_left, layout.size_left)
        } else {
            (layout.warp_right, layout.size_right)
        };
        let (warp_y, size_y) = if y < 0.0 {
            (layout.warp_down, layout.size_down)
        } else {
            (layout.warp_up, layout.size_up)
        };
        let w = 1.0 + x.abs() * warp_x + y.abs() * warp_y;
        [
            layout.size_left + x / w * (1.0 + warp_x) * size_x,
            layout.size_up - y / w * (1.0 + warp_y) * size_y,
        ]
    }

    /// Linear light 0..1 as a byte of an `_SRGB` format.
    pub fn srgb(linear: f32) -> u8 {
        let value = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (value * 255.0).round() as u8
    }

    #[cfg(test)]
    mod tests {
        use oxivr_core::abi::Vector2i;

        use super::*;

        const FOV: FovPort = FovPort {
            up: 1.1,
            down: 1.15,
            left: 1.2,
            right: 0.95,
        };

        fn vector(x: f32, y: f32, z: f32) -> Vector3f {
            Vector3f { x, y, z }
        }

        fn near(a: Vector3f, b: Vector3f) -> bool {
            (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5
        }

        fn left_turn(position: Vector3f) -> Posef {
            let half = std::f32::consts::FRAC_1_SQRT_2;
            Posef {
                orientation: Quatf {
                    x: 0.0,
                    y: half,
                    z: 0.0,
                    w: half,
                },
                position,
            }
        }

        #[test]
        fn poses() {
            let head = left_turn(vector(1.0, 2.0, 3.0));
            // Turned 90 degrees to the left, "ahead" is -X and "right" is -Z.
            assert!(near(
                rotate(head.orientation, vector(0.0, 0.0, -1.0)),
                vector(-1.0, 0.0, 0.0)
            ));
            let eye = Posef {
                position: vector(0.5, 0.0, 0.0),
                ..Posef::IDENTITY
            };
            assert!(near(compose(head, eye).position, vector(1.0, 2.0, 2.5)));
            assert!(near(
                compose(invert(head), head).position,
                vector(0.0, 0.0, 0.0)
            ));
            let m = matrix(head, vector(2.0, 1.0, 1.0));
            assert!(near(
                vector(m[0][0] + m[0][3], m[1][0] + m[1][3], m[2][0] + m[2][3]),
                vector(1.0, 2.0, 1.0)
            ));
        }

        #[test]
        fn a_level_head() {
            let head = compose(at(1.0, 2.0, 3.0), yaw(-140.0));
            let level_head = level(head);
            assert!(near(level_head.position, head.position));
            let (a, b) = (level_head.orientation, head.orientation);
            assert!((a.y - b.y).abs() < 1e-5 && (a.w - b.w).abs() < 1e-5);

            // From the lengths 0.075 and 0.0805: 30 degrees down, and the same turned to the left.
            let moved = level(pitch(-30.0)).position;
            assert!((moved.y - 0.0503).abs() < 1e-4 && (moved.z - 0.0267).abs() < 1e-4);
            let turned = level(compose(yaw(90.0), pitch(-30.0)));
            let expected = vector(moved.z, moved.y, 0.0);
            assert!(near(turned.position, expected));
            assert!((turned.orientation.y - yaw(90.0).orientation.y).abs() < 1e-5);
        }

        #[test]
        fn projection_reaches_the_edges() {
            let p = projection(FOV, 0.1, 10.0);
            let project = |x: f32, y: f32, z: f32| {
                let row = |r: usize| p[r][0] * x + p[r][1] * y + p[r][2] * z + p[r][3];
                vector(row(0) / row(3), row(1) / row(3), row(2) / row(3))
            };
            // Upper right corner on the near plane, lower left corner on the far plane.
            assert!(near(project(0.095, 0.11, -0.1), vector(1.0, 1.0, 0.0)));
            assert!(near(project(-12.0, -11.5, -10.0), vector(-1.0, -1.0, 1.0)));
            assert_eq!(
                product(matrix(Posef::IDENTITY, vector(1.0, 1.0, 1.0)), p),
                p
            );
        }

        #[test]
        fn a_point_on_its_way_to_the_mirror() {
            let close = |a: [f32; 2], b: [f32; 2]| {
                assert!(
                    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01,
                    "{a:?} is not {b:?}"
                );
            };
            // Turned to the left, the view looks along -X, and -Z is on its right.
            let view = left_turn(vector(1.0, 2.0, 3.0));
            close(tangent(view, vector(-1.0, 3.0, 2.0)), [0.5, 0.5]);
            assert!(near(
                rotate(yaw(90.0).orientation, vector(0.0, 0.0, -1.0)),
                vector(-1.0, 0.0, 0.0)
            ));
            assert!(near(
                rotate(pitch(90.0).orientation, vector(0.0, 0.0, -1.0)),
                vector(0.0, 1.0, 0.0)
            ));
            close(tangent_at(FOV, [0.0, 0.0]), [-1.2, 1.1]);
            close(tangent_at(FOV, [1.0, 1.0]), [0.95, -1.15]);

            let ahead = at(0.0, 0.0, -2.0);
            assert!(near(
                quad_point(ahead, [1.0, 0.5], [0.0, 0.0]),
                vector(-0.5, 0.25, -2.0)
            ));
            let half = std::f32::consts::FRAC_PI_2;
            // From the middle of the arc a quarter turn to the right, at the lower edge.
            assert!(near(
                cylinder_point(ahead, 2.0, 2.0 * half, half, [1.0, 1.0]),
                vector(2.0, -2.0, -2.0)
            ));
        }

        #[test]
        fn pixels_of_a_cropped_view() {
            let part = |w, h| Recti {
                pos: Vector2i { x: 100, y: 0 },
                size: Sizei { w, h },
            };
            assert_eq!(pixel(FOV, part(215, 225), [0.005, -0.005]), [220, 110]);
            assert_eq!(pixel(FOV, part(215, 225), [-1.195, 1.095]), [100, 0]);

            // 2.15 x 2.25 tangents in a picture that is twice as wide as high.
            let wide = crop(FOV, Sizei { w: 200, h: 100 });
            assert_eq!((wide.left, wide.right), (FOV.left, FOV.right));
            assert!((wide.up + wide.down - 1.075).abs() < 1e-5);
            assert!((wide.up / wide.down - FOV.up / FOV.down).abs() < 1e-5);
            let tall = crop(FOV, Sizei { w: 100, h: 200 });
            assert_eq!((tall.up, tall.down), (FOV.up, FOV.down));
            assert!((tall.left + tall.right - 1.125).abs() < 1e-5);
            assert!((tall.left / tall.right - FOV.left / FOV.right).abs() < 1e-5);
        }

        #[test]
        fn octilinear_texels() {
            let layout = Octilinear {
                warp_left: 2.0,
                warp_right: 1.5,
                warp_up: 1.0,
                warp_down: 3.0,
                size_left: 200.0,
                size_right: 240.0,
                size_up: 220.0,
                size_down: 180.0,
            };
            let close = |place, expected: [f32; 2]| {
                let texel = octilinear(&layout, place);
                assert!(
                    (texel[0] - expected[0]).abs() < 0.01 && (texel[1] - expected[1]).abs() < 0.01,
                    "{texel:?} is not {expected:?}"
                );
            };
            close([0.0, 0.0], [200.0, 220.0]);
            close([-1.0, 0.0], [0.0, 220.0]);
            close([1.0, 0.0], [440.0, 220.0]);
            close([0.0, 1.0], [200.0, 0.0]);
            close([0.0, -1.0], [200.0, 400.0]);
            // w = 1 + 0.3 * 1.5 + 0.3 * 1.0 = 1.75
            close([0.3, 0.3], [302.857, 144.571]);
        }

        #[test]
        fn srgb_bytes() {
            assert_eq!([0.0, 0.002, 0.5, 1.0].map(srgb), [0, 7, 188, 255]);
        }

        #[test]
        fn square_is_right_of_and_above_the_view_direction() {
            let [left, top, right, bottom] = square(FOV, Sizei { w: 512, h: 512 }, [0.3, 0.2]);
            // (1.2 + 0.3) / 2.15 * 512 and (1.1 - 0.2) / 2.25 * 512
            assert!(((left + right) as f32 / 2.0 - 357.2).abs() < 1.5);
            assert!(((top + bottom) as f32 / 2.0 - 204.8).abs() < 1.5);
            assert!(right - left >= 13 && bottom - top >= 13);
        }
    }
}
