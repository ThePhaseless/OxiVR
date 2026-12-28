//! What we ask Windows: where the games are, what an exe says about itself, and what runs.

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};

use oxivr_inject::image_path;
use windows::Win32::Foundation::{
    ERROR_DEV_NOT_EXIST, ERROR_DEVICE_NOT_CONNECTED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA,
    ERROR_NO_MORE_FILES, ERROR_NO_MORE_ITEMS, ERROR_NO_SUCH_DEVICE, ERROR_NOT_READY,
    ERROR_PATH_NOT_FOUND, ERROR_SERVICE_DOES_NOT_EXIST, HANDLE, WIN32_ERROR,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetBinaryTypeW, GetFileInformationByHandle,
    GetFileVersionInfoSizeW, GetFileVersionInfoW, GetVolumePathNamesForVolumeNameW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
    LoadResource, LockResource, SizeofResource,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
    KEY_WOW64_64KEY, REG_DWORD, REG_ROUTINE_FLAGS, REG_SAM_FLAGS, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegEnumKeyExW, RegEnumValueW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Services::{
    OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_STATUS,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::SystemServices::{
    SECURITY_MANDATORY_MEDIUM_RID, TIME_ZONE_ID_DAYLIGHT, TIME_ZONE_ID_STANDARD,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::core::{Error, HSTRING, Owned, PCWSTR, PWSTR, Result as WinResult};

use crate::games::{Library, Program, volume_and_rest};
use crate::runtimes::{self, Runtime};
use crate::steamvr::{config_folder, runtime_folder};
use crate::texts::{Language, Meta};

const LIBRARIES: &str = r"Software\Oculus VR, LLC\Oculus\Libraries";
const OCULUS: &str = r"SOFTWARE\Oculus VR, LLC\Oculus";
const OPENXR: &str = r"SOFTWARE\Khronos\OpenXR\1";

/// `RT_RCDATA`, `SCS_32BIT_BINARY` and `SCS_64BIT_BINARY` of the Windows headers.
const RT_RCDATA: PCWSTR = PCWSTR(10 as _);
pub const BINARY_32_BIT: u32 = 0;
pub const BINARY_64_BIT: u32 = 6;

/// The starter program that Unreal Engine puts beside a game keeps the path of the real exe here.
const REAL_EXE: PCWSTR = PCWSTR(201 as _);

/// A text of the registry. `view` is `RRF_SUBKEY_WOW6432KEY` or `RRF_SUBKEY_WOW6464KEY`. `None`
/// when the key or the value is missing or the text is empty; a value of another type is an error.
pub fn registry_text(
    root: HKEY,
    key: &str,
    value: &str,
    view: REG_ROUTINE_FLAGS,
) -> WinResult<Option<String>> {
    let (key, value) = (HSTRING::from(key), HSTRING::from(value));
    let mut buffer = vec![0u16; 512];
    loop {
        let mut size = (buffer.len() * size_of::<u16>()) as u32;
        let result = unsafe {
            RegGetValueW(
                root,
                &key,
                &value,
                RRF_RT_REG_SZ | view,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        match result {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => buffer.resize(buffer.len() * 2, 0),
            result => {
                result.ok()?;
                return Ok(Some(until_zero(&buffer)).filter(|text| !text.is_empty()));
            }
        }
    }
}

/// The library folders of Meta's app, and what went wrong with single ones. Without the app there
/// are none.
pub fn libraries() -> Result<(Vec<Library>, Vec<String>), String> {
    let ids = subkeys(HKEY_CURRENT_USER, LIBRARIES)
        .map_err(|e| format!("cannot list the libraries in the registry: {e}"))?;
    let mut problems = Vec::new();
    let libraries = ids.into_iter().map(|id| {
        // One bad library must not hide the games of the others.
        let root = library_root(&id).unwrap_or_else(|text| {
            problems.push(text);
            None
        });
        Library { id, root }
    });
    let libraries = libraries.collect();
    Ok((libraries, problems))
}

fn library_root(id: &str) -> Result<Option<PathBuf>, String> {
    let text = |value| {
        let key = format!(r"{LIBRARIES}\{id}");
        registry_text(HKEY_CURRENT_USER, &key, value, RRF_SUBKEY_WOW6464KEY)
            .map_err(|e| format!("cannot read {value} of the library {id}: {e}"))
    };
    let path = match text("Path")? {
        None => text("OriginalPath")?,
        path => path,
    };
    match path {
        None => Ok(None),
        Some(path) => {
            on_a_drive(&path).map_err(|e| format!("cannot find the volume of {path}: {e}"))
        }
    }
}

/// A key in the 64-bit view. `None`: there is no such key.
pub(crate) fn open_key(
    root: HKEY,
    key: &str,
    access: REG_SAM_FLAGS,
) -> WinResult<Option<Owned<HKEY>>> {
    let mut opened = HKEY::default();
    let access = access | KEY_WOW64_64KEY;
    match unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, access, &mut opened) } {
        ERROR_FILE_NOT_FOUND => Ok(None),
        result => {
            result.ok()?;
            // SAFETY: the new handle belongs only to us.
            Ok(Some(unsafe { Owned::new(opened) }))
        }
    }
}

/// The values of a key that are numbers of 32 bits, with their names.
fn numbers(root: HKEY, key: &str) -> WinResult<Vec<(String, u32)>> {
    let Some(opened) = open_key(root, key, KEY_QUERY_VALUE)? else {
        return Ok(Vec::new());
    };
    let mut numbers = Vec::new();
    // The name of a value has at most 16383 characters.
    let mut name = vec![0u16; 16384];
    for index in 0.. {
        let mut length = name.len() as u32;
        let (mut kind, mut number) = (0, 0u32);
        let mut size = size_of::<u32>() as u32;
        let result = unsafe {
            RegEnumValueW(
                *opened,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                Some(&mut kind),
                Some((&raw mut number).cast()),
                Some(&mut size),
            )
        };
        match result {
            ERROR_NO_MORE_ITEMS => break,
            // Longer than a number, so it is none.
            ERROR_MORE_DATA => continue,
            result => result.ok()?,
        }
        if kind == REG_DWORD.0 && size as usize == size_of::<u32>() {
            numbers.push((until_zero(&name), number));
        }
    }
    Ok(numbers)
}

pub(crate) fn subkeys(root: HKEY, key: &str) -> WinResult<Vec<String>> {
    let Some(opened) = open_key(root, key, KEY_ENUMERATE_SUB_KEYS)? else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    loop {
        // The name of a key has at most 255 characters.
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let result = unsafe {
            RegEnumKeyExW(
                *opened,
                names.len() as u32,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            )
        };
        if result == ERROR_NO_MORE_ITEMS {
            return Ok(names);
        }
        result.ok()?;
        names.push(until_zero(&name));
    }
}

/// Meta's app names a library by its volume, so that the drive letter may change. `None` when the
/// volume is not connected, or has neither a letter nor a folder where it is mounted.
fn on_a_drive(path: &str) -> WinResult<Option<PathBuf>> {
    let Some((volume, rest)) = volume_and_rest(path) else {
        return Ok(Some(path.into()));
    };
    let volume = HSTRING::from(volume);
    let mut names = vec![0u16; 260];
    loop {
        let mut length = 0;
        let result =
            unsafe { GetVolumePathNamesForVolumeNameW(&volume, Some(&mut names), &mut length) };
        match result {
            Ok(()) => {
                // The list ends with an empty name. An empty list has only that one.
                let first = Some(until_zero(&names)).filter(|name| !name.is_empty());
                return Ok(first.map(|name| Path::new(&name).join(rest)));
            }
            Err(e) if is(&e, ERROR_MORE_DATA) => {
                names.resize((length as usize).max(names.len() * 2), 0);
            }
            Err(e) if AWAY.iter().any(|&away| is(&e, away)) => return Ok(None),
            Err(e) => return Err(e),
        }
    }
}

/// What Windows answers for a volume that is not there, or was just pulled out.
const AWAY: [WIN32_ERROR; 6] = [
    ERROR_FILE_NOT_FOUND,
    ERROR_PATH_NOT_FOUND,
    ERROR_NOT_READY,
    ERROR_DEV_NOT_EXIST,
    ERROR_NO_SUCH_DEVICE,
    ERROR_DEVICE_NOT_CONNECTED,
];

/// The folder of Meta's software. `None` when it is not installed.
pub fn base() -> Result<Option<PathBuf>, String> {
    registry_text(HKEY_LOCAL_MACHINE, OCULUS, "Base", RRF_SUBKEY_WOW6432KEY)
        .map(|base| base.map(PathBuf::from))
        .map_err(|e| format!("cannot read the folder of Meta's software: {e}"))
}

/// The folder with the covers of all games.
pub fn assets(base: &Path) -> PathBuf {
    base.join(r"CoreData\Software\StoreAssets")
}

/// What the exe says about itself. What cannot be read is left out: the name has other sources, and
/// the launcher looks at the exe again.
pub fn describe(exe: &Path) -> Program {
    let mut kind = u32::MAX;
    let known = unsafe { GetBinaryTypeW(&HSTRING::from(exe), &mut kind) }.is_ok();
    Program {
        // The starter program often has only the name of the engine.
        product: real_exe(exe)
            .and_then(|exe| product(&exe))
            .or_else(|| product(exe)),
        is_32_bit: known && kind == BINARY_32_BIT,
    }
}

/// The product name in the version resource.
fn product(exe: &Path) -> Option<String> {
    let exe = HSTRING::from(exe);
    let size = unsafe { GetFileVersionInfoSizeW(&exe, None) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u16; (size as usize).div_ceil(2)];
    unsafe { GetFileVersionInfoW(&exe, None, size, block.as_mut_ptr().cast()) }.ok()?;

    let (languages, bytes) = version_value(&block, r"\VarFileInfo\Translation")?;
    let languages = &languages[..languages.len().min(bytes / 2)];
    languages.as_chunks().0.iter().find_map(|[language, page]| {
        let name = format!(r"\StringFileInfo\{language:04x}{page:04x}\ProductName");
        let (text, length) = version_value(&block, &name)?;
        let text = until_zero(&text[..text.len().min(length)]);
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    })
}

/// The block from this value on, and the length that the file states for the value. Some build
/// tools write a wrong length, so the caller must not go past the block.
fn version_value<'a>(block: &'a [u16], name: &str) -> Option<(&'a [u16], usize)> {
    let mut value: *mut c_void = std::ptr::null_mut();
    let mut length = 0;
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from(name),
            &mut value,
            &mut length,
        )
    };
    let start = value.addr().checked_sub(block.as_ptr().addr())? / size_of::<u16>();
    found
        .as_bool()
        .then_some((block.get(start..)?, length as usize))
}

