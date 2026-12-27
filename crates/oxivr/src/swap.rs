//! Gives the game this DLL when it loads Meta's `LibOVRRT64_1.dll`, and a headset when its own
//! `ovr_Detect` looks for one. Follows the game into the processes that it starts.
#![cfg(windows)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use minhook::MinHook;
use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::names::{
    GAME_FOLDER, GAME_JOB, blocked_event, in_folder, is_hmd_event, is_libovr, ready_event,
};
use oxivr_inject::{image_path, inject};
use windows::Win32::Foundation::{GetLastError, HANDLE, HMODULE, SetLastError};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::JobObjects::OpenJobObjectW;
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_AS_DATAFILE,
    LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LOAD_LIBRARY_FLAGS,
    LOAD_WITH_ALTERED_SEARCH_PATH,
};
use windows::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, JOB_OBJECT_QUERY};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateEventW, DEBUG_ONLY_THIS_PROCESS, DEBUG_PROCESS, EVENT_MODIFY_STATE,
    IsWow64Process, OpenEventW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, ResumeThread,
    STARTUPINFOA, STARTUPINFOW, SYNCHRONIZATION_ACCESS_RIGHTS, SetEvent,
};
use windows::core::{BOOL, Error, HSTRING, Owned, PCSTR, PCWSTR, PSTR, PWSTR, s, w};

use crate::log;

type LoadLibraryExW = unsafe extern "system" fn(PCWSTR, HANDLE, LOAD_LIBRARY_FLAGS) -> HMODULE;
type OpenEvent = unsafe extern "system" fn(SYNCHRONIZATION_ACCESS_RIGHTS, BOOL, PCWSTR) -> HANDLE;
type CreateProcess<Text, Buffer, Startup> = unsafe extern "system" fn(
    Text,
    Buffer,
    *const SECURITY_ATTRIBUTES,
    *const SECURITY_ATTRIBUTES,
    BOOL,
    PROCESS_CREATION_FLAGS,
    *const c_void,
    Text,
    *const Startup,
    *mut PROCESS_INFORMATION,
) -> BOOL;
type CreateProcessW = CreateProcess<PCWSTR, PWSTR, STARTUPINFOW>;
type CreateProcessA = CreateProcess<PCSTR, PSTR, STARTUPINFOA>;

/// What the hooks need. It is set before the hooks are switched on.
struct Swap {
    load_library: LoadLibraryExW,
    open_event: OpenEvent,
    create_process_w: CreateProcessW,
    create_process_a: CreateProcessA,
    own_path: HSTRING,
}

static SWAP: OnceLock<Swap> = OnceLock::new();

fn swap() -> &'static Swap {
    SWAP.get()
        .expect("the hooks are switched on after SWAP is set")
}

/// Has this process loaded LibOVR? Then it is the game itself, and what it starts is a helper.
static HAS_LIBOVR: AtomicBool = AtomicBool::new(false);

/// How many calls into the OpenXR runtime are open that may start its own programs. It counts for
/// the whole process, because the runtime may start them from a thread of its own.
static RUNTIME_CALLS: AtomicU32 = AtomicU32::new(0);

/// Until it is dropped, a new process belongs to the runtime and not to the game.
pub struct RuntimeCall(());

pub fn runtime_call() -> RuntimeCall {
    RUNTIME_CALLS.fetch_add(1, Ordering::SeqCst);
    RuntimeCall(())
}

impl Drop for RuntimeCall {
    fn drop(&mut self) {
        RUNTIME_CALLS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn in_runtime_call() -> bool {
    RUNTIME_CALLS.load(Ordering::SeqCst) > 0
}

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
    // The functions of kernel32.dll all end in this library: LoadLibraryA, LoadLibraryW and
    // LoadLibraryExA in LoadLibraryExW.
    let kernelbase = unsafe { GetModuleHandleW(w!("kernelbase.dll")) }
        .map_err(|e| format!("kernelbase.dll: {e}"))?;
    let load_library = create_hook(
        kernelbase,
        s!("LoadLibraryExW"),
        load_library as LoadLibraryExW as *mut c_void,
    )?;
    let open_event = create_hook(
        kernelbase,
        s!("OpenEventW"),
        open_event as OpenEvent as *mut c_void,
    )?;
    let create_process_w = create_hook(
        kernelbase,
        s!("CreateProcessW"),
        create_process_w as CreateProcessW as *mut c_void,
    )?;
    let create_process_a = create_hook(
        kernelbase,
        s!("CreateProcessA"),
        create_process_a as CreateProcessA as *mut c_void,
    )?;
    // SAFETY: MinHook returns functions that behave like the hooked ones.
    let _ = SWAP.set(unsafe {
        Swap {
            load_library: std::mem::transmute::<*mut c_void, LoadLibraryExW>(load_library),
            open_event: std::mem::transmute::<*mut c_void, OpenEvent>(open_event),
            create_process_w: std::mem::transmute::<*mut c_void, CreateProcessW>(create_process_w),
            create_process_a: std::mem::transmute::<*mut c_void, CreateProcessA>(create_process_a),
            own_path,
        }
    });
    unsafe { MinHook::enable_all_hooks() }.map_err(|e| format!("enable_all_hooks: {e:?}"))?;

    tell_launcher();
    hold_game();
    Ok(())
}

/// Prepares a hook that is still off. Returns the way to the original function.
fn create_hook(library: HMODULE, name: PCSTR, hook: *mut c_void) -> Result<*mut c_void, String> {
    // SAFETY: the name is a constant of this file.
    let shown = unsafe { name.display() };
    let target = unsafe { GetProcAddress(library, name) }
        .ok_or_else(|| format!("kernelbase.dll has no {shown}"))?;
    unsafe { MinHook::create_hook(target as *mut c_void, hook) }
        .map_err(|e| format!("create_hook for {shown}: {e:?}"))
}

/// Sets the event of the process that put us here. Without one there is no event.
fn tell_launcher() {
    let name = HSTRING::from(ready_event(std::process::id()));
    // SAFETY: the new handle belongs only to us. `inject` holds its own until it has looked.
    if let Ok(event) =
        unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name).map(|h| Owned::new(h)) }
        && let Err(e) = unsafe { SetEvent(*event) }
    {
        log::write(LOG_ERROR, &format!("cannot tell the launcher: {e}"));
    }
}

