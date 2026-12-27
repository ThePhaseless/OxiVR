//! How the pictures of a game that does not use Direct3D 11 reach our device: through shared
//! textures, with the game's queue and our context taking turns on one fence, or through memory.
#![cfg(windows)]

use ash::vk::{self, Handle};
use oxivr_core::abi::*;
use oxivr_core::graphics::{Content, GameApi, Identity, SharePlan};
use oxivr_core::textures::TexturePlan;
use windows::Win32::Foundation::{GENERIC_ALL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_FENCE_FLAG_SHARED, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Device5, ID3D11DeviceContext4,
    ID3D11Fence, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIResource1,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{IUnknown, Interface, Owned};

use crate::d3d11::{Buffers, Mirror, create};
use crate::guard::{OvrError, Result, log_once};
use crate::session::Session;
use crate::{d3d12, opengl, vulkan};

/// The graphics object that a game brings with its textures.
pub enum GameDevice {
    D3D11(ID3D11Device),
    D3D12(ID3D12CommandQueue),
    /// The current context of the calling thread.
    OpenGl,
    Vulkan(vk::Device),
}

impl GameDevice {
    /// Asks for a D3D11 device, then for a D3D12 queue.
    pub fn from_com(object: &IUnknown) -> Result<Self> {
        if let Ok(device) = object.cast() {
            return Ok(Self::D3D11(device));
        }
        object.cast().map(Self::D3D12).map_err(|_| {
            OvrError::new(
                ERROR_INVALID_PARAMETER,
                "the device is neither a Direct3D 11 device nor a Direct3D 12 command queue",
            )
        })
    }

    pub fn identity(&self) -> Identity {
        // COM promises equal pointers only for `IUnknown`. The number stays valid for as long as
        // somebody has a reference to the object.
        fn address(object: windows::core::Result<IUnknown>) -> usize {
            object.map_or(0, |object| object.as_raw().addr())
        }
        match self {
            Self::D3D11(device) => Identity::D3D11(address(device.cast())),
            Self::D3D12(queue) => Identity::D3D12(address(queue.cast())),
            Self::OpenGl => Identity::OpenGl,
            Self::Vulkan(device) => Identity::Vulkan(device.as_raw()),
        }
    }

    /// `None` for Direct3D 11, whose textures need no sharing.
    pub fn api(&self) -> Option<GameApi> {
        match self {
            Self::D3D11(_) => None,
            Self::D3D12(_) => Some(GameApi::D3D12),
            Self::OpenGl => Some(GameApi::OpenGl),
            Self::Vulkan(_) => Some(GameApi::Vulkan),
        }
    }
}

/// The handle of a shared texture or fence, closed when it is dropped.
pub struct SharedHandle(Owned<HANDLE>);

// SAFETY: a kernel handle is a number that any thread of the process may use and close.
unsafe impl Send for SharedHandle {}

impl SharedHandle {
    pub fn get(&self) -> HANDLE {
        *self.0
    }
}

// How pictures travel. The end-to-end tests and the README look for these three lines.

/// After an import that succeeded.
pub fn log_shared(api: GameApi) {
    log_once(
        LOG_INFO,
        format!("{} shares textures with Direct3D 11", api.name()),
    );
}

/// For one chain or mirror. `why` names the call, its error, the size and the DXGI format.
pub fn log_texture_in_memory(api: GameApi, why: &str) {
    log_once(
        LOG_INFO,
        format!(
            "{} cannot share a texture ({why}), so its picture goes through memory",
            api.name()
        ),
    );
}

/// The API cannot share at all. `why` names the call and its error.
pub fn log_all_in_memory(api: GameApi, why: &str) {
    log_once(
        LOG_INFO,
        format!(
            "{} cannot share textures ({why}), so every picture goes through memory",
            api.name()
        ),
    );
}

/// Our textures for a chain, one per face, or the one for a mirror, and their handles: one for
/// each, or none at all when the pictures go through memory.
pub fn shared_textures(
    device: &ID3D11Device,
    api: GameApi,
    faces: usize,
    size: Sizei,
    mips: u32,
    format: u32,
    content: Content,
) -> Result<(Vec<ID3D11Texture2D>, Vec<SharedHandle>)> {
    let bind_flags = match content {
        Content::Blocks => D3D11_BIND_SHADER_RESOURCE.0,
        // Some Vulkan drivers import only textures that can be a render target.
        _ => D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0,
    };
    let plain = D3D11_TEXTURE2D_DESC {
        Width: size.w as u32,
        Height: size.h as u32,
        MipLevels: mips,
        ArraySize: 1,
        Format: DXGI_FORMAT(format as i32),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags as u32,
        ..Default::default()
    };
    let mut refused = None;
    if content != Content::Blocks {
        let made: std::result::Result<Vec<_>, String> =
            (0..faces).map(|_| shared_texture(device, plain)).collect();
        match made {
            Ok(made) => return Ok(made.into_iter().unzip()),
            Err(error) => {
                let why = format!("{error}, {} x {}, DXGI format {format}", size.w, size.h);
                if api == GameApi::D3D12 {
                    return Err(OvrError::new(
                        ERROR_INITIALIZE,
                        format!("cannot share a texture with Direct3D 12: {why}"),
                    ));
                }
                refused = Some(why);
            }
        }
    }
    // Sharing of some formats and of mips is optional for a driver, ordinary textures are not.
    let textures = (0..faces)
        .map(|_| {
            create("CreateTexture2D for a picture", |out| unsafe {
                device.CreateTexture2D(&plain, None, out)
            })
        })
        .collect::<Result<_>>()?;
    if let Some(why) = refused {
        log_texture_in_memory(api, &why);
    }
    Ok((textures, Vec::new()))
}

/// The error is only a text, because the game does not see it when the picture has another way.
fn shared_texture(
    device: &ID3D11Device,
    plain: D3D11_TEXTURE2D_DESC,
) -> std::result::Result<(ID3D11Texture2D, SharedHandle), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
        ..plain
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .map_err(|error| format!("CreateTexture2D: {error}"))?;
    let texture = texture.ok_or("CreateTexture2D gave no texture")?;
    let access = DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE;
    let handle = texture
        .cast::<IDXGIResource1>()
        .and_then(|resource| unsafe { resource.CreateSharedHandle(None, access.0, None) })
        .map_err(|error| format!("CreateSharedHandle: {error}"))?;
    // SAFETY: the handle is new and nobody else closes it.
    let handle = SharedHandle(unsafe { Owned::new(handle) });
    Ok((texture, handle))
}

