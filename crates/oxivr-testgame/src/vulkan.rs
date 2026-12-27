//! The game in Vulkan. Its extensions, physical device and synchronization queue come from and go
//! to LibOVR as in a real game.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::replace;
use std::ptr::{dangling_mut, null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ash::vk::{self, Handle};
use oxivr_core::abi::*;
use oxivr_core::graphics::{block_bytes, mip_count, vk_format, vk_image};
use serde_json::json;
use windows::Win32::Foundation::LUID;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{s, w};

use crate::checks::{Check, Outcome, start_picture};
use crate::geometry::{Vertex, turned};
use crate::graphics::{self, GREEN, Picture, RED, Shape, Texture, WHITE, own, windows_luid};
use crate::libovr::{Api, Chain, Game, Layer, MirrorTexture, color};
use crate::report::Report;

const fn checksum(words: &[u32]) -> u32 {
    let (mut sum, mut i) = (0u32, 0);
    while i < words.len() {
        sum = sum.rotate_left(5) ^ words[i];
        i += 1;
    }
    sum
}

// A mistyped word would show only at run time.
const _: () = assert!(checksum(&VERTEX) == 0x74c6_c5d0);
const _: () = assert!(checksum(&PIXEL) == 0x2e7a_a8d1);

/// Copies place and colour through: locations 0 and 1, then location 0.
const VERTEX: [u32; 94] = [
    0x07230203, 0x00010000, 0x00000000, 0x0000000f, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0009000f, 0x00000000, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00000003, 0x00000004, 0x00000005, 0x00040047, 0x00000002, 0x0000001e, 0x00000000, 0x00040047,
    0x00000003, 0x0000001e, 0x00000001, 0x00040047, 0x00000004, 0x0000000b, 0x00000000, 0x00040047,
    0x00000005, 0x0000001e, 0x00000000, 0x00020013, 0x00000006, 0x00030021, 0x00000007, 0x00000006,
    0x00030016, 0x00000008, 0x00000020, 0x00040017, 0x00000009, 0x00000008, 0x00000004, 0x00040020,
    0x0000000a, 0x00000001, 0x00000009, 0x00040020, 0x0000000b, 0x00000003, 0x00000009, 0x0004003b,
    0x0000000a, 0x00000002, 0x00000001, 0x0004003b, 0x0000000a, 0x00000003, 0x00000001, 0x0004003b,
    0x0000000b, 0x00000004, 0x00000003, 0x0004003b, 0x0000000b, 0x00000005, 0x00000003, 0x00050036,
    0x00000006, 0x00000001, 0x00000000, 0x00000007, 0x000200f8, 0x0000000c, 0x0004003d, 0x00000009,
    0x0000000d, 0x00000002, 0x0003003e, 0x00000004, 0x0000000d, 0x0004003d, 0x00000009, 0x0000000e,
    0x00000003, 0x0003003e, 0x00000005, 0x0000000e, 0x000100fd, 0x00010038,
];
const PIXEL: [u32; 72] = [
    0x07230203, 0x00010000, 0x00000000, 0x0000000c, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0007000f, 0x00000004, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00000003, 0x00030010, 0x00000001, 0x00000007, 0x00040047, 0x00000002, 0x0000001e, 0x00000000,
    0x00040047, 0x00000003, 0x0000001e, 0x00000000, 0x00020013, 0x00000004, 0x00030021, 0x00000005,
    0x00000004, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000004,
    0x00040020, 0x00000008, 0x00000001, 0x00000007, 0x00040020, 0x00000009, 0x00000003, 0x00000007,
    0x0004003b, 0x00000008, 0x00000002, 0x00000001, 0x0004003b, 0x00000009, 0x00000003, 0x00000003,
    0x00050036, 0x00000004, 0x00000001, 0x00000000, 0x00000005, 0x000200f8, 0x0000000a, 0x0004003d,
    0x00000007, 0x0000000b, 0x00000002, 0x0003003e, 0x00000003, 0x0000000b, 0x000100fd, 0x00010038,
];

/// Adds the failing step to a Vulkan error; use with `map_err`.
fn at(step: &str) -> impl Fn(vk::Result) -> String {
    move |e| format!("{step}: {e}")
}

/// Destroys the instance when the last device on it is gone.
struct Instance(ash::Instance);

impl Instance {
    /// API version 1.1 with those of the extensions that Windows has, and the names of the others.
    fn new(extensions: &str) -> Result<(Self, Vec<String>), String> {
        unsafe {
            // The library stays loaded until the process ends, like in a game.
            let module =
                LoadLibraryW(w!("vulkan-1.dll")).map_err(|e| format!("vulkan-1.dll: {e}"))?;
            let address = GetProcAddress(module, s!("vkGetInstanceProcAddr"))
                .ok_or("vulkan-1.dll has no vkGetInstanceProcAddr")?;
            let entry = ash::Entry::from_static_fn(ash::StaticFn {
                // The name belongs to this type.
                get_instance_proc_addr: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    vk::PFN_vkGetInstanceProcAddr,
                >(address),
            });
            let offered = entry
                .enumerate_instance_extension_properties(None)
                .map_err(at("vkEnumerateInstanceExtensionProperties"))?;
            let (names, left_out) = split(extensions, &offered);
            let pointers: Vec<_> = names.iter().map(|name| name.as_ptr()).collect();
            let application = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
            let info = vk::InstanceCreateInfo::default()
                .application_info(&application)
                .enabled_extension_names(&pointers);
            let instance = entry
                .create_instance(&info, None)
                .map_err(at("vkCreateInstance"))?;
            Ok((Self(instance), left_out))
        }
    }

    fn raw(&self) -> *mut c_void {
        self.0.handle().as_raw() as *mut c_void
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { self.0.destroy_instance(None) };
    }
}

/// The extensions of a list that the driver offers, and those that it does not.
fn split(list: &str, offered: &[vk::ExtensionProperties]) -> (Vec<CString>, Vec<String>) {
    let (mut names, mut left_out) = (Vec::new(), Vec::new());
    for name in list.split_ascii_whitespace() {
        let known = |known: &vk::ExtensionProperties| {
            known
                .extension_name_as_c_str()
                .is_ok_and(|known| known.to_bytes() == name.as_bytes())
        };
        match CString::new(name) {
            Ok(c_name) if offered.iter().any(known) => names.push(c_name),
            _ => left_out.push(name.into()),
        }
    }
    (names, left_out)
}

/// One of LibOVR's lists of extensions, asked for as the SDK does: first its size, then its text.
fn list(
    api: &Api,
    call: &str,
    ask: impl Fn(*mut c_char, *mut u32) -> OvrResult,
) -> Result<String, String> {
    let mut size = 0;
    api.ok(call, ask(null_mut(), &mut size))?;
    let mut text = vec![0u8; size as usize];
    api.ok(call, ask(text.as_mut_ptr().cast(), &mut size))?;
    let text = CStr::from_bytes_until_nul(&text).map_err(|e| format!("{call}: {e}"))?;
    Ok(text.to_string_lossy().into_owned())
}

/// What all devices of a run have in common.
struct Card {
    instance: Instance,
    physical: vk::PhysicalDevice,
    /// Its own LUID. On a computer whose headset hangs on a card without Vulkan it is another one.
    luid: GraphicsLuid,
    name: String,
    /// The first queue family with graphics
    family: u32,
    /// Queues that the game makes: 2 when the family has them
    queues: u32,
    /// Vulkan demands this feature for BC images.
    blocks: bool,
    memory: vk::PhysicalDeviceMemoryProperties,
    extensions: Vec<CString>,
    /// Extensions that LibOVR names and Windows or the driver does not have
    left_out: Vec<String>,
}

impl Card {
    fn new(
        instance: Instance,
        mut left_out: Vec<String>,
        extensions: &str,
        headset: GraphicsLuid,
    ) -> Result<Self, String> {
        let vulkan = &instance.0;
        unsafe {
            let all = vulkan
                .enumerate_physical_devices()
                .map_err(at("vkEnumeratePhysicalDevices"))?;
            let mut found: Option<(vk::PhysicalDevice, GraphicsLuid)> = None;
            for physical in all {
                // The next question is one of Vulkan 1.1.
                if vulkan.get_physical_device_properties(physical).api_version < vk::API_VERSION_1_1
                {
                    continue;
                }
                let mut id = vk::PhysicalDeviceIDProperties::default();
                let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
                vulkan.get_physical_device_properties2(physical, &mut properties);
                if id.device_luid_valid == vk::FALSE {
                    continue;
                }
                let luid = GraphicsLuid {
                    bytes: id.device_luid,
                };
                if luid.bytes == headset.bytes {
                    found = Some((physical, luid));
                    break;
                }
                found.get_or_insert((physical, luid));
            }
            let (physical, luid) = found.ok_or("no Vulkan 1.1 device has a LUID")?;

            let families = vulkan.get_physical_device_queue_family_properties(physical);
            let family = families
                .iter()
                .position(|family| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))
                .ok_or("the Vulkan device has no queue for graphics")?;
            let offered = vulkan
                .enumerate_device_extension_properties(physical)
                .map_err(at("vkEnumerateDeviceExtensionProperties"))?;
            let (extensions, missing) = split(extensions, &offered);
            left_out.extend(missing);
            let properties = vulkan.get_physical_device_properties(physical);
            let name = properties.device_name_as_c_str().unwrap_or_default();
            let features = vulkan.get_physical_device_features(physical);
            Ok(Self {
                physical,
                luid,
                name: name.to_string_lossy().into_owned(),
                family: family as u32,
                queues: families[family].queue_count.min(2),
                blocks: features.texture_compression_bc != vk::FALSE,
                memory: vulkan.get_physical_device_memory_properties(physical),
                extensions,
                left_out,
                instance,
            })
        }
    }
}

