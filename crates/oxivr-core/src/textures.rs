//! Texture chain rules: from a LibOVR description to a D3D11 texture, the ring of buffers, the
//! visible rectangle and the meaning of an image wait result.
//!
//! The DXGI, D3D11 and OpenXR numbers are written here, so this file needs no Windows crate.

use crate::abi::*;

pub const DXGI_FORMAT_R16G16B16A16_TYPELESS: u32 = 9;
pub const DXGI_FORMAT_R16G16B16A16_FLOAT: u32 = 10;
pub const DXGI_FORMAT_R32G8X24_TYPELESS: u32 = 19;
pub const DXGI_FORMAT_D32_FLOAT_S8X24_UINT: u32 = 20;
pub const DXGI_FORMAT_R11G11B10_FLOAT: u32 = 26;
pub const DXGI_FORMAT_R8G8B8A8_TYPELESS: u32 = 27;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_FORMAT_R8G8B8A8_UNORM_SRGB: u32 = 29;
pub const DXGI_FORMAT_R32_TYPELESS: u32 = 39;
pub const DXGI_FORMAT_D32_FLOAT: u32 = 40;
pub const DXGI_FORMAT_R24G8_TYPELESS: u32 = 44;
pub const DXGI_FORMAT_D24_UNORM_S8_UINT: u32 = 45;
pub const DXGI_FORMAT_R16_TYPELESS: u32 = 53;
pub const DXGI_FORMAT_D16_UNORM: u32 = 55;
pub const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
pub const DXGI_FORMAT_B8G8R8X8_UNORM: u32 = 88;
pub const DXGI_FORMAT_B8G8R8A8_TYPELESS: u32 = 90;
pub const DXGI_FORMAT_B8G8R8A8_UNORM_SRGB: u32 = 91;
pub const DXGI_FORMAT_B8G8R8X8_TYPELESS: u32 = 92;
pub const DXGI_FORMAT_B8G8R8X8_UNORM_SRGB: u32 = 93;

pub const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
pub const D3D11_BIND_RENDER_TARGET: u32 = 0x20;
pub const D3D11_BIND_DEPTH_STENCIL: u32 = 0x40;
pub const D3D11_BIND_UNORDERED_ACCESS: u32 = 0x80;
pub const D3D11_RESOURCE_MISC_GENERATE_MIPS: u32 = 0x1;

/// What to create for a [`TextureSwapChainDesc`]. Width, height and sample count are used as the
/// description gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexturePlan {
    /// DXGI format of views, of the runtime swapchain and of an MSAA resolve.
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
    let formats = dxgi_formats(desc.format);

    let invalid = !matches!(desc.texture_type, TEXTURE_2D | TEXTURE_CUBE)
        || (formats.is_none() && !compressed)
        || desc.width < 1
        || desc.height < 1
        || desc.mips < 0
        || !(1..=8).contains(&desc.samples)
        || (desc.texture_type == TEXTURE_2D && !(1..=2048).contains(&desc.array_size))
        || (render_target && depth_stencil)
        || (misc(TEXTURE_MISC_ALLOW_GENERATE_MIPS) && !render_target)
        || (misc(TEXTURE_MISC_AUTO_GENERATE_MIPS) && depth_stencil)
        || (typeless && desc.format == FORMAT_R11G11B10_FLOAT);
    if invalid {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if depth_stencil && !is_depth {
        return Err(ERROR_INITIALIZE);
    }
    if desc.texture_type == TEXTURE_CUBE || misc(TEXTURE_MISC_PROTECTED_CONTENT) {
        return Err(ERROR_UNSUPPORTED);
    }
    // Only the compressed formats are left without DXGI formats here.
    let (view_format, typeless_format) = formats.ok_or(ERROR_UNSUPPORTED)?;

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
    Ok(TexturePlan {
        view_format,
        // D3D11 refuses a D format together with shader-resource binding.
        texture_format: if typeless || depth_stencil {
            typeless_format
        } else {
            view_format
        },
        array_size: desc.array_size as u32,
        mips: if desc.samples > 1 {
            1
        } else {
            desc.mips as u32
        },
        bind_flags,
        misc_flags: if misc(TEXTURE_MISC_ALLOW_GENERATE_MIPS) {
            D3D11_RESOURCE_MISC_GENERATE_MIPS
        } else {
            0
        },
        is_depth,
        length: if desc.static_image != 0 { 1 } else { 3 },
    })
}

