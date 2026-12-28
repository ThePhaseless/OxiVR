//! What a player sees and does: windows, messages, the screen, the mouse, keys, and UI Automation,
//! which is also the way of a screen reader.

use std::ffi::OsString;
use std::fmt::Debug;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, GdiFlush, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationRangeValuePattern,
    IUIAutomationScrollPattern, IUIAutomationValuePattern, TreeScope_Descendants,
    UIA_AutomationIdPropertyId, UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId,
    UIA_EditControlTypeId, UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_RangeValuePatternId, UIA_ScrollPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetDlgItem, GetForegroundWindow, GetParent,
    GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IsWindow,
    IsWindowVisible, PostMessageW, SET_WINDOW_POS_FLAGS, SMTO_ABORTIFHUNG, SWP_NOSIZE,
    SendMessageTimeoutW, SetCursorPos, SetWindowPos, WM_CLOSE, WM_GETICON, WM_GETTEXT,
    WM_GETTEXTLENGTH,
};
use windows::core::{BOOL, BSTR, Interface, Owned, PWSTR, Result as WinResult};

const LIMIT: Duration = Duration::from_secs(60);
const LOOK_PERIOD: Duration = Duration::from_millis(20);

/// Looks for a signal until it is there, and fails the test when the time runs out first.
#[track_caller]
pub fn wait<T>(signal: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let begin = Instant::now();
    loop {
        if let Some(value) = look() {
            return value;
        }
        assert!(
            begin.elapsed() < LIMIT,
            "not seen within {LIMIT:?}: {signal}"
        );
        std::thread::sleep(LOOK_PERIOD);
    }
}

/// Looks until it sees what is expected. When the time runs out, the test fails with the last look.
#[track_caller]
pub fn wait_for<T: PartialEq + Debug>(what: &str, expected: &T, look: impl Fn() -> T) {
    let begin = Instant::now();
    let mut last = look();
    while last != *expected {
        assert!(
            begin.elapsed() < LIMIT,
            "{what}: {last:?}, not {expected:?}"
        );
        std::thread::sleep(LOOK_PERIOD);
        last = look();
    }
}

/// The exe of a running process. `None` when it has ended.
pub fn image_path(process: u32) -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    unsafe {
        // SAFETY: the new handle belongs only to us.
        let process =
            Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?);
        let text = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, text, &mut length).ok()?;
    }
    Some(OsString::from_wide(&path[..length as usize]).into())
}

/// The libraries that this process has loaded, each with its full path.
pub fn modules(process: u32) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // SAFETY: the new handle belongs only to us.
    let Ok(modules) =
        (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process).map(|h| Owned::new(h)) })
    else {
        // The process changes its list right now, or has ended.
        return paths;
    };
    let mut module = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Module32FirstW(*modules, &mut module) };
    while next.is_ok() {
        paths.push(until_zero(&module.szExePath).into());
        next = unsafe { Module32NextW(*modules, &mut module) };
    }
    paths
}

/// Has this process loaded `oxivr.dll`?
pub fn has_oxivr(process: u32) -> bool {
    let is_oxivr = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        name.eq_ignore_ascii_case("oxivr.dll")
    };
    modules(process).iter().any(is_oxivr)
}

