//! `--sync`: looks for the games and enters them into SteamVR's library.

use std::io::{self, ErrorKind};

use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
use oxivr_core::log::{use_file, write_file};
use oxivr_core::names::STALL_LIMIT;
use oxivr_library::files::{Known, Player, SYNC_LOG, replace};
use oxivr_library::games::{Scan, Scanner};
use oxivr_library::openvr::{Connection, SteamVr};
use oxivr_library::{steamvr, system};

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
    let manifest = folder.join("oxivr.vrmanifest");
    let known: Vec<Known> = scan.games.iter().map(Known::from).collect();
    Known::save(&folder, &known).map_err(|e| not_written("games.json", e))?;
    replace(&manifest, &steamvr::manifest(&scan.games, &launcher, &own))
        .map_err(|e| not_written("oxivr.vrmanifest", e))?;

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
    fn a_busy_file_is_tried_again() {
        let fault = |kind| not_written("a", io::Error::from(kind));
        assert!(matches!(fault(ErrorKind::ResourceBusy), Fault::NotYet(_)));
        for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied] {
            assert!(matches!(fault(kind), Fault::Failed(_)));
        }
    }
}