/// How a render pass uses its images. All passes with the same images fit the same pipeline.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Pass {
    /// `VkFormat`
    color: Option<i32>,
    depth: Option<i32>,
    samples: u32,
    /// Starts with one colour or depth instead of what is there.
    clear: bool,
}

/// What the game has made for one operation.
enum Own {
    View(vk::ImageView),
    Framebuffer(vk::Framebuffer),
    Buffer(vk::Buffer),
    Memory(vk::DeviceMemory),
}

/// Commands and what they need until the GPU has finished them. The images are not among it: they
/// belong to OxiVR, and the submits in `libovr.rs` come before every call that destroys them.
struct Slot {
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    pending: bool,
    own: Vec<Own>,
}

struct Recorder {
    pool: vk::CommandPool,
    slots: Vec<Slot>,
    /// The slot that takes the next commands
    current: usize,
    /// It has commands that no queue has yet.
    open: bool,
    /// The queue in use
    queue: usize,
    passes: HashMap<Pass, vk::RenderPass>,
    layout: vk::PipelineLayout,
    pipelines: HashMap<Pass, vk::Pipeline>,
}

impl Recorder {
    fn commands(&self) -> vk::CommandBuffer {
        self.slots[self.current].commands
    }

    /// The object lives until the GPU has finished the open commands.
    fn keep(&mut self, own: Own) {
        self.slots[self.current].own.push(own);
    }
}

pub struct Gpu {
    device: ash::Device,
    queues: Vec<vk::Queue>,
    recorder: Mutex<Recorder>,
    card: Arc<Card>,
    /// The LUID that `ovr_Create` gave
    headset: GraphicsLuid,
    /// `attach` tells the library the queue. Only a check for a missing queue says no.
    sets_queue: AtomicBool,
}

/// An image of LibOVR and its description.
type Image<'a> = (vk::Image, &'a TextureSwapChainDesc);

/// The Vulkan image behind a [`Texture`].
fn image(texture: &Texture) -> Result<vk::Image, String> {
    match texture {
        Texture::Vulkan(image) => Ok(*image),
        other => Err(format!("{other:?} is no Vulkan image")),
    }
}

fn format(desc: &TextureSwapChainDesc) -> Result<vk::Format, String> {
    vk_format(desc.format)
        .map(vk::Format::from_raw)
        .ok_or_else(|| format!("no Vulkan format for {desc:?}"))
}

fn is_depth(desc: &TextureSwapChainDesc) -> bool {
    matches!(desc.format, FORMAT_D16_UNORM..=FORMAT_D32_FLOAT_S8X24_UINT)
}

fn is_blocks(desc: &TextureSwapChainDesc) -> bool {
    matches!(desc.format, FORMAT_BC1_UNORM..=FORMAT_BC7_UNORM_SRGB)
}

fn aspects(desc: &TextureSwapChainDesc) -> vk::ImageAspectFlags {
    match desc.format {
        FORMAT_D16_UNORM | FORMAT_D32_FLOAT => vk::ImageAspectFlags::DEPTH,
        FORMAT_D24_UNORM_S8_UINT | FORMAT_D32_FLOAT_S8X24_UINT => {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        }
        _ => vk::ImageAspectFlags::COLOR,
    }
}

/// The layout in which LibOVR hands an image over and expects it back.
fn contract(desc: &TextureSwapChainDesc) -> vk::ImageLayout {
    if is_depth(desc) {
        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
    } else if is_blocks(desc) {
        vk::ImageLayout::GENERAL
    } else {
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL
    }
}

/// The layout for drawing
fn attachment(desc: &TextureSwapChainDesc) -> vk::ImageLayout {
    if is_depth(desc) {
        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
    } else {
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
    }
}

fn extent(desc: &TextureSwapChainDesc) -> vk::Extent2D {
    vk::Extent2D {
        width: desc.width as u32,
        height: desc.height as u32,
    }
}

