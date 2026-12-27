//! Loads `oxivr.dll` in a process that was just made and does not run yet.
#![cfg(windows)]

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use oxivr_core::names::{STALL_LIMIT, ready_event};
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx};
use windows::Win32::System::Threading::{
    CreateEventW, CreateRemoteThread, LPTHREAD_START_ROUTINE, PROCESS_NAME_WIN32,
    QueryFullProcessImageNameW, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{Error, HSTRING, Owned, PWSTR, s, w};

/// Loads our DLL in the suspended 64-bit process `id` and checks that its hooks are ready.
pub fn inject(process: HANDLE, id: u32, dll: &HSTRING) -> Result<(), String> {
    // Closed at the end. The DLL closes its own handle too, so a later process with the same id
    // never finds an event that is already set.
    // SAFETY: the new handle belongs only to us.
    let ready = unsafe {
        CreateEventW(None, true, false, &HSTRING::from(ready_event(id))).map(|h| Owned::new(h))
    }
    .map_err(|e| failed("CreateEventW", e))?;

    // The process frees this memory when it ends.
    let size = (dll.len() + 1) * size_of::<u16>();
    let remote = unsafe {
        VirtualAllocEx(
            process,
            None,
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote.is_null() {
        return Err(failed("VirtualAllocEx", Error::from_thread()));
    }
    unsafe { WriteProcessMemory(process, remote, dll.as_ptr().cast(), size, None) }
        .map_err(|e| failed("WriteProcessMemory", e))?;

    // Windows loads kernel32.dll at the same address in every 64-bit process.
    let kernel32 = unsafe { GetModuleHandleW(w!("kernel32.dll")) }
        .map_err(|e| failed("GetModuleHandleW", e))?;
    let load_library = unsafe { GetProcAddress(kernel32, s!("LoadLibraryW")) }
        .ok_or_else(|| failed("GetProcAddress", Error::from_thread()))?;
    // SAFETY: LoadLibraryW takes one pointer and returns a pointer-sized value,
    // of which the thread keeps the lower half.
    let start = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, LPTHREAD_START_ROUTINE>(
            load_library,
        )
    };
    let parameter: *const c_void = remote;
    // SAFETY: the new handle belongs only to us.
    let thread = unsafe {
        CreateRemoteThread(process, None, 0, start, Some(parameter), 0, None).map(|h| Owned::new(h))
    }
    .map_err(|e| failed("CreateRemoteThread", e))?;

    wait_until_loaded(*thread, process)?;
    if unsafe { WaitForSingleObject(*ready, 0) } != WAIT_OBJECT_0 {
        return Err(format!(
            "{} did not load or its hooks failed; see %LOCALAPPDATA%\\OxiVR\\logs",
            dll.to_string_lossy()
        ));
    }
    Ok(())
}

/// The full path of the program that runs in this process.
pub fn image_path(process: HANDLE) -> windows::core::Result<PathBuf> {
    // The longest path of Windows.
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
    }?;
    Ok(OsString::from_wide(&path[..length as usize]).into())
}

fn wait_until_loaded(thread: HANDLE, process: HANDLE) -> Result<(), String> {
    let limit = STALL_LIMIT.as_millis() as u32;
    match unsafe { WaitForMultipleObjects(&[thread, process], false, limit) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err(format!(
            "oxivr.dll did not load within {} s",
            STALL_LIMIT.as_secs()
        )),
        WAIT_FAILED => Err(failed("WaitForMultipleObjects", Error::from_thread())),
        _ => Err("the process ended while oxivr.dll was loading".to_owned()),
    }
}

fn failed(step: &str, error: Error) -> String {
    format!("{step} failed: {error}")
}
