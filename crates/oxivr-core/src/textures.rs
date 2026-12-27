//! Texture chain rules: from a LibOVR description to a D3D11 texture, the ring of buffers and
//! the meaning of an image wait result.
//!
//! The DXGI, D3D11 and OpenXR numbers are written here, so this file needs no Windows crate.

use crate::abi::*;

pub const DXGI_FORMAT_R16G16B16A16_TYPELESS: u32 = 9;
pub const DXGI_FORMAT_R16G16B16A16_FLOAT: u32 = 10;
pub const DXGI_FORMAT_R32G8X24_TYPELESS: u32 = 19;
pub const DXGI_FORMAT_D32_FLOAT_S8X24_UINT: u32 = 20;
pub const DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS: u32 = 21;
pub const DXGI_FORMAT_R11G11B10_FLOAT: u32 = 26;
pub const DXGI_FORMAT_R8G8B8A8_TYPELESS: u32 = 27;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_FORMAT_R8G8B8A8_UNORM_SRGB: u32 = 29;
pub const DXGI_FORMAT_R32_TYPELESS: u32 = 39;
pub const DXGI_FORMAT_D32_FLOAT: u32 = 40;
pub const DXGI_FORMAT_R32_FLOAT: u32 = 41;
pub const DXGI_FORMAT_R24G8_TYPELESS: u32 = 44;
pub const DXGI_FORMAT_D24_UNORM_S8_UINT: u32 = 45;
pub const DXGI_FORMAT_R24_UNORM_X8_TYPELESS: u32 = 46;
pub const DXGI_FORMAT_R16_TYPELESS: u32 = 53;
pub const DXGI_FORMAT_D16_UNORM: u32 = 55;
pub const DXGI_FORMAT_R16_UNORM: u32 = 56;
pub const DXGI_FORMAT_BC1_TYPELESS: u32 = 70;
pub const DXGI_FORMAT_BC1_UNORM: u32 = 71;
pub const DXGI_FORMAT_BC1_UNORM_SRGB: u32 = 72;
pub const DXGI_FORMAT_BC2_TYPELESS: u32 = 73;
pub const DXGI_FORMAT_BC2_UNORM: u32 = 74;
pub const DXGI_FORMAT_BC2_UNORM_SRGB: u32 = 75;
pub const DXGI_FORMAT_BC3_TYPELESS: u32 = 76;
pub const DXGI_FORMAT_BC3_UNORM: u32 = 77;
pub const DXGI_FORMAT_BC3_UNORM_SRGB: u32 = 78;
pub const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
pub const DXGI_FORMAT_B8G8R8X8_UNORM: u32 = 88;
pub const DXGI_FORMAT_B8G8R8A8_TYPELESS: u32 = 90;
pub const DXGI_FORMAT_B8G8R8A8_UNORM_SRGB: u32 = 91;
pub const DXGI_FORMAT_B8G8R8X8_TYPELESS: u32 = 92;
pub const DXGI_FORMAT_B8G8R8X8_UNORM_SRGB: u32 = 93;
pub const DXGI_FORMAT_BC6H_TYPELESS: u32 = 94;
pub const DXGI_FORMAT_BC6H_UF16: u32 = 95;
pub const DXGI_FORMAT_BC6H_SF16: u32 = 96;
pub const DXGI_FORMAT_BC7_TYPELESS: u32 = 97;
pub const DXGI_FORMAT_BC7_UNORM: u32 = 98;
pub const DXGI_FORMAT_BC7_UNORM_SRGB: u32 = 99;

pub const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
pub const D3D11_BIND_RENDER_TARGET: u32 = 0x20;
pub const D3D11_BIND_DEPTH_STENCIL: u32 = 0x40;
pub const D3D11_BIND_UNORDERED_ACCESS: u32 = 0x80;
pub const D3D11_RESOURCE_MISC_GENERATE_MIPS: u32 = 0x1;
pub const D3D11_RESOURCE_MISC_TEXTURECUBE: u32 = 0x4;

