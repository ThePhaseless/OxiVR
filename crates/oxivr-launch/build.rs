//! Puts the manifest that our programs share into the exe.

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
    }
}
