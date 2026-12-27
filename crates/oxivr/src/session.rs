//! The connection to OpenXR and the LibOVR session, with their locks.
//!
//! # Lock order
//!
//! A thread that holds a lock takes only locks further down this list.
//!
//! 1. `RUNTIME`: held for the whole of initialise, shutdown, create, destroy, detect and the
//!    headset query without a session.
//! 2. `Session::wait_lock`: `xrWaitFrame`, or the sleep of a frame without a session.
//! 3. `Session::submit_lock`: `xrBeginFrame`, drawing the picture, `xrEndFrame`.
//! 4. `Session::link`: reading for a few short OpenXR calls or for the picture with
//!    `xrEndFrame`, never across `xrWaitFrame`; writing to replace or destroy the OpenXR session.
//! 5. `Session::outputs`: the whole of drawing the picture. Taken only by a thread that has
//!    `submit_lock`.
//! 6. `Session::chains` or `Session::mirror`: field access, never one while the other is held.
//! 7. `Session::poll_lock`: `xrPollEvent`, and each session call with its tracker update.
//! 8. `Session::frames`: field access. Only this lock may be held while waiting on
//!    `frame_changed`.
//! 9. `Session::tracker`, `stats`, `memory`, `wait_returned` and `LIVE`: field access. `memory` is locked only
//!    after `xrLocateSpace` has returned.
//!
//! `xrBeginSession`, `xrEndSession`, replacing and destroying a session need `wait_lock` and
//! `submit_lock` together, so a session never ends between a check and a frame call.
//!
//! Every path checks `closing` again after it got a lock.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use openxr_sys::{self as sys, Handle};
use oxivr_core::abi::{
    self, ERROR_DISPLAY_LOST, ERROR_INVALID_OPERATION, ERROR_INVALID_SESSION,
    ERROR_NOT_INITIALIZED, ERROR_SERVICE_ERROR, FovPort, GraphicsLuid, HMD_CV1, HmdDesc,
    INIT_INVISIBLE, LOG_INFO, Posef, Sizei, TRACKING_CAP_MAG_YAW_CORRECTION,
    TRACKING_CAP_ORIENTATION, TRACKING_CAP_POSITION, Vector2f,
};
use oxivr_core::frame::FrameLoop;
use oxivr_core::lifecycle::{SessionState, SessionTracker};
use oxivr_core::names::STALL_LIMIT;
use oxivr_core::optics;
use oxivr_core::stats::PerfQueue;
use oxivr_core::tracking::{HandMemory, HeadMemory, Location};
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
use crate::input::Input;
use crate::log;
use crate::output::Outputs;
use crate::xr::{Luid, Xr, check, enumerate, now, pose_from_xr, vector_from_xr};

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
    live()
        .filter(|session| Arc::as_ptr(session).cast() == handle.cast_const())
        .ok_or_else(|| OvrError::new(ERROR_INVALID_SESSION, "this ovrSession does not exist"))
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
    pub fn create_session(&self) -> Result<Arc<Session>> {
        if live().is_some() {
            return Err(OvrError::new(
                ERROR_INVALID_OPERATION,
                "ovr_Create: a session exists already",
            ));
        }
        let session = Arc::new(Session::open(self)?);
        *LIVE.lock().unwrap() = Some(session.clone());
        Ok(session)
    }

    /// `ovr_Destroy`
    pub fn destroy_session(&self, handle: abi::Session) -> Result<()> {
        let session = find(handle)?;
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

/// What the probe session found out about the headset.
#[derive(Clone, Debug, Default)]
pub struct HmdInfo {
    pub desc: HmdDesc,
    /// Pose of each eye in the head.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// On our own device, until the game makes its first texture.
    Probe,
    /// On the game's device.
    Game,
}

/// One `XrSession` and what belongs to it. `xrDestroySession` destroys all of it, so nothing here
/// is destroyed on its own.
pub struct Link {
    pub kind: LinkKind,
    pub session: sys::Session,
    /// OpenXR needs the device for as long as the session exists.
    pub device: ID3D11Device,
    pub blend_mode: sys::EnvironmentBlendMode,
    pub view_space: sys::Space,
    pub eye_level_space: sys::Space,
    pub floor_space: sys::Space,
    pub hand_spaces: [sys::Space; 2],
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
    /// Holds the time at which the last wait returned, in LibOVR seconds.
    pub wait_lock: Mutex<f64>,
    pub submit_lock: Mutex<()>,
    pub link: RwLock<Option<Link>>,
    /// Draws and shows the picture. Only a link of kind `Game` has it.
    pub outputs: Mutex<Option<Outputs>>,
    /// The game's texture chains by handle. Only a link of kind `Game` has any.
    pub chains: Mutex<BTreeMap<usize, Chain>>,
    /// The only mirror texture. Only a link of kind `Game` has one.
    pub mirror: Mutex<Option<Mirror>>,
    poll_lock: Mutex<()>,
    pub frames: Mutex<FrameLoop>,
    /// Notified when `frames` changes or `closing` is set.
    pub frame_changed: Condvar,
    tracker: Mutex<SessionTracker>,
    pub stats: Mutex<PerfQueue>,
    pub memory: Mutex<Memory>,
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
            wait_lock: Mutex::default(),
            submit_lock: Mutex::default(),
            link: RwLock::default(),
            outputs: Mutex::default(),
            chains: Mutex::default(),
            mirror: Mutex::default(),
            poll_lock: Mutex::default(),
            frames: Mutex::default(),
            frame_changed: Condvar::new(),
            tracker: Mutex::new(SessionTracker::new(runtime.flags & INIT_INVISIBLE != 0)),
            stats: Mutex::default(),
            memory: Mutex::default(),
            wait_returned: Mutex::default(),
        };
        let info = {
            let _wait = session.wait_lock.lock().unwrap();
            let _submit = session.submit_lock.lock().unwrap();
            session.probe(&mut session.link.write().unwrap())?
        };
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

    pub fn tracker(&self) -> MutexGuard<'_, SessionTracker> {
        self.tracker.lock().unwrap()
    }

    pub fn graphics_luid(&self) -> GraphicsLuid {
        let mut luid = GraphicsLuid::default();
        luid.bytes[..4].copy_from_slice(&self.luid.LowPart.to_le_bytes());
        luid.bytes[4..].copy_from_slice(&self.luid.HighPart.to_le_bytes());
        luid
    }

    /// Passes the result of an OpenXR call on and remembers when it says that the session is lost.
    pub fn watch<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(error) = &result
            && error.code == ERROR_DISPLAY_LOST
        {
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
        let result = check("xrCreateSession", unsafe {
            (self.xr.functions.create_session)(self.xr.instance, &info, &mut session)
        });
        self.watch(result)?;
        self.tracker().replace_session(session.into_raw());
        Ok(session)
    }

    pub fn begin_session(&self, session: sys::Session) -> Result<()> {
        let info = sys::SessionBeginInfo {
            ty: sys::SessionBeginInfo::TYPE,
            next: ptr::null(),
            primary_view_configuration_type: crate::xr::VIEWS,
        };
        let _poll = self.poll_lock.lock().unwrap();
        let result = check("xrBeginSession", unsafe {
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
        let result = check("xrEndSession", unsafe {
            (self.xr.functions.end_session)(session)
        });
        self.tracker().ended();
        self.watch(result)
    }

    /// Destroys the OpenXR session, if there is one, with its spaces and swapchains.
    /// The caller holds `submit_lock`.
    pub fn close_link(&self, link: &mut Option<Link>) {
        // It has references to the images of the swapchains.
        *self.outputs.lock().unwrap() = None;
        self.frames.lock().unwrap().detach();
        let _poll = self.poll_lock.lock().unwrap();
        // The link goes away at the end of this block, so the device outlives the session.
        if let Some(link) = link.take() {
            let result = unsafe { (self.xr.functions.destroy_session)(link.session) };
            // The error is in the log; the handle is gone in any case.
            let _ = check("xrDestroySession", result);
            self.tracker().replace_session(0);
        }
    }

    /// Starts an OpenXR session on `device`. `link` must be empty; it stays empty on an error.
    pub fn open_link(
        &self,
        link: &mut Option<Link>,
        device: &ID3D11Device,
        kind: LinkKind,
    ) -> Result<()> {
        let blend_mode = self.xr.blend_mode(self.system)?;
        let new = link.insert(Link {
            kind,
            session: self.create_session(device)?,
            device: device.clone(),
            blend_mode,
            view_space: sys::Space::NULL,
            eye_level_space: sys::Space::NULL,
            floor_space: sys::Space::NULL,
            hand_spaces: [sys::Space::NULL; 2],
        });
        let result = self.watch(self.make_spaces(new));
        if result.is_err() {
            self.close_link(link);
        }
        result
    }

    fn make_spaces(&self, link: &mut Link) -> Result<()> {
        link.hand_spaces = self.input.attach(&self.xr, link.session)?;
        let create = |space_type, height| {
            let mut pose = sys::Posef::IDENTITY;
            pose.position.y = height;
            let info = sys::ReferenceSpaceCreateInfo {
                ty: sys::ReferenceSpaceCreateInfo::TYPE,
                next: ptr::null(),
                reference_space_type: space_type,
                pose_in_reference_space: pose,
            };
            let mut space = sys::Space::NULL;
            check("xrCreateReferenceSpace", unsafe {
                (self.xr.functions.create_reference_space)(link.session, &info, &mut space)
            })?;
            Ok(space)
        };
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
        let view = create(sys::ReferenceSpaceType::VIEW, 0.0)?;
        let eye_level = create(sys::ReferenceSpaceType::LOCAL, 0.0)?;
        let floor = if known.contains(&sys::ReferenceSpaceType::STAGE) {
            create(sys::ReferenceSpaceType::STAGE, 0.0)?
        } else {
            crate::once!(LOG_INFO, "the runtime does not know the floor");
            create(sys::ReferenceSpaceType::LOCAL, -DEFAULT_EYE_HEIGHT)?
        };
        link.view_space = view;
        link.eye_level_space = eye_level;
        link.floor_space = floor;
        Ok(())
    }

    /// Starts a session on our own device and asks it about the headset. LibOVR must know the view
    /// before the game brings a device, and OpenXR tells it only in a running session. The session
    /// stays, so poses work before the first texture. The caller holds `wait_lock` and
    /// `submit_lock`.
    pub fn probe(&self, link: &mut Option<Link>) -> Result<HmdInfo> {
        let device = device_on(self.luid)?;
        self.open_link(link, &device, LinkKind::Probe)?;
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
            if self.is_closing() || self.tracker().is_lost() {
                return Err(display_lost());
            }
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

    /// The game has textures, so frame calls work and the device cannot change.
    pub fn in_use(&self) -> bool {
        // A statement of its own, so its lock ends before the next one.
        let has_chain = !self.chains.lock().unwrap().is_empty();
        has_chain || self.mirror.lock().unwrap().is_some()
    }

    /// Moves the OpenXR session to the game's device, from the probe or from another device that
    /// is not in use any more. Does nothing when it is there already.
    pub fn use_game_device(&self, device: &ID3D11Device) -> Result<()> {
        let is_there =
            |link: &Link| link.kind == LinkKind::Game && d3d11::same_device(device, &link.device);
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
        if self.is_closing() {
            return Err(display_lost());
        }
        // Another thread may have made its first texture meanwhile.
        if link.as_ref().is_some_and(is_there) {
            return Ok(());
        }
        if self.in_use() {
            return Err(d3d11::other_device());
        }
        d3d11::protect(device);
        self.close_link(&mut link);
        let opened = self
            .open_link(&mut link, device, LinkKind::Game)
            .and_then(|()| self.make_outputs(link.as_ref()));
        if let Err(error) = opened {
            self.close_link(&mut link);
            // The game may try again, and its poses must go on.
            if self.probe(&mut link).is_err() {
                self.lose();
            }
            // Once more, because the probe may have left another last error.
            return Err(OvrError::new(error.code, error.text));
        }
        // Like in the original, `Sleep(1)` of the game is short from now on.
        if !self.timer_raised.swap(true, Ordering::SeqCst) {
            unsafe { timeBeginPeriod(1) };
        }
        Ok(())
    }

    fn make_outputs(&self, link: Option<&Link>) -> Result<()> {
        let outputs = self.watch(Outputs::new(&self.xr, link.ok_or_else(display_lost)?))?;
        *self.outputs.lock().unwrap() = Some(outputs);
        Ok(())
    }

    /// Reads all waiting events. It only updates the tracker and never changes the session. With
    /// `try_only` it does nothing while another thread reads events or makes a session call.
    pub fn pump(&self, try_only: bool) {
        let _poll = if try_only {
            match self.poll_lock.try_lock() {
                Ok(guard) => guard,
                Err(_) => return,
            }
        } else {
            self.poll_lock.lock().unwrap()
        };
        while !self.is_closing() {
            let mut event = sys::EventDataBuffer {
                ty: sys::EventDataBuffer::TYPE,
                next: ptr::null(),
                varying: [0; 4000],
            };
            let result = unsafe { (self.xr.functions.poll_event)(self.xr.instance, &mut event) };
            if self.watch(check("xrPollEvent", result)).is_err()
                || result == sys::Result::EVENT_UNAVAILABLE
            {
                return;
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
                sys::StructureType::EVENT_DATA_INSTANCE_LOSS_PENDING => {
                    log::write(LOG_INFO, "the OpenXR runtime goes away");
                    self.lose();
                }
                _ => {}
            }
        }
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

    /// Where `space` is at `seconds`, seen from the current tracking origin. No flags when the
    /// runtime cannot tell.
    pub fn locate(&self, link: &Link, space: sys::Space, seconds: f64) -> Location {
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
        let result = self.xr.to_xr_time(seconds).and_then(|time| {
            check("xrLocateSpace", unsafe {
                (self.xr.functions.locate_space)(space, self.base_space(link), time, &mut location)
            })
        });
        if self.watch(result).is_err() {
            return Location {
                time: seconds,
                ..Default::default()
            };
        }
        Location {
            flags: location.location_flags.into_raw(),
            pose: pose_from_xr(location.pose),
            velocity_flags: velocity.velocity_flags.into_raw(),
            linear_velocity: vector_from_xr(velocity.linear_velocity),
            angular_velocity: vector_from_xr(velocity.angular_velocity),
            time: seconds,
        }
    }

    /// The space of the current tracking origin.
    pub fn base_space(&self, link: &Link) -> sys::Space {
        if self.origin.load(Ordering::Relaxed) == abi::TRACKING_ORIGIN_FLOOR_LEVEL {
            link.floor_space
        } else {
            link.eye_level_space
        }
    }

    /// The poses of the eyes in the head, live because the player can change the eye distance.
    pub fn eye_poses(&self) -> [Posef; 2] {
        self.with_link(|link| {
            if !self.tracker().running() {
                return None;
            }
            let views = self
                .xr
                .to_xr_time(now())
                .and_then(|time| self.xr.locate_views(link.session, link.view_space, time));
            self.watch(views).ok()?.poses
        })
        .ok()
        .flatten()
        .unwrap_or(self.info.eye_poses)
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
