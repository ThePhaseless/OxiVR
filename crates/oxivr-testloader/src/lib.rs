//! A stand-in for `openxr_loader.dll` that makes OpenXR calls fail. It is a test tool only and never
//! part of a package.
//!
//! It passes every call on to `openxr_loader_real.dll` in the folder of the program. The variable
//! `OXIVR_TEST_LOADER` chooses what it changes. The first three act once, at the 60th `xrWaitFrame`
//! of the process:
//!
//! - `session`: that call and all later ones give `XR_ERROR_SESSION_LOST`, until `xrDestroySession`.
//!   Destroying works, and so do the functions of the instance.
//! - `instance`: the same with `XR_ERROR_INSTANCE_LOST` for every function that does not destroy,
//!   until `xrDestroyInstance`.
//! - `event`: the next `xrPollEvent` gives `XrEventDataInstanceLossPending`, and all calls go on.
//! - `no-floor`: the runtime does not know the reference space STAGE.
//!
//! After `instance` and `event`, the runtime needs a moment to come back: the first
//! `xrDestroyInstance` makes the next three `xrCreateInstance` fail.
#![cfg(windows)]

use std::env;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

use openxr_sys::{self as sys, pfn};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HSTRING, s};

const LOSS_AT_WAIT: u32 = 60;
const REFUSED_INSTANCES: u32 = 3;

/// Fits every function below: their parameters are pointers or whole numbers, at most six. On x64
/// the caller cleans the stack, so more parameters than the real function has do no harm.
type Function = unsafe extern "system" fn(usize, usize, usize, usize, usize, usize) -> sys::Result;

macro_rules! wrappers {
    ($($name:ident,)+) => {
        /// Our function with this name, which calls `real`, or `None` when we do not change it.
        fn wrap(name: &str, real: pfn::VoidFunction) -> Option<pfn::VoidFunction> {
            let (wrapper, slot): (Function, &AtomicUsize) = match name {
                $(stringify!($name) => {
                    static REAL: AtomicUsize = AtomicUsize::new(0);
                    unsafe extern "system" fn wrapper(
                        a: usize,
                        b: usize,
                        c: usize,
                        d: usize,
                        e: usize,
                        f: usize,
                    ) -> sys::Result {
                        // SAFETY: the caller passes what the function with this name asks for.
                        unsafe { call(stringify!($name), &REAL, [a, b, c, d, e, f]) }
                    }
                    (wrapper, &REAL)
                })+
                _ => return None,
            };
            // Each instance may have functions of its own, and a process has one instance at a time.
            slot.store(real as usize, Ordering::Release);
            // SAFETY: both are function pointers; the caller gives this one its real type again.
            Some(unsafe { std::mem::transmute::<Function, pfn::VoidFunction>(wrapper) })
        }
    };
}

// All that `crates/oxivr/src/xr.rs` calls with an instance, and `xrCreateInstance`.
wrappers! {
    xrCreateInstance,
    xrDestroyInstance,
    xrGetSystem,
    xrGetD3D11GraphicsRequirementsKHR,
    xrEnumerateViewConfigurationViews,
    xrEnumerateEnvironmentBlendModes,
    xrConvertTimeToWin32PerformanceCounterKHR,
    xrConvertWin32PerformanceCounterToTimeKHR,
    xrPollEvent,
    xrCreateSession,
    xrDestroySession,
    xrBeginSession,
    xrEndSession,
    xrWaitFrame,
    xrBeginFrame,
    xrEndFrame,
    xrEnumerateReferenceSpaces,
    xrCreateReferenceSpace,
    xrDestroySpace,
    xrGetReferenceSpaceBoundsRect,
    xrLocateSpace,
    xrLocateViews,
    xrStringToPath,
    xrPathToString,
    xrCreateActionSet,
    xrCreateAction,
    xrSuggestInteractionProfileBindings,
    xrAttachSessionActionSets,
    xrCreateActionSpace,
    xrSyncActions,
    xrGetActionStateBoolean,
    xrGetActionStateFloat,
    xrGetActionStateVector2f,
    xrGetActionStatePose,
    xrGetCurrentInteractionProfile,
    xrApplyHapticFeedback,
    xrStopHapticFeedback,
    xrEnumerateSwapchainFormats,
    xrCreateSwapchain,
    xrDestroySwapchain,
    xrEnumerateSwapchainImages,
    xrAcquireSwapchainImage,
    xrWaitSwapchainImage,
    xrReleaseSwapchainImage,
    xrGetVisibilityMaskKHR,
}

