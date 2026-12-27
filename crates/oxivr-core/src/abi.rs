//! The binary interface of LibOVR: types, constants and one function type per typed export.
//!
//! LibOVR booleans are `i8` and its enums are `i32`, because a game may pass any value and a
//! Rust `bool` or `enum` with an unknown value would be undefined behaviour.

use std::ffi::{c_char, c_void};

/// `ovrBool`
pub type Bool = i8;
/// `ovrResult`: negative values are errors.
pub type OvrResult = i32;
/// `ovrSession`: a handle that is compared, never followed.
pub type Session = *mut c_void;
/// `ovrTextureSwapChain`: a handle that is compared, never followed.
pub type SwapChain = *mut c_void;
/// `ovrMirrorTexture`: a handle that is compared, never followed.
pub type Mirror = *mut c_void;
/// `ovrLogCallback`: user data, log level, text.
pub type LogCallback = unsafe extern "C" fn(usize, i32, *const c_char);

// Result codes

pub const SUCCESS: OvrResult = 0;
pub const SUCCESS_NOT_VISIBLE: OvrResult = 1000;
pub const SUCCESS_BOUNDARY_INVALID: OvrResult = 1001;
pub const SUCCESS_DEVICE_UNAVAILABLE: OvrResult = 1002;

pub const ERROR_MEMORY_ALLOCATION_FAILURE: OvrResult = -1000;
pub const ERROR_INVALID_SESSION: OvrResult = -1002;
pub const ERROR_TIMEOUT: OvrResult = -1003;
pub const ERROR_NOT_INITIALIZED: OvrResult = -1004;
pub const ERROR_INVALID_PARAMETER: OvrResult = -1005;
pub const ERROR_SERVICE_ERROR: OvrResult = -1006;
pub const ERROR_NO_HMD: OvrResult = -1007;
pub const ERROR_UNSUPPORTED: OvrResult = -1009;
pub const ERROR_DEVICE_UNAVAILABLE: OvrResult = -1010;
pub const ERROR_INVALID_HEADSET_ORIENTATION: OvrResult = -1011;
pub const ERROR_INVALID_OPERATION: OvrResult = -1015;
pub const ERROR_INSUFFICIENT_ARRAY_SIZE: OvrResult = -1016;
pub const ERROR_NO_EXTERNAL_CAMERA_INFO: OvrResult = -1017;
pub const ERROR_EXTERNAL_CAMERA_NAME_WRONG_SIZE: OvrResult = -1024;
pub const ERROR_ACCESS_DENIED: OvrResult = -1025;
pub const ERROR_AUDIO_DEVICE_NOT_FOUND: OvrResult = -2001;
pub const ERROR_INITIALIZE: OvrResult = -3000;
pub const ERROR_LIB_LOAD: OvrResult = -3001;
pub const ERROR_LIB_VERSION: OvrResult = -3002;
pub const ERROR_SERVICE_CONNECTION: OvrResult = -3003;
pub const ERROR_DISPLAY_INIT: OvrResult = -3006;
pub const ERROR_REINITIALIZATION: OvrResult = -3008;
pub const ERROR_MISMATCHED_ADAPTERS: OvrResult = -3009;
pub const ERROR_LEAKING_RESOURCES: OvrResult = -3010;
pub const ERROR_LIB_SYMBOLS: OvrResult = -3023;
pub const ERROR_INITIALIZE_VULKAN: OvrResult = -3025;
pub const ERROR_DISPLAY_LOST: OvrResult = -6000;
pub const ERROR_TEXTURE_SWAP_CHAIN_FULL: OvrResult = -6001;
pub const ERROR_TEXTURE_SWAP_CHAIN_INVALID: OvrResult = -6002;
pub const ERROR_CONTENT_PROTECTION_NOT_AVAILABLE: OvrResult = -6005;
pub const ERROR_RUNTIME_EXCEPTION: OvrResult = -7000;

// `InitParams::flags`

pub const INIT_DEBUG: u32 = 0x01;
pub const INIT_REQUEST_VERSION: u32 = 0x04;
pub const INIT_INVISIBLE: u32 = 0x10;
pub const INIT_MIXED_RENDERING: u32 = 0x20;
pub const INIT_FOCUS_AWARE: u32 = 0x40;

// Log levels

pub const LOG_DEBUG: i32 = 0;
pub const LOG_INFO: i32 = 1;
pub const LOG_ERROR: i32 = 2;

// Headset and tracking

/// `HmdDesc::hmd_type` of the Rift CV1.
pub const HMD_CV1: i32 = 14;

pub const TRACKING_CAP_ORIENTATION: u32 = 0x10;
pub const TRACKING_CAP_MAG_YAW_CORRECTION: u32 = 0x20;
pub const TRACKING_CAP_POSITION: u32 = 0x40;

pub const STATUS_ORIENTATION_TRACKED: u32 = 1;
pub const STATUS_POSITION_TRACKED: u32 = 2;
pub const STATUS_ORIENTATION_VALID: u32 = 4;
pub const STATUS_POSITION_VALID: u32 = 8;

pub const TRACKER_POSE_TRACKED: u32 = 0x04;
pub const TRACKER_CONNECTED: u32 = 0x20;

pub const TRACKING_ORIGIN_EYE_LEVEL: i32 = 0;
pub const TRACKING_ORIGIN_FLOOR_LEVEL: i32 = 1;

pub const CONTROLLER_LTOUCH: u32 = 0x01;
pub const CONTROLLER_RTOUCH: u32 = 0x02;
pub const CONTROLLER_TOUCH: u32 = 0x03;
pub const CONTROLLER_REMOTE: u32 = 0x04;
pub const CONTROLLER_XBOX: u32 = 0x10;
/// The controller that the player used last; a game passes it as -1.
pub const CONTROLLER_ACTIVE: u32 = u32::MAX;

pub const TRACKED_DEVICE_HMD: i32 = 0x01;
pub const TRACKED_DEVICE_LTOUCH: i32 = 0x02;
pub const TRACKED_DEVICE_RTOUCH: i32 = 0x04;
pub const TRACKED_DEVICE_OBJECT0: i32 = 0x10;
pub const TRACKED_DEVICE_OBJECT1: i32 = 0x20;
pub const TRACKED_DEVICE_OBJECT2: i32 = 0x40;
pub const TRACKED_DEVICE_OBJECT3: i32 = 0x80;

// `InputState::buttons`

