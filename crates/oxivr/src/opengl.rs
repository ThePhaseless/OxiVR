//! What OxiVR does in the current OpenGL context of a game.
//!
//! Nothing here is newer than OpenGL 4.2, except the extensions in [`Interop`] and the S3TC formats:
//! many games have an older context than their driver could give them.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ptr;

use oxivr_core::abi::*;
use oxivr_core::graphics::{
    Content, GameApi, SharePlan, block_bytes, gl_format, gl_target, gl_transfer,
};
use oxivr_core::textures::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8X8_UNORM,
    DXGI_FORMAT_B8G8R8X8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    TexturePlan,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{PCSTR, s, w};

use crate::d3d11::Buffers;
use crate::guard::{OvrError, Result, log_once};
use crate::shared::{
    Api, Bring, Rows, SharedHandle, Turn, Turns, log_all_in_memory, log_shared,
    log_texture_in_memory,
};
use crate::xr::Luid;

const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_2D_ARRAY: u32 = 0x8C1A;
const TEXTURE_2D_MULTISAMPLE: u32 = 0x9100;
const TEXTURE_2D_MULTISAMPLE_ARRAY: u32 = 0x9102;
const TEXTURE_CUBE_MAP: u32 = 0x8513;
const TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;
const TEXTURE_CUBE_MAP_ARRAY: u32 = 0x9009;

const READ_FRAMEBUFFER: u32 = 0x8CA8;
const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const READ_FRAMEBUFFER_BINDING: u32 = 0x8CAA;
const DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const DEPTH_ATTACHMENT: u32 = 0x8D00;
const DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const DEPTH_BUFFER_BIT: u32 = 0x0100;
const NEAREST: u32 = 0x2600;
const FRAMEBUFFER_SRGB: u32 = 0x8DB9;
const SCISSOR_TEST: u32 = 0x0C11;

const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const PIXEL_PACK_BUFFER_BINDING: u32 = 0x88ED;
const PIXEL_UNPACK_BUFFER_BINDING: u32 = 0x88EF;
const DYNAMIC_COPY: u32 = 0x88EA;
const UNPACK_ROW_LENGTH: u32 = 0x0CF2;
const RED: u32 = 0x1903;
const DEPTH_COMPONENT: u32 = 0x1902;
const FLOAT: u32 = 0x1406;

const MAJOR_VERSION: u32 = 0x821B;
const MINOR_VERSION: u32 = 0x821C;

const DEDICATED_MEMORY_OBJECT_EXT: u32 = 0x9581;
const HANDLE_TYPE_D3D11_IMAGE_EXT: u32 = 0x958B;
const HANDLE_TYPE_D3D12_FENCE_EXT: u32 = 0x9594;
const D3D12_FENCE_VALUE_EXT: u32 = 0x9595;
const LAYOUT_GENERAL_EXT: u32 = 0x958D;
const DEVICE_LUID_EXT: u32 = 0x9599;

/// Pixel store: name and the value that our copies need.
const PIXEL_STORE: [(u32, i32); 16] = [
    // PACK and UNPACK: SWAP_BYTES, LSB_FIRST
    (0x0D00, 0),
    (0x0D01, 0),
    (0x0CF0, 0),
    (0x0CF1, 0),
    // ROW_LENGTH, SKIP_ROWS, SKIP_PIXELS, ALIGNMENT
    (0x0D02, 0),
    (0x0D03, 0),
    (0x0D04, 0),
    (0x0D05, 1),
    (UNPACK_ROW_LENGTH, 0),
    (0x0CF3, 0),
    (0x0CF4, 0),
    (0x0CF5, 1),
    // SKIP_IMAGES, IMAGE_HEIGHT
    (0x806B, 0),
    (0x806C, 0),
    (0x806D, 0),
    (0x806E, 0),
];

/// COMPRESSED_BLOCK_WIDTH, _HEIGHT, _DEPTH and _SIZE of PACK and UNPACK. We need 0 in all of them.
/// Older contexts than 4.2 raise an error for these names.
const PIXEL_STORE_4_2: [u32; 8] = [
    0x912B, 0x912C, 0x912D, 0x912E, 0x9127, 0x9128, 0x9129, 0x912A,
];

/// Builds a table of OpenGL functions, with a method for each.
macro_rules! functions {
    ($(#[$doc:meta])* $table:ident {
        $($name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)?;)+
    }) => {
        $(#[$doc])*
        #[allow(non_snake_case)]
        struct $table {
            $($name: unsafe extern "system" fn($($type),*) $(-> $out)?,)+
        }

        #[allow(non_snake_case, clippy::too_many_arguments)]
        impl $table {
            /// The error is the name of a function that the driver does not have.
            fn load(find: impl Fn(PCSTR) -> *const c_void) -> std::result::Result<Self, &'static str> {
                Ok(Self {
                    $($name: {
                        let address = find(PCSTR(concat!(stringify!($name), "\0").as_ptr()));
                        if address.is_null() {
                            return Err(stringify!($name));
                        }
                        // SAFETY: OpenGL defines the type of the function with this name.
                        unsafe {
                            std::mem::transmute::<
                                *const c_void,
                                unsafe extern "system" fn($($type),*) $(-> $out)?,
                            >(address)
                        }
                    },)+
                })
            }

            $(unsafe fn $name(&self, $($arg: $type),*) $(-> $out)? {
                // SAFETY: the caller vouches for the arguments and for a current context.
                unsafe { (self.$name)($($arg),*) }
            })+
        }
    };
}

