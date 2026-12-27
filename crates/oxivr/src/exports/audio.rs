//! The sound devices of the headset. They are the default devices of Windows, because SteamVR
//! makes the headset the default while it runs.
#![cfg(windows)]

use std::ptr;
use std::sync::{Once, OnceLock};

use oxivr_core::abi::*;
use oxivr_core::audio::wave_id;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    EDataFlow, IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_GUID, WAVEINCAPSW,
    WAVEOUTCAPSW, eCapture, eMultimedia, eRender, waveInGetDevCapsW, waveInGetNumDevs,
    waveOutGetDevCapsW, waveOutGetNumDevs,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree, IIDFromString, STGM_READ,
};
use windows::core::{BSTR, GUID};

use crate::guard::{OvrError, Result, guard_result};
use crate::log;
use crate::session::{not_initialized, runtime};

/// The room that the game has for the text, with the zero at its end.
const MAX_TEXT: usize = 128;

struct Device {
    id: Vec<u16>,
    name: BSTR,
    guid: GUID,
}

fn direction(flow: EDataFlow) -> &'static str {
    if flow == eRender {
        "speaker"
    } else {
        "microphone"
    }
}

/// The default device. Everything that goes wrong means for the game that there is none.
fn device(flow: EDataFlow) -> Result<Device> {
    let missing = |reason: String| {
        let direction = direction(flow);
        OvrError::new(
            ERROR_AUDIO_DEVICE_NOT_FOUND,
            format!("no {direction}: {reason}"),
        )
    };
    let device = read_device(flow).map_err(|e| missing(e.to_string()))?;
    if device.name.is_empty() || device.guid == GUID::zeroed() {
        return Err(missing("Windows gives no name or no GUID for it".into()));
    }

    static LOGGED: [Once; 2] = [const { Once::new() }; 2];
    LOGGED[usize::from(flow == eCapture)].call_once(|| {
        let text = format!(
            "{}: {}, {:?}",
            direction(flow),
            device.name.display(),
            device.guid
        );
        log::write(LOG_INFO, &text);
    });
    Ok(device)
}

fn read_device(flow: EDataFlow) -> windows::core::Result<Device> {
    // COM for the whole process, so no thread of the game changes its apartment.
    static COM: OnceLock<windows::core::Result<()>> = OnceLock::new();
    // SAFETY: the cookie is dropped on purpose; COM stays until the process ends.
    COM.get_or_init(|| unsafe { CoIncrementMTAUsage() }.map(|_| ()))
        .clone()?;

    // SAFETY: plain COM calls. The id is freed one time, after it was copied.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(flow, eMultimedia)?;
        let properties = device.OpenPropertyStore(STGM_READ)?;
        let text = |key: &PROPERTYKEY| BSTR::try_from(&properties.GetValue(key)?);
        let name = text(&PKEY_Device_FriendlyName)?;
        let guid = IIDFromString(&text(&PKEY_AudioEndpoint_GUID)?)?;
        let id = device.GetId()?;
        let copy = id.as_wide().to_vec();
        CoTaskMemFree(Some(id.as_ptr().cast()));
        Ok(Device {
            id: copy,
            name,
            guid,
        })
    }
}

