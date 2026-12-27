//! The C functions that games call.
//!
//! # Safety
//!
//! All exports share this contract:
//!
//! - Every pointer that a game passes is NULL or points to memory of the size
//!   that LibOVR defines for the SDK version requested in `ovr_Initialize`.
//! - Handles are compared, never followed.
//! - A function may be called from any thread.
//! - No panic leaves the function.

pub mod frame;
pub mod mirror;
pub mod stencil;
pub mod stubs;
pub mod system;
pub mod textures;
pub mod tracking;
