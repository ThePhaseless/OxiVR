//! The game in Direct3D 12.

use std::collections::{BTreeMap, btree_map::Entry};
use std::ffi::c_void;
use std::mem::{ManuallyDrop, transmute_copy};
use std::ptr::null_mut;
use std::sync::{Mutex, MutexGuard};

use oxivr_core::abi::*;
use oxivr_core::textures;
use serde_json::json;
use windows::Win32::Foundation::{HANDLE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT,
    DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G32B32A32_FLOAT,
    DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
use windows::core::{GUID, IUnknown, Interface, s};

use crate::checks::{Check, Outcome};
use crate::d3d11::{at, shaders};
use crate::geometry::Vertex;
use crate::graphics::{self, GREEN, Picture, Shape, Texture, own, windows_luid};
use crate::libovr::{Api, Chain, Game, color, guid, plain};
use crate::report::Report;

/// The state in which LibOVR hands a chain over and wants it back.
const CHAIN_STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
/// The same for a mirror texture.
const MIRROR_STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RENDER_TARGET;

/// Marks mirror textures, so that a read back knows their state.
const IS_MIRROR: GUID = GUID::from_u128(0x3b0e_53a6_8f0d_4c0b_9a53_61d1_7be2_90c4);

/// Commands that the GPU may still run, and everything they use.
struct Slot {
    allocator: ID3D12CommandAllocator,
    /// The fence has this value when the GPU has finished them.
    value: u64,
    keep: Vec<ID3D12Resource>,
}

/// One pipeline for each pair of colour and depth format and number of samples.
type Pipelines = BTreeMap<[u32; 3], (ID3D12RootSignature, ID3D12PipelineState)>;

struct Recorder {
    list: ID3D12GraphicsCommandList,
    slots: [Slot; 3],
    /// The slot of the open command list, or of the next one.
    current: usize,
    /// The list is open.
    recording: bool,
    fence: ID3D12Fence,
    /// Value of the last signal
    value: u64,
    pipelines: Pipelines,
}

impl Recorder {
    fn new(device: &ID3D12Device) -> Result<Self, String> {
        const DIRECT: D3D12_COMMAND_LIST_TYPE = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let slot = || -> Result<Slot, String> {
            Ok(Slot {
                allocator: unsafe { device.CreateCommandAllocator(DIRECT) }
                    .map_err(at("CreateCommandAllocator"))?,
                value: 0,
                keep: Vec::new(),
            })
        };
        let slots = [slot()?, slot()?, slot()?];
        unsafe {
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, DIRECT, &slots[0].allocator, None)
                .map_err(at("CreateCommandList"))?;
            // A new list is open.
            list.Close().map_err(at("Close"))?;
            Ok(Self {
                list,
                slots,
                current: 0,
                recording: false,
                fence: device
                    .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                    .map_err(at("CreateFence"))?,
                value: 0,
                pipelines: BTreeMap::new(),
            })
        }
    }

    /// Opens the command list if it is closed.
    fn begin(&mut self) -> Outcome {
        if self.recording {
            return Ok(());
        }
        self.wait(self.slots[self.current].value)?;
        let slot = &mut self.slots[self.current];
        slot.keep.clear();
        unsafe {
            slot.allocator
                .Reset()
                .map_err(at("ID3D12CommandAllocator::Reset"))?;
            self.list
                .Reset(&slot.allocator, None)
                .map_err(at("ID3D12GraphicsCommandList::Reset"))?;
        }
        self.recording = true;
        Ok(())
    }

    fn submit(&mut self, queue: &ID3D12CommandQueue) -> Outcome {
        if !self.recording {
            return Ok(());
        }
        self.recording = false;
        unsafe {
            self.list.Close().map_err(at("Close"))?;
            queue.ExecuteCommandLists(&[Some(self.list.clone().into())]);
            queue
                .Signal(&self.fence, self.value + 1)
                .map_err(at("ID3D12CommandQueue::Signal"))?;
        }
        self.value += 1;
        self.slots[self.current].value = self.value;
        self.current = (self.current + 1) % self.slots.len();
        Ok(())
    }

    /// Blocks until the GPU has reached this value.
    fn wait(&self, value: u64) -> Outcome {
        unsafe {
            if self.fence.GetCompletedValue() < value {
                // Without an event the call itself waits.
                self.fence
                    .SetEventOnCompletion(value, HANDLE::default())
                    .map_err(at("SetEventOnCompletion"))?;
            }
        }
        Ok(())
    }

    fn keep(&mut self, resource: &ID3D12Resource) {
        self.slots[self.current].keep.push(resource.clone());
    }

    fn transition(
        &self,
        texture: &ID3D12Resource,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
    ) {
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: borrowed(texture),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        };
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    fn copy(&self, to: &D3D12_TEXTURE_COPY_LOCATION, from: &D3D12_TEXTURE_COPY_LOCATION) {
        unsafe { self.list.CopyTextureRegion(to, 0, 0, 0, from, None) };
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // It fails only when the device is gone, and then nothing runs any more.
        let _ = self.wait(self.value);
    }
}

