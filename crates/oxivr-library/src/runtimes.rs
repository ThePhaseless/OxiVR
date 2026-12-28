//! The OpenXR runtimes of this computer, from their manifests.

use std::fs;
use std::path::{Path, PathBuf};

use oxivr_core::names::in_folder;
use serde_json::Value;

/// The manifest of SteamVR's runtime, in SteamVR's folder.
pub const STEAMVR: &str = "steamxr_win64.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Runtime {
    /// Its manifest.
    pub file: PathBuf,
    pub name: String,
    /// `None`: the runtime is broken, because its manifest or its library cannot be used.
    pub library: Option<PathBuf>,
    /// Windows uses it when nothing else is chosen.
    pub is_default: bool,
}

/// Do these paths mean one manifest? Works also for files that are gone.
pub fn is_same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The name and the library of a runtime. A library without a folder stays as it is, because
/// Windows searches for it.
pub fn parse(manifest: &Path, bytes: &[u8]) -> Option<(Option<String>, PathBuf)> {
    let json = crate::manifest::json(bytes).ok()?;
    let runtime = json.get("runtime")?;
    let text = |name| {
        let text = runtime.get(name).and_then(Value::as_str);
        text.filter(|text| !text.is_empty())
    };
    let library = text("library_path")?;
    let library = match is_bare(library) {
        true => library.into(),
        false => manifest.parent()?.join(library),
    };
    Some((text("name").map(str::to_owned), library))
}

fn is_bare(library: &str) -> bool {
    !library.contains(['/', '\\'])
}

/// Every runtime that we know, also the broken ones, by name. `in_use` are the player's choices.
pub fn all(available: Vec<PathBuf>, default: Option<PathBuf>, in_use: &[PathBuf]) -> Vec<Runtime> {
    let mut runtimes: Vec<Runtime> = Vec::new();
    let files = available.into_iter().chain(default.clone());
    for file in files.chain(in_use.iter().cloned()) {
        if runtimes.iter().any(|runtime| is_same(&runtime.file, &file)) {
            continue;
        }
        let read = fs::read(&file).ok().and_then(|bytes| parse(&file, &bytes));
        let (name, library) = read.unzip();
        let stem = || file.file_stem().unwrap_or_default().to_string_lossy();
        runtimes.push(Runtime {
            name: name.flatten().unwrap_or_else(|| stem().into_owned()),
            library: library.filter(|path| is_bare(&path.to_string_lossy()) || path.is_file()),
            is_default: default.as_ref().is_some_and(|other| is_same(other, &file)),
            file,
        });
    }
    runtimes.sort_by_cached_key(|runtime| (runtime.name.to_lowercase(), runtime.file.clone()));
    runtimes
}

/// What a list shows: all runtimes that work, and the one that is chosen in this list. `None`: the
/// choice follows Windows.
pub fn shown<'a>(all: &'a [Runtime], chosen: Option<&Path>) -> impl Iterator<Item = &'a Runtime> {
    all.iter().filter(move |runtime| {
        runtime.library.is_some()
            || chosen.map_or(runtime.is_default, |chosen| is_same(chosen, &runtime.file))
    })
}

/// The folder whose programs are the client of this runtime. `None`: it has no folder of its own,
/// so nobody can tell whether its client runs. `windows` is the folder of Windows.
pub fn client_folder(manifest: &Path, windows: &Path) -> Option<PathBuf> {
    // Some program always runs from the root of a drive or from the folder of Windows.
    let is_own = |folder: &&Path| folder.parent().is_some() && !in_folder(folder, windows);
    let folder = manifest.parent().filter(is_own)?;
    // The manifest may lie in a folder below the programs.
    let above = folder
        .parent()
        .filter(is_own)
        .filter(|above| has_program(above));
    Some(above.unwrap_or(folder).to_owned())
}

/// Where the program that starts the client of this runtime has its place. A manifest names none, so
/// `None` is the usual answer. SteamVR's is known.
pub fn starter(manifest: &Path) -> Option<PathBuf> {
    let is_steamvr = manifest.file_name()?.eq_ignore_ascii_case(STEAMVR);
    let folder = manifest.parent().filter(|_| is_steamvr)?;
    Some(folder.join(r"bin\win64\vrstartup.exe"))
}

