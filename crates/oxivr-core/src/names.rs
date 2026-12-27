//! Rules about names that Windows gives us as raw UTF-16, and the event name and time limit
//! that the DLL and the injection share.

use std::time::Duration;

/// The longest time that any wait may take. The original runtime has the same limit.
pub const STALL_LIMIT: Duration = Duration::from_secs(30);

/// Is this the library that games load as the LibOVR runtime?
/// Only the file name counts, with or without `.dll`.
pub fn is_libovr(path: &[u16]) -> bool {
    let is_separator = |&c: &u16| c == u16::from(b'\\') || c == u16::from(b'/');
    let name = path.rsplit(is_separator).next().unwrap_or_default();
    let name = String::from_utf16_lossy(name);
    name.eq_ignore_ascii_case("LibOVRRT64_1.dll") || name.eq_ignore_ascii_case("LibOVRRT64_1")
}

/// The event that exists as long as OxiVR is in the process with this id.
pub fn ready_event(id: u32) -> String {
    format!(r"Local\OxiVR-ready-{id}")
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
