//! Finds what Revive or Revived has left on this computer, and removes its `hook.cmd` entries.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_UNSUPPORTED_TYPE, HANDLE, HWND,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_ROUTINE_FLAGS,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegQueryInfoKeyW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW, SHGetKnownFolderPath, SLGP_RAWPATH, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{Error, HSTRING, Interface, Owned, PCWSTR, Result as WinResult, w};

use crate::revive::{self, Found, Hook, Old};
use crate::steamvr::listed;
use crate::system::{
    file_id, is, open_key, registry_text, steamvr_config, steamvr_folder, subkeys, until_zero,
};

const FOLDER: &str = r"Software\Revive";
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Revive";
const OPTIONS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";

/// Looks for the old program and changes nothing. What is left out for a reason worth knowing goes
/// to `problems`.
pub fn find(problems: &mut Vec<String>) -> Result<Old, String> {
    let views = [RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY];

    let mut folders = Vec::new();
    for (root, view) in [
        (HKEY_LOCAL_MACHINE, views[0]),
        (HKEY_LOCAL_MACHINE, views[1]),
        (HKEY_CURRENT_USER, views[1]),
    ] {
        let folder = text(root, FOLDER, "", view)?.map(PathBuf::from);
        folders.extend(folder.filter(|folder| has_injector(folder)));
    }

    let mut manifests = Vec::new();
    for path in listed_manifests()? {
        match is_manifest(Path::new(&path)) {
            Ok(true) => {
                folders.extend(Path::new(&path).parent().map(Path::to_owned));
                manifests.push(path);
            }
            Ok(false) => {}
            Err(text) => problems.push(text),
        }
    }

    let mut hooks = Vec::new();
    let options = subkeys(HKEY_LOCAL_MACHINE, OPTIONS)
        .map_err(|e| format!("cannot list the hook.cmd entries: {e}"))?;
    for exe in options {
        // Windows lets nobody read the entries of some of its own programs.
        let key = open_key(
            HKEY_LOCAL_MACHINE,
            &format!(r"{OPTIONS}\{exe}"),
            KEY_QUERY_VALUE,
        );
        if key.is_err_and(|e| is(&e, ERROR_ACCESS_DENIED)) {
            continue;
        }
        match is_hooked(&exe) {
            Ok(true) if revive::is_removable(&exe) => hooks.push(exe),
            Ok(true) => problems.push(format!("cannot remove the hook.cmd entry of {exe:?}")),
            Ok(false) => {}
            Err(text) => problems.push(text),
        }
    }

    // A desktop on a server that is away must not hide the rest.
    let games = in_apartment(games).unwrap_or_else(|text| {
        problems.push(text);
        Vec::new()
    });

    let mut title = None;
    let mut uninstaller = None;
    for view in views {
        let text = |value| text(HKEY_LOCAL_MACHINE, UNINSTALL, value, view);
        title = title.or(text("DisplayName")?);
        uninstaller = uninstaller.or(text("UninstallString")?
            .and_then(|command| revive::uninstaller(&command))
            .filter(|program| lies_in(program, &folders)));
    }
    let is_revived = match title {
        Some(title) => title.starts_with("Revived"),
        None => folders.iter().any(|folder| {
            let name = folder.file_name().unwrap_or_default();
            name.to_string_lossy().to_lowercase().contains("revived")
        }),
    };
    let name = if is_revived { "Revived" } else { "Revive" };
    Ok(Old {
        name: name.to_owned(),
        games,
        hooks,
        manifests,
        uninstaller,
    })
}

/// Whether SteamVR lists this manifest and it comes from the old program.
pub fn is_listed_manifest(path: &str) -> Result<bool, String> {
    let is_listed = listed_manifests()?.iter().any(|listed| listed == path);
    Ok(is_listed && is_manifest(Path::new(path))?)
}

/// Removes these `hook.cmd` entries, for which Windows asks the player in front of the window
/// `owner`. Entries that are gone or no longer from `hook.cmd` count as done.
pub fn remove_hooks(hooks: &[String], owner: isize) -> Result<(), String> {
    let mut left = Vec::new();
    for exe in hooks {
        if is_hooked(exe)? {
            left.push(Hook {
                exe: exe.clone(),
                is_whole_key: is_only_debugger(exe)
                    .map_err(|e| format!("cannot read the hook.cmd entry of {exe}: {e}"))?,
            });
        }
    }
    let system = system_folder()?;
    if let Some(arguments) = revive::unhook_command(&system, &left) {
        let program = Path::new(&system).join("cmd.exe");
        in_apartment(|| {
            let process = start(&program, w!("runas"), &arguments, SW_HIDE, owner)?
                .ok_or("the player did not allow to remove the hook.cmd entries")?;
            // How it ended does not matter, because the entries are read again.
            unsafe { WaitForSingleObject(*process, INFINITE) };
            Ok(())
        })?;
    }
    let mut stayed = Vec::new();
    for hook in left {
        if is_hooked(&hook.exe)? {
            stayed.push(hook.exe);
        }
    }
    if stayed.is_empty() {
        return Ok(());
    }
    Err(format!("hook.cmd entries stayed: {}", stayed.join(", ")))
}

