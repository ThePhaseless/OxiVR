//! The game in OpenGL.
//!
//! Nothing newer than OpenGL 4.2 is called or queried: games and the CI driver have such contexts.
//! Between two calls the state of the context is OpenGL's default, except in the check that proves
//! that OxiVR keeps it.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null;
use std::sync::{OnceLock, mpsc};

use oxivr_core::abi::*;
use oxivr_core::graphics::{block_bytes, gl_desc, gl_format, gl_target, mip_count};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, LUID, PROC, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, HDC};
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL,
    PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR, SetPixelFormat,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_OWNDC, CreateWindowExW, DefWindowProcW, RegisterClassW, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, PCSTR, w};

use crate::checks::{Check, Outcome, start_picture};
use crate::d3d11::at;
use crate::geometry::{Vertex, turned};
use crate::graphics::{self, GREEN, Picture, RED, Shape, Texture, own, windows_luid};
use crate::libovr::{Api, Chain, Game, Layer, color, plain};
use crate::math;
use crate::report::Report;

pub const CHECKS: &[(&str, Check)] = &[
    ("OpenGL descriptions", descriptions),
    ("OpenGL without a context", without_a_context),
    ("OpenGL state", state),
    ("OpenGL without bind flags", without_bind_flags),
    ("OpenGL threads", threads),
    ("OpenGL names", names),
];

const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_2D_ARRAY: u32 = 0x8C1A;
const TEXTURE_2D_MULTISAMPLE: u32 = 0x9100;
const TEXTURE_2D_MULTISAMPLE_ARRAY: u32 = 0x9102;
const TEXTURE_CUBE_MAP: u32 = 0x8513;
const TEXTURE_CUBE_MAP_ARRAY: u32 = 0x9009;
/// The first face of a cube; the others follow in the order of Direct3D.
const TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;
/// Every target of a chain and the name of its binding.
const BINDINGS: [(u32, u32); 6] = [
    (TEXTURE_2D, 0x8069),
    (TEXTURE_2D_ARRAY, 0x8C1D),
    (TEXTURE_2D_MULTISAMPLE, 0x9104),
    (TEXTURE_2D_MULTISAMPLE_ARRAY, 0x9105),
    (TEXTURE_CUBE_MAP, 0x8514),
    (TEXTURE_CUBE_MAP_ARRAY, 0x900A),
];
const FRAMEBUFFER: u32 = 0x8D40;
const READ_FRAMEBUFFER: u32 = 0x8CA8;
const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_SRGB: u32 = 0x8DB9;
const SCISSOR_TEST: u32 = 0x0C11;
const DEPTH_TEST: u32 = 0x0B71;
const COLOR: u32 = 0x1800;
const DEPTH: u32 = 0x1801;
const RGBA: u32 = 0x1908;
const UNSIGNED_BYTE: u32 = 0x1401;
const FLOAT: u32 = 0x1406;
const ARRAY_BUFFER: u32 = 0x8892;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const STREAM_DRAW: u32 = 0x88E0;
const UNPACK_ROW_LENGTH: u32 = 0x0CF2;

/// A table of functions that are looked up at run time, so that only a run in OpenGL loads it.
macro_rules! functions {
    ($table:ident { $($field:ident: fn($($argument:ty),*) $(-> $result:ty)? = $name:literal,)+ }) => {
        struct $table {
            $($field: unsafe extern "system" fn($($argument),*) $(-> $result)?,)+
        }

        impl $table {
            fn load(get: impl Fn(PCSTR) -> PROC) -> Result<Self, String> {
                Ok(Self {
                    $($field: {
                        let address = get(PCSTR(concat!($name, "\0").as_ptr()))
                            .ok_or(concat!("OpenGL has no ", $name))?;
                        // SAFETY: the type next to the name in the lists below belongs to it.
                        unsafe {
                            std::mem::transmute::<
                                unsafe extern "system" fn() -> isize,
                                unsafe extern "system" fn($($argument),*) $(-> $result)?,
                            >(address)
                        }
                    },)+
                })
            }
        }
    };
}

functions! { Wgl {
    get_proc_address: fn(PCSTR) -> PROC = "wglGetProcAddress",
    create_context: fn(HDC) -> HGLRC = "wglCreateContext",
    delete_context: fn(HGLRC) -> BOOL = "wglDeleteContext",
    make_current: fn(HDC, HGLRC) -> BOOL = "wglMakeCurrent",
} }

functions! { WglArb {
    create_context: fn(HDC, HGLRC, *const i32) -> HGLRC = "wglCreateContextAttribsARB",
} }

functions! { Gl {
    get_error: fn() -> u32 = "glGetError",
    get_string: fn(u32) -> *const c_char = "glGetString",
    get_integer: fn(u32, *mut i32) = "glGetIntegerv",
    is_enabled: fn(u32) -> u8 = "glIsEnabled",
    is_enabled_at: fn(u32, u32) -> u8 = "glIsEnabledi",
    enable: fn(u32) = "glEnable",
    disable: fn(u32) = "glDisable",
    pixel_store: fn(u32, i32) = "glPixelStorei",
    active_texture: fn(u32) = "glActiveTexture",
    gen_textures: fn(i32, *mut u32) = "glGenTextures",
    delete_textures: fn(i32, *const u32) = "glDeleteTextures",
    bind_texture: fn(u32, u32) = "glBindTexture",
    is_texture: fn(u32) -> u8 = "glIsTexture",
    get_level: fn(u32, i32, u32, *mut i32) = "glGetTexLevelParameteriv",
    get_image: fn(u32, i32, u32, u32, *mut c_void) = "glGetTexImage",
    sub_image_2d: fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void) = "glTexSubImage2D",
    sub_image_3d: fn(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void)
        = "glTexSubImage3D",
    compressed_sub_image_2d: fn(u32, i32, i32, i32, i32, i32, u32, i32, *const c_void)
        = "glCompressedTexSubImage2D",
    compressed_sub_image_3d: fn(u32, i32, i32, i32, i32, i32, i32, i32, u32, i32, *const c_void)
        = "glCompressedTexSubImage3D",
    gen_framebuffers: fn(i32, *mut u32) = "glGenFramebuffers",
    delete_framebuffers: fn(i32, *const u32) = "glDeleteFramebuffers",
    bind_framebuffer: fn(u32, u32) = "glBindFramebuffer",
    framebuffer_texture: fn(u32, u32, u32, u32, i32) = "glFramebufferTexture2D",
    framebuffer_layer: fn(u32, u32, u32, i32, i32) = "glFramebufferTextureLayer",
    framebuffer_status: fn(u32) -> u32 = "glCheckFramebufferStatus",
    clear_buffer: fn(u32, i32, *const f32) = "glClearBufferfv",
    scissor: fn(i32, i32, i32, i32) = "glScissor",
    viewport: fn(i32, i32, i32, i32) = "glViewport",
    gen_buffers: fn(i32, *mut u32) = "glGenBuffers",
    delete_buffers: fn(i32, *const u32) = "glDeleteBuffers",
    bind_buffer: fn(u32, u32) = "glBindBuffer",
    buffer_data: fn(u32, isize, *const c_void, u32) = "glBufferData",
    gen_vertex_arrays: fn(i32, *mut u32) = "glGenVertexArrays",
    delete_vertex_arrays: fn(i32, *const u32) = "glDeleteVertexArrays",
    bind_vertex_array: fn(u32) = "glBindVertexArray",
    enable_attribute: fn(u32) = "glEnableVertexAttribArray",
    attribute: fn(u32, i32, u32, u8, i32, usize) = "glVertexAttribPointer",
    draw_arrays: fn(u32, i32, i32) = "glDrawArrays",
    create_shader: fn(u32) -> u32 = "glCreateShader",
    shader_source: fn(u32, i32, *const *const c_char, *const i32) = "glShaderSource",
    compile_shader: fn(u32) = "glCompileShader",
    create_program: fn() -> u32 = "glCreateProgram",
    attach_shader: fn(u32, u32) = "glAttachShader",
    name_attribute: fn(u32, u32, *const c_char) = "glBindAttribLocation",
    link_program: fn(u32) = "glLinkProgram",
    get_program: fn(u32, u32, *mut i32) = "glGetProgramiv",
    use_program: fn(u32) = "glUseProgram",
} }

