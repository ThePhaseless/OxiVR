//! What OxiVR does on the command queue of a Direct3D 12 game.
//!
//! No software driver shows a mistake in the barriers of this file: a real card then flickers or
//! shows old blocks. The game has a texture in PIXEL_SHADER_RESOURCE when it gives it to us and
//! gets it back like that. Textures with simultaneous access are in COMMON between two executions
//! and need no barrier for a copy.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::mem::{ManuallyDrop, transmute_copy};

use oxivr_core::abi::*;
use oxivr_core::graphics::{Content, SharePlan};
use oxivr_core::textures::{
    D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_RENDER_TARGET, D3D11_BIND_UNORDERED_ACCESS, TexturePlan,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

use crate::d3d11::{Buffers, create};
use crate::guard::{OvrError, Result};
use crate::shared::{Api, Bring, Rows, SharedHandle, Turns};
use crate::xr::Luid;

/// `luid` is the adapter of the headset.
pub fn open(queue: &ID3D12CommandQueue, luid: Luid, turns: &Turns) -> Result<Box<dyn Api>> {
    if unsafe { queue.GetDesc() }.Type != D3D12_COMMAND_LIST_TYPE_DIRECT {
        return Err(OvrError::new(
            ERROR_DISPLAY_INIT,
            "the Direct3D 12 command queue is not a direct one",
        ));
    }
    let mut device: Option<ID3D12Device> = None;
    let result = unsafe { queue.GetDevice(&mut device) };
    let device = device.ok_or_else(|| {
        OvrError::new(
            ERROR_DISPLAY_INIT,
            format!("the Direct3D 12 command queue has no device: {result:?}"),
        )
    })?;
    if unsafe { device.GetAdapterLuid() } != luid {
        return Err(OvrError::new(
            ERROR_MISMATCHED_ADAPTERS,
            "the game's Direct3D 12 device is not on the adapter of the headset",
        ));
    }
    let failed = |step: &str, error: windows::core::Error| {
        OvrError::new(ERROR_INITIALIZE, format!("Direct3D 12, {step}: {error}"))
    };
    let shared_fence = create("OpenSharedHandle for the fence", |out| unsafe {
        device.OpenSharedHandle(turns.handle(), out.unwrap_or(std::ptr::null_mut()))
    })?;
    let own_fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }
        .map_err(|error| failed("CreateFence", error))?;
    let allocator: ID3D12CommandAllocator =
        unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }
            .map_err(|error| failed("CreateCommandAllocator", error))?;
    let list: ID3D12GraphicsCommandList1 =
        unsafe { device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None) }
            .map_err(|error| failed("CreateCommandList", error))?;
    unsafe { list.Close() }.map_err(|error| failed("Close", error))?;
    Ok(Box::new(Direct3D12 {
        queue: queue.clone(),
        device,
        list,
        allocators: vec![(0, allocator)],
        shared_fence,
        own_fence,
        own_value: 0,
        textures: BTreeMap::new(),
    }))
}

struct Direct3D12 {
    /// This reference also keeps the number in `Identity::D3D12` valid.
    queue: ID3D12CommandQueue,
    device: ID3D12Device,
    /// Closed between two calls.
    list: ID3D12GraphicsCommandList1,
    /// Each one is free when the shared fence has reached its value.
    allocators: Vec<(u64, ID3D12CommandAllocator)>,
    shared_fence: ID3D12Fence,
    /// For waits of the CPU.
    own_fence: ID3D12Fence,
    own_value: u64,
    textures: BTreeMap<usize, Textures>,
}

/// One chain or mirror.
struct Textures {
    game: Vec<ID3D12Resource>,
    /// Our Direct3D 11 textures, one per face. Empty for `Way::Blocks`.
    shared: Vec<ID3D12Resource>,
    way: Way,
}

