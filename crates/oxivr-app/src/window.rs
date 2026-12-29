//! The window: its messages, its state and its frame. `shelf` draws the games and `card` the open
//! one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use oxivr_core::abi::LOG_ERROR;
use oxivr_core::log::{self, write_file};
use oxivr_core::names::STALL_LIMIT;
use oxivr_library::layout::{Layout, TITLE_BAR};
use oxivr_library::runtimes::{self, Runtime, is_same};
use oxivr_library::start;
use oxivr_library::system;
use oxivr_library::texts::{Label, Language, Meta, TITLE, move_title};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FileOpenDialog, IFileOpenDialog,
    SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsIconic, LR_SHARED,
    LoadImageW, MESSAGEBOX_STYLE, MessageBoxW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SPI_GETCLIENTAREAANIMATION, SW_RESTORE, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SendMessageW, SetForegroundWindow, ShowWindowAsync, SystemParametersInfoW, WM_SETICON,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};
use windows_reactor::*;

use crate::icons::{self, Drawings, Palette, glyph, named_glyph};
use crate::pictures::BACKDROPS;
use crate::worker::{self, Command, Move, Row, Run};

/// The class that the library gives to every window.
const CLASS: PCWSTR = w!("WinUIDesktopWin32WindowClass");

const SIZE: (f64, f64) = (960.0, 600.0);
const MINIMUM: (f64, f64) = (480.0, 420.0);

/// A cover grows into the window and goes back.
const GROW: Duration = Duration::from_millis(500);
const LEAVE: Duration = Duration::from_millis(320);
/// The card comes so much later than the cover.
const CARD: Duration = Duration::from_millis(150);
/// Between two half steps of a start.
const STEP: Duration = Duration::from_millis(300);
/// The cross beats while Kill waits for the second click.
pub const BEAT: Duration = Duration::from_millis(600);
/// The light band runs over the skeleton once.
pub const BAND: Duration = Duration::from_millis(1100);
/// Long enough for a view to be drawn before the next one.
const NEXT_VIEW: Duration = Duration::from_millis(16);

const F2: VirtualKey = VirtualKey(0x71);

/// The key of the last cell, which adds a game. No game has an empty one.
pub const ADD: &str = "";

/// Shows the window until the player closes it, or brings the open one to the front.
pub fn run() -> Result<(), String> {
    let deadline = Instant::now() + STALL_LIMIT;
    let _mutex = loop {
        if show_open_window() {
            return Ok(());
        }
        // Another process has the mutex without a window for a moment after its start and before
        // its end.
        match crate::take_mutex(r"Local\OxiVR-window", Duration::from_millis(20))? {
            Some(mutex) => break mutex,
            None if Instant::now() > deadline => {
                return Err("another OxiVR runs without a window; end it in Task Manager".into());
            }
            None => {}
        }
    };
    let (commands, receiver) = channel();
    let link = Rc::new(Link {
        language: system::language(),
        folder: system::data_folder()?,
        commands,
        receiver: RefCell::new(Some(receiver)),
        thread: RefCell::default(),
    });
    let result = App::run_component::<Window>(Input(Rc::clone(&link)));
    // The thread writes the last change and ends.
    let _ = link.commands.send(Command::Quit);
    if let Some(thread) = link.thread.take() {
        let _ = thread.join();
    }
    result.map_err(|e| format!("cannot open the window: {e}"))
}

fn show_open_window() -> bool {
    let Ok(open) = (unsafe { FindWindowW(CLASS, &HSTRING::from(TITLE)) }) else {
        return false;
    };
    unsafe {
        if IsIconic(open).as_bool() {
            let _ = ShowWindowAsync(open, SW_RESTORE);
        }
        let _ = SetForegroundWindow(open);
    }
    true
}

/// A box with one button, for the time without a window.
pub fn message(text: &str, style: MESSAGEBOX_STYLE) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(TITLE), style) };
}

/// What `run` shares with the window.
struct Link {
    language: Language,
    folder: PathBuf,
    commands: Sender<Command>,
    /// Until the window starts the worker.
    receiver: RefCell<Option<Receiver<Command>>>,
    thread: RefCell<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct Input(Rc<Link>);

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A button that opens a list or a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum List {
    /// The common runtime, in the title bar.
    Common,
    /// "Play once on" beside the cover of this game.
    Once(String),
    /// The menu of this game.
    Menu(String),
    Retry,
}

#[derive(Clone)]
pub enum Message {
    View(worker::View),
    Backdrop(String, [EncodedImage; BACKDROPS]),
    Size(WindowSize),
    Scheme(ColorScheme),
    /// The window itself, for the dialogs that belong to it.
    Handle(isize),
    /// Only draws the window again.
    Redraw,
    Scrolled(ScrollViewMetrics),
    /// The new grid is where the old one was.
    Restored,
    LogScrolled(ScrollViewMetrics),
    /// A key for this cell.
    Key(String, VirtualKey),
    /// This cell has the focus, or a button in it.
    Focused(String),
    Unfocused(String),
    /// Something in the window has got the focus, so no list is open any more.
    FocusMoved,
    FocusMissed,
    Refocus,
    /// Shows this game, and starts it when it does not run. The runtime is for this start only.
    Open(String, Option<PathBuf>),
    Grow,
    ShowCard,
    Back,
    /// The cover has arrived.
    Moved,
    Step,
    /// Starts the open game again.
    Again,
    Kill,
    KillUnfocused,
    Beat,
    Show,
    /// Does not wait for the headset any more.
    WithoutHeadset,
    ListOpened(List),
    /// The player picked this runtime in a list.
    Picked(List, PathBuf),
    /// The player picked this item in the menu of a game.
    Menu(String, String),
    Name(String),
    /// `false`: the player gave up.
    NameDone(bool),
    NameUnfocused,
    Add,
    /// The answer of the file dialog. `None`: the player closed it.
    Chosen(Result<Option<PathBuf>, String>),
    Band,
    CloseError,
    /// Switches the debug mode on or off.
    Debug(bool),
    Logs,
    Copy,
    /// Opens the page of the move.
    MovePage,
    /// Starts the move, also after a failure.
    Move,
    UninstallOld,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The large cover lies over its tile, not visible, and is still being decoded.
    AtTile,
    Growing,
    /// The grid is gone, also for the keyboard and for screen readers.
    Filled,
    Leaving,
}

/// The game whose cover fills the window.
pub struct Open {
    pub key: String,
    pub phase: Phase,
    pub backdrops: Option<[EncodedImage; BACKDROPS]>,
    pub has_card: bool,
    /// The worker has not answered to a start yet.
    is_starting: bool,
    /// The half steps that are drawn, see `start::next`.
    pub shown: usize,
    /// The last step has been seen, so the steps go.
    pub is_settled: bool,
    /// The next click on Kill ends the game.
    pub is_sure: bool,
    /// The cross is large now.
    pub is_beating: bool,
    /// Kill was clicked, so the cover goes back when the game has ended.
    is_ending: bool,
    /// The log has not been scrolled to its end yet.
    log_is_new: bool,
    /// The growing or the leaving takes this long.
    pub time: Duration,
}

/// A game whose name the player changes.
pub struct Renaming {
    /// The key of the game.
    pub key: String,
    /// The new name so far.
    pub name: String,
    since: Instant,
    /// The player has pressed Enter. Windows tells of the last letters only after that key, so the
    /// name goes out when the field has lost the focus, and that comes later still.
    is_done: bool,
}

/// Where the pointer is. Its handlers run at once and ask for a new view only after a change.
#[derive(Clone, Default, PartialEq)]
pub struct Pointer {
    /// The key of a cell, or of a row in a list.
    pub over: Option<String>,
    pub is_pressed: bool,
    /// The player uses the keyboard now, so what has the focus shows it.
    pub is_away: bool,
}

pub struct Window {
    pub language: Language,
    commands: Sender<Command>,
    /// 0 until the window has told it.
    handle: isize,
    /// Windows' setting for animations.
    has_motion: bool,
    /// Our icon in the title bar
    logo: EncodedImage,
    pub colours: Palette,
    /// The card and the cover are always dark.
    pub dark: Palette,
    pub drawings: Drawings,
    size: WindowSize,
    /// `None` until the worker has looked for the first time.
    pub view: Option<worker::View>,