/// What to create for a [`TextureSwapChainDesc`]. Width, height and sample count are used as the
/// description gives them. Negative numbers and samples below 1 are not checked here, because
/// LibOVR leaves them to `CreateTexture2D` too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexturePlan {
    /// DXGI format in which the texture is read, and the one of an MSAA resolve.
    pub view_format: u32,
    /// DXGI format of the texture itself.
    pub texture_format: u32,
    pub array_size: u32,
    /// 0 asks D3D11 for a full mip chain.
    pub mips: u32,
    /// `D3D11_BIND_*`
    pub bind_flags: u32,
    /// `D3D11_RESOURCE_MISC_*`
    pub misc_flags: u32,
    pub is_depth: bool,
    pub cube: bool,
    /// The picture is read from a private copy, because the texture lacks mips or has more than
    /// one sample.
    pub copy: bool,
    /// The copy gets a full mip chain.
    pub auto_mips: bool,
    /// Number of textures in the ring.
    pub length: usize,
}

/// Checks a game's description; `None` stands for a NULL pointer.
pub fn plan(desc: Option<&TextureSwapChainDesc>) -> Result<TexturePlan, OvrResult> {
    let desc = desc.ok_or(ERROR_INVALID_PARAMETER)?;
    let misc = |flag| desc.misc_flags & flag != 0;
    let bind = |flag| desc.bind_flags & flag != 0;
    let typeless = misc(TEXTURE_MISC_DX_TYPELESS);
    let render_target = bind(TEXTURE_BIND_RENDER_TARGET);
    let depth_stencil = bind(TEXTURE_BIND_DEPTH_STENCIL);
    let is_depth = matches!(desc.format, FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT);
    let compressed = matches!(desc.format, FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB);
    let cube = desc.texture_type == TEXTURE_CUBE;
    let auto_mips = misc(TEXTURE_MISC_AUTO_GENERATE_MIPS);

    let array_fits = if cube {
        (6..=2048).contains(&desc.array_size) && desc.array_size % 6 == 0 && desc.samples == 1
    } else {
        (1..=2048).contains(&desc.array_size)
    };
    if !matches!(desc.texture_type, TEXTURE_2D | TEXTURE_CUBE)
        || desc.width == 0
        || desc.height == 0
        || (misc(TEXTURE_MISC_ALLOW_GENERATE_MIPS) && !render_target)
        || (compressed && (desc.bind_flags != 0 || desc.samples > 1))
        || (typeless && !has_typeless(desc.format))
        || !array_fits
        || desc.samples > 8
    {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let formats = dxgi_formats(desc.format).ok_or(ERROR_INVALID_PARAMETER)?;
    if depth_stencil && !is_depth {
        return Err(ERROR_INITIALIZE);
    }
    if (depth_stencil && render_target) || (auto_mips && (compressed || depth_stencil)) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if misc(TEXTURE_MISC_PROTECTED_CONTENT) {
        return Err(ERROR_CONTENT_PROTECTION_NOT_AVAILABLE);
    }

    let mut bind_flags = D3D11_BIND_SHADER_RESOURCE;
    if render_target {
        bind_flags |= D3D11_BIND_RENDER_TARGET;
    }
    if bind(TEXTURE_BIND_UNORDERED_ACCESS) {
        bind_flags |= D3D11_BIND_UNORDERED_ACCESS;
    }
    if depth_stencil {
        bind_flags |= D3D11_BIND_DEPTH_STENCIL;
    }
    let mut misc_flags = 0;
    if misc(TEXTURE_MISC_ALLOW_GENERATE_MIPS) {
        misc_flags |= D3D11_RESOURCE_MISC_GENERATE_MIPS;
    }
    if cube {
        misc_flags |= D3D11_RESOURCE_MISC_TEXTURECUBE;
    }
    Ok(TexturePlan {
        view_format: formats.shader,
        // D3D11 refuses a D format together with shader-resource binding.
        texture_format: if typeless || depth_stencil {
            formats.typeless
        } else {
            formats.exact
        },
        array_size: desc.array_size as u32,
        mips: if desc.samples > 1 {
            1
        } else {
            desc.mips as u32
        },
        bind_flags,
        misc_flags,
        is_depth,
        cube,
        copy: auto_mips || (!is_depth && desc.samples > 1),
        auto_mips,
        length: if desc.static_image != 0 { 1 } else { 3 },
    })
}

/// Formats without a typeless DXGI group.
fn has_typeless(format: i32) -> bool {
    !matches!(format, FORMAT_R11G11B10_FLOAT | FORMAT_B8G8R8_UNORM)
}

/// The DXGI formats for one LibOVR format.
struct DxgiFormats {
    exact: u32,
    typeless: u32,
    /// The one in which a shader reads the texture; it differs from `exact` for depth.
    shader: u32,
}

/// `None` for unknown formats and for those that LibOVR refuses on PC.
fn dxgi_formats(format: i32) -> Option<DxgiFormats> {
    let (exact, typeless, shader) = match format {
        FORMAT_R8G8B8A8_UNORM => (
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        ),
        FORMAT_R8G8B8A8_UNORM_SRGB => (
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        ),
        FORMAT_B8G8R8A8_UNORM => (
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_TYPELESS,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        ),
        FORMAT_B8G8R8A8_UNORM_SRGB => (
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            DXGI_FORMAT_B8G8R8A8_TYPELESS,
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
        ),
        FORMAT_B8G8R8X8_UNORM => (
            DXGI_FORMAT_B8G8R8X8_UNORM,
            DXGI_FORMAT_B8G8R8X8_TYPELESS,
            DXGI_FORMAT_B8G8R8X8_UNORM,
        ),
        FORMAT_B8G8R8X8_UNORM_SRGB => (
            DXGI_FORMAT_B8G8R8X8_UNORM_SRGB,
            DXGI_FORMAT_B8G8R8X8_TYPELESS,
            DXGI_FORMAT_B8G8R8X8_UNORM_SRGB,
        ),
        FORMAT_R16G16B16A16_FLOAT => (
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R16G16B16A16_TYPELESS,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
        ),
        // It has no typeless group; `has_typeless` guards the combination.
        FORMAT_R11G11B10_FLOAT => (
            DXGI_FORMAT_R11G11B10_FLOAT,
            DXGI_FORMAT_R11G11B10_FLOAT,
            DXGI_FORMAT_R11G11B10_FLOAT,
        ),
        FORMAT_D16_UNORM => (
            DXGI_FORMAT_D16_UNORM,
            DXGI_FORMAT_R16_TYPELESS,
            DXGI_FORMAT_R16_UNORM,
        ),
        FORMAT_D24_UNORM_S8_UINT => (
            DXGI_FORMAT_D24_UNORM_S8_UINT,
            DXGI_FORMAT_R24G8_TYPELESS,
            DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        ),
        FORMAT_D32_FLOAT => (
            DXGI_FORMAT_D32_FLOAT,
            DXGI_FORMAT_R32_TYPELESS,
            DXGI_FORMAT_R32_FLOAT,
        ),
        FORMAT_D32_FLOAT_S8X24_UINT => (
            DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            DXGI_FORMAT_R32G8X24_TYPELESS,
            DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        ),
        FORMAT_BC1_UNORM => (
            DXGI_FORMAT_BC1_UNORM,
            DXGI_FORMAT_BC1_TYPELESS,
            DXGI_FORMAT_BC1_UNORM,
        ),
        FORMAT_BC1_UNORM_SRGB => (
            DXGI_FORMAT_BC1_UNORM_SRGB,
            DXGI_FORMAT_BC1_TYPELESS,
            DXGI_FORMAT_BC1_UNORM_SRGB,
        ),
        FORMAT_BC2_UNORM => (
            DXGI_FORMAT_BC2_UNORM,
            DXGI_FORMAT_BC2_TYPELESS,
            DXGI_FORMAT_BC2_UNORM,
        ),
        FORMAT_BC2_UNORM_SRGB => (
            DXGI_FORMAT_BC2_UNORM_SRGB,
            DXGI_FORMAT_BC2_TYPELESS,
            DXGI_FORMAT_BC2_UNORM_SRGB,
        ),
        FORMAT_BC3_UNORM => (
            DXGI_FORMAT_BC3_UNORM,
            DXGI_FORMAT_BC3_TYPELESS,
            DXGI_FORMAT_BC3_UNORM,
        ),
        FORMAT_BC3_UNORM_SRGB => (
            DXGI_FORMAT_BC3_UNORM_SRGB,
            DXGI_FORMAT_BC3_TYPELESS,
            DXGI_FORMAT_BC3_UNORM_SRGB,
        ),
        FORMAT_BC6H_UF16 => (
            DXGI_FORMAT_BC6H_UF16,
            DXGI_FORMAT_BC6H_TYPELESS,
            DXGI_FORMAT_BC6H_UF16,
        ),
        FORMAT_BC6H_SF16 => (
            DXGI_FORMAT_BC6H_SF16,
            DXGI_FORMAT_BC6H_TYPELESS,
            DXGI_FORMAT_BC6H_SF16,
        ),
        FORMAT_BC7_UNORM => (
            DXGI_FORMAT_BC7_UNORM,
            DXGI_FORMAT_BC7_TYPELESS,
            DXGI_FORMAT_BC7_UNORM,
        ),
        FORMAT_BC7_UNORM_SRGB => (
            DXGI_FORMAT_BC7_UNORM_SRGB,
            DXGI_FORMAT_BC7_TYPELESS,
            DXGI_FORMAT_BC7_UNORM_SRGB,
        ),
        _ => return None,
    };
    Some(DxgiFormats {
        exact,
        typeless,
        shader,
    })
}

/// The view format and the texture format of a mirror texture. Its size is left to
/// `CreateTexture2D`.
pub fn mirror_plan(desc: &MirrorTextureDesc) -> Result<(u32, u32), OvrResult> {
    let typeless = desc.misc_flags & TEXTURE_MISC_DX_TYPELESS != 0;
    if desc.misc_flags & !TEXTURE_MISC_DX_TYPELESS != 0 || (typeless && !has_typeless(desc.format))
    {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // Direct3D cannot render colour into the depth and compressed formats.
    if matches!(desc.format, FORMAT_D16_UNORM..=FORMAT_BC7_UNORM_SRGB) {
        return Err(ERROR_INITIALIZE);
    }
    let formats = dxgi_formats(desc.format).ok_or(ERROR_INITIALIZE)?;
    let texture = if typeless {
        formats.typeless
    } else {
        formats.exact
    };
    Ok((formats.exact, texture))
}

/// Which buffer of a chain the game draws into and which one is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    /// 1 for a static image, which cannot be committed again after a frame used it.
    pub len: usize,
    pub current: usize,
    /// The buffer of the last commit; `None` before the first one.
    pub committed: Option<usize>,
    /// No frame has shown the last commit yet.
    pub pending: bool,
    /// Number of commits so far.
    pub commits: u64,
}

impl Ring {
    /// `len` comes from [`TexturePlan::length`] and is never 0.
    pub fn new(len: usize) -> Self {
        Self {
            len,
            current: 0,
            committed: None,
            pending: false,
            commits: 0,
        }
    }

    pub fn commit(&mut self) -> Result<(), OvrResult> {
        if self.len == 1 && self.committed.is_some() && !self.pending {
            return Err(ERROR_TEXTURE_SWAP_CHAIN_FULL);
        }
        self.commits += 1;
        self.committed = Some(self.current);
        self.pending = true;
        self.current = (self.current + 1) % self.len;
        Ok(())
    }

    /// A frame has shown the chain as it was after `commits` commits. A commit that came during
    /// that frame stays pending.
    pub fn shown(&mut self, commits: u64) {
        if self.commits == commits {
            self.pending = false;
        }
    }

    /// Turns a game's buffer index into a checked one. -1 is LibOVR's documented value for "the
    /// buffer at the current index".
    pub fn buffer_index(&self, index: i32) -> Result<usize, OvrResult> {
        if index == -1 {
            return Ok(self.current);
        }
        usize::try_from(index)
            .ok()
            .filter(|&index| index < self.len)
            .ok_or(ERROR_INVALID_PARAMETER)
    }
}

/// What a result of `xrWaitSwapchainImage` means for the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageWait {
    Ready,
    /// The time limit passed; the image must not be written or released.
    Stalled,
    Failed,
}

