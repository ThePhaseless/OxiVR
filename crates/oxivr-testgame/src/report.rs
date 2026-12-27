//! The report: one JSON object that a person or a driver outside the process reads.
//!
//! Keys: `library {path, version}`, `arguments`, `minor`, `graphics` (a name that the option
//! `--graphics` takes), `adapter {name, luid {low, high}}`, `ended_by` (`done`, `should_quit` or
//! `time_limit`), `tests [{name, result, expected, actual}]` and `samples`. All times in `samples`
//! are seconds of `ovr_GetTimeInSeconds`, and a `pose` is `{orientation [x, y, z, w], position
//! [x, y, z]}`:
//!
//! - `head {eye_level [x, y, z], floor_level [x, y, z]}`
//! - `eyes [{fov {up, down, left, right}, viewport {x, y, w, h}, pixels_per_tan [x, y], pose}; 2]`:
//!   `pose` is the eye on the head, from `ovr_GetRenderDesc2`
//! - `sensors {eye_level [pose; 3], floor_level [pose; 3]}`: the poses of the sensors in each origin
//! - `start {first_texture, first_frame, status [{time, visible, present, mounted, input_focus,
//!   overlay_present}]}`: the first status of a session and every change until the picture has
//!   started. Here all times count from the creation of the session. The last two fields stay 0
//!   for an SDK that does not have them.
//! - `refresh_rate`
//! - `visible_changes [{time, visible}]`: the first value of `IsVisible` and every change
//! - `frame_times`: when each frame was handed over
//! - `stencil [{hidden_area, hidden_x}; 2]`: for each eye, the part of the default field of view
//!   that is never seen, and how far right its centre lies; both run from 0 to 1, and `hidden_x`
//!   is null when nothing is hidden
//! - `room [{eye, name, x, y, rgb}]`: places of the room in the last frame and the red, green and
//!   blue bytes that belong there; `x` and `y` are parts of the picture of eye 0 (left) or 1, from
//!   its upper left corner
//! - `sleep_before_ms`: median of `Sleep(1)` before the first texture, only for information
//! - `audio {out, in}`, each `{devices, results [3], guid, text, wave_id, name}`: how many devices
//!   Windows counts, and what the library says about the speaker and the microphone; `wave_id` is
//!   null without a device, `name` when no wave device belongs to it
//! - `vibration {once, repeated, stop, tick, clip}`, each `[begin, end]`: the phases of the suite
//!   `vibrate`
//! - `boundary [width, depth]`: the play area in metres, null without one
//! - `sessions [{refresh_rate, resolution [w, h]}; 2]`: the headset of the new session after each
//!   loss of the suite `display-lost`
//! - `first_code`: what the first call gave that failed in the suites `session-lost`,
//!   `runtime-gone` and `runtime-gone-shutdown`
//! - `left_running`: process id of the program that `--starts` left running

use std::fmt::Debug;
use std::path::Path;

use oxivr_core::abi::{
    FovPort, InputState, OvrResult, PoseStatef, Posef, Sizei, Vector2f, Vector3f,
};
use serde_json::{Map, Value, json};

pub struct Report {
    body: Map<String, Value>,
    samples: Map<String, Value>,
    tests: Vec<Value>,
    /// Stands before the name of each test.
    pub group: &'static str,
    pub failures: usize,
    /// The option `--gentle`; see [`Report::allows`].
    pub gentle: bool,
}

impl Report {
    pub fn new(arguments: &[String], minor: u32) -> Self {
        let mut body = Map::new();
        body.insert("library".into(), json!({ "path": null, "version": null }));
        body.insert("arguments".into(), json!(arguments));
        body.insert("minor".into(), json!(minor));
        body.insert("adapter".into(), Value::Null);
        body.insert("ended_by".into(), json!("done"));
        Self {
            body,
            samples: Map::new(),
            tests: Vec::new(),
            group: "",
            failures: 0,
            gentle: false,
        }
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.body.insert(key.into(), value);
    }

    pub fn sample(&mut self, key: &str, value: Value) {
        self.samples.insert(key.into(), value);
    }

    fn add(&mut self, name: &str, result: &str, expected: String, actual: String) {
        let name = format!("{}: {name}", self.group);
        // Also on stderr at once, so a run that hangs or crashes shows how far it came.
        eprintln!("{result}  {name}  expected {expected}, got {actual}");
        self.tests.push(json!({
            "name": name, "result": result, "expected": expected, "actual": actual,
        }));
    }

    pub fn check(&mut self, name: &str, ok: bool, expected: &str, actual: impl Debug) {
        self.failures += usize::from(!ok);
        let result = if ok { "pass" } else { "fail" };
        self.add(name, result, expected.into(), format!("{actual:?}"));
    }

    pub fn equal<T: PartialEq + Debug>(&mut self, name: &str, expected: T, actual: T) {
        let ok = expected == actual;
        self.check(name, ok, &format!("{expected:?}"), actual);
    }

    pub fn needs_human(&mut self, name: &str, expected: &str, actual: &str) {
        self.add(name, "needs_human", expected.into(), actual.into());
    }

    /// A check that this run cannot or must not do. Only stderr tells of it.
    pub fn left_out(&self, name: &str) {
        eprintln!("left_out  {}: {name}", self.group);
    }

    /// Asks before a check that would change the player's own setup or can end the process in Meta's
    /// library. With `--gentle` the check is left out.
    pub fn allows(&self, name: &str) -> bool {
        if self.gentle {
            self.left_out(name);
        }
        !self.gentle
    }

