//! The move from Revive or Revived to OxiVR, in the window and always as an ordinary user.
//!
//! The old program is made up here from names and texts alone.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use serde_json::{Value, json};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::WRITE_DAC;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ, KEY_WOW64_64KEY, REG_SAM_FLAGS,
    RegOpenKeyExW,
};
use windows::Win32::UI::Accessibility::UIA_TextControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{HSTRING, Interface, Owned, Result as WinResult};

use crate::library::{Sandbox, copy, reg, write};
use crate::run::target;
use crate::screen::{By, wait, wait_for};
use crate::state::{State, assert_same};
use crate::window::{ADD, App, DONE, FAILED, THEMES, WAITS, allow_only};

const PROGRAM: &str = r"HKLM\SOFTWARE\WOW6432Node\Revive";
const OLDER_PROGRAM: &str = r"HKCU\Software\Revive";
const SETTINGS: &str = r"HKCU\Software\Revived";
const UNINSTALL: &str =
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Revive";
/// Below `HKLM`.
const OPTIONS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";

/// The names of `hook.cmd` entries. No test starts a program with one of them.
const HOOKED: &str = "Hooked Game.exe";
/// Its key has one more value, which is not from the old program.
const TWO_VALUES: &str = "Two Values.exe";
/// Its debugger is another program.
const FOREIGN: &str = "Foreign Debugger.exe";

const GAMES: &str = "move-games";
const HOOKS: &str = "move-hooks";
const STEAMVR: &str = "move-steamvr";

fn desktop() -> PathBuf {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).unwrap();
        let desktop = PathBuf::from(path.to_hstring().to_os_string());
        CoTaskMemFree(Some(path.0.cast()));
        desktop
    }
}

/// Makes a link in a thread of its own, as the shell of Windows needs it.
fn make_link(link: &Path, target: &Path, arguments: &str) {
    let make = || unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(target))?;
        shell.SetArguments(&HSTRING::from(arguments))?;
        let file: IPersistFile = shell.cast()?;
        file.Save(&HSTRING::from(link), true)
    };
    let run = || {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        let made: WinResult<()> = make();
        unsafe { CoUninitialize() };
        made
    };
    let made = thread::scope(|scope| scope.spawn(run).join());
    made.unwrap().unwrap();
}

/// What the old program has left. Its registry keys and links go away with it, also after a failure.
struct OldProgram<'a> {
    sandbox: &'a Sandbox,
    folder: PathBuf,
    injector: PathBuf,
    /// As SteamVR's list has them.
    manifests: Vec<String>,
    keys: RefCell<Vec<String>>,
    links: RefCell<Vec<PathBuf>>,
}

impl<'a> OldProgram<'a> {
    /// Only the names, without any trace on the computer.
    fn none(sandbox: &'a Sandbox, folder: &str, injector: &str) -> Self {
        let folder = sandbox.big.join(folder);
        Self {
            sandbox,
            injector: folder.join(injector),
            folder,
            manifests: Vec::new(),
            keys: RefCell::default(),
            links: RefCell::default(),
        }
    }