/// A pointer to an object for a structure. It counts no reference, so the object must outlive it.
fn borrowed<T: Interface>(object: &T) -> ManuallyDrop<Option<T>> {
    unsafe { transmute_copy(object) }
}

fn subresource(texture: &ID3D12Resource, index: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: borrowed(texture),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: index,
        },
    }
}

fn rows_in(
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

/// How a subresource lies in a buffer.
struct Footprint {
    placed: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    /// Rows of texels, or of blocks
    rows: usize,
    /// Bytes of a row without the gap after it
    row_size: usize,
    /// Bytes of the whole buffer
    size: u64,
}

pub struct Gpu {
    pub device: ID3D12Device,
    pub queue: ID3D12CommandQueue,
    adapter_name: String,
    /// Several threads of the game record.
    recorder: Mutex<Recorder>,
}

/// Makes a device on the adapter that `ovr_Create` named.
pub fn open(luid: GraphicsLuid) -> Result<Box<dyn graphics::Gpu>, String> {
    unsafe {
        let factory: IDXGIFactory4 =
            CreateDXGIFactory1().map_err(at("CreateDXGIFactory1 for IDXGIFactory4"))?;
        let adapter: IDXGIAdapter1 = factory
            .EnumAdapterByLuid(windows_luid(luid))
            .map_err(at("EnumAdapterByLuid"))?;
        let desc = adapter.GetDesc1().map_err(at("IDXGIAdapter1::GetDesc1"))?;
        let name = String::from_utf16_lossy(&desc.Description);
        let gpu = Gpu::on(device_on(&adapter)?, name.trim_end_matches('\0').into())?;
        Ok(Box::new(gpu))
    }
}

fn device_on(adapter: &IDXGIAdapter1) -> Result<ID3D12Device, String> {
    let mut device = None;
    unsafe { D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }
        .map_err(at("D3D12CreateDevice"))?;
    device.ok_or("D3D12CreateDevice gave no device".into())
}

fn queue_of(
    device: &ID3D12Device,
    kind: D3D12_COMMAND_LIST_TYPE,
) -> Result<ID3D12CommandQueue, String> {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: kind,
        ..Default::default()
    };
    unsafe { device.CreateCommandQueue(&desc) }.map_err(at("CreateCommandQueue"))
}

impl Gpu {
    fn on(device: ID3D12Device, adapter_name: String) -> Result<Self, String> {
        Ok(Self {
            queue: queue_of(&device, D3D12_COMMAND_LIST_TYPE_DIRECT)?,
            recorder: Mutex::new(Recorder::new(&device)?),
            device,
            adapter_name,
        })
    }

