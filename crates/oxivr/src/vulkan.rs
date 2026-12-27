//! What OxiVR does on the queue of a Vulkan game.
//!
//! The order of submits alone orders nothing in Vulkan, and the shared fence only orders us and
//! Direct3D 11. So every copy starts with a barrier after the game's own drawing and ends with one
//! that holds back the game's next work.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ash::khr::{external_memory_win32, external_semaphore_win32};
use ash::vk::{self, Handle};
use oxivr_core::abi::*;
use oxivr_core::graphics::{
    Content, GameApi, SharePlan, block_bytes, vk_format, vk_image, vk_share_format,
};
use oxivr_core::textures::{DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, TexturePlan};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

use crate::d3d11::Buffers;
use crate::guard::{OvrError, Result, log_once};
use crate::session::Session;
use crate::shared::{
    Api, Bring, Rows, SharedHandle, Turn, Turns, log_all_in_memory, log_shared,
    log_texture_in_memory,
};
use crate::xr::Luid;

/// A failed step as a text: sometimes the picture has another way, and the game sees nothing.
type Step<T> = std::result::Result<T, String>;

fn step<T>(name: &str, result: ash::prelude::VkResult<T>) -> Step<T> {
    result.map_err(|error| format!("{name}: {error:?}"))
}

/// What the game has told the session about its Vulkan.
#[derive(Default)]
pub struct Setup {
    /// The functions of the only instance that this session may use.
    instance: Option<Instance>,
    physical_device: Option<vk::PhysicalDevice>,
    /// The queue for our next submit; 0 until the game sets one. The game may change it at any
    /// time, also to one of its next `VkDevice`.
    queue: Arc<AtomicU64>,
}

impl Setup {
    pub fn has_queue(&self) -> bool {
        self.queue.load(Ordering::Relaxed) != 0
    }
}

/// `ash` ends the process when a function is missing that it cannot find, so [`Instance::has`]
/// comes before every one that is no part of Vulkan 1.0.
#[derive(Clone)]
struct Instance {
    get: vk::PFN_vkGetInstanceProcAddr,
    functions: ash::Instance,
}

/// The extension has the function with a suffix, Vulkan 1.1 has it without. Which one is there
/// depends on what the game has enabled.
fn instance_function(
    get: vk::PFN_vkGetInstanceProcAddr,
    instance: vk::Instance,
    name: &CStr,
) -> vk::PFN_vkVoidFunction {
    let extension = [name.to_bytes(), b"KHR\0"].concat();
    // SAFETY: both names end with a zero byte, and the instance is the one of the game.
    unsafe { get(instance, extension.as_ptr().cast()).or_else(|| get(instance, name.as_ptr())) }
}

impl Instance {
    /// `None` when the game has no Vulkan that we can use.
    fn load(instance: vk::Instance) -> Option<Self> {
        // Only the library that the game has loaded already.
        let module = unsafe { GetModuleHandleW(w!("vulkan-1.dll")) }.ok()?;
        let get = unsafe { GetProcAddress(module, s!("vkGetInstanceProcAddr")) }?;
        // SAFETY: the type of this function in Vulkan.
        let get: vk::PFN_vkGetInstanceProcAddr = unsafe { std::mem::transmute(get) };
        let address = |name: &CStr| {
            instance_function(get, instance, name)
                .map_or(ptr::null(), |function| function as *const std::ffi::c_void)
        };
        let functions = unsafe { ash::Instance::load_with(address, instance) };
        let loaded = Self { get, functions };
        loaded
            .has(c"vkGetPhysicalDeviceProperties2")
            .then_some(loaded)
    }

    fn has(&self, name: &CStr) -> bool {
        instance_function(self.get, self.functions.handle(), name).is_some()
    }
}

/// `ovr_GetSessionPhysicalDeviceVk`
pub fn physical_device(
    session: &Session,
    luid: Luid,
    instance: vk::Instance,
) -> Result<vk::PhysicalDevice> {
    let failed =
        |code, text: String| OvrError::new(code, format!("ovr_GetSessionPhysicalDeviceVk: {text}"));
    let mut setup = session.vulkan.lock().unwrap();
    if setup.instance.is_none() {
        setup.instance = Instance::load(instance);
    }
    let known = setup.instance.as_ref().ok_or_else(|| {
        failed(
            ERROR_INITIALIZE_VULKAN,
            "the functions of Vulkan are missing".into(),
        )
    })?;
    if known.functions.handle() != instance {
        return Err(failed(
            ERROR_REINITIALIZATION,
            "the session uses another instance already".into(),
        ));
    }
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&luid.LowPart.to_le_bytes());
    bytes[4..].copy_from_slice(&luid.HighPart.to_le_bytes());
    let devices = unsafe { known.functions.enumerate_physical_devices() };
    let found = step("vkEnumeratePhysicalDevices", devices)
        .map_err(|why| failed(ERROR_INITIALIZE_VULKAN, why))?
        .into_iter()
        .find(|&device| {
            let mut id = vk::PhysicalDeviceIDProperties::default();
            let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
            unsafe {
                known
                    .functions
                    .get_physical_device_properties2(device, &mut properties)
            };
            id.device_luid_valid != 0 && id.device_luid == bytes
        })
        .ok_or_else(|| {
            failed(
                ERROR_DEVICE_UNAVAILABLE,
                "no Vulkan device has this LUID".into(),
            )
        })?;
    setup.physical_device = Some(found);
    Ok(found)
}

/// `ovr_SetSynchronizationQueueVk`
pub fn set_queue(session: &Session, queue: vk::Queue) -> Result<()> {
    let setup = session.vulkan.lock().unwrap();
    setup.queue.store(queue.as_raw(), Ordering::Relaxed);
    Ok(())
}

pub fn open(device: vk::Device, setup: &Mutex<Setup>, turns: &Turns) -> Result<Box<dyn Api>> {
    let setup = setup.lock().unwrap();
    let (Some(instance), Some(physical_device)) = (&setup.instance, setup.physical_device) else {
        return Err(OvrError::new(
            ERROR_INITIALIZE_VULKAN,
            "the game has not called ovr_GetSessionPhysicalDeviceVk",
        ));
    };
    let functions = &instance.functions;
    let families =
        unsafe { functions.get_physical_device_queue_family_properties(physical_device) };
    // A queue does not tell its family. Every desktop driver has one with graphics, and LibOVR
    // games draw on it.
    let family = families
        .iter()
        .position(|family| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .ok_or_else(|| call_failed("the Vulkan device has no graphics queue".into()))?
        as u32;
    let device = unsafe { ash::Device::load(functions.fp_v1_0(), device) };
    let info = vk::CommandPoolCreateInfo::default()
        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
        .queue_family_index(family);
    let pool = step("vkCreateCommandPool", unsafe {
        device.create_command_pool(&info, None)
    })
    .map_err(call_failed)?;
    let mut vulkan = Vulkan {
        instance: instance.clone(),
        physical_device,
        memory: unsafe { functions.get_physical_device_memory_properties(physical_device) },
        device: Arc::new(device),
        family,
        pool,
        queue: setup.queue.clone(),
        last_queue: None,
        works: Vec::new(),
        stuck: false,
        semaphore: vk::Semaphore::null(),
        timeline: false,
        sharing: Sharing::Unproven,
        chains: BTreeMap::new(),
        mirror: None,
    };
    if let Err(why) = vulkan.import_fence(turns) {
        vulkan.sharing = Sharing::No;
        log_all_in_memory(GameApi::Vulkan, &why);
    }
    Ok(Box::new(vulkan))
}

fn call_failed(why: String) -> OvrError {
    OvrError::new(ERROR_INVALID_OPERATION, format!("Vulkan: {why}"))
}

fn copy_failed(why: String) -> OvrError {
    OvrError::new(
        ERROR_SERVICE_ERROR,
        format!("cannot copy a picture with Vulkan: {why}"),
    )
}

/// Whether the shared fence is usable.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sharing {
    /// It is imported, but no queue has used it yet.
    Unproven,
    Yes,
    No,
}

/// One submit of ours. The fence tells when the GPU has finished it.
struct Work {
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    pending: bool,
}