impl Gl {
    /// The errors since the last question, as one text.
    fn check(&self, step: &str) -> Outcome {
        // Without a context the errors never end.
        let errors: Vec<_> = (0..32)
            .map(|_| unsafe { (self.get_error)() })
            .take_while(|&error| error != 0)
            .collect();
        if errors.is_empty() {
            return Ok(());
        }
        Err(format!("{step}: OpenGL errors {errors:#x?}"))
    }

    fn integer(&self, name: u32) -> i32 {
        let mut value = 0;
        unsafe { (self.get_integer)(name, &mut value) };
        value
    }

    /// Runs `work` with the texture bound to the target of its chain, then binds the old one.
    fn bound<T>(&self, name: u32, desc: &TextureSwapChainDesc, work: impl FnOnce(u32) -> T) -> T {
        let target = gl_target(desc);
        let binding = BINDINGS.iter().find(|(known, _)| *known == target);
        let before = binding.map_or(0, |&(_, binding)| self.integer(binding));
        unsafe { (self.bind_texture)(target, name) };
        let result = work(target);
        unsafe { (self.bind_texture)(target, before as u32) };
        result
    }

    /// The number of levels of the texture that is bound to `target`.
    fn levels(&self, target: u32, width: u32, height: u32) -> u32 {
        // GL_TEXTURE_IMMUTABLE_LEVELS needs OpenGL 4.3; a level that does not exist has width 0.
        const TEXTURE_WIDTH: u32 = 0x1000;
        (0..=mip_count(width, height, 0))
            .take_while(|&level| self.level(target, level, TEXTURE_WIDTH) != 0)
            .count() as u32
    }

    fn level(&self, target: u32, level: u32, name: u32) -> i32 {
        let mut value = 0;
        unsafe { (self.get_level)(target, level as i32, name, &mut value) };
        value
    }

    /// Attaches the largest level of slice 0.
    fn attach(&self, point: u32, name: u32, desc: &TextureSwapChainDesc) {
        let target = gl_target(desc);
        unsafe {
            match target {
                TEXTURE_2D_ARRAY | TEXTURE_2D_MULTISAMPLE_ARRAY | TEXTURE_CUBE_MAP_ARRAY => {
                    (self.framebuffer_layer)(FRAMEBUFFER, point, name, 0, 0);
                }
                TEXTURE_CUBE_MAP => {
                    let face = TEXTURE_CUBE_MAP_POSITIVE_X;
                    (self.framebuffer_texture)(FRAMEBUFFER, point, face, name, 0);
                }
                _ => (self.framebuffer_texture)(FRAMEBUFFER, point, target, name, 0),
            }
        }
    }

    /// Runs `work` with a framebuffer of these textures. Colours count as linear light.
    fn draw_into(
        &self,
        color: Option<(u32, &TextureSwapChainDesc)>,
        depth: Option<(u32, &TextureSwapChainDesc)>,
        work: impl FnOnce(),
    ) -> Outcome {
        const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
        const DEPTH_ATTACHMENT: u32 = 0x8D00;
        const DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
        let mut framebuffer = 0;
        unsafe {
            (self.gen_framebuffers)(1, &mut framebuffer);
            (self.bind_framebuffer)(FRAMEBUFFER, framebuffer);
            if let Some((name, desc)) = color {
                self.attach(COLOR_ATTACHMENT0, name, desc);
            }
            if let Some((name, desc)) = depth {
                let point = match desc.format {
                    FORMAT_D24_UNORM_S8_UINT | FORMAT_D32_FLOAT_S8X24_UINT => {
                        DEPTH_STENCIL_ATTACHMENT
                    }
                    _ => DEPTH_ATTACHMENT,
                };
                self.attach(point, name, desc);
            }
            let status = (self.framebuffer_status)(FRAMEBUFFER);
            if status == FRAMEBUFFER_COMPLETE {
                (self.enable)(FRAMEBUFFER_SRGB);
                work();
                (self.disable)(FRAMEBUFFER_SRGB);
            }
            (self.bind_framebuffer)(FRAMEBUFFER, 0);
            (self.delete_framebuffers)(1, &framebuffer);
            self.check("drawing")?;
            if status != FRAMEBUFFER_COMPLETE {
                return Err(format!("the framebuffer has the status {status:#x}"));
            }
        }
        Ok(())
    }

    /// Passes the corners of `geometry` on.
    fn program(&self) -> Result<u32, String> {
        const VERTEX_SHADER: u32 = 0x8B31;
        const FRAGMENT_SHADER: u32 = 0x8B30;
        const LINK_STATUS: u32 = 0x8B82;
        let vertex = c"#version 150 core
in vec4 place;
in vec4 color;
out vec4 passed;
void main() {
    gl_Position = place;
    passed = color;
}
";
        let pixel = c"#version 150 core
in vec4 passed;
out vec4 shown;
void main() {
    shown = passed;
}
";
        let mut linked = 0;
        let program = unsafe {
            let program = (self.create_program)();
            for (kind, source) in [(VERTEX_SHADER, vertex), (FRAGMENT_SHADER, pixel)] {
                let shader = (self.create_shader)(kind);
                (self.shader_source)(shader, 1, &source.as_ptr(), null());
                (self.compile_shader)(shader);
                (self.attach_shader)(program, shader);
            }
            (self.name_attribute)(program, 0, c"place".as_ptr());
            (self.name_attribute)(program, 1, c"color".as_ptr());
            (self.link_program)(program);
            (self.get_program)(program, LINK_STATUS, &mut linked);
            program
        };
        self.check("making the shaders")?;
        if linked == 0 {
            return Err("glLinkProgram refused the shaders".into());
        }
        Ok(program)
    }
}

