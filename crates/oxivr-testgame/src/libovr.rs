//! What the loader built into a game does, and a thin layer over the calls a game makes.

use std::ffi::{CStr, CString, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI64, AtomicPtr, Ordering};

use oxivr_core::abi::*;
use serde_json::json;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_UI_NONE, WinVerifyTrust,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RegGetValueW,
};
use windows::Win32::System::SystemServices::SECURITY_MANDATORY_MEDIUM_RID;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenEventW, OpenProcessToken, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::{GUID, HSTRING, PCSTR, PCWSTR, w};

use crate::graphics::{GREEN, Gpu, Picture, RED, Texture, WHITE};
use crate::math;
use crate::options::{Graphics, Options};
use crate::report::Report;

/// The one library file name a 64-bit game asks for.
pub const FILE_NAME: &str = "LibOVRRT64_1.dll";

// These functions are not in the public headers, so they have no type in `abi`; the call only checks
// the answer. On x64 the caller cleans the stack, so a wrong number of arguments does no harm.
pub type FnHandFunction = unsafe extern "C" fn(Session, i32, *mut c_void) -> OvrResult;
pub type FnHybridFunction = unsafe extern "C" fn(Session) -> OvrResult;

macro_rules! api {
    ($($field:ident: $function:ident = $name:literal,)*) => {
        /// The functions this game calls.
        pub struct Api {
            /// What the option `--graphics` chose for the whole run.
            pub graphics: Graphics,
            $(pub $field: $function,)*
        }

        impl Api {
            unsafe fn load(module: HMODULE, graphics: Graphics) -> Result<Self, String> {
                Ok(Self {
                    graphics,
                    $($field: {
                        let name = PCSTR(concat!($name, "\0").as_ptr());
                        let address = unsafe { GetProcAddress(module, name) }.ok_or($name)?;
                        // The type next to the name in the list below belongs to it.
                        unsafe {
                            std::mem::transmute::<unsafe extern "system" fn() -> isize, $function>(
                                address,
                            )
                        }
                    },)*
                })
            }
        }
    };
}