pub const BUTTON_A: u32 = 0x01;
pub const BUTTON_B: u32 = 0x02;
pub const BUTTON_RTHUMB: u32 = 0x04;
pub const BUTTON_RSHOULDER: u32 = 0x08;
pub const BUTTON_X: u32 = 0x100;
pub const BUTTON_Y: u32 = 0x200;
pub const BUTTON_LTHUMB: u32 = 0x400;
pub const BUTTON_LSHOULDER: u32 = 0x800;
pub const BUTTON_UP: u32 = 0x1_0000;
pub const BUTTON_DOWN: u32 = 0x2_0000;
pub const BUTTON_LEFT: u32 = 0x4_0000;
pub const BUTTON_RIGHT: u32 = 0x8_0000;
/// Start on the Xbox pad, the menu button on the left Touch controller.
pub const BUTTON_ENTER: u32 = 0x10_0000;
pub const BUTTON_BACK: u32 = 0x20_0000;

// `InputState::touches`

pub const TOUCH_A: u32 = 0x01;
pub const TOUCH_B: u32 = 0x02;
pub const TOUCH_RTHUMB: u32 = 0x04;
pub const TOUCH_RTHUMB_REST: u32 = 0x08;
pub const TOUCH_RINDEX_TRIGGER: u32 = 0x10;
pub const TOUCH_RINDEX_POINTING: u32 = 0x20;
pub const TOUCH_RTHUMB_UP: u32 = 0x40;
pub const TOUCH_X: u32 = 0x100;
pub const TOUCH_Y: u32 = 0x200;
pub const TOUCH_LTHUMB: u32 = 0x400;
pub const TOUCH_LTHUMB_REST: u32 = 0x800;
pub const TOUCH_LINDEX_TRIGGER: u32 = 0x1000;
pub const TOUCH_LINDEX_POINTING: u32 = 0x2000;
pub const TOUCH_LTHUMB_UP: u32 = 0x4000;

// Boundary

pub const BOUNDARY_OUTER: i32 = 1;
pub const BOUNDARY_PLAY_AREA: i32 = 0x100;

/// `HmdColorDesc::color_space` of the Rift CV1.
pub const COLOR_SPACE_RIFT_CV1: i32 = 2;

// Flags of `ovrMatrix4f_Projection`

pub const PROJECTION_LEFT_HANDED: u32 = 1;
pub const PROJECTION_FAR_LESS_THAN_NEAR: u32 = 2;
pub const PROJECTION_FAR_CLIP_AT_INFINITY: u32 = 4;
pub const PROJECTION_CLIP_RANGE_OPENGL: u32 = 8;

// Layers

pub const LAYER_DISABLED: i32 = 0;
pub const LAYER_EYE_FOV: i32 = 1;
pub const LAYER_EYE_FOV_DEPTH: i32 = 2;
pub const LAYER_QUAD: i32 = 3;
pub const LAYER_EYE_MATRIX: i32 = 5;
pub const LAYER_DIRECT: i32 = 6;
pub const LAYER_EYE_FOV_MULTIRES: i32 = 7;
pub const LAYER_CYLINDER: i32 = 8;
pub const LAYER_CUBE: i32 = 10;

pub const LAYER_FLAG_HIGH_QUALITY: u32 = 1;
pub const LAYER_FLAG_BOTTOM_LEFT: u32 = 2;
pub const LAYER_FLAG_HEAD_LOCKED: u32 = 4;

/// `MultiresBody::layout`
pub const TEXTURE_LAYOUT_OCTILINEAR: i32 = 1;
/// `ovrExtension_TextureLayout_Octilinear`
pub const EXTENSION_OCTILINEAR: i32 = 0;

// Textures

pub const TEXTURE_2D: i32 = 0;
pub const TEXTURE_CUBE: i32 = 2;

pub const TEXTURE_BIND_RENDER_TARGET: u32 = 1;
pub const TEXTURE_BIND_UNORDERED_ACCESS: u32 = 2;
pub const TEXTURE_BIND_DEPTH_STENCIL: u32 = 4;

pub const TEXTURE_MISC_DX_TYPELESS: u32 = 1;
pub const TEXTURE_MISC_ALLOW_GENERATE_MIPS: u32 = 2;
pub const TEXTURE_MISC_PROTECTED_CONTENT: u32 = 4;
pub const TEXTURE_MISC_AUTO_GENERATE_MIPS: u32 = 8;

pub const FORMAT_B5G6R5_UNORM: i32 = 1;
pub const FORMAT_B5G5R5A1_UNORM: i32 = 2;
pub const FORMAT_B4G4R4A4_UNORM: i32 = 3;
pub const FORMAT_R8G8B8A8_UNORM: i32 = 4;
pub const FORMAT_R8G8B8A8_UNORM_SRGB: i32 = 5;
pub const FORMAT_B8G8R8A8_UNORM: i32 = 6;
pub const FORMAT_B8G8R8A8_UNORM_SRGB: i32 = 7;
pub const FORMAT_B8G8R8X8_UNORM: i32 = 8;
pub const FORMAT_B8G8R8X8_UNORM_SRGB: i32 = 9;
pub const FORMAT_R16G16B16A16_FLOAT: i32 = 10;
pub const FORMAT_D16_UNORM: i32 = 11;
pub const FORMAT_D24_UNORM_S8_UINT: i32 = 12;
pub const FORMAT_D32_FLOAT: i32 = 13;
pub const FORMAT_D32_FLOAT_S8X24_UINT: i32 = 14;
pub const FORMAT_BC1_UNORM: i32 = 15;
pub const FORMAT_BC1_UNORM_SRGB: i32 = 16;
pub const FORMAT_BC2_UNORM: i32 = 17;
pub const FORMAT_BC2_UNORM_SRGB: i32 = 18;
pub const FORMAT_BC3_UNORM: i32 = 19;
pub const FORMAT_BC3_UNORM_SRGB: i32 = 20;
pub const FORMAT_BC6H_UF16: i32 = 21;
pub const FORMAT_BC6H_SF16: i32 = 22;
pub const FORMAT_BC7_UNORM: i32 = 23;
pub const FORMAT_BC7_UNORM_SRGB: i32 = 24;
pub const FORMAT_R11G11B10_FLOAT: i32 = 25;
pub const FORMAT_B8G8R8_UNORM: i32 = 27;

// `MirrorTextureDesc::options`

