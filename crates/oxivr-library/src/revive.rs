//! What Revive and Revived leave on a computer, read from its texts. Nothing here changes anything.

use std::path::PathBuf;

use serde_json::Value;

/// A game that the player had added to the old program.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: Option<String>,
    pub path: String,
}

/// What the old program has left and what the move changes. All of it is proven to come from it.
/// Empty when there is nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Old {
    /// "Revive" or "Revived".
    pub name: String,
    pub games: Vec<Found>,
    /// The names of the exe files that `hook.cmd` has entered.
    pub hooks: Vec<String>,
    /// The paths as SteamVR's list has them.
    pub manifests: Vec<String>,
    pub uninstaller: Option<PathBuf>,
}

impl Old {
    /// Whether there is something to move, not only a program to uninstall.
    pub fn has_changes(&self) -> bool {
        !(self.games.is_empty() && self.hooks.is_empty() && self.manifests.is_empty())
    }
}

/// Whether this path or file name is the program that starts a game with the old program.
pub fn is_injector(program: &str) -> bool {
    let name = file_name(program);
    ["ReviveInjector.exe", "ReviveInjector_x64.exe"]
        .iter()
        .any(|injector| name.eq_ignore_ascii_case(injector))
}

/// Whether the `Debugger` value of an exe comes from `hook.cmd`.
pub fn is_hook(debugger: &str) -> bool {
    program(debugger).is_some_and(|program| is_absolute(program) && is_injector(program))
}

/// Whether the entry of this exe can be named in a command: `cmd` would read some characters as its
/// own, and a name that is empty or has a `\` would mean another key.
pub fn is_removable(exe: &str) -> bool {
    !exe.is_empty() && !exe.contains(|c: char| matches!(c, '"' | '%' | '\\') || c.is_control())
}

