//! Start, end, errors and log messages.
#![cfg(windows)]

use std::ffi::c_char;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use oxivr_core::abi::*;

use crate::debug;
use crate::guard::{self, OvrError, guard, guard_result};
use crate::log;
use crate::session::{Runtime, not_initialized, requested_minor, runtime};
use crate::xr::{Xr, instance_lost, now};

/// The version of Meta's runtime that we stand for.
const NEWEST_MINOR: u32 = 210;
const VERSION: &std::ffi::CStr = c"1.210.0";
/// A game may trace in every frame, because the original writes these texts to no file.
const MAX_TRACE_LINES: u32 = 1000;
/// Between two questions of `ovr_Detect`, because OpenXR has no event for a new headset.
const DETECT_PAUSE: Duration = Duration::from_millis(100);

const _: FnInitialize = ovr_Initialize;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_Initialize(params: *const InitParams) -> OvrResult {
    guard_result(|| {
        guard::log_panics();
        crate::changed!(
            "OxiVR",
            "{}, ovr_GetTimeInSeconds is {}",
            env!("CARGO_PKG_VERSION"),
            now()
        );
        let mut runtime = runtime();
        // SAFETY: see the contract in `exports`.
        let params = unsafe { params.as_ref() };
        if runtime.is_some() {
            return initialize_again(params);
        }
        guard::forget_lines();
        // Before the parameters are checked, so that the callback hears of every failure.
        if let Some(params) = params
            && let Some(callback) = params.log_callback
        {
            log::start_callback(callback, params.user_data);
        }
        match initialize(params) {
            Ok(new) => {
                *runtime = Some(new);
                guard::initialized();
                log::write(LOG_INFO, "ovr_Initialize success");
                Ok(SUCCESS)
            }
            Err(error) => {
                guard::not_initialized(Some(error.clone()));
                end_callback(runtime);
                Err(error)
            }
        }
    })
}

/// Flags, limit and callback of a second start do not count.
fn initialize_again(params: Option<&InitParams>) -> guard::Result<OvrResult> {
    if params.is_none_or(|params| params.requested_minor == requested_minor()) {
        return Ok(SUCCESS);
    }
    Err(OvrError::new(
        ERROR_REINITIALIZATION,
        "ovr_Initialize: already initialised with another version",
    ))
}

fn initialize(params: Option<&InitParams>) -> guard::Result<Runtime> {
    let params = params
        .filter(|params| params.flags & INIT_REQUEST_VERSION != 0)
        .ok_or_else(|| OvrError::new(ERROR_LIB_VERSION, "ovr_Initialize: no version requested"))?;
    let minor = params.requested_minor;
    if minor > NEWEST_MINOR {
        return Err(OvrError::new(
            ERROR_LIB_VERSION,
            format!("ovr_Initialize: the game wants version 1.{minor}, this is 1.{NEWEST_MINOR}"),
        ));
    }
    log::write(
        LOG_INFO,
        &format!("ovr_Initialize: SDK 1.{minor}, flags {:#x}", params.flags),
    );
    Runtime::start(minor, params.flags)
}

/// Returns when the log callback has got its last line. It may itself wait for `RUNTIME`, so that
/// lock is released first.
fn end_callback(runtime: MutexGuard<'static, Option<Runtime>>) {
    let callback = log::take_callback();
    drop(runtime);
    if let Some(callback) = callback {
        callback.finish();
    }
}

const _: FnShutdown = ovr_Shutdown;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_Shutdown() {
    guard((), || {
        let mut slot = runtime();
        if let Some(runtime) = slot.take() {
            runtime.stop();
            guard::not_initialized(None);
            log::write(LOG_INFO, "ovr_Shutdown");
            end_callback(slot);
        }
        Ok(())
    });
    // Behind `guard`, so the summary has this call too.
    debug::finish();
}

const _: FnGetVersionString = ovr_GetVersionString;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetVersionString() -> *const c_char {
    VERSION.as_ptr()
}

const _: FnGetLastErrorInfo = ovr_GetLastErrorInfo;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetLastErrorInfo(info: *mut ErrorInfo) {
    // Outside of `guard`, because it must also answer after a panic. It cannot panic itself.
    if !info.is_null() {
        unsafe { info.write(guard::last_error()) };
    }
}