api! {
    initialize: FnInitialize = "ovr_Initialize",
    shutdown: FnShutdown = "ovr_Shutdown",
    get_version_string: FnGetVersionString = "ovr_GetVersionString",
    get_last_error_info: FnGetLastErrorInfo = "ovr_GetLastErrorInfo",
    trace_message: FnTraceMessage = "ovr_TraceMessage",
    identify_client: FnIdentifyClient = "ovr_IdentifyClient",
    report_client_info: FnReportClientInfo = "ovr_ReportClientInfo",
    report_compiler_info: FnReportCompilerInfo = "ovr_ReportCompilerInfo",
    detect: FnDetect = "ovr_Detect",
    create: FnCreate = "ovr_Create",
    destroy: FnDestroy = "ovr_Destroy",
    get_hmd_desc: FnGetHmdDesc = "ovr_GetHmdDesc",
    get_session_status: FnGetSessionStatus = "ovr_GetSessionStatus",
    get_tracker_count: FnGetTrackerCount = "ovr_GetTrackerCount",
    get_tracker_desc: FnGetTrackerDesc = "ovr_GetTrackerDesc",
    get_tracker_pose: FnGetTrackerPose = "ovr_GetTrackerPose",
    get_tracking_caps: FnGetTrackingCaps = "ovr_GetTrackingCaps",
    configure_tracking: FnConfigureTracking = "ovr_ConfigureTracking",
    get_enabled_caps: FnGetEnabledCaps = "ovr_GetEnabledCaps",
    set_enabled_caps: FnSetEnabledCaps = "ovr_SetEnabledCaps",
    get_tracking_origin_type: FnGetTrackingOriginType = "ovr_GetTrackingOriginType",
    set_tracking_origin_type: FnSetTrackingOriginType = "ovr_SetTrackingOriginType",
    clear_should_recenter: FnClearShouldRecenterFlag = "ovr_ClearShouldRecenterFlag",
    recenter: FnRecenterTrackingOrigin = "ovr_RecenterTrackingOrigin",
    specify_origin: FnSpecifyTrackingOrigin = "ovr_SpecifyTrackingOrigin",
    test_boundary: FnTestBoundary = "ovr_TestBoundary",
    test_boundary_point: FnTestBoundaryPoint = "ovr_TestBoundaryPoint",
    get_boundary_geometry: FnGetBoundaryGeometry = "ovr_GetBoundaryGeometry",
    get_boundary_dimensions: FnGetBoundaryDimensions = "ovr_GetBoundaryDimensions",
    get_boundary_visible: FnGetBoundaryVisible = "ovr_GetBoundaryVisible",
    request_boundary_visible: FnRequestBoundaryVisible = "ovr_RequestBoundaryVisible",
    set_boundary_look: FnSetBoundaryLookAndFeel = "ovr_SetBoundaryLookAndFeel",
    reset_boundary_look: FnResetBoundaryLookAndFeel = "ovr_ResetBoundaryLookAndFeel",
    get_tracking_state: FnGetTrackingState = "ovr_GetTrackingState",
    get_tracking_state_with_sensor_data: FnGetTrackingStateWithSensorData =
        "ovr_GetTrackingStateWithSensorData",
    get_device_poses: FnGetDevicePoses = "ovr_GetDevicePoses",
    get_connected_controller_types: FnGetConnectedControllerTypes =
        "ovr_GetConnectedControllerTypes",
    get_input_state: FnGetInputState = "ovr_GetInputState",
    get_position_uncertainty: FnGetControllerPositionUncertainty =
        "ovr_GetControllerPositionUncertainty",
    get_haptics_desc: FnGetTouchHapticsDesc = "ovr_GetTouchHapticsDesc",
    set_vibration: FnSetControllerVibration = "ovr_SetControllerVibration",
    submit_vibration: FnSubmitControllerVibration = "ovr_SubmitControllerVibration",
    get_vibration_state: FnGetControllerVibrationState = "ovr_GetControllerVibrationState",
    get_fov_texture_size: FnGetFovTextureSize = "ovr_GetFovTextureSize",
    get_render_desc: FnGetRenderDesc = "ovr_GetRenderDesc",
    get_render_desc2: FnGetRenderDesc2 = "ovr_GetRenderDesc2",
    get_time_in_seconds: FnGetTimeInSeconds = "ovr_GetTimeInSeconds",
    create_chain: FnCreateTextureSwapChainDX = "ovr_CreateTextureSwapChainDX",
    get_chain_buffer: FnGetTextureSwapChainBufferDX = "ovr_GetTextureSwapChainBufferDX",
    get_chain_length: FnGetTextureSwapChainLength = "ovr_GetTextureSwapChainLength",
    get_chain_index: FnGetTextureSwapChainCurrentIndex = "ovr_GetTextureSwapChainCurrentIndex",
    get_chain_desc: FnGetTextureSwapChainDesc = "ovr_GetTextureSwapChainDesc",
    commit_chain: FnCommitTextureSwapChain = "ovr_CommitTextureSwapChain",
    destroy_chain: FnDestroyTextureSwapChain = "ovr_DestroyTextureSwapChain",
    wait_to_begin_frame: FnWaitToBeginFrame = "ovr_WaitToBeginFrame",
    begin_frame: FnBeginFrame = "ovr_BeginFrame",
    end_frame: FnEndFrame = "ovr_EndFrame",
    submit_frame: FnSubmitFrame = "ovr_SubmitFrame",
    submit_frame2: FnSubmitFrame2 = "ovr_SubmitFrame2",
    get_predicted_display_time: FnGetPredictedDisplayTime = "ovr_GetPredictedDisplayTime",
    get_perf_stats: FnGetPerfStats = "ovr_GetPerfStats",
    reset_perf_stats: FnResetPerfStats = "ovr_ResetPerfStats",
    create_mirror_dx: FnCreateMirrorTextureDX = "ovr_CreateMirrorTextureDX",
    create_mirror: FnCreateMirrorTextureWithOptionsDX = "ovr_CreateMirrorTextureWithOptionsDX",
    get_mirror_buffer: FnGetMirrorTextureBufferDX = "ovr_GetMirrorTextureBufferDX",
    destroy_mirror: FnDestroyMirrorTexture = "ovr_DestroyMirrorTexture",
    create_chain_gl: FnCreateTextureSwapChainGL = "ovr_CreateTextureSwapChainGL",
    get_chain_buffer_gl: FnGetTextureSwapChainBufferGL = "ovr_GetTextureSwapChainBufferGL",
    create_mirror_old_gl: FnCreateMirrorTextureGL = "ovr_CreateMirrorTextureGL",
    create_mirror_gl: FnCreateMirrorTextureWithOptionsGL = "ovr_CreateMirrorTextureWithOptionsGL",
    get_mirror_buffer_gl: FnGetMirrorTextureBufferGL = "ovr_GetMirrorTextureBufferGL",
    get_instance_extensions_vk: FnGetInstanceExtensionsVk = "ovr_GetInstanceExtensionsVk",
    get_device_extensions_vk: FnGetDeviceExtensionsVk = "ovr_GetDeviceExtensionsVk",
    get_physical_device_vk: FnGetSessionPhysicalDeviceVk = "ovr_GetSessionPhysicalDeviceVk",
    set_queue_vk: FnSetSynchronizationQueueVk = "ovr_SetSynchronizationQueueVk",
    set_queue_misspelt_vk: FnSetSynchronizationQueueVk = "ovr_SetSynchonizationQueueVk",
    create_chain_vk: FnCreateTextureSwapChainVk = "ovr_CreateTextureSwapChainVk",
    get_chain_buffer_vk: FnGetTextureSwapChainBufferVk = "ovr_GetTextureSwapChainBufferVk",
    create_mirror_vk: FnCreateMirrorTextureWithOptionsVk = "ovr_CreateMirrorTextureWithOptionsVk",
    get_mirror_buffer_vk: FnGetMirrorTextureBufferVk = "ovr_GetMirrorTextureBufferVk",
    get_fov_stencil: FnGetFovStencil = "ovr_GetFovStencil",
    get_viewport_stencil: FnGetViewportStencil = "ovr_GetViewportStencil",
    is_extension_supported: FnIsExtensionSupported = "ovr_IsExtensionSupported",
    enable_extension: FnEnableExtension = "ovr_EnableExtension",
    get_bool: FnGetBool = "ovr_GetBool",
    set_bool: FnSetBool = "ovr_SetBool",
    get_int: FnGetInt = "ovr_GetInt",
    set_int: FnSetInt = "ovr_SetInt",
    get_float: FnGetFloat = "ovr_GetFloat",
    set_float: FnSetFloat = "ovr_SetFloat",
    get_float_array: FnGetFloatArray = "ovr_GetFloatArray",
    set_float_array: FnSetFloatArray = "ovr_SetFloatArray",
    get_string: FnGetString = "ovr_GetString",
    set_string: FnSetString = "ovr_SetString",
    projection: FnMatrix4fProjection = "ovrMatrix4f_Projection",
    ortho_projection: FnMatrix4fOrthoSubProjection = "ovrMatrix4f_OrthoSubProjection",
    timewarp_projection: FnTimewarpProjectionDescFromProjection =
        "ovrTimewarpProjectionDesc_FromProjection",
    flip_handedness: FnPosefFlipHandedness = "ovrPosef_FlipHandedness",
    calc_eye_poses: FnCalcEyePoses = "ovr_CalcEyePoses",
    get_eye_poses: FnGetEyePoses = "ovr_GetEyePoses",
    read_wav: FnReadWavFromBuffer = "ovr_ReadWavFromBuffer",
    gen_haptics: FnGenHapticsFromAudioData = "ovr_GenHapticsFromAudioData",
    release_audio: FnReleaseAudioChannelData = "ovr_ReleaseAudioChannelData",
    release_haptics: FnReleaseHapticsClip = "ovr_ReleaseHapticsClip",
    get_audio_out_wave_id: FnGetAudioDeviceOutWaveId = "ovr_GetAudioDeviceOutWaveId",
    get_audio_out_guid: FnGetAudioDeviceOutGuid = "ovr_GetAudioDeviceOutGuid",
    get_audio_out_guid_str: FnGetAudioDeviceOutGuidStr = "ovr_GetAudioDeviceOutGuidStr",
    get_audio_in_wave_id: FnGetAudioDeviceInWaveId = "ovr_GetAudioDeviceInWaveId",
    get_audio_in_guid: FnGetAudioDeviceInGuid = "ovr_GetAudioDeviceInGuid",
    get_audio_in_guid_str: FnGetAudioDeviceInGuidStr = "ovr_GetAudioDeviceInGuidStr",
    get_hmd_color_desc: FnGetHmdColorDesc = "ovr_GetHmdColorDesc",
    set_client_color_desc: FnSetClientColorDesc = "ovr_SetClientColorDesc",
    get_external_cameras: FnGetExternalCameras = "ovr_GetExternalCameras",
    set_external_camera: FnSetExternalCameraProperties = "ovr_SetExternalCameraProperties",
    init_desktop_window: FnHybridFunction = "ovr_InitDesktopWindow",
    show_desktop_window: FnHybridFunction = "ovr_ShowDesktopWindow",
    hide_desktop_window: FnHybridFunction = "ovr_HideDesktopWindow",
    show_keyboard: FnHybridFunction = "ovr_ShowKeyboard",
    show_avatar_hands: FnHybridFunction = "ovr_ShowAvatarHands",
    enable_hybrid_raycast: FnHybridFunction = "ovr_EnableHybridRaycast",
    get_hybrid_input_focus: FnHybridFunction = "ovr_GetHybridInputFocus",
    get_hand_input_state: FnHandFunction = "ovr_GetCurrentHandInputState",
    get_hand_pose: FnHandFunction = "ovr_GetHandPose",
    get_hand_skeleton: FnHandFunction = "ovr_GetHandSkeleton",
    get_hand_mesh: FnHandFunction = "ovr_GetHandMesh",
    lookup: FnHandFunction = "ovr_Lookup",
    query_distortion: FnHandFunction = "ovr_QueryDistortion",
}

