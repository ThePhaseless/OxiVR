//! `--sync` looks for the games and enters them into SteamVR's library. `--unregister` takes them
//! out again, and `--forget` takes out manifests of the old program.

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::sync::mpsc;
use std::time::Duration;
use std::{fs, thread};

use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::log::{use_file, write_file};
use oxivr_core::names::STALL_LIMIT;
use oxivr_library::files::{Known, Player, SYNC_LOG, replace};
use oxivr_library::games::{Scan, Scanner};
use oxivr_library::openvr::{Connection, SteamVr};
use oxivr_library::steamvr::MANIFEST;
use oxivr_library::{old, steamvr, system};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// The exit codes.
pub const DONE: i32 = 0;
pub const FAILED: i32 = 1;
/// Try again while SteamVR runs.
pub const NOT_YET: i32 = 2;

enum Fault {
    NotYet(String),
    Failed(String),
}

impl From<String> for Fault {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

pub fn run() -> i32 {
    // SteamVR and the window may start us at the same time.
    let _mutex = match crate::take_mutex(r"Local\OxiVR-sync", STALL_LIMIT) {
        Ok(Some(mutex)) => mutex,
        // The other run has `SYNC_LOG`, so this goes to the usual log.
        Ok(None) => {
            write_file(LOG_ERROR, "another --sync still runs");
            return NOT_YET;
        }
        Err(text) => {
            write_file(LOG_ERROR, &text);
            return FAILED;
        }
    };
    use_file(SYNC_LOG);
    match sync() {
        Ok(()) => {
            write_file(LOG_INFO, "SteamVR has the list of games");
            DONE
        }
        Err(Fault::NotYet(text)) => {
            write_file(LOG_INFO, &format!("not entered into SteamVR yet: {text}"));
            NOT_YET
        }
        Err(Fault::Failed(text)) => {
            write_file(LOG_ERROR, &text);
            FAILED
        }
    }
}

/// For the uninstaller: takes OxiVR out of a running SteamVR and deletes what SteamVR keeps about
/// our games. A step that fails is logged and does not stop the next one.
pub fn unregister() -> i32 {
    // A `--sync` that still runs would enter everything again.
    let mutex = crate::take_mutex(r"Local\OxiVR-sync", STALL_LIMIT)
        .and_then(|mutex| mutex.ok_or_else(|| "a --sync still runs".to_owned()));
    let mutex = logged(mutex);
    let left = within(STALL_LIMIT, || logged(leave_steamvr()).is_some());
    let deleted = logged(delete_our_state());
    match left {
        None => give_up(FAILED),
        Some(true) if mutex.is_some() && deleted.is_some() => DONE,
        Some(_) => FAILED,
    }
}

fn leave_steamvr() -> Result<(), String> {
    let manifest = system::data_folder()?.join(MANIFEST);
    match SteamVr::connect()? {
        Connection::Ready(steamvr) => all([
            steamvr.no_auto_launch(),
            steamvr.remove(&manifest.to_string_lossy()),
        ]),
        // It drops a manifest that is gone at its next start.
        Connection::NotYet(text) => {
            write_file(LOG_INFO, &format!("SteamVR was not asked: {text}"));
            Ok(())
        }
    }
}

/// Deletes the files that SteamVR keeps for each of our games.
fn delete_our_state() -> Result<(), String> {
    let Some(config) = system::steamvr_config()? else {
        return Ok(());
    };
    let folder = config.join("vrappconfig");
    let cannot_list = |e| format!("cannot list {}: {e}", folder.display());
    let files = match fs::read_dir(&folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        files => files.map_err(cannot_list)?,
    };
    all(files.map(|file| {
        let file = file.map_err(cannot_list)?;
        if !steamvr::is_our_state(&file.file_name().to_string_lossy()) {
            return Ok(());
        }
        let path = file.path();
        fs::remove_file(&path).map_err(|e| format!("cannot delete {}: {e}", path.display()))
    }))
}

/// For the move, after a click of the player: takes these manifests of the old program off
/// SteamVR's list. One that is no longer there counts as done.
pub fn forget(manifests: &[OsString]) -> i32 {
    let manifests: Vec<String> = manifests
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    match within(STALL_LIMIT, move || forget_all(&manifests)) {
        Some(Ok(())) => {
            write_file(LOG_INFO, "SteamVR has no entries of the old program");
            DONE
        }
        Some(Err(Fault::NotYet(text))) => {
            write_file(LOG_ERROR, &text);
            NOT_YET
        }
        Some(Err(Fault::Failed(text))) => {
            write_file(LOG_ERROR, &text);
            FAILED
        }
        None => give_up(NOT_YET),
    }
}

fn forget_all(manifests: &[String]) -> Result<(), Fault> {
    let steamvr = match SteamVr::connect_even_if_off()? {
        Connection::Ready(steamvr) => steamvr,
        Connection::NotYet(text) => return Err(Fault::NotYet(text)),
    };
    // Read again, so that nothing else is removed.
    Ok(all(manifests.iter().map(
        |path| match old::is_listed_manifest(path)? {
            true => steamvr.remove(path),
            false => Ok(()),
        },
    ))?)
}

/// Does the work in a thread and waits for its answer. `None` when the time is over or the work
/// broke down.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(work()));
    receiver.recv_timeout(limit).ok()
}