/// The hidden windows and their contexts, which share all textures. The first one belongs to the
/// main thread, the second one to one other thread at a time.
struct Contexts([(HDC, HGLRC); 2]);
// SAFETY: the handles are numbers; each thread makes only its own context current, and the windows
// live until the process ends.
unsafe impl Send for Contexts {}
unsafe impl Sync for Contexts {}

/// Everything that lives as long as the process, for all sessions.
struct Shared {
    contexts: Contexts,
    wgl: Wgl,
    gl: Gl,
    renderer: String,
    /// Made by the first drawing, because most sessions only fill their textures.
    program: OnceLock<u32>,
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wide, long) }
}

/// Two hidden windows with the same pixel format.
fn windows() -> Result<[HDC; 2], String> {
    let class = WNDCLASSW {
        style: CS_OWNDC,
        lpfnWndProc: Some(window_procedure),
        lpszClassName: w!("oxivr-testgame"),
        ..Default::default()
    };
    let pixels = PIXELFORMATDESCRIPTOR {
        nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
        nVersion: 1,
        dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
        iPixelType: PFD_TYPE_RGBA,
        cColorBits: 32,
        cDepthBits: 24,
        ..Default::default()
    };
    let window = || unsafe {
        let window = CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            class.lpszClassName,
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            None,
            None,
            None,
            None,
        )
        .map_err(at("CreateWindowExW"))?;
        Ok::<_, String>(GetDC(Some(window)))
    };
    unsafe {
        RegisterClassW(&class);
        let both = [window()?, window()?];
        let format = ChoosePixelFormat(both[0], &pixels);
        for device in both {
            SetPixelFormat(device, format, &pixels).map_err(at("SetPixelFormat"))?;
        }
        Ok(both)
    }
}

impl Shared {
    fn new() -> Result<Self, String> {
        let library = unsafe { LoadLibraryW(w!("opengl32.dll")) }.map_err(at("opengl32.dll"))?;
        let exported = |name| unsafe { GetProcAddress(library, name) };
        let wgl = Wgl::load(exported)?;
        // OpenGL 1.1 comes from the library itself, all later functions from the driver.
        let any = |name| {
            let found = unsafe { (wgl.get_proc_address)(name) };
            match found.map_or(0, |function| function as usize) {
                0..=3 | usize::MAX => exported(name),
                _ => found,
            }
        };

        let [first, second] = windows()?;
        // Only an old-style context can tell where the function for new ones is.
        let old = unsafe { (wgl.create_context)(first) };
        unsafe { (wgl.make_current)(first, old) }
            .ok()
            .map_err(at("wglMakeCurrent of an old-style context"))?;
        let arb = WglArb::load(any)?;
        let create = |device, share, minor| {
            const MAJOR_VERSION: i32 = 0x2091;
            const MINOR_VERSION: i32 = 0x2092;
            const PROFILE_MASK: i32 = 0x9126;
            let wanted = [MAJOR_VERSION, 4, MINOR_VERSION, minor, PROFILE_MASK, 1, 0];
            let context = unsafe { (arb.create_context)(device, share, wanted.as_ptr()) };
            (!context.is_invalid()).then_some(context)
        };
        let (minor, one) = (2..=6)
            .rev()
            .find_map(|minor| Some((minor, create(first, HGLRC::default(), minor)?)))
            .ok_or("the driver has no core context of OpenGL 4.2 or newer")?;
        // Now, because some drivers refuse to share with a context that is current on a thread.
        let two = create(second, one, minor).ok_or("the driver makes no second context")?;
        unsafe {
            (wgl.make_current)(first, one)
                .ok()
                .map_err(at("wglMakeCurrent"))?;
            (wgl.delete_context)(old)
                .ok()
                .map_err(at("wglDeleteContext"))?;
        }

        let gl = Gl::load(any)?;
        const RENDERER: u32 = 0x1F01;
        let renderer = unsafe { (gl.get_string)(RENDERER) };
        let renderer = if renderer.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(renderer) }
                .to_string_lossy()
                .into_owned()
        };
        Ok(Self {
            contexts: Contexts([(first, one), (second, two)]),
            wgl,
            gl,
            renderer,
            program: OnceLock::new(),
        })
    }

    /// Makes one of the contexts current on this thread, or none.
    fn make_current(&self, context: Option<usize>) -> Outcome {
        let (device, context) = context.map_or_else(Default::default, |i| self.contexts.0[i]);
        unsafe { (self.wgl.make_current)(device, context) }
            .ok()
            .map_err(at("wglMakeCurrent"))
    }
}

pub struct Gpu {
    shared: &'static Shared,
    luid: LUID,
}

pub fn open(luid: GraphicsLuid) -> Result<Box<dyn graphics::Gpu>, String> {
    static SHARED: OnceLock<Result<Shared, String>> = OnceLock::new();
    let shared = SHARED
        .get_or_init(Shared::new)
        .as_ref()
        .map_err(Clone::clone)?;
    shared.make_current(Some(0))?;
    Ok(Box::new(Gpu {
        shared,
        luid: windows_luid(luid),
    }))
}

/// The OpenGL name behind a [`Texture`].
fn name(texture: &Texture) -> Result<u32, String> {
    match texture {
        Texture::OpenGl(name) => Ok(*name),
        other => Err(format!("{other:?} is no OpenGL texture")),
    }
}

/// What a call that gives a texture wrote.
fn given(call: impl FnOnce(*mut u32) -> OvrResult) -> (OvrResult, Option<Texture>) {
    let mut name = u32::MAX;
    let result = call(&mut name);
    (result, (name != 0).then_some(Texture::OpenGl(name)))
}

impl graphics::Gpu for Gpu {
    /// The renderer, because this tells which driver really runs.
    fn adapter_name(&self) -> &str {
        &self.shared.renderer
    }

    fn luid(&self) -> LUID {
        self.luid
    }

    fn second(&self) -> Result<Option<Box<dyn graphics::Gpu>>, String> {
        Ok(None)
    }

