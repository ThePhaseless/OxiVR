//! The mirror texture. Like in the original, the arguments are checked before the session.
#![cfg(windows)]

use std::ffi::c_void;
use std::ptr;

use oxivr_core::abi::*;
use windows::core::{GUID, IUnknown, Interface};

use crate::d3d11;
use crate::guard::{OvrError, Result, guard, guard_result};
use crate::session::find;

fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

fn null_output() -> OvrError {
    invalid_parameter("a mirror texture function got NULL for its output")
}

/// # Safety
///
/// See the contract in `exports`. `read` gets the pointer to the description, never NULL.
unsafe fn create(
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
    if desc.is_null() {
        return Err(invalid_parameter(
            "the description of a mirror texture is NULL",
        ));
    }
    *mirror = d3d11::create_mirror(&*find(session)?, device, &read(desc))?;
    Ok(SUCCESS)
}

const _: FnCreateMirrorTextureDX = ovr_CreateMirrorTextureDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CreateMirrorTextureDX(
    session: Session,
    device: *mut c_void,
    desc: *const MirrorTextureDesc,
    mirror: *mut Mirror,
) -> OvrResult {
    // SAFETY: see the contract in `exports`. Older SDK versions end the struct before `options`,
    // so only the fields before it are read.
    guard_result(|| unsafe {
        create(session, device, desc, mirror, |desc| MirrorTextureDesc {
            format: (*desc).format,
            width: (*desc).width,
            height: (*desc).height,
            misc_flags: (*desc).misc_flags,
            options: MIRROR_POST_DISTORTION,
        })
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
    guard_result(|| unsafe { create(session, device, desc, mirror, |desc| *desc) })
}

const _: FnGetMirrorTextureBufferDX = ovr_GetMirrorTextureBufferDX;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetMirrorTextureBufferDX(
    session: Session,
    mirror: Mirror,
    iid: Guid,
    buffer: *mut *mut c_void,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let buffer = unsafe { buffer.as_mut() }.ok_or_else(null_output)?;
        *buffer = ptr::null_mut();
        if mirror.is_null() {
            return Err(invalid_parameter("the mirror texture is NULL"));
        }
        let session = find(session)?;
        if !session.in_use() {
            return Err(OvrError::new(
                ERROR_NOT_INITIALIZED,
                "ovr_GetMirrorTextureBufferDX: the game has no texture",
            ));
        }
        let texture = session
            .mirror
            .lock()
            .unwrap()
            .as_ref()
            .filter(|known| known.handle == mirror.addr())
            .map(|known| known.texture.clone())
            .ok_or_else(|| invalid_parameter("this mirror texture does not exist"))?;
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
        *buffer = result;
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