/// One turn of the game's queue on the shared fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The queue waits for this value before its work,
    pub wait: u64,
    /// and signals this one after it.
    pub signal: u64,
}

/// The shared fence and whose turn it is. Only the last value lives here.
///
/// An `Api` calls `next`, queues the wait, its work and the signal, and calls `taken` only after
/// that has succeeded. After an error the value has not moved, so the next try uses the same ones.
pub struct Turns {
    context: ID3D11DeviceContext4,
    fence: ID3D11Fence,
    handle: SharedHandle,
    value: u64,
    /// The game's API cannot use the fence, so our context must never wait for it.
    broken: bool,
}

impl Turns {
    /// Signals 1 on our context, so the first turn has something to wait for.
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let failed = |step: &str, error: windows::core::Error| {
            OvrError::new(ERROR_INITIALIZE, format!("shared fence, {step}: {error}"))
        };
        let context = unsafe { device.GetImmediateContext() }
            .and_then(|context| context.cast())
            .map_err(|error| failed("ID3D11DeviceContext4", error))?;
        let device: ID3D11Device5 = device
            .cast()
            .map_err(|error| failed("ID3D11Device5", error))?;
        let fence: ID3D11Fence = create("CreateFence", |out| {
            let out = out.unwrap_or(std::ptr::null_mut());
            unsafe { device.CreateFence(0, D3D11_FENCE_FLAG_SHARED, out) }
        })?;
        let handle = unsafe { fence.CreateSharedHandle(None, GENERIC_ALL.0, None) }
            .map_err(|error| failed("CreateSharedHandle", error))?;
        let mut turns = Self {
            context,
            fence,
            // SAFETY: the handle is new and nobody else closes it.
            handle: SharedHandle(unsafe { Owned::new(handle) }),
            value: 0,
            broken: false,
        };
        turns.ours()?;
        Ok(turns)
    }

    /// For the import. It stays ours.
    pub fn handle(&self) -> HANDLE {
        self.handle.get()
    }

    pub fn next(&self) -> Turn {
        Turn {
            wait: self.value,
            signal: self.value + 1,
        }
    }

    /// The game's queue has this turn, so our context waits for its end, on the GPU.
    pub fn taken(&mut self, turn: Turn) {
        if self.broken {
            return;
        }
        self.value = turn.signal;
        if let Err(error) = unsafe { self.context.Wait(&self.fence, self.value) } {
            log_once(LOG_ERROR, format!("ID3D11DeviceContext4::Wait: {error}"));
        }
    }

    /// Our context has finished its turn.
    pub fn ours(&mut self) -> Result<()> {
        if !self.broken {
            unsafe { self.context.Signal(&self.fence, self.value + 1) }.map_err(|error| {
                OvrError::new(
                    ERROR_SERVICE_ERROR,
                    format!("ID3D11DeviceContext4::Signal: {error}"),
                )
            })?;
            self.value += 1;
        }
        // The game's queue must not wait for commands that nobody has sent to the GPU.
        unsafe { self.context.Flush() };
        Ok(())
    }

    /// Whether the fence works in the game's API, which has queued an empty turn and flushed it.
    /// Without this check a driver that ignores the values would leave the headset black, because
    /// our context would wait for good. After `false` everything must go through memory.
    pub fn proven(&mut self, turn: Turn) -> bool {
        // Windows resets a GPU after about 2 s, so only a broken driver takes longer.
        const LIMIT_MS: u32 = 5000;
        let arrived = unsafe { CreateEventW(None, false, false, None) }.and_then(|event| {
            // SAFETY: the event is new and nobody else closes it.
            let event = unsafe { Owned::new(event) };
            unsafe { self.fence.SetEventOnCompletion(turn.signal, *event) }?;
            Ok(unsafe { WaitForSingleObject(*event, LIMIT_MS) } == WAIT_OBJECT_0)
        });
        // A lost device sets every fence to the highest value.
        let works =
            arrived.unwrap_or(false) && unsafe { self.fence.GetCompletedValue() } != u64::MAX;
        if works {
            self.value = turn.signal;
        } else {
            self.give_up();
        }
        works
    }

    /// Frees a queue that still waits and never touches the fence again.
    pub fn give_up(&mut self) {
        if self.broken {
            return;
        }
        self.broken = true;
        // Above every other value, but not the one that means a lost device.
        if let Err(error) = unsafe { self.context.Signal(&self.fence, u64::MAX - 1) } {
            log_once(LOG_ERROR, format!("ID3D11DeviceContext4::Signal: {error}"));
        }
        unsafe { self.context.Flush() };
    }
}

