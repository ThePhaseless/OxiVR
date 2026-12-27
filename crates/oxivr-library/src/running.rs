//! Games that run: their programs, how far their start has come, their window and their end.

use std::path::Path;

use oxivr_core::abi::LOG_INFO;
use oxivr_core::log;
use oxivr_core::names::{STALL_LIMIT, Stage, blocked_event, game_job, in_folder, stage_event};
use oxivr_inject::image_path;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::JobObjects::{
    JobObjectBasicProcessIdList, OpenJobObjectW, QueryInformationJobObject,
};
use windows::Win32::System::SystemServices::JOB_OBJECT_QUERY;
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, ResetEvent, SYNCHRONIZATION_SYNCHRONIZE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
};
use windows::core::{BOOL, Error, HSTRING, Owned, Result as WinResult};

use crate::{start, system};

/// The events of one game: the four stages and `blocked`. They exist as long as anybody holds them.
pub struct Events {
    pub stages: [Owned<HANDLE>; start::STEPS],
    pub blocked: Owned<HANDLE>,
}

// SAFETY: a handle belongs to the whole process, and every thread may use and close it.
unsafe impl Send for Events {}

impl Events {
    /// Makes the events, or opens those that exist.
    pub fn open(job: &str) -> Result<Self, String> {
        let open = |name: String| {
            // SAFETY: the new handle belongs only to us.
            unsafe { CreateEventW(None, true, false, &HSTRING::from(&name)).map(|h| Owned::new(h)) }
                .map_err(|e| failed(&format!("CreateEventW for {name}"), e))
        };
        let [started, library, session, picture] =
            Stage::ALL.map(|stage| open(stage_event(job, stage)));
        Ok(Self {
            stages: [started?, library?, session?, picture?],
            blocked: open(blocked_event(job))?,
        })
    }

    /// How many steps are done.
    pub fn done(&self) -> usize {
        start::done(self.stages.each_ref().map(|event| is_signalled(**event)))
    }

    pub fn is_blocked(&self) -> bool {
        is_signalled(*self.blocked)
    }

    /// For a new start.
    pub fn reset(&self) {
        for event in self.stages.iter().chain([&self.blocked]) {
            // It cannot fail with a handle that `open` made.
            let _ = unsafe { ResetEvent(**event) };
        }
    }
}

/// What can be seen of a game that runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// How many steps are done.
    pub done: usize,
    pub is_blocked: bool,
    /// It shows a window. Asked only while this tells something, for `done` 1 to 3.
    pub has_window: bool,
}

/// The name of the job in which this game runs.
pub fn job_of(exe: &Path) -> Result<String, String> {
    let (volume, file) =
        system::file_id(exe).map_err(|e| format!("cannot open {}: {e}", exe.display()))?;
    Ok(game_job(volume, file))
}

/// The job of a game. `None`: the game does not run.
pub fn open_job(name: &str) -> WinResult<Option<Owned<HANDLE>>> {
    match unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, false, &HSTRING::from(name)) } {
        // SAFETY: the new handle belongs only to us.
        Ok(job) => Ok(Some(unsafe { Owned::new(job) })),
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        Err(e) => Err(e),
    }
}

/// How far the game has come. `None`: it does not run.
pub fn progress(exe: &Path, folder: &Path) -> Result<Option<Progress>, String> {
    let name = job_of(exe)?;
    let job = match open_job(&name) {
        Ok(None) => return Ok(None),
        Ok(job) => job,
        // It runs with more rights than we have.
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => None,
        Err(e) => return Err(failed("OpenJobObjectW", e)),
    };
    // Only opened, never made, and with the least right. An event that is missing or not for us
    // tells nothing.
    let is_set = |name: String| {
        let name = HSTRING::from(name);
        // SAFETY: the new handle belongs only to us.
        unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name).map(|h| Owned::new(h)) }
            .is_ok_and(|event| is_signalled(*event))
    };
    let done = start::done(Stage::ALL.map(|stage| is_set(stage_event(&name, stage))));
    let has_window = match &job {
        Some(job) if (1..start::STEPS).contains(&done) => main_window(**job, folder)?.is_some(),
        _ => false,
    };
    Ok(Some(Progress {
        done,
        is_blocked: is_set(blocked_event(&name)),
        has_window,
    }))
}

