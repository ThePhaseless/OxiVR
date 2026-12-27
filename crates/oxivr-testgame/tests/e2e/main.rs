//! End-to-end tests: the launcher, our DLL and the test game in real processes.
//!
//! `swap::` needs no OpenXR runtime. `xr::` runs on the simulator XRMimic, see `ci/XRMIMIC.md`.
//! Both need a folder that `ci/setup-windows.ps1` has prepared, so they are `#[ignore]`. The other
//! tests check the helpers and run everywhere.

// The parts without Windows calls are built on other systems for their unit tests.
#![cfg_attr(not(windows), allow(dead_code))]

mod control;
mod trace;

/// Judges what the game wrote and what the simulator reports. No Windows code.
mod judge {
    use std::f64::consts::FRAC_PI_4;

    use serde_json::Value;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Pose {
        /// x, y, z, w
        pub orientation: [f64; 4],
        pub position: [f64; 3],
    }

    pub const IDENTITY: Pose = Pose {
        orientation: [0.0, 0.0, 0.0, 1.0],
        position: [0.0; 3],
    };

    /// `N` numbers of a JSON list; not a number when one is missing, so no comparison succeeds.
    pub fn list<const N: usize>(value: &Value) -> [f64; N] {
        std::array::from_fn(|i| value[i].as_f64().unwrap_or(f64::NAN))
    }

    /// The report, the frame lines and the simulator all write poses in this form.
    pub fn pose(value: &Value) -> Pose {
        Pose {
            orientation: list(&value["orientation"]),
            position: list(&value["position"]),
        }
    }

    pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
    }

    /// The angle in degrees between two rotations.
    pub fn angle(a: [f64; 4], b: [f64; 4]) -> f64 {
        let [ax, ay, az, aw] = a;
        let [bx, by, bz, bw] = b;
        // inverse(a) * b; the arc tangent stays exact for small angles.
        let x = aw * bx - ax * bw - ay * bz + az * by;
        let y = aw * by + ax * bz - ay * bw - az * bx;
        let z = aw * bz - ax * by + ay * bx - az * bw;
        let w = aw * bw + ax * bx + ay * by + az * bz;
        let sine = (x * x + y * y + z * z).sqrt();
        2.0 * sine.atan2(w.abs()).to_degrees()
    }

    /// Within 1 mm and 0.1 degree.
    pub fn same_pose(a: Pose, b: Pose) -> bool {
        distance(a.position, b.position) <= 0.001 && angle(a.orientation, b.orientation) <= 0.1
    }

    /// Up, down, left and right tangent.
    pub fn tangents(fov: &Value) -> [f64; 4] {
        ["up", "down", "left", "right"].map(|side| fov[side].as_f64().unwrap_or(f64::NAN))
    }

    pub fn near(actual: &[f64], expected: &[f64], tolerance: f64) -> bool {
        actual.len() == expected.len()
            && actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (a - e).abs() <= tolerance)
    }

    /// The complete lines of the frame file; the game may be writing the last one.
    pub fn frame_lines(text: &str) -> Result<Vec<Value>, String> {
        let complete = text.rfind('\n').map_or("", |end| &text[..end]);
        complete
            .lines()
            .map(|line| serde_json::from_str(line).map_err(|e| format!("{e} in {line}")))
            .collect()
    }

    /// Judges the lines after line number `start`; the first of them is compared with that line.
    /// The motion is 1 m/s ahead, then 1.5708 rad/s to the left, with the head pitched up by 30
    /// degrees. The pitch separates the two frames of LibOVR: linear velocity lies along the axes
    /// of the tracking origin, angular velocity along the axes of the head.
    pub fn velocities(lines: &[Value], start: usize) -> Result<(), String> {
        const LINEAR: [f64; 3] = [0.0, 0.0, -1.0];
        // pi/2 times the cosine and the negative sine of 30 degrees.
        const ANGULAR: [f64; 3] = [0.0, 1.3603, -FRAC_PI_4];
        let (mut moved, mut turned) = (0, 0);
        for pair in lines[start.saturating_sub(1)..].windows(2) {
            let head = &pair[1]["head"];
            let (before, now) = (pose(&pair[0]["head"]["pose"]), pose(&head["pose"]));
            let check = |key: &str, expected: [f64; 3], tolerance| {
                let actual: [f64; 3] = list(&head[key]);
                if near(&actual, &expected, tolerance) {
                    Ok(())
                } else {
                    let frame = &pair[1]["frame"];
                    Err(format!(
                        "frame {frame}: {key} is {actual:?}, not {expected:?}"
                    ))
                }
            };
            // One step is 11 mm or 1 degree, so the limits separate steps from rounding.
            if distance(before.position, now.position) > 0.001 {
                check("linear_velocity", LINEAR, 0.01)?;
                moved += 1;
            }
            if angle(before.orientation, now.orientation) > 0.1 {
                check("angular_velocity", ANGULAR, 0.02)?;
                turned += 1;
            }
        }
        if moved < 8 || turned < 8 {
            return Err(format!(
                "only {moved} moving and {turned} turning frames, at least 8 of each are needed"
            ));
        }
        Ok(())
    }

    /// A BMP file with 32 bits per pixel that holds both eyes side by side.
    struct Bmp<'a> {
        bytes: &'a [u8],
        /// Of one eye
        width: usize,
        height: usize,
        top_down: bool,
    }

    impl<'a> Bmp<'a> {
        fn read(bytes: &'a [u8]) -> Result<Self, String> {
            let number = |at: usize| {
                let number = bytes.get(at..at + 4).ok_or("the picture has no header")?;
                Ok::<_, String>(i32::from_le_bytes(number.try_into().unwrap()))
            };
            let (width, rows) = (number(18)? as usize / 2, number(22)?);
            let height = rows.unsigned_abs() as usize;
            if width == 0 || height == 0 || bytes.len() != 54 + width * 2 * height * 4 {
                return Err(format!(
                    "{} bytes are no picture of 2 x {width} x {height}",
                    bytes.len()
                ));
            }
            Ok(Self {
                bytes,
                width,
                height,
                // A negative number of rows means that the top row comes first.
                top_down: rows < 0,
            })
        }

        /// Red, green and blue; `x` and `y` count from the upper left corner of the eye.
        fn rgb(&self, eye: usize, x: usize, y: usize) -> [u8; 3] {
            let row = if self.top_down {
                y
            } else {
                self.height - 1 - y
            };
            let at = 54 + (row * self.width * 2 + eye * self.width + x) * 4;
            [2, 1, 0].map(|channel| self.bytes[at + channel])
        }
    }

    /// Compares a picture of both eyes with the sample `room` of the report, within 6 per channel.
    /// The error names every place with another colour.
    pub fn points(bmp: &[u8], sample: &Value) -> Result<(), String> {
        let bmp = Bmp::read(bmp)?;
        let points = sample.as_array().map_or(&[][..], Vec::as_slice);
        let mut wrong = Vec::new();
        for eye in 0..2 {
            if !points.iter().any(|point| point["eye"] == eye) {
                wrong.push(format!("no point for eye {eye}"));
            }
        }
        for point in points {
            let [x, y] = ["x", "y"].map(|key| point[key].as_f64().unwrap_or(f64::NAN));
            let eye = point["eye"].as_u64().filter(|&eye| eye < 2);
            let (Some(eye), true) = (eye, [x, y].iter().all(|v| (0.0..1.0).contains(v))) else {
                wrong.push(format!("not in the picture: {point}"));
                continue;
            };
            let pixel = |part: f64, size: usize| (part * size as f64) as usize;
            let actual = bmp.rgb(eye as usize, pixel(x, bmp.width), pixel(y, bmp.height));
            if !near(&actual.map(f64::from), &list::<3>(&point["rgb"]), 6.0) {
                wrong.push(format!("{actual:?} at {point}"));
            }
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(wrong.join("\n"))
        }
    }

    /// Checks the picture of the test game: the left eye is red, the right eye green, and each has
    /// a white square 0.3 to the right of and 0.2 above the view direction. `bmp` holds both eyes
    /// side by side, `fovs` the tangents that the game drew with.
    pub fn picture(bmp: &[u8], fovs: [[f64; 4]; 2]) -> Result<(), String> {
        let bmp = Bmp::read(bmp)?;
        let (width, height) = (bmp.width, bmp.height);
        for (eye, [up, down, left, right]) in fovs.into_iter().enumerate() {
            let bright = |x: usize, y: usize| bmp.rgb(eye, x, y).map(|c| c > 127);
            let colour = [[true, false, false], [false, true, false]][eye];
            let centre = bright(width / 2, height / 2);
            if centre != colour {
                return Err(format!(
                    "eye {eye}: red, green and blue in the centre are {centre:?}"
                ));
            }
            let (mut count, mut x_sum, mut y_sum) = (0, 0, 0);
            for y in 0..height {
                for x in (0..width).filter(|&x| bright(x, y) == [true; 3]) {
                    count += 1;
                    x_sum += x;
                    y_sum += y;
                }
            }
            if count == 0 {
                return Err(format!("eye {eye}: no white square"));
            }
            let middle = |sum: usize| sum as f64 / f64::from(count) + 0.5;
            let actual = [middle(x_sum), middle(y_sum)];
            let expected = [
                (left + 0.3) / (left + right) * width as f64,
                (up - 0.2) / (up + down) * height as f64,
            ];
            if !near(&actual, &expected, 3.0) {
                return Err(format!(
                    "eye {eye}: the white square is at {actual:?}, not {expected:?}"
                ));
            }
        }
        Ok(())
    }

    /// The times in which `IsVisible` was 0 and then came back.
    pub fn hidden_times(report: &Value) -> Vec<[f64; 2]> {
        let changes = report["samples"]["visible_changes"].as_array();
        changes
            .map_or(&[][..], Vec::as_slice)
            .windows(2)
            .filter(|pair| pair[0]["visible"] == 0 && pair[1]["visible"] == 1)
            .map(|pair| [0, 1].map(|i| pair[i]["time"].as_f64().unwrap_or(f64::NAN)))
            .collect()
    }

    /// Frames per second of the game in this time.
    pub fn frame_rate(report: &Value, [from, to]: [f64; 2]) -> f64 {
        let times = report["samples"]["frame_times"].as_array();
        let inside = times.into_iter().flatten().filter_map(Value::as_f64);
        inside.filter(|time| (from..to).contains(time)).count() as f64 / (to - from)
    }

    #[cfg(test)]
    mod tests {
        use serde_json::json;

        use super::*;

        const STILL: [f64; 3] = [0.0; 3];
        const WALK: [f64; 3] = [0.0, 0.0, -1.0];
        const TURN: [f64; 3] = [0.0, 1.3603, -FRAC_PI_4];

        /// Yaw about the vertical axis, then pitch about the head's own X axis.
        fn rotation(yaw: f64, pitch: f64) -> [f64; 4] {
            let ((sy, cy), (sp, cp)) = ((yaw / 2.0).sin_cos(), (pitch / 2.0).sin_cos());
            [cy * sp, sy * cp, -sy * sp, cy * cp]
        }

        fn line(z: f64, yaw: f64, pitch: f64, linear: [f64; 3], angular: [f64; 3]) -> Value {
            json!({ "frame": 1, "head": {
                "pose": { "orientation": rotation(yaw, pitch), "position": [0.0, 1.6, z] },
                "linear_velocity": linear,
                "angular_velocity": angular,
            }})
        }

        /// The jump to the start pose, still lines, the walk and the turn. The number is that of
        /// the last line before the motion.
        fn run(steps: usize, turn: [f64; 3]) -> (Vec<Value>, usize) {
            let pitch = 30_f64.to_radians();
            let mut lines = vec![
                line(-0.3, 0.5, 0.2, STILL, STILL),
                line(0.0, 0.0, pitch, [0.0, 9.0, 27.0], [20.0, -45.0, 0.0]),
                line(0.0, 0.0, pitch, STILL, STILL),
                line(0.0, 0.0, pitch, STILL, STILL),
            ];
            let start = lines.len() - 1;
            let mut z = 0.0;
            for _ in 0..steps {
                z -= 1.0 / 90.0;
                lines.push(line(z, 0.0, pitch, WALK, STILL));
            }
            lines.push(line(z, 0.0, pitch, STILL, STILL));
            for i in 1..=steps {
                let yaw = (i as f64).to_radians();
                lines.push(line(z, yaw, pitch, STILL, turn));
            }
            lines.push(line(z, (steps as f64).to_radians(), pitch, STILL, STILL));
            (lines, start)
        }

        #[test]
        fn velocities_of_a_good_run() {
            let (lines, start) = run(10, TURN);
            assert_eq!(velocities(&lines, start), Ok(()));
            assert_eq!(velocities(&lines, start - 1), Ok(()));
        }

        #[test]
        fn wrong_velocities_are_found() {
            let (lines, _) = run(10, TURN);
            // The jump before the start has a large and correct velocity.
            assert!(velocities(&lines, 1).unwrap_err().contains("linear"));

            let (lines, start) = run(10, [0.0, 2.0 * FRAC_PI_4, 0.0]);
            assert!(velocities(&lines, start).unwrap_err().contains("angular"));

            let (lines, start) = run(7, TURN);
            assert!(velocities(&lines, start).unwrap_err().contains("only 7"));

            let (mut lines, start) = run(10, TURN);
            lines[start + 3]["head"]["linear_velocity"] = json!(null);
            assert!(velocities(&lines, start).is_err());
        }

        #[test]
        fn pose_comparison() {
            let turned = Pose {
                orientation: rotation(0.1_f64.to_radians() * 1.1, 0.0),
                position: STILL,
            };
            assert!((angle(IDENTITY.orientation, turned.orientation) - 0.11).abs() < 1e-9);
            assert!(!same_pose(IDENTITY, turned));
            // The negative quaternion is the same rotation.
            let negative = turned.orientation.map(|q| -q);
            assert!(angle(turned.orientation, negative) < 1e-9);
            let moved = Pose {
                position: [0.0, 0.0011, 0.0],
                ..IDENTITY
            };
            assert!(!same_pose(IDENTITY, moved));
            assert!(same_pose(IDENTITY, IDENTITY));
            // A missing pose equals nothing.
            assert!(!same_pose(pose(&Value::Null), pose(&Value::Null)));
        }

        const FOVS: [[f64; 4]; 2] = [[1.1, 1.15, 1.2, 0.95], [1.1, 1.15, 0.95, 1.2]];

        /// The squares lie at the given pixels, counted from the upper left corner of the eye.
        fn bmp(colours: [[u8; 4]; 2], squares: [[usize; 2]; 2], top_down: bool) -> Vec<u8> {
            const SIZE: usize = 512;
            let mut file = vec![0; 54];
            file[18..22].copy_from_slice(&1024_i32.to_le_bytes());
            let rows = if top_down { -512_i32 } else { 512 };
            file[22..26].copy_from_slice(&rows.to_le_bytes());
            for row in 0..SIZE {
                let y = if top_down { row } else { SIZE - 1 - row };
                for eye in 0..2 {
                    let [left, top] = squares[eye];
                    for x in 0..SIZE {
                        let inside = (left..left + 14).contains(&x) && (top..top + 14).contains(&y);
                        file.extend(if inside { [255; 4] } else { colours[eye] });
                    }
                }
            }
            file
        }

        #[test]
        fn picture_of_the_test_game() {
            // Blue, green, red, alpha.
            let (red, green) = ([0, 0, 255, 255], [0, 255, 0, 255]);
            let squares = [[350, 198], [291, 198]];
            for top_down in [true, false] {
                let good = bmp([red, green], squares, top_down);
                assert_eq!(picture(&good, FOVS), Ok(()));
            }
            let swapped = bmp([green, red], squares, true);
            assert!(picture(&swapped, FOVS).unwrap_err().contains("centre"));
            // Mirrored, upside down, and outside of the picture.
            for bad in [[148, 198], [350, 300], [600, 0]] {
                let file = bmp([red, green], [bad, squares[1]], true);
                assert!(picture(&file, FOVS).unwrap_err().contains("white square"));
            }
            assert!(picture(&swapped[..1000], FOVS).is_err());
            assert!(picture(&[], FOVS).is_err());
        }

        #[test]
        fn points_of_a_picture() {
            // Blue, green, red, alpha.
            let colours = [[10, 20, 200, 255], [30, 180, 40, 255]];
            let squares = [[350, 198], [291, 100]];
            let point = |eye: usize, [x, y]: [f64; 2], rgb: [i32; 3]| {
                let [x, y] = [x, y].map(|pixel| pixel / 512.0);
                json!({ "eye": eye, "name": "a place", "x": x, "y": y, "rgb": rgb })
            };
            let good = [
                point(0, [0.0, 0.0], [200, 20, 10]),
                // The first and the last pixel of the square, and the ones beside it
                point(0, [350.1, 198.1], [255; 3]),
                point(0, [363.9, 211.9], [255; 3]),
                point(0, [349.9, 198.1], [200, 20, 10]),
                point(0, [350.1, 212.1], [200, 20, 10]),
                point(1, [298.0, 107.0], [255; 3]),
                point(1, [511.9, 511.9], [46, 174, 36]),
            ];
            for top_down in [true, false] {
                let file = bmp(colours, squares, top_down);
                assert_eq!(points(&file, &json!(good)), Ok(()));
            }

            let file = bmp(colours, squares, true);
            let bad = [
                // One channel is 7 away.
                point(0, [10.0, 10.0], [200, 27, 10]),
                // The colour of the other eye
                point(1, [10.0, 10.0], [200, 20, 10]),
                point(1, [512.0, 10.0], [40, 180, 30]),
                point(1, [10.0, -0.1], [40, 180, 30]),
                point(2, [10.0, 10.0], [40, 180, 30]),
                json!({ "eye": 1, "x": null, "y": 0.5, "rgb": [40, 180, 30] }),
                json!({ "eye": 1, "x": 0.1, "y": 0.1 }),
            ];
            for bad in &bad {
                let sample: Vec<_> = good.iter().chain([bad]).collect();
                let text = points(&file, &json!(sample)).unwrap_err();
                assert_eq!(text.lines().count(), 1, "{text}");
            }
            let all = points(&file, &json!([&good[..], &bad[..]].concat())).unwrap_err();
            assert_eq!(all.lines().count(), bad.len(), "{all}");

            // A sample without a point for each eye proves nothing.
            assert!(points(&file, &json!(good[..5])).is_err());
            assert!(points(&file, &Value::Null).is_err());
            assert!(points(&file[..1000], &json!(good)).is_err());
        }

        #[test]
        fn hidden_times_and_frame_rate() {
            let change = |time, visible| json!({ "time": time, "visible": visible });
            let report = json!({ "samples": {
                "visible_changes": [
                    change(1.0, 1), change(2.0, 0), change(3.0, 1), change(9.0, 0),
                ],
                "frame_times": [1.0, 1.5, 2.0, 2.25, 2.5, 2.75, 3.0],
            }});
            assert_eq!(hidden_times(&report), [[2.0, 3.0]]);
            assert_eq!(frame_rate(&report, [2.0, 3.0]), 4.0);
            assert!(hidden_times(&json!({})).is_empty());
        }

        #[test]
        fn an_incomplete_frame_line_is_left_out() {
            let lines = frame_lines("{\"frame\":1}\n{\"frame\":2}\n{\"fra").unwrap();
            assert_eq!(lines.len(), 2);
            assert_eq!(frame_lines("{").unwrap(), Vec::<Value>::new());
            assert!(frame_lines("{\n").is_err());
        }
    }
}