    fn recorder(&self) -> Result<MutexGuard<'_, Recorder>, String> {
        self.recorder
            .lock()
            .map_err(|_| "a thread panicked while it recorded commands".into())
    }

    /// The open command list, which now keeps this texture.
    fn record(&self, texture: &ID3D12Resource) -> Result<MutexGuard<'_, Recorder>, String> {
        let mut recorder = self.recorder()?;
        recorder.begin()?;
        recorder.keep(texture);
        Ok(recorder)
    }

    /// Lets go of all textures, also of those that the GPU still draws into. Only for work that
    /// uses nothing else.
    fn forget(&self) -> Outcome {
        let mut recorder = self.recorder()?;
        recorder.slots.iter_mut().for_each(|slot| slot.keep.clear());
        Ok(())
    }

    /// Submits, waits for the GPU and says whether the device still works.
    fn finish(&self) -> Outcome {
        let mut recorder = self.recorder()?;
        recorder.submit(&self.queue)?;
        recorder.wait(recorder.value)?;
        unsafe { self.device.GetDeviceRemovedReason() }.map_err(at("the device is removed"))
    }

    /// The heap goes away with the result. Direct3D reads such a view when a command is recorded,
    /// so nobody has to keep it.
    fn view_heap(
        &self,
        kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    ) -> Result<(ID3D12DescriptorHeap, D3D12_CPU_DESCRIPTOR_HANDLE), String> {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: 1,
            ..Default::default()
        };
        unsafe {
            let heap: ID3D12DescriptorHeap = self
                .device
                .CreateDescriptorHeap(&desc)
                .map_err(at("CreateDescriptorHeap"))?;
            let place = heap.GetCPUDescriptorHandleForHeapStart();
            Ok((heap, place))
        }
    }

    /// A view of the largest level of slice 0.
    fn color_view(
        &self,
        texture: &ID3D12Resource,
        desc: &TextureSwapChainDesc,
    ) -> Result<(ID3D12DescriptorHeap, D3D12_CPU_DESCRIPTOR_HANDLE), String> {
        let mut view = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: color_format(desc)?,
            ..Default::default()
        };
        if desc.samples > 1 {
            view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2DMSARRAY;
            view.Anonymous.Texture2DMSArray = D3D12_TEX2DMS_ARRAY_RTV {
                FirstArraySlice: 0,
                ArraySize: 1,
            };
        } else {
            view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2DARRAY;
            view.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_RTV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        let (heap, place) = self.view_heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV)?;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, Some(&view), place);
        }
        Ok((heap, place))
    }

    /// Like [`Gpu::color_view`].
    fn depth_view(
        &self,
        texture: &ID3D12Resource,
        desc: &TextureSwapChainDesc,
    ) -> Result<(ID3D12DescriptorHeap, D3D12_CPU_DESCRIPTOR_HANDLE), String> {
        let mut view = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: depth_format(desc),
            ..Default::default()
        };
        if desc.samples > 1 {
            view.ViewDimension = D3D12_DSV_DIMENSION_TEXTURE2DMSARRAY;
            view.Anonymous.Texture2DMSArray = D3D12_TEX2DMS_ARRAY_DSV {
                FirstArraySlice: 0,
                ArraySize: 1,
            };
        } else {
            view.ViewDimension = D3D12_DSV_DIMENSION_TEXTURE2DARRAY;
            view.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_DSV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        let (heap, place) = self.view_heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV)?;
        unsafe {
            self.device
                .CreateDepthStencilView(texture, Some(&view), place);
        }
        Ok((heap, place))
    }

    /// A buffer that the CPU writes or reads.
    fn buffer(&self, size: u64, heap: D3D12_HEAP_TYPE) -> Result<ID3D12Resource, String> {
        let properties = D3D12_HEAP_PROPERTIES {
            Type: heap,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: ONE_SAMPLE,
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        // Direct3D allows no other state in these heaps.
        let state = if heap == D3D12_HEAP_TYPE_READBACK {
            D3D12_RESOURCE_STATE_COPY_DEST
        } else {
            D3D12_RESOURCE_STATE_GENERIC_READ
        };
        let mut buffer = None;
        unsafe {
            self.device.CreateCommittedResource(
                &properties,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                state,
                None,
                &mut buffer,
            )
        }
        .map_err(at("CreateCommittedResource of a buffer"))?;
        buffer.ok_or("CreateCommittedResource gave no buffer".into())
    }

    fn footprint(&self, texture: &ID3D12Resource, subresource: u32) -> Footprint {
        let mut placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let (mut rows, mut row_size, mut size) = (0, 0, 0);
        unsafe {
            self.device.GetCopyableFootprints(
                &texture.GetDesc(),
                subresource,
                1,
                0,
                Some(&mut placed),
                Some(&mut rows),
                Some(&mut row_size),
                Some(&mut size),
            );
        }
        Footprint {
            placed,
            rows: rows as usize,
            row_size: row_size as usize,
            size,
        }
    }

    fn pipeline(
        &self,
        color: DXGI_FORMAT,
        depth: Option<DXGI_FORMAT>,
        samples: u32,
    ) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
        let [vertex, pixel] = shaders()?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        let element = |name, offset| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            ..Default::default()
        };
        let elements = [element(s!("PLACE"), 0), element(s!("COLOR"), 16)];
        let root = D3D12_ROOT_SIGNATURE_DESC {
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
            ..Default::default()
        };
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
        formats[0] = color;
        unsafe {
            let mut blob = None;
            D3D12SerializeRootSignature(&root, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(at("D3D12SerializeRootSignature"))?;
            let blob = blob.ok_or("D3D12SerializeRootSignature gave no data")?;
            let root: ID3D12RootSignature = self
                .device
                .CreateRootSignature(
                    0,
                    std::slice::from_raw_parts(
                        blob.GetBufferPointer().cast::<u8>(),
                        blob.GetBufferSize(),
                    ),
                )
                .map_err(at("CreateRootSignature"))?;
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: borrowed(&root),
                VS: code(&vertex),
                PS: code(&pixel),
                BlendState: blend,
                SampleMask: u32::MAX,
                // The corners of a face have no fixed order.
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                    DepthEnable: depth.is_some().into(),
                    DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                    DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                    ..Default::default()
                },
                InputLayout: D3D12_INPUT_LAYOUT_DESC {
                    pInputElementDescs: elements.as_ptr(),
                    NumElements: elements.len() as u32,
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: formats,
                DSVFormat: depth.unwrap_or(DXGI_FORMAT_UNKNOWN),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: samples,
                    Quality: 0,
                },
                ..Default::default()
            };
            let pipeline = self
                .device
                .CreateGraphicsPipelineState(&desc)
                .map_err(at("CreateGraphicsPipelineState"))?;
            Ok((root, pipeline))
        }
    }
}

