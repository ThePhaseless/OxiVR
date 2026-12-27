//! What a player sees and does: windows, messages, keys, and UI Automation, which is also the way
//! of a screen reader.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, GdiFlush, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationValuePattern, TreeScope_Children,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_InvokePatternId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_SelectionItemPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Controls::{LVITEMW, LVM_GETITEMTEXTW};
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetDlgItem,
    GetGUIThreadInfo, GetParent, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_GETTEXT, WM_GETTEXTLENGTH, WM_KEYDOWN, WS_TABSTOP,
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

/// Has this process loaded `oxivr.dll`?
pub fn has_oxivr(process: u32) -> bool {
    // SAFETY: the new handle belongs only to us.
    let Ok(modules) =
        (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process).map(|h| Owned::new(h)) })
    else {
        // The process changes its list right now, or has ended.
        return false;
    };
    let mut module = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Module32FirstW(*modules, &mut module) };
    while next.is_ok() {
        if until_zero(&module.szModule).eq_ignore_ascii_case("oxivr.dll") {
            return true;
        }
        next = unsafe { Module32NextW(*modules, &mut module) };
    }
    false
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

    /// The controls directly in this window, in the order of the Tab key.
    pub fn children(self) -> Vec<Self> {
        let mut windows: Vec<Self> = Vec::new();
        let target = LPARAM(&raw mut windows as isize);
        let _ = unsafe { EnumChildWindows(Some(self.0), Some(collect), target) };
        windows.retain(|child| unsafe { GetParent(child.0) }.is_ok_and(|parent| parent == self.0));
        windows
    }

    pub fn child(self, class: &str) -> Self {
        let mut children = self.children().into_iter();
        let child = children.find(|child| child.class().eq_ignore_ascii_case(class));
        child.unwrap_or_else(|| panic!("the window has no {class}"))
    }

    pub fn from_message(result: isize) -> Option<Self> {
        (result != 0).then_some(Self(HWND(result as _)))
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

    pub fn process(self) -> u32 {
        self.ids().1
    }

    /// The ids of its thread and its process.
    fn ids(self) -> (u32, u32) {
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(self.0, Some(&mut process)) };
        (thread, process)
    }

    pub fn exists(self) -> bool {
        unsafe { IsWindow(Some(self.0)) }.as_bool()
    }

    pub fn is_enabled(self) -> bool {
        unsafe { IsWindowEnabled(self.0) }.as_bool()
    }

    /// Does the Tab key stop here now?
    pub fn is_tab_stop(self) -> bool {
        let style = unsafe { GetWindowLongW(self.0, GWL_STYLE) } as u32;
        style & WS_TABSTOP.0 != 0
            && self.is_enabled()
            && unsafe { IsWindowVisible(self.0) }.as_bool()
    }

    /// Sends a message and waits for the answer. `None` when the window is gone or hangs.
    pub fn ask(self, message: u32, wide: usize, long: isize) -> Option<isize> {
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

    fn post(self, message: u32, wide: usize, long: isize) {
        // It fails only for a window that has just gone, and then the next wait says what is missing.
        let _ = unsafe { PostMessageW(Some(self.0), message, WPARAM(wide), LPARAM(long)) };
    }

    pub fn close(self) {
        self.post(WM_CLOSE, 0, 0);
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

    /// Presses a button of a message box by its id.
    pub fn answer(self, button: i32) {
        self.post(WM_COMMAND, button as usize, 0);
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

    /// The control that gets the keys, also while another program is in front.
    pub fn focus(self) -> Option<Self> {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetGUIThreadInfo(self.ids().0, &mut info) }.ok()?;
        (!info.hwndFocus.is_invalid()).then_some(Self(info.hwndFocus))
    }

    /// Presses a key in the control with the focus. The message goes through the loop of the
    /// program, like a real one.
    #[track_caller]
    pub fn press(self, key: VIRTUAL_KEY) {
        wait("a control with the focus", || self.focus()).post(WM_KEYDOWN, key.0.into(), 1);
    }

    /// Types into this field.
    pub fn type_text(self, text: &str) {
        text.encode_utf16()
            .for_each(|c| self.post(WM_CHAR, c.into(), 1));
    }

    /// The text of a cell, when this is a list. The list writes it into its own process.
    pub fn cell(self, row: usize, column: i32) -> Option<String> {
        const LENGTH: usize = 512;
        let text_at = size_of::<LVITEMW>();
        let size = text_at + LENGTH * size_of::<u16>();
        let rights = PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE;
        let mut text = [0u16; LENGTH];
        unsafe {
            // SAFETY: the new handle belongs only to us.
            let process = Owned::new(OpenProcess(rights, false, self.process()).ok()?);
            let kind = MEM_COMMIT | MEM_RESERVE;
            let memory = VirtualAllocEx(*process, None, size, kind, PAGE_READWRITE);
            if memory.is_null() {
                return None;
            }
            let there = memory.byte_add(text_at);
            let item = LVITEMW {
                iSubItem: column,
                pszText: PWSTR(there.cast()),
                cchTextMax: LENGTH as i32,
                ..Default::default()
            };
            let answer =
                WriteProcessMemory(*process, memory, (&raw const item).cast(), text_at, None)
                    .ok()
                    .and_then(|()| self.ask(LVM_GETITEMTEXTW, row, memory as isize))
                    .and_then(|_| {
                        let bytes = size_of_val(&text);
                        ReadProcessMemory(*process, there, text.as_mut_ptr().cast(), bytes, None)
                            .ok()
                    });
            let _ = VirtualFreeEx(*process, memory, 0, MEM_RELEASE);
            answer?;
        }
        Some(until_zero(&text))
    }

    /// What the window shows, also when it is behind others.
    pub fn picture(self) -> Picture {
        const RENDER_FULL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
        let mut place = RECT::default();
        unsafe { GetWindowRect(self.0, &mut place) }.unwrap();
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
            let context = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let bitmap = Owned::new(bitmap.unwrap());
            let old = SelectObject(context, (*bitmap).into());
            let printed = PrintWindow(self.0, context, RENDER_FULL_CONTENT);
            let _ = GdiFlush();
            std::ptr::copy_nonoverlapping(bits.cast(), pixels.as_mut_ptr(), pixels.len());
            SelectObject(context, old);
            let _ = DeleteDC(context);
            assert!(printed.as_bool(), "PrintWindow failed");
        }
        Picture {
            width: width as u32,
            pixels,
        }
    }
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

    fn element(&self, window: Window) -> WinResult<IUIAutomationElement> {
        unsafe { self.0.ElementFromHandle(window.0) }
    }

    /// The name that a screen reader says for this control.
    pub fn name(&self, window: Window) -> String {
        let name = self.element(window);
        let name = name.and_then(|element| unsafe { element.CurrentName() });
        String::from_utf16_lossy(&name.unwrap())
    }

    pub fn set_focus(&self, window: Window) {
        unsafe { self.element(window).unwrap().SetFocus() }.unwrap();
        wait("the focus", || {
            (window.focus() == Some(window)).then_some(())
        });
    }

    /// What this element can do. `None` when it cannot do that.
    fn pattern<T: Interface>(element: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
        unsafe { element.GetCurrentPatternAs(id) }.ok()
    }

    /// The names of all rows with the way to select them. `None` when the list changes right now.
    fn row_elements(
        &self,
        list: Window,
    ) -> Option<Vec<(String, IUIAutomationSelectionItemPattern)>> {
        let mut rows = Vec::new();
        unsafe {
            let all = self.0.CreateTrueCondition().ok()?;
            let children = self.element(list).ok()?;
            let children = children.FindAll(TreeScope_Children, &all).ok()?;
            for index in 0..children.Length().ok()? {
                let child = children.GetElement(index).ok()?;
                // Scroll bars and the header cannot be selected.
                if let Some(select) = Self::pattern(&child, UIA_SelectionItemPatternId) {
                    let name = child.CurrentName().ok()?;
                    rows.push((String::from_utf16_lossy(&name), select));
                }
            }
        }
        Some(rows)
    }

    pub fn rows(&self, list: Window) -> Option<Vec<String>> {
        let rows = self.row_elements(list)?;
        Some(rows.into_iter().map(|(name, _)| name).collect())
    }

    #[track_caller]
    pub fn select(&self, list: Window, name: &str) {
        wait(&format!("the row {name} is selected"), || {
            let rows = self.row_elements(list)?;
            let (_, row) = rows.iter().find(|(row, _)| row == name)?;
            unsafe {
                if row.CurrentIsSelected().ok()?.as_bool() {
                    return Some(());
                }
                row.Select().ok()?;
            }
            None
        });
    }

    fn find(
        &self,
        window: Window,
        property: UIA_PROPERTY_ID,
        value: &str,
        kind: UIA_CONTROLTYPE_ID,
    ) -> Option<IUIAutomationElement> {
        unsafe {
            let value = VARIANT::from(BSTR::from(value));
            let value = self.0.CreatePropertyCondition(property, &value).ok()?;
            let kind = VARIANT::from(kind.0);
            let kind = self
                .0
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &kind);
            let both = self.0.CreateAndCondition(&value, &kind.ok()?).ok()?;
            let root = self.element(window).ok()?;
            root.FindFirst(TreeScope_Descendants, &both).ok()
        }
    }

    /// Presses the button with this name, as soon as that is possible.
    #[track_caller]
    pub fn click(&self, window: Window, name: &str) {
        let button = wait(&format!("the button {name}"), || {
            let button = self.find(window, UIA_NamePropertyId, name, UIA_ButtonControlTypeId)?;
            let is_on = unsafe { button.CurrentIsEnabled() }.ok()?.as_bool();
            is_on.then_some(button)
        });
        Self::invoke(&button);
    }

    #[track_caller]
    fn invoke(button: &IUIAutomationElement) {
        let button: IUIAutomationInvokePattern =
            Self::pattern(button, UIA_InvokePatternId).expect("a button that can be pressed");
        unsafe { button.Invoke() }.unwrap();
    }

    /// Chooses the file in an open file dialog of Windows.
    #[track_caller]
    pub fn choose_file(&self, dialog: Window, file: &str) {
        wait("the name in the file dialog", || {
            let id = UIA_AutomationIdPropertyId;
            let field = self.find(dialog, id, "1148", UIA_EditControlTypeId)?;
            let field: IUIAutomationValuePattern = Self::pattern(&field, UIA_ValuePatternId)?;
            unsafe {
                // The dialog may still empty the field while it opens, so it is read back later.
                if field.CurrentValue().ok()? == file {
                    return Some(());
                }
                field.SetValue(&BSTR::from(file)).ok()?;
            }
            None
        });
        // Not by its automation id "1": the files in the dialog are numbered in the same way.
        let button = Window(unsafe { GetDlgItem(Some(dialog.0), 1) }.unwrap());
        Self::invoke(&self.element(button).unwrap());
        wait("the end of the file dialog", || {
            (!dialog.exists()).then_some(())
        });
    }
}
