//! Keeps mistakes of the game and our own panics inside a call, and remembers the last error.

use std::any::type_name_of_val;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, OnceLock, PoisonError};

use oxivr_core::abi::{ERROR_RUNTIME_EXCEPTION, ErrorInfo, LOG_ERROR, OvrResult, SUCCESS};

use crate::{debug, log};

/// `ovr_TraceMessage` accepts only shorter texts.
const MAX_TEXT: usize = 1024;

/// An error for the game. `new` also makes it the last error of this thread.
#[derive(Clone, Debug)]
pub struct OvrError {
    pub code: OvrResult,
    pub text: Cow<'static, str>,
}

pub type Result<T> = std::result::Result<T, OvrError>;

thread_local! {
    static LAST: RefCell<Option<OvrError>> = const { RefCell::new(None) };
}

/// One answer for all threads while the library is not initialised; `None` once it is.
static INIT_ERROR: Mutex<Option<OvrError>> = Mutex::new(Some(NO_ERROR));

/// The text of the first panic. Nothing clears it.
static FATAL: OnceLock<String> = OnceLock::new();

const NO_ERROR: OvrError = OvrError {
    code: SUCCESS,
    text: Cow::Borrowed(""),
};

impl OvrError {
    pub fn new(code: OvrResult, text: impl Into<Cow<'static, str>>) -> Self {
        let error = Self {
            code,
            text: text.into(),
        };
        log_once(LOG_ERROR, format!("{} (result {})", error.text, code));
        // `try_with`, because a game may call us from a thread that is already ending.
        let _ = LAST.try_with(|last| last.replace(Some(error.clone())));
        error
    }

    fn info(&self) -> ErrorInfo {
        let text = match &*self.text {
            "" => "<unknown>",
            text => text,
        };
        let mut info = ErrorInfo {
            result: self.code,
            ..Default::default()
        };
        // One byte stays zero.
        let length = text.floor_char_boundary(info.text.len() - 1);
        info.text[..length].copy_from_slice(&text.as_bytes()[..length]);
        info
    }
}

/// What `log_once` has written.
static LOGGED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Something can repeat in every frame, so each line is logged only one time per start.
pub fn log_once(level: i32, line: String) {
    let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    if logged.len() < 1000 && logged.insert(line.clone()) {
        log::write(level, &line);
    }
}

/// The number of different lines with this text since the last `forget_lines`.
#[cfg(test)]
pub fn logged(text: &str) -> usize {
    let logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    logged.iter().filter(|line| line.contains(text)).count()
}

/// Runs the body of an export. Gives `default` when the body fails, and always after a panic in
/// any export of this process. The debug mode measures it under the name of the export.
pub fn guard<T>(default: T, body: impl FnOnce() -> Result<T>) -> T {
    debug::game_call(type_name_of_val(&body), |_| None, || protect(default, body))
}

fn protect<T>(default: T, body: impl FnOnce() -> Result<T>) -> T {
    if FATAL.get().is_some() {
        return default;
    }
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(result) => result.unwrap_or(default),
        Err(panic) => {
            let text = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic");
            let text = FATAL.get_or_init(|| format!("internal error: {text}"));
            log::write(LOG_ERROR, text);
            default
        }
    }
}

/// `guard` for exports that return an `ovrResult`.
pub fn guard_result(body: impl FnOnce() -> Result<OvrResult>) -> OvrResult {
    debug::game_call(
        type_name_of_val(&body),
        |code| Some(*code),
        || {
            protect(ERROR_RUNTIME_EXCEPTION, || {
                Ok(body().unwrap_or_else(|error| error.code))
            })
        },
    )
}

/// Writes the place of every panic to the log.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| log::write(LOG_ERROR, &info.to_string())));
}

/// `ovr_Initialize` succeeded.
pub fn initialized() {
    set_init_error(None);
}

/// `ovr_Initialize` failed, or with `None`: `ovr_Shutdown` was called.
pub fn not_initialized(error: Option<OvrError>) {
    // As in the original, the answer after a good start names that start.
    set_init_error(Some(error.unwrap_or(OvrError {
        code: SUCCESS,
        text: Cow::Borrowed("ovr_Initialize"),
    })));
    forget_lines();
}

