//! The measuring mode: writes down how a library answers the suite `core`, so that two libraries can
//! be compared. Every group runs in a process of its own, because Meta's library may end one.
//!
//! The file has a verdict for each check, which one can compare line by line, and then the values
//! that the library gave. A check's expected value is the rule of the original.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::options::Options;
use crate::report::Report;

/// A process that runs longer is ended.
const LIMIT: Duration = Duration::from_secs(120);
/// Its answers name sound devices of this PC, so nothing of them goes into the file.
const PRIVATE: &str = "audio";

/// `groups` are the groups of the suite `core`. Exit code: 0 every group ran to its end, 1 one did
/// not, 2 the files could not be written.
pub fn run(options: &Options, file: &Path, groups: &[&'static str], arguments: &[String]) -> i32 {
    // The processes inherit this. Without it a crash may open a window that waits for a person.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::{SEM_NOGPFAULTERRORBOX, SetErrorMode};
        SetErrorMode(SEM_NOGPFAULTERRORBOX);
    }
    let mut report = Report::new(arguments, options.minor);
    report.set("graphics", options.graphics.name().into());
    let written = std::env::current_exe()
        .map_err(|e| format!("my own path: {e}"))
        .and_then(|program| measure(&program, options, file, groups, LIMIT, &mut report))
        .and_then(|()| match &options.report {
            Some(path) => report
                .write(Some(path))
                .map_err(|e| format!("cannot write the report: {e}")),
            None => Ok(()),
        });
    match written {
        Err(text) => {
            eprintln!("oxivr-testgame: {text}");
            2
        }
        Ok(()) if report.failures == 0 => 0,
        Ok(()) => 1,
    }
}

