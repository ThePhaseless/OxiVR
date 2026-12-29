//! The FOV stencil, and the calls for LibOVR extensions.
#![cfg(windows)]

use openxr_sys as sys;
use oxivr_core::abi::*;
use oxivr_core::layers::clean_pose;
use oxivr_core::stencil;

use crate::guard::{OvrError, Result, guard_result};
use crate::session::find;

fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

/// # Safety
///
/// See the contract in `exports`. `read` gets the pointer to the description, never NULL.
unsafe fn fov_stencil<T>(
    session: Session,
    desc: *const T,
    buffer: *mut StencilMeshBuffer,
    read: impl FnOnce(*const T) -> FovStencilDesc,
) -> Result<OvrResult> {
    let session = find(session)?;
    // SAFETY: the caller vouches for it.
    let buffer = unsafe { buffer.as_mut() }
        .ok_or_else(|| invalid_parameter("the mesh buffer of a stencil is NULL"))?;
    if desc.is_null() {
        return Err(invalid_parameter("the description of a stencil is NULL"));
    }
    let desc = read(desc);
    crate::changed!(format!("stencil of eye {}", desc.eye), "{desc:.4?}");
    if !matches!(desc.eye, 0 | 1) {
        return Err(invalid_parameter("a stencil is for eye 0 or 1"));
    }
    let source = stencil::source(desc.stencil_type)
        .map_err(|code| OvrError::new(code, "unknown type of a stencil"))?;

    // Without an answer the game gets the shapes of a headset that hides nothing. The error is in
    // the log.
    let mask = session
        .with_link(|link| {
            if session.tracker().is_lost() {
                return Ok(None);
            }
            let mask_type = sys::VisibilityMaskTypeKHR::from_raw(source);
            session.watch(
                session
                    .xr
                    .visibility_mask(link.session, desc.eye as u32, mask_type),
            )
        })
        .flatten()
        .ok()
        .flatten();
    let eye = desc.eye as usize;
    let own = session.info.eye_poses[eye].orientation;
    // The original ignores the rotation of the game. On turned displays that would hide visible
    // parts, so only a rotation that is none counts as the one of the eye.
    let asked = match clean_pose(Posef {
        orientation: desc.rotation,
        ..Posef::IDENTITY
    }) {
        (_, true) => own,
        (pose, false) => pose.orientation,
    };
    let mesh = stencil::mesh(
        desc.stencil_type,
        mask.as_ref(),
        session.info.raw_fov[eye],
        desc.fov,
        [own, asked],
        desc.flags & STENCIL_FLAG_BOTTOM_LEFT != 0,
    );

    let (vertices, indices) = (&mesh.vertices, &mesh.indices);
    buffer.used_vertices = vertices.len() as i32;
    buffer.used_indices = indices.len() as i32;
    if buffer.alloc_vertices == 0
        || buffer.vertices.is_null()
        || buffer.alloc_indices == 0
        || buffer.indices.is_null()
    {
        return Ok(SUCCESS);
    }
    if buffer.alloc_vertices < buffer.used_vertices {
        return Err(invalid_parameter("the vertex buffer of a stencil is small"));
    }
    // SAFETY: the game says that its buffer has room for `alloc_vertices`.
    unsafe {
        buffer
            .vertices
            .copy_from_nonoverlapping(vertices.as_ptr(), vertices.len())
    };
    // Like in the original, the vertices are written by now.
    if buffer.alloc_indices < buffer.used_indices {
        return Err(invalid_parameter("the index buffer of a stencil is small"));
    }
    // SAFETY: the game says that its buffer has room for `alloc_indices`.
    unsafe {
        buffer
            .indices
            .copy_from_nonoverlapping(indices.as_ptr(), indices.len())
    };
    Ok(SUCCESS)
}

const _: FnGetFovStencil = ovr_GetFovStencil;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetFovStencil(
    session: Session,
    desc: *const FovStencilDesc,
    mesh: *mut StencilMeshBuffer,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { fov_stencil(session, desc, mesh, |desc| *desc) })
}

const _: FnGetViewportStencil = ovr_GetViewportStencil;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetViewportStencil(
    session: Session,
    desc: *const ViewportStencilDesc,
    mesh: *mut StencilMeshBuffer,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe {
        fov_stencil(session, desc, mesh, |desc| FovStencilDesc {
            stencil_type: (*desc).stencil_type,
            flags: 0,
            eye: (*desc).eye,
            fov: (*desc).fov,
            rotation: (*desc).rotation,
        })
    })
}

/// Octilinear textures are the only extension that LibOVR has.
fn known_extension(extension: i32) -> Result<()> {
    if extension == EXTENSION_OCTILINEAR {
        Ok(())
    } else {
        Err(invalid_parameter("this LibOVR extension does not exist"))
    }
}

const _: FnIsExtensionSupported = ovr_IsExtensionSupported;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_IsExtensionSupported(
    session: Session,
    extension: i32,
    supported: *mut Bool,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        let supported = unsafe { supported.as_mut() }
            .ok_or_else(|| invalid_parameter("ovr_IsExtensionSupported: the output is NULL"))?;
        find(session)?;
        known_extension(extension)?;
        *supported = 1;
        Ok(SUCCESS)
    })
}

const _: FnEnableExtension = ovr_EnableExtension;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_EnableExtension(session: Session, extension: i32) -> OvrResult {
    // Nothing to switch on: like in the original, octilinear layers work without this call.
    guard_result(|| {
        find(session)?;
        known_extension(extension)?;
        Ok(SUCCESS)
    })
}
