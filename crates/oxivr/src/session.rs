//! The connection to OpenXR and the LibOVR session, with their locks.
//!
//! # Lock order
//!
//! A thread that holds a lock takes only locks further down this list.
//!
//! 1. `RUNTIME`: held for the whole of initialise, shutdown, create, destroy, detect and the
//!    headset query without a session.
//! 2. `Session::wait_lock`: `xrWaitFrame`, or the sleep of a frame without a session.
//! 3. `Session::submit_lock`: `xrBeginFrame`, drawing the picture, `xrEndFrame`; making and
//!    destroying textures of another graphics API than Direct3D 11.
//! 4. `Session::link`: reading for a few short OpenXR calls or for the picture with
//!    `xrEndFrame`, never across `xrWaitFrame`; writing to replace or destroy the OpenXR session
//!    or the spaces of the tracking origins.
//! 5. `Session::outputs`: the whole of drawing the picture, and all work in the graphics API of
//!    the game. Taken only by a thread that has `submit_lock`.
//! 6. `Session::chains` or `Session::mirror`: field access, never one while the other is held.
//! 7. `Session::poll_lock`: `xrPollEvent`, and each session call with its tracker update.
//! 8. `Session::controllers`: field access and the short calls that read input or start a
//!    vibration.
//! 9. `Session::frames`: field access. Only this lock may be held while waiting on
//!    `frame_changed`.
//! 10. `Session::tracker`, `stats`, `memory`, `wait_returned`, `origins`, `announced`, `eyes`,
//!     `vulkan` and `LIVE`: field access. `memory` is locked only after `xrLocateSpace` has
//!     returned.
//!
//! The locks of `log` and `debug` are below all of these.
//!
//! `xrGetSystem` is called with `RUNTIME` or the read lock of `link` and no lock below them, so the
//! instance cannot go away.
//!
//! `xrBeginSession`, `xrEndSession`, replacing and destroying a session need `wait_lock` and
//! `submit_lock` together, so a session never ends between a check and a frame call.
//!
//! Every path checks `closing` again after it got a lock.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use std::{mem, ptr};

use openxr_sys::{self as sys, Handle};
use oxivr_core::abi::{
    self, ERROR_DISPLAY_LOST, ERROR_INVALID_SESSION, ERROR_LEAKING_RESOURCES, ERROR_NO_HMD,
    ERROR_NOT_INITIALIZED, ERROR_SERVICE_CONNECTION, ERROR_SERVICE_ERROR, FovPort, GraphicsLuid,
    HMD_CV1, HmdDesc, INIT_INVISIBLE, LOG_INFO, Posef, STATUS_ORIENTATION_VALID,
    STATUS_POSITION_VALID, Sizei, TRACKING_CAP_MAG_YAW_CORRECTION, TRACKING_CAP_ORIENTATION,
    TRACKING_CAP_POSITION, Vector2f, Vector3f,
};
use oxivr_core::boundary::Boundary;
use oxivr_core::compose::transform;
use oxivr_core::frame::FrameLoop;
use oxivr_core::graphics::Identity;
use oxivr_core::lifecycle::{SessionState, SessionTracker};
use oxivr_core::names::{STALL_LIMIT, Stage};
use oxivr_core::optics;
use oxivr_core::origin::{inverse, level, moved, old_in_new};
use oxivr_core::stats::PerfQueue;
use oxivr_core::tracking::{self, HandMemory, HeadMemory, Location, SpaceChange};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_12_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::core::Interface;

use crate::d3d11::{self, Chain, Mirror};
use crate::guard::{OvrError, Result};
use crate::input::{Controllers, Input};
use crate::log;
use crate::output::Outputs;
use crate::shared::{GameDevice, Share};
use crate::swap::{reached, runtime_call};
use crate::vulkan;
use crate::xr::{
    Luid, Xr, call, enumerate, instance_lost, now, pose_from_xr, pose_to_xr, set_instance_lost,
    vector_from_xr,
};
use crate::{changed, debug};

/// LibOVR's default eye height in metres, for a runtime that does not know the floor.
const DEFAULT_EYE_HEIGHT: f32 = 1.675;

/// Everything between `ovr_Initialize` and `ovr_Shutdown`.
pub struct Runtime {
    pub xr: Arc<Xr>,
    input: Input,
    /// `INIT_` flags
    flags: u32,
    /// The answer of `ovr_GetHmdDesc` without a session.
    hmd_info: Option<HmdInfo>,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
static LIVE: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static REQUESTED_MINOR: AtomicU32 = AtomicU32::new(0);

/// Lock 1 of the lock order.
pub fn runtime() -> MutexGuard<'static, Option<Runtime>> {
    RUNTIME.lock().unwrap()
}

/// The SDK version that the game asked for. It decides the size of several structs.
pub fn requested_minor() -> u32 {
    REQUESTED_MINOR.load(Ordering::Relaxed)
}

/// The session with this handle. The handle is only compared, never followed.
pub fn find(handle: abi::Session) -> Result<Arc<Session>> {
    lookup(handle)
        .ok_or_else(|| OvrError::new(ERROR_INVALID_SESSION, "this ovrSession does not exist"))
}

/// Like `find`, for calls that make something new in the session.
pub fn find_alive(handle: abi::Session) -> Result<Arc<Session>> {
    let session = find(handle)?;
    session.alive()?;
    Ok(session)
}

/// Like `find`, for calls where a bad handle is no mistake: making an `OvrError` would also set
/// the last error of the game.
pub fn lookup(handle: abi::Session) -> Option<Arc<Session>> {
    live().filter(|session| Arc::as_ptr(session).cast() == handle.cast_const())
}

fn live() -> Option<Arc<Session>> {
    LIVE.lock().unwrap().clone()
}

impl Runtime {
    pub fn start(minor: u32, flags: u32) -> Result<Self> {
        let xr = Xr::create()?;
        let input = match Input::create(&xr) {
            Ok(input) => input,
            Err(error) => {
                xr.destroy();
                return Err(error);
            }
        };
        REQUESTED_MINOR.store(minor, Ordering::Relaxed);
        Ok(Self {
            xr: Arc::new(xr),
            input,
            flags,
            hmd_info: None,
        })
    }

    /// Ends a live session too.
    pub fn stop(self) {
        let session = LIVE.lock().unwrap().take();
        if let Some(session) = session {
            session.close();
        }
        self.xr.destroy();
    }

