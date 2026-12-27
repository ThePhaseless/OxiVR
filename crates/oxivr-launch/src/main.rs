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
    use std::path::Path;

    use oxivr_core::names::{after_first_argument, ready_event};
    use oxivr_inject::inject;
    use windows::Win32::Foundation::{ERROR_ELEVATION_REQUIRED, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::GetBinaryTypeW;
    use windows::Win32::System::Environment::GetCommandLineW;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, CreateProcessW, GetExitCodeProcess, INFINITE, OpenEventW, OpenProcess,
        PROCESS_INFORMATION, PROCESS_SYNCHRONIZE, ResumeThread, STARTUPINFOW,
        SYNCHRONIZATION_SYNCHRONIZE, TerminateProcess, WaitForSingleObject,
    };
    use windows::core::{Error, HSTRING, Owned, PWSTR};

    /// `SCS_64BIT_BINARY` of the Windows headers.
    const BINARY_64_BIT: u32 = 6;

    /// Starts the game and returns its exit code, after every process with OxiVR in it has ended.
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
        let started = inject(process.hProcess, process.dwProcessId, &HSTRING::from(&*dll))
            .and_then(|()| create_job(process.hProcess))
            .and_then(|job| match unsafe { ResumeThread(process.hThread) } {
                u32::MAX => Err(failed("ResumeThread", Error::from_thread())),
                _ => Ok(job),
            });
        let job = match started {
            Ok(job) => job,
            Err(text) => {
                let _ = unsafe { TerminateProcess(process.hProcess, 1) };
                return Err(format!("the game was not started: {text}"));
            }
        };

        wait_for_end(process.hProcess)?;
        let mut code = 0;
        unsafe { GetExitCodeProcess(process.hProcess, &mut code) }
            .map_err(|e| failed("GetExitCodeProcess", e))?;
        wait_for_children(*job)?;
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

    /// Puts the suspended game into a job, which Windows then also gives to every process that the
    /// game starts. Closing the job ends none of them.
    fn create_job(game: HANDLE) -> Result<Owned<HANDLE>, String> {
        // SAFETY: the new handle belongs only to us.
        let job = unsafe { CreateJobObjectW(None, None).map(|h| Owned::new(h)) }
            .map_err(|e| failed("CreateJobObjectW", e))?;
        // Without this limit, a game that starts a process outside of its job would fail.
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        unsafe {
            SetInformationJobObject(
                *job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        }
        .map_err(|e| failed("SetInformationJobObject", e))?;
        unsafe { AssignProcessToJobObject(*job, game) }
            .map_err(|e| failed("AssignProcessToJobObject", e))?;
        Ok(job)
    }

    /// Waits until OxiVR is in no process of the job. Others, such as a VR runtime that the game
    /// started, do not count.
    fn wait_for_children(job: HANDLE) -> Result<(), String> {
        // A parent waits in its own CreateProcess call until OxiVR is ready in the child. So when a
        // process has ended, the next one can already be found.
        while let Some(process) = processes(job)?.into_iter().find_map(open_with_oxivr) {
            wait_for_end(*process)?;
        }
        Ok(())
    }

    /// The ids of all processes in the job.
    fn processes(job: HANDLE) -> Result<Vec<u32>, String> {
        /// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for more than one id.
        #[repr(C)]
        struct List {
            assigned: u32,
            listed: u32,
            ids: [usize; 1024],
        }
        let mut list = List {
            assigned: 0,
            listed: 0,
            ids: [0; 1024],
        };
        unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of::<List>() as u32,
                None,
            )
        }
        .map_err(|e| failed("QueryInformationJobObject", e))?;
        let ids = list.ids.iter().take(list.listed as usize);
        Ok(ids.map(|&id| id as u32).collect())
    }

    /// Opens the process for waiting, if OxiVR is in it.
    fn open_with_oxivr(id: u32) -> Option<Owned<HANDLE>> {
        let name = HSTRING::from(ready_event(id));
        // SAFETY: both new handles belong only to us. The event is closed at once, because it must
        // end together with its process.
        unsafe {
            drop(Owned::new(
                OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name).ok()?,
            ));
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id).ok()?;
            Some(Owned::new(process))
        }
    }

    fn wait_for_end(process: HANDLE) -> Result<(), String> {
        match unsafe { WaitForSingleObject(process, INFINITE) } {
            WAIT_OBJECT_0 => Ok(()),
            _ => Err(failed("waiting for the game", Error::from_thread())),
        }
    }

    fn failed(step: &str, error: Error) -> String {
        format!("{step} failed: {error}")
    }
}
