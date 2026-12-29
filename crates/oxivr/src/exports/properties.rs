//! The named properties.
#![cfg(windows)]

use std::ffi::{CStr, c_char};
use std::fmt::Debug;
use std::slice;
use std::sync::{Mutex, MutexGuard};

use oxivr_core::abi::*;
use oxivr_core::properties::{Answer, Facts, Properties};

use crate::guard::{OvrError, Result, guard, short_text};
use crate::session::lookup;

static PROPERTIES: Mutex<Properties> = Mutex::new(Properties::new());

fn properties() -> MutexGuard<'static, Properties> {
    PROPERTIES.lock().unwrap()
}

fn invalid_parameter(text: impl Into<String>) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text.into())
}

fn unknown(name: &str) -> OvrError {
    invalid_parameter(format!("no property of this kind has the name {name:?}"))
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn read_name<'a>(name: *const c_char) -> Result<&'a str> {
    // SAFETY: the caller vouches for it.
    unsafe { short_text(name) }
        .and_then(|name| str::from_utf8(name).ok())
        .ok_or_else(|| invalid_parameter("the name of a property is NULL, too long or not text"))
}

/// `None` is the game's default.
///
/// # Safety
///
/// See the contract in `exports`.
unsafe fn get<T: Debug>(
    name: *const c_char,
    read: impl FnOnce(&str) -> Answer<T>,
) -> Result<Option<T>> {
    // Like the original, without an error.
    if name.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller vouches for it.
    let name = unsafe { read_name(name) }?;
    let value = match read(name) {
        Answer::Value(value) => Some(value),
        Answer::Default => None,
        Answer::Unknown => return Err(unknown(name)),
    };
    crate::changed!(format!("property {name} read"), "{value:?}");
    Ok(value)
}

/// `value` is only for the debug mode.
///
/// # Safety
///
/// See the contract in `exports`.
unsafe fn set(
    name: *const c_char,
    value: &dyn Debug,
    write: impl FnOnce(&mut Properties, &str) -> bool,
) -> Result<Bool> {
    // SAFETY: the caller vouches for it.
    let name = unsafe { read_name(name) }?;
    // A statement of its own, so its lock ends before the next one.
    let accepted = write(&mut properties(), name);
    crate::changed!(
        format!("property {name} written"),
        "{value:?}, accepted {accepted}"
    );
    if accepted { Ok(1) } else { Err(unknown(name)) }
}

fn facts(session: Session) -> Option<Facts> {
    let session = lookup(session)?;
    let [left, right] = session.eye_poses().map(|eye| eye.position);
    let [x, y, z] = [right.x - left.x, right.y - left.y, right.z - left.z];
    Some(Facts {
        period: session.info.period,
        lens_separation: (x * x + y * y + z * z).sqrt(),
    })
}

fn float(session: Session, name: &str) -> Answer<f32> {
    let answer = properties().get_float(name, None);
    if answer != Answer::Default {
        return answer;
    }
    // Only now, because it asks OpenXR. The lock is not held meanwhile.
    let facts = facts(session);
    properties().get_float(name, facts)
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn get_floats(name: *const c_char, output: *mut f32, capacity: u32) -> Result<u32> {
    if output.is_null() {
        return Err(invalid_parameter("ovr_GetFloatArray: the output is NULL"));
    }
    // SAFETY: the caller vouches for the name.
    let count = unsafe {
        get(name, |name| match properties().get_floats(name) {
            Answer::Value(values) => {
                let count = values.len().min(capacity as usize);
                // SAFETY: the output has room for `capacity` numbers.
                output.copy_from_nonoverlapping(values.as_ptr(), count);
                Answer::Value(count as u32)
            }
            Answer::Default => Answer::Default,
            Answer::Unknown => Answer::Unknown,
        })
    }?;
    Ok(count.unwrap_or(0))
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn set_floats(name: *const c_char, values: *const f32, count: u32) -> Result<Bool> {
    if values.is_null() {
        return Err(invalid_parameter("ovr_SetFloatArray: the input is NULL"));
    }
    // SAFETY: the caller vouches for both.
    unsafe {
        let values = slice::from_raw_parts(values, count as usize);
        set(name, &values, |properties, name| {
            properties.set_floats(name, values)
        })
    }
}

const _: FnGetBool = ovr_GetBool;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetBool(_: Session, name: *const c_char, default: Bool) -> Bool {
    guard(default, || {
        // SAFETY: see the contract in `exports`.
        let value = unsafe { get(name, |name| properties().get_bool(name)) }?;
        Ok(value.map_or(default, Bool::from))
    })
}

const _: FnSetBool = ovr_SetBool;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetBool(_: Session, name: *const c_char, value: Bool) -> Bool {
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe {
        set(name, &(value != 0), |properties, name| {
            properties.set_bool(name, value != 0)
        })
    })
}

const _: FnGetInt = ovr_GetInt;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetInt(_: Session, name: *const c_char, default: i32) -> i32 {
    guard(default, || {
        // SAFETY: see the contract in `exports`.
        let value = unsafe { get(name, |name| properties().get_int(name)) }?;
        Ok(value.unwrap_or(default))
    })
}

const _: FnSetInt = ovr_SetInt;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetInt(_: Session, name: *const c_char, value: i32) -> Bool {
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe {
        set(name, &value, |properties, name| {
            properties.set_int(name, value)
        })
    })
}

const _: FnGetFloat = ovr_GetFloat;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetFloat(session: Session, name: *const c_char, default: f32) -> f32 {
    guard(default, || {
        // SAFETY: see the contract in `exports`.
        let value = unsafe { get(name, |name| float(session, name)) }?;
        Ok(value.unwrap_or(default))
    })
}

const _: FnSetFloat = ovr_SetFloat;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetFloat(_: Session, name: *const c_char, value: f32) -> Bool {
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe {
        set(name, &value, |properties, name| {
            properties.set_float(name, value)
        })
    })
}