struct Vulkan {
    instance: Instance,
    physical_device: vk::PhysicalDevice,
    memory: vk::PhysicalDeviceMemoryProperties,
    device: Arc<ash::Device>,
    /// Queue family of all our work
    family: u32,
    pool: vk::CommandPool,
    /// `Setup::queue`
    queue: Arc<AtomicU64>,
    /// The queue of our last submit, or before it the one that was set when the first texture was
    /// made. So it belongs to our device. The game may have set another one since.
    last_queue: Option<vk::Queue>,
    works: Vec<Work>,
    /// The empty turn never ended, so the queue takes no more work.
    stuck: bool,
    /// The shared fence
    semaphore: vk::Semaphore,
    timeline: bool,
    sharing: Sharing,
    chains: BTreeMap<usize, Chain>,
    mirror: Option<(usize, Mirror)>,
}

/// An image with memory of its own.
struct Image {
    device: Arc<ash::Device>,
    image: vk::Image,
    memory: vk::DeviceMemory,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: whoever drops it has waited for the GPU. Vulkan ignores a NULL memory.
        unsafe {
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

struct Buffer {
    device: Arc<ash::Device>,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: as for `Image`. This also ends a mapping.
        unsafe {
            self.device.destroy_buffer(self.buffer, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

/// A buffer that the CPU reads or writes.
struct Mapped {
    buffer: Buffer,
    bytes: *mut u8,
    size: usize,
}

// SAFETY: the memory stays mapped until the drop, and only the holder of submit_lock touches it.
unsafe impl Send for Mapped {}

impl Mapped {
    /// The caller has waited for the work that writes here.
    fn bytes(&self) -> &[u8] {
        // SAFETY: Vulkan has mapped this many bytes.
        unsafe { std::slice::from_raw_parts(self.bytes, self.size) }
    }

    /// The caller has waited for the work that reads here.
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: Vulkan has mapped this many bytes.
        unsafe { std::slice::from_raw_parts_mut(self.bytes, self.size) }
    }
}

/// Where one face and level lies in a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    face: usize,
    mip: u32,
    width: u32,
    height: u32,
    offset: usize,
    /// Texels from one row to the next
    row_texels: u32,
    /// The same in bytes. For BC formats a row is one of blocks.
    pitch: u32,
    size: usize,
}

/// How a buffer stores a picture.
#[derive(Clone, Copy)]
struct Grid {
    /// Width and height are rounded up to this.
    round: u32,
    /// Edge length of a block of texels, 1 without compression
    block: u32,
    /// Bytes per block
    bytes: u32,
}

/// The parts lie one after the other.
fn parts(width: u32, height: u32, faces: usize, mips: u32, grid: Grid) -> Vec<Part> {
    let mut offset = 0;
    let mut parts = Vec::new();
    for face in 0..faces {
        for mip in 0..mips {
            let (width, height) = ((width >> mip).max(1), (height >> mip).max(1));
            let row_texels = width.next_multiple_of(grid.round);
            let rows = height.next_multiple_of(grid.round) / grid.block;
            let pitch = row_texels / grid.block * grid.bytes;
            let size = pitch as usize * rows as usize;
            parts.push(Part {
                face,
                mip,
                width,
                height,
                offset,
                row_texels,
                pitch,
                size,
            });
            // Vulkan wants a multiple of 4 and of a block, which has 16 bytes at most.
            offset = (offset + size).next_multiple_of(16);
        }
    }
    parts
}

fn buffer_size(parts: &[Part]) -> usize {
    parts.last().map_or(0, |part| part.offset + part.size)
}

/// Bytes per texel in one of our textures.
/// shortcut: BGRX counts as 4, but a driver with `VK_FORMAT_B8G8R8_*` would copy 3, so its picture
/// would be wrong; no card is known to have it. Then it needs a blit into a 32-bit image.
fn texel_bytes(view_format: u32) -> u32 {
    match view_format {
        DXGI_FORMAT_R16_UNORM => 2,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 8,
        _ => 4,
    }
}

struct Chain {
    /// Depth with more than one sample. Before the images, because its views belong to them.
    shader: Option<DepthShader>,
    /// The ring of the game
    images: Vec<Image>,
    format: vk::Format,
    aspect: vk::ImageAspectFlags,
    /// The layout in which the game gets the images and must leave them
    home: vk::ImageLayout,
    samples: i32,
    size: vk::Extent2D,
    share: SharePlan,
    share_format: vk::Format,
    /// In the buffer of `way`
    parts: Vec<Part>,
    handles: Vec<SharedHandle>,
    /// `None` until the game has set a queue
    way: Option<Way>,
}

/// How the pictures of a chain get to Direct3D 11.
enum Way {
    Shared {
        /// Our textures, one per face
        faces: Vec<Image>,
        /// Depth cannot be copied from image to image, so it goes through this.
        rows: Option<Buffer>,
    },
    Memory {
        /// Ordinary images for colour, one per face, because only an image can take a resolve.
        faces: Vec<Image>,
        rows: Mapped,
    },
}

impl Way {
    fn faces(&self) -> &[Image] {
        match self {
            Self::Shared { faces, .. } | Self::Memory { faces, .. } => faces,
        }
    }

    fn rows(&self) -> vk::Buffer {
        match self {
            Self::Shared { rows, .. } => {
                rows.as_ref().map_or(vk::Buffer::null(), |rows| rows.buffer)
            }
            Self::Memory { rows, .. } => rows.buffer.buffer,
        }
    }
}

struct Mirror {
    /// The game's
    image: Image,
    format: vk::Format,
    size: vk::Extent2D,
    /// DXGI format of our texture
    view_format: u32,
    handle: Option<SharedHandle>,
    way: Option<MirrorWay>,
    /// The work of the last picture that went through `MirrorWay::Memory`
    shown: Option<usize>,
}

enum MirrorWay {
    Shared(Image),
    Memory(Mapped),
}

/// One side of a barrier.
#[derive(Clone, Copy)]
struct Scope(vk::PipelineStageFlags, vk::AccessFlags);

impl Scope {
    /// Everything on the queue before us, above all the drawing of the game.
    const EARLIER: Self = Self(
        vk::PipelineStageFlags::ALL_COMMANDS,
        vk::AccessFlags::MEMORY_WRITE,
    );
    const LATER: Self = Self(
        vk::PipelineStageFlags::ALL_COMMANDS,
        vk::AccessFlags::from_raw(
            vk::AccessFlags::MEMORY_READ.as_raw() | vk::AccessFlags::MEMORY_WRITE.as_raw(),
        ),
    );
    /// Also the CPU. Coherent memory needs this too.
    const LATER_AND_HOST: Self = Self(
        vk::PipelineStageFlags::from_raw(
            vk::PipelineStageFlags::ALL_COMMANDS.as_raw() | vk::PipelineStageFlags::HOST.as_raw(),
        ),
        vk::AccessFlags::from_raw(Self::LATER.1.as_raw() | vk::AccessFlags::HOST_READ.as_raw()),
    );
    const COPY: Self = Self(
        vk::PipelineStageFlags::TRANSFER,
        vk::AccessFlags::from_raw(
            vk::AccessFlags::TRANSFER_READ.as_raw() | vk::AccessFlags::TRANSFER_WRITE.as_raw(),
        ),
    );
    const COPY_READ: Self = Self(
        vk::PipelineStageFlags::TRANSFER,
        vk::AccessFlags::TRANSFER_READ,
    );
    const COPY_WRITE: Self = Self(
        vk::PipelineStageFlags::TRANSFER,
        vk::AccessFlags::TRANSFER_WRITE,
    );
    const SHADER_AND_COPY: vk::PipelineStageFlags = vk::PipelineStageFlags::from_raw(
        vk::PipelineStageFlags::COMPUTE_SHADER.as_raw() | vk::PipelineStageFlags::TRANSFER.as_raw(),
    );
    /// The shader reads and writes, and a copy follows.
    const RESOLVE: Self = Self(
        Self::SHADER_AND_COPY,
        vk::AccessFlags::from_raw(
            vk::AccessFlags::SHADER_READ.as_raw()
                | vk::AccessFlags::SHADER_WRITE.as_raw()
                | vk::AccessFlags::TRANSFER_WRITE.as_raw(),
        ),
    );
    const RESOLVE_WRITE: Self = Self(
        vk::PipelineStageFlags::COMPUTE_SHADER,
        vk::AccessFlags::SHADER_WRITE,
    );
    /// The copy after the shader has written; the shader has only read the game's image.
    const RESOLVE_AND_COPY_WRITE: Self =
        Self(Self::SHADER_AND_COPY, vk::AccessFlags::TRANSFER_WRITE);
}

/// A new layout or owner for all levels and slices of an image.
struct Change {
    image: vk::Image,
    aspect: vk::ImageAspectFlags,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
    /// Queue families: the one that gives the image away and the one that takes it.
    owners: (u32, u32),
}

impl Change {
    fn new(
        image: vk::Image,
        aspect: vk::ImageAspectFlags,
        from: vk::ImageLayout,
        to: vk::ImageLayout,
    ) -> Self {
        Self {
            image,
            aspect,
            from,
            to,
            owners: (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
        }
    }

    /// For one of our textures: Direct3D 11 is the other owner.
    fn owners(mut self, from: u32, to: u32) -> Self {
        self.owners = (from, to);
        self
    }
}

/// Orders the memory of all buffers and of the images in `changes`.
fn barrier(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    from: Scope,
    to: Scope,
    changes: &[Change],
) {
    let memory = vk::MemoryBarrier::default()
        .src_access_mask(from.1)
        .dst_access_mask(to.1);
    let images: Vec<_> = changes
        .iter()
        .map(|change| {
            vk::ImageMemoryBarrier::default()
                .src_access_mask(from.1)
                .dst_access_mask(to.1)
                .old_layout(change.from)
                .new_layout(change.to)
                .src_queue_family_index(change.owners.0)
                .dst_queue_family_index(change.owners.1)
                .image(change.image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: change.aspect,
                    base_mip_level: 0,
                    level_count: vk::REMAINING_MIP_LEVELS,
                    base_array_layer: 0,
                    layer_count: vk::REMAINING_ARRAY_LAYERS,
                })
        })
        .collect();
    unsafe {
        device.cmd_pipeline_barrier(
            commands,
            from.0,
            to.0,
            vk::DependencyFlags::empty(),
            &[memory],
            &[],
            &images,
        );
    }
}

fn layers(aspect: vk::ImageAspectFlags, mip: u32, layer: u32) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers {
        aspect_mask: aspect,
        mip_level: mip,
        base_array_layer: layer,
        layer_count: 1,
    }
}

fn extent(width: u32, height: u32) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth: 1,
    }
}