/// A picture that must come over from the game.
#[derive(Clone)]
pub struct Bring {
    /// The `id` of `Api::create_chain`
    pub chain: usize,
    /// Which texture of its ring
    pub index: usize,
    /// Our textures, one per face
    pub targets: Vec<ID3D11Texture2D>,
}

/// Rows of one face and mip on their way through memory. For BC formats a row is one of blocks.
pub struct Rows<'a> {
    pub face: usize,
    pub mip: u32,
    /// All rows of this mip.
    pub bytes: &'a [u8],
    /// Bytes from one row to the next
    pub pitch: u32,
}

/// What OxiVR does in the graphics API of a game that does not use Direct3D 11. Every call comes
/// from a call of the game and holds `submit_lock`. Dropping it waits for the GPU and releases
/// everything.
pub trait Api: Send {
    /// Makes the ring of game textures and takes our textures in. Without handles the pictures of
    /// this chain go through memory.
    fn create_chain(
        &mut self,
        id: usize,
        desc: &TextureSwapChainDesc,
        plan: &TexturePlan,
        share: &SharePlan,
        handles: Vec<SharedHandle>,
    ) -> Result<Buffers>;

    /// The formats are the DXGI ones of the game's texture. Without a handle the picture goes
    /// through memory.
    fn create_mirror(
        &mut self,
        id: usize,
        desc: &MirrorTextureDesc,
        texture_format: u32,
        view_format: u32,
        handle: Option<SharedHandle>,
    ) -> Result<Buffers>;

