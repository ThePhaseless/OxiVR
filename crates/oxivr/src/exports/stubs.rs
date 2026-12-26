//! The exports that milestone 1 does not support, and the small ones with a fixed answer.

use std::ffi::{c_char, c_void};

use oxivr_core::abi::*;

use crate::guard::{OvrError, guard, guard_result};

fn not_supported(name: &str) -> OvrError {
    OvrError::new(ERROR_UNSUPPORTED, format!("{name} is not supported yet"))
}

/// Exports without parameters. That is safe, because on x64 the caller cleans the stack.
macro_rules! unsupported {
    ($($name:ident)+) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> OvrResult {
            guard_result(|| Err(not_supported(stringify!($name))))
        }
    )+};
}

// Mirror and swapchains of the other graphics APIs, Vulkan setup
unsupported! {
    ovr_CreateMirrorTextureDX
    ovr_CreateMirrorTextureGL
    ovr_CreateMirrorTextureWithOptionsDX
    ovr_CreateMirrorTextureWithOptionsGL
    ovr_CreateMirrorTextureWithOptionsVk
    ovr_GetMirrorTextureBufferDX
    ovr_GetMirrorTextureBufferGL
    ovr_GetMirrorTextureBufferVk
    ovr_CreateTextureSwapChainGL
    ovr_CreateTextureSwapChainVk
    ovr_GetTextureSwapChainBufferGL
    ovr_GetTextureSwapChainBufferVk
    ovr_EnableExtension
    ovr_EnumerateInstanceExtensionProperties
    ovr_GetInstanceProcAddr
    ovr_GetInstanceExtensionsVk
    ovr_GetDeviceExtensionsVk
    ovr_GetSessionPhysicalDeviceVk
    ovr_SetSynchonizationQueueVk
    ovr_SetSynchronizationQueueVk
}

// Sound, room, cameras, stencil
unsupported! {
    ovr_GetAudioDeviceInGuid
    ovr_GetAudioDeviceInGuidStr
    ovr_GetAudioDeviceInWaveId
    ovr_GetAudioDeviceOutGuid
    ovr_GetAudioDeviceOutGuidStr
    ovr_GetAudioDeviceOutWaveId
    ovr_ReadWavFromBuffer
    ovr_GenHapticsFromAudioData
    ovr_GetBoundaryDimensions
    ovr_GetBoundaryGeometry
    ovr_GetBoundaryVisible
    ovr_RequestBoundaryVisible
    ovr_ResetBoundaryLookAndFeel
    ovr_SetBoundaryLookAndFeel
    ovr_TestBoundary
    ovr_TestBoundaryPoint
    ovr_GetExternalCameras
    ovr_SetExternalCameraProperties
    ovr_GetFovStencil
    ovr_GetViewportStencil
}

// Controllers, tracking origin, hybrid apps, internal functions
unsupported! {
    ovr_GetInputState
    ovr_SetControllerVibration
    ovr_SubmitControllerVibration
    ovr_GetControllerVibrationState
    ovr_GetControllerPositionUncertainty
    ovr_RecenterTrackingOrigin
    ovr_SpecifyTrackingOrigin
    ovr_SetClientColorDesc
    ovr_Lookup
    ovr_QueryDistortion
    ovr_InitDesktopWindow
    ovr_ShowDesktopWindow
    ovr_HideDesktopWindow
    ovr_ShowKeyboard
    ovr_ShowAvatarHands
    ovr_EnableHybridRaycast
    ovr_GetHybridInputFocus
    ovr_GetCurrentHandInputState
    ovr_GetHandMesh
    ovr_GetHandPose
    ovr_GetHandSkeleton
}

// Properties: getters give the caller's default, setters say "not set". No pointer is read.

macro_rules! properties {
    ($($name:ident: $type:ident = ($($value:ident: $value_type:ty),+) -> $result:ty { $answer:expr })+) => {$(
        const _: $type = $name;
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            _: Session,
            _name: *const c_char,
            $($value: $value_type),+
        ) -> $result {
            $answer
        }
    )+};
}

properties! {
    ovr_GetBool: FnGetBool = (default: Bool) -> Bool { default }
    ovr_SetBool: FnSetBool = (_value: Bool) -> Bool { 0 }
    ovr_GetInt: FnGetInt = (default: i32) -> i32 { default }
    ovr_SetInt: FnSetInt = (_value: i32) -> Bool { 0 }
    ovr_GetFloat: FnGetFloat = (default: f32) -> f32 { default }
    ovr_SetFloat: FnSetFloat = (_value: f32) -> Bool { 0 }
    ovr_GetFloatArray: FnGetFloatArray = (_values: *mut f32, _capacity: u32) -> u32 { 0 }
    ovr_SetFloatArray: FnSetFloatArray = (_values: *const f32, _count: u32) -> Bool { 0 }
    ovr_GetString: FnGetString = (default: *const c_char) -> *const c_char { default }
    ovr_SetString: FnSetString = (_value: *const c_char) -> Bool { 0 }
}

