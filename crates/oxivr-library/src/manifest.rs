//! Meta's manifest of one installed package. Every logged-in user can write these files, so
//! nothing in them is trusted.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// `canonicalName`, also the name of the game's folder.
    pub name: String,
    /// The parts of the path from the game's folder to its exe.
    pub launch: Vec<String>,
    pub parameters: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Not JSON. Meta's app may be writing the file, so the next try can work.
    Unreadable(String),
    /// Readable, but with content that we do not accept.
    Refused(String),
}

/// `Ok(None)` means that this package is not a game.
pub fn parse(file_stem: &str, bytes: &[u8]) -> Result<Option<Manifest>, Fault> {
    let json = json(bytes).map_err(Fault::Unreadable)?;
    let text = |name| field(&json, name).and_then(Value::as_str);
    let is_true = |name| field(&json, name) == Some(&Value::Bool(true));

    let launch_file = text("launchFile").unwrap_or_default();
    if text("packageType") != Some("APP")
        || is_true("isCore")
        || is_true("thirdParty")
        || launch_file.is_empty()
    {
        return Ok(None);
    }

    let name = text("canonicalName").unwrap_or_default();
    if !is_plain(name) || name.to_lowercase() != file_stem.to_lowercase() {
        return Err(Fault::Refused(format!(
            "canonicalName {name:?} does not fit the file name"
        )));
    }
    let launch: Vec<String> = launch_file.split(['/', '\\']).map(str::to_owned).collect();
    if !launch.iter().all(|part| is_plain(part)) {
        return Err(Fault::Refused(format!(
            "launchFile {launch_file:?} is not a plain path inside the game's folder"
        )));
    }
    let parameters = match text("launchParameters") {
        None | Some("None") => "",
        Some(parameters) => parameters,
    };
    Ok(Some(Manifest {
        name: name.to_owned(),
        launch,
        parameters: parameters.to_owned(),
    }))
}

/// Reads JSON with or without a UTF-8 byte order mark.
pub(crate) fn json(bytes: &[u8]) -> Result<Value, String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

fn field<'a>(json: &'a Value, name: &str) -> Option<&'a Value> {
    let mut fields = json.as_object()?.iter();
    fields
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

/// Is this one name that Windows takes literally? `.` and `..` end with a dot, and a colon starts a
/// drive or a stream.
fn is_plain(part: &str) -> bool {
    !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(['/', '\\', ':'])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(json: &Value) -> Result<Option<Manifest>, Fault> {
        parse("some-game", json.to_string().as_bytes())
    }

    fn game() -> Value {
        json!({
            "packageType": "APP", "canonicalName": "some-game", "launchFile": "Game.exe",
            "launchParameters": null, "isCore": false, "thirdParty": false,
        })
    }

    fn with(name: &str, value: Value) -> Value {
        let mut json = game();
        json[name] = value;
        json
    }

    #[test]
    fn a_game() {
        let expected = Manifest {
            name: "some-game".to_owned(),
            launch: vec!["Game.exe".to_owned()],
            parameters: String::new(),
        };
        assert_eq!(read(&game()), Ok(Some(expected.clone())));

        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend(game().to_string().bytes());
        assert_eq!(parse("Some-Game", &bytes), Ok(Some(expected.clone())));

        let other_case =
            r#"{"PackageType":"APP","CANONICALNAME":"some-game","launchfile":"Game.exe"}"#;
        assert_eq!(
            parse("some-game", other_case.as_bytes()),
            Ok(Some(expected.clone()))
        );

        let files: serde_json::Map<_, _> = (0..5000)
            .map(|i| (format!(r"data\{i}.bin"), json!("0123456789abcdef")))
            .collect();
        assert_eq!(read(&with("files", files.into())), Ok(Some(expected)));
    }

    #[test]
    fn launch_file() {
        for file in [
            r"bin\x64\ż 测试.exe",
            "bin/x64/ż 测试.exe",
            r"bin/x64\ż 测试.exe",
        ] {
            let manifest = read(&with("launchFile", json!(file))).unwrap().unwrap();
            assert_eq!(manifest.launch, ["bin", "x64", "ż 测试.exe"], "{file}");
        }
        for file in [
            r"..\x.exe",
            r"a\..\..\x.exe",
            "./x.exe",
            r"\x.exe",
            "/x.exe",
            r"\\server\share\x.exe",
            r"C:\x.exe",
            "C:x.exe",
            "x.exe:stream",
            r"a\\x.exe",
            r"a\",
            "x.exe.",
            "x.exe ",
            r"a \x.exe",
            r"... \x.exe",
        ] {
            let result = read(&with("launchFile", json!(file)));
            assert!(
                matches!(result, Err(Fault::Refused(_))),
                "{file}: {result:?}"
            );
        }
    }

    #[test]
    fn parameters_stay_as_they_are() {
        for text in [r#" -a "b c"  \" "#, "-x", "none", " "] {
            let manifest = read(&with("launchParameters", json!(text)));
            assert_eq!(manifest.unwrap().unwrap().parameters, text);
        }
        for value in [
            json!(null),
            json!("None"),
            json!(""),
            json!(3),
            json!(["-a"]),
        ] {
            let manifest = read(&with("launchParameters", value));
            assert_eq!(manifest.unwrap().unwrap().parameters, "");
        }
    }

    #[test]
    fn not_a_game() {
        for (name, value) in [
            ("packageType", json!("DLC")),
            ("packageType", json!(null)),
            ("packageType", json!(1)),
            ("isCore", json!(true)),
            ("thirdParty", json!(true)),
            ("launchFile", json!("")),
            ("launchFile", json!(null)),
            ("launchFile", json!({})),
        ] {
            assert_eq!(
                read(&with(name, value.clone())),
                Ok(None),
                "{name}: {value}"
            );
        }
        for json in [json!({}), json!([]), json!(null), json!("APP")] {
            assert_eq!(read(&json), Ok(None), "{json}");
        }
        // Null, missing and a wrong type mean the same.
        for name in ["isCore", "thirdParty"] {
            for value in [json!(null), json!("true"), json!(1)] {
                assert!(read(&with(name, value)).unwrap().is_some());
            }
        }
    }

    #[test]
    fn wrong_name() {
        for value in [json!("other"), json!(null), json!(7), json!("")] {
            let result = read(&with("canonicalName", value));
            assert!(matches!(result, Err(Fault::Refused(_))), "{result:?}");
        }
        for name in ["..", "a/b", r"a\b", "a:b", "a.", "a "] {
            let json = with("canonicalName", json!(name)).to_string();
            let result = parse(name, json.as_bytes());
            assert!(matches!(result, Err(Fault::Refused(_))), "{name}");
        }
    }

    #[test]
    fn broken_json() {
        let whole = game().to_string();
        for bytes in [
            &b""[..],
            &whole.as_bytes()[..40],
            b"{\"a\":\"\xFF\"}",
            b"\0\0\0",
        ] {
            let result = parse("some-game", bytes);
            assert!(matches!(result, Err(Fault::Unreadable(_))), "{result:?}");
        }
    }
}