    fn create_chain(
        &self,
        api: &Api,
        session: Session,
        desc: *const TextureSwapChainDesc,
        chain: *mut SwapChain,
    ) -> OvrResult {
        unsafe { (api.create_chain_gl)(session, desc, chain) }
    }

    fn chain_buffer(
        &self,
        api: &Api,
        session: Session,
        chain: SwapChain,
        index: i32,
    ) -> (OvrResult, Option<Texture>) {
        given(|name| unsafe { (api.get_chain_buffer_gl)(session, chain, index, name) })
    }

    fn create_mirror(
        &self,
        api: &Api,
        session: Session,
        desc: *const MirrorTextureDesc,
        mirror: *mut Mirror,
        with_options: bool,
    ) -> Option<OvrResult> {
        Some(unsafe {
            if with_options {
                (api.create_mirror_gl)(session, desc, mirror)
            } else {
                (api.create_mirror_old_gl)(session, desc, mirror)
            }
        })
    }

    fn mirror_buffer(
        &self,
        api: &Api,
        session: Session,
        mirror: Mirror,
    ) -> (OvrResult, Option<Texture>) {
        given(|name| unsafe { (api.get_mirror_buffer_gl)(session, mirror, name) })
    }

    fn refuses(&self, desc: &TextureSwapChainDesc) -> Option<OvrResult> {
        gl_desc(desc).err()
    }

