//! End-to-end tests: the launcher, our DLL and the test game in real processes.
//!
//! `swap::` needs no OpenXR runtime. Neither do `library::`, which plays with the list of games and a
//! stand-in for SteamVR, `window::`, which uses the window like a player, and `takeover::`, which
//! moves from a made-up Revive. `xr::` runs on the simulator XRMimic, see `ci/XRMIMIC.md`. So do
//! `runtime::`, which starts its games from the window, and `graphics::`, with games that do not use
//! Direct3D 11; its OpenGL and Vulkan tests need the drivers of `-Mesa` too. All need a folder that
//! `ci/setup-windows.ps1` has prepared, so they are `#[ignore]`. `install::` runs the installers that
//! `ci/installer.ps1` has built. The other tests check the helpers and run everywhere.

// The parts without Windows calls are built on other systems for their unit tests.
#![cfg_attr(not(windows), allow(dead_code))]

mod control;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod library;
#[cfg(windows)]
mod runtime;
#[cfg(windows)]
mod screen;
mod state;
#[cfg(windows)]
mod takeover;
mod trace;
#[cfg(windows)]
mod window;

/// Judges what the game wrote and what the simulator reports. No Windows code.
mod judge {
    use std::f64::consts::FRAC_PI_4;

    use oxivr_core::abi::{self, SUCCESS, SUCCESS_DEVICE_UNAVAILABLE};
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

    fn multiply([ax, ay, az, aw]: [f64; 4], [bx, by, bz, bw]: [f64; 4]) -> [f64; 4] {
        [
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz,
        ]
    }

    fn conjugate([x, y, z, w]: [f64; 4]) -> [f64; 4] {
        [-x, -y, -z, w]
    }

    fn rotate(q: [f64; 4], [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [x, y, z, _] = multiply(multiply(q, [x, y, z, 0.0]), conjugate(q));
        [x, y, z]
    }

    /// The pose `child`, given in `parent`, in the space of `parent`.
    pub fn compose(parent: Pose, child: Pose) -> Pose {
        let moved = rotate(parent.orientation, child.position);
        Pose {
            orientation: multiply(parent.orientation, child.orientation),
            position: [0, 1, 2].map(|i| parent.position[i] + moved[i]),
        }
    }

    /// The pose as an observer at `origin` sees it: inverse(origin) * pose.
    pub fn seen_from(origin: Pose, pose: Pose) -> Pose {
        let back = conjugate(origin.orientation);
        let apart = [0, 1, 2].map(|i| pose.position[i] - origin.position[i]);
        Pose {
            orientation: multiply(back, pose.orientation),
            position: rotate(back, apart),
        }
    }

    /// The floor origin after a recentering: under the head, turned like the head. Only for a head
    /// without roll, where the yaw is left when x and z of the rotation are 0.
    pub fn floor_origin(head: Pose) -> Pose {
        let ([_, y, _, w], [x, _, z]) = (head.orientation, head.position);
        let length = y.hypot(w);
        Pose {
            orientation: [0.0, y / length, 0.0, w / length],
            position: [x, 0.0, z],
        }
    }

    /// The angle in degrees between two rotations.
    pub fn angle(a: [f64; 4], b: [f64; 4]) -> f64 {
        let [x, y, z, w] = multiply(conjugate(a), b);
        // The arc tangent stays exact for small angles.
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
        complete.lines().map(frame_line).collect()
    }

    /// The last complete line, without a look at the others: the file grows fast.
    pub fn last_frame_line(text: &str) -> Result<Option<Value>, String> {
        let complete = text.rfind('\n').map_or("", |end| &text[..end]);
        complete.lines().next_back().map(frame_line).transpose()
    }

    fn frame_line(line: &str) -> Result<Value, String> {
        serde_json::from_str(line).map_err(|e| format!("{e} in {line}"))
    }

    /// What `ovr_GetInputState` must say about one Touch controller.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Hand {
        /// For the left hand too, these are the bits that the right hand has.
        pub buttons: u32,
        pub touches: u32,
        /// Index trigger, hand trigger, and x and y of the stick
        pub raw: [f64; 4],
        /// The same behind the dead zones
        pub plain: [f64; 4],
    }