    /// Revived with all that it can leave: settings, two `hook.cmd` entries and three manifests.
    fn revived(sandbox: &'a Sandbox) -> Self {
        let mut old = Self::none(sandbox, "Revived", "ReviveInjector.exe");
        write(&old.injector, "a program");
        write(&old.folder.join("ReviveOverlay.exe"), "a program");
        // Windows' own command line, which stays open.
        let uninstaller = old.folder.join("Uninstall.exe");
        copy(Path::new(r"C:\Windows\System32\cmd.exe"), &uninstaller);
        old.enter(PROGRAM, "", old.folder.to_str().unwrap());
        old.enter(UNINSTALL, "DisplayName", "Revived Dashboard");
        let command = format!(r#""{}""#, uninstaller.display());
        old.enter(UNINSTALL, "UninstallString", &command);
        old.enter(SETTINGS, "Color", "#ff8000");
        old.hook(HOOKED);
        old.hook(TWO_VALUES);
        let key = format!(r"HKLM\{OPTIONS}\{TWO_VALUES}");
        old.enter(&key, "Another", "stays");
        old.foreign_debugger();
        old.list(&["app", "revive", "support-extra"]);
        old
    }

    fn enter(&self, key: &str, name: &str, text: &str) {
        self.keys.borrow_mut().push(key.to_owned());
        let name = match name {
            "" => vec!["/ve"],
            name => vec!["/v", name],
        };
        reg(&[&["add", key][..], &name, &["/t", "REG_SZ", "/d", text]].concat());
    }

    /// What `hook.cmd` does for this exe.
    fn hook(&self, exe: &str) {
        let command = format!(r#""{}""#, self.injector.display());
        self.debugger(exe, &command);
    }

    /// Names the injector only as an argument.
    fn foreign_debugger(&self) {
        let command = format!(r#"C:\Tools\debugger.exe "{}""#, self.injector.display());
        self.debugger(FOREIGN, &command);
    }

    fn debugger(&self, exe: &str, command: &str) {
        self.enter(&format!(r"HKLM\{OPTIONS}\{exe}"), "Debugger", command);
    }

    /// Makes these manifests and SteamVR's list with them, with ours and with a foreign one.
    fn list(&mut self, names: &[&str]) {
        for name in names {
            let file = self.folder.join(format!("{name}.vrmanifest"));
            let key = format!("revive.{name}");
            let manifest = json!({ "applications": [{ "app_key": key }] });
            write(&file, manifest.to_string());
            self.manifests.push(file.to_str().unwrap().to_owned());
        }
        write(
            &self.foreign_manifest(),
            json!({ "applications": [{ "app_key": "other.game" }] }).to_string(),
        );
        self.write_list(&self.manifests);
    }

    fn foreign_manifest(&self) -> PathBuf {
        self.sandbox.big.join(r"Foreign\app.vrmanifest")
    }

    fn write_list(&self, manifests: &[String]) {
        let ours = self.sandbox.own_file("oxivr.vrmanifest");
        let others = [ours, self.foreign_manifest()].map(|file| file.to_str().unwrap().to_owned());
        let list = json!({ "manifest_paths": ([manifests, &others].concat()) });
        let file = self.sandbox.steamvr_config().join("appconfig.json");
        write(&file, list.to_string());
    }

    /// The stand-in for SteamVR leaves its list as it is, so this does what SteamVR does itself.
    fn take_off_the_list(&self) {
        self.write_list(&[]);
    }

    /// A game that no library has.
    fn game(&self, name: &str) -> PathBuf {
        let exe = self.sandbox.big.join("Games").join(name);
        let exe = exe.join(format!("{name}.exe"));
        copy(&target().join("oxivr-testgame.exe"), &exe);
        exe
    }

    /// What "Shortcut…" of the old program does.
    fn link(&self, name: &str, arguments: &str) {
        self.link_to(name, &self.injector, arguments);
    }

    fn link_to(&self, name: &str, target: &Path, arguments: &str) {
        let link = desktop().join(format!("{name}.lnk"));
        self.links.borrow_mut().push(link.clone());
        make_link(&link, target, arguments);
    }

    /// Two games with links. The second link has the name of its exe.
    fn two_games(&self) -> [PathBuf; 2] {
        let games = ["Racer", "Second Game"].map(|name| self.game(name));
        self.link("My Racer", &format!(r#"/openxr "{}""#, games[0].display()));
        let with_slashes = games[1].to_str().unwrap().replace('\\', "/");
        self.link("Second Game", &format!(r#""{with_slashes}" -fullscreen"#));
        games
    }

    /// Everything that the move may touch or must leave alone, without our own files.
    fn state(&self) -> State {
        let foreign = self.foreign_manifest();
        let folders = [
            &self.folder,
            &self.sandbox.big.join("Games"),
            foreign.parent().unwrap(),
            &self.sandbox.steamvr_config(),
            &desktop(),
        ];
        let options = format!(r"HKLM\{OPTIONS}");
        let keys = [PROGRAM, OLDER_PROGRAM, SETTINGS, UNINSTALL, &options];
        State::of(&folders, &keys)
    }

    /// The state after a move of `revived`.
    fn without_hooks(state: State) -> State {
        state
            .without(&format!(r"\{HOOKED}"))
            .without(&format!(r"\{TWO_VALUES} : Debugger"))
    }
}

impl Drop for OldProgram<'_> {
    fn drop(&mut self) {
        // No panic here, because the test may have failed already.
        for key in self.keys.take() {
            let mut command = Command::new("reg");
            let _ = command.args(["delete", &key, "/f", "/reg:64"]).output();
        }
        for link in self.links.take() {
            let _ = fs::remove_file(link);
        }
    }
}

/// The key of a `hook.cmd` entry that nobody can change. It gives the rights back at its end.
struct Locked(Owned<HKEY>);

impl Locked {
    fn new(exe: &str) -> Self {
        let key = HSTRING::from(format!(r"{OPTIONS}\{exe}"));
        let access = REG_SAM_FLAGS(WRITE_DAC.0) | KEY_WOW64_64KEY;
        let mut opened = HKEY::default();
        // SAFETY: the new handle belongs only to us.
        let opened = unsafe {
            let result = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &key, None, access, &mut opened);
            result.ok().unwrap();
            Owned::new(opened)
        };
        let locked = Self(opened);
        locked.allow(KEY_READ);
        locked
    }

    fn allow(&self, rights: REG_SAM_FLAGS) {
        allow_only(HANDLE(self.0.0), rights.0);
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        self.allow(KEY_ALL_ACCESS);
    }
}

impl App<'_> {
    /// The parts that the page shows, each with its state.
    #[track_caller]
    fn wait_for_parts(&self, parts: &[(&str, &str)]) {
        let parts = parts
            .iter()
            .map(|(id, state)| (id.to_string(), state.to_string()));
        wait_for("the parts of the move", &parts.collect::<Vec<_>>(), || {
            let shown = [GAMES, HOOKS, STEAMVR].into_iter();
            let shown =
                shown.filter_map(|id| Some((id.to_owned(), self.first(&[By::Id(id)])?.help())));
            shown.collect()
        });
    }

    /// Is there a text with exactly these words?
    fn has_text(&self, text: &str) -> bool {
        let by = [By::Name(text), By::Kind(UIA_TextControlTypeId)];
        self.first(&by).is_some()
    }

    #[track_caller]
    fn wait_for_reason(&self, reason: &str) {
        self.find(&[By::Id("move-reason"), By::Name(reason)]);
    }

    #[track_caller]
    fn wait_for_the_end_of_the_page(&self) {
        self.wait_until_gone("move");
        self.wait_for_shelf();
    }

    /// Opens the page from the list in the title bar.
    #[track_caller]
    fn open_from_row(&self) {
        self.press("runtime");
        self.press("move-row");
        self.find(&[By::Id("move")]);
    }

    /// The list in the title bar does not offer the move.
    #[track_caller]
    fn has_no_row(&self) {
        self.press("runtime");
        self.find(&[By::Id("logs")]);
        self.wait_until_gone("move-row");
        self.close_common_list();
    }

    #[track_caller]
    fn close_common_list(&self) {
        self.frame.press(VK_ESCAPE);
        self.wait_until_gone("logs");
    }

    fn move_pictures(&self, name: &str) {
        for theme in THEMES {
            self.set_theme(theme);
            self.picture(&format!("move-{name}-{theme}"));
        }
        self.set_theme("light");
    }
}

/// The name that the player gave, if any, and the path of every added game in `player.json`.
fn added(sandbox: &Sandbox) -> Vec<(Option<String>, String)> {
    let player = sandbox.player();
    let games = player["added"].as_array().into_iter().flatten();
    let mut games: Vec<_> = games
        .map(|game| {
            let name = &player["names"][game["key"].as_str().unwrap()];
            let path = game["path"].as_str().unwrap();
            (name.as_str().map(str::to_owned), path.to_owned())
        })
        .collect();
    games.sort();
    games
}

fn game(name: Option<&str>, exe: &Path) -> (Option<String>, String) {
    // The move writes every path with backslashes.
    let path = exe.to_str().unwrap().replace('/', "\\");
    (name.map(str::to_owned), path)
}

/// The manifests that SteamVR was asked to forget.
fn removed(sandbox: &Sandbox) -> Vec<String> {
    let calls = sandbox.calls().into_iter();
    let removed = calls.filter(|call| call[0] == "RemoveApplicationManifest");
    removed.map(|call| call[1].clone()).collect()
}

/// Was there a connection that also works while SteamVR is off?
fn was_steamvr_asked(sandbox: &Sandbox) -> bool {
    let mut calls = sandbox.calls().into_iter();
    calls.any(|call| call[0] == "VR_InitInternal2" && call[1] == "4")
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn moves_from_revived() {
    let sandbox = Sandbox::new("takeover-moves");
    let old = OldProgram::revived(&sandbox);
    let [racer, second] = old.two_games();
    // Behind "My Racer" in the order of the folder.
    old.link("Same Racer", racer.to_str().unwrap());
    let listed = old.game("Listed Game");
    old.link("Listed Link", listed.to_str().unwrap());
    let player = json!({ "added": [{ "key": "oxivr.added.0", "path": game(None, &listed).1 }] });
    write(&sandbox.own_file("player.json"), player.to_string());
    let before = old.state();

    let app = App::open_on_move(&sandbox);
    app.wait_for_focus_on("move");
    app.wait_for_parts(&[(GAMES, WAITS), (HOOKS, WAITS), (STEAMVR, WAITS)]);
    assert!(app.has_text("Move from Revived"));
    // The game with the link of its own name is shown like its exe.
    for name in ["My Racer", "Second Game", HOOKED, TWO_VALUES] {
        assert!(app.has_text(name), "{name}");
    }
    for name in ["Same Racer", "Listed Link", "Listed Game", FOREIGN] {
        assert!(!app.has_text(name), "{name}");
    }
    assert!(!app.has("tile") && !app.has("move-uninstall"));
    app.move_pictures("offered");
    assert_same(&before, &old.state());
    assert!(!was_steamvr_asked(&sandbox));

    app.press("move-start");
    app.wait_for_parts(&[(GAMES, DONE), (HOOKS, DONE), (STEAMVR, DONE)]);
    app.find(&[By::Id("move-uninstall"), By::Name("Uninstall Revived")]);
    app.move_pictures("done");
    let games = [
        game(None, &listed),
        game(None, &second),
        game(Some("My Racer"), &racer),
    ];
    assert_eq!(added(&sandbox), games);
    assert_eq!(removed(&sandbox), old.manifests);
    let moved = OldProgram::without_hooks(before);
    assert_same(&moved, &old.state());

    // "Keep"
    app.press("move-later");
    app.wait_for_the_end_of_the_page();
    app.wait_for_rows(&[("Listed Game", ""), ("My Racer", ""), ("Second Game", "")]);
    app.open_from_row();
    app.wait_for_parts(&[]);
    app.find(&[By::Id("move-uninstall")]);
    assert!(!app.has("move-start"));
    app.move_pictures("uninstall");
    assert!(sandbox.programs("Uninstall.exe").is_empty());
    app.press("move-uninstall");
    wait("the uninstaller", || {
        (!sandbox.programs("Uninstall.exe").is_empty()).then_some(())
    });
    app.wait_for_the_end_of_the_page();
    assert_eq!(app.error(), None);
    sandbox.end("Uninstall.exe");
    app.close();
    assert_same(&moved, &old.state());

    old.take_off_the_list();
    let app = App::open(&sandbox);
    app.press("runtime");
    // The window has found the old program, and still shows no page.
    app.find(&[By::Id("move-row")]);
    assert!(!app.has("move"));
    app.close_common_list();
    assert!(app.has("tile"));
    app.close();
    assert_eq!(added(&sandbox), games);
    assert_eq!(removed(&sandbox), old.manifests);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn closing_the_page_changes_nothing() {
    let sandbox = Sandbox::new("takeover-closing");
    let old = OldProgram::revived(&sandbox);
    let [racer, _] = old.two_games();
    let before = old.state();
    let player = sandbox.own_file("player.json");
    let settled = json!({
        "names": {}, "added": [], "runtime": null, "runtimes": {}, "move_settled": true,
        "debug": false,
    });
    let ways: [&dyn Fn(&App); 3] = [
        &|app| app.frame.press(VK_ESCAPE),
        &|app| app.press("PART_BackButton"),
        &|app| app.press("move-later"),
    ];
    let is_unchanged = || {
        assert_same(&before, &old.state());
        assert!(!was_steamvr_asked(&sandbox));
        assert!(sandbox.programs("Uninstall.exe").is_empty());
    };

    for close in ways {
        write(&player, "{}");
        let app = App::open_on_move(&sandbox);
        app.wait_for_focus_on("move");
        close(&app);
        app.wait_for_the_end_of_the_page();
        app.wait_for_focus(ADD);
        wait_for("player.json", &settled, || sandbox.player());
        is_unchanged();
        app.close();
    }

    let app = App::open(&sandbox);
    for close in ways {
        app.open_from_row();
        app.wait_for_focus_on("move");
        app.wait_for_parts(&[(GAMES, WAITS), (HOOKS, WAITS), (STEAMVR, WAITS)]);
        close(&app);
        app.wait_for_the_end_of_the_page();
        app.wait_for_focus_on("runtime");
    }
    is_unchanged();
    assert_eq!(sandbox.player(), settled);
    app.open_from_row();
    app.find(&[By::Name("My Racer"), By::Kind(UIA_TextControlTypeId)]);
    // An antivirus program may look at the new file.
    wait("the removal of the game", || fs::remove_file(&racer).ok());
    wait("the page without the game", || {
        (app.has_text("Second Game") && !app.has_text("My Racer")).then_some(())
    });
    app.close();

    // Nobody knows what this file says, so no page opens by itself, and closing one keeps the file.
    write(&player, "{");
    let app = App::open(&sandbox);
    wait("the error", || app.error());
    app.press("runtime");
    app.find(&[By::Id("move-row")]);
    assert!(!app.has("move"));
    app.close_common_list();
    app.open_from_row();
    app.frame.press(VK_ESCAPE);
    app.wait_for_the_end_of_the_page();
    app.close();
    assert_eq!(fs::read_to_string(&player).unwrap(), "{");
    assert!(!sandbox.own_file("player.broken.json").exists());
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn refused_rights_change_nothing() {
    let sandbox = Sandbox::new("takeover-refused");
    let old = OldProgram::revived(&sandbox);
    let [racer, second] = old.two_games();
    let before = old.state();
    let locked = [HOOKED, TWO_VALUES].map(Locked::new);

    let app = App::open_on_move(&sandbox);
    app.press("move-start");
    app.wait_for_parts(&[(GAMES, WAITS), (HOOKS, FAILED), (STEAMVR, WAITS)]);
    app.wait_for_reason("Windows did not remove the entries.");
    app.move_pictures("failed");
    assert!(!app.has("move-uninstall"));
    assert_same(&before, &old.state());
    assert!(added(&sandbox).is_empty());
    assert!(!was_steamvr_asked(&sandbox));

    drop(locked);
    // Retry
    app.press("move-start");
    app.wait_for_parts(&[(GAMES, DONE), (HOOKS, DONE), (STEAMVR, DONE)]);
    assert_same(&OldProgram::without_hooks(before), &old.state());
    let games = [game(None, &second), game(Some("My Racer"), &racer)];
    assert_eq!(added(&sandbox), games);
    assert_eq!(removed(&sandbox), old.manifests);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn steamvr_does_not_answer() {
    let sandbox = Sandbox::new("takeover-steamvr");
    let old = OldProgram::revived(&sandbox);
    let [racer, second] = old.two_games();
    let games = [game(None, &second), game(Some("My Racer"), &racer)];
    let app = App::open_on_move(&sandbox);
    for (mode, reason) in [
        ("deaf", "SteamVR does not answer. Start it and retry."),
        ("keep", "The entries could not be removed."),
    ] {
        sandbox.set_mode(mode);
        app.press("move-start");
        app.wait_for_reason(reason);
        app.wait_for_parts(&[(GAMES, DONE), (HOOKS, DONE), (STEAMVR, FAILED)]);
        assert!(!app.has("move-uninstall"), "{mode}");
        assert_eq!(added(&sandbox), games, "{mode}");
    }
    sandbox.set_mode("");
    app.press("move-start");
    app.wait_for_parts(&[(GAMES, DONE), (HOOKS, DONE), (STEAMVR, DONE)]);
    app.find(&[By::Id("move-uninstall")]);
    assert_eq!(added(&sandbox), games);
    // Asked once in vain, and then again.
    assert_eq!(
        removed(&sandbox),
        [&old.manifests[..], &old.manifests].concat()
    );
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn the_old_layout_of_revive() {
    let sandbox = Sandbox::new("takeover-old-layout");
    let injector = r"Revive\ReviveInjector_x64.exe";
    let mut old = OldProgram::none(&sandbox, "Old program", injector);
    write(&old.injector, "a program");
    old.enter(OLDER_PROGRAM, "", old.folder.to_str().unwrap());
    old.hook(HOOKED);
    old.list(&["support"]);
    let [racer, second] = old.two_games();
    let before = old.state();

    let app = App::open_on_move(&sandbox);
    app.wait_for_parts(&[(GAMES, WAITS), (HOOKS, WAITS), (STEAMVR, WAITS)]);
    assert!(app.has_text("Move from Revive"));
    app.press("move-start");
    // Without an uninstaller nothing is left to ask.
    app.wait_for_the_end_of_the_page();
    app.wait_for_rows(&[("My Racer", ""), ("Second Game", "")]);
    let games = [game(None, &second), game(Some("My Racer"), &racer)];
    assert_eq!(added(&sandbox), games);
    assert_eq!(removed(&sandbox), old.manifests);
    assert_same(&before.without(&format!(r"\{HOOKED}")), &old.state());
    app.has_no_row();
    app.close();

    // SteamVR's list still has the manifest, but without SteamVR nothing could take it off.
    let steamvr = sandbox.big.join("SteamVR");
    wait("SteamVR's folder to be free", || {
        fs::rename(&steamvr, sandbox.big.join("SteamVR-gone")).ok()
    });
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("My Racer", ""), ("Second Game", "")]);
    app.has_no_row();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn hooks_without_an_old_program() {
    /// `cmd` would read the `%` as its own.
    const NOT_REMOVABLE: &str = "Half%20Game.exe";
    let sandbox = Sandbox::new("takeover-hooks");
    let old = OldProgram::none(&sandbox, "Gone", "ReviveInjector.exe");
    old.hook(HOOKED);
    old.hook(NOT_REMOVABLE);
    let before = old.state();

    let app = App::open_on_move(&sandbox);
    app.wait_for_parts(&[(HOOKS, WAITS)]);
    assert!(app.has_text(HOOKED) && !app.has_text(NOT_REMOVABLE));
    app.press("move-start");
    app.wait_for_the_end_of_the_page();
    assert_same(&before.without(&format!(r"\{HOOKED}")), &old.state());
    // Each opening of the list is another look.
    app.has_no_row();
    app.has_no_row();
    assert_eq!(app.error(), None);
    let log = app.log();
    let line = "cannot remove the hook.cmd entry of ";
    assert_eq!(log.matches(line).count(), 1, "{log}");
    assert!(log.contains(NOT_REMOVABLE), "{log}");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn nothing_without_revive() {
    let sandbox = Sandbox::new("takeover-nothing");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let mut old = OldProgram::none(&sandbox, "Never there", "ReviveInjector.exe");
    old.foreign_debugger();
    old.list(&[]);
    let exe = old.game("Racer");
    old.link_to("My Racer", &exe, exe.to_str().unwrap());
    let before = old.state();

    let app = App::open(&sandbox);
    // The same view of the worker has the games and what it found of an old program.
    app.wait_for_rows(&[("A Game", "")]);
    assert!(!app.has("move"));
    app.has_no_row();
    assert!(!app.has("move"));
    app.close();
    assert_same(&before, &old.state());
    assert_eq!(sandbox.player(), Value::Null);
    assert!(!was_steamvr_asked(&sandbox));
}