/// The view format and the typeless format of its group. `None` for unknown formats, for those
/// that LibOVR refuses on PC and for the compressed ones, which are not supported yet.
fn dxgi_formats(format: i32) -> Option<(u32, u32)> {
    Some(match format {
        FORMAT_R8G8B8A8_UNORM => (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_TYPELESS),
        FORMAT_R8G8B8A8_UNORM_SRGB => (
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
        ),
        FORMAT_B8G8R8A8_UNORM => (DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_TYPELESS),
        FORMAT_B8G8R8A8_UNORM_SRGB => (
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            DXGI_FORMAT_B8G8R8A8_TYPELESS,
        ),
        FORMAT_B8G8R8X8_UNORM => (DXGI_FORMAT_B8G8R8X8_UNORM, DXGI_FORMAT_B8G8R8X8_TYPELESS),
        FORMAT_B8G8R8X8_UNORM_SRGB => (
            DXGI_FORMAT_B8G8R8X8_UNORM_SRGB,
            DXGI_FORMAT_B8G8R8X8_TYPELESS,
        ),
        FORMAT_R16G16B16A16_FLOAT => (
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R16G16B16A16_TYPELESS,
        ),
        // It has no typeless group; `plan` refuses the combination.
        FORMAT_R11G11B10_FLOAT => (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT),
        FORMAT_D16_UNORM => (DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_R16_TYPELESS),
        FORMAT_D24_UNORM_S8_UINT => (DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_R24G8_TYPELESS),
        FORMAT_D32_FLOAT => (DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R32_TYPELESS),
        FORMAT_D32_FLOAT_S8X24_UINT => (
            DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            DXGI_FORMAT_R32G8X24_TYPELESS,
        ),
        _ => return None,
    })
}

/// Which buffer of a chain the game draws into and which one is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    /// 1 for a static image, which can be committed only once.
    pub len: usize,
    pub current: usize,
    /// The buffer of the last commit; `None` before the first one.
    pub committed: Option<usize>,
    /// The last commit has not been copied to the runtime yet.
    pub pending: bool,
}

impl Ring {
    /// `len` comes from [`TexturePlan::length`] and is never 0.
    pub fn new(len: usize) -> Self {
        Self {
            len,
            current: 0,
            committed: None,
            pending: false,
        }
    }