/// The exe that a starter program names in its resources.
fn real_exe(starter: &Path) -> Option<PathBuf> {
    let flags = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    // SAFETY: the new handle belongs only to us. The data lives as long as the library, and here it
    // is copied before the library goes.
    let text = unsafe {
        let library = Owned::new(LoadLibraryExW(&HSTRING::from(starter), None, flags).ok()?);
        let resource = FindResourceW(Some(*library), REAL_EXE, RT_RCDATA);
        if resource.is_invalid() {
            return None;
        }
        let size = SizeofResource(Some(*library), resource) as usize;
        let data = LockResource(LoadResource(Some(*library), resource).ok()?);
        if data.is_null() {
            return None;
        }
        std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec()
    };
    let (text, _) = text.as_chunks();
    let text: Vec<u16> = text.iter().copied().map(u16::from_le_bytes).collect();
    let path = PathBuf::from(until_zero(&text));
    // Only below the starter's own folder. A file must not send us to a server in the network.
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then_some(starter.parent()?.join(path))
}

/// The volume's serial number and the file's number on it. Every path to one file gives the same.
// shortcut: on ReFS two files may share the lower 64 bits of the number, use FileIdInfo if that
// ever happens. This call also works on exFAT.
pub fn file_id(path: &Path) -> WinResult<(u32, u64)> {
    // No access to the content, so a program that has the file open is not in the way.
    let file = OpenOptions::new().access_mode(0).open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, index))
}

