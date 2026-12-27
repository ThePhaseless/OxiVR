//! `--as-user <program> [arguments...]`: runs a program with a restricted copy of our own token, as
//! Windows starts it for an ordinary user. The runners of the tests have administrator rights.

use windows::Win32::Foundation::{HANDLE, WAIT_FAILED};
use windows::Win32::Security::{
    CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, GetLengthSid, PSID,
    SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
    WinMediumLabelSid,
};
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};
use windows::core::{Error, Owned, PCWSTR, PWSTR, Result as WinResult};

/// Waits for the program and returns its exit code. `command` is its raw command line.
pub fn run(command: &[u16]) -> Result<i32, String> {
    if command.is_empty() {
        return Err("--as-user needs a program".into());
    }
    let token = user_token().map_err(|e| format!("cannot make the token of a user: {e}"))?;
    let mut line = [command, &[0]].concat();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let mut code = 0;
    unsafe {
        CreateProcessAsUserW(
            Some(*token),
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            // The program keeps the output that our caller redirected.
            true,
            PROCESS_CREATION_FLAGS(0),
            // Our own environment and folder.
            None,
            PCWSTR::null(),
            &startup,
            &mut process,
        )
        .map_err(|e| {
            let command = String::from_utf16_lossy(command);
            format!("CreateProcessAsUserW {command}: {e}")
        })?;
        // SAFETY: the new handles belong only to us.
        let _thread = Owned::new(process.hThread);
        let process = Owned::new(process.hProcess);
        if WaitForSingleObject(*process, INFINITE) == WAIT_FAILED {
            return Err(format!("WaitForSingleObject: {}", Error::from_thread()));
        }
        GetExitCodeProcess(*process, &mut code).map_err(|e| format!("GetExitCodeProcess: {e}"))?;
    }
    Ok(code as i32)
}

/// Our own token without privileges and with medium integrity. Windows lets everybody start a
/// program with a restricted copy of the own token.
fn user_token() -> WinResult<Owned<HANDLE>> {
    // The copy gets the same rights as this handle; the last one is for the integrity.
    let rights = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
    let mut own = HANDLE::default();
    let mut token = HANDLE::default();
    // Numbers of 4 bytes, because a SID holds such numbers.
    let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
    let mut size = size_of_val(&sid) as u32;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), rights, &mut own)?;
        // SAFETY: the new handles belong only to us.
        let own = Owned::new(own);
        CreateRestrictedToken(*own, DISABLE_MAX_PRIVILEGE, None, None, None, &mut token)?;
        let token = Owned::new(token);
        let sid = PSID(sid.as_mut_ptr().cast());
        CreateWellKnownSid(WinMediumLabelSid, None, Some(sid), &mut size)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        SetTokenInformation(
            *token,
            TokenIntegrityLevel,
            (&raw const label).cast(),
            // The documentation counts the SID too.
            size_of_val(&label) as u32 + GetLengthSid(sid),
        )?;
        Ok(token)
    }
}
