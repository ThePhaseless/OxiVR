//! Rules about names that Windows gives us as raw UTF-16, and the names, the time limit and the
//! folder rule that our programs and the DLL share.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The longest time that any wait for a program may take. The original runtime has the same limit.
pub const STALL_LIMIT: Duration = Duration::from_secs(30);

/// Is this the library that games load as the LibOVR runtime?
/// Only the file name counts, with or without `.dll`.
pub fn is_libovr(path: &[u16]) -> bool {
    let is_separator = |&c: &u16| c == u16::from(b'\\') || c == u16::from(b'/');
    let name = path.rsplit(is_separator).next().unwrap_or_default();
    let name = String::from_utf16_lossy(name);
    name.eq_ignore_ascii_case("LibOVRRT64_1.dll") || name.eq_ignore_ascii_case("LibOVRRT64_1")
}

/// The event by which OxiVR in the process with this id tells whoever put it there that its hooks
/// are ready.
pub fn ready_event(id: u32) -> String {
    format!(r"Local\OxiVR-ready-{id}")
}

/// The variable with the name of the game's job. The launcher sets it for the game.
pub const GAME_JOB: &str = "OXIVR_GAME";

/// The variable with the folder of the game. The launcher always sets it together with `GAME_JOB`.
pub const GAME_FOLDER: &str = "OXIVR_GAME_FOLDER";

/// The job of a running game. The name comes from the exe file, so every path to it gives the same.
pub fn game_job(volume: u32, file: u64) -> String {
    format!(r"Local\OxiVR-game-{volume:08x}-{file:016x}")
}

/// The event by which OxiVR tells the launcher that a program of the game runs without it.
pub fn blocked_event(job: &str) -> String {
    format!("{job}-blocked")
}

/// What a start has reached. The launcher sets the first one, OxiVR in the game the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Started,
    /// The game has asked for LibOVR and got OxiVR.
    Library,
    /// The OpenXR session exists.
    Session,
    /// The first picture has gone to the headset.
    Picture,
}

impl Stage {
    pub const ALL: [Self; 4] = [Self::Started, Self::Library, Self::Session, Self::Picture];
}

/// The event that is set once the game in this job has reached this stage.
pub fn stage_event(job: &str, stage: Stage) -> String {
    let stage = match stage {
        Stage::Started => "started",
        Stage::Library => "library",
        Stage::Session => "session",
        Stage::Picture => "picture",
    };
    format!("{job}-{stage}")
}

/// The variable with the library of the OpenXR runtime that the game uses. The launcher sets it
/// when it knows the library.
pub const RUNTIME_LIBRARY: &str = "OXIVR_RUNTIME_LIBRARY";

/// The variable that switches the debug mode of the library on (`1`). The launcher sets it for the
/// game or removes it.
pub const DEBUG: &str = "OXIVR_DEBUG";

/// Does this program belong to the game in this folder? Two spellings of one path are equal.
pub fn in_folder(exe: &Path, folder: &Path) -> bool {
    resolve(exe).starts_with(resolve(folder))
}

/// Are these one file? Two spellings of one path are equal.
pub fn same_file(a: &Path, b: &Path) -> bool {
    resolve(a) == resolve(b)
}

/// Windows cannot resolve paths on a volume without a drive letter; those count as written.
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Is this the event by which the `ovr_Detect` inside a game looks for a headset?
/// The names of Windows' objects are case-sensitive.
pub fn is_hmd_event(name: &[u16]) -> bool {
    name.iter().copied().eq("OculusHMDConnected".encode_utf16())
}