fn until_zero(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// A window or a control of any process.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window(HWND);

impl Window {
    /// All visible windows on the desktop, the uppermost first.
    pub fn all() -> Vec<Self> {
        let mut windows: Vec<Self> = Vec::new();
        // A window that goes meanwhile may end the list early; the next look sees the rest.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
        windows.retain(|window| unsafe { IsWindowVisible(window.0) }.as_bool());
        windows
    }

    /// The controls directly in this window.
    fn children(self) -> Vec<Self> {
        let mut windows: Vec<Self> = Vec::new();
        let target = LPARAM(&raw mut windows as isize);
        let _ = unsafe { EnumChildWindows(Some(self.0), Some(collect), target) };
        windows.retain(|child| unsafe { GetParent(child.0) }.is_ok_and(|parent| parent == self.0));
        windows
    }

    pub fn class(self) -> String {
        let mut name = [0; 256];
        let length = unsafe { GetClassNameW(self.0, &mut name) };
        String::from_utf16_lossy(&name[..length.max(0) as usize])
    }

    /// Asks the window itself, because Windows gives the text of a control only to its own process.
    pub fn text(self) -> String {
        let length = self.ask(WM_GETTEXTLENGTH, 0, 0).unwrap_or_default();
        let mut text = vec![0u16; length.max(0) as usize + 1];
        let address = text.as_mut_ptr() as isize;
        let length = self
            .ask(WM_GETTEXT, text.len(), address)
            .unwrap_or_default();
        String::from_utf16_lossy(&text[..(length.max(0) as usize).min(text.len())])
    }

    /// Has it an icon for the taskbar and one for its title?
    pub fn icons(self) -> [bool; 2] {
        [ICON_BIG, ICON_SMALL].map(|kind| {
            let icon = self.ask(WM_GETICON, kind as usize, 0);
            icon.is_some_and(|icon| icon != 0)
        })
    }

    pub fn process(self) -> u32 {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(self.0, Some(&mut process)) };
        process
    }

    pub fn exists(self) -> bool {
        unsafe { IsWindow(Some(self.0)) }.as_bool()
    }

    /// Sends a message and waits for the answer. `None` when the window is gone or hangs.
    fn ask(self, message: u32, wide: usize, long: isize) -> Option<isize> {
        let mut answer = 0;
        let (wide, long) = (WPARAM(wide), LPARAM(long));
        let sent = unsafe {
            SendMessageTimeoutW(
                self.0,
                message,
                wide,
                long,
                SMTO_ABORTIFHUNG,
                5000,
                Some(&mut answer),
            )
        };
        (sent.0 != 0).then_some(answer as isize)
    }

    pub fn close(self) {
        // It fails only for a window that has just gone, and then the next wait says what is missing.
        let _ = unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    /// Closes the window like a player and returns when its process has ended.
    #[track_caller]
    pub fn close_program(self) {
        // SAFETY: the new handle belongs only to us.
        let process = unsafe {
            OpenProcess(PROCESS_SYNCHRONIZE, false, self.process()).map(|h| Owned::new(h))
        }
        .unwrap();
        self.close();
        let end = unsafe { WaitForSingleObject(*process, LIMIT.as_millis() as u32) };
        assert_eq!(end, WAIT_OBJECT_0, "the program goes on without its window");
    }

    /// The text of a message box. The icon is a `Static` too, but without a text.
    pub fn message(self) -> String {
        let children = self.children().into_iter();
        let texts = children.filter(|child| child.class() == "Static");
        texts
            .map(Self::text)
            .max_by_key(String::len)
            .unwrap_or_default()
    }

    pub fn place(self) -> RECT {
        let mut place = RECT::default();
        unsafe { GetWindowRect(self.0, &mut place) }.unwrap();
        place
    }

    /// Does the player use this window now?
    pub fn is_in_front(self) -> bool {
        unsafe { GetForegroundWindow() == self.0 }
    }

    /// Puts the window above all others, near the corner of the screen.
    pub fn lay_on_top(self) {
        self.set_place(SWP_NOSIZE, 0, 0);
    }

    /// The same with another size.
    pub fn resize(self, width: i32, height: i32) {
        self.set_place(SET_WINDOW_POS_FLAGS(0), width, height);
    }

    fn set_place(self, flags: SET_WINDOW_POS_FLAGS, width: i32, height: i32) {
        unsafe { SetWindowPos(self.0, Some(HWND_TOPMOST), 8, 8, width, height, flags) }.unwrap();
    }

    /// Clicks on the empty part of the title bar, unless the player uses the window already. Windows
    /// lets no other program bring it to the front. The mouse stays there, away from every button.
    #[track_caller]
    pub fn to_front(self) {
        let place = self.place();
        unsafe { SetCursorPos(place.left + 300, place.top + 24) }.unwrap();
        if self.is_in_front() {
            return;
        }
        let mouse = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)]);
        wait("the window in front", || self.is_in_front().then_some(()));
    }

    /// Presses a key like a player who uses this window.
    #[track_caller]
    pub fn press(self, key: VIRTUAL_KEY) {
        self.to_front();
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        send(&[key(Default::default()), key(KEYEVENTF_KEYUP)]);
    }

    /// The part of the screen where the window is, so its open menus and lists are there too.
    pub fn screen(self) -> Picture {
        let place = self.place();
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the first line is the top one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut pixels = vec![[0; 4]; (width * height) as usize];
        // SAFETY: the bitmap has room for exactly these pixels and lives until they are copied.
        unsafe {
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let bitmap = Owned::new(bitmap.unwrap());
            let old = SelectObject(context, (*bitmap).into());
            let (x, y) = (place.left, place.top);
            let copied = BitBlt(context, 0, 0, width, height, Some(screen), x, y, SRCCOPY);
            let _ = GdiFlush();
            std::ptr::copy_nonoverlapping(bits.cast(), pixels.as_mut_ptr(), pixels.len());
            SelectObject(context, old);
            let _ = DeleteDC(context);
            ReleaseDC(None, screen);
            copied.unwrap();
        }
        Picture {
            width: width as u32,
            pixels,
        }
    }
}