/// Lets `log_once` write every line again. Each start has its own callback, and it must hear of a
/// failure that an earlier start or `ovr_Detect` had too.
pub fn forget_lines() {
    LOGGED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

fn set_init_error(error: Option<OvrError>) {
    *INIT_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = error;
}

/// The answer of `ovr_GetLastErrorInfo`.
pub fn last_error() -> ErrorInfo {
    if let Some(text) = FATAL.get() {
        let error = OvrError {
            code: ERROR_RUNTIME_EXCEPTION,
            text: Cow::Borrowed(text),
        };
        return error.info();
    }
    let init_error = INIT_ERROR
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    init_error
        .or_else(|| LAST.try_with(|last| last.borrow().clone()).ok().flatten())
        .unwrap_or(NO_ERROR)
        .info()
}

/// The text without its zero byte, or `None` for NULL and for 1024 bytes and more. Reads at most
/// 1024 bytes.
///
/// # Safety
///
/// `text` is NULL or readable up to its zero byte.
pub unsafe fn short_text<'a>(text: *const c_char) -> Option<&'a [u8]> {
    if text.is_null() {
        return None;
    }
    // SAFETY: no byte behind the zero byte is read.
    let length = (0..MAX_TEXT).find(|&i| unsafe { *text.add(i) } == 0)?;
    // SAFETY: the zero byte is at `length`.
    let bytes = unsafe { std::slice::from_raw_parts(text.cast(), length + 1) };
    CStr::from_bytes_with_nul(bytes).ok().map(CStr::to_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxivr_core::abi::{ERROR_INVALID_PARAMETER, ERROR_INVALID_SESSION, ERROR_LIB_VERSION};
    use std::thread;

    fn last() -> (OvrResult, String) {
        let info = last_error();
        let text = CStr::from_bytes_until_nul(&info.text).unwrap();
        (info.result, text.to_str().unwrap().to_owned())
    }

    /// One test, because the errors belong to the process and a panic is for good.
    #[test]
    fn errors_of_a_whole_run() {
        assert_eq!(last(), (SUCCESS, "<unknown>".into()));
        // The same failure again: each start writes its line.
        for _ in 0..2 {
            assert_eq!(logged("wrong version"), 0);
            let error = OvrError::new(ERROR_LIB_VERSION, "wrong version");
            assert_eq!(logged("wrong version"), 1);
            not_initialized(Some(error));
        }
        thread::spawn(|| assert_eq!(last(), (ERROR_LIB_VERSION, "wrong version".into())))
            .join()
            .unwrap();

        initialized();
        thread::spawn(|| assert_eq!(last(), (SUCCESS, "<unknown>".into())))
            .join()
            .unwrap();
        let failed = guard_result(|| Err(OvrError::new(ERROR_INVALID_SESSION, "bad session")));
        assert_eq!(failed, ERROR_INVALID_SESSION);
        assert_eq!(guard_result(|| Ok(SUCCESS)), SUCCESS);
        // The answer passes the measurement unchanged.
        let measured = || Ok(debug::outside("x", |_| 0, || 7));
        assert_eq!(guard_result(measured), 7);
        assert_eq!(guard(0, measured), 7);
        assert_eq!(last(), (ERROR_INVALID_SESSION, "bad session".into()));
        thread::spawn(|| {
            OvrError::new(ERROR_INVALID_PARAMETER, "other thread");
        })
        .join()
        .unwrap();
        assert_eq!(last().0, ERROR_INVALID_SESSION);

        // A cut never splits a character.
        OvrError::new(ERROR_INVALID_SESSION, "ż".repeat(400));
        assert_eq!(last().1, "ż".repeat(255));

        not_initialized(None);
        assert_eq!(logged("bad session"), 0);
        assert_eq!(last(), (SUCCESS, "ovr_Initialize".into()));
        initialized();

        assert_eq!(guard(7, || panic!("boom")), 7);
        assert_eq!(guard(7, || Ok(1)), 7);
        assert_eq!(guard_result(|| Ok(SUCCESS)), ERROR_RUNTIME_EXCEPTION);
        assert_eq!(
            last(),
            (ERROR_RUNTIME_EXCEPTION, "internal error: boom".into())
        );
    }

    #[test]
    fn short_text_stops_at_the_limit() {
        let read = |text: &[u8]| unsafe { short_text(text.as_ptr().cast()) }.map(<[u8]>::len);
        assert_eq!(unsafe { short_text(std::ptr::null()) }, None);
        assert_eq!(read(b"\0"), Some(0));
        let mut longest = vec![b'a'; 1023];
        longest.push(0);
        assert_eq!(read(&longest), Some(1023));
        // No zero byte at all: the byte behind the limit is never read.
        assert_eq!(read(&[b'a'; 1024]), None);
    }
}