/// Starts the uninstaller of the old program, which asks for its rights itself. A refusal of the
/// player is no error.
pub fn uninstall(program: &Path, owner: isize) -> Result<(), String> {
    in_apartment(|| start(program, w!("open"), "", SW_SHOWNORMAL, owner).map(drop))
}

/// A text of the registry. A value of another type is not from the old program, so it is `None`.
fn text(
    root: HKEY,
    key: &str,
    value: &str,
    view: REG_ROUTINE_FLAGS,
) -> Result<Option<String>, String> {
    match registry_text(root, key, value, view) {
        Err(e) if is(&e, ERROR_UNSUPPORTED_TYPE) => Ok(None),
        text => text.map_err(|e| format!("cannot read {value:?} of {key}: {e}")),
    }
}

fn has_injector(folder: &Path) -> bool {
    folder.is_absolute()
        && ["ReviveInjector.exe", r"Revive\ReviveInjector_x64.exe"]
            .iter()
            .any(|injector| folder.join(injector).is_file())
}

/// Whether the program is a file directly in one of the folders, however the paths are written.
fn lies_in(program: &Path, folders: &[PathBuf]) -> bool {
    let (Some(name), Ok(id)) = (program.file_name(), file_id(program)) else {
        return false;
    };
    let mut folders = folders.iter();
    program.is_absolute()
        && folders.any(|folder| file_id(&folder.join(name)).is_ok_and(|other| other == id))
}

/// The manifests on SteamVR's list. There are none without SteamVR, although its list can outlive
/// it, because only SteamVR can take them off.
fn listed_manifests() -> Result<Vec<String>, String> {
    if steamvr_folder()?.is_none() {
        return Ok(Vec::new());
    }
    let Some(config) = steamvr_config()? else {
        return Ok(Vec::new());
    };
    Ok(listed(
        &read(&config.join("appconfig.json"))?.unwrap_or_default(),
    ))
}

/// Whether this file is a manifest of the old program and lies in its folder.
fn is_manifest(path: &Path) -> Result<bool, String> {
    let (Some(folder), Some(file)) = (path.parent(), path.file_name().and_then(|f| f.to_str()))
    else {
        return Ok(false);
    };
    // The name alone first, so no other manifest is opened.
    if !revive::is_manifest(file, "") || !has_injector(folder) {
        return Ok(false);
    }
    Ok(read(path)?.is_some_and(|text| revive::is_manifest(file, &text)))
}