const ONE_SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC {
    Count: 1,
    Quality: 0,
};

/// The format of the view, because the texture itself may be typeless.
fn color_format(desc: &TextureSwapChainDesc) -> Result<DXGI_FORMAT, String> {
    let plan = textures::plan(Some(desc)).map_err(|code| format!("{desc:?}: {code}"))?;
    Ok(DXGI_FORMAT(plan.view_format as i32))
}

/// Like [`color_format`].
fn depth_format(desc: &TextureSwapChainDesc) -> DXGI_FORMAT {
    match desc.format {
        FORMAT_D16_UNORM => DXGI_FORMAT_D16_UNORM,
        FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_D24_UNORM_S8_UINT,
        FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
        _ => DXGI_FORMAT_D32_FLOAT,
    }
}

/// The Direct3D 12 texture behind a [`Texture`].
fn resource(texture: &Texture) -> Result<&ID3D12Resource, String> {
    match texture {
        Texture::D3D12(texture) => Ok(texture),
        other => Err(format!("{other:?} is no Direct3D 12 texture")),
    }
}

/// What a call that gives a texture wrote.
fn given(buffer: *mut c_void) -> Option<ID3D12Resource> {
    // The call gave us one reference.
    (!buffer.is_null()).then(|| unsafe { ID3D12Resource::from_raw(buffer) })
}

/// The state in which LibOVR gives a texture to the game.
fn resting_state(texture: &ID3D12Resource) -> D3D12_RESOURCE_STATES {
    let (mut mark, mut size) = (0u8, 1);
    let read =
        unsafe { texture.GetPrivateData(&IS_MIRROR, &mut size, Some((&raw mut mark).cast())) };
    if read.is_ok() {
        MIRROR_STATE
    } else {
        CHAIN_STATE
    }
}

impl graphics::Gpu for Gpu {
    fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    fn luid(&self) -> LUID {
        unsafe { self.device.GetAdapterLuid() }
    }

    fn second(&self) -> Result<Option<Box<dyn graphics::Gpu>>, String> {
        let gpu = Self::on(self.device.clone(), self.adapter_name.clone())?;
        Ok(Some(Box::new(gpu)))
    }

    fn create_chain(
        &self,
        api: &Api,
        session: Session,
        desc: *const TextureSwapChainDesc,
        chain: *mut SwapChain,
    ) -> OvrResult {
        unsafe { (api.create_chain)(session, self.queue.as_raw(), desc, chain) }
    }

