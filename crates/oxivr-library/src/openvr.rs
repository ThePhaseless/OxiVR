//! The part of SteamVR's `openvr_api.dll` that fills SteamVR's library.

use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{offset_of, transmute};
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevationType,
    TokenElevationTypeFull,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, Owned, PCSTR, Result as WinResult, s};

use crate::steamvr::SYNC_KEY;
use crate::system::steamvr_folder;

/// `VRApplication_Background`: the connection never starts SteamVR.
const BACKGROUND: i32 = 3;
/// `VRApplication_Utility`: meant for installers, and loads no drivers.
const UTILITY: i32 = 4;

type InitInternal2 = unsafe extern "system" fn(*mut i32, i32, *const c_char) -> u32;
type ShutdownInternal = unsafe extern "system" fn();
type GetGenericInterface = unsafe extern "system" fn(*const c_char, *mut i32) -> *const c_void;

/// The functions of `IVRApplications_008` in the order of `openvr.h`. The fillers are those that we
/// do not use.
#[repr(C)]
struct Applications {
    add_manifest: unsafe extern "system" fn(*const c_char, bool) -> i32,
    remove_manifest: unsafe extern "system" fn(*const c_char) -> i32,
    _2: [usize; 8],
    cancel_launch: unsafe extern "system" fn(*const c_char) -> bool,
    _11: [usize; 2],
    error_name: unsafe extern "system" fn(i32) -> *const c_char,
    _14: [usize; 3],
    set_auto_launch: unsafe extern "system" fn(*const c_char, bool) -> i32,
}

const _: () = {
    assert!(offset_of!(Applications, add_manifest) == 0);
    assert!(offset_of!(Applications, remove_manifest) == size_of::<usize>());
    assert!(offset_of!(Applications, cancel_launch) == 10 * size_of::<usize>());
    assert!(offset_of!(Applications, error_name) == 13 * size_of::<usize>());
    assert!(offset_of!(Applications, set_auto_launch) == 17 * size_of::<usize>());
};

pub enum Connection {
    Ready(SteamVr),
    /// Try again while SteamVR runs. The text says why.
    NotYet(String),
}

/// A connection to the running SteamVR, until it is dropped.
pub struct SteamVr {
    /// Valid until `shutdown`.
    applications: *const Applications,
    shutdown: ShutdownInternal,
}

impl SteamVr {
    pub fn connect() -> Result<Connection, String> {
        Self::connect_as(BACKGROUND)
    }

    /// Connects also while SteamVR is off, which may start parts of it for a moment. So only after
    /// a click of the player.
    pub fn connect_even_if_off() -> Result<Connection, String> {
        Self::connect_as(UTILITY)
    }

