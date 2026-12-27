//! The named properties of `ovr_GetInt`, `ovr_GetFloat` and their relatives.

use std::ffi::CStr;

/// What a session knows for the properties that depend on it.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    /// Seconds from one frame to the next.
    pub period: f64,
    pub lens_separation: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer<T> {
    Value(T),
    /// The property exists, but its value is not known: the game's default, and no error.
    Default,
    /// No property of this kind has this name: the game's default, and an error.
    Unknown,
}

impl<T> From<Option<T>> for Answer<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Default, Self::Value)
    }
}

/// `None` and an empty array mean that nobody knows the original's value.
#[derive(Clone, Copy)]
enum Value {
    Int(Option<i32>),
    Bool(Option<bool>),
    Float(Option<f32>),
    /// Only the first `len` numbers belong to the property.
    Floats {
        values: [f32; 7],
        len: usize,
    },
    Text(&'static CStr),
    /// `Facts::lens_separation`
    LensSeparation,
    /// `Facts::period`
    Period,
}

use Value::{Bool, Float, Int, Text};

const fn floats<const N: usize>(start: [f32; N]) -> Value {
    let mut values = [0.0; 7];
    values.split_at_mut(N).0.copy_from_slice(&start);
    Value::Floats { values, len: N }
}

#[derive(Clone, Copy)]
struct Property {
    name: &'static str,
    writable: bool,
    value: Value,
}

const fn writable(name: &'static str, value: Value) -> Property {
    Property {
        name,
        writable: true,
        value,
    }
}

const fn read_only(name: &'static str, value: Value) -> Property {
    Property {
        name,
        writable: false,
        value,
    }
}

const START: [Property; 42] = [
    writable("PerfHudMode", Int(Some(0))),
    writable("PerfHudModeAll", Int(Some(0))),
    writable("LayerHudMode", Int(Some(0))),
    writable("LayerHudCurrentLayer", Int(Some(0))),
    writable("DebugHudStereoMode", Int(Some(0))),
    read_only("TextureSwapChainDepth", Int(None)),
    read_only("TrackingTrackerCountForHmd", Int(None)),
    read_only("EyeReliefDial", Int(Some(0))),
    writable("LayerHudShowAll", Bool(Some(false))),
    writable("DebugHudStereoGuideInfoEnable", Bool(Some(false))),
    writable("QueueAheadEnabled", Bool(None)),
    read_only("HSWVisible", Bool(Some(false))),
    read_only("CustomEyeRender", Bool(Some(false))),
    read_only("UseFovStencil", Bool(None)),
    read_only("PlayspaceIs360", Bool(None)),
    read_only("ForceMipGenOnAllLayers", Bool(None)),
    writable("ClientFovTanAngleMultiplierX", Float(Some(0.0))),
    writable("ClientFovTanAngleMultiplierY", Float(Some(0.0))),
    writable("PixelsPerDisplayPixelOverride", Float(Some(0.0))),
    read_only("PlayerHeight", Float(Some(1.778))),
    read_only("EyeHeight", Float(Some(1.675))),
    read_only("IPD", Float(Some(0.064))),
    read_only("LensSeparation", Value::LensSeparation),
    read_only("VsyncToNextVsync", Value::Period),
    read_only("PixelPersistence", Float(None)),
    read_only("CpuStartToGpuEndSeconds", Float(Some(0.0))),
    read_only("AdaptiveGpuPerformanceScale", Float(Some(1.0))),
    read_only("PixelsPerDisplayPixel", Float(Some(0.0))),
    writable("DebugHudStereoGuideSize2f", floats([0.0; 2])),
    writable("DebugHudStereoGuidePosition3f", floats([0.0; 3])),
    writable("DebugHudStereoGuideYawPitchRoll3f", floats([0.0; 3])),
    writable("DebugHudStereoGuideColor4f", floats([0.0; 4])),
    writable("DistortionClearColor", floats([0.0; 4])),
    read_only("NeckEyeDistance", floats([0.0805, 0.075])),
    read_only("EyeToNoseDist", floats([0.032, 0.032])),
    read_only("NeckModelVector3f", floats([0.0, 0.075, -0.0805])),
    read_only("EyeLevelCenteredFromWorld", floats(IDENTITY)),
    read_only("FloorLevelCenteredFromWorld", floats(IDENTITY)),
    read_only("MaxEyeToPlateDist", floats([])),
    read_only("ScreenSize", floats([])),
    read_only("DK2Latency", floats([])),
    read_only("Gender", Text(c"Unknown")),
];

/// A pose: the rotation x, y, z, w and the position.
const IDENTITY: [f32; 7] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

/// All properties with their present values. They belong to the process, not to a session, because
/// the original keeps them in its service.
///
/// The setters return whether a writable property of this kind has this name. There is none for
/// text, because no text is writable.
pub struct Properties([Property; START.len()]);

impl Properties {
    #[expect(
        clippy::new_without_default,
        reason = "a static needs a const function"
    )]
    pub const fn new() -> Self {
        Self(START)
    }

    pub fn get_int(&self, name: &str) -> Answer<i32> {
        match self.value(name) {
            Some(Int(value)) => (*value).into(),
            _ => Answer::Unknown,
        }
    }

    pub fn get_bool(&self, name: &str) -> Answer<bool> {
        match self.value(name) {
            Some(Bool(value)) => (*value).into(),
            _ => Answer::Unknown,
        }
    }

    /// `facts` is `None` without a session.
    pub fn get_float(&self, name: &str, facts: Option<Facts>) -> Answer<f32> {
        match self.value(name) {
            Some(Float(value)) => (*value).into(),
            Some(Value::LensSeparation) => facts.map(|facts| facts.lens_separation).into(),
            Some(Value::Period) => facts.map(|facts| facts.period as f32).into(),
            _ => Answer::Unknown,
        }
    }

    pub fn get_floats(&self, name: &str) -> Answer<&[f32]> {
        match self.value(name) {
            Some(Value::Floats { len: 0, .. }) => Answer::Default,
            Some(Value::Floats { values, len }) => Answer::Value(&values[..*len]),
            _ => Answer::Unknown,
        }
    }

    pub fn get_text(&self, name: &str) -> Answer<&'static CStr> {
        match self.value(name) {
            Some(Text(value)) => Answer::Value(value),
            _ => Answer::Unknown,
        }
    }

    pub fn set_int(&mut self, name: &str, new: i32) -> bool {
        let Some(Int(value)) = self.writable(name) else {
            return false;
        };
        *value = Some(new);
        true
    }

    pub fn set_bool(&mut self, name: &str, new: bool) -> bool {
        let Some(Bool(value)) = self.writable(name) else {
            return false;
        };
        *value = Some(new);
        true
    }

    pub fn set_float(&mut self, name: &str, new: f32) -> bool {
        let Some(Float(value)) = self.writable(name) else {
            return false;
        };
        *value = Some(new);
        true
    }

    /// Numbers beyond the length of the property are ignored. With fewer, the rest stays.
    pub fn set_floats(&mut self, name: &str, new: &[f32]) -> bool {
        let Some(Value::Floats { values, len }) = self.writable(name) else {
            return false;
        };
        let count = new.len().min(*len);
        values[..count].copy_from_slice(&new[..count]);
        true
    }

    fn value(&self, name: &str) -> Option<&Value> {
        let name = without_prefix(name);
        let property = self.0.iter().find(|property| property.name == name)?;
        Some(&property.value)
    }

    fn writable(&mut self, name: &str) -> Option<&mut Value> {
        let name = without_prefix(name);
        let mut properties = self.0.iter_mut();
        let property = properties.find(|property| property.writable && property.name == name)?;
        Some(&mut property.value)
    }
}