functions! {
    /// What every way needs.
    Functions {
        glGetError() -> u32;
        glGetIntegerv(name: u32, value: *mut i32);
        glEnable(name: u32);
        glDisable(name: u32);
        glIsEnabled(name: u32) -> u8;
        glEnablei(name: u32, index: u32);
        glDisablei(name: u32, index: u32);
        glIsEnabledi(name: u32, index: u32) -> u8;
        glPixelStorei(name: u32, value: i32);
        glFlush();
        glGenTextures(count: i32, textures: *mut u32);
        glDeleteTextures(count: i32, textures: *const u32);
        glBindTexture(target: u32, texture: u32);
        glTexStorage2D(target: u32, levels: i32, format: u32, width: i32, height: i32);
        glTexStorage3D(target: u32, levels: i32, format: u32, width: i32, height: i32, depth: i32);
        glTexImage2DMultisample(target: u32, samples: i32, format: u32, width: i32, height: i32, fixed: u8);
        glTexImage3DMultisample(target: u32, samples: i32, format: u32, width: i32, height: i32, depth: i32, fixed: u8);
        glTexSubImage2D(target: u32, level: i32, x: i32, y: i32, width: i32, height: i32, format: u32, kind: u32, pixels: *const c_void);
        glGetTexImage(target: u32, level: i32, format: u32, kind: u32, pixels: *mut c_void);
        glGetCompressedTexImage(target: u32, level: i32, pixels: *mut c_void);
        glGenBuffers(count: i32, buffers: *mut u32);
        glDeleteBuffers(count: i32, buffers: *const u32);
        glBindBuffer(target: u32, buffer: u32);
        glBufferData(target: u32, size: isize, data: *const c_void, usage: u32);
        glGenFramebuffers(count: i32, framebuffers: *mut u32);
        glDeleteFramebuffers(count: i32, framebuffers: *const u32);
        glBindFramebuffer(target: u32, framebuffer: u32);
        glFramebufferTexture2D(target: u32, attachment: u32, face: u32, texture: u32, level: i32);
        glFramebufferTextureLayer(target: u32, attachment: u32, texture: u32, level: i32, layer: i32);
        glReadBuffer(buffer: u32);
        glDrawBuffer(buffer: u32);
        glBlitFramebuffer(x0: i32, y0: i32, x1: i32, y1: i32, to_x0: i32, to_y0: i32, to_x1: i32, to_y1: i32, mask: u32, filter: u32);
    }
}

functions! {
    /// `GL_EXT_memory_object`, `GL_EXT_semaphore` and their `_win32` parts.
    Interop {
        glGetUnsignedBytevEXT(name: u32, value: *mut u8);
        glCreateMemoryObjectsEXT(count: i32, memories: *mut u32);
        glDeleteMemoryObjectsEXT(count: i32, memories: *const u32);
        glMemoryObjectParameterivEXT(memory: u32, name: u32, value: *const i32);
        glImportMemoryWin32HandleEXT(memory: u32, size: u64, kind: u32, handle: HANDLE);
        glTexStorageMem2DEXT(target: u32, levels: i32, format: u32, width: i32, height: i32, memory: u32, offset: u64);
        glGenSemaphoresEXT(count: i32, semaphores: *mut u32);
        glDeleteSemaphoresEXT(count: i32, semaphores: *const u32);
        glImportSemaphoreWin32HandleEXT(semaphore: u32, kind: u32, handle: HANDLE);
        glSemaphoreParameterui64vEXT(semaphore: u32, name: u32, value: *const u64);
        glWaitSemaphoreEXT(semaphore: u32, buffer_count: u32, buffers: *const u32, texture_count: u32, textures: *const u32, layouts: *const u32);
        glSignalSemaphoreEXT(semaphore: u32, buffer_count: u32, buffers: *const u32, texture_count: u32, textures: *const u32, layouts: *const u32);
    }
}

// SAFETY of all blocks that call these methods: every public function of this file checks first that
// the calling thread has a current context, and every pointer goes to a living value of the size
// that OpenGL reads or writes there.

/// The error is a text about the failed call. Where it goes depends on what the call was for.
type Step<T> = std::result::Result<T, String>;

type CurrentContext = unsafe extern "system" fn() -> *mut c_void;

impl Functions {
    /// Takes all errors that wait, and gives the first one.
    fn error(&self) -> Option<u32> {
        // Limited, because some errors come back for good, as the one for a lost context.
        let mut errors = (0..32)
            .map(|_| unsafe { self.glGetError() })
            .take_while(|&error| error != 0);
        let first = errors.next();
        errors.for_each(drop);
        first
    }

    fn check(&self, call: &str) -> Step<()> {
        match self.error() {
            None => Ok(()),
            Some(error) => Err(format!("{call}: OpenGL error {error:#x}")),
        }
    }

    fn integer(&self, name: u32) -> i32 {
        let mut value = 0;
        unsafe { self.glGetIntegerv(name, &mut value) };
        value
    }

    /// Runs `work` with this texture bound, then binds the one of the game again.
    fn bound<T>(&self, target: u32, texture: u32, work: impl FnOnce() -> T) -> T {
        // GL_TEXTURE_BINDING_ and the target
        let before = self.integer(match target {
            TEXTURE_2D_ARRAY => 0x8C1D,
            TEXTURE_2D_MULTISAMPLE => 0x9104,
            TEXTURE_2D_MULTISAMPLE_ARRAY => 0x9105,
            TEXTURE_CUBE_MAP => 0x8514,
            TEXTURE_CUBE_MAP_ARRAY => 0x900A,
            _ => 0x8069,
        });
        unsafe { self.glBindTexture(target, texture) };
        let result = work();
        unsafe { self.glBindTexture(target, before as u32) };
        result
    }

    fn new_texture(&self) -> u32 {
        let mut texture = 0;
        unsafe { self.glGenTextures(1, &mut texture) };
        texture
    }

