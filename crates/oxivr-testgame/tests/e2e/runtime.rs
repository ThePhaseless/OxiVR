//! Starts from the window on the simulator XRMimic, up to the picture in the headset.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::library::{Sandbox, copy, same_file, write};
use crate::run::{Decoy, oculus, read, target};
use crate::screen::{By, Window, modules};
use crate::window::{App, SESSION_MADE, cover};
use crate::{trace, xr};

/// The name of the library that games look for.
const LIBOVR: &str = "LibOVRRT64_1.dll";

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

    /// How often a program has asked the simulator for a headset.
    fn questions(&self) -> usize {
        if !self.data.join("trace.txt").exists() {
            return 0;
        }
        let calls = trace::read(&read(&self.data, "trace.txt")).unwrap();
        trace::named(&calls, "xrGetSystem").count()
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