/// How a picture gets out of the game's texture. All helpers are made with the chain, so a frame
/// creates no texture.
enum Way {
    /// Colour with one sample, and the mirror, which goes the other way.
    Copy { game_mips: u32, mips: u32 },
    /// Colour with more samples.
    Resolve { format: DXGI_FORMAT },
    /// The depth plane goes through a buffer, because Direct3D 12 copies no depth into a texture
    /// with a colour format.
    Depth {
        /// With more samples: a texture with one, and the format of the resolve.
        one_sample: Option<(ID3D12Resource, DXGI_FORMAT)>,
        buffer: ID3D12Resource,
        from: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        to: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    },
    /// BC formats cannot be shared, so the CPU reads them back.
    Blocks {
        buffer: ID3D12Resource,
        /// Ordered like the subresources of the game's texture.
        levels: Vec<Level>,
        game_mips: u32,
    },
}

struct Level {
    place: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    /// From the first byte to the last one that the GPU writes. The last row has no padding.
    length: usize,
}

impl Direct3D12 {
    fn texture(
        &self,
        desc: &D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<ID3D12Resource> {
        self.resource(D3D12_HEAP_TYPE_DEFAULT, desc, state)
    }

    fn buffer(
        &self,
        heap: D3D12_HEAP_TYPE,
        size: u64,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<ID3D12Resource> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        self.resource(heap, &desc, state)
    }

    fn resource(
        &self,
        heap: D3D12_HEAP_TYPE,
        desc: &D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<ID3D12Resource> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: heap,
            ..Default::default()
        };
        create(
            &format!(
                "CreateCommittedResource, {} x {}, DXGI format {}",
                desc.Width, desc.Height, desc.Format.0
            ),
            |out| unsafe {
                self.device.CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    desc,
                    state,
                    None,
                    out.unwrap_or(std::ptr::null_mut()),
                )
            },
        )
    }

    fn open_texture(&self, handle: &SharedHandle) -> Result<ID3D12Resource> {
        create("OpenSharedHandle for a texture", |out| unsafe {
            self.device
                .OpenSharedHandle(handle.get(), out.unwrap_or(std::ptr::null_mut()))
        })
    }

    /// The places of the first `count` subresources in a buffer, and its size.
    fn levels(&self, desc: &D3D12_RESOURCE_DESC, count: usize) -> (Vec<Level>, u64) {
        let mut places = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); count];
        let mut rows = vec![0; count];
        let mut row_sizes = vec![0; count];
        let mut size = 0;
        // SAFETY: each array has `count` elements.
        unsafe {
            self.device.GetCopyableFootprints(
                desc,
                0,
                count as u32,
                0,
                Some(places.as_mut_ptr()),
                Some(rows.as_mut_ptr()),
                Some(row_sizes.as_mut_ptr()),
                Some(&mut size),
            )
        };
        let levels = places
            .into_iter()
            .zip(rows)
            .zip(row_sizes)
            .map(|((place, rows), row_size)| Level {
                length: place.Footprint.RowPitch as usize * (rows.max(1) as usize - 1)
                    + row_size as usize,
                place,
            })
            .collect();
        (levels, size)
    }

    fn way(
        &self,
        desc: &D3D12_RESOURCE_DESC,
        plan: &TexturePlan,
        share: &SharePlan,
    ) -> Result<Way> {
        Ok(match share.content {
            Content::Color if desc.SampleDesc.Count > 1 => Way::Resolve {
                format: DXGI_FORMAT(share.view_format as i32),
            },
            Content::Color => Way::Copy {
                game_mips: share.game_mips,
                mips: share.mips,
            },
            Content::Depth => {
                let one_sample = D3D12_RESOURCE_DESC {
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
                    ..*desc
                };
                let (levels, size) = self.levels(&one_sample, 1);
                let from = levels[0].place;
                let mut to = from;
                to.Footprint.Format = DXGI_FORMAT(share.view_format as i32);
                Way::Depth {
                    one_sample: if desc.SampleDesc.Count > 1 {
                        Some((
                            self.texture(&one_sample, D3D12_RESOURCE_STATE_RESOLVE_DEST)?,
                            DXGI_FORMAT(plan.view_format as i32),
                        ))
                    } else {
                        None
                    },
                    buffer: self.buffer(
                        D3D12_HEAP_TYPE_DEFAULT,
                        size,
                        D3D12_RESOURCE_STATE_COMMON,
                    )?,
                    from,
                    to,
                }
            }
            Content::Blocks => {
                let (levels, size) = self.levels(desc, share.faces * share.game_mips as usize);
                Way::Blocks {
                    buffer: self.buffer(
                        D3D12_HEAP_TYPE_READBACK,
                        size,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )?,
                    levels,
                    game_mips: share.game_mips,
                }
            }
        })
    }

    fn find(&self, id: usize) -> Result<&Textures> {
        self.textures
            .get(&id)
            .ok_or_else(|| OvrError::new(ERROR_SERVICE_ERROR, "unknown Direct3D 12 texture"))
    }

    /// Opens the list for recording.
    fn begin(&mut self) -> Result<ID3D12CommandAllocator> {
        let done = unsafe { self.shared_fence.GetCompletedValue() };
        let free = self.allocators.iter().position(|(value, _)| *value <= done);
        let allocator = match free {
            Some(index) => {
                let (_, allocator) = self.allocators.swap_remove(index);
                unsafe { allocator.Reset() }
                    .map_err(|error| failed("ID3D12CommandAllocator::Reset", error))?;
                allocator
            }
            None => unsafe {
                self.device
                    .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
            }
            .map_err(|error| failed("CreateCommandAllocator", error))?,
        };
        unsafe { self.list.Reset(&allocator, None) }
            .map_err(|error| failed("ID3D12GraphicsCommandList::Reset", error))?;
        Ok(allocator)
    }

    /// Gives the recorded list to the game's queue: as a turn when it uses a shared texture, and
    /// with `wait` until the GPU has finished it. One of the two always holds, because the value
    /// of the turn tells when the allocator is free.
    fn submit(
        &mut self,
        allocator: ID3D12CommandAllocator,
        turns: Option<&mut Turns>,
        wait: bool,
    ) -> Result<()> {
        unsafe { self.list.Close() }
            .map_err(|error| failed("ID3D12GraphicsCommandList::Close", error))?;
        let lists = [Some(ID3D12CommandList::from(self.list.clone()))];
        let mut value = 0;
        // After the execution only a removed device gives an error, and then nothing uses the
        // allocator any more.
        if let Some(turns) = turns {
            let turn = turns.next();
            unsafe {
                self.queue
                    .Wait(&self.shared_fence, turn.wait)
                    .map_err(|error| failed("ID3D12CommandQueue::Wait", error))?;
                self.queue.ExecuteCommandLists(&lists);
                self.queue
                    .Signal(&self.shared_fence, turn.signal)
                    .map_err(|error| failed("ID3D12CommandQueue::Signal", error))?;
            }
            turns.taken(turn);
            value = turn.signal;
        } else {
            unsafe { self.queue.ExecuteCommandLists(&lists) };
        }
        if wait {
            self.finish()?;
        }
        self.allocators.push((value, allocator));
        Ok(())
    }

    /// Waits until the GPU has finished everything that the queue has, also the work of the game.
    fn finish(&mut self) -> Result<()> {
        self.own_value += 1;
        unsafe {
            self.queue
                .Signal(&self.own_fence, self.own_value)
                .map_err(|error| failed("ID3D12CommandQueue::Signal", error))?;
            // Without an event it returns when the value is there. A removed device sets every
            // fence to the highest value, so this always ends.
            self.own_fence
                .SetEventOnCompletion(self.own_value, HANDLE::default())
        }
        .map_err(|error| failed("SetEventOnCompletion", error))
    }

    /// Records the way of one picture out of the game's texture `game`.
    fn record(&self, textures: &Textures, game: &ID3D12Resource) {
        const GIVEN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        const COMMON: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COMMON;
        const COPY_SOURCE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_SOURCE;
        const COPY_DEST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_DEST;
        const RESOLVE_SOURCE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RESOLVE_SOURCE;
        const RESOLVE_DEST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RESOLVE_DEST;

        let shared = &textures.shared;
        match &textures.way {
            Way::Copy { game_mips, mips } => {
                for (face, shared) in (0..).zip(shared) {
                    for mip in 0..*mips {
                        let from = level(game, face * game_mips + mip);
                        self.copy(&level(shared, mip), &from);
                    }
                }
            }
            Way::Resolve { format } => {
                for shared in shared {
                    self.change(game, GIVEN, RESOLVE_SOURCE);
                    self.change(shared, COMMON, RESOLVE_DEST);
                    unsafe { self.list.ResolveSubresource(shared, 0, game, 0, *format) };
                    self.change(shared, RESOLVE_DEST, COMMON);
                    self.change(game, RESOLVE_SOURCE, GIVEN);
                }
            }
            Way::Depth {
                one_sample,
                buffer,
                from,
                to,
            } => {
                let source = match one_sample {
                    Some((one_sample, format)) => {
                        self.change(game, GIVEN, RESOLVE_SOURCE);
                        unsafe {
                            self.list.ResolveSubresourceRegion(
                                one_sample,
                                0,
                                0,
                                0,
                                game,
                                0,
                                None,
                                *format,
                                D3D12_RESOLVE_MODE_MIN,
                            )
                        };
                        self.change(game, RESOLVE_SOURCE, GIVEN);
                        self.change(one_sample, RESOLVE_DEST, COPY_SOURCE);
                        one_sample
                    }
                    None => {
                        self.change(game, GIVEN, COPY_SOURCE);
                        game
                    }
                };
                // The first copy promotes the buffer from COMMON to COPY_DEST, and it falls back
                // after the execution. A chain is in the list only once.
                self.copy(&place(buffer, *from), &level(source, 0));
                self.change(buffer, COPY_DEST, COPY_SOURCE);
                for shared in shared {
                    self.copy(&level(shared, 0), &place(buffer, *to));
                }
                match one_sample {
                    Some((one_sample, _)) => self.change(one_sample, COPY_SOURCE, RESOLVE_DEST),
                    None => self.change(game, COPY_SOURCE, GIVEN),
                }
            }
            Way::Blocks { buffer, levels, .. } => {
                self.change(game, GIVEN, COPY_SOURCE);
                for (index, to) in (0..).zip(levels) {
                    self.copy(&place(buffer, to.place), &level(game, index));
                }
                self.change(game, COPY_SOURCE, GIVEN);
            }
        }
    }

    /// A barrier for all subresources.
    fn change(
        &self,
        resource: &ID3D12Resource,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
    ) {
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: borrowed(resource),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        };
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    /// Copies a whole subresource.
    fn copy(&self, to: &D3D12_TEXTURE_COPY_LOCATION, from: &D3D12_TEXTURE_COPY_LOCATION) {
        unsafe { self.list.CopyTextureRegion(to, 0, 0, 0, from, None) };
    }

    /// Gives the rows that the GPU has written into the readback buffer to `memory`.
    fn read_blocks(&self, picture: &Bring, memory: &mut dyn FnMut(&Bring, Rows)) -> Result<()> {
        let Way::Blocks {
            buffer,
            levels,
            game_mips,
        } = &self.find(picture.chain)?.way
        else {
            return Ok(());
        };
        let mut start = std::ptr::null_mut();
        unsafe { buffer.Map(0, None, Some(&mut start)) }
            .map_err(|error| failed("ID3D12Resource::Map", error))?;
        for (index, level) in (0..).zip(levels) {
            // SAFETY: the buffer was made for these places and stays mapped until `Unmap`.
            let bytes = unsafe {
                let first = start.cast::<u8>().add(level.place.Offset as usize);
                std::slice::from_raw_parts(first, level.length)
            };
            let rows = Rows {
                face: (index / game_mips) as usize,
                mip: index % game_mips,
                bytes,
                pitch: level.place.Footprint.RowPitch,
            };
            memory(picture, rows);
        }
        // The empty range says that the CPU has written nothing.
        unsafe { buffer.Unmap(0, Some(&D3D12_RANGE::default())) };
        Ok(())
    }
}