/// Skips the first argument of a raw command line and the blanks behind it.
/// Everything after that is returned as it was typed.
///
/// Windows has a simple rule for the program name: a quote only switches
/// quoting on or off, and a backslash is an ordinary character.
pub fn after_first_argument(raw: &[u16]) -> &[u16] {
    let is_blank = |c: u16| c == u16::from(b' ') || c == u16::from(b'\t');
    let mut quoted = false;
    let end = raw.iter().position(|&c| {
        quoted ^= c == u16::from(b'"');
        !quoted && is_blank(c)
    });
    let rest = &raw[end.unwrap_or(raw.len())..];
    let start = rest.iter().position(|&c| !is_blank(c));
    &rest[start.unwrap_or(rest.len())..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn libovr_names() {
        for name in [
            "LibOVRRT64_1.dll",
            "LibOVRRT64_1",
            "libovrrt64_1.DLL",
            r"C:\Program Files\Oculus\LibOVRRT64_1.dll",
            r"C:\żółć 测试/LibOVRRT64_1.dll",
        ] {
            assert!(is_libovr(&wide(name)), "{name}");
        }
    }

    #[test]
    fn other_names() {
        for name in [
            "",
            "L",
            "LibOVRRT64_",
            "LibOVRRT64_1.dl",
            "LibOVRRT64_1.dll.bak",
            "LibOVRRT64_10.dll",
            "LibOVRRT32_1.dll",
            "LibOVRRTImpl64_1.dll",
            "xLibOVRRT64_1.dll",
            r"C:\LibOVRRT64_1.dll\",
            r"C:\LibOVRRT64_1.dll\other.dll",
            "ŁibOVRRT64_1.dll",
        ] {
            assert!(!is_libovr(&wide(name)), "{name}");
        }
        // Not valid UTF-16.
        assert!(!is_libovr(&[0xD800]));
    }

    #[test]
    fn event_names() {
        assert_eq!(ready_event(4_294_967_295), r"Local\OxiVR-ready-4294967295");

        assert!(is_hmd_event(&wide("OculusHMDConnected")));
        for name in [
            "",
            "oculushmdconnected",
            r"Global\OculusHMDConnected",
            "OculusHMDConnected2",
            "OculusHMDConnecte",
        ] {
            assert!(!is_hmd_event(&wide(name)), "{name}");
        }
    }

    #[test]
    fn names_of_a_running_game() {
        let job = game_job(0x1a2b, 0x0003_0000_0000_4c5d);
        assert_eq!(job, r"Local\OxiVR-game-00001a2b-0003000000004c5d");
        assert_eq!(
            blocked_event(&job),
            r"Local\OxiVR-game-00001a2b-0003000000004c5d-blocked"
        );
        assert_eq!(
            game_job(u32::MAX, u64::MAX),
            r"Local\OxiVR-game-ffffffff-ffffffffffffffff"
        );
        assert_eq!(
            Stage::ALL.map(|stage| stage_event("job", stage)),
            ["job-started", "job-library", "job-session", "job-picture"]
        );
    }

    #[test]
    fn programs_of_a_folder() {
        let root = std::env::temp_dir().join(format!("oxivr-in-folder-{}", std::process::id()));
        let game = root.join("Game");
        let bin = game.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(root.join("Game 2")).unwrap();
        for exe in ["Game/a.exe", "Game/bin/b.exe", "Game 2/a.exe", "c.exe"] {
            fs::write(root.join(exe), "").unwrap();
        }

        assert!(in_folder(&game.join("a.exe"), &game));
        assert!(in_folder(&bin.join("b.exe"), &game));
        assert!(in_folder(&bin.join("../a.exe"), &game));
        assert!(!in_folder(&game.join("a.exe"), &bin));
        assert!(!in_folder(&bin.join("../a.exe"), &bin));
        assert!(!in_folder(&root.join("Game 2/a.exe"), &game));
        assert!(!in_folder(&root.join("c.exe"), &game));
        assert!(same_file(&bin.join("../a.exe"), &game.join("a.exe")));
        assert!(!same_file(&game.join("a.exe"), &root.join("Game 2/a.exe")));
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&game, &link).unwrap();
            assert!(in_folder(&link.join("a.exe"), &game));
            assert!(in_folder(&game.join("a.exe"), &link));
            assert!(!in_folder(&root.join("Game 2/a.exe"), &link));
            assert!(same_file(&link.join("a.exe"), &game.join("a.exe")));
        }
        // Paths that cannot be resolved count as they are written.
        let gone = root.join("gone");
        assert!(in_folder(&gone.join("a.exe"), &gone));
        assert!(!in_folder(&root.join("gone 2/a.exe"), &gone));
        assert!(same_file(&gone.join("a.exe"), &gone.join("a.exe")));
        assert!(!same_file(&gone.join("a.exe"), &gone.join("b.exe")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rest_of_command_line() {
        for (raw, rest) in [
            ("", ""),
            ("a.exe", ""),
            ("a.exe  ", ""),
            ("a.exe b c", "b c"),
            ("a.exe \t b  c ", "b  c "),
            (r#""C:\my dir\a.exe" "g h.exe" -x"#, r#""g h.exe" -x"#),
            (r#"C:\"my dir"\a.exe b"#, "b"),
            (r#""C:\dir\" b"#, "b"),
            (r#""never closed b"#, ""),
            (
                r#"g.exe "say \"hi\"" "C:\dir with space\\""#,
                r#""say \"hi\"" "C:\dir with space\\""#,
            ),
        ] {
            assert_eq!(after_first_argument(&wide(raw)), wide(rest), "{raw}");
        }
    }

    #[test]
    fn long_command_line_is_kept() {
        let rest = "x".repeat(30_000);
        assert_eq!(
            after_first_argument(&wide(&format!("a.exe {rest}"))),
            wide(&rest)
        );
    }
}
