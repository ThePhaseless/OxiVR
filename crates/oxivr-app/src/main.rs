//! The window with the player's games, `--sync`, which enters them into SteamVR's library,
//! `--unregister`, which takes them out again for the uninstaller, `--forget`, which takes entries
//! of the old program out of it, and `--headset`, which asks the OpenXR runtime for a headset.

#![windows_subsystem = "windows"]

#[cfg(windows)]
mod card;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod moving;
#[cfg(windows)]
mod pictures;
#[cfg(windows)]
mod shelf;
#[cfg(windows)]
mod sync;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    use oxivr_core::abi::LOG_ERROR;
    use oxivr_core::log::write_file;
    use oxivr_library::system::language;
    use oxivr_library::texts::Label;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR;

    // A program without a console has no other place for it.
    std::panic::set_hook(Box::new(|info| write_file(LOG_ERROR, &info.to_string())));

    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let code = match arguments.as_slice() {
        [] => match window::run() {
            Ok(()) => 0,
            Err(text) => {
                write_file(LOG_ERROR, &text);
                window::message(&with_log(&text, language()), MB_ICONERROR);
                1
            }
        },
        [argument] if argument == "--sync" => {
            delete_old_logs();
            sync::run()
        }
        [argument] if argument == "--unregister" => sync::unregister(),
        [argument, manifests @ ..] if argument == "--forget" && !manifests.is_empty() => {
            sync::forget(manifests)
        }
        [argument] if argument == "--headset" => headset(),
        _ => {
            write_file(LOG_ERROR, &format!("unknown arguments: {arguments:?}"));
            let text = Label::BadArguments.text(language());
            window::message(text, MB_ICONERROR);
            1
        }
    };
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {}

/// The exit codes of `--headset`. Any other one means that the question failed.
#[cfg(windows)]
const HEADSET_ON: i32 = 0;
#[cfg(windows)]
const HEADSET_OUT: i32 = 1;

/// `--headset`: asks once, in a process that a broken runtime may take down.
#[cfg(windows)]
fn headset() -> i32 {
    use oxivr_core::abi::{LOG_ERROR, LOG_INFO};
    use oxivr_core::log::{use_file, write_file};
    use oxivr_library::files::HEADSET_LOG;
    use windows::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };

    // Before the first line, so that every question empties the one file.
    use_file(HEADSET_LOG);
    // Otherwise a runtime that crashes or misses a library shows a box with every question.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    match oxivr_library::headset::ask() {
        Ok(true) => {
            write_file(LOG_INFO, "a headset is connected");
            HEADSET_ON
        }
        Ok(false) => {
            write_file(LOG_INFO, "no headset is connected");
            HEADSET_OUT
        }
        Err(text) => {
            write_file(LOG_ERROR, &text);
            2
        }
    }
}

/// Deletes the logs of single processes but for the newest. One that is in use stays.
#[cfg(windows)]
fn delete_old_logs() {
    use std::os::windows::fs::OpenOptionsExt;

    use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE};

    let folder = oxivr_core::log::folder().unwrap_or_default();
    let logs = std::fs::read_dir(&folder).into_iter().flatten().flatten();
    let logs = logs.filter_map(|entry| {
        // The times in the list of a folder are old while a file is open.
        let time = std::fs::metadata(entry.path()).ok()?.modified().ok()?;
        Some((entry.file_name().into_string().ok()?, time))
    });
    for name in oxivr_library::files::old_logs(logs.collect()) {
        // Shared with nobody, so it fails for a log that a program still writes. An ordinary
        // delete would take that one away too.
        let _ = std::fs::OpenOptions::new()
            .access_mode(DELETE.0)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(folder.join(name));
    }
}

/// The text with the path of our own log below it. The window never shows that log.
#[cfg(windows)]
fn with_log(text: &str, language: oxivr_library::texts::Language) -> String {
    let log = oxivr_core::log::folder().unwrap_or_default().join(format!(
        "{}-{}.log",
        own_name(),
        std::process::id()
    ));
    let hint = oxivr_library::texts::log_hint(&log.to_string_lossy(), language);
    format!("{text}\n\n{hint}")
}

/// The name of our exe without `.exe`. The package renames the file.
#[cfg(windows)]
fn own_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.file_stem()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// Takes the named mutex until this process ends. `None` when another process still has it after
/// this time.
#[cfg(windows)]
fn take_mutex(
    name: &str,
    limit: std::time::Duration,
) -> Result<Option<windows::core::Owned<windows::Win32::Foundation::HANDLE>>, String> {
    use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    use windows::core::{Error, HSTRING, Owned};

    // SAFETY: the new handle belongs only to us.
    let mutex = unsafe { CreateMutexW(None, false, &HSTRING::from(name)).map(|h| Owned::new(h)) }
        .map_err(|e| format!("cannot create {name}: {e}"))?;
    match unsafe { WaitForSingleObject(*mutex, limit.as_millis() as u32) } {
        // Abandoned: the process that had it has ended.
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Some(mutex)),
        WAIT_TIMEOUT => Ok(None),
        _ => Err(format!("cannot wait for {name}: {}", Error::from_thread())),
    }
}