impl Api for Direct3D12 {
    fn create_chain(
        &mut self,
        id: usize,
        desc: &TextureSwapChainDesc,
        plan: &TexturePlan,
        share: &SharePlan,
        handles: Vec<SharedHandle>,
    ) -> Result<Buffers> {
        let mut flags = D3D12_RESOURCE_FLAG_NONE;
        for (bind, flag) in [
            (
                D3D11_BIND_RENDER_TARGET,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            (
                D3D11_BIND_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ),
            (
                D3D11_BIND_DEPTH_STENCIL,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ),
        ] {
            if plan.bind_flags & bind != 0 {
                flags |= flag;
            }
        }
        let mut state = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        if share.content == Content::Color && desc.samples <= 1 {
            // Like the textures of the original: also a game that leaves another state works. It
            // can cost compression, as it does there.
            flags |= D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS;
            state = D3D12_RESOURCE_STATE_COMMON;
        }
        let texture = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: desc.width as u64,
            Height: desc.height as u32,
            DepthOrArraySize: plan.array_size as u16,
            MipLevels: share.game_mips as u16,
            Format: DXGI_FORMAT(plan.texture_format as i32),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: desc.samples as u32,
                Quality: 0,
            },
            Flags: flags,
            ..Default::default()
        };
        let textures = Textures {
            game: (0..plan.length)
                .map(|_| self.texture(&texture, state))
                .collect::<Result<_>>()?,
            shared: handles
                .iter()
                .map(|handle| self.open_texture(handle))
                .collect::<Result<_>>()?,
            way: self.way(&texture, plan, share)?,
        };
        let buffers = Buffers::D3D12(textures.game.clone());
        self.textures.insert(id, textures);
        Ok(buffers)
    }

    fn create_mirror(
        &mut self,
        id: usize,
        desc: &MirrorTextureDesc,
        texture_format: u32,
        _view_format: u32,
        handle: Option<SharedHandle>,
    ) -> Result<Buffers> {
        let handle = handle.ok_or_else(|| {
            OvrError::new(
                ERROR_INITIALIZE,
                "the mirror cannot be shared with Direct3D 12",
            )
        })?;
        let texture = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: desc.width as u64,
            Height: desc.height as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT(texture_format as i32),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
            ..Default::default()
        };
        let textures = Textures {
            game: vec![self.texture(&texture, D3D12_RESOURCE_STATE_COMMON)?],
            shared: vec![self.open_texture(&handle)?],
            way: Way::Copy {
                game_mips: 1,
                mips: 1,
            },
        };
        let buffers = Buffers::D3D12(textures.game.clone());
        self.textures.insert(id, textures);
        Ok(buffers)
    }

    fn bring(
        &mut self,
        pictures: &[Bring],
        turns: &mut Turns,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()> {
        let (mut shared, mut blocks) = (false, false);
        for picture in pictures {
            match self.find(picture.chain)?.way {
                Way::Blocks { .. } => blocks = true,
                _ => shared = true,
            }
        }
        let allocator = self.begin()?;
        for picture in pictures {
            // The first loop has found every chain.
            if let Some(textures) = self.textures.get(&picture.chain) {
                self.record(textures, &textures.game[picture.index]);
            }
        }
        self.submit(allocator, shared.then_some(turns), blocks)?;
        if blocks {
            for picture in pictures {
                self.read_blocks(picture, memory)?;
            }
        }
        Ok(())
    }

    fn show(&mut self, mirror: usize, turns: &mut Turns, _: Option<Rows>) -> Result<()> {
        self.find(mirror)?;
        let allocator = self.begin()?;
        if let Some(textures) = self.textures.get(&mirror) {
            self.copy(&level(&textures.game[0], 0), &level(&textures.shared[0], 0));
        }
        self.submit(allocator, Some(turns), false)
    }

    fn destroy(&mut self, id: usize) {
        // An error is in the log. It means that the device is gone, and its work with it.
        let _ = self.finish();
        self.textures.remove(&id);
    }
}