    /// `ovr_Create`
    pub fn create_session(&mut self) -> Result<Arc<Session>> {
        if live().is_some() {
            return Err(OvrError::new(
                ERROR_SERVICE_ERROR,
                "ovr_Create: a session exists already",
            ));
        }
        if instance_lost() {
            return Err(OvrError::new(
                ERROR_SERVICE_ERROR,
                "ovr_Create: the OpenXR runtime is gone until the next ovr_Initialize",
            ));
        }
        let session = Session::open(self).map_err(|error| {
            // There is no `ovrSession` yet that could have lost its display.
            let code = match error.code {
                _ if instance_lost() => ERROR_SERVICE_ERROR,
                ERROR_DISPLAY_LOST => ERROR_NO_HMD,
                code => code,
            };
            // Always a new one, because the end of the probe may have left another last error.
            OvrError::new(code, error.text)
        })?;
        self.hmd_info = Some(session.info.clone());
        let session = Arc::new(session);
        *LIVE.lock().unwrap() = Some(session.clone());
        Ok(session)
    }

    /// `ovr_Destroy`
    pub fn destroy_session(&self, handle: abi::Session) -> Result<()> {
        let session = find(handle)?;
        if session.in_use() {
            // Only the last error of the game: the session ends in any case.
            OvrError::new(
                ERROR_LEAKING_RESOURCES,
                "ovr_Destroy: the game has not destroyed all its textures",
            );
        }
        // From here on new calls find no session.
        LIVE.lock().unwrap().take();
        session.close();
        Ok(())
    }
}

/// `ovr_GetHmdDesc` with a NULL session.
pub fn headset_without_session() -> Result<HmdInfo> {
    if let Some(session) = live() {
        return Ok(session.info.clone());
    }
    let mut runtime = runtime();
    // A session may have started while this thread waited for the lock.
    if let Some(session) = live() {
        return Ok(session.info.clone());
    }
    let runtime = runtime.as_mut().ok_or_else(not_initialized)?;
    // Also before the stored answer, because the headset may be gone meanwhile.
    if !runtime.xr.has_headset() {
        return Ok(HmdInfo::default());
    }
    if runtime.hmd_info.is_none() {
        let session = Session::open(runtime)?;
        session.close();
        runtime.hmd_info = Some(session.info);
    }
    Ok(runtime.hmd_info.clone().unwrap_or_default())
}

pub fn not_initialized() -> OvrError {
    OvrError::new(ERROR_NOT_INITIALIZED, "ovr_Initialize was not called")
}

pub fn display_lost() -> OvrError {
    OvrError::new(ERROR_DISPLAY_LOST, "the connection to the headset is gone")
}

/// For the calls that need the runtime itself; all others go on after a loss as far as they can.
pub fn need_runtime() -> Result<()> {
    if instance_lost() {
        return Err(OvrError::new(
            ERROR_SERVICE_CONNECTION,
            "the OpenXR runtime is gone",
        ));
    }
    Ok(())
}

/// What the probe session found out about the headset.
#[derive(Clone, Debug, Default)]
pub struct HmdInfo {
    pub desc: HmdDesc,
    /// Pose of each eye in the head when the session started, with its rotation for every SDK. The
    /// game gets [`Session::eye_poses`].
    pub eye_poses: [Posef; 2],
    /// The view of each eye, as the runtime gave it.
    pub raw_fov: [FovPort; 2],
    pub recommended: [Sizei; 2],
    /// The largest image that the runtime takes.
    pub max_size: [Sizei; 2],
    pub pixels_per_tan: Vector2f,
    /// Seconds between two frames.
    pub period: f64,
}

impl HmdInfo {
    fn new(
        fov: [FovPort; 2],
        eye_poses: [Posef; 2],
        (recommended, max_size): ([Sizei; 2], [Sizei; 2]),
        period: f64,
    ) -> Self {
        fn text(text: &str) -> [u8; 64] {
            let mut bytes = [0; 64];
            bytes[..text.len()].copy_from_slice(text.as_bytes());
            bytes
        }
        let tracking_caps =
            TRACKING_CAP_ORIENTATION | TRACKING_CAP_MAG_YAW_CORRECTION | TRACKING_CAP_POSITION;
        let eye_fov = optics::default_eye_fov(
            fov,
            eye_poses.map(|pose| pose.orientation),
            requested_minor(),
        );
        let [left, right] = recommended;
        Self {
            desc: HmdDesc {
                hmd_type: HMD_CV1,
                product_name: text("Oculus Rift CV1"),
                manufacturer: text("Oculus VR"),
                available_tracking_caps: tracking_caps,
                default_tracking_caps: tracking_caps,
                default_eye_fov: eye_fov,
                // OpenXR offers no larger view that the runtime could show.
                max_eye_fov: eye_fov,
                resolution: Sizei {
                    w: left.w + right.w,
                    h: left.h.max(right.h),
                },
                refresh_rate: (1.0 / period) as f32,
                // Ids, serial number and firmware stay 0: numbers of a real Rift would be invented.
                ..Default::default()
            },
            eye_poses,
            raw_fov: fov,
            recommended,
            max_size,
            pixels_per_tan: optics::pixels_per_tan(recommended, fov),
            period,
        }
    }
}

/// One `XrSession` and what belongs to it. `xrDestroySession` destroys all of it, so only the
/// spaces of the origins are ever destroyed on their own, when others replace them.
pub struct Link {
    /// On our own device: the probe, and games that do not use Direct3D 11.
    pub own: bool,
    /// To which all textures of the game belong. `None` until its first texture, and again when a
    /// game that does not use Direct3D 11 has none left.
    pub game: Option<Identity>,
    pub session: sys::Session,
    /// OpenXR needs the device for as long as the session exists.
    pub device: ID3D11Device,
    pub blend_mode: sys::EnvironmentBlendMode,
    pub view_space: sys::Space,
    pub eye_level_space: sys::Space,
    pub floor_space: sys::Space,
    /// The STAGE space itself, null when the runtime does not know the floor.
    pub stage_space: sys::Space,
    pub hand_spaces: [sys::Space; 2],
}

/// The origins, first eye level, then floor level.
const EYE: usize = 0;
const FLOOR: usize = 1;

/// The reference spaces that they stand on, in the order of `Session::announced`.
const LOCAL: usize = 0;
const STAGE: usize = 1;

/// Where the tracking origins are.
#[derive(Clone, Copy)]
struct Origins {
    /// What the game changed, eye level and floor level. The player's recentering drops it.
    app: [Posef; 2],
    /// Where the player's recentering put the floor origin in STAGE. The runtime may move only
    /// LOCAL, but the floor origin follows.
    floor_base: Posef,
}