pub const MIRROR_POST_DISTORTION: u32 = 0x01;
pub const MIRROR_LEFT_EYE_ONLY: u32 = 0x02;
pub const MIRROR_RIGHT_EYE_ONLY: u32 = 0x04;
pub const MIRROR_FORCE_SYMMETRIC_FOV: u32 = 0x40;

// FOV stencil

pub const STENCIL_HIDDEN_AREA: i32 = 0;
pub const STENCIL_VISIBLE_AREA: i32 = 1;
pub const STENCIL_BORDER_LINE: i32 = 2;
pub const STENCIL_VISIBLE_RECTANGLE: i32 = 3;

/// `FovStencilDesc::flags`: the origin is at the bottom left.
pub const STENCIL_FLAG_BOTTOM_LEFT: u32 = 1;

// Basic structs

/// `ovrInitParams`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InitParams {
    pub flags: u32,
    pub requested_minor: u32,
    pub log_callback: Option<LogCallback>,
    pub user_data: usize,
    pub connection_timeout_ms: u32,
}

/// `ovrErrorInfo`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ErrorInfo {
    pub result: OvrResult,
    /// UTF-8, ends with a zero byte.
    pub text: [u8; 512],
}

impl Default for ErrorInfo {
    fn default() -> Self {
        Self {
            result: SUCCESS,
            text: [0; 512],
        }
    }
}

/// `ovrVector2i`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vector2i {
    pub x: i32,
    pub y: i32,
}

/// `ovrSizei`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizei {
    pub w: i32,
    pub h: i32,
}

/// `ovrRecti`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recti {
    pub pos: Vector2i,
    pub size: Sizei,
}

/// `ovrVector2f`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2f {
    pub x: f32,
    pub y: f32,
}

/// `ovrVector3f`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// `ovrQuatf`. The default is all zero, which is not a rotation; see [`Quatf::IDENTITY`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quatf {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quatf {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };
}

/// `ovrPosef`. The default is all zero, which is not a pose; see [`Posef::IDENTITY`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Posef {
    pub orientation: Quatf,
    pub position: Vector3f,
}

impl Posef {
    pub const IDENTITY: Self = Self {
        orientation: Quatf::IDENTITY,
        position: Vector3f {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    };
}

/// `ovrPoseStatef`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseStatef {
    pub pose: Posef,
    pub angular_velocity: Vector3f,
    pub linear_velocity: Vector3f,
    pub angular_acceleration: Vector3f,
    pub linear_acceleration: Vector3f,
    /// `TimeInSeconds`
    pub time: f64,
}

/// `ovrFovPort`: tangents of the half angles, all positive for a normal view.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FovPort {
    pub up: f32,
    pub down: f32,
    pub left: f32,
    pub right: f32,
}

/// `ovrMatrix4f`, by rows.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matrix4f {
    pub m: [[f32; 4]; 4],
}

/// `ovrGraphicsLuid`: the bytes of a Windows `LUID`.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphicsLuid {
    pub bytes: [u8; 8],
}

/// Windows `IID`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

// Headset and tracking structs

/// `ovrDetectResult`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetectResult {
    pub service_running: Bool,
    pub hmd_connected: Bool,
}

/// `ovrHmdDesc`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HmdDesc {
    pub hmd_type: i32,
    /// Written out, because the byte array behind it would otherwise start at 4.
    pub reserved: [u8; 4],
    pub product_name: [u8; 64],
    pub manufacturer: [u8; 64],
    pub vendor_id: i16,
    pub product_id: i16,
    pub serial: [u8; 24],
    pub firmware_major: i16,
    pub firmware_minor: i16,
    pub available_hmd_caps: u32,
    pub default_hmd_caps: u32,
    pub available_tracking_caps: u32,
    pub default_tracking_caps: u32,
    pub default_eye_fov: [FovPort; 2],
    pub max_eye_fov: [FovPort; 2],
    pub resolution: Sizei,
    pub refresh_rate: f32,
}

impl Default for HmdDesc {
    /// All zero: the answer for "no headset".
    fn default() -> Self {
        Self {
            hmd_type: 0,
            reserved: [0; 4],
            product_name: [0; 64],
            manufacturer: [0; 64],
            vendor_id: 0,
            product_id: 0,
            serial: [0; 24],
            firmware_major: 0,
            firmware_minor: 0,
            available_hmd_caps: 0,
            default_hmd_caps: 0,
            available_tracking_caps: 0,
            default_tracking_caps: 0,
            default_eye_fov: Default::default(),
            max_eye_fov: Default::default(),
            resolution: Default::default(),
            refresh_rate: 0.0,
        }
    }
}

/// `ovrTrackerDesc`: angles in radians, distances in metres.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackerDesc {
    pub h_fov: f32,
    pub v_fov: f32,
    pub near: f32,
    pub far: f32,
}

/// `ovrTrackerPose`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackerPose {
    pub flags: u32,
    pub pose: Posef,
    pub leveled_pose: Posef,
}

/// `ovrTrackingState`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackingState {
    pub head: PoseStatef,
    pub status: u32,
    pub hands: [PoseStatef; 2],
    pub hand_status: [u32; 2],
    pub calibrated_origin: Posef,
}

/// `ovrEyeRenderDesc` since SDK 1.17
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeRenderDesc {
    pub eye: i32,
    pub fov: FovPort,
    pub viewport: Recti,
    pub pixels_per_tan: Vector2f,
    pub hmd_to_eye_pose: Posef,
}

/// `ovrEyeRenderDesc` before SDK 1.17: the eye has an offset and no rotation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeRenderDescOld {
    pub eye: i32,
    pub fov: FovPort,
    pub viewport: Recti,
    pub pixels_per_tan: Vector2f,
    pub hmd_to_eye_offset: Vector3f,
}

/// `ovrSessionStatus`. Older SDK versions know only the first 6 or 8 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionStatus {
    pub visible: Bool,
    pub present: Bool,
    pub mounted: Bool,
    pub display_lost: Bool,
    pub should_quit: Bool,
    pub should_recenter: Bool,
    pub input_focus: Bool,
    pub overlay_present: Bool,
    pub depth_requested: Bool,
}

/// `ovrInputState`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputState {
    pub time: f64,
    pub buttons: u32,
    pub touches: u32,
    pub index_trigger: [f32; 2],
    pub hand_trigger: [f32; 2],
    pub thumbstick: [Vector2f; 2],
    pub controller_type: i32,
    pub index_trigger_no_deadzone: [f32; 2],
    pub hand_trigger_no_deadzone: [f32; 2],
    pub thumbstick_no_deadzone: [Vector2f; 2],
    pub index_trigger_raw: [f32; 2],
    pub hand_trigger_raw: [f32; 2],
    pub thumbstick_raw: [Vector2f; 2],
}