fn has_program(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| {
        entries.flatten().map(|entry| entry.path()).any(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && path.is_file()
        })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::temp::Temp;

    #[test]
    fn manifests() {
        let file = Path::new("/xr/a.json");
        let read = |json: Value| parse(file, json.to_string().as_bytes());
        let runtime = |name: &str, library: &str| {
            json!({ "file_format_version": "1.0.0",
                    "runtime": { "name": name, "library_path": library } })
        };
        assert_eq!(
            read(runtime("Żółw XR", "bin/xr.dll")),
            Some((Some("Żółw XR".to_owned()), "/xr/bin/xr.dll".into()))
        );
        assert_eq!(
            read(runtime("", "/b/xr.dll")),
            Some((None, "/b/xr.dll".into()))
        );
        assert_eq!(
            read(json!({ "runtime": { "library_path": "xr.dll" } })),
            Some((None, "xr.dll".into()))
        );
        for json in [
            json!(null),
            json!({}),
            json!({ "runtime": [] }),
            json!({ "runtime": { "name": "a" } }),
            json!({ "runtime": { "library_path": 1 } }),
            runtime("a", ""),
        ] {
            assert_eq!(read(json.clone()), None, "{json}");
        }
        assert_eq!(parse(file, b"{"), None);
    }

    /// Writes a manifest, and its library when it `works`.
    fn runtime(folder: &Temp, name: &str, works: bool) -> PathBuf {
        if works {
            folder.write(&format!("{name}/xr.dll"), "");
        }
        let json = json!({ "runtime": { "name": name, "library_path": "./xr.dll" } });
        folder.write(&format!("{name}/manifest.json"), json.to_string())
    }

    fn names<'a>(runtimes: impl IntoIterator<Item = &'a Runtime>) -> Vec<&'a str> {
        runtimes.into_iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn known_runtimes() {
        let folder = Temp::new("known-runtimes");
        let b = runtime(&folder, "b", true);
        let a = runtime(&folder, "A", true);
        let c = runtime(&folder, "c", false);
        let bare = folder.write("d.json", r#"{"runtime":{"library_path":"xr.dll"}}"#);
        let wrong = folder.write("wrong.json", "[]");
        let gone = folder.join("gone.json");
        let other_case = PathBuf::from(b.to_string_lossy().to_uppercase());

        let available = vec![b.clone(), bare, c.clone(), wrong, other_case];
        let all = all(available, Some(a.clone()), &[gone, c, a.clone()]);
        assert_eq!(names(&all), ["A", "b", "c", "d", "gone", "wrong"]);
        let library = |i: usize| all[i].library.clone();
        assert_eq!(library(0), Some(a.parent().unwrap().join("./xr.dll")));
        assert_eq!(all[1].file, b, "the first spelling stays");
        assert_eq!(library(3), Some("xr.dll".into()), "Windows searches for it");
        assert_eq!([2, 4, 5].map(library), [None, None, None]);
        let defaults: Vec<_> = all.iter().map(|r| r.is_default).collect();
        assert_eq!(defaults, [true, false, false, false, false, false]);
    }

    #[test]
    fn what_a_list_shows() {
        let folder = Temp::new("shown-runtimes");
        let good = runtime(&folder, "good", true);
        let broken = runtime(&folder, "broken", false);
        let default = runtime(&folder, "default", false);
        let available = vec![good.clone(), broken.clone()];
        let all = all(available, Some(default.clone()), &[]);

        assert_eq!(names(shown(&all, Some(&good))), ["good"]);
        assert_eq!(names(shown(&all, None)), ["default", "good"]);
        assert_eq!(names(shown(&all, Some(&default))), ["default", "good"]);
        let with_broken: Vec<_> = shown(&all, Some(&broken)).collect();
        assert_eq!(names(with_broken.iter().copied()), ["broken", "good"]);
        assert_eq!(with_broken[0].library, None);
    }

    #[test]
    fn program_that_starts_a_client() {
        let steamvr = Path::new("/SteamVR");
        let program = Some(steamvr.join(r"bin\win64\vrstartup.exe"));
        assert_eq!(starter(&steamvr.join("steamxr_win64.json")), program);
        assert_eq!(starter(&steamvr.join("SteamXR_Win64.JSON")), program);
        assert_eq!(starter(&steamvr.join("runtime.json")), None);
        assert_eq!(starter(Path::new("")), None);
    }

    #[test]
    fn folder_of_a_client() {
        let root = Temp::new("client-folder");
        for exe in ["Windows/explorer.exe", "Maker/Server.EXE"] {
            root.write(exe, "");
        }
        // A folder is no program.
        fs::create_dir_all(root.join("Other/xr.exe")).unwrap();
        for folder in ["Windows/System32", "Maker/OpenXR/x64", "Other/OpenXR"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let windows = root.join("Windows");
        let of = |manifest: &str| client_folder(&root.join(manifest), &windows);

        assert_eq!(of("Windows/System32/xr.json"), None);
        assert_eq!(of("Windows/xr.json"), None);
        assert_eq!(client_folder(Path::new("/xr.json"), &windows), None);
        assert_eq!(client_folder(Path::new("xr.json"), &windows), None);
        assert_eq!(of("Maker/OpenXR/xr.json"), Some(root.join("Maker")));
        assert_eq!(of("Maker/xr.json"), Some(root.join("Maker")));
        let one_up_at_most = root.join("Maker/OpenXR/x64");
        assert_eq!(of("Maker/OpenXR/x64/xr.json"), Some(one_up_at_most));
        assert_eq!(of("Other/OpenXR/xr.json"), Some(root.join("Other/OpenXR")));
        // The root of a drive is above it.
        let gone = Path::new("/oxivr-gone");
        let folder = client_folder(&gone.join("xr.json"), &windows);
        assert_eq!(folder.as_deref(), Some(gone));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("Other"), windows.join("Linked")).unwrap();
            let linked = windows.join("Linked");
            assert_eq!(of("Windows/Linked/xr.json"), Some(linked));
        }
    }
}