impl Default for Origins {
    fn default() -> Self {
        Self {
            app: [Posef::IDENTITY; 2],
            floor_base: Posef::IDENTITY,
        }
    }
}

impl Origins {
    /// Both origins in the reference spaces that they stand on.
    fn in_reference(&self, has_stage: bool) -> [Posef; 2] {
        let floor = if has_stage {
            self.floor_base
        } else {
            Posef {
                position: Vector3f {
                    y: -DEFAULT_EYE_HEIGHT,
                    ..Default::default()
                },
                ..Posef::IDENTITY
            }
        };
        [self.app[EYE], transform(floor, self.app[FLOOR])]
    }
}

/// The last poses of the head and both hands.
#[derive(Default)]
pub struct Memory {
    pub head: HeadMemory,
    pub hands: [HandMemory; 2],
}

/// One `ovrSession`. The game's handle is its address.
pub struct Session {
    pub xr: Arc<Xr>,
    pub input: Input,
    /// `INIT_` flags
    pub flags: u32,
    pub system: sys::SystemId,
    pub luid: Luid,
    pub info: HmdInfo,
    /// `ovr_Destroy` has started. Blocked calls end with `ERROR_DISPLAY_LOST`.
    pub closing: AtomicBool,
    /// `timeBeginPeriod(1)` was called and must be taken back.
    pub timer_raised: AtomicBool,
    /// `ovrTrackingOrigin`
    pub origin: AtomicI32,
    pub enabled_caps: AtomicU32,
    /// `ovr_RequestBoundaryVisible`
    pub boundary_requested: AtomicBool,
    /// Holds the time at which the last wait returned, in LibOVR seconds.
    pub wait_lock: Mutex<f64>,
    pub submit_lock: Mutex<()>,
    pub link: RwLock<Option<Link>>,
    /// Draws and shows the picture. The probe has none until the game makes a texture.
    pub outputs: Mutex<Option<Outputs>>,
    /// The game's texture chains by handle. Only a link with a `game` has any.
    pub chains: Mutex<BTreeMap<usize, Chain>>,
    /// The only mirror texture. Only a link with a `game` has one.
    pub mirror: Mutex<Option<Mirror>>,
    pub vulkan: Mutex<vulkan::Setup>,
    poll_lock: Mutex<()>,
    pub controllers: Mutex<Controllers>,
    pub frames: Mutex<FrameLoop>,
    /// Notified when `frames` changes or `closing` is set.
    pub frame_changed: Condvar,
    tracker: Mutex<SessionTracker>,
    pub stats: Mutex<PerfQueue>,
    pub memory: Mutex<Memory>,
    /// Changes only together with the spaces in `link`.
    origins: Mutex<Origins>,
    /// Moves of LOCAL and STAGE that no frame has reached yet.
    announced: Mutex<[Option<SpaceChange>; 2]>,
    /// The last known poses of the eyes in the head.
    eyes: Mutex<[Posef; 2]>,
    /// When the wait of the begun and of the waited frame returned.
    pub wait_returned: Mutex<[f64; 2]>,
}

impl Session {
    /// A session with a running probe. No other thread knows it yet.
    fn open(runtime: &Runtime) -> Result<Self> {
        let system = runtime.xr.system()?;
        let mut session = Self {
            xr: runtime.xr.clone(),
            input: runtime.input,
            flags: runtime.flags,
            system,
            luid: runtime.xr.adapter(system)?,
            info: HmdInfo::default(),
            closing: AtomicBool::new(false),
            timer_raised: AtomicBool::new(false),
            origin: AtomicI32::new(abi::TRACKING_ORIGIN_EYE_LEVEL),
            enabled_caps: AtomicU32::new(0),
            boundary_requested: AtomicBool::new(false),
            wait_lock: Mutex::default(),
            submit_lock: Mutex::default(),
            link: RwLock::default(),
            outputs: Mutex::default(),
            chains: Mutex::default(),
            mirror: Mutex::default(),
            vulkan: Mutex::default(),
            poll_lock: Mutex::default(),
            controllers: Mutex::default(),
            frames: Mutex::default(),
            frame_changed: Condvar::new(),
            tracker: Mutex::new(SessionTracker::new(runtime.flags & INIT_INVISIBLE != 0)),
            stats: Mutex::default(),
            memory: Mutex::default(),
            origins: Mutex::default(),
            announced: Mutex::default(),
            eyes: Mutex::default(),
            wait_returned: Mutex::default(),
        };
        let info = {
            let _wait = session.wait_lock.lock().unwrap();
            let _submit = session.submit_lock.lock().unwrap();
            session.probe(&mut session.link.write().unwrap())?
        };
        session.eyes = Mutex::new(info.eye_poses);
        session.info = info;
        Ok(session)
    }

