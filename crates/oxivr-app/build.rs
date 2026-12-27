//! Puts the manifest that our programs share into the exe, and the files of the Windows App SDK beside
//! it.

fn main() {
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let manifest = std::path::Path::new(&folder).with_file_name("oxivr-library");
    let manifest = manifest.join("oxivr.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    // The gnu build is only a check.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        // The linker adds no rights section of its own, because the manifest has one.
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        // It downloads the files, so it belongs only to a real build on Windows. Its own manifest
        // goes into the exe beside ours.
        #[cfg(windows)]
        windows_reactor_setup::as_self_contained();
        // Windows before 11 lacks this library, and a program with its own files of the SDK never
        // calls it. For the tests of this crate too, because they are programs like it.
        println!("cargo:rustc-link-arg=delayimp.lib");
        println!("cargo:rustc-link-arg=/DELAYLOAD:api-ms-win-appmodel-runtime-l1-1-5.dll");
    }
}