impl Api {
    pub fn last_error(&self) -> (OvrResult, String) {
        let mut info = ErrorInfo::default();
        unsafe { (self.get_last_error_info)(&mut info) };
        let length = info.text.iter().position(|&c| c == 0);
        let text = &info.text[..length.unwrap_or(info.text.len())];
        (info.result, String::from_utf8_lossy(text).into_owned())
    }

    /// Turns an error code into a text with the library's own explanation.
    pub fn ok(&self, call: &str, result: OvrResult) -> Result<(), String> {
        if result < 0 {
            let (code, text) = self.last_error();
            return Err(format!(
                "{call} returned {result} (last error {code}: {text})"
            ));
        }
        Ok(())
    }

    /// `ovr_GetTimeInSeconds`
    pub fn now(&self) -> f64 {
        unsafe { (self.get_time_in_seconds)() }
    }

    pub fn initialize_with(&self, flags: u32, minor: u32) -> OvrResult {
        let params = InitParams {
            flags,
            requested_minor: minor,
            ..Default::default()
        };
        unsafe { (self.initialize)(&params) }
    }

    fn create_session(&self) -> Result<(Session, GraphicsLuid), String> {
        let (mut session, mut luid) = (null_mut(), GraphicsLuid::default());
        self.ok("ovr_Create", unsafe {
            (self.create)(&mut session, &mut luid)
        })?;
        Ok((session, luid))
    }
}

