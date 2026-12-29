//! The window, used like a player does it and always as an ordinary user: the OpenXR loader ignores
//! the chosen runtime in a program with administrator rights, which the tests themselves have.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::{
    ACL, ACL_REVISION, AddAccessAllowedAce, CreateWellKnownSid, DACL_SECURITY_INFORMATION,
    InitializeAcl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, PSID, SECURITY_DESCRIPTOR,
    SECURITY_MAX_SID_SIZE, SetKernelObjectSecurity, SetSecurityDescriptorDacl, WinWorldSid,
};
use windows::Win32::System::Diagnostics::Debug::{DebugActiveProcess, DebugActiveProcessStop};
use windows::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_WRITE_DAC,
};
use windows::Win32::UI::Accessibility::{
    UIA_ButtonControlTypeId, UIA_ImageControlTypeId, UIA_MenuItemControlTypeId,
    UIA_TextControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_APPS, VK_ESCAPE, VK_F2, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_SETCLIENTAREAANIMATION, SendMessageTimeoutW,
    SystemParametersInfoW, WM_SETTINGCHANGE,
};
use windows::core::{Owned, w};

use crate::library::{Sandbox, copy, delete, exit_code, write};
use crate::run::{oculus, target};
use crate::screen::{By, Element, Picture, Reader, Window, has_oxivr, wait, wait_for};

/// The class that the window's library gives to it.
const CLASS: &str = "WinUIDesktopWin32WindowClass";

pub const ADD: &str = "Add game";
const BROKEN: &str = "This runtime does not work. Its files are missing.";
const NOT_KILLED: &str = "Windows did not allow the game to be ended.";

pub const DONE: &str = "Done";
pub const NOW: &str = "In progress";
pub const WAITS: &str = "Waiting";
pub const FAILED: &str = "Failed";

/// The steps of a game that has loaded LibOVR and does nothing with it.
pub const LIBRARY_LOADED: [&str; 4] = [DONE, DONE, NOW, WAITS];
/// The steps of a game that has a session and sends no picture.
pub const SESSION_MADE: [&str; 4] = [DONE, DONE, DONE, NOW];
/// The steps of a game that has not asked for LibOVR but shows a window.
const FLAT: [&str; 4] = [DONE, WAITS, WAITS, WAITS];

/// The theme of Windows, light or dark, as the names of the pictures have it.
pub const THEMES: [&str; 2] = ["light", "dark"];

/// Sets the theme and tells every window, as the Settings app does.
pub fn set_theme(theme: &str) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let is_light = if theme == "light" { "1" } else { "0" };
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let arguments = ["add", key, "/v", name, "/t", "REG_DWORD", "/d", is_light];
        let mut command = Command::new("reg");
        let done = command.args(arguments).arg("/f").output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    let what = LPARAM(w!("ImmersiveColorSet").as_ptr() as isize);
    let (window, message, none) = (HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0));
    unsafe { SendMessageTimeoutW(window, message, none, what, SMTO_ABORTIFHUNG, 1000, None) };
}

/// Windows' setting for animations. The window reads it once at its start.
fn set_animations(are_on: bool) {
    let value = usize::from(are_on) as *mut _;
    unsafe {
        SystemParametersInfoW(
            SPI_SETCLIENTAREAANIMATION,
            0,
            Some(value),
            Default::default(),
        )
    }
    .unwrap();
}

/// Our window.
pub struct App<'a> {
    sandbox: &'a Sandbox,
    /// `None`: something else has opened the window.
    program: Option<Child>,
    pub frame: Window,
    reader: Reader,
}

impl<'a> App<'a> {
    /// Opens the window in the light theme and without animations, so that it soon stands still.
    #[track_caller]
    pub fn open(sandbox: &'a Sandbox) -> Self {
        Self::open_with(sandbox, false)
    }

    #[track_caller]
    fn open_with(sandbox: &'a Sandbox, has_animations: bool) -> Self {
        let app = Self::start(sandbox, &target().join("oxivr-app.exe"), has_animations);
        app.find(&[By::Id("tile"), By::Name(ADD)]);
        app
    }

    /// Opens the window that shows the page of the move by itself, in the place of the shelf.
    #[track_caller]
    pub fn open_on_move(sandbox: &'a Sandbox) -> Self {
        let app = Self::start(sandbox, &target().join("oxivr-app.exe"), false);
        app.find(&[By::Id("move")]);
        app
    }

    /// Opens the window of another copy of the program.
    #[track_caller]
    pub fn open_program(sandbox: &'a Sandbox, program: &Path) -> Self {
        let app = Self::start(sandbox, program, false);
        app.find(&[By::Id("tile"), By::Name(ADD)]);
        app
    }

    /// Waits for a window that another program of the test opens.
    #[track_caller]
    pub fn take_over(sandbox: &'a Sandbox) -> Self {
        let app = Self::wait_for_window(sandbox, None);
        app.find(&[By::Id("tile"), By::Name(ADD)]);
        app
    }

    #[track_caller]
    fn start(sandbox: &'a Sandbox, program: &Path, has_animations: bool) -> Self {
        set_animations(has_animations);
        set_theme("light");
        let program = sandbox.start(&mut sandbox.as_user(program));
        Self::wait_for_window(sandbox, Some(program))
    }

    #[track_caller]
    fn wait_for_window(sandbox: &'a Sandbox, program: Option<Child>) -> Self {
        let frame = wait("the window", || sandbox.windows(CLASS).first().copied());
        frame.lay_on_top();
        frame.to_front();
        Self {
            sandbox,
            program,
            frame,
            reader: Reader::new(),
        }
    }

    #[track_caller]
    pub fn close(self) {
        match self.program {
            Some(mut program) => {
                self.frame.close();
                assert_eq!(exit_code(&mut program), 0);
            }
            None => self.frame.close_program(),
        }
    }

    fn all(&self, by: &[By]) -> Vec<Element> {
        self.reader.all(self.frame.process(), by)
    }

    pub fn first(&self, by: &[By]) -> Option<Element> {
        self.all(by).into_iter().next()
    }

    pub fn has(&self, id: &str) -> bool {
        self.first(&[By::Id(id)]).is_some()
    }

    #[track_caller]
    pub fn find(&self, by: &[By]) -> Element {
        wait(&format!("{by:?}"), || self.first(by))
    }

    #[track_caller]
    pub fn wait_until_gone(&self, id: &str) {
        wait(&format!("the end of {id}"), || {
            (!self.has(id)).then_some(())
        });
    }

    /// Presses the button with this id.
    #[track_caller]
    pub fn press(&self, id: &str) {
        self.find(&[By::Id(id)]).press();
    }

    /// Waits until the keyboard is at an element with this name.
    #[track_caller]
    pub fn wait_for_focus(&self, name: &str) {
        wait_for("the element with the focus", &name.to_owned(), || {
            self.reader.focused().map(|e| e.name()).unwrap_or_default()
        });
    }

    /// The same by the id of the element.
    #[track_caller]
    pub fn wait_for_focus_on(&self, id: &str) {
        wait_for(
            "the id of the element with the focus",
            &id.to_owned(),
            || self.reader.focused().map(|e| e.id()).unwrap_or_default(),
        );
    }

    /// Does a text with these words show?
    fn shows(&self, words: &str) -> bool {
        let texts = self.all(&[By::Kind(UIA_TextControlTypeId)]);
        texts.iter().any(|text| text.name().contains(words))
    }