    /// Work that needs the queue of the game: proves the fence once and finishes the textures that
    /// were made before it. Does nothing while the game has set no queue.
    fn prepare(&mut self, _: &mut Turns) -> Result<()> {
        Ok(())
    }

    /// Copies pictures into our textures. Takes a turn when at least one of them is shared; gives
    /// the others to `memory`.
    fn bring(
        &mut self,
        pictures: &[Bring],
        turns: &mut Turns,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()>;

    /// The mirror goes through memory, so `show` needs the rows. Asked again for every frame.
    fn mirror_in_memory(&self) -> bool {
        false
    }

    /// Copies our picture into the mirror of the game.
    fn show(&mut self, mirror: usize, turns: &mut Turns, rows: Option<Rows>) -> Result<()>;

    /// Waits until the GPU has finished our work with the textures, then releases them.
    fn destroy(&mut self, id: usize);
}

/// The game's side and ours, for as long as the game has textures.
pub struct Share {
    pub api: Box<dyn Api>,
    context: ID3D11DeviceContext4,
    turns: Turns,
}

impl Share {
    /// `None` for a Direct3D 11 device, which needs nothing of this. `device` is our own.
    pub fn new(
        session: &Session,
        device: &ID3D11Device,
        game: &GameDevice,
    ) -> Result<Option<Self>> {
        let mut turns = Turns::new(device)?;
        let api = match game {
            GameDevice::D3D11(_) => return Ok(None),
            GameDevice::D3D12(queue) => d3d12::open(queue, session.luid, &turns)?,
            GameDevice::OpenGl => opengl::open(session.luid, &mut turns)?,
            GameDevice::Vulkan(device) => vulkan::open(*device, &session.vulkan, &turns)?,
        };
        Ok(Some(Self {
            api,
            context: turns.context.clone(),
            turns,
        }))
    }

    /// See `Api::prepare`.
    pub fn prepare(&mut self) -> Result<()> {
        self.api.prepare(&mut self.turns)
    }

    /// Fetches the pictures of the game before we draw.
    pub fn receive(&mut self, pictures: &[Bring]) -> Result<()> {
        self.prepare()?;
        if pictures.is_empty() {
            return Ok(());
        }
        let context = &self.context;
        let mut upload = |picture: &Bring, rows: Rows| {
            let target = &picture.targets[rows.face];
            let bytes = rows.bytes.as_ptr().cast();
            // SAFETY: `Rows` has all rows of the mip.
            unsafe { context.UpdateSubresource(target, rows.mip, None, bytes, rows.pitch, 0) };
        };
        self.api.bring(pictures, &mut self.turns, &mut upload)
    }

    /// Our drawing is done, so the game's queue may go on.
    pub fn composed(&mut self) -> Result<()> {
        self.turns.ours()
    }

    /// Hands our picture to the mirror texture of the game.
    pub fn show_mirror(&mut self, mirror: &Mirror) -> Result<()> {
        let Self {
            api,
            context,
            turns,
        } = self;
        let download = mirror.download.as_ref().filter(|_| api.mirror_in_memory());
        let Some(download) = download else {
            return api.show(mirror.handle, turns, None);
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            context.CopyResource(download, &mirror.texture);
            context.Map(download, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|error| {
            OvrError::new(ERROR_SERVICE_ERROR, format!("Map for a mirror: {error}"))
        })?;
        let length = mapped.RowPitch as usize * mirror.size.h as usize;
        let rows = Rows {
            face: 0,
            mip: 0,
            // SAFETY: Direct3D maps this many bytes until `Unmap`.
            bytes: unsafe { std::slice::from_raw_parts(mapped.pData.cast(), length) },
            pitch: mapped.RowPitch,
        };
        let result = api.show(mirror.handle, turns, Some(rows));
        unsafe { context.Unmap(download, 0) };
        result
    }
}

/// On the software adapter WARP, so they need no graphics card and no OpenXR.
#[cfg(test)]
mod tests {
    use oxivr_core::graphics::share_plan;
    use oxivr_core::textures::plan;
    use windows::Win32::Graphics::Direct3D11::ID3D11Device1;