/// Ends all programs from the game's folder in this job. Others, such as a VR runtime or a browser
/// that the game started, live on. A game that does not run is no error.
pub fn end_programs(job: &str, folder: &Path) -> Result<(), String> {
    let Some(job) = open_job(job).map_err(|e| failed("OpenJobObjectW", e))? else {
        return Ok(());
    };
    // Again and again, because a program may have started another one meanwhile.
    loop {
        let programs = programs(*job, folder)?;
        if programs.is_empty() {
            return Ok(());
        }
        for (id, process) in &programs {
            end_program(*id, **process)
                .map_err(|text| format!("cannot end program {id}: {text}"))?;
        }
    }
}

/// `process` only waits. It keeps the id valid.
fn end_program(id: u32, process: HANDLE) -> Result<(), String> {
    // SAFETY: the new handle belongs only to us.
    let opened = unsafe { OpenProcess(PROCESS_TERMINATE, false, id).map(|h| Owned::new(h)) };
    let refusal = match opened {
        Ok(program) => unsafe { TerminateProcess(*program, 1) }.err(),
        Err(_) if is_signalled(process) => return Ok(()),
        Err(e) => return Err(failed("OpenProcess", e)),
    };
    // Windows also refuses to end a program that is already ending, and that one needs a moment
    // until Windows reports its end. So only the wait tells.
    match unsafe { WaitForSingleObject(process, STALL_LIMIT.as_millis() as u32) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err(match refusal {
            Some(e) => failed("TerminateProcess", e),
            None => format!("it still runs after {} s", STALL_LIMIT.as_secs()),
        }),
        _ => Err(failed("WaitForSingleObject", Error::from_thread())),
    }
}

/// Is this event set, or has this process ended?
fn is_signalled(handle: HANDLE) -> bool {
    unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 }
}

/// The programs from the game's folder in the job. The open handles keep the ids valid.
pub fn programs(job: HANDLE, folder: &Path) -> Result<Vec<(u32, Owned<HANDLE>)>, String> {
    let open = |id| {
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: the new handle belongs only to us.
        let process = unsafe { OpenProcess(rights, false, id).map(|h| Owned::new(h)) }.ok()?;
        in_folder(&image_path(*process).ok()?, folder).then_some((id, process))
    };
    Ok(processes(job)?.into_iter().filter_map(open).collect())
}

