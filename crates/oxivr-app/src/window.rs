//! The window: the state of the computer, the list of games, and the log.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Child;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use oxivr_core::abi::LOG_ERROR;
use oxivr_core::log::{self, write_file};
use oxivr_core::names::STALL_LIMIT;
use oxivr_library::games::State;
use oxivr_library::system;
use oxivr_library::texts::{
    Label, Language, Problem, TITLE, log_label, remove_question, state_name,
};
use windows::Win32::Foundation::{COLORREF, ERROR_CANCELLED, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontIndirectW, DRAW_TEXT_FORMAT, DT_CALCRECT,
    DT_EDITCONTROL, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DrawTextW, GetDC, GetSysColor,
    GetSysColorBrush, HBRUSH, HDC, HFONT, InvalidateRect, ReleaseDC, SelectObject, SetBkColor,
    SetTextColor,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::SystemServices::{SS_EDITCONTROL, SS_NOPREFIX};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::{
    EM_SCROLLCARET, EM_SETSEL, EMF_CENTERED, HIMAGELIST, ICC_LISTVIEW_CLASSES,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS, LVCF_SUBITEM,
    LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_IMAGE, LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW,
    LVM_DELETEITEM, LVM_EDITLABELW, LVM_GETEDITCONTROL, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW,
    LVM_INSERTITEMW, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST,
    LVM_SETITEMSTATE, LVM_SETITEMW, LVN_BEGINLABELEDITW, LVN_ENDLABELEDITW, LVN_GETEMPTYMARKUP,
    LVN_ITEMACTIVATE, LVN_ITEMCHANGED, LVN_KEYDOWN, LVNI_SELECTED, LVS_EDITLABELS,
    LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_NOCOLUMNHEADER, LVS_REPORT, LVS_SHAREIMAGELISTS,
    LVS_SHOWSELALWAYS, LVS_SINGLESEL, LVSIL_SMALL, NMHDR, NMLVDISPINFOW, NMLVEMPTYMARKUP,
    NMLVKEYDOWN, SetWindowTheme, WC_BUTTON, WC_EDIT, WC_LISTVIEW, WC_STATIC,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, SetFocus, VK_DELETE, VK_ESCAPE, VK_F2,
    VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FileOpenDialog, IFileOpenDialog,
    SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, FindWindowW,
    GWLP_USERDATA, GetClientRect, GetDlgCtrlID, GetMessageW, GetNextDlgTabItem, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW, IDI_APPLICATION, IDOK, IDYES, IsChild,
    IsDialogMessageW, IsIconic, LoadCursorW, LoadIconW, MB_ICONERROR, MB_ICONQUESTION, MB_YESNO,
    MESSAGEBOX_RESULT, MESSAGEBOX_STYLE, MINMAXINFO, MSG, MessageBoxW, MoveWindow,
    NONCLIENTMETRICSW, PostQuitMessage, RegisterClassW, SPI_GETNONCLIENTMETRICS, SW_RESTORE,
    SW_SHOWDEFAULT, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    ShowWindowAsync, TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE,
    WM_APP, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_NOTIFY, WM_SETFOCUS, WM_SETFONT, WM_SETREDRAW, WM_SIZE,
    WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{Error, HSTRING, Owned, PCWSTR, PWSTR, Result as WinResult, w};

use crate::worker::{self, Command, Row, View};

const CLASS: PCWSTR = w!("OxiVR");

/// The ids of the controls. Enter anywhere in the window means `IDOK`.
const START: i32 = IDOK.0;
const ADD: i32 = 100;
const RENAME: i32 = 101;
const REMOVE: i32 = 102;
const OPEN_LOGS: i32 = 103;
const LIST: i32 = 104;
const LOG: i32 = 105;
/// Texts, which send nothing.
const NO_ID: i32 = -1;

// Lengths at 96 DPI.
const SIZE: (i32, i32) = (760, 640);
const MINIMUM: (i32, i32) = (560, 420);
const MARGIN: i32 = 12;
const GAP: i32 = 8;
const BUTTON: (i32, i32) = (88, 28);
const PICTURE: i32 = 64;

struct Window {
    language: Language,
    frame: HWND,
    lines: [HWND; 3],
    list_label: HWND,
    list: HWND,
    start: HWND,
    add: HWND,
    rename: HWND,
    remove: HWND,
    log_label: HWND,
    log: HWND,
    open_logs: HWND,

    dpi: Cell<i32>,
    font: RefCell<Owned<HFONT>>,
    commands: Sender<Command>,
    rows: RefCell<Vec<Row>>,
    images: RefCell<Option<Owned<HIMAGELIST>>>,
    /// What came while the player edited a name.
    new_rows: RefCell<Option<Vec<Row>>>,
    new_images: RefCell<Option<Owned<HIMAGELIST>>>,
    /// The launchers that this window started and that still run, by the key of the game.
    started: RefCell<HashMap<String, Child>>,
    /// The player asked for the edit field, so the list may open it.
    may_edit: Cell<bool>,
    /// The control that gets the focus when the window becomes active again.
    focus: Cell<HWND>,
}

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
    // For the file dialog and the shell. Never undone, because the process ends with this thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(|e| format!("CoInitializeEx: {e}"))?;

    let language = system::language();
    let frame = create_frame().map_err(|e| format!("cannot open the window: {e}"))?;
    let side = scaled(PICTURE, dpi_of(frame)) as u32;
    let (commands, thread) = worker::start(frame, language, side)?;
    let window = Window::new(frame, language, commands)
        .map_err(|e| format!("cannot fill the window: {e}"))?;
    let window = Box::new(window);
    let mut message = MSG::default();
    unsafe {
        // SAFETY: `window` lives until its frame is gone.
        SetWindowLongPtrW(frame, GWLP_USERDATA, (&raw const *window) as isize);
        window.layout();
        let _ = ShowWindow(frame, SW_SHOWDEFAULT);
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if !window.takes(&message) {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    // Without the sender in it, the thread writes the last change and ends.
    drop(window);
    let _ = thread.join();
    Ok(())
}

fn show_open_window() -> bool {
    let Ok(open) = (unsafe { FindWindowW(CLASS, None) }) else {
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

/// A box with one button, or with the buttons in `style`.
pub fn message(owner: Option<HWND>, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(TITLE), style) }
}

fn create_frame() -> WinResult<HWND> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: CLASS,
            hIcon: LoadIconW(None, IDI_APPLICATION)?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as _),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let frame = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(TITLE),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            SIZE.0,
            SIZE.1,
            None,
            None,
            None,
            None,
        )?;
        // Only now it is known on which screen it is.
        let dpi = dpi_of(frame);
        let (width, height) = (scaled(SIZE.0, dpi), scaled(SIZE.1, dpi));
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        SetWindowPos(frame, None, 0, 0, width, height, flags)?;
        Ok(frame)
    }
}

