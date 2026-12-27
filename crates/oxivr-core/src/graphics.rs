//! Rules for games that use Direct3D 12, OpenGL or Vulkan: whose textures these are, which plain
//! Direct3D 11 textures take their pictures, and the numbers of LibOVR's formats in each API.
//!
//! The OpenGL and Vulkan numbers are written here, so this file needs no crate for them.

use crate::abi::*;
use crate::textures::*;

/// Takes the raw bits of a D24S8 texture.
pub const DXGI_FORMAT_R32_UINT: u32 = 42;

/// The graphics object to which all textures of a session belong. Numbers are only compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// `IUnknown` of the device
    D3D11(usize),
    /// `IUnknown` of the command queue
    D3D12(usize),
    /// Any context counts as the same.
    OpenGl,
    /// `VkDevice`
    Vulkan(u64),
}

/// The graphics APIs whose pictures are copied into textures of our own device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameApi {
    D3D12,
    OpenGl,
    Vulkan,
}

impl GameApi {
    /// For the log.
    pub fn name(self) -> &'static str {
        match self {
            Self::D3D12 => "Direct3D 12",
            Self::OpenGl => "OpenGL",
            Self::Vulkan => "Vulkan",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Color,
    Depth,
    /// BC formats
    Blocks,
}

/// The plain textures on our device that take the picture of a chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharePlan {
    /// DXGI format of the texture
    pub texture_format: u32,
    /// DXGI format of its view
    pub view_format: u32,
    /// Levels of the game's own texture, never 0.
    pub game_mips: u32,
    /// Levels that are copied into our texture, which has exactly these. Never 0.
    pub mips: u32,
    /// Number of textures: 6 for a cube, else 1. 0 for a depth cube, which no layer can show.
    pub faces: usize,
    pub content: Content,
}

/// The description has passed `CreateTexture2D`.
pub fn share_plan(desc: &TextureSwapChainDesc, plan: &TexturePlan, api: GameApi) -> SharePlan {
    // `plan.mips` is 1 with more than one sample.
    let game_mips = mip_count(desc.width as u32, desc.height as u32, plan.mips);
    let (content, texture_format, view_format, mips) = if plan.is_depth {
        let floats = api == GameApi::OpenGl || (api == GameApi::Vulkan && desc.samples > 1);
        let (texture, view) = match desc.format {
            FORMAT_D16_UNORM if !floats => (DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_R16_UNORM),
            FORMAT_D24_UNORM_S8_UINT if !floats => (DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_UINT),
            _ => (DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_FLOAT),
        };
        (Content::Depth, texture, view, 1)
    } else if matches!(desc.format, FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB) {
        (
            Content::Blocks,
            plan.view_format,
            plan.view_format,
            game_mips,
        )
    } else {
        let format = match plan.view_format {
            // OpenGL has no internal format with the order BGR.
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8X8_UNORM if api == GameApi::OpenGl => {
                DXGI_FORMAT_R8G8B8A8_UNORM
            }
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8X8_UNORM_SRGB
                if api == GameApi::OpenGl =>
            {
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            }
            format => format,
        };
        // With AutoGenerateMips the private copy on our device makes the smaller levels.
        let mips = if plan.auto_mips { 1 } else { game_mips };
        (Content::Color, format, format, mips)
    };
    SharePlan {
        texture_format,
        view_format,
        game_mips,
        mips,
        faces: match (plan.cube, content) {
            (true, Content::Depth) => 0,
            (true, _) => 6,
            (false, _) => 1,
        },
        content,
    }
}

/// The number of levels that Direct3D 11 makes: 0 asks for all.
pub fn mip_count(width: u32, height: u32, mips: u32) -> u32 {
    if mips == 0 {
        width.max(height).max(1).ilog2() + 1
    } else {
        mips
    }
}

/// The check of the texture type that comes before the one of the session.
pub fn check_type(texture_type: i32) -> Result<(), OvrResult> {
    // Textures of a window and of a camera are only for Meta's own programs.
    if matches!(texture_type, 3 | 4) {
        return Err(ERROR_ACCESS_DENIED);
    }
    Ok(())
}