/// `server:` asks the original to go to its service. Here all values are in one place.
fn without_prefix(name: &str) -> &str {
    name.strip_prefix("server:").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Answer::{Default, Unknown, Value as Is};

    const FACTS: Facts = Facts {
        period: 1.0 / 90.0,
        lens_separation: 0.067,
    };

    #[test]
    fn start_values() {
        let p = Properties::new();
        assert_eq!(p.get_int("PerfHudMode"), Is(0));
        assert_eq!(p.get_int("EyeReliefDial"), Is(0));
        assert_eq!(p.get_bool("HSWVisible"), Is(false));
        for (name, value) in [
            ("PlayerHeight", 1.778),
            ("EyeHeight", 1.675),
            ("IPD", 0.064),
            ("AdaptiveGpuPerformanceScale", 1.0),
            ("PixelsPerDisplayPixel", 0.0),
        ] {
            assert_eq!(p.get_float(name, None), Is(value), "{name}");
        }
        assert_eq!(p.get_floats("NeckEyeDistance"), Is(&[0.0805, 0.075][..]));
        assert_eq!(
            p.get_floats("EyeLevelCenteredFromWorld"),
            Is(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0][..])
        );
        assert_eq!(p.get_floats("DistortionClearColor"), Is(&[0.0; 4][..]));
        assert_eq!(p.get_text("Gender"), Is(c"Unknown"));
    }

    #[test]
    fn unknown_numbers_are_the_default_without_an_error() {
        let p = Properties::new();
        assert_eq!(p.get_int("TextureSwapChainDepth"), Default);
        assert_eq!(p.get_bool("QueueAheadEnabled"), Default);
        assert_eq!(p.get_float("PixelPersistence", Some(FACTS)), Default);
        assert_eq!(p.get_floats("ScreenSize"), Default);
    }

    #[test]
    fn wrong_names_and_kinds() {
        let mut p = Properties::new();
        for name in [
            "",
            "server:",
            "perfhudmode",
            "PerfHudMode ",
            "IPD",
            "Gender",
        ] {
            assert_eq!(p.get_int(name), Unknown, "{name}");
            assert!(!p.set_int(name, 1), "{name}");
        }
        assert_eq!(p.get_bool("PerfHudMode"), Unknown);
        assert_eq!(p.get_float("PerfHudMode", None), Unknown);
        assert_eq!(p.get_float("NeckEyeDistance", None), Unknown);
        assert_eq!(p.get_floats("IPD"), Unknown);
        assert_eq!(p.get_text("IPD"), Unknown);
        assert!(!p.set_float("PerfHudMode", 1.0));
        assert_eq!(p.get_int("PerfHudMode"), Is(0));
    }

    #[test]
    fn written_values_stay() {
        let mut p = Properties::new();
        assert!(p.set_int("PerfHudMode", 3));
        assert_eq!(p.get_int("PerfHudMode"), Is(3));
        assert_eq!(p.get_int("PerfHudModeAll"), Is(0));
        assert!(p.set_bool("QueueAheadEnabled", false));
        assert_eq!(p.get_bool("QueueAheadEnabled"), Is(false));
        assert!(p.set_float("PixelsPerDisplayPixelOverride", 1.5));
        assert_eq!(p.get_float("PixelsPerDisplayPixelOverride", None), Is(1.5));
    }

    #[test]
    fn float_arrays_keep_their_length() {
        let mut p = Properties::new();
        let name = "DebugHudStereoGuideSize2f";
        assert!(p.set_floats(name, &[1.0, 2.0, 3.0]));
        assert_eq!(p.get_floats(name), Is(&[1.0, 2.0][..]));
        assert!(p.set_floats(name, &[4.0]));
        assert_eq!(p.get_floats(name), Is(&[4.0, 2.0][..]));
        assert!(p.set_floats(name, &[]));
        assert_eq!(p.get_floats(name), Is(&[4.0, 2.0][..]));
    }

    #[test]
    fn read_only() {
        let mut p = Properties::new();
        assert!(!p.set_int("EyeReliefDial", 1));
        assert!(!p.set_bool("HSWVisible", true));
        assert!(!p.set_float("IPD", 0.07));
        assert!(!p.set_float("VsyncToNextVsync", 1.0));
        assert!(!p.set_floats("NeckEyeDistance", &[1.0, 1.0]));
        assert_eq!(p.get_float("IPD", None), Is(0.064));
        assert_eq!(p.get_floats("NeckEyeDistance"), Is(&[0.0805, 0.075][..]));
    }

    #[test]
    fn server_prefix() {
        let mut p = Properties::new();
        assert!(p.set_int("server:PerfHudMode", 2));
        assert_eq!(p.get_int("PerfHudMode"), Is(2));
        assert_eq!(p.get_int("server:PerfHudMode"), Is(2));
        assert_eq!(p.get_int("server:server:PerfHudMode"), Unknown);
    }

    #[test]
    fn session_values() {
        let p = Properties::new();
        assert_eq!(p.get_float("LensSeparation", None), Default);
        assert_eq!(p.get_float("VsyncToNextVsync", None), Default);
        assert_eq!(p.get_float("LensSeparation", Some(FACTS)), Is(0.067));
        assert_eq!(p.get_float("VsyncToNextVsync", Some(FACTS)), Is(1.0 / 90.0));
    }
}