    fn chain_buffer(
        &self,
        api: &Api,
        session: Session,
        chain: SwapChain,
        index: i32,
    ) -> (OvrResult, Option<Texture>) {
        let (iid, mut buffer) = (guid(&ID3D12Resource::IID), null_mut());
        let result = unsafe { (api.get_chain_buffer)(session, chain, index, iid, &mut buffer) };
        (result, given(buffer).map(Texture::D3D12))
    }

    fn create_mirror(
        &self,
        api: &Api,
        session: Session,
        desc: *const MirrorTextureDesc,
        mirror: *mut Mirror,
        with_options: bool,
    ) -> Option<OvrResult> {
        let queue = self.queue.as_raw();
        Some(unsafe {
            if with_options {
                (api.create_mirror)(session, queue, desc, mirror)
            } else {
                (api.create_mirror_dx)(session, queue, desc, mirror)
            }
        })
    }

    fn mirror_buffer(
        &self,
        api: &Api,
        session: Session,
        mirror: Mirror,
    ) -> (OvrResult, Option<Texture>) {
        let (iid, mut buffer) = (guid(&ID3D12Resource::IID), null_mut());
        let result = unsafe { (api.get_mirror_buffer)(session, mirror, iid, &mut buffer) };
        let texture = given(buffer);
        if let Some(texture) = &texture {
            let mark = 1u8;
            let marked =
                unsafe { texture.SetPrivateData(&IS_MIRROR, 1, Some((&raw const mark).cast())) };
            if let Err(e) = marked {
                eprintln!("oxivr-testgame: SetPrivateData: {e}");
            }
        }
        (result, texture.map(Texture::D3D12))
    }

    fn shape(&self, texture: &Texture, _: &TextureSwapChainDesc) -> Option<Shape> {
        let desc = unsafe { resource(texture).ok()?.GetDesc() };
        Some(Shape {
            mips: desc.MipLevels.into(),
            slices: desc.DepthOrArraySize.into(),
            samples: desc.SampleDesc.Count,
        })
    }

    fn fill(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        parts: &[(Option<[i32; 4]>, [f32; 4])],
    ) -> Outcome {
        let texture = resource(texture)?;
        let (_heap, view) = self.color_view(texture, desc)?;
        let recorder = self.record(texture)?;
        recorder.transition(texture, CHAIN_STATE, D3D12_RESOURCE_STATE_RENDER_TARGET);
        for (part, color) in parts {
            let part = part.map(|[left, top, right, bottom]| {
                [RECT {
                    left,
                    top,
                    right,
                    bottom,
                }]
            });
            unsafe {
                recorder
                    .list
                    .ClearRenderTargetView(view, color, part.as_ref().map(|p| &p[..]));
            }
        }
        recorder.transition(texture, D3D12_RESOURCE_STATE_RENDER_TARGET, CHAIN_STATE);
        Ok(())
    }

    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome {
        let texture = resource(texture)?;
        let (_heap, view) = self.depth_view(texture, desc)?;
        let recorder = self.record(texture)?;
        recorder.transition(texture, CHAIN_STATE, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        unsafe {
            recorder
                .list
                .ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, depth, 0, None);
        }
        recorder.transition(texture, D3D12_RESOURCE_STATE_DEPTH_WRITE, CHAIN_STATE);
        Ok(())
    }

    fn upload(
        &self,
        texture: &Texture,
        _: &TextureSwapChainDesc,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Outcome {
        let texture = resource(texture)?;
        let Footprint {
            placed,
            rows,
            row_size,
            size,
        } = self.footprint(texture, subresource);
        // The pitch in the buffer is another one than that of the bytes.
        let buffer = self.buffer(size, D3D12_HEAP_TYPE_UPLOAD)?;
        let mut data = null_mut();
        unsafe {
            buffer.Map(0, None, Some(&mut data)).map_err(at("Map"))?;
            let to = std::slice::from_raw_parts_mut(data.cast::<u8>(), size as usize);
            for row in 0..rows {
                let start = row * row_pitch as usize;
                let from = bytes
                    .get(start..start + row_size)
                    .ok_or("an upload has too few bytes")?;
                let start = row * placed.Footprint.RowPitch as usize;
                to[start..start + row_size].copy_from_slice(from);
            }
            buffer.Unmap(0, None);
        }
        let mut recorder = self.record(texture)?;
        recorder.keep(&buffer);
        recorder.transition(texture, CHAIN_STATE, D3D12_RESOURCE_STATE_COPY_DEST);
        recorder.copy(
            &self::subresource(texture, subresource),
            &rows_in(&buffer, placed),
        );
        recorder.transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, CHAIN_STATE);
        Ok(())
    }

