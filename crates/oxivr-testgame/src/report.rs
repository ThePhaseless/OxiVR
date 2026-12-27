//! The report: one JSON object that a person or a driver outside the process reads.
//!
//! Keys: `library {path, version}`, `arguments`, `minor`, `adapter {name, luid {low, high}}`,
//! `ended_by` (`done`, `should_quit` or `time_limit`), `tests [{name, result, expected, actual}]`
//! and `samples`. All times in `samples` are seconds of `ovr_GetTimeInSeconds`:
//!
//! - `head {eye_level [x, y, z], floor_level [x, y, z]}`
//! - `eyes [{fov {up, down, left, right}, viewport {x, y, w, h}, pixels_per_tan [x, y]}; 2]`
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

use std::fmt::Debug;
use std::path::Path;

use oxivr_core::abi::{FovPort, PoseStatef, Posef, Sizei, Vector3f};
use serde_json::{Map, Value, json};

pub struct Report {
    body: Map<String, Value>,
    samples: Map<String, Value>,
    tests: Vec<Value>,
    /// Stands before the name of each test.
    pub group: &'static str,
    pub failures: usize,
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
    fn written_report() {
        let arguments = ["--echo".to_string(), "say \"hi\" C:\\x y\\".to_string()];
        let mut report = Report::new(&arguments, 37);
        report.group = "group";
        report.equal("same", 1, 1);
        report.equal("other", 1, 2);
        report.needs_human("look", "a picture", "not checked");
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
        let results: Vec<_> = (0..3).map(|i| read["tests"][i]["result"].clone()).collect();
        assert_eq!(results, ["pass", "fail", "needs_human"]);
        assert_eq!(
            read["tests"][1],
            json!({ "name": "group: other", "result": "fail", "expected": "1", "actual": "2" })
        );
    }
}