/// The copy of `ovr_Detect` that the SDK compiles into a game. It needs no library: the event
/// exists while the service runs, and it is signalled while a headset is connected.
pub fn detect(timeout_ms: u32) -> DetectResult {
    let mut result = DetectResult::default();
    let name = w!("OculusHMDConnected");
    if let Ok(event) = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, name) } {
        result.service_running = 1;
        let waited = unsafe { WaitForSingleObject(event, timeout_ms) };
        result.hmd_connected = (waited == WAIT_OBJECT_0).into();
        let _ = unsafe { CloseHandle(event) };
    }
    result
}

pub struct Library {
    pub api: &'static Api,
    pub module: HMODULE,
    /// The path the game asked for, not the file it got.
    pub asked: PathBuf,
}

/// Finds and loads the library like the loader inside a game. `None`: the report says why.
pub fn open(options: &Options, report: &mut Report) -> Option<Library> {
    report.group = "library";
    match load(options, report) {
        Ok(library) => {
            report.equal("loads with all functions", SUCCESS, SUCCESS);
            Some(library)
        }
        Err((code, text)) => {
            report.check(
                "loads with all functions",
                false,
                "0",
                format!("{code}: {text}"),
            );
            None
        }
    }
}

/// The work of [`open`]. The report gets only what it learns about the library.
pub fn load(options: &Options, report: &mut Report) -> Result<Library, (OvrResult, String)> {
    let asked = match &options.library {
        // Windows would look for a path that is not absolute in several folders.
        Some(path) => std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display())),
        None => folder().map(|folder| folder.join(FILE_NAME)),
    }
    .map_err(|text| (ERROR_LIB_LOAD, text))?;
    if options.check_signature {
        report.equal("signature of the asked file", 0, signature(&asked));
    }
    let module = unsafe { LoadLibraryW(&HSTRING::from(asked.as_path())) }
        .map_err(|e| (ERROR_LIB_LOAD, format!("{}: {e}", asked.display())))?;
    let path = module_path(module);
    let asked_path = asked.to_string_lossy();
    report.set(
        "library",
        json!({ "path": path, "version": null, "asked": asked_path }),
    );

    let missing: Vec<&str> = include_str!("../../../docs/eksporty-libovr.txt")
        .lines()
        .filter(|name| {
            let name = CString::new(*name).unwrap_or_default();
            unsafe { GetProcAddress(module, PCSTR(name.as_ptr().cast())) }.is_none()
        })
        .collect();
    if let Some(first) = missing.first() {
        let text = format!("{path} lacks {} functions, first {first}", missing.len());
        return Err((ERROR_LIB_SYMBOLS, text));
    }
    let api =
        unsafe { Api::load(module, options.graphics) }.map_err(|name| (ERROR_LIB_SYMBOLS, name))?;
    // The library stays loaded until the process ends.
    let api: &'static Api = Box::leak(Box::new(api));
    let version = unsafe { CStr::from_ptr((api.get_version_string)()) }.to_string_lossy();
    report.set(
        "library",
        json!({ "path": path, "version": version, "asked": asked_path }),
    );
    Ok(Library { api, module, asked })
}

