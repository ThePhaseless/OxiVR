//! Texture chains and the mirror texture for Vulkan, and its setup. Unlike in the other graphics
//! APIs, the device is checked before the output.
#![cfg(windows)]

use std::ffi::{c_char, c_void};
use std::ptr;

use ash::vk::{self, Handle};
use oxivr_core::abi::*;
use oxivr_core::graphics::{DEVICE_EXTENSIONS, INSTANCE_EXTENSIONS, extension_answer};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};

use super::textures::invalid_parameter;
use super::{mirror, textures};
use crate::d3d11::{self, Buffers};
use crate::guard::{OvrError, Result, guard_result};
use crate::session::{find, find_alive};
use crate::shared::GameDevice;
use crate::vulkan;
use crate::xr::Luid;

fn luid(luid: GraphicsLuid) -> Luid {
    let [a, b, c, d, e, f, g, h] = luid.bytes;
    Luid {
        LowPart: u32::from_le_bytes([a, b, c, d]),
        HighPart: i32::from_le_bytes([e, f, g, h]),
    }
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn extensions(text: &str, names: *mut c_char, size: *mut u32) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let size = unsafe { size.as_mut() };
    let answer = extension_answer(text, !names.is_null(), size.as_deref().copied());
    if let (Some(size), Some(needed)) = (size, answer.size) {
        *size = needed;
    }
    if answer.write {
        // SAFETY: the game's size says that the text and its zero byte fit.
        unsafe {
            ptr::copy_nonoverlapping(text.as_ptr().cast(), names, text.len());
            names.add(text.len()).write(0);
        }
    }
    if answer.code == SUCCESS {
        return Ok(SUCCESS);
    }
    Err(OvrError::new(
        answer.code,
        "the size for a list of Vulkan extensions is NULL or too small",
    ))
}

const _: FnGetInstanceExtensionsVk = ovr_GetInstanceExtensionsVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetInstanceExtensionsVk(
    _luid: GraphicsLuid,
    names: *mut c_char,
    size: *mut u32,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { extensions(INSTANCE_EXTENSIONS, names, size) })
}

const _: FnGetDeviceExtensionsVk = ovr_GetDeviceExtensionsVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetDeviceExtensionsVk(
    adapter: GraphicsLuid,
    names: *mut c_char,
    size: *mut u32,
) -> OvrResult {
    guard_result(|| {
        let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1() }.map_err(|error| {
            OvrError::new(ERROR_UNSUPPORTED, format!("CreateDXGIFactory1: {error}"))
        })?;
        unsafe { factory.EnumAdapterByLuid::<IDXGIAdapter>(luid(adapter)) }.map_err(|error| {
            OvrError::new(
                ERROR_INVALID_PARAMETER,
                format!("ovr_GetDeviceExtensionsVk: no graphics card has this LUID: {error}"),
            )
        })?;
        // SAFETY: see the contract in `exports`.
        unsafe { extensions(DEVICE_EXTENSIONS, names, size) }
    })
}

const _: FnGetSessionPhysicalDeviceVk = ovr_GetSessionPhysicalDeviceVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetSessionPhysicalDeviceVk(
    session: Session,
    adapter: GraphicsLuid,
    instance: *mut c_void,
    physical_device: *mut *mut c_void,
) -> OvrResult {
    guard_result(|| {
        if instance.is_null() {
            return Err(invalid_parameter(
                "ovr_GetSessionPhysicalDeviceVk: the instance is NULL",
            ));
        }
        // SAFETY: see the contract in `exports`.
        let physical_device = unsafe { physical_device.as_mut() }.ok_or_else(|| {
            invalid_parameter("ovr_GetSessionPhysicalDeviceVk: the output is NULL")
        })?;
        *physical_device = ptr::null_mut();
        let session = find(session)?;
        let instance = vk::Instance::from_raw(instance as u64);
        let found = vulkan::physical_device(&session, luid(adapter), instance)?;
        *physical_device = found.as_raw() as *mut c_void;
        Ok(SUCCESS)
    })
}

const _: FnSetSynchronizationQueueVk = ovr_SetSynchronizationQueueVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetSynchronizationQueueVk(
    session: Session,
    queue: *mut c_void,
) -> OvrResult {
    guard_result(|| {
        if queue.is_null() {
            return Err(invalid_parameter(
                "ovr_SetSynchronizationQueueVk: the queue is NULL",
            ));
        }
        vulkan::set_queue(&*find(session)?, vk::Queue::from_raw(queue as u64))?;
        Ok(SUCCESS)
    })
}

