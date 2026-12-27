//! The mirror texture. Like in the original, the arguments are checked before the session.
#![cfg(windows)]

use std::ffi::c_void;
use std::ptr;

use oxivr_core::abi::*;
use windows::core::{GUID, IUnknown, Interface};

use super::textures::{invalid_parameter, other_api};
use crate::d3d11::{self, Buffers};
use crate::guard::{OvrError, Result, guard, guard_result};
use crate::session::{find, find_alive};
use crate::shared::GameDevice;

pub(super) fn null_output() -> OvrError {
    invalid_parameter("a mirror texture function got NULL for its output")
}

/// Reads the description of the calls without options. Older SDK versions end the struct before
/// `options`, so only the fields before it are read.
///
/// # Safety
///
/// See the contract in `exports`. `desc` is not NULL.
pub(super) unsafe fn without_options(desc: *const MirrorTextureDesc) -> MirrorTextureDesc {
    // SAFETY: the caller vouches for it.
    unsafe {
        MirrorTextureDesc {
            format: (*desc).format,
            width: (*desc).width,
            height: (*desc).height,
            misc_flags: (*desc).misc_flags,
            options: MIRROR_POST_DISTORTION,
        }
    }
}

/// The part of all creation calls that comes after the checks of the output and the device.
///
/// # Safety
///
/// See the contract in `exports`. `read` gets the pointer to the description, never NULL.
pub(super) unsafe fn create(
    session: Session,
    desc: *const MirrorTextureDesc,
    mirror: &mut Mirror,
    read: impl FnOnce(*const MirrorTextureDesc) -> MirrorTextureDesc,
    device: impl FnOnce() -> Result<GameDevice>,
) -> Result<OvrResult> {
    if desc.is_null() {
        return Err(invalid_parameter(
            "the description of a mirror texture is NULL",
        ));
    }
    let session = find_alive(session)?;
    *mirror = d3d11::create_mirror(&session, &device()?, &read(desc))?;
    Ok(SUCCESS)
}

/// # Safety
///
/// See `create`.
unsafe fn create_dx(
    session: Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
    read: impl FnOnce(*const MirrorTextureDesc) -> MirrorTextureDesc,
) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let mirror = unsafe { mirror.as_mut() }.ok_or_else(null_output)?;
    *mirror = ptr::null_mut();
    // SAFETY: LibOVR defines that the pointer is a COM object.
    let device = unsafe { IUnknown::from_raw_borrowed(&device) }
        .ok_or_else(|| invalid_parameter("the device of a mirror texture is NULL"))?;
    // SAFETY: the caller vouches for it.
    unsafe { create(session, desc, mirror, read, || GameDevice::from_com(device)) }
}

/// What the game gets for this mirror.
pub(super) fn buffer(session: Session, mirror: Mirror) -> Result<Buffers> {
    if mirror.is_null() {
        return Err(invalid_parameter("the mirror texture is NULL"));
    }
    let session = find(session)?;
    if !session.in_use() {
        return Err(OvrError::new(
            ERROR_NOT_INITIALIZED,
            "the buffer of a mirror texture was asked for while the game has no texture",
        ));
    }
    let slot = session.mirror.lock().unwrap();
    slot.as_ref()
        .filter(|known| known.handle == mirror.addr())
        .map(|known| known.buffer.clone())
        .ok_or_else(|| invalid_parameter("this mirror texture does not exist"))
}

const _: FnCreateMirrorTextureDX = ovr_CreateMirrorTextureDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureDX(
    session: Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe {
        create_dx(session, device, desc, mirror, |desc| without_options(desc))
    })
}

const _: FnCreateMirrorTextureWithOptionsDX = ovr_CreateMirrorTextureWithOptionsDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureWithOptionsDX(
    session: Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { create_dx(session, device, desc, mirror, |desc| *desc) })
}

const _: FnGetMirrorTextureBufferDX = ovr_GetMirrorTextureBufferDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetMirrorTextureBufferDX(
    session: Session,
    mirror: Mirror,
    iid: Guid,
    out: *mut *mut c_void,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let out = unsafe { out.as_mut() }.ok_or_else(null_output)?;
        *out = ptr::null_mut();
        let texture = buffer(session, mirror)?.com(0).ok_or_else(other_api)?;
        let iid = GUID::from_values(iid.data1, iid.data2, iid.data3, iid.data4);
        let mut result = ptr::null_mut();
        // SAFETY: both pointers are our own. The new reference belongs to the game.
        unsafe { texture.query(&iid, &mut result) }
            .ok()
            .map_err(|error| {
                OvrError::new(
                    ERROR_INITIALIZE,
                    format!("ovr_GetMirrorTextureBufferDX: QueryInterface: {error}"),
                )
            })?;
        *out = result;
        Ok(SUCCESS)
    })
}

const _: FnDestroyMirrorTexture = ovr_DestroyMirrorTexture;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_DestroyMirrorTexture(session: Session, mirror: Mirror) {
    guard((), || {
        d3d11::destroy_mirror(&*find(session)?, mirror);
        Ok(())
    })
}