/// `part` of a buffer and the same part of an image.
fn region(part: &Part, aspect: vk::ImageAspectFlags, layer: u32) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        buffer_offset: part.offset as u64,
        buffer_row_length: part.row_texels,
        buffer_image_height: 0,
        image_subresource: layers(aspect, part.mip, layer),
        image_offset: vk::Offset3D::default(),
        image_extent: extent(part.width, part.height),
    }
}

impl Vulkan {
    /// Makes `semaphore` from the fence of `turns`.
    fn import_fence(&mut self, turns: &Turns) -> Step<()> {
        for name in [
            c"vkGetPhysicalDeviceImageFormatProperties2",
            c"vkGetPhysicalDeviceExternalSemaphoreProperties",
        ] {
            if !self.instance.has(name) {
                return Err(format!("the game has no {}", name.to_string_lossy()));
            }
        }
        for name in [
            c"vkImportSemaphoreWin32HandleKHR",
            c"vkGetMemoryWin32HandlePropertiesKHR",
        ] {
            let get = self.instance.functions.fp_v1_0().get_device_proc_addr;
            // SAFETY: the name ends with a zero byte, and the device is the one of the game.
            if unsafe { get(self.device.handle(), name.as_ptr()) }.is_none() {
                return Err(format!("the game has no {}", name.to_string_lossy()));
            }
        }
        let kind = vk::ExternalSemaphoreHandleTypeFlags::D3D12_FENCE;
        let importable = |timeline: bool| {
            let mut kind_info =
                vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let mut info = vk::PhysicalDeviceExternalSemaphoreInfo::default().handle_type(kind);
            if timeline {
                info = info.push_next(&mut kind_info);
            }
            let mut answer = vk::ExternalSemaphoreProperties::default();
            unsafe {
                self.instance
                    .functions
                    .get_physical_device_external_semaphore_properties(
                        self.physical_device,
                        &info,
                        &mut answer,
                    );
            }
            answer
                .external_semaphore_features
                .contains(vk::ExternalSemaphoreFeatureFlags::IMPORTABLE)
        };
        // A timeline semaphore wants a feature that no list of extensions can ask the game for, so
        // it is only for a driver that has nothing else and offers it itself.
        self.timeline = !importable(false);
        if self.timeline && !importable(true) {
            return Err("the driver imports no Direct3D fence".into());
        }
        let mut kind_info =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let mut info = vk::SemaphoreCreateInfo::default();
        if self.timeline {
            info = info.push_next(&mut kind_info);
        }
        self.semaphore = step("vkCreateSemaphore", unsafe {
            self.device.create_semaphore(&info, None)
        })?;
        let import = vk::ImportSemaphoreWin32HandleInfoKHR::default()
            .semaphore(self.semaphore)
            .handle_type(kind)
            .handle(turns.handle().0 as isize);
        let functions =
            external_semaphore_win32::Device::new(&self.instance.functions, &self.device);
        step("vkImportSemaphoreWin32HandleKHR", unsafe {
            functions.import_semaphore_win32_handle(&import)
        })
    }

    fn usable(&self) -> Step<()> {
        if self.stuck {
            return Err("the queue of the game never ended an empty submit".into());
        }
        Ok(())
    }