/// These work on after the loss of a session, because they belong to the instance.
const OF_THE_INSTANCE: [&str; 14] = [
    "xrCreateInstance",
    "xrGetSystem",
    "xrPollEvent",
    "xrStringToPath",
    "xrPathToString",
    "xrConvertTimeToWin32PerformanceCounterKHR",
    "xrConvertWin32PerformanceCounterToTimeKHR",
    "xrGetD3D11GraphicsRequirementsKHR",
    "xrEnumerateViewConfigurationViews",
    "xrEnumerateEnvironmentBlendModes",
    "xrCreateActionSet",
    "xrCreateAction",
    "xrSuggestInteractionProfileBindings",
    "xrCreateSession",
];

#[derive(Default)]
struct State {
    mode: String,
    waits: u32,
    /// What the calls give after the loss.
    lost: Option<sys::Result>,
    /// The next `xrPollEvent` announces the loss of the instance.
    event: bool,
    /// The runtime ends together with this instance.
    ending: bool,
    /// So many calls of `xrCreateInstance` still fail.
    refused: u32,
}

impl State {
    /// `mode` is empty when nothing shall change.
    fn new(mode: String) -> Self {
        let known = ["", "session", "instance", "event", "no-floor"];
        // Ends the process: a test with a wrong mode would prove nothing.
        assert!(known.contains(&&*mode), "OXIVR_TEST_LOADER={mode}");
        Self {
            mode,
            ..Self::default()
        }
    }

    /// The forced result of a call, or `None` when the real function shall answer.
    ///
    /// # Safety
    /// `second` is the second argument of the function with this name.
    unsafe fn before(&mut self, name: &str, second: usize) -> Option<sys::Result> {
        if name == "xrWaitFrame" {
            self.waits += 1;
            if self.waits == LOSS_AT_WAIT {
                match &*self.mode {
                    "session" => self.lost = Some(sys::Result::ERROR_SESSION_LOST),
                    "instance" => self.lost = Some(sys::Result::ERROR_INSTANCE_LOST),
                    "event" => self.event = true,
                    _ => {}
                }
                self.ending = matches!(&*self.mode, "instance" | "event");
            }
        }
        let session_lost = self.lost == Some(sys::Result::ERROR_SESSION_LOST);
        match name {
            "xrDestroyInstance" => {
                self.lost = None;
                self.event = false;
                if std::mem::take(&mut self.ending) {
                    self.refused = REFUSED_INSTANCES;
                }
                None
            }
            "xrDestroySession" => {
                if session_lost {
                    self.lost = None;
                }
                None
            }
            "xrDestroySpace" | "xrDestroySwapchain" => None,
            "xrCreateInstance" if self.refused > 0 => {
                self.refused -= 1;
                Some(sys::Result::ERROR_RUNTIME_UNAVAILABLE)
            }
            "xrPollEvent" if self.event => {
                self.event = false;
                let event = sys::EventDataInstanceLossPending {
                    ty: sys::EventDataInstanceLossPending::TYPE,
                    next: ptr::null(),
                    // The first valid time, so the moment is over.
                    loss_time: sys::Time::from_nanos(1),
                };
                // SAFETY: the second argument is an `XrEventDataBuffer`, which holds every event.
                unsafe { (second as *mut sys::EventDataInstanceLossPending).write(event) };
                Some(sys::Result::SUCCESS)
            }
            _ if session_lost && OF_THE_INSTANCE.contains(&name) => None,
            _ => self.lost,
        }
    }
}

