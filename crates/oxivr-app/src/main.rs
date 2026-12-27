//! The window with the player's games, and `--sync`, which enters them into SteamVR's library.

#![windows_subsystem = "windows"]

#[cfg(windows)]
mod pictures;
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
                window::message(None, &with_log(&text, language()), MB_ICONERROR);
                1
            }
        },
        [argument] if argument == "--sync" => sync::run(),
        _ => {
            write_file(LOG_ERROR, &format!("unknown arguments: {arguments:?}"));
            let text = Label::BadArguments.text(language());
            window::message(None, text, MB_ICONERROR);
            1
        }
    };
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {}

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
