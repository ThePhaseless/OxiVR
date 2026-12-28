//! A stand-in for SteamVR's `openvr_api.dll`. It is a test tool only and never part of a package.
//!
//! It adds one line per call to the file that the variable `OXIVR_TEST_OPENVR` names. The parts of
//! a line are separated by tabs: the name of the function, its arguments, and at the end
//! `STEAMVR_APPKEY=` with the value that this variable has in the calling process, or with nothing
//! when it is not set.
//!
//! The file beside it with the ending `.mode` chooses how SteamVR behaves. Each call reads it anew,
//! so a test can change it while a program runs. Without the file, or with an empty one, all calls
//! work.
//!
//! - `off`: SteamVR does not run. Only a connection of the type Utility works.
//! - `deaf`: no connection works.
//! - `late`: SteamVR is just starting. The first two tries to connect fail, counted over all
//!   processes that write into the same file.
//! - `refuse`: it does not accept an application manifest.
//! - `keep`: it does not remove an application manifest.
//! - `old`: it does not know the interface.

use std::env;
use std::ffi::{CStr, c_char, c_void};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// `VRInitError_Init_InterfaceNotFound`
const INTERFACE_NOT_FOUND: i32 = 105;
/// `VRInitError_Init_NoServerForBackgroundApp`
const NO_SERVER: i32 = 121;
/// `VRInitError_IPC_ConnectFailed`
const CONNECT_FAILED: i32 = 301;
/// `VRApplicationError_IPCFailed`
const IPC_FAILED: i32 = 105;
/// `VRApplicationError_InvalidManifest`
const INVALID_MANIFEST: i32 = 107;

/// `VRApplication_Utility`
const UTILITY: i32 = 4;

const INIT: &str = "VR_InitInternal2";
const INTERFACE: &str = "FnTable:IVRApplications_008";
const FAILED_TRIES: usize = 2;

// A panic below ends the process, because it cannot leave an exported function: a test without
// the file or with a wrong mode would prove nothing.

/// The mode that belongs to this file of calls.
fn mode(calls: &Path) -> String {
    let path = calls.with_extension("mode");
    let mode = match fs::read_to_string(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        read => read.unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    };
    let known = ["", "off", "deaf", "late", "refuse", "keep", "old"];
    assert!(known.contains(&&*mode), "{}: {mode}", path.display());
    mode
}

fn file() -> PathBuf {
    env::var_os("OXIVR_TEST_OPENVR")
        .expect("OXIVR_TEST_OPENVR")
        .into()
}

fn write(name: &str, arguments: &[&str]) {
    let key = env::var("STEAMVR_APPKEY").unwrap_or_default();
    let key = format!("STEAMVR_APPKEY={key}");
    let line = [&[name], arguments, &[&key]].concat();
    let path = file();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // One write, so lines of two processes do not mix.
    file.write_all((line.join("\t") + "\n").as_bytes())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// # Safety
/// `text` is null or a C string.
unsafe fn text(text: *const c_char) -> String {
    if text.is_null() {
        return "null".into();
    }
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

/// What a try to connect gives, when `earlier` is the file before it.
fn connect(mode: &str, kind: i32, earlier: &str) -> i32 {
    let tries = earlier.lines().filter(|line| line.starts_with(INIT));
    match mode {
        "off" if kind != UTILITY => NO_SERVER,
        "deaf" => CONNECT_FAILED,
        "late" if tries.count() < FAILED_TRIES => CONNECT_FAILED,
        _ => 0,
    }
}

/// # Safety
/// The same as for the function of OpenVR.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn VR_InitInternal2(
    error: *mut i32,
    kind: i32,
    startup_info: *const c_char,
) -> u32 {
    // Before the first call there is no file.
    let calls = file();
    let earlier = fs::read_to_string(&calls).unwrap_or_default();
    let result = connect(&mode(&calls), kind, &earlier);
    write(INIT, &[&kind.to_string(), &unsafe { text(startup_info) }]);
    if !error.is_null() {
        unsafe { *error = result };
    }
    // A token, which is not 0 after a success.
    u32::from(result == 0)
}

#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn VR_ShutdownInternal() {
    write("VR_ShutdownInternal", &[]);
}