/// `ovrHmdColorDesc`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HmdColorDesc {
    pub color_space: i32,
}

/// `ovrTouchHapticsDesc`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchHapticsDesc {
    pub sample_rate_hz: i32,
    pub sample_size_bytes: i32,
    /// `QueueMinSizeToAvoidStarvation`
    pub queue_min_size: i32,
    pub submit_min_samples: i32,
    pub submit_max_samples: i32,
    pub submit_optimal_samples: i32,
}

// Vibration, boundary and audio structs

/// `ovrHapticsBuffer`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HapticsBuffer {
    pub samples: *const c_void,
    pub count: i32,
    pub submit_mode: i32,
}

/// `ovrHapticsPlaybackState`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HapticsPlaybackState {
    /// `RemainingQueueSpace`
    pub remaining: i32,
    /// `SamplesQueued`
    pub queued: i32,
}

/// `ovrBoundaryTestResult`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoundaryTestResult {
    pub triggering: Bool,
    /// `ClosestDistance` in metres, negative outside.
    pub distance: f32,
    /// `ClosestPoint`
    pub point: Vector3f,
    /// `ClosestPointNormal`
    pub normal: Vector3f,
}

/// `ovrAudioChannelData`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioChannelData {
    pub samples: *const f32,
    pub count: i32,
    pub frequency: i32,
}

/// `ovrHapticsClip`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HapticsClip {
    pub samples: *const c_void,
    pub count: i32,
}

// Texture and frame structs

/// `ovrTextureSwapChainDesc`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureSwapChainDesc {
    pub texture_type: i32,
    pub format: i32,
    pub array_size: i32,
    pub width: i32,
    pub height: i32,
    pub mips: i32,
    pub samples: i32,
    pub static_image: Bool,
    pub misc_flags: u32,
    pub bind_flags: u32,
}

/// `ovrViewScaleDesc` since SDK 1.17
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewScaleDesc {
    pub poses: [Posef; 2],
    pub scale: f32,
}

/// `ovrViewScaleDesc` before SDK 1.17
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewScaleDescOld {
    pub offsets: [Vector3f; 2],
    pub scale: f32,
}

/// `ovrLayerHeader`. For a requested minor version below 25 it ends before `reserved`, so the
/// layer body starts at byte 8.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerHeader {
    pub layer_type: i32,
    pub flags: u32,
    pub reserved: [u8; 128],
}

impl Default for LayerHeader {
    fn default() -> Self {
        Self {
            layer_type: LAYER_DISABLED,
            flags: 0,
            reserved: [0; 128],
        }
    }
}

/// `ovrLayerEyeFov` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeFovBody {
    pub color: [SwapChain; 2],
    pub viewport: [Recti; 2],
    pub fov: [FovPort; 2],
    pub render_pose: [Posef; 2],
    /// `SensorSampleTime`
    pub sample_time: f64,
}

/// `ovrLayerEyeFovDepth` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeFovDepthBody {
    pub eye_fov: EyeFovBody,
    pub depth: [SwapChain; 2],
    pub projection: TimewarpProjectionDesc,
}

/// `ovrTimewarpProjectionDesc`: the elements `[2][2]`, `[2][3]` and `[3][2]` of a projection.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimewarpProjectionDesc {
    pub projection22: f32,
    pub projection23: f32,
    pub projection32: f32,
}

/// `ovrLayerQuad` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuadBody {
    pub color: SwapChain,
    pub viewport: Recti,
    /// `QuadPoseCenter`
    pub pose: Posef,
    /// Metres.
    pub size: Vector2f,
}

/// `ovrLayerCylinder` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CylinderBody {
    pub color: SwapChain,
    pub viewport: Recti,
    /// `CylinderPoseCenter`
    pub pose: Posef,
    /// Metres.
    pub radius: f32,
    /// Radians.
    pub angle: f32,
    /// Width / height.
    pub aspect: f32,
}

/// `ovrLayerCube` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CubeBody {
    pub orientation: Quatf,
    pub color: SwapChain,
}

/// `ovrLayerEyeMatrix` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeMatrixBody {
    pub color: [SwapChain; 2],
    pub viewport: [Recti; 2],
    pub render_pose: [Posef; 2],
    pub matrix: [Matrix4f; 2],
    /// `SensorSampleTime`
    pub sample_time: f64,
}

/// `ovrTextureLayoutOctilinear`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Octilinear {
    pub warp_left: f32,
    pub warp_right: f32,
    pub warp_up: f32,
    pub warp_down: f32,
    /// Texels, like the other three sizes.
    pub size_left: f32,
    pub size_right: f32,
    pub size_up: f32,
    pub size_down: f32,
}

/// `ovrLayerEyeFovMultires` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MultiresBody {
    pub eye_fov: EyeFovBody,
    /// `TextureLayout`
    pub layout: i32,
    /// `TextureLayoutDesc`
    pub octilinear: [Octilinear; 2],
}

/// `ovrLayerDirect` without its header
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DirectBody {
    pub color: [SwapChain; 2],
    pub viewport: [Recti; 2],
}

// Mirror and stencil structs

/// `ovrMirrorTextureDesc`. Older SDK versions end before `options`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MirrorTextureDesc {
    pub format: i32,
    pub width: i32,
    pub height: i32,
    pub misc_flags: u32,
    pub options: u32,
}

/// `ovrFovStencilDesc`
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FovStencilDesc {
    pub stencil_type: i32,
    pub flags: u32,
    pub eye: i32,
    pub fov: FovPort,
    /// `HmdToEyeRotation`
    pub rotation: Quatf,
}

/// The description of `ovr_GetViewportStencil`, the older name: [`FovStencilDesc`] without flags.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportStencilDesc {
    pub stencil_type: i32,
    pub eye: i32,
    pub fov: FovPort,
    /// `HmdToEyeRotation`
    pub rotation: Quatf,
}

/// `ovrFovStencilMeshBuffer`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StencilMeshBuffer {
    pub alloc_vertices: i32,
    pub used_vertices: i32,
    pub vertices: *mut Vector2f,
    pub alloc_indices: i32,
    pub used_indices: i32,
    pub indices: *mut u16,
}