/// `LIBOVR_DLL_DIR`, which a process with high integrity ignores, or the folder of the Meta
/// software.
fn folder() -> Result<PathBuf, String> {
    let high = is_high_integrity().map_err(|e| format!("cannot read the process token: {e}"))?;
    if !high && let Some(folder) = std::env::var_os("LIBOVR_DLL_DIR") {
        return Ok(folder.into());
    }
    let mut value = [0u16; 1024];
    let mut bytes = size_of_val(&value) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("Software\\Oculus VR, LLC\\Oculus"),
            w!("Base"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .map_err(|e| format!("registry value Base of the Oculus software: {e}"))?;
    let base = unsafe { PCWSTR(value.as_ptr()).to_hstring() };
    Ok(PathBuf::from(base.to_os_string()).join("Support\\oculus-runtime"))
}

fn is_high_integrity() -> windows::core::Result<bool> {
    let mut token = HANDLE::default();
    // The label and, behind it, the SID that it points to. Numbers of 8 bytes, because the label
    // holds a pointer.
    let mut buffer = [0u64; 16];
    let mut size = 0;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let read = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut size,
        );
        CloseHandle(token)?;
        read?;
        // SAFETY: Windows wrote the label, and `buffer` still holds the SID.
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        // The level is the last number of the SID, and every label has one.
        let last = u32::from(*GetSidSubAuthorityCount(sid)) - 1;
        Ok(*GetSidSubAuthority(sid, last) > SECURITY_MANDATORY_MEDIUM_RID as u32)
    }
}