/// Ends this process although SteamVR's library is stuck. An ordinary end can wait for it.
fn give_up(code: i32) -> ! {
    write_file(LOG_ERROR, "SteamVR gave no answer");
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::exit(code)
}

fn logged<T>(result: Result<T, String>) -> Option<T> {
    result.inspect_err(|text| write_file(LOG_ERROR, text)).ok()
}

/// Goes through all of them and puts the errors into one text.
fn all(results: impl IntoIterator<Item = Result<(), String>>) -> Result<(), String> {
    let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
    match errors.is_empty() {
        true => Ok(()),
        false => Err(errors.join("; ")),
    }
}

fn sync() -> Result<(), Fault> {
    let folder = system::data_folder()?;
    let known = Known::load(&folder).unwrap_or_else(|text| {
        write_file(LOG_ERROR, &text);
        Vec::new()
    });
    // Before anything is written: without the player's data SteamVR would forget the added games.
    let player = Player::load(&folder)?;
    let scan = scan(&mut Scanner::new(system::describe), &known, &player)?;
    for problem in &scan.problems {
        write_file(LOG_ERROR, problem);
    }
    write_file(LOG_INFO, &format!("{} games", scan.games.len()));

    let own = std::env::current_exe().map_err(|e| format!("cannot find my own file: {e}"))?;
    let launcher = own.with_file_name("oxivr-launch.exe");
    let manifest = folder.join(MANIFEST);
    let known: Vec<Known> = scan.games.iter().map(Known::from).collect();
    Known::save(&folder, &known).map_err(|e| not_written("games.json", e))?;
    replace(&manifest, &steamvr::manifest(&scan.games, &launcher, &own))
        .map_err(|e| not_written(MANIFEST, e))?;

    match SteamVr::connect()? {
        Connection::Ready(steamvr) => Ok(steamvr.register(&manifest)?),
        Connection::NotYet(text) => Err(Fault::NotYet(text)),
    }
}

fn not_written(name: &str, error: io::Error) -> Fault {
    let text = format!("cannot write {name}: {error}");
    match error.kind() {
        // SteamVR or an antivirus program reads the file at this moment.
        ErrorKind::ResourceBusy => Fault::NotYet(text),
        _ => Fault::Failed(text),
    }
}

/// Looks for the games in the libraries that Windows knows now.
pub fn scan(scanner: &mut Scanner, known: &[Known], player: &Player) -> Result<Scan, String> {
    let (libraries, problems) = system::libraries()?;
    let base = system::base();
    let assets = base.as_ref().ok().and_then(Option::as_deref);
    let assets = assets.map(system::assets);
    let mut scan = scanner.scan(&libraries, assets.as_deref(), known, player);
    scan.problems.extend(problems);
    // Without this folder only the covers are missing.
    scan.problems.extend(base.err());
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stuck_work_is_left_alone() {
        let (sender, receiver) = mpsc::channel::<()>();
        assert_eq!(within(Duration::ZERO, move || receiver.recv()), None);
        drop(sender);
        assert_eq!(within(STALL_LIMIT, || 7), Some(7));
    }

    #[test]
    fn an_error_does_not_stop_the_rest() {
        let mut asked = 0;
        let results = [Err("a"), Ok(()), Err("b")].map(|result| result.map_err(str::to_owned));
        let result = all(results.into_iter().inspect(|_| asked += 1));
        assert_eq!((result, asked), (Err("a; b".to_owned()), 3));
        assert_eq!(all([Ok(())]), Ok(()));
    }

    #[test]
    fn a_busy_file_is_tried_again() {
        let fault = |kind| not_written("a", io::Error::from(kind));
        assert!(matches!(fault(ErrorKind::ResourceBusy), Fault::NotYet(_)));
        for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied] {
            assert!(matches!(fault(kind), Fault::Failed(_)));
        }
    }
}