    /// Checks one answer; `hands` are the left and the right part of it.
    fn answer(
        actual: &Value,
        result: i32,
        controller_type: u32,
        hands: [Hand; 2],
    ) -> Result<(), String> {
        // The menu button lies above both hands, so it has the same bit in each.
        let both = |[left, right]: [u32; 2]| (left & 0xFF) << 8 | left & !0xFF | right;
        let numbers = [
            ("result", i64::from(result)),
            ("type", controller_type.into()),
            ("buttons", both(hands.map(|hand| hand.buttons)).into()),
            ("touches", both(hands.map(|hand| hand.touches)).into()),
        ];
        for (key, expected) in numbers {
            if actual[key] != expected {
                return Err(format!("{key} is not {expected:#x}: {actual}"));
            }
        }
        // It is set also when nothing else is.
        if !actual["time"].as_f64().is_some_and(|time| time > 0.0) {
            return Err(format!("no time: {actual}"));
        }
        let (plain, raw) = (hands.map(|hand| hand.plain), hands.map(|hand| hand.raw));
        for (suffix, expected) in [("", plain), ("_no_deadzone", raw), ("_raw", raw)] {
            let part = |name: &str| &actual[format!("{name}{suffix}")];
            for (side, expected) in expected.iter().enumerate() {
                let [x, y] = list(&part("thumbstick")[side]);
                let [index, hand] = ["index_trigger", "hand_trigger"]
                    .map(|name| part(name)[side].as_f64().unwrap_or(f64::NAN));
                let found = [index, hand, x, y];
                if !near(&found, expected, 1e-4) {
                    return Err(format!(
                        "side {side}{suffix}: {found:?} is not {expected:?}: {actual}"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Checks the `input` of a frame line of a game with focus. `None` is a controller that is not
    /// connected. The active type may be any of the connected ones or none, because it depends on
    /// what happened before, but its answer must belong to it.
    pub fn inputs(input: &Value, hands: [Option<Hand>; 2]) -> Result<(), String> {
        let active = input["active"]["type"].as_u64().unwrap_or(0) as u32;
        for (key, asked) in [
            ("left", abi::CONTROLLER_LTOUCH),
            ("right", abi::CONTROLLER_RTOUCH),
            ("touch", abi::CONTROLLER_TOUCH),
            ("remote", abi::CONTROLLER_REMOTE),
            ("xbox", abi::CONTROLLER_XBOX),
            ("active", active),
        ] {
            let shown = [0, 1].map(|side| hands[side].filter(|_| asked & 1 << side != 0));
            let found = u32::from(shown[0].is_some()) | u32::from(shown[1].is_some()) << 1;
            let result = match found {
                0 => SUCCESS_DEVICE_UNAVAILABLE,
                _ => SUCCESS,
            };
            answer(
                &input[key],
                result,
                found,
                shown.map(Option::unwrap_or_default),
            )
            .map_err(|e| format!("{key}: {e}"))?;
        }
        Ok(())
    }

    /// Checks the `input` of a frame line without focus while both controllers are connected: a
    /// good answer without any input, and it names Touch, whatever was asked for.
    pub fn inputs_without_focus(input: &Value) -> Result<(), String> {
        let (touch, nothing) = (abi::CONTROLLER_TOUCH, [Hand::default(); 2]);
        for key in ["left", "right", "touch", "remote", "xbox"] {
            answer(&input[key], SUCCESS, touch, nothing).map_err(|e| format!("{key}: {e}"))?;
        }
        // The hands go idle only some time after the focus.
        let active = &input["active"];
        answer(active, SUCCESS, touch, nothing)
            .or_else(|_| answer(active, SUCCESS_DEVICE_UNAVAILABLE, 0, nothing))
            .map_err(|e| format!("active: {e}"))
    }

    /// A vibration that the simulator got. A stop has only a time.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Vibration {
        /// Seconds of the clock that `ovr_GetTimeInSeconds` has too
        pub time: f64,
        pub amplitude: f64,
        pub frequency: f64,
        pub seconds: f64,
    }

    /// Reads the `history` of one hand. The simulator drops old entries, which is an error here.
    pub fn history(haptics: &Value) -> Result<Vec<Vibration>, String> {
        let list = haptics["history"].as_array().ok_or("no history")?;
        let read = |(i, entry): (usize, &Value)| {
            let number = |key: &str| entry[key].as_f64();
            let read = || {
                let time = number("time_ns")? / 1e9;
                if entry["stop"] == true {
                    return Some(Vibration {
                        time,
                        ..Default::default()
                    });
                }
                Some(Vibration {
                    time,
                    amplitude: number("amplitude").filter(|&amplitude| amplitude > 0.0)?,
                    frequency: number("frequency")?,
                    seconds: number("duration_ns")? / 1e9,
                })
            };
            read()
                .filter(|_| entry["seq"] == i + 1)
                .ok_or_else(|| format!("entry {i} of the history: {entry}"))
        };
        list.iter().enumerate().map(read).collect()
    }

    /// The part of the history that belongs to each of these phases of the suite `vibrate`. Nothing
    /// may lie outside of them.
    fn by_phase<const N: usize>(
        history: &[Vibration],
        phases: &Value,
        names: [&str; N],
    ) -> Result<[Vec<Vibration>; N], String> {
        let parts = names.map(|name| {
            let [from, to] = list(&phases[name]);
            let inside = |v: &&Vibration| (from..=to).contains(&v.time);
            history.iter().filter(inside).copied().collect::<Vec<_>>()
        });
        if parts.iter().map(Vec::len).sum::<usize>() == history.len() {
            Ok(parts)
        } else {
            Err(format!("not only in {names:?} {phases}: {history:?}"))
        }
    }

    /// Judges the left hand: one value set once, one set in every frame, and the value 0.
    pub fn constant_vibration(history: &[Vibration], phases: &Value) -> Result<(), String> {
        let [once, repeated, stop] = by_phase(history, phases, ["once", "repeated", "stop"])?;
        let same = |v: &Vibration, amplitude| {
            near(
                &[v.amplitude, v.frequency, v.seconds],
                &[amplitude, 320.0, 2.5],
                1e-6,
            )
        };
        if once.len() != 1 || !same(&once[0], 0.5) {
            return Err(format!("not one pulse of 0.5: {once:?}"));
        }
        let gaps = repeated.windows(2).map(|pair| pair[1].time - pair[0].time);
        // A repetition waits for the end of a frame.
        let in_time = gaps.into_iter().all(|gap| (0.99..1.2).contains(&gap));
        if repeated.len() != 3 || !repeated.iter().all(|v| same(v, 0.25)) || !in_time {
            return Err(format!("not a pulse of 0.25 per second: {repeated:?}"));
        }
        if stop.len() != 1 || stop[0].amplitude != 0.0 {
            return Err(format!("not one stop: {stop:?}"));
        }
        Ok(())
    }

    /// The amplitude of the byte 128, the last part of the clip.
    pub const HALF: f64 = 0.502;

    /// Judges the right hand: a tick that is shorter than its frame, then a clip of 128 full
    /// samples, 64 of silence and 64 of half strength.
    pub fn sample_vibration(history: &[Vibration], phases: &Value) -> Result<(), String> {
        let [tick, clip] = by_phase(history, phases, ["tick", "clip"])?;
        if tick.len() != 1 || tick[0].amplitude != 1.0 || tick[0].seconds >= 0.05 {
            return Err(format!("not one short full pulse: {tick:?}"));
        }
        let mut order: Vec<f64> = clip.iter().map(|v| v.amplitude).collect();
        order.dedup();
        if !near(&order, &[1.0, 0.0, HALF], 0.001) {
            return Err(format!("the amplitudes {order:?} in {clip:?}"));
        }
        let last = clip[clip.len() - 1];
        let length = last.time + last.seconds - clip[0].time;
        if !near(&[length], &[0.8], 0.06) {
            return Err(format!("the clip lasts {length} s: {clip:?}"));
        }
        Ok(())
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

    /// Checks which way the pictures took, by the lines of `shared.rs` in the DLL. Right pixels do
    /// not show it.
    pub fn travelled(log: &str, api: &str, shared: bool) -> Result<(), String> {
        let good = format!("{api} shares textures with Direct3D 11");
        let all = format!("{api} cannot share textures (");
        let find = |text: &str| log.lines().find(|line| line.contains(text));
        if shared {
            if let Some(line) = find("goes through memory") {
                return Err(format!("not every picture was shared: {line}"));
            }
            find(&good).ok_or(format!("no line \"{good}\""))?;
        } else {
            if let Some(line) = find(&good) {
                return Err(format!("a picture was shared: {line}"));
            }
            log.lines()
                .find(|line| {
                    line.contains(&all) && line.contains("every picture goes through memory")
                })
                .ok_or(format!("no line \"{all}\""))?;
        }
        Ok(())
    }

    /// The tests of the report for descriptions that the graphics API does not take, without the
    /// ending of `Game::refused`.
    pub fn refused(report: &Value) -> Vec<&str> {
        let tests = report["tests"].as_array().into_iter().flatten();
        tests
            .filter_map(|test| test["name"].as_str()?.strip_suffix(" is refused"))
            .collect()
    }

    /// Checks the file that `--measure` writes: every verdict is good or left out, and the values that
    /// one compares by eye are there.
    pub fn measurement(text: &str) -> Result<(), String> {
        let (verdicts, values) = text
            .split_once("\n# verdicts, compare line by line\n")
            .and_then(|(_, rest)| rest.split_once("\n# values, not to be compared line by line\n"))
            .ok_or_else(|| format!("not both headings: {text}"))?;
        let bad: Vec<_> = verdicts
            .lines()
            .filter(|line| !line.ends_with(" | ok") && !line.ends_with(" | left out"))
            .collect();
        if !bad.is_empty() {
            return Err(bad.join("\n"));
        }
        for key in ["trackers: sensors = {", "status: start = {"] {
            if !values.lines().any(|line| line.starts_with(key)) {
                return Err(format!("no line \"{key}\""));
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
        fn ways_of_the_pictures() {
            const SHARED: &str = "12:00:00.000 UTC ThreadId(1) info: Vulkan shares textures with \
                                  Direct3D 11\n";
            const ONE: &str = "12:00:01.000 UTC ThreadId(1) info: Vulkan cannot share a texture \
                               (vkCreateImage: -9, 64 x 64, DXGI format 28), so its picture goes \
                               through memory\n";
            const ALL: &str = "12:00:02.000 UTC ThreadId(1) info: Vulkan cannot share textures \
                               (no vkImportSemaphoreWin32HandleKHR), so every picture goes \
                               through memory\n";
            const OTHER: &str = "12:00:03.000 UTC ThreadId(1) info: ovr_Destroy\n";
            for (lines, shared, in_memory) in [
                (vec![OTHER, SHARED, OTHER], true, false),
                (vec![OTHER, ALL, OTHER], false, true),
                (vec![SHARED, ONE], false, false),
                (vec![SHARED, ALL], false, false),
                // One texture is not every texture.
                (vec![ONE], false, false),
                (vec![OTHER], false, false),
                (vec![], false, false),
            ] {
                let log = lines.concat();
                assert_eq!(travelled(&log, "Vulkan", true).is_ok(), shared, "{log}");
                assert_eq!(travelled(&log, "Vulkan", false).is_ok(), in_memory, "{log}");
                assert!(travelled(&log, "OpenGL", true).is_err(), "{log}");
            }
            let text = travelled(&[SHARED, ONE].concat(), "Vulkan", true).unwrap_err();
            assert!(text.contains("DXGI format 28"), "{text}");
        }

        #[test]
        fn refused_descriptions() {
            let report = json!({ "tests": [
                { "name": "textures: B8G8R8X8_UNORM is refused", "result": "pass" },
                { "name": "textures: BC7_UNORM", "result": "pass" },
                { "name": "depth: D24S8 is refused", "result": "pass" },
                { "name": "depth: is refused by nobody", "result": "pass" },
            ]});
            let names = ["textures: B8G8R8X8_UNORM", "depth: D24S8"];
            assert_eq!(refused(&report), names);
            assert!(refused(&json!({})).is_empty());
        }

        #[test]
        fn measurement_file() {
            let good = "\
# library 1.110.0, minor 16, d3d11
# verdicts, compare line by line
trackers: count | ok
sizes: every version | left out
# values, not to be compared line by line
trackers: count = 3
trackers: sensors = {\"eye_level\":[]}
status: start = {\"first_texture\":0.1}
";
            assert_eq!(measurement(good), Ok(()));
            for (from, to) in [
                ("count | ok", "count | expected 3, got 0"),
                ("every version | left out", "| ended with exit code 0x7"),
                ("trackers: sensors", "trackers: other"),
                ("status: start", "status: other"),
                ("# values", "values"),
            ] {
                assert!(measurement(&good.replace(from, to)).is_err(), "{to}");
            }
            assert!(measurement("").is_err());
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
        fn origins() {
            // A quarter turn to the left: "ahead" is -X and "right" is -Z.
            let origin = Pose {
                orientation: rotation(2.0 * FRAC_PI_4, 0.0),
                position: [1.0, 0.0, 3.0],
            };
            let ahead = Pose {
                position: [-1.0, 1.5, 2.0],
                ..origin
            };
            let seen = Pose {
                position: [1.0, 1.5, -2.0],
                ..IDENTITY
            };
            assert!(same_pose(seen_from(origin, ahead), seen));
            assert!(same_pose(compose(origin, seen), ahead));
            assert!(same_pose(seen_from(IDENTITY, ahead), ahead));

            for (yaw, pitch) in [(0.7, 0.2), (-2.5, -1.0), (3.1, 0.0)] {
                let head = Pose {
                    orientation: rotation(yaw, pitch),
                    position: [0.6, 1.5, -0.4],
                };
                let origin = floor_origin(head);
                assert_eq!(origin.position, [0.6, 0.0, -0.4]);
                let level = Pose {
                    orientation: rotation(0.0, pitch),
                    position: [0.0, 1.5, 0.0],
                };
                assert!(same_pose(seen_from(origin, head), level), "{yaw} {pitch}");
            }
        }

        /// An answer as the game writes it; every part of the triggers and sticks is `values`.
        fn answered(result: i32, kind: u32, buttons: u32, touches: u32, values: [f64; 2]) -> Value {
            let mut value = json!({
                "result": result, "time": 5.0, "type": kind, "buttons": buttons, "touches": touches,
            });
            for suffix in ["", "_no_deadzone", "_raw"] {
                value[format!("index_trigger{suffix}")] = json!(values);
                value[format!("hand_trigger{suffix}")] = json!([0.0, 0.0]);
                value[format!("thumbstick{suffix}")] = json!([[0.0, values[0]], [0.0, values[1]]]);
            }
            value
        }

        #[test]
        fn inputs_of_a_frame_line() {
            let hand = |buttons, touches, value| Hand {
                buttons,
                touches,
                raw: [value, 0.0, 0.0, value],
                plain: [value, 0.0, 0.0, value],
            };
            let hands = [hand(0x10_0001, 0x60, 0.5), hand(2, 0x12, 1.0)];
            let none = || answered(1002, 0, 0, 0, [0.0; 2]);
            let left = || answered(0, 1, 0x10_0100, 0x6000, [0.5, 0.0]);
            let right = || answered(0, 2, 2, 0x12, [0.0, 1.0]);
            let good = json!({
                "left": left(), "right": right(),
                "touch": answered(0, 3, 0x10_0102, 0x6012, [0.5, 1.0]),
                "remote": none(), "xbox": none(), "active": right(),
            });
            let both = hands.map(Some);
            assert_eq!(inputs(&good, both), Ok(()));
            let mut idle = good.clone();
            idle["active"] = none();
            assert_eq!(inputs(&idle, both), Ok(()));

            // One hand is missing.
            let one = json!({
                "left": none(), "right": right(), "touch": right(),
                "remote": none(), "xbox": none(), "active": none(),
            });
            assert_eq!(inputs(&one, [None, both[1]]), Ok(()));
            assert!(inputs(&one, both).unwrap_err().starts_with("left"));
            assert!(inputs(&good, [None, both[1]]).is_err());

            // One wrong number is found, wherever it is.
            for (key, part, wrong) in [
                ("left", "result", json!(1002)),
                ("left", "time", json!(0.0)),
                ("right", "touches", json!(0x32)),
                ("touch", "buttons", json!(0x102)),
                ("touch", "index_trigger", json!([0.5, 0.99])),
                ("touch", "thumbstick_raw", json!([[0.5, 0.0], [0.0, 1.0]])),
                ("remote", "type", json!(4)),
                ("xbox", "hand_trigger_no_deadzone", json!([0.0])),
                ("active", "type", json!(16)),
                ("active", "type", json!(1)),
            ] {
                let mut bad = good.clone();
                bad[key][part] = wrong;
                let text = inputs(&bad, both).unwrap_err();
                assert!(text.starts_with(key), "{key} {part}: {text}");
            }
            assert!(inputs(&Value::Null, both).is_err());
        }

        #[test]
        fn inputs_of_a_game_without_focus() {
            let touch = answered(0, 3, 0, 0, [0.0; 2]);
            let mut line = json!({
                "left": touch, "right": touch, "touch": touch,
                "remote": touch, "xbox": touch, "active": touch,
            });
            assert_eq!(inputs_without_focus(&line), Ok(()));
            line["active"] = answered(1002, 0, 0, 0, [0.0; 2]);
            assert_eq!(inputs_without_focus(&line), Ok(()));
            // Touch bits of a hand that nobody can feel
            line["touch"] = answered(0, 3, 0, 0x6060, [0.0; 2]);
            let text = inputs_without_focus(&line).unwrap_err();
            assert!(text.starts_with("touch: touches"), "{text}");
        }

        #[test]
        fn history_of_the_simulator() {
            let pulse = json!({
                "seq": 1, "time_ns": 2_500_000_000_i64,
                "amplitude": 0.5, "frequency": 320.0, "duration_ns": 12_500_000,
            });
            let stop = json!({ "seq": 2, "time_ns": 3_000_000_000_i64, "stop": true });
            let expected = [
                Vibration {
                    time: 2.5,
                    amplitude: 0.5,
                    frequency: 320.0,
                    seconds: 0.0125,
                },
                Vibration {
                    time: 3.0,
                    ..Default::default()
                },
            ];
            let read = |list: Value| history(&json!({ "history": list }));
            assert_eq!(read(json!([pulse, stop])).unwrap(), expected);
            assert_eq!(read(json!([])), Ok(Vec::new()));
            // The first entry is gone; no end; no amplitude.
            assert!(read(json!([stop])).is_err());
            for (key, wrong) in [("duration_ns", json!(null)), ("amplitude", json!(0.0))] {
                let mut bad = pulse.clone();
                bad[key] = wrong;
                assert!(read(json!([bad])).is_err(), "{key}");
            }
            assert!(history(&Value::Null).is_err());
        }

        fn pulse(time: f64, amplitude: f64, seconds: f64) -> Vibration {
            Vibration {
                time,
                amplitude,
                frequency: 320.0,
                seconds,
            }
        }

        fn stop(time: f64) -> Vibration {
            Vibration {
                time,
                ..Default::default()
            }
        }

        #[test]
        fn vibration_with_constant_values() {
            let phases = json!({ "once": [1.0, 4.0], "repeated": [4.0, 6.5], "stop": [6.5, 6.6] });
            let good = [
                pulse(1.01, 0.5, 2.5),
                pulse(4.01, 0.25, 2.5),
                pulse(5.02, 0.25, 2.5),
                pulse(6.03, 0.25, 2.5),
                stop(6.51),
            ];
            assert_eq!(constant_vibration(&good, &phases), Ok(()));

            for (i, wrong) in [
                (0, pulse(1.01, 0.5, 2.4)),
                (0, stop(1.01)),
                (2, pulse(4.5, 0.25, 2.5)),
                (3, pulse(6.03, 0.5, 2.5)),
                (4, pulse(6.51, 0.25, 2.5)),
                // Outside of every phase
                (4, stop(6.7)),
            ] {
                let mut bad = good;
                bad[i] = wrong;
                assert!(constant_vibration(&bad, &phases).is_err(), "{i} {wrong:?}");
            }
            // The one call works again after a second.
            let mut twice = good.to_vec();
            twice.insert(1, pulse(2.02, 0.5, 2.5));
            assert!(constant_vibration(&twice, &phases).is_err());
            for missing in 0..good.len() {
                let mut bad = good.to_vec();
                bad.remove(missing);
                assert!(constant_vibration(&bad, &phases).is_err(), "{missing}");
            }
            assert!(constant_vibration(&good, &Value::Null).is_err());
        }

        #[test]
        fn vibration_with_samples() {
            let phases = json!({ "tick": [1.0, 1.5], "clip": [1.5, 2.5] });
            let half = 128.0 / 255.0;
            let good = [
                pulse(1.01, 1.0, 0.0125),
                pulse(1.51, 1.0, 0.025),
                pulse(1.89, 1.0, 0.025),
                stop(1.915),
                stop(2.09),
                pulse(2.11, half, 0.025),
                pulse(2.3, half, 0.005),
            ];
            assert_eq!(sample_vibration(&good, &phases), Ok(()));

            for (i, wrong) in [
                (0, pulse(1.01, half, 0.0125)),
                (0, pulse(1.01, 1.0, 0.05)),
                (2, pulse(1.89, half, 0.025)),
                (3, pulse(1.915, half, 0.025)),
                // Too short and too long
                (6, pulse(2.2, half, 0.005)),
                (6, pulse(2.37, half, 0.025)),
            ] {
                let mut bad = good;
                bad[i] = wrong;
                assert!(sample_vibration(&bad, &phases).is_err(), "{i} {wrong:?}");
            }
            assert!(sample_vibration(&good[1..], &phases).is_err());
            assert!(sample_vibration(&good[..1], &phases).is_err());
            assert!(sample_vibration(&good[..5], &phases).is_err());
        }

        #[test]
        fn an_incomplete_frame_line_is_left_out() {
            let lines = frame_lines("{\"frame\":1}\n{\"frame\":2}\n{\"fra").unwrap();
            assert_eq!(lines.len(), 2);
            assert_eq!(frame_lines("{").unwrap(), Vec::<Value>::new());
            assert!(frame_lines("{\n").is_err());

            let last = last_frame_line("{\n{\"frame\":2}\n{\"fra");
            assert_eq!(last, Ok(Some(json!({ "frame": 2 }))));
            assert_eq!(last_frame_line("{"), Ok(None));
            assert!(last_frame_line("{\n").is_err());
        }
    }
}

/// Starts the programs in a clean folder and reads what they leave there.
#[cfg(windows)]
mod run {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::LazyLock;
    use std::time::{Duration, Instant, SystemTime};

    use oxivr_core::log::DEBUG_LOG;
    use serde_json::Value;

    use crate::trace::{self, Call};

    /// The graphics API of the game and what its driver needs.
    #[derive(Clone, Copy)]
    pub struct Graphics {
        /// A name that `--graphics` takes
        pub option: &'static str,
        pub environment: &'static [(&'static str, &'static str)],
        /// The name of the API in the log of the DLL, and whether its pictures are shared with
        /// Direct3D 11 or all go through memory. `None` for an API without another way.
        pub way: Option<(&'static str, bool)>,
    }

    impl Graphics {
        /// For a run in the folder of [`with_stand_in`]: what the stand-in loader does, see
        /// `crates/oxivr-testloader`.
        pub fn with_loader(self, mode: &'static str) -> Self {
            let environment = [self.environment, &[("OXIVR_TEST_LOADER", mode)]].concat();
            Self {
                environment: environment.leak(),
                ..self
            }
        }
    }

    pub const D3D11: Graphics = Graphics {
        option: "d3d11",
        environment: &[],
        way: None,
    };

    pub const SIGNAL_LIMIT: Duration = Duration::from_secs(60);
    const RUN_LIMIT: Duration = Duration::from_secs(180);
    const LOOK_PERIOD: Duration = Duration::from_millis(20);

    /// A Microsoft file with a signature and without any LibOVR function.
    const SIGNED_FILE: &str = r"C:\Windows\System32\vcruntime140.dll";

    /// The folder of the built programs. `OXIVR_TEST_TARGET` names it when they were built on another
    /// computer.
    pub fn target() -> &'static Path {
        static FOLDER: LazyLock<PathBuf> = LazyLock::new(|| {
            std::env::var_os("OXIVR_TEST_TARGET").map_or_else(
                || {
                    let game = Path::new(env!("CARGO_BIN_EXE_oxivr-testgame"));
                    game.parent().unwrap().to_owned()
                },
                PathBuf::from,
            )
        });
        &FOLDER
    }

    /// A computer that nobody keeps: a runner of GitHub Actions or Windows Sandbox.
    pub fn is_disposable() -> bool {
        let is = |name, value: &str| std::env::var(name).is_ok_and(|found| found == value);
        is("GITHUB_ACTIONS", "true") || is("USERNAME", "WDAGUtilityAccount")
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

    /// The empty folder for the big files of one test. Unlike `folder`, CI does not upload it.
    pub fn library_folder(name: &str) -> PathBuf {
        clean(target().join(r"e2e\library").join(name))
    }

    /// The folder of Meta's software. `ci/setup-windows.ps1` has put it into the registry.
    pub fn oculus() -> PathBuf {
        target().join(r"e2e\Oculus")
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

    /// Copies of the programs with the stand-in in the place of the OpenXR loader. All DLLs come too,
    /// because Mesa's drivers are among them. The folder has a plain name: only our own files must
    /// work in the other one.
    pub fn with_stand_in(name: &str) -> PathBuf {
        const STAND_IN: &str = "oxivr_testloader.dll";
        assert!(target().join(STAND_IN).exists(), "{STAND_IN} is missing");
        let folder = clean(target().join(r"e2e\stand-in").join(name));
        for entry in fs::read_dir(target()).unwrap() {
            let source = entry.unwrap().path();
            let file = source.file_name().unwrap().to_str().unwrap();
            let copy = match file {
                "openxr_loader.dll" => "openxr_loader_real.dll",
                STAND_IN => "openxr_loader.dll",
                "oxivr-launch.exe" | "oxivr-testgame.exe" => file,
                _ if file.ends_with(".dll") => file,
                _ => continue,
            };
            fs::copy(&source, folder.join(copy))
                .unwrap_or_else(|e| panic!("{}: {e}", source.display()));
        }
        folder
    }

    /// The file that the game asks for, in the place of Meta's file.
    pub struct Decoy(PathBuf);

    impl Decoy {
        pub fn new() -> Self {
            let folder = oculus().join(r"Support\oculus-runtime");
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join("LibOVRRT64_1.dll");
            fs::copy(SIGNED_FILE, &file).unwrap();
            Self(file)
        }

        pub fn is_unchanged(&self) -> bool {
            fs::read(&self.0).unwrap() == fs::read(SIGNED_FILE).unwrap()
        }
    }

    pub fn arguments(suite: &str, minor: u32, graphics: Graphics, folder: &Path) -> Vec<String> {
        let report = folder.join("report.json");
        [
            "--auto",
            "--suite",
            suite,
            "--minor",
            &minor.to_string(),
            "--graphics",
            graphics.option,
            "--report",
            report.to_str().unwrap(),
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// A running program. Dropping it ends the program, so a failed test leaves no game behind.
    pub struct Program {
        child: Child,
        started: Instant,
        /// On the clock of the files
        pub started_at: SystemTime,
        pub graphics: Graphics,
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
            graphics: Graphics,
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
            command.envs(graphics.environment.iter().copied());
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
            let started_at = SystemTime::now();
            let child = command
                .spawn()
                .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
            Self {
                child,
                started: Instant::now(),
                started_at,
                graphics,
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
            self.finish_within(RUN_LIMIT)
        }

        /// The limit counts from the start of the program.
        pub fn finish_within(&mut self, limit: Duration) -> (i32, Value) {
            let status = loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    break status;
                }
                if self.started.elapsed() > limit {
                    self.fail(&format!("the program still ran after {limit:?}"));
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

        /// What the DLL has logged in this run, without the log of the debug mode.
        pub fn log(&self) -> String {
            logs(self.started_at, false)
        }

        /// What the debug mode has logged in this run.
        pub fn debug_log(&self) -> String {
            logs(self.started_at, true)
        }

        /// Waits until the log of the debug mode has all these words.
        pub fn wait_for_debug_log(&mut self, words: &[&str]) {
            let started_at = self.started_at;
            for words in words {
                self.wait(&format!("{words:?} in the debug log"), SIGNAL_LIMIT, || {
                    Ok(logs(started_at, true).contains(words).then_some(()))
                });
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

    /// What the DLL has logged since this time, in the logs of the debug mode or in the others. The
    /// file name holds the process id of the game, which only the launcher knows, so the time of the
    /// file tells.
    pub fn logs(started_at: SystemTime, is_debug: bool) -> String {
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        let folder = folder.join(r"OxiVR\logs");
        fs::read_dir(&folder)
            .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
            .map(|entry| entry.unwrap())
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let changed = entry.path().metadata().and_then(|data| data.modified());
                name.starts_with("oxivr-testgame-")
                    && name.ends_with(".log")
                    && name.ends_with(DEBUG_LOG) == is_debug
                    && changed.unwrap() >= started_at
            })
            .map(|entry| read(&folder, &entry.file_name().to_string_lossy()))
            .collect()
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

    /// The validation layer was there and found no error.
    #[track_caller]
    pub fn assert_valid(folder: &Path) {
        let log = read(folder, "validation.txt");
        assert!(
            log.contains("Core Validation Layer is initialized"),
            "the validation layer was not loaded"
        );
        let errors: Vec<_> = log.lines().filter(|l| l.contains("[VALID_ERROR")).collect();
        assert!(errors.is_empty(), "{errors:#?}");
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
    use std::process::Command;

    use serde_json::json;

    use crate::run::{D3D11, Program, arguments, assert_passed, copied_programs, folder, target};

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn without_launcher_fails() {
        let folder = folder("without_launcher_fails");
        let arguments = arguments("load", 64, D3D11, &folder);
        let (code, report) =
            Program::start(target(), false, folder, &arguments, D3D11, None).finish();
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
        let mut arguments = arguments("load", 64, D3D11, &folder);
        arguments.push("--check-signature".into());
        let mut program = Program::start(target(), true, folder, &arguments, D3D11, None);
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

    /// The game behind two starter programs, one for each of `CreateProcessW` and `CreateProcessA`.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn follows_children() {
        let folder = folder("follows_children");
        let mut arguments = arguments("load", 64, D3D11, &folder);
        arguments.extend(["--starts", "2"].map(str::to_owned));
        // The report comes from the last program, so it is there only when the launcher waited.
        let (code, report) =
            Program::start(target(), true, folder, &arguments, D3D11, None).finish();

        // First, so a failed test does not leave the program behind. OxiVR is in it, but it is not
        // from the game's folder, so the launcher must not have waited for its end.
        let id = report["samples"]["left_running"].to_string();
        let end = Command::new("taskkill")
            .args(["/PID", &id, "/F"])
            .output()
            .unwrap();
        assert!(end.status.success(), "process {id} has ended: {end:?}");

        assert_passed(&report);
        assert_eq!(code, 0);
        let path = Path::new(report["library"]["path"].as_str().unwrap());
        assert_eq!(path.file_name().unwrap(), "oxivr.dll");
        let mut tests = report["tests"].as_array().unwrap().iter();
        let child = tests.find(|test| test["name"] == "starts: exit code of a 32-bit program");
        assert_eq!(child.expect("a test of the 32-bit program")["actual"], "7");
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn unicode_path_and_quotes() {
        const NAME: &str = "unicode_path_and_quotes";
        let (programs, folder) = (copied_programs(NAME), folder(NAME));
        let mut arguments = arguments("load", 64, D3D11, &folder);
        // Only a launcher that passes the command line on unchanged keeps all of these.
        for text in ["two words", "say \"hi\"", "C:\\dir with space\\"] {
            arguments.extend(["--echo", text].map(str::to_owned));
        }
        let (code, report) =
            Program::start(&programs, true, folder, &arguments, D3D11, None).finish();
        assert_passed(&report);
        assert_eq!(code, 0);
        assert_eq!(report["arguments"], json!(arguments));
        let path = Path::new(report["library"]["path"].as_str().unwrap());
        assert_eq!(path.parent(), Some(programs.as_path()));
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
    fn no_vc_runtime_needed() {
        for file in ["oxivr.dll", "oxivr-launch.exe", "oxivr-app.exe"] {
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
    use std::time::{Duration, Instant};

    use oxivr_core::abi::{self, CONTROLLER_RTOUCH, CONTROLLER_TOUCH, FovPort, Quatf};
    use oxivr_core::names::DEBUG;
    use oxivr_core::optics;
    use serde_json::Value;

    use crate::control::Control;
    use crate::judge::{
        self, Hand, IDENTITY, compose, list, near, pose, same_pose, seen_from, tangents,
    };
    use crate::run::{
        D3D11, Graphics, Program, SIGNAL_LIMIT, arguments, assert_passed, assert_valid, calls,
        copied_programs, folder, logs, read, target, with_stand_in,
    };
    use crate::screen;
    use crate::trace::{self, Call};

    /// The angles are the tangents 1.20, 0.95, 1.10 and 1.15 for the left eye; the right eye is
    /// its mirror image. Small eyes keep the software renderer fast. The empty `extensions` line
    /// switches off every optional extension. The play area is wider than deep.
    pub const DEVICE: &str = "\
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
play_area_m=3x2.5
extensions=
";

    /// The one of `DEVICE`
    pub const PLAY_AREA: Option<[f64; 2]> = Some([3.0, 2.5]);

    /// How long a hidden or stopped time lasts, so that the status poll of the game must see it.
    const HOLD: Duration = Duration::from_secs(1);

    /// The rules for every run on the simulator. Returns the trace.
    #[track_caller]
    fn assert_clean(program: &Program, code: i32, allowed: &[&str]) -> Vec<Call> {
        let calls = calls(&program.folder);
        let broken = trace::audit(&calls, allowed);
        assert!(broken.is_empty(), "{broken:#?}");
        assert_valid(&program.folder);
        if let Some((api, shared)) = program.graphics.way {
            judge::travelled(&program.log(), api, shared).unwrap();
        }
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
        graphics: Graphics,
        device: &str,
        allowed: &[&str],
    ) -> (Value, Vec<Call>) {
        let folder = folder(name);
        let arguments = arguments(suite, minor, graphics, &folder);
        let device = Some(device);
        let mut program = Program::start(programs, true, folder, &arguments, graphics, device);
        let (code, report) = program.finish();
        assert_passed(&report);
        let calls = assert_clean(&program, code, allowed);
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
    fn assert_pose(what: &str, actual: judge::Pose, expected: judge::Pose) {
        assert!(
            same_pose(actual, expected),
            "{what}: {actual:?} is not {expected:?}"
        );
    }

    /// `play_area` is width and depth in metres; it replaces the one of `DEVICE`.
    pub fn core(
        name: &str,
        programs: &Path,
        minor: u32,
        graphics: Graphics,
        refresh_rate: f64,
        play_area: Option<[f64; 2]>,
    ) {
        let room = play_area.map_or("0".to_owned(), |[width, depth]| format!("{width}x{depth}"));
        let device = DEVICE
            .replace("=90", &format!("={refresh_rate}"))
            .replace("=3x2.5", &format!("={room}"));
        let (report, calls) = run(name, programs, "core", minor, graphics, &device, &[]);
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
        match play_area {
            Some(size) => assert_near("play area", &list::<2>(&samples["boundary"]), &size, 0.001),
            // Null, and not only absent
            None => assert_eq!(samples.get("boundary"), Some(&Value::Null)),
        }
        let luid = &report["adapter"]["luid"];
        let part = |key: &str| luid[key].as_i64().unwrap() as u32;
        assert_eq!(trace::adapter(&calls), Some((part("high"), part("low"))));
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_3() {
        core("core_minor_3", target(), 3, D3D11, 72.0, None);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_16() {
        core("core_minor_16", target(), 16, D3D11, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_20() {
        core("core_minor_20", target(), 20, D3D11, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_24() {
        core("core_minor_24", target(), 24, D3D11, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_37() {
        core("core_minor_37", target(), 37, D3D11, 90.0, PLAY_AREA);
    }

    /// Also loads the OpenXR loader through a path that no Windows code page can hold.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn core_minor_64() {
        const NAME: &str = "core_minor_64";
        core(NAME, &copied_programs(NAME), 64, D3D11, 90.0, PLAY_AREA);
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
    pub fn run_picture(name: &str, minor: u32, graphics: Graphics) -> Value {
        let device = DEVICE.replace("extensions=", "extensions=XR_KHR_visibility_mask");
        let (report, calls) = run(name, target(), "picture", minor, graphics, &device, &[]);
        assert_one_layer(&calls);
        report
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn picture() {
        let report = run_picture("picture", 64, D3D11);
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
        run_picture("picture_minor_24", 24, D3D11);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn stale_index() {
        run(
            "stale_index",
            target(),
            "stale-index",
            37,
            D3D11,
            DEVICE,
            &[],
        );
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn no_headset() {
        let device = format!("{DEVICE}headset=0\n");
        let allowed = ["ERROR_FORM_FACTOR_UNAVAILABLE"];
        run(
            "no_headset",
            target(),
            "no-headset",
            64,
            D3D11,
            &device,
            &allowed,
        );
    }

    /// The runtime does not know the floor. The device has a play area, but nobody can tell where.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn no_floor() {
        const NAME: &str = "no_floor";
        let (programs, graphics) = (with_stand_in(NAME), D3D11.with_loader("no-floor"));
        let (report, _) = run(NAME, &programs, "core", 37, graphics, DEVICE, &[]);
        let samples = &report["samples"];
        let [floor, eye]: [[f64; 3]; 2] =
            ["floor_level", "eye_level"].map(|origin| list(&samples["head"][origin]));
        // The height that LibOVR takes for a player whom it does not know
        assert_near("head height", &[floor[1] - eye[1]], &[1.675], 0.001);
        // Null, and not only absent
        assert_eq!(samples.get("boundary"), Some(&Value::Null));
    }

    /// The stand-in loader takes the session or the whole runtime away in the middle of a suite.
    /// `first_code` is what the call gave that noticed it.
    #[track_caller]
    pub fn run_loss(name: &str, suite: &str, mode: &'static str, graphics: Graphics, code: i32) {
        let (programs, graphics) = (with_stand_in(name), graphics.with_loader(mode));
        let (report, _) = run(name, &programs, suite, 64, graphics, DEVICE, &[]);
        assert_eq!(report["samples"]["first_code"], code);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn session_lost() {
        let code = abi::ERROR_DISPLAY_LOST;
        run_loss("session_lost", "session-lost", "session", D3D11, code);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn runtime_gone() {
        let code = abi::ERROR_SERVICE_ERROR;
        run_loss("runtime_gone", "runtime-gone", "instance", D3D11, code);
    }

    /// The runtime announces its end, and its calls go on.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn runtime_going() {
        let code = abi::ERROR_DISPLAY_LOST;
        let suite = "runtime-gone-shutdown";
        run_loss("runtime_going", suite, "event", D3D11, code);
    }

    /// The trace is not checked: a process per group writes into the one file, each with its own
    /// clock and handles. `core_minor_16` checks it for the same groups.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn measure() {
        let folder = folder("measure");
        let [file, report] = ["measured.txt", "report.json"].map(|name| folder.join(name));
        let arguments = [
            "--measure",
            file.to_str().unwrap(),
            "--minor",
            "16",
            "--report",
            report.to_str().unwrap(),
        ]
        .map(str::to_owned);
        let device = Some(DEVICE);
        let mut program = Program::start(target(), true, folder, &arguments, D3D11, device);
        let (code, report) = program.finish_within(Duration::from_secs(300));
        // Each group ran to its end.
        assert_passed(&report);
        judge::measurement(&read(&program.folder, "measured.txt")).unwrap();
        assert_valid(&program.folder);
        assert_eq!(code, 0);
    }

    /// Where the suite `follow` writes its frame lines.
    const FRAME_FILE: &str = "report.json.frames.jsonl";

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
        fn start(name: &str, suite: &str, minor: u32, graphics: Graphics, device: &str) -> Self {
            let mut driver = Self::launch(name, suite, minor, graphics, device);
            driver.wait_for_frames(10);
            driver
        }

        /// Starts the suite and waits only for the control API.
        fn launch(name: &str, suite: &str, minor: u32, graphics: Graphics, device: &str) -> Self {
            let folder = folder(name);
            let mut arguments = arguments(suite, minor, graphics, &folder);
            // Far above the work of a driver, and below the limit of a run.
            arguments.extend(["--seconds", "150"].map(str::to_owned));
            let device = Some(device);
            let mut program = Program::start(target(), true, folder, &arguments, graphics, device);
            let file = program.folder.join("control.txt");
            let limit = Duration::from_secs(30);
            let address = program.wait("an address in control.txt", limit, || {
                let text = fs::read_to_string(&file).unwrap_or_default();
                Ok(text.trim().parse().ok())
            });
            Self {
                program,
                control: Control { address },
            }
        }

        /// Waits until the suite says where it is. No line of its report has the same words.
        #[track_caller]
        fn wait_for_words(&mut self, words: &str) {
            let folder = self.program.folder.clone();
            self.program.wait(words, SIGNAL_LIMIT, || {
                Ok(read(&folder, "output.txt").contains(words).then_some(()))
            });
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

        /// The game sends no frame for half a second, many times its rhythm.
        #[track_caller]
        fn wait_for_stillness(&mut self) {
            let control = &self.control;
            let (mut last, mut since) = (None, Instant::now());
            let signal = "half a second without a frame";
            self.program.wait(signal, SIGNAL_LIMIT, || {
                let shown = Some(frames_shown(&control.session()?));
                if shown != last {
                    (last, since) = (shown, Instant::now());
                }
                Ok((since.elapsed() >= Duration::from_millis(500)).then_some(()))
            });
        }

        /// Standby: the session has ended and does not start again.
        #[track_caller]
        fn stop(&mut self) {
            self.control.limit("IDLE").unwrap();
            self.wait_for_session("IDLE and not running", |session| {
                session["state"] == "IDLE" && session["running"] == false
            });
        }

        /// Two long stops, and one after which `READY` comes in the same `xrEndSession` call.
        #[track_caller]
        fn stop_three_times(&mut self) {
            for _ in 0..2 {
                self.stop();
                std::thread::sleep(HOLD);
                self.control.limit("FOCUSED").unwrap();
                self.wait_for_picture();
            }
            self.control.limit("RESTART").unwrap();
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
            let text = read(&self.program.folder, FRAME_FILE);
            judge::frame_lines(&text).unwrap()
        }

        /// Runs a script and gives back the last frame line. The game writes a line before it ends
        /// the frame, so this line belongs to a frame after the last change.
        #[track_caller]
        fn script(&self, source: &str) -> Value {
            self.control.script(source).unwrap();
            let text = read(&self.program.folder, FRAME_FILE);
            judge::last_frame_line(&text)
                .unwrap()
                .expect("a frame line")
        }

        /// Waits until the last frame line is the one that is looked for.
        #[track_caller]
        fn wait_for_line(&mut self, signal: &str, seen: impl Fn(&Value) -> bool) -> Value {
            let folder = self.program.folder.clone();
            self.program.wait(signal, SIGNAL_LIMIT, || {
                let line = judge::last_frame_line(&read(&folder, FRAME_FILE))?;
                Ok(line.filter(&seen))
            })
        }

        /// The user that the simulator reports.
        #[track_caller]
        fn user(&self) -> Value {
            self.control.session().unwrap()["user"].take()
        }

        /// Closes the headset; the game must leave through `ShouldQuit`. Returns the report and
        /// the calls of the game session.
        #[track_caller]
        fn close(self) -> (Value, Vec<Call>) {
            let (report, calls) = self.close_allowing(&[]);
            (report, trace::game_session(&calls))
        }

        /// The same for a run that may contain these results. Returns the whole trace.
        #[track_caller]
        fn close_allowing(mut self, allowed: &[&str]) -> (Value, Vec<Call>) {
            self.control.close().unwrap();
            let (code, report) = self.program.finish();
            assert_passed(&report);
            assert_eq!(
                report["ended_by"], "should_quit",
                "the driver was too slow or ShouldQuit never came"
            );
            let calls = assert_clean(&self.program, code, allowed);
            (report, calls)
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
        let mut driver = Driver::start("visible_gated_default", "visible-gated", 64, D3D11, DEVICE);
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
        let mut driver = Driver::start("visible_gated_hidden", "visible-gated", 64, D3D11, DEVICE);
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
        let mut driver = Driver::start(
            "visible_gated_interrupted",
            "visible-gated",
            64,
            D3D11,
            DEVICE,
        );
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
        let mut driver = Driver::start(
            "always_sending_interrupted",
            "always-sending",
            64,
            D3D11,
            DEVICE,
        );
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

    /// `DEVICE` with a sensor that sees whether somebody wears it.
    fn with_presence() -> String {
        DEVICE.replace("extensions=", "extensions=XR_EXT_user_presence")
    }

    /// A game that waits for `HmdMounted` starts its session again while nobody wears the headset,
    /// sends the first frame, which the runtime needs, and then waits for the player.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn mounted_gated() {
        let device = with_presence();
        let mut driver = Driver::start("mounted_gated", "visible-gated", 64, D3D11, &device);
        driver.control.presence(false).unwrap();
        driver.wait_for_stillness();
        driver.stop();
        driver.control.limit("FOCUSED").unwrap();
        // Only the first frame that ends leads there.
        driver.wait_for_session("VISIBLE", |session| session["state"] == "VISIBLE");
        driver.wait_for_stillness();
        driver.control.presence(true).unwrap();
        driver.wait_for_picture();
        driver.wait_for_frames(100);
        let (_, game) = driver.close();
        assert_starts(&game, 2);
    }

    /// The headset goes away twice in one run of the game; `loss.rs` of the test game tells what the
    /// lines mean.
    #[track_caller]
    pub fn run_display_lost(name: &str, graphics: Graphics) {
        // Not `start`: this suite waits by itself until we act.
        let device = with_presence();
        let mut driver = Driver::launch(name, "display-lost", 64, graphics, &device);

        driver.wait_for_words("loss 1: blocked");
        driver.control.presence(false).unwrap();
        // Later the runtime tells nobody any more that the headset is off.
        driver.wait_for_words("loss 1: headset off");
        driver.control.device("headset=0").unwrap();
        driver.control.limit("LOSS_PENDING").unwrap();
        driver.wait_for_words("loss 1: waiting for the headset");
        driver.control.device("headset=1").unwrap();
        driver.wait_for_words("loss 1: put the headset on");
        driver.control.presence(true).unwrap();

        driver.wait_for_words("loss 2: blocked");
        // Another headset, which only the next session shows
        let other = "default_refresh=72\neye_width=640\nheadset=0";
        driver.control.device(other).unwrap();
        driver.control.limit("LOSS_PENDING").unwrap();
        driver.wait_for_words("loss 2: no headset yet");
        driver.control.device("headset=1").unwrap();
        driver.wait_for_words("loss 2: over");

        let (report, _) = driver.close_allowing(&["ERROR_FORM_FACTOR_UNAVAILABLE"]);
        let sessions = &report["samples"]["sessions"];
        for (i, expected) in [[90.0, 1024.0, 512.0], [72.0, 1280.0, 512.0]]
            .iter()
            .enumerate()
        {
            let rate = sessions[i]["refresh_rate"].as_f64().unwrap_or(f64::NAN);
            let [width, height] = list(&sessions[i]["resolution"]);
            assert_near(
                "refresh rate and size",
                &[rate, width, height],
                expected,
                0.01,
            );
        }
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn display_lost() {
        run_display_lost("display_lost", D3D11);
    }

    /// All status bits: orientation and position, valid and tracked
    const ALL: u64 = 0xF;

    /// LibOVR's hand for the aim pose of the simulator.
    fn hand_of(aim: judge::Pose) -> judge::Pose {
        let behind = judge::Pose {
            position: [0.0, 0.0, 0.055],
            ..IDENTITY
        };
        compose(aim, behind)
    }

    /// Both hands of the line in `ovr_GetTrackingState` and `ovr_GetDevicePoses`; `None` is a hand
    /// that is not located. `result` is the one of `ovr_GetDevicePoses`.
    #[track_caller]
    fn assert_hands(line: &Value, poses: [Option<judge::Pose>; 2], result: i32, controllers: u32) {
        for (hand, expected) in poses.into_iter().enumerate() {
            let state = &line["hands"][hand];
            let status = expected.map_or(0, |_| ALL);
            assert_eq!(state["status"], status, "{line:#}");
            let expected = expected.unwrap_or(IDENTITY);
            assert_pose("hand", pose(&state["pose"]), expected);
            let device = &line["device_poses"]["poses"][hand]["pose"];
            assert_pose("ovr_GetDevicePoses", pose(device), expected);
        }
        assert_eq!(line["device_poses"]["result"], result, "{line:#}");
        assert_eq!(line["controllers"], controllers, "{line:#}");
    }

    /// The last picture that the runtime got has the eye poses of the simulator. `origin` is the
    /// floor origin of the game in STAGE.
    #[track_caller]
    fn last_views(driver: &Driver, origin: judge::Pose) -> Vec<trace::View> {
        let calls = calls(&driver.program.folder);
        let end = *trace::shown(&calls).last().expect("a shown frame");
        let views = trace::views(end).unwrap();
        assert_eq!(views.len(), 2, "{end:?}");
        let user = driver.user();
        for (eye, view) in views.iter().enumerate() {
            let actual = judge::Pose {
                orientation: view.orientation,
                position: view.position,
            };
            let expected = seen_from(origin, pose(&user["eyes"][eye]));
            assert_pose("eye", actual, expected);
        }
        views
    }

    /// The head and the hands of the line and the last picture are where the simulator has the user.
    /// `origin` is the origin of the game in STAGE, where the numbers of the user are.
    #[track_caller]
    fn assert_seen(driver: &Driver, line: &Value, origin: judge::Pose) {
        let user = driver.user();
        let seen = |value: &Value| seen_from(origin, pose(value));
        assert_eq!(line["head"]["status"], ALL, "{line:#}");
        assert_pose("head", pose(&line["head"]["pose"]), seen(&user["head"]));
        let hands = [0, 1].map(|side| {
            let aim = seen(&user["controllers"][side]["aim"]);
            Some(hand_of(aim))
        });
        assert_hands(line, hands, abi::SUCCESS, CONTROLLER_TOUCH);
        last_views(driver, origin);
    }

    /// The angles of both views are the FOV that the game got in this line. Returns its tangents.
    #[track_caller]
    fn assert_angles(views: &[trace::View], line: &Value) -> [[f64; 4]; 2] {
        let fovs = [0, 1].map(|eye| tangents(&line["eyes"][eye]["fov"]));
        for (view, [up, down, left, right]) in views.iter().zip(fovs) {
            let angles = [-left.atan(), right.atan(), up.atan(), -down.atan()];
            assert_near("angles", &view.angles, &angles, 0.001);
        }
        fovs
    }

    /// The script command that puts a controller down.
    fn put(name: &str, aim: judge::Pose) -> String {
        format!(
            "put(\"{name}\", #{{position: {:?}, orientation: {:?}}});",
            aim.position, aim.orientation
        )
    }

    /// Two places for the controllers.
    const AIMS: [judge::Pose; 2] = [
        judge::Pose {
            orientation: [0.0, 0.6, 0.0, 0.8],
            position: [-0.25, 1.2, -0.5],
        },
        judge::Pose {
            orientation: [0.28, 0.0, 0.0, 0.96],
            position: [0.3, 1.1, -0.4],
        },
    ];

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn poses_and_picture() {
        let driver = Driver::start("poses_and_picture", "follow", 64, D3D11, DEVICE);

        // Still poses
        let line = driver.script(&format!(
            "head(#{{position: [0.2, 1.5, -0.3], yaw: 0.5, pitch: 0.2}}); {} {} frames(3);",
            put("left", AIMS[0]),
            put("right", AIMS[1])
        ));
        let hands = AIMS.map(|aim| Some(hand_of(aim)));
        let head = pose(&driver.user()["head"]);
        assert_near("head", &head.position, &[0.2, 1.5, -0.3], 0.001);
        assert_pose("head", pose(&line["head"]["pose"]), head);
        assert_eq!(line["head"]["status"], ALL);
        assert_hands(&line, hands, abi::SUCCESS, CONTROLLER_TOUCH);
        for state in [&line["head"], &line["hands"][0], &line["hands"][1]] {
            for key in ["linear_velocity", "angular_velocity"] {
                let velocity: [f64; 3] = list(&state[key]);
                assert_near(key, &velocity, &[0.0; 3], 1e-4);
            }
        }

        // What the runtime got: finds wrong FOV signs, swapped eyes and a lost eye pose.
        let fovs = assert_angles(&last_views(&driver, IDENTITY), &line);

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
        assert_hands(&line, [None; 2], abi::SUCCESS_DEVICE_UNAVAILABLE, 0);
        let line = driver.script("hands(false); frames(5);");
        assert_hands(&line, hands, abi::SUCCESS, CONTROLLER_TOUCH);

        // Focus lost. XRMimic still locates the hand spaces here, so this tests the DLL's rule. The
        // controllers stay connected.
        let status = |line: &Value| {
            ["input_focus", "overlay_present", "visible"].map(|key| line["status"][key].as_i64())
        };
        let line = driver.script("presence(false); frames(5);");
        assert_eq!(status(&line), [0, 1, 1].map(Some));
        assert_hands(&line, [None; 2], abi::SUCCESS, CONTROLLER_TOUCH);
        let line = driver.script("presence(true); frames(5);");
        assert_eq!(status(&line), [1, 0, 1].map(Some));
        assert_hands(&line, hands, abi::SUCCESS, CONTROLLER_TOUCH);

        driver.close();
    }

    /// No finger is near: pointing and thumb up.
    const OPEN: u32 = abi::TOUCH_RINDEX_POINTING | abi::TOUCH_RTHUMB_UP;

    /// A controller in a hand that uses nothing.
    const RESTING: Hand = Hand {
        buttons: 0,
        touches: OPEN,
        raw: [0.0; 4],
        plain: [0.0; 4],
    };

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn controls() {
        // Bits of the right hand, also for the left one.
        const POINTING: u32 = abi::TOUCH_RINDEX_POINTING;
        const THUMB_UP: u32 = abi::TOUCH_RTHUMB_UP;
        const TRIGGER: u32 = abi::TOUCH_RINDEX_TRIGGER;
        const STICK: u32 = abi::TOUCH_RTHUMB;
        let press = |buttons, touches| Hand {
            buttons,
            touches,
            ..RESTING
        };
        let analog = |touches, raw, plain| Hand {
            buttons: 0,
            touches,
            raw,
            plain,
        };
        let cases = [
            // Each input alone
            (
                "trigger: 0.5",
                analog(
                    TRIGGER | THUMB_UP,
                    [0.5, 0.0, 0.0, 0.0],
                    [0.51351, 0.0, 0.0, 0.0],
                ),
            ),
            (
                "squeeze: 0.7",
                analog(OPEN, [0.0, 0.7, 0.0, 0.0], [0.0, 0.72973, 0.0, 0.0]),
            ),
            (
                "thumbstick: [0.3, -0.4]",
                analog(
                    STICK | POINTING,
                    [0.0, 0.0, 0.3, -0.4],
                    [0.0, 0.0, 0.285, -0.38],
                ),
            ),
            (
                "thumbstick_click: true",
                press(abi::BUTTON_RTHUMB, STICK | POINTING),
            ),
            (
                "button_lower: true",
                press(abi::BUTTON_A, abi::TOUCH_A | POINTING),
            ),
            (
                "button_upper: true",
                press(abi::BUTTON_B, abi::TOUCH_B | POINTING),
            ),
            ("menu: true", press(abi::BUTTON_ENTER, OPEN)),
            ("trigger_touch: true", press(0, TRIGGER | THUMB_UP)),
            ("thumbstick_touch: true", press(0, STICK | POINTING)),
            (
                "thumbrest_touch: true",
                press(0, abi::TOUCH_RTHUMB_REST | POINTING),
            ),
            (
                "button_lower_touch: true",
                press(0, abi::TOUCH_A | POINTING),
            ),
            (
                "button_upper_touch: true",
                press(0, abi::TOUCH_B | POINTING),
            ),
            // Dead zones and the far ends
            (
                "trigger: 0.02, squeeze: 0.02, thumbstick: [0.04, 0.0]",
                analog(TRIGGER | THUMB_UP, [0.02, 0.02, 0.04, 0.0], [0.0; 4]),
            ),
            (
                "trigger: 0.96, squeeze: 0.96, thumbstick: [0.0, 0.98]",
                analog(
                    TRIGGER | STICK,
                    [0.96, 0.96, 0.0, 0.98],
                    [1.0, 1.0, 0.0, 0.98],
                ),
            ),
            // All together
            (
                "trigger: 1.0, squeeze: 1.0, thumbstick: [-1.0, 0.0], thumbstick_click: true, \
                 button_lower: true, button_upper: true, menu: true, trigger_touch: true, \
                 thumbstick_touch: true, thumbrest_touch: true, button_lower_touch: true, \
                 button_upper_touch: true",
                Hand {
                    buttons: abi::BUTTON_A | abi::BUTTON_B | abi::BUTTON_RTHUMB | abi::BUTTON_ENTER,
                    touches: abi::TOUCH_A | abi::TOUCH_B | STICK | abi::TOUCH_RTHUMB_REST | TRIGGER,
                    raw: [1.0, 1.0, -1.0, 0.0],
                    plain: [1.0, 1.0, -1.0, 0.0],
                },
            ),
        ];
        let mut driver = Driver::start("controls", "follow", 64, D3D11, DEVICE);
        let assert_inputs = |line: &Value, hands: [Option<Hand>; 2]| {
            if let Err(text) = judge::inputs(&line["input"], hands) {
                panic!("{hands:?}: {text}");
            }
        };
        assert_inputs(&driver.script("frames(3);"), [Some(RESTING); 2]);
        for (side, name) in ["left", "right"].into_iter().enumerate() {
            for (held, mut hand) in cases {
                if side == 1 {
                    // Its menu button belongs to the system.
                    hand.buttons &= !abi::BUTTON_ENTER;
                }
                let line = driver.script(&format!(
                    "release(\"{name}\"); controller(\"{name}\", #{{{held}}}); frames(3);"
                ));
                let mut hands = [Some(RESTING); 2];
                hands[side] = Some(hand);
                assert_inputs(&line, hands);
            }
            let line = driver.script(&format!("release(\"{name}\"); frames(3);"));
            assert_inputs(&line, [Some(RESTING); 2]);
        }

        // One controller is off, the other one still works.
        let user = driver.user();
        let hands = [0, 1].map(|side| Some(hand_of(pose(&user["controllers"][side]["aim"]))));
        let button = press(abi::BUTTON_A, abi::TOUCH_A | POINTING);
        let line = driver.script(
            "controller(\"left\", #{disconnected: true}); \
             controller(\"right\", #{button_lower: true}); frames(5);",
        );
        assert_inputs(&line, [None, Some(button)]);
        let missing = abi::SUCCESS_DEVICE_UNAVAILABLE;
        assert_hands(&line, [None, hands[1]], missing, CONTROLLER_RTOUCH);

        // Out of sight, a controller has no pose, but its buttons work.
        let line = driver.script(
            "release(\"left\"); release(\"right\"); \
             controller(\"left\", #{hand_hidden: true, button_lower: true}); frames(5);",
        );
        assert_inputs(&line, [Some(button), Some(RESTING)]);
        assert_hands(&line, [None, hands[1]], abi::SUCCESS, CONTROLLER_TOUCH);

        // The trigger is held while the focus goes and comes back.
        let pulled = analog(
            TRIGGER | THUMB_UP,
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
        );
        let line =
            driver.script("release(\"left\"); controller(\"right\", #{trigger: 1.0}); frames(5);");
        assert_inputs(&line, [Some(RESTING), Some(pulled)]);
        assert_hands(&line, hands, abi::SUCCESS, CONTROLLER_TOUCH);
        let line = driver.script("presence(false); frames(5);");
        judge::inputs_without_focus(&line["input"]).unwrap();
        assert_hands(&line, [None; 2], abi::SUCCESS, CONTROLLER_TOUCH);
        let line = driver.script("presence(true); frames(5);");
        assert_inputs(&line, [Some(RESTING), Some(pulled)]);

        // The active controller. `assert_inputs` has checked that its answer fits its type.
        let active = |line: &Value| line["input"]["active"]["type"].as_u64();
        let idle = "release(\"left\"); release(\"right\"); frames(3);";
        driver.script(idle);
        let line = driver.wait_for_line("idle hands", |line| active(line) == Some(0));
        assert_inputs(&line, [Some(RESTING); 2]);
        // A button works at once, for one hand and then for both.
        let line = driver.script("controller(\"right\", #{button_lower: true}); frames(3);");
        assert_inputs(&line, [Some(RESTING), Some(button)]);
        assert_eq!(active(&line), Some(2));
        let line = driver.script("controller(\"left\", #{button_lower: true}); frames(3);");
        assert_inputs(&line, [Some(button); 2]);
        assert_eq!(active(&line), Some(3));
        driver.script(idle);
        driver.wait_for_line("idle hands again", |line| active(line) == Some(0));
        // A touch needs some time.
        driver.script("controller(\"left\", #{trigger_touch: true}); frames(3);");
        let line = driver.wait_for_line("a touched left hand", |line| active(line) == Some(1));
        assert_inputs(&line, [Some(press(0, TRIGGER | THUMB_UP)), Some(RESTING)]);

        // Nobody has switched the debug mode on.
        assert_eq!(driver.program.debug_log(), "");
        driver.close();
    }

    /// The harness starts the game by its path, so this variable counts.
    const D3D11_DEBUG: Graphics = Graphics {
        environment: &[(DEBUG, "1")],
        ..D3D11
    };

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn debug_mode() {
        let mut driver = Driver::start("debug_mode", "follow", 64, D3D11_DEBUG, DEVICE);
        driver.script("controller(\"right\", #{trigger: 0.5, thumbrest_touch: true}); frames(3);");
        let version = concat!(" debug: OxiVR: ", env!("CARGO_PKG_VERSION"), ", ");
        driver.program.wait_for_debug_log(&[
            version,
            "interaction profile: left /interaction_profiles/",
            "rest_touch: true",
            "ovr_GetInputState 0x",
            "texture chain: 0x",
            " layers: ",
            "picture of eye 1: ",
            "xrLocateViews: ",
            "xrLocateSpace Head: flags ",
            "xrWaitFrame: should render true, period ",
            "xrWaitFrame = 0: ",
            "ovr_WaitToBeginFrame = 0: ",
            "ovr_BeginFrame = 0: ",
            "ovr_EndFrame = 0: ",
            // A whole second with the held trigger, so also one of the same scene.
            "xrGetActionState right index_trigger: 0.500 to 0.500",
        ]);
        // No text of ours changes in every frame. Many long calls are the noise of the computer.
        let log = driver.program.debug_log();
        let mut rows = log.lines().filter(|row| !row.starts_with("  long "));
        let flood = rows.find(|row| row.contains("more changes, now"));
        assert_eq!(flood, None);
        let log = driver.program.log();
        assert!(log.contains("the debug mode is on"), "{log}");
        assert!(!log.contains(" debug: OxiVR"), "{log}");

        let started_at = driver.program.started_at;
        driver.close();
        // The last summary is only queued when the game ends.
        for row in ["\n  ovr_Shutdown: 1x, ", "\n  xrDestroyInstance = 0: 1x, "] {
            screen::wait(&format!("{row:?} in the debug log"), || {
                logs(started_at, true).contains(row).then_some(())
            });
        }
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn vibration() {
        let mut driver = Driver::start("vibration", "vibrate", 64, D3D11_DEBUG, DEVICE);
        driver.wait_for_session("the end of the clip", |session| {
            let right = &session["haptics"][1];
            let last = right["history"].as_array().and_then(|list| list.last());
            last.and_then(|entry| entry["amplitude"].as_f64())
                .is_some_and(|amplitude| near(&[amplitude], &[judge::HALF], 0.01))
                && right["amplitude"] == 0.0
        });
        // A late frame may leave a gap in the clip. These frames are longer than its last part, so
        // after them it is really over.
        let shown = frames_shown(&driver.control.session().unwrap());
        driver.wait_for_frames(shown + 30);
        let haptics = driver.control.session().unwrap()["haptics"].take();
        let started_at = driver.program.started_at;
        let (report, _) = driver.close();
        let phases = &report["samples"]["vibration"];
        let [left, right] = [0, 1].map(|hand| judge::history(&haptics[hand]).unwrap());
        judge::constant_vibration(&left, phases).unwrap();
        judge::sample_vibration(&right, phases).unwrap();
        let log = logs(started_at, true);
        for (what, highest) in [("samples", " to 256.000"), ("strength", " to 255.000")] {
            let name = format!("  ovr_SubmitControllerVibration 0x2 {what}: ");
            let mut rows = log.lines().filter(|row| row.starts_with(&name));
            assert!(rows.any(|row| row.ends_with(highest)), "{name}{highest}");
        }
    }

    /// The player recenters in the system menu while the game uses the floor origin.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn recenter() {
        let driver = Driver::start("recenter", "follow", 64, D3D11, DEVICE);
        let assert_seen = |line: &Value, origin| assert_seen(&driver, line, origin);
        // The head is in the middle, and only its pitch is left.
        let assert_centred = |line: &Value, height: f64, pitch: f64| {
            let (x, w) = (pitch / 2.0).sin_cos();
            let expected = judge::Pose {
                orientation: [x, 0.0, 0.0, w],
                position: [0.0, height, 0.0],
            };
            assert_pose("centred head", pose(&line["head"]["pose"]), expected);
        };

        let line = driver.script(&format!(
            "head(#{{position: [0.6, 1.5, -0.4], yaw: 0.7, pitch: 0.2}}); {} {} frames(3);",
            put("left", AIMS[0]),
            put("right", AIMS[1])
        ));
        assert_seen(&line, IDENTITY);
        let origin = judge::floor_origin(pose(&driver.user()["head"]));

        // Only LOCAL moves, so the numbers of the user stay.
        let line = driver.script("recenter(); frames(5);");
        assert_seen(&line, origin);
        assert_centred(&line, 1.5, 0.2);

        // The origin stays where it was put.
        let line =
            driver.script("head(#{position: [-0.3, 1.6, 0.2], yaw: -0.4, pitch: 0.2}); frames(3);");
        assert_seen(&line, origin);

        // LOCAL and STAGE move to the same place, so the numbers of the user move too. Whoever adds
        // the change of LOCAL to the one of STAGE is wrong here.
        let line = driver.script("recenter(#{stage: true}); frames(5);");
        assert_seen(&line, IDENTITY);
        assert_centred(&line, 1.6, 0.2);

        driver.close();
    }

    /// The player takes the headset off, opens the menu, and the headset goes to standby. The game
    /// stands where the player recentered, and that place must stay.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn taken_off() {
        let mut driver = Driver::start("taken_off", "follow", 64, D3D11, &with_presence());
        let status = |line: &Value| {
            let keys = [
                "visible",
                "present",
                "mounted",
                "input_focus",
                "overlay_present",
            ];
            keys.map(|key| line["status"][key].as_i64().unwrap_or(-1))
        };
        driver.script("head(#{position: [0.6, 1.5, -0.4], yaw: 0.7, pitch: 0.2}); frames(3);");
        let origin = judge::floor_origin(pose(&driver.user()["head"]));
        let line = driver.script("recenter(); frames(5);");
        assert_eq!(status(&line), [1, 1, 1, 1, 0]);
        assert_seen(&driver, &line, origin);

        // The game goes on to send frames, and OpenXR does not say why the focus is gone.
        driver.control.presence(false).unwrap();
        assert_eq!(status(&driver.script("frames(5);")), [1, 1, 0, 0, 1]);
        driver.control.presence(true).unwrap();
        assert_eq!(status(&driver.script("frames(5);")), [1, 1, 1, 1, 0]);

        driver.control.limit("VISIBLE").unwrap();
        assert_eq!(status(&driver.script("frames(5);")), [1, 1, 1, 0, 1]);
        driver.control.limit("SYNCHRONIZED").unwrap();
        assert_eq!(status(&driver.script("frames(5);")), [0, 1, 1, 0, 0]);

        driver.stop();
        // The last line may still be from before.
        let frame = |line: &Value| line["frame"].as_i64().unwrap_or(0);
        let last = frame(&driver.wait_for_line("a frame line", |_| true));
        let signal = "two more frames without a session";
        let line = driver.wait_for_line(signal, |line| frame(line) > last + 1);
        assert_eq!(status(&line), [0, 1, 1, 0, 0]);
        driver.control.limit("FOCUSED").unwrap();
        driver.wait_for_picture();
        let line = driver.script("frames(5);");
        assert_eq!(status(&line), [1, 1, 1, 1, 0]);
        assert_seen(&driver, &line, origin);

        let (_, game) = driver.close();
        assert_starts(&game, 2);
    }

    /// The player turns the wheel for the eye distance during the game, and the runtime reports
    /// another view. The eyes follow; the FOV stays, because the textures of the game are made for it.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn changed_headset() {
        let driver = Driver::start("changed_headset", "follow", 64, D3D11, DEVICE);
        let assert_eyes = |line: &Value, metres: f64| {
            let [left, right] = [0, 1].map(|eye| pose(&line["eyes"][eye]["pose"]).position);
            assert_near(
                "eye distance",
                &[judge::distance(left, right)],
                &[metres],
                1e-4,
            );
            assert_angles(&last_views(&driver, IDENTITY), line)
        };
        let fovs = assert_eyes(&driver.script("frames(3);"), 0.064);
        driver.control.device("ipd_mm=70").unwrap();
        assert_eq!(assert_eyes(&driver.script("frames(5);"), 0.070), fovs);
        driver.control.device("fov_left=-55").unwrap();
        assert_eq!(assert_eyes(&driver.script("frames(5);"), 0.070), fovs);
        driver.close();
    }

    /// Every layer type in one frame, seen from outside of the game.
    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn room() {
        run_room("room", D3D11);
    }

    #[track_caller]
    pub fn run_room(name: &str, graphics: Graphics) {
        let driver = Driver::start(name, "room", 64, graphics, DEVICE);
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
        let driver = Driver::start(&name, "follow", minor, D3D11, &device);
        driver.script("frames(3);");
        // Minor 64 only: older SDKs cannot tell the game that an eye is turned.
        if minor == 64 {
            last_views(&driver, IDENTITY);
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

        // How far each eye is turned on the head, against the turn that the game must see
        let assert_turned = |report: &Value, expected: [Quatf; 2]| {
            for (eye, q) in expected.into_iter().enumerate() {
                let actual = pose(&report["samples"]["eyes"][eye]["pose"]).orientation;
                let expected = [q.x, q.y, q.z, q.w].map(f64::from);
                let apart = judge::angle(actual, expected);
                assert!(apart <= 0.1, "eye {eye}: {actual:?} is not {expected:?}");
            }
        };
        let rotations = [5_f32, -5.0].map(|degrees| {
            let (y, w) = (degrees.to_radians() / 2.0).sin_cos();
            Quatf {
                y,
                w,
                x: 0.0,
                z: 0.0,
            }
        });

        let report = uneven(64);
        assert_turned(&report, rotations);
        assert_fovs(
            &report,
            [fov(1.10, 1.16, 1.22, 0.97), fov(1.10, 1.16, 0.97, 1.22)],
        );
        for eye in 0..2 {
            let density: [f64; 2] = list(&report["samples"]["eyes"][eye]["pixels_per_tan"]);
            assert_near("pixels per tangent", &density, &[238.14, 228.57], 0.1);
        }

        let raw = [fov(1.10, 1.15, 1.20, 0.95), fov(1.08, 1.16, 0.97, 1.22)];
        let report = uneven(16);
        // An SDK before 1.17 knows no turned eyes.
        assert_turned(&report, [abi::Posef::IDENTITY.orientation; 2]);
        // Upright, mirrored, and contains the turned view of each eye.
        assert_fovs(&report, optics::default_eye_fov(raw, rotations, 16));
    }
}

/// The suites in the other graphics APIs. CI runs the tests of each API on a machine of its own.
#[cfg(windows)]
mod graphics {
    use oxivr_core::abi::ERROR_SERVICE_ERROR;

    use crate::judge;
    use crate::run::{Graphics, target};
    use crate::xr::{PLAY_AREA, core, run_display_lost, run_loss, run_picture, run_room};

    const D3D12: Graphics = Graphics {
        option: "d3d12",
        environment: &[],
        way: None,
    };

    const OPENGL: Graphics = Graphics {
        option: "opengl",
        environment: &[
            ("GALLIUM_DRIVER", "d3d12"),
            // Mesa 26.3.3 takes D3D12_FENCE_VALUE_EXT for a constant of this extension, because
            // both have the same value, and refuses it when the extension is missing.
            ("MESA_EXTENSION_OVERRIDE", "+GL_NV_timeline_semaphore"),
        ],
        way: Some(("OpenGL", true)),
    };

    /// A driver that cannot share and does not know the LUID of its adapter.
    const OPENGL_WITHOUT_SHARING: Graphics = Graphics {
        environment: &[("GALLIUM_DRIVER", "llvmpipe")],
        way: Some(("OpenGL", false)),
        ..OPENGL
    };

    const VULKAN: Graphics = Graphics {
        option: "vulkan",
        // `experimental`: Mesa 26.3.3 writes the subgroup size of a compute shader into only one of
        // the two places where Microsoft's validator compares it, so the shader for depth with
        // samples needs a driver that runs unsigned shaders. `d3d12`: the debug layer ends the game
        // when a texture is destroyed that the GPU still uses.
        environment: &[("DZN_DEBUG", "experimental,d3d12")],
        way: Some(("Vulkan", true)),
    };

    const VULKAN_WITHOUT_EXTENSIONS: Graphics = Graphics {
        option: "vulkan-no-extensions",
        way: Some(("Vulkan", false)),
        ..VULKAN
    };

    /// The driver says what it does not take, so a format that is tested here could go missing
    /// unseen. This one has every format but the two that no card has.
    #[track_caller]
    fn vulkan_formats(name: &str, graphics: Graphics) {
        let report = run_picture(name, 64, graphics);
        let expected = ["textures: B8G8R8X8_UNORM", "textures: B8G8R8X8_UNORM_SRGB"];
        assert_eq!(judge::refused(&report), expected);
    }

    /// The runtime goes away, and `ovr_Shutdown` ends the session together with its textures.
    #[track_caller]
    fn runtime_gone(name: &str, graphics: Graphics) {
        let suite = "runtime-gone-shutdown";
        run_loss(name, suite, "instance", graphics, ERROR_SERVICE_ERROR);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn d3d12_core() {
        core("d3d12_core", target(), 64, D3D12, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn d3d12_picture() {
        run_picture("d3d12_picture", 64, D3D12);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn d3d12_room() {
        run_room("d3d12_room", D3D12);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn d3d12_display_lost() {
        run_display_lost("d3d12_display_lost", D3D12);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic"]
    fn d3d12_runtime_gone() {
        runtime_gone("d3d12_runtime_gone", D3D12);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_core() {
        core("opengl_core", target(), 64, OPENGL, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_picture() {
        run_picture("opengl_picture", 64, OPENGL);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_room() {
        run_room("opengl_room", OPENGL);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_display_lost() {
        run_display_lost("opengl_display_lost", OPENGL);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_runtime_gone() {
        runtime_gone("opengl_runtime_gone", OPENGL);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn opengl_picture_through_memory() {
        run_picture("opengl_picture_through_memory", 64, OPENGL_WITHOUT_SHARING);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_core() {
        core("vulkan_core", target(), 64, VULKAN, 90.0, PLAY_AREA);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_picture() {
        vulkan_formats("vulkan_picture", VULKAN);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_room() {
        run_room("vulkan_room", VULKAN);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_display_lost() {
        run_display_lost("vulkan_display_lost", VULKAN);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_runtime_gone() {
        runtime_gone("vulkan_runtime_gone", VULKAN);
    }

    #[test]
    #[ignore = "needs the folder that ci/setup-windows.ps1 prepares, with XRMimic and Mesa"]
    fn vulkan_picture_without_extensions() {
        vulkan_formats(
            "vulkan_picture_without_extensions",
            VULKAN_WITHOUT_EXTENSIONS,
        );
    }
}