impl Gpu {
    fn new(card: Arc<Card>, headset: GraphicsLuid) -> Result<Self, String> {
        unsafe {
            let priorities = vec![1.0; card.queues as usize];
            let queues = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(card.family)
                .queue_priorities(&priorities)];
            let names: Vec<_> = card.extensions.iter().map(|name| name.as_ptr()).collect();
            let features =
                vk::PhysicalDeviceFeatures::default().texture_compression_bc(card.blocks);
            let info = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&names)
                .enabled_features(&features);
            let device = card
                .instance
                .0
                .create_device(card.physical, &info, None)
                .map_err(at("vkCreateDevice"))?;
            let queues = (0..card.queues)
                .map(|queue| device.get_device_queue(card.family, queue))
                .collect();
            // From here on the drop of the whole cleans up.
            let gpu = Self {
                device,
                queues,
                recorder: Mutex::new(Recorder {
                    pool: vk::CommandPool::null(),
                    slots: Vec::new(),
                    current: 0,
                    open: false,
                    queue: 0,
                    passes: HashMap::new(),
                    layout: vk::PipelineLayout::null(),
                    pipelines: HashMap::new(),
                }),
                card,
                headset,
                sets_queue: AtomicBool::new(true),
            };
            gpu.prepare()?;
            Ok(gpu)
        }
    }

    fn prepare(&self) -> Outcome {
        let (device, recorder) = (&self.device, &mut *self.recorder.lock().unwrap());
        unsafe {
            let info = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(self.card.family);
            recorder.pool = device
                .create_command_pool(&info, None)
                .map_err(at("vkCreateCommandPool"))?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(recorder.pool)
                .command_buffer_count(3);
            for commands in device
                .allocate_command_buffers(&info)
                .map_err(at("vkAllocateCommandBuffers"))?
            {
                let fence = device
                    .create_fence(&vk::FenceCreateInfo::default(), None)
                    .map_err(at("vkCreateFence"))?;
                recorder.slots.push(Slot {
                    commands,
                    fence,
                    pending: false,
                    own: Vec::new(),
                });
            }
            recorder.layout = device
                .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)
                .map_err(at("vkCreatePipelineLayout"))?;
        }
        Ok(())
    }

    fn device_pointer(&self) -> *mut c_void {
        self.device.handle().as_raw() as *mut c_void
    }

    /// The queue in use, as LibOVR takes it.
    fn queue_pointer(&self) -> *mut c_void {
        let queue = self.recorder.lock().unwrap().queue;
        self.queues[queue].as_raw() as *mut c_void
    }

    /// Gives what is recorded to the queue in use and takes another one for everything after it.
    fn use_queue(&self, queue: usize) -> Outcome {
        graphics::Gpu::submit(self)?;
        let recorder = &mut *self.recorder.lock().unwrap();
        // Nothing else orders the game's work on two queues. The copies that OxiVR has made since
        // the last submit are not covered; those are its own duty.
        for slot in &mut recorder.slots {
            self.wait(slot)?;
        }
        recorder.queue = queue;
        Ok(())
    }

    fn wait(&self, slot: &mut Slot) -> Outcome {
        if slot.pending {
            // Windows resets a GPU after about 2 s, so only a queue that hangs takes longer.
            const LIMIT: Duration = Duration::from_secs(20);
            unsafe {
                self.device
                    .wait_for_fences(&[slot.fence], true, LIMIT.as_nanos() as u64)
                    .map_err(at("vkWaitForFences"))?;
                self.device
                    .reset_fences(&[slot.fence])
                    .map_err(at("vkResetFences"))?;
            }
            slot.pending = false;
        }
        Ok(())
    }

    fn free(&self, own: Own) {
        unsafe {
            match own {
                Own::View(view) => self.device.destroy_image_view(view, None),
                Own::Framebuffer(target) => self.device.destroy_framebuffer(target, None),
                Own::Buffer(buffer) => self.device.destroy_buffer(buffer, None),
                Own::Memory(memory) => self.device.free_memory(memory, None),
            }
        }
    }

    /// Opens the current slot unless it already is.
    fn open_slot(&self, recorder: &mut Recorder) -> Outcome {
        if recorder.open {
            return Ok(());
        }
        let slot = &mut recorder.slots[recorder.current];
        self.wait(slot)?;
        for own in slot.own.drain(..) {
            self.free(own);
        }
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        unsafe { self.device.begin_command_buffer(slot.commands, &info) }
            .map_err(at("vkBeginCommandBuffer"))?;
        recorder.open = true;
        Ok(())
    }

    /// Records something. `work` makes all its objects before its first command, so after an error
    /// the commands of the others are still good.
    fn record<T>(
        &self,
        work: impl FnOnce(&mut Recorder) -> Result<T, String>,
    ) -> Result<T, String> {
        let recorder = &mut *self.recorder.lock().unwrap();
        self.open_slot(recorder)?;
        work(recorder)
    }

    /// Returns the slot that the commands were in, or `None` when there were none.
    fn close(&self, recorder: &mut Recorder) -> Result<Option<usize>, String> {
        if !recorder.open {
            return Ok(None);
        }
        // Also after an error: the next recording starts the slot again.
        recorder.open = false;
        let queue = self.queues[recorder.queue];
        let index = recorder.current;
        let slot = &mut recorder.slots[index];
        let commands = [slot.commands];
        let info = vk::SubmitInfo::default().command_buffers(&commands);
        unsafe {
            self.device
                .end_command_buffer(slot.commands)
                .map_err(at("vkEndCommandBuffer"))?;
            self.device
                .queue_submit(queue, &[info], slot.fence)
                .map_err(at("vkQueueSubmit"))?;
        }
        slot.pending = true;
        recorder.current = (index + 1) % recorder.slots.len();
        Ok(Some(index))
    }

    /// Everything before waits for the change of the layout, and everything after too.
    fn change(
        &self,
        commands: vk::CommandBuffer,
        (image, desc): Image,
        [from, to]: [vk::ImageLayout; 2],
        visible: vk::AccessFlags,
    ) {
        let barrier = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(visible)
            .old_layout(from)
            .new_layout(to)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: aspects(desc),
                base_mip_level: 0,
                level_count: vk::REMAINING_MIP_LEVELS,
                base_array_layer: 0,
                layer_count: vk::REMAINING_ARRAY_LAYERS,
            });
        let all = vk::PipelineStageFlags::ALL_COMMANDS;
        unsafe {
            self.device.cmd_pipeline_barrier(
                commands,
                all,
                all,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }

    /// From the layout of the contract to `layout`, with everything visible that was written.
    fn take(&self, commands: vk::CommandBuffer, image: Image, layout: vk::ImageLayout) {
        let access = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
        self.change(commands, image, [contract(image.1), layout], access);
    }

    /// Back to the layout of the contract.
    fn give(&self, commands: vk::CommandBuffer, image: Image, layout: vk::ImageLayout) {
        // Nothing is made visible: a real game does nothing for the copies of OxiVR either, and the
        // next `take` does it for the game.
        let access = vk::AccessFlags::empty();
        self.change(commands, image, [layout, contract(image.1)], access);
    }

    /// The first layout of an image that LibOVR hands over as UNDEFINED.
    fn first_layout(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Outcome {
        let image = image(texture)?;
        self.record(|recorder| {
            self.change(
                recorder.commands(),
                (image, desc),
                [vk::ImageLayout::UNDEFINED, contract(desc)],
                vk::AccessFlags::empty(),
            );
            Ok(())
        })
    }

    /// A buffer that the CPU can reach, for the open commands.
    fn buffer(
        &self,
        recorder: &mut Recorder,
        size: usize,
        usage: vk::BufferUsageFlags,
    ) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
        let info = vk::BufferCreateInfo::default()
            .size(size as u64)
            .usage(usage);
        unsafe {
            let buffer = self
                .device
                .create_buffer(&info, None)
                .map_err(at("vkCreateBuffer"))?;
            recorder.keep(Own::Buffer(buffer));
            let needs = self.device.get_buffer_memory_requirements(buffer);
            let wanted =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let memory = &self.card.memory;
            let kind = (0..memory.memory_type_count)
                .find(|&i| {
                    needs.memory_type_bits & (1 << i) != 0
                        && memory.memory_types[i as usize]
                            .property_flags
                            .contains(wanted)
                })
                .ok_or("Vulkan has no memory for the CPU")?;
            let info = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind);
            let memory = self
                .device
                .allocate_memory(&info, None)
                .map_err(at("vkAllocateMemory"))?;
            recorder.keep(Own::Memory(memory));
            self.device
                .bind_buffer_memory(buffer, memory, 0)
                .map_err(at("vkBindBufferMemory"))?;
            Ok((buffer, memory))
        }
    }

    /// The bytes of a buffer, mapped only for this call.
    fn mapped<T>(
        &self,
        memory: vk::DeviceMemory,
        size: usize,
        work: impl FnOnce(&mut [u8]) -> T,
    ) -> Result<T, String> {
        unsafe {
            let bytes = self
                .device
                .map_memory(memory, 0, size as u64, vk::MemoryMapFlags::empty())
                .map_err(at("vkMapMemory"))?;
            let result = work(std::slice::from_raw_parts_mut(bytes.cast(), size));
            self.device.unmap_memory(memory);
            Ok(result)
        }
    }

    fn filled(
        &self,
        recorder: &mut Recorder,
        bytes: &[u8],
        usage: vk::BufferUsageFlags,
    ) -> Result<vk::Buffer, String> {
        let (buffer, memory) = self.buffer(recorder, bytes.len(), usage)?;
        self.mapped(memory, bytes.len(), |to| to.copy_from_slice(bytes))?;
        Ok(buffer)
    }

    fn pass(&self, recorder: &mut Recorder, pass: Pass) -> Result<vk::RenderPass, String> {
        if let Some(pass) = recorder.passes.get(&pass) {
            return Ok(*pass);
        }
        let load = if pass.clear {
            vk::AttachmentLoadOp::CLEAR
        } else {
            vk::AttachmentLoadOp::LOAD
        };
        // The barriers around the pass change the layouts, not the pass.
        let used = |format, layout| {
            vk::AttachmentDescription::default()
                .format(vk::Format::from_raw(format))
                .samples(vk::SampleCountFlags::from_raw(pass.samples))
                .load_op(load)
                .store_op(vk::AttachmentStoreOp::STORE)
                .stencil_load_op(load)
                .stencil_store_op(vk::AttachmentStoreOp::STORE)
                .initial_layout(layout)
                .final_layout(layout)
        };
        let reference = |attachment, layout| vk::AttachmentReference { attachment, layout };
        let color_layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let depth_layout = vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        let (mut attachments, mut colors) = (Vec::new(), Vec::new());
        if let Some(format) = pass.color {
            attachments.push(used(format, color_layout));
            colors.push(reference(0, color_layout));
        }
        let depth = reference(colors.len() as u32, depth_layout);
        let mut subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&colors);
        if let Some(format) = pass.depth {
            attachments.push(used(format, depth_layout));
            subpass = subpass.depth_stencil_attachment(&depth);
        }
        let subpasses = [subpass];
        let info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses);
        let made = unsafe { self.device.create_render_pass(&info, None) }
            .map_err(at("vkCreateRenderPass"))?;
        recorder.passes.insert(pass, made);
        Ok(made)
    }

    fn pipeline(&self, recorder: &mut Recorder, pass: Pass) -> Result<vk::Pipeline, String> {
        if let Some(pipeline) = recorder.pipelines.get(&pass) {
            return Ok(*pipeline);
        }
        let render_pass = self.pass(recorder, pass)?;
        let bindings = [vk::VertexInputBindingDescription {
            binding: 0,
            stride: size_of::<Vertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }];
        let place = vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 0,
        };
        let color = vk::VertexInputAttributeDescription {
            location: 1,
            offset: 16,
            ..place
        };
        let attributes = [place, color];
        let input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        // The corners of a face have no fixed order.
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::from_raw(pass.samples));
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(pass.depth.is_some())
            .depth_write_enable(pass.depth.is_some())
            .depth_compare_op(vk::CompareOp::LESS);
        let blends = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
        let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
        let module = |words: &[u32]| unsafe {
            let info = vk::ShaderModuleCreateInfo::default().code(words);
            self.device
                .create_shader_module(&info, None)
                .map_err(at("vkCreateShaderModule"))
        };
        let modules = [module(&VERTEX)?, module(&PIXEL)?];
        let stage = |stage, module| {
            vk::PipelineShaderStageCreateInfo::default()
                .stage(stage)
                .module(module)
                .name(c"main")
        };
        let stages = [
            stage(vk::ShaderStageFlags::VERTEX, modules[0]),
            stage(vk::ShaderStageFlags::FRAGMENT, modules[1]),
        ];
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(recorder.layout)
            .render_pass(render_pass);
        let made = unsafe {
            let made =
                self.device
                    .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None);
            for module in modules {
                self.device.destroy_shader_module(module, None);
            }
            made
        };
        let made = made.map_err(|(_, e)| at("vkCreateGraphicsPipelines")(e))?[0];
        recorder.pipelines.insert(pass, made);
        Ok(made)
    }

    /// Runs `work` inside a render pass on the largest level of slice 0 of these images. With
    /// `clear` the pass starts with that value.
    fn render(
        &self,
        recorder: &mut Recorder,
        images: &[Image],
        clear: Option<vk::ClearValue>,
        work: impl FnOnce(vk::CommandBuffer),
    ) -> Outcome {
        let size = extent(images[0].1);
        let pass = self.pass(recorder, pass_of(images, clear.is_some())?)?;
        let mut views = Vec::new();
        for &(image, desc) in images {
            let info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format(desc)?)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: aspects(desc),
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            let view = unsafe { self.device.create_image_view(&info, None) }
                .map_err(at("vkCreateImageView"))?;
            recorder.keep(Own::View(view));
            views.push(view);
        }
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(pass)
            .attachments(&views)
            .width(size.width)
            .height(size.height)
            .layers(1);
        let target = unsafe { self.device.create_framebuffer(&info, None) }
            .map_err(at("vkCreateFramebuffer"))?;
        recorder.keep(Own::Framebuffer(target));

        let commands = recorder.commands();
        for &image in images {
            self.take(commands, image, attachment(image.1));
        }
        let clear = [clear.unwrap_or_default()];
        let info = vk::RenderPassBeginInfo::default()
            .render_pass(pass)
            .framebuffer(target)
            .render_area(size.into())
            .clear_values(&clear);
        unsafe {
            self.device
                .cmd_begin_render_pass(commands, &info, vk::SubpassContents::INLINE);
            work(commands);
            self.device.cmd_end_render_pass(commands);
        }
        for &image in images {
            self.give(commands, image, attachment(image.1));
        }
        Ok(())
    }
}