    fn draw(
        &self,
        (color, desc): (&Texture, &TextureSwapChainDesc),
        depth: Option<(&Texture, &TextureSwapChainDesc)>,
        vertices: &[Vertex],
    ) -> Outcome {
        // Direct3D makes no empty buffer.
        if vertices.is_empty() {
            return Ok(());
        }
        let color = resource(color)?;
        let (_color_heap, color_view) = self.color_view(color, desc)?;
        let depth = depth
            .map(|(depth, desc)| {
                let depth = resource(depth)?;
                let view = self.depth_view(depth, desc)?;
                Ok::<_, String>((depth, view, depth_format(desc)))
            })
            .transpose()?;

        let size = size_of_val(vertices);
        let corners = self.buffer(size as u64, D3D12_HEAP_TYPE_UPLOAD)?;
        let mut data = null_mut();
        unsafe {
            corners.Map(0, None, Some(&mut data)).map_err(at("Map"))?;
            std::ptr::copy_nonoverlapping(vertices.as_ptr(), data.cast(), vertices.len());
            corners.Unmap(0, None);
        }

        let (format, samples) = (color_format(desc)?, desc.samples as u32);
        let depth_format = depth.as_ref().map(|(_, _, format)| *format);
        let key = [
            format.0 as u32,
            depth_format.unwrap_or(DXGI_FORMAT_UNKNOWN).0 as u32,
            samples,
        ];
        let mut recorder = self.record(color)?;
        if let Entry::Vacant(place) = recorder.pipelines.entry(key) {
            place.insert(self.pipeline(format, depth_format, samples)?);
        }
        recorder.keep(&corners);
        if let Some((depth, ..)) = depth {
            recorder.keep(depth);
        }

        let (root, pipeline) = &recorder.pipelines[&key];
        recorder.transition(color, CHAIN_STATE, D3D12_RESOURCE_STATE_RENDER_TARGET);
        if let Some((depth, ..)) = depth {
            recorder.transition(depth, CHAIN_STATE, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        }
        let depth_view = depth.as_ref().map(|(_, (_, view), _)| &raw const *view);
        let list = &recorder.list;
        unsafe {
            list.SetGraphicsRootSignature(root);
            list.SetPipelineState(pipeline);
            list.OMSetRenderTargets(1, Some(&color_view), false, depth_view);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                Width: desc.width as f32,
                Height: desc.height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]);
            // Without one Direct3D 12 draws nothing.
            list.RSSetScissorRects(&[RECT {
                right: desc.width,
                bottom: desc.height,
                ..Default::default()
            }]);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: corners.GetGPUVirtualAddress(),
                SizeInBytes: size as u32,
                StrideInBytes: size_of::<Vertex>() as u32,
            };
            list.IASetVertexBuffers(0, Some(&[view]));
            list.DrawInstanced(vertices.len() as u32, 1, 0, 0);
        }
        recorder.transition(color, D3D12_RESOURCE_STATE_RENDER_TARGET, CHAIN_STATE);
        if let Some((depth, ..)) = depth {
            recorder.transition(depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, CHAIN_STATE);
        }
        Ok(())
    }

    fn read_back(&self, texture: &Texture, _: &TextureSwapChainDesc) -> Result<Picture, String> {
        let texture = resource(texture)?;
        let desc = unsafe { texture.GetDesc() };
        if !matches!(
            desc.Format,
            DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        ) {
            return Err(format!("cannot read back a texture of {:?}", desc.Format));
        }
        let Footprint {
            placed,
            rows,
            row_size,
            size,
        } = self.footprint(texture, 0);
        let buffer = self.buffer(size, D3D12_HEAP_TYPE_READBACK)?;
        let state = resting_state(texture);
        // The copy comes after everything that is recorded already.
        let mut recorder = self.record(texture)?;
        recorder.keep(&buffer);
        recorder.transition(texture, state, D3D12_RESOURCE_STATE_COPY_SOURCE);
        recorder.copy(&rows_in(&buffer, placed), &subresource(texture, 0));
        recorder.transition(texture, D3D12_RESOURCE_STATE_COPY_SOURCE, state);
        recorder.submit(&self.queue)?;
        recorder.wait(recorder.value)?;
        drop(recorder);

        let (mut data, mut bytes) = (null_mut(), Vec::new());
        unsafe {
            buffer.Map(0, None, Some(&mut data)).map_err(at("Map"))?;
            let from = std::slice::from_raw_parts(data.cast::<u8>(), size as usize);
            for row in from.chunks(placed.Footprint.RowPitch as usize).take(rows) {
                bytes.extend_from_slice(&row[..row_size]);
            }
            buffer.Unmap(0, None);
        }
        Ok(Picture {
            size: Sizei {
                w: desc.Width as i32,
                h: desc.Height as i32,
            },
            bytes,
        })
    }

    fn submit(&self) -> Outcome {
        self.recorder()?.submit(&self.queue)
    }
}