/// 0 when Windows trusts the signature inside the file.
fn signature(path: &Path) -> i32 {
    let path = HSTRING::from(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe { WinVerifyTrust(HWND::default(), &mut action, (&raw mut data).cast()) }
}

fn module_path(module: HMODULE) -> String {
    // The longest path that Windows knows.
    let mut path = vec![0u16; 32768];
    let length = unsafe { GetModuleFileNameW(Some(module), &mut path) };
    String::from_utf16_lossy(&path[..length as usize])
}

pub fn guid(iid: &GUID) -> Guid {
    Guid {
        data1: iid.data1,
        data2: iid.data2,
        data3: iid.data3,
        data4: iid.data4,
    }
}

/// What a frame returns when the game could not submit its own work. No code of LibOVR.
const SUBMIT_FAILED: OvrResult = i32::MIN;

/// An initialised library with one session and the game's own device on the headset's adapter.
/// Dropping it destroys the session and shuts the library down.
pub struct Game {
    pub api: &'static Api,
    pub gpu: Box<dyn Gpu>,
    pub hmd: HmdDesc,
    pub minor: u32,
    /// Atomic, because a check destroys the session while another thread uses it.
    session: AtomicPtr<c_void>,
    /// Last frame index that [`Game::begin_next`] used.
    index: AtomicI64,
}

impl Game {
    pub fn start(api: &'static Api, minor: u32) -> Result<Self, String> {
        let params = InitParams {
            flags: INIT_REQUEST_VERSION,
            requested_minor: minor,
            ..Default::default()
        };
        Self::start_with(api, &params)
    }

    pub fn start_with(api: &'static Api, params: &InitParams) -> Result<Self, String> {
        api.ok("ovr_Initialize", unsafe { (api.initialize)(params) })?;
        let made = api.create_session().and_then(|(session, luid)| {
            let gpu = api.graphics.open(api, session, luid)?;
            gpu.attach(api, session)?;
            Ok((session, gpu))
        });
        match made {
            Ok((session, gpu)) => Ok(Self {
                api,
                gpu,
                hmd: unsafe { (api.get_hmd_desc)(session) },
                minor: params.requested_minor,
                session: AtomicPtr::new(session),
                index: AtomicI64::new(0),
            }),
            Err(text) => {
                unsafe { (api.shutdown)() };
                Err(text)
            }
        }
    }

    pub fn session(&self) -> Session {
        self.session.load(Ordering::SeqCst)
    }

    /// Gives the drawing to the GPU before a call that takes textures away. LibOVR protects only
    /// work that the queue has.
    fn submit_before_the_end(&self) {
        if let Err(text) = self.gpu.submit() {
            eprintln!("oxivr-testgame: {text}");
        }
    }

    /// Gives the drawing to the GPU and then ends a frame, as LibOVR demands. The commits came
    /// before, so every frame also proves that a commit needs no submitted work.
    fn after_submit(&self, end_frame: impl FnOnce() -> OvrResult) -> OvrResult {
        match self.gpu.submit() {
            Ok(()) => end_frame(),
            Err(text) => {
                eprintln!("oxivr-testgame: {text}");
                SUBMIT_FAILED
            }
        }
    }

    pub fn destroy(&self) {
        let session = self.session.swap(null_mut(), Ordering::SeqCst);
        if !session.is_null() {
            self.submit_before_the_end();
            unsafe { (self.api.destroy)(session) };
        }
    }

    /// `ovr_Shutdown` while the session lives.
    pub fn shutdown(&self) {
        self.session.store(null_mut(), Ordering::SeqCst);
        self.submit_before_the_end();
        unsafe { (self.api.shutdown)() };
    }

    /// Makes a new session after [`Game::destroy`], with the same device.
    pub fn recreate(&self) -> Result<(), String> {
        let (session, _) = self.api.create_session()?;
        self.session.store(session, Ordering::SeqCst);
        self.index.store(0, Ordering::SeqCst);
        self.gpu.attach(self.api, session)
    }

    pub fn status(&self) -> (OvrResult, SessionStatus) {
        let mut status = SessionStatus::default();
        let result = unsafe { (self.api.get_session_status)(self.session(), &mut status) };
        (result, status)
    }

    pub fn tracking(&self, time: f64) -> TrackingState {
        unsafe { (self.api.get_tracking_state)(self.session(), time, 0) }
    }

    /// `ovr_GetInputState`. Fields that the requested SDK version does not have stay 0.
    pub fn input(&self, controller: u32) -> (OvrResult, InputState) {
        let mut state = InputState::default();
        let result =
            unsafe { (self.api.get_input_state)(self.session(), controller as i32, &mut state) };
        (result, state)
    }

    /// `ovr_SetControllerVibration`
    pub fn vibrate(&self, controller: u32, frequency: f32, amplitude: f32) -> OvrResult {
        let controller = controller as i32;
        unsafe { (self.api.set_vibration)(self.session(), controller, frequency, amplitude) }
    }

    /// `ovr_SubmitControllerVibration`
    pub fn submit_samples(&self, controller: u32, samples: &[u8]) -> OvrResult {
        let buffer = HapticsBuffer {
            samples: samples.as_ptr().cast(),
            count: samples.len() as i32,
            submit_mode: 0,
        };
        unsafe { (self.api.submit_vibration)(self.session(), controller as i32, &buffer) }
    }

    /// `ovr_GetControllerVibrationState`. The numbers are -1 when the library writes none.
    pub fn vibration_state(&self, controller: u32) -> (OvrResult, HapticsPlaybackState) {
        let mut state = HapticsPlaybackState {
            remaining: -1,
            queued: -1,
        };
        let result = unsafe {
            (self.api.get_vibration_state)(self.session(), controller as i32, &mut state)
        };
        (result, state)
    }

    pub fn set_origin(&self, origin: i32) -> OvrResult {
        unsafe { (self.api.set_tracking_origin_type)(self.session(), origin) }
    }

    pub fn render_desc(&self, eye: usize) -> EyeRenderDesc {
        let fov = self.hmd.default_eye_fov[eye];
        unsafe { (self.api.get_render_desc2)(self.session(), eye as i32, fov) }
    }

    /// Where to draw each eye from: the head pose times the eye's pose on the head.
    pub fn eye_poses(&self, head: Posef) -> [Posef; 2] {
        [0, 1].map(|eye| math::compose(head, self.render_desc(eye).hmd_to_eye_pose))
    }

    pub fn predicted(&self, index: i64) -> f64 {
        unsafe { (self.api.get_predicted_display_time)(self.session(), index) }
    }

    pub fn wait(&self, index: i64) -> OvrResult {
        unsafe { (self.api.wait_to_begin_frame)(self.session(), index) }
    }

    pub fn begin(&self, index: i64) -> OvrResult {
        unsafe { (self.api.begin_frame)(self.session(), index) }
    }

    pub fn end(&self, index: i64, layers: &[&Layer]) -> OvrResult {
        let list: Vec<_> = layers.iter().map(|layer| layer.header()).collect();
        self.end_with(index, &list, None)
    }

    /// The whole call: a NULL layer is an empty slot, and `None` a NULL view scale.
    pub fn end_with(
        &self,
        index: i64,
        layers: &[*const LayerHeader],
        scale: Option<&ViewScaleDesc>,
    ) -> OvrResult {
        let scale = scale.map_or(null(), std::ptr::from_ref);
        let count = layers.len() as u32;
        self.after_submit(|| unsafe {
            (self.api.end_frame)(self.session(), index, scale, layers.as_ptr(), count)
        })
    }

    pub fn submit2(&self, index: i64, layer: &Layer) -> OvrResult {
        let scale = ViewScaleDesc {
            poses: [0, 1].map(|eye| self.render_desc(eye).hmd_to_eye_pose),
            scale: 1.0,
        };
        let list = [layer.header()];
        self.after_submit(|| unsafe {
            (self.api.submit_frame2)(self.session(), index, &scale, list.as_ptr(), 1)
        })
    }

    /// `ovr_SubmitFrame`, which games built with SDKs before 1.17 call.
    pub fn submit1(&self, index: i64, layer: &Layer) -> OvrResult {
        let list = [layer.header()];
        self.after_submit(|| unsafe {
            (self.api.submit_frame)(self.session(), index, null(), list.as_ptr(), 1)
        })
    }

    /// Waits for and begins the next frame, and returns its index.
    pub fn begin_next(&self) -> Result<i64, String> {
        let index = self.index.fetch_add(1, Ordering::SeqCst) + 1;
        self.api.ok("ovr_WaitToBeginFrame", self.wait(index))?;
        self.api.ok("ovr_BeginFrame", self.begin(index))?;
        Ok(index)
    }

    /// One whole frame. Returns the result of `ovr_EndFrame`.
    pub fn frame(&self, layers: &[&Layer]) -> Result<OvrResult, String> {
        let index = self.begin_next()?;
        Ok(self.end(index, layers))
    }

    /// The raw call, for descriptions and devices that must fail.
    pub fn try_chain(
        &self,
        gpu: &dyn Gpu,
        desc: &TextureSwapChainDesc,
    ) -> Result<Chain<'_>, OvrResult> {
        let mut handle = null_mut();
        let result = gpu.create_chain(self.api, self.session(), desc, &mut handle);
        if result < 0 {
            return Err(result);
        }
        Ok(Chain {
            game: self,
            handle: handle as usize,
            size: Sizei {
                w: desc.width,
                h: desc.height,
            },
            desc: *desc,
        })
    }

    pub fn chain(&self, desc: &TextureSwapChainDesc) -> Result<Chain<'_>, String> {
        self.try_chain(self.gpu.as_ref(), desc).map_err(|result| {
            let (_, text) = self.api.last_error();
            format!("creating a texture chain returned {result} for {desc:?}: {text}")
        })
    }

    /// True when the graphics API does not take this description. The library must then give the
    /// same code, so this also adds the test "<name> is refused".
    pub fn refused(&self, r: &mut Report, name: &str, desc: &TextureSwapChainDesc) -> bool {
        let Some(code) = self.gpu.refuses(desc) else {
            return false;
        };
        let result = self.try_chain(self.gpu.as_ref(), desc).err();
        r.equal(&format!("{name} is refused"), Some(code), result);
        true
    }

    /// A mirror texture from the call with options or from the older one.
    pub fn mirror(
        &self,
        desc: &MirrorTextureDesc,
        with_options: bool,
    ) -> Result<MirrorTexture<'_>, String> {
        let (api, session, mut handle) = (self.api, self.session(), null_mut());
        let result = self
            .gpu
            .create_mirror(api, session, desc, &mut handle, with_options)
            .ok_or("this graphics API has no older call for a mirror texture")?;
        api.ok("creating the mirror texture", result)?;
        let size = Sizei {
            w: desc.width,
            h: desc.height,
        };
        Ok(MirrorTexture {
            game: self,
            handle,
            desc: TextureSwapChainDesc {
                misc_flags: desc.misc_flags,
                ..plain(desc.format, TEXTURE_BIND_RENDER_TARGET, size)
            },
        })
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.destroy();
        unsafe { (self.api.shutdown)() };
    }
}