/// `ovrPerfStatsPerCompositorFrame`; times in seconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerfFrame {
    pub hmd_vsync: i32,
    pub app_frame: i32,
    pub app_dropped: i32,
    pub motion_to_photon: f32,
    pub queue_ahead: f32,
    pub app_cpu: f32,
    pub app_gpu: f32,
    pub comp_frame: i32,
    pub comp_dropped: i32,
    pub comp_latency: f32,
    pub comp_cpu: f32,
    pub comp_gpu: f32,
    pub comp_cpu_start_to_gpu_end: f32,
    pub comp_gpu_end_to_vsync: f32,
    pub asw_active: Bool,
    pub asw_toggles: i32,
    pub asw_presented: i32,
    pub asw_failed: i32,
}

/// `ovrPerfStats` since SDK 1.14
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerfStats {
    /// Newest first.
    pub frames: [PerfFrame; 5],
    pub count: i32,
    pub dropped: Bool,
    pub adaptive_scale: f32,
    pub asw_available: Bool,
    pub visible_pid: u32,
}

// Function types, one per typed export. The DLL proves each export with one of them and the test
// game casts each `GetProcAddress` result to the same type, so the two cannot disagree.

// System

pub type FnInitialize = unsafe extern "C" fn(params: *const InitParams) -> OvrResult;
pub type FnShutdown = unsafe extern "C" fn();
pub type FnGetVersionString = unsafe extern "C" fn() -> *const c_char;
pub type FnGetLastErrorInfo = unsafe extern "C" fn(info: *mut ErrorInfo);
pub type FnTraceMessage = unsafe extern "C" fn(level: i32, message: *const c_char) -> i32;
pub type FnIdentifyClient = unsafe extern "C" fn(identity: *const c_char) -> OvrResult;
pub type FnReportClientInfo = unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> OvrResult;
pub type FnReportCompilerInfo = unsafe extern "C" fn(u32) -> OvrResult;
pub type FnDetect = unsafe extern "C" fn(timeout_ms: i32) -> DetectResult;
pub type FnCreate = unsafe extern "C" fn(*mut Session, *mut GraphicsLuid) -> OvrResult;
pub type FnDestroy = unsafe extern "C" fn(Session);

// Headset and tracking

pub type FnGetHmdDesc = unsafe extern "C" fn(Session) -> HmdDesc;
pub type FnGetSessionStatus = unsafe extern "C" fn(Session, *mut SessionStatus) -> OvrResult;
pub type FnGetTrackerCount = unsafe extern "C" fn(Session) -> u32;
pub type FnGetTrackerDesc = unsafe extern "C" fn(Session, index: u32) -> TrackerDesc;
pub type FnGetTrackerPose = unsafe extern "C" fn(Session, index: u32) -> TrackerPose;
pub type FnGetTrackingCaps = unsafe extern "C" fn(Session) -> u32;
pub type FnConfigureTracking =
    unsafe extern "C" fn(Session, requested: u32, required: u32) -> OvrResult;
pub type FnGetEnabledCaps = unsafe extern "C" fn(Session) -> u32;
pub type FnSetEnabledCaps = unsafe extern "C" fn(Session, caps: u32);
pub type FnGetTrackingOriginType = unsafe extern "C" fn(Session) -> i32;
pub type FnSetTrackingOriginType = unsafe extern "C" fn(Session, origin: i32) -> OvrResult;
pub type FnClearShouldRecenterFlag = unsafe extern "C" fn(Session);
pub type FnGetTrackingState =
    unsafe extern "C" fn(Session, time: f64, latency_marker: Bool) -> TrackingState;
pub type FnGetTrackingStateWithSensorData = unsafe extern "C" fn(
    Session,
    time: f64,
    latency_marker: Bool,
    sensor_data: *mut c_void,
) -> TrackingState;
pub type FnGetDevicePoses = unsafe extern "C" fn(
    Session,
    types: *const i32,
    count: i32,
    time: f64,
    poses: *mut PoseStatef,
) -> OvrResult;
pub type FnGetConnectedControllerTypes = unsafe extern "C" fn(Session) -> u32;
pub type FnGetFovTextureSize =
    unsafe extern "C" fn(Session, eye: i32, fov: FovPort, scale: f32) -> Sizei;
/// The export returns the old struct. The public header's function of the same name lives inside
/// the game and calls `ovr_GetRenderDesc2`.
pub type FnGetRenderDesc =
    unsafe extern "C" fn(Session, eye: i32, fov: FovPort) -> EyeRenderDescOld;
pub type FnGetRenderDesc2 = unsafe extern "C" fn(Session, eye: i32, fov: FovPort) -> EyeRenderDesc;
pub type FnGetTimeInSeconds = unsafe extern "C" fn() -> f64;

// Textures, frames, statistics