const _: FnTraceMessage = ovr_TraceMessage;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_TraceMessage(level: i32, message: *const c_char) -> i32 {
    guard(-1, || {
        // SAFETY: see the contract in `exports`.
        let Some(text) = (unsafe { guard::short_text(message) }) else {
            return Ok(-1);
        };
        let level = match level {
            LOG_DEBUG | LOG_ERROR => level,
            _ => LOG_INFO,
        };
        // Only to the file: the original does not give these texts to the log callback either.
        static LINES: AtomicU32 = AtomicU32::new(0);
        match LINES.fetch_add(1, Ordering::Relaxed) {
            0..MAX_TRACE_LINES => {
                log::write_file(level, &format!("game: {}", String::from_utf8_lossy(text)));
            }
            MAX_TRACE_LINES => {
                log::write_file(LOG_INFO, "more trace messages of the game are left out")
            }
            _ => {}
        }
        Ok(text.len() as i32)
    })
}

const _: FnIdentifyClient = ovr_IdentifyClient;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_IdentifyClient(identity: *const c_char) -> OvrResult {
    guard_result(|| {
        if debug::is_on()
            // SAFETY: see the contract in `exports`.
            && let Some(text) = unsafe { guard::short_text(identity) }
        {
            // Not with `{:?}`, which doubles the backslashes of a path.
            let text = String::from_utf8_lossy(text).replace(['\r', '\n'], " ");
            debug::changed("ovr_IdentifyClient", text);
        }
        Ok(SUCCESS)
    })
}

const _: FnReportClientInfo = ovr_ReportClientInfo;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReportClientInfo(
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
) -> OvrResult {
    guard_result(|| Ok(SUCCESS))
}

const _: FnReportCompilerInfo = ovr_ReportCompilerInfo;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReportCompilerInfo(_: u32) -> OvrResult {
    guard_result(|| Ok(SUCCESS))
}

const _: FnDetect = ovr_Detect;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_Detect(timeout_ms: i32) -> DetectResult {
    let answer = guard(DetectResult::default(), || {
        let start = Instant::now();
        // A negative number has no limit.
        let limit = u64::try_from(timeout_ms).ok().map(Duration::from_millis);
        loop {
            let result = detect()?;
            let left = limit.map(|limit| limit.saturating_sub(start.elapsed()));
            // A runtime that is gone does not come back within this instance.
            let is_final = result.hmd_connected != 0 || result.service_running == 0;
            if is_final || left == Some(Duration::ZERO) {
                return Ok(result);
            }
            thread::sleep(left.map_or(DETECT_PAUSE, |left| left.min(DETECT_PAUSE)));
        }
    });
    // Behind `guard`, because an error is an ordinary answer here.
    crate::changed!("ovr_Detect", "limit {timeout_ms} ms, {answer:?}");
    answer
}

/// Asks OpenXR once whether there is a headset. An error means that no runtime answers.
fn detect() -> guard::Result<DetectResult> {
    let ask = |xr: &Xr| {
        // First, because it may find out that the runtime is gone.
        let headset = xr.has_headset();
        DetectResult {
            service_running: (!instance_lost()).into(),
            hmd_connected: headset.into(),
        }
    };
    // Held for the whole question: the OpenXR loader allows one instance at a time.
    let runtime = runtime();
    if let Some(runtime) = &*runtime {
        return Ok(ask(&runtime.xr));
    }
    let xr = Xr::create()?;
    let result = ask(&xr);
    xr.destroy();
    Ok(result)
}

const _: FnCreate = ovr_Create;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_Create(session: *mut Session, luid: *mut GraphicsLuid) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let (session, luid) = unsafe { (session.as_mut(), luid.as_mut()) };
        let luid = luid.map(|luid| {
            *luid = GraphicsLuid::default();
            luid
        });
        let session = session.ok_or_else(|| {
            OvrError::new(ERROR_INVALID_PARAMETER, "ovr_Create: the output is NULL")
        })?;
        *session = std::ptr::null_mut();

        let mut runtime = runtime();
        let new = runtime
            .as_mut()
            .ok_or_else(not_initialized)?
            .create_session()?;
        if let Some(luid) = luid {
            *luid = new.graphics_luid();
        }
        *session = Arc::as_ptr(&new).cast_mut().cast();
        Ok(SUCCESS)
    })
}

const _: FnDestroy = ovr_Destroy;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_Destroy(session: Session) {
    guard((), || {
        let runtime = runtime();
        runtime
            .as_ref()
            .ok_or_else(not_initialized)?
            .destroy_session(session)
    })
}