    fn shape(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Option<Shape> {
        const TEXTURE_DEPTH: u32 = 0x8071;
        const TEXTURE_SAMPLES: u32 = 0x9106;
        let gl = &self.shared.gl;
        let (width, height) = (desc.width as u32, desc.height as u32);
        let shape = gl.bound(name(texture).ok()?, desc, |target| Shape {
            mips: match target {
                TEXTURE_2D_MULTISAMPLE | TEXTURE_2D_MULTISAMPLE_ARRAY => 1,
                TEXTURE_CUBE_MAP => gl.levels(TEXTURE_CUBE_MAP_POSITIVE_X, width, height),
                _ => gl.levels(target, width, height),
            },
            slices: match target {
                TEXTURE_2D_ARRAY | TEXTURE_2D_MULTISAMPLE_ARRAY | TEXTURE_CUBE_MAP_ARRAY => {
                    gl.level(target, 0, TEXTURE_DEPTH) as u32
                }
                TEXTURE_CUBE_MAP => 6,
                _ => 1,
            },
            samples: match target {
                TEXTURE_2D_MULTISAMPLE | TEXTURE_2D_MULTISAMPLE_ARRAY => {
                    gl.level(target, 0, TEXTURE_SAMPLES) as u32
                }
                _ => 1,
            },
        });
        Some(shape)
    }

    fn fill(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        parts: &[(Option<[i32; 4]>, [f32; 4])],
    ) -> Outcome {
        let gl = &self.shared.gl;
        gl.draw_into(Some((name(texture)?, desc)), None, || unsafe {
            for (part, color) in parts {
                if let &Some([left, top, right, bottom]) = part {
                    (gl.enable)(SCISSOR_TEST);
                    (gl.scissor)(left, top, right - left, bottom - top);
                }
                (gl.clear_buffer)(COLOR, 0, color.as_ptr());
                (gl.disable)(SCISSOR_TEST);
            }
        })
    }

    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome {
        let gl = &self.shared.gl;
        gl.draw_into(None, Some((name(texture)?, desc)), || unsafe {
            (gl.clear_buffer)(DEPTH, 0, &depth);
        })
    }

    fn upload(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Outcome {
        let gl = &self.shared.gl;
        let levels = mip_count(desc.width as u32, desc.height as u32, desc.mips as u32);
        let (slice, level) = ((subresource / levels) as i32, subresource % levels);
        let [w, h] = [desc.width, desc.height].map(|size| (size >> level).max(1));
        let level = level as i32;
        let blocks = matches!(desc.format, FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB);
        let rows = if blocks { (h + 3) / 4 } else { h };
        if !blocks
            && !matches!(
                desc.format,
                FORMAT_R8G8B8A8_UNORM..=FORMAT_R8G8B8A8_UNORM_SRGB
            )
            || blocks && row_pitch != ((w + 3) / 4) as u32 * block_bytes(desc.format)
            || bytes.len() != row_pitch as usize * rows as usize
        {
            return Err(format!("cannot upload {} bytes to {desc:?}", bytes.len()));
        }
        let format = gl_format(desc.format).ok_or("no OpenGL format")?;
        let (size, data) = (bytes.len() as i32, bytes.as_ptr().cast());
        gl.bound(name(texture)?, desc, |target| unsafe {
            (gl.pixel_store)(
                UNPACK_ROW_LENGTH,
                if blocks { 0 } else { row_pitch as i32 / 4 },
            );
            // A cube has no slices but a target for each face.
            let (plane, is_flat) = match target {
                TEXTURE_CUBE_MAP => (TEXTURE_CUBE_MAP_POSITIVE_X + slice as u32, true),
                _ => (target, target == TEXTURE_2D),
            };
            match (blocks, is_flat) {
                (false, true) => {
                    (gl.sub_image_2d)(plane, level, 0, 0, w, h, RGBA, UNSIGNED_BYTE, data);
                }
                (false, false) => (gl.sub_image_3d)(
                    plane,
                    level,
                    0,
                    0,
                    slice,
                    w,
                    h,
                    1,
                    RGBA,
                    UNSIGNED_BYTE,
                    data,
                ),
                (true, true) => {
                    (gl.compressed_sub_image_2d)(plane, level, 0, 0, w, h, format, size, data);
                }
                (true, false) => (gl.compressed_sub_image_3d)(
                    plane, level, 0, 0, slice, w, h, 1, format, size, data,
                ),
            }
            (gl.pixel_store)(UNPACK_ROW_LENGTH, 0);
        });
        gl.check("uploading a texture")
    }

    fn draw(
        &self,
        (color, desc): (&Texture, &TextureSwapChainDesc),
        depth: Option<(&Texture, &TextureSwapChainDesc)>,
        vertices: &[Vertex],
    ) -> Outcome {
        const TRIANGLES: u32 = 4;
        let gl = &self.shared.gl;
        let program = match self.shared.program.get() {
            Some(&program) => program,
            None => {
                let program = gl.program()?;
                *self.shared.program.get_or_init(|| program)
            }
        };
        let depth = depth
            .map(|(depth, desc)| Ok::<_, String>((name(depth)?, desc)))
            .transpose()?;
        let vertices = turned(vertices, true);
        let bytes = size_of_val(&vertices[..]) as isize;
        gl.draw_into(Some((name(color)?, desc)), depth, || unsafe {
            let (mut corners, mut buffer) = (0, 0);
            (gl.gen_vertex_arrays)(1, &mut corners);
            (gl.bind_vertex_array)(corners);
            (gl.gen_buffers)(1, &mut buffer);
            (gl.bind_buffer)(ARRAY_BUFFER, buffer);
            (gl.buffer_data)(ARRAY_BUFFER, bytes, vertices.as_ptr().cast(), STREAM_DRAW);
            for (index, offset) in [(0, 0), (1, size_of::<[f32; 4]>())] {
                (gl.enable_attribute)(index);
                (gl.attribute)(index, 4, FLOAT, 0, size_of::<Vertex>() as i32, offset);
            }
            if depth.is_some() {
                (gl.enable)(DEPTH_TEST);
            }
            (gl.viewport)(0, 0, desc.width, desc.height);
            (gl.use_program)(program);
            (gl.draw_arrays)(TRIANGLES, 0, vertices.len() as i32);
            (gl.use_program)(0);
            (gl.disable)(DEPTH_TEST);
            (gl.bind_buffer)(ARRAY_BUFFER, 0);
            (gl.bind_vertex_array)(0);
            (gl.delete_buffers)(1, &buffer);
            (gl.delete_vertex_arrays)(1, &corners);
        })
    }

    fn read_back(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Result<Picture, String> {
        if gl_target(desc) != TEXTURE_2D
            || !matches!(
                desc.format,
                FORMAT_R8G8B8A8_UNORM | FORMAT_R8G8B8A8_UNORM_SRGB
            )
        {
            return Err(format!("cannot read back {desc:?}"));
        }
        let gl = &self.shared.gl;
        let mut bytes = vec![0; desc.width as usize * desc.height as usize * 4];
        gl.bound(name(texture)?, desc, |target| unsafe {
            (gl.get_image)(target, 0, RGBA, UNSIGNED_BYTE, bytes.as_mut_ptr().cast());
        });
        gl.check("glGetTexImage")?;
        Ok(Picture {
            size: Sizei {
                w: desc.width,
                h: desc.height,
            },
            bytes,
        })
    }

    fn enter_thread(&self) -> Outcome {
        self.shared.make_current(Some(1))
    }

    fn leave_thread(&self) -> Outcome {
        self.shared.make_current(None)
    }
}

// Checks that only OpenGL has

const SIZE: Sizei = Sizei { w: 256, h: 256 };
const MIRROR: MirrorTextureDesc = MirrorTextureDesc {
    format: FORMAT_R8G8B8A8_UNORM_SRGB,
    width: 1024,
    height: 512,
    misc_flags: 0,
    options: 0,
};
/// In front of the head.
const AHEAD: Posef = math::at(0.0, 0.0, -2.0);

fn shared(game: &Game) -> Result<&'static Shared, String> {
    let gpu = own::<Gpu>(game.gpu.as_ref()).ok_or("the game does not use OpenGL")?;
    Ok(gpu.shared)
}

fn cube(cubes: i32) -> TextureSwapChainDesc {
    TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6 * cubes,
        ..color(Sizei { w: 64, h: 64 })
    }
}

fn array(samples: i32) -> TextureSwapChainDesc {
    TextureSwapChainDesc {
        array_size: 2,
        samples,
        ..color(SIZE)
    }
}

fn depth(format: i32, samples: i32) -> TextureSwapChainDesc {
    TextureSwapChainDesc {
        samples,
        ..plain(format, TEXTURE_BIND_DEPTH_STENCIL, SIZE)
    }
}

fn quad(game: &Game, chain: &Chain, pose: Posef, size: f32) -> Layer {
    let body = QuadBody {
        color: chain.handle(),
        viewport: chain.body().viewport[0],
        pose,
        size: Vector2f { x: size, y: size },
    };
    Layer::new(game.minor, LAYER_QUAD, body)
}

/// Two frames with layers that depend on the pose of the head. Returns the last pose.
fn show(game: &Game, layers: impl Fn(Posef) -> Vec<Layer>) -> Result<Posef, String> {
    let mut head = Posef::IDENTITY;
    for _ in 0..2 {
        let index = game.begin_next()?;
        head = game.tracking(game.predicted(index)).head.pose;
        let layers = layers(head);
        let list: Vec<_> = layers.iter().collect();
        game.api.ok("ovr_EndFrame", game.end(index, &list))?;
    }
    Ok(head)
}

/// Shows the chain on a panel ahead.
fn show_panel(game: &Game, chain: &Chain) -> Result<Posef, String> {
    show(game, |head| {
        vec![quad(game, chain, math::compose(head, AHEAD), 1.0)]
    })
}

/// Points relative to the head, and the colour that each eye must see there.
type Spot = (Vector3f, [[f32; 4]; 2]);

/// Compares places of a mirror texture that was made from [`MIRROR`].
fn check_mirror(
    game: &Game,
    r: &mut Report,
    name: &str,
    mirror: &Texture,
    head: Posef,
    spots: &[Spot],
) -> Outcome {
    let desc = color(Sizei {
        w: MIRROR.width,
        h: MIRROR.height,
    });
    let picture = game.gpu.read_back(mirror, &desc)?;
    let half = Sizei {
        w: MIRROR.width / 2,
        h: MIRROR.height,
    };
    let eyes = game.eye_poses(head);
    let (mut expected, mut actual) = (Vec::new(), Vec::new());
    for (point, colors) in spots {
        let point = math::compose(head, math::at(point.x, point.y, point.z)).position;
        for eye in 0..2 {
            let part = Recti {
                pos: Vector2i {
                    x: eye as i32 * half.w,
                    y: 0,
                },
                size: half,
            };
            let fov = math::crop(game.hmd.default_eye_fov[eye], half);
            let pixel = math::pixel(fov, part, math::tangent(eyes[eye], point));
            let [red, green, blue, _] = colors[eye];
            expected.push([red, green, blue].map(math::srgb));
            actual.push(picture.rgb(pixel));
        }
    }
    let near = |(expected, actual): (&[u8; 3], &Option<[u8; 3]>)| {
        actual.is_some_and(|actual| expected.iter().zip(actual).all(|(e, a)| e.abs_diff(a) <= 6))
    };
    let ok = expected.iter().zip(&actual).all(near);
    r.check(name, ok, &format!("about {expected:?}"), actual);
    Ok(())
}

fn descriptions(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let gl = &shared(&game)?.gl;
    let error = |desc: TextureSwapChainDesc| game.try_chain(game.gpu.as_ref(), &desc).err();

    let format = |format| (format, TEXTURE_BIND_RENDER_TARGET, 0);
    let rgba = FORMAT_R8G8B8A8_UNORM;
    let unordered = TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_UNORDERED_ACCESS;
    for (name, (format, bind_flags, misc_flags)) in [
        ("B8G8R8A8_UNORM_SRGB", format(FORMAT_B8G8R8A8_UNORM_SRGB)),
        ("B8G8R8X8_UNORM", format(FORMAT_B8G8R8X8_UNORM)),
        ("B8G8R8X8_UNORM_SRGB", format(FORMAT_B8G8R8X8_UNORM_SRGB)),
        (
            "DX_Typeless",
            (rgba, TEXTURE_BIND_RENDER_TARGET, TEXTURE_MISC_DX_TYPELESS),
        ),
        ("unordered access", (rgba, unordered, 0)),
    ] {
        let desc = |base| TextureSwapChainDesc {
            format,
            bind_flags,
            misc_flags,
            ..base
        };
        let flat = error(desc(color(SIZE)));
        r.equal(
            &format!("{name} in 2D"),
            Some(ERROR_INVALID_PARAMETER),
            flat,
        );
        r.equal(&format!("{name} in a cube"), None, error(desc(cube(1))));
    }

    let rewritten = game.chain(&TextureSwapChainDesc {
        bind_flags: 0,
        misc_flags: TEXTURE_MISC_ALLOW_GENERATE_MIPS,
        ..depth(FORMAT_D32_FLOAT, 1)
    })?;
    let mut desc = TextureSwapChainDesc::default();
    let result = unsafe { (api.get_chain_desc)(game.session(), rewritten.handle(), &mut desc) };
    r.equal(
        "depth format without the depth flag: result, bind flags, other flags",
        (SUCCESS, TEXTURE_BIND_DEPTH_STENCIL, 0),
        (result, desc.bind_flags, desc.misc_flags),
    );

    let mips = TextureSwapChainDesc {
        mips: 0,
        ..color(Sizei { w: 512, h: 512 })
    };
    let auto = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
        ..mips
    };
    let samples = TextureSwapChainDesc {
        samples: 4,
        ..color(SIZE)
    };
    for (name, desc, target, shape) in [
        ("mips 0", mips, TEXTURE_2D, (10, 1, 1)),
        ("AutoGenerateMips", auto, TEXTURE_2D, (10, 1, 1)),
        ("4 samples", samples, TEXTURE_2D_MULTISAMPLE, (1, 1, 4)),
        ("array", array(1), TEXTURE_2D_ARRAY, (1, 2, 1)),
        (
            "array with 4 samples",
            array(4),
            TEXTURE_2D_MULTISAMPLE_ARRAY,
            (1, 2, 4),
        ),
        ("cube", cube(1), TEXTURE_CUBE_MAP, (1, 6, 1)),
        ("two cubes", cube(2), TEXTURE_CUBE_MAP_ARRAY, (1, 12, 1)),
        ("D32", depth(FORMAT_D32_FLOAT, 1), TEXTURE_2D, (1, 1, 1)),
        (
            "D24S8 with 4 samples",
            depth(FORMAT_D24_UNORM_S8_UINT, 4),
            TEXTURE_2D_MULTISAMPLE,
            (1, 1, 4),
        ),
        (
            "BC7",
            plain(FORMAT_BC7_UNORM, 0, SIZE),
            TEXTURE_2D,
            (1, 1, 1),
        ),
    ] {
        let chain = game.chain(&desc)?;
        let texture = chain.texture(-1)?;
        gl.check("making a chain")?;
        unsafe {
            (gl.bind_texture)(target, self::name(&texture)?);
            (gl.bind_texture)(target, 0);
        }
        r.equal(
            &format!("{name}: target"),
            Ok(()),
            gl.check("glBindTexture"),
        );
        let made = game.gpu.shape(&texture, &desc);
        r.equal(
            &format!("{name}: levels, slices, samples"),
            Some(shape),
            made.map(|made| (made.mips, made.slices, made.samples)),
        );
    }
    let mirror = game.mirror(&MIRROR, true)?;
    let texture = name(&mirror.texture()?)?;
    gl.check("making a mirror")?;
    unsafe {
        (gl.bind_texture)(TEXTURE_2D, texture);
        (gl.bind_texture)(TEXTURE_2D, 0);
    }
    r.equal("mirror: target", Ok(()), gl.check("glBindTexture"));
    Ok(())
}