    /// The text of the open error below the title bar.
    pub fn error(&self) -> Option<String> {
        self.first(&[By::Id("Message")]).map(|text| text.name())
    }

    /// The button of this game, with everything on its picture.
    #[track_caller]
    pub fn tile(&self, game: &str) -> Element {
        self.find(&[By::Id("tile"), By::Name(&format!("{game}, start"))])
    }

    fn in_tile(&self, game: &str, id: &str) -> Option<String> {
        let parts = self.reader.below(&self.tile(game), &[By::Id(id)]);
        parts.first().map(Element::name)
    }

    /// The games on the shelf, each with the words of its badge.
    pub fn rows(&self) -> Vec<(String, String)> {
        let tiles = self.all(&[By::Id("tile")]).into_iter();
        let rows = tiles.filter_map(|tile| {
            let name = tile.name().strip_suffix(", start")?.to_owned();
            let badges = self.reader.below(&tile, &[By::Id("badge")]);
            let badge = badges.first().map(Element::name).unwrap_or_default();
            // WinUI puts a word of its own before the name of a ring.
            let badge = match badge.ends_with("Starting") {
                true => "Starting".to_owned(),
                false => badge,
            };
            Some((name, badge))
        });
        rows.collect()
    }

    #[track_caller]
    pub fn wait_for_rows(&self, rows: &[(&str, &str)]) {
        let rows = rows
            .iter()
            .map(|(name, badge)| (name.to_string(), badge.to_string()));
        wait_for("the shelf", &rows.collect(), || self.rows());
    }

    /// The buttons with this id that lie on the tile of the game. They are no part of the tile.
    fn beside(&self, game: &str, id: &str) -> Option<Element> {
        let tile = self.tile(game);
        let mut buttons = self.all(&[By::Id(id)]).into_iter();
        buttons.find(|button| tile.is_under(button))
    }

    /// Opens the game from the shelf, which also starts it when it does not run.
    #[track_caller]
    pub fn open_game(&self, game: &str) {
        self.tile(game).press();
        self.wait_for_card(game);
    }

    /// Waits until the cover fills the window. Then the shelf is gone, also for UI Automation.
    #[track_caller]
    fn wait_for_card(&self, game: &str) {
        self.find(&[By::Id("game"), By::Name(game)]);
        self.wait_until_gone("tile");
    }

    #[track_caller]
    pub fn wait_for_shelf(&self) {
        self.wait_until_gone("game");
        self.find(&[By::Id("tile"), By::Name(ADD)]);
    }

    /// The button in the title bar.
    #[track_caller]
    pub fn back(&self) {
        self.press("PART_BackButton");
        self.wait_for_shelf();
    }

    /// The states of the four steps in the card. Empty when it shows none.
    fn steps(&self) -> Vec<String> {
        let steps = ["step0", "step1", "step2", "step3"];
        let steps = steps
            .iter()
            .filter_map(|id| self.first(&[By::Id(id)]))
            .map(|step| step.help());
        steps.collect()
    }

    #[track_caller]
    pub fn wait_for_steps(&self, steps: [&str; 4]) {
        let steps = steps.map(str::to_owned).to_vec();
        wait_for("the steps", &steps, || self.steps());
    }

    /// Waits until the headset shows the game: only then the steps go while it runs.
    #[track_caller]
    pub fn wait_for_picture(&self) {
        wait("the card of a game in the headset", || {
            (self.has("show") && self.has("kill") && !self.has("step0") && !self.has("retry"))
                .then_some(())
        });
    }

    /// Waits until the open game has ended as it should.
    #[track_caller]
    pub fn wait_for_a_good_end(&self) {
        self.find(&[By::Id("play")]);
        assert!(!self.has("retry") && !self.has("reason") && !self.has("step0"));
    }

    /// Kills a game that has a window: the first click only asks.
    #[track_caller]
    fn kill_with_two_clicks(&self) {
        self.find(&[By::Id("show")]);
        assert!(!self.asks_before_kill());
        self.press("kill");
        wait("the word on the button", || {
            self.asks_before_kill().then_some(())
        });
        self.press("kill");
    }

    /// Does the button to kill show its word? The next click ends the game then.
    fn asks_before_kill(&self) -> bool {
        let by = [By::Name("Kill"), By::Kind(UIA_TextControlTypeId)];
        self.first(&by).is_some()
    }

    /// The button in the title bar says the runtime, and what is wrong or known.
    #[track_caller]
    pub fn wait_for_runtime(&self, name: &str) {
        wait_for("the runtime in the title bar", &name.to_owned(), || {
            let button = self.first(&[By::Id("runtime")]);
            button.map(|button| button.name()).unwrap_or_default()
        });
    }

    /// The rows of the open list of runtimes.
    fn list(&self) -> Vec<Element> {
        let ids = ["chosen", "runtime-row"];
        let mut rows: Vec<Element> = ids.iter().flat_map(|id| self.all(&[By::Id(id)])).collect();
        rows.sort_by_key(|row| row.place().top);
        rows
    }

    /// Waits until the list has these rows. A broken runtime has a `!` before its name, and the
    /// chosen one a `*`.
    #[track_caller]
    fn wait_for_list(&self, rows: &[&str]) {
        let rows = rows.iter().map(|row| row.to_string()).collect::<Vec<_>>();
        wait_for("the list of runtimes", &rows, || {
            let rows = self.list().into_iter().map(|row| {
                let broken = if row.help() == BROKEN { "!" } else { "" };
                let chosen = if row.id() == "chosen" { "*" } else { "" };
                format!("{chosen}{broken}{}", row.name())
            });
            rows.collect()
        });
    }

    /// Picks a runtime in the open list, which closes it.
    #[track_caller]
    pub fn pick(&self, name: &str) {
        let row = wait(&format!("{name} in the list"), || {
            self.list().into_iter().find(|row| row.name() == name)
        });
        row.press();
        wait("the end of the list", || {
            self.list().is_empty().then_some(())
        });
    }

    /// Opens the list beside the play button of this game.
    #[track_caller]
    fn open_once(&self, game: &str) {
        wait("the arrow beside the play button", || {
            self.beside(game, "play-on")
        })
        .press();
        wait("the list", || (!self.list().is_empty()).then_some(()));
    }

    fn menu_item(&self, name: &str) -> Option<Element> {
        self.first(&[By::Kind(UIA_MenuItemControlTypeId), By::Name(name)])
    }

    #[track_caller]
    fn find_menu_item(&self, name: &str) -> Element {
        wait(&format!("{name} in the menu"), || self.menu_item(name))
    }

    /// Opens the menu of this game and waits until it is there.
    #[track_caller]
    fn open_menu(&self, game: &str) {
        wait("the three dots", || self.beside(game, "more")).press();
        self.find_menu_item("Rename");
    }

    #[track_caller]
    fn close_menu(&self) {
        // The first Esc closes only the menu below an item.
        wait("the end of the menu", || {
            if self.menu_item("Rename").is_none() {
                return Some(());
            }
            self.frame.press(VK_ESCAPE);
            None
        });
    }

    /// Writes into the open field for the name and ends with this key.
    #[track_caller]
    fn type_name(&self, name: &str, is_kept: bool) {
        wait("the focus in the field for the name", || {
            self.reader.focused().filter(|field| field.id() == "name")
        })
        .set_value(name);
        let key = if is_kept { VK_RETURN } else { VK_ESCAPE };
        self.frame.press(key);
        self.wait_until_gone("name");
    }