#[track_caller]
fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "Windows took no input");
}

unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
    // SAFETY: the callers above pass this pointer, and nobody else uses it meanwhile.
    unsafe { &mut *(windows.0 as *mut Vec<Window>) }.push(Window(window));
    true.into()
}

/// Pixels from the top left, each blue, green, red and an unused byte.
pub struct Picture {
    pub width: u32,
    pub pixels: Vec<[u8; 4]>,
}

impl Picture {
    /// Blue, green and red of one pixel.
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let [blue, green, red, _] = self.pixels[y as usize * self.width as usize + x as usize];
        [blue, green, red]
    }

    /// As a BMP file.
    pub fn file(&self) -> Vec<u8> {
        const HEADERS: u32 = 54;
        let size = HEADERS + 4 * self.pixels.len() as u32;
        let height = self.pixels.len() as u32 / self.width;
        let mut file = b"BM".to_vec();
        for number in [size, 0, HEADERS, 40, self.width, height, 1 | 32 << 16] {
            file.extend(number.to_le_bytes());
        }
        file.resize(HEADERS as usize, 0);
        // The file starts with the lowest line.
        for line in self.pixels.chunks(self.width as usize).rev() {
            file.extend(line.as_flattened());
        }
        file
    }
}

/// What an element in UI Automation has to be.
#[derive(Clone, Copy, Debug)]
pub enum By<'a> {
    Id(&'a str),
    Name(&'a str),
    Kind(UIA_CONTROLTYPE_ID),
}

/// UI Automation.
pub struct Reader(IUIAutomation);

impl Reader {
    pub fn new() -> Self {
        unsafe {
            // Never undone, because the process ends soon.
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            Self(CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap())
        }
    }

    pub fn element(&self, window: Window) -> WinResult<Element> {
        unsafe { self.0.ElementFromHandle(window.0) }.map(Element)
    }

    fn condition(&self, by: &[By]) -> WinResult<IUIAutomationCondition> {
        unsafe {
            let mut all = self.0.CreateTrueCondition()?;
            for part in by {
                let (property, value) = match *part {
                    By::Id(id) => (UIA_AutomationIdPropertyId, BSTR::from(id).into()),
                    By::Name(name) => (UIA_NamePropertyId, BSTR::from(name).into()),
                    By::Kind(kind) => (UIA_ControlTypePropertyId, VARIANT::from(kind.0)),
                };
                let part = self.0.CreatePropertyCondition(property, &value)?;
                all = self.0.CreateAndCondition(&all, &part)?;
            }
            Ok(all)
        }
    }

    /// Everything of this kind below the element. Nothing, too, while the window changes it.
    pub fn below(&self, element: &Element, by: &[By]) -> Vec<Element> {
        let find = || unsafe {
            let found = element
                .0
                .FindAll(TreeScope_Descendants, &self.condition(by)?)?;
            let all = 0..found.Length()?;
            all.map(|index| found.GetElement(index).map(Element))
                .collect::<WinResult<_>>()
        };
        find().unwrap_or_default()
    }

    /// The same in the uppermost window of the program that has one. An open list or menu may be a
    /// window of its own.
    pub fn all(&self, process: u32, by: &[By]) -> Vec<Element> {
        let windows = Window::all().into_iter();
        let mut found = windows
            .filter(|window| window.process() == process)
            .filter_map(|window| Some(self.below(&self.element(window).ok()?, by)));
        found.find(|found| !found.is_empty()).unwrap_or_default()
    }

    /// The element that gets the keys.
    pub fn focused(&self) -> Option<Element> {
        unsafe { self.0.GetFocusedElement() }.ok().map(Element)
    }

    /// Chooses the file in an open file dialog of Windows, or the folder in one for folders.
    #[track_caller]
    pub fn choose_file(&self, dialog: Window, file: &str) {
        wait("the name in the file dialog", || {
            let root = self.element(dialog).ok()?;
            // The first one is for a file, the other one for a folder.
            let field = ["1148", "1152"].into_iter().find_map(|id| {
                let by = [By::Id(id), By::Kind(UIA_EditControlTypeId)];
                self.below(&root, &by).into_iter().next()
            })?;
            // The dialog may still empty the field while it opens, so it is read back later.
            if field.value()? == file {
                return Some(());
            }
            field.set_value(file);
            None
        });
        // Not by its automation id "1": the files in the dialog are numbered in the same way.
        let button = Window(unsafe { GetDlgItem(Some(dialog.0), 1) }.unwrap());
        self.element(button).unwrap().press();
        wait("the end of the file dialog", || {
            (!dialog.exists()).then_some(())
        });
    }
}

/// A part of a window in UI Automation. What an element that has gone says is empty.
#[derive(Clone)]
pub struct Element(IUIAutomationElement);

impl Element {
    /// What a screen reader says for it.
    pub fn name(&self) -> String {
        text(unsafe { self.0.CurrentName() })
    }

    pub fn id(&self) -> String {
        text(unsafe { self.0.CurrentAutomationId() })
    }

    /// What a screen reader says behind the name.
    pub fn help(&self) -> String {
        text(unsafe { self.0.CurrentHelpText() })
    }

    /// Where it is on the screen. Empty when it is scrolled away.
    pub fn place(&self) -> RECT {
        unsafe { self.0.CurrentBoundingRectangle() }.unwrap_or_default()
    }

    /// Does the middle of the other one lie on this one?
    pub fn is_under(&self, other: &Self) -> bool {
        let (own, other) = (self.place(), other.place());
        let middle = POINT {
            x: (other.left + other.right) / 2,
            y: (other.top + other.bottom) / 2,
        };
        (own.left..own.right).contains(&middle.x) && (own.top..own.bottom).contains(&middle.y)
    }

    /// What it can do. `None` when it cannot do that.
    fn pattern<T: Interface>(&self, id: UIA_PATTERN_ID) -> Option<T> {
        unsafe { self.0.GetCurrentPatternAs(id) }.ok()
    }

    #[track_caller]
    pub fn press(&self) {
        let button: IUIAutomationInvokePattern = self
            .pattern(UIA_InvokePatternId)
            .expect("something that can be pressed");
        unsafe { button.Invoke() }.unwrap();
    }

    /// Opens the menu below this item.
    #[track_caller]
    pub fn expand(&self) {
        let item: IUIAutomationExpandCollapsePattern = self
            .pattern(UIA_ExpandCollapsePatternId)
            .expect("an item with a menu");
        unsafe { item.Expand() }.unwrap();
    }

    #[track_caller]
    pub fn focus(&self) {
        unsafe { self.0.SetFocus() }.unwrap();
    }

    pub fn value(&self) -> Option<String> {
        let field: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId)?;
        unsafe { field.CurrentValue() }
            .ok()
            .map(|value| text(Ok(value)))
    }

    /// Writes into this field. A field that refuses keeps its old value.
    pub fn set_value(&self, value: &str) {
        let field: Option<IUIAutomationValuePattern> = self.pattern(UIA_ValuePatternId);
        if let Some(field) = field {
            let _ = unsafe { field.SetValue(&BSTR::from(value)) };
        }
    }

    /// How far a progress bar is. `None` for anything else.
    pub fn progress(&self) -> Option<f64> {
        let bar: IUIAutomationRangeValuePattern = self.pattern(UIA_RangeValuePatternId)?;
        unsafe { bar.CurrentValue() }.ok()
    }

    /// How far it is scrolled down, in percent. `None` when everything fits.
    pub fn scrolled(&self) -> Option<f64> {
        let scroll: IUIAutomationScrollPattern = self.pattern(UIA_ScrollPatternId)?;
        unsafe {
            let is_long = scroll.CurrentVerticallyScrollable().ok()?.as_bool();
            is_long.then(|| scroll.CurrentVerticalScrollPercent().ok())?
        }
    }

    #[track_caller]
    pub fn scroll_to_the_start(&self) {
        const AS_IT_IS: f64 = -1.0;
        let scroll: IUIAutomationScrollPattern =
            self.pattern(UIA_ScrollPatternId).expect("a scrolled part");
        unsafe { scroll.SetScrollPercent(AS_IT_IS, 0.0) }.unwrap();
    }
}

fn text(text: WinResult<BSTR>) -> String {
    text.map(|text| String::from_utf16_lossy(&text))
        .unwrap_or_default()
}
