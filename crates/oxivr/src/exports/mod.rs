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
#![cfg(windows)]

// Before the modules, because a macro is seen only below its definition.
/// Exports without parameters. That is safe, because on x64 the caller cleans the stack.
/// They give `ERROR_UNSUPPORTED`, or the error at the start of the list.
macro_rules! unsupported {
    ($code:ident: $($name:ident)+) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> oxivr_core::abi::OvrResult {
            $crate::guard::guard_result(|| {
                Err($crate::guard::OvrError::new(
                    oxivr_core::abi::$code,
                    concat!(stringify!($name), " is not supported"),
                ))
            })
        }
    )+};
    ($($name:ident)+) => {
        unsupported! { ERROR_UNSUPPORTED: $($name)+ }
    };
}

pub mod audio;
pub mod boundary;
pub mod frame;
pub mod helpers;
pub mod input;
pub mod mirror;
pub mod opengl;
pub mod properties;
pub mod stencil;
pub mod stubs;
pub mod system;
pub mod textures;
pub mod tracking;
pub mod vulkan;