    /// A work that the GPU does not use, as an index of `works`.
    fn work(&mut self) -> Step<usize> {
        for (index, work) in self.works.iter_mut().enumerate() {
            if work.pending
                && matches!(
                    unsafe { self.device.get_fence_status(work.fence) },
                    Ok(true)
                )
            {
                work.pending = false;
            }
            if !work.pending {
                return Ok(index);
            }
        }
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.pool)
            .command_buffer_count(1);
        let commands = step("vkAllocateCommandBuffers", unsafe {
            self.device.allocate_command_buffers(&info)
        })?[0];
        // When this fails, the pool still frees the command buffer.
        let fence = step("vkCreateFence", unsafe {
            self.device.create_fence(&Default::default(), None)
        })?;
        self.works.push(Work {
            commands,
            fence,
            pending: false,
        });
        Ok(self.works.len() - 1)
    }

    /// Starts to record a work. Nothing may fail between this and `submit`.
    fn begin(&mut self) -> Step<(usize, vk::CommandBuffer)> {
        let work = self.work()?;
        let commands = self.works[work].commands;
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        step("vkBeginCommandBuffer", unsafe {
            self.device.begin_command_buffer(commands, &info)
        })?;
        Ok((work, commands))
    }

    /// The only way of our work to the GPU. `commands` are the ones of the work, or none at all.
    fn submit(
        &mut self,
        work: usize,
        commands: &[vk::CommandBuffer],
        turn: Option<Turn>,
    ) -> Step<()> {
        for &commands in commands {
            step("vkEndCommandBuffer", unsafe {
                self.device.end_command_buffer(commands)
            })?;
        }
        self.usable()?;
        let queue = vk::Queue::from_raw(self.queue.load(Ordering::Relaxed));
        if self.last_queue.is_some_and(|last| last != queue) {
            // Barriers order nothing between two queues, and our buffers were last used on the
            // old one.
            self.finish();
        }
        let semaphores = [self.semaphore];
        let (waits, signals) = turn.map_or(([0], [0]), |turn| ([turn.wait], [turn.signal]));
        let mut binary = vk::D3D12FenceSubmitInfoKHR::default()
            .wait_semaphore_values(&waits)
            .signal_semaphore_values(&signals);
        let mut timeline = vk::TimelineSemaphoreSubmitInfo::default()
            .wait_semaphore_values(&waits)
            .signal_semaphore_values(&signals);
        let mut info = vk::SubmitInfo::default().command_buffers(commands);
        if turn.is_some() {
            info = info
                .wait_semaphores(&semaphores)
                .wait_dst_stage_mask(&[vk::PipelineStageFlags::ALL_COMMANDS])
                .signal_semaphores(&semaphores);
            info = if self.timeline {
                info.push_next(&mut timeline)
            } else {
                info.push_next(&mut binary)
            };
        }
        let fence = self.works[work].fence;
        step("vkResetFences", unsafe {
            self.device.reset_fences(&[fence])
        })?;
        step("vkQueueSubmit", unsafe {
            self.device.queue_submit(queue, &[info], fence)
        })?;
        self.works[work].pending = true;
        self.last_queue = Some(queue);
        Ok(())
    }

    /// Waits on the CPU for one work.
    fn wait_for(&mut self, work: usize) -> Step<()> {
        let work = &mut self.works[work];
        if !work.pending {
            return Ok(());
        }
        let ended = unsafe { self.device.wait_for_fences(&[work.fence], true, u64::MAX) };
        // After an error too: a lost device runs nothing any more.
        work.pending = false;
        step("vkWaitForFences", ended)
    }

    /// Waits until the GPU has finished all our work, and with it everything that the game gave to
    /// the same queue before.
    fn finish(&mut self) {
        let pending = self.works.iter().filter(|work| work.pending);
        let fences: Vec<_> = pending.map(|work| work.fence).collect();
        if fences.is_empty() {
            return;
        }
        if let Err(why) = step("vkWaitForFences", unsafe {
            self.device.wait_for_fences(&fences, true, u64::MAX)
        }) {
            log_once(LOG_ERROR, format!("Vulkan, end of our work: {why}"));
        }
        for work in &mut self.works {
            work.pending = false;
        }
    }

    /// Before anything of ours is destroyed.
    fn finish_for_good(&mut self) {
        self.finish();
        let queue = vk::Queue::from_raw(self.queue.load(Ordering::Relaxed));
        // Also what the game has drawn since. With another queue set, neither is ours to wait for:
        // the game may use the old one on another thread, and the new one may belong to another
        // device. Our own fences are enough for everything of ours.
        if !self.stuck
            && self.last_queue == Some(queue)
            && let Err(why) = step("vkQueueWaitIdle", unsafe {
                self.device.queue_wait_idle(queue)
            })
        {
            log_once(LOG_ERROR, format!("Vulkan, end of the queue: {why}"));
        }
    }

    /// One empty turn. The error says why nothing can be shared; see `Turns::proven`.
    fn prove(&mut self, turns: &mut Turns) -> Step<()> {
        const LIMIT_NS: u64 = 5_000_000_000;
        let turn = turns.next();
        let submitted = self
            .work()
            .and_then(|work| self.submit(work, &[], Some(turn)).map(|()| work));
        let work = submitted.inspect_err(|_| turns.give_up())?;
        let proven = turns.proven(turn);
        // Also after a failed proof, because `give_up` has freed the queue.
        let ended = unsafe {
            self.device
                .wait_for_fences(&[self.works[work].fence], true, LIMIT_NS)
        };
        if ended == Err(vk::Result::TIMEOUT) {
            turns.give_up();
            self.stuck = true;
            // Without its fence nobody waits for it again. The fence stays alive, because Vulkan
            // forbids to destroy what is in use.
            self.works.remove(work);
            return self.usable();
        }
        self.works[work].pending = false;
        if let Err(why) = step("vkWaitForFences", ended) {
            turns.give_up();
            return Err(why);
        }
        if !proven {
            return Err("the shared fence never got its value".into());
        }
        Ok(())
    }

    /// The first of these kinds of memory that fits.
    fn memory_type(&self, bits: u32, kinds: &[vk::MemoryPropertyFlags]) -> Step<u32> {
        let types = &self.memory.memory_types[..self.memory.memory_type_count as usize];
        kinds
            .iter()
            .find_map(|&kind| {
                types.iter().enumerate().position(|(index, found)| {
                    bits & (1 << index) != 0 && found.property_flags.contains(kind)
                })
            })
            .map(|index| index as u32)
            .ok_or_else(|| format!("no memory type for {bits:#x}"))
    }

    /// An image without memory.
    fn bare_image(&self, info: &vk::ImageCreateInfo) -> Step<Image> {
        let image = step("vkCreateImage", unsafe {
            self.device.create_image(info, None)
        })?;
        Ok(Image {
            device: self.device.clone(),
            image,
            memory: vk::DeviceMemory::null(),
        })
    }

    fn bind(&self, image: &mut Image, info: &vk::MemoryAllocateInfo) -> Step<()> {
        image.memory = step("vkAllocateMemory", unsafe {
            self.device.allocate_memory(info, None)
        })?;
        step("vkBindImageMemory", unsafe {
            self.device.bind_image_memory(image.image, image.memory, 0)
        })
    }

    fn image(&self, info: &vk::ImageCreateInfo) -> Step<Image> {
        let mut image = self.bare_image(info)?;
        let needs = unsafe { self.device.get_image_memory_requirements(image.image) };
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type(needs.memory_type_bits, DEVICE_MEMORY)?);
        self.bind(&mut image, &info)?;
        Ok(image)
    }

    /// Images for the game. The driver is asked first, because not every card has every format.
    fn game_images(
        &self,
        desc: &TextureSwapChainDesc,
        mips: u32,
        count: usize,
    ) -> Result<Vec<Image>> {
        let (flags, usage) = vk_image(desc);
        let info = image_info(desc.width as u32, desc.height as u32)
            .format(vk::Format::from_raw(vk_format(desc.format).unwrap_or(0)))
            .mip_levels(mips)
            .array_layers(desc.array_size as u32)
            .samples(vk::SampleCountFlags::from_raw(desc.samples as u32))
            .flags(vk::ImageCreateFlags::from_raw(flags))
            .usage(vk::ImageUsageFlags::from_raw(usage));
        let limits = unsafe {
            self.instance
                .functions
                .get_physical_device_image_format_properties(
                    self.physical_device,
                    info.format,
                    info.image_type,
                    info.tiling,
                    info.usage,
                    info.flags,
                )
        };
        let limits = limits
            .ok()
            .filter(|limits| limits.sample_counts.contains(info.samples))
            .ok_or_else(|| {
                OvrError::new(
                    ERROR_UNSUPPORTED,
                    format!("the Vulkan driver cannot make a texture from {desc:?}"),
                )
            })?;
        if info.extent.width > limits.max_extent.width
            || info.extent.height > limits.max_extent.height
            || mips > limits.max_mip_levels
            || info.array_layers > limits.max_array_layers
        {
            return Err(call_failed(format!("too large for the driver: {desc:?}")));
        }
        (0..count)
            .map(|_| self.image(&info))
            .collect::<Step<_>>()
            .map_err(call_failed)
    }

    /// Takes in one of our textures.
    fn shared_image(&self, info: vk::ImageCreateInfo, handle: &SharedHandle) -> Step<Image> {
        const KIND: vk::ExternalMemoryHandleTypeFlags =
            vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE;
        let mut external_info =
            vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(KIND);
        let format_info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(info.format)
            .ty(info.image_type)
            .tiling(info.tiling)
            .usage(info.usage)
            .flags(info.flags)
            .push_next(&mut external_info);
        let mut external = vk::ExternalImageFormatProperties::default();
        let mut answer = vk::ImageFormatProperties2::default().push_next(&mut external);
        step("vkGetPhysicalDeviceImageFormatProperties2", unsafe {
            self.instance
                .functions
                .get_physical_device_image_format_properties2(
                    self.physical_device,
                    &format_info,
                    &mut answer,
                )
        })?;
        if !external
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
        {
            return Err("the driver imports no Direct3D 11 texture of this format".into());
        }

        let mut external_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(KIND);
        let mut image = self.bare_image(&info.push_next(&mut external_info))?;
        let needs = unsafe { self.device.get_image_memory_requirements(image.image) };
        // `import_fence` has looked for its function.
        let functions = external_memory_win32::Device::new(&self.instance.functions, &self.device);
        let mut offers = vk::MemoryWin32HandlePropertiesKHR::default();
        let handle = handle.get().0 as isize;
        step("vkGetMemoryWin32HandlePropertiesKHR", unsafe {
            functions.get_memory_win32_handle_properties(KIND, handle, &mut offers)
        })?;
        let bits = needs.memory_type_bits & offers.memory_type_bits;
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image.image);
        let mut import = vk::ImportMemoryWin32HandleInfoKHR::default()
            .handle_type(KIND)
            .handle(handle);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type(bits, DEVICE_MEMORY)?)
            .push_next(&mut dedicated)
            .push_next(&mut import);
        self.bind(&mut image, &info)?;
        Ok(image)
    }

    fn buffer(
        &self,
        size: usize,
        usage: vk::BufferUsageFlags,
        kinds: &[vk::MemoryPropertyFlags],
    ) -> Step<Buffer> {
        let info = vk::BufferCreateInfo::default()
            .size(size as u64)
            .usage(usage | COPY_BUFFER);
        let mut buffer = Buffer {
            device: self.device.clone(),
            buffer: step("vkCreateBuffer", unsafe {
                self.device.create_buffer(&info, None)
            })?,
            memory: vk::DeviceMemory::null(),
        };
        let needs = unsafe { self.device.get_buffer_memory_requirements(buffer.buffer) };
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type(needs.memory_type_bits, kinds)?);
        buffer.memory = step("vkAllocateMemory", unsafe {
            self.device.allocate_memory(&info, None)
        })?;
        step("vkBindBufferMemory", unsafe {
            self.device
                .bind_buffer_memory(buffer.buffer, buffer.memory, 0)
        })?;
        Ok(buffer)
    }

    fn mapped(&self, size: usize, usage: vk::BufferUsageFlags) -> Step<Mapped> {
        // Vulkan guarantees the second kind. The CPU reads the first one much faster.
        let coherent =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let kinds = [coherent | vk::MemoryPropertyFlags::HOST_CACHED, coherent];
        let buffer = self.buffer(size, usage, &kinds)?;
        let bytes = step("vkMapMemory", unsafe {
            self.device.map_memory(
                buffer.memory,
                0,
                vk::WHOLE_SIZE,
                vk::MemoryMapFlags::empty(),
            )
        })?;
        Ok(Mapped {
            buffer,
            bytes: bytes.cast(),
            size,
        })
    }

    /// Takes in our textures for all faces. `None`: the picture needs the other way.
    /// `dxgi_format` is for the log.
    fn import(
        &self,
        info: vk::ImageCreateInfo,
        dxgi_format: u32,
        handles: &[SharedHandle],
    ) -> Option<Vec<Image>> {
        if self.sharing != Sharing::Yes || handles.is_empty() {
            return None;
        }
        let images: Step<Vec<_>> = handles
            .iter()
            .map(|handle| self.shared_image(info, handle))
            .collect();
        match images {
            Ok(images) => {
                log_shared(GameApi::Vulkan);
                Some(images)
            }
            Err(why) => {
                let vk::Extent3D { width, height, .. } = info.extent;
                log_texture_in_memory(
                    GameApi::Vulkan,
                    &format!("{why}, {width} x {height}, DXGI format {dxgi_format}"),
                );
                None
            }
        }
    }

    /// Decides how the pictures of a chain travel.
    fn chain_way(&self, chain: &Chain) -> Step<(Way, Option<DepthShader>)> {
        let share = &chain.share;
        let mut info = image_info(chain.size.width, chain.size.height)
            .format(chain.share_format)
            .mip_levels(share.mips)
            .usage(SHARED_IMAGE);
        if share.texture_format != share.view_format {
            info = info.flags(vk::ImageCreateFlags::MUTABLE_FORMAT);
        }
        let size = buffer_size(&chain.parts);
        let is_depth = share.content == Content::Depth;
        let with_shader = is_depth && chain.samples > 1;
        let usage = if with_shader {
            vk::BufferUsageFlags::STORAGE_BUFFER
        } else {
            vk::BufferUsageFlags::empty()
        };
        let way = if let Some(faces) = self.import(info, share.texture_format, &chain.handles) {
            let rows = is_depth.then(|| self.buffer(size, usage, DEVICE_MEMORY));
            Way::Shared {
                faces,
                rows: rows.transpose()?,
            }
        } else {
            let count = if share.content == Content::Color {
                share.faces
            } else {
                0
            };
            let info = info
                .flags(vk::ImageCreateFlags::empty())
                .usage(vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST);
            Way::Memory {
                faces: (0..count).map(|_| self.image(&info)).collect::<Step<_>>()?,
                rows: self.mapped(size, usage)?,
            }
        };
        let shader = with_shader.then(|| {
            let part = &chain.parts[0];
            let sample = chain.samples as u32 / 2;
            DepthShader::new(
                &self.device,
                &chain.images,
                chain.format,
                way.rows(),
                part,
                sample,
            )
        });
        Ok((way, shader.transpose()?))
    }

    fn mirror_way(&self, mirror: &Mirror) -> Step<MirrorWay> {
        let info = image_info(mirror.size.width, mirror.size.height)
            .format(mirror.format)
            .usage(SHARED_IMAGE);
        if let Some(image) = self
            .import(info, mirror.view_format, mirror.handle.as_slice())
            .and_then(|mut images| images.pop())
        {
            return Ok(MirrorWay::Shared(image));
        }
        let size = buffer_size(&mirror.parts());
        let rows = self.mapped(size, vk::BufferUsageFlags::empty())?;
        Ok(MirrorWay::Memory(rows))
    }

    /// What a picture needs. `prepare` has made it.
    fn chain(&self, picture: &Bring) -> Option<(&Chain, &Way)> {
        let chain = self.chains.get(&picture.chain)?;
        Some((chain, chain.way.as_ref()?))
    }

    fn bring_all(
        &mut self,
        pictures: &[Bring],
        turns: &mut Turns,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Step<()> {
        let is_shared = |way: &Way| matches!(way, Way::Shared { .. });
        let mut shared = 0;
        for picture in pictures {
            let (_, way) = self.chain(picture).ok_or("a picture has no way over")?;
            shared += usize::from(is_shared(way));
        }
        let (work, commands) = self.begin()?;
        for picture in pictures {
            if let Some((chain, way)) = self.chain(picture) {
                self.record(commands, chain, way, picture.index);
            }
        }
        let turn = (shared > 0).then(|| turns.next());
        self.submit(work, &[commands], turn)?;
        if let Some(turn) = turn {
            turns.taken(turn);
        }
        if shared == pictures.len() {
            return Ok(());
        }
        self.wait_for(work)?;
        for picture in pictures {
            let Some((chain, Way::Memory { rows, .. })) = self.chain(picture) else {
                continue;
            };
            for part in &chain.parts {
                memory(
                    picture,
                    Rows {
                        face: part.face,
                        mip: part.mip,
                        bytes: &rows.bytes()[part.offset..part.offset + part.size],
                        pitch: part.pitch,
                    },
                );
            }
        }
        Ok(())
    }

    /// The copy of one picture with its barriers. No software driver shows a mistake in these.
    fn record(&self, commands: vk::CommandBuffer, chain: &Chain, way: &Way, index: usize) {
        use vk::ImageLayout as Layout;

        const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;
        const DEPTH: vk::ImageAspectFlags = vk::ImageAspectFlags::DEPTH;

        let device = &*self.device;
        let game = chain.images[index].image;
        let (faces, rows) = (way.faces(), way.rows());
        let shared = matches!(way, Way::Shared { .. });
        let shader = chain.shader.as_ref();
        let reading = if shader.is_some() {
            Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
        } else {
            Layout::TRANSFER_SRC_OPTIMAL
        };
        let ours = |from, to| {
            faces
                .iter()
                .map(move |face| Change::new(face.image, COLOR, from, to))
        };

        // For colour the layout stays the same, but our copy must still wait for the drawing.
        let mut changes = vec![Change::new(game, chain.aspect, chain.home, reading)];
        changes.extend(ours(Layout::UNDEFINED, Layout::TRANSFER_DST_OPTIMAL));
        let first = if shader.is_some() {
            Scope::RESOLVE
        } else {
            Scope::COPY
        };
        barrier(device, commands, Scope::EARLIER, first, &changes);

        match chain.share.content {
            Content::Color => {
                self.copy_color(commands, chain, game, faces);
                if !shared {
                    let changes: Vec<_> =
                        ours(Layout::TRANSFER_DST_OPTIMAL, Layout::TRANSFER_SRC_OPTIMAL).collect();
                    barrier(
                        device,
                        commands,
                        Scope::COPY_WRITE,
                        Scope::COPY_READ,
                        &changes,
                    );
                    for (index, face) in faces.iter().enumerate() {
                        let parts = chain.parts.iter().filter(|part| part.face == index);
                        let regions: Vec<_> = parts.map(|part| region(part, COLOR, 0)).collect();
                        unsafe {
                            device.cmd_copy_image_to_buffer(
                                commands,
                                face.image,
                                Layout::TRANSFER_SRC_OPTIMAL,
                                rows,
                                &regions,
                            );
                        }
                    }
                }
            }
            Content::Depth => {
                let written = if let Some(shader) = shader {
                    shader.run(commands, index);
                    Scope::RESOLVE_WRITE
                } else {
                    let regions = [region(&chain.parts[0], DEPTH, 0)];
                    unsafe {
                        device.cmd_copy_image_to_buffer(commands, game, reading, rows, &regions);
                    }
                    Scope::COPY_WRITE
                };
                if shared {
                    barrier(device, commands, written, Scope::COPY_READ, &[]);
                    let regions = [region(&chain.parts[0], COLOR, 0)];
                    unsafe {
                        device.cmd_copy_buffer_to_image(
                            commands,
                            rows,
                            faces[0].image,
                            Layout::TRANSFER_DST_OPTIMAL,
                            &regions,
                        );
                    }
                }
            }
            Content::Blocks => {
                let parts = chain.parts.iter();
                let regions: Vec<_> = parts
                    .map(|part| region(part, COLOR, part.face as u32))
                    .collect();
                unsafe {
                    device.cmd_copy_image_to_buffer(commands, game, reading, rows, &regions);
                }
            }
        }

        let mut changes = Vec::new();
        if reading != chain.home {
            changes.push(Change::new(game, chain.aspect, reading, chain.home));
        }
        if shared {
            changes.extend(
                ours(Layout::TRANSFER_DST_OPTIMAL, Layout::GENERAL)
                    .map(|change| change.owners(self.family, vk::QUEUE_FAMILY_EXTERNAL)),
            );
        }
        let from = match (shader, shared) {
            (None, _) => Scope::COPY_WRITE,
            (Some(_), true) => Scope::RESOLVE_AND_COPY_WRITE,
            (Some(_), false) => Scope::RESOLVE_WRITE,
        };
        // The game's next work waits for our read.
        let to = if shared {
            Scope::LATER
        } else {
            Scope::LATER_AND_HOST
        };
        barrier(device, commands, from, to, &changes);
    }

    fn copy_color(
        &self,
        commands: vk::CommandBuffer,
        chain: &Chain,
        game: vk::Image,
        faces: &[Image],
    ) {
        const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;
        let from = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        let to = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        for (index, face) in faces.iter().enumerate() {
            let parts = chain.parts.iter().filter(|part| part.face == index);
            if chain.samples > 1 {
                let regions: Vec<_> = parts
                    .map(|part| vk::ImageResolve {
                        src_subresource: layers(COLOR, part.mip, index as u32),
                        dst_subresource: layers(COLOR, part.mip, 0),
                        extent: extent(part.width, part.height),
                        ..Default::default()
                    })
                    .collect();
                unsafe {
                    self.device
                        .cmd_resolve_image(commands, game, from, face.image, to, &regions);
                }
            } else {
                let regions: Vec<_> = parts
                    .map(|part| vk::ImageCopy {
                        src_subresource: layers(COLOR, part.mip, index as u32),
                        dst_subresource: layers(COLOR, part.mip, 0),
                        extent: extent(part.width, part.height),
                        ..Default::default()
                    })
                    .collect();
                unsafe {
                    self.device
                        .cmd_copy_image(commands, game, from, face.image, to, &regions);
                }
            }
        }
    }

    fn show_mirror(&mut self, id: usize, turns: &mut Turns, rows: Option<Rows>) -> Step<()> {
        use vk::ImageLayout as Layout;

        const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;

        let shown = match &self.mirror {
            Some((known, mirror)) if *known == id => mirror.shown,
            _ => return Err("unknown mirror".into()),
        };
        if let Some(work) = shown {
            // Its copy may still read the rows that change now.
            self.wait_for(work)?;
        }
        if let Some((_, mirror)) = &mut self.mirror {
            let parts = mirror.parts();
            match (&mut mirror.way, rows) {
                (Some(MirrorWay::Shared(_)), _) => {}
                (Some(MirrorWay::Memory(mapped)), Some(rows)) => {
                    let pitch = parts[0].pitch as usize;
                    let from = rows.bytes.chunks_exact(rows.pitch as usize);
                    for (to, from) in mapped.bytes_mut().chunks_exact_mut(pitch).zip(from) {
                        to.copy_from_slice(&from[..pitch]);
                    }
                }
                _ => return Err("the mirror has no way over".into()),
            }
        }
        let (work, commands) = self.begin()?;
        let Some((_, mirror)) = &self.mirror else {
            return Ok(());
        };
        let device = &*self.device;
        let game = mirror.image.image;
        let part = &mirror.parts()[0];
        let shared = match &mirror.way {
            Some(MirrorWay::Shared(image)) => Some(image.image),
            _ => None,
        };
        let ours = |from, to| {
            shared.map(|image| {
                Change::new(image, COLOR, Layout::GENERAL, Layout::GENERAL).owners(from, to)
            })
        };

        // The stage of the source also waits for the game's earlier reads.
        let mut changes = vec![Change::new(
            game,
            COLOR,
            Layout::UNDEFINED,
            Layout::TRANSFER_DST_OPTIMAL,
        )];
        changes.extend(ours(vk::QUEUE_FAMILY_EXTERNAL, self.family));
        barrier(device, commands, Scope::EARLIER, Scope::COPY, &changes);

        match &mirror.way {
            Some(MirrorWay::Shared(image)) => {
                let regions = [vk::ImageCopy {
                    src_subresource: layers(COLOR, 0, 0),
                    dst_subresource: layers(COLOR, 0, 0),
                    extent: extent(part.width, part.height),
                    ..Default::default()
                }];
                unsafe {
                    device.cmd_copy_image(
                        commands,
                        image.image,
                        Layout::GENERAL,
                        game,
                        Layout::TRANSFER_DST_OPTIMAL,
                        &regions,
                    );
                }
            }
            // Vulkan makes what the CPU wrote before a submit visible to it, so this needs no
            // barrier for the host.
            Some(MirrorWay::Memory(mapped)) => unsafe {
                device.cmd_copy_buffer_to_image(
                    commands,
                    mapped.buffer.buffer,
                    game,
                    Layout::TRANSFER_DST_OPTIMAL,
                    &[region(part, COLOR, 0)],
                );
            },
            None => {}
        }

        let mut changes = vec![Change::new(
            game,
            COLOR,
            Layout::TRANSFER_DST_OPTIMAL,
            Layout::TRANSFER_SRC_OPTIMAL,
        )];
        changes.extend(ours(self.family, vk::QUEUE_FAMILY_EXTERNAL));
        barrier(device, commands, Scope::COPY_WRITE, Scope::LATER, &changes);

        let turn = shared.map(|_| turns.next());
        self.submit(work, &[commands], turn)?;
        if let Some(turn) = turn {
            turns.taken(turn);
        } else if let Some((_, mirror)) = &mut self.mirror {
            mirror.shown = Some(work);
        }
        Ok(())
    }
}

