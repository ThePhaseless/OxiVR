//! Texture chains. Like in the original, the arguments are checked before the session.
#![cfg(windows)]

use std::ffi::c_void;
use std::ptr;

use oxivr_core::abi::*;
use oxivr_core::graphics::check_type;
use windows::core::{GUID, IUnknown, Interface};

use crate::d3d11::{self, Buffers, Chain};
use crate::guard::{OvrError, Result, guard, guard_result};
use crate::session::{find, find_alive};
use crate::shared::GameDevice;

pub(super) fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

pub(super) fn null_output() -> OvrError {
    invalid_parameter("a texture chain function got NULL for its output")
}

/// Runs `body` with the chain of this handle, under the lock of all chains.
fn with_chain<T>(
    session: Session,
    chain: SwapChain,
    body: impl FnOnce(&mut Chain) -> Result<T>,
) -> Result<T> {
    if chain.is_null() {
        return Err(invalid_parameter("the texture chain is NULL"));
    }
    let session = find(session)?;
    let mut chains = session.chains.lock().unwrap();
    body(
        chains
            .get_mut(&chain.addr())
            .ok_or_else(|| invalid_parameter("this texture chain does not exist"))?,
    )
}

/// The check that comes before the one of the session.
pub(super) fn known_type(desc: &TextureSwapChainDesc) -> Result<()> {
    check_type(desc.texture_type)
        .map_err(|code| OvrError::new(code, "textures of a window or a camera are not for games"))
}

/// All buffers of a chain and the checked index of one of them.
pub(super) fn buffer(session: Session, chain: SwapChain, index: i32) -> Result<(Buffers, usize)> {
    with_chain(session, chain, |chain| {
        let index = chain.ring.buffer_index(index).map_err(|code| {
            OvrError::new(code, "this texture chain has no buffer with this index")
        })?;
        Ok((chain.buffers.clone(), index))
    })
}

/// The game asked for the texture of another graphics API than its own.
pub(super) fn other_api() -> OvrError {
    invalid_parameter("this texture belongs to another graphics API than the function")
}

const _: FnCreateTextureSwapChainDX = ovr_CreateTextureSwapChainDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateTextureSwapChainDX(
    session: Session,
    device: *mut c_void,
    desc: *const TextureSwapChainDesc,
    chain: *mut SwapChain,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let chain = unsafe { chain.as_mut() }.ok_or_else(null_output)?;
        *chain = ptr::null_mut();
        // SAFETY: LibOVR defines that the pointer is a COM object.
        let device = unsafe { IUnknown::from_raw_borrowed(&device) }
            .ok_or_else(|| invalid_parameter("ovr_CreateTextureSwapChainDX: the device is NULL"))?;
        // SAFETY: see the contract in `exports`.
        let desc = unsafe { desc.as_ref() }.ok_or_else(|| {
            invalid_parameter("ovr_CreateTextureSwapChainDX: the description is NULL")
        })?;
        known_type(desc)?;
        let session = find_alive(session)?;
        *chain = d3d11::create_chain(&session, &GameDevice::from_com(device)?, desc)?;
        Ok(SUCCESS)
    })
}

const _: FnGetTextureSwapChainBufferDX = ovr_GetTextureSwapChainBufferDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainBufferDX(
    session: Session,
    chain: SwapChain,
    index: i32,
    iid: Guid,
    out: *mut *mut c_void,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let out = unsafe { out.as_mut() }.ok_or_else(null_output)?;
        *out = ptr::null_mut();
        let (buffers, index) = buffer(session, chain, index)?;
        let texture = buffers.com(index).ok_or_else(other_api)?;
        let iid = GUID::from_values(iid.data1, iid.data2, iid.data3, iid.data4);
        let mut result = ptr::null_mut();
        // SAFETY: both pointers are our own. The new reference belongs to the game.
        unsafe { texture.query(&iid, &mut result) }
            .ok()
            .map_err(|error| {
                OvrError::new(
                    ERROR_INVALID_PARAMETER,
                    format!("ovr_GetTextureSwapChainBufferDX: QueryInterface: {error}"),
                )
            })?;
        *out = result;
        Ok(SUCCESS)
    })
}

/// Writes one number of a chain, or 0 on an error.
///
/// # Safety
///
/// See the contract in `exports`.
unsafe fn number(
    session: Session,
    chain: SwapChain,
    out: *mut i32,
    get: impl FnOnce(&Chain) -> usize,
) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let out = unsafe { out.as_mut() }.ok_or_else(null_output)?;
    *out = 0;
    *out = with_chain(session, chain, |chain| Ok(get(chain)))? as i32;
    Ok(SUCCESS)
}

const _: FnGetTextureSwapChainLength = ovr_GetTextureSwapChainLength;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainLength(
    session: Session,
    chain: SwapChain,
    length: *mut i32,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { number(session, chain, length, |chain| chain.ring.len) })
}

const _: FnGetTextureSwapChainCurrentIndex = ovr_GetTextureSwapChainCurrentIndex;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainCurrentIndex(
    session: Session,
    chain: SwapChain,
    index: *mut i32,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { number(session, chain, index, |chain| chain.ring.current) })
}

const _: FnGetTextureSwapChainDesc = ovr_GetTextureSwapChainDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTextureSwapChainDesc(
    session: Session,
    chain: SwapChain,
    desc: *mut TextureSwapChainDesc,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let desc = unsafe { desc.as_mut() }.ok_or_else(null_output)?;
        *desc = with_chain(session, chain, |chain| Ok(chain.desc))?;
        Ok(SUCCESS)
    })
}

const _: FnCommitTextureSwapChain = ovr_CommitTextureSwapChain;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CommitTextureSwapChain(
    session: Session,
    chain: SwapChain,
) -> OvrResult {
    guard_result(|| {
        with_chain(session, chain, |chain| {
            chain.ring.commit().map_err(|code| {
                OvrError::new(
                    code,
                    "ovr_CommitTextureSwapChain: a frame shows this static image already",
                )
            })
        })?;
        Ok(SUCCESS)
    })
}

const _: FnDestroyTextureSwapChain = ovr_DestroyTextureSwapChain;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_DestroyTextureSwapChain(session: Session, chain: SwapChain) {
    guard((), || {
        d3d11::destroy_chain(&*find(session)?, chain);
        Ok(())
    })
}
