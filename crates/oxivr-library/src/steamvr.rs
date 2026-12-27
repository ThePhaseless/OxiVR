//! The two files that SteamVR and OxiVR share: where SteamVR is, and our entries for its library.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::games::Game;

/// The entry by which SteamVR runs our `--sync` at each start.
pub const SYNC_KEY: &str = "oxivr.sync";

/// SteamVR's folder, from the text of `openvrpaths.vrpath`.
pub fn runtime_folder(vrpath: &str) -> Option<PathBuf> {
    let json = crate::manifest::json(vrpath.as_bytes()).ok()?;
    let mut folders = json.get("runtime")?.as_array()?.iter();
    folders.find_map(Value::as_str).map(PathBuf::from)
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
            assert_eq!(runtime_folder(text), folder.map(PathBuf::from), "{text}");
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