const DEVICE_MEMORY: &[vk::MemoryPropertyFlags] = &[
    vk::MemoryPropertyFlags::DEVICE_LOCAL,
    vk::MemoryPropertyFlags::empty(),
];

const COPY_BUFFER: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::TRANSFER_SRC.as_raw() | vk::BufferUsageFlags::TRANSFER_DST.as_raw(),
);

/// Fits a texture of Direct3D 11 that can be a render target.
const SHARED_IMAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw()
        | vk::ImageUsageFlags::SAMPLED.as_raw()
        | vk::ImageUsageFlags::TRANSFER_SRC.as_raw()
        | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
);

/// One level, slice and sample.
fn image_info(width: u32, height: u32) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .extent(extent(width, height))
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
}

impl Mirror {
    /// The one part of `MirrorWay::Memory`
    fn parts(&self) -> Vec<Part> {
        let grid = Grid {
            round: 1,
            block: 1,
            bytes: texel_bytes(self.view_format),
        };
        parts(self.size.width, self.size.height, 1, 1, grid)
    }
}

impl Api for Vulkan {
    fn create_chain(
        &mut self,
        id: usize,
        desc: &TextureSwapChainDesc,
        plan: &TexturePlan,
        share: &SharePlan,
        handles: Vec<SharedHandle>,
    ) -> Result<Buffers> {
        self.usable().map_err(call_failed)?;
        let images = self.game_images(desc, share.game_mips, plan.length)?;
        let (aspect, home) = match share.content {
            Content::Color => (
                vk::ImageAspectFlags::COLOR,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ),
            Content::Blocks => (vk::ImageAspectFlags::COLOR, vk::ImageLayout::GENERAL),
            Content::Depth => (
                if matches!(
                    desc.format,
                    FORMAT_D24_UNORM_S8_UINT | FORMAT_D32_FLOAT_S8X24_UINT
                ) {
                    vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
                } else {
                    vk::ImageAspectFlags::DEPTH
                },
                vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
            ),
        };
        if self.queue.load(Ordering::Relaxed) == 0 {
            log_once(
                LOG_INFO,
                "Vulkan: no synchronization queue is set, so the images of a new texture chain \
                 keep the layout UNDEFINED"
                    .into(),
            );
        } else {
            let from = Scope(
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::AccessFlags::empty(),
            );
            let changes: Vec<_> = images
                .iter()
                .map(|image| Change::new(image.image, aspect, vk::ImageLayout::UNDEFINED, home))
                .collect();
            let moved = self.begin().and_then(|(work, commands)| {
                barrier(&self.device, commands, from, Scope::LATER, &changes);
                self.submit(work, &[commands], None)
            });
            moved.map_err(call_failed)?;
        }
        let grid = match share.content {
            Content::Blocks => Grid {
                round: 4,
                block: 4,
                bytes: block_bytes(desc.format),
            },
            // The shader works on squares of 8 x 8.
            Content::Depth if desc.samples > 1 => Grid {
                round: 8,
                block: 1,
                bytes: 4,
            },
            _ => Grid {
                round: 1,
                block: 1,
                bytes: texel_bytes(share.view_format),
            },
        };
        let size = vk::Extent2D {
            width: desc.width as u32,
            height: desc.height as u32,
        };
        let format = |format: Option<i32>| vk::Format::from_raw(format.unwrap_or(0));
        let buffers = images.iter().map(|image| image.image.as_raw()).collect();
        let chain = Chain {
            shader: None,
            images,
            format: format(vk_format(desc.format)),
            aspect,
            home,
            samples: desc.samples,
            size,
            share: *share,
            share_format: format(vk_share_format(share.view_format, desc.format)),
            parts: parts(size.width, size.height, share.faces, share.mips, grid),
            handles,
            way: None,
        };
        self.chains.insert(id, chain);
        Ok(Buffers::Vulkan(buffers))
    }