/// Does a program with this file name run in our session?
pub fn program_runs(name: &str) -> WinResult<bool> {
    // An error means that the process has just ended or that we may not look at it.
    let session = |id| {
        let mut session = 0;
        unsafe { ProcessIdToSessionId(id, &mut session) }.map(|()| session)
    };
    let own = session(std::process::id())?;
    any_process(|process| {
        until_zero(&process.szExeFile).eq_ignore_ascii_case(name)
            && session(process.th32ProcessID).is_ok_and(|session| session == own)
    })
}

/// Does one of the running processes fit? Those of all sessions are asked.
fn any_process(fits: impl Fn(&PROCESSENTRY32W) -> bool) -> WinResult<bool> {
    // SAFETY: the new handle belongs only to us.
    let processes = unsafe { Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?) };
    let mut process = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Process32FirstW(*processes, &mut process) };
    while next.is_ok() {
        if fits(&process) {
            return Ok(true);
        }
        next = unsafe { Process32NextW(*processes, &mut process) };
    }
    match next {
        Err(e) if !is(&e, ERROR_NO_MORE_FILES) => Err(e),
        _ => Ok(false),
    }
}

/// `false` also when there is no such service.
fn service_runs(name: &str) -> WinResult<bool> {
    // SAFETY: the new handles belong only to us.
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let service = match OpenServiceW(*manager, &HSTRING::from(name), SERVICE_QUERY_STATUS) {
            Err(e) if is(&e, ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(false),
            service => Owned::new(service?),
        };
        let mut status = SERVICE_STATUS::default();
        QueryServiceStatus(*service, &mut status)?;
        Ok(status.dwCurrentState == SERVICE_RUNNING)
    }
}

