//! Texture chains and the mirror texture for OpenGL. The device is the current context.
#![cfg(windows)]

use std::ptr;

use oxivr_core::abi::*;
use oxivr_core::graphics::gl_desc;

use super::{mirror, textures};
use crate::d3d11::{self, Buffers};
use crate::guard::{OvrError, Result, guard_result};
use crate::session::find_alive;
use crate::shared::GameDevice;

const _: FnCreateTextureSwapChainGL = ovr_CreateTextureSwapChainGL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateTextureSwapChainGL(
    session: Session,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let chain = unsafe { chain.as_mut() }.ok_or_else(textures::null_output)?;
        *chain = ptr::null_mut();
        // SAFETY: see the contract in `exports`.
        let desc = unsafe { desc.as_ref() }.ok_or_else(|| {
            textures::invalid_parameter("ovr_CreateTextureSwapChainGL: the description is NULL")
        })?;
        textures::known_type(desc)?;
        let session = find_alive(session)?;
        let desc = gl_desc(desc).map_err(|code| {
            OvrError::new(
                code,
                format!("ovr_CreateTextureSwapChainGL: OpenGL cannot use {desc:?}"),
            )
        })?;
        *chain = d3d11::create_chain(&session, &GameDevice::OpenGl, &desc)?;
        Ok(SUCCESS)
    })
}

const _: FnGetTextureSwapChainBufferGL = ovr_GetTextureSwapChainBufferGL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainBufferGL(
    session: Session,
    chain: SwapChain,
    index: i32,
    texture: *mut u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let texture = unsafe { texture.as_mut() }.ok_or_else(textures::null_output)?;
        *texture = 0;
        let (buffers, index) = textures::buffer(session, chain, index)?;
        *texture = name(&buffers, index)?;
        Ok(SUCCESS)
    })
}

fn name(buffers: &Buffers, index: usize) -> Result<u32> {
    match buffers {
        Buffers::OpenGl(names) => Ok(names[index]),
        _ => Err(textures::other_api()),
    }
}

/// # Safety
///
/// See `mirror::create`.
unsafe fn create_mirror(
    session: Session,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
    read: impl FnOnce(*const MirrorTextureDesc) -> MirrorTextureDesc,
) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let mirror = unsafe { mirror.as_mut() }.ok_or_else(mirror::null_output)?;
    *mirror = ptr::null_mut();
    // SAFETY: the caller vouches for it.
    unsafe { mirror::create(session, desc, mirror, read, || Ok(GameDevice::OpenGl)) }
}

const _: FnCreateMirrorTextureGL = ovr_CreateMirrorTextureGL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureGL(
    session: Session,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe {
        create_mirror(session, desc, mirror, |desc| mirror::without_options(desc))
    })
}

const _: FnCreateMirrorTextureWithOptionsGL = ovr_CreateMirrorTextureWithOptionsGL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureWithOptionsGL(
    session: Session,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { create_mirror(session, desc, mirror, |desc| *desc) })
}

const _: FnGetMirrorTextureBufferGL = ovr_GetMirrorTextureBufferGL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetMirrorTextureBufferGL(
    session: Session,
    mirror: Mirror,
    texture: *mut u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let texture = unsafe { texture.as_mut() }.ok_or_else(mirror::null_output)?;
        *texture = 0;
        *texture = name(&mirror::buffer(session, mirror)?, 0)?;
        Ok(SUCCESS)
    })
}