    fn create_mirror(
        &mut self,
        id: usize,
        desc: &MirrorTextureDesc,
        _texture_format: u32,
        view_format: u32,
        handle: Option<SharedHandle>,
    ) -> Result<Buffers> {
        self.usable().map_err(call_failed)?;
        // Like a colour chain with one level, slice and sample.
        let like = TextureSwapChainDesc {
            texture_type: TEXTURE_2D,
            format: desc.format,
            array_size: 1,
            width: desc.width,
            height: desc.height,
            mips: 1,
            samples: 1,
            static_image: 1,
            misc_flags: desc.misc_flags,
            bind_flags: TEXTURE_BIND_RENDER_TARGET,
        };
        let image = self.game_images(&like, 1, 1)?.remove(0);
        let raw = image.image.as_raw();
        let mirror = Mirror {
            image,
            format: vk::Format::from_raw(vk_format(desc.format).unwrap_or(0)),
            size: vk::Extent2D {
                width: desc.width as u32,
                height: desc.height as u32,
            },
            view_format,
            handle,
            way: None,
            shown: None,
        };
        self.mirror = Some((id, mirror));
        Ok(Buffers::Vulkan(vec![raw]))
    }

    fn prepare(&mut self, turns: &mut Turns) -> Result<()> {
        let queue = self.queue.load(Ordering::Relaxed);
        if queue == 0 {
            return Ok(());
        }
        self.usable().map_err(call_failed)?;
        // A mirror alone gives us nothing to submit, but the game's work on it must still end before
        // the mirror is destroyed.
        self.last_queue
            .get_or_insert_with(|| vk::Queue::from_raw(queue));
        if self.sharing == Sharing::Unproven {
            let proven = self.prove(turns);
            self.usable().map_err(call_failed)?;
            self.sharing = match proven {
                Ok(()) => Sharing::Yes,
                Err(why) => {
                    log_all_in_memory(GameApi::Vulkan, &why);
                    Sharing::No
                }
            };
        }
        let waiting: Vec<_> = self
            .chains
            .iter()
            .filter(|(_, chain)| chain.way.is_none() && chain.share.faces > 0)
            .map(|(&id, _)| id)
            .collect();
        for id in waiting {
            let (way, shader) = self.chain_way(&self.chains[&id]).map_err(call_failed)?;
            if let Some(chain) = self.chains.get_mut(&id) {
                chain.way = Some(way);
                chain.shader = shader;
                // An imported image keeps the texture alive by itself.
                chain.handles.clear();
            }
        }
        let way = match &self.mirror {
            Some((_, mirror)) if mirror.way.is_none() => {
                Some(self.mirror_way(mirror).map_err(call_failed)?)
            }
            _ => None,
        };
        if let (Some(way), Some((_, mirror))) = (way, &mut self.mirror) {
            mirror.way = Some(way);
            mirror.handle = None;
        }
        Ok(())
    }