/// SteamVR's folder. `None` when SteamVR is not installed.
pub fn steamvr_folder() -> Result<Option<PathBuf>, String> {
    steamvr_path(runtime_folder)
}

/// The folder of SteamVR's settings. It belongs to Steam, so it can still be there after SteamVR
/// was uninstalled. `None` when there is none.
pub fn steamvr_config() -> Result<Option<PathBuf>, String> {
    steamvr_path(config_folder)
}

fn steamvr_path(folder_in: fn(&str) -> Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let file = local_app_data()?.join(r"openvr\openvrpaths.vrpath");
    match fs::read_to_string(&file) {
        Ok(text) => Ok(folder_in(&text).filter(|folder| folder.is_dir())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

pub fn steamvr_runs() -> Result<bool, String> {
    program_runs("vrserver.exe").map_err(|e| format!("cannot list the running programs: {e}"))
}

/// Do we run with more rights than an ordinary program? The OpenXR loader and Meta's library then
/// ignore the variables that choose another runtime or folder.
pub fn is_high_integrity() -> WinResult<bool> {
    let mut token = HANDLE::default();
    // The label and, behind it, the SID that it points to. Numbers of 8 bytes, because the label
    // holds a pointer.
    let mut buffer = [0u64; 16];
    let mut size = 0;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // SAFETY: the new handle belongs only to us.
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut size,
        )?;
        // SAFETY: Windows wrote the label, and `buffer` still holds the SID.
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        // The level is the last number of the SID, and every label has one.
        let last = u32::from(*GetSidSubAuthorityCount(sid)) - 1;
        Ok(*GetSidSubAuthority(sid, last) > SECURITY_MANDATORY_MEDIUM_RID as u32)
    }
}

/// The manifest that the OpenXR loader takes in a program with our rights. `None`: Windows has no
/// runtime.
pub fn default_runtime() -> Result<Option<PathBuf>, String> {
    let variable = std::env::var_os("XR_RUNTIME_JSON").filter(|file| !file.is_empty());
    if let Some(file) = variable
        // Like the loader, which counts as an ordinary program when it cannot tell.
        && !is_high_integrity().unwrap_or(false)
    {
        return Ok(Some(file.into()));
    }
    let view = RRF_SUBKEY_WOW6464KEY;
    registry_text(HKEY_LOCAL_MACHINE, OPENXR, "ActiveRuntime", view)
        .map(|file| file.map(PathBuf::from))
        .map_err(|e| format!("cannot read the OpenXR runtime: {e}"))
}

/// All runtimes that this computer names, also the broken ones. `in_use` are the player's choices.
pub fn runtimes(in_use: &[PathBuf]) -> Result<Vec<Runtime>, String> {
    let available = numbers(HKEY_LOCAL_MACHINE, &format!(r"{OPENXR}\AvailableRuntimes"))
        .map_err(|e| format!("cannot list the OpenXR runtimes: {e}"))?;
    // The name is the manifest. Any other number than 0 switches the runtime off.
    let available = available
        .into_iter()
        .filter(|(file, off)| *off == 0 && !file.is_empty())
        .map(|(file, _)| file.into())
        .collect();
    Ok(runtimes::all(available, default_runtime()?, in_use))
}

/// Does a program of this runtime run? `false` also when the runtime has no folder of its own, so
/// that nobody can tell.
pub fn client_runs(manifest: &Path) -> WinResult<bool> {
    // The folder of Windows is never longer than this.
    let mut windows = [0u16; 260];
    if unsafe { GetSystemWindowsDirectoryW(Some(&mut windows)) } == 0 {
        return Err(Error::from_thread());
    }
    let windows = PathBuf::from(until_zero(&windows));
    let Some(folder) = runtimes::client_folder(manifest, &windows) else {
        return Ok(false);
    };
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let folder = lower(&folder);
    any_process(|process| {
        let (rights, id) = (PROCESS_QUERY_LIMITED_INFORMATION, process.th32ProcessID);
        // SAFETY: the new handle belongs only to us.
        let process = unsafe { OpenProcess(rights, false, id).map(|h| Owned::new(h)) };
        // We may not look at some programs of Windows and of other users.
        process
            .and_then(|process| image_path(*process))
            .is_ok_and(|exe| lower(&exe).starts_with(&folder))
    })
}

/// The program of Steam. `None` when Steam is not installed for this user.
pub fn steam() -> Result<Option<PathBuf>, String> {
    let view = RRF_SUBKEY_WOW6464KEY;
    registry_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamExe", view)
        .map(|file| file.map(PathBuf::from).filter(|file| file.is_file()))
        .map_err(|e| format!("cannot read the place of Steam: {e}"))
}

/// SteamVR's own OpenXR runtime. `None` when SteamVR is not installed.
pub fn steamvr_runtime() -> Result<Option<PathBuf>, String> {
    let file = steamvr_folder()?.map(|folder| folder.join(runtimes::STEAMVR));
    Ok(file.filter(|file| file.is_file()))
}

/// Meta's LibOVR, which games look for. `None` when Meta's software is not installed.
pub fn meta_library() -> Result<Option<PathBuf>, String> {
    let file = base()?.map(|base| base.join(r"Support\oculus-runtime\LibOVRRT64_1.dll"));
    Ok(file.filter(|file| file.is_file()))
}

/// The minutes to add to UTC for the player's local time now. 0 when Windows does not know.
pub fn minutes_from_utc() -> i32 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    let season = match unsafe { GetTimeZoneInformation(&mut zone) } {
        TIME_ZONE_ID_STANDARD => zone.StandardBias,
        TIME_ZONE_ID_DAYLIGHT => zone.DaylightBias,
        // This zone has no summer time, or the call failed and `zone` is still empty.
        _ => 0,
    };
    -(zone.Bias + season)
}

