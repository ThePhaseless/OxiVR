//! The exports that are not supported, and the small ones with a fixed answer.
#![cfg(windows)]

use std::ffi::{c_char, c_void};

use oxivr_core::abi::*;

use crate::guard::{OvrError, Result, guard_result, short_text};
use crate::session::find;

// Mirror and swapchains of the other graphics APIs, Vulkan setup
unsupported! {
    ovr_CreateMirrorTextureGL
    ovr_CreateMirrorTextureWithOptionsGL
    ovr_CreateMirrorTextureWithOptionsVk
    ovr_GetMirrorTextureBufferGL
    ovr_GetMirrorTextureBufferVk
    ovr_CreateTextureSwapChainGL
    ovr_CreateTextureSwapChainVk
    ovr_GetTextureSwapChainBufferGL
    ovr_GetTextureSwapChainBufferVk
    ovr_EnumerateInstanceExtensionProperties
    ovr_GetInstanceProcAddr
    ovr_GetInstanceExtensionsVk
    ovr_GetDeviceExtensionsVk
    ovr_GetSessionPhysicalDeviceVk
    ovr_SetSynchonizationQueueVk
    ovr_SetSynchronizationQueueVk
}

// Hands from cameras, internal functions
unsupported! {
    ovr_Lookup
    ovr_QueryDistortion
    ovr_GetCurrentHandInputState
    ovr_GetHandMesh
    ovr_GetHandPose
    ovr_GetHandSkeleton
}

// Hybrid apps. The original gives this error to every app that did not ask for them.
unsupported! { ERROR_SERVICE_ERROR:
    ovr_InitDesktopWindow
    ovr_ShowDesktopWindow
    ovr_HideDesktopWindow
    ovr_ShowKeyboard
    ovr_ShowAvatarHands
    ovr_EnableHybridRaycast
    ovr_GetHybridInputFocus
}

const _: FnGetHmdColorDesc = ovr_GetHmdColorDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetHmdColorDesc(_: Session) -> HmdColorDesc {
    HmdColorDesc {
        color_space: COLOR_SPACE_RIFT_CV1,
    }
}

fn check_color(desc: Option<&HmdColorDesc>) -> Result<OvrResult> {
    // The last colour space of LibOVR is 8.
    if desc.is_some_and(|desc| (0..=8).contains(&desc.color_space)) {
        // OpenXR has no place for it.
        Ok(SUCCESS)
    } else {
        Err(OvrError::new(
            ERROR_INVALID_PARAMETER,
            "ovr_SetClientColorDesc: the input is NULL or the colour space is unknown",
        ))
    }
}

const _: FnSetClientColorDesc = ovr_SetClientColorDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetClientColorDesc(
    session: Session,
    desc: *const HmdColorDesc,
) -> OvrResult {
    guard_result(|| {
        find(session)?;
        // SAFETY: see the contract in `exports`.
        check_color(unsafe { desc.as_ref() })
    })
}

const _: FnGetExternalCameras = ovr_GetExternalCameras;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetExternalCameras(
    session: Session,
    _cameras: *mut c_void,
    count: *mut u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let count = unsafe { count.as_mut() }.ok_or_else(|| {
            OvrError::new(
                ERROR_INVALID_PARAMETER,
                "ovr_GetExternalCameras: the count is NULL",
            )
        })?;
        find(session)?;
        *count = 0;
        Err(OvrError::new(
            ERROR_NO_EXTERNAL_CAMERA_INFO,
            "there is no external camera",
        ))
    })
}

/// The error for a camera with this name. There is always one.
///
/// # Safety
///
/// See the contract in `exports`.
unsafe fn camera_error(name: *const c_char) -> OvrError {
    if name.is_null() {
        return OvrError::new(
            ERROR_INVALID_PARAMETER,
            "ovr_SetExternalCameraProperties: the name is NULL",
        );
    }
    // SAFETY: the caller vouches for it.
    if unsafe { short_text(name) }.is_none_or(|name| name.len() >= 32) {
        return OvrError::new(
            ERROR_EXTERNAL_CAMERA_NAME_WRONG_SIZE,
            "ovr_SetExternalCameraProperties: the name is longer than 31 bytes",
        );
    }
    OvrError::new(
        ERROR_UNSUPPORTED,
        "ovr_SetExternalCameraProperties is not supported",
    )
}

const _: FnSetExternalCameraProperties = ovr_SetExternalCameraProperties;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetExternalCameraProperties(
    session: Session,
    name: *const c_char,
    _intrinsics: *const c_void,
    _extrinsics: *const c_void,
) -> OvrResult {
    guard_result(|| {
        find(session)?;
        // SAFETY: see the contract in `exports`.
        Err(unsafe { camera_error(name) })
    })
}

// Not through `guard`: its own panic test stops all exports of this process.
#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn colors() {
        // SAFETY: the session is not used.
        let desc = unsafe { ovr_GetHmdColorDesc(ptr::null_mut()) };
        assert_eq!(desc.color_space, 2);

        let code =
            |desc: Option<&HmdColorDesc>| check_color(desc).unwrap_or_else(|error| error.code);
        for (color_space, expected) in [
            (0, SUCCESS),
            (8, SUCCESS),
            (-1, ERROR_INVALID_PARAMETER),
            (9, ERROR_INVALID_PARAMETER),
        ] {
            assert_eq!(code(Some(&HmdColorDesc { color_space })), expected);
        }
        assert_eq!(code(None), ERROR_INVALID_PARAMETER);
    }

    #[test]
    fn camera_names() {
        for (name, expected) in [
            (ptr::null(), ERROR_INVALID_PARAMETER),
            (
                c"12345678901234567890123456789012".as_ptr(),
                ERROR_EXTERNAL_CAMERA_NAME_WRONG_SIZE,
            ),
            (
                c"1234567890123456789012345678901".as_ptr(),
                ERROR_UNSUPPORTED,
            ),
        ] {
            // SAFETY: the name is NULL or a text.
            assert_eq!(unsafe { camera_error(name) }.code, expected);
        }
    }
}