fn with_state<T>(use_state: impl FnOnce(&mut State) -> T) -> T {
    static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
        let mode = env::var_os("OXIVR_TEST_LOADER").unwrap_or_default();
        Mutex::new(State::new(mode.to_string_lossy().into_owned()))
    });
    use_state(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// # Safety
/// `arguments` belong to the function with this name, and `real` holds its address.
unsafe fn call(name: &str, real: &AtomicUsize, arguments: [usize; 6]) -> sys::Result {
    let [a, b, c, d, e, f] = arguments;
    // The lock is free again before the real call, because `xrWaitFrame` blocks.
    if let Some(forced) = with_state(|state| unsafe { state.before(name, b) }) {
        return forced;
    }
    // SAFETY: `wrap` stored the address before it gave the wrapper away.
    let result = unsafe {
        let real = std::mem::transmute::<usize, Function>(real.load(Ordering::Acquire));
        real(a, b, c, d, e, f)
    };
    // Only the filled list changes: the first question, without room for an answer, may name more.
    // The upper half of the register of a 32-bit argument holds anything.
    if name == "xrEnumerateReferenceSpaces"
        && result == sys::Result::SUCCESS
        && b as u32 > 0
        && with_state(|state| state.mode == "no-floor")
    {
        // SAFETY: after a success the runtime has written `count` entries into the list.
        unsafe {
            let count = c as *mut u32;
            let spaces = d as *mut sys::ReferenceSpaceType;
            *count = without_floor(std::slice::from_raw_parts_mut(spaces, *count as usize));
        }
    }
    result
}

/// Moves the other spaces to the front and returns their number.
fn without_floor(spaces: &mut [sys::ReferenceSpaceType]) -> u32 {
    let mut kept = 0;
    for index in 0..spaces.len() {
        if spaces[index] != sys::ReferenceSpaceType::STAGE {
            spaces[kept] = spaces[index];
            kept += 1;
        }
    }
    kept as u32
}

/// The real loader. It is never unloaded.
fn real_loader() -> pfn::GetInstanceProcAddr {
    static LOADER: OnceLock<pfn::GetInstanceProcAddr> = OnceLock::new();
    // A panic ends the process, because it cannot leave an exported function.
    *LOADER.get_or_init(|| {
        let path = env::current_exe()
            .expect("the path of the program")
            .with_file_name("openxr_loader_real.dll");
        let module = unsafe { LoadLibraryW(&HSTRING::from(path.as_os_str())) }
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let get = unsafe { GetProcAddress(module, s!("xrGetInstanceProcAddr")) }
            .expect("xrGetInstanceProcAddr of the real loader");
        // SAFETY: OpenXR defines the type of the function with this name.
        unsafe {
            std::mem::transmute::<*const c_void, pfn::GetInstanceProcAddr>(get as *const c_void)
        }
    })
}

/// # Safety
/// The same as for the function of the OpenXR loader.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn xrGetInstanceProcAddr(
    instance: sys::Instance,
    name: *const c_char,
    function: *mut Option<pfn::VoidFunction>,
) -> sys::Result {
    let result = unsafe { real_loader()(instance, name, function) };
    if result == sys::Result::SUCCESS {
        // SAFETY: the real loader has read the name and written the function.
        unsafe {
            if let (Ok(name), Some(real)) = (CStr::from_ptr(name).to_str(), *function)
                && let Some(wrapper) = wrap(name, real)
            {
                *function = Some(wrapper);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION_LOST: Option<sys::Result> = Some(sys::Result::ERROR_SESSION_LOST);
    const INSTANCE_LOST: Option<sys::Result> = Some(sys::Result::ERROR_INSTANCE_LOST);
    const UNAVAILABLE: Option<sys::Result> = Some(sys::Result::ERROR_RUNTIME_UNAVAILABLE);

    fn ask(state: &mut State, name: &str) -> Option<sys::Result> {
        // `State::before` uses the second argument only to announce the loss.
        assert!(name != "xrPollEvent" || !state.event);
        unsafe { state.before(name, 0) }
    }

    /// Just before the call that brings the loss.
    fn before_loss(mode: &str) -> State {
        let mut state = State::new(mode.into());
        for _ in 1..LOSS_AT_WAIT {
            assert_eq!(ask(&mut state, "xrWaitFrame"), None);
            assert_eq!(ask(&mut state, "xrPollEvent"), None);
        }
        state
    }

    fn assert_no_second_loss(state: &mut State) {
        for _ in 0..2 * LOSS_AT_WAIT {
            assert_eq!(ask(state, "xrWaitFrame"), None);
        }
    }

    #[test]
    fn a_lost_session_lasts_until_it_is_destroyed() {
        let mut state = before_loss("session");
        assert_eq!(ask(&mut state, "xrWaitFrame"), SESSION_LOST);
        assert_eq!(ask(&mut state, "xrEndFrame"), SESSION_LOST);
        assert_eq!(ask(&mut state, "xrGetVisibilityMaskKHR"), SESSION_LOST);
        for name in OF_THE_INSTANCE {
            assert_eq!(ask(&mut state, name), None, "{name}");
        }
        assert_eq!(ask(&mut state, "xrDestroySpace"), None);
        assert_eq!(ask(&mut state, "xrDestroySwapchain"), None);
        assert_eq!(ask(&mut state, "xrLocateViews"), SESSION_LOST);
        assert_eq!(ask(&mut state, "xrDestroySession"), None);
        assert_eq!(ask(&mut state, "xrLocateViews"), None);
        assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
        assert_eq!(ask(&mut state, "xrCreateInstance"), None);
        assert_no_second_loss(&mut state);
    }

    #[test]
    fn a_lost_instance_comes_back_at_the_fourth_try() {
        let mut state = before_loss("instance");
        assert_eq!(ask(&mut state, "xrWaitFrame"), INSTANCE_LOST);
        assert_eq!(ask(&mut state, "xrGetSystem"), INSTANCE_LOST);
        assert_eq!(ask(&mut state, "xrPollEvent"), INSTANCE_LOST);
        assert_eq!(ask(&mut state, "xrDestroySwapchain"), None);
        assert_eq!(ask(&mut state, "xrDestroySession"), None);
        assert_eq!(ask(&mut state, "xrGetSystem"), INSTANCE_LOST);
        assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
        for _ in 0..REFUSED_INSTANCES {
            assert_eq!(ask(&mut state, "xrCreateInstance"), UNAVAILABLE);
        }
        assert_eq!(ask(&mut state, "xrCreateInstance"), None);
        assert_eq!(ask(&mut state, "xrGetSystem"), None);
        assert_no_second_loss(&mut state);
        assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
        assert_eq!(ask(&mut state, "xrCreateInstance"), None);
    }

    #[test]
    fn an_announced_loss_is_one_event() {
        let mut state = before_loss("event");
        assert_eq!(ask(&mut state, "xrWaitFrame"), None);
        let mut buffer = std::mem::MaybeUninit::<sys::EventDataBuffer>::zeroed();
        let answer = unsafe { state.before("xrPollEvent", buffer.as_mut_ptr() as usize) };
        assert_eq!(answer, Some(sys::Result::SUCCESS));
        let event = unsafe { buffer.assume_init() };
        assert_eq!(event.ty, sys::EventDataInstanceLossPending::TYPE);
        assert_eq!(ask(&mut state, "xrPollEvent"), None);
        assert_eq!(ask(&mut state, "xrEndFrame"), None);
        assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
        for _ in 0..REFUSED_INSTANCES {
            assert_eq!(ask(&mut state, "xrCreateInstance"), UNAVAILABLE);
        }
        assert_eq!(ask(&mut state, "xrCreateInstance"), None);
        assert_no_second_loss(&mut state);
    }

    #[test]
    fn an_event_that_nobody_read_ends_with_its_instance() {
        let mut state = before_loss("event");
        assert_eq!(ask(&mut state, "xrWaitFrame"), None);
        assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
        assert_eq!(ask(&mut state, "xrPollEvent"), None);
    }

    #[test]
    fn the_other_modes_lose_nothing() {
        for mode in ["", "no-floor"] {
            let mut state = before_loss(mode);
            assert_no_second_loss(&mut state);
            assert_eq!(ask(&mut state, "xrDestroyInstance"), None);
            assert_eq!(ask(&mut state, "xrCreateInstance"), None);
        }
    }

    #[test]
    #[should_panic(expected = "OXIVR_TEST_LOADER=sesion")]
    fn a_wrong_mode_is_an_error() {
        State::new("sesion".into());
    }

    #[test]
    fn only_the_floor_is_left_out() {
        use sys::ReferenceSpaceType as Space;
        let mut spaces = [Space::VIEW, Space::STAGE, Space::LOCAL];
        assert_eq!(without_floor(&mut spaces), 2);
        assert_eq!(spaces[..2], [Space::VIEW, Space::LOCAL]);
        assert_eq!(without_floor(&mut []), 0);
    }

    #[test]
    fn a_wrapper_passes_all_arguments_on() {
        unsafe extern "system" fn real(
            a: usize,
            b: usize,
            c: usize,
            d: usize,
            e: usize,
            f: usize,
        ) -> sys::Result {
            assert_eq!([a, b, c, d, e, f], [1, 2, 3, 4, 5, usize::MAX]);
            sys::Result::EVENT_UNAVAILABLE
        }
        // SAFETY: only the wrapper calls it, with six arguments.
        let real = unsafe { std::mem::transmute::<Function, pfn::VoidFunction>(real) };
        assert!(wrap("xrNoSuchFunction", real).is_none());
        let wrapper = wrap("xrLocateViews", real).unwrap();
        let wrapper = unsafe { std::mem::transmute::<pfn::VoidFunction, Function>(wrapper) };
        let result = unsafe { wrapper(1, 2, 3, 4, 5, usize::MAX) };
        assert_eq!(result, sys::Result::EVENT_UNAVAILABLE);
    }
}
