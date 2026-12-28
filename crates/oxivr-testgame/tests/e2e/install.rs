//! The installer and the uninstaller, always as an ordinary user. `ci/installer.ps1` has built them
//! from the programs that the tests use too.
//!
//! A silent run gets no `/SUPPRESSMSGBOXES`. So a box would hold it up, and the test would fail.

use std::fs::{self, OpenOptions};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use serde_json::json;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Accessibility::{UIA_ButtonControlTypeId, UIA_ProgressBarControlTypeId};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserProgramFiles, KF_FLAG_CREATE,
    SHGetKnownFolderPath,
};
use windows::core::GUID;

use crate::library::{Sandbox, exit_code, registry_text, same_file, write};
use crate::run::{oculus, read, target};
use crate::screen::{By, Element, Reader, Window, has_oxivr, image_path, wait};
use crate::state::{State, assert_same};
use crate::window::{App, THEMES, set_theme};

/// What Windows knows about the installed OxiVR, below `HKCU`. The number is the `AppId` of
/// `installer/oxivr.iss`.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{35F07F66-3D3A-4633-A9EB-A02CDFD9B578}_is1";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const GAME: &str = "oxivr.game.a-game";

/// The windows of Inno Setup: the installer, each box of it and of the uninstaller, and the progress
/// of the uninstaller.
const WIZARD: &str = "TWizardForm";
const BOX: &str = "TTaskDialogForm";
const UNINSTALL_PROGRESS: &str = "TUninstallProgressForm";

/// The title of the page and its button, without OxiVR on the computer and with an older version.
const PAGE: &str = "Install OxiVR?";
const INSTALL: &str = "Install";
const UPDATE_PAGE: &str = "Update OxiVR?";
const UPDATE: &str = "Update";
const CHANGE: &str = "Change…";

const NO_ACCESS: &str = "Choose another folder. You cannot write to this one.";
const NO_ACCESS_INSTALLED: &str = "You cannot write to the folder of OxiVR.";
const IN_USE: &str = "Close OxiVR and your games";
const RETRY: &str = "Try again";
const CONFIRM: &str = "Uninstall OxiVR? Your games stay on the computer.";
const KEEP_DATA: &str = "Keep your OxiVR settings?";
const UNINSTALLED: &str = "OxiVR is uninstalled.";

/// The program that does the work of the uninstaller, a copy of it in the temp folder.
const UNINSTALLER: &str = "_unins.tmp";

/// A file or folder that `ci/installer.ps1` has made.
fn built(variable: &str) -> PathBuf {
    let path = std::env::var_os(variable).unwrap_or_else(|| panic!("{variable} is not set"));
    PathBuf::from(path)
}

fn setup() -> PathBuf {
    built("OXIVR_TEST_SETUP")
}

fn older_setup() -> PathBuf {
    built("OXIVR_TEST_OLDER")
}

/// The folder with the files that are in the installer.
fn package() -> PathBuf {
    built("OXIVR_TEST_PACKAGE")
}

/// Makes the folder too, as the installer does: not every user has one for programs yet.
fn known_folder(id: &GUID) -> PathBuf {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).unwrap();
        let folder = PathBuf::from(path.to_hstring().to_os_string());
        CoTaskMemFree(Some(path.0.cast()));
        folder
    }
}

/// Where OxiVR goes when the player chooses nothing.
fn default_programs() -> PathBuf {
    known_folder(&FOLDERID_UserProgramFiles).join("OxiVR")
}

/// The folder of the installed programs, or the default one while there are none.
fn programs() -> PathBuf {
    match entry("InstallLocation") {
        Some(folder) => folder.trim_end_matches('\\').into(),
        None => default_programs(),
    }
}

fn installed(file: &str) -> PathBuf {
    programs().join(file)
}

fn start_menu_link() -> PathBuf {
    known_folder(&FOLDERID_Programs).join("OxiVR.lnk")
}

/// A text of the entry in "Installed apps".
fn entry(name: &str) -> Option<String> {
    registry_text(HKEY_CURRENT_USER, ENTRY, name)
}

