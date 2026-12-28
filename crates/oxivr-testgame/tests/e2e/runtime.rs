//! Starts from the window on the simulator XRMimic, up to the picture in the headset.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use crate::library::{Sandbox, copy, reg, registry_text, same_file, write};
use crate::run::{Decoy, oculus, read, target};
use crate::screen::{By, Window, modules, wait};
use crate::window::{App, FAILED, NOW, SESSION_MADE, WAITS, cover};
use crate::{trace, xr};

/// The name of the library that games look for.
const LIBOVR: &str = "LibOVRRT64_1.dll";
/// The steps of a start that waits for the headset.
const WAITING: [&str; 4] = [WAITS, WAITS, WAITS, NOW];

/// The library of XRMimic, from the manifest that `ci/setup-windows.ps1` has written.
fn simulator() -> PathBuf {
    let manifest = fs::read(target().join("xrmimic-runtime.json")).expect("a folder with XRMimic");
    let manifest: Value = serde_json::from_slice(&manifest).unwrap();
    manifest["runtime"]["library_path"].as_str().unwrap().into()
}

impl Sandbox {
    /// With the settings of the simulator for everything that the window starts.
    fn with_simulator(test: &str) -> Self {
        let sandbox = Self::new(test);
        // No window and no graphics device of its own.
        sandbox.set("XRMIMIC_WINDOW", "off");
        sandbox.set("XRMIMIC_CONTROL", "127.0.0.1:0");
        for (name, file) in [
            ("XRMIMIC_DEVICE_FILE", "device.ini"),
            ("XRMIMIC_LOG", "xrmimic.log"),
            ("XRMIMIC_TRACE_FILE", "trace.txt"),
            ("XRMIMIC_CONTROL_FILE", "control.txt"),
            ("XR_CORE_VALIDATION_FILE_NAME", "validation.txt"),
        ] {
            let file = sandbox.data.join(file);
            sandbox.set(name, file.to_str().unwrap());
        }
        sandbox.connect_headset(true);
        sandbox
    }

    /// For the programs that start from now on.
    fn connect_headset(&self, is_connected: bool) {
        let device = format!("{}headset={}\n", xr::DEVICE, u8::from(is_connected));
        write(&self.data.join("device.ini"), device);
    }

    /// How often a program has asked the simulator for a headset, whatever the answer was.
    fn questions(&self) -> usize {
        if !self.data.join("trace.txt").exists() {
            return 0;
        }
        let calls = trace::read(&read(&self.data, "trace.txt")).unwrap();
        calls
            .iter()
            .filter(|call| call.name == "xrGetSystem")
            .count()
    }
}