/// The pass for one colour image, one depth image, or both in this order.
fn pass_of(images: &[Image], clear: bool) -> Result<Pass, String> {
    let mut pass = Pass {
        color: None,
        depth: None,
        samples: images[0].1.samples as u32,
        clear,
    };
    for (_, desc) in images {
        let format = Some(format(desc)?.as_raw());
        if is_depth(desc) {
            pass.depth = format;
        } else {
            pass.color = format;
        }
    }
    Ok(pass)
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let recorder = &mut *self.recorder.lock().unwrap();
        unsafe {
            // A lost device runs nothing any more, so an error changes nothing here.
            let _ = self.device.device_wait_idle();
            for slot in recorder.slots.drain(..) {
                self.device.destroy_fence(slot.fence, None);
                for own in slot.own {
                    self.free(own);
                }
            }
            for (_, pipeline) in recorder.pipelines.drain() {
                self.device.destroy_pipeline(pipeline, None);
            }
            for (_, pass) in recorder.passes.drain() {
                self.device.destroy_render_pass(pass, None);
            }
            self.device.destroy_pipeline_layout(recorder.layout, None);
            self.device.destroy_command_pool(recorder.pool, None);
            self.device.destroy_device(None);
        }
    }
}

/// The game's device beside the headset. Without `extensions` it is a game that ignores what
/// LibOVR asks for.
pub fn open(
    api: &Api,
    _: Session,
    luid: GraphicsLuid,
    extensions: bool,
) -> Result<Box<dyn graphics::Gpu>, String> {
    let (mut for_instance, mut for_device) = (String::new(), String::new());
    if extensions {
        for_instance = list(api, "ovr_GetInstanceExtensionsVk", |names, size| unsafe {
            (api.get_instance_extensions_vk)(luid, names, size)
        })?;
        for_device = list(api, "ovr_GetDeviceExtensionsVk", |names, size| unsafe {
            (api.get_device_extensions_vk)(luid, names, size)
        })?;
    }
    let (instance, left_out) = Instance::new(&for_instance)?;
    let card = Card::new(instance, left_out, &for_device, luid)?;
    Ok(Box::new(Gpu::new(Arc::new(card), luid)?))
}