// LibOVR 1.x has this name with a typing mistake too.
const _: FnSetSynchronizationQueueVk = ovr_SetSynchonizationQueueVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetSynchonizationQueueVk(
    session: Session,
    queue: *mut c_void,
) -> OvrResult {
    // SAFETY: the same contract.
    unsafe { ovr_SetSynchronizationQueueVk(session, queue) }
}

fn game_device(device: *mut c_void) -> Result<GameDevice> {
    if device.is_null() {
        return Err(invalid_parameter("the VkDevice of a texture is NULL"));
    }
    Ok(GameDevice::Vulkan(vk::Device::from_raw(device as u64)))
}

const _: FnCreateTextureSwapChainVk = ovr_CreateTextureSwapChainVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateTextureSwapChainVk(
    session: Session,
    device: *mut c_void,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult {
    guard_result(|| {
        let device = game_device(device)?;
        // SAFETY: see the contract in `exports`.
        let chain = unsafe { chain.as_mut() }.ok_or_else(textures::null_output)?;
        *chain = ptr::null_mut();
        // SAFETY: see the contract in `exports`.
        let desc = unsafe { desc.as_ref() }.ok_or_else(|| {
            invalid_parameter("ovr_CreateTextureSwapChainVk: the description is NULL")
        })?;
        textures::known_type(desc)?;
        *chain = d3d11::create_chain(&*find_alive(session)?, &device, desc)?;
        Ok(SUCCESS)
    })
}

const _: FnGetTextureSwapChainBufferVk = ovr_GetTextureSwapChainBufferVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainBufferVk(
    session: Session,
    chain: SwapChain,
    index: i32,
    image: *mut u64,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let out = unsafe { image.as_mut() }.ok_or_else(textures::null_output)?;
        *out = 0;
        let (buffers, index) = textures::buffer(session, chain, index)?;
        *out = image_of(&buffers, index)?;
        Ok(SUCCESS)
    })
}

fn image_of(buffers: &Buffers, index: usize) -> Result<u64> {
    match buffers {
        Buffers::Vulkan(images) => Ok(images[index]),
        _ => Err(textures::other_api()),
    }
}

const _: FnCreateMirrorTextureWithOptionsVk = ovr_CreateMirrorTextureWithOptionsVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureWithOptionsVk(
    session: Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    guard_result(|| {
        let device = game_device(device)?;
        // SAFETY: see the contract in `exports`.
        let mirror = unsafe { mirror.as_mut() }.ok_or_else(mirror::null_output)?;
        *mirror = ptr::null_mut();
        // SAFETY: see the contract in `exports`.
        unsafe { mirror::create(session, desc, mirror, |desc| *desc, || Ok(device)) }
    })
}

const _: FnGetMirrorTextureBufferVk = ovr_GetMirrorTextureBufferVk;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetMirrorTextureBufferVk(
    session: Session,
    mirror: Mirror,
    image: *mut u64,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let image = unsafe { image.as_mut() }.ok_or_else(mirror::null_output)?;
        *image = 0;
        *image = image_of(&mirror::buffer(session, mirror)?, 0)?;
        Ok(SUCCESS)
    })
}

// Not through the exports: `guard`'s own panic test stops all of them in this process.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_of_extensions() {
        let text = INSTANCE_EXTENSIONS;
        let needed = text.len() as u32 + 1;
        let ask = |names: *mut c_char, size: *mut u32| {
            unsafe { extensions(text, names, size) }.unwrap_or_else(|error| error.code)
        };
        let mut names = [7u8; 200];
        let buffer = names.as_mut_ptr().cast();
        assert_eq!(ask(buffer, ptr::null_mut()), ERROR_INVALID_PARAMETER);
        let mut size = 0;
        assert_eq!(ask(ptr::null_mut(), &mut size), SUCCESS);
        assert_eq!(size, needed);
        size = needed - 1;
        assert_eq!(ask(buffer, &mut size), ERROR_INSUFFICIENT_ARRAY_SIZE);
        assert_eq!((size, names[0]), (needed, 7));

        assert_eq!(ask(names.as_mut_ptr().cast(), &mut size), SUCCESS);
        let length = text.len();
        assert_eq!(&names[..length], text.as_bytes());
        assert_eq!(names[length..length + 2], [0, 7]);
    }
}