    /// Writes the report to the file, or to stdout without one.
    pub fn write(&self, path: Option<&Path>) -> std::io::Result<()> {
        let mut body = self.body.clone();
        body.insert("tests".into(), json!(self.tests));
        body.insert("samples".into(), json!(self.samples));
        let text = format!("{:#}\n", Value::Object(body));
        match path {
            Some(path) => std::fs::write(path, text),
            None => {
                print!("{text}");
                Ok(())
            }
        }
    }
}

/// A bitmap file from rows of red, green, blue and alpha bytes, the top row first.
pub fn bmp(size: Sizei, rgba: &[u8]) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    let header = [54 + rgba.len() as u32, 0, 54, 40, size.w as u32];
    // A negative height stands for the top row first; then one plane with 32 bits per pixel.
    let rest = [-size.h as u32, 1 | 32 << 16, 0, rgba.len() as u32];
    for number in header.into_iter().chain(rest).chain([0; 4]) {
        file.extend(number.to_le_bytes());
    }
    file.extend(
        rgba.as_chunks()
            .0
            .iter()
            .flat_map(|&[r, g, b, _]| [b, g, r, 255]),
    );
    file
}

pub fn vector(v: Vector3f) -> Value {
    json!([v.x, v.y, v.z])
}

pub fn fov(f: FovPort) -> Value {
    json!({ "up": f.up, "down": f.down, "left": f.left, "right": f.right })
}

pub fn pose(p: Posef) -> Value {
    let q = p.orientation;
    json!({ "orientation": [q.x, q.y, q.z, q.w], "position": vector(p.position) })
}

pub fn pose_state(state: &PoseStatef) -> Value {
    json!({
        "pose": pose(state.pose),
        "linear_velocity": vector(state.linear_velocity),
        "angular_velocity": vector(state.angular_velocity),
        "time": state.time,
    })
}

/// The answer of `ovr_GetInputState`, with the left hand first.
pub fn input_state(result: OvrResult, state: &InputState) -> Value {
    let sticks = |sticks: [Vector2f; 2]| sticks.map(|v| [v.x, v.y]);
    json!({
        "result": result,
        "time": state.time,
        "type": state.controller_type,
        "buttons": state.buttons,
        "touches": state.touches,
        "index_trigger": state.index_trigger,
        "hand_trigger": state.hand_trigger,
        "thumbstick": sticks(state.thumbstick),
        "index_trigger_no_deadzone": state.index_trigger_no_deadzone,
        "hand_trigger_no_deadzone": state.hand_trigger_no_deadzone,
        "thumbstick_no_deadzone": sticks(state.thumbstick_no_deadzone),
        "index_trigger_raw": state.index_trigger_raw,
        "hand_trigger_raw": state.hand_trigger_raw,
        "thumbstick_raw": sticks(state.thumbstick_raw),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_file() {
        let file = bmp(Sizei { w: 1, h: 2 }, &[1, 2, 3, 0, 4, 5, 6, 0]);
        let number = |at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!([2, 10, 14, 18, 22, 34].map(number), [62, 54, 40, 1, -2, 8]);
        assert_eq!(file[26..30], [1, 0, 32, 0]);
        assert_eq!(file[54..], [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn input_of_both_hands() {
        let state = InputState {
            buttons: 0x101,
            hand_trigger: [0.25, 0.5],
            thumbstick_raw: [Vector2f { x: 1.0, y: -1.0 }, Vector2f::default()],
            controller_type: 3,
            ..Default::default()
        };
        let value = input_state(1002, &state);
        assert_eq!(value["result"], 1002);
        assert_eq!(
            (&value["buttons"], &value["type"]),
            (&json!(0x101), &json!(3))
        );
        assert_eq!(value["hand_trigger"], json!([0.25, 0.5]));
        assert_eq!(value["thumbstick_raw"], json!([[1.0, -1.0], [0.0, 0.0]]));
    }

    #[test]
    fn written_report() {
        let arguments = ["--echo".to_string(), "say \"hi\" C:\\x y\\".to_string()];
        let mut report = Report::new(&arguments, 37);
        report.group = "group";
        report.equal("same", 1, 1);
        report.equal("other", 1, 2);
        report.needs_human("look", "a picture", "not checked");
        // Leaves no trace here, so "every test passed" keeps its meaning.
        report.left_out("not now");
        assert!(report.allows("a bold check"));
        report.gentle = true;
        assert!(!report.allows("a bold check"));
        report.sample("refresh_rate", json!(90.0));
        assert_eq!(report.failures, 1);

        let path = std::env::temp_dir().join(format!("oxivr-report-{}.json", std::process::id()));
        report.write(Some(&path)).unwrap();
        let read: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(read["arguments"], json!(arguments));
        assert_eq!(read["minor"], 37);
        assert_eq!(read["ended_by"], "done");
        assert_eq!(read["samples"]["refresh_rate"], 90.0);
        assert_eq!(read["tests"].as_array().unwrap().len(), 3);
        let results: Vec<_> = (0..3).map(|i| read["tests"][i]["result"].clone()).collect();
        assert_eq!(results, ["pass", "fail", "needs_human"]);
        assert_eq!(
            read["tests"][1],
            json!({ "name": "group: other", "result": "fail", "expected": "1", "actual": "2" })
        );
    }
}