/// What a call that gives an image wrote.
fn given(result: OvrResult, image: u64) -> (OvrResult, Option<Texture>) {
    let texture = (image != 0).then(|| Texture::Vulkan(vk::Image::from_raw(image)));
    (result, texture)
}

impl graphics::Gpu for Gpu {
    fn adapter_name(&self) -> &str {
        &self.card.name
    }

    fn luid(&self) -> LUID {
        windows_luid(self.headset)
    }

    fn second(&self) -> Result<Option<Box<dyn graphics::Gpu>>, String> {
        // On the same instance, because a session takes only one.
        let second = Self::new(self.card.clone(), self.headset)?;
        Ok(Some(Box::new(second)))
    }

    fn attach(&self, api: &Api, session: Session) -> Outcome {
        let (card, mut physical) = (&self.card, null_mut());
        let result = unsafe {
            (api.get_physical_device_vk)(session, card.luid, card.instance.raw(), &mut physical)
        };
        api.ok("ovr_GetSessionPhysicalDeviceVk", result)?;
        if physical as u64 != card.physical.as_raw() {
            return Err("ovr_GetSessionPhysicalDeviceVk gave another device".into());
        }
        if self.sets_queue.load(Ordering::SeqCst) {
            let result = unsafe { (api.set_queue_vk)(session, self.queue_pointer()) };
            api.ok("ovr_SetSynchronizationQueueVk", result)?;
        }
        Ok(())
    }

    fn create_chain(
        &self,
        api: &Api,
        session: Session,
        desc: *const TextureSwapChainDesc,
        chain: *mut SwapChain,
    ) -> OvrResult {
        unsafe { (api.create_chain_vk)(session, self.device_pointer(), desc, chain) }
    }

    fn chain_buffer(
        &self,
        api: &Api,
        session: Session,
        chain: SwapChain,
        index: i32,
    ) -> (OvrResult, Option<Texture>) {
        let mut image = 1;
        let result = unsafe { (api.get_chain_buffer_vk)(session, chain, index, &mut image) };
        given(result, image)
    }

    fn create_mirror(
        &self,
        api: &Api,
        session: Session,
        desc: *const MirrorTextureDesc,
        mirror: *mut Mirror,
        with_options: bool,
    ) -> Option<OvrResult> {
        if !with_options {
            return None;
        }
        let device = self.device_pointer();
        let result = unsafe { (api.create_mirror_vk)(session, device, desc, mirror) };
        if result >= 0 {
            // The image of a mirror starts as UNDEFINED, and the game changes that once.
            let desc = unsafe { *desc };
            let desc = TextureSwapChainDesc {
                format: desc.format,
                ..Default::default()
            };
            let (_, texture) = self.mirror_buffer(api, session, unsafe { *mirror });
            let changed = match texture {
                Some(texture) => self.first_layout(&texture, &desc),
                None => Err("a new mirror texture has no image".into()),
            };
            if let Err(text) = changed {
                eprintln!("oxivr-testgame: {text}");
            }
        }
        Some(result)
    }

    fn mirror_buffer(
        &self,
        api: &Api,
        session: Session,
        mirror: Mirror,
    ) -> (OvrResult, Option<Texture>) {
        let mut image = 1;
        let result = unsafe { (api.get_mirror_buffer_vk)(session, mirror, &mut image) };
        given(result, image)
    }

    fn refuses(&self, desc: &TextureSwapChainDesc) -> Option<OvrResult> {
        let format = vk::Format::from_raw(vk_format(desc.format)?);
        let (flags, usage) = vk_image(desc);
        let offered = unsafe {
            self.card
                .instance
                .0
                .get_physical_device_image_format_properties(
                    self.card.physical,
                    format,
                    vk::ImageType::TYPE_2D,
                    vk::ImageTiling::OPTIMAL,
                    vk::ImageUsageFlags::from_raw(usage),
                    vk::ImageCreateFlags::from_raw(flags),
                )
        };
        let samples = vk::SampleCountFlags::from_raw(desc.samples as u32);
        let fine = offered.is_ok_and(|offered| offered.sample_counts.contains(samples));
        (!fine).then_some(ERROR_UNSUPPORTED)
    }

    /// Vulkan has no question for it.
    fn shape(&self, _: &Texture, _: &TextureSwapChainDesc) -> Option<Shape> {
        None
    }

    fn fill(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        parts: &[(Option<[i32; 4]>, [f32; 4])],
    ) -> Outcome {
        let image = image(texture)?;
        let value = |float32| vk::ClearValue {
            color: vk::ClearColorValue { float32 },
        };
        let (clear, rest) = match parts {
            [(None, color), rest @ ..] => (Some(value(*color)), rest),
            _ => (None, parts),
        };
        let (w, h) = (desc.width, desc.height);
        self.record(|recorder| {
            self.render(recorder, &[(image, desc)], clear, |commands| {
                for (part, color) in rest {
                    // Direct3D cuts off what lies outside; Vulkan forbids it.
                    let [left, top, right, bottom] = part.unwrap_or([0, 0, w, h]);
                    let (left, right) = (left.clamp(0, w), right.clamp(0, w));
                    let (top, bottom) = (top.clamp(0, h), bottom.clamp(0, h));
                    if left >= right || top >= bottom {
                        continue;
                    }
                    let what = vk::ClearAttachment {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        color_attachment: 0,
                        clear_value: value(*color),
                    };
                    let place = vk::ClearRect {
                        rect: vk::Rect2D {
                            offset: vk::Offset2D { x: left, y: top },
                            extent: vk::Extent2D {
                                width: (right - left) as u32,
                                height: (bottom - top) as u32,
                            },
                        },
                        base_array_layer: 0,
                        layer_count: 1,
                    };
                    unsafe {
                        self.device
                            .cmd_clear_attachments(commands, &[what], &[place]);
                    }
                }
            })
        })
    }

    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome {
        let image = image(texture)?;
        let clear = vk::ClearValue {
            depth_stencil: vk::ClearDepthStencilValue { depth, stencil: 0 },
        };
        self.record(|recorder| self.render(recorder, &[(image, desc)], Some(clear), |_| ()))
    }