/// Checks what only OpenGL refuses and gives the description that LibOVR uses from there on.
pub fn gl_desc(desc: &TextureSwapChainDesc) -> Result<TextureSwapChainDesc, OvrResult> {
    if desc.texture_type == TEXTURE_2D
        && (desc.bind_flags & !(TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_DEPTH_STENCIL) != 0
            || desc.misc_flags & TEXTURE_MISC_DX_TYPELESS != 0
            || matches!(
                desc.format,
                FORMAT_B8G8R8A8_UNORM_SRGB..=FORMAT_B8G8R8X8_UNORM_SRGB
            ))
    {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut desc = *desc;
    if matches!(desc.format, FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT) {
        desc.misc_flags &= TEXTURE_MISC_DX_TYPELESS;
        desc.bind_flags = TEXTURE_BIND_DEPTH_STENCIL;
    }
    Ok(desc)
}

/// The target to which a game binds a texture of this chain.
pub fn gl_target(desc: &TextureSwapChainDesc) -> u32 {
    if desc.texture_type == TEXTURE_CUBE {
        // GL_TEXTURE_CUBE_MAP_ARRAY, GL_TEXTURE_CUBE_MAP
        return if desc.array_size > 6 { 0x9009 } else { 0x8513 };
    }
    match (desc.array_size > 1, desc.samples > 1) {
        (false, false) => 0x0DE1, // GL_TEXTURE_2D
        (false, true) => 0x9100,  // GL_TEXTURE_2D_MULTISAMPLE
        (true, false) => 0x8C1A,  // GL_TEXTURE_2D_ARRAY
        (true, true) => 0x9102,   // GL_TEXTURE_2D_MULTISAMPLE_ARRAY
    }
}

/// The OpenGL internal format for a LibOVR format.
pub fn gl_format(format: i32) -> Option<u32> {
    Some(match format {
        // GL_RGBA8
        FORMAT_R8G8B8A8_UNORM | FORMAT_B8G8R8A8_UNORM | FORMAT_B8G8R8X8_UNORM => 0x8058,
        // GL_SRGB8_ALPHA8
        FORMAT_R8G8B8A8_UNORM_SRGB | FORMAT_B8G8R8A8_UNORM_SRGB | FORMAT_B8G8R8X8_UNORM_SRGB => {
            0x8C43
        }
        FORMAT_R16G16B16A16_FLOAT => 0x881A,   // GL_RGBA16F
        FORMAT_D16_UNORM => 0x81A5,            // GL_DEPTH_COMPONENT16
        FORMAT_D24_UNORM_S8_UINT => 0x88F0,    // GL_DEPTH24_STENCIL8
        FORMAT_D32_FLOAT => 0x8CAC,            // GL_DEPTH_COMPONENT32F
        FORMAT_D32_FLOAT_S8X24_UINT => 0x8CAD, // GL_DEPTH32F_STENCIL8
        FORMAT_BC1_UNORM => 0x83F1,            // GL_COMPRESSED_RGBA_S3TC_DXT1_EXT
        FORMAT_BC1_UNORM_SRGB => 0x8C4D,       // GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT1_EXT
        FORMAT_BC2_UNORM => 0x83F2,            // GL_COMPRESSED_RGBA_S3TC_DXT3_EXT
        FORMAT_BC2_UNORM_SRGB => 0x8C4E,       // GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT3_EXT
        FORMAT_BC3_UNORM => 0x83F3,            // GL_COMPRESSED_RGBA_S3TC_DXT5_EXT
        FORMAT_BC3_UNORM_SRGB => 0x8C4F,       // GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT5_EXT
        FORMAT_BC6H_UF16 => 0x8E8F,            // GL_COMPRESSED_RGB_BPTC_UNSIGNED_FLOAT
        FORMAT_BC6H_SF16 => 0x8E8E,            // GL_COMPRESSED_RGB_BPTC_SIGNED_FLOAT
        FORMAT_BC7_UNORM => 0x8E8C,            // GL_COMPRESSED_RGBA_BPTC_UNORM
        FORMAT_BC7_UNORM_SRGB => 0x8E8D,       // GL_COMPRESSED_SRGB_ALPHA_BPTC_UNORM
        FORMAT_R11G11B10_FLOAT => 0x8C3A,      // GL_R11F_G11F_B10F
        _ => return None,
    })
}

/// How OpenGL makes, reads and writes one of our textures: internal format, format, type and
/// bytes per texel. `view_format` is the one of an OpenGL [`SharePlan`] without blocks.
pub fn gl_transfer(view_format: u32) -> (u32, u32, u32, u32) {
    match view_format {
        // GL_RGBA, GL_UNSIGNED_BYTE
        DXGI_FORMAT_R8G8B8A8_UNORM => (0x8058, 0x1908, 0x1401, 4),
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => (0x8C43, 0x1908, 0x1401, 4),
        // GL_RGBA, GL_HALF_FLOAT
        DXGI_FORMAT_R16G16B16A16_FLOAT => (0x881A, 0x1908, 0x140B, 8),
        // GL_RGB, GL_UNSIGNED_INT_10F_11F_11F_REV
        DXGI_FORMAT_R11G11B10_FLOAT => (0x8C3A, 0x1907, 0x8C3B, 4),
        // GL_R32F, GL_RED, GL_FLOAT
        DXGI_FORMAT_R32_FLOAT => (0x822E, 0x1903, 0x1406, 4),
        _ => unreachable!("no share plan for OpenGL has the DXGI format {view_format}"),
    }
}

/// The `VkFormat` for a LibOVR format.
pub fn vk_format(format: i32) -> Option<i32> {
    Some(match format {
        FORMAT_R8G8B8A8_UNORM => 37,
        FORMAT_R8G8B8A8_UNORM_SRGB => 43,
        FORMAT_B8G8R8A8_UNORM => 44,
        FORMAT_B8G8R8A8_UNORM_SRGB => 50,
        // B8G8R8, as in Meta's runtime. Cards do not offer these two.
        FORMAT_B8G8R8X8_UNORM => 30,
        FORMAT_B8G8R8X8_UNORM_SRGB => 36,
        FORMAT_R16G16B16A16_FLOAT => 97,
        FORMAT_D16_UNORM => 124,
        FORMAT_D24_UNORM_S8_UINT => 129,
        FORMAT_D32_FLOAT => 126,
        FORMAT_D32_FLOAT_S8X24_UINT => 130,
        // In the order of LibOVR
        FORMAT_BC1_UNORM..=FORMAT_BC3_UNORM_SRGB => 133 + format - FORMAT_BC1_UNORM,
        FORMAT_BC6H_UF16..=FORMAT_BC7_UNORM_SRGB => 143 + format - FORMAT_BC6H_UF16,
        FORMAT_R11G11B10_FLOAT => 122,
        _ => return None,
    })
}

/// The `VkFormat` of one of our textures, from its view format and the LibOVR format of the chain.
pub fn vk_share_format(view_format: u32, format: i32) -> Option<i32> {
    match view_format {
        DXGI_FORMAT_R16_UNORM => Some(70),  // VK_FORMAT_R16_UNORM
        DXGI_FORMAT_R32_UINT => Some(98),   // VK_FORMAT_R32_UINT
        DXGI_FORMAT_R32_FLOAT => Some(100), // VK_FORMAT_R32_SFLOAT
        _ => vk_format(format),
    }
}

/// `VkImageCreateFlags` and `VkImageUsageFlags` of the game's images.
pub fn vk_image(desc: &TextureSwapChainDesc) -> (u32, u32) {
    let srgb = matches!(
        desc.format,
        FORMAT_R8G8B8A8_UNORM_SRGB | FORMAT_B8G8R8A8_UNORM_SRGB | FORMAT_B8G8R8X8_UNORM_SRGB
    );
    let mut flags = 0;
    if srgb || desc.misc_flags & TEXTURE_MISC_DX_TYPELESS != 0 {
        flags |= 0x8; // VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT
    }
    if desc.texture_type == TEXTURE_CUBE {
        // VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT. Meta leaves it out, which makes cube views illegal.
        flags |= 0x10;
    }
    // TRANSFER_SRC, TRANSFER_DST and SAMPLED for all
    let usage = match desc.format {
        FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT => 0x27, // DEPTH_STENCIL_ATTACHMENT
        FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB => 0x07,
        _ => 0x17, // COLOR_ATTACHMENT
    };
    (flags, usage)
}

/// Bytes of a block of 4 x 4 pixels in a BC format of LibOVR.
pub fn block_bytes(format: i32) -> u32 {
    if matches!(format, FORMAT_BC1_UNORM | FORMAT_BC1_UNORM_SRGB) {
        8
    } else {
        16
    }
}

/// What a game must enable in its Vulkan instance.
pub const INSTANCE_EXTENSIONS: &str = "VK_KHR_surface VK_KHR_external_memory_capabilities \
    VK_KHR_win32_surface VK_KHR_external_fence_capabilities \
    VK_KHR_external_semaphore_capabilities VK_KHR_get_physical_device_properties2";

/// What a game must enable in its Vulkan device.
pub const DEVICE_EXTENSIONS: &str = "VK_KHR_swapchain VK_KHR_external_memory \
    VK_KHR_external_memory_win32 VK_KHR_external_fence VK_KHR_external_fence_win32 \
    VK_KHR_external_semaphore VK_KHR_external_semaphore_win32 VK_KHR_get_memory_requirements2 \
    VK_KHR_dedicated_allocation";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionAnswer {
    pub code: OvrResult,
    /// The new value behind the size pointer; `None` when there is no pointer.
    pub size: Option<u32>,
    /// The text and its zero byte go into the game's buffer.
    pub write: bool,
}

/// Answers a question for a list of extensions. `size` is the value behind the size pointer, `None`
/// when that is NULL.
pub fn extension_answer(text: &str, has_buffer: bool, size: Option<u32>) -> ExtensionAnswer {
    let needed = text.len() as u32 + 1;
    let (code, write) = match size {
        None => (ERROR_INVALID_PARAMETER, false),
        Some(_) if !has_buffer => (SUCCESS, false),
        Some(size) if size < needed => (ERROR_INSUFFICIENT_ARRAY_SIZE, false),
        Some(_) => (SUCCESS, true),
    };
    ExtensionAnswer {
        code,
        size: size.map(|_| needed),
        write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APIS: [GameApi; 3] = [GameApi::D3D12, GameApi::OpenGl, GameApi::Vulkan];

    const COLOR: TextureSwapChainDesc = TextureSwapChainDesc {
        texture_type: TEXTURE_2D,
        format: FORMAT_R8G8B8A8_UNORM_SRGB,
        array_size: 1,
        width: 512,
        height: 256,
        mips: 1,
        samples: 1,
        static_image: 0,
        misc_flags: 0,
        bind_flags: TEXTURE_BIND_RENDER_TARGET,
    };
    const DEPTH: TextureSwapChainDesc = TextureSwapChainDesc {
        format: FORMAT_D32_FLOAT,
        bind_flags: TEXTURE_BIND_DEPTH_STENCIL,
        ..COLOR
    };
    const CUBE: TextureSwapChainDesc = TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6,
        height: 512,
        ..COLOR
    };

    fn shared(desc: TextureSwapChainDesc, api: GameApi) -> SharePlan {
        share_plan(&desc, &plan(Some(&desc)).unwrap(), api)
    }

    /// Every format that a chain can have, with the bind flags that fit.
    fn chains() -> impl Iterator<Item = TextureSwapChainDesc> {
        (FORMAT_R8G8B8A8_UNORM..=FORMAT_R11G11B10_FLOAT).map(|format| TextureSwapChainDesc {
            format,
            bind_flags: match format {
                FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT => TEXTURE_BIND_DEPTH_STENCIL,
                FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB => 0,
                _ => TEXTURE_BIND_RENDER_TARGET,
            },
            ..COLOR
        })
    }

    #[test]
    fn levels() {
        for (width, height, mips, expected) in [
            (1, 1, 0, 1),
            (512, 256, 0, 10),
            (256, 512, 0, 10),
            (511, 3, 0, 9),
            (16384, 1, 0, 15),
            (512, 256, 3, 3),
        ] {
            assert_eq!(mip_count(width, height, mips), expected);
        }

        let auto = TEXTURE_MISC_AUTO_GENERATE_MIPS;
        let color = |mips, samples, misc_flags| TextureSwapChainDesc {
            mips,
            samples,
            misc_flags,
            ..COLOR
        };
        let small_cube = TextureSwapChainDesc {
            width: 64,
            height: 64,
            mips: 0,
            misc_flags: auto,
            ..CUBE
        };
        let blocks = TextureSwapChainDesc {
            format: FORMAT_BC7_UNORM,
            bind_flags: 0,
            ..color(0, 1, 0)
        };
        for (desc, game_mips, mips) in [
            (color(0, 1, 0), 10, 10),
            (color(0, 1, auto), 10, 1),
            (color(3, 1, 0), 3, 3),
            (color(3, 1, auto), 3, 1),
            (color(0, 4, 0), 1, 1),
            (small_cube, 7, 1),
            (TextureSwapChainDesc { mips: 0, ..DEPTH }, 10, 1),
            (blocks, 10, 10),
        ] {
            for api in APIS {
                let share = shared(desc, api);
                assert_eq!((share.game_mips, share.mips), (game_mips, mips), "{desc:?}");
            }
        }
    }

    #[test]
    fn shared_colour_and_blocks() {
        for desc in chains() {
            let own = plan(Some(&desc)).unwrap();
            if own.is_depth {
                continue;
            }
            let blocks = (15..=24).contains(&desc.format);
            for api in APIS {
                let share = shared(desc, api);
                let expected = match (api, own.view_format) {
                    (GameApi::OpenGl, 87 | 88) => 28,
                    (GameApi::OpenGl, 91 | 93) => 29,
                    (_, format) => format,
                };
                assert_eq!(share.view_format, expected);
                assert_eq!(share.texture_format, expected);
                assert_eq!(share.content == Content::Blocks, blocks);
                assert_eq!(share.content == Content::Color, !blocks);
                assert_eq!(share.faces, 1);
            }
        }
        // The game's typeless texture still goes into a typed one.
        let typeless = TextureSwapChainDesc {
            misc_flags: TEXTURE_MISC_DX_TYPELESS,
            ..COLOR
        };
        let share = shared(typeless, GameApi::D3D12);
        assert_eq!((share.texture_format, share.view_format), (29, 29));
    }

    #[test]
    fn shared_depth() {
        use GameApi::*;
        for (format, api, samples, texture, view) in [
            (FORMAT_D16_UNORM, D3D12, 1, 53, 56),
            (FORMAT_D16_UNORM, D3D12, 4, 53, 56),
            (FORMAT_D16_UNORM, Vulkan, 1, 53, 56),
            (FORMAT_D16_UNORM, Vulkan, 4, 39, 41),
            (FORMAT_D16_UNORM, OpenGl, 1, 39, 41),
            (FORMAT_D24_UNORM_S8_UINT, D3D12, 1, 39, 42),
            (FORMAT_D24_UNORM_S8_UINT, D3D12, 4, 39, 42),
            (FORMAT_D24_UNORM_S8_UINT, Vulkan, 1, 39, 42),
            (FORMAT_D24_UNORM_S8_UINT, Vulkan, 2, 39, 41),
            (FORMAT_D24_UNORM_S8_UINT, OpenGl, 4, 39, 41),
            (FORMAT_D32_FLOAT, D3D12, 1, 39, 41),
            (FORMAT_D32_FLOAT, Vulkan, 4, 39, 41),
            (FORMAT_D32_FLOAT, OpenGl, 1, 39, 41),
            (FORMAT_D32_FLOAT_S8X24_UINT, D3D12, 4, 39, 41),
            (FORMAT_D32_FLOAT_S8X24_UINT, Vulkan, 1, 39, 41),
            (FORMAT_D32_FLOAT_S8X24_UINT, OpenGl, 1, 39, 41),
        ] {
            let share = shared(
                TextureSwapChainDesc {
                    format,
                    samples,
                    ..DEPTH
                },
                api,
            );
            assert_eq!(
                (share.texture_format, share.view_format),
                (texture, view),
                "{format} {api:?} {samples}"
            );
            assert_eq!(share.content, Content::Depth);
        }
    }

    #[test]
    fn faces() {
        for api in APIS {
            for array_size in [6, 12] {
                let share = shared(TextureSwapChainDesc { array_size, ..CUBE }, api);
                assert_eq!(share.faces, 6);
            }
            let depth_cube = TextureSwapChainDesc {
                format: FORMAT_D16_UNORM,
                bind_flags: TEXTURE_BIND_DEPTH_STENCIL,
                ..CUBE
            };
            assert_eq!(shared(depth_cube, api).faces, 0);
            let array = TextureSwapChainDesc {
                array_size: 6,
                ..COLOR
            };
            assert_eq!(shared(array, api).faces, 1);
        }
    }

    #[test]
    fn protected_types() {
        for texture_type in [i32::MIN, -1, 0, 1, 2, 5] {
            assert_eq!(check_type(texture_type), Ok(()));
        }
        assert_eq!(check_type(3), Err(-1025));
        assert_eq!(check_type(4), Err(-1025));
    }

    #[test]
    fn gl_refusals() {
        for desc in chains() {
            let expected = if (7..=9).contains(&desc.format) {
                Some(-1005)
            } else {
                None
            };
            assert_eq!(gl_desc(&desc).err(), expected, "{desc:?}");
        }
        for (misc_flags, bind_flags, fine) in [
            (0, 0, true),
            (TEXTURE_MISC_ALLOW_GENERATE_MIPS, 1, true),
            (TEXTURE_MISC_AUTO_GENERATE_MIPS, 1, true),
            (TEXTURE_MISC_DX_TYPELESS, 1, false),
            (0, TEXTURE_BIND_UNORDERED_ACCESS, false),
            (0, TEXTURE_BIND_UNORDERED_ACCESS | 1, false),
            (0, 8, false),
            // Left to the checks that all APIs share
            (0, TEXTURE_BIND_DEPTH_STENCIL, true),
        ] {
            let desc = TextureSwapChainDesc {
                misc_flags,
                bind_flags,
                ..COLOR
            };
            let expected = if fine { Ok(desc) } else { Err(-1005) };
            assert_eq!(gl_desc(&desc), expected);
        }
        let cube = TextureSwapChainDesc {
            format: FORMAT_B8G8R8A8_UNORM_SRGB,
            misc_flags: TEXTURE_MISC_DX_TYPELESS,
            bind_flags: TEXTURE_BIND_UNORDERED_ACCESS,
            ..CUBE
        };
        assert_eq!(gl_desc(&cube), Ok(cube));
    }

    #[test]
    fn gl_depth_flags_are_rewritten() {
        for format in FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT {
            for bind_flags in [0, 1, 4, 5] {
                let desc = TextureSwapChainDesc {
                    format,
                    bind_flags,
                    misc_flags: TEXTURE_MISC_ALLOW_GENERATE_MIPS
                        | TEXTURE_MISC_PROTECTED_CONTENT
                        | TEXTURE_MISC_AUTO_GENERATE_MIPS,
                    ..COLOR
                };
                assert_eq!(gl_desc(&desc), Ok(TextureSwapChainDesc { format, ..DEPTH }));
            }
        }
        let cube = TextureSwapChainDesc {
            format: FORMAT_D16_UNORM,
            misc_flags: TEXTURE_MISC_DX_TYPELESS | TEXTURE_MISC_AUTO_GENERATE_MIPS,
            ..CUBE
        };
        let desc = gl_desc(&cube).unwrap();
        assert_eq!((desc.misc_flags, desc.bind_flags), (1, 4));
    }

    #[test]
    fn gl_targets() {
        for (base, array_size, samples, target) in [
            (COLOR, 1, 0, 0x0DE1),
            (COLOR, 1, 1, 0x0DE1),
            (COLOR, 1, 2, 0x9100),
            (COLOR, 2, 1, 0x8C1A),
            (COLOR, 6, 1, 0x8C1A),
            (COLOR, 2, 4, 0x9102),
            (CUBE, 6, 1, 0x8513),
            (CUBE, 12, 1, 0x9009),
        ] {
            let desc = TextureSwapChainDesc {
                array_size,
                samples,
                ..base
            };
            assert_eq!(gl_target(&desc), target, "{desc:?}");
        }
    }

    #[test]
    fn format_numbers() {
        for (format, gl, vk) in [
            (4, 0x8058, 37),
            (5, 0x8C43, 43),
            (6, 0x8058, 44),
            (7, 0x8C43, 50),
            (8, 0x8058, 30),
            (9, 0x8C43, 36),
            (10, 0x881A, 97),
            (11, 0x81A5, 124),
            (12, 0x88F0, 129),
            (13, 0x8CAC, 126),
            (14, 0x8CAD, 130),
            (15, 0x83F1, 133),
            (16, 0x8C4D, 134),
            (17, 0x83F2, 135),
            (18, 0x8C4E, 136),
            (19, 0x83F3, 137),
            (20, 0x8C4F, 138),
            (21, 0x8E8F, 143),
            (22, 0x8E8E, 144),
            (23, 0x8E8C, 145),
            (24, 0x8E8D, 146),
            (25, 0x8C3A, 122),
        ] {
            assert_eq!(gl_format(format), Some(gl), "{format}");
            assert_eq!(vk_format(format), Some(vk), "{format}");
        }
        for format in [i32::MIN, -1, 0, 1, 2, 3, 26, 27, 28, i32::MAX] {
            assert_eq!((gl_format(format), vk_format(format)), (None, None));
        }
    }

    #[test]
    fn gl_transfers() {
        for (view_format, expected) in [
            (28, (0x8058, 0x1908, 0x1401, 4)),
            (29, (0x8C43, 0x1908, 0x1401, 4)),
            (10, (0x881A, 0x1908, 0x140B, 8)),
            (26, (0x8C3A, 0x1907, 0x8C3B, 4)),
            (41, (0x822E, 0x1903, 0x1406, 4)),
        ] {
            assert_eq!(gl_transfer(view_format), expected);
        }
        // Every plan has one, and colour keeps the format of the game's texture.
        for desc in chains() {
            let share = shared(desc, GameApi::OpenGl);
            if share.content != Content::Blocks {
                let (internal, ..) = gl_transfer(share.view_format);
                if share.content == Content::Color {
                    assert_eq!(Some(internal), gl_format(desc.format));
                }
            }
        }
    }

    #[test]
    fn vulkan_formats_of_our_textures() {
        assert_eq!(vk_share_format(56, FORMAT_D16_UNORM), Some(70));
        assert_eq!(vk_share_format(42, FORMAT_D24_UNORM_S8_UINT), Some(98));
        assert_eq!(vk_share_format(41, FORMAT_D32_FLOAT), Some(100));
        assert_eq!(vk_share_format(41, FORMAT_D16_UNORM), Some(100));
        for desc in chains() {
            let share = shared(desc, GameApi::Vulkan);
            if share.content != Content::Depth {
                assert_eq!(
                    vk_share_format(share.view_format, desc.format),
                    vk_format(desc.format)
                );
            }
        }
        assert_eq!(vk_share_format(28, 0), None);
    }

    #[test]
    fn vulkan_flags_and_usage() {
        for desc in chains() {
            let usage = match desc.format {
                11..=14 => 0x27,
                15..=24 => 0x07,
                _ => 0x17,
            };
            let flags = if matches!(desc.format, 5 | 7 | 9) {
                0x8
            } else {
                0
            };
            assert_eq!(vk_image(&desc), (flags, usage), "{desc:?}");
            let typeless = TextureSwapChainDesc {
                misc_flags: TEXTURE_MISC_DX_TYPELESS,
                ..desc
            };
            assert_eq!(vk_image(&typeless), (0x8, usage));
        }
        assert_eq!(vk_image(&CUBE), (0x18, 0x17));
        let cube = TextureSwapChainDesc {
            format: FORMAT_BC7_UNORM_SRGB,
            ..CUBE
        };
        assert_eq!(vk_image(&cube), (0x10, 0x07));
    }

    #[test]
    fn blocks() {
        for format in FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB {
            let expected = if format <= 16 { 8 } else { 16 };
            assert_eq!(block_bytes(format), expected);
        }
    }

    #[test]
    fn extension_lists() {
        for (text, size, names) in [(INSTANCE_EXTENSIONS, 185, 6), (DEVICE_EXTENSIONS, 237, 9)] {
            assert_eq!(text.len() + 1, size as usize);
            // One space between the names, none around them.
            assert_eq!(text.split(' ').count(), names);
            assert!(text.split(' ').all(|name| name.starts_with("VK_KHR_")));

            let answer = |code, size, write| ExtensionAnswer { code, size, write };
            for has_buffer in [false, true] {
                assert_eq!(
                    extension_answer(text, has_buffer, None),
                    answer(-1005, None, false)
                );
            }
            for given in [0, size - 1, size, u32::MAX] {
                assert_eq!(
                    extension_answer(text, false, Some(given)),
                    answer(0, Some(size), false)
                );
            }
            for given in [0, size - 1] {
                assert_eq!(
                    extension_answer(text, true, Some(given)),
                    answer(-1016, Some(size), false)
                );
            }
            for given in [size, size + 1, u32::MAX] {
                assert_eq!(
                    extension_answer(text, true, Some(given)),
                    answer(0, Some(size), true)
                );
            }
        }
    }

    #[test]
    fn names() {
        assert_eq!(APIS.map(GameApi::name), ["Direct3D 12", "OpenGL", "Vulkan"]);
    }
}