// What only a game in Direct3D 12 can do

pub const CHECKS: &[(&str, Check)] = &[
    ("Direct3D 12 devices", devices),
    ("Direct3D 12 on another adapter", another_adapter),
    ("Direct3D 12 interfaces", interfaces),
    ("Direct3D 12 textures", resources),
    ("Direct3D 12 quick ends", quick_ends),
    ("Direct3D 12 references", references),
];

const SMALL: Sizei = Sizei { w: 256, h: 256 };
const MIRROR: MirrorTextureDesc = MirrorTextureDesc {
    format: FORMAT_R8G8B8A8_UNORM_SRGB,
    width: SMALL.w,
    height: SMALL.h,
    misc_flags: 0,
    options: 0,
};

fn gpu(game: &Game) -> Result<&Gpu, String> {
    own(game.gpu.as_ref()).ok_or("this game does not use Direct3D 12".into())
}

/// Paints, commits and shows one texture. Returns the result of `ovr_EndFrame`.
fn show(game: &Game, chain: &Chain) -> Result<OvrResult, String> {
    chain.paint(GREEN, None)?;
    game.frame(&[&chain.layer()])
}

/// The results of the three calls that take a device: for a chain and for the two mirrors.
fn create_with(game: &Game, device: &impl Interface) -> [OvrResult; 3] {
    let (api, session, device) = (game.api, game.session(), device.as_raw());
    // A handle that a call returns by mistake ends with the session.
    unsafe {
        [
            (api.create_chain)(session, device, &color(SMALL), &mut null_mut()),
            (api.create_mirror)(session, device, &MIRROR, &mut null_mut()),
            (api.create_mirror_dx)(session, device, &MIRROR, &mut null_mut()),
        ]
    }
}