/// # Safety
/// The same as for the function of OpenVR.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn VR_GetGenericInterface(
    version: *const c_char,
    error: *mut i32,
) -> *const c_void {
    let version = unsafe { text(version) };
    write("VR_GetGenericInterface", &[&version]);
    let known = version == INTERFACE && mode(&file()) != "old";
    if !error.is_null() {
        unsafe { *error = if known { 0 } else { INTERFACE_NOT_FOUND } };
    }
    if known {
        TABLE.as_ptr().cast()
    } else {
        std::ptr::null()
    }
}

/// `IVRApplications_008`: the addresses of its 31 functions, in the order of `openvr.h`.
static TABLE: LazyLock<[usize; 31]> = LazyLock::new(|| {
    let mut table = [unexpected as *const () as usize; 31];
    table[0] = add_application_manifest as *const () as usize;
    table[1] = remove_application_manifest as *const () as usize;
    table[10] = cancel_application_launch as *const () as usize;
    table[13] = get_applications_error_name_from_enum as *const () as usize;
    table[17] = set_application_auto_launch as *const () as usize;
    table
});

extern "system" fn unexpected() {
    write("unexpected", &[]);
    std::process::abort();
}

unsafe extern "system" fn add_application_manifest(path: *const c_char, temporary: bool) -> i32 {
    let path = unsafe { text(path) };
    write("AddApplicationManifest", &[&path, &temporary.to_string()]);
    if mode(&file()) == "refuse" {
        INVALID_MANIFEST
    } else {
        0
    }
}

unsafe extern "system" fn remove_application_manifest(path: *const c_char) -> i32 {
    write("RemoveApplicationManifest", &[&unsafe { text(path) }]);
    if mode(&file()) == "keep" {
        IPC_FAILED
    } else {
        0
    }
}

unsafe extern "system" fn cancel_application_launch(key: *const c_char) -> bool {
    write("CancelApplicationLaunch", &[&unsafe { text(key) }]);
    true
}

extern "system" fn get_applications_error_name_from_enum(error: i32) -> *const c_char {
    write("GetApplicationsErrorNameFromEnum", &[&error.to_string()]);
    match error {
        0 => c"VRApplicationError_None",
        IPC_FAILED => c"VRApplicationError_IPCFailed",
        INVALID_MANIFEST => c"VRApplicationError_InvalidManifest",
        _ => c"VRApplicationError_Unknown",
    }
    .as_ptr()
}

unsafe extern "system" fn set_application_auto_launch(key: *const c_char, on: bool) -> i32 {
    let key = unsafe { text(key) };
    write("SetApplicationAutoLaunch", &[&key, &on.to_string()]);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `VRApplication_Background`
    const BACKGROUND: i32 = 3;

    #[test]
    fn a_starting_steamvr_accepts_the_third_try() {
        let one = "VR_InitInternal2\t3\tnull\tSTEAMVR_APPKEY=\n";
        assert_eq!(connect("late", BACKGROUND, ""), CONNECT_FAILED);
        let other = format!("{one}VR_ShutdownInternal\tSTEAMVR_APPKEY=\n");
        assert_eq!(connect("late", BACKGROUND, &other), CONNECT_FAILED);
        assert_eq!(connect("late", BACKGROUND, &one.repeat(2)), 0);
        assert_eq!(connect("late", BACKGROUND, &one.repeat(3)), 0);
    }

    #[test]
    fn the_other_modes_do_not_count() {
        let earlier = format!("{INIT}\n").repeat(5);
        assert_eq!(connect("off", BACKGROUND, &earlier), NO_SERVER);
        assert_eq!(connect("off", UTILITY, ""), 0);
        for kind in [BACKGROUND, UTILITY] {
            assert_eq!(connect("deaf", kind, &earlier), CONNECT_FAILED);
            for mode in ["", "refuse", "keep", "old"] {
                assert_eq!(connect(mode, kind, ""), 0, "{mode}");
            }
        }
    }

    #[test]
    fn each_call_reads_the_mode_anew() {
        let folder = env::temp_dir().join(format!("oxivr-testopenvr-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let calls = folder.join("openvr.txt");
        assert_eq!(mode(&calls), "");
        for word in ["deaf", "keep", ""] {
            fs::write(folder.join("openvr.mode"), word).unwrap();
            assert_eq!(mode(&calls), word);
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
