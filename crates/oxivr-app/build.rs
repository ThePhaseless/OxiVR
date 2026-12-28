//! Puts the manifest that our programs share and the icon into the exe, and the files of the Windows
//! App SDK beside it.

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
        println!("cargo:rerun-if-changed=oxivr.ico");
        let icon = std::fs::read("oxivr.ico").unwrap();
        let output = std::env::var("OUT_DIR").unwrap();
        let resources = std::path::Path::new(&output).join("oxivr.res");
        std::fs::write(&resources, icon_resources(&icon)).unwrap();
        println!("cargo:rustc-link-arg-bins={}", resources.display());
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

/// The pictures of an `.ico` file as the resources of a `.res` file, which the linker takes: each one
/// is an `RT_ICON`, and the `RT_GROUP_ICON` with the number 1 lists them.
fn icon_resources(icon: &[u8]) -> Vec<u8> {
    const HEAD: usize = 6;
    // In the file an entry ends with the place of its picture, in the resource with its number.
    const ENTRY: usize = 16;
    let number = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;

    // Every `.res` file begins with an empty resource.
    let mut file = resource(0, 0, &[]);
    let mut group = icon[..HEAD].to_vec();
    let entries = icon[HEAD..].as_chunks::<ENTRY>().0;
    for (i, entry) in (1..=icon[4].into()).zip(entries) {
        let at = HEAD + ENTRY * usize::from(i - 1);
        let (size, place) = (number(at + 8), number(at + 12));
        file.extend(resource(3, i, &icon[place..place + size]));
        group.extend(&entry[..12]);
        group.extend(i.to_le_bytes());
    }
    file.extend(resource(14, 1, &group));
    file
}

/// One resource with numbers for its kind and its name.
fn resource(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for number in [data.len() as u32, 32] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [0xffff, kind, 0xffff, name] {
        bytes.extend(number.to_le_bytes());
    }
    // The version, the flags, the language, and two numbers that nobody reads.
    bytes.extend([0; 16]);
    bytes.extend(data);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}
