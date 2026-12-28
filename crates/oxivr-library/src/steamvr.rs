//! The files that SteamVR and OxiVR share: where SteamVR is, what it lists, and our entries for its
//! library.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::games::Game;

/// The entry by which SteamVR runs our `--sync` at each start.
pub const SYNC_KEY: &str = "oxivr.sync";

/// Our entries for SteamVR's library, in our own folder.
pub const MANIFEST: &str = "oxivr.vrmanifest";

/// SteamVR's folder, from the text of `openvrpaths.vrpath`.
pub fn runtime_folder(vrpath: &str) -> Option<PathBuf> {
    texts(vrpath, "runtime").into_iter().next().map(Into::into)
}

/// The folder of SteamVR's settings, from the text of `openvrpaths.vrpath`.
pub fn config_folder(vrpath: &str) -> Option<PathBuf> {
    texts(vrpath, "config").into_iter().next().map(Into::into)
}

/// The manifests that SteamVR knows, from the text of `appconfig.json`.
pub fn listed(appconfig: &str) -> Vec<String> {
    texts(appconfig, "manifest_paths")
}

/// The texts of one list in a file of SteamVR. A broken file has none.
fn texts(file: &str, list: &str) -> Vec<String> {
    let json = crate::manifest::json(file.as_bytes()).unwrap_or_default();
    let list = json.get(list).and_then(Value::as_array);
    let texts = list.into_iter().flatten().filter_map(Value::as_str);
    texts.map(str::to_owned).collect()
}

/// Whether SteamVR keeps the state of one of our entries in this file of its `vrappconfig` folder.
pub fn is_our_state(file: &str) -> bool {
    file.strip_suffix(".vrappconfig").is_some_and(|key| {
        key == SYNC_KEY || key.starts_with("oxivr.game.") || key.starts_with("oxivr.added.")
    })
}

/// The text of `oxivr.vrmanifest`. An entry names only the game's key, never its exe or library, so
/// it stays right when the game moves.
pub fn manifest(games: &[Game], launcher: &Path, own: &Path) -> String {
    let launcher = windows_path(launcher);
    let mut entries: Vec<Value> = games
        .iter()
        .map(|game| {
            let mut entry = json!({
                "app_key": game.key,
                "launch_type": "binary",
                "binary_path_windows": launcher,
                "arguments": format!("--game {}", game.key),
                "strings": { "en_us": { "name": game.name } },
            });
            for (field, cover) in [
                ("image_path", &game.wide_cover),
                ("image_path_capsule", &game.square_cover),
            ] {
                if let Some(cover) = cover {
                    entry[field] = windows_path(cover).into();
                }
            }
            entry
        })
        .collect();
    entries.push(json!({
        "app_key": SYNC_KEY,
        "launch_type": "binary",
        "binary_path_windows": windows_path(own),
        "arguments": "--sync",
        // SteamVR starts only overlays by itself. This one draws nothing and ends at once.
        "is_dashboard_overlay": true,
        "is_internal": true,
        "strings": { "en_us": { "name": "OxiVR" } },
    }));
    format!(
        "{:#}\n",
        json!({ "source": "oxivr", "applications": entries })
    )
}

fn windows_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', r"\")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::State;

    #[test]
    fn runtime() {
        for (text, folder) in [
            (
                r#"{"runtime":["C:\\Steam\\SteamVR","D:\\x"]}"#,
                Some(r"C:\Steam\SteamVR"),
            ),
            ("\u{feff}{\"runtime\":[null,\"D:\\\\ż\"]}", Some(r"D:\ż")),
            (r#"{"runtime":[]}"#, None),
            (r#"{"runtime":"C:\\x"}"#, None),
            ("{}", None),
            ("", None),
        ] {
            let folder = folder.map(PathBuf::from);
            assert_eq!(runtime_folder(text), folder, "{text}");
            let text = text.replace("runtime", "config");
            assert_eq!(config_folder(&text), folder, "{text}");
        }
    }

    #[test]
    fn listed_manifests() {
        let text = r#"{"manifest_paths":["C:\\a\\app.vrmanifest",1,"d:/ż.vrmanifest"]}"#;
        assert_eq!(listed(text), [r"C:\a\app.vrmanifest", "d:/ż.vrmanifest"]);
        for text in [
            "",
            "{}",
            r#"{"manifest_paths":"a"}"#,
            r#"{"manifest_paths":["a""#,
        ] {
            assert_eq!(listed(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn states_of_our_entries() {
        for file in ["oxivr.sync", "oxivr.game.a.b", "oxivr.added.0123"] {
            assert!(is_our_state(&format!("{file}.vrappconfig")), "{file}");
            assert!(!is_our_state(file), "{file}");
        }
        for file in ["oxivr", "oxivr-x", "oxivr.sync.x", "steam.app.1"] {
            assert!(!is_our_state(&format!("{file}.vrappconfig")), "{file}");
        }
    }

    #[test]
    fn entries() {
        let game = Game {
            key: "oxivr.game.a".to_owned(),
            name: "Żółw \"A\" 测试".to_owned(),
            found_name: "found".to_owned(),
            state: State::Away,
            exe: r"D:\secret\a.exe".into(),
            arguments: "-token secret".to_owned(),
            folder: r"D:\secret".into(),
            library: Some("secret-id".to_owned()),
            wide_cover: Some("C:/Assets/wide.png".into()),
            square_cover: None,
        };
        let other = Game {
            key: "oxivr.added.b".to_owned(),
            wide_cover: None,
            square_cover: Some(r"C:\Assets\square.jpg".into()),
            ..game.clone()
        };
        let text = manifest(
            &[game, other],
            Path::new(r"C:\OxiVR/oxivr-launch.exe"),
            Path::new(r"C:\OxiVR\oxivr.exe"),
        );
        assert!(
            !text.contains("secret") && !text.contains("found"),
            "{text}"
        );
        let name = json!({ "en_us": { "name": "Żółw \"A\" 测试" } });
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({ "source": "oxivr", "applications": [
                {
                    "app_key": "oxivr.game.a", "launch_type": "binary",
                    "binary_path_windows": r"C:\OxiVR\oxivr-launch.exe",
                    "arguments": "--game oxivr.game.a", "strings": name,
                    "image_path": r"C:\Assets\wide.png",
                },
                {
                    "app_key": "oxivr.added.b", "launch_type": "binary",
                    "binary_path_windows": r"C:\OxiVR\oxivr-launch.exe",
                    "arguments": "--game oxivr.added.b", "strings": name,
                    "image_path_capsule": r"C:\Assets\square.jpg",
                },
                {
                    "app_key": "oxivr.sync", "launch_type": "binary",
                    "binary_path_windows": r"C:\OxiVR\oxivr.exe", "arguments": "--sync",
                    "is_dashboard_overlay": true, "is_internal": true,
                    "strings": { "en_us": { "name": "OxiVR" } },
                },
            ]})
        );
    }
}