/// `None`: there is no such file.
fn read(file: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

fn is_hooked(exe: &str) -> Result<bool, String> {
    let key = format!(r"{OPTIONS}\{exe}");
    let debugger = text(HKEY_LOCAL_MACHINE, &key, "Debugger", RRF_SUBKEY_WOW6464KEY)?;
    Ok(debugger.is_some_and(|debugger| revive::is_hook(&debugger)))
}

/// Whether the key of an exe that has a `Debugger` holds nothing else.
fn is_only_debugger(exe: &str) -> WinResult<bool> {
    let key = format!(r"{OPTIONS}\{exe}");
    let Some(key) = open_key(HKEY_LOCAL_MACHINE, &key, KEY_QUERY_VALUE)? else {
        return Ok(false);
    };
    let (mut keys, mut values) = (0, 0);
    unsafe {
        RegQueryInfoKeyW(
            *key,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    }
    .ok()?;
    Ok(keys == 0 && values == 1)
}

/// The games of the links on the desktop. A link that cannot be read is left out.
fn games() -> Result<Vec<Found>, String> {
    let no_desktop = |e: &dyn std::fmt::Display| format!("cannot look at the desktop: {e}");
    let desktop = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .map_err(|e| no_desktop(&e))?;
        let desktop = PathBuf::from(path.to_hstring().to_os_string());
        CoTaskMemFree(Some(path.0.cast()));
        desktop
    };
    let mut games = Vec::new();
    for entry in fs::read_dir(desktop).map_err(|e| no_desktop(&e))? {
        let link = entry.map_err(|e| no_desktop(&e))?.path();
        let is_link = |end: &std::ffi::OsStr| end.eq_ignore_ascii_case("lnk");
        if !link.extension().is_some_and(is_link) {
            continue;
        }
        if let Ok((target, arguments)) = read_link(&link)
            && revive::is_injector(&target)
        {
            let name = link.file_stem().unwrap_or_default().to_string_lossy();
            games.extend(revive::game_of(&name, &arguments));
        }
    }
    Ok(games)
}

/// The target and the arguments as the link has them. Windows does not look for a lost target.
fn read_link(link: &Path) -> WinResult<(String, String)> {
    // The longest text of Windows.
    let mut buffer = vec![0u16; 32768];
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shell.cast()?;
        file.Load(&HSTRING::from(link), STGM_READ)?;
        shell.GetPath(&mut buffer, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let target = until_zero(&buffer);
        buffer.fill(0);
        shell.GetArguments(&mut buffer)?;
        Ok((target, until_zero(&buffer)))
    }
}

/// Runs the work in a thread of its own, as the shell of Windows needs it.
fn in_apartment<T: Send>(work: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    let run = || {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| format!("cannot use the shell of Windows: {e}"))?;
        let result = work();
        unsafe { CoUninitialize() };
        result
    };
    thread::scope(|scope| scope.spawn(run).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Starts a program as the shell does. `None`: the player has refused it. The process is empty
/// when the shell names none.
fn start(
    program: &Path,
    verb: PCWSTR,
    arguments: &str,
    show: SHOW_WINDOW_CMD,
    owner: isize,
) -> Result<Option<Owned<HANDLE>>, String> {
    let (file, arguments) = (HSTRING::from(program), HSTRING::from(arguments));
    // Not our own folder, which could not be removed while the program runs.
    let folder = HSTRING::from(system_folder()?);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // This thread has no message loop and ends soon.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND(owner as _),
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: show.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        // SAFETY: the new handle belongs only to us.
        Ok(()) => Ok(Some(unsafe { Owned::new(info.hProcess) })),
        Err(e) if is(&e, ERROR_CANCELLED) => Ok(None),
        Err(e) => Err(format!("cannot start {}: {e}", program.display())),
    }
}

/// The folder with `cmd.exe` and `reg.exe`.
fn system_folder() -> Result<String, String> {
    // The folder of Windows is never longer than this.
    let mut folder = [0u16; 260];
    if unsafe { GetSystemDirectoryW(Some(&mut folder)) } == 0 {
        let e = Error::from_thread();
        return Err(format!("cannot find the folder of Windows: {e}"));
    }
    Ok(until_zero(&folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    #[test]
    fn looking_works() {
        find(&mut Vec::new()).unwrap();
        assert_eq!(
            is_listed_manifest(r"C:\oxivr-none\app.vrmanifest"),
            Ok(false)
        );
        remove_hooks(&["oxivr-no-such-game.exe".to_owned()], 0).unwrap();
    }

    #[test]
    fn links() {
        let temp = Temp::new("links");
        let link = temp.join("Moja gra ż.lnk");
        let target = r"C:\oxivr none\ReviveInjector.exe";
        let arguments = r#"/openxr "D:/Moje gry/ż b.exe""#;
        let read = in_apartment(|| {
            let made = || unsafe {
                let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                shell.SetPath(&HSTRING::from(target))?;
                shell.SetArguments(&HSTRING::from(arguments))?;
                shell
                    .cast::<IPersistFile>()?
                    .Save(&HSTRING::from(link.as_path()), true)
            };
            made().unwrap();
            assert!(read_link(&temp.write("broken.lnk", "no link")).is_err());
            read_link(&link).map_err(|e| e.to_string())
        });
        assert_eq!(read, Ok((target.to_owned(), arguments.to_owned())));
    }

    #[test]
    fn manifests_need_the_injector_beside_them() {
        let temp = Temp::new("old_manifests");
        let own = r#"{"applications":[{"app_key":"revive.a"}]}"#;
        for (injector, is_old) in [
            (r"new\ReviveInjector.exe", true),
            (r"before\Revive\ReviveInjector_x64.exe", true),
            (r"other\a.exe", false),
        ] {
            let folder = temp.join(injector.split('\\').next().unwrap());
            temp.write(injector, "");
            let manifest = folder.join("app.vrmanifest");
            assert_eq!(is_manifest(&manifest), Ok(false), "{injector}: missing");
            for (text, is_own) in [(own, true), ("", true), ("{}", false)] {
                fs::write(&manifest, text).unwrap();
                assert_eq!(is_manifest(&manifest), Ok(is_old && is_own), "{injector}");
            }
        }
        assert_eq!(is_manifest(Path::new("app.vrmanifest")), Ok(false));
    }

    #[test]
    fn uninstallers_lie_in_the_folder() {
        let temp = Temp::new("old_uninstallers");
        let program = temp.write(r"Revive\Uninstall.exe", "");
        let folders = [temp.join("REVIVE")];
        assert!(lies_in(&program, &folders));
        assert!(!lies_in(&program.with_file_name("none.exe"), &folders));
        assert!(!lies_in(&program, &[temp.to_path_buf()]));
        // The same name elsewhere is another file.
        assert!(!lies_in(&temp.write(r"other\Uninstall.exe", ""), &folders));
    }
}