pub fn image_wait(xr_result: i32) -> ImageWait {
    match xr_result {
        // XR_SUCCESS, XR_SESSION_LOSS_PENDING
        0 | 3 => ImageWait::Ready,
        // XR_TIMEOUT_EXPIRED is a success code in OpenXR, but the image is not ours yet.
        1 => ImageWait::Stalled,
        _ => ImageWait::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn planned(desc: TextureSwapChainDesc) -> TexturePlan {
        plan(Some(&desc)).unwrap()
    }

    /// The error for `base` after `change`.
    fn error(base: TextureSwapChainDesc, change: impl FnOnce(&mut TextureSwapChainDesc)) -> i32 {
        let mut desc = base;
        change(&mut desc);
        plan(Some(&desc)).expect_err(&format!("{desc:?}"))
    }

    #[test]
    fn invalid_descriptions() {
        assert_eq!(plan(None), Err(-1005));
        for texture_type in [-1, 1, 3] {
            assert_eq!(error(COLOR, |d| d.texture_type = texture_type), -1005);
        }
        for format in [i32::MIN, -1, 0, 1, 2, 3, 26, 27, 28, i32::MAX] {
            assert_eq!(error(COLOR, |d| d.format = format), -1005);
        }
        assert_eq!(error(COLOR, |d| d.width = 0), -1005);
        assert_eq!(error(COLOR, |d| d.height = 0), -1005);
        assert_eq!(error(COLOR, |d| d.samples = 9), -1005);
        for array_size in [-1, 0, 2049] {
            assert_eq!(error(COLOR, |d| d.array_size = array_size), -1005);
        }
    }

    #[test]
    fn negative_numbers_are_left_to_direct3d() {
        for number in [i32::MIN, -1] {
            for change in [
                (|d, n| d.width = n) as fn(&mut TextureSwapChainDesc, i32),
                |d, n| d.height = n,
                |d, n| d.samples = n,
            ] {
                let mut desc = COLOR;
                change(&mut desc, number);
                assert!(plan(Some(&desc)).is_ok(), "{desc:?}");
            }
            // More mips than any texture can have, so `CreateTexture2D` fails.
            let mips = planned(TextureSwapChainDesc {
                mips: number,
                ..COLOR
            })
            .mips;
            assert!(mips > 1000);
        }
        planned(TextureSwapChainDesc {
            samples: 0,
            ..COLOR
        });
    }

    #[test]
    fn invalid_flags() {
        let both = TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_DEPTH_STENCIL;
        assert_eq!(error(COLOR, |d| d.bind_flags = both), -3000);
        assert_eq!(error(DEPTH, |d| d.bind_flags = both), -1005);
        assert_eq!(
            error(COLOR, |d| d.bind_flags = TEXTURE_BIND_DEPTH_STENCIL),
            -3000
        );
        let allow = TEXTURE_MISC_ALLOW_GENERATE_MIPS;
        assert_eq!(error(DEPTH, |d| d.misc_flags = allow), -1005);
        assert_eq!(
            error(COLOR, |d| (d.misc_flags, d.bind_flags) = (allow, 0)),
            -1005
        );
        assert_eq!(
            error(DEPTH, |d| d.misc_flags = TEXTURE_MISC_AUTO_GENERATE_MIPS),
            -1005
        );
        assert_eq!(
            error(COLOR, |d| {
                d.format = FORMAT_R11G11B10_FLOAT;
                d.misc_flags = TEXTURE_MISC_DX_TYPELESS;
            }),
            -1005
        );
    }

    #[test]
    fn first_fault_wins() {
        let depth_stencil = TEXTURE_BIND_DEPTH_STENCIL;
        // The colour format with a depth binding alone gives -3000.
        for change in [
            (|d| d.width = 0) as fn(&mut TextureSwapChainDesc),
            |d| d.samples = 9,
            |d| d.array_size = 0,
            |d| d.misc_flags = TEXTURE_MISC_ALLOW_GENERATE_MIPS,
            |d| d.format = FORMAT_B4G4R4A4_UNORM,
            |d| d.format = FORMAT_BC1_UNORM,
        ] {
            let code = error(COLOR, |d| {
                d.bind_flags = depth_stencil;
                change(d);
            });
            assert_eq!(code, -1005);
        }
        let auto = TEXTURE_MISC_AUTO_GENERATE_MIPS;
        assert_eq!(
            error(COLOR, |d| (d.bind_flags, d.misc_flags) =
                (depth_stencil, auto)),
            -3000
        );
        let protected = TEXTURE_MISC_PROTECTED_CONTENT;
        assert_eq!(error(DEPTH, |d| d.misc_flags = auto | protected), -1005);
        assert_eq!(
            error(COLOR, |d| (d.bind_flags, d.misc_flags) =
                (depth_stencil, protected)),
            -3000
        );
    }

    #[test]
    fn protected_content() {
        assert_eq!(
            error(COLOR, |d| d.misc_flags = TEXTURE_MISC_PROTECTED_CONTENT),
            -6005
        );
    }

    #[test]
    fn compressed_formats() {
        for (format, exact, typeless) in [
            (FORMAT_BC1_UNORM, 71, 70),
            (FORMAT_BC1_UNORM_SRGB, 72, 70),
            (FORMAT_BC2_UNORM, 74, 73),
            (FORMAT_BC2_UNORM_SRGB, 75, 73),
            (FORMAT_BC3_UNORM, 77, 76),
            (FORMAT_BC3_UNORM_SRGB, 78, 76),
            (FORMAT_BC6H_UF16, 95, 94),
            (FORMAT_BC6H_SF16, 96, 94),
            (FORMAT_BC7_UNORM, 98, 97),
            (FORMAT_BC7_UNORM_SRGB, 99, 97),
        ] {
            let desc = TextureSwapChainDesc {
                format,
                bind_flags: 0,
                ..COLOR
            };
            let plan = planned(desc);
            assert_eq!((plan.view_format, plan.texture_format), (exact, exact));
            assert!(!plan.is_depth);
            let plan = planned(TextureSwapChainDesc {
                misc_flags: TEXTURE_MISC_DX_TYPELESS,
                ..desc
            });
            assert_eq!((plan.view_format, plan.texture_format), (exact, typeless));

            for flag in [
                TEXTURE_BIND_RENDER_TARGET,
                TEXTURE_BIND_UNORDERED_ACCESS,
                TEXTURE_BIND_DEPTH_STENCIL,
            ] {
                assert_eq!(error(desc, |d| d.bind_flags = flag), -1005);
            }
            assert_eq!(error(desc, |d| d.samples = 2), -1005);
            assert_eq!(
                error(desc, |d| d.misc_flags = TEXTURE_MISC_AUTO_GENERATE_MIPS),
                -1005
            );
        }
    }

    #[test]
    fn cubes() {
        let cube = TextureSwapChainDesc {
            texture_type: TEXTURE_CUBE,
            array_size: 6,
            ..COLOR
        };
        for array_size in [6, 12, 2046] {
            let plan = planned(TextureSwapChainDesc { array_size, ..cube });
            assert_eq!(plan.array_size, array_size as u32);
            assert_eq!(plan.misc_flags, 4);
            assert!(plan.cube);
        }
        for array_size in [-6, 0, 1, 5, 7, 2048, 2052] {
            assert_eq!(error(cube, |d| d.array_size = array_size), -1005);
        }
        for samples in [-1, 0, 2] {
            assert_eq!(error(cube, |d| d.samples = samples), -1005);
        }
    }

    #[test]
    fn whole_plan() {
        assert_eq!(
            planned(TextureSwapChainDesc {
                array_size: 2048,
                mips: 4,
                misc_flags: TEXTURE_MISC_ALLOW_GENERATE_MIPS,
                bind_flags: TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_UNORDERED_ACCESS,
                ..COLOR
            }),
            TexturePlan {
                view_format: 29,
                texture_format: 29,
                array_size: 2048,
                mips: 4,
                bind_flags: 0x8 | 0x20 | 0x80,
                misc_flags: 1,
                is_depth: false,
                cube: false,
                copy: false,
                auto_mips: false,
                length: 3,
            }
        );
        let minimal = planned(TextureSwapChainDesc {
            static_image: 1,
            bind_flags: 0,
            misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
            ..COLOR
        });
        assert_eq!(minimal.length, 1);
        assert_eq!(minimal.bind_flags, 0x8);
        assert_eq!(minimal.misc_flags, 0);
        assert!(minimal.copy && minimal.auto_mips);
    }

    #[test]
    fn multisampled_colour_is_copied() {
        for (base, samples, copy) in [(COLOR, 1, false), (COLOR, 4, true), (DEPTH, 4, false)] {
            let plan = planned(TextureSwapChainDesc { samples, ..base });
            assert_eq!((plan.copy, plan.auto_mips), (copy, false));
        }
    }

    #[test]
    fn mirror_formats() {
        let mirror = |format, misc_flags| {
            mirror_plan(&MirrorTextureDesc {
                format,
                width: 0,
                height: -1,
                misc_flags,
                options: 0,
            })
        };
        let typeless = TEXTURE_MISC_DX_TYPELESS;
        assert_eq!(mirror(FORMAT_R8G8B8A8_UNORM_SRGB, 0), Ok((29, 29)));
        assert_eq!(mirror(FORMAT_R8G8B8A8_UNORM_SRGB, typeless), Ok((29, 27)));
        assert_eq!(mirror(FORMAT_R11G11B10_FLOAT, 0), Ok((26, 26)));
        for format in [FORMAT_R11G11B10_FLOAT, FORMAT_B8G8R8_UNORM] {
            assert_eq!(mirror(format, typeless), Err(-1005));
        }
        for flag in [
            TEXTURE_MISC_ALLOW_GENERATE_MIPS,
            TEXTURE_MISC_PROTECTED_CONTENT,
            TEXTURE_MISC_AUTO_GENERATE_MIPS,
            16,
        ] {
            assert_eq!(mirror(FORMAT_R8G8B8A8_UNORM, flag), Err(-1005));
            assert_eq!(mirror(FORMAT_BC1_UNORM, flag | typeless), Err(-1005));
        }
        for format in (FORMAT_D16_UNORM..=FORMAT_BC7_UNORM_SRGB).chain([-1, 0, 1, 2, 3, 26, 27]) {
            assert_eq!(mirror(format, 0), Err(-3000));
        }
    }

    #[test]
    fn mips() {
        let mips = |mips, samples| {
            planned(TextureSwapChainDesc {
                mips,
                samples,
                ..COLOR
            })
            .mips
        };
        assert_eq!(mips(0, 1), 0);
        assert_eq!(mips(5, 1), 5);
        assert_eq!(mips(0, 4), 1);
        assert_eq!(mips(5, 8), 1);
    }

    #[test]
    fn colour_formats() {
        for (format, exact, typeless) in [
            (FORMAT_R8G8B8A8_UNORM, 28, 27),
            (FORMAT_R8G8B8A8_UNORM_SRGB, 29, 27),
            (FORMAT_B8G8R8A8_UNORM, 87, 90),
            (FORMAT_B8G8R8A8_UNORM_SRGB, 91, 90),
            (FORMAT_B8G8R8X8_UNORM, 88, 92),
            (FORMAT_B8G8R8X8_UNORM_SRGB, 93, 92),
            (FORMAT_R16G16B16A16_FLOAT, 10, 9),
        ] {
            let desc = TextureSwapChainDesc { format, ..COLOR };
            let plan = planned(desc);
            assert_eq!((plan.view_format, plan.texture_format), (exact, exact));
            let plan = planned(TextureSwapChainDesc {
                misc_flags: TEXTURE_MISC_DX_TYPELESS,
                ..desc
            });
            assert_eq!((plan.view_format, plan.texture_format), (exact, typeless));
            assert!(!plan.is_depth);
        }
        let plan = planned(TextureSwapChainDesc {
            format: FORMAT_R11G11B10_FLOAT,
            ..COLOR
        });
        assert_eq!((plan.view_format, plan.texture_format), (26, 26));
    }

    #[test]
    fn depth_formats() {
        for (format, exact, view, typeless) in [
            (FORMAT_D16_UNORM, 55, 56, 53),
            (FORMAT_D24_UNORM_S8_UINT, 45, 46, 44),
            (FORMAT_D32_FLOAT, 40, 41, 39),
            (FORMAT_D32_FLOAT_S8X24_UINT, 20, 21, 19),
        ] {
            let desc = TextureSwapChainDesc { format, ..DEPTH };
            for misc_flags in [0, TEXTURE_MISC_DX_TYPELESS] {
                let plan = planned(TextureSwapChainDesc { misc_flags, ..desc });
                assert_eq!((plan.view_format, plan.texture_format), (view, typeless));
                assert_eq!(plan.bind_flags, 0x8 | 0x40);
                assert!(plan.is_depth);
            }
            // `CreateTexture2D` refuses a D format as a shader resource, as with LibOVR.
            let plan = planned(TextureSwapChainDesc {
                bind_flags: 0,
                ..desc
            });
            assert_eq!((plan.view_format, plan.texture_format), (view, exact));
        }
    }

    #[test]
    fn ring_order() {
        let mut ring = Ring::new(3);
        assert_eq!((ring.committed, ring.pending), (None, false));
        for (committed, current, commits) in [(0, 1, 1), (1, 2, 2), (2, 0, 3), (0, 1, 4)] {
            assert_eq!(ring.commit(), Ok(()));
            assert_eq!(ring.committed, Some(committed));
            assert_eq!(ring.current, current);
            assert_eq!(ring.commits, commits);
            assert!(ring.pending);
        }
    }

    #[test]
    fn commit_during_a_frame_stays_pending() {
        let mut ring = Ring::new(3);
        ring.commit().unwrap();
        let frame = ring.commits;
        ring.commit().unwrap();
        ring.shown(frame);
        assert!(ring.pending);
        ring.shown(ring.commits);
        assert!(!ring.pending);
    }

    #[test]
    fn static_image_is_full_once_shown() {
        let mut ring = Ring::new(1);
        assert_eq!(ring.buffer_index(-1), Ok(0));
        assert_eq!(ring.commit(), Ok(()));
        assert_eq!(ring.commit(), Ok(()));
        ring.shown(ring.commits);
        let before = ring;
        assert_eq!(ring.commit(), Err(-6001));
        assert_eq!(ring, before);
        assert_eq!(ring.buffer_index(-1), Ok(0));
        assert_eq!(ring.buffer_index(1), Err(-1005));
    }

    #[test]
    fn buffer_index() {
        let mut ring = Ring::new(3);
        assert_eq!(ring.buffer_index(-1), Ok(0));
        ring.commit().unwrap();
        assert_eq!(ring.buffer_index(-1), Ok(1));
        assert_eq!(ring.buffer_index(0), Ok(0));
        assert_eq!(ring.buffer_index(2), Ok(2));
        for index in [3, -2, i32::MIN, i32::MAX] {
            assert_eq!(ring.buffer_index(index), Err(-1005));
        }
        ring.commit().unwrap();
        ring.commit().unwrap();
        assert_eq!(ring.buffer_index(-1), Ok(0));
    }

    #[test]
    fn image_wait_results() {
        assert_eq!(image_wait(0), ImageWait::Ready);
        assert_eq!(image_wait(1), ImageWait::Stalled);
        assert_eq!(image_wait(3), ImageWait::Ready);
        assert_eq!(image_wait(-17), ImageWait::Failed);
    }
}