fn measure(
    program: &Path,
    options: &Options,
    file: &Path,
    groups: &[&'static str],
    limit: Duration,
    report: &mut Report,
) -> Result<(), String> {
    let mut version = None;
    let (mut verdicts, mut values) = (Vec::new(), Vec::new());
    for (number, &group) in groups.iter().enumerate() {
        let [log, answer] = ["log", "json"].map(|kind| {
            let mut name = file.as_os_str().to_owned();
            name.push(format!(".{number}.{kind}"));
            PathBuf::from(name)
        });
        // One from an earlier run must not pass for the answer of this group.
        let _ = fs::remove_file(&answer);
        let mut command = Command::new(program);
        command
            .args(["--auto", "--suite", "core", "--gentle", "--group", group])
            .args(["--minor", &options.minor.to_string()])
            .args(["--graphics", options.graphics.name()])
            .arg("--report")
            .arg(&answer);
        if options.check_signature {
            command.arg("--check-signature");
        }
        if let Some(library) = &options.library {
            command.arg("--library").arg(library);
        }
        let ended = finish(command, &log, limit);
        let stderr = fs::read(&log).unwrap_or_default();
        let body = fs::read(&answer).unwrap_or_default();
        let _ = fs::remove_file(&log);
        let _ = fs::remove_file(&answer);
        let code = ended?;

        let stderr = String::from_utf8_lossy(&stderr);
        let (more_verdicts, more_values) = answers(group, &stderr);
        verdicts.extend(more_verdicts);
        values.extend(more_values);
        // `Null` when the process did not come so far; every question to it gives `Null` too.
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        if let Some(text) = body["library"]["version"].as_str() {
            version.get_or_insert_with(|| text.to_owned());
        }
        values.extend(samples(group, &body["samples"]));

        let end = match code {
            Some(code) => format!("ended with exit code {code:#x}"),
            None => format!("did not end within {} s", limit.as_secs()),
        };
        // 1 stands for failed checks. Without a library it is 2.
        let ok = matches!(code, Some(0 | 1)) && body.is_object();
        report.group = group;
        report.check("ran to its end", ok, "exit code 0x0 or 0x1", &end);
        if !ok {
            verdicts.push(format!("{group}: | {end}"));
            eprintln!("{}", stderr.lines().last().unwrap_or_default());
        }
    }

    report.set(
        "library",
        serde_json::json!({ "path": null, "version": version }),
    );
    let version = version.as_deref().unwrap_or("unknown");
    let (minor, graphics) = (options.minor, options.graphics.name());
    let mut lines = vec![
        format!("# library {version}, minor {minor}, {graphics}"),
        "# verdicts, compare line by line".into(),
    ];
    lines.extend(verdicts);
    lines.push("# values, not to be compared line by line".into());
    lines.extend(values);
    fs::write(file, lines.join("\n") + "\n").map_err(|e| format!("{}: {e}", file.display()))
}

/// Runs the program with its stderr in the file `log`. Gives the exit code, or `None` when the
/// program was ended after the time limit.
fn finish(mut command: Command, log: &Path, limit: Duration) -> Result<Option<u32>, String> {
    let file = File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let mut child = command
        .stdin(Stdio::null())
        .stderr(file)
        .spawn()
        .map_err(|e| format!("cannot start myself: {e}"))?;
    let error = |e| format!("waiting for myself: {e}");
    let begin = Instant::now();
    while begin.elapsed() < limit {
        if let Some(status) = child.try_wait().map_err(error)? {
            // Windows always has a code.
            return Ok(Some(status.code().unwrap_or(-1) as u32));
        }
        // The standard library has no wait with a time limit.
        std::thread::sleep(Duration::from_millis(20));
    }
    // An error means that it has just ended by itself.
    let _ = child.kill();
    child.wait().map_err(error)?;
    Ok(None)
}

/// The verdicts and the values in what the program wrote to stderr about a group; `Report` has the
/// form of these lines. All other lines are ignored.
fn answers(group: &str, stderr: &str) -> (Vec<String>, Vec<String>) {
    let (mut verdicts, mut values) = (Vec::new(), Vec::new());
    let prefix = format!("{group}: ");
    for line in stderr.split_inclusive('\n') {
        // Without its end the line was cut when the process ended.
        let Some((result, rest)) = line
            .strip_suffix('\n')
            .and_then(|line| line.split_once("  "))
        else {
            continue;
        };
        if !rest.starts_with(&prefix) {
            continue;
        }
        if result == "left_out" {
            verdicts.push(format!("{rest} | left out"));
            continue;
        }
        let Some((name, rest)) = rest.split_once("  expected ") else {
            continue;
        };
        let Some((expected, actual)) = rest.rsplit_once(", got ") else {
            continue;
        };
        let private = group == PRIVATE;
        let verdict = match result {
            "pass" => "ok".into(),
            "fail" if private => "not as expected".into(),
            "fail" => format!("expected {expected}, got {actual}"),
            "needs_human" => format!("needs a person: expected {expected}, got {actual}"),
            _ => continue,
        };
        verdicts.push(format!("{name} | {verdict}"));
        if !private {
            values.push(format!("{name} = {actual}"));
        }
    }
    (verdicts, values)
}

/// The samples of the group's report as further values.
fn samples(group: &str, samples: &Value) -> Vec<String> {
    let samples = samples.as_object().filter(|_| group != PRIVATE);
    samples
        .into_iter()
        .flatten()
        .map(|(key, value)| format!("{group}: {key} = {value}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn answers_of_a_group() {
        let stderr = "\
pass  library: loads with all functions  expected 0, got 0
pass  vulkan: NULL: first  expected (1, 2), got (1, 2)
a line of the driver
fail  vulkan: NULL: runs to its end  expected no error, got \"x  expected y\"
fail  vulkan: NULL: list  expected a, got b, got c
needs_human  vulkan: NULL: look  expected a picture, got none
other  vulkan: NULL: look  expected 1, got 2
left_out  vulkan: NULL: crash
pass  vulkan: NULL: no value
pass  vulkan: NULL: cut  expected 12, got 1";
        let (verdicts, values) = answers("vulkan: NULL", stderr);
        assert_eq!(
            verdicts,
            [
                "vulkan: NULL: first | ok",
                "vulkan: NULL: runs to its end | expected no error, got \"x  expected y\"",
                "vulkan: NULL: list | expected a, got b, got c",
                "vulkan: NULL: look | needs a person: expected a picture, got none",
                "vulkan: NULL: crash | left out",
            ]
        );
        assert_eq!(
            values,
            [
                "vulkan: NULL: first = (1, 2)",
                "vulkan: NULL: runs to its end = \"x  expected y\"",
                "vulkan: NULL: list = c",
                "vulkan: NULL: look = none",
            ]
        );
    }

    #[test]
    fn samples_of_a_group() {
        let body = json!({ "start": { "first_texture": 0.5 }, "sensors": [1, 2] });
        let mut lines = samples("status", &body);
        lines.sort();
        assert_eq!(
            lines,
            [
                "status: sensors = [1,2]",
                "status: start = {\"first_texture\":0.5}"
            ]
        );
        assert!(samples("status", &Value::Null).is_empty());
    }

    #[test]
    fn sound_devices_stay_private() {
        let stderr = "pass  audio: text  expected x, got \"Speaker\"\n\
                      fail  audio: GUID  expected \"Speaker\", got 0\n";
        let (verdicts, values) = answers("audio", stderr);
        assert_eq!(
            verdicts,
            ["audio: text | ok", "audio: GUID | not as expected"]
        );
        assert!(values.is_empty());
        assert!(samples("audio", &json!({ "audio": "Speaker" })).is_empty());
    }

    /// A shell script stands for this program.
    #[cfg(unix)]
    #[test]
    fn a_whole_measurement() {
        use std::os::unix::fs::PermissionsExt;

        const SCRIPT: &str = r##"#!/bin/sh
all="$*"
while [ $# -gt 1 ]; do
    case "$1" in
        --group) group=$2 ;;
        --report) report=$2 ;;
    esac
    shift
done
echo "pass  $group: arguments  expected some, got ${all%% --report*}" >&2
case "$group" in
    "ends badly") exit 7 ;;
    "never ends") exec sleep 60 ;;
esac
echo '{"library": {"version": "1.2.3"}, "samples": {"key": [1]}}' > "$report"
exit 1
"##;
        let folder = std::env::temp_dir().join(format!("oxivr-measure-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let program = folder.join("program");
        fs::write(&program, SCRIPT).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let file = folder.join("a b.txt");
        let line = ["--measure", "a b.txt", "--minor", "16"].map(str::to_owned);
        let options = crate::options::parse(&line).unwrap();
        let mut report = Report::new(&line, 16);
        let groups = ["good", "ends badly", "never ends"];
        let limit = Duration::from_secs(2);
        let result = measure(&program, &options, &file, &groups, limit, &mut report);

        let text = fs::read_to_string(&file).unwrap();
        let left = fs::read_dir(&folder).unwrap().count();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(result, Ok(()));
        assert_eq!(left, 2, "only the program and the result stay");
        assert_eq!(report.failures, 2);
        let arguments = |group| {
            format!("--auto --suite core --gentle --group {group} --minor 16 --graphics d3d11")
        };
        let expected = [
            "# library 1.2.3, minor 16, d3d11".into(),
            "# verdicts, compare line by line".into(),
            "good: arguments | ok".into(),
            "ends badly: arguments | ok".into(),
            "ends badly: | ended with exit code 0x7".into(),
            "never ends: arguments | ok".into(),
            "never ends: | did not end within 2 s".into(),
            "# values, not to be compared line by line".into(),
            format!("good: arguments = {}", arguments("good")),
            "good: key = [1]".into(),
            format!("ends badly: arguments = {}", arguments("ends badly")),
            format!("never ends: arguments = {}", arguments("never ends")),
        ];
        assert_eq!(text.lines().collect::<Vec<_>>(), expected);
    }
}