    /// Copies a whole level, and resolves it when it has more than one sample.
    fn blit(&self, from: Level, to: Level, size: Sizei, kind: Kind) {
        // Framebuffers belong to one context, and the next frame may come from another one.
        let mut framebuffers = [0; 2];
        unsafe { self.glGenFramebuffers(2, framebuffers.as_mut_ptr()) };
        let (attachment, buffer, mask) = match kind {
            Kind::Color => (COLOR_ATTACHMENT0, COLOR_ATTACHMENT0, COLOR_BUFFER_BIT),
            Kind::Depth => (DEPTH_ATTACHMENT, 0, DEPTH_BUFFER_BIT),
            Kind::DepthStencil => (DEPTH_STENCIL_ATTACHMENT, 0, DEPTH_BUFFER_BIT),
        };
        let sides = [(READ_FRAMEBUFFER, from), (DRAW_FRAMEBUFFER, to)];
        for (framebuffer, (target, level)) in framebuffers.into_iter().zip(sides) {
            unsafe { self.glBindFramebuffer(target, framebuffer) };
            self.attach(target, attachment, level);
        }
        let Sizei { w, h } = size;
        unsafe {
            // Before OpenGL 4.1 a framebuffer that names a missing colour texture is incomplete.
            self.glReadBuffer(buffer);
            self.glDrawBuffer(buffer);
            self.glBlitFramebuffer(0, 0, w, h, 0, 0, w, h, mask, NEAREST);
            self.glDeleteFramebuffers(2, framebuffers.as_ptr());
        }
    }

    fn attach(&self, framebuffer: u32, attachment: u32, at: Level) {
        let (texture, level, layer) = (at.texture, at.level as i32, at.layer);
        match at.target {
            TEXTURE_2D_ARRAY | TEXTURE_2D_MULTISAMPLE_ARRAY | TEXTURE_CUBE_MAP_ARRAY => unsafe {
                self.glFramebufferTextureLayer(
                    framebuffer,
                    attachment,
                    texture,
                    level,
                    layer as i32,
                )
            },
            target => {
                let face = match target {
                    TEXTURE_CUBE_MAP => TEXTURE_CUBE_MAP_POSITIVE_X + layer,
                    target => target,
                };
                unsafe {
                    self.glFramebufferTexture2D(framebuffer, attachment, face, texture, level)
                }
            }
        }
    }
}

/// One level of one slice or face.
#[derive(Clone, Copy)]
struct Level {
    target: u32,
    texture: u32,
    level: u32,
    layer: u32,
}

