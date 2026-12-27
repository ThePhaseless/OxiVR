//! The question to the OpenXR runtime whether a headset is connected.

use std::ffi::{c_char, c_void};
use std::ptr;

use openxr_sys::{self as sys, Handle, pfn};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::core::{Error, HSTRING, s};

/// Asks the runtime that the OpenXR loader picks for this process. The runtime's libraries may stay
/// loaded, so a process of its own asks each time.
pub fn ask() -> Result<bool, String> {
    let get = load_loader()?;
    // SAFETY: OpenXR defines the types of the functions with these names.
    unsafe {
        let create = function(get, sys::Instance::NULL, "xrCreateInstance\0")?;
        let create = std::mem::transmute::<pfn::VoidFunction, pfn::CreateInstance>(create);
        let info = sys::InstanceCreateInfo {
            ty: sys::InstanceCreateInfo::TYPE,
            next: ptr::null(),
            create_flags: sys::InstanceCreateFlags::EMPTY,
            application_info: sys::ApplicationInfo {
                application_name: fixed_name("OxiVR"),
                application_version: 1,
                engine_name: fixed_name("OxiVR"),
                engine_version: 1,
                // 1.0 is the version that every runtime has.
                api_version: sys::Version::new(1, 0, 0),
            },
            enabled_api_layer_count: 0,
            enabled_api_layer_names: ptr::null(),
            enabled_extension_count: 0,
            enabled_extension_names: ptr::null(),
        };
        let mut instance = sys::Instance::NULL;
        check("xrCreateInstance", create(&info, &mut instance))?;

        let answer = has_headset(get, instance);
        let destroy = function(get, instance, "xrDestroyInstance\0")?;
        let destroy = std::mem::transmute::<pfn::VoidFunction, pfn::DestroyInstance>(destroy);
        // The answer is there already, and this process ends soon.
        let _ = destroy(instance);
        answer
    }
}

fn has_headset(get: pfn::GetInstanceProcAddr, instance: sys::Instance) -> Result<bool, String> {
    let info = sys::SystemGetInfo {
        ty: sys::SystemGetInfo::TYPE,
        next: ptr::null(),
        form_factor: sys::FormFactor::HEAD_MOUNTED_DISPLAY,
    };
    let mut system = sys::SystemId::NULL;
    let get_system = function(get, instance, "xrGetSystem\0")?;
    // SAFETY: OpenXR defines the type of the function with this name.
    let result = unsafe {
        std::mem::transmute::<pfn::VoidFunction, pfn::GetSystem>(get_system)(
            instance,
            &info,
            &mut system,
        )
    };
    if result == sys::Result::ERROR_FORM_FACTOR_UNAVAILABLE {
        return Ok(false);
    }
    check("xrGetSystem", result).map(|()| true)
}

/// The OpenXR loader beside our exe.
fn load_loader() -> Result<pfn::GetInstanceProcAddr, String> {
    let path = std::env::current_exe()
        .map_err(|e| format!("cannot find my own folder: {e}"))?
        .with_file_name("openxr_loader.dll");
    let flags = LOAD_WITH_ALTERED_SEARCH_PATH;
    let get = unsafe {
        let module = LoadLibraryExW(&HSTRING::from(path.as_path()), None, flags)
            .map_err(|e| format!("cannot load {}: {e}", path.display()))?;
        GetProcAddress(module, s!("xrGetInstanceProcAddr"))
    };
    let get = get.ok_or_else(|| {
        let error = Error::from_thread();
        format!("{} has no xrGetInstanceProcAddr: {error}", path.display())
    })?;
    // SAFETY: OpenXR defines the type of the function with this name.
    Ok(unsafe {
        std::mem::transmute::<*const c_void, pfn::GetInstanceProcAddr>(get as *const c_void)
    })
}

fn function(
    get: pfn::GetInstanceProcAddr,
    instance: sys::Instance,
    name: &'static str,
) -> Result<pfn::VoidFunction, String> {
    let mut function = None;
    let result = unsafe { get(instance, name.as_ptr().cast(), &mut function) };
    let name = name.trim_end_matches('\0');
    check(name, result)?;
    function.ok_or_else(|| format!("the OpenXR runtime has no {name}"))
}

/// Only a negative result is a failure; OpenXR has several success codes.
fn check(call: &str, result: sys::Result) -> Result<(), String> {
    match result.into_raw() {
        0.. => Ok(()),
        code => Err(format!("{call} failed: {result:?} ({code})")),
    }
}

/// A name in the fixed size that OpenXR wants.
fn fixed_name<const N: usize>(name: &str) -> [c_char; N] {
    assert!(name.len() < N);
    let mut fixed = [0; N];
    for (out, byte) in fixed.iter_mut().zip(name.bytes()) {
        *out = byte as c_char;
    }
    fixed
}