    /// Ends blocked calls of other threads and destroys the OpenXR session. Another thread may
    /// keep its `Arc` for longer, but it makes no OpenXR call any more.
    fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.wake_frame_calls();
        let _wait = self.wait_lock.lock().unwrap();
        let _submit = self.submit_lock.lock().unwrap();
        let mut link = self.link.write().unwrap();
        // Releases our references to the game's textures.
        self.chains.lock().unwrap().clear();
        *self.mirror.lock().unwrap() = None;
        self.close_link(&mut link);
        // The motors of the pad would run on without us.
        self.controllers.lock().unwrap().stop_haptics();
        if self.timer_raised.swap(false, Ordering::SeqCst) {
            unsafe { timeEndPeriod(1) };
        }
    }

    /// Lets blocked frame calls look at `closing` and at the tracker again.
    fn wake_frame_calls(&self) {
        // With the lock, no thread can be between its check and its wait.
        let _frames = self.frames.lock().unwrap();
        self.frame_changed.notify_all();
    }

    /// The display is lost for good. The caller must not hold `frames`.
    pub fn lose(&self) {
        self.tracker().set_lost();
        self.wake_frame_calls();
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// An error once the session is closing or its display is lost.
    pub fn alive(&self) -> Result<()> {
        if self.is_closing() || self.tracker().is_lost() {
            return Err(display_lost());
        }
        Ok(())
    }

    /// `HmdPresent`. A lost session may have no OpenXR session left, so this asks without one. The
    /// caller must not hold `tracker`.
    pub fn headset_there(&self) -> bool {
        if !self.tracker().is_lost() {
            return true;
        }
        // While it is held, `close` cannot finish, so the instance stays.
        let _link = self.link.read().unwrap();
        !self.is_closing() && self.xr.has_headset()
    }

    pub fn tracker(&self) -> MutexGuard<'_, SessionTracker> {
        self.tracker.lock().unwrap()
    }

    pub fn graphics_luid(&self) -> GraphicsLuid {
        let mut luid = GraphicsLuid::default();
        luid.bytes[..4].copy_from_slice(&self.luid.LowPart.to_le_bytes());
        luid.bytes[4..].copy_from_slice(&self.luid.HighPart.to_le_bytes());
        luid
    }

    /// Passes the result of an OpenXR call on and remembers when it says that the session or the
    /// whole runtime is lost.
    pub fn watch<T>(&self, result: Result<T>) -> Result<T> {
        let is_lost = |error: &OvrError| error.code == ERROR_DISPLAY_LOST;
        if result.as_ref().is_err_and(is_lost) || instance_lost() {
            self.lose();
        }
        result
    }

    /// Runs `body` while the OpenXR session cannot go away. `body` must not call this again.
    pub fn with_link<T>(&self, body: impl FnOnce(&Link) -> T) -> Result<T> {
        let link = self.link.read().unwrap();
        match &*link {
            Some(link) if !self.is_closing() => Ok(body(link)),
            _ => Err(display_lost()),
        }
    }

    // The four functions that make session calls. Each holds `poll_lock` until the tracker knows
    // the result, because another thread could otherwise read an event for a session that the
    // tracker does not know yet, and `READY` comes only once. The caller must not hold
    // `poll_lock`, and must hold `wait_lock` and `submit_lock`.

    fn create_session(&self, device: &ID3D11Device) -> Result<sys::Session> {
        let binding = sys::GraphicsBindingD3D11KHR {
            ty: sys::GraphicsBindingD3D11KHR::TYPE,
            next: ptr::null(),
            device: device.as_raw(),
        };
        let info = sys::SessionCreateInfo {
            ty: sys::SessionCreateInfo::TYPE,
            next: (&raw const binding).cast(),
            create_flags: sys::SessionCreateFlags::EMPTY,
            system_id: self.system,
        };
        let mut session = sys::Session::NULL;
        let _poll = self.poll_lock.lock().unwrap();
        let _mark = runtime_call();
        let result = call("xrCreateSession", || unsafe {
            (self.xr.functions.create_session)(self.xr.instance, &info, &mut session)
        });
        self.watch(result)?;
        self.tracker().replace_session(session.into_raw());
        reached(Stage::Session);
        Ok(session)
    }

    pub fn begin_session(&self, session: sys::Session) -> Result<()> {
        let info = sys::SessionBeginInfo {
            ty: sys::SessionBeginInfo::TYPE,
            next: ptr::null(),
            primary_view_configuration_type: crate::xr::VIEWS,
        };
        let _poll = self.poll_lock.lock().unwrap();
        let result = call("xrBeginSession", || unsafe {
            (self.xr.functions.begin_session)(session, &info)
        });
        self.watch(result)?;
        self.tracker().begun();
        Ok(())
    }

    /// An open frame becomes a local one. It needs no `xrEndFrame`, because the next
    /// `xrBeginSession` starts the frame order anew.
    pub fn end_session(&self, session: sys::Session) -> Result<()> {
        self.frames.lock().unwrap().detach();
        let _poll = self.poll_lock.lock().unwrap();
        let result = call("xrEndSession", || unsafe {
            (self.xr.functions.end_session)(session)
        });
        self.tracker().ended();
        self.watch(result).map(drop)
    }

    /// Destroys the OpenXR session, if there is one, with its spaces and swapchains.
    /// The caller holds `submit_lock`.
    pub fn close_link(&self, link: &mut Option<Link>) {
        // It has references to the images of the swapchains, and to the queue or context of a game
        // that does not use Direct3D 11.
        *self.outputs.lock().unwrap() = None;
        self.frames.lock().unwrap().detach();
        let _poll = self.poll_lock.lock().unwrap();
        // The link goes away at the end of this block, so the device outlives the session.
        if let Some(link) = link.take() {
            // The error is in the log; the handle is gone in any case.
            let _ = call("xrDestroySession", || unsafe {
                (self.xr.functions.destroy_session)(link.session)
            });
            self.tracker().replace_session(0);
            self.controllers.lock().unwrap().state.release_hands();
        }
    }

    /// Starts an OpenXR session on `device`, which is our own without a `game`. `link` must be
    /// empty; it stays empty on an error.
    pub fn open_link(
        &self,
        link: &mut Option<Link>,
        device: &ID3D11Device,
        game: Option<Identity>,
    ) -> Result<()> {
        let blend_mode = self.xr.blend_mode(self.system)?;
        let new = link.insert(Link {
            own: game.is_none(),
            game,
            session: self.create_session(device)?,
            device: device.clone(),
            blend_mode,
            view_space: sys::Space::NULL,
            eye_level_space: sys::Space::NULL,
            floor_space: sys::Space::NULL,
            stage_space: sys::Space::NULL,
            hand_spaces: [sys::Space::NULL; 2],
        });
        changed!("OpenXR session", "on our own device: {}", new.own);
        let result = self.watch(self.make_spaces(new));
        if result.is_err() {
            self.close_link(link);
        }
        result
    }

    fn make_spaces(&self, link: &mut Link) -> Result<()> {
        link.hand_spaces = self.input.attach(&self.xr, link.session)?;
        let known = enumerate(
            "xrEnumerateReferenceSpaces",
            sys::ReferenceSpaceType::VIEW,
            |capacity, count, spaces| unsafe {
                (self.xr.functions.enumerate_reference_spaces)(
                    link.session,
                    capacity,
                    count,
                    spaces,
                )
            },
        )?;
        changed!("reference spaces", "{known:?}");
        let create = |kind| self.reference_space(link.session, kind, Posef::IDENTITY);
        link.view_space = create(sys::ReferenceSpaceType::VIEW)?;
        if known.contains(&sys::ReferenceSpaceType::STAGE) {
            link.stage_space = create(sys::ReferenceSpaceType::STAGE)?;
        } else {
            crate::once!(LOG_INFO, "the runtime does not know the floor");
        }
        // The game may have moved them while the probe ran.
        let origins = *self.origins.lock().unwrap();
        [link.eye_level_space, link.floor_space] = self.origin_spaces(link, &origins)?;
        Ok(())
    }

    fn reference_space(
        &self,
        session: sys::Session,
        kind: sys::ReferenceSpaceType,
        pose: Posef,
    ) -> Result<sys::Space> {
        let info = sys::ReferenceSpaceCreateInfo {
            ty: sys::ReferenceSpaceCreateInfo::TYPE,
            next: ptr::null(),
            reference_space_type: kind,
            pose_in_reference_space: pose_to_xr(pose),
        };
        let mut space = sys::Space::NULL;
        call("xrCreateReferenceSpace", || unsafe {
            (self.xr.functions.create_reference_space)(session, &info, &mut space)
        })?;
        Ok(space)
    }

    fn destroy_space(&self, space: sys::Space) {
        // The error is in the log; the handle is not used any more in any case.
        let _ = call("xrDestroySpace", || unsafe {
            (self.xr.functions.destroy_space)(space)
        });
    }

    /// New spaces for both origins. None is left behind on an error.
    fn origin_spaces(&self, link: &Link, origins: &Origins) -> Result<[sys::Space; 2]> {
        let has_stage = link.stage_space != sys::Space::NULL;
        let [eye, floor] = origins.in_reference(has_stage);
        let below_floor = if has_stage {
            sys::ReferenceSpaceType::STAGE
        } else {
            sys::ReferenceSpaceType::LOCAL
        };
        let eye = self.reference_space(link.session, sys::ReferenceSpaceType::LOCAL, eye)?;
        let floor = self
            .reference_space(link.session, below_floor, floor)
            .inspect_err(|_| self.destroy_space(eye))?;
        Ok([eye, floor])
    }

    /// Moves the tracking origins and takes the held poses of lost devices along. `change` holds
    /// the moves of LOCAL and STAGE themselves, `None` for an unknown one. Nothing changes on an
    /// error.
    fn set_origins(&self, link: &mut Link, new: Origins, change: [Option<Posef>; 2]) -> Result<()> {
        let spaces = self.watch(self.origin_spaces(link, &new))?;
        self.destroy_space(mem::replace(&mut link.eye_level_space, spaces[EYE]));
        self.destroy_space(mem::replace(&mut link.floor_space, spaces[FLOOR]));
        let old = mem::replace(&mut *self.origins.lock().unwrap(), new);
        changed!(
            "tracking origins",
            "app {:.4?}, floor base {:.4?}",
            new.app,
            new.floor_base,
        );

        let has_stage = link.stage_space != sys::Space::NULL;
        let current = self.current_origin();
        let reference = if current == FLOOR && has_stage {
            STAGE
        } else {
            LOCAL
        };
        // After an unknown move the held poses stay until the devices are back.
        if let Some(change) = change[reference] {
            let [before, after] =
                [old, new].map(|origins| origins.in_reference(has_stage)[current]);
            let old_origin = old_in_new(before, change, after);
            let mut memory = self.memory.lock().unwrap();
            memory.head.rebase(old_origin);
            for hand in &mut memory.hands {
                hand.rebase(old_origin);
            }
        }
        Ok(())
    }

    /// `ovr_RecenterTrackingOrigin` without a target, else `ovr_SpecifyTrackingOrigin`. The target
    /// is in the current origin. `false`: it looks too far up or down, and nothing changed.
    pub fn move_origin(&self, target: Option<Posef>) -> Result<bool> {
        let mut link = self.link.write().unwrap();
        let link = match &mut *link {
            Some(link) if !self.is_closing() => link,
            _ => return Err(display_lost()),
        };
        // The origins end with this session.
        if self.tracker().is_lost() {
            return Ok(true);
        }
        let time = self.watch(self.xr.to_xr_time(now()))?;
        // An older recentering of the player must not undo this one at the next frame.
        self.apply_change(link, time);

        let current = self.current_origin();
        let spaces = [link.eye_level_space, link.floor_space];
        let pose = target.unwrap_or_else(|| {
            let location = self.locate_in(link.view_space, spaces[current], time);
            self.memory.lock().unwrap().head.update(&location).0.pose
        });
        let Some(pose) = level(pose) else {
            return Ok(false);
        };
        let other = 1 - current;
        let mut by = [None; 2];
        by[current] = Some(pose);
        by[other] = self
            .pose_in(spaces[current], spaces[other], time)
            .map(|current_in_other| transform(current_in_other, pose));
        if by[other].is_none() {
            log::write(LOG_INFO, "only the current tracking origin could be moved");
        }
        let mut new = *self.origins.lock().unwrap();
        for kind in [EYE, FLOOR] {
            if let Some(by) = by[kind] {
                new.app[kind] = moved(new.app[kind], by, kind == FLOOR);
            }
        }
        self.set_origins(link, new, [Some(Posef::IDENTITY); 2])?;
        Ok(true)
    }

    /// Lets the origins follow the player's recentering in the menu of the runtime, once `time`
    /// has reached it.
    pub fn follow_runtime(&self, time: sys::Time) {
        // An ordinary frame must not wait for `xrEndFrame` on another thread.
        let is_due = self.announced.lock().unwrap()[LOCAL]
            .is_some_and(|change| change.time <= time.as_nanos());
        if is_due && let Some(link) = &mut *self.link.write().unwrap() {
            self.apply_change(link, time);
        }
    }

    fn apply_change(&self, link: &mut Link, time: sys::Time) {
        let change = tracking::take_change(&mut self.announced.lock().unwrap(), time.as_nanos());
        let Some(change) = change else {
            return;
        };
        log::write(LOG_INFO, "the player recentered, so the origins move");
        let old = *self.origins.lock().unwrap();
        let mut new = Origins {
            floor_base: old.floor_base,
            ..Default::default()
        };
        // Asked at `time`, because an earlier one could still give the old place.
        if link.stage_space != sys::Space::NULL
            && let Some(eye_level) = self.pose_in(link.eye_level_space, link.stage_space, time)
            && let Some(mut local) = level(transform(eye_level, inverse(old.app[EYE])))
        {
            local.position.y = 0.0;
            new.floor_base = local;
        }
        // The error is in the log, and the origins stay where the game had them.
        let _ = self.set_origins(link, new, change);
    }

    /// `CalibratedOrigin`: the origin without the game's changes, seen from the one with them.
    pub fn calibrated_origin(&self) -> Posef {
        inverse(self.origins.lock().unwrap().app[self.current_origin()])
    }

    /// The play area in the current origin, `None` when the player has none.
    pub fn boundary(&self, link: &Link) -> Option<Boundary> {
        if link.stage_space == sys::Space::NULL {
            return None;
        }
        let time = self.xr_time(now())?;
        let mut size = sys::Extent2Df::default();
        let result = call("xrGetReferenceSpaceBoundsRect", || unsafe {
            (self.xr.functions.get_reference_space_bounds_rect)(
                link.session,
                sys::ReferenceSpaceType::STAGE,
                &mut size,
            )
        });
        let result = self.watch(result).ok()?;
        changed!("play area", "{size:.4?}");
        let has_area = result != sys::Result::SPACE_BOUNDS_UNAVAILABLE
            && size.width > 0.0
            && size.height > 0.0;
        if !has_area {
            return None;
        }
        Some(Boundary {
            place: self.pose_in(link.stage_space, self.base_space(link), time)?,
            size: [size.width, size.height],
        })
    }

    /// Starts a session on our own device and asks it about the headset. LibOVR must know the view
    /// before the game brings a device, and OpenXR tells it only in a running session. The session
    /// stays, so poses work before the first texture, and a game that does not use Direct3D 11 also
    /// shows its pictures in it. The caller holds `wait_lock` and
    /// `submit_lock`.
    pub fn probe(&self, link: &mut Option<Link>) -> Result<HmdInfo> {
        // A lost session never starts again.
        self.alive()?;
        let device = device_on(self.luid)?;
        self.open_link(link, &device, None)?;
        let info = match link {
            Some(link) => self.run_probe(link),
            None => Err(display_lost()),
        };
        if info.is_err() {
            self.close_link(link);
        }
        info
    }

    fn run_probe(&self, link: &Link) -> Result<HmdInfo> {
        let start = Instant::now();
        loop {
            self.pump(false);
            // The tracker is the signal, because another thread may have read the event.
            if self.tracker().must_begin() {
                break;
            }
            self.alive()?;
            if start.elapsed() > STALL_LIMIT {
                return Err(OvrError::new(
                    ERROR_SERVICE_ERROR,
                    "the OpenXR runtime did not start the session within 30 s",
                ));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        log::write(
            LOG_INFO,
            &format!("probe: READY after {} ms", start.elapsed().as_millis()),
        );
        self.begin_session(link.session)?;

        let frame = self.watch(self.xr.wait_frame(link.session))?;
        self.watch(self.xr.begin_frame(link.session))?;
        self.watch(
            self.xr
                .end_frame(link.session, &frame, link.blend_mode, &[]),
        )?;
        if frame.period <= 0.0 {
            return Err(OvrError::new(
                ERROR_SERVICE_ERROR,
                "the OpenXR runtime gave no frame period",
            ));
        }
        let views = self.watch(self.xr.locate_views(
            link.session,
            link.view_space,
            sys::Time::from_nanos(frame.xr_display),
        ))?;
        let eye_poses = views.poses.unwrap_or_else(|| {
            log::write(
                LOG_INFO,
                "probe: the runtime does not know the eye poses yet",
            );
            [Posef::IDENTITY; 2]
        });
        let sizes = self.xr.view_sizes(self.system)?;
        let info = HmdInfo::new(views.fov, eye_poses, sizes, frame.period);
        log::write(
            LOG_INFO,
            &format!(
                "probe: view {:?}, eyes {eye_poses:?}, size {:?}, at most {:?}, {} Hz",
                views.fov, info.recommended, info.max_size, info.desc.refresh_rate
            ),
        );
        Ok(info)
    }

    /// The game has textures, so frame calls work and its device cannot change.
    pub fn in_use(&self) -> bool {
        // A statement of its own, so its lock ends before the next one.
        let has_chain = !self.chains.lock().unwrap().is_empty();
        has_chain || self.mirror.lock().unwrap().is_some()
    }

    /// Prepares the session for textures on this device. A Direct3D 11 game gets the OpenXR session
    /// on its own device; for the others it is on ours. Does nothing when all is ready already.
    pub fn use_device(&self, device: &GameDevice) -> Result<()> {
        let wanted = Some(device.identity());
        let is_there = |link: &Link| link.game == wanted;
        // Both under one lock, or a first texture on this device could look like one on another.
        let (there, in_use) = self.with_link(|link| (is_there(link), self.in_use()))?;
        if there {
            return Ok(());
        }
        if in_use {
            return Err(d3d11::other_device());
        }
        let _wait = self.wait_lock.lock().unwrap();
        let _submit = self.submit_lock.lock().unwrap();
        let mut link = self.link.write().unwrap();
        self.alive()?;
        // Another thread may have made its first texture meanwhile.
        if link.as_ref().is_some_and(is_there) {
            return Ok(());
        }
        if self.in_use() {
            return Err(d3d11::other_device());
        }
        match device {
            GameDevice::D3D11(device) => self.move_to(&mut link, device, wanted)?,
            _ => self.stay_home(&mut link, device)?,
        }
        // Like in the original, `Sleep(1)` of the game is short from now on.
        if !self.timer_raised.swap(true, Ordering::SeqCst) {
            unsafe { timeBeginPeriod(1) };
        }
        Ok(())
    }

    /// Moves the OpenXR session to the game's Direct3D 11 device, from the probe or from another
    /// device that is not in use any more.
    fn move_to(
        &self,
        link: &mut Option<Link>,
        device: &ID3D11Device,
        game: Option<Identity>,
    ) -> Result<()> {
        d3d11::protect(device);
        self.close_link(link);
        let opened = self
            .open_link(link, device, game)
            .and_then(|()| self.make_outputs(link.as_ref()));
        if let Err(error) = opened {
            self.close_link(link);
            // The game may try again, and its poses must go on.
            if self.probe(link).is_err() {
                self.lose();
            }
            // Once more, because the probe may have left another last error.
            return Err(OvrError::new(error.code, error.text));
        }
        Ok(())
    }

    /// Makes the OpenXR session on our own device ready for a game that does not use Direct3D 11.
    /// After an error it goes on without textures, and the game may try again.
    fn stay_home(&self, link: &mut Option<Link>, device: &GameDevice) -> Result<()> {
        if link.as_ref().is_some_and(|link| !link.own) {
            self.close_link(link);
            if let Err(error) = self.probe(link) {
                self.lose();
                // Once more, because the end of the probe may have left another last error.
                return Err(OvrError::new(error.code, error.text));
            }
        }
        if self.outputs.lock().unwrap().is_none() {
            if let Some(link) = &*link {
                d3d11::protect(&link.device);
            }
            self.make_outputs(link.as_ref())?;
        }
        let link = link.as_mut().ok_or_else(display_lost)?;
        let mut outputs = self.outputs.lock().unwrap();
        let outputs = outputs.as_mut().ok_or_else(display_lost)?;
        // The old ones first, so an error leaves none of them.
        link.game = None;
        outputs.share = None;
        outputs.share = Share::new(self, &link.device, device)?;
        link.game = Some(device.identity());
        Ok(())
    }

    /// Lets go of the queue or context of a game that does not use Direct3D 11 when it has no
    /// texture left: it may destroy them before `ovr_Destroy`. The caller holds `submit_lock` and
    /// no lock below it.
    pub fn release_unused(&self) {
        let mut link = self.link.write().unwrap();
        let Some(link) = &mut *link else {
            return;
        };
        if self.in_use() || !link.own {
            return;
        }
        link.game = None;
        if let Some(outputs) = &mut *self.outputs.lock().unwrap() {
            outputs.share = None;
        }
    }

    fn make_outputs(&self, link: Option<&Link>) -> Result<()> {
        let outputs = self.watch(Outputs::new(&self.xr, link.ok_or_else(display_lost)?))?;
        *self.outputs.lock().unwrap() = Some(outputs);
        Ok(())
    }

    /// Reads all waiting events. It only updates the tracker and the controllers and never changes
    /// the session. With `try_only` it does nothing while another thread reads events or makes a
    /// session call.
    pub fn pump(&self, try_only: bool) {
        let _poll = if try_only {
            match self.poll_lock.try_lock() {
                Ok(guard) => guard,
                Err(_) => return,
            }
        } else {
            self.poll_lock.lock().unwrap()
        };
        // Whoever holds the lock does the same check.
        if let Ok(mut controllers) = self.controllers.try_lock() {
            controllers.end_pad_pulse(now());
        }
        // Nothing can change a lost session any more.
        while !self.is_closing() && !self.tracker().is_lost() {
            let had_focus = self.tracker().has_focus();
            let mut event = sys::EventDataBuffer {
                ty: sys::EventDataBuffer::TYPE,
                next: ptr::null(),
                varying: [0; 4000],
            };
            let result = call("xrPollEvent", || unsafe {
                (self.xr.functions.poll_event)(self.xr.instance, &mut event)
            });
            match self.watch(result) {
                Err(_) | Ok(sys::Result::EVENT_UNAVAILABLE) => return,
                Ok(_) => {}
            }
            match event.ty {
                sys::StructureType::EVENT_DATA_SESSION_STATE_CHANGED => {
                    // SAFETY: the type says which struct the runtime wrote into the buffer.
                    let event = unsafe {
                        (&raw const event)
                            .cast::<sys::EventDataSessionStateChanged>()
                            .read()
                    };
                    log::write(LOG_INFO, &format!("{:?}: {:?}", event.session, event.state));
                    if let Some(state) = state_from_xr(event.state) {
                        self.tracker().on_event(event.session.into_raw(), state);
                        if self.tracker().is_lost() {
                            self.wake_frame_calls();
                        }
                    }
                }
                sys::StructureType::EVENT_DATA_REFERENCE_SPACE_CHANGE_PENDING => {
                    // SAFETY: the type says which struct the runtime wrote into the buffer.
                    let event = unsafe {
                        (&raw const event)
                            .cast::<sys::EventDataReferenceSpaceChangePending>()
                            .read()
                    };
                    self.announce(&event);
                }
                sys::StructureType::EVENT_DATA_USER_PRESENCE_CHANGED_EXT => {
                    // SAFETY: the type says which struct the runtime wrote into the buffer.
                    let event = unsafe {
                        (&raw const event)
                            .cast::<sys::EventDataUserPresenceChangedEXT>()
                            .read()
                    };
                    let present = event.is_user_present == sys::TRUE;
                    log::write(
                        LOG_INFO,
                        &format!("{:?}: user present: {present}", event.session),
                    );
                    self.tracker()
                        .user_present(event.session.into_raw(), present);
                }
                sys::StructureType::EVENT_DATA_INSTANCE_LOSS_PENDING => {
                    log::write(LOG_INFO, "the OpenXR runtime goes away");
                    set_instance_lost();
                    self.lose();
                }
                sys::StructureType::EVENT_DATA_INTERACTION_PROFILE_CHANGED if debug::is_on() => {
                    // SAFETY: the type says which struct the runtime wrote into the buffer.
                    let event = unsafe {
                        (&raw const event)
                            .cast::<sys::EventDataInteractionProfileChanged>()
                            .read()
                    };
                    // `poll_lock` keeps the current session alive.
                    if self.tracker().is_current(event.session.into_raw()) {
                        let [left, right] = self.input.profiles(&self.xr, event.session);
                        changed!("interaction profile", "left {left}, right {right}");
                    }
                }
                _ => changed!("xrPollEvent", "{:?}", event.ty),
            }
            if had_focus && !self.tracker().has_focus() {
                self.controllers.lock().unwrap().focus_lost();
            }
        }
    }

    /// Remembers a move of LOCAL or STAGE until a frame reaches its time.
    fn announce(&self, event: &sys::EventDataReferenceSpaceChangePending) {
        let space = match event.reference_space_type {
            sys::ReferenceSpaceType::LOCAL => LOCAL,
            sys::ReferenceSpaceType::STAGE => STAGE,
            _ => return,
        };
        if !self.tracker().is_current(event.session.into_raw()) {
            return;
        }
        let pose =
            (event.pose_valid == sys::TRUE).then(|| pose_from_xr(event.pose_in_previous_space));
        log::write(
            LOG_INFO,
            &format!(
                "{:?} moves at {:?}: {pose:?}",
                event.reference_space_type, event.change_time
            ),
        );
        // LOCAL stays where it is, so nobody recentered.
        if space == LOCAL && pose == Some(Posef::IDENTITY) {
            return;
        }
        self.announced.lock().unwrap()[space] = Some(SpaceChange {
            time: event.change_time.as_nanos(),
            pose,
        });
    }

    /// Ends a session that OpenXR stops, so that it can start again also for a game that only asks
    /// for the status meanwhile. Never waits for a frame: a running frame call does it itself.
    pub fn end_if_stopping(&self) {
        if self.tracker().must_end()
            && let Ok(_wait) = self.wait_lock.try_lock()
            && let Ok(_submit) = self.submit_lock.try_lock()
            && self.tracker().must_end()
            && let Ok(session) = self.with_link(|link| link.session)
        {
            // The error is in the log, and the session counts as ended in any case.
            let _ = self.end_session(session);
        }
    }

    /// The time for a question to the session. `None` after a loss too, so nobody asks a lost one.
    fn xr_time(&self, seconds: f64) -> Option<sys::Time> {
        if self.tracker().is_lost() {
            return None;
        }
        self.watch(self.xr.to_xr_time(seconds)).ok()
    }

    /// Where `space` is at `seconds`, seen from the current tracking origin. No flags when the
    /// runtime cannot tell, and after a loss.
    pub fn locate(&self, link: &Link, space: sys::Space, seconds: f64) -> Location {
        let location = self
            .xr_time(seconds)
            .map(|time| self.locate_in(space, self.base_space(link), time))
            .unwrap_or_default();
        Location {
            time: seconds,
            ..location
        }
    }

    /// Where `space` is in `base`, `None` when the runtime does not know all of it.
    fn pose_in(&self, space: sys::Space, base: sys::Space, time: sys::Time) -> Option<Posef> {
        const VALID: u32 = STATUS_ORIENTATION_VALID | STATUS_POSITION_VALID;
        let location = self.locate_in(space, base, time);
        (tracking::status(location.flags) & VALID == VALID).then_some(location.pose)
    }

    /// Like `locate`, for any base and the exact time of OpenXR. `Location::time` stays 0.
    fn locate_in(&self, space: sys::Space, base: sys::Space, time: sys::Time) -> Location {
        let mut velocity = sys::SpaceVelocity {
            ty: sys::SpaceVelocity::TYPE,
            next: ptr::null_mut(),
            velocity_flags: sys::SpaceVelocityFlags::EMPTY,
            linear_velocity: Default::default(),
            angular_velocity: Default::default(),
        };
        let mut location = sys::SpaceLocation {
            ty: sys::SpaceLocation::TYPE,
            next: (&raw mut velocity).cast(),
            location_flags: sys::SpaceLocationFlags::EMPTY,
            pose: sys::Posef::IDENTITY,
        };
        let result = call("xrLocateSpace", || unsafe {
            (self.xr.functions.locate_space)(space, base, time, &mut location)
        });
        if self.watch(result).is_err() {
            return Location::default();
        }
        Location {
            flags: location.location_flags.into_raw(),
            pose: pose_from_xr(location.pose),
            velocity_flags: velocity.velocity_flags.into_raw(),
            linear_velocity: vector_from_xr(velocity.linear_velocity),
            angular_velocity: vector_from_xr(velocity.angular_velocity),
            time: 0.0,
        }
    }

    /// The space of the current tracking origin.
    pub fn base_space(&self, link: &Link) -> sys::Space {
        [link.eye_level_space, link.floor_space][self.current_origin()]
    }

    fn current_origin(&self) -> usize {
        if self.origin.load(Ordering::Relaxed) == abi::TRACKING_ORIGIN_FLOOR_LEVEL {
            FLOOR
        } else {
            EYE
        }
    }

    /// Where the room is, seen from the current origin: the LOCAL space without the game's changes.
    /// The height of the sensors in the original is unknown. At eye level the player stands in
    /// their view in both origins.
    pub fn room_origin(&self, link: &Link) -> Posef {
        // `link` keeps the origins and their spaces together.
        let app = self.origins.lock().unwrap().app;
        let in_eye_level = inverse(app[EYE]);
        if self.current_origin() == EYE {
            return in_eye_level;
        }
        self.xr_time(now())
            .and_then(|time| self.pose_in(link.eye_level_space, link.floor_space, time))
            .map_or_else(
                || {
                    let eye_height = Posef {
                        position: Vector3f {
                            y: DEFAULT_EYE_HEIGHT,
                            ..Default::default()
                        },
                        ..Posef::IDENTITY
                    };
                    transform(inverse(app[FLOOR]), eye_height)
                },
                |eye_level| transform(eye_level, in_eye_level),
            )
    }

    /// The poses of the eyes in the head, live because the player can change the eye distance. While
    /// OpenXR cannot tell, the last ones stay. SDKs before 1.17 know no eye rotation.
    pub fn eye_poses(&self) -> [Posef; 2] {
        let live = self
            .with_link(|link| {
                if !self.tracker().running() {
                    return None;
                }
                let time = self.xr_time(now())?;
                let views = self.xr.locate_views(link.session, link.view_space, time);
                self.watch(views).ok()?.poses
            })
            .ok()
            .flatten();
        let mut poses = {
            let mut eyes = self.eyes.lock().unwrap();
            *eyes = live.unwrap_or(*eyes);
            *eyes
        };
        if requested_minor() < 17 {
            for pose in &mut poses {
                pose.orientation = Posef::IDENTITY.orientation;
            }
        }
        poses
    }
}

fn state_from_xr(state: sys::SessionState) -> Option<SessionState> {
    Some(match state {
        sys::SessionState::IDLE => SessionState::Idle,
        sys::SessionState::READY => SessionState::Ready,
        sys::SessionState::SYNCHRONIZED => SessionState::Synchronized,
        sys::SessionState::VISIBLE => SessionState::Visible,
        sys::SessionState::FOCUSED => SessionState::Focused,
        sys::SessionState::STOPPING => SessionState::Stopping,
        sys::SessionState::LOSS_PENDING => SessionState::LossPending,
        sys::SessionState::EXITING => SessionState::Exiting,
        _ => return None,
    })
}

/// Our own small device on the adapter of the headset.
fn device_on(luid: Luid) -> Result<ID3D11Device> {
    let failed = |step: &str, error: windows::core::Error| {
        OvrError::new(
            ERROR_SERVICE_ERROR,
            format!("cannot use the adapter of the headset, {step}: {error}"),
        )
    };
    let factory: IDXGIFactory4 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| failed("CreateDXGIFactory1", e))?;
    let adapter: IDXGIAdapter =
        unsafe { factory.EnumAdapterByLuid(luid) }.map_err(|e| failed("EnumAdapterByLuid", e))?;
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[
                D3D_FEATURE_LEVEL_12_1,
                D3D_FEATURE_LEVEL_12_0,
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
            ]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .map_err(|e| failed("D3D11CreateDevice", e))?;
    device.ok_or_else(|| OvrError::new(ERROR_SERVICE_ERROR, "D3D11CreateDevice gave no device"))
}