pub type FnCreateTextureSwapChainDX = unsafe extern "C" fn(
    Session,
    device: *mut c_void,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult;
pub type FnGetTextureSwapChainBufferDX = unsafe extern "C" fn(
    Session,
    SwapChain,
    index: i32,
    iid: Guid,
    buffer: *mut *mut c_void,
) -> OvrResult;
pub type FnGetTextureSwapChainLength =
    unsafe extern "C" fn(Session, SwapChain, length: *mut i32) -> OvrResult;
pub type FnGetTextureSwapChainCurrentIndex =
    unsafe extern "C" fn(Session, SwapChain, index: *mut i32) -> OvrResult;
pub type FnGetTextureSwapChainDesc =
    unsafe extern "C" fn(Session, SwapChain, desc: *mut TextureSwapChainDesc) -> OvrResult;
pub type FnCommitTextureSwapChain = unsafe extern "C" fn(Session, SwapChain) -> OvrResult;
pub type FnDestroyTextureSwapChain = unsafe extern "C" fn(Session, SwapChain);
pub type FnWaitToBeginFrame = unsafe extern "C" fn(Session, frame_index: i64) -> OvrResult;
pub type FnBeginFrame = unsafe extern "C" fn(Session, frame_index: i64) -> OvrResult;
pub type FnEndFrame = unsafe extern "C" fn(
    Session,
    frame_index: i64,
    view_scale: *const ViewScaleDesc,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult;
/// The export takes the old view scale struct, like [`FnGetRenderDesc`].
pub type FnSubmitFrame = unsafe extern "C" fn(
    Session,
    frame_index: i64,
    view_scale: *const ViewScaleDescOld,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult;
pub type FnSubmitFrame2 = unsafe extern "C" fn(
    Session,
    frame_index: i64,
    view_scale: *const ViewScaleDesc,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult;
pub type FnGetPredictedDisplayTime = unsafe extern "C" fn(Session, frame_index: i64) -> f64;
pub type FnGetPerfStats = unsafe extern "C" fn(Session, *mut PerfStats) -> OvrResult;
pub type FnResetPerfStats = unsafe extern "C" fn(Session) -> OvrResult;

// Controllers and vibration

pub type FnGetInputState =
    unsafe extern "C" fn(Session, controller: i32, *mut InputState) -> OvrResult;
pub type FnSetControllerVibration =
    unsafe extern "C" fn(Session, controller: i32, frequency: f32, amplitude: f32) -> OvrResult;
pub type FnSubmitControllerVibration =
    unsafe extern "C" fn(Session, controller: i32, *const HapticsBuffer) -> OvrResult;
pub type FnGetControllerVibrationState =
    unsafe extern "C" fn(Session, controller: i32, *mut HapticsPlaybackState) -> OvrResult;
pub type FnGetControllerPositionUncertainty =
    unsafe extern "C" fn(Session, hand: i32, *mut f64) -> OvrResult;

// Origin and boundary

pub type FnRecenterTrackingOrigin = unsafe extern "C" fn(Session) -> OvrResult;
pub type FnSpecifyTrackingOrigin = unsafe extern "C" fn(Session, origin: Posef) -> OvrResult;
pub type FnTestBoundary = unsafe extern "C" fn(
    Session,
    devices: i32,
    boundary: i32,
    *mut BoundaryTestResult,
) -> OvrResult;
pub type FnTestBoundaryPoint = unsafe extern "C" fn(
    Session,
    point: *const Vector3f,
    boundary: i32,
    *mut BoundaryTestResult,
) -> OvrResult;
pub type FnGetBoundaryGeometry = unsafe extern "C" fn(
    Session,
    boundary: i32,
    points: *mut Vector3f,
    count: *mut i32,
) -> OvrResult;
pub type FnGetBoundaryDimensions =
    unsafe extern "C" fn(Session, boundary: i32, *mut Vector3f) -> OvrResult;
pub type FnGetBoundaryVisible = unsafe extern "C" fn(Session, visible: *mut Bool) -> OvrResult;
pub type FnRequestBoundaryVisible = unsafe extern "C" fn(Session, visible: Bool) -> OvrResult;
pub type FnSetBoundaryLookAndFeel =
    unsafe extern "C" fn(Session, color: *const [f32; 4]) -> OvrResult;
pub type FnResetBoundaryLookAndFeel = unsafe extern "C" fn(Session) -> OvrResult;

// Audio

pub type FnGetAudioDeviceOutWaveId = unsafe extern "C" fn(id: *mut u32) -> OvrResult;
pub type FnGetAudioDeviceOutGuid = unsafe extern "C" fn(guid: *mut Guid) -> OvrResult;
/// The text has room for 128 characters.
pub type FnGetAudioDeviceOutGuidStr = unsafe extern "C" fn(text: *mut u16) -> OvrResult;
pub type FnGetAudioDeviceInWaveId = unsafe extern "C" fn(id: *mut u32) -> OvrResult;
pub type FnGetAudioDeviceInGuid = unsafe extern "C" fn(guid: *mut Guid) -> OvrResult;
/// The text has room for 128 characters.
pub type FnGetAudioDeviceInGuidStr = unsafe extern "C" fn(text: *mut u16) -> OvrResult;
pub type FnReadWavFromBuffer = unsafe extern "C" fn(
    *mut AudioChannelData,
    wav: *const c_void,
    size: i32,
    channel: i32,
) -> OvrResult;
pub type FnGenHapticsFromAudioData =
    unsafe extern "C" fn(*mut HapticsClip, *const AudioChannelData, mode: i32) -> OvrResult;

// Properties

pub type FnGetBool = unsafe extern "C" fn(Session, name: *const c_char, default: Bool) -> Bool;
pub type FnSetBool = unsafe extern "C" fn(Session, name: *const c_char, value: Bool) -> Bool;
pub type FnGetInt = unsafe extern "C" fn(Session, name: *const c_char, default: i32) -> i32;
pub type FnSetInt = unsafe extern "C" fn(Session, name: *const c_char, value: i32) -> Bool;
pub type FnGetFloat = unsafe extern "C" fn(Session, name: *const c_char, default: f32) -> f32;
pub type FnSetFloat = unsafe extern "C" fn(Session, name: *const c_char, value: f32) -> Bool;
pub type FnGetFloatArray =
    unsafe extern "C" fn(Session, name: *const c_char, values: *mut f32, capacity: u32) -> u32;
pub type FnSetFloatArray =
    unsafe extern "C" fn(Session, name: *const c_char, values: *const f32, count: u32) -> Bool;
pub type FnGetString =
    unsafe extern "C" fn(Session, name: *const c_char, default: *const c_char) -> *const c_char;
pub type FnSetString =
    unsafe extern "C" fn(Session, name: *const c_char, value: *const c_char) -> Bool;

// Special

pub type FnGetTouchHapticsDesc =
    unsafe extern "C" fn(Session, controller_type: i32) -> TouchHapticsDesc;
pub type FnGetHmdColorDesc = unsafe extern "C" fn(Session) -> HmdColorDesc;
pub type FnSetClientColorDesc = unsafe extern "C" fn(Session, *const HmdColorDesc) -> OvrResult;
pub type FnGetExternalCameras =
    unsafe extern "C" fn(Session, cameras: *mut c_void, count: *mut u32) -> OvrResult;
pub type FnSetExternalCameraProperties = unsafe extern "C" fn(
    Session,
    name: *const c_char,
    intrinsics: *const c_void,
    extrinsics: *const c_void,
) -> OvrResult;
pub type FnCreateMirrorTextureDX = unsafe extern "C" fn(
    Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult;
pub type FnCreateMirrorTextureWithOptionsDX = unsafe extern "C" fn(
    Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult;
pub type FnGetMirrorTextureBufferDX =
    unsafe extern "C" fn(Session, Mirror, iid: Guid, buffer: *mut *mut c_void) -> OvrResult;
pub type FnDestroyMirrorTexture = unsafe extern "C" fn(Session, Mirror);
pub type FnGetFovStencil = unsafe extern "C" fn(
    Session,
    desc: *const FovStencilDesc,
    mesh: *mut StencilMeshBuffer,
) -> OvrResult;
/// The older name of `ovr_GetFovStencil`.
pub type FnGetViewportStencil = unsafe extern "C" fn(
    Session,
    desc: *const ViewportStencilDesc,
    mesh: *mut StencilMeshBuffer,
) -> OvrResult;
pub type FnEnableExtension = unsafe extern "C" fn(Session, extension: i32) -> OvrResult;
pub type FnIsExtensionSupported =
    unsafe extern "C" fn(Session, extension: i32, supported: *mut Bool) -> OvrResult;
/// `ovrMatrix4f_Projection`
pub type FnMatrix4fProjection =
    unsafe extern "C" fn(fov: FovPort, near: f32, far: f32, flags: u32) -> Matrix4f;
/// `ovrMatrix4f_OrthoSubProjection`
pub type FnMatrix4fOrthoSubProjection = unsafe extern "C" fn(
    projection: Matrix4f,
    ortho_scale: Vector2f,
    ortho_distance: f32,
    hmd_to_eye_offset_x: f32,
) -> Matrix4f;
/// `ovrTimewarpProjectionDesc_FromProjection`
pub type FnTimewarpProjectionDescFromProjection =
    unsafe extern "C" fn(projection: Matrix4f, flags: u32) -> TimewarpProjectionDesc;
/// `ovrPosef_FlipHandedness`
pub type FnPosefFlipHandedness = unsafe extern "C" fn(input: *const Posef, output: *mut Posef);
pub type FnCalcEyePoses = unsafe extern "C" fn(
    head_pose: Posef,
    hmd_to_eye_offsets: *const Vector3f,
    eye_poses: *mut Posef,
);
pub type FnGetEyePoses = unsafe extern "C" fn(
    Session,
    frame_index: i64,
    latency_marker: Bool,
    hmd_to_eye_offsets: *const Vector3f,
    eye_poses: *mut Posef,
    sample_time: *mut f64,
);
pub type FnReleaseAudioChannelData = unsafe extern "C" fn(*mut c_void);
pub type FnReleaseHapticsClip = unsafe extern "C" fn(*mut c_void);

// OpenGL

pub type FnCreateTextureSwapChainGL = unsafe extern "C" fn(
    Session,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult;
pub type FnGetTextureSwapChainBufferGL =
    unsafe extern "C" fn(Session, SwapChain, index: i32, texture: *mut u32) -> OvrResult;
pub type FnCreateMirrorTextureGL =
    unsafe extern "C" fn(Session, desc: *const MirrorTextureDesc, mirror: *mut Mirror) -> OvrResult;
pub type FnCreateMirrorTextureWithOptionsGL =
    unsafe extern "C" fn(Session, desc: *const MirrorTextureDesc, mirror: *mut Mirror) -> OvrResult;
pub type FnGetMirrorTextureBufferGL =
    unsafe extern "C" fn(Session, Mirror, texture: *mut u32) -> OvrResult;

// Vulkan: `VkInstance`, `VkPhysicalDevice`, `VkDevice` and `VkQueue` are pointers, a `VkImage` is
// a number with 64 bits.

pub type FnGetInstanceExtensionsVk =
    unsafe extern "C" fn(GraphicsLuid, names: *mut c_char, size: *mut u32) -> OvrResult;
pub type FnGetDeviceExtensionsVk =
    unsafe extern "C" fn(GraphicsLuid, names: *mut c_char, size: *mut u32) -> OvrResult;
pub type FnGetSessionPhysicalDeviceVk = unsafe extern "C" fn(
    Session,
    GraphicsLuid,
    instance: *mut c_void,
    physical_device: *mut *mut c_void,
) -> OvrResult;
/// Also the type of the misspelt `ovr_SetSynchonizationQueueVk`.
pub type FnSetSynchronizationQueueVk =
    unsafe extern "C" fn(Session, queue: *mut c_void) -> OvrResult;
pub type FnCreateTextureSwapChainVk = unsafe extern "C" fn(
    Session,
    device: *mut c_void,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult;
pub type FnGetTextureSwapChainBufferVk =
    unsafe extern "C" fn(Session, SwapChain, index: i32, image: *mut u64) -> OvrResult;
pub type FnCreateMirrorTextureWithOptionsVk = unsafe extern "C" fn(
    Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult;
pub type FnGetMirrorTextureBufferVk =
    unsafe extern "C" fn(Session, Mirror, image: *mut u64) -> OvrResult;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::mem::offset_of;

    // Checked by the compiler, so a Windows build without running the tests proves them too.
    macro_rules! layout {
        ($t:ty, $size:literal / $align:literal $(, $field:ident $offset:literal)* $(,)?) => {
            const {
                assert!(size_of::<$t>() == $size, concat!("size of ", stringify!($t)));
                assert!(align_of::<$t>() == $align, concat!("alignment of ", stringify!($t)));
                $(assert!(
                    offset_of!($t, $field) == $offset,
                    concat!("offset of ", stringify!($t), ".", stringify!($field))
                );)*
            }
        };
    }

    #[test]
    fn basic_layouts() {
        layout!(InitParams, 32 / 8, flags 0, requested_minor 4, log_callback 8, user_data 16,
            connection_timeout_ms 24);
        layout!(ErrorInfo, 516 / 4, result 0, text 4);
        layout!(Vector2i, 8 / 4, x 0, y 4);
        layout!(Sizei, 8 / 4, w 0, h 4);
        layout!(Vector2f, 8 / 4, x 0, y 4);
        layout!(Vector3f, 12 / 4, x 0, y 4, z 8);
        layout!(Recti, 16 / 4, pos 0, size 8);
        layout!(Quatf, 16 / 4, x 0, y 4, z 8, w 12);
        layout!(FovPort, 16 / 4, up 0, down 4, left 8, right 12);
        layout!(Posef, 28 / 4, orientation 0, position 16);
        layout!(PoseStatef, 88 / 8, pose 0, angular_velocity 28, linear_velocity 40,
            angular_acceleration 52, linear_acceleration 64, time 80);
        layout!(GraphicsLuid, 8 / 8);
        layout!(Guid, 16 / 4, data1 0, data2 4, data3 6, data4 8);
        layout!(Matrix4f, 64 / 4);
    }

    #[test]
    fn headset_and_tracking_layouts() {
        layout!(HmdDesc, 264 / 8, hmd_type 0, product_name 8, manufacturer 72, vendor_id 136,
            product_id 138, serial 140, firmware_major 164, firmware_minor 166,
            available_hmd_caps 168, default_hmd_caps 172, available_tracking_caps 176,
            default_tracking_caps 180, default_eye_fov 184, max_eye_fov 216, resolution 248,
            refresh_rate 256);
        layout!(TrackerDesc, 16 / 8, h_fov 0, v_fov 4, near 8, far 12);
        layout!(TrackerPose, 64 / 8, flags 0, pose 4, leveled_pose 32);
        layout!(TrackingState, 312 / 8, head 0, status 88, hands 96, hand_status 272,
            calibrated_origin 280);
        layout!(EyeRenderDesc, 72 / 4, eye 0, fov 4, viewport 20, pixels_per_tan 36,
            hmd_to_eye_pose 44);
        layout!(EyeRenderDescOld, 56 / 4, eye 0, fov 4, viewport 20, pixels_per_tan 36,
            hmd_to_eye_offset 44);
        layout!(SessionStatus, 9 / 1, visible 0, present 1, mounted 2, display_lost 3,
            should_quit 4, should_recenter 5, input_focus 6, overlay_present 7, depth_requested 8);
        layout!(InputState, 120 / 8, time 0, buttons 8, touches 12, index_trigger 16,
            hand_trigger 24, thumbstick 32, controller_type 48, index_trigger_no_deadzone 52,
            hand_trigger_no_deadzone 60, thumbstick_no_deadzone 68, index_trigger_raw 84,
            hand_trigger_raw 92, thumbstick_raw 100);
        layout!(DetectResult, 8 / 8, service_running 0, hmd_connected 1);
        layout!(HmdColorDesc, 8 / 8, color_space 0);
        layout!(TouchHapticsDesc, 24 / 8, sample_rate_hz 0, sample_size_bytes 4,
            queue_min_size 8, submit_min_samples 12, submit_max_samples 16,
            submit_optimal_samples 20);
    }

    #[test]
    fn frame_layouts() {
        layout!(ViewScaleDesc, 60 / 4, poses 0, scale 56);
        layout!(ViewScaleDescOld, 28 / 4, offsets 0, scale 24);
        layout!(TextureSwapChainDesc, 40 / 4, texture_type 0, format 4, array_size 8, width 12,
            height 16, mips 20, samples 24, static_image 28, misc_flags 32, bind_flags 36);
        layout!(LayerHeader, 136 / 8, layer_type 0, flags 4, reserved 8);
        layout!(EyeFovBody, 144 / 8, color 0, viewport 16, fov 48, render_pose 80,
            sample_time 136);
        layout!(EyeFovDepthBody, 176 / 8, eye_fov 0, depth 144, projection 160);
        layout!(TimewarpProjectionDesc, 12 / 4, projection22 0, projection23 4, projection32 8);
        layout!(QuadBody, 64 / 8, color 0, viewport 8, pose 24, size 52);
        layout!(CylinderBody, 64 / 8, color 0, viewport 8, pose 24, radius 52, angle 56,
            aspect 60);
        layout!(CubeBody, 24 / 8, orientation 0, color 16);
        layout!(EyeMatrixBody, 240 / 8, color 0, viewport 16, render_pose 48, matrix 104,
            sample_time 232);
        layout!(Octilinear, 32 / 8, warp_left 0, warp_right 4, warp_up 8, warp_down 12,
            size_left 16, size_right 20, size_up 24, size_down 28);
        layout!(MultiresBody, 216 / 8, eye_fov 0, layout 144, octilinear 152);
        layout!(DirectBody, 48 / 8, color 0, viewport 16);
        layout!(PerfFrame, 72 / 4, hmd_vsync 0, app_frame 4, app_dropped 8, motion_to_photon 12,
            queue_ahead 16, app_cpu 20, app_gpu 24, comp_frame 28, comp_dropped 32,
            comp_latency 36, comp_cpu 40, comp_gpu 44, comp_cpu_start_to_gpu_end 48,
            comp_gpu_end_to_vsync 52, asw_active 56, asw_toggles 60, asw_presented 64,
            asw_failed 68);
        layout!(PerfStats, 380 / 4, frames 0, count 360, dropped 364, adaptive_scale 368,
            asw_available 372, visible_pid 376);

        #[repr(C)]
        struct Layer<B> {
            header: LayerHeader,
            body: B,
        }
        layout!(Layer<EyeFovBody>, 280 / 8, header 0, body 136);
        layout!(Layer<EyeFovDepthBody>, 312 / 8, header 0, body 136);
    }

    #[test]
    fn mirror_and_stencil_layouts() {
        layout!(MirrorTextureDesc, 20 / 4, format 0, width 4, height 8, misc_flags 12,
            options 16);
        layout!(FovStencilDesc, 48 / 8, stencil_type 0, flags 4, eye 8, fov 12, rotation 28);
        layout!(ViewportStencilDesc, 40 / 8, stencil_type 0, eye 4, fov 8, rotation 24);
        layout!(StencilMeshBuffer, 32 / 8, alloc_vertices 0, used_vertices 4, vertices 8,
            alloc_indices 16, used_indices 20, indices 24);
    }

    #[test]
    fn haptics_boundary_and_audio_layouts() {
        layout!(HapticsBuffer, 16 / 8, samples 0, count 8, submit_mode 12);
        layout!(HapticsPlaybackState, 8 / 4, remaining 0, queued 4);
        layout!(BoundaryTestResult, 32 / 4, triggering 0, distance 4, point 8, normal 20);
        layout!(AudioChannelData, 16 / 8, samples 0, count 8, frequency 12);
        layout!(HapticsClip, 16 / 8, samples 0, count 8);
    }

    #[test]
    fn every_function_type_names_an_export() {
        let exports: BTreeSet<String> = include_str!("../../../docs/eksporty-libovr.txt")
            .lines()
            .map(|name| name.trim().replacen("ovr", "Fn", 1).replace('_', ""))
            .collect();
        let types: BTreeSet<&str> = include_str!("abi.rs")
            .lines()
            .filter_map(|line| line.strip_prefix("pub type Fn"))
            .filter_map(|rest| rest.split(' ').next())
            .collect();
        assert_eq!(types.len(), 113);
        for name in types {
            assert!(
                exports.contains(&format!("Fn{name}")),
                "no export for Fn{name}"
            );
        }
    }
}