    pub pointer: Rc<RefCell<Pointer>>,
    /// The cell with the focus.
    pub focused: Option<String>,
    pub tiles: HashMap<String, ElementRef>,
    pub name_field: ElementRef,
    pub card: ElementRef,
    common_list: ElementRef,
    /// What gets the focus after the next view. The number makes each wish a new one.
    focus: (u32, Option<ElementRef>),
    focus_tries: u32,

    pub shelf: ElementRef<ScrollView>,
    pub scroll: f64,
    /// The grid is new and has to go back to `scroll`.
    pub is_restoring: bool,
    pub log: ElementRef<ScrollView>,

    pub open: Option<Open>,
    pub open_list: Option<List>,
    /// The last list that was closed, with a number. A new key on its button closes it.
    closed_list: Option<(List, u64)>,
    pub renaming: Option<Renaming>,
    /// The file dialog is open or on its way.
    is_choosing: bool,
    pub is_adding: bool,
    /// The page of the move lies in the place of the shelf.
    is_move_page: bool,
    /// The page opens by itself only once.
    was_move_offered: bool,
    /// The player has opened the page from the list in the title bar.
    is_from_row: bool,
    /// The card of that page.
    pub page: ElementRef,
    /// The light band over the skeleton. `true`: it runs to its right end.
    pub band: Option<bool>,
    /// The first one is shown.
    errors: Vec<String>,
    closed_errors: usize,

    // One timer for each purpose: a new one in the same field cancels the old one.
    moving: Option<ComponentTimer>,
    card_timer: Option<ComponentTimer>,
    stepping: Option<ComponentTimer>,
    beating: Option<ComponentTimer>,
    band_timer: Option<ComponentTimer>,
    refocusing: Option<ComponentTimer>,
}

impl Component for Window {
    type Input = Input;
    type Message = Message;