/// The name of the game's job and the game's folder, when our launcher started the game.
fn game() -> Option<(String, PathBuf)> {
    let job = std::env::var(GAME_JOB).ok()?;
    Some((job, std::env::var_os(GAME_FOLDER)?.into()))
}

/// Keeps the name of the game's job alive as long as this process of the game runs. The name goes
/// with its last handle, and the launcher may end before the game.
fn hold_game() {
    let Some((job, folder)) = game() else { return };
    if !std::env::current_exe().is_ok_and(|exe| in_folder(&exe, &folder)) {
        return;
    }
    // Never closed.
    if let Err(e) = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, false, &HSTRING::from(&job)) } {
        log::write(LOG_ERROR, &format!("cannot hold {job}: {e}"));
    }
}

/// Tells the launcher that this program of the game, which we started, runs without OxiVR.
fn tell_blocked(child: HANDLE) {
    let Some((job, folder)) = game() else { return };
    if HAS_LIBOVR.load(Ordering::SeqCst)
        || !image_path(child).is_ok_and(|exe| in_folder(&exe, &folder))
    {
        return;
    }
    let name = blocked_event(&job);
    // SAFETY: the new handle belongs only to us.
    let told = unsafe {
        OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(&name))
            .map(|h| Owned::new(h))
            .and_then(|event| SetEvent(*event))
    };
    if let Err(e) = told {
        log::write(LOG_ERROR, &format!("cannot set {name}: {e}"));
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
    let swap = swap();
    let as_data = LOAD_LIBRARY_AS_DATAFILE
        | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE
        | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    // SAFETY: the caller passes what LoadLibraryExW asks for: NULL or a string that ends with 0.
    unsafe {
        if name.is_null() || (flags & as_data).0 != 0 || !is_libovr(name.as_wide()) {
            return (swap.load_library)(name, file, flags);
        }
        HAS_LIBOVR.store(true, Ordering::SeqCst);
        // Before the call, so the game still sees the last Windows error of the call.
        log::write(
            LOG_INFO,
            &format!("the game loads {}, it gets OxiVR", name.display()),
        );
        (swap.load_library)(
            PCWSTR(swap.own_path.as_ptr()),
            HANDLE::default(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    }
}

/// The `ovr_Detect` that is compiled into games opens an event and looks whether it is set. Meta's
/// service may own an event of that name that is not set, so the game gets one of ours.
unsafe extern "system" fn open_event(
    access: SYNCHRONIZATION_ACCESS_RIGHTS,
    inherit: BOOL,
    name: PCWSTR,
) -> HANDLE {
    // SAFETY: the caller passes what OpenEventW asks for: NULL or a string that ends with 0.
    unsafe {
        if name.is_null() || !is_hmd_event(name.as_wide()) {
            return (swap().open_event)(access, inherit, name);
        }
        // The game closes it.
        CreateEventW(None, true, true, None).unwrap_or_default()
    }
}

unsafe extern "system" fn create_process_w(
    application: PCWSTR,
    command_line: PWSTR,
    process_security: *const SECURITY_ATTRIBUTES,
    thread_security: *const SECURITY_ATTRIBUTES,
    inherit: BOOL,
    flags: PROCESS_CREATION_FLAGS,
    environment: *const c_void,
    folder: PCWSTR,
    startup: *const STARTUPINFOW,
    process: *mut PROCESS_INFORMATION,
) -> BOOL {
    // SAFETY: only the flags differ from what the caller passes.
    let create = |flags| unsafe {
        (swap().create_process_w)(
            application,
            command_line,
            process_security,
            thread_security,
            inherit,
            flags,
            environment,
            folder,
            startup,
            process,
        )
    };
    // SAFETY: `create` fills `process`.
    unsafe { follow(flags, process, create) }
}

unsafe extern "system" fn create_process_a(
    application: PCSTR,
    command_line: PSTR,
    process_security: *const SECURITY_ATTRIBUTES,
    thread_security: *const SECURITY_ATTRIBUTES,
    inherit: BOOL,
    flags: PROCESS_CREATION_FLAGS,
    environment: *const c_void,
    folder: PCSTR,
    startup: *const STARTUPINFOA,
    process: *mut PROCESS_INFORMATION,
) -> BOOL {
    // SAFETY: only the flags differ from what the caller passes.
    let create = |flags| unsafe {
        (swap().create_process_a)(
            application,
            command_line,
            process_security,
            thread_security,
            inherit,
            flags,
            environment,
            folder,
            startup,
            process,
        )
    };
    // SAFETY: `create` fills `process`.
    unsafe { follow(flags, process, create) }
}

/// Starts a process with `create` and puts OxiVR into it before it runs, because the program that
/// the player starts is not always the game itself.
///
/// # Safety
/// `create` calls CreateProcess with the given flags, and `process` is where that writes its answer.
unsafe fn follow(
    flags: PROCESS_CREATION_FLAGS,
    process: *const PROCESS_INFORMATION,
    create: impl Fn(PROCESS_CREATION_FLAGS) -> BOOL,
) -> BOOL {
    let of_runtime = in_runtime_call();
    // Whoever debugs the child must answer its events, and cannot while we wait for the child.
    let debugged = (flags & (DEBUG_PROCESS | DEBUG_ONLY_THIS_PROCESS)).0 != 0;
    let untouched = of_runtime || debugged;
    let created = create(if untouched {
        flags
    } else {
        flags | CREATE_SUSPENDED
    });
    if !created.as_bool() {
        return created;
    }
    // The caller sees the last Windows error of its own call, not of ours.
    let last_error = unsafe { GetLastError() };
    // SAFETY: after a success it holds the new process.
    let process = unsafe { *process };
    let id = process.dwProcessId;
    // Never the command line, because it can hold login data.
    let name = file_name(process.hProcess);
    let say = |level, text: &str| log::write(level, &format!("new process {id}, {name}: {text}"));

    if of_runtime {
        say(LOG_INFO, "started by the OpenXR runtime, left alone");
    } else if debugged {
        say(LOG_INFO, "debugged by the game, left alone");
    } else {
        let blocked = |text: &str| {
            say(LOG_ERROR, &format!("it runs without OxiVR: {text}"));
            tell_blocked(process.hProcess);
        };
        let mut is_32_bit = BOOL::default();
        match unsafe { IsWow64Process(process.hProcess, &mut is_32_bit) } {
            Ok(()) if is_32_bit.as_bool() => say(LOG_INFO, "32-bit, left alone"),
            Ok(()) => match inject(process.hProcess, id, &swap().own_path) {
                Ok(()) => say(LOG_INFO, "OxiVR goes into it"),
                Err(text) => blocked(&text),
            },
            Err(e) => blocked(&format!("IsWow64Process: {e}")),
        }
        if !flags.contains(CREATE_SUSPENDED) && unsafe { ResumeThread(process.hThread) } == u32::MAX
        {
            say(
                LOG_ERROR,
                &format!("ResumeThread: {}", Error::from_thread()),
            );
        }
    }
    unsafe { SetLastError(last_error) };
    created
}

/// The name of the program without its folder, for the log.
fn file_name(process: HANDLE) -> String {
    match image_path(process) {
        Ok(path) => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        Err(e) => format!("unknown program ({e})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject};

    #[test]
    fn games_see_a_headset() {
        // Twice, because games ask again and close the event each time.
        for _ in 0..2 {
            unsafe {
                let event = open_event(
                    SYNCHRONIZATION_SYNCHRONIZE,
                    false.into(),
                    w!("OculusHMDConnected"),
                );
                assert_eq!(WaitForSingleObject(event, 0), WAIT_OBJECT_0);
                // Manual reset: a wait does not switch it off.
                assert_eq!(WaitForSingleObject(event, 0), WAIT_OBJECT_0);
                CloseHandle(event).unwrap();
            }
        }
    }

    /// The only test that sets the mark, because it counts for the whole process.
    #[test]
    fn mark_of_runtime_calls() {
        assert!(!in_runtime_call());
        let first = runtime_call();
        assert!(in_runtime_call());
        assert!(std::thread::spawn(in_runtime_call).join().unwrap());
        let second = runtime_call();
        drop(first);
        assert!(in_runtime_call());
        drop(second);
        assert!(!in_runtime_call());
    }

    #[test]
    fn programs_have_a_name() {
        use windows::Win32::System::Threading::GetCurrentProcess;
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap().to_string_lossy();
        assert_eq!(file_name(unsafe { GetCurrentProcess() }), own);
        assert!(file_name(HANDLE::default()).starts_with("unknown program"));
    }
}