const _: FnGetTouchHapticsDesc = ovr_GetTouchHapticsDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTouchHapticsDesc(_: Session, _type: i32) -> TouchHapticsDesc {
    TouchHapticsDesc {
        sample_rate_hz: 320,
        sample_size_bytes: 1,
        queue_min_size: 6,
        submit_min_samples: 1,
        submit_max_samples: 256,
        submit_optimal_samples: 20,
    }
}

const _: FnGetHmdColorDesc = ovr_GetHmdColorDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetHmdColorDesc(_: Session) -> HmdColorDesc {
    HmdColorDesc::default()
}

const _: FnDestroyMirrorTexture = ovr_DestroyMirrorTexture;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_DestroyMirrorTexture(_: Session, _mirror: *mut c_void) {}

const _: FnIsExtensionSupported = ovr_IsExtensionSupported;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_IsExtensionSupported(
    _: Session,
    _extension: i32,
    supported: *mut Bool,
) -> OvrResult {
    guard_result(|| {
        if supported.is_null() {
            return Err(OvrError::new(
                ERROR_INVALID_PARAMETER,
                "ovr_IsExtensionSupported: the output is NULL",
            ));
        }
        unsafe { supported.write(0) };
        Ok(SUCCESS)
    })
}

// These are normally compiled into the game. Their large results need the real signatures.

const _: FnMatrix4fProjection = ovrMatrix4f_Projection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrMatrix4f_Projection(
    _fov: FovPort,
    _near: f32,
    _far: f32,
    _flags: u32,
) -> Matrix4f {
    guard(Matrix4f::default(), || {
        Err(not_supported("ovrMatrix4f_Projection"))
    })
}

const _: FnMatrix4fOrthoSubProjection = ovrMatrix4f_OrthoSubProjection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrMatrix4f_OrthoSubProjection(
    _projection: Matrix4f,
    _ortho_scale: Vector2f,
    _ortho_distance: f32,
    _hmd_to_eye_offset_x: f32,
) -> Matrix4f {
    guard(Matrix4f::default(), || {
        Err(not_supported("ovrMatrix4f_OrthoSubProjection"))
    })
}

const _: FnTimewarpProjectionDescFromProjection = ovrTimewarpProjectionDesc_FromProjection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrTimewarpProjectionDesc_FromProjection(
    _projection: Matrix4f,
    _flags: u32,
) -> TimewarpProjectionDesc {
    guard(TimewarpProjectionDesc::default(), || {
        Err(not_supported("ovrTimewarpProjectionDesc_FromProjection"))
    })
}

const _: FnPosefFlipHandedness = ovrPosef_FlipHandedness;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrPosef_FlipHandedness(_input: *const Posef, output: *mut Posef) {
    guard((), || {
        if !output.is_null() {
            unsafe { output.write(Posef::IDENTITY) };
        }
        Err(not_supported("ovrPosef_FlipHandedness"))
    })
}

const _: FnCalcEyePoses = ovr_CalcEyePoses;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CalcEyePoses(
    _head_pose: Posef,
    _hmd_to_eye_offsets: *const Vector3f,
    eye_poses: *mut Posef,
) {
    guard((), || {
        unsafe { write_identity_eyes(eye_poses) };
        Err(not_supported("ovr_CalcEyePoses"))
    })
}

const _: FnGetEyePoses = ovr_GetEyePoses;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetEyePoses(
    _: Session,
    _frame_index: i64,
    _latency_marker: Bool,
    _hmd_to_eye_offsets: *const Vector3f,
    eye_poses: *mut Posef,
    sample_time: *mut f64,
) {
    guard((), || {
        unsafe { write_identity_eyes(eye_poses) };
        if !sample_time.is_null() {
            unsafe { sample_time.write(0.0) };
        }
        Err(not_supported("ovr_GetEyePoses"))
    })
}

unsafe fn write_identity_eyes(eye_poses: *mut Posef) {
    if !eye_poses.is_null() {
        // SAFETY: LibOVR defines this output as an array of two poses.
        unsafe { eye_poses.cast::<[Posef; 2]>().write([Posef::IDENTITY; 2]) };
    }
}

const _: FnReleaseAudioChannelData = ovr_ReleaseAudioChannelData;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReleaseAudioChannelData(_data: *mut c_void) {
    guard((), || Err(not_supported("ovr_ReleaseAudioChannelData")))
}

const _: FnReleaseHapticsClip = ovr_ReleaseHapticsClip;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReleaseHapticsClip(_clip: *mut c_void) {
    guard((), || Err(not_supported("ovr_ReleaseHapticsClip")))
}
