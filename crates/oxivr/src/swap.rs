//! Gives the game this DLL when it loads Meta's `LibOVRRT64_1.dll`.
#![cfg(windows)]

use std::ffi::c_void;
use std::sync::OnceLock;

use minhook::MinHook;
use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::names::is_libovr;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_AS_DATAFILE,
    LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LOAD_LIBRARY_FLAGS,
    LOAD_WITH_ALTERED_SEARCH_PATH,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, s, w};

use crate::log;

type LoadLibraryExW = unsafe extern "system" fn(PCWSTR, HANDLE, LOAD_LIBRARY_FLAGS) -> HMODULE;

/// What the hook needs. It is set before the hook is switched on.
struct Swap {
    original: LoadLibraryExW,
    own_path: HSTRING,
}

static SWAP: OnceLock<Swap> = OnceLock::new();

#[unsafe(no_mangle)]
unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason != DLL_PROCESS_ATTACH {
        return true.into();
    }
    // MinHook's wrapper panics when it cannot start.
    match std::panic::catch_unwind(|| attach(module)) {
        Ok(Ok(())) => true.into(),
        Ok(Err(text)) => {
            log::write(LOG_ERROR, &format!("the library swap failed: {text}"));
            false.into()
        }
        Err(_) => {
            log::write(LOG_ERROR, "the library swap failed: MinHook did not start");
            false.into()
        }
    }
}

fn attach(module: HMODULE) -> Result<(), String> {
    let own_path = module_path(module).map_err(|e| format!("GetModuleFileNameW: {e}"))?;
    // LoadLibraryA, LoadLibraryW and LoadLibraryExA all end in this function.
    let target = unsafe { GetModuleHandleW(w!("kernelbase.dll")) }
        .ok()
        .and_then(|kernelbase| unsafe { GetProcAddress(kernelbase, s!("LoadLibraryExW")) })
        .ok_or("kernelbase.dll has no LoadLibraryExW")? as *mut c_void;

    let hook: LoadLibraryExW = load_library;
    let original = unsafe { MinHook::create_hook(target, hook as *mut c_void) }
        .map_err(|e| format!("create_hook: {e:?}"))?;
    // SAFETY: MinHook returns a function that behaves like the hooked one.
    let original = unsafe { std::mem::transmute::<*mut c_void, LoadLibraryExW>(original) };
    let _ = SWAP.set(Swap { original, own_path });
    unsafe { MinHook::enable_hook(target) }.map_err(|e| format!("enable_hook: {e:?}"))?;

    tell_launcher();
    Ok(())
}

/// Sets the event of our launcher. Without the launcher there is none.
fn tell_launcher() {
    let name = HSTRING::from(format!(r"Local\OxiVR-ready-{}", std::process::id()));
    if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name) } {
        if let Err(e) = unsafe { SetEvent(event) } {
            log::write(LOG_ERROR, &format!("cannot tell the launcher: {e}"));
        }
        let _ = unsafe { CloseHandle(event) };
    }
}

fn module_path(module: HMODULE) -> windows::core::Result<HSTRING> {
    let mut buffer = vec![0u16; 260];
    loop {
        let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
        if length == 0 {
            return Err(Error::from_thread());
        }
        // A full buffer means that the path was cut.
        if length < buffer.len() {
            return Ok(HSTRING::from_wide(&buffer[..length]));
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}

unsafe extern "system" fn load_library(
    name: PCWSTR,
    file: HANDLE,
    flags: LOAD_LIBRARY_FLAGS,
) -> HMODULE {
    let Some(swap) = SWAP.get() else {
        unreachable!("the hook is switched on after SWAP is set")
    };
    let as_data = LOAD_LIBRARY_AS_DATAFILE
        | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE
        | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    // SAFETY: the caller passes what LoadLibraryExW asks for: NULL or a string that ends with 0.
    unsafe {
        if name.is_null() || (flags & as_data).0 != 0 || !is_libovr(name.as_wide()) {
            return (swap.original)(name, file, flags);
        }
        // Before the call, so the game still sees the last Windows error of the call.
        log::write(
            LOG_INFO,
            &format!("the game loads {}, it gets OxiVR", name.display()),
        );
        (swap.original)(
            PCWSTR(swap.own_path.as_ptr()),
            HANDLE::default(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    }
}