/// The ids of all processes in the job.
pub fn processes(job: HANDLE) -> Result<Vec<u32>, String> {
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

/// The uppermost visible window of the running game.
pub fn main_window(job: HANDLE, folder: &Path) -> Result<Option<HWND>, String> {
    struct Search {
        ids: Vec<u32>,
        found: Option<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` below passes this pointer, and nobody else uses it meanwhile.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut id = 0;
        let fits = unsafe {
            GetWindowThreadProcessId(window, Some(&mut id));
            search.ids.contains(&id)
                && IsWindowVisible(window).as_bool()
                && GetWindow(window, GW_OWNER).is_err()
        };
        if fits {
            search.found = Some(window);
        }
        // The first one is the uppermost.
        BOOL::from(!fits)
    }

    let programs = programs(job, folder)?;
    let mut search = Search {
        ids: programs.iter().map(|(id, _)| *id).collect(),
        found: None,
    };
    let result = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    // Stopping at a found window counts as an error too.
    match search.found {
        None => result.map(|()| None).map_err(|e| failed("EnumWindows", e)),
        found => Ok(found),
    }
}

/// Brings the window of the running game to the front. `false`: it has none.
pub fn show_window(job: HANDLE, folder: &Path) -> Result<bool, String> {
    let Some(window) = main_window(job, folder)? else {
        return Ok(false);
    };
    unsafe {
        if IsIconic(window).as_bool() {
            // Does not wait for a game that hangs.
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        if !SetForegroundWindow(window).as_bool() {
            log::write_file(
                LOG_INFO,
                "Windows did not let the game's window to the front",
            );
        }
    }
    Ok(true)
}

fn failed(step: &str, error: Error) -> String {
    format!("{step} failed: {error}")
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
    use windows::Win32::System::Threading::SetEvent;

    use super::*;

    fn test_job(test: &str) -> String {
        format!(r"Local\OxiVR-test-{}-{test}", std::process::id())
    }

    fn create_job(name: &str) -> Owned<HANDLE> {
        // SAFETY: the new handle belongs only to us.
        unsafe { Owned::new(CreateJobObjectW(None, &HSTRING::from(name)).unwrap()) }
    }

    /// A program that stands in for a game. It ends with the test.
    struct StandIn(Child);

    impl StandIn {
        /// `folder` is one of the two folders of Windows that hold this program.
        fn start(folder: &str, job: &Owned<HANDLE>) -> Self {
            let child = Command::new(windows_folder(folder).join("ping.exe"))
                .args(["-n", "60", "127.0.0.1"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let child = Self(child);
            unsafe { AssignProcessToJobObject(**job, HANDLE(child.0.as_raw_handle())) }.unwrap();
            child
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn windows_folder(folder: &str) -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(folder)
    }

    #[test]
    fn only_programs_of_the_folder_count() {
        let job = create_job(&test_job("programs"));
        let child = StandIn::start("System32", &job);
        let exe = image_path(HANDLE(child.0.as_raw_handle())).unwrap();
        let ids = |folder: &Path| -> Vec<u32> {
            let programs = programs(*job, folder).unwrap();
            programs.into_iter().map(|(id, _)| id).collect()
        };
        assert_eq!(ids(exe.parent().unwrap()), [child.0.id()]);
        assert!(ids(&std::env::temp_dir()).is_empty());
    }

    #[test]
    fn events_live_as_long_as_a_handle() {
        let name = test_job("events");
        let first = Events::open(&name).unwrap();
        let second = Events::open(&name).unwrap();
        assert_eq!((second.done(), second.is_blocked()), (0, false));
        unsafe {
            SetEvent(*first.stages[1]).unwrap();
            SetEvent(*first.blocked).unwrap();
        }
        drop(first);
        assert_eq!((second.done(), second.is_blocked()), (2, true));
        second.reset();
        assert_eq!((second.done(), second.is_blocked()), (0, false));
        unsafe { SetEvent(*second.stages[3]) }.unwrap();
        assert_eq!(second.done(), 4);
        drop(second);
        assert_eq!(Events::open(&name).unwrap().done(), 0);
    }

    #[test]
    fn progress_of_a_game() {
        let folder = windows_folder("System32");
        let exe = folder.join("ping.exe");
        assert_eq!(progress(&exe, &folder), Ok(None));

        let name = job_of(&exe).unwrap();
        let job = create_job(&name);
        let _child = StandIn::start("System32", &job);
        let running = |done, is_blocked| {
            Ok(Some(Progress {
                done,
                is_blocked,
                has_window: false,
            }))
        };
        assert_eq!(progress(&exe, &folder), running(0, false));
        let events = Events::open(&name).unwrap();
        unsafe { SetEvent(*events.stages[0]) }.unwrap();
        assert_eq!(progress(&exe, &folder), running(1, false));
        unsafe { SetEvent(*events.blocked) }.unwrap();
        assert_eq!(progress(&exe, &folder), running(1, true));
        drop(job);
        assert_eq!(progress(&exe, &folder), Ok(None));
    }

    #[test]
    fn the_end_of_a_game() {
        let name = test_job("end");
        let folder = windows_folder("System32");
        assert_eq!(end_programs(&name, &folder), Ok(()), "no such job");

        let job = create_job(&name);
        let mut game = StandIn::start("System32", &job);
        let mut other = StandIn::start("SysWOW64", &job);
        assert_eq!(end_programs(&name, &folder), Ok(()));
        assert!(game.0.try_wait().unwrap().is_some());
        assert!(other.0.try_wait().unwrap().is_none(), "it is not the game");
        // `game` still holds the handle of the program that has ended.
        assert_eq!(end_programs(&name, &folder), Ok(()));

        let mut ending = StandIn::start("System32", &job);
        ending.0.kill().unwrap();
        assert_eq!(end_programs(&name, &folder), Ok(()));
    }
}
