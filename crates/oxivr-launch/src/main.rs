//! `oxivr-launch.exe <game.exe> [arguments]` starts a game with `oxivr.dll` in its process.

#[cfg(windows)]
fn main() {
    match launch::run() {
        Ok(code) => std::process::exit(code as i32),
        Err(text) => {
            eprintln!("oxivr-launch: {text}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod launch {
    use std::ffi::c_void;
    use std::path::Path;

    use oxivr_core::names::{STALL_LIMIT, after_first_argument};
    use windows::Win32::Foundation::{
        ERROR_ELEVATION_REQUIRED, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::GetBinaryTypeW;
    use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows::Win32::System::Environment::GetCommandLineW;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx};
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, CreateEventW, CreateProcessW, CreateRemoteThread, GetExitCodeProcess,
        INFINITE, LPTHREAD_START_ROUTINE, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
        TerminateProcess, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::core::{Error, HSTRING, PWSTR, s, w};

    /// `SCS_64BIT_BINARY` of the Windows headers.
    const BINARY_64_BIT: u32 = 6;

    /// Starts the game, waits for its end and returns its exit code.
    pub fn run() -> Result<u32, String> {
        let game = std::env::args_os()
            .nth(1)
            .ok_or("usage: oxivr-launch.exe <game.exe> [arguments]")?;
        let game = std::path::absolute(&game)
            .map_err(|e| format!("bad game path {}: {e}", Path::new(&game).display()))?;
        let dll = std::env::current_exe()
            .map_err(|e| format!("cannot find my own folder: {e}"))?
            .with_file_name("oxivr.dll");
        if !dll.is_file() {
            return Err(format!("{} is missing", dll.display()));
        }

        let mut binary_type = 0;
        unsafe { GetBinaryTypeW(&HSTRING::from(game.as_path()), &mut binary_type) }
            .map_err(|e| format!("{} is not a program: {e}", game.display()))?;
        if binary_type != BINARY_64_BIT {
            return Err(format!(
                "{} is not a 64-bit program; OxiVR supports only 64-bit games",
                game.display()
            ));
        }

        let process = create_suspended(&game)?;
        let started =
            inject(&process, &dll).and_then(|()| match unsafe { ResumeThread(process.hThread) } {
                u32::MAX => Err(failed("ResumeThread", Error::from_thread())),
                _ => Ok(()),
            });
        if let Err(text) = started {
            let _ = unsafe { TerminateProcess(process.hProcess, 1) };
            return Err(format!("the game was not started: {text}"));
        }

        if unsafe { WaitForSingleObject(process.hProcess, INFINITE) } != WAIT_OBJECT_0 {
            return Err(failed("waiting for the game", Error::from_thread()));
        }
        let mut code = 0;
        unsafe { GetExitCodeProcess(process.hProcess, &mut code) }
            .map_err(|e| failed("GetExitCodeProcess", e))?;
        eprintln!(
            "oxivr-launch: the game process has ended. If the game still runs, it started \
             another process; OxiVR does not follow those yet."
        );
        Ok(code)
    }

    fn create_suspended(game: &Path) -> Result<PROCESS_INFORMATION, String> {
        // Skip our own name and the game's path; the rest stays exactly as typed.
        let raw = unsafe { GetCommandLineW() };
        let arguments = after_first_argument(after_first_argument(unsafe { raw.as_wide() }));
        let application = HSTRING::from(game);
        let mut command_line: Vec<u16> = Vec::new();
        command_line.push(b'"'.into());
        command_line.extend_from_slice(&application);
        command_line.extend("\" ".encode_utf16());
        command_line.extend_from_slice(arguments);
        command_line.push(0);

        let folder = HSTRING::from(game.parent().unwrap_or(game));
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                &application,
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                // The game keeps the output that our caller redirected.
                true,
                CREATE_SUSPENDED,
                None,
                &folder,
                &startup,
                &mut process,
            )
        }
        .map_err(|e| {
            if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() {
                format!(
                    "{} asks for administrator rights; start oxivr-launch as administrator: {e}",
                    game.display()
                )
            } else {
                format!("cannot start {}: {e}", game.display())
            }
        })?;
        Ok(process)
    }

    /// Loads our DLL in the suspended game and checks that its hook is ready.
    fn inject(process: &PROCESS_INFORMATION, dll: &Path) -> Result<(), String> {
        let name = HSTRING::from(format!(r"Local\OxiVR-ready-{}", process.dwProcessId));
        let ready = unsafe { CreateEventW(None, true, false, &name) }
            .map_err(|e| failed("CreateEventW", e))?;

        // The game frees this memory when it ends.
        let path = HSTRING::from(dll);
        let size = (path.len() + 1) * size_of::<u16>();
        let remote = unsafe {
            VirtualAllocEx(
                process.hProcess,
                None,
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote.is_null() {
            return Err(failed("VirtualAllocEx", Error::from_thread()));
        }
        unsafe { WriteProcessMemory(process.hProcess, remote, path.as_ptr().cast(), size, None) }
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
        let thread = unsafe {
            CreateRemoteThread(process.hProcess, None, 0, start, Some(parameter), 0, None)
        }
        .map_err(|e| failed("CreateRemoteThread", e))?;

        wait_until_loaded(thread, process.hProcess)?;
        if unsafe { WaitForSingleObject(ready, 0) } != WAIT_OBJECT_0 {
            return Err(format!(
                "{} did not load or its hook failed; see %LOCALAPPDATA%\\OxiVR\\logs",
                dll.display()
            ));
        }
        Ok(())
    }

    fn wait_until_loaded(thread: HANDLE, game: HANDLE) -> Result<(), String> {
        let limit = STALL_LIMIT.as_millis() as u32;
        match unsafe { WaitForMultipleObjects(&[thread, game], false, limit) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(format!(
                "oxivr.dll did not load within {} s",
                STALL_LIMIT.as_secs()
            )),
            WAIT_FAILED => Err(failed("WaitForMultipleObjects", Error::from_thread())),
            _ => Err("the game ended while oxivr.dll was loading".to_owned()),
        }
    }

    fn failed(step: &str, error: Error) -> String {
        format!("{step} failed: {error}")
    }
}