const _: FnGetFloatArray = ovr_GetFloatArray;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetFloatArray(
    _: Session,
    name: *const c_char,
    values: *mut f32,
    capacity: u32,
) -> u32 {
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe { get_floats(name, values, capacity) })
}

const _: FnSetFloatArray = ovr_SetFloatArray;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetFloatArray(
    _: Session,
    name: *const c_char,
    values: *const f32,
    count: u32,
) -> Bool {
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe { set_floats(name, values, count) })
}

const _: FnGetString = ovr_GetString;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetString(
    _: Session,
    name: *const c_char,
    default: *const c_char,
) -> *const c_char {
    guard(default, || {
        // SAFETY: see the contract in `exports`.
        let value = unsafe { get(name, |name| properties().get_text(name)) }?;
        Ok(value.map_or(default, CStr::as_ptr))
    })
}

const _: FnSetString = ovr_SetString;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetString(
    _: Session,
    name: *const c_char,
    _value: *const c_char,
) -> Bool {
    // No text is writable. The debug mode does not show it, because it could hold a path.
    // SAFETY: see the contract in `exports`.
    guard(0, || unsafe { set(name, &"a text", |_, _| false) })
}

// Not through the exports: the panic test of `guard` stops all of them in this process.
#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    const BAD: Option<OvrResult> = Some(ERROR_INVALID_PARAMETER);

    fn code<T>(result: Result<T>) -> Option<OvrResult> {
        result.err().map(|error| error.code)
    }

    fn get_float(name: &CStr) -> Result<Option<f32>> {
        // SAFETY: the name is a text.
        unsafe { get(name.as_ptr(), |name| float(ptr::null_mut(), name)) }
    }

    #[test]
    fn floats_without_a_session() {
        assert_eq!(
            get_float(c"AdaptiveGpuPerformanceScale").unwrap(),
            Some(1.0)
        );
        assert_eq!(get_float(c"LensSeparation").unwrap(), None);
        assert_eq!(get_float(c"PixelPersistence").unwrap(), None);
        assert_eq!(code(get_float(c"PerfHudMode")), BAD);
    }

    #[test]
    fn a_written_value_stays() {
        let name = c"PerfHudMode".as_ptr();
        // SAFETY: the name is a text.
        unsafe {
            assert_eq!(set(name, &1, |p, name| p.set_int(name, 1)).unwrap(), 1);
            let read = get(name, |name| properties().get_int(name));
            assert_eq!(read.unwrap(), Some(1));
        }
    }

    #[test]
    fn bad_names() {
        let long = [b'a'; 1024];
        // SAFETY: no name is read beyond 1024 bytes, and NULL is allowed.
        unsafe {
            let int = |name| get(name, |name| properties().get_int(name));
            assert_eq!(int(ptr::null()).unwrap(), None);
            for name in [c"Nothing".as_ptr(), c"\xFF".as_ptr(), long.as_ptr().cast()] {
                assert_eq!(code(int(name)), BAD);
            }
            for name in [ptr::null(), c"Nothing".as_ptr(), c"EyeReliefDial".as_ptr()] {
                assert_eq!(code(set(name, &1, |p, name| p.set_int(name, 1))), BAD);
            }
        }
    }

    #[test]
    fn float_arrays() {
        let name = c"DebugHudStereoGuideSize2f".as_ptr();
        let mut out = [7.0; 4];
        let output = out.as_mut_ptr();
        // SAFETY: every pointer is NULL or has room for its count.
        unsafe {
            let new = [1.0, 2.0, 3.0];
            assert_eq!(set_floats(name, new.as_ptr(), 3).unwrap(), 1);
            assert_eq!(code(set_floats(name, ptr::null(), 2)), BAD);
            assert_eq!(get_floats(name, output, 0).unwrap(), 0);
            assert_eq!(get_floats(name, output, 1).unwrap(), 1);
            assert_eq!(output.cast::<[f32; 4]>().read(), [1.0, 7.0, 7.0, 7.0]);
            assert_eq!(get_floats(name, output, 4).unwrap(), 2);
            assert_eq!(output.cast::<[f32; 4]>().read(), [1.0, 2.0, 7.0, 7.0]);
            assert_eq!(get_floats(c"ScreenSize".as_ptr(), output, 4).unwrap(), 0);
            assert_eq!(get_floats(ptr::null(), output, 4).unwrap(), 0);
            assert_eq!(code(get_floats(c"IPD".as_ptr(), output, 4)), BAD);
            assert_eq!(code(get_floats(name, ptr::null_mut(), 4)), BAD);
        }
    }
}