/// Starts the programs in a clean folder and reads what they leave there.
#[cfg(windows)]
mod run {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use serde_json::Value;

    use crate::trace::{self, Call};

    const RUN_LIMIT: Duration = Duration::from_secs(180);
    const LOOK_PERIOD: Duration = Duration::from_millis(20);

    /// A Microsoft file with a signature and without any LibOVR function.
    const SIGNED_FILE: &str = r"C:\Windows\System32\vcruntime140.dll";

    /// The folder of the built programs.
    pub fn target() -> &'static Path {
        let game = Path::new(env!("CARGO_BIN_EXE_oxivr-testgame"));
        game.parent().unwrap()
    }

    /// Deletes the folder, because XRMimic and the validation layer append to their files and an
    /// old `control.txt` names a port that no longer answers.
    fn clean(folder: PathBuf) -> PathBuf {
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
        }
        fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
        folder
    }

    /// The empty folder of one run. Always ASCII, because the validation layer opens its file with
    /// a narrow-character path.
    pub fn folder(name: &str) -> PathBuf {
        clean(target().join(r"e2e\runs").join(name))
    }

    /// Fresh copies of the programs in a folder whose name no Windows code page can hold.
    pub fn copied_programs(name: &str) -> PathBuf {
        let folder = clean(target().join(r"e2e\żółć 测试 dir").join(name));
        for (file, needed) in [
            ("oxivr-launch.exe", true),
            ("oxivr-testgame.exe", true),
            ("oxivr.dll", true),
            ("openxr_loader.dll", false),
        ] {
            let source = target().join(file);
            if needed || source.exists() {
                fs::copy(&source, folder.join(file))
                    .unwrap_or_else(|e| panic!("{}: {e}", source.display()));
            }
        }
        folder
    }

    /// The file that the game asks for, in the place of Meta's file.
    pub struct Decoy(PathBuf);

    impl Decoy {
        fn new() -> Self {
            let folder = target().join(r"e2e\Oculus\Support\oculus-runtime");
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join("LibOVRRT64_1.dll");
            fs::copy(SIGNED_FILE, &file).unwrap();
            Self(file)
        }

        pub fn is_unchanged(&self) -> bool {
            fs::read(&self.0).unwrap() == fs::read(SIGNED_FILE).unwrap()
        }
    }

    pub fn arguments(suite: &str, minor: u32, folder: &Path) -> Vec<String> {
        let report = folder.join("report.json").to_str().unwrap().to_owned();
        let minor = minor.to_string();
        ["--auto", "--suite", suite, "--minor", &minor, "--report"]
            .map(str::to_owned)
            .into_iter()
            .chain([report])
            .collect()
    }

    /// A running program. Dropping it ends the program, so a failed test leaves no game behind.
    pub struct Program {
        child: Child,
        started: Instant,
        pub folder: PathBuf,
        pub decoy: Decoy,
    }

    impl Program {
        /// `programs` is the folder of the programs. With a `device` the run gets a simulator.
        pub fn start(
            programs: &Path,
            through_launcher: bool,
            folder: PathBuf,
            arguments: &[String],
            device: Option<&str>,
        ) -> Self {
            let game = programs.join("oxivr-testgame.exe");
            let mut command = if through_launcher {
                let mut command = Command::new(programs.join("oxivr-launch.exe"));
                command.arg(game);
                command
            } else {
                Command::new(game)
            };
            command.args(arguments);
            for (name, _) in std::env::vars_os() {
                let text = name.to_string_lossy().to_ascii_uppercase();
                if text.starts_with("XRMIMIC_") {
                    command.env_remove(name);
                }
            }
            let decoy = Decoy::new();
            // An elevated process ignores these two and reads the registry instead.
            command.env("LIBOVR_DLL_DIR", decoy.0.parent().unwrap());
            command.env("XR_RUNTIME_JSON", target().join("xrmimic-runtime.json"));
            if let Some(device) = device {
                fs::write(folder.join("device.ini"), device).unwrap();
                // No window and no graphics device of its own.
                command.env("XRMIMIC_WINDOW", "off");
                command.env("XRMIMIC_CONTROL", "127.0.0.1:0");
                for (name, file) in [
                    ("XRMIMIC_DEVICE_FILE", "device.ini"),
                    ("XRMIMIC_LOG", "xrmimic.log"),
                    ("XRMIMIC_TRACE_FILE", "trace.txt"),
                    ("XRMIMIC_CONTROL_FILE", "control.txt"),
                    ("XR_CORE_VALIDATION_FILE_NAME", "validation.txt"),
                ] {
                    command.env(name, folder.join(file));
                }
            }
            let output = File::create(folder.join("output.txt")).unwrap();
            command.stdin(Stdio::null());
            command.stdout(output.try_clone().unwrap()).stderr(output);
            let child = command
                .spawn()
                .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
            Self {
                child,
                started: Instant::now(),
                folder,
                decoy,
            }
        }

        /// Looks for a signal until it is there. Fails the test when the program ends or the time
        /// runs out first.
        pub fn wait<T>(
            &mut self,
            signal: &str,
            limit: Duration,
            mut look: impl FnMut() -> Result<Option<T>, String>,
        ) -> T {
            let begin = Instant::now();
            loop {
                // Before the look, so the last words of a program that has just ended still count.
                let ended = self.child.try_wait().unwrap();
                let seen = look();
                if let Ok(Some(value)) = seen {
                    return value;
                }
                if let Some(status) = ended {
                    self.fail(&format!("the program ended ({status}) before: {signal}"));
                }
                if let Err(text) = seen {
                    self.fail(&format!("waiting for {signal}: {text}"));
                }
                if begin.elapsed() > limit {
                    self.fail(&format!("not seen within {limit:?}: {signal}"));
                }
                std::thread::sleep(LOOK_PERIOD);
            }
        }

        /// Waits for the end of the program. Returns its exit code and its report.
        pub fn finish(&mut self) -> (i32, Value) {
            let status = loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    break status;
                }
                if self.started.elapsed() > RUN_LIMIT {
                    self.fail(&format!("the program still ran after {RUN_LIMIT:?}"));
                }
                std::thread::sleep(LOOK_PERIOD);
            };
            let report = fs::read(self.folder.join("report.json"))
                .map_err(|e| e.to_string())
                .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()));
            match report {
                Ok(report) => (status.code().unwrap_or(-1), report),
                Err(e) => self.fail(&format!("no report ({status}): {e}")),
            }
        }

        /// Fails the test with the output of the program.
        fn fail(&self, text: &str) -> ! {
            let output = fs::read(self.folder.join("output.txt")).unwrap_or_default();
            panic!("{text}\n{}", String::from_utf8_lossy(&output));
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            if let Ok(None) = self.child.try_wait() {
                // Ends the game too; `Child::kill` would end only the launcher.
                let id = self.child.id().to_string();
                let _ = Command::new("taskkill")
                    .args(["/PID", &id, "/T", "/F"])
                    .output();
                let _ = self.child.wait();
            }
        }
    }

    pub fn read(folder: &Path, file: &str) -> String {
        let path = folder.join(file);
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[track_caller]
    pub fn calls(folder: &Path) -> Vec<Call> {
        trace::read(&read(folder, "trace.txt")).unwrap()
    }

    /// Every test in the report has the result `pass`; `needs_human` is not enough.
    #[track_caller]
    pub fn assert_passed(report: &Value) {
        let tests = report["tests"].as_array().expect("a list of tests");
        assert!(!tests.is_empty(), "the report has no tests");
        let bad: Vec<_> = tests.iter().filter(|t| t["result"] != "pass").collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[cfg(windows)]
mod swap {
    use std::fs;
    use std::path::Path;

    use serde_json::json;

    use crate::run::{Program, arguments, assert_passed, copied_programs, folder, target};

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn without_launcher_fails() {
        let folder = folder("without_launcher_fails");
        let arguments = arguments("load", 64, &folder);
        let (code, report) = Program::start(target(), false, folder, &arguments, None).finish();
        // The decoy has no LibOVR function.
        let failed = report["tests"].as_array().unwrap().iter().any(|test| {
            let actual = test["actual"].as_str().unwrap_or_default();
            test["result"] == "fail" && actual.contains("-3023")
        });
        assert!(failed, "{report:#}");
        assert_eq!(code, 2);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn swap_works() {
        let folder = folder("swap_works");
        let mut arguments = arguments("load", 64, &folder);
        arguments.push("--check-signature".into());
        let mut program = Program::start(target(), true, folder, &arguments, None);
        let (code, report) = program.finish();
        // First, because the rest means little when the decoy has no signature.
        let signature = report["tests"].as_array().unwrap().iter().find(|test| {
            let name = test["name"].as_str().unwrap_or_default();
            name.contains("signature")
        });
        assert_eq!(signature.expect("a signature test")["result"], "pass");
        assert_passed(&report);
        assert_eq!(code, 0);
        let path = Path::new(report["library"]["path"].as_str().unwrap());
        assert_eq!(path.file_name().unwrap(), "oxivr.dll");
        assert!(program.decoy.is_unchanged());
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn unicode_path_and_quotes() {
        const NAME: &str = "unicode_path_and_quotes";
        let (programs, folder) = (copied_programs(NAME), folder(NAME));
        let mut arguments = arguments("load", 64, &folder);
        // Only a launcher that passes the command line on unchanged keeps all of these.
        for text in ["two words", "say \"hi\"", "C:\\dir with space\\"] {
            arguments.extend(["--echo", text].map(str::to_owned));
        }
        let (code, report) = Program::start(&programs, true, folder, &arguments, None).finish();
        assert_passed(&report);
        assert_eq!(code, 0);
        assert_eq!(report["arguments"], json!(arguments));
        let path = Path::new(report["library"]["path"].as_str().unwrap());
        assert_eq!(path.parent(), Some(programs.as_path()));
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn no_vc_runtime_needed() {
        for file in ["oxivr.dll", "oxivr-launch.exe"] {
            let bytes = fs::read(target().join(file)).unwrap().to_ascii_uppercase();
            for name in [&b"VCRUNTIME140"[..], b"MSVCP140"] {
                let found = bytes.windows(name.len()).any(|part| part == name);
                assert!(!found, "{file} needs {}", String::from_utf8_lossy(name));
            }
        }
    }
}

#[cfg(windows)]
mod xr {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use oxivr_core::abi::{CONTROLLER_LTOUCH, CONTROLLER_RTOUCH, FovPort, Quatf};
    use oxivr_core::optics;
    use serde_json::Value;

    use crate::control::Control;
    use crate::judge::{self, IDENTITY, list, near, pose, same_pose, tangents};
    use crate::run::{
        Program, arguments, assert_passed, calls, copied_programs, folder, read, target,
    };
    use crate::trace::{self, Call};

    /// The angles are the tangents 1.20, 0.95, 1.10 and 1.15 for the left eye; the right eye is
    /// its mirror image. Small eyes keep the software renderer fast. The empty `extensions` line
    /// switches off every optional extension.
    const DEVICE: &str = "\
name=OxiVR CI headset
eye_width=512
eye_height=512
fov_left=-50.1944
fov_right=43.5312
fov_up=47.7263
fov_down=-48.9909
ipd_mm=64
eye_height_m=1.6
refresh_rates=90
default_refresh=90
extensions=
";

    const SIGNAL_LIMIT: Duration = Duration::from_secs(60);

    /// How long a hidden or stopped time lasts, so that the status poll of the game must see it.
    const HOLD: Duration = Duration::from_secs(1);

    /// The rules for every run on the simulator. Returns the trace.
    #[track_caller]
    fn assert_clean(folder: &Path, code: i32, allowed: &[&str]) -> Vec<Call> {
        let calls = calls(folder);
        let broken = trace::audit(&calls, allowed);
        assert!(broken.is_empty(), "{broken:#?}");
        let log = read(folder, "validation.txt");
        assert!(
            log.contains("Core Validation Layer is initialized"),
            "the validation layer was not loaded"
        );
        let errors: Vec<_> = log.lines().filter(|l| l.contains("[VALID_ERROR")).collect();
        assert!(errors.is_empty(), "{errors:#?}");
        assert_eq!(code, 0);
        calls
    }

    /// Runs a suite that ends by itself. Returns its report and the trace.
    #[track_caller]
    fn run(
        name: &str,
        programs: &Path,
        suite: &str,
        minor: u32,
        device: &str,
        allowed: &[&str],
    ) -> (Value, Vec<Call>) {
        let folder = folder(name);
        let arguments = arguments(suite, minor, &folder);
        let mut program = Program::start(programs, true, folder, &arguments, Some(device));
        let (code, report) = program.finish();
        assert_passed(&report);
        let calls = assert_clean(&program.folder, code, allowed);
        (report, calls)
    }

    #[track_caller]
    fn assert_near(what: &str, actual: &[f64], expected: &[f64], tolerance: f64) {
        assert!(
            near(actual, expected, tolerance),
            "{what}: {actual:?} is not {expected:?}"
        );
    }

    #[track_caller]
    fn assert_pose(what: &str, actual: &Value, expected: judge::Pose) {
        let actual = pose(actual);
        assert!(
            same_pose(actual, expected),
            "{what}: {actual:?} is not {expected:?}"
        );
    }

    fn core(name: &str, programs: &Path, minor: u32, refresh_rate: f64) {
        let device = DEVICE.replace("=90", &format!("={refresh_rate}"));
        let (report, calls) = run(name, programs, "core", minor, &device, &[]);
        let samples = &report["samples"];
        // Up, down, left, right
        let fovs = [[1.10, 1.15, 1.20, 0.95], [1.10, 1.15, 0.95, 1.20]];
        for (i, fov) in fovs.iter().enumerate() {
            let eye = &samples["eyes"][i];
            assert_near("FOV", &tangents(&eye["fov"]), fov, 0.001);
            let viewport = ["x", "y", "w", "h"].map(|key| eye["viewport"][key].as_i64());
            assert_eq!(viewport, [i as i64 * 512, 0, 512, 512].map(Some));
            let density: [f64; 2] = list(&eye["pixels_per_tan"]);
            assert_near("pixels per tangent", &density, &[238.14, 227.56], 0.1);
        }
        let floor: [f64; 3] = list(&samples["head"]["floor_level"]);
        let eye: [f64; 3] = list(&samples["head"]["eye_level"]);
        assert_near("head height", &[floor[1] - eye[1]], &[1.6], 0.001);
        let rate = samples["refresh_rate"].as_f64().unwrap();
        assert_near("refresh rate", &[rate], &[refresh_rate], 0.01);
        let luid = &report["adapter"]["luid"];
        let part = |key: &str| luid[key].as_i64().unwrap() as u32;
        assert_eq!(trace::adapter(&calls), Some((part("high"), part("low"))));
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_3() {
        core("core_minor_3", target(), 3, 72.0);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_16() {
        core("core_minor_16", target(), 16, 90.0);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_20() {
        core("core_minor_20", target(), 20, 90.0);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_24() {
        core("core_minor_24", target(), 24, 90.0);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_37() {
        core("core_minor_37", target(), 37, 90.0);
    }

    /// Also loads the OpenXR loader through a path that no Windows code page can hold.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_64() {
        const NAME: &str = "core_minor_64";
        core(NAME, &copied_programs(NAME), 64, 90.0);
    }

    /// All layers of a game reach the runtime as one projection layer with a view for each eye.
    #[track_caller]
    fn assert_one_layer(calls: &[Call]) {
        let shown = trace::shown(calls);
        assert!(!shown.is_empty(), "no shown frame");
        for end in shown {
            let layers = end.arguments.matches("Projection{").count();
            let views = trace::views(end).map(|views| views.len());
            assert_eq!((layers, views), (1, Some(2)), "{end:?}");
        }
    }

    /// Runs the suite `picture` on a headset with a visibility mask. Returns the report.
    #[track_caller]
    fn run_picture(name: &str, minor: u32) -> Value {
        let device = DEVICE.replace("extensions=", "extensions=XR_KHR_visibility_mask");
        let (report, calls) = run(name, target(), "picture", minor, &device, &[]);
        assert_one_layer(&calls);
        report
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn picture() {
        let report = run_picture("picture", 64);
        // The simulator hides the lower corner at the nose, so the mask of the runtime is in use
        // and the eyes are not swapped.
        let stencil = &report["samples"]["stencil"];
        let [left, right] = [0, 1].map(|eye| {
            ["hidden_area", "hidden_x"].map(|key| stencil[eye][key].as_f64().unwrap_or(f64::NAN))
        });
        assert!(left[0] > 0.05 && right[0] > 0.05, "{stencil:#}");
        assert!(left[1] > 0.5 && right[1] < 0.5, "{stencil:#}");
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn picture_minor_24() {
        run_picture("picture_minor_24", 24);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn stale_index() {
        run("stale_index", target(), "stale-index", 37, DEVICE, &[]);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn no_headset() {
        let device = format!("{DEVICE}headset=0\n");
        let allowed = ["ERROR_FORM_FACTOR_UNAVAILABLE"];
        run("no_headset", target(), "no-headset", 64, &device, &allowed);
    }

    /// A game together with the control API of the simulator in its process.
    struct Driver {
        program: Program,
        control: Control,
    }

    impl Driver {
        /// Starts the suite and waits until the game shows frames.
        ///
        /// No command that changes anything may be sent earlier: XRMimic answers for the newest
        /// session, and during `ovr_Create` that is the probe session. A hold or a script would
        /// stop `ovr_Create`. The probe sends no projection layer, so its `frames_shown` stays 0.
        fn start(name: &str, suite: &str, minor: u32, device: &str) -> Self {
            let folder = folder(name);
            let mut arguments = arguments(suite, minor, &folder);
            // Far above the work of a driver, and below the limit of a run.
            arguments.extend(["--seconds", "150"].map(str::to_owned));
            let mut program = Program::start(target(), true, folder, &arguments, Some(device));
            let file = program.folder.join("control.txt");
            let limit = Duration::from_secs(30);
            let address = program.wait("an address in control.txt", limit, || {
                let text = fs::read_to_string(&file).unwrap_or_default();
                Ok(text.trim().parse().ok())
            });
            let mut driver = Self {
                program,
                control: Control { address },
            };
            driver.wait_for_frames(10);
            driver
        }

        #[track_caller]
        fn wait_for_session(&mut self, signal: &str, seen: impl Fn(&Value) -> bool) {
            let control = &self.control;
            self.program.wait(signal, SIGNAL_LIMIT, || {
                Ok(seen(&control.session()?).then_some(()))
            });
        }

        #[track_caller]
        fn wait_for_frames(&mut self, count: u64) {
            self.wait_for_session(&format!("{count} shown frames"), |session| {
                frames_shown(session) >= count
            });
        }

        /// The session has the focus and shows new frames.
        #[track_caller]
        fn wait_for_picture(&mut self) {
            let before = frames_shown(&self.control.session().unwrap());
            self.wait_for_session("FOCUSED and new shown frames", |session| {
                session["state"] == "FOCUSED" && frames_shown(session) > before
            });
        }

        /// Two long stops, and one that ends as soon as it is seen.
        #[track_caller]
        fn stop_three_times(&mut self) {
            for _ in 0..2 {
                self.control.limit("IDLE").unwrap();
                self.wait_for_session("IDLE and not running", |session| {
                    session["state"] == "IDLE" && session["running"] == false
                });
                std::thread::sleep(HOLD);
                self.control.limit("FOCUSED").unwrap();
                self.wait_for_picture();
            }
            self.control.limit("IDLE").unwrap();
            self.wait_for_session("STOPPING or IDLE", |session| {
                session["state"] == "STOPPING" || session["state"] == "IDLE"
            });
            self.control.limit("FOCUSED").unwrap();
            let folder = self.program.folder.clone();
            let signal = "the third xrEndSession and a new xrBeginSession";
            self.program.wait(signal, SIGNAL_LIMIT, || {
                // The whole file is long, and only these calls matter here.
                let text: String = read(&folder, "trace.txt")
                    .split_inclusive('\n')
                    .filter(|line| {
                        ["CreateSession(", "BeginSession(", "EndSession("]
                            .iter()
                            .any(|name| line.contains(name))
                    })
                    .collect();
                let calls = trace::game_session(&trace::read(&text)?);
                let count = |name| trace::named(&calls, name).count();
                let restarted = count("xrEndSession") == 3 && count("xrBeginSession") == 4;
                Ok(restarted.then_some(()))
            });
            self.wait_for_picture();
        }

        /// The frame lines that the game has written so far.
        #[track_caller]
        fn frame_lines(&self) -> Vec<Value> {
            let text = read(&self.program.folder, "report.json.frames.jsonl");
            judge::frame_lines(&text).unwrap()
        }

        /// Runs a script and gives back the last frame line. The game writes a line before it ends
        /// the frame, so this line belongs to a frame after the last change.
        #[track_caller]
        fn script(&self, source: &str) -> Value {
            self.control.script(source).unwrap();
            self.frame_lines().pop().expect("a frame line")
        }

        /// The user that the simulator reports.
        #[track_caller]
        fn user(&self) -> Value {
            self.control.session().unwrap()["user"].take()
        }

        /// Closes the headset; the game must leave through `ShouldQuit`. Returns the report and
        /// the calls of the game session.
        #[track_caller]
        fn close(mut self) -> (Value, Vec<Call>) {
            self.control.close().unwrap();
            let (code, report) = self.program.finish();
            assert_passed(&report);
            assert_eq!(
                report["ended_by"], "should_quit",
                "the driver was too slow or ShouldQuit never came"
            );
            let calls = assert_clean(&self.program.folder, code, &[]);
            (report, trace::game_session(&calls))
        }
    }

    /// 0 when no session exists.
    fn frames_shown(session: &Value) -> u64 {
        session["frames_shown"].as_u64().unwrap_or(0)
    }

    /// Each start of the session brought a picture, and the DLL ended the session so many times.
    #[track_caller]
    fn assert_starts(game: &[Call], ends: usize) {
        let dark = trace::begins_without_picture(game);
        assert!(dark.is_empty(), "no shown frame after {dark:?}");
        assert_eq!(trace::named(game, "xrBeginSession").count(), ends);
        assert_eq!(trace::named(game, "xrEndSession").count(), ends);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn visible_gated_default() {
        let mut driver = Driver::start("visible_gated_default", "visible-gated", 64, DEVICE);
        driver.wait_for_frames(100);
        let (report, _) = driver.close();
        let changes = report["samples"]["visible_changes"].as_array().unwrap();
        assert_eq!(changes[0]["visible"], 1, "{changes:?}");
        // Only the last change may be a 0, the one after `close`.
        assert!(changes.len() <= 2, "{changes:?}");
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn visible_gated_hidden() {
        let mut driver = Driver::start("visible_gated_hidden", "visible-gated", 64, DEVICE);
        driver.control.limit("SYNCHRONIZED").unwrap();
        driver.wait_for_session("SYNCHRONIZED", |session| session["state"] == "SYNCHRONIZED");
        std::thread::sleep(HOLD);
        driver.control.limit("FOCUSED").unwrap();
        // Proves that shown frames follow the hidden time.
        driver.wait_for_picture();
        driver.wait_for_frames(100);
        let (report, game) = driver.close();
        assert_eq!(judge::hidden_times(&report).len(), 1, "{report:#}");
        assert_starts(&game, 1);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn visible_gated_interrupted() {
        let mut driver = Driver::start("visible_gated_interrupted", "visible-gated", 64, DEVICE);
        driver.stop_three_times();
        driver.wait_for_frames(100);
        let (report, game) = driver.close();
        // The third stop can be too short for the game to see.
        assert!(judge::hidden_times(&report).len() >= 2, "{report:#}");
        assert_starts(&game, 4);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn always_sending_interrupted() {
        let mut driver = Driver::start("always_sending_interrupted", "always-sending", 64, DEVICE);
        driver.stop_three_times();
        let (report, game) = driver.close();
        assert_starts(&game, 4);
        // Without a session the game keeps its rhythm.
        let long: Vec<_> = judge::hidden_times(&report)
            .into_iter()
            .filter(|[from, to]| to - from >= 0.9 * HOLD.as_secs_f64())
            .collect();
        assert_eq!(long.len(), 2, "{:#}", report["samples"]["visible_changes"]);
        for time in long {
            let rate = judge::frame_rate(&report, time);
            assert!((60.0..=100.0).contains(&rate), "{rate} frames per second");
        }
    }

    /// Both hands of the line: status bits, pose and the pose of `ovr_GetDevicePoses`.
    #[track_caller]
    fn assert_hands(line: &Value, status: u64, poses: [judge::Pose; 2], result: i64) {
        for (hand, expected) in poses.into_iter().enumerate() {
            assert_eq!(line["hands"][hand]["status"], status, "{line:#}");
            assert_pose("hand", &line["hands"][hand]["pose"], expected);
            let device = &line["device_poses"]["poses"][hand]["pose"];
            assert_pose("ovr_GetDevicePoses", device, expected);
        }
        assert_eq!(line["device_poses"]["result"], result, "{line:#}");
        let controllers = match status {
            0 => 0,
            _ => CONTROLLER_LTOUCH | CONTROLLER_RTOUCH,
        };
        assert_eq!(line["controllers"], controllers, "{line:#}");
    }

    /// The last picture that the runtime got has the eye poses of the simulator.
    #[track_caller]
    fn last_views(driver: &Driver) -> Vec<trace::View> {
        let calls = calls(&driver.program.folder);
        let end = *trace::shown(&calls).last().expect("a shown frame");
        let views = trace::views(end).unwrap();
        assert_eq!(views.len(), 2);
        let user = driver.user();
        for (eye, view) in views.iter().enumerate() {
            let actual = judge::Pose {
                orientation: view.orientation,
                position: view.position,
            };
            assert_pose("eye", &user["eyes"][eye], actual);
        }
        views
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn poses_and_picture() {
        const ALL: u64 = 0xF;
        const NOT_CONNECTED: i64 = 1002;
        let driver = Driver::start("poses_and_picture", "follow", 64, DEVICE);

        // Still poses
        let hands = [
            judge::Pose {
                orientation: [0.0, 0.6, 0.0, 0.8],
                position: [-0.25, 1.2, -0.5],
            },
            judge::Pose {
                orientation: [0.28, 0.0, 0.0, 0.96],
                position: [0.3, 1.1, -0.4],
            },
        ];
        let put = |name: &str, pose: &judge::Pose| {
            format!(
                "put(\"{name}\", #{{position: {:?}, orientation: {:?}}});",
                pose.position, pose.orientation
            )
        };
        let line = driver.script(&format!(
            "head(#{{position: [0.2, 1.5, -0.3], yaw: 0.5, pitch: 0.2}}); {} {} frames(3);",
            put("left", &hands[0]),
            put("right", &hands[1])
        ));
        let head = pose(&driver.user()["head"]);
        assert_near("head", &head.position, &[0.2, 1.5, -0.3], 0.001);
        assert_pose("head", &line["head"]["pose"], head);
        assert_eq!(line["head"]["status"], ALL);
        assert_hands(&line, ALL, hands, 0);
        for state in [&line["head"], &line["hands"][0], &line["hands"][1]] {
            for key in ["linear_velocity", "angular_velocity"] {
                let velocity: [f64; 3] = list(&state[key]);
                assert_near(key, &velocity, &[0.0; 3], 1e-4);
            }
        }

        // What the runtime got: finds wrong FOV signs, swapped eyes and a lost eye pose.
        let fovs = [0, 1].map(|eye| tangents(&line["eyes"][eye]["fov"]));
        for (view, [up, down, left, right]) in last_views(&driver).iter().zip(fovs) {
            let angles = [-left.atan(), right.atan(), up.atan(), -down.atan()];
            assert_near("angles", &view.angles, &angles, 0.001);
        }

        // Picture: finds swapped, mirrored and upside-down pictures.
        let bmp = driver.control.eyes().unwrap();
        fs::write(driver.program.folder.join("eyes.bmp"), &bmp).unwrap();
        judge::picture(&bmp, fovs).unwrap();

        // Velocities. The head jumps to the start pose, so no line of the first script is judged.
        driver.script("head(#{position: [0.0, 1.6, 0.0], yaw: 0.0, pitch: 0.5236}); frames(3);");
        let start = driver.frame_lines().len();
        driver.script(
            "walk([0.0, 0.0, -0.111111], 10); frames(3); turn(#{yaw: 0.174533}, 10); frames(3);",
        );
        judge::velocities(&driver.frame_lines(), start).unwrap();

        // No controllers
        let line = driver.script("hands(true); frames(5);");
        assert_hands(&line, 0, [IDENTITY; 2], NOT_CONNECTED);
        let line = driver.script("hands(false); frames(5);");
        assert_hands(&line, ALL, hands, 0);

        // Focus lost. XRMimic still locates the hand spaces here, so this tests the DLL's rule.
        let status = |line: &Value| {
            ["input_focus", "overlay_present", "visible"].map(|key| line["status"][key].as_i64())
        };
        let line = driver.script("presence(false); frames(5);");
        assert_eq!(status(&line), [0, 1, 1].map(Some));
        assert_hands(&line, 0, [IDENTITY; 2], 0);
        let line = driver.script("presence(true); frames(5);");
        assert_eq!(status(&line), [1, 0, 1].map(Some));
        assert_hands(&line, ALL, hands, 0);

        driver.close();
    }

    /// Every layer type in one frame, seen from outside of the game.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn room() {
        let driver = Driver::start("room", "room", 64, DEVICE);
        let bmp = driver.control.eyes().unwrap();
        fs::write(driver.program.folder.join("eyes.bmp"), &bmp).unwrap();
        // Nothing moves, so the sample of the last frame also belongs to this picture.
        let (report, game) = driver.close();
        assert_one_layer(&game);
        if let Err(text) = judge::points(&bmp, &report["samples"]["room"]) {
            panic!("{text}");
        }
    }

    /// Both eyes differ and are turned 5 degrees outward.
    fn uneven(minor: u32) -> Value {
        let device = format!(
            "{DEVICE}\
right_fov_left=-44.1275
right_fov_right=50.6595
right_fov_up=47.2026
right_fov_down=-49.2364
left_eye_yaw=5
right_eye_yaw=-5
"
        );
        let name = format!(r"uneven_eyes\minor_{minor}");
        let driver = Driver::start(&name, "follow", minor, &device);
        driver.script("frames(3);");
        // Minor 64 only: older SDKs cannot tell the game that an eye is turned.
        if minor == 64 {
            last_views(&driver);
        }
        driver.close().0
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn uneven_eyes() {
        let assert_fovs = |report: &Value, expected: [FovPort; 2]| {
            for (eye, fov) in expected.into_iter().enumerate() {
                let actual = tangents(&report["samples"]["eyes"][eye]["fov"]);
                let expected = [fov.up, fov.down, fov.left, fov.right].map(f64::from);
                assert_near("FOV", &actual, &expected, 0.001);
            }
        };
        let fov = |up, down, left, right| FovPort {
            up,
            down,
            left,
            right,
        };

        let report = uneven(64);
        assert_fovs(
            &report,
            [fov(1.10, 1.16, 1.22, 0.97), fov(1.10, 1.16, 0.97, 1.22)],
        );
        for eye in 0..2 {
            let density: [f64; 2] = list(&report["samples"]["eyes"][eye]["pixels_per_tan"]);
            assert_near("pixels per tangent", &density, &[238.14, 228.57], 0.1);
        }

        let raw = [fov(1.10, 1.15, 1.20, 0.95), fov(1.08, 1.16, 0.97, 1.22)];
        let rotations = [5_f32, -5.0].map(|degrees| {
            let (y, w) = (degrees.to_radians() / 2.0).sin_cos();
            Quatf {
                y,
                w,
                x: 0.0,
                z: 0.0,
            }
        });
        // Upright, mirrored, and contains the turned view of each eye.
        assert_fovs(&uneven(16), optics::default_eye_fov(raw, rotations, 16));
    }
}