    fn upload(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Outcome {
        let image = image(texture)?;
        let vk::Extent2D { width, height } = extent(desc);
        let levels = mip_count(width, height, desc.mips as u32);
        let (level, slice) = (subresource % levels, subresource / levels);
        let row_length = if is_blocks(desc) {
            row_pitch / block_bytes(desc.format) * 4
        } else if desc.format == FORMAT_R16G16B16A16_FLOAT {
            row_pitch / 8
        } else {
            row_pitch / 4
        };
        let region = vk::BufferImageCopy::default()
            .buffer_row_length(row_length)
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: level,
                base_array_layer: slice,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: (width >> level).max(1),
                height: (height >> level).max(1),
                depth: 1,
            });
        self.record(|recorder| {
            let from = self.filled(recorder, bytes, vk::BufferUsageFlags::TRANSFER_SRC)?;
            let commands = recorder.commands();
            let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
            self.take(commands, (image, desc), layout);
            unsafe {
                self.device
                    .cmd_copy_buffer_to_image(commands, from, image, layout, &[region]);
            }
            self.give(commands, (image, desc), layout);
            Ok(())
        })
    }

    fn draw(
        &self,
        (color, desc): (&Texture, &TextureSwapChainDesc),
        depth: Option<(&Texture, &TextureSwapChainDesc)>,
        vertices: &[Vertex],
    ) -> Outcome {
        // Vulkan makes no empty buffer.
        if vertices.is_empty() {
            return Ok(());
        }
        let mut images = vec![(image(color)?, desc)];
        if let Some((depth, desc)) = depth {
            images.push((image(depth)?, desc));
        }
        let bytes: Vec<u8> = turned(vertices, false)
            .iter()
            .flat_map(|vertex| [vertex.place, vertex.color])
            .flatten()
            .flat_map(f32::to_ne_bytes)
            .collect();
        let size = extent(desc);
        let viewport = vk::Viewport {
            width: size.width as f32,
            height: size.height as f32,
            max_depth: 1.0,
            ..Default::default()
        };
        self.record(|recorder| {
            let pipeline = self.pipeline(recorder, pass_of(&images, false)?)?;
            let corners = self.filled(recorder, &bytes, vk::BufferUsageFlags::VERTEX_BUFFER)?;
            self.render(recorder, &images, None, |commands| unsafe {
                let device = &self.device;
                device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, pipeline);
                device.cmd_set_viewport(commands, 0, &[viewport]);
                device.cmd_set_scissor(commands, 0, &[size.into()]);
                device.cmd_bind_vertex_buffers(commands, 0, &[corners], &[0]);
                device.cmd_draw(commands, vertices.len() as u32, 1, 0, 0);
            })
        })
    }

    fn read_back(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Result<Picture, String> {
        let image = image(texture)?;
        if !matches!(
            desc.format,
            FORMAT_R8G8B8A8_UNORM | FORMAT_R8G8B8A8_UNORM_SRGB
        ) {
            return Err(format!("cannot read back {desc:?}"));
        }
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(extent(desc).into());
        let size = desc.width as usize * desc.height as usize * 4;
        let recorder = &mut *self.recorder.lock().unwrap();
        self.open_slot(recorder)?;
        let (to, memory) = self.buffer(recorder, size, vk::BufferUsageFlags::TRANSFER_DST)?;
        let commands = recorder.commands();
        let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        self.take(commands, (image, desc), layout);
        unsafe {
            self.device
                .cmd_copy_image_to_buffer(commands, image, layout, to, &[region]);
            // Coherent memory needs this too.
            let written = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ);
            self.device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[written],
                &[],
                &[],
            );
        }
        self.give(commands, (image, desc), layout);
        if let Some(slot) = self.close(recorder)? {
            self.wait(&mut recorder.slots[slot])?;
        }
        Ok(Picture {
            size: Sizei {
                w: desc.width,
                h: desc.height,
            },
            bytes: self.mapped(memory, size, |bytes| bytes.to_vec())?,
        })
    }

    fn submit(&self) -> Outcome {
        self.close(&mut self.recorder.lock().unwrap()).map(|_| ())
    }
}

// The checks that only Vulkan has

pub const CHECKS: &[(&str, Check)] = &[
    ("vulkan: extensions", extensions),
    ("vulkan: NULL", nulls),
    ("vulkan: physical device", physical_device),
    ("vulkan: no queue", no_queue),
    ("vulkan: BGRX", bgrx),
    ("vulkan: device gone before the session", device_gone),
    ("vulkan: another queue", another_queue),
    ("vulkan: queue of the next device", next_device),
];

const SIZE: Sizei = Sizei { w: 256, h: 256 };
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// Both eyes side by side.
const MIRROR: MirrorTextureDesc = MirrorTextureDesc {
    format: FORMAT_R8G8B8A8_UNORM_SRGB,
    width: 512,
    height: 256,
    misc_flags: 0,
    options: 0,
};

fn ours(game: &Game) -> Result<&Gpu, String> {
    own(game.gpu.as_ref()).ok_or("the game does not use Vulkan".into())
}

/// The layer of a chain that both eyes see whole and straight ahead.
fn ahead(game: &Game, chain: &Chain, index: i64) -> Layer {
    let head = game.tracking(game.predicted(index)).head.pose;
    let body = EyeFovBody {
        render_pose: game.eye_poses(head),
        ..chain.body()
    };
    Layer::new(game.minor, LAYER_EYE_FOV, body)
}

/// Ends one more frame with what the chain shows.
fn show(game: &Game, chain: &Chain) -> Outcome {
    let index = game.begin_next()?;
    let result = game.end(index, &[&ahead(game, chain, index)]);
    game.api.ok("ovr_EndFrame", result)
}

fn paint_and_show(game: &Game, chain: &Chain, color: [f32; 4]) -> Outcome {
    chain.paint(color, None)?;
    show(game, chain)
}

/// A colour for each eye.
type Middles = [Option<[u8; 3]>; 2];

/// The middles of both eyes in the mirror, and whether they have this colour. It is 0 or 1 in each
/// channel, so its bytes are 0 or 255.
fn middles(mirror: &MirrorTexture, color: [f32; 4]) -> Result<(bool, Middles), String> {
    let picture = mirror.picture()?;
    let middles = [128, 384].map(|x| picture.rgb([x, 128]));
    let near = |rgb: [u8; 3]| (0..3).all(|i| rgb[i].abs_diff((color[i] * 255.0) as u8) <= 6);
    Ok((middles.iter().all(|rgb| rgb.is_some_and(near)), middles))
}

/// Paints, shows one frame and looks at it in the mirror.
fn expect(
    r: &mut Report,
    name: &str,
    game: &Game,
    (chain, mirror): (&Chain, &MirrorTexture),
    color: [f32; 4],
) -> Outcome {
    paint_and_show(game, chain, color)?;
    let (ok, middles) = middles(mirror, color)?;
    let expected = format!("{color:?} in the middle of both eyes");
    r.check(name, ok, &expected, middles);
    Ok(())
}

/// Shows what the chain holds until the mirror has it: the library drops frames until the
/// runtime's session runs.
fn first_picture(
    r: &mut Report,
    name: &str,
    game: &Game,
    (chain, mirror): (&Chain, &MirrorTexture),
    color: [f32; 4],
) -> Outcome {
    let begin = Instant::now();
    loop {
        show(game, chain)?;
        let (ok, middles) = middles(mirror, color)?;
        if ok || begin.elapsed() > Duration::from_secs(10) {
            let expected = format!("{color:?} in the middle of both eyes within 10 s");
            r.check(name, ok, &expected, middles);
            return Ok(());
        }
    }
}