fn without_a_context(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    if !r.allows("every call without a context") {
        return Ok(());
    }
    let game = Game::start(api, minor)?;
    let shared = shared(&game)?;
    let desc = color(SIZE);
    let mut living = None;
    for case in ["the first texture", "a texture beside another one"] {
        shared.make_current(None)?;
        let refused = game.try_chain(game.gpu.as_ref(), &desc).err();
        let (_, text) = api.last_error();
        shared.make_current(Some(0))?;
        let name = format!("{case} without a context");
        r.equal(&name, Some(ERROR_INITIALIZE), refused);
        let ok = text.contains("OpenGL context");
        let name = format!("{case} without a context: text");
        r.check(&name, ok, "names the OpenGL context", text);

        let chain = game.chain(&desc)?;
        chain.paint(GREEN, None)?;
        let shown = game.frame(&[&chain.layer()]);
        let name = format!("{case} with the context again");
        r.equal(&name, Ok(SUCCESS), shown);
        living = Some(chain);
    }
    drop(living);

    let chain = game.chain(&desc)?;
    let depth = game.chain(&depth(FORMAT_D32_FLOAT, 4))?;
    let mirror = game.mirror(&MIRROR, true)?;
    chain.paint(GREEN, None)?;
    let result = game.frame(&[&chain.layer()])?;
    api.ok("ovr_EndFrame", result)?;
    // The game never destroys these.
    std::mem::forget((chain, depth, mirror));
    shared.make_current(None)?;
    game.destroy();
    shared.make_current(Some(0))?;
    game.recreate()?;
    r.equal(
        "the session after ovr_Destroy without a context",
        Ok(true),
        start_picture(&game),
    );
    Ok(())
}

/// Every pixel-store value, a value that no game has by accident, and the default.
const PIXEL_STORE: [(u32, i32, i32); 24] = [
    // Pack: swap bytes, least bit first, row length, skipped rows, skipped pixels, alignment,
    // skipped images, image height; then width, height, depth and size of a compressed block.
    (0x0D00, 1, 0),
    (0x0D01, 1, 0),
    (0x0D02, 77, 0),
    (0x0D03, 3, 0),
    (0x0D04, 5, 0),
    (0x0D05, 8, 4),
    (0x806B, 2, 0),
    (0x806C, 99, 0),
    (0x912B, 8, 0),
    (0x912C, 12, 0),
    (0x912D, 2, 0),
    (0x912E, 32, 0),
    // Unpack, in the same order
    (0x0CF0, 1, 0),
    (0x0CF1, 1, 0),
    (0x0CF2, 55, 0),
    (0x0CF3, 7, 0),
    (0x0CF4, 9, 0),
    (0x0CF5, 2, 4),
    (0x806D, 3, 0),
    (0x806E, 66, 0),
    (0x9127, 12, 0),
    (0x9128, 8, 0),
    (0x9129, 3, 0),
    (0x912A, 24, 0),
];