impl Drop for Direct3D12 {
    fn drop(&mut self) {
        // As in `destroy`.
        let _ = self.finish();
    }
}

/// An error in the middle of a frame.
fn failed(step: &str, error: windows::core::Error) -> OvrError {
    OvrError::new(ERROR_SERVICE_ERROR, format!("{step}: {error}"))
}

/// The pointer for a structure of Direct3D, without a reference of its own.
fn borrowed(resource: &ID3D12Resource) -> ManuallyDrop<Option<ID3D12Resource>> {
    // SAFETY: both are one pointer that is not NULL. Nothing releases the copy, and the structures
    // here are used only while `resource` is borrowed.
    unsafe { transmute_copy(resource) }
}

/// A subresource of a texture.
fn level(resource: &ID3D12Resource, index: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: borrowed(resource),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: index,
        },
    }
}

/// A place in a buffer.
fn place(
    buffer: &ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: borrowed(buffer),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: footprint,
        },
    }
}

/// On the software adapter WARP, so they need no graphics card and no OpenXR.
#[cfg(test)]
mod tests {
    use oxivr_core::graphics::{GameApi, share_plan};
    use oxivr_core::textures::{mirror_plan, plan};
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};

    use super::*;
    use crate::d3d11::warp;
    use crate::shared::shared_textures;

    fn game() -> ID3D12Device {
        let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1() }.unwrap();
        let adapter: IDXGIAdapter = unsafe { factory.EnumWarpAdapter() }.unwrap();
        let mut device = None;
        unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }.unwrap();
        device.unwrap()
    }

    fn queue(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> ID3D12CommandQueue {
        let desc = D3D12_COMMAND_QUEUE_DESC {
            Type: kind,
            ..Default::default()
        };
        unsafe { device.CreateCommandQueue(&desc) }.unwrap()
    }

    #[test]
    fn queues_that_do_not_fit() {
        let ours = warp(Default::default());
        let turns = Turns::new(&ours).unwrap();
        let device = game();
        let luid = unsafe { device.GetAdapterLuid() };
        let other = Luid {
            LowPart: !luid.LowPart,
            ..luid
        };
        let direct = queue(&device, D3D12_COMMAND_LIST_TYPE_DIRECT);
        for (queue, luid, code) in [
            (
                &queue(&device, D3D12_COMMAND_LIST_TYPE_COMPUTE),
                luid,
                Some(ERROR_DISPLAY_INIT),
            ),
            (&direct, other, Some(ERROR_MISMATCHED_ADAPTERS)),
            (&direct, luid, None),
        ] {
            assert_eq!(open(queue, luid, &turns).err().map(|e| e.code), code);
        }
    }

    /// The right pixels are a matter of the end-to-end tests. Here every way runs a few times, so
    /// a call that Direct3D refuses shows as an error, and a wrong value on the fence as a hang.
    #[test]
    fn every_way_of_a_picture() {
        let ours = warp(Default::default());
        let mut turns = Turns::new(&ours).unwrap();
        let device = game();
        let queue = queue(&device, D3D12_COMMAND_LIST_TYPE_DIRECT);
        let mut api = open(&queue, unsafe { device.GetAdapterLuid() }, &turns).unwrap();

        let color = TextureSwapChainDesc {
            texture_type: TEXTURE_2D,
            format: FORMAT_R8G8B8A8_UNORM_SRGB,
            array_size: 1,
            width: 64,
            height: 32,
            mips: 0,
            samples: 1,
            bind_flags: TEXTURE_BIND_RENDER_TARGET,
            ..Default::default()
        };
        let depth = |format, samples| TextureSwapChainDesc {
            format,
            samples,
            bind_flags: TEXTURE_BIND_DEPTH_STENCIL,
            ..color
        };
        let block_cube = TextureSwapChainDesc {
            texture_type: TEXTURE_CUBE,
            format: FORMAT_BC1_UNORM,
            array_size: 6,
            width: 32,
            mips: 3,
            bind_flags: 0,
            ..color
        };
        let chains = [
            color,
            TextureSwapChainDesc {
                samples: 4,
                ..color
            },
            depth(FORMAT_D16_UNORM, 1),
            depth(FORMAT_D24_UNORM_S8_UINT, 1),
            depth(FORMAT_D32_FLOAT, 4),
            block_cube,
        ];
        let mut pictures = Vec::new();
        for (id, desc) in chains.iter().enumerate() {
            let plan = plan(Some(desc)).unwrap();
            let share = share_plan(desc, &plan, GameApi::D3D12);
            let size = Sizei {
                w: desc.width,
                h: desc.height,
            };
            let (targets, handles) = shared_textures(
                &ours,
                GameApi::D3D12,
                share.faces,
                size,
                share.mips,
                share.texture_format,
                share.content,
            )
            .unwrap();
            let buffers = api.create_chain(id, desc, &plan, &share, handles).unwrap();
            let Buffers::D3D12(textures) = buffers else {
                panic!("not Direct3D 12");
            };
            assert_eq!(textures.len(), 3);
            let made = unsafe { textures[0].GetDesc() };
            assert_eq!(made.MipLevels as u32, share.game_mips);
            let simultaneous = made.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS.0 != 0;
            assert_eq!(simultaneous, id == 0);
            pictures.push(Bring {
                chain: id,
                index: 1,
                targets,
            });
        }
        const MIRROR: usize = 100;
        let desc = MirrorTextureDesc {
            format: FORMAT_R8G8B8A8_UNORM_SRGB,
            width: 64,
            height: 32,
            ..Default::default()
        };
        let (view_format, texture_format) = mirror_plan(&desc).unwrap();
        let size = Sizei { w: 64, h: 32 };
        let (_mirror, mut handles) = shared_textures(
            &ours,
            GameApi::D3D12,
            1,
            size,
            1,
            view_format,
            Content::Color,
        )
        .unwrap();
        let mut mirror =
            |handle| api.create_mirror(MIRROR, &desc, texture_format, view_format, handle);
        assert_eq!(mirror(None).err().unwrap().code, ERROR_INITIALIZE);
        mirror(handles.pop()).unwrap();

        for _ in 0..4 {
            let start = turns.next().wait;
            let mut rows = Vec::new();
            let mut memory = |picture: &Bring, level: Rows| {
                assert_eq!(picture.chain, chains.len() - 1);
                assert_eq!(level.pitch % 256, 0);
                rows.push((
                    level.face,
                    level.mip,
                    level.bytes.len() as u32
                        - level.pitch
                            * match level.mip {
                                0 => 7,
                                1 => 3,
                                _ => 1,
                            },
                ));
            };
            api.bring(&pictures, &mut turns, &mut memory).unwrap();
            // The last row of each level: 8, 4 and 2 blocks of 8 bytes.
            let expected: Vec<_> = (0..6)
                .flat_map(|face| [(face, 0, 64), (face, 1, 32), (face, 2, 16)])
                .collect();
            assert_eq!(rows, expected);
            turns.ours().unwrap();
            api.show(MIRROR, &mut turns, None).unwrap();
            assert_eq!(turns.next().wait, start + 3);

            // Pictures through memory take no turn.
            api.bring(&pictures[chains.len() - 1..], &mut turns, &mut |_, _| ())
                .unwrap();
            assert_eq!(turns.next().wait, start + 3);
            turns.ours().unwrap();
        }
        api.destroy(0);
        drop(api);
        unsafe { device.GetDeviceRemovedReason() }.unwrap();
    }
}