    fn bring(
        &mut self,
        pictures: &[Bring],
        turns: &mut Turns,
        memory: &mut dyn FnMut(&Bring, Rows),
    ) -> Result<()> {
        self.bring_all(pictures, turns, memory).map_err(copy_failed)
    }

    fn mirror_in_memory(&self) -> bool {
        self.mirror
            .as_ref()
            .is_some_and(|(_, mirror)| !matches!(mirror.way, Some(MirrorWay::Shared(_))))
    }

    fn show(&mut self, mirror: usize, turns: &mut Turns, rows: Option<Rows>) -> Result<()> {
        self.show_mirror(mirror, turns, rows).map_err(copy_failed)
    }

    fn destroy(&mut self, id: usize) {
        self.finish_for_good();
        self.chains.remove(&id);
        self.mirror.take_if(|(known, _)| *known == id);
    }
}

impl Drop for Vulkan {
    fn drop(&mut self) {
        self.finish_for_good();
        self.chains.clear();
        self.mirror = None;
        // SAFETY: the GPU has finished with all of it, or it stays alive.
        unsafe {
            for work in &self.works {
                self.device.destroy_fence(work.fence, None);
            }
            if !self.stuck {
                self.device.destroy_command_pool(self.pool, None);
                self.device.destroy_semaphore(self.semaphore, None);
            }
        }
    }
}

/// Copies depth with more than one sample into a buffer. Vulkan has no copy for it, and the render
/// pass that can resolve it is an extension that games do not enable. It takes the middle sample, like
/// the compositor does for the textures of a Direct3D 11 game.
struct DepthShader {
    device: Arc<ash::Device>,
    /// One per image of the ring, like `sets`
    views: Vec<vk::ImageView>,
    module: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    /// Number of squares of 8 x 8
    groups: (u32, u32),
}

impl DepthShader {
    fn new(
        device: &Arc<ash::Device>,
        images: &[Image],
        format: vk::Format,
        rows: vk::Buffer,
        part: &Part,
        sample: u32,
    ) -> Step<Self> {
        // Its drop cleans up after an error, and Vulkan ignores what is still NULL.
        let mut shader = Self {
            device: device.clone(),
            views: Vec::new(),
            module: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            sets: Vec::new(),
            groups: (part.width.div_ceil(8), part.height.div_ceil(8)),
        };
        for image in images {
            let info = vk::ImageViewCreateInfo::default()
                .image(image.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::DEPTH,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            shader.views.push(step("vkCreateImageView", unsafe {
                device.create_image_view(&info, None)
            })?);
        }

        let info = vk::ShaderModuleCreateInfo::default().code(&DEPTH_SHADER);
        shader.module = step("vkCreateShaderModule", unsafe {
            device.create_shader_module(&info, None)
        })?;
        let kinds = [
            vk::DescriptorType::SAMPLED_IMAGE,
            vk::DescriptorType::STORAGE_BUFFER,
        ];
        let bindings = [0, 1].map(|binding| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(binding)
                .descriptor_type(kinds[binding as usize])
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        });
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        shader.set_layout = step("vkCreateDescriptorSetLayout", unsafe {
            device.create_descriptor_set_layout(&info, None)
        })?;
        let set_layouts = [shader.set_layout];
        let info = vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts);
        shader.layout = step("vkCreatePipelineLayout", unsafe {
            device.create_pipeline_layout(&info, None)
        })?;
        let values = [part.row_texels, sample].map(u32::to_ne_bytes);
        let entries = [0, 1].map(|index| vk::SpecializationMapEntry {
            constant_id: index,
            offset: index * 4,
            size: 4,
        });
        let constants = vk::SpecializationInfo::default()
            .map_entries(&entries)
            .data(values.as_flattened());
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(shader.module)
            .name(c"main")
            .specialization_info(&constants);
        let info = vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(shader.layout);
        let pipelines =
            unsafe { device.create_compute_pipelines(vk::PipelineCache::null(), &[info], None) };
        // With one pipeline an error leaves nothing to destroy.
        shader.pipeline = step(
            "vkCreateComputePipelines",
            pipelines.map_err(|(_, error)| error),
        )?[0];

