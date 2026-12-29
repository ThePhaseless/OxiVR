//! The OpenXR instance: loader, function table, errors and clocks.
#![cfg(windows)]

use std::ffi::{CStr, OsString, c_char, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use openxr_sys::{self as sys, Handle, pfn};
use oxivr_core::abi::{
    self, ERROR_DISPLAY_LOST, ERROR_MISMATCHED_ADAPTERS, ERROR_NO_HMD, ERROR_SERVICE_CONNECTION,
    ERROR_SERVICE_ERROR, FovPort, LOG_ERROR, LOG_INFO, Quatf, Sizei, Vector3f,
};
use oxivr_core::frame::FrameTime;
use oxivr_core::optics;
use oxivr_core::stencil::Mask;
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D11::D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW, GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH,
    LoadLibraryExW,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{HSTRING, PCWSTR, s};

use crate::guard::{OvrError, Result, log_once};
use crate::swap::runtime_call;
use crate::{changed, debug};

pub const VIEWS: sys::ViewConfigurationType = sys::ViewConfigurationType::PRIMARY_STEREO;

/// The adapter of the headset.
pub type Luid = LUID;

/// Builds the table of the OpenXR functions that we call.
macro_rules! functions {
    ($($field:ident: $name:ident,)+) => {
        pub struct Functions {
            $(pub $field: pfn::$name,)+
        }

        impl Functions {
            fn load(get: pfn::GetInstanceProcAddr, instance: sys::Instance) -> Result<Self> {
                Ok(Self {
                    $($field: {
                        let function = function(get, instance, concat!("xr", stringify!($name), "\0"))?;
                        // SAFETY: OpenXR defines the type of the function with this name.
                        unsafe { std::mem::transmute::<pfn::VoidFunction, pfn::$name>(function) }
                    },)+
                })
            }
        }
    };
}

functions! {
    destroy_instance: DestroyInstance,
    get_system: GetSystem,
    get_d3d11_graphics_requirements: GetD3D11GraphicsRequirementsKHR,
    enumerate_view_configuration_views: EnumerateViewConfigurationViews,
    enumerate_environment_blend_modes: EnumerateEnvironmentBlendModes,
    time_to_counter: ConvertTimeToWin32PerformanceCounterKHR,
    counter_to_time: ConvertWin32PerformanceCounterToTimeKHR,
    poll_event: PollEvent,
    create_session: CreateSession,
    destroy_session: DestroySession,
    begin_session: BeginSession,
    end_session: EndSession,
    wait_frame: WaitFrame,
    begin_frame: BeginFrame,
    end_frame: EndFrame,
    enumerate_reference_spaces: EnumerateReferenceSpaces,
    create_reference_space: CreateReferenceSpace,
    destroy_space: DestroySpace,
    get_reference_space_bounds_rect: GetReferenceSpaceBoundsRect,
    locate_space: LocateSpace,
    locate_views: LocateViews,
    string_to_path: StringToPath,
    path_to_string: PathToString,
    create_action_set: CreateActionSet,
    create_action: CreateAction,
    suggest_interaction_profile_bindings: SuggestInteractionProfileBindings,
    attach_session_action_sets: AttachSessionActionSets,
    create_action_space: CreateActionSpace,
    sync_actions: SyncActions,
    get_action_state_boolean: GetActionStateBoolean,
    get_action_state_float: GetActionStateFloat,
    get_action_state_vector2f: GetActionStateVector2f,
    get_action_state_pose: GetActionStatePose,
    get_current_interaction_profile: GetCurrentInteractionProfile,
    apply_haptic_feedback: ApplyHapticFeedback,
    stop_haptic_feedback: StopHapticFeedback,
    enumerate_swapchain_formats: EnumerateSwapchainFormats,
    create_swapchain: CreateSwapchain,
    destroy_swapchain: DestroySwapchain,
    enumerate_swapchain_images: EnumerateSwapchainImages,
    acquire_swapchain_image: AcquireSwapchainImage,
    wait_swapchain_image: WaitSwapchainImage,
    release_swapchain_image: ReleaseSwapchainImage,
}

fn function(
    get: pfn::GetInstanceProcAddr,
    instance: sys::Instance,
    name: &'static str,
) -> Result<pfn::VoidFunction> {
    let mut function = None;
    let result = unsafe { get(instance, name.as_ptr().cast(), &mut function) };
    let name = name.trim_end_matches('\0');
    check(name, result)?;
    function.ok_or_else(|| {
        OvrError::new(
            ERROR_SERVICE_ERROR,
            format!("the OpenXR runtime has no {name}"),
        )
    })
}

/// The runtime is gone. Then only the destroying functions of the instance work, and only the next
/// `ovr_Initialize` helps. For the whole process, because there is one instance at a time.
static INSTANCE_LOST: AtomicBool = AtomicBool::new(false);

pub fn instance_lost() -> bool {
    INSTANCE_LOST.load(Ordering::SeqCst)
}

pub fn set_instance_lost() {
    INSTANCE_LOST.store(true, Ordering::SeqCst);
}

/// Makes an OpenXR call without judging its result. The debug mode measures it.
pub fn raw_call(name: &'static str, run: impl FnOnce() -> sys::Result) -> sys::Result {
    debug::outside(name, |result: &sys::Result| result.into_raw(), run)
}

/// `raw_call`, where only a negative result is a failure.
pub fn call(name: &'static str, run: impl FnOnce() -> sys::Result) -> Result<sys::Result> {
    let result = raw_call(name, run);
    check(name, result).map(|()| result)
}

/// Only a negative result is a failure; OpenXR has several success codes.
fn check(call: &str, result: sys::Result) -> Result<()> {
    if result.into_raw() >= 0 {
        return Ok(());
    }
    let code = match result {
        sys::Result::ERROR_SESSION_LOST => ERROR_DISPLAY_LOST,
        sys::Result::ERROR_INSTANCE_LOST => {
            set_instance_lost();
            ERROR_SERVICE_ERROR
        }
        sys::Result::ERROR_FORM_FACTOR_UNAVAILABLE => ERROR_NO_HMD,
        sys::Result::ERROR_GRAPHICS_DEVICE_INVALID => ERROR_MISMATCHED_ADAPTERS,
        _ => ERROR_SERVICE_ERROR,
    };
    Err(OvrError::new(
        code,
        format!("{call} failed: {result:?} ({})", result.into_raw()),
    ))
}

/// Calls an OpenXR function that fills a list: once for the length, once for the content.
/// `empty` is an unused entry.
pub fn enumerate<T: Copy>(
    name: &'static str,
    empty: T,
    function: impl Fn(u32, *mut u32, *mut T) -> sys::Result,
) -> Result<Vec<T>> {
    let mut count = 0;
    call(name, || function(0, &mut count, ptr::null_mut()))?;
    let mut list = vec![empty; count as usize];
    call(name, || function(count, &mut count, list.as_mut_ptr()))?;
    list.truncate(count as usize);
    Ok(list)
}

/// A name in the fixed size that OpenXR wants.
pub fn fixed_name<const N: usize>(name: &str) -> [c_char; N] {
    assert!(name.len() < N);
    let mut fixed = [0; N];
    for (out, byte) in fixed.iter_mut().zip(name.bytes()) {
        *out = byte as c_char;
    }
    fixed
}

pub fn pose_from_xr(pose: sys::Posef) -> abi::Posef {
    abi::Posef {
        orientation: Quatf {
            x: pose.orientation.x,
            y: pose.orientation.y,
            z: pose.orientation.z,
            w: pose.orientation.w,
        },
        position: vector_from_xr(pose.position),
    }
}

pub fn pose_to_xr(pose: abi::Posef) -> sys::Posef {
    let (q, p) = (pose.orientation, pose.position);
    sys::Posef {
        orientation: sys::Quaternionf {
            x: q.x,
            y: q.y,
            z: q.z,
            w: q.w,
        },
        position: sys::Vector3f {
            x: p.x,
            y: p.y,
            z: p.z,
        },
    }
}

pub fn vector_from_xr(v: sys::Vector3f) -> Vector3f {
    Vector3f {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

/// What `xrLocateViews` says about the two eyes.
#[derive(Clone, Copy, Debug)]
pub struct EyeViews {
    pub fov: [FovPort; 2],
    /// `None` while the runtime does not know the poses.
    pub poses: Option<[abi::Posef; 2]>,
}

/// An `XrInstance`. It has no `Drop`: whoever owns it calls `destroy`, because other handles may
/// only be used before that.
pub struct Xr {
    pub instance: sys::Instance,
    pub functions: Functions,
    /// `None` when the runtime does not offer `XR_KHR_visibility_mask`.
    visibility_mask: Option<pfn::GetVisibilityMaskKHR>,
}

impl Xr {
    pub fn create() -> Result<Self> {
        // It tells about the instance before.
        INSTANCE_LOST.store(false, Ordering::SeqCst);
        let _mark = runtime_call();
        let get = load_loader()?;
        let create = function(get, sys::Instance::NULL, "xrCreateInstance\0")?;
        // SAFETY: OpenXR defines the type of the function with this name.
        let create =
            unsafe { std::mem::transmute::<pfn::VoidFunction, pfn::CreateInstance>(create) };

        // An error is in the log, and `xrCreateInstance` tells whether the runtime works at all.
        let offered = offered_extensions(get).unwrap_or_default();
        let offers_mask = has_extension(&offered, sys::KHR_VISIBILITY_MASK_EXTENSION_NAME);
        let mut extensions = vec![
            sys::KHR_D3D11_ENABLE_EXTENSION_NAME.as_ptr().cast(),
            sys::KHR_WIN32_CONVERT_PERFORMANCE_COUNTER_TIME_EXTENSION_NAME
                .as_ptr()
                .cast(),
        ];
        if offers_mask {
            extensions.push(sys::KHR_VISIBILITY_MASK_EXTENSION_NAME.as_ptr().cast());
        }
        if has_extension(&offered, sys::EXT_USER_PRESENCE_EXTENSION_NAME) {
            extensions.push(sys::EXT_USER_PRESENCE_EXTENSION_NAME.as_ptr().cast());
        }
        let info = sys::InstanceCreateInfo {
            ty: sys::InstanceCreateInfo::TYPE,
            next: ptr::null(),
            create_flags: sys::InstanceCreateFlags::EMPTY,
            // Always our own name: runtimes change their behaviour for some engine names.
            application_info: sys::ApplicationInfo {
                application_name: fixed_name("OxiVR"),
                application_version: 1,
                engine_name: fixed_name("OxiVR"),
                engine_version: 1,
                // 1.0 is the version that every runtime has.
                api_version: sys::Version::new(1, 0, 0),
            },
            enabled_api_layer_count: 0,
            enabled_api_layer_names: ptr::null(),
            enabled_extension_count: extensions.len() as u32,
            enabled_extension_names: extensions.as_ptr(),
        };
        let mut instance = sys::Instance::NULL;
        let result = raw_call("xrCreateInstance", || unsafe {
            create(&info, &mut instance)
        });
        if result.into_raw() < 0 {
            // For a game, a runtime that does not start is a service that does not answer.
            return Err(OvrError::new(
                ERROR_SERVICE_CONNECTION,
                format!("cannot connect to the OpenXR runtime, xrCreateInstance: {result:?}"),
            ));
        }
        match Functions::load(get, instance) {
            Ok(functions) => Ok(Self {
                instance,
                functions,
                visibility_mask: offers_mask
                    .then(|| function(get, instance, "xrGetVisibilityMaskKHR\0").ok())
                    .flatten()
                    // SAFETY: OpenXR defines the type of the function with this name.
                    .map(|function| unsafe {
                        std::mem::transmute::<pfn::VoidFunction, pfn::GetVisibilityMaskKHR>(
                            function,
                        )
                    }),
            }),
            Err(error) => {
                if let Ok(destroy) = function(get, instance, "xrDestroyInstance\0") {
                    // SAFETY: OpenXR defines the type of the function with this name.
                    unsafe {
                        std::mem::transmute::<pfn::VoidFunction, pfn::DestroyInstance>(destroy)(
                            instance,
                        )
                    };
                }
                Err(error)
            }
        }
    }

    /// Destroys the instance and everything that was made from it. Nothing may call it again.
    pub fn destroy(&self) {
        // The error is in the log; there is nothing left to do with it.
        let _ = call("xrDestroyInstance", || unsafe {
            (self.functions.destroy_instance)(self.instance)
        });
    }

    /// The headset. Without one the error is `ERROR_NO_HMD`.
    pub fn system(&self) -> Result<sys::SystemId> {
        let (result, system) = self.ask_system();
        check("xrGetSystem", result)?;
        Ok(system)
    }

    /// Whether there is a headset. It makes no `OvrError`, because the question of a game must not
    /// change its last error.
    pub fn has_headset(&self) -> bool {
        // After an announced loss OpenXR may still say yes.
        if instance_lost() {
            return false;
        }
        let (result, _) = self.ask_system();
        if result.into_raw() >= 0 {
            return true;
        }
        if result == sys::Result::ERROR_INSTANCE_LOST {
            set_instance_lost();
        }
        if result != sys::Result::ERROR_FORM_FACTOR_UNAVAILABLE {
            log_once(LOG_ERROR, format!("xrGetSystem failed: {result:?}"));
        }
        false
    }

    fn ask_system(&self) -> (sys::Result, sys::SystemId) {
        let info = sys::SystemGetInfo {
            ty: sys::SystemGetInfo::TYPE,
            next: ptr::null(),
            form_factor: sys::FormFactor::HEAD_MOUNTED_DISPLAY,
        };
        let mut system = sys::SystemId::NULL;
        let _mark = runtime_call();
        let result = raw_call("xrGetSystem", || unsafe {
            (self.functions.get_system)(self.instance, &info, &mut system)
        });
        (result, system)
    }

    /// OpenXR demands this call before the first session.
    pub fn adapter(&self, system: sys::SystemId) -> Result<Luid> {
        let mut requirements = sys::GraphicsRequirementsD3D11KHR {
            ty: sys::GraphicsRequirementsD3D11KHR::TYPE,
            next: ptr::null_mut(),
            adapter_luid: sys::platform::LUID {
                LowPart: 0,
                HighPart: 0,
            },
            min_feature_level: 0,
        };
        call("xrGetD3D11GraphicsRequirementsKHR", || unsafe {
            (self.functions.get_d3d11_graphics_requirements)(
                self.instance,
                system,
                &mut requirements,
            )
        })?;
        Ok(Luid {
            LowPart: requirements.adapter_luid.LowPart,
            HighPart: requirements.adapter_luid.HighPart,
        })
    }

    /// The recommended and the largest image size of each eye.
    pub fn view_sizes(&self, system: sys::SystemId) -> Result<([Sizei; 2], [Sizei; 2])> {
        let empty = sys::ViewConfigurationView {
            ty: sys::ViewConfigurationView::TYPE,
            next: ptr::null_mut(),
            recommended_image_rect_width: 0,
            max_image_rect_width: 0,
            recommended_image_rect_height: 0,
            max_image_rect_height: 0,
            recommended_swapchain_sample_count: 0,
            max_swapchain_sample_count: 0,
        };
        let views = enumerate(
            "xrEnumerateViewConfigurationViews",
            empty,
            |capacity, count, views| unsafe {
                (self.functions.enumerate_view_configuration_views)(
                    self.instance,
                    system,
                    VIEWS,
                    capacity,
                    count,
                    views,
                )
            },
        )?;
        let &[left, right] = &views[..] else {
            return Err(two_views(views.len()));
        };
        let recommended = [left, right].map(|view| Sizei {
            w: view.recommended_image_rect_width as i32,
            h: view.recommended_image_rect_height as i32,
        });
        // A runtime may name more than Direct3D 11 can do.
        let limit = |pixels: u32| pixels.min(D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION) as i32;
        let max = [left, right].map(|view| Sizei {
            w: limit(view.max_image_rect_width),
            h: limit(view.max_image_rect_height),
        });
        Ok((recommended, max))
    }

    /// The runtime puts the mode that it prefers first.
    pub fn blend_mode(&self, system: sys::SystemId) -> Result<sys::EnvironmentBlendMode> {
        let modes = enumerate(
            "xrEnumerateEnvironmentBlendModes",
            sys::EnvironmentBlendMode::OPAQUE,
            |capacity, count, modes| unsafe {
                (self.functions.enumerate_environment_blend_modes)(
                    self.instance,
                    system,
                    VIEWS,
                    capacity,
                    count,
                    modes,
                )
            },
        )?;
        modes.first().copied().ok_or_else(|| {
            OvrError::new(ERROR_SERVICE_ERROR, "the OpenXR runtime has no blend mode")
        })
    }

    pub fn path(&self, text: &CStr) -> Result<sys::Path> {
        let mut path = sys::Path::NULL;
        call("xrStringToPath", || unsafe {
            (self.functions.string_to_path)(self.instance, text.as_ptr(), &mut path)
        })?;
        Ok(path)
    }

    /// The text of a path for the debug mode. An error is a text too, see `Input::profiles`.
    pub fn path_text(&self, path: sys::Path) -> String {
        if path == sys::Path::NULL {
            return "none".to_owned();
        }
        let mut text = [0; sys::MAX_PATH_LENGTH];
        let mut count = 0;
        let result = raw_call("xrPathToString", || unsafe {
            (self.functions.path_to_string)(
                self.instance,
                path,
                text.len() as u32,
                &mut count,
                text.as_mut_ptr(),
            )
        });
        if result.into_raw() < 0 {
            return format!("{result:?}");
        }
        let letters = text.iter().take_while(|&&letter| letter != 0);
        letters.map(|&letter| letter as u8 as char).collect()
    }

    // LibOVR seconds are the performance counter divided by its frequency. The next two functions
    // are the only place where they meet the OpenXR clock. They ask the runtime every time,
    // because it may shift the relation between the two clocks.

    pub fn to_xr_time(&self, seconds: f64) -> Result<sys::Time> {
        let counter = (seconds * frequency()).round() as i64;
        let mut time = sys::Time::from_nanos(0);
        call("xrConvertWin32PerformanceCounterToTimeKHR", || unsafe {
            (self.functions.counter_to_time)(self.instance, &counter, &mut time)
        })?;
        Ok(time)
    }

    pub fn from_xr_time(&self, time: sys::Time) -> Result<f64> {
        let mut counter = 0;
        call("xrConvertTimeToWin32PerformanceCounterKHR", || unsafe {
            (self.functions.time_to_counter)(self.instance, time, &mut counter)
        })?;
        Ok(counter as f64 / frequency())
    }

    pub fn wait_frame(&self, session: sys::Session) -> Result<FrameTime> {
        let info = sys::FrameWaitInfo {
            ty: sys::FrameWaitInfo::TYPE,
            next: ptr::null(),
        };
        let mut state = sys::FrameState {
            ty: sys::FrameState::TYPE,
            next: ptr::null_mut(),
            predicted_display_time: sys::Time::from_nanos(0),
            predicted_display_period: sys::Duration::from_nanos(0),
            should_render: sys::FALSE,
        };
        call("xrWaitFrame", || unsafe {
            (self.functions.wait_frame)(session, &info, &mut state)
        })?;
        // One decimal, so a period that trembles makes no new text.
        changed!(
            "xrWaitFrame",
            "should render {}, period {:.1} ms",
            state.should_render == sys::TRUE,
            state.predicted_display_period.as_nanos() as f64 / 1e6,
        );
        Ok(FrameTime {
            display: self.from_xr_time(state.predicted_display_time)?,
            period: state.predicted_display_period.as_nanos() as f64 / 1e9,
            xr_display: state.predicted_display_time.as_nanos(),
            in_session: true,
        })
    }

    pub fn begin_frame(&self, session: sys::Session) -> Result<()> {
        let info = sys::FrameBeginInfo {
            ty: sys::FrameBeginInfo::TYPE,
            next: ptr::null(),
        };
        call("xrBeginFrame", || unsafe {
            (self.functions.begin_frame)(session, &info)
        })
        .map(drop)
    }

    /// The layers must be alive during the call.
    pub fn end_frame(
        &self,
        session: sys::Session,
        frame: &FrameTime,
        blend_mode: sys::EnvironmentBlendMode,
        layers: &[*const sys::CompositionLayerBaseHeader],
    ) -> Result<()> {
        let info = sys::FrameEndInfo {
            ty: sys::FrameEndInfo::TYPE,
            next: ptr::null(),
            display_time: sys::Time::from_nanos(frame.xr_display),
            environment_blend_mode: blend_mode,
            layer_count: layers.len() as u32,
            layers: layers.as_ptr(),
        };
        call("xrEndFrame", || unsafe {
            (self.functions.end_frame)(session, &info)
        })
        .map(drop)
    }

    pub fn locate_views(
        &self,
        session: sys::Session,
        space: sys::Space,
        time: sys::Time,
    ) -> Result<EyeViews> {
        let info = sys::ViewLocateInfo {
            ty: sys::ViewLocateInfo::TYPE,
            next: ptr::null(),
            view_configuration_type: VIEWS,
            display_time: time,
            space,
        };
        let mut state = sys::ViewState {
            ty: sys::ViewState::TYPE,
            next: ptr::null_mut(),
            view_state_flags: sys::ViewStateFlags::EMPTY,
        };
        let mut views = [sys::View {
            ty: sys::View::TYPE,
            next: ptr::null_mut(),
            pose: sys::Posef::IDENTITY,
            fov: sys::Fovf::default(),
        }; 2];
        let mut count = 0;
        call("xrLocateViews", || unsafe {
            (self.functions.locate_views)(
                session,
                &info,
                &mut state,
                views.len() as u32,
                &mut count,
                views.as_mut_ptr(),
            )
        })?;
        if count as usize != views.len() {
            return Err(two_views(count as usize));
        }
        changed!(
            "xrLocateViews",
            "{:?}, {:.4?}",
            state.view_state_flags,
            views.map(|view| view.fov),
        );
        let valid = sys::ViewStateFlags::ORIENTATION_VALID | sys::ViewStateFlags::POSITION_VALID;
        Ok(EyeViews {
            fov: views.map(|view| {
                let fov = view.fov;
                optics::from_xr_angles(
                    fov.angle_left,
                    fov.angle_right,
                    fov.angle_up,
                    fov.angle_down,
                )
            }),
            poses: state
                .view_state_flags
                .contains(valid)
                .then(|| views.map(|view| pose_from_xr(view.pose))),
        })
    }

    /// The part of an eye's view that the lenses hide or show, or `None` when the runtime cannot
    /// tell. The player can change it, so nobody keeps the answer.
    pub fn visibility_mask(
        &self,
        session: sys::Session,
        eye: u32,
        mask_type: sys::VisibilityMaskTypeKHR,
    ) -> Result<Option<Mask>> {
        let Some(get) = self.visibility_mask else {
            return Ok(None);
        };
        let mut data = sys::VisibilityMaskKHR {
            ty: sys::VisibilityMaskKHR::TYPE,
            next: ptr::null_mut(),
            vertex_capacity_input: 0,
            vertex_count_output: 0,
            vertices: ptr::null_mut(),
            index_capacity_input: 0,
            index_count_output: 0,
            indices: ptr::null_mut(),
        };
        call("xrGetVisibilityMaskKHR", || unsafe {
            get(session, VIEWS, eye, mask_type, &mut data)
        })?;
        let mut vertices = vec![sys::Vector2f::default(); data.vertex_count_output as usize];
        let mut indices = vec![0; data.index_count_output as usize];
        data.vertex_capacity_input = data.vertex_count_output;
        data.vertices = vertices.as_mut_ptr();
        data.index_capacity_input = data.index_count_output;
        data.indices = indices.as_mut_ptr();
        call("xrGetVisibilityMaskKHR", || unsafe {
            get(session, VIEWS, eye, mask_type, &mut data)
        })?;
        vertices.truncate(data.vertex_count_output as usize);
        indices.truncate(data.index_count_output as usize);
        Ok(Some(Mask {
            vertices: vertices.into_iter().map(|v| [v.x, v.y]).collect(),
            indices,
        }))
    }
}

/// The instance extensions that the runtime offers.
fn offered_extensions(get: pfn::GetInstanceProcAddr) -> Result<Vec<sys::ExtensionProperties>> {
    let list = function(
        get,
        sys::Instance::NULL,
        "xrEnumerateInstanceExtensionProperties\0",
    )?;
    // SAFETY: OpenXR defines the type of the function with this name.
    let list = unsafe {
        std::mem::transmute::<pfn::VoidFunction, pfn::EnumerateInstanceExtensionProperties>(list)
    };
    let empty = sys::ExtensionProperties {
        ty: sys::ExtensionProperties::TYPE,
        next: ptr::null_mut(),
        extension_name: [0; sys::MAX_EXTENSION_NAME_SIZE],
        extension_version: 0,
    };
    enumerate(
        "xrEnumerateInstanceExtensionProperties",
        empty,
        |capacity, count, extensions| unsafe { list(ptr::null(), capacity, count, extensions) },
    )
}

/// `name` ends with a zero byte.
fn has_extension(offered: &[sys::ExtensionProperties], name: &[u8]) -> bool {
    // The zero byte is compared too, so a longer name does not match.
    offered.iter().any(|extension| {
        let letters = extension.extension_name.iter().map(|&letter| letter as u8);
        letters.take(name.len()).eq(name.iter().copied())
    })
}

fn two_views(count: usize) -> OvrError {
    OvrError::new(
        ERROR_SERVICE_ERROR,
        format!("the OpenXR runtime has {count} views instead of 2"),
    )
}

/// `ovr_GetTimeInSeconds`
pub fn now() -> f64 {
    let mut counter = 0;
    // It cannot fail since Windows XP.
    let _ = unsafe { QueryPerformanceCounter(&mut counter) };
    counter as f64 / frequency()
}

fn frequency() -> f64 {
    static FREQUENCY: OnceLock<f64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // It cannot fail since Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency as f64
    })
}

/// Loads `openxr_loader.dll` from our own folder. It is never unloaded.
fn load_loader() -> Result<pfn::GetInstanceProcAddr> {
    let path = own_path()
        .map_err(|e| no_loader(format!("the path of our DLL is not known: {e}")))?
        .with_file_name("openxr_loader.dll");
    let module = unsafe {
        LoadLibraryExW(
            &HSTRING::from(path.as_os_str()),
            None,
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    }
    .map_err(|e| no_loader(format!("cannot load {}: {e}", path.display())))?;
    let get = unsafe { GetProcAddress(module, s!("xrGetInstanceProcAddr")) }
        .ok_or_else(|| no_loader(format!("{} has no xrGetInstanceProcAddr", path.display())))?;
    crate::once!(LOG_INFO, "loaded {}", path.display());
    // SAFETY: OpenXR defines the type of the function with this name.
    Ok(unsafe {
        std::mem::transmute::<*const c_void, pfn::GetInstanceProcAddr>(get as *const c_void)
    })
}

fn no_loader(text: String) -> OvrError {
    OvrError::new(ERROR_SERVICE_CONNECTION, text)
}

fn own_path() -> windows::core::Result<PathBuf> {
    let mut module = HMODULE::default();
    // The longest path that Windows allows.
    let mut path = vec![0; 0x8000];
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(own_path as *const () as *const u16),
            &mut module,
        )?;
        GetModuleFileNameW(Some(module), &mut path) as usize
    };
    if length == 0 {
        return Err(windows::core::Error::from_thread());
    }
    Ok(OsString::from_wide(&path[..length]).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only test that sets the flag, because it counts for the whole process.
    #[test]
    fn lost_session_and_lost_instance() {
        let code = |result| check("call", result).unwrap_err().code;
        assert_eq!(code(sys::Result::ERROR_SESSION_LOST), ERROR_DISPLAY_LOST);
        assert!(!instance_lost());
        assert_eq!(code(sys::Result::ERROR_INSTANCE_LOST), ERROR_SERVICE_ERROR);
        assert!(instance_lost());
        INSTANCE_LOST.store(false, Ordering::SeqCst);
    }
}