impl Level {
    fn flat(texture: u32, level: u32) -> Self {
        Self {
            target: TEXTURE_2D,
            texture,
            level,
            layer: 0,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Color,
    Depth,
    DepthStencil,
}

/// The state of the game that our calls change, apart from texture bindings, see `bound`.
struct State {
    read_framebuffer: i32,
    draw_framebuffer: i32,
    srgb: bool,
    scissor: bool,
    /// The scissor test is a setting of each viewport. We change only the first, which a blit uses.
    viewports: bool,
    pack_buffer: i32,
    unpack_buffer: i32,
    pixel_store: Vec<(u32, i32)>,
}

impl State {
    /// Saves the state and sets the one that our copies need.
    fn replace(gl: &Functions) -> Self {
        gl.error();
        let version = (gl.integer(MAJOR_VERSION), gl.integer(MINOR_VERSION));
        let viewports = version >= (4, 1);
        let mut needed = PIXEL_STORE.to_vec();
        if version >= (4, 2) {
            needed.extend(PIXEL_STORE_4_2.map(|name| (name, 0)));
        }
        // SAFETY: see above.
        unsafe {
            let state = Self {
                read_framebuffer: gl.integer(READ_FRAMEBUFFER_BINDING),
                draw_framebuffer: gl.integer(DRAW_FRAMEBUFFER_BINDING),
                srgb: gl.glIsEnabled(FRAMEBUFFER_SRGB) != 0,
                scissor: if viewports {
                    gl.glIsEnabledi(SCISSOR_TEST, 0) != 0
                } else {
                    gl.glIsEnabled(SCISSOR_TEST) != 0
                },
                viewports,
                pack_buffer: gl.integer(PIXEL_PACK_BUFFER_BINDING),
                unpack_buffer: gl.integer(PIXEL_UNPACK_BUFFER_BINDING),
                pixel_store: needed
                    .iter()
                    .map(|&(name, _)| (name, gl.integer(name)))
                    .collect(),
            };
            gl.glEnable(FRAMEBUFFER_SRGB);
            if viewports {
                gl.glDisablei(SCISSOR_TEST, 0);
            } else {
                gl.glDisable(SCISSOR_TEST);
            }
            gl.glBindBuffer(PIXEL_PACK_BUFFER, 0);
            gl.glBindBuffer(PIXEL_UNPACK_BUFFER, 0);
            for (name, value) in needed {
                gl.glPixelStorei(name, value);
            }
            state
        }
    }

    fn restore(self, gl: &Functions) {
        // SAFETY: see above.
        unsafe {
            gl.glBindFramebuffer(READ_FRAMEBUFFER, self.read_framebuffer as u32);
            gl.glBindFramebuffer(DRAW_FRAMEBUFFER, self.draw_framebuffer as u32);
            if !self.srgb {
                gl.glDisable(FRAMEBUFFER_SRGB);
            }
            if self.scissor && self.viewports {
                gl.glEnablei(SCISSOR_TEST, 0);
            } else if self.scissor {
                gl.glEnable(SCISSOR_TEST);
            }
            gl.glBindBuffer(PIXEL_PACK_BUFFER, self.pack_buffer as u32);
            gl.glBindBuffer(PIXEL_UNPACK_BUFFER, self.unpack_buffer as u32);
            for (name, value) in self.pixel_store {
                gl.glPixelStorei(name, value);
            }
        }
        // The game must not find our errors.
        gl.error();
    }
}

/// One of our textures on the OpenGL side.
#[derive(Clone, Copy)]
struct Ours {
    texture: u32,
    /// The memory object of an imported texture. 0 for an ordinary one, whose picture goes through
    /// memory.
    memory: u32,
}

struct Chain {
    target: u32,
    size: Sizei,
    /// LibOVR format
    format: i32,
    /// OpenGL's number for it
    internal: u32,
    slices: u32,
    share: SharePlan,
    /// The ring that the game draws into.
    textures: Vec<u32>,
    /// One per face. Either all are imported or none. None at all for BC formats.
    ours: Vec<Ours>,
    /// Takes the depth values on their way from a depth texture to a colour one. 0 for other chains.
    buffer: u32,
    /// Takes slice 0 of a depth texture that is not plain 2D, resolved, because only a plain one
    /// can be read. 0 for other chains.
    single: u32,
}

impl Chain {
    fn is_imported(&self) -> bool {
        self.ours.iter().any(|ours| ours.memory != 0)
    }
}

struct Mirror {
    id: usize,
    size: Sizei,
    /// DXGI format of our texture
    view_format: u32,
    /// The one of the game
    texture: u32,
    /// `None` when the picture goes through memory.
    imported: Option<Ours>,
}

struct OpenGl {
    current_context: CurrentContext,
    gl: Functions,
    interop: Option<Interop>,
    /// The shared fence. 0 when it was not imported.
    semaphore: u32,
    /// The fence is proven.
    sharing: bool,
    chains: BTreeMap<usize, Chain>,
    mirror: Option<Mirror>,
}

/// `luid` is the adapter of the headset.
pub fn open(luid: Luid, turns: &mut Turns) -> Result<Box<dyn Api>> {
    // Only the library that the game has loaded is the right one, so nothing links or loads it.
    // SAFETY: the names are right, and the library stays for as long as the game has a context.
    let library = unsafe { GetModuleHandleW(w!("opengl32.dll")) }.map_err(|_| no_context())?;
    let exported = |name: PCSTR| {
        unsafe { GetProcAddress(library, name) }
            .map_or(ptr::null(), |function| function as *const c_void)
    };
    let current_context = exported(s!("wglGetCurrentContext"));
    let get = exported(s!("wglGetProcAddress"));
    if current_context.is_null() || get.is_null() {
        return Err(missing("wglGetProcAddress"));
    }
    // SAFETY: Windows defines the types of these two functions.
    let (current_context, get) = unsafe {
        (
            std::mem::transmute::<*const c_void, CurrentContext>(current_context),
            std::mem::transmute::<*const c_void, unsafe extern "system" fn(PCSTR) -> *const c_void>(
                get,
            ),
        )
    };
    // Functions of a driver exist only for a context.
    if unsafe { current_context() }.is_null() {
        return Err(no_context());
    }
    let find = |name: PCSTR| {
        let function = unsafe { get(name) };
        // Some drivers have other numbers than NULL for "missing".
        match function.addr() {
            0..=3 | usize::MAX => exported(name),
            _ => function,
        }
    };
    let gl = Functions::load(find).map_err(missing)?;
    let interop = Interop::load(find);
    let absent = interop.as_ref().err().copied();
    let mut api = OpenGl {
        current_context,
        gl,
        interop: interop.ok(),
        semaphore: 0,
        sharing: false,
        chains: BTreeMap::new(),
        mirror: None,
    };
    if api.luid().is_some_and(|its| its != luid) {
        return Err(OvrError::new(
            ERROR_MISMATCHED_ADAPTERS,
            "the OpenGL context is on another graphics card than the headset",
        ));
    }
    let proven = match absent {
        Some(name) => Err(format!("the driver has no {name}")),
        None => api.prove(turns),
    };
    match proven {
        Ok(()) => api.sharing = true,
        Err(why) => {
            turns.give_up();
            log_all_in_memory(GameApi::OpenGl, &why);
        }
    }
    Ok(Box::new(api))
}

fn no_context() -> OvrError {
    OvrError::new(
        ERROR_INITIALIZE,
        "no OpenGL context is current on this thread",
    )
}

fn missing(name: &str) -> OvrError {
    OvrError::new(
        ERROR_INITIALIZE,
        format!("the OpenGL context of the game has no function {name}"),
    )
}

fn not_made(why: String) -> OvrError {
    OvrError::new(ERROR_INITIALIZE, why)
}

fn not_copied(why: String) -> OvrError {
    OvrError::new(ERROR_SERVICE_ERROR, why)
}

/// The size of a level.
fn level_size(size: Sizei, level: u32) -> Sizei {
    Sizei {
        w: (size.w >> level).max(1),
        h: (size.h >> level).max(1),
    }
}

/// Bytes of a row of BC blocks, and of all rows of one slice.
fn block_rows(size: Sizei, format: i32) -> (u32, usize) {
    let pitch = (size.w as u32).div_ceil(4) * block_bytes(format);
    (pitch, pitch as usize * (size.h as usize).div_ceil(4))
}

impl OpenGl {
    fn need_context(&self) -> Result<()> {
        if self.has_context() {
            Ok(())
        } else {
            Err(no_context())
        }
    }

    fn has_context(&self) -> bool {
        // SAFETY: it can be called at any time.
        !unsafe { (self.current_context)() }.is_null()
    }

    /// The adapter of the context, or `None` when that is unknown. A driver can have the function
    /// and no answer: then it raises an error or leaves zeros. The proof of the fence and the
    /// imports decide what happens with such a driver.
    fn luid(&self) -> Option<Luid> {
        let interop = self.interop.as_ref()?;
        self.gl.error();
        let mut bytes = [0; 8];
        unsafe { interop.glGetUnsignedBytevEXT(DEVICE_LUID_EXT, bytes.as_mut_ptr()) };
        if self.gl.error().is_some() || bytes == [0; 8] {
            return None;
        }
        let number = u64::from_le_bytes(bytes);
        Some(Luid {
            LowPart: number as u32,
            HighPart: (number >> 32) as i32,
        })
    }

    /// Imports the shared fence and takes an empty turn, see `Turns::proven`.
    fn prove(&mut self, turns: &mut Turns) -> Step<()> {
        if let Some(interop) = &self.interop {
            unsafe {
                interop.glGenSemaphoresEXT(1, &mut self.semaphore);
                interop.glImportSemaphoreWin32HandleEXT(
                    self.semaphore,
                    HANDLE_TYPE_D3D12_FENCE_EXT,
                    turns.handle(),
                );
            }
            self.gl.check("glImportSemaphoreWin32HandleEXT")?;
        }
        let turn = turns.next();
        // The inner result is the one of the empty work.
        let _ = self.turn(turn, &[], || Ok(()))?;
        if turns.proven(turn) {
            Ok(())
        } else {
            Err("the signal of OpenGL does not arrive at the shared fence".into())
        }
    }

    /// Runs `work` as one turn of the game's side. `textures` are all shared textures that it touches:
    /// the driver hands over the memory of these and of no others.
    ///
    /// The outer error is one of the semaphore calls: the turn is lost, and so is sharing.
    /// The inner result is the one of `work`: the turn has happened in any case.
    fn turn(
        &self,
        turn: Turn,
        textures: &[u32],
        work: impl FnOnce() -> Result<()>,
    ) -> Step<Result<()>> {
        let (gl, semaphore) = (&self.gl, self.semaphore);
        let interop = self
            .interop
            .as_ref()
            .ok_or("the driver has no semaphores")?;
        let count = textures.len() as u32;
        // The only layout that fits a Direct3D 11 texture.
        let layouts = vec![LAYOUT_GENERAL_EXT; textures.len()];
        let (names, layouts) = (textures.as_ptr(), layouts.as_ptr());
        gl.error();
        unsafe {
            interop.glSemaphoreParameterui64vEXT(semaphore, D3D12_FENCE_VALUE_EXT, &turn.wait);
            interop.glWaitSemaphoreEXT(semaphore, 0, ptr::null(), count, names, layouts);
        }
        gl.check("glWaitSemaphoreEXT")?;
        let result = work();
        // Also after an error of `work`: the wait is queued already, and without the signal our
        // context would wait for good.
        gl.error();
        unsafe {
            interop.glSemaphoreParameterui64vEXT(semaphore, D3D12_FENCE_VALUE_EXT, &turn.signal);
            interop.glSignalSemaphoreEXT(semaphore, 0, ptr::null(), count, names, layouts);
        }
        let signalled = gl.check("glSignalSemaphoreEXT");
        // Not `glFinish`, which could block for good on a broken driver.
        unsafe { gl.glFlush() };
        signalled.map(|()| result)
    }

    /// The semaphore calls fail in a running session. From here on no imported texture exists, so
    /// everything that was made before goes through memory like new textures.
    fn stop_sharing(&mut self, turns: &mut Turns, why: &str) {
        turns.give_up();
        self.sharing = false;
        for chain in self.chains.values_mut().filter(|chain| chain.is_imported()) {
            delete_ours(&self.gl, self.interop.as_ref(), &chain.ours);
            // The error is in the log. The chain has no texture then, which `through_memory` sees.
            chain.ours = ordinary(&self.gl, chain.size, &chain.share).unwrap_or_default();
        }
        if let Some(imported) = self
            .mirror
            .as_mut()
            .and_then(|mirror| mirror.imported.take())
        {
            delete_ours(&self.gl, self.interop.as_ref(), &[imported]);
        }
        log_all_in_memory(GameApi::OpenGl, why);
    }

    /// Runs `work` in the state that our copies need, then brings back the one of the game.
    fn kept<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let state = State::replace(&self.gl);
        let result = work(self);
        state.restore(&self.gl);
        result
    }

    /// Takes our textures in, one per handle, or gives none and the reason.
    fn import(
        &self,
        handles: &[SharedHandle],
        size: Sizei,
        mips: u32,
        view_format: u32,
    ) -> Step<Vec<Ours>> {
        let interop = self.interop.as_ref().ok_or("the driver has no imports")?;
        let mut made = Vec::new();
        for handle in handles {
            let mut memory = 0;
            unsafe { interop.glCreateMemoryObjectsEXT(1, &mut memory) };
            let texture = self.gl.new_texture();
            made.push(Ours { texture, memory });
            if let Err(why) = self.import_into(
                interop,
                made[made.len() - 1],
                handle,
                size,
                mips,
                view_format,
            ) {
                delete_ours(&self.gl, Some(interop), &made);
                return Err(format!(
                    "{why}, {} x {}, DXGI format {view_format}",
                    size.w, size.h
                ));
            }
        }
        Ok(made)
    }

    fn import_into(
        &self,
        interop: &Interop,
        ours: Ours,
        handle: &SharedHandle,
        size: Sizei,
        mips: u32,
        view_format: u32,
    ) -> Step<()> {
        let gl = &self.gl;
        let (memory, yes) = (ours.memory, 1);
        unsafe {
            interop.glMemoryObjectParameterivEXT(memory, DEDICATED_MEMORY_OBJECT_EXT, &yes);
            gl.check("glMemoryObjectParameterivEXT")?;
            // The size is only for other kinds of handles.
            interop.glImportMemoryWin32HandleEXT(
                memory,
                0,
                HANDLE_TYPE_D3D11_IMAGE_EXT,
                handle.get(),
            );
            gl.check("glImportMemoryWin32HandleEXT")?;
            let (internal, ..) = gl_transfer(view_format);
            gl.bound(TEXTURE_2D, ours.texture, || {
                interop.glTexStorageMem2DEXT(
                    TEXTURE_2D,
                    mips as i32,
                    internal,
                    size.w,
                    size.h,
                    memory,
                    0,
                )
            });
        }
        gl.check("glTexStorageMem2DEXT")
    }

    /// Makes everything of a chain. After an error the caller deletes what `chain` has by then.
    fn fill(
        &self,
        chain: &mut Chain,
        desc: &TextureSwapChainDesc,
        length: usize,
        handles: &[SharedHandle],
    ) -> Result<()> {
        let gl = &self.gl;
        let Chain {
            target,
            size: Sizei { w, h },
            internal,
            share,
            ..
        } = *chain;
        let (levels, slices) = (share.game_mips as i32, desc.array_size);
        for _ in 0..length {
            let texture = gl.new_texture();
            chain.textures.push(texture);
            gl.bound(target, texture, || unsafe {
                match target {
                    // They have one level. With fixed places of the samples, as in Direct3D.
                    TEXTURE_2D_MULTISAMPLE => {
                        gl.glTexImage2DMultisample(target, desc.samples, internal, w, h, 1)
                    }
                    TEXTURE_2D_MULTISAMPLE_ARRAY => {
                        gl.glTexImage3DMultisample(target, desc.samples, internal, w, h, slices, 1)
                    }
                    TEXTURE_2D_ARRAY | TEXTURE_CUBE_MAP_ARRAY => {
                        gl.glTexStorage3D(target, levels, internal, w, h, slices)
                    }
                    _ => gl.glTexStorage2D(target, levels, internal, w, h),
                }
            });
        }
        gl.check(&format!("OpenGL textures for {desc:?}"))
            .map_err(not_made)?;

        // Everything that a copy needs is made here, so nothing of it can fail in a frame.
        if share.content == Content::Depth && share.faces != 0 {
            unsafe {
                gl.glGenBuffers(1, &mut chain.buffer);
                gl.glBindBuffer(PIXEL_PACK_BUFFER, chain.buffer);
                let bytes = w as isize * h as isize * 4;
                gl.glBufferData(PIXEL_PACK_BUFFER, bytes, ptr::null(), DYNAMIC_COPY);
                gl.glBindBuffer(PIXEL_PACK_BUFFER, 0);
            }
            if target != TEXTURE_2D {
                chain.single = gl.new_texture();
                gl.bound(TEXTURE_2D, chain.single, || unsafe {
                    gl.glTexStorage2D(TEXTURE_2D, 1, internal, w, h)
                });
            }
            gl.check("OpenGL objects for a copy of depth")
                .map_err(not_made)?;
        }

        if share.content == Content::Blocks || share.faces == 0 {
            return Ok(());
        }
        if self.sharing && !handles.is_empty() {
            match self.import(handles, chain.size, share.mips, share.view_format) {
                Ok(ours) => {
                    chain.ours = ours;
                    log_shared(GameApi::OpenGl);
                    return Ok(());
                }
                Err(why) => log_texture_in_memory(GameApi::OpenGl, &why),
            }
        }
        chain.ours = ordinary(gl, chain.size, &share)?;
        Ok(())
    }

    /// Copies one picture of the game into our textures. BC formats do not come here.
    fn copy(&self, chain: &Chain, index: usize) -> Result<()> {
        let gl = &self.gl;
        let texture = chain.textures[index];
        if chain.share.content == Content::Depth {
            self.copy_depth(chain, texture);
        } else {
            for (layer, ours) in (0..).zip(&chain.ours) {
                for level in 0..chain.share.mips {
                    let from = Level {
                        target: chain.target,
                        texture,
                        level,
                        layer,
                    };
                    let size = level_size(chain.size, level);
                    gl.blit(from, Level::flat(ours.texture, level), size, Kind::Color);
                }
            }
        }
        gl.check("copy of a picture in OpenGL").map_err(not_copied)
    }

    /// OpenGL copies depth only into depth, so it goes over a buffer on the GPU as plain numbers.
    fn copy_depth(&self, chain: &Chain, texture: u32) {
        let gl = &self.gl;
        let size = chain.size;
        let mut source = texture;
        if chain.single != 0 {
            let from = Level {
                target: chain.target,
                texture,
                level: 0,
                layer: 0,
            };
            let kind = match chain.format {
                FORMAT_D24_UNORM_S8_UINT | FORMAT_D32_FLOAT_S8X24_UINT => Kind::DepthStencil,
                _ => Kind::Depth,
            };
            gl.blit(from, Level::flat(chain.single, 0), size, kind);
            source = chain.single;
        }
        // The NULL pointers are offset 0 in the buffer.
        unsafe {
            gl.glBindBuffer(PIXEL_PACK_BUFFER, chain.buffer);
            gl.bound(TEXTURE_2D, source, || {
                gl.glGetTexImage(TEXTURE_2D, 0, DEPTH_COMPONENT, FLOAT, ptr::null_mut())
            });
            gl.glBindBuffer(PIXEL_PACK_BUFFER, 0);
            gl.glBindBuffer(PIXEL_UNPACK_BUFFER, chain.buffer);
            for ours in &chain.ours {
                gl.bound(TEXTURE_2D, ours.texture, || {
                    gl.glTexSubImage2D(TEXTURE_2D, 0, 0, 0, size.w, size.h, RED, FLOAT, ptr::null())
                });
            }
            gl.glBindBuffer(PIXEL_UNPACK_BUFFER, 0);
        }
    }

    /// Copies one picture into our ordinary textures and hands over their rows.
    fn through_memory(
        &self,
        chain: &Chain,
        picture: &Bring,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()> {
        if chain.share.content == Content::Blocks {
            return self.blocks(chain, picture, memory);
        }
        if chain.ours.len() != chain.share.faces {
            return Err(not_copied("a chain has lost its OpenGL textures".into()));
        }
        self.copy(chain, picture.index)?;
        let gl = &self.gl;
        let (_, format, kind, texel) = gl_transfer(chain.share.view_format);
        for (face, ours) in chain.ours.iter().enumerate() {
            for mip in 0..chain.share.mips {
                let size = level_size(chain.size, mip);
                let pitch = size.w as u32 * texel;
                let mut bytes = vec![0u8; pitch as usize * size.h as usize];
                gl.bound(TEXTURE_2D, ours.texture, || unsafe {
                    let to = bytes.as_mut_ptr().cast();
                    gl.glGetTexImage(TEXTURE_2D, mip as i32, format, kind, to)
                });
                gl.check("glGetTexImage").map_err(not_copied)?;
                let bytes = &bytes;
                memory(
                    picture,
                    Rows {
                        face,
                        mip,
                        bytes,
                        pitch,
                    },
                );
            }
        }
        Ok(())
    }

    /// Reads a BC picture straight from the texture of the game.
    fn blocks(
        &self,
        chain: &Chain,
        picture: &Bring,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()> {
        let gl = &self.gl;
        let texture = chain.textures[picture.index];
        let one_face = chain.target == TEXTURE_CUBE_MAP;
        for mip in 0..chain.share.mips {
            let (pitch, length) = block_rows(level_size(chain.size, mip), chain.format);
            // OpenGL gives all slices of an array at once, but a plain cube face by face.
            let slices = if one_face { 1 } else { chain.slices as usize };
            let mut bytes = vec![0u8; length * slices];
            for face in 0..chain.share.faces {
                if one_face || face == 0 {
                    let from = if one_face {
                        TEXTURE_CUBE_MAP_POSITIVE_X + face as u32
                    } else {
                        chain.target
                    };
                    gl.bound(chain.target, texture, || unsafe {
                        gl.glGetCompressedTexImage(from, mip as i32, bytes.as_mut_ptr().cast())
                    });
                    gl.check("glGetCompressedTexImage").map_err(not_copied)?;
                }
                let start = if one_face { 0 } else { face * length };
                memory(
                    picture,
                    Rows {
                        face,
                        mip,
                        bytes: &bytes[start..start + length],
                        pitch,
                    },
                );
            }
        }
        Ok(())
    }

    /// The driver keeps what the GPU still uses until it has finished, so nothing waits here.
    fn delete_chain(&self, chain: &Chain) {
        let gl = &self.gl;
        delete_ours(gl, self.interop.as_ref(), &chain.ours);
        unsafe {
            gl.glDeleteTextures(chain.textures.len() as i32, chain.textures.as_ptr());
            // OpenGL ignores the name 0.
            gl.glDeleteTextures(1, &chain.single);
            gl.glDeleteBuffers(1, &chain.buffer);
        }
    }

    fn delete_mirror(&self, mirror: &Mirror) {
        delete_ours(&self.gl, self.interop.as_ref(), mirror.imported.as_slice());
        unsafe { self.gl.glDeleteTextures(1, &mirror.texture) };
    }

    /// Whether the names can be deleted. Without a context they end with the one of the game.
    fn can_delete(&self) -> bool {
        let can = self.has_context();
        if !can {
            log_once(
                LOG_INFO,
                "no OpenGL context is current while textures are destroyed, so their names stay \
                 in the context of the game"
                    .into(),
            );
        }
        can
    }
}

/// Textures like our shared ones, but only on the OpenGL side. Their pictures go on through memory.
fn ordinary(gl: &Functions, size: Sizei, share: &SharePlan) -> Result<Vec<Ours>> {
    let (internal, ..) = gl_transfer(share.view_format);
    let made: Vec<Ours> = (0..share.faces)
        .map(|_| {
            let texture = gl.new_texture();
            gl.bound(TEXTURE_2D, texture, || unsafe {
                gl.glTexStorage2D(TEXTURE_2D, share.mips as i32, internal, size.w, size.h)
            });
            Ours { texture, memory: 0 }
        })
        .collect();
    if let Err(why) = gl.check("glTexStorage2D for a picture") {
        delete_ours(gl, None, &made);
        return Err(not_made(why));
    }
    Ok(made)
}

fn delete_ours(gl: &Functions, interop: Option<&Interop>, ours: &[Ours]) {
    for ours in ours {
        unsafe {
            gl.glDeleteTextures(1, &ours.texture);
            if let Some(interop) = interop.filter(|_| ours.memory != 0) {
                interop.glDeleteMemoryObjectsEXT(1, &ours.memory);
            }
        }
    }
}

impl Api for OpenGl {
    fn create_chain(
        &mut self,
        id: usize,
        desc: &TextureSwapChainDesc,
        plan: &TexturePlan,
        share: &SharePlan,
        handles: Vec<SharedHandle>,
    ) -> Result<Buffers> {
        self.need_context()?;
        let mut chain = Chain {
            target: gl_target(desc),
            size: Sizei {
                w: desc.width,
                h: desc.height,
            },
            format: desc.format,
            internal: internal_format(desc.format)?,
            slices: desc.array_size as u32,
            share: *share,
            textures: Vec::new(),
            ours: Vec::new(),
            buffer: 0,
            single: 0,
        };
        self.kept(|this| {
            let filled = this.fill(&mut chain, desc, plan.length, &handles);
            if filled.is_err() {
                this.delete_chain(&chain);
            }
            // Another context of the share group may use the textures next; it sees them only when
            // these commands have left this one.
            unsafe { this.gl.glFlush() };
            filled
        })?;
        let names = chain.textures.clone();
        self.chains.insert(id, chain);
        Ok(Buffers::OpenGl(names))
    }

    fn create_mirror(
        &mut self,
        id: usize,
        desc: &MirrorTextureDesc,
        _texture_format: u32,
        view_format: u32,
        handle: Option<SharedHandle>,
    ) -> Result<Buffers> {
        self.need_context()?;
        let internal = internal_format(desc.format)?;
        let size = Sizei {
            w: desc.width,
            h: desc.height,
        };
        // As in `d3d11::Mirror`: OpenGL has no internal format with the order BGR.
        let view_format = match view_format {
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8X8_UNORM => DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8X8_UNORM_SRGB => {
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            }
            format => format,
        };
        let mirror = self.kept(|this| {
            let gl = &this.gl;
            let mut mirror = Mirror {
                id,
                size,
                view_format,
                texture: gl.new_texture(),
                imported: None,
            };
            gl.bound(TEXTURE_2D, mirror.texture, || unsafe {
                gl.glTexStorage2D(TEXTURE_2D, 1, internal, size.w, size.h)
            });
            let made = gl.check(&format!("OpenGL texture for {desc:?}"));
            if made.is_err() {
                this.delete_mirror(&mirror);
            } else if this.sharing
                && let Some(handle) = handle
            {
                match this.import(&[handle], size, 1, view_format) {
                    Ok(ours) => {
                        mirror.imported = ours.first().copied();
                        log_shared(GameApi::OpenGl);
                    }
                    Err(why) => log_texture_in_memory(GameApi::OpenGl, &why),
                }
            }
            // Another context of the share group may use the texture next; it sees it only when
            // these commands have left this one.
            unsafe { gl.glFlush() };
            made.map(|()| mirror).map_err(not_made)
        })?;
        let name = mirror.texture;
        self.mirror = Some(mirror);
        Ok(Buffers::OpenGl(vec![name]))
    }

    fn bring(
        &mut self,
        pictures: &[Bring],
        turns: &mut Turns,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()> {
        self.need_context()?;
        self.kept(|this| {
            let shared: Vec<(&Chain, usize)> = pictures
                .iter()
                .filter_map(|picture| Some((this.chains.get(&picture.chain)?, picture.index)))
                .filter(|(chain, _)| chain.is_imported())
                .collect();
            if !shared.is_empty() {
                let textures: Vec<u32> = shared
                    .iter()
                    .flat_map(|(chain, _)| chain.ours.iter().map(|ours| ours.texture))
                    .collect();
                let turn = turns.next();
                let copies = || {
                    shared
                        .iter()
                        .try_for_each(|&(chain, index)| this.copy(chain, index))
                };
                match this.turn(turn, &textures, copies) {
                    Ok(copied) => {
                        turns.taken(turn);
                        copied?;
                    }
                    // No chain is imported after this, so the loop below takes all pictures.
                    Err(why) => this.stop_sharing(turns, &why),
                }
            }
            // After the turn, so our side never waits for the CPU.
            let mut waiting = false;
            for picture in pictures {
                if let Some(chain) = this.chains.get(&picture.chain)
                    && !chain.is_imported()
                {
                    waiting = true;
                    this.through_memory(chain, picture, memory)?;
                }
            }
            if waiting {
                unsafe { this.gl.glFlush() };
            }
            Ok(())
        })
    }

    fn mirror_in_memory(&self) -> bool {
        self.mirror
            .as_ref()
            .is_some_and(|mirror| mirror.imported.is_none())
    }

    fn show(&mut self, mirror: usize, turns: &mut Turns, rows: Option<Rows>) -> Result<()> {
        self.need_context()?;
        self.kept(|this| {
            let gl = &this.gl;
            let Some(mirror) = this.mirror.as_ref().filter(|its| its.id == mirror) else {
                return Ok(());
            };
            let Some(imported) = mirror.imported else {
                let rows = rows.ok_or_else(|| not_copied("a mirror picture has no rows".into()))?;
                upload(gl, mirror, &rows);
                unsafe { gl.glFlush() };
                return gl.check("glTexSubImage2D for a mirror").map_err(not_copied);
            };
            let turn = turns.next();
            let copied = this.turn(turn, &[imported.texture], || {
                let from = Level::flat(imported.texture, 0);
                let to = Level::flat(mirror.texture, 0);
                gl.blit(from, to, mirror.size, Kind::Color);
                gl.check("copy of the mirror in OpenGL").map_err(not_copied)
            });
            match copied {
                Ok(copied) => {
                    turns.taken(turn);
                    copied
                }
                Err(why) => {
                    this.stop_sharing(turns, &why);
                    Err(not_copied(why))
                }
            }
        })
    }

    fn destroy(&mut self, id: usize) {
        let chain = self.chains.remove(&id);
        let mirror = self.mirror.take_if(|mirror| mirror.id == id);
        if (chain.is_none() && mirror.is_none()) || !self.can_delete() {
            return;
        }
        if let Some(chain) = &chain {
            self.delete_chain(chain);
        }
        if let Some(mirror) = &mirror {
            self.delete_mirror(mirror);
        }
    }
}

impl Drop for OpenGl {
    fn drop(&mut self) {
        if !self.can_delete() {
            return;
        }
        for chain in self.chains.values() {
            self.delete_chain(chain);
        }
        if let Some(mirror) = &self.mirror {
            self.delete_mirror(mirror);
        }
        if let Some(interop) = &self.interop
            && self.semaphore != 0
        {
            unsafe { interop.glDeleteSemaphoresEXT(1, &self.semaphore) };
        }
    }
}

fn internal_format(format: i32) -> Result<u32> {
    gl_format(format)
        .ok_or_else(|| not_made(format!("OpenGL has nothing for the LibOVR format {format}")))
}

/// The rows of Direct3D may be longer than the picture.
fn upload(gl: &Functions, mirror: &Mirror, rows: &Rows) {
    let (_, format, kind, texel) = gl_transfer(mirror.view_format);
    let Sizei { w, h } = mirror.size;
    unsafe { gl.glPixelStorei(UNPACK_ROW_LENGTH, (rows.pitch / texel) as i32) };
    gl.bound(TEXTURE_2D, mirror.texture, || unsafe {
        let from = rows.bytes.as_ptr().cast();
        gl.glTexSubImage2D(TEXTURE_2D, 0, 0, 0, w, h, format, kind, from)
    });
}

/// The way of the pictures needs a driver, so the end-to-end tests check it.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::d3d11::warp;

    #[test]
    fn needs_a_context() {
        let mut turns = Turns::new(&warp(Default::default())).unwrap();
        let error = open(Luid::default(), &mut turns).err().expect("an error");
        assert_eq!(error.code, ERROR_INITIALIZE);
        assert_eq!(error.text, "no OpenGL context is current on this thread");
    }

    #[test]
    fn sizes_of_blocks() {
        let size = Sizei { w: 10, h: 5 };
        assert_eq!(block_rows(size, FORMAT_BC1_UNORM), (24, 48));
        assert_eq!(block_rows(size, FORMAT_BC7_UNORM), (48, 96));
        let last = level_size(size, 3);
        assert_eq!((last.w, last.h), (1, 1));
        assert_eq!(block_rows(last, FORMAT_BC7_UNORM), (16, 16));
    }
}