    fn create(Input(link): &Input, context: &ComponentContext<Self>) -> Self {
        let mut errors = Vec::new();
        if let Some(receiver) = link.receiver.take() {
            let window = context.completion();
            let (language, folder) = (link.language, link.folder.clone());
            let sender = link.commands.clone();
            let thread = thread::Builder::new()
                .spawn(move || worker::run(window, language, folder, sender, &receiver));
            match thread {
                Ok(thread) => link.thread.replace(Some(thread)),
                Err(e) => {
                    write_file(LOG_ERROR, &format!("no thread for the list of games: {e}"));
                    errors.push(e.to_string());
                    None
                }
            };
        }
        let _ = context.run_window(|window| {
            if let Err(e) = set_icon(HWND(window.as_raw() as _)) {
                write_file(LOG_ERROR, &format!("the window has no icon: {e}"));
            }
            Message::Handle(window.as_raw() as isize)
        });
        let mut has_motion = BOOL(1);
        // SAFETY: this question writes one BOOL.
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut has_motion).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        Self {
            language: link.language,
            commands: link.commands.clone(),
            handle: 0,
            has_motion: has_motion.as_bool(),
            logo: EncodedImage::new(include_bytes!("../oxivr.png").as_slice()),
            colours: Palette::new(ColorScheme::Light),
            dark: Palette::new(ColorScheme::Dark),
            drawings: Drawings::default(),
            size: WindowSize {
                width: SIZE.0,
                height: SIZE.1,
            },
            view: None,
            pointer: Rc::default(),
            focused: None,
            tiles: HashMap::from([(ADD.to_owned(), ElementRef::new())]),
            name_field: ElementRef::new(),
            card: ElementRef::new(),
            common_list: ElementRef::new(),
            focus: (0, None),
            focus_tries: 0,
            shelf: ElementRef::new(),
            scroll: 0.0,
            is_restoring: false,
            log: ElementRef::new(),
            open: None,
            open_list: None,
            closed_list: None,
            renaming: None,
            is_choosing: false,
            is_adding: false,
            is_move_page: false,
            was_move_offered: false,
            is_from_row: false,
            page: ElementRef::new(),
            band: None,
            errors,
            closed_errors: 0,
            moving: None,
            card_timer: None,
            stepping: None,
            beating: None,
            band_timer: None,
            refocusing: None,
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::View(view) => self.show(view, context),
            Message::Backdrop(key, pictures) => {
                if let Some(open) = self.open.as_mut().filter(|open| open.key == key) {
                    open.backdrops = Some(pictures);
                }
            }
            Message::Size(size) => self.size = size,
            Message::Scheme(scheme) => {
                self.colours = Palette::new(scheme);
                // The accent may have changed too.
                self.dark = Palette::new(ColorScheme::Dark);
            }
            Message::Handle(handle) => self.handle = handle,
            Message::Redraw => {}
            Message::Restored => self.is_restoring = false,
            Message::Scrolled(view) if self.is_restoring => {
                // Before the first layout there is nothing to scroll.
                if view.extent_height > 0.0 {
                    let sender = context.sender();
                    let shelf = &self.shelf;
                    let _ = shelf.request_scroll_to(0.0, self.scroll, false, move |_| {
                        let _ = sender.send(Message::Restored);
                    });
                }
            }
            Message::Scrolled(view) if self.open.is_none() && !self.is_move_page => {
                self.scroll = view.vertical_offset;
            }
            Message::Scrolled(_) => {}
            Message::LogScrolled(view) => {
                if let Some(open) = &mut self.open
                    && open.log_is_new
                    && view.extent_height > 0.0
                {
                    open.log_is_new = false;
                    // WinUI takes the last place that there is.
                    let end = view.extent_height;
                    let _ = self.log.request_scroll_to(0.0, end, false, |_| {});
                }
            }

            Message::Key(cell, F2) => self.rename(&cell),
            Message::Key(cell, key) => self.move_focus(&cell, key),
            Message::Focused(key) => self.focused = Some(key),
            Message::Unfocused(key) => {
                if self.focused.as_ref() == Some(&key) {
                    self.focused = None;
                }
            }
            Message::FocusMoved => self.open_list = None,
            Message::FocusMissed => {
                // The element may need a moment before it takes the focus.
                if self.focus_tries < 5 {
                    self.focus_tries += 1;
                    let time = Duration::from_millis(50);
                    self.refocusing = Some(context.set_timeout(time, Message::Refocus));
                }
            }
            Message::Refocus => self.focus.0 += 1,

            Message::Open(key, once) => self.open(key, once, context),
            Message::Grow => self.grow(context),
            Message::ShowCard => {
                if let Some(open) = self.open.as_mut().filter(|o| o.phase != Phase::Leaving) {
                    open.has_card = true;
                }
                self.draw_step(context);
            }
            Message::Back if self.is_move_page => {
                // The question of Windows is the place to refuse a move that runs.
                if self.moving_state() != Move::Running {
                    self.close_move();
                }
            }
            Message::Back => self.go_back(context),
            Message::Moved => match self.open.as_mut().map(|open| &mut open.phase) {
                Some(phase @ Phase::Growing) => *phase = Phase::Filled,
                Some(Phase::Leaving) => self.close(),
                _ => {}
            },

            Message::Step => {
                self.stepping = None;
                self.draw_step(context);
            }
            Message::Again => {
                let once = self.open_row().and_then(|row| row.once.clone());
                self.start_again(once, context);
            }
            Message::Kill => self.kill(context),
            Message::KillUnfocused => self.calm(),
            Message::Beat => {
                if let Some(open) = self.open.as_mut().filter(|open| open.is_sure) {
                    open.is_beating = !open.is_beating;
                    self.beating = Some(context.set_timeout(BEAT, Message::Beat));
                }
            }
            Message::Show => {
                if let Some(open) = &self.open {
                    self.send(Command::Show(open.key.clone()));
                }
            }
            Message::WithoutHeadset => {
                if let Some(open) = &self.open {
                    self.send(Command::WithoutHeadset(open.key.clone()));
                    // The button goes away.
                    self.focus_on(&self.card.clone());
                }
            }

            Message::ListOpened(list) => {
                if list == List::Common {
                    self.send(Command::LookForOld);
                }
                self.open_list = Some(list);
            }
            Message::Picked(list, file) => self.picked(list, file, context),
            Message::Menu(key, item) => match item.as_str() {
                "rename" => self.rename(&key),
                "remove" => self.send(Command::Remove(key)),
                item => {
                    if let Some(file) = item.strip_prefix(USE) {
                        let file = self.to_store(Path::new(file));
                        self.send(Command::Choose(Some(key), file));
                    }
                }
            },
            Message::Name(name) => {
                if let Some(renaming) = &mut self.renaming {
                    renaming.name = name;
                }
            }
            Message::NameDone(is_new) => {
                if let Some(renaming) = &mut self.renaming {
                    let key = renaming.key.clone();
                    renaming.is_done = true;
                    if !is_new {
                        self.renaming = None;
                    }
                    self.focus_tile(&key);
                }
            }
            Message::NameUnfocused => match &self.renaming {
                // The menu gives the focus back when it closes, a moment after the field got it.
                Some(renaming)
                    if !renaming.is_done
                        && renaming.since.elapsed() < Duration::from_millis(500) =>
                {
                    self.focus_on(&self.name_field.clone());
                }
                _ => {
                    if let Some(renaming) = self.renaming.take() {
                        self.send(Command::Rename(renaming.key, renaming.name));
                    }
                }
            },

            Message::Add => {
                if self.is_adding || self.is_choosing {
                    return;
                }
                self.is_choosing = true;
                let (owner, language) = (self.handle, self.language);
                let window = context.completion();
                let thread = thread::Builder::new().spawn(move || {
                    // The window may be gone already.
                    let _ = window.complete(Message::Chosen(choose_program(owner, language)));
                });
                if let Err(e) = thread {
                    self.is_choosing = false;
                    self.fail("no thread for the file dialog", &e.to_string());
                }
            }
            Message::Chosen(chosen) => {
                self.is_choosing = false;
                match chosen {
                    Ok(None) => {}
                    Ok(Some(exe)) => {
                        self.is_adding = true;
                        self.send(Command::Add(exe));
                        if self.has_motion {
                            self.band = Some(false);
                            self.band_timer = Some(context.set_timeout(NEXT_VIEW, Message::Band));
                        }
                    }
                    Err(text) => self.fail("the file dialog failed", &text),
                }
            }
            Message::Band => self.move_band(context),
            Message::CloseError => {
                if !self.errors.is_empty() {
                    self.errors.remove(0);
                    self.closed_errors += 1;
                }
            }
            Message::Debug(is_on) => self.send(Command::Debug(is_on)),
            Message::Logs => self.open_logs(),
            Message::Copy => self.copy_log(),
            Message::MovePage => {
                self.close_list(&List::Common);
                self.show_move(true);
            }
            Message::Move => self.start_move(),
            Message::UninstallOld => {
                self.send(Command::UninstallOld(self.handle));
                self.close_move();
            }
        }
    }

    fn view(&self, _: &Input, context: &mut ViewContext<Self>) -> View {
        context.window_title(TITLE);
        context.window_visuals(
            WindowVisuals::new()
                .backdrop(SystemBackdrop::Mica)
                // The library sets the theme only for the whole window, and its buttons lie on the
                // cover.
                .theme(match &self.open {
                    Some(open) if open.phase == Phase::Filled => WindowTheme::Dark,
                    _ => WindowTheme::System,
                })
                .client_size(SIZE.0, SIZE.1)
                .constraints(WindowConstraints {
                    min_width: Some(MINIMUM.0),
                    min_height: Some(MINIMUM.1),
                    ..Default::default()
                }),
        );
        context.on_window_size(context.callback(Message::Size));
        context.on_color_scheme(context.callback(Message::Scheme));
        let (shelf, scrolled) = (self.shelf.clone(), context.callback(Message::Scrolled));
        context.use_effect_guard("shelf", (), move || {
            shelf.observe_view(move |view| scrolled.call(view))
        });
        let (log, scrolled) = (self.log.clone(), context.callback(Message::LogScrolled));
        context.use_effect_guard("log", (), move || {
            log.observe_view(move |view| scrolled.call(view))
        });
        let (number, target) = self.focus.clone();
        let sender = context.sender();
        context.use_effect("focus", number, move || {
            let missed = move || _ = sender.send(Message::FocusMissed);
            if let Some(target) = target {
                let later = missed.clone();
                let asked = target.request_focus_result(move |result| {
                    if result == Ok(false) {
                        later();
                    }
                });
                if !asked {
                    missed();
                }
            }
            None
        });

        let layout = Layout::new(self.size.width, self.size.height);
        // The later ones are on top.
        let mut layers = Vec::new();
        if self.is_move_page {
            if let Some(view) = &self.view
                && let Some(old) = &view.old
            {
                let page = self.move_page(&layout, old, &view.moving, context);
                layers.push(keyed("move", page));
            }
        } else if !matches!(&self.open, Some(open) if open.phase == Phase::Filled) {
            layers.push(keyed("shelf", self.shelf(&layout, context)));
        }
        if let Some(open) = &self.open
            && let Some(row) = self.open_row()
        {
            layers.push(keyed("cover", self.cover(&layout, open, row, context)));
            layers.push(keyed("veil", self.veil(&layout, open)));
            layers.push(keyed("card", self.card(&layout, open, row, context)));
        }
        if let Some(text) = self.errors.first() {
            layers.push(keyed(
                format!("error {}", self.closed_errors),
                InfoBar::new()
                    .margin(Thickness::new(24.0, TITLE_BAR + 4.0, 24.0, 0.0))
                    .vertical_alignment(VerticalAlignment::Top)
                    .automation_id("error")
                    .severity(InfoBarSeverity::Error)
                    .message(text)
                    .is_open(true)
                    .is_closable(true)
                    .on_closed(context.message(Message::CloseError)),
            ));
        }
        layers.push(keyed("title", self.title_bar(context)));

        Border::new()
            .on_preview_key_down(self.keys(context))
            .on_got_focus(context.callback(|_: FocusEventInfo| Message::FocusMoved))
            .content(Grid::new().keyed_children(layers))
            .into()
    }
}