pub fn meta() -> Result<Meta, String> {
    if !base()?.is_some_and(|base| base.join(r"Support\oculus-runtime").is_dir()) {
        return Ok(Meta::Missing);
    }
    match service_runs("OVRService") {
        Ok(true) => Ok(Meta::Running),
        Ok(false) => Ok(Meta::Stopped),
        Err(e) => Err(format!("cannot ask for Meta's service: {e}")),
    }
}

/// The language of Windows' own windows.
pub fn language() -> Language {
    Language::of(unsafe { GetUserDefaultUILanguage() })
}

/// The folder of our files, `%LOCALAPPDATA%\OxiVR`. The logs are below it.
pub fn data_folder() -> Result<PathBuf, String> {
    Ok(local_app_data()?.join("OxiVR"))
}

fn local_app_data() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "the variable LOCALAPPDATA is not set".to_owned())
}

pub(crate) fn is(error: &Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

/// The text before the first zero, or all of it.
pub(crate) fn until_zero(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    use windows::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
    };
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    use windows::core::w;

    use super::*;
    use crate::temp::Temp;

    const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

    fn windows_folder() -> PathBuf {
        std::env::var_os("SystemRoot").unwrap().into()
    }

    #[test]
    fn registry() {
        let text =
            |key, value| registry_text(HKEY_LOCAL_MACHINE, key, value, RRF_SUBKEY_WOW6464KEY);
        let root = text(VERSION, "SystemRoot").unwrap().unwrap();
        assert!(
            root.eq_ignore_ascii_case(&windows_folder().to_string_lossy()),
            "{root}"
        );
        assert_eq!(text(VERSION, "OxiVR has no such value"), Ok(None));
        assert_eq!(text(r"SOFTWARE\OxiVR has no such key", "Path"), Ok(None));
        assert!(text(VERSION, "InstallDate").is_err(), "a number is no text");

        let keys = subkeys(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft").unwrap();
        assert!(keys.iter().any(|key| key == "Windows NT"), "{keys:?}");
        assert_eq!(
            subkeys(HKEY_LOCAL_MACHINE, r"SOFTWARE\OxiVR has no such key"),
            Ok(vec![])
        );

        let numbers = |key| numbers(HKEY_LOCAL_MACHINE, key).unwrap();
        let values = numbers(VERSION);
        let has = |name| values.iter().any(|(other, _)| other == name);
        assert!(has("InstallDate"), "{values:?}");
        assert!(!has("SystemRoot"), "a text is no number");
        assert!(numbers(r"SOFTWARE\OxiVR has no such key").is_empty());
    }

    #[test]
    fn integrity_can_be_read() {
        is_high_integrity().unwrap();
    }

    #[test]
    fn client_of_a_runtime() {
        let own = std::env::current_exe().unwrap();
        assert_eq!(client_runs(&own.with_file_name("xr.json")), Ok(true));
        let upper = PathBuf::from(own.to_string_lossy().to_uppercase());
        assert_eq!(client_runs(&upper.with_file_name("XR.JSON")), Ok(true));
        // Below a folder of its own, because the folder above counts too when it has a program.
        let temp = Temp::new("client");
        let other = temp.write(r"client\xr.json", "");
        assert_eq!(client_runs(&other), Ok(false));
        let in_windows = windows_folder().join(r"System32\xr.json");
        assert_eq!(client_runs(&in_windows), Ok(false));
    }

    #[test]
    fn local_time() {
        let minutes = |time: SYSTEMTIME| i32::from(time.wHour) * 60 + i32::from(time.wMinute);
        let zone = minutes_from_utc();
        let (utc, local) = unsafe { (GetSystemTime(), GetLocalTime()) };
        let off = (minutes(local) - minutes(utc) - zone).rem_euclid(24 * 60);
        // The minute may change between the two calls.
        assert!(off <= 1, "{zone}: {off}");
    }

    #[test]
    fn volumes() {
        let mut name = [0u16; 50];
        unsafe { GetVolumeNameForVolumeMountPointW(w!(r"C:\"), &mut name) }.unwrap();
        let name = until_zero(&name);
        let windows = PathBuf::from(r"C:\Windows");
        assert_eq!(
            on_a_drive(&format!("{name}Windows")),
            Ok(Some(windows.clone()))
        );
        let native = name.replace(r"\\?\", r"\??\");
        assert_eq!(
            on_a_drive(&format!("{native}Windows")),
            Ok(Some(windows.clone()))
        );
        assert_eq!(on_a_drive(r"C:\Windows"), Ok(Some(windows)));
        let away = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Games";
        assert_eq!(on_a_drive(away), Ok(None));
    }

    #[test]
    fn programs() {
        let library = windows_folder().join(r"System32\kernel32.dll");
        let name = product(&library).unwrap();
        assert!(name.contains("Windows"), "{name}");
        assert!(describe(&windows_folder().join(r"SysWOW64\cmd.exe")).is_32_bit);
        assert!(!describe(&windows_folder().join(r"System32\cmd.exe")).is_32_bit);

        let temp = Temp::new("programs");
        let text = describe(&temp.write("text.exe", "no program"));
        assert!(text.product.is_none() && !text.is_32_bit);

        // Our own test program has no product name, so any name comes from the exe that it names.
        fs::create_dir_all(temp.join("inner")).unwrap();
        fs::copy(&library, temp.join(r"inner\real.exe")).unwrap();
        for (real, found) in [
            (r"inner\real.exe".to_owned(), Some(name.as_str())),
            (r"inner\missing.exe".to_owned(), None),
            (library.to_string_lossy().into_owned(), None),
            (r"..\real.exe".to_owned(), None),
        ] {
            let starter = temp.join("starter.exe");
            fs::copy(std::env::current_exe().unwrap(), &starter).unwrap();
            assert_eq!(describe(&starter).product, None);
            let data: Vec<u16> = real.encode_utf16().chain([0]).collect();
            unsafe {
                let update = BeginUpdateResourceW(&HSTRING::from(&*starter), false).unwrap();
                let size = (data.len() * size_of::<u16>()) as u32;
                let data = Some(data.as_ptr().cast());
                UpdateResourceW(update, RT_RCDATA, REAL_EXE, 0, data, size).unwrap();
                EndUpdateResourceW(update, false).unwrap();
            }
            assert_eq!(describe(&starter).product.as_deref(), found, "{real}");
        }
    }

    #[test]
    fn file_ids() {
        let temp = Temp::new("file_ids");
        let file = temp.write("some file.exe", "a");
        let other = temp.write(r"folder\other.exe", "a");
        let id = file_id(&file).unwrap();
        assert_eq!(file_id(&temp.join(r"folder\..\SOME FILE.EXE")), Ok(id));
        assert_eq!(file_id(&fs::canonicalize(&file).unwrap()), Ok(id));
        assert_ne!(file_id(&other), Ok(id));
        assert!(file_id(&temp.join("missing.exe")).is_err());
    }

    #[test]
    fn running() {
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap().to_str().unwrap();
        assert_eq!(program_runs(&own.to_uppercase()), Ok(true));
        assert_eq!(program_runs("oxivr-no-such-program.exe"), Ok(false));
        // Windows does not work without this service.
        assert_eq!(service_runs("RpcSs"), Ok(true));
        assert_eq!(service_runs("OxiVR has no such service"), Ok(false));
    }
}