fn devices(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let device = &gpu(&game)?.device;
    r.equal(
        "a device instead of a queue",
        [ERROR_INVALID_PARAMETER; 3],
        create_with(&game, device),
    );
    let compute = queue_of(device, D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
    r.equal(
        "a COMPUTE queue",
        [ERROR_DISPLAY_INIT; 3],
        create_with(&game, &compute),
    );
    let chain = game.chain(&color(SMALL))?;
    r.equal("a frame after them", Ok(SUCCESS), show(&game, &chain));
    Ok(())
}

fn another_adapter(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let ours = game.gpu.luid();
    let factory: IDXGIFactory4 =
        unsafe { CreateDXGIFactory1() }.map_err(at("CreateDXGIFactory1"))?;
    let device = (0..)
        .map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok())
        .filter(|adapter| unsafe { adapter.GetDesc1() }.is_ok_and(|d| d.AdapterLuid != ours))
        // An old card may have no Direct3D 12.
        .find_map(|adapter| device_on(&adapter).ok());
    r.sample("another_adapter", json!(device.is_some()));
    if let Some(device) = device {
        let queue = queue_of(&device, D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        r.equal(
            "a queue on it",
            [ERROR_MISMATCHED_ADAPTERS; 3],
            create_with(&game, &queue),
        );
    }
    Ok(())
}

fn interfaces(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let session = game.session();
    let chain = game.chain(&color(SMALL))?;
    let mirror = game.mirror(&MIRROR, true)?;
    for (name, iid, codes) in [
        ("ID3D12Resource", ID3D12Resource::IID, [SUCCESS; 2]),
        ("ID3D12Object", ID3D12Object::IID, [SUCCESS; 2]),
        ("IUnknown", IUnknown::IID, [SUCCESS; 2]),
        (
            "ID3D11Texture2D",
            ID3D11Texture2D::IID,
            [ERROR_INVALID_PARAMETER, ERROR_INITIALIZE],
        ),
    ] {
        let (mut buffers, iid) = ([null_mut(); 2], guid(&iid));
        let [of_chain, of_mirror] = &mut buffers;
        let results = unsafe {
            [
                (api.get_chain_buffer)(session, chain.handle(), 0, iid, of_chain),
                (api.get_mirror_buffer)(session, mirror.handle(), iid, of_mirror),
            ]
        };
        let given = buffers.map(|buffer| {
            let given = !buffer.is_null();
            if given {
                // The call gave us one reference, which ends here.
                drop(unsafe { IUnknown::from_raw(buffer) });
            }
            given
        });
        r.equal(
            &format!("{name} of a chain and of the mirror"),
            (codes, codes.map(|code| code == SUCCESS)),
            (results, given),
        );
    }
    Ok(())
}

fn resources(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let base = color(SMALL);
    let typeless = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_DX_TYPELESS,
        ..base
    };
    let for_compute = TextureSwapChainDesc {
        bind_flags: TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_UNORDERED_ACCESS,
        ..typeless
    };
    let target = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    for (name, desc, format, flags) in [
        (
            "R8G8B8A8_UNORM_SRGB",
            base,
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            target,
        ),
        (
            "DX_Typeless",
            typeless,
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
            target,
        ),
        (
            "DX_Typeless with unordered access",
            for_compute,
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
            target | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ),
        (
            "D32",
            plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL),
            DXGI_FORMAT_R32_TYPELESS,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        ),
    ] {
        let chain = game.chain(&desc)?;
        let got = unsafe { resource(&chain.texture(-1)?)?.GetDesc() };
        // The library may set more flags.
        r.equal(
            &format!("format and flags: {name}"),
            (format, flags),
            (got.Format, got.Flags & flags),
        );
    }

    let mirror = game.mirror(
        &MirrorTextureDesc {
            misc_flags: TEXTURE_MISC_DX_TYPELESS,
            ..MIRROR
        },
        true,
    )?;
    let got = unsafe { resource(&mirror.texture()?)?.GetDesc() };
    r.equal(
        "format and flags: mirror with DX_Typeless",
        (DXGI_FORMAT_R8G8B8A8_TYPELESS, target),
        (got.Format, got.Flags & target),
    );

    let chain = game.chain(&TextureSwapChainDesc {
        mips: 0,
        misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
        ..color(Sizei { w: 512, h: 512 })
    })?;
    let got = unsafe { resource(&chain.texture(-1)?)?.GetDesc() };
    r.equal("mips 0 with AutoGenerateMips", 10, got.MipLevels);
    Ok(())
}

/// The library must wait for the GPU before it releases textures.
fn quick_ends(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let gpu = gpu(&game)?;
    for i in 0..30 {
        let chain = game.chain(&TextureSwapChainDesc {
            static_image: i % 2,
            ..color(Sizei { w: 1024, h: 1024 })
        })?;
        chain.paint(GREEN, None)?;
        graphics::Gpu::submit(gpu)?;
        // Then only the library holds the texture, as in a game that trusts it.
        gpu.forget()?;
    }
    r.equal("30 textures drawn and destroyed", Ok(()), gpu.finish());
    let chain = game.chain(&color(SMALL))?;
    r.equal("a frame after them", Ok(SUCCESS), show(&game, &chain));
    Ok(())
}

/// When the last texture is gone, the library lets go of the queue.
fn references(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let queue = &gpu(&game)?.queue;
    let count = || unsafe {
        let queue: &IUnknown = queue.into();
        let table = queue.vtable();
        (table.AddRef)(queue.as_raw());
        (table.Release)(queue.as_raw())
    };
    let before = count();
    let chain = game.chain(&color(SMALL))?;
    let mirror = game.mirror(&MIRROR, true)?;
    game.api.ok("ovr_EndFrame", show(&game, &chain)?)?;
    drop(chain);
    drop(mirror);
    r.equal("queue without textures", before, count());
    Ok(())
}