/// Before the manifest in the key of a menu item.
pub const USE: &str = "use ";

impl Window {
    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            write_file(LOG_ERROR, "the thread with the list of games has ended");
        }
    }

    pub fn text(&self, label: Label) -> &'static str {
        label.text(self.language)
    }

    /// The time of a motion, or none when the player has turned motions off.
    pub fn time(&self, time: Duration) -> Duration {
        match self.has_motion {
            true => time,
            false => Duration::ZERO,
        }
    }

    pub fn rows(&self) -> &[Row] {
        self.view.as_ref().map_or(&[], |view| &view.rows)
    }

    fn row(&self, key: &str) -> Option<&Row> {
        self.rows().iter().find(|row| row.key == key)
    }

    pub fn open_row(&self) -> Option<&Row> {
        self.row(&self.open.as_ref()?.key)
    }

    /// The state of the open game, as its card shows it.
    pub fn open_run(&self) -> Run {
        match (&self.open, self.open_row()) {
            (Some(open), _) if open.is_starting => Run::STARTED,
            (_, Some(row)) => row.run.clone(),
            _ => Run::Idle,
        }
    }

    /// What the steps, the log and the cover show. An error shows only when the steps have come to
    /// it, because a game may fail before the card is even there.
    pub fn drawn_run(&self) -> Run {
        match (self.open_run(), &self.open) {
            (Run::Failed { done, .. }, Some(open)) if open.shown < start::target(done) => {
                Run::Going {
                    done,
                    had_window: false,
                }
            }
            (run, _) => run,
        }
    }

    /// The runtime behind a choice. `None` in the choice: the one of Windows.
    pub fn runtime(&self, chosen: Option<&Path>) -> Option<&Runtime> {
        let mut all = self.view.iter().flat_map(|view| &view.runtimes);
        all.find(|runtime| is_chosen(runtime, chosen))
    }

    /// The name of the runtime behind a choice.
    pub fn runtime_name(&self, chosen: Option<&Path>) -> String {
        match (self.runtime(chosen), chosen) {
            (Some(runtime), _) => runtime.name.clone(),
            (None, Some(file)) => {
                let name = file.file_stem().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
            (None, None) => "OpenXR".to_owned(),
        }
    }

    /// The choice of this runtime as we store it: the one of Windows is stored as "follow Windows".
    fn to_store(&self, file: &Path) -> Option<PathBuf> {
        let is_default = |r: &Runtime| r.is_default && is_same(&r.file, file);
        let mut all = self.view.iter().flat_map(|view| &view.runtimes);
        (!all.any(is_default)).then(|| file.to_owned())
    }

    /// Takes what the worker has found.
    fn show(&mut self, mut new: worker::View, context: &ComponentContext<Self>) {
        self.errors.append(&mut new.errors);
        let is_answer = new.answered;
        let old = self.view.replace(new).unwrap_or_default();
        let keys: Vec<String> = self.rows().iter().map(|row| row.key.clone()).collect();
        self.tiles.retain(|key, _| key == ADD || keys.contains(key));
        for key in &keys {
            self.tiles.entry(key.clone()).or_default();
        }
        if is_answer {
            self.is_adding = false;
            self.band = None;
            self.band_timer = None;
            let is_new = |key: &&String| old.rows.iter().all(|row| row.key != **key);
            if self.open.is_none()
                && !self.is_move_page
                && let Some(key) = keys.iter().find(is_new)
            {
                self.focus_tile(key);
            }
        }
        if let Some(renaming) = &self.renaming
            && !keys.contains(&renaming.key)
        {
            self.renaming = None;
        }
        self.follow(&old, context);
        self.follow_move(&old.moving);
    }

    fn moving_state(&self) -> Move {
        let view = self.view.as_ref();
        view.map(|view| view.moving.clone()).unwrap_or_default()
    }

    /// Opens or closes the page of the move after a new view, and tells screen readers how the move
    /// went.
    fn follow_move(&mut self, before: &Move) {
        let Some(view) = &self.view else {
            return;
        };
        let moving = view.moving.clone();
        let is_running = moving == Move::Running;
        let has_old = view.old.is_some();
        let has_uninstaller = view
            .old
            .as_ref()
            .is_some_and(|old| old.uninstaller.is_some());
        let is_new = has_old && !view.is_move_settled && !self.was_move_offered;
        if moving != *before
            && let Some(text) = self.move_result(&moving)
        {
            self.notify(text, "move");
        }
        if self.is_move_page {
            let has_nothing_left = moving == Move::Done && !has_uninstaller;
            if !is_running && (!has_old || has_nothing_left) {
                self.close_move();
            }
            return;
        }
        let is_free = self.open.is_none() && self.renaming.is_none() && !self.is_choosing;
        // One that runs without its page was closed just before the worker told of it.
        if is_free && (is_new || is_running) {
            self.show_move(false);
        }
    }

    fn show_move(&mut self, is_from_row: bool) {
        if self.is_move_page || self.open.is_some() {
            return;
        }
        self.is_move_page = true;
        self.was_move_offered = true;
        self.is_from_row = is_from_row;
        self.renaming = None;
        // The shelf hears nothing of the pointer while it is away.
        self.pointer.take();
        self.send(Command::MovePage(true));
        // Never a button, so that a held Enter presses nothing.
        self.focus_on(&self.page.clone());
    }

    /// Brings the shelf back.
    fn close_move(&mut self) {
        self.is_move_page = false;
        self.is_restoring = true;
        self.send(Command::MovePage(false));
        if self.is_from_row {
            self.focus_on(&self.common_list.clone());
        } else {
            let first = self.rows().first().map_or(ADD, |row| &row.key).to_owned();
            self.focus_tile(&first);
        }
    }

    fn start_move(&mut self) {
        let Some(view) = &mut self.view else {
            return;
        };
        if view.moving == Move::Running {
            return;
        }
        if let Some(old) = view.old.clone() {
            // At once, so that a second click does nothing.
            view.moving = Move::Running;
            self.send(Command::Move(old, self.handle));
            // The button goes away.
            self.focus_on(&self.page.clone());
        }
    }

    /// Moves the open game on to what the worker says of it.
    fn follow(&mut self, old: &worker::View, context: &ComponentContext<Self>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let rows = self.view.iter().flat_map(|view| &view.rows);
        let Some(row) = rows.into_iter().find(|row| row.key == open.key) else {
            // It has left the list.
            self.close();
            return;
        };
        let was_starting = std::mem::take(&mut open.is_starting);
        let before = old.rows.iter().find(|row| row.key == open.key);
        let run = row.run.clone();
        if !was_starting && before.is_some_and(|before| before.run == run) {
            return;
        }
        match &run {
            Run::Failed { .. } => {
                open.is_settled = false;
                open.log_is_new = true;
                open.is_ending &= run.is_running();
            }
            Run::Waiting | Run::Going { .. } => open.is_settled = false,
            Run::Idle => {
                open.shown = 0;
                if std::mem::take(&mut open.is_ending) {
                    self.go_back(context);
                }
            }
        }
        if !run.is_played() {
            self.calm();
        }
        self.draw_step(context);
        self.announce(&run);
    }

    /// Draws the next half step of the start, and later the ones after it.
    fn draw_step(&mut self, context: &ComponentContext<Self>) {
        let done = match self.open_run() {
            Run::Going { done, .. } | Run::Failed { done, .. } => done,
            Run::Waiting => 0,
            Run::Idle => return,
        };
        let Some(open) = &mut self.open else {
            return;
        };
        // Before the card is there nobody would see the motion.
        if !open.has_card {
            return;
        }
        let target = start::target(done);
        if self.stepping.is_some() && open.shown < target {
            return;
        }
        if open.shown == target {
            // The last circle stays for a moment, and then the steps go.
            open.is_settled = done == start::STEPS;
            return;
        }
        open.shown = start::next(open.shown, target);
        let time = if self.has_motion {
            STEP
        } else {
            Duration::ZERO
        };
        self.stepping = Some(context.set_timeout(time, Message::Step));
    }

    /// Tells screen readers how the start goes on.
    fn announce(&self, run: &Run) {
        let names = self.step_names();
        let text = match run {
            Run::Idle => return,
            Run::Waiting => self.text(Label::WaitsForHeadset).to_owned(),
            Run::Going { done: 0, .. } => self.text(Label::StartsNow).to_owned(),
            Run::Going { done, .. } => {
                format!("{}: {}", names[done - 1], self.text(Label::StepDone))
            }
            Run::Failed { step, reason, .. } => {
                let failed = self.text(Label::StepFailed);
                let reason = reason.as_deref().unwrap_or_default();
                format!("{}: {failed}. {reason}", names[*step])
            }
        };
        self.notify(text, "start");
    }

    fn notify(&self, text: String, activity: &str) {
        let notification = AutomationNotification::new(text)
            .activity_id(activity)
            .processing(AutomationNotificationProcessing::All);
        // The button is always there.
        let _ = self.common_list.request_notification(notification);
    }

    /// The names of the steps of the open game.
    pub fn step_names(&self) -> [String; start::STEPS] {
        [
            self.text(Label::StepGame).to_owned(),
            TITLE.to_owned(),
            self.runtime_name(self.used_runtime()),
            self.text(Label::StepHeadset).to_owned(),
        ]
    }

    /// The runtime that the title bar names: the one of the open game, or the common one.
    fn used_runtime(&self) -> Option<&Path> {
        match self.open_row().filter(|_| self.is_open()) {
            Some(row) => row.once.as_deref().or(row.runtime.as_deref()),
            None => self.view.as_ref()?.common.as_deref(),
        }
    }

    fn is_open(&self) -> bool {
        matches!(&self.open, Some(open) if open.phase != Phase::Leaving)
    }

    fn open(&mut self, key: String, once: Option<PathBuf>, context: &ComponentContext<Self>) {
        let Some(row) = self.row(&key).filter(|_| self.open.is_none()) else {
            return;
        };
        let (run, has_cover) = (row.run.clone(), row.cover.is_some());
        let runs = run.is_running();
        let (shown, is_settled) = match run {
            Run::Going { done, .. } => (start::target(done), done == start::STEPS),
            Run::Failed { done, .. } if runs => (start::target(done), false),
            _ => (0, false),
        };
        self.close_list(&List::Once(key.clone()));
        self.renaming = None;
        self.stepping = None;
        // The shelf hears nothing of the pointer while a game is open.
        self.pointer.take();
        self.send(Command::Open(Some(key.clone())));
        // Also for a game that runs: it may have ended since the last look. The worker looks anew
        // and starts nothing twice.
        self.send(Command::Start(key.clone(), once));
        self.open = Some(Open {
            key,
            phase: Phase::AtTile,
            backdrops: None,
            has_card: false,
            is_starting: !runs,
            shown,
            is_settled,
            is_sure: false,
            is_beating: false,
            is_ending: false,
            log_is_new: true,
            time: self.time(GROW),
        });
        // So that a held Enter reaches nothing that ends the game.
        self.focus_on(&self.card.clone());
        // The cover first has to lie over its tile. The longer time is for the case that Windows
        // never says that the picture is there.
        let limit = match has_cover {
            true => Duration::from_secs(1),
            false => NEXT_VIEW,
        };
        self.moving = Some(context.set_timeout(limit, Message::Grow));
    }

    fn grow(&mut self, context: &ComponentContext<Self>) {
        let (time, card) = (self.time(GROW), self.time(CARD));
        if let Some(open) = &mut self.open
            && open.phase == Phase::AtTile
        {
            open.phase = Phase::Growing;
            self.moving = Some(context.set_timeout(time, Message::Moved));
            self.card_timer = Some(context.set_timeout(card, Message::ShowCard));
        }
    }

    /// Sends the cover back to its tile.
    fn go_back(&mut self, context: &ComponentContext<Self>) {
        self.calm();
        let time = self.time(LEAVE);
        let Some(open) = &mut self.open else {
            return;
        };
        match open.phase {
            Phase::AtTile => {
                self.close();
                return;
            }
            Phase::Leaving => return,
            Phase::Growing => {}
            Phase::Filled => self.is_restoring = true,
        }
        open.phase = Phase::Leaving;
        open.time = time;
        open.has_card = false;
        self.moving = Some(context.set_timeout(time, Message::Moved));
    }

    fn close(&mut self) {
        self.calm();
        self.stepping = None;
        self.moving = None;
        if let Some(open) = self.open.take() {
            self.send(Command::Open(None));
            self.focus_tile(&open.key);
        }
    }

    fn start_again(&mut self, once: Option<PathBuf>, context: &ComponentContext<Self>) {
        let Some(open) = &mut self.open else {
            return;
        };
        open.is_starting = true;
        open.is_ending = false;
        open.is_settled = false;
        open.shown = 0;
        let key = open.key.clone();
        self.send(Command::Start(key, once));
        self.stepping = None;
        self.focus_on(&self.card.clone());
        self.draw_step(context);
    }

    fn kill(&mut self, context: &ComponentContext<Self>) {
        let run = self.open_run();
        let Some(open) = &mut self.open else {
            return;
        };
        if run.is_played() && !open.is_sure {
            open.is_sure = true;
            if self.has_motion {
                open.is_beating = true;
                self.beating = Some(context.set_timeout(BEAT, Message::Beat));
            }
            return;
        }
        open.is_ending = true;
        let key = open.key.clone();
        self.send(Command::Kill(key));
        self.calm();
    }

    /// Kill needs its first click again.
    fn calm(&mut self) {
        self.beating = None;
        if let Some(open) = &mut self.open {
            open.is_sure = false;
            open.is_beating = false;
        }
    }

    fn picked(&mut self, list: List, file: PathBuf, context: &ComponentContext<Self>) {
        self.close_list(&list);
        match list {
            List::Common => {
                let file = self.to_store(&file);
                self.send(Command::Choose(None, file));
                self.focus_on(&self.common_list.clone());
            }
            List::Once(key) => self.open(key, Some(file), context),
            List::Retry => self.start_again(Some(file), context),
            List::Menu(_) => {}
        }
    }

    fn close_list(&mut self, list: &List) {
        self.open_list = None;
        let number = self.closed_list.take().map_or(0, |(_, number)| number);
        self.closed_list = Some((list.clone(), number + 1));
    }

    /// The key of the button with this list.
    pub fn list_key(&self, list: &List) -> u64 {
        match &self.closed_list {
            Some((closed, number)) if closed == list => *number,
            _ => 0,
        }
    }

    fn rename(&mut self, key: &str) {
        if let Some(row) = self.row(key) {
            self.renaming = Some(Renaming {
                key: key.to_owned(),
                name: row.name.clone(),
                since: Instant::now(),
                is_done: false,
            });
            self.focus_on(&self.name_field.clone());
        }
    }

    fn move_focus(&mut self, cell: &str, key: VirtualKey) {
        let keys = self.rows().iter().map(|row| row.key.as_str());
        let keys: Vec<&str> = keys.chain([ADD]).collect();
        let index = keys.iter().position(|key| *key == cell);
        let columns = Layout::new(self.size.width, self.size.height).columns as isize;
        let step = match key {
            VirtualKey::LEFT => -1,
            VirtualKey::RIGHT => 1,
            VirtualKey::UP => -columns,
            _ => columns,
        };
        let next = index.and_then(|index| keys.get(index.checked_add_signed(step)?));
        if let Some(next) = next.map(|next| next.to_string()) {
            self.focus_tile(&next);
        }
    }

    fn focus_tile(&mut self, key: &str) {
        if let Some(tile) = self.tiles.get(key).cloned() {
            self.focus_on(&tile);
        }
    }

    /// Gives it the focus as soon as the next view is there.
    fn focus_on(&mut self, target: &ElementRef) {
        self.focus = (self.focus.0 + 1, Some(target.clone()));
        self.focus_tries = 0;
    }

    /// Sends the light band to its right end, or puts it back to its left one.
    fn move_band(&mut self, context: &ComponentContext<Self>) {
        if let Some(goes) = &mut self.band {
            *goes = !*goes;
            let time = if *goes { BAND } else { NEXT_VIEW };
            self.band_timer = Some(context.set_timeout(time, Message::Band));
        }
    }

    fn open_logs(&mut self) {
        let folder = log::folder().unwrap_or_default();
        // Before the first log there is none. If this fails, the next call says so.
        let _ = std::fs::create_dir_all(&folder);
        let result = unsafe {
            let file = HSTRING::from(folder.as_path());
            ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL)
        };
        // Up to 32 it is an error number.
        let code = result.0 as usize;
        if code <= 32 {
            let reason = format!("cannot open {}: error {code}", folder.display());
            self.fail(&reason, self.text(Label::LogsNotOpened));
        }
    }

    /// Logs the reason and tells the player where it is.
    fn fail(&mut self, reason: &str, text: &str) {
        write_file(LOG_ERROR, &format!("{reason}: {text}"));
        self.errors.push(crate::with_log(text, self.language));
    }

    /// Runs `change` with every event of the pointer, and draws the window again when something
    /// changed.
    pub fn on_pointer(
        &self,
        context: &ViewContext<Self>,
        change: impl Fn(&mut Pointer, PointerEventInfo) + 'static,
    ) -> RoutedCallback<PointerEventInfo> {
        let (pointer, sender) = (Rc::clone(&self.pointer), context.sender());
        RoutedCallback::new(move |info: PointerEventInfo| {
            let mut now = pointer.borrow_mut();
            let old = now.clone();
            change(&mut now, info);
            if *now != old {
                let _ = sender.send(Message::Redraw);
            }
            false
        })
    }

    /// Follows the pointer over this part of the window.
    pub fn hovered(&self, part: Border, key: &str, context: &ViewContext<Self>) -> Border {
        let over = {
            let key = key.to_owned();
            self.on_pointer(context, move |pointer, info| {
                pointer.is_away = false;
                pointer.is_pressed &= info.is_left_button_pressed;
                if pointer.over.as_ref() != Some(&key) {
                    pointer.over = Some(key.clone());
                }
            })
        };
        let key = key.to_owned();
        let left = self.on_pointer(context, move |pointer, _| {
            // The next part may have got the pointer first.
            if pointer.over.as_ref() == Some(&key) {
                pointer.over = None;
            }
        });
        part.on_pointer_entered(over.clone())
            .on_pointer_moved(over)
            .on_pointer_exited(left)
    }

    /// The keys that belong to no single control.
    fn keys(&self, context: &ViewContext<Self>) -> RoutedCallback<KeyEventInfo> {
        let pointer = Rc::clone(&self.pointer);
        let (sender, back) = (context.sender(), context.callback(|()| Message::Back));
        let is_open = self.open.is_some() || self.is_move_page;
        RoutedCallback::new(move |info: KeyEventInfo| {
            if !std::mem::replace(&mut pointer.borrow_mut().is_away, true) {
                let _ = sender.send(Message::Redraw);
            }
            let is_ours = is_open && info.key == VirtualKey::ESCAPE;
            if is_ours {
                back.call(());
            }
            is_ours
        })
    }

    /// The keys of a cell of the shelf. The cell itself says that it has the focus, because Windows
    /// tells of a new focus only after the next key.
    pub fn cell_keys(
        &self,
        cell: &str,
        context: &ViewContext<Self>,
    ) -> RoutedCallback<KeyEventInfo> {
        let cell = cell.to_owned();
        let keys = context.callback(move |key| Message::Key(cell.clone(), key));
        let is_free = self.renaming.is_none();
        RoutedCallback::new(move |info: KeyEventInfo| {
            let is_ours = is_free
                && [
                    VirtualKey::LEFT,
                    VirtualKey::RIGHT,
                    VirtualKey::UP,
                    VirtualKey::DOWN,
                    F2,
                ]
                .contains(&info.key);
            if is_ours {
                keys.call(info.key);
            }
            is_ours
        })
    }

    fn title_bar(&self, context: &mut ViewContext<Self>) -> TitleBar {
        let has_back = self.is_open() || self.is_move_page;
        // The bar has other spaces of its own with and without the back button.
        let margin = match has_back {
            true => Thickness::new(10.0, 0.0, 8.0, 0.0),
            false => Thickness::new(14.0, 0.0, -4.0, 0.0),
        };
        let logo = Image::new()
            .source_data(self.logo.clone())
            .width(20.0)
            .height(20.0)
            .margin(margin);
        let bar = TitleBar::new()
            .vertical_alignment(VerticalAlignment::Top)
            .preferred_height(WindowTitleBarHeight::Tall)
            .title(TITLE)
            .subtitle(env!("CARGO_PKG_VERSION"))
            .left_header(logo)
            .is_back_button_visible(has_back)
            .on_back_requested(context.message(Message::Back));
        match &self.view {
            None => bar,
            Some(view) => {
                let button = keyed(
                    self.list_key(&List::Common),
                    self.runtime_button(view, context),
                );
                bar.right_header(Grid::new().keyed_children([button]))
            }
        }
    }

    fn runtime_button(&self, view: &worker::View, context: &mut ViewContext<Self>) -> View {
        let chosen = self.used_runtime();
        let runtime = self.runtime(chosen);
        let name = self.runtime_name(chosen);
        let colours = &self.colours;
        let (colour, headset) = match view.headset {
            None => {
                let pale = Color {
                    a: colours.text.a / 2,
                    ..colours.text
                };
                (pale, None)
            }
            Some(true) => (colours.text, Some(Label::HeadsetOn)),
            Some(false) => (colours.muted, Some(Label::HeadsetOut)),
        };
        let mut goggles: Vec<View> = vec![
            glyph(icons::HEADSET, 20.0)
                .foreground(colour)
                .margin(Thickness::new(0.0, 0.0, 4.0, 0.0))
                .into(),
        ];
        if view.headset == Some(false) {
            goggles.push(
                glyph(icons::OUT, 10.0)
                    .foreground(colours.warning)
                    .horizontal_alignment(HorizontalAlignment::Right)
                    .vertical_alignment(VerticalAlignment::Bottom)
                    .into(),
            );
        }
        let warning = match runtime {
            None if chosen.is_none() => Some(Label::NoRuntime),
            Some(runtime) if runtime.library.is_some() => None,
            _ => Some(Label::RuntimeBroken),
        };
        let mut parts: Vec<View> = vec![
            Grid::new()
                .vertical_alignment(VerticalAlignment::Center)
                .children(goggles)
                .into(),
            TextBlock::new()
                .text(&name)
                .font_size(12.0)
                .max_width(200.0)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
        ];
        if let Some(warning) = warning {
            let icon = named_glyph(icons::WARNING, self.text(warning), 14.0, colours.warning);
            parts.push(icon.into());
        }
        let debug = view.debug.then_some(Label::DebugOn);
        if let Some(debug) = debug {
            let icon = named_glyph(icons::BUG, self.text(debug), 14.0, colours.accent);
            parts.push(icon.into());
        }
        parts.push(glyph(icons::CHEVRON, 12.0).into());

        let states = [warning.or(headset), debug].into_iter().flatten();
        let states: Vec<&str> = states.map(|label| self.text(label)).collect();
        let state = states.join(", ");
        let full_name = match states.is_empty() {
            true => name,
            false => format!("{name}, {state}"),
        };
        let button = Button::new()
            .element_ref(&self.common_list)
            .style(ButtonStyle::Subtle)
            .height(36.0)
            // The border of the button takes 1.
            .padding(Thickness::xy(9.0, 0.0))
            .automation_id("runtime")
            .automation_name(&full_name)
            .on_click(context.message(Message::ListOpened(List::Common)))
            .content(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(8.0)
                    .children(parts),
            )
            .flyout_with(self.common_flyout(view, context));
        match states.is_empty() {
            true => button,
            false => button.tooltip(state),
        }
    }

    /// The common runtime, Meta's software, the move, the debug mode and the logs.
    fn common_flyout(&self, view: &worker::View, context: &mut ViewContext<Self>) -> Flyout {
        let line = || {
            Border::new()
                .height(1.0)
                .margin(Thickness::xy(0.0, 4.0))
                .background(self.colours.line)
        };
        let (icon, colour, meta) = match view.meta {
            Meta::Running => (icons::CHECK, self.colours.success, Label::MetaRunning),
            Meta::Stopped => (icons::POWER, self.colours.muted, Label::MetaStopped),
            Meta::Missing => (icons::CROSS, self.colours.muted, Label::MetaMissing),
        };
        let meta = self.text(meta);
        let text = |text: &str| {
            TextBlock::new()
                .text(text)
                .vertical_alignment(VerticalAlignment::Center)
        };
        let in_row = |name: TextBlock, icon: View| {
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .children((name, Border::new().grid_column(1).content(icon)))
        };
        let name = match view.meta {
            Meta::Missing => text("Meta").foreground(self.colours.muted),
            _ => text("Meta"),
        };
        let icon = named_glyph(icon, meta, 16.0, colour).automation_id("meta");
        let meta = Border::new()
            .height(36.0)
            .padding(Thickness::xy(11.0, 0.0))
            // Without a background it is not under the pointer, and has no tooltip.
            .background(Color::transparent())
            .content(in_row(name, icon.into()))
            .tooltip(meta);
        let button = |id, name: &str, right: View, message| {
            Button::new()
                .style(ButtonStyle::Subtle)
                .height(36.0)
                .padding(Thickness::xy(10.0, 0.0))
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Stretch)
                .automation_id(id)
                .automation_name(name)
                .on_click(context.message(message))
                .content(in_row(text(name), right))
        };
        let icon = |icon| glyph(icon, 16.0);
        let bug: View = match view.debug {
            true => StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(8.0)
                .children([icons::CHECK, icons::BUG].map(|part| {
                    let part: View = icon(part).foreground(self.colours.accent).into();
                    part
                }))
                .into(),
            false => icon(icons::BUG).into(),
        };
        let debug = button(
            "debug",
            self.text(Label::DebugMode),
            bug,
            Message::Debug(!view.debug),
        )
        .automation_name(self.text(match view.debug {
            true => Label::DebugOn,
            false => Label::DebugMode,
        }));
        let logs = icon(icons::LOG).into();
        let logs = button("logs", self.text(Label::Log), logs, Message::Logs);
        let old = view.old.as_ref().filter(|_| self.open.is_none());
        let to_move = old.map(|old| {
            let name = move_title(&old.name, self.language);
            button(
                "move-row",
                &name,
                icon(icons::IMPORT).into(),
                Message::MovePage,
            )
        });
        let runtimes = self.runtime_list(view.common.as_deref(), 212.0, &List::Common, context);
        let mut parts = vec![
            keyed("runtimes", runtimes),
            keyed("line", line()),
            keyed("meta", meta),
            keyed("line below", line()),
        ];
        parts.extend(to_move.map(|row| keyed("move", row)));
        parts.push(keyed("debug", debug));
        parts.push(keyed("logs", logs));
        flyout(212.0, StackPanel::new().keyed_children(parts))
            .placement(FlyoutPlacement::BottomEdgeAlignedRight)
    }

    /// The runtimes that the player can pick here. In the title bar a click chooses, elsewhere it
    /// starts a game.
    pub fn runtime_list(
        &self,
        chosen: Option<&Path>,
        width: f64,
        list: &List,
        context: &mut ViewContext<Self>,
    ) -> ScrollView {
        let starts = *list != List::Common;
        // Without the border and the padding of the list, and the sides of a row.
        let width = width - 10.0 - 22.0;
        let all = self.view.as_ref().map_or(&[][..], |view| &view.runtimes);
        let rows = runtimes::shown(all, chosen).map(|runtime| {
            let is_chosen = is_chosen(runtime, chosen);
            let is_broken = runtime.library.is_none();
            let key = format!("list {}", runtime.file.display());
            let mark: Option<View> = if starts {
                is_chosen.then(|| {
                    glyph(icons::HEADSET, 16.0)
                        .foreground(self.colours.muted)
                        .into()
                })
            } else {
                runtime.is_default.then(|| {
                    let name = self.text(Label::WindowsDefault);
                    named_glyph(icons::SYSTEM, name, 16.0, self.colours.muted).tooltip(name)
                })
            };
            // The mark, the warning and the play icon take 14 and 8 of space each.
            let icons_count = [mark.is_some(), is_broken, starts];
            let icons_width = 22.0 * icons_count.iter().filter(|is| **is).count() as f64;
            let mut left: Vec<View> = vec![
                TextBlock::new()
                    .text(&runtime.name)
                    .max_width(width - icons_width)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .vertical_alignment(VerticalAlignment::Center)
                    .into(),
            ];
            left.extend(mark);
            let mut right: Vec<View> = Vec::new();
            if is_broken {
                let name = self.text(Label::RuntimeBroken);
                let icon = named_glyph(icons::WARNING, name, 14.0, self.colours.warning);
                right.push(icon.into());
            }
            if starts {
                let is_over = self.pointer.borrow().over.as_ref() == Some(&key);
                let icon = glyph(icons::PLAY, 14.0).opacity(if is_over { 1.0 } else { 0.0 });
                right.push(icon.into());
            }
            let side_by_side = |parts| {
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(8.0)
                    .children(parts)
            };
            let bar = Border::new()
                .width(3.0)
                .height(16.0)
                .corner_radius(2.0)
                .horizontal_alignment(HorizontalAlignment::Left)
                .background(self.colours.accent)
                .opacity(if is_chosen && !starts { 1.0 } else { 0.0 });
            let content = Grid::new().children((
                bar,
                side_by_side(left).margin(Thickness::xy(11.0, 0.0)),
                side_by_side(right)
                    .margin(Thickness::xy(11.0, 0.0))
                    .horizontal_alignment(HorizontalAlignment::Right),
            ));
            let tooltip = match is_broken {
                true => self.text(Label::RuntimeBroken),
                false => &runtime.name,
            };
            let button = Button::new()
                .style(ButtonStyle::Subtle)
                .height(36.0)
                .padding(0.0)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Stretch)
                .automation_name(&runtime.name)
                .automation_help_text(match is_broken {
                    true => self.text(Label::RuntimeBroken),
                    false => "",
                })
                .automation_id(if is_chosen { "chosen" } else { "runtime-row" })
                .on_click(context.message(Message::Picked(list.clone(), runtime.file.clone())))
                .content(content)
                .tooltip(tooltip);
            let row = self.hovered(Border::new(), &key, context).content(button);
            keyed(key, row)
        });
        let rows: Vec<KeyedView> = rows.collect();
        ScrollView::new()
            .max_height(234.0)
            .horizontal_scroll_bar_visibility(ScrollingScrollBarVisibility::Hidden)
            .content(StackPanel::new().keyed_children(rows))
    }
}