/// Starts the game from the window and waits for its picture in the headset. The game must have
/// OxiVR, and the runtime its own library with the name that games look for.
#[track_caller]
fn play_with_both_libraries(sandbox: &Sandbox, app: &App, runtime: &Path) -> Window {
    app.open_game("A Game");
    app.wait_for_picture();
    let game = sandbox.wait_for_game();
    let modules = modules(game.process());
    for library in [target().join("oxivr.dll"), runtime.to_owned()] {
        let is_there = modules.iter().any(|module| same_file(module, &library));
        assert!(is_there, "no {}: {modules:#?}", library.display());
    }
    let log = sandbox.logs("Game-");
    assert!(log.contains("it gets OxiVR"), "{log}");
    assert!(log.contains("the OpenXR runtime loads "), "{log}");
    let calls = trace::read(&read(&sandbox.data, "trace.txt")).unwrap();
    assert!(trace::named(&calls, "xrEndFrame").count() > 0);
    game
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn steps_to_the_picture() {
    let sandbox = Sandbox::with_simulator("runtime-steps");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let (session, picture) = ("--plain --reach session", "--plain --reach picture");
    sandbox.install(&library, "a-session", "Session.exe", session);
    sandbox.install(&library, "b-picture", "Picture.exe", picture);
    cover("a-session", [200, 150, 60]);
    cover("b-picture", [40, 160, 150]);
    sandbox.default_runtime(&sandbox.runtime("XRMimic", &simulator()));
    let app = App::open(&sandbox);

    app.open_game("A Session");
    app.wait_for_steps(SESSION_MADE);
    app.find(&[By::Id("show")]);
    app.picture("start-with-show-dark");
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.back();

    app.open_game("B Picture");
    app.wait_for_picture();
    app.picture("running-dark");
    app.back();
    app.wait_for_rows(&[("A Session", ""), ("B Picture", "Running")]);
    app.open_game("B Picture");
    app.wait_for_picture();
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn a_runtime_with_the_name_of_libovr() {
    let sandbox = Sandbox::with_simulator("runtime-name-of-libovr");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach picture");
    let runtime = sandbox.runtime_folder("Same name").join(LIBOVR);
    copy(&simulator(), &runtime);
    let manifest = sandbox.runtime("Same name", &runtime);
    let app = App::open(&sandbox);
    app.press("runtime");
    app.pick("Same name");
    app.wait_for_runtime("Same name");
    play_with_both_libraries(&sandbox, &app, &runtime).close_program();
    app.wait_for_a_good_end();
    let line = format!("the OpenXR runtime is {}\n", manifest.display());
    assert!(sandbox.logs("oxivr-launch-").contains(&line));
    app.close();
}

/// Another library in the place of Meta's one. Afterwards the decoy is back, also after a failure.
struct InMetasPlace {
    file: PathBuf,
    decoy: PathBuf,
}

impl InMetasPlace {
    fn new(library: &Path) -> Self {
        let _decoy = Decoy::new();
        let file = oculus().join(r"Support\oculus-runtime").join(LIBOVR);
        let decoy = file.with_extension("decoy");
        fs::rename(&file, &decoy).unwrap();
        let place = Self { file, decoy };
        copy(library, &place.file);
        place
    }
}

impl Drop for InMetasPlace {
    fn drop(&mut self) {
        let _ = fs::rename(&self.decoy, &self.file);
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn a_runtime_in_the_very_place_that_games_ask() {
    // Before the sandbox, whose end ends the programs that have the file open.
    let place = InMetasPlace::new(&simulator());
    let sandbox = Sandbox::with_simulator("runtime-place-of-libovr");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach picture");
    sandbox.default_runtime(&sandbox.runtime("Same place", &place.file));
    let app = App::open(&sandbox);
    app.wait_for_runtime("Same place");
    let game = play_with_both_libraries(&sandbox, &app, &place.file);
    // Meta's file is there, so the game asks for the very file that the runtime is.
    let log = sandbox.logs("Game-").to_lowercase();
    let asked = place.file.to_str().unwrap().to_lowercase();
    for line in [
        format!("the game loads {asked}, it gets oxivr"),
        format!("the openxr runtime loads {asked}, left alone"),
    ] {
        assert!(log.contains(&line), "no {line}: {log}");
    }
    game.close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn headset() {
    let sandbox = Sandbox::with_simulator("runtime-headset");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    sandbox.default_runtime(&sandbox.runtime("XRMimic", &simulator()));
    let app = App::open(&sandbox);
    // The window finds each of these games only when it looks anew, which it does every two seconds.
    let mut found = 0;
    let mut wait_for_looks = |count: u32| {
        for _ in 0..count {
            found += 1;
            let name = format!("found-{found}");
            sandbox.install(&library, &name, "Found.exe", "");
            app.tile(&format!("Found {found}"));
        }
    };

    // Asking would start the client.
    wait_for_looks(3);
    app.wait_for_runtime("XRMimic");
    assert_eq!(sandbox.questions(), 0);
    let client = sandbox.runtime_folder("XRMimic").join("client.exe");
    copy(&target().join("oxivr-testgame.exe"), &client);
    sandbox.start_beside(sandbox.as_user(&client).args(["--plain", "--hidden"]));
    app.wait_for_runtime("XRMimic, Headset connected");
    sandbox.connect_headset(false);
    app.wait_for_runtime("XRMimic, Headset not connected");

    // Nobody asks while a game runs, and the last answer stays.
    app.open_game("A Game");
    app.find(&[By::Id("show")]);
    app.back();
    app.frame.to_front();
    sandbox.connect_headset(true);
    wait_for_looks(1);
    let before = sandbox.questions();
    // More than lie between two questions.
    wait_for_looks(7);
    assert_eq!(sandbox.questions(), before);
    app.wait_for_runtime("XRMimic, Headset not connected");
    sandbox.wait_for_game().close_program();
    app.frame.to_front();
    app.wait_for_runtime("XRMimic, Headset connected");
    assert!(sandbox.questions() > before);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn a_start_waits_for_steamvr_and_the_headset() {
    const STARTER: &str = "vrstartup.exe";
    const SERVER: &str = "vrserver.exe";
    let sandbox = Sandbox::with_simulator("runtime-wait");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach picture");
    sandbox.install(&library, "b-flat", "Flat.exe", "--plain");
    let gone = sandbox.install(&library, "c-gone", "Gone.exe", "--plain");
    cover("c-gone", [200, 150, 60]);
    // So that the list still knows the game without its file.
    assert_eq!(sandbox.sync(), 0);
    fs::remove_file(&gone).unwrap();
    sandbox.default_runtime(&sandbox.steamvr_runtime(&simulator()));
    sandbox.connect_headset(false);
    let app = App::open(&sandbox);
    app.wait_for_runtime("SteamVR");
    let has_launcher = || !sandbox.log_names("oxivr-launch-").is_empty();
    let wait_for_server = || {
        wait("SteamVR", || sandbox.programs(SERVER).first().copied());
        sandbox.wait_for_end(STARTER);
    };
    // One may still have been on its way, so the second one is new.
    let wait_for_questions = || {
        let before = sandbox.questions();
        wait("two questions", || {
            (sandbox.questions() >= before + 2).then_some(())
        });
    };
    // The game plays on the monitor until its window is closed.
    let play_flat = || {
        app.find(&[By::Id("show")]);
        assert!(!app.has("without-headset"));
        sandbox.wait_for_game().close_program();
        app.wait_for_a_good_end();
        app.back();
    };

    // A game that cannot start says so at once, and SteamVR stays off.
    app.open_game("C Gone");
    app.wait_for_steps([FAILED, WAITS, WAITS, WAITS]);
    let reason = app.find(&[By::Id("reason")]).name();
    let words = "The program file of the game “C Gone” is missing.";
    assert!(reason.starts_with(words), "{reason}");
    assert!(sandbox.programs(SERVER).is_empty());

    // As soon as it can, its start brings SteamVR up, once. Kill ends the wait with one click.
    copy(&target().join("oxivr-testgame.exe"), &gone);
    app.press("retry");
    app.wait_for_steps(WAITING);
    assert!(!app.has("show") && !app.has("retry"));
    app.picture("waiting-dark");
    wait_for_server();
    wait_for_questions();
    // SteamVR's programs write this file anew. Half of it changes nothing.
    let paths = sandbox.steamvr_paths();
    let whole = fs::read(&paths).unwrap();
    write(&paths, "{");
    wait_for_questions();
    write(&paths, whole);
    app.wait_for_steps(WAITING);
    assert!(!has_launcher());
    app.press("kill");
    app.wait_for_shelf();
    app.wait_for_rows(&[("A Game", ""), ("B Flat", ""), ("C Gone", "")]);
    assert_eq!(sandbox.programs(SERVER).len(), 1);
    app.frame.to_front();
    app.wait_for_runtime("SteamVR, Headset not connected");

    // The headset comes while the start waits. Nobody else asks during a game, so the icon has the
    // answer of the start.
    app.open_game("A Game");
    app.wait_for_steps(WAITING);
    assert!(!has_launcher());
    sandbox.connect_headset(true);
    app.wait_for_picture();
    app.wait_for_runtime("SteamVR, Headset connected");
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.back();
    // It is there already.
    app.open_game("A Game");
    app.wait_for_picture();
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.back();
    assert_eq!(sandbox.programs(SERVER).len(), 1);

    // SteamVR goes while the start waits: it comes back once, and then the start gives up.
    sandbox.connect_headset(false);
    app.open_game("B Flat");
    app.wait_for_steps(WAITING);
    // A no goes to the icon too, which said "connected" until now.
    app.wait_for_runtime("SteamVR, Headset not connected");
    for _ in 0..2 {
        wait_for_server();
        wait_for_questions();
        sandbox.end(SERVER);
    }
    app.wait_for_steps([WAITS, WAITS, WAITS, FAILED]);
    let reason = app.find(&[By::Id("reason")]).name();
    let words = "The headset is not connected, so the game “B Flat” was not started.";
    assert_eq!(reason, words);
    assert!(sandbox.programs("Flat.exe").is_empty());
    app.picture("no-headset-dark");
    app.press("retry");
    app.wait_for_steps(WAITING);
    // For the monitor nobody needs the headset.
    app.press("without-headset");
    play_flat();
    // Somebody else starts the game while its start waits: it runs once, and nothing waits any more.
    app.open_game("B Flat");
    app.wait_for_steps(WAITING);
    sandbox.launch_game("oxivr.game.b-flat");
    play_flat();
    assert_eq!(app.error(), None);

    // Windows cannot start SteamVR: the window says so, and the player can still play.
    wait_for_server();
    sandbox.end(SERVER);
    let starter = sandbox.steamvr().join(r"bin\win64").join(STARTER);
    write(&starter, "no program");
    app.open_game("B Flat");
    let error = wait("the error", || app.error());
    assert!(
        error.starts_with("SteamVR could not be started."),
        "{error}"
    );
    app.wait_for_steps(WAITING);
    app.press("without-headset");
    play_flat();

    // Without its program SteamVR is no known client, so the start does not wait at all.
    fs::remove_file(&starter).unwrap();
    app.open_game("B Flat");
    play_flat();
    app.close();
}

/// The place of Steam in the registry. Drop brings the old one back.
struct Steam(Option<String>);

impl Steam {
    const KEY: &str = r"HKCU\Software\Valve\Steam";
    const NAME: &str = "SteamExe";

    fn new(program: &Path) -> Self {
        let old = registry_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", Self::NAME);
        // Steam itself writes it with such slashes.
        Self::write(&program.to_str().unwrap().replace('\\', "/"));
        Self(old)
    }

    fn write(file: &str) {
        reg(&[
            "add",
            Self::KEY,
            "/v",
            Self::NAME,
            "/t",
            "REG_SZ",
            "/d",
            file,
        ]);
    }
}

impl Drop for Steam {
    fn drop(&mut self) {
        match &self.0 {
            Some(old) => Self::write(old),
            None => reg(&["delete", Self::KEY, "/v", Self::NAME]),
        }
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
fn steam_starts_steamvr() {
    let sandbox = Sandbox::with_simulator("runtime-steam");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach picture");
    sandbox.default_runtime(&sandbox.steamvr_runtime(&simulator()));
    // Beside the made-up server, because it starts that one itself.
    let _steam = Steam::new(&sandbox.steamvr_program("steam.exe"));
    let app = App::open(&sandbox);
    app.open_game("A Game");
    app.wait_for_picture();
    let log = sandbox.logs("oxivr-app-");
    assert!(log.contains("steam.exe -silent -applaunch 250820"), "{log}");
    assert!(!log.contains("vrstartup.exe"), "{log}");
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.close();
}