    pub fn commit(&mut self) -> Result<(), OvrResult> {
        if self.len == 1 && self.committed.is_some() {
            return Err(ERROR_INVALID_OPERATION);
        }
        self.committed = Some(self.current);
        self.pending = true;
        self.current = (self.current + 1) % self.len;
        Ok(())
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

/// Cuts a layer's viewport to its texture. A width or height of 0 means the whole texture.
pub fn clip_viewport(rect: Recti, size: Sizei) -> Result<Recti, OvrResult> {
    if rect.size.w == 0 || rect.size.h == 0 {
        return Ok(Recti {
            pos: Vector2i::default(),
            size,
        });
    }
    let (x, w) = clip_span(rect.pos.x, rect.size.w, size.w)?;
    let (y, h) = clip_span(rect.pos.y, rect.size.h, size.h)?;
    Ok(Recti {
        pos: Vector2i { x, y },
        size: Sizei { w, h },
    })
}

fn clip_span(start: i32, length: i32, limit: i32) -> Result<(i32, i32), OvrResult> {
    // `i64`, because the sum of a game's numbers may not fit.
    let end = (i64::from(start) + i64::from(length)).min(i64::from(limit));
    let start = i64::from(start).max(0);
    if end <= start {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // Both lie within 0..=limit now.
    Ok((start as i32, (end - start) as i32))
}

/// What a result of `xrWaitSwapchainImage` means for the copy.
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
        for size in [i32::MIN, -1, 0] {
            assert_eq!(error(COLOR, |d| d.width = size), -1005);
            assert_eq!(error(COLOR, |d| d.height = size), -1005);
        }
        for samples in [-1, 0, 9] {
            assert_eq!(error(COLOR, |d| d.samples = samples), -1005);
        }
        assert_eq!(error(COLOR, |d| d.mips = -1), -1005);
        for array_size in [-1, 0, 2049] {
            assert_eq!(error(COLOR, |d| d.array_size = array_size), -1005);
        }
    }

    #[test]
    fn invalid_flags() {
        let both = TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_DEPTH_STENCIL;
        assert_eq!(error(COLOR, |d| d.bind_flags = both), -1005);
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
    fn not_supported_yet() {
        assert_eq!(
            error(COLOR, |d| (d.texture_type, d.array_size) =
                (TEXTURE_CUBE, 6)),
            -1009
        );
        assert_eq!(
            error(COLOR, |d| d.misc_flags = TEXTURE_MISC_PROTECTED_CONTENT),
            -1009
        );
        for format in FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB {
            assert_eq!(
                error(COLOR, |d| (d.format, d.bind_flags) = (format, 0)),
                -1009
            );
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
    fn depth_is_always_typeless() {
        for (format, view, typeless) in [
            (FORMAT_D16_UNORM, 55, 53),
            (FORMAT_D24_UNORM_S8_UINT, 45, 44),
            (FORMAT_D32_FLOAT, 40, 39),
            (FORMAT_D32_FLOAT_S8X24_UINT, 20, 19),
        ] {
            for misc_flags in [0, TEXTURE_MISC_DX_TYPELESS] {
                let plan = planned(TextureSwapChainDesc {
                    format,
                    misc_flags,
                    ..DEPTH
                });
                assert_eq!((plan.view_format, plan.texture_format), (view, typeless));
                assert_eq!(plan.bind_flags, 0x8 | 0x40);
                assert!(plan.is_depth);
            }
        }
    }

    #[test]
    fn ring_order() {
        let mut ring = Ring::new(3);
        assert_eq!((ring.committed, ring.pending), (None, false));
        for (committed, current) in [(0, 1), (1, 2), (2, 0), (0, 1)] {
            assert_eq!(ring.commit(), Ok(()));
            assert_eq!(ring.committed, Some(committed));
            assert_eq!(ring.current, current);
            assert!(ring.pending);
        }
    }

    #[test]
    fn static_image_commits_once() {
        let mut ring = Ring::new(1);
        assert_eq!(ring.buffer_index(-1), Ok(0));
        assert_eq!(ring.commit(), Ok(()));
        ring.pending = false;
        let before = ring;
        assert_eq!(ring.commit(), Err(-1015));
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
    fn viewports() {
        const MAX: i32 = i32::MAX;
        let clip = |x, y, w, h| {
            let rect = Recti {
                pos: Vector2i { x, y },
                size: Sizei { w, h },
            };
            clip_viewport(rect, Sizei { w: 100, h: 50 })
                .map(|r| (r.pos.x, r.pos.y, r.size.w, r.size.h))
        };
        let whole = Ok((0, 0, 100, 50));
        assert_eq!(clip(0, 0, 0, 0), whole);
        assert_eq!(clip(7, 7, 0, 10), whole);
        assert_eq!(clip(7, 7, 10, 0), whole);
        assert_eq!(clip(0, 0, 100, 50), whole);
        assert_eq!(clip(10, 20, 30, 10), Ok((10, 20, 30, 10)));
        assert_eq!(clip(-10, -5, 30, 10), Ok((0, 0, 20, 5)));
        assert_eq!(clip(90, 40, 30, 30), Ok((90, 40, 10, 10)));
        assert_eq!(clip(1, 1, MAX, MAX), Ok((1, 1, 99, 49)));
        assert_eq!(clip(-MAX, 0, MAX, 50), Err(-1005));
        assert_eq!(clip(100, 0, 10, 10), Err(-1005));
        assert_eq!(clip(MAX, MAX, MAX, MAX), Err(-1005));
        assert_eq!(clip(i32::MIN, 0, i32::MIN, 10), Err(-1005));
        assert_eq!(clip(10, 10, -5, 10), Err(-1005));
        assert_eq!(clip(-20, 0, 10, 10), Err(-1005));
    }

    #[test]
    fn image_wait_results() {
        assert_eq!(image_wait(0), ImageWait::Ready);
        assert_eq!(image_wait(1), ImageWait::Stalled);
        assert_eq!(image_wait(3), ImageWait::Ready);
        assert_eq!(image_wait(-17), ImageWait::Failed);
    }
}