/// Is this the runtime of the choice? `None`: the one of Windows.
pub fn is_chosen(runtime: &Runtime, chosen: Option<&Path>) -> bool {
    chosen.map_or(runtime.is_default, |chosen| is_same(chosen, &runtime.file))
}

/// A list of this width with a padding of 4.
pub fn flyout(width: f64, content: impl Into<View>) -> Flyout {
    // WinUI gives every flyout a padding of its own, which only its content can take back.
    let padding = Thickness::new(-16.0, -15.0, -16.0, -17.0);
    Flyout::rich(
        Border::new()
            // Without the border of the flyout.
            .width(width - 2.0)
            .margin(padding)
            .padding(4.0)
            .content(content),
    )
}

/// Lays a soft shadow under a part of the window. WinUI's own one cannot be reached.
pub fn with_shadow(part: View, radius: f64, blur: f64, drop: f64, alpha: u8) -> Grid {
    // As a blurred shadow has it: full under the part, half at its edge, nothing at the end of the
    // blur. So the strip that lies free below the part fades, too.
    const LAYERS: u8 = 16;
    let mut parts: Vec<View> = (1..=LAYERS)
        .map(|layer| {
            let out = blur * (2.0 * f64::from(layer) / f64::from(LAYERS) - 1.0);
            Border::new()
                .margin(Thickness::new(-out, drop - out, -out, -drop - out))
                .corner_radius((radius + out).max(0.0))
                .background(Color::argb(alpha / LAYERS, 0, 0, 0))
                .is_hit_test_visible(false)
                .into()
        })
        .collect();
    parts.push(part);
    Grid::new().children(parts)
}