    /// Adds this program in the file dialog.
    #[track_caller]
    fn choose_program(&self, exe: &Path) {
        self.find(&[By::Id("tile"), By::Name(ADD)]).press();
        let dialog = wait("the file dialog", || {
            let mut dialogs = self.sandbox.windows("#32770").into_iter();
            dialogs.find(|dialog| dialog.text() == "Choose the file of the game")
        });
        self.reader.choose_file(dialog, exe.to_str().unwrap());
    }

    /// Changes the theme of Windows and waits until the shelf has it.
    #[track_caller]
    pub fn set_theme(&self, theme: &str) {
        set_theme(theme);
        wait("the theme in the window", || {
            // An empty place in the title bar.
            let [_, green, _] = self.frame.screen().at(300, 12);
            ((green > 128) == (theme == "light")).then_some(())
        });
    }

    /// The colour of the tile's picture on this screen, at this part of its width and in the middle
    /// of its height.
    fn colour(&self, screen: &Picture, tile: &Element, part: f64) -> [u8; 3] {
        let (frame, tile) = (self.frame.place(), tile.place());
        // The picture lies 8 inside the tile and has 16 to 9.
        let width = f64::from(tile.right - tile.left - 16);
        let x = tile.left - frame.left + 8 + (width * part) as i32;
        let y = tile.top - frame.top + 8 + (width * 9.0 / 32.0) as i32;
        screen.at(x, y)
    }

    /// Saves what the player sees, as soon as it stands still.
    pub fn picture(&self, name: &str) {
        self.sandbox.picture(self.frame, name);
    }

    /// The log of this window.
    pub fn log(&self) -> String {
        let log = format!("oxivr-app-{}.log", self.frame.process());
        self.sandbox.logs(&log)
    }
}

/// Gives the game a cover that goes from this colour to black. Red, green and blue.
pub fn cover(game: &str, [red, green, blue]: [u8; 3]) {
    const SIZE: (u32, u32) = (640, 360);
    let pixels = (0..SIZE.0 * SIZE.1).map(|index| {
        let part = |colour: u8| (u32::from(colour) * (SIZE.1 - index / SIZE.0) / SIZE.1) as u8;
        [part(blue), part(green), part(red), 0]
    });
    let picture = Picture {
        width: SIZE.0,
        pixels: pixels.collect(),
    };
    let assets = oculus().join(r"CoreData\Software\StoreAssets");
    let file = assets.join(format!(r"{game}_assets\cover_landscape_image_large.png"));
    // Windows looks at the content, not at the ending.
    write(&file, picture.file());
}

impl Sandbox {
    /// `player.json`, or null without one.
    pub fn player(&self) -> Value {
        let file = fs::read(self.own_file("player.json"));
        // While it is written there is none.
        let file = file
            .ok()
            .and_then(|file| serde_json::from_slice(&file).ok());
        file.unwrap_or_default()
    }

    /// Saves what the player sees, as soon as it stands still.
    pub fn picture(&self, window: Window, name: &str) {
        const STILL: Duration = Duration::from_millis(300);
        // The ring of a start never stands still.
        const LONGEST: Duration = Duration::from_secs(3);
        let begin = Instant::now();
        let (mut last, mut since) = (window.screen(), begin);
        while since.elapsed() < STILL && begin.elapsed() < LONGEST {
            std::thread::sleep(Duration::from_millis(20));
            let next = window.screen();
            if next.pixels != last.pixels {
                since = Instant::now();
            }
            last = next;
        }
        self.save(name, &last);
    }

    pub fn save(&self, name: &str, picture: &Picture) {
        let file = self.data.join(format!("{name}.bmp"));
        fs::write(file, picture.file()).unwrap();
    }

    /// An OpenXR runtime of which only the files exist.
    fn empty_runtime(&self, name: &str) -> PathBuf {
        let library = self.runtime_folder(name).join("library.dll");
        write(&library, "");
        self.runtime(name, &library)
    }

    /// Ends all programs with this name from outside, as the Task Manager does.
    #[track_caller]
    pub fn end(&self, name: &str) {
        for id in self.programs(name) {
            let id = id.to_string();
            let mut command = Command::new("taskkill");
            let done = command.args(["/F", "/PID", &id]).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        }
    }