/// A 2D texture with one level, one sample and one slice.
pub fn plain(format: i32, bind_flags: u32, size: Sizei) -> TextureSwapChainDesc {
    TextureSwapChainDesc {
        texture_type: TEXTURE_2D,
        format,
        array_size: 1,
        width: size.w,
        height: size.h,
        mips: 1,
        samples: 1,
        bind_flags,
        ..Default::default()
    }
}

/// The colour texture of every check that needs just some texture.
pub fn color(size: Sizei) -> TextureSwapChainDesc {
    plain(FORMAT_R8G8B8A8_UNORM_SRGB, TEXTURE_BIND_RENDER_TARGET, size)
}

/// A texture swapchain that is destroyed when it is dropped.
pub struct Chain<'a> {
    game: &'a Game,
    /// The address, so that threads can share it. It is never followed.
    handle: usize,
    pub size: Sizei,
    pub desc: TextureSwapChainDesc,
}

impl Chain<'_> {
    pub fn handle(&self) -> SwapChain {
        self.handle as SwapChain
    }

    pub fn texture(&self, index: i32) -> Result<Texture, String> {
        let Game { api, gpu, .. } = self.game;
        let (result, texture) = gpu.chain_buffer(api, self.game.session(), self.handle(), index);
        api.ok("getting a texture of a chain", result)?;
        texture.ok_or("getting a texture of a chain succeeded without one".into())
    }

    pub fn current_index(&self) -> Result<i32, String> {
        let api = self.game.api;
        let mut index = -1;
        let result =
            unsafe { (api.get_chain_index)(self.game.session(), self.handle(), &mut index) };
        api.ok("ovr_GetTextureSwapChainCurrentIndex", result)?;
        Ok(index)
    }

    pub fn commit(&self) -> OvrResult {
        unsafe { (self.game.api.commit_chain)(self.game.session(), self.handle()) }
    }

    /// Fills the current texture, draws the square when there is one, and commits.
    pub fn paint(&self, color: [f32; 4], square: Option<[i32; 4]>) -> Result<(), String> {
        let mut parts = vec![(None, color)];
        parts.extend(square.map(|square| (Some(square), WHITE)));
        // Index -1 means the current texture; some games use it.
        let texture = self.texture(-1)?;
        self.game.gpu.fill(&texture, &self.desc, &parts)?;
        self.game
            .api
            .ok("ovr_CommitTextureSwapChain", self.commit())
    }

    /// A layer that shows this texture to both eyes.
    pub fn body(&self) -> EyeFovBody {
        let viewport = Recti {
            size: self.size,
            ..Default::default()
        };
        EyeFovBody {
            color: [self.handle(); 2],
            viewport: [viewport; 2],
            fov: self.game.hmd.default_eye_fov,
            render_pose: [Posef::IDENTITY; 2],
            sample_time: self.game.api.now(),
        }
    }

    pub fn layer(&self) -> Layer {
        Layer::new(self.game.minor, LAYER_EYE_FOV, self.body())
    }
}