/// Gives the window the icon of our exe for the taskbar and Alt+Tab. WinUI does not do it itself.
fn set_icon(window: HWND) -> windows::core::Result<()> {
    let exe = unsafe { GetModuleHandleW(None) }?;
    for (kind, width, height) in [
        (ICON_BIG, SM_CXICON, SM_CYICON),
        (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
    ] {
        // The number from build.rs. A shared icon is never destroyed.
        let icon = unsafe {
            let (width, height) = (GetSystemMetrics(width), GetSystemMetrics(height));
            let number = PCWSTR(1 as _);
            LoadImageW(
                Some(exe.into()),
                number,
                IMAGE_ICON,
                width,
                height,
                LR_SHARED,
            )
        }?;
        let (kind, icon) = (WPARAM(kind as usize), LPARAM(icon.0 as isize));
        unsafe { SendMessageW(window, WM_SETICON, Some(kind), Some(icon)) };
    }
    Ok(())
}

/// Asks the player for the exe of a game. It needs a thread of its own that ends after it, so that
/// the window goes on drawing. The error is Windows' own text, in the player's language.
fn choose_program(owner: isize, language: Language) -> Result<Option<PathBuf>, String> {
    let ask = || unsafe {
        // Never undone, because the thread ends with this call.
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let name = HSTRING::from(Label::Programs.text(language));
        let types = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: w!("*.exe"),
        }];
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR;
        dialog.SetOptions(dialog.GetOptions()? | options)?;
        dialog.SetFileTypes(&types)?;
        dialog.SetTitle(&HSTRING::from(Label::ChooseGame.text(language)))?;
        dialog.Show(Some(HWND(owner as _)))?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let exe = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(exe)
    };
    match ask() {
        Ok(exe) => Ok(Some(exe)),
        Err(e) if windows::core::Error::code(&e) == ERROR_CANCELLED.to_hresult() => Ok(None),
        Err(e) => Err(e.message()),
    }
}