/// Objects of the game that stay bound while it calls LibOVR.
struct Bound<'a> {
    gl: &'a Gl,
    /// One for each target of [`BINDINGS`]
    textures: [u32; BINDINGS.len()],
    /// For reading and for drawing
    framebuffers: [u32; 2],
    pixels: u32,
}

impl<'a> Bound<'a> {
    fn new(gl: &'a Gl) -> Self {
        let mut bound = Self {
            gl,
            textures: Default::default(),
            framebuffers: [0; 2],
            pixels: 0,
        };
        unsafe {
            (gl.gen_textures)(bound.textures.len() as i32, bound.textures.as_mut_ptr());
            (gl.gen_framebuffers)(2, bound.framebuffers.as_mut_ptr());
            (gl.gen_buffers)(1, &mut bound.pixels);
            // Too small for any picture, so a copy that uses it by mistake raises an error.
            (gl.bind_buffer)(PIXEL_PACK_BUFFER, bound.pixels);
            (gl.buffer_data)(PIXEL_PACK_BUFFER, 4, null(), STREAM_DRAW);
            (gl.bind_buffer)(PIXEL_PACK_BUFFER, 0);
        }
        bound
    }

    /// Changes everything that OxiVR touches, or brings the defaults back.
    fn set(&self, odd: bool) {
        const TEXTURE0: u32 = 0x84C0;
        let gl = self.gl;
        let if_odd = |name| if odd { name } else { 0 };
        unsafe {
            (gl.active_texture)(TEXTURE0 + 3);
            for ((target, _), name) in BINDINGS.into_iter().zip(self.textures) {
                (gl.bind_texture)(target, if_odd(name));
            }
            if !odd {
                (gl.active_texture)(TEXTURE0);
            }
            (gl.bind_framebuffer)(READ_FRAMEBUFFER, if_odd(self.framebuffers[0]));
            (gl.bind_framebuffer)(DRAW_FRAMEBUFFER, if_odd(self.framebuffers[1]));
            (gl.bind_buffer)(PIXEL_PACK_BUFFER, if_odd(self.pixels));
            (gl.bind_buffer)(PIXEL_UNPACK_BUFFER, if_odd(self.pixels));
            for (name, value, default) in PIXEL_STORE {
                (gl.pixel_store)(name, if odd { value } else { default });
            }
            // Everything outside one pixel would be cut away from a copy.
            (gl.scissor)(0, 0, 1, 1);
            if odd {
                (gl.enable)(SCISSOR_TEST);
            } else {
                (gl.disable)(SCISSOR_TEST);
            }
        }
    }

    /// The names of OpenGL's state and their values.
    fn state(&self) -> Vec<(u32, i32)> {
        const ACTIVE_TEXTURE: u32 = 0x84E0;
        const READ_FRAMEBUFFER_BINDING: u32 = 0x8CAA;
        const DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
        const PIXEL_PACK_BUFFER_BINDING: u32 = 0x88ED;
        const PIXEL_UNPACK_BUFFER_BINDING: u32 = 0x88EF;
        let gl = self.gl;
        let [srgb, scissor] = unsafe {
            [
                (gl.is_enabled)(FRAMEBUFFER_SRGB),
                (gl.is_enabled_at)(SCISSOR_TEST, 0),
            ]
        };
        [
            ACTIVE_TEXTURE,
            READ_FRAMEBUFFER_BINDING,
            DRAW_FRAMEBUFFER_BINDING,
            PIXEL_PACK_BUFFER_BINDING,
            PIXEL_UNPACK_BUFFER_BINDING,
        ]
        .into_iter()
        .chain(BINDINGS.map(|(_, binding)| binding))
        .chain(PIXEL_STORE.map(|(name, ..)| name))
        .map(|name| (name, gl.integer(name)))
        .chain([
            (FRAMEBUFFER_SRGB, srgb.into()),
            (SCISSOR_TEST, scissor.into()),
        ])
        .collect()
    }

    /// Runs calls of LibOVR with the odd state and compares it with the one after them.
    fn keeps<T>(
        &self,
        r: &mut Report,
        name: &str,
        calls: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        self.set(true);
        self.gl.check("setting the state")?;
        let before = self.state();
        let result = calls();
        let after = self.state();
        let errors = self.gl.check(name);
        self.set(false);
        let changed: Vec<_> = before
            .into_iter()
            .zip(after)
            .filter(|(before, after)| before != after)
            .collect();
        let expected = "no (name, value) before and after that differ";
        r.check(
            &format!("state after {name}"),
            changed.is_empty(),
            expected,
            changed,
        );
        r.equal(&format!("OpenGL errors after {name}"), Ok(()), errors);
        result
    }
}

impl Drop for Bound<'_> {
    fn drop(&mut self) {
        // Also after an error, because the next group uses the same context.
        self.set(false);
        unsafe {
            (self.gl.delete_textures)(self.textures.len() as i32, self.textures.as_ptr());
            (self.gl.delete_framebuffers)(2, self.framebuffers.as_ptr());
            (self.gl.delete_buffers)(1, &self.pixels);
        }
    }
}

