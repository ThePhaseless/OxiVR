//! The OpenXR instance: loader, function table, errors and clocks.
#![cfg(windows)]

use std::ffi::{CStr, OsString, c_char, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

use openxr_sys::{self as sys, Handle, pfn};
use oxivr_core::abi::{
    self, ERROR_DISPLAY_LOST, ERROR_MISMATCHED_ADAPTERS, ERROR_NO_HMD, ERROR_SERVICE_CONNECTION,
    ERROR_SERVICE_ERROR, FovPort, LOG_INFO, Quatf, Sizei, Vector3f,
};
use oxivr_core::frame::FrameTime;
use oxivr_core::optics;
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW, GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH,
    LoadLibraryExW,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{HSTRING, PCWSTR, s};

use crate::guard::{OvrError, Result};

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
    locate_space: LocateSpace,
    locate_views: LocateViews,
    string_to_path: StringToPath,
    create_action_set: CreateActionSet,
    create_action: CreateAction,
    suggest_interaction_profile_bindings: SuggestInteractionProfileBindings,
    attach_session_action_sets: AttachSessionActionSets,
    create_action_space: CreateActionSpace,
    sync_actions: SyncActions,
    get_action_state_pose: GetActionStatePose,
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

/// Only a negative result is a failure; OpenXR has several success codes.
pub fn check(call: &str, result: sys::Result) -> Result<()> {
    if result.into_raw() >= 0 {
        return Ok(());
    }
    let code = match result {
        sys::Result::ERROR_SESSION_LOST | sys::Result::ERROR_INSTANCE_LOST => ERROR_DISPLAY_LOST,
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
    call: &str,
    empty: T,
    function: impl Fn(u32, *mut u32, *mut T) -> sys::Result,
) -> Result<Vec<T>> {
    let mut count = 0;
    check(call, function(0, &mut count, ptr::null_mut()))?;
    let mut list = vec![empty; count as usize];
    check(call, function(count, &mut count, list.as_mut_ptr()))?;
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
}

impl Xr {
    pub fn create() -> Result<Self> {
        let get = load_loader()?;
        let create = function(get, sys::Instance::NULL, "xrCreateInstance\0")?;
        // SAFETY: OpenXR defines the type of the function with this name.
        let create =
            unsafe { std::mem::transmute::<pfn::VoidFunction, pfn::CreateInstance>(create) };

        let extensions = [
            sys::KHR_D3D11_ENABLE_EXTENSION_NAME.as_ptr().cast(),
            sys::KHR_WIN32_CONVERT_PERFORMANCE_COUNTER_TIME_EXTENSION_NAME
                .as_ptr()
                .cast(),
        ];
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
        let result = unsafe { create(&info, &mut instance) };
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
        let result = unsafe { (self.functions.destroy_instance)(self.instance) };
        // The error is in the log; there is nothing left to do with it.
        let _ = check("xrDestroyInstance", result);
    }

    /// The headset. Without one the error is `ERROR_NO_HMD`.
    pub fn system(&self) -> Result<sys::SystemId> {
        let info = sys::SystemGetInfo {
            ty: sys::SystemGetInfo::TYPE,
            next: ptr::null(),
            form_factor: sys::FormFactor::HEAD_MOUNTED_DISPLAY,
        };
        let mut system = sys::SystemId::NULL;
        check("xrGetSystem", unsafe {
            (self.functions.get_system)(self.instance, &info, &mut system)
        })?;
        Ok(system)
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
        check("xrGetD3D11GraphicsRequirementsKHR", unsafe {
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

    pub fn recommended_sizes(&self, system: sys::SystemId) -> Result<[Sizei; 2]> {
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
        let size = |view: &sys::ViewConfigurationView| Sizei {
            w: view.recommended_image_rect_width as i32,
            h: view.recommended_image_rect_height as i32,
        };
        match &views[..] {
            [left, right] => Ok([size(left), size(right)]),
            _ => Err(two_views(views.len())),
        }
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
        check("xrStringToPath", unsafe {
            (self.functions.string_to_path)(self.instance, text.as_ptr(), &mut path)
        })?;
        Ok(path)
    }

    // LibOVR seconds are the performance counter divided by its frequency. The next two functions
    // are the only place where they meet the OpenXR clock. They ask the runtime every time,
    // because it may shift the relation between the two clocks.

    pub fn to_xr_time(&self, seconds: f64) -> Result<sys::Time> {
        let counter = (seconds * frequency()).round() as i64;
        let mut time = sys::Time::from_nanos(0);
        check("xrConvertWin32PerformanceCounterToTimeKHR", unsafe {
            (self.functions.counter_to_time)(self.instance, &counter, &mut time)
        })?;
        Ok(time)
    }

    pub fn from_xr_time(&self, time: sys::Time) -> Result<f64> {
        let mut counter = 0;
        check("xrConvertTimeToWin32PerformanceCounterKHR", unsafe {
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
        check("xrWaitFrame", unsafe {
            (self.functions.wait_frame)(session, &info, &mut state)
        })?;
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
        check("xrBeginFrame", unsafe {
            (self.functions.begin_frame)(session, &info)
        })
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
        check("xrEndFrame", unsafe {
            (self.functions.end_frame)(session, &info)
        })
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
        check("xrLocateViews", unsafe {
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