    use super::*;
    use crate::d3d11::warp;
    use crate::guard::logged;

    #[test]
    fn two_devices_take_turns() {
        let mut turns = Turns::new(&warp(Default::default())).unwrap();

        let game = warp(Default::default());
        let context: ID3D11DeviceContext4 = unsafe { game.GetImmediateContext() }
            .unwrap()
            .cast()
            .unwrap();
        let mut fence: Option<ID3D11Fence> = None;
        unsafe {
            game.cast::<ID3D11Device5>()
                .unwrap()
                .OpenSharedFence(turns.handle(), &mut fence)
        }
        .unwrap();
        let fence = fence.unwrap();
        let play = |turn: Turn| unsafe {
            context.Wait(&fence, turn.wait).unwrap();
            context.Signal(&fence, turn.signal).unwrap();
            context.Flush();
        };

        let turn = turns.next();
        assert_eq!(turn, Turn { wait: 1, signal: 2 });
        play(turn);
        assert!(turns.proven(turn));
        for _ in 0..2 {
            // A turn that failed is asked for again with the same values.
            assert_eq!(turns.next(), turns.next());
            let turn = turns.next();
            play(turn);
            turns.taken(turn);
            turns.ours().unwrap();
        }
        assert_eq!(turns.next(), Turn { wait: 6, signal: 7 });
        // All of it has really happened on the GPU.
        play(turns.next());
        assert!(turns.proven(turns.next()));

        // From here on our context neither waits nor signals.
        turns.give_up();
        let turn = turns.next();
        turns.taken(turn);
        turns.ours().unwrap();
        assert_eq!(turns.next(), turn);
    }

    #[test]
    fn textures_that_can_be_shared() {
        let ours = warp(Default::default());
        let other: ID3D11Device1 = warp(Default::default()).cast().unwrap();
        let size = Sizei { w: 64, h: 32 };
        for api in [GameApi::D3D12, GameApi::OpenGl, GameApi::Vulkan] {
            for format in FORMAT_R8G8B8A8_UNORM..=FORMAT_R11G11B10_FLOAT {
                for (mips, faces) in [(1, 1), (3, 6)] {
                    let desc = TextureSwapChainDesc {
                        texture_type: TEXTURE_2D,
                        format,
                        array_size: 1,
                        width: size.w,
                        height: size.h,
                        mips,
                        samples: 1,
                        ..Default::default()
                    };
                    let share = share_plan(&desc, &plan(Some(&desc)).unwrap(), api);
                    let (textures, handles) = shared_textures(
                        &ours,
                        api,
                        faces,
                        size,
                        share.mips,
                        share.texture_format,
                        share.content,
                    )
                    .unwrap();
                    assert_eq!(textures.len(), faces);
                    if share.content == Content::Blocks {
                        assert!(handles.is_empty());
                        continue;
                    }
                    assert_eq!(handles.len(), faces, "{api:?} {share:?}");
                    let opened: ID3D11Texture2D =
                        unsafe { other.OpenSharedResource1(handles[0].get()) }.unwrap();
                    let mut opened_desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe { opened.GetDesc(&mut opened_desc) };
                    assert_eq!(opened_desc.Format.0 as u32, share.texture_format);
                    assert_eq!(opened_desc.MipLevels, share.mips);
                }
            }
            // Neither way works, so the game gets the error and the log must not promise a picture.
            let empty = Sizei { w: 0, h: 32 };
            let error = shared_textures(&ours, api, 1, empty, 1, 28, Content::Color)
                .err()
                .expect("an error");
            assert_eq!(error.code, ERROR_INITIALIZE);
        }
        assert_eq!(logged("goes through memory"), 0);
    }
}