fn state(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let game = Game::start(api, minor)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    let bound = Bound::new(&shared(&game)?.gl);

    let samples = |desc| TextureSwapChainDesc { samples: 4, ..desc };
    let auto = TextureSwapChainDesc {
        mips: 0,
        misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
        ..color(SIZE)
    };
    let all = bound.keeps(r, "creation", || {
        let mirror = game.mirror(&MIRROR, true)?;
        let chains = [
            color(SIZE),
            color(SIZE),
            depth(FORMAT_D32_FLOAT, 1),
            depth(FORMAT_D24_UNORM_S8_UINT, 4),
            plain(FORMAT_BC1_UNORM_SRGB, 0, SIZE),
            samples(color(SIZE)),
            array(1),
            array(4),
            auto,
            cube(1),
            cube(2),
        ]
        .map(|desc| game.chain(&desc));
        Ok((mirror, chains))
    })?;
    let (mirror, chains) = all;
    let chains: Vec<_> = chains.into_iter().collect::<Result<_, _>>()?;
    let [scene, panel, far, near, blocks, others @ ..] = &chains[..] else {
        return Err("chains are missing".into());
    };
    let (flat, cubes) = others.split_at(4);

    let projection = {
        let (near, far) = (0.1, 100.0);
        TimewarpProjectionDesc {
            projection22: -far / (far - near),
            projection23: -near * far / (far - near),
            projection32: -1.0,
        }
    };
    let gpu = &game.gpu;
    for (chain, color) in [(scene, RED), (panel, GREEN)] {
        gpu.fill(&chain.texture(-1)?, &chain.desc, &[(None, color)])?;
    }
    for chain in others {
        gpu.fill(&chain.texture(-1)?, &chain.desc, &[(None, GREEN)])?;
    }
    for (chain, metres) in [(far, 3.0), (near, 1.0)] {
        // The projection of a point with z = -metres.
        let value = -projection.projection22 + projection.projection23 / metres;
        gpu.fill_depth(&chain.texture(-1)?, &chain.desc, value)?;
    }
    // Red blocks above blue ones: one end point in 5, 6 and 5 bits and index 0 for every texel.
    let half = (SIZE.w / 4 * SIZE.h / 4 / 2) as usize;
    let block = |low, high| [low, high, 0, 0, 0, 0, 0, 0].repeat(half);
    let picture = [block(0x00, 0xF8), block(0x1F, 0x00)].concat();
    let pitch = SIZE.w as u32 / 4 * block_bytes(blocks.desc.format);
    gpu.upload(&blocks.texture(-1)?, &blocks.desc, 0, &picture, pitch)?;

    let blocks_place = math::at(-0.3, 0.0, -0.8);
    let layer = |layer_type, body: CubeBody| Layer::new(minor, layer_type, body);
    let head = bound.keeps(r, "commits and frames", || {
        for chain in &chains {
            api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
        }
        show(&game, |head| {
            let mut layers: Vec<_> = cubes
                .iter()
                .map(|chain| {
                    let body = CubeBody {
                        orientation: head.orientation,
                        color: chain.handle(),
                    };
                    layer(LAYER_CUBE, body)
                })
                .collect();
            let body = EyeFovDepthBody {
                eye_fov: EyeFovBody {
                    render_pose: game.eye_poses(head),
                    ..scene.body()
                },
                depth: [far.handle(), near.handle()],
                projection,
            };
            layers.push(Layer::new(minor, LAYER_EYE_FOV_DEPTH, body));
            layers.push(quad(&game, panel, math::compose(head, AHEAD), 1.0));
            layers.push(quad(&game, blocks, math::compose(head, blocks_place), 0.3));
            // Above everything that is compared.
            let above = math::compose(head, math::at(0.0, 1.2, -2.0));
            layers.extend(flat.iter().map(|chain| quad(&game, chain, above, 0.3)));
            layers
        })
    })?;
    let on_blocks = |v| math::quad_point(blocks_place, [0.3; 2], [0.5, v]);
    check_mirror(
        &game,
        r,
        "depth: the panel at 2 m, before the left scene at 3 m and behind the right one at 1 m",
        &mirror.texture()?,
        head,
        &[(AHEAD.position, [GREEN, RED])],
    )?;
    check_mirror(
        &game,
        r,
        "BC1: red above blue",
        &mirror.texture()?,
        head,
        &[(on_blocks(0.25), [RED; 2]), (on_blocks(0.75), [BLUE; 2])],
    )?;

    bound.keeps(r, "destruction", || {
        drop((mirror, chains));
        Ok(())
    })
}

fn without_bind_flags(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    let mirror = game.mirror(&MIRROR, true)?;
    let chain = game.chain(&plain(FORMAT_R8G8B8A8_UNORM_SRGB, 0, SIZE))?;
    r.equal("rendering to it", Ok(()), chain.paint(GREEN, None));
    let head = show_panel(&game, &chain)?;
    let spots = [(AHEAD.position, [GREEN; 2])];
    check_mirror(&game, r, "its picture", &mirror.texture()?, head, &spots)
}

fn threads(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    let game = &game;

    /// Runs `work` on another thread of the game, which always leaves in the end.
    fn inside<T>(game: &Game, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        game.gpu.enter_thread()?;
        let result = work();
        game.gpu.leave_thread()?;
        result
    }
    let whole = std::thread::scope(|scope| {
        let life = || {
            let chain = game.chain(&color(SIZE))?;
            chain.paint(GREEN, None)?;
            game.frame(&[&chain.layer()])
        };
        scope.spawn(move || inside(game, life)).join()
    });
    let whole = whole.map_err(|_| "a thread panicked")?;
    r.equal("a whole life of a chain on a thread", Ok(SUCCESS), whole);

    // A game may load on one thread and draw on another one.
    let (made, take) = mpsc::channel();
    let (finished, wait) = mpsc::channel::<()>();
    let (shown, left) = std::thread::scope(|scope| {
        let loader = scope.spawn(move || {
            inside(game, || {
                let chain = game.chain(&color(SIZE))?;
                let mirror = game.mirror(&MIRROR, true)?;
                // No flush here: the library must have done it.
                let _ = made.send((chain, mirror.texture()?));
                // Ends when the main thread drops its side, also after an error there.
                let _ = wait.recv();
                Ok(())
            })
        });
        let mut show_it = || {
            let (chain, mirror) = take.recv().map_err(|_| "the thread made nothing")?;
            chain.paint(GREEN, None)?;
            let head = show_panel(game, &chain)?;
            let spots = [(AHEAD.position, [GREEN; 2])];
            check_mirror(
                game,
                r,
                "a chain and a mirror of a thread",
                &mirror,
                head,
                &spots,
            )
        };
        let shown = show_it();
        drop(finished);
        (shown, loader.join())
    });
    let left = left.map_err(|_| "a thread panicked")?;
    r.equal("the thread that made them ends", Ok(()), left);
    shown
}

fn names(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let gl = &shared(&game)?.gl;
    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    let mut names = vec![name(&mirror.texture()?)?];
    for index in 0..3 {
        names.push(name(&chain.texture(index)?)?);
    }
    let known = || -> Vec<bool> {
        let is_texture = |&name| unsafe { (gl.is_texture)(name) } != 0;
        names.iter().map(is_texture).collect()
    };
    chain.paint(GREEN, None)?;
    let result = game.frame(&[&chain.layer()])?;
    api.ok("ovr_EndFrame", result)?;
    r.equal("the mirror and the chain exist", vec![true; 4], known());
    drop((mirror, chain));
    r.equal("they are gone after destroy", vec![false; 4], known());
    Ok(())
}