    fn connect_as(kind: i32) -> Result<Connection, String> {
        let Some(folder) = steamvr_folder()? else {
            return Ok(Connection::NotYet("SteamVR is not installed".to_owned()));
        };
        // Any program of the player can write the path of this library, so a process that has got
        // administrator rights through UAC must not load it. Without UAC there is no such border.
        if is_elevated()? {
            return Err("OxiVR runs as administrator; start it as a normal user".to_owned());
        }
        // LOAD_WITH_ALTERED_SEARCH_PATH wants a full path with backslashes.
        let path = std::path::absolute(folder.join(r"bin\win64\openvr_api.dll"))
            .map_err(|e| format!("bad SteamVR folder {}: {e}", folder.display()))?;
        // Never freed, because the process ends soon after it.
        let library = unsafe {
            LoadLibraryExW(
                &HSTRING::from(path.as_path()),
                None,
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        }
        .map_err(|e| format!("cannot load {}: {e}", path.display()))?;
        let address = |name: PCSTR| {
            unsafe { GetProcAddress(library, name) }.ok_or_else(|| {
                // SAFETY: the name is a constant of this file.
                format!("{} has no {}", path.display(), unsafe { name.display() })
            })
        };
        type Address = unsafe extern "system" fn() -> isize;
        // SAFETY: these are the types of the functions in `openvr.h`.
        let (init, shutdown, get_interface) = unsafe {
            (
                transmute::<Address, InitInternal2>(address(s!("VR_InitInternal2"))?),
                transmute::<Address, ShutdownInternal>(address(s!("VR_ShutdownInternal"))?),
                transmute::<Address, GetGenericInterface>(address(s!("VR_GetGenericInterface"))?),
            )
        };

        let mut error = 0;
        unsafe { init(&mut error, kind, std::ptr::null()) };
        // 121 means that SteamVR does not run, and one that is just starting gives several others.
        if error != 0 {
            return Ok(Connection::NotYet(format!(
                "no connection to SteamVR: error {error}"
            )));
        }
        let name = c"FnTable:IVRApplications_008";
        let applications: *const Applications =
            unsafe { get_interface(name.as_ptr(), &mut error) }.cast();
        if error != 0 || applications.is_null() {
            unsafe { shutdown() };
            return Err(format!(
                "SteamVR refused {}: error {error}",
                name.to_string_lossy()
            ));
        }
        Ok(Connection::Ready(Self {
            applications,
            shutdown,
        }))
    }

    /// Tells SteamVR to read our manifest now and at each of its starts, and to run our `--sync`
    /// at each of its starts.
    pub fn register(&self, manifest: &Path) -> Result<(), String> {
        let path = manifest
            .to_str()
            .and_then(|path| CString::new(path).ok())
            .ok_or_else(|| format!("SteamVR cannot read the path {}", manifest.display()))?;
        let applications = self.applications();
        let added = unsafe { (applications.add_manifest)(path.as_ptr(), false) };
        self.check("the list of games", added)?;
        let key = c_text(SYNC_KEY)?;
        let set = unsafe { (applications.set_auto_launch)(key.as_ptr(), true) };
        self.check("the start of OxiVR together with it", set)
    }

    /// Takes a manifest off SteamVR's list. The path is the one that the list has.
    pub fn remove(&self, manifest: &str) -> Result<(), String> {
        let path = c_text(manifest)?;
        let removed = unsafe { (self.applications().remove_manifest)(path.as_ptr()) };
        self.check(&format!("to forget {manifest}"), removed)
    }

    /// SteamVR no longer runs our `--sync` at its starts.
    pub fn no_auto_launch(&self) -> Result<(), String> {
        let key = c_text(SYNC_KEY)?;
        let set = unsafe { (self.applications().set_auto_launch)(key.as_ptr(), false) };
        self.check("to stop starting OxiVR", set)
    }

    /// Ends SteamVR's wait for a game that it started and that did not come.
    pub fn cancel(&self, key: &str) -> Result<(), String> {
        let text = c_text(key)?;
        match unsafe { (self.applications().cancel_launch)(text.as_ptr()) } {
            true => Ok(()),
            false => Err(format!("SteamVR did not cancel the start of {key}")),
        }
    }

    fn applications(&self) -> &Applications {
        // SAFETY: SteamVR gave us this table, and it is valid until `drop`.
        unsafe { &*self.applications }
    }

    fn check(&self, what: &str, error: i32) -> Result<(), String> {
        if error == 0 {
            return Ok(());
        }
        let name = unsafe { (self.applications().error_name)(error) };
        let name = if name.is_null() {
            "unknown".into()
        } else {
            // SAFETY: a constant text of SteamVR's library.
            unsafe { CStr::from_ptr(name) }.to_string_lossy()
        };
        Err(format!("SteamVR refused {what}: error {error}, {name}"))
    }
}

impl Drop for SteamVr {
    fn drop(&mut self) {
        // SAFETY: nobody uses the table after this.
        unsafe { (self.shutdown)() };
    }
}

fn c_text(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| format!("{text:?} has a zero in it"))
}

/// Has this process got administrator rights through UAC?
pub fn is_elevated() -> Result<bool, String> {
    elevation_type()
        .map(|kind| kind == TokenElevationTypeFull)
        .map_err(|e| format!("cannot read my own rights: {e}"))
}

/// Is this process one half of a UAC pair, and which?
fn elevation_type() -> WinResult<TOKEN_ELEVATION_TYPE> {
    let mut token = HANDLE::default();
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let size = size_of::<TOKEN_ELEVATION_TYPE>() as u32;
    let mut written = 0;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // SAFETY: the new handle belongs only to us.
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size,
            &mut written,
        )?;
    }
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_rights() {
        // Windows numbers the types from 1.
        assert!((1..=3).contains(&elevation_type().unwrap().0));
    }
}