/// Both lists of extensions. They need no session and not even `ovr_Initialize`.
fn extensions(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let luid = {
        let game = Game::start(api, minor)?;
        let gpu = ours(&game)?;
        r.sample("vulkan_extensions_left_out", json!(gpu.card.left_out));
        gpu.headset
    };
    let nobody = GraphicsLuid { bytes: [0xFF; 8] };
    type Ask<'a> = &'a dyn Fn(GraphicsLuid, *mut c_char, *mut u32) -> OvrResult;
    let instance: Ask =
        &|luid, names, size| unsafe { (api.get_instance_extensions_vk)(luid, names, size) };
    let device: Ask =
        &|luid, names, size| unsafe { (api.get_device_extensions_vk)(luid, names, size) };
    for (list, ask, text, needed, unknown) in [
        (
            "instance",
            instance,
            "VK_KHR_surface VK_KHR_external_memory_capabilities VK_KHR_win32_surface \
             VK_KHR_external_fence_capabilities VK_KHR_external_semaphore_capabilities \
             VK_KHR_get_physical_device_properties2",
            185,
            (SUCCESS, 185),
        ),
        (
            "device",
            device,
            "VK_KHR_swapchain VK_KHR_external_memory VK_KHR_external_memory_win32 \
             VK_KHR_external_fence VK_KHR_external_fence_win32 VK_KHR_external_semaphore \
             VK_KHR_external_semaphore_win32 VK_KHR_get_memory_requirements2 \
             VK_KHR_dedicated_allocation",
            237,
            (ERROR_INVALID_PARAMETER, 0),
        ),
    ] {
        // The result, the size and the text up to its zero byte. The buffer holds `x` before.
        let with_buffer = |mut size: u32| {
            let mut names = [b'x'; 300];
            let result = ask(luid, names.as_mut_ptr().cast(), &mut size);
            let end = names.iter().position(|&byte| byte == 0);
            let text = end.map(|end| String::from_utf8_lossy(&names[..end]).into_owned());
            // Nothing may follow the text.
            let rest = names[end.map_or(0, |end| end + 1)..].iter();
            (
                result,
                size,
                text,
                rest.filter(|&&byte| byte != b'x').count(),
            )
        };
        for size in [needed, 300] {
            r.equal(
                &format!("{list} list with room for {size}"),
                (SUCCESS, needed, Some(text.to_string()), 0),
                with_buffer(size),
            );
        }
        for size in [0, needed - 1] {
            r.equal(
                &format!("{list} list with room for {size}"),
                (ERROR_INSUFFICIENT_ARRAY_SIZE, needed, None, 0),
                with_buffer(size),
            );
        }
        for before in [0, 300] {
            let mut size = before;
            let result = ask(luid, null_mut(), &mut size);
            r.equal(
                &format!("{list} list without a buffer, size {before}"),
                (SUCCESS, needed),
                (result, size),
            );
        }
        let mut names = [0; 300];
        r.equal(
            &format!("{list} list: NULL size, without and with a buffer"),
            [ERROR_INVALID_PARAMETER; 2],
            [
                ask(luid, null_mut(), null_mut()),
                ask(luid, names.as_mut_ptr(), null_mut()),
            ],
        );
        let mut size = 0;
        let result = ask(nobody, null_mut(), &mut size);
        r.equal(
            &format!("{list} list: a LUID of no adapter"),
            unknown,
            (result, size),
        );
    }
    Ok(())
}

/// Which argument is looked at first, and what the output holds then.
fn nulls(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    const INVALID: OvrResult = ERROR_INVALID_PARAMETER;
    let game = Game::start(api, minor)?;
    let gpu = ours(&game)?;
    let (nobody, device) = (null_mut(), gpu.device_pointer());
    let (luid, instance) = (gpu.card.luid, gpu.card.instance.raw());
    let handle = || dangling_mut::<u64>().cast::<c_void>();

    // The result, and whether the output is untouched.
    let physical = |instance| {
        let mut output = handle();
        let result = unsafe { (api.get_physical_device_vk)(nobody, luid, instance, &mut output) };
        (result, !output.is_null())
    };
    r.equal(
        "physical device: NULL instance, NULL session",
        [(INVALID, true), (ERROR_INVALID_SESSION, false)],
        [physical(null_mut()), physical(instance)],
    );
    let no_output = unsafe { (api.get_physical_device_vk)(nobody, luid, instance, null_mut()) };
    r.equal("physical device: NULL output", INVALID, no_output);

    for (name, set) in [
        ("ovr_SetSynchronizationQueueVk", api.set_queue_vk),
        ("ovr_SetSynchonizationQueueVk", api.set_queue_misspelt_vk),
    ] {
        let queue = gpu.queue_pointer();
        r.equal(
            &format!("{name}: NULL queue, NULL session, good"),
            [INVALID, ERROR_INVALID_SESSION, SUCCESS],
            unsafe {
                [
                    set(nobody, null_mut()),
                    set(nobody, queue),
                    set(game.session(), queue),
                ]
            },
        );
    }

    let expected = [
        (INVALID, true),
        (INVALID, false),
        (ERROR_INVALID_SESSION, false),
    ];
    let desc = color(SIZE);
    let chain = |device, desc: *const _| {
        let mut output = handle();
        let result = unsafe { (api.create_chain_vk)(nobody, device, desc, &mut output) };
        (result, !output.is_null())
    };
    r.equal(
        "chain: NULL device, description, session",
        expected,
        [
            chain(null_mut(), null()),
            chain(device, null()),
            chain(device, &desc),
        ],
    );
    let no_output = unsafe { (api.create_chain_vk)(nobody, device, &desc, null_mut()) };
    r.equal("chain: NULL output", INVALID, no_output);
    let mirror = |device, desc: *const _| {
        let mut output = handle();
        let result = unsafe { (api.create_mirror_vk)(nobody, device, desc, &mut output) };
        (result, !output.is_null())
    };
    r.equal(
        "mirror: NULL device, description, session",
        expected,
        [
            mirror(null_mut(), null()),
            mirror(device, null()),
            mirror(device, &MIRROR),
        ],
    );
    let no_output = unsafe { (api.create_mirror_vk)(nobody, device, &MIRROR, null_mut()) };
    r.equal("mirror: NULL output", INVALID, no_output);

    // The first texture makes the parts of the library that answer the rest.
    let good = game.chain(&desc)?;
    let good_mirror = game.mirror(&MIRROR, true)?;
    let from_chain = |session, chain| {
        let (result, texture) = graphics::Gpu::chain_buffer(gpu, api, session, chain, 0);
        (result, texture.is_some())
    };
    let from_mirror = |session, mirror| {
        let (result, texture) = graphics::Gpu::mirror_buffer(gpu, api, session, mirror);
        (result, texture.is_some())
    };
    let expected = [(INVALID, false), (ERROR_INVALID_SESSION, false)];
    r.equal(
        "buffer: NULL chain, session",
        expected,
        [
            from_chain(nobody, null_mut()),
            from_chain(nobody, good.handle()),
        ],
    );
    r.equal(
        "mirror buffer: NULL mirror, session",
        expected,
        [
            from_mirror(nobody, null_mut()),
            from_mirror(nobody, good_mirror.handle()),
        ],
    );
    r.equal(
        "buffer and mirror buffer: NULL output",
        [INVALID; 2],
        unsafe {
            [
                (api.get_chain_buffer_vk)(nobody, null_mut(), 0, null_mut()),
                (api.get_mirror_buffer_vk)(nobody, null_mut(), null_mut()),
            ]
        },
    );
    Ok(())
}