fn entry_key() -> String {
    format!(r"HKCU\{ENTRY}")
}

/// The installed files are those of the package, whatever else is there.
#[track_caller]
fn assert_new(more: &[&str]) {
    let package = State::of(&[&package()], &[]).relative_to(&package());
    let installed = State::of(&[&programs()], &[]).relative_to(&programs());
    let more = more.iter();
    assert_same(
        &package,
        &more.fold(installed, |state, file| state.without(file)),
    );
    assert_eq!(entry("DisplayVersion").as_deref(), Some(VERSION));
}

/// Nobody may make a file or a folder in this folder any more.
#[track_caller]
fn lock(folder: &Path) {
    let mut command = Command::new("icacls");
    let done = command
        .arg(folder)
        .args(["/deny", "*S-1-1-0:(AD,WD)"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// Takes away what a failed test has left, so that the next one starts without OxiVR.
struct Leftovers;

impl Drop for Leftovers {
    fn drop(&mut self) {
        // The entry says where they are, so this comes before its end.
        let programs = programs();
        // No panic here, because the test may have failed already.
        let _ = fs::remove_file(start_menu_link());
        let mut command = Command::new("reg");
        let _ = command.args(["delete", &entry_key(), "/f"]).output();
        // Windows may hold a program for a moment after its end.
        for _ in 0..100 {
            if !programs.exists() || fs::remove_dir_all(&programs).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A made-up computer of a player, where OxiVR gets installed.
struct Computer {
    // First, so that no program runs any more when the leftovers go.
    sandbox: Sandbox,
    _leftovers: Leftovers,
    reader: Reader,
}

impl Computer {
    /// With one game, which only shows a window.
    fn new(test: &str) -> Self {
        // Stops on a computer that somebody keeps, before there are any leftovers to delete.
        let sandbox = Sandbox::new(test);
        let computer = Self {
            sandbox,
            _leftovers: Leftovers,
            reader: Reader::new(),
        };
        assert!(!programs().exists(), "OxiVR is installed already");
        let library = computer.sandbox.big.join("first");
        let library = computer.sandbox.library("first", &library);
        computer
            .sandbox
            .install(&library, "a-game", "Game.exe", "--plain");
        set_theme("light");
        computer
    }

    fn start(&self, program: &Path, arguments: &[&str]) -> Child {
        self.sandbox
            .start(self.sandbox.as_user(program).args(arguments))
    }

    /// Starts an installer, which writes its log beside the others of the test.
    fn start_setup(&self, setup: &Path, arguments: &[&str]) -> Child {
        let log = format!("/LOG={}", self.sandbox.data.join("setup.txt").display());
        self.start(setup, &[&[&*log], arguments].concat())
    }

    /// Returns the exit code.
    #[track_caller]
    fn install_silently(&self, setup: &Path, arguments: &[&str]) -> i32 {
        exit_code(&mut self.start_setup(setup, &[&["/VERYSILENT"], arguments].concat()))
    }

    /// Installs the newest version. It opens no window.
    #[track_caller]
    fn install(&self) {
        assert_eq!(self.install_silently(&setup(), &[]), 0);
        assert!(self.sandbox.programs("oxivr.exe").is_empty());
    }

    #[track_caller]
    fn install_older(&self, arguments: &[&str]) {
        assert_eq!(self.install_silently(&older_setup(), arguments), 0);
        assert_eq!(entry("DisplayVersion").as_deref(), Some("0.0.1"));
        assert!(read(&programs(), "gry-nieobslugiwane.md").starts_with("An older list."));
        assert!(installed("dropped.txt").is_file());
    }

    /// Runs exactly the command that Windows runs for this entry.
    #[track_caller]
    fn start_uninstaller(&self, name: &str) -> Child {
        let line = entry(name).unwrap_or_else(|| panic!("no {name}"));
        let user = target().join("oxivr-testgame.exe");
        let mut command = self.sandbox.command(&user);
        self.sandbox.start(command.arg("--as-user").raw_arg(line))
    }

    /// Returns the exit code when all is done.
    #[track_caller]
    fn uninstall_silently(&self) -> i32 {
        let code = exit_code(&mut self.start_uninstaller("QuietUninstallString"));
        // It goes on for a moment without the program that Windows has started.
        self.sandbox.wait_for_end(UNINSTALLER);
        code
    }

    /// Waits for the page of the installer.
    #[track_caller]
    fn wait_for_page(&self, text: &str, button: &str) -> Window {
        let page = wait("the installer", || {
            self.sandbox.windows(WIZARD).first().copied()
        });
        assert_eq!(page.text(), "OxiVR");
        for by in [
            &[By::Name(text)][..],
            &[By::Name(button), By::Kind(UIA_ButtonControlTypeId)],
        ] {
            wait(&format!("{by:?}"), || {
                (!self.reader.all(page.process(), by).is_empty()).then_some(())
            });
        }
        page
    }

    #[track_caller]
    fn press(&self, window: Window, button: &str) {
        let by = [By::Name(button), By::Kind(UIA_ButtonControlTypeId)];
        let button = wait(&format!("the button {button}"), || {
            let buttons = self.reader.all(window.process(), &by);
            buttons.into_iter().next()
        });
        button.press();
    }

    /// What a screen reader says for each part of this window.
    fn texts(&self, window: Window) -> Vec<String> {
        let Ok(root) = self.reader.element(window) else {
            return Vec::new();
        };
        let parts = self.reader.below(&root, &[]);
        parts.iter().map(Element::name).collect()
    }

    /// Waits until a text in this window has these words.
    #[track_caller]
    fn shows(&self, window: Window, words: &str) {
        wait(&format!("a text with: {words}"), || {
            let texts = self.texts(window);
            texts.iter().any(|text| text.contains(words)).then_some(())
        });
    }

    /// Waits for the box with exactly this heading or text.
    ///
    /// Inno Setup draws it itself, so it is not a message box of Windows.
    #[track_caller]
    fn wait_for_box(&self, text: &str) -> Window {
        let window = wait(&format!("the box: {text}"), || {
            let mut boxes = self.sandbox.windows(BOX).into_iter();
            boxes.find(|window| self.texts(*window).iter().any(|part| part == text))
        });
        assert_eq!(window.text(), "OxiVR", "{text}");
        window
    }

    #[track_caller]
    fn answer(&self, text: &str, button: &str) {
        let window = self.wait_for_box(text);
        self.press(window, button);
        wait("the end of the box", || (!window.exists()).then_some(()));
    }

    fn picture(&self, window: Window, name: &str) {
        window.lay_on_top();
        self.sandbox.picture(window, name);
    }

    /// Saves the window of this class as soon as its bar has moved. It never stands still.
    #[track_caller]
    fn picture_of_progress(&self, class: &str, name: &str) {
        let window = wait("the window with the progress", || {
            self.sandbox.windows(class).first().copied()
        });
        window.lay_on_top();
        wait("a bar that has moved", || {
            let root = self.reader.element(window).ok()?;
            let by = [By::Kind(UIA_ProgressBarControlTypeId)];
            let bar = self.reader.below(&root, &by).into_iter().next()?;
            (bar.progress()? > 0.0).then_some(())
        });
        self.sandbox.save(name, &window.screen());
    }

    /// Chooses this folder on the page of the installer.
    #[track_caller]
    fn change_folder(&self, page: Window, folder: &Path) {
        self.press(page, CHANGE);
        let dialog = wait("the folder dialog", || {
            self.sandbox.windows("#32770").first().copied()
        });
        self.reader.choose_file(dialog, folder.to_str().unwrap());
    }

    /// Leaves the page of the installer.
    #[track_caller]
    fn cancel(&self, mut setup: Child, page: Window, button: &str) {
        self.press(page, button);
        assert_eq!(exit_code(&mut setup), 2);
    }

    /// Waits for the window of the installed OxiVR, which nothing in the test has started.
    #[track_caller]
    fn take_over(&self) -> App<'_> {
        let app = App::take_over(&self.sandbox);
        let program = image_path(app.frame.process()).unwrap();
        assert!(same_file(&program, &installed("oxivr.exe")));
        app
    }

    /// Waits until nothing of OxiVR runs and Windows lets everybody write its files.
    #[track_caller]
    fn wait_until_free(&self) {
        for program in ["oxivr.exe", "oxivr-launch.exe"] {
            self.sandbox.wait_for_end(program);
        }
        for file in ["oxivr.exe", "oxivr-launch.exe", "oxivr.dll"] {
            wait(&format!("{file} to be free"), || {
                OpenOptions::new().append(true).open(installed(file)).ok()
            });
        }
    }

    /// Starts the game with the installed launcher and waits until OxiVR is in it.
    #[track_caller]
    fn start_game(&self) -> (Child, Window) {
        let launcher = self.start(&installed("oxivr-launch.exe"), &["--game", GAME]);
        let game = self.sandbox.wait_for_game();
        wait("oxivr.dll in the game", || {
            has_oxivr(game.process()).then_some(())
        });
        (launcher, game)
    }

    #[track_caller]
    fn close_game(&self, (mut launcher, game): (Child, Window)) {
        game.close_program();
        assert_eq!(exit_code(&mut launcher), 0);
        self.wait_until_free();
    }

    #[track_caller]
    fn close_app(&self, app: App) {
        app.close();
        self.wait_until_free();
    }

    fn player_files(&self) -> [PathBuf; 2] {
        ["player.json", "player.broken.json"].map(|name| self.sandbox.own_file(name))
    }

    /// The data of the player that the uninstaller asks about.
    fn write_player_files(&self) {
        for file in self.player_files() {
            let names = json!({ "names": { GAME: "My name" } });
            write(&file, names.to_string());
        }
    }

    /// The files that SteamVR keeps about each game.
    fn write_steamvr_state(&self, names: &[&str]) {
        let folder = self.sandbox.steamvr_config().join("vrappconfig");
        for name in names {
            write(&folder.join(format!("{name}.vrappconfig")), "{}");
        }
    }

    /// The installed OxiVR, its entries in Windows and its data without the logs.
    fn state(&self) -> State {
        let [player, broken] = self.player_files();
        let games = self.sandbox.own_file("games.json");
        let manifest = self.sandbox.own_file("oxivr.vrmanifest");
        let (programs, link) = (programs(), start_menu_link());
        let files = [&programs, &link, &player, &broken, &games, &manifest];
        State::of(&files.map(PathBuf::as_path), &[&entry_key()])
    }

    /// Every place where OxiVR writes, and the folders of all that it works with.
    fn everything(&self) -> State {
        let known = [
            &FOLDERID_UserProgramFiles,
            &FOLDERID_Programs,
            &FOLDERID_Desktop,
        ];
        let [programs, start_menu, desktop] = known.map(known_folder);
        let own = self.sandbox.data.join("OxiVR");
        let meta = oculus();
        let folders = [
            &programs,
            &start_menu,
            &desktop,
            &own,
            &self.sandbox.big,
            &meta,
        ];
        let keys = [
            &*entry_key(),
            r"HKCU\Software\Oculus VR, LLC",
            r"HKLM\SOFTWARE\Khronos",
        ];
        State::of(&folders.map(PathBuf::as_path), &keys)
    }

    /// Tries to update while this window keeps the files of the older version in use.
    #[track_caller]
    fn update_waits_for(&self, window: Window, name: &str, close: impl FnOnce()) {
        let before = self.state();
        assert_eq!(self.install_silently(&setup(), &[]), 1);
        let log = read(&self.sandbox.data, "setup.txt");
        assert!(log.contains("In use: oxivr"), "{log}");
        assert_same(&before, &self.state());
        assert!(window.exists());

        let mut setup = self.start_setup(&setup(), &[]);
        let page = self.wait_for_page(UPDATE_PAGE, UPDATE);
        self.press(page, UPDATE);
        let in_use = self.wait_for_box(IN_USE);
        self.picture(in_use, &format!("install-waits-{name}"));
        self.answer(IN_USE, "Cancel");
        assert_eq!(self.wait_for_page(UPDATE_PAGE, UPDATE), page);
        assert_same(&before, &self.state());
        assert!(window.exists());

        self.press(page, UPDATE);
        self.wait_for_box(IN_USE);
        close();
        self.answer(IN_USE, RETRY);
        assert_eq!(exit_code(&mut setup), 0);
        self.close_app(self.take_over());
        assert_new(&["unins000", "dropped.txt"]);
    }
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn one_click_installs() {
    let computer = Computer::new("install-one-click");
    let mut setup = computer.start_setup(&setup(), &[]);
    let page = computer.wait_for_page(PAGE, INSTALL);
    computer.shows(page, &format!("Version {VERSION}"));
    computer.picture(page, "install-page-english");
    // Enter presses this button and not the one for the folder. Nothing else is asked.
    page.press(VK_RETURN);
    assert_eq!(exit_code(&mut setup), 0);
    let app = computer.take_over();
    app.picture("install-window-light");
    computer.close_app(app);
    assert_new(&["unins000"]);

    let folder = format!(r"{}\", default_programs().display());
    for (name, expected) in [
        ("InstallLocation", &*folder),
        ("DisplayName", "OxiVR"),
        ("DisplayVersion", VERSION),
        ("DisplayIcon", installed("oxivr.exe").to_str().unwrap()),
    ] {
        assert_eq!(entry(name).as_deref(), Some(expected), "{name}");
    }

    // As a click in the Start menu does.
    let link = start_menu_link();
    let shell = Path::new(r"C:\Windows\System32\cmd.exe");
    let mut start = computer.start(shell, &["/c", "start", "", link.to_str().unwrap()]);
    assert_eq!(exit_code(&mut start), 0);
    computer.close_app(computer.take_over());
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn an_update_replaces_all() {
    let computer = Computer::new("install-update");
    computer.install_older(&["/LANG=pl"]);
    computer.write_player_files();
    let data = || State::of(&computer.player_files().each_ref().map(|file| &**file), &[]);
    let before = data();

    let mut update = computer.start_setup(&setup(), &[]);
    let page = computer.wait_for_page(UPDATE_PAGE, UPDATE);
    computer.shows(page, &format!("From version 0.0.1 to {VERSION}"));
    computer.press(page, UPDATE);
    assert_eq!(exit_code(&mut update), 0);
    computer.close_app(computer.take_over());
    // No version names the file in [InstallDelete], so it stays until the end.
    assert_new(&["unins000", "dropped.txt"]);
    assert_same(&before, &data());

    assert_eq!(computer.uninstall_silently(), 0);
    assert!(!programs().exists());
    assert_same(&before, &data());
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn an_update_waits() {
    let computer = Computer::new("install-update-waits");
    computer.install_older(&[]);
    let app = App::open_program(&computer.sandbox, &installed("oxivr.exe"));
    computer.update_waits_for(app.frame, "window", || computer.close_app(app));

    computer.install_older(&[]);
    let game = computer.start_game();
    computer.update_waits_for(game.1, "game", || computer.close_game(game));
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn uninstall_leaves_nothing() {
    let computer = Computer::new("uninstall-leaves-nothing");
    let sandbox = &computer.sandbox;
    computer.write_steamvr_state(&["steam.app.1", "oxivr"]);
    let (before, ours_before) = (computer.everything(), State::of_oxivr());

    computer.install();
    let app = installed("oxivr.exe");
    assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
    computer.close_game(computer.start_game());
    let window = App::open_program(sandbox, &app);
    window.wait_for_rows(&[("A Game", "")]);
    computer.close_app(window);
    computer.write_steamvr_state(&["oxivr.sync", GAME, "oxivr.added.0"]);
    assert!(sandbox.own_file("logs").is_dir());
    let calls = sandbox.calls().len();

    assert_eq!(computer.uninstall_silently(), 0);
    assert_same(&before, &computer.everything());
    assert_same(&ours_before, &State::of_oxivr());
    let calls = sandbox.calls().split_off(calls);
    let changes: Vec<_> = calls
        .iter()
        .map(|call| &call[..call.len() - 1])
        .filter(|call| call[0].contains("Application"))
        .collect();
    let manifest = sandbox.own_file("oxivr.vrmanifest");
    let expected: [&[&str]; 2] = [
        &["SetApplicationAutoLaunch", "oxivr.sync", "false"],
        &["RemoveApplicationManifest", manifest.to_str().unwrap()],
    ];
    assert_eq!(changes, expected);
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn uninstall_without_steamvr() {
    let computer = Computer::new("uninstall-without-steamvr");
    computer.write_steamvr_state(&["steam.app.1"]);
    let before = computer.everything();
    for mode in ["off", "deaf"] {
        computer.install();
        computer.sandbox.set_mode("");
        let app = installed("oxivr.exe");
        assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
        computer.write_steamvr_state(&["oxivr.sync", GAME]);
        computer.wait_until_free();
        computer.sandbox.set_mode(mode);
        assert_eq!(computer.uninstall_silently(), 0, "{mode}");
        assert_same(&before, &computer.everything());
    }
    let calls = computer.sandbox.calls();
    assert!(
        !calls
            .iter()
            .any(|call| call[0] == "RemoveApplicationManifest")
    );
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn uninstall_asks_for_the_data() {
    let computer = Computer::new("uninstall-asks");
    let own = computer.sandbox.data.join("OxiVR");
    // `None`: the silent uninstall.
    for button in [Some("Keep"), None, Some("Delete")] {
        computer.install();
        computer.write_player_files();
        let app = installed("oxivr.exe");
        assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
        computer.wait_until_free();
        match button {
            None => assert_eq!(computer.uninstall_silently(), 0),
            Some(button) => {
                let mut uninstaller = computer.start_uninstaller("UninstallString");
                computer.answer(CONFIRM, "Yes");
                let question = computer.wait_for_box(KEEP_DATA);
                computer.picture(question, "uninstall-asks");
                computer.answer(KEEP_DATA, button);
                computer.answer(UNINSTALLED, "OK");
                assert_eq!(exit_code(&mut uninstaller), 0);
                computer.sandbox.wait_for_end(UNINSTALLER);
            }
        }
        assert!(!programs().exists(), "{button:?}");
        let files = fs::read_dir(&own).into_iter().flatten();
        let mut left: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        left.sort();
        let mut kept = computer.player_files().to_vec();
        kept.sort();
        match button {
            Some("Delete") => assert!(!own.exists(), "{left:?}"),
            _ => assert_eq!(left, kept, "{button:?}"),
        }
    }
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn uninstall_waits() {
    let computer = Computer::new("uninstall-waits");
    computer.install();
    computer.write_player_files();
    let app = installed("oxivr.exe");
    assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
    computer.wait_until_free();
    let before = computer.state();
    let refused = |mut uninstaller: Child| {
        computer.answer(IN_USE, "Cancel");
        assert_eq!(exit_code(&mut uninstaller), 1);
        computer.sandbox.wait_for_end(UNINSTALLER);
        assert_same(&before, &computer.state());
    };

    let game = computer.start_game();
    assert_eq!(computer.uninstall_silently(), 1);
    assert_same(&before, &computer.state());
    // No other question comes first.
    refused(computer.start_uninstaller("UninstallString"));
    assert!(game.1.exists());
    computer.close_game(game);

    let uninstaller = computer.start_uninstaller("UninstallString");
    computer.answer(CONFIRM, "Yes");
    computer.wait_for_box(KEEP_DATA);
    let game = computer.start_game();
    computer.answer(KEEP_DATA, "Delete");
    refused(uninstaller);
    computer.close_game(game);
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn cancelling_the_question_changes_nothing() {
    let computer = Computer::new("uninstall-cancelled");
    computer.install();
    computer.write_player_files();
    let app = installed("oxivr.exe");
    assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
    computer.wait_until_free();
    let before = computer.state();

    let mut uninstaller = computer.start_uninstaller("UninstallString");
    computer.answer(CONFIRM, "Yes");
    computer.answer(KEEP_DATA, "Cancel");
    assert_eq!(exit_code(&mut uninstaller), 1);
    computer.sandbox.wait_for_end(UNINSTALLER);
    assert_same(&before, &computer.state());
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn a_chosen_folder_stays() {
    let computer = Computer::new("install-chosen-folder");
    let sandbox = &computer.sandbox;
    let parent = sandbox.big.join("Zażółć gry 测试");
    let chosen = parent.join("OxiVR");
    fs::create_dir_all(&chosen).unwrap();

    // The folder of OxiVR itself gets no second one inside.
    let before = computer.everything();
    let setup_of_older = computer.start_setup(&older_setup(), &[]);
    let page = computer.wait_for_page(PAGE, INSTALL);
    computer.change_folder(page, &chosen);
    computer.shows(page, "Zażółć");
    let texts = computer.texts(page);
    assert!(
        !texts.iter().any(|text| text.ends_with(r"\OxiVR\OxiVR")),
        "{texts:?}"
    );
    computer.cancel(setup_of_older, page, "Cancel");
    assert_same(&before, &computer.everything());

    // Now Setup has to make it, as for a player.
    fs::remove_dir(&chosen).unwrap();
    let (before, ours_before) = (computer.everything(), State::of_oxivr());
    let mut setup_of_older = computer.start_setup(&older_setup(), &[]);
    let page = computer.wait_for_page(PAGE, INSTALL);
    computer.change_folder(page, &parent);
    computer.shows(page, "Zażółć");
    computer.press(page, INSTALL);
    assert_eq!(exit_code(&mut setup_of_older), 0);
    assert!(same_file(&programs(), &chosen));
    computer.close_app(computer.take_over());

    let mut update = computer.start_setup(&setup(), &[]);
    let page = computer.wait_for_page(UPDATE_PAGE, UPDATE);
    let texts = computer.texts(page);
    assert!(!texts.iter().any(|text| text == CHANGE), "{texts:?}");
    computer.press(page, UPDATE);
    assert_eq!(exit_code(&mut update), 0);
    computer.close_app(computer.take_over());
    assert!(same_file(&programs(), &chosen));
    assert_new(&["unins000", "dropped.txt"]);
    assert!(!default_programs().exists());

    let app = installed("oxivr.exe");
    assert_eq!(exit_code(&mut computer.start(&app, &["--sync"])), 0);
    computer.close_game(computer.start_game());
    assert_eq!(computer.uninstall_silently(), 0);
    assert_same(&before, &computer.everything());
    assert_same(&ours_before, &State::of_oxivr());
    let calls = sandbox.calls();
    assert!(
        calls
            .iter()
            .any(|call| call[0] == "RemoveApplicationManifest")
    );
}

#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn a_folder_without_write_access_is_refused() {
    let computer = Computer::new("install-no-access");
    let folder = computer.sandbox.big.join("locked");
    fs::create_dir(&folder).unwrap();
    lock(&folder);
    let before = computer.everything();
    let folder = format!("/DIR={}", folder.join("OxiVR").display());

    assert_eq!(computer.install_silently(&setup(), &[&folder]), 1);
    let log = read(&computer.sandbox.data, "setup.txt");
    assert!(log.contains("Cannot write to"), "{log}");
    assert_same(&before, &computer.everything());

    for theme in THEMES {
        set_theme(theme);
        let setup = computer.start_setup(&setup(), &[&folder]);
        let page = computer.wait_for_page(PAGE, INSTALL);
        computer.press(page, INSTALL);
        let refusal = computer.wait_for_box(NO_ACCESS);
        computer.picture(refusal, &format!("install-no-access-{theme}"));
        computer.answer(NO_ACCESS, "OK");
        // The player can choose another folder there.
        assert_eq!(computer.wait_for_page(PAGE, INSTALL), page);
        computer.cancel(setup, page, "Cancel");
        assert_same(&before, &computer.everything());
    }

    // An installed copy stays where it is, so nothing asks for another folder.
    computer.install_older(&[]);
    lock(&programs());
    let before = computer.everything();
    let setup = computer.start_setup(&setup(), &[]);
    let page = computer.wait_for_page(UPDATE_PAGE, UPDATE);
    computer.press(page, UPDATE);
    computer.answer(NO_ACCESS_INSTALLED, "OK");
    computer.cancel(setup, page, "Cancel");
    assert_same(&before, &computer.everything());
}

/// In Polish, because its texts are longer than the English ones.
#[test]
#[ignore = "needs the installers that ci/installer.ps1 builds"]
fn every_page_and_box() {
    const INSTALL: &str = "Zainstaluj";
    const UPDATE: &str = "Zaktualizuj";
    const CANCEL: &str = "Anuluj";
    const IN_USE: &str = "Zamknij OxiVR i gry";
    const CONFIRM: &str = "Odinstalować OxiVR? Gry zostaną na komputerze.";
    const KEEP_DATA: &str = "Zachować ustawienia OxiVR?";
    const UNINSTALLED: &str = "OxiVR odinstalowane.";

    let computer = Computer::new("install-pictures");
    let start = |setup: &Path| computer.start_setup(setup, &["/LANG=pl"]);
    let (new, older) = (setup(), older_setup());
    for theme in THEMES {
        set_theme(theme);
        let picture = |window, name| computer.picture(window, &format!("{name}-{theme}"));

        let mut setup = start(&older);
        let page = computer.wait_for_page("Zainstalować OxiVR?", INSTALL);
        picture(page, "install-page");
        computer.press(page, INSTALL);
        computer.picture_of_progress(WIZARD, &format!("install-progress-{theme}"));
        assert_eq!(exit_code(&mut setup), 0);
        let app = computer.take_over();

        let mut setup = start(&new);
        let page = computer.wait_for_page("Zaktualizować OxiVR?", UPDATE);
        picture(page, "install-update");
        computer.press(page, UPDATE);
        picture(computer.wait_for_box(IN_USE), "install-in-use");
        computer.close_app(app);
        computer.answer(IN_USE, "Spróbuj ponownie");
        assert_eq!(exit_code(&mut setup), 0);
        let app = computer.take_over();

        for (program, title, name) in [
            (&new, "Zainstalować OxiVR ponownie?", "install-again"),
            (&older, "Zainstalować starszą wersję?", "install-older"),
        ] {
            let setup = start(program);
            let page = computer.wait_for_page(title, INSTALL);
            picture(page, name);
            computer.cancel(setup, page, CANCEL);
        }

        let mut uninstaller = computer.start_uninstaller("UninstallString");
        picture(computer.wait_for_box(IN_USE), "uninstall-in-use");
        computer.answer(IN_USE, CANCEL);
        assert_eq!(exit_code(&mut uninstaller), 1);
        computer.sandbox.wait_for_end(UNINSTALLER);
        computer.close_app(app);

        computer.write_player_files();
        let mut uninstaller = computer.start_uninstaller("UninstallString");
        picture(computer.wait_for_box(CONFIRM), "uninstall-confirm");
        computer.answer(CONFIRM, "Tak");
        picture(computer.wait_for_box(KEEP_DATA), "uninstall-keep");
        computer.answer(KEEP_DATA, "Usuń");
        computer.picture_of_progress(UNINSTALL_PROGRESS, &format!("uninstall-progress-{theme}"));
        picture(computer.wait_for_box(UNINSTALLED), "uninstall-done");
        computer.answer(UNINSTALLED, "OK");
        assert_eq!(exit_code(&mut uninstaller), 0);
        computer.sandbox.wait_for_end(UNINSTALLER);
        assert!(!programs().exists());
    }
}