impl Drop for Chain<'_> {
    fn drop(&mut self) {
        self.game.submit_before_the_end();
        unsafe { (self.game.api.destroy_chain)(self.game.session(), self.handle()) };
    }
}

/// A mirror texture that is destroyed when it is dropped.
pub struct MirrorTexture<'a> {
    game: &'a Game,
    handle: Mirror,
    /// The mirror as a texture with one level.
    desc: TextureSwapChainDesc,
}

impl MirrorTexture<'_> {
    pub fn handle(&self) -> Mirror {
        self.handle
    }

    pub fn texture(&self) -> Result<Texture, String> {
        let Game { api, gpu, .. } = self.game;
        let (result, texture) = gpu.mirror_buffer(api, self.game.session(), self.handle);
        api.ok("getting the mirror texture", result)?;
        texture.ok_or("getting the mirror texture succeeded without one".into())
    }

    pub fn picture(&self) -> Result<Picture, String> {
        self.game.gpu.read_back(&self.texture()?, &self.desc)
    }
}

impl Drop for MirrorTexture<'_> {
    fn drop(&mut self) {
        self.game.submit_before_the_end();
        unsafe { (self.game.api.destroy_mirror)(self.game.session(), self.handle) };
    }
}

/// One texture per eye and the picture that the drivers look for: the left eye is red, the right
/// eye green, each with a white square 0.3 to the right and 0.2 above the view direction.
pub struct Eyes<'a> {
    pub chains: [Chain<'a>; 2],
    fov: [FovPort; 2],
}

impl<'a> Eyes<'a> {
    pub fn new(game: &'a Game) -> Result<Self, String> {
        let fov = game.hmd.default_eye_fov;
        let chain = |eye: usize| {
            let size = unsafe {
                (game.api.get_fov_texture_size)(game.session(), eye as i32, fov[eye], 1.0)
            };
            game.chain(&color(size))
        };
        Ok(Self {
            chains: [chain(0)?, chain(1)?],
            fov,
        })
    }

    pub fn draw(&self) -> Result<(), String> {
        for (eye, color) in [RED, GREEN].into_iter().enumerate() {
            let chain = &self.chains[eye];
            let square = math::square(self.fov[eye], chain.size, [0.3, 0.2]);
            chain.paint(color, Some(square))?;
        }
        Ok(())
    }

    pub fn layer(&self, render_pose: [Posef; 2]) -> Layer {
        let [left, right] = &self.chains;
        let body = EyeFovBody {
            color: [left.handle(), right.handle()],
            viewport: [left.body().viewport[0], right.body().viewport[1]],
            render_pose,
            ..left.body()
        };
        Layer::new(left.game.minor, LAYER_EYE_FOV, body)
    }
}

/// A layer in memory as the SDK version of the game lays it out. The size is the largest one,
/// `ovrLayerEyeMatrix`.
pub struct Layer(std::mem::MaybeUninit<[u64; 47]>);

impl Layer {
    pub fn new<B: Copy>(minor: u32, layer_type: i32, body: B) -> Self {
        // SDKs before 1.25 have no reserved bytes in the header.
        let offset = if minor < 25 { 8 } else { 136 };
        let mut memory = std::mem::MaybeUninit::<[u64; 47]>::zeroed();
        const { assert!(136 + size_of::<B>() <= 376 && align_of::<B>() <= 8) };
        let start = memory.as_mut_ptr().cast::<u8>();
        unsafe {
            start.cast::<i32>().write(layer_type);
            start.add(offset).cast::<B>().write(body);
        }
        Self(memory)
    }

    pub fn with_flags(mut self, flags: u32) -> Self {
        // The flags follow the type in every SDK version.
        unsafe { self.0.as_mut_ptr().cast::<u32>().add(1).write(flags) };
        self
    }

    pub fn header(&self) -> *const LayerHeader {
        self.0.as_ptr().cast()
    }
}