unsafe extern "system" fn procedure(
    frame: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    match message {
        WM_GETMINMAXINFO => {
            let dpi = dpi_of(frame);
            // SAFETY: Windows gives this message a writable structure.
            let info = unsafe { &mut *(long.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize.x = scaled(MINIMUM.0, dpi);
            info.ptMinTrackSize.y = scaled(MINIMUM.1, dpi);
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: zero until `run` has set it. After that the window lives longer than its frame.
    let window = unsafe { (GetWindowLongPtrW(frame, GWLP_USERDATA) as *const Window).as_ref() };
    window
        .and_then(|window| window.handle(message, wide, long))
        .unwrap_or_else(|| unsafe { DefWindowProcW(frame, message, wide, long) })
}

/// Handlers run inside each other, because most calls to a control send messages back to the
/// window. So no `RefCell` stays borrowed for writing during a call to Windows.
impl Window {
    fn new(frame: HWND, language: Language, commands: Sender<Command>) -> WinResult<Self> {
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        let _ = unsafe { InitCommonControlsEx(&classes) };
        let child = |class, text: &str, style: u32, id: i32| {
            let framed = [WC_LISTVIEW, WC_EDIT].contains(&class);
            unsafe {
                CreateWindowExW(
                    if framed {
                        WS_EX_CLIENTEDGE
                    } else {
                        WINDOW_EX_STYLE(0)
                    },
                    class,
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                    0,
                    0,
                    0,
                    0,
                    Some(frame),
                    Some(HMENU(id as isize as _)),
                    None,
                    None,
                )
            }
        };
        let line = || child(WC_STATIC, "", SS_NOPREFIX.0 | SS_EDITCONTROL.0, NO_ID);
        let button = |label: Label, id| {
            let kind = if id == START {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
            let style = WS_TABSTOP.0 | kind as u32;
            child(WC_BUTTON, label.text(language), style, id)
        };
        // The order is that of the Tab key. A label belongs to the control created after it: its
        // access key goes there, and screen readers read it as the name.
        let list_style = LVS_REPORT
            | LVS_SINGLESEL
            | LVS_SHOWSELALWAYS
            | LVS_EDITLABELS
            | LVS_NOCOLUMNHEADER
            | LVS_SHAREIMAGELISTS;
        let log_style = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
        let window = Self {
            language,
            frame,
            lines: [line()?, line()?, line()?],
            list_label: child(WC_STATIC, Label::Games.text(language), 0, NO_ID)?,
            list: child(WC_LISTVIEW, "", WS_TABSTOP.0 | list_style, LIST)?,
            start: button(Label::Start, START)?,
            add: button(Label::Add, ADD)?,
            rename: button(Label::Rename, RENAME)?,
            remove: button(Label::Remove, REMOVE)?,
            log_label: child(WC_STATIC, &log_label(None, language), 0, NO_ID)?,
            log: child(WC_EDIT, "", WS_TABSTOP.0 | WS_VSCROLL.0 | log_style, LOG)?,
            open_logs: button(Label::OpenLogs, OPEN_LOGS)?,
            dpi: Cell::new(dpi_of(frame)),
            font: RefCell::new(message_font(dpi_of(frame))),
            commands,
            rows: RefCell::default(),
            images: RefCell::default(),
            new_rows: RefCell::default(),
            new_images: RefCell::default(),
            started: RefCell::default(),
            may_edit: Cell::new(false),
            focus: Cell::new(HWND::default()),
        };
        window.focus.set(window.list);

        let extended = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize;
        window.ask_list(LVM_SETEXTENDEDLISTVIEWSTYLE, extended as usize, extended);
        // Only the look of the selection.
        let _ = unsafe { SetWindowTheme(window.list, w!("Explorer"), None) };
        for (index, label) in [Label::GameColumn, Label::StateColumn].iter().enumerate() {
            let text = HSTRING::from(label.text(language));
            let column = LVCOLUMNW {
                mask: LVCF_WIDTH | LVCF_TEXT | LVCF_SUBITEM,
                pszText: PWSTR(text.as_ptr().cast_mut()),
                iSubItem: index as i32,
                ..Default::default()
            };
            window.ask_list(LVM_INSERTCOLUMNW, index, (&raw const column) as isize);
        }
        window.use_font();
        window.update_buttons();
        Ok(window)
    }

    /// `None`: Windows does what it always does.
    fn handle(&self, message: u32, wide: WPARAM, long: LPARAM) -> Option<LRESULT> {
        match message {
            WM_APP => {
                // SAFETY: only our thread sends this, and each view one time.
                self.show(*unsafe { Box::from_raw(long.0 as *mut View) });
            }
            // Only clicks. The log field sends other notices.
            WM_COMMAND if wide.0 >> 16 == 0 => self.command(low_word(wide)),
            WM_NOTIFY => return self.notified(long),
            WM_SIZE => self.layout(),
            WM_DPICHANGED => {
                self.dpi.set(low_word(wide));
                // SAFETY: Windows gives this message the new place of the window.
                let place = unsafe { *(long.0 as *const RECT) };
                let old = self.font.replace(message_font(self.dpi.get()));
                self.use_font();
                drop(old);
                let side = scaled(PICTURE, self.dpi.get());
                self.send(Command::PictureSize(side as u32));
                let _ = unsafe {
                    SetWindowPos(
                        self.frame,
                        None,
                        place.left,
                        place.top,
                        place.right - place.left,
                        place.bottom - place.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
                self.layout();
            }
            WM_ACTIVATE => {
                let focus = unsafe { GetFocus() };
                if low_word(wide) == WA_INACTIVE as i32 && self.owns(focus) {
                    self.focus.set(focus);
                }
                return None;
            }
            WM_SETFOCUS => {
                let last = self.focus.get();
                let is_usable = self.owns(last) && unsafe { IsWindowEnabled(last) }.as_bool();
                focus(if is_usable { last } else { self.list });
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let brush = unsafe {
                    let context = HDC(wide.0 as _);
                    SetBkColor(context, COLORREF(GetSysColor(COLOR_WINDOW)));
                    SetTextColor(context, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
                    GetSysColorBrush(COLOR_WINDOW)
                };
                return Some(LRESULT(brush.0 as isize));
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// The keys that Windows would not handle in our way. `true`: the message is done.
    fn takes(&self, message: &MSG) -> bool {
        if message.message == WM_KEYDOWN {
            let is = |key: u16| message.wParam.0 == usize::from(key);
            // The log field keeps Tab for itself, and closes the window on Esc.
            if message.hwnd == self.log && is(VK_TAB.0) {
                let back = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
                if let Ok(next) = unsafe { GetNextDlgTabItem(self.frame, Some(self.log), back) } {
                    focus(next);
                }
                return true;
            }
            if message.hwnd == self.log && is(VK_ESCAPE.0) {
                return true;
            }
            // Windows asks the look of the button, which it does not keep up to date when the
            // focus came in another way than by its own Tab.
            let buttons = [self.add, self.rename, self.remove, self.open_logs];
            if buttons.contains(&message.hwnd) && is(VK_RETURN.0) {
                self.command(unsafe { GetDlgCtrlID(message.hwnd) });
                return true;
            }
        }
        // The edit field in the list wants Enter and Esc.
        !self.is_editing() && unsafe { IsDialogMessageW(self.frame, message) }.as_bool()
    }

    fn command(&self, id: i32) {
        match id {
            START => self.start(),
            ADD => self.add(),
            RENAME => self.rename(),
            REMOVE => self.remove(),
            OPEN_LOGS => self.open_logs(),
            // Also Esc, which must not close the window.
            _ => {}
        }
    }

    fn notified(&self, long: LPARAM) -> Option<LRESULT> {
        // SAFETY: every notice starts with this header.
        let header = unsafe { &*(long.0 as *const NMHDR) };
        if header.hwndFrom != self.list {
            return None;
        }
        match header.code {
            LVN_ITEMCHANGED => self.update_buttons(),
            LVN_ITEMACTIVATE => self.start(),
            LVN_KEYDOWN => {
                // SAFETY: this is the structure of the notice.
                let key = unsafe { &*(long.0 as *const NMLVKEYDOWN) }.wVKey;
                if key == VK_F2.0 {
                    self.rename();
                } else if key == VK_DELETE.0 {
                    self.remove();
                }
            }
            // 1 refuses. A slow double click asks for it too.
            LVN_BEGINLABELEDITW => {
                return Some(LRESULT(isize::from(!self.may_edit.get())));
            }
            LVN_ENDLABELEDITW => {
                // SAFETY: this is the structure of the notice.
                let item = unsafe { &(*(long.0 as *const NMLVDISPINFOW)).item };
                let rows = self.rows.borrow();
                // Without a text the player has given up.
                if !item.pszText.is_null()
                    && let Some(row) = rows.get(item.iItem as usize)
                {
                    // SAFETY: the edit field gives a text with a zero at its end.
                    let name = unsafe { item.pszText.to_hstring() }.to_string_lossy();
                    self.send(Command::Rename(row.key.clone(), name));
                }
                // 0 leaves the old text. The new one comes back with the list when it is saved.
            }
            LVN_GETEMPTYMARKUP => {
                // SAFETY: this is the structure of the notice, and Windows reads what we write.
                let hint = unsafe { &mut *(long.0 as *mut NMLVEMPTYMARKUP) };
                hint.dwFlags = EMF_CENTERED;
                let text = Label::EmptyList.text(self.language);
                let text = text.encode_utf16().chain([0]);
                hint.szMarkup
                    .iter_mut()
                    .zip(text)
                    .for_each(|(to, c)| *to = c);
                return Some(LRESULT(1));
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn show(&self, view: View) {
        let mut new_lines = false;
        for (line, text) in self.lines.iter().zip(&view.lines) {
            new_lines |= set_text(*line, text);
        }
        if new_lines {
            self.layout();
        }
        let label = log_label(view.log_name.as_deref(), self.language);
        set_text(self.log_label, &label);
        if set_text(self.log, &view.log) {
            let end = unsafe { GetWindowTextLengthW(self.log) };
            send(self.log, EM_SETSEL, end as usize, end as isize);
            send(self.log, EM_SCROLLCARET, 0, 0);
        }

        if view.rows.is_some() {
            self.new_rows.replace(view.rows);
        }
        if view.images.is_some() {
            self.new_images.replace(view.images);
        }
        if !self.is_editing() {
            // Not before the field is closed, because only this call says that a game has ended.
            let ended = self.forget_ended();
            if let Some(images) = self.new_images.take() {
                self.ask_list(LVM_SETIMAGELIST, LVSIL_SMALL as usize, images.0);
                let old = self.images.replace(Some(images));
                drop(old);
            }
            match self.new_rows.take() {
                Some(rows) => self.replace_rows(rows),
                None if ended => self.show_rows(),
                None => {}
            }
        }
        for text in &view.errors {
            message(Some(self.frame), text, MB_ICONERROR);
        }
    }

    /// Shows other rows, with the same game selected and the list scrolled as before.
    fn replace_rows(&self, rows: Vec<Row>) {
        let selected = self.selected();
        let select = match selected {
            Some((index, old)) => Some(
                rows.iter()
                    .position(|row| row.key == old.key)
                    .unwrap_or(index),
            ),
            None if self.rows.borrow().is_empty() => Some(0),
            // The player has clicked beside the rows.
            None => None,
        };
        let count = rows.len();
        let old_count = self.rows.replace(rows).len();

        send(self.list, WM_SETREDRAW, 0, 0);
        for index in (count..old_count).rev() {
            self.ask_list(LVM_DELETEITEM, index, 0);
        }
        for index in old_count..count {
            let item = LVITEMW {
                iItem: index as i32,
                ..Default::default()
            };
            self.ask_list(LVM_INSERTITEMW, 0, (&raw const item) as isize);
        }
        self.show_rows();
        if let Some(index) = select.map(|index| index.min(count.saturating_sub(1))) {
            let state = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);
            let item = LVITEMW {
                state,
                stateMask: state,
                ..Default::default()
            };
            self.ask_list(LVM_SETITEMSTATE, index, (&raw const item) as isize);
        }
        send(self.list, WM_SETREDRAW, 1, 0);
        let _ = unsafe { InvalidateRect(Some(self.list), None, true) };
        // The scroll bar may have come or gone.
        self.fit_columns();
        self.update_buttons();
    }

    /// Writes all texts of the list.
    fn show_rows(&self) {
        for (index, row) in self.rows.borrow().iter().enumerate() {
            let state = match self.started.borrow().contains_key(&row.key) {
                true => Label::Started.text(self.language),
                false => row.state,
            };
            for (column, text) in [&row.name, state].into_iter().enumerate() {
                let text = HSTRING::from(text);
                let item = LVITEMW {
                    mask: match column {
                        0 => LVIF_TEXT | LVIF_IMAGE,
                        _ => LVIF_TEXT,
                    },
                    iItem: index as i32,
                    iSubItem: column as i32,
                    pszText: PWSTR(text.as_ptr().cast_mut()),
                    iImage: index as i32,
                    ..Default::default()
                };
                self.ask_list(LVM_SETITEMW, 0, (&raw const item) as isize);
            }
        }
        self.update_buttons();
    }

    fn selected(&self) -> Option<(usize, Row)> {
        let index = self.ask_list(LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        let index = usize::try_from(index).ok()?;
        Some((index, self.rows.borrow().get(index)?.clone()))
    }

    fn update_buttons(&self) {
        let row = self.selected().map(|(_, row)| row);
        let is_started = |row: &Row| self.started.borrow().contains_key(&row.key);
        let can_start = row.as_ref().is_some_and(|row| !is_started(row));
        for (button, on) in [
            (self.start, can_start),
            (self.rename, row.is_some()),
            (self.remove, row.is_some_and(|row| row.added)),
        ] {
            // A control that is off would keep the focus and drop every key.
            if !on && unsafe { GetFocus() } == button {
                focus(self.list);
            }
            let _ = unsafe { EnableWindow(button, on) };
        }
    }

    /// Is the player typing a name?
    fn is_editing(&self) -> bool {
        self.ask_list(LVM_GETEDITCONTROL, 0, 0) != 0
    }

    fn start(&self) {
        if self.forget_ended() {
            self.show_rows();
        }
        let Some((_, row)) = self.selected() else {
            return;
        };
        if self.started.borrow().contains_key(&row.key) {
            return;
        }
        let launcher = std::env::current_exe().map(|own| own.with_file_name("oxivr-launch.exe"));
        let child = launcher.and_then(|launcher| {
            std::process::Command::new(launcher)
                .args(["--game", &row.key])
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
        });
        match child {
            Ok(child) => {
                // So that the game, or a message of the launcher, comes to the front.
                if let Err(e) = unsafe { AllowSetForegroundWindow(child.id()) } {
                    write_file(LOG_ERROR, &format!("AllowSetForegroundWindow: {e}"));
                }
                self.started.borrow_mut().insert(row.key, child);
                self.show_rows();
            }
            Err(e) => {
                let problem = match e.kind() {
                    ErrorKind::NotFound => Problem::Incomplete,
                    _ => Problem::Windows,
                };
                let text = problem.text(&row.name, self.language);
                self.fail(&format!("cannot start oxivr-launch.exe: {e}"), &text);
            }
        }
    }

    /// Forgets the launchers that have ended. `true` when there was one.
    fn forget_ended(&self) -> bool {
        let mut started = self.started.borrow_mut();
        let count = started.len();
        started.retain(|_, child| matches!(child.try_wait(), Ok(None)));
        started.len() != count
    }

    fn add(&self) {
        match self.choose_program() {
            Ok(exe) => self.send(Command::Add(exe)),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => {}
            // Windows' own text, in the player's language.
            Err(e) => self.fail(&format!("the file dialog failed: {e}"), &e.message()),
        }
    }

    fn choose_program(&self) -> WinResult<PathBuf> {
        let name = HSTRING::from(Label::Programs.text(self.language));
        let types = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: w!("*.exe"),
        }];
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR;
            dialog.SetOptions(dialog.GetOptions()? | options)?;
            dialog.SetFileTypes(&types)?;
            dialog.SetTitle(&HSTRING::from(Label::ChooseGame.text(self.language)))?;
            dialog.Show(Some(self.frame))?;
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let exe = PathBuf::from(OsString::from_wide(path.as_wide()));
            CoTaskMemFree(Some(path.0.cast()));
            Ok(exe)
        }
    }

    fn rename(&self) {
        if let Some((index, _)) = self.selected() {
            // The list opens the field only when it has the focus.
            focus(self.list);
            self.may_edit.set(true);
            self.ask_list(LVM_EDITLABELW, index, 0);
            self.may_edit.set(false);
        }
    }

    fn remove(&self) {
        let Some((_, row)) = self.selected().filter(|(_, row)| row.added) else {
            return;
        };
        let question = remove_question(&row.name, self.language);
        if message(Some(self.frame), &question, MB_YESNO | MB_ICONQUESTION) == IDYES {
            self.send(Command::Remove(row.key));
        }
    }

    fn open_logs(&self) {
        let folder = log::folder().unwrap_or_default();
        // Before the first log there is none. If this fails, the next call says so.
        let _ = std::fs::create_dir_all(&folder);
        let result = unsafe {
            let file = HSTRING::from(folder.as_path());
            ShellExecuteW(
                Some(self.frame),
                w!("open"),
                &file,
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        // Up to 32 it is an error number.
        let code = result.0 as usize;
        if code <= 32 {
            let text = Label::LogsNotOpened.text(self.language);
            self.fail(
                &format!("cannot open {}: error {code}", folder.display()),
                text,
            );
        }
    }

    /// Logs the reason and shows the text for the player.
    fn fail(&self, reason: &str, text: &str) {
        write_file(LOG_ERROR, reason);
        let text = crate::with_log(text, self.language);
        message(Some(self.frame), &text, MB_ICONERROR);
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            write_file(LOG_ERROR, "the thread with the list of games has ended");
        }
    }

    fn ask_list(&self, message: u32, wide: usize, long: isize) -> isize {
        send(self.list, message, wide, long)
    }

    fn owns(&self, control: HWND) -> bool {
        !control.is_invalid() && unsafe { IsChild(self.frame, control) }.as_bool()
    }

    fn use_font(&self) {
        let font = self.font.borrow().0 as usize;
        for control in self.lines.into_iter().chain([
            self.list_label,
            self.list,
            self.start,
            self.add,
            self.rename,
            self.remove,
            self.log_label,
            self.log,
            self.open_logs,
        ]) {
            send(control, WM_SETFONT, font, 1);
        }
    }

    fn layout(&self) {
        let mut area = RECT::default();
        if unsafe { GetClientRect(self.frame, &mut area) }.is_err() || area.right == 0 {
            // Minimised.
            return;
        }
        let scale = |length| scaled(length, self.dpi.get());
        let (margin, gap, small_gap) = (scale(MARGIN), scale(GAP), scale(4));
        let width = area.right - 2 * margin;
        let place = |control, x, y, width, height| {
            let _ = unsafe { MoveWindow(control, x, y, width, height, true) };
        };
        let line_height = self.measure("X", width, DT_SINGLELINE).1;
        let button_height = scale(BUTTON.1).max(line_height + scale(10));
        let button_width = |button| {
            let text = text_of(button);
            (self.measure(&text, width, DT_SINGLELINE).0 + scale(24)).max(scale(BUTTON.0))
        };

        // From the top.
        let mut top = margin;
        for line in self.lines {
            let format = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
            let height = self.measure(&text_of(line), width, format).1;
            let height = height.max(line_height);
            place(line, margin, top, width, height);
            top += height + small_gap;
        }
        top += gap - small_gap;
        place(self.list_label, margin, top, width, line_height);
        top += line_height + small_gap;

        // From the bottom.
        let mut bottom = area.bottom - margin - button_height;
        let open_width = button_width(self.open_logs);
        place(self.open_logs, margin, bottom, open_width, button_height);
        bottom -= gap;
        // The list and the log share what the fixed heights leave.
        let free = bottom - top - 2 * gap - button_height - line_height - small_gap;
        let log_height = (area.bottom / 4).min(free / 2).max(0);
        bottom -= log_height;
        place(self.log, margin, bottom, width, log_height);
        bottom -= line_height + small_gap;
        place(self.log_label, margin, bottom, width, line_height);
        bottom -= gap + button_height;
        let mut left = margin;
        for button in [self.start, self.add, self.rename, self.remove] {
            let width = button_width(button);
            place(button, left, bottom, width, button_height);
            left += width + gap;
        }
        place(self.list, margin, top, width, (bottom - gap - top).max(0));
        self.fit_columns();
    }

    /// The states get the width that the longest of them needs, the names get the rest.
    fn fit_columns(&self) {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.list, &mut area) };
        let states = [
            State::Ready,
            State::Away,
            State::Updating,
            State::FileMissing,
            State::Not64Bit,
        ]
        .map(|state| state_name(&state, self.language));
        let state = states
            .into_iter()
            .chain([Label::Started.text(self.language)])
            .map(|text| self.measure(text, i32::MAX, DT_SINGLELINE).0)
            .max()
            .unwrap_or_default()
            + scaled(24, self.dpi.get());
        self.ask_list(LVM_SETCOLUMNWIDTH, 1, state as isize);
        let name = (area.right - state).max(0);
        self.ask_list(LVM_SETCOLUMNWIDTH, 0, name as isize);
    }

    /// Width and height of the text.
    fn measure(&self, text: &str, width: i32, format: DRAW_TEXT_FORMAT) -> (i32, i32) {
        if text.is_empty() {
            // The pointer of an empty slice points to nothing, and `DrawTextW` reads there.
            return (0, 0);
        }
        let mut text: Vec<u16> = text.encode_utf16().collect();
        let mut area = RECT {
            right: width,
            ..Default::default()
        };
        unsafe {
            let context = GetDC(Some(self.frame));
            let old = SelectObject(context, (**self.font.borrow()).into());
            DrawTextW(context, &mut text, &mut area, format | DT_CALCRECT);
            SelectObject(context, old);
            ReleaseDC(Some(self.frame), context);
        }
        (area.right, area.bottom)
    }
}

/// The font that Windows uses in message boxes.
fn message_font(dpi: i32) -> Owned<HFONT> {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: the new font belongs only to us.
    unsafe {
        let size = metrics.cbSize;
        let result = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            size,
            Some((&raw mut metrics).cast()),
            0,
            dpi as u32,
        );
        if let Err(e) = result {
            write_file(LOG_ERROR, &format!("cannot read the font of Windows: {e}"));
        }
        Owned::new(CreateFontIndirectW(&metrics.lfMessageFont))
    }
}

fn dpi_of(window: HWND) -> i32 {
    unsafe { GetDpiForWindow(window) as i32 }
}

fn scaled(length: i32, dpi: i32) -> i32 {
    length * dpi / 96
}

fn send(control: HWND, message: u32, wide: usize, long: isize) -> isize {
    unsafe { SendMessageW(control, message, Some(WPARAM(wide)), Some(LPARAM(long))) }.0
}

fn focus(control: HWND) {
    // It fails only for a control that has just gone.
    let _ = unsafe { SetFocus(Some(control)) };
}

fn text_of(control: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(control) };
    let mut text = vec![0; length as usize + 1];
    let length = unsafe { GetWindowTextW(control, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

/// Sets the text only when it is another one, because a new text flickers and moves the caret.
fn set_text(control: HWND, text: &str) -> bool {
    let is_new = text_of(control) != text;
    if is_new && let Err(e) = unsafe { SetWindowTextW(control, &HSTRING::from(text)) } {
        write_file(LOG_ERROR, &format!("SetWindowTextW: {e}"));
    }
    is_new
}

fn low_word(value: WPARAM) -> i32 {
    (value.0 & 0xffff) as i32
}