        let count = images.len() as u32;
        let sizes = kinds.map(|ty| vk::DescriptorPoolSize {
            ty,
            descriptor_count: count,
        });
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(count)
            .pool_sizes(&sizes);
        shader.pool = step("vkCreateDescriptorPool", unsafe {
            device.create_descriptor_pool(&info, None)
        })?;
        let set_layouts = vec![shader.set_layout; images.len()];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(shader.pool)
            .set_layouts(&set_layouts);
        shader.sets = step("vkAllocateDescriptorSets", unsafe {
            device.allocate_descriptor_sets(&info)
        })?;
        for (&set, &view) in shader.sets.iter().zip(&shader.views) {
            let image = [vk::DescriptorImageInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)];
            let buffer = [vk::DescriptorBufferInfo {
                buffer: rows,
                offset: 0,
                range: vk::WHOLE_SIZE,
            }];
            let write = |binding: u32| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(binding)
                    .descriptor_type(kinds[binding as usize])
            };
            let writes = [write(0).image_info(&image), write(1).buffer_info(&buffer)];
            unsafe { device.update_descriptor_sets(&writes, &[]) };
        }
        Ok(shader)
    }

    fn run(&self, commands: vk::CommandBuffer, index: usize) {
        const COMPUTE: vk::PipelineBindPoint = vk::PipelineBindPoint::COMPUTE;
        let sets = [self.sets[index]];
        unsafe {
            self.device
                .cmd_bind_pipeline(commands, COMPUTE, self.pipeline);
            self.device
                .cmd_bind_descriptor_sets(commands, COMPUTE, self.layout, 0, &sets, &[]);
            self.device
                .cmd_dispatch(commands, self.groups.0, self.groups.1, 1);
        }
    }
}

impl Drop for DepthShader {
    fn drop(&mut self) {
        // SAFETY: as for `Image`. The pool frees the sets.
        unsafe {
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_shader_module(self.module, None);
            for &view in &self.views {
                self.device.destroy_image_view(view, None);
            }
        }
    }
}

/// SPIR-V of this shader:
///
/// ```glsl
/// layout(local_size_x = 8, local_size_y = 8) in;
/// layout(constant_id = 0) const uint width = 0;
/// layout(constant_id = 1) const uint sample_index = 0;
/// layout(binding = 0) uniform texture2DMS depth;
/// layout(binding = 1) buffer Rows { float rows[]; };
/// void main() {
///     uvec2 at = gl_GlobalInvocationID.xy;
///     rows[at.y * width + at.x] = texelFetch(depth, ivec2(at), int(sample_index)).x;
/// }
/// ```
#[rustfmt::skip]
const DEPTH_SHADER: [u32; 206] = [
    0x07230203, 0x00010000, 0x00000000, 0x00000021, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0006000f, 0x00000005, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00060010, 0x00000001, 0x00000011, 0x00000008, 0x00000008, 0x00000001, 0x00040047, 0x00000002,
    0x0000000b, 0x0000001c, 0x00040047, 0x00000003, 0x00000006, 0x00000004, 0x00050048, 0x00000004,
    0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x00000004, 0x00000003, 0x00040047, 0x00000005,
    0x00000022, 0x00000000, 0x00040047, 0x00000005, 0x00000021, 0x00000000, 0x00040047, 0x00000006,
    0x00000022, 0x00000000, 0x00040047, 0x00000006, 0x00000021, 0x00000001, 0x00040047, 0x00000007,
    0x00000001, 0x00000000, 0x00040047, 0x00000020, 0x00000001, 0x00000001, 0x00020013, 0x00000008,
    0x00030021, 0x00000009, 0x00000008, 0x00040015, 0x0000000a, 0x00000020, 0x00000000, 0x00030016,
    0x0000000b, 0x00000020, 0x00040017, 0x0000000c, 0x0000000a, 0x00000002, 0x00040017, 0x0000000d,
    0x0000000a, 0x00000003, 0x00040017, 0x0000000e, 0x0000000b, 0x00000004, 0x00040020, 0x0000000f,
    0x00000001, 0x0000000d, 0x0004003b, 0x0000000f, 0x00000002, 0x00000001, 0x00090019, 0x00000010,
    0x0000000b, 0x00000001, 0x00000002, 0x00000000, 0x00000001, 0x00000001, 0x00000000, 0x00040020,
    0x00000011, 0x00000000, 0x00000010, 0x0004003b, 0x00000011, 0x00000005, 0x00000000, 0x0003001d,
    0x00000003, 0x0000000b, 0x0003001e, 0x00000004, 0x00000003, 0x00040020, 0x00000012, 0x00000002,
    0x00000004, 0x0004003b, 0x00000012, 0x00000006, 0x00000002, 0x00040020, 0x00000013, 0x00000002,
    0x0000000b, 0x0004002b, 0x0000000a, 0x00000014, 0x00000000, 0x00040032, 0x0000000a, 0x00000007,
    0x00000000, 0x00040032, 0x0000000a, 0x00000020, 0x00000000, 0x00050036, 0x00000008, 0x00000001,
    0x00000000, 0x00000009, 0x000200f8, 0x00000015, 0x0004003d, 0x0000000d, 0x00000016, 0x00000002,
    0x0007004f, 0x0000000c, 0x00000017, 0x00000016, 0x00000016, 0x00000000, 0x00000001, 0x0004003d,
    0x00000010, 0x00000018, 0x00000005, 0x0007005f, 0x0000000e, 0x00000019, 0x00000018, 0x00000017,
    0x00000040, 0x00000020, 0x00050051, 0x0000000b, 0x0000001a, 0x00000019, 0x00000000, 0x00050051,
    0x0000000a, 0x0000001b, 0x00000016, 0x00000000, 0x00050051, 0x0000000a, 0x0000001c, 0x00000016,
    0x00000001, 0x00050084, 0x0000000a, 0x0000001d, 0x0000001c, 0x00000007, 0x00050080, 0x0000000a,
    0x0000001e, 0x0000001d, 0x0000001b, 0x00060041, 0x00000013, 0x0000001f, 0x00000006, 0x00000014,
    0x0000001e, 0x0003003e, 0x0000001f, 0x0000001a, 0x000100fd, 0x00010038,
];

// A mistyped word would show only at run time.
const _: () = assert!(checksum(&DEPTH_SHADER) == 0xa5ac_3c4f);

const fn checksum(words: &[u32]) -> u32 {
    let (mut sum, mut index) = (0u32, 0);
    while index < words.len() {
        sum = sum.rotate_left(5) ^ words[index];
        index += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_in_a_buffer() {
        let layout = |width, height, faces, mips, (round, block, bytes)| -> Vec<_> {
            let grid = Grid {
                round,
                block,
                bytes,
            };
            let parts = parts(width, height, faces, mips, grid);
            assert_eq!(parts.len(), faces * mips as usize);
            parts
                .iter()
                .map(|part| (part.width, part.height, part.offset, part.pitch, part.size))
                .collect()
        };
        // Colour, with an odd size and all levels down to 1 x 1
        assert_eq!(
            layout(5, 2, 1, 3, (1, 1, 4)),
            [(5, 2, 0, 20, 40), (2, 1, 48, 8, 8), (1, 1, 64, 4, 4)]
        );
        // BC1: the small levels still have a whole block.
        assert_eq!(
            layout(10, 4, 1, 3, (4, 4, 8)),
            [(10, 4, 0, 24, 24), (5, 2, 32, 16, 16), (2, 1, 48, 8, 8)]
        );
        // Depth with samples: the shader fills squares of 8 x 8.
        assert_eq!(layout(9, 3, 1, 1, (8, 1, 4)), [(9, 3, 0, 64, 512)]);
        // The faces of a cube, each with all its levels
        let cube = parts(
            4,
            4,
            6,
            2,
            Grid {
                round: 1,
                block: 1,
                bytes: 8,
            },
        );
        let order: Vec<_> = cube.iter().map(|part| (part.face, part.mip)).collect();
        assert_eq!(order[..3], [(0, 0), (0, 1), (1, 0)]);
        assert_eq!(cube[2].offset, 4 * 4 * 8 + 2 * 2 * 8);
        assert_eq!(buffer_size(&cube), 6 * 160);
        assert_eq!(buffer_size(&[]), 0);
    }
}