/// The game of a link to the injector. `link` is the name of the link without `.lnk`.
pub fn game_of(link: &str, arguments: &str) -> Option<Found> {
    let mut rest = arguments.trim_start();
    while let Some((option, after)) = rest.split_once(char::is_whitespace) {
        rest = match option {
            "/openxr" | "/openvr" | "/proxy" | "/debug" => after,
            "/app" => after.trim_start().split_once(char::is_whitespace)?.1,
            // A game of a library, which OxiVR finds itself.
            "/library" | "/base" => return None,
            _ => break,
        }
        .trim_start();
    }
    let path = program(rest)?.replace('/', r"\");
    if !is_absolute(&path) {
        return None;
    }
    // The old program names a link after the exe, up to its first dot.
    let stem = file_name(&path).split('.').next().unwrap_or_default();
    let is_own_name = link.to_lowercase() != stem.to_lowercase();
    Some(Found {
        name: is_own_name.then(|| link.to_owned()),
        path,
    })
}

/// Whether a manifest of SteamVR with this file name and text comes from the old program. Its
/// installer writes an empty one too.
pub fn is_manifest(file: &str, text: &str) -> bool {
    let file = file.to_lowercase();
    let is_name = match file.strip_suffix(".vrmanifest") {
        Some("app" | "revive" | "support") => true,
        Some(name) => name.starts_with("support-"),
        None => false,
    };
    let is_text = || {
        let json = crate::manifest::json(text.as_bytes()).ok()?;
        let mut entries = json.get("applications")?.as_array()?.iter();
        Some(entries.all(|entry| {
            let key = entry.get("app_key").and_then(Value::as_str);
            key.is_some_and(|key| key.starts_with("revive."))
        }))
    };
    is_name && (text.trim().is_empty() || is_text() == Some(true))
}

/// The program of an `UninstallString`.
pub fn uninstaller(command: &str) -> Option<PathBuf> {
    program(command).map(PathBuf::from)
}

/// An entry of `hook.cmd` to remove.
#[derive(Clone, Debug, PartialEq)]
pub struct Hook {
    pub exe: String,
    /// The key of the exe holds nothing else, so it goes as a whole.
    pub is_whole_key: bool,
}

/// The arguments of `cmd.exe` that remove these entries. `system` is the folder with `reg.exe`.
/// `None` when no entry can be removed.
pub fn unhook_command(system: &str, hooks: &[Hook]) -> Option<String> {
    const OPTIONS: &str =
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
    // shortcut: `cmd` takes at most 8191 characters, so about 40 entries fit. Retry removes the rest.
    const LIMIT: usize = 8000;

    let mut commands = String::new();
    for hook in hooks.iter().filter(|hook| is_removable(&hook.exe)) {
        let separator = if commands.is_empty() { "" } else { " & " };
        let value = if hook.is_whole_key {
            ""
        } else {
            " /v Debugger"
        };
        let command = format!(
            r#"{separator}"{system}\reg.exe" delete "{OPTIONS}\{}"{value} /f /reg:64"#,
            hook.exe
        );
        if commands.len() + command.len() > LIMIT {
            break;
        }
        commands += &command;
    }
    (!commands.is_empty()).then(|| format!(r#"/d /v:off /c "{commands}""#))
}

/// The program of a command line: between the quotes, or up to the first `.exe` that ends a word.
fn program(command: &str) -> Option<&str> {
    let command = command.trim_start();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split_once('"').map(|(program, _)| program);
    }
    let lower = command.to_ascii_lowercase();
    lower
        .match_indices(".exe")
        .map(|(start, exe)| command.split_at(start + exe.len()))
        .find(|(_, rest)| rest.is_empty() || rest.starts_with(char::is_whitespace))
        .map(|(program, _)| program)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// `X:\…` or `\\server\…`. Another colon belongs to a second path, so the text is no path.
fn is_absolute(path: &str) -> bool {
    let rest = match path.as_bytes() {
        [b'\\', b'\\', first, ..] if *first != b'\\' => &path[2..],
        [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic() => &path[2..],
        _ => return false,
    };
    !rest.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_moved() {
        let mut old = Old {
            name: "Revive".to_owned(),
            uninstaller: Some("Uninstall.exe".into()),
            ..Old::default()
        };
        assert!(!old.has_changes());
        old.hooks.push("a.exe".to_owned());
        assert!(old.has_changes());
    }

    #[test]
    fn injectors() {
        for program in [
            "ReviveInjector.exe",
            r"C:\Revive\REVIVEINJECTOR.EXE",
            "C:/Revive/Revive/ReviveInjector_x64.exe",
        ] {
            assert!(is_injector(program), "{program}");
        }
        for program in [
            "",
            "ReviveInjector",
            r"C:\ReviveInjector.exe\a.exe",
            r"C:\MyReviveInjector.exe",
        ] {
            assert!(!is_injector(program), "{program}");
        }
    }

    #[test]
    fn hooks() {
        for debugger in [
            r"C:\Program Files\Revive\ReviveInjector.exe /openxr /debug",
            r"C:\a.exe.d\ReviveInjector.exe",
            r#""C:\Program Files\Revive\ReviveInjector.exe" /debug"#,
        ] {
            assert!(is_hook(debugger), "{debugger}");
        }
        for debugger in [
            "",
            "vsjitdebugger.exe",
            r"C:\tools\debugger.exe C:\Revive\ReviveInjector.exe",
            r#""C:\tools\debugger.exe" "C:\Revive\ReviveInjector.exe""#,
            r"debugger -x C:\Revive\ReviveInjector.exe",
            r"C:\tools\debugger -x C:\Revive\ReviveInjector.exe",
            r#""C:\Revive\ReviveInjector.exe"#,
        ] {
            assert!(!is_hook(debugger), "{debugger}");
        }
    }

    #[test]
    fn games_of_links() {
        for (link, arguments, name, path) in [
            ("game", r"C:\Gry\game.exe", None, r"C:\Gry\game.exe"),
            ("GAME", "C:/Gry/game.v2.exe", None, r"C:\Gry\game.v2.exe"),
            (
                "Moja gra",
                r#"/openxr /debug "D:/Gry ż/a b.exe" -x "c.exe""#,
                Some("Moja gra"),
                r"D:\Gry ż\a b.exe",
            ),
            (
                "a",
                r"  /app some.key  /openvr /proxy C:\My games\a.EXE.d\b.EXE -c C:\d.exe",
                Some("a"),
                r"C:\My games\a.EXE.d\b.EXE",
            ),
            ("b", r"//server/games/b.exe", None, r"\\server\games\b.exe"),
        ] {
            let found = Found {
                name: name.map(str::to_owned),
                path: path.to_owned(),
            };
            assert_eq!(game_of(link, arguments), Some(found), "{arguments}");
        }
        for arguments in [
            "",
            "/openxr",
            "/app",
            "/app key",
            "game.exe",
            r"Gry\game.exe",
            r"\Gry\game.exe",
            "C:game.exe",
            r#""C:\Gry\game.exe"#,
            r"/unknown C:\Gry\game.exe",
            r"/library 1 C:\Gry\game.exe",
            r#"/openxr /library id "Software\a\game.exe""#,
            r"/app key /base Software\a\game.exe",
        ] {
            assert_eq!(game_of("game", arguments), None, "{arguments}");
        }
    }

    #[test]
    fn manifests() {
        let own = r#"{"applications":[{"app_key":"revive.app.a"},{"app_key":"revive.b"}]}"#;
        for file in [
            "app.vrmanifest",
            "Revive.vrmanifest",
            "support.vrmanifest",
            "support-1.vrmanifest",
        ] {
            assert!(is_manifest(file, own), "{file}");
            assert!(is_manifest(file, ""), "{file}");
        }
        for file in [
            "",
            "app.json",
            "my.vrmanifest",
            "supports.vrmanifest",
            "oxivr.vrmanifest",
        ] {
            assert!(!is_manifest(file, own), "{file}");
            assert!(!is_manifest(file, ""), "{file}");
        }
        for text in [
            r#"{"applications":[{"app_key":"revive.a"},{"app_key":"steam.a"}]}"#,
            r#"{"applications":[{"app_key":"revive.a"},{}]}"#,
            r#"{"applications":[{"app_key":"revive.a"}"#,
            r#"{"applications":{}}"#,
            "{}",
        ] {
            assert!(!is_manifest("app.vrmanifest", text), "{text}");
        }
    }

    #[test]
    fn uninstallers() {
        for (command, program) in [
            (r"C:\My apps\Uninstall.exe", r"C:\My apps\Uninstall.exe"),
            (
                r#""C:\My apps\Uninstall.exe" /x"#,
                r"C:\My apps\Uninstall.exe",
            ),
        ] {
            assert_eq!(uninstaller(command), Some(program.into()));
        }
        assert_eq!(uninstaller(r"C:\My apps"), None);
    }

    fn hook(exe: &str, is_whole_key: bool) -> Hook {
        Hook {
            exe: exe.to_owned(),
            is_whole_key,
        }
    }

    #[test]
    fn command_that_removes_hooks() {
        let hooks = [
            hook("a b.exe", true),
            hook("%x%.exe", true),
            hook("ż&.exe", false),
        ];
        assert_eq!(
            unhook_command(r"C:\Windows\System32", &hooks).unwrap(),
            concat!(
                r#"/d /v:off /c ""C:\Windows\System32\reg.exe" delete "HKLM\SOFTWARE\Microsoft\"#,
                r#"Windows NT\CurrentVersion\Image File Execution Options\a b.exe" /f /reg:64 & "#,
                r#""C:\Windows\System32\reg.exe" delete "HKLM\SOFTWARE\Microsoft\"#,
                r#"Windows NT\CurrentVersion\Image File Execution Options\ż&.exe" /v Debugger /f "#,
                r#"/reg:64""#,
            )
        );
        assert_eq!(unhook_command("C:", &[]), None);
    }

    #[test]
    fn only_removable_names_get_into_the_command() {
        for (exe, expected) in [
            ("game.exe", true),
            ("Gra ż (1) & ^!.exe", true),
            ("", false),
            ("a%b.exe", false),
            ("a\".exe", false),
            ("a\nb.exe", false),
            (r"a\b.exe", false),
        ] {
            assert_eq!(is_removable(exe), expected, "{exe:?}");
            let command = unhook_command("C:", &[hook(exe, true)]);
            assert_eq!(command.is_some(), expected, "{exe:?}");
        }
    }

    #[test]
    fn a_long_command_is_cut_between_entries() {
        let hooks: Vec<Hook> = (0..100)
            .map(|i| hook(&format!("game-{i}.exe"), false))
            .collect();
        let command = unhook_command(r"C:\Windows\System32", &hooks).unwrap();
        assert!(command.len() < 8191);
        assert!(command.matches("reg.exe").count() >= 40);
        assert!(command.ends_with(r#" /v Debugger /f /reg:64""#));
    }
}