/// The names of all wave devices. One that does not answer keeps its place with an empty name.
fn wave_names(flow: EDataFlow) -> Vec<[u16; 32]> {
    // SAFETY: each call gets a struct of the size that it is told.
    unsafe {
        if flow == eRender {
            (0..waveOutGetNumDevs() as usize)
                .map(|id| {
                    let mut caps = WAVEOUTCAPSW::default();
                    waveOutGetDevCapsW(id, &mut caps, size_of::<WAVEOUTCAPSW>() as u32);
                    caps.szPname
                })
                .collect()
        } else {
            (0..waveInGetNumDevs() as usize)
                .map(|id| {
                    let mut caps = WAVEINCAPSW::default();
                    waveInGetDevCapsW(id, &mut caps, size_of::<WAVEINCAPSW>() as u32);
                    caps.szPname
                })
                .collect()
        }
    }
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn output<'a, T>(output: *mut T) -> Result<&'a mut T> {
    if runtime().is_none() {
        return Err(not_initialized());
    }
    // SAFETY: the caller vouches for it.
    unsafe { output.as_mut() }.ok_or_else(|| {
        OvrError::new(
            ERROR_INVALID_PARAMETER,
            "the output of a sound device function is NULL",
        )
    })
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn get_wave_id(id: *mut u32, flow: EDataFlow) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let id = unsafe { output(id) }?;
    *id = wave_id(&device(flow)?.name, &wave_names(flow));
    Ok(SUCCESS)
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn get_guid(guid: *mut Guid, flow: EDataFlow) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let guid = unsafe { output(guid) }?;
    *guid = Guid::default();
    let found = device(flow)?.guid;
    *guid = Guid {
        data1: found.data1,
        data2: found.data2,
        data3: found.data3,
        data4: found.data4,
    };
    Ok(SUCCESS)
}

/// # Safety
///
/// See the contract in `exports`. The text has room for `MAX_TEXT` characters.
unsafe fn get_guid_text(text: *mut u16, flow: EDataFlow) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    *unsafe { output(text) }? = 0;
    // SAFETY: the caller vouches for it.
    unsafe { write_text(&device(flow)?.id, text) };
    Ok(SUCCESS)
}

/// # Safety
///
/// `text` has room for `MAX_TEXT` characters.
unsafe fn write_text(from: &[u16], text: *mut u16) {
    let length = from.len().min(MAX_TEXT - 1);
    // SAFETY: `length` leaves room for the zero.
    unsafe {
        ptr::copy_nonoverlapping(from.as_ptr(), text, length);
        text.add(length).write(0);
    }
}

const _: FnGetAudioDeviceOutWaveId = ovr_GetAudioDeviceOutWaveId;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceOutWaveId(id: *mut u32) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_wave_id(id, eRender) })
}

const _: FnGetAudioDeviceInWaveId = ovr_GetAudioDeviceInWaveId;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceInWaveId(id: *mut u32) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_wave_id(id, eCapture) })
}

const _: FnGetAudioDeviceOutGuid = ovr_GetAudioDeviceOutGuid;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceOutGuid(guid: *mut Guid) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_guid(guid, eRender) })
}

const _: FnGetAudioDeviceInGuid = ovr_GetAudioDeviceInGuid;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceInGuid(guid: *mut Guid) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_guid(guid, eCapture) })
}

const _: FnGetAudioDeviceOutGuidStr = ovr_GetAudioDeviceOutGuidStr;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceOutGuidStr(text: *mut u16) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_guid_text(text, eRender) })
}

const _: FnGetAudioDeviceInGuidStr = ovr_GetAudioDeviceInGuidStr;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetAudioDeviceInGuidStr(text: *mut u16) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { get_guid_text(text, eCapture) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_must_be_initialised_first() {
        // SAFETY: NULL is allowed.
        let error = unsafe { get_guid(ptr::null_mut(), eRender) }.unwrap_err();
        assert_eq!(error.code, ERROR_NOT_INITIALIZED);
    }

    /// A machine without sound is as good as one with it.
    #[test]
    fn a_whole_device_or_none() {
        for flow in [eRender, eCapture] {
            match device(flow) {
                Ok(device) => {
                    assert!(!device.id.is_empty());
                    let id = wave_id(&device.name, &wave_names(flow));
                    assert!(id == u32::MAX || (id as usize) < wave_names(flow).len());
                }
                Err(error) => assert_eq!(error.code, ERROR_AUDIO_DEVICE_NOT_FOUND),
            }
        }
    }

    #[test]
    fn the_text_never_leaves_its_room() {
        let mut text = [7; MAX_TEXT + 1];
        // SAFETY: the array is larger than `MAX_TEXT`.
        unsafe { write_text(&[1; 200], text.as_mut_ptr()) };
        assert_eq!(text[MAX_TEXT - 2..], [1, 0, 7]);
        // SAFETY: as above.
        unsafe { write_text(&[2; 3], text.as_mut_ptr()) };
        assert_eq!(text[..5], [2, 2, 2, 0, 1]);
    }
}