    #[track_caller]
    pub fn wait_for_end(&self, name: &str) {
        wait(&format!("the end of {name}"), || {
            self.programs(name).is_empty().then_some(())
        });
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn shelf() {
    let sandbox = Sandbox::new("window-shelf");
    let first = sandbox.library("first", &sandbox.big.join("first"));
    let disk = sandbox.library("disk", &sandbox.big.join("disk"));
    for (library, name, colour) in [
        (&first, "amber-valley", [230, 90, 40]),
        (&first, "blue-cave", [40, 90, 230]),
        (&first, "copper-moon", [200, 120, 60]),
        (&first, "deep-forest", [30, 150, 70]),
        (&first, "east-line", [150, 50, 170]),
        (&disk, "far-tunnel", [40, 150, 230]),
    ] {
        sandbox.install(library, name, "Game.exe", "--plain");
        cover(name, colour);
    }
    assert_eq!(sandbox.sync(), 0);
    sandbox.unplug("disk");
    sandbox.default_runtime(&sandbox.empty_runtime("First runtime"));
    let own = sandbox.empty_runtime("Second runtime");
    sandbox.empty_runtime("Third runtime");
    let player = json!({ "runtimes": { "oxivr.game.blue-cave": own } });
    write(&sandbox.own_file("player.json"), player.to_string());

    let app = App::open(&sandbox);
    wait("our icon on the window", || {
        (app.frame.icons() == [true; 2]).then_some(())
    });
    app.wait_for_rows(&[
        ("Amber Valley", ""),
        ("Blue Cave", ""),
        ("Copper Moon", ""),
        ("Deep Forest", ""),
        ("East Line", ""),
        ("Far Tunnel", "Disk not connected"),
    ]);
    app.wait_for_runtime("First runtime");
    assert!(app.shows(env!("CARGO_PKG_VERSION")));
    let pill = |game| app.in_tile(game, "own-runtime");
    assert_eq!(pill("Blue Cave").as_deref(), Some("Second runtime"));
    assert_eq!(pill("Amber Valley"), None);
    assert!(app.beside("Amber Valley", "play-on").is_some());
    assert!(app.beside("Far Tunnel", "play-on").is_none());
    assert!(app.beside("Far Tunnel", "more").is_some());
    let shows = |game: &str, fits: fn([i32; 3]) -> bool| {
        let tile = app.tile(game);
        wait(&format!("the cover of {game}"), || {
            let colour = app.colour(&app.frame.screen(), &tile, 0.2);
            fits(colour.map(i32::from)).then_some(())
        });
    };
    shows("Amber Valley", |[blue, _, red]| red > blue + 50);
    shows("Blue Cave", |[blue, _, red]| blue > red + 50);
    shows("Far Tunnel", |[blue, _, red]| (blue - red).abs() < 10);

    // Another start of the window only shows this one.
    let mut second = sandbox.start(&mut sandbox.as_user(&target().join("oxivr-app.exe")));
    assert_eq!(exit_code(&mut second), 0);
    assert_eq!(sandbox.windows(CLASS), [app.frame]);

    for theme in THEMES {
        app.set_theme(theme);
        app.picture(&format!("shelf-{theme}"));
        app.press("runtime");
        app.wait_for_list(&["*First runtime", "Second runtime", "Third runtime"]);
        app.picture(&format!("list-{theme}"));
        app.pick("First runtime");
        app.open_menu("Amber Valley");
        app.find_menu_item("Runtime: First runtime").expand();
        app.find_menu_item("Third runtime");
        app.picture(&format!("menu-{theme}"));
        app.close_menu();
        app.open_once("Amber Valley");
        app.picture(&format!("once-{theme}"));
        app.frame.press(VK_ESCAPE);
        wait("the end of the list", || {
            app.list().is_empty().then_some(())
        });
    }
    app.set_theme("light");
    app.frame.resize(496, 608);
    let [left, right] = ["Amber Valley", "Copper Moon"].map(|game| app.tile(game));
    wait("two columns", || {
        let (left, right) = (left.place(), right.place());
        (left.left == right.left && left.top < right.top).then_some(())
    });
    app.picture("narrow-light");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn one_click_starts() {
    let sandbox = Sandbox::new("window-one-click");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", "")]);

    app.open_game("A Game");
    let game = sandbox.wait_for_game();
    app.wait_for_steps(FLAT);
    app.find(&[By::Id("show")]);
    app.find(&[By::Id("kill")]);
    app.back();
    app.wait_for_rows(&[("A Game", "Running")]);
    assert!(app.beside("A Game", "play-on").is_none());
    // The way back and another click start nothing.
    app.open_game("A Game");
    app.wait_for_steps(FLAT);
    assert_eq!(sandbox.programs("Game.exe"), [game.process()]);
    app.frame.to_front();
    app.press("show");
    wait("the game in front", || game.is_in_front().then_some(()));
    game.close_program();
    app.wait_for_a_good_end();
    app.back();
    app.wait_for_rows(&[("A Game", "")]);

    app.frame.to_front();
    app.tile("A Game").focus();
    app.frame.press(VK_RETURN);
    app.wait_for_card("A Game");
    let game = sandbox.wait_for_game();
    app.find(&[By::Id("show")]);
    game.close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn steps_of_a_game_that_loads_libovr() {
    let sandbox = Sandbox::new("window-library");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach library");
    sandbox.default_runtime(&sandbox.empty_runtime("The runtime"));
    let another = sandbox.empty_runtime("Another runtime");
    let app = App::open(&sandbox);
    app.open_game("A Game");
    app.wait_for_steps(LIBRARY_LOADED);
    let names = ["step0", "step1", "step2", "step3"].map(|id| app.find(&[By::Id(id)]).name());
    assert_eq!(names, ["Game", "OxiVR", "The runtime", "Headset"]);
    app.find(&[By::Id("ring")]);
    // Its window may be a game that the player plays on the monitor.
    app.find(&[By::Id("show")]);
    app.back();
    app.wait_for_rows(&[("A Game", "Running")]);

    app.open_game("A Game");
    app.find(&[By::Id("show")]);
    app.press("kill");
    wait("the word on the button", || {
        app.asks_before_kill().then_some(())
    });
    // It lives on. The new name shows that the window has looked at everything after the click.
    sandbox.default_runtime(&another);
    app.wait_for_runtime("Another runtime");
    let game = sandbox.wait_for_game();
    assert_eq!(sandbox.programs("Game.exe"), [game.process()]);
    game.close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn steps_without_the_launcher() {
    let sandbox = Sandbox::new("window-no-launcher");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --reach library");
    let app = App::open(&sandbox);
    sandbox.launch_game("oxivr.game.a-game");
    app.wait_for_rows(&[("A Game", "Running")]);
    sandbox.end("oxivr-launch.exe");
    app.open_game("A Game");
    app.wait_for_steps(LIBRARY_LOADED);
    app.close();

    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", "Running")]);
    app.open_game("A Game");
    app.wait_for_steps(LIBRARY_LOADED);
    assert_eq!(sandbox.programs("Game.exe").len(), 1);
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn a_click_right_after_the_end_starts_the_game() {
    let sandbox = Sandbox::new("window-click-after-end");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let app = App::open(&sandbox);
    sandbox.launch_game("oxivr.game.a-game");
    app.wait_for_rows(&[("A Game", "Running")]);
    sandbox.wait_for_game().close_program();
    // The window looks only every two seconds, so it still takes the game for a running one.
    app.open_game("A Game");
    app.wait_for_steps(FLAT);
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn game_that_ends_at_once() {
    let sandbox = Sandbox::new("window-ends-at-once");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    // As the exit code of the launcher, 12 would mean something else.
    sandbox.install(&library, "bad-end", "Bad.exe", "--plain --exit 12");
    sandbox.install(&library, "good-end", "Good.exe", "--plain --exit 0");
    cover("bad-end", [230, 120, 90]);
    let app = App::open(&sandbox);
    app.open_game("Bad End");
    app.wait_for_steps([DONE, FAILED, WAITS, WAITS]);
    app.find(&[By::Id("retry")]);
    assert!(!app.has("reason"));
    assert!(app.shows("the game ended with exit code 12"));
    // The card shows errors in red.
    let log = sandbox.logs("oxivr-launch");
    for error in [
        "Windows has no OpenXR runtime",
        "the game ended with exit code 12",
    ] {
        assert!(log.contains(&format!("error: {error}")), "{log}");
    }
    app.picture("error-dark");
    app.back();
    app.wait_for_rows(&[("Bad End", ""), ("Good End", "")]);
    app.open_game("Good End");
    app.wait_for_a_good_end();
    app.close();
}

/// With animations, the player sees how the first line of a start fills from the left, also when the
/// game ends before its card is there.
#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn a_line_fills_from_the_left() {
    let sandbox = Sandbox::new("window-line");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let reach = "--plain --hidden --reach library";
    sandbox.install(&library, "loading", "Loading.exe", reach);
    sandbox.install(&library, "bad-end", "Bad.exe", "--plain --exit 12");
    // Not blue: while such a cover grows, its edge would look like a line that fills.
    cover("loading", [230, 120, 90]);
    cover("bad-end", [230, 120, 90]);
    let app = App::open_with(&sandbox, true);
    app.wait_for_rows(&[("Bad End", ""), ("Loading", "")]);
    a_line_fills(&app, "Bad End", [DONE, FAILED, WAITS, WAITS]);
    app.back();
    app.wait_for_shelf();
    a_line_fills(&app, "Loading", [DONE, DONE, NOW, WAITS]);
    app.press("kill");
    app.wait_for_shelf();
    app.close();
}

#[track_caller]
fn a_line_fills(app: &App, game: &str, steps: [&str; 4]) {
    app.tile(game).press();
    // The place of the line is known only later, so the pictures come first.
    let mut screens = Vec::new();
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(5) && screens.len() < 200 {
        screens.push(app.frame.screen());
        std::thread::sleep(Duration::from_millis(15));
    }
    app.wait_for_steps(steps);
    let frame = app.frame.place();
    let [from, to] = ["step0", "step1"].map(|id| app.find(&[By::Id(id)]).place());
    let y = (from.top + from.bottom) / 2 - frame.top;
    // From the edges of the circles, which are 9 or 10 outside of their icons, and the space of 8.
    let (left, right) = (from.right - frame.left + 22, to.left - frame.left - 22);
    // The accent is blue, the empty line grey.
    let is_filled = |screen: &Picture, x| {
        let [blue, _, red] = screen.at(x, y);
        i32::from(blue) - i32::from(red) > 60
    };
    let filled: Vec<[bool; 2]> = screens
        .iter()
        .map(|screen| [left, right].map(|x| is_filled(screen, x)))
        .collect();
    assert_eq!(filled.last(), Some(&[true, true]), "{game}: {filled:?}");
    assert!(
        filled.contains(&[true, false]),
        "{game}, never half full: {filled:?}"
    );
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn kill() {
    let sandbox = Sandbox::new("window-kill");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let hidden = "--plain --hidden --starts 1";
    sandbox.install(&library, "hidden", "Hidden.exe", hidden);
    let library_loaded = "--plain --hidden --reach library";
    sandbox.install(&library, "loading", "Loading.exe", library_loaded);
    sandbox.install(&library, "visible", "Visible.exe", "--plain --starts 1");
    cover("loading", [90, 80, 200]);
    let app = App::open(&sandbox);
    let all = [("Hidden", ""), ("Loading", ""), ("Visible", "")];
    app.wait_for_rows(&all);

    // Without a window nobody plays, so one click is enough.
    app.open_game("Hidden");
    // It lies outside of the game's folder.
    let other = wait("the other program of the game", || {
        sandbox.programs("PING.EXE").first().copied()
    });
    app.wait_for_steps([DONE, NOW, WAITS, WAITS]);
    assert!(!app.has("show"));
    app.press("kill");
    sandbox.wait_for_end("Hidden.exe");
    app.wait_for_shelf();
    app.wait_for_rows(&all);
    assert_eq!(sandbox.programs("PING.EXE"), [other]);

    app.open_game("Loading");
    app.wait_for_steps(LIBRARY_LOADED);
    assert!(!app.has("show"));
    app.picture("start-dark");
    app.press("kill");
    sandbox.wait_for_end("Loading.exe");
    app.wait_for_shelf();

    app.open_game("Visible");
    let game = sandbox.wait_for_game();
    app.kill_with_two_clicks();
    sandbox.wait_for_end("Visible.exe");
    assert!(!game.exists());
    app.wait_for_shelf();
    app.wait_for_rows(&all);
    assert_eq!(sandbox.programs("PING.EXE").len(), 2);
    assert_eq!(app.error(), None);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn kill_ends_one_run_only() {
    let sandbox = Sandbox::new("window-kill-one-run");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let app = App::open(&sandbox);
    for has_launcher in [true, false] {
        app.wait_for_rows(&[("A Game", "")]);
        sandbox.launch_game("oxivr.game.a-game");
        app.wait_for_rows(&[("A Game", "Running")]);
        if !has_launcher {
            sandbox.end("oxivr-launch.exe");
        }
        let old = sandbox.wait_for_game().process();
        app.open_game("A Game");
        app.kill_with_two_clicks();
        app.wait_for_shelf();
        sandbox.wait_for_end("Game.exe");

        // The card shows this only after a look at the game, and a look ends games first.
        app.open_game("A Game");
        app.find(&[By::Id("show")]);
        app.wait_for_steps(FLAT);
        let game = sandbox.wait_for_game();
        assert_ne!(game.process(), old);
        assert_eq!(sandbox.programs("Game.exe"), [game.process()]);
        game.close_program();
        app.wait_for_a_good_end();
        app.back();
    }
    app.close();
}

/// Gives everyone only these rights to the object, which needs a handle with `WRITE_DAC`.
pub fn allow_only(object: HANDLE, rights: u32) {
    // Numbers of 4 bytes, because Windows wants a SID and a list to lie like them.
    let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
    let mut size = size_of_val(&sid) as u32;
    let mut list = [0u32; 64];
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    unsafe {
        // SAFETY: every structure lives until the last call.
        let everyone = PSID(sid.as_mut_ptr().cast());
        CreateWellKnownSid(WinWorldSid, None, Some(everyone), &mut size).unwrap();
        let length = size_of_val(&list) as u32;
        let list: *mut ACL = list.as_mut_ptr().cast();
        InitializeAcl(list, length, ACL_REVISION).unwrap();
        // What the list does not name is forbidden.
        AddAccessAllowedAce(list, ACL_REVISION, rights, everyone).unwrap();
        let descriptor = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
        InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION).unwrap();
        SetSecurityDescriptorDacl(descriptor, true, Some(list), false).unwrap();
        SetKernelObjectSecurity(object, DACL_SECURITY_INFORMATION, descriptor).unwrap();
    }
}

/// Takes the right to end this process from every program without the debug privilege.
fn forbid_the_end(process: u32) {
    // SAFETY: the new handle belongs only to us.
    let process = unsafe { Owned::new(OpenProcess(PROCESS_WRITE_DAC, false, process).unwrap()) };
    let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    allow_only(*process, rights.0);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn kill_that_windows_refuses() {
    let sandbox = Sandbox::new("window-kill-refused");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let app = App::open(&sandbox);
    app.open_game("A Game");
    let game = sandbox.wait_for_game();
    app.find(&[By::Id("show")]);
    forbid_the_end(game.process());
    app.kill_with_two_clicks();
    let error = wait("the error", || app.error());
    assert!(error.starts_with(NOT_KILLED), "{error}");
    assert_eq!(sandbox.programs("Game.exe"), [game.process()]);

    game.close_program();
    // The window still knows that the player wanted this end, so it goes back to the shelf.
    app.wait_for_shelf();
    app.wait_for_rows(&[("A Game", "")]);
    // The error was the only one, and no later look has tried it again.
    app.press("CloseButton");
    app.wait_until_gone("Message");
    let log = app.log();
    assert_eq!(log.matches("error: cannot end ").count(), 1, "{log}");
    app.close();
}

/// Brings `oxivr.dll` back, which the test game hides in one test, also when that test fails.
struct Hidden;

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = fs::rename(
            target().join("oxivr.dll.hidden"),
            target().join("oxivr.dll"),
        );
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn failed_start() {
    const LAUNCHER: &str = "oxivr-launch.exe";
    let sandbox = Sandbox::new("window-failed-start");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let disk = sandbox.library("disk", &sandbox.big.join("disk"));
    sandbox.install(&disk, "away", "Game.exe", "--plain");
    let dll = target().join("oxivr.dll");
    let parameters = format!(r#"--plain --starts 1 --hide "{}""#, dll.display());
    sandbox.install(&library, "blocked", "Blocked.exe", &parameters);
    let missing = sandbox.install(&library, "missing", "Missing.exe", "--plain");
    let wrong = sandbox.install(&library, "wrong", "Wrong.exe", "--plain");
    write(&wrong, "no program");
    assert_eq!(sandbox.sync(), 0);
    fs::remove_file(&missing).unwrap();
    sandbox.unplug("disk");
    let app = App::open(&sandbox);
    let all = [
        ("Away", "Disk not connected"),
        ("Blocked", ""),
        ("Missing", "Program file missing"),
        ("Wrong", ""),
    ];
    app.wait_for_rows(&all);

    for (game, words) in [
        ("Away", "The disk with the game “Away” is not connected."),
        ("Missing", "The program file of the game “Missing” is"),
        ("Wrong", "Windows does not recognise the file “Wrong”"),
    ] {
        app.open_game(game);
        app.wait_for_steps([FAILED, WAITS, WAITS, WAITS]);
        let reason = app.find(&[By::Id("reason")]).name();
        assert!(reason.contains(words), "{reason}");
        assert!(app.shows("the game was not started"), "{game}");
        app.find(&[By::Id("retry")]);
        app.find(&[By::Id("folder")]);
        app.press("copy");
        wait("the copied text", || {
            let mut command = Command::new("powershell");
            let arguments = ["-NoProfile", "-Command", "Get-Clipboard -Raw"];
            let copied = command.args(arguments).output().unwrap().stdout;
            let copied = String::from_utf8_lossy(&copied);
            // The quotation marks of the reason do not survive the way through the pipe.
            let has_log = copied.contains("the game was not started");
            let has_name = copied.contains(&format!("oxivr.game.{}", game.to_lowercase()));
            (has_log && has_name).then_some(())
        });
        app.back();
    }
    app.wait_for_rows(&all);

    // As soon as the player has put the file back, the card starts the game.
    app.open_game("Missing");
    app.wait_for_steps([FAILED, WAITS, WAITS, WAITS]);
    copy(&target().join("oxivr-testgame.exe"), &missing);
    app.press("retry");
    app.find(&[By::Id("show")]);
    app.wait_for_steps(FLAT);
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.back();

    let hidden = Hidden;
    app.open_game("Blocked");
    app.wait_for_steps([DONE, FAILED, WAITS, WAITS]);
    let game = sandbox.wait_for_game();
    drop(hidden);
    let reason = app.find(&[By::Id("reason")]).name();
    let words = "OxiVR cannot get into the game “Blocked”.";
    assert!(reason.starts_with(words), "{reason}");
    assert!(!has_oxivr(game.process()));
    assert!(app.shows("it runs without OxiVR"));
    app.find(&[By::Id("show")]);
    app.back();
    // A click on a game that still runs only opens its card.
    let (games, launchers) = (sandbox.programs("Blocked.exe"), sandbox.programs(LAUNCHER));
    assert_eq!((games.len(), launchers.len()), (1, 1));
    app.open_game("Blocked");
    app.wait_for_steps([DONE, FAILED, WAITS, WAITS]);
    app.find(&[By::Id("show")]);
    app.find(&[By::Id("kill")]);
    assert!(!app.has("retry"));
    assert_eq!(sandbox.programs("Blocked.exe"), games);
    assert_eq!(sandbox.programs(LAUNCHER), launchers);
    game.close_program();
    app.find(&[By::Id("retry")]);
    app.wait_for_steps([DONE, FAILED, WAITS, WAITS]);

    assert!(sandbox.messages().is_empty());
    assert_eq!(app.error(), None);
    app.close();
}

/// A log of several megabytes and one with a single endless line.
#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn long_log() {
    let sandbox = Sandbox::new("window-long-log");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let parameters = "--plain --hidden --reach library";
    sandbox.install(&library, "a-game", "Game.exe", parameters);
    let app = App::open(&sandbox);
    // The card stands on its lower edge, so a higher one would move its steps up.
    let failed_place = || {
        app.wait_for_steps(LIBRARY_LOADED);
        sandbox.end("Game.exe");
        app.wait_for_steps([DONE, DONE, FAILED, WAITS]);
        app.find(&[By::Id("retry")]);
        let step = app.find(&[By::Id("step0")]).place();
        let copy = app.find(&[By::Id("copy")]).place();
        [step.left, step.top, copy.right, copy.top]
    };
    app.open_game("A Game");
    let usual = failed_place();

    app.press("retry");
    app.wait_for_steps(LIBRARY_LOADED);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let seconds = now.as_secs();
    let line = |text: &str| {
        let (hour, minute) = (seconds / 3600 % 24, seconds / 60 % 60);
        let second = seconds % 60;
        format!("{hour:02}:{minute:02}:{second:02}.000 UTC ThreadId(1) info: {text}\n")
    };
    let endless = line(&"ż".repeat(100_000));
    write(&sandbox.own_file(r"logs\Endless-1.log"), endless);
    let file = sandbox.own_file(r"logs\Long-1.log");
    let mut file = File::create(file).unwrap();
    let part = line(&"word ".repeat(200));
    for _ in 0..4000 {
        file.write_all(part.as_bytes()).unwrap();
    }
    file.write_all(line("the last line of the game").as_bytes())
        .unwrap();
    drop(file);
    assert_eq!(failed_place(), usual);

    let log = wait("the log at its end", || {
        let parts = app.all(&[By::Id("PART_ScrollPresenter")]).into_iter();
        let mut logs = parts.filter(|part| part.scrolled().is_some_and(|end| end > 99.0));
        logs.next()
    });
    assert!(app.shows("the last line of the game"));
    assert!(app.shows("żżż"));
    log.scroll_to_the_start();
    wait("the start of the log", || {
        log.scrolled().filter(|start| *start < 1.0)
    });
    app.press("retry");
    app.wait_for_steps(LIBRARY_LOADED);
    app.press("kill");
    app.wait_for_shelf();
    app.close();
}

/// Stops a process as a debugger does. A program that is stopped like this and then killed goes on
/// only after this has ended, so whoever waits for its end waits too.
struct Stopped(u32);

impl Stopped {
    fn new(process: u32) -> Self {
        unsafe { DebugActiveProcess(process) }.unwrap();
        Self(process)
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        // Windows wants this from the same thread.
        let _ = unsafe { DebugActiveProcessStop(self.0) };
    }
}

/// The only test with animations.
#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn add_rename_remove() {
    let sandbox = Sandbox::new("window-add");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "b-game", "Game.exe", "--plain --hidden");
    cover("b-game", [60, 130, 200]);
    let added = sandbox.big.join(r"żółć 测试\Added Game.exe");
    copy(&target().join("oxivr-testgame.exe"), &added);
    let app = App::open_with(&sandbox, true);
    app.wait_for_rows(&[("B Game", "")]);

    // The window's worker waits for the end of this game, so the skeleton stays busy meanwhile.
    app.open_game("B Game");
    let game = wait("the game", || sandbox.programs("Game.exe").first().copied());
    app.wait_for_steps([DONE, NOW, WAITS, WAITS]);
    let stopped = Stopped::new(game);
    app.press("kill");
    app.back();
    app.choose_program(&added);
    let skeleton = app.find(&[By::Id("tile"), By::Name(ADD)]);
    wait("the bands over the picture and the name", || {
        let images = [By::Kind(UIA_ImageControlTypeId)];
        (app.reader.below(&skeleton, &images).len() == 2).then_some(())
    });
    for theme in THEMES {
        app.set_theme(theme);
        let picture = wait("the band in the middle", || {
            let screen = app.frame.screen();
            let [left, middle, right] = [0.05, 0.5, 0.95].map(|part| {
                let [_, green, _] = app.colour(&screen, &skeleton, part);
                i32::from(green)
            });
            let differs = |side: i32| (middle - side).abs() >= 8;
            (differs(left) && differs(right)).then_some(screen)
        });
        sandbox.save(&format!("adding-{theme}"), &picture);
    }
    drop(stopped);
    app.wait_for_rows(&[("Added Game", ""), ("B Game", "")]);
    app.wait_for_focus("Added Game, start");
    assert_eq!(app.error(), None);

    app.open_menu("Added Game");
    app.find_menu_item("Rename").press();
    app.type_name("Żółw 测试", true);
    app.wait_for_rows(&[("B Game", ""), ("Żółw 测试", "")]);
    app.open_menu("B Game");
    // Only a game that the player added can go.
    assert!(app.menu_item("Remove").is_none());
    app.find_menu_item("Rename").press();
    app.type_name("Wrong", false);
    app.close();

    let app = App::open(&sandbox);
    app.wait_for_rows(&[("B Game", ""), ("Żółw 测试", "")]);
    app.open_menu("Żółw 测试");
    app.find_menu_item("Remove").press();
    app.wait_for_rows(&[("B Game", "")]);
    app.close();
    assert!(added.exists());
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("B Game", "")]);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn runtimes() {
    let sandbox = Sandbox::new("window-runtimes");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "A.exe", "--plain");
    sandbox.install(&library, "b-game", "B.exe", "--plain");
    let [alpha, beta, turtle, broken, gone] =
        ["Alpha", "beta", "Żółw XR", "Broken", "Gone"].map(|name| sandbox.empty_runtime(name));
    fs::remove_file(broken.with_file_name("library.dll")).unwrap();
    fs::remove_file(&gone).unwrap();
    sandbox.default_runtime(&turtle);
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", ""), ("B Game", "")]);
    let common = |file: Option<&Path>| {
        wait_for("the stored runtime", &Some(json!(file)), || {
            sandbox.player().get("runtime").cloned()
        });
    };
    // The runtime with the mark of Windows. The mark also shows that the window has looked again.
    let wait_for_mark = |name: Option<&str>| {
        wait_for("the mark of Windows", &name.map(str::to_owned), || {
            let mark = [By::Name("Default in Windows")];
            let mut rows = app.list().into_iter();
            let row = rows.find(|row| !app.reader.below(row, &mark).is_empty());
            row.map(|row| row.name())
        });
    };

    app.wait_for_runtime("Żółw XR");
    app.press("runtime");
    app.wait_for_list(&["Alpha", "beta", "*Żółw XR"]);
    wait_for_mark(Some("Żółw XR"));
    app.pick("Alpha");
    app.wait_for_runtime("Alpha");
    common(Some(&alpha));

    fs::remove_file(alpha.with_file_name("library.dll")).unwrap();
    app.wait_for_runtime(&format!("Alpha, {BROKEN}"));
    app.press("runtime");
    app.wait_for_list(&["*!Alpha", "beta", "Żółw XR"]);
    // Another one is chosen, so nobody needs the broken one of Windows.
    sandbox.default_runtime(&broken);
    wait_for_mark(None);
    app.wait_for_list(&["*!Alpha", "beta", "Żółw XR"]);
    app.pick("beta");
    app.wait_for_runtime("beta");
    app.press("runtime");
    app.wait_for_list(&["*beta", "Żółw XR"]);
    // The choice of the runtime that Windows uses is stored as "follow Windows".
    sandbox.default_runtime(&turtle);
    wait_for_mark(Some("Żółw XR"));
    app.pick("Żółw XR");
    app.wait_for_runtime("Żółw XR");
    common(None);
    sandbox.default_runtime(&broken);
    app.wait_for_runtime(&format!("Broken, {BROKEN}"));
    app.press("runtime");
    app.wait_for_list(&["beta", "*!Broken", "Żółw XR"]);
    sandbox.default_runtime(&turtle);
    wait_for_mark(Some("Żółw XR"));
    app.frame.press(VK_ESCAPE);
    wait("the end of the list", || {
        app.list().is_empty().then_some(())
    });

    app.open_menu("A Game");
    app.find_menu_item("Runtime: Żółw XR").expand();
    app.find_menu_item("\u{2713} Żółw XR");
    assert!(app.menu_item("Alpha").is_none());
    app.find_menu_item("beta").press();
    wait("the runtime on the picture", || {
        app.in_tile("A Game", "own-runtime")
            .filter(|name| name == "beta")
    });
    let own = json!({ "oxivr.game.a-game": beta });
    assert_eq!(sandbox.player()["runtimes"], own);

    // Once on another runtime: the title bar names it while the game is open, and nothing is stored.
    let before = sandbox.player();
    app.open_once("B Game");
    app.wait_for_list(&["beta", "*Żółw XR"]);
    app.pick("beta");
    app.wait_for_card("B Game");
    app.find(&[By::Id("show")]);
    app.wait_for_runtime("beta");
    let line = format!("the OpenXR runtime is {}\n", beta.display());
    assert!(sandbox.logs("oxivr-launch-").contains(&line));
    sandbox.wait_for_game().close_program();
    app.wait_for_a_good_end();
    app.back();
    app.wait_for_runtime("Żółw XR");
    assert_eq!(app.in_tile("B Game", "own-runtime"), None);
    assert_eq!(sandbox.player(), before);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn retry_keeps_the_runtime() {
    let sandbox = Sandbox::new("window-retry");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --exit 12");
    let [one, two, three] = ["One", "Two", "Three"].map(|name| sandbox.empty_runtime(name));
    sandbox.default_runtime(&one);
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", "")]);
    let mut seen = HashSet::new();
    // Waits for the end of the next start, and for its error in the card.
    let mut assert_started_on = |runtime: &Path| {
        let log = wait("the log of another start", || {
            let mut names = sandbox.log_names("oxivr-launch-").into_iter();
            names.find_map(|name| {
                let log = sandbox.logs(&name);
                let is_new = log.contains("the game ended") && !seen.contains(&name);
                is_new.then(|| {
                    seen.insert(name);
                    log
                })
            })
        });
        let line = format!("the OpenXR runtime is {}\n", runtime.display());
        assert!(log.contains(&line), "not {}: {log}", runtime.display());
        app.wait_for_steps([DONE, FAILED, WAITS, WAITS]);
        app.find(&[By::Id("retry")]);
    };

    app.open_once("A Game");
    app.pick("Two");
    assert_started_on(&two);
    app.press("retry");
    assert_started_on(&two);
    let arrow = [
        By::Name("Retry on another runtime"),
        By::Kind(UIA_ButtonControlTypeId),
    ];
    app.find(&arrow).press();
    app.pick("Three");
    assert_started_on(&three);
    app.press("retry");
    assert_started_on(&three);
    app.back();
    app.open_game("A Game");
    assert_started_on(&one);
    app.close();
}

/// A service with the name of Meta's one. Its program is one of Windows that only waits.
struct Service;

impl Service {
    const NAME: &str = "OVRService";

    fn start() -> Self {
        let program = r"C:\Windows\System32\Locator.exe";
        let service = Self;
        Self::control(&["create", Self::NAME, "binPath=", program]).unwrap();
        Self::control(&["start", Self::NAME]).unwrap();
        service
    }

    /// Runs `sc`. The error is its output.
    fn control(arguments: &[&str]) -> Result<(), String> {
        let done = Command::new("sc").args(arguments).output().unwrap();
        match done.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&done.stdout).into_owned()),
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        for action in ["stop", "delete"] {
            let _ = Self::control(&[action, Self::NAME]);
        }
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn meta() {
    let sandbox = Sandbox::new("window-meta");
    // Tests that need this folder make it again.
    let folder = oculus().join(r"Support\oculus-runtime");
    delete(&folder);
    let app = App::open(&sandbox);
    app.press("runtime");
    let wait_for_meta = |words: &str| {
        app.find(&[By::Id("meta"), By::Name(words)]);
    };
    wait_for_meta("Meta is not installed");
    fs::create_dir_all(&folder).unwrap();
    wait_for_meta("Meta is installed, but its service is not running");
    let service = Service::start();
    wait_for_meta("Meta is running");
    drop(service);
    wait_for_meta("Meta is installed, but its service is not running");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn headset_question_that_fails() {
    let sandbox = Sandbox::new("window-headset");
    // A good library that is no OpenXR runtime.
    let library = sandbox.runtime_folder("No runtime").join("library.dll");
    copy(&target().join("oxivr_testopenvr.dll"), &library);
    let runtime = sandbox.runtime("No runtime", &library);
    let player = json!({ "runtime": runtime });
    write(&sandbox.own_file("player.json"), player.to_string());
    // Without a client nobody asks.
    let client = library.with_file_name("client.exe");
    copy(&target().join("oxivr-testgame.exe"), &client);
    sandbox.start_beside(sandbox.as_user(&client).args(["--plain", "--hidden"]));

    let app = App::open(&sandbox);
    let question = || {
        let log = sandbox.logs("oxivr-headset.log");
        log.contains(" error: ").then_some(log)
    };
    let first = wait("the first question", question);
    // Each line has its time.
    wait("another question", || {
        question().filter(|next| *next != first)
    });
    app.wait_for_runtime("No runtime");
    assert_eq!(sandbox.log_names("oxivr-headset"), ["oxivr-headset.log"]);
    assert_eq!(sandbox.log_names("oxivr-app-").len(), 1);
    let log = app.log();
    assert_eq!(log.matches("the question failed").count(), 1, "{log}");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn keyboard() {
    let sandbox = Sandbox::new("window-keyboard");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain --exit 0");
    sandbox.install(&library, "b-game", "Game.exe", "--plain --exit 0");
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", ""), ("B Game", "")]);

    let start = || {
        app.frame.to_front();
        app.tile("A Game").focus();
        app.wait_for_focus("A Game, start");
    };
    start();
    for name in ["Play once on…", "More", "B Game, start"] {
        app.frame.press(VK_TAB);
        app.wait_for_focus(name);
    }
    for (key, name) in [
        (VK_RIGHT, ADD),
        (VK_LEFT, "B Game, start"),
        (VK_LEFT, "A Game, start"),
    ] {
        app.frame.press(key);
        app.wait_for_focus(name);
    }
    // Esc on the shelf does nothing: the next key still works.
    app.frame.press(VK_ESCAPE);
    app.frame.press(VK_RIGHT);
    app.wait_for_focus("B Game, start");

    app.frame.press(VK_RETURN);
    app.wait_for_card("B Game");
    app.wait_for_a_good_end();
    app.frame.press(VK_ESCAPE);
    app.wait_for_shelf();
    app.wait_for_focus("B Game, start");

    app.frame.press(VK_F2);
    app.type_name("Renamed", true);
    app.wait_for_rows(&[("A Game", ""), ("Renamed", "")]);
    app.wait_for_focus("Renamed, start");
    app.frame.press(VK_F2);
    app.type_name("Wrong", false);
    app.wait_for_focus("Renamed, start");
    // A game that comes after the key shows that the key has been handled.
    sandbox.install(&library, "z-game", "Game.exe", "");
    app.wait_for_rows(&[("A Game", ""), ("Renamed", ""), ("Z Game", "")]);

    start();
    app.frame.press(VK_APPS);
    app.find_menu_item("Rename");
    app.close_menu();
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn closes_with_an_open_list() {
    let sandbox = Sandbox::new("window-closes");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let [one, two] = ["One", "Two"].map(|name| sandbox.empty_runtime(name));
    sandbox.default_runtime(&one);
    let app = App::open(&sandbox);
    app.wait_for_runtime("One");
    app.press("runtime");
    app.pick("Two");
    app.press("runtime");
    wait("the list", || (!app.list().is_empty()).then_some(()));
    app.close();
    assert_eq!(sandbox.player()["runtime"], json!(two));

    let app = App::open(&sandbox);
    app.wait_for_runtime("Two");
    app.open_menu("A Game");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn debug_mode() {
    const ON: &str = "Debug mode is on";
    let sandbox = Sandbox::new("window-debug-mode");
    let runtime = sandbox.empty_runtime("One");
    sandbox.default_runtime(&runtime);
    let wait_for_row = |app: &App, name: &str| {
        wait_for("the row of the debug mode", &name.to_owned(), || {
            let row = app.first(&[By::Id("debug")]);
            row.map(|row| row.name()).unwrap_or_default()
        });
    };
    let wait_for_choice = |is_on: bool| {
        wait_for("the stored debug mode", &json!(is_on), || {
            sandbox.player()["debug"].take()
        });
    };
    let close_list = |app: &App| {
        app.frame.press(VK_ESCAPE);
        app.wait_until_gone("debug");
    };

    let app = App::open(&sandbox);
    app.wait_for_runtime("One");
    app.press("runtime");
    wait_for_row(&app, "Debug mode");
    app.press("debug");
    // The list stays open.
    wait_for_row(&app, ON);
    wait_for_choice(true);
    app.picture("debug-light");
    close_list(&app);
    app.wait_for_runtime(&format!("One, {ON}"));
    app.close();

    let app = App::open(&sandbox);
    app.wait_for_runtime(&format!("One, {ON}"));
    app.press("runtime");
    wait_for_row(&app, ON);
    app.press("debug");
    wait_for_row(&app, "Debug mode");
    wait_for_choice(false);
    close_list(&app);
    app.wait_for_runtime("One");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn old_logs() {
    let sandbox = Sandbox::new("window-old-logs");
    let logs = sandbox.own_file("logs");
    let begin = SystemTime::now() - Duration::from_secs(3600);
    // Older logs have smaller numbers.
    let make = |name: &str, minute: u64| {
        let file = logs.join(name);
        write(&file, "a line\n");
        let time = begin + Duration::from_secs(minute * 60);
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(time).unwrap();
    };
    let open_window: &dyn Fn() = &|| App::open(&sandbox).close();
    let sync: &dyn Fn() = &|| assert_eq!(sandbox.sync(), 0);
    for (way, run) in [("sync", sync), ("window", open_window)] {
        delete(&logs);
        let others = ["oxivr-sync.log", "oxivr-headset.log", "notes.log"];
        others.iter().for_each(|name| make(name, 0));
        (0..60).for_each(|n| make(&format!("Game-{n:02}.log"), n % 60));
        // Those of the debug mode go with the log beside them.
        let [old, new] = ["Game-05.debug.log", "Game-30.debug.log"];
        make(old, 5);
        make(new, 30);
        // Windows does not delete a file that a game still writes.
        let in_use = File::open(logs.join("Game-00.log")).unwrap();
        run();
        let left = sandbox.log_names("");
        assert!(others.iter().all(|name| left.iter().any(|log| log == name)));
        let has = |n: u64| left.contains(&format!("Game-{n:02}.log"));
        assert!(has(0), "{way}: {left:?}");
        assert!((1..10).all(|n| !has(n)), "{way}: {left:?}");
        // The programs of this run have a log of their own.
        assert!((15..60).all(has), "{way}: {left:?}");
        let stays = |name: &str| left.iter().any(|log| log == name);
        assert!(!stays(old) && stays(new), "{way}: {left:?}");
        drop(in_use);
    }
}
