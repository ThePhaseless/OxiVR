//! What the suites need from a graphics API, so that every suite runs in each of them.

use std::any::Any;

use oxivr_core::abi::*;
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::checks::{Check, Outcome};
use crate::geometry::Vertex;
use crate::libovr::Api;
use crate::options::Graphics;
use crate::{d3d11, d3d12, opengl, vulkan};

pub const WHITE: [f32; 4] = [1.0; 4];
pub const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
pub const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Two of them are equal when they are the same object.
#[derive(Clone, Debug, PartialEq)]
pub enum Texture {
    D3D11(ID3D11Texture2D),
    D3D12(ID3D12Resource),
    OpenGl(u32),
    Vulkan(ash::vk::Image),
}

/// Mips, slices and samples as the graphics API reports them. A cube has 6 slices.
pub struct Shape {
    pub mips: u32,
    pub slices: u32,
    pub samples: u32,
}

/// The game's side of one graphics API. Rows count from the first one in memory.
pub trait Gpu: Any + Send + Sync {
    fn adapter_name(&self) -> &str;
    /// The one that `ovr_Create` gave.
    fn luid(&self) -> LUID;
    /// Another device (Direct3D 12: another queue of the same device). `None` for OpenGL.
    fn second(&self) -> Result<Option<Box<dyn Gpu>>, String>;
    /// What this API needs after each `ovr_Create`.
    fn attach(&self, _: &Api, _: Session) -> Outcome {
        Ok(())
    }
    fn create_chain(
        &self,
        api: &Api,
        session: Session,
        desc: *const TextureSwapChainDesc,
        chain: *mut SwapChain,
    ) -> OvrResult;
    /// The texture is `None` when the output is NULL or 0 after the call. A plain number is
    /// something else before it, so an output that an error leaves alone is seen.
    fn chain_buffer(
        &self,
        api: &Api,
        session: Session,
        chain: SwapChain,
        index: i32,
    ) -> (OvrResult, Option<Texture>);
    /// `None` when this API has no older call without options.
    fn create_mirror(
        &self,
        api: &Api,
        session: Session,
        desc: *const MirrorTextureDesc,
        mirror: *mut Mirror,
        with_options: bool,
    ) -> Option<OvrResult>;
    /// Like [`Gpu::chain_buffer`].
    fn mirror_buffer(
        &self,
        api: &Api,
        session: Session,
        mirror: Mirror,
    ) -> (OvrResult, Option<Texture>);
    /// The code for a description that Direct3D 11 takes and this API or its driver does not.
    fn refuses(&self, _: &TextureSwapChainDesc) -> Option<OvrResult> {
        None
    }
    /// `desc` tells OpenGL what kind of texture it is.
    fn shape(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Option<Shape>;
    /// Fills the largest level of slice 0, or rectangles (left, top, right, bottom) of it.
    fn fill(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        parts: &[(Option<[i32; 4]>, [f32; 4])],
    ) -> Outcome;
    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome;
    /// Writes one whole subresource. They count as in Direct3D: slice * levels + level.
    /// `row_pitch` is the length of a row of texels, or of a row of blocks, in bytes.
    fn upload(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Outcome;
    /// Draws on what is there. `depth` has no level but one. There may be no vertices.
    fn draw(
        &self,
        color: (&Texture, &TextureSwapChainDesc),
        depth: Option<(&Texture, &TextureSwapChainDesc)>,
        vertices: &[Vertex],
    ) -> Outcome;
    /// The largest level of slice 0 of an R8G8B8A8 texture. Submits first and waits for the GPU.
    fn read_back(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Result<Picture, String>;
    /// Gives the recorded work to the GPU. Does nothing when there is none.
    fn submit(&self) -> Outcome {
        Ok(())
    }
    /// Prepares one other thread of the game for LibOVR calls that use textures.
    fn enter_thread(&self) -> Outcome {
        Ok(())
    }
    /// Undoes `enter_thread`, on the same thread and before it ends.
    fn leave_thread(&self) -> Outcome {
        Ok(())
    }
}

/// The device of one API, for checks that only this API has.
pub fn own<T: Gpu>(gpu: &dyn Gpu) -> Option<&T> {
    (gpu as &dyn Any).downcast_ref()
}

impl Graphics {
    /// The game's own device on the adapter that `ovr_Create` named.
    pub fn open(
        self,
        api: &Api,
        session: Session,
        luid: GraphicsLuid,
    ) -> Result<Box<dyn Gpu>, String> {
        match self {
            Self::D3D11 => Ok(Box::new(d3d11::Gpu::new(luid)?)),
            Self::D3D12 => d3d12::open(luid),
            Self::OpenGl => opengl::open(luid),
            Self::Vulkan => vulkan::open(api, session, luid, true),
            Self::VulkanNoExtensions => vulkan::open(api, session, luid, false),
        }
    }

    /// Groups of the suite `core` that only this API has.
    pub fn checks(self) -> &'static [(&'static str, Check)] {
        match self {
            Self::D3D11 => &[],
            Self::D3D12 => d3d12::CHECKS,
            Self::OpenGl => opengl::CHECKS,
            Self::Vulkan | Self::VulkanNoExtensions => vulkan::CHECKS,
        }
    }

    /// How the names of LibOVR's functions for this API end.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::D3D11 | Self::D3D12 => "DX",
            Self::OpenGl => "GL",
            Self::Vulkan | Self::VulkanNoExtensions => "Vk",
        }
    }
}

/// The LUID as Windows writes it.
pub fn windows_luid(luid: GraphicsLuid) -> LUID {
    let [a, b, c, d, e, f, g, h] = luid.bytes;
    LUID {
        LowPart: u32::from_ne_bytes([a, b, c, d]),
        HighPart: i32::from_ne_bytes([e, f, g, h]),
    }
}

/// The LUID as LibOVR writes it.
pub fn ovr_luid(luid: LUID) -> GraphicsLuid {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&luid.LowPart.to_ne_bytes());
    bytes[4..].copy_from_slice(&luid.HighPart.to_ne_bytes());
    GraphicsLuid { bytes }
}

/// The texels of an R8G8B8A8 texture, row by row and without gaps.
pub struct Picture {
    pub size: Sizei,
    pub bytes: Vec<u8>,
}

impl Picture {
    /// Red, green and blue around a pixel: the mean of 3 x 3. `None` outside the picture.
    pub fn rgb(&self, [x, y]: [i32; 2]) -> Option<[u8; 3]> {
        let Sizei { w, h } = self.size;
        if !(1..w - 1).contains(&x) || !(1..h - 1).contains(&y) {
            return None;
        }
        Some(std::array::from_fn(|channel| {
            let around =
                (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (y * w + x) * 4));
            let sum: u32 = around
                .map(|start| u32::from(self.bytes[start as usize + channel]))
                .sum();
            ((sum + 4) / 9) as u8
        }))
    }
}