/// `ovr_GetSessionPhysicalDeviceVk` must come first, and a session takes one instance.
fn physical_device(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let gpu = ours(&game)?;
    // `Game` would make the call for its own session.
    game.destroy();
    let mut session = null_mut();
    let result = unsafe { (api.create)(&mut session, &mut GraphicsLuid::default()) };
    api.ok("ovr_Create", result)?;

    let (desc, mut chain, mut mirror) = (color(SIZE), null_mut(), null_mut());
    let early = [
        graphics::Gpu::create_chain(gpu, api, session, &desc, &mut chain),
        unsafe { (api.create_mirror_vk)(session, gpu.device_pointer(), &MIRROR, &mut mirror) },
    ];
    r.equal(
        "chain and mirror before the physical device",
        [ERROR_INITIALIZE_VULKAN; 2],
        early,
    );

    let ask = |luid, instance: &Instance| {
        let mut output = dangling_mut::<u64>().cast();
        let result =
            unsafe { (api.get_physical_device_vk)(session, luid, instance.raw(), &mut output) };
        (result, output as u64)
    };
    let card = &gpu.card;
    let good = (SUCCESS, card.physical.as_raw());
    let nobody = GraphicsLuid { bytes: [0xFF; 8] };
    r.equal(
        "a LUID of no device",
        (ERROR_DEVICE_UNAVAILABLE, 0),
        ask(nobody, &card.instance),
    );
    r.equal("the device", good, ask(card.luid, &card.instance));
    let second = Instance::new("").map(|(second, _)| ask(card.luid, &second));
    r.equal("a second instance", Ok((ERROR_REINITIALIZATION, 0)), second);
    r.equal("the first one again", good, ask(card.luid, &card.instance));
    let late = graphics::Gpu::create_chain(gpu, api, session, &desc, &mut chain);
    r.equal("chain after the physical device", SUCCESS, late);
    unsafe { (api.destroy)(session) };
    Ok(())
}

/// Textures may come before the queue, frames may not.
fn no_queue(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let gpu = ours(&game)?;
    game.destroy();
    gpu.sets_queue.store(false, Ordering::SeqCst);
    game.recreate()?;

    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    // Without a queue the library could not do it.
    for index in 0..3 {
        gpu.first_layout(&chain.texture(index)?, &chain.desc)?;
    }
    chain.paint(BLUE, None)?;
    let index = game.begin_next()?;
    let layer = ahead(&game, &chain, index);
    r.equal(
        "frame with a layer, frame without one",
        [ERROR_INITIALIZE, ERROR_NOT_INITIALIZED],
        [game.end(index, &[&layer]), game.end(index, &[])],
    );
    gpu.sets_queue.store(true, Ordering::SeqCst);
    graphics::Gpu::attach(gpu, api, game.session())?;
    r.equal(
        "the same frame with a queue",
        SUCCESS,
        game.end(index, &[&layer]),
    );
    let both = (&chain, &mirror);
    first_picture(r, "its picture", &game, both, BLUE)?;
    expect(r, "the next picture", &game, both, GREEN)
}

/// Current cards have no format for BGRX.
fn bgrx(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    for (name, format) in [
        ("B8G8R8X8_UNORM", FORMAT_B8G8R8X8_UNORM),
        ("B8G8R8X8_UNORM_SRGB", FORMAT_B8G8R8X8_UNORM_SRGB),
    ] {
        let desc = TextureSwapChainDesc {
            format,
            ..color(SIZE)
        };
        let expected = game.gpu.refuses(&desc);
        let chain = game.try_chain(game.gpu.as_ref(), &desc).err();
        r.equal(&format!("chain of {name}"), expected, chain);

        let desc = MirrorTextureDesc { format, ..MIRROR };
        let (session, mut mirror) = (game.session(), null_mut());
        let result = game
            .gpu
            .create_mirror(api, session, &desc, &mut mirror, true);
        let expected = Some(expected.unwrap_or(SUCCESS));
        r.equal(&format!("mirror of {name}"), expected, result);
        if !mirror.is_null() {
            game.gpu.submit()?;
            unsafe { (api.destroy_mirror)(session, mirror) };
        }
    }
    let chain = game.chain(&color(SIZE))?;
    let shown = paint_and_show(&game, &chain, GREEN);
    r.equal("a normal chain after them", Ok(()), shown);
    Ok(())
}

/// A game may destroy its device as soon as its last texture is gone.
fn device_gone(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let mut game = Game::start(api, minor)?;
    r.equal("the picture starts", Ok(true), start_picture(&game));
    let next = game.gpu.second()?.ok_or("no second device")?;
    drop(replace(&mut game.gpu, next));
    game.destroy();
    game.recreate()?;
    let shown = start_picture(&game);
    r.equal("the picture of the next session starts", Ok(true), shown);
    Ok(())
}

/// The game may set the queue at any time between two frames.
fn another_queue(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (gpu, session) = (ours(&game)?, game.session());
    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    chain.paint(RED, None)?;
    first_picture(r, "first picture", &game, (&chain, &mirror), RED)?;
    for (name, set, color) in [
        ("ovr_SetSynchronizationQueueVk", api.set_queue_vk, GREEN),
        (
            "ovr_SetSynchonizationQueueVk",
            api.set_queue_misspelt_vk,
            BLUE,
        ),
    ] {
        api.ok(name, unsafe { set(session, gpu.queue_pointer()) })?;
        let name = format!("{name} with the same queue");
        expect(r, &name, &game, (&chain, &mirror), color)?;
    }

    r.sample("vulkan_queues", json!(gpu.queues.len()));
    if gpu.queues.len() < 2 {
        return Ok(());
    }
    let change = |queue| {
        gpu.use_queue(queue)?;
        let result = unsafe { (api.set_queue_vk)(session, gpu.queue_pointer()) };
        api.ok("ovr_SetSynchronizationQueueVk", result)
    };
    // Nobody looks at this frame, so its copies may still run when the queue changes.
    paint_and_show(&game, &chain, WHITE)?;
    change(1)?;
    let name = "the first frame on another queue";
    expect(r, name, &game, (&chain, &mirror), RED)?;
    paint_and_show(&game, &chain, WHITE)?;
    change(0)?;
    // At once, while the copies of the last frame may still run.
    drop((chain, mirror));

    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    let name = "a new chain on the first queue";
    expect(r, name, &game, (&chain, &mirror), GREEN)
}

/// The queue belongs to the next device already when the textures of the old one go.
fn next_device(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let mut game = Game::start(api, minor)?;
    let next = game.gpu.second()?.ok_or("no second device")?;
    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    chain.paint(RED, None)?;
    first_picture(r, "first device", &game, (&chain, &mirror), RED)?;
    paint_and_show(&game, &chain, WHITE)?;
    next.attach(api, game.session())?;
    drop((chain, mirror));
    // Waits until the device is idle and destroys it.
    drop(replace(&mut game.gpu, next));

    let chain = game.chain(&color(SIZE))?;
    let mirror = game.mirror(&MIRROR, true)?;
    expect(r, "second device", &game, (&chain, &mirror), GREEN)
}
