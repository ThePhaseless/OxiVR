//! Reads the trace file of XRMimic and checks it against the rules of the OpenXR spec.
//!
//! The runtime writes the trace, so this check does not depend on our DLL. XRMimic itself is
//! tolerant and does not report most of these mistakes.

use std::collections::BTreeMap;
use std::str::FromStr;

/// Start and duration are both cut to microseconds.
const TOLERANCE_US: i64 = 5;

/// One OpenXR call.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// Order of completion.
    pub number: u64,
    pub start_us: i64,
    pub end_us: i64,
    pub name: String,
    pub arguments: String,
    /// Without the prefix `XR_`.
    pub result: String,
    pub outputs: String,
}

impl Call {
    fn succeeded(&self) -> bool {
        !self.result.starts_with("ERROR_")
    }

    /// This call started after the other one had ended.
    fn follows(&self, earlier: &Call) -> bool {
        self.start_us + TOLERANCE_US >= earlier.end_us
    }

    fn session(&self) -> Option<u64> {
        after(&self.arguments, "session=Session(")
    }

    fn label(&self) -> String {
        format!("#{} {}", self.number, self.name)
    }
}

/// The value that stands directly behind the key.
fn after<T: FromStr>(text: &str, key: &str) -> Option<T> {
    let rest = &text[text.find(key)? + key.len()..];
    let end = rest.find([',', ' ', ')', '}']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// All calls in the order of their start. Drops empty event polls, the simulator's own notes and
/// an incomplete last line. Any other line that it cannot read is an error.
pub fn read(text: &str) -> Result<Vec<Call>, String> {
    let complete = text.rfind('\n').map_or("", |end| &text[..=end]);
    let mut calls = Vec::new();
    for line in complete.lines() {
        let call = parse(line).ok_or_else(|| format!("unreadable trace line: {line}"))?;
        let empty_poll = call.name == "xrPollEvent" && call.result == "EVENT_UNAVAILABLE";
        // XRMimic writes such a note after every script, for example.
        let note = call.name.starts_with("XRMimic ");
        if !empty_poll && !note {
            calls.push(call);
        }
    }
    calls.sort_by_key(|call| call.start_us);
    Ok(calls)
}

fn parse(line: &str) -> Option<Call> {
    let (number, rest) = line.strip_prefix('#')?.split_once(' ')?;
    let (start, rest) = rest.split_once(" ms [t")?;
    let (thread, rest) = rest.split_once("] ")?;
    let (name, rest) = rest.split_once('(')?;
    thread.parse::<u32>().ok()?;
    let start_us = (start.parse::<f64>().ok()? * 1000.0).round() as i64;
    // The arguments may contain any text, so look for the first place where the rest fits.
    rest.match_indices(") -> ").find_map(|(end, arrow)| {
        let (result, tail) = rest[end + arrow.len()..].split_once(" (")?;
        let (duration, tail) = tail.split_once(" us)")?;
        let outputs = match tail {
            "" => "",
            _ => tail.strip_prefix(" => ")?,
        };
        if result.is_empty() || result.contains(' ') {
            return None;
        }
        Some(Call {
            number: number.parse().ok()?,
            start_us,
            end_us: start_us + duration.parse::<i64>().ok()?,
            name: name.to_owned(),
            arguments: rest[..end].to_owned(),
            result: result.to_owned(),
            outputs: outputs.to_owned(),
        })
    })
}

/// One view of a projection layer.
#[derive(Debug, PartialEq)]
pub struct View {
    /// x, y, z, w
    pub orientation: [f64; 4],
    pub position: [f64; 3],
    /// Left, right, up, down; radians.
    pub angles: [f64; 4],
    pub swapchain: u64,
    /// x, y, width, height
    pub rect: [i64; 4],
    pub layer: u32,
}

/// The views of all projection layers of an `xrEndFrame`; `None` when one is unreadable.
pub fn views(call: &Call) -> Option<Vec<View>> {
    call.arguments
        .split("{pose=")
        .skip(1)
        .map(|text| {
            let (orientation, rest) = text.split_once("position:")?;
            let (position, rest) = rest.split_once("fov=")?;
            let (fov, rest) = rest.split_once("swapchain=Swapchain(")?;
            let (swapchain, rest) = rest.split_once(')')?;
            Some(View {
                orientation: numbers(orientation, ["x: ", "y: ", "z: ", "w: "])?,
                position: numbers(position, ["x: ", "y: ", "z: "])?,
                angles: numbers(
                    fov,
                    [
                        "angle_left: ",
                        "angle_right: ",
                        "angle_up: ",
                        "angle_down: ",
                    ],
                )?,
                swapchain: swapchain.parse().ok()?,
                rect: numbers(rest, ["x: ", "y: ", "width: ", "height: "])?,
                layer: after(rest, "layer=")?,
            })
        })
        .collect()
}

fn numbers<T: FromStr, const N: usize>(text: &str, keys: [&str; N]) -> Option<[T; N]> {
    let list: Option<Vec<T>> = keys.iter().map(|key| after(text, key)).collect();
    list?.try_into().ok()
}

/// The successful sessions, in the order of their creation.
fn sessions(calls: &[Call]) -> Vec<u64> {
    named(calls, "xrCreateSession")
        .filter_map(|call| after(&call.outputs, "out=Session("))
        .collect()
}

/// The successful calls with this name.
pub fn named<'a>(calls: &'a [Call], name: &'a str) -> impl Iterator<Item = &'a Call> {
    calls
        .iter()
        .filter(move |call| call.name == name && call.succeeded())
}

/// The calls with the last session. A Direct3D 11 game gets a second one on its own device; the
/// games of the other APIs stay in the first one, the probe. Only for a run with one LibOVR
/// session, and for a Direct3D 11 game only after its first texture.
pub fn game_session(calls: &[Call]) -> Vec<Call> {
    let game = sessions(calls).last().copied();
    calls
        .iter()
        .filter(|call| game.is_some() && call.session() == game)
        .cloned()
        .collect()
}

/// The frames that carried a picture.
pub fn shown(calls: &[Call]) -> Vec<&Call> {
    named(calls, "xrEndFrame")
        .filter(|call| call.arguments.contains("Projection{"))
        .collect()
}

/// Each `xrBeginSession` that no shown frame follows before the next one.
pub fn begins_without_picture(calls: &[Call]) -> Vec<String> {
    let begins: Vec<_> = named(calls, "xrBeginSession").collect();
    let frames = shown(calls);
    begins
        .iter()
        .enumerate()
        .filter(|&(i, begin)| {
            let next = begins.get(i + 1).map_or(i64::MAX, |next| next.start_us);
            !frames
                .iter()
                .any(|frame| frame.follows(begin) && frame.start_us < next)
        })
        .map(|(_, begin)| begin.label())
        .collect()
}

/// High and low part of the adapter LUID that the runtime named last.
pub fn adapter(calls: &[Call]) -> Option<(u32, u32)> {
    let call = named(calls, "xrGetD3D11GraphicsRequirementsKHR").last()?;
    let luid: String = after(&call.outputs, "adapter_luid=")?;
    let (high, low) = luid.split_once(':')?;
    let part = |text: &str| u32::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    Some((part(high)?, part(low)?))
}

/// Every broken rule. `allowed` lists the results that this run may contain besides successes.
pub fn audit(calls: &[Call], allowed: &[&str]) -> Vec<String> {
    let mut broken = Vec::new();
    results(calls, allowed, &mut broken);
    one_session_at_a_time(calls, &mut broken);
    for session in sessions(calls) {
        let calls: Vec<&Call> = calls
            .iter()
            .filter(|call| call.session() == Some(session) && call.succeeded())
            .collect();
        first_views(&calls, &mut broken);
        frame_order(&calls, &mut broken);
    }
    images_and_views(calls, &mut broken);
    bindings_before_attach(calls, &mut broken);
    clock_conversions(calls, &mut broken);
    broken
}

fn results(calls: &[Call], allowed: &[&str], broken: &mut Vec<String>) {
    for call in calls {
        let bad = !call.succeeded() || call.result == "FRAME_DISCARDED";
        // The OpenXR loader asks for functions that no runtime has.
        let loader = call.name == "xrGetInstanceProcAddr";
        if bad && !loader && !allowed.contains(&call.result.as_str()) {
            broken.push(format!("{} returned {}", call.label(), call.result));
        }
    }
}

fn one_session_at_a_time(calls: &[Call], broken: &mut Vec<String>) {
    let created: Vec<_> = named(calls, "xrCreateSession").collect();
    for pair in created.windows(2) {
        let first = after(&pair[0].outputs, "out=Session(");
        let ended = named(calls, "xrDestroySession")
            .any(|call| call.session() == first && pair[1].follows(call));
        if !ended {
            broken.push(format!(
                "{}: the session of {} still exists",
                pair[1].label(),
                pair[0].label()
            ));
        }
    }
}

fn first_views(calls: &[&Call], broken: &mut Vec<String>) {
    let first = |name| calls.iter().find(|call| call.name == name);
    if let Some(views) = first("xrLocateViews")
        && !first("xrBeginSession").is_some_and(|begin| views.follows(begin))
    {
        broken.push(format!("{} before xrBeginSession ended", views.label()));
    }
}

/// The frame order starts again with each `xrBeginSession`. A frame that was open when the session
/// ended has no further call, so it breaks no rule.
fn frame_order(calls: &[&Call], broken: &mut Vec<String>) {
    #[derive(Default)]
    struct Run<'a> {
        waits: Vec<&'a Call>,
        begins: Vec<&'a Call>,
        ends: Vec<&'a Call>,
    }
    let starts: Vec<_> = calls
        .iter()
        .filter(|call| call.name == "xrBeginSession")
        .collect();
    // Run 0 holds calls before the first xrBeginSession.
    let mut runs: Vec<Run> = std::iter::repeat_with(Run::default)
        .take(starts.len() + 1)
        .collect();
    for call in calls {
        let run = starts
            .iter()
            .take_while(|start| call.follows(start))
            .count();
        let list = match call.name.as_str() {
            "xrWaitFrame" => &mut runs[run].waits,
            "xrBeginFrame" => &mut runs[run].begins,
            "xrEndFrame" => &mut runs[run].ends,
            _ => continue,
        };
        list.push(call);
        if run == 0 {
            broken.push(format!("{} before xrBeginSession ended", call.label()));
        }
    }
    for Run {
        waits,
        begins,
        ends,
    } in &runs
    {
        let mut must_follow = |later: &Call, earlier: Option<&&Call>, what: &str| {
            if !earlier.is_some_and(|earlier| later.follows(earlier)) {
                broken.push(format!("{} before {what} ended", later.label()));
            }
        };
        for (k, begin) in begins.iter().enumerate() {
            must_follow(begin, waits.get(k), "its xrWaitFrame");
            if k > 0 {
                must_follow(begin, ends.get(k - 1), "the xrEndFrame of the frame before");
            }
        }
        for (k, wait) in waits.iter().enumerate().skip(1) {
            must_follow(
                wait,
                begins.get(k - 1),
                "the xrBeginFrame of the frame before",
            );
        }
        for (k, end) in ends.iter().enumerate() {
            must_follow(end, begins.get(k), "its xrBeginFrame");
        }
        for (wait, end) in waits.iter().zip(ends) {
            let predicted: Option<i64> = after(&wait.outputs, "predicted_display_time: ");
            let shown: Option<i64> = after(&end.arguments, "display_time=");
            if predicted.is_none() || predicted != shown {
                broken.push(format!(
                    "{} has display time {shown:?}, but {} predicted {predicted:?}",
                    end.label(),
                    wait.label()
                ));
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Image {
    Released,
    Acquired,
    Waited,
}

struct Chain<'a> {
    session: Option<u64>,
    size: [i64; 2],
    array_size: u32,
    image: Image,
    ever_released: bool,
    last: &'a Call,
}

fn images_and_views(calls: &[Call], broken: &mut Vec<String>) {
    let mut chains: BTreeMap<u64, Chain> = BTreeMap::new();
    for call in calls.iter().filter(|call| call.succeeded()) {
        let expected = match call.name.as_str() {
            "xrCreateSwapchain" => {
                let made = (|| {
                    let chain = Chain {
                        session: call.session(),
                        size: numbers(&call.arguments, [" width: ", " height: "])?,
                        array_size: after(&call.arguments, " array_size: ")?,
                        image: Image::Released,
                        ever_released: false,
                        last: call,
                    };
                    Some((after(&call.outputs, "out=Swapchain(")?, chain))
                })();
                match made {
                    Some((handle, chain)) => {
                        chains.insert(handle, chain);
                    }
                    None => broken.push(format!("{} is unreadable", call.label())),
                }
                continue;
            }
            "xrEndFrame" => {
                match views(call) {
                    Some(views) => {
                        for view in views {
                            if let Err(text) = check_view(&view, call, &chains) {
                                broken.push(format!("{}: {text}", call.label()));
                            }
                        }
                    }
                    None => broken.push(format!("{} has an unreadable view", call.label())),
                }
                continue;
            }
            "xrAcquireSwapchainImage" => Image::Released,
            "xrWaitSwapchainImage" => Image::Acquired,
            "xrReleaseSwapchainImage" => Image::Waited,
            _ => continue,
        };
        let handle: Option<u64> = after(&call.arguments, "swapchain=Swapchain(");
        let Some(chain) = handle.and_then(|handle| chains.get_mut(&handle)) else {
            broken.push(format!("{} on an unknown swapchain", call.label()));
            continue;
        };
        if chain.image != expected || !call.follows(chain.last) {
            broken.push(format!(
                "{} after {}, the image was {:?}",
                call.label(),
                chain.last.label(),
                chain.image
            ));
        }
        chain.last = call;
        chain.image = match expected {
            Image::Released => Image::Acquired,
            // Not a failure in OpenXR, but the image is not ready.
            Image::Acquired if call.result == "TIMEOUT_EXPIRED" => Image::Acquired,
            Image::Acquired => Image::Waited,
            Image::Waited => {
                chain.ever_released = true;
                Image::Released
            }
        };
    }
}

fn check_view(view: &View, end: &Call, chains: &BTreeMap<u64, Chain>) -> Result<(), String> {
    let fail = |text: &str| Err(format!("{text}: {view:?}"));
    let Some(chain) = chains.get(&view.swapchain) else {
        return fail("unknown swapchain");
    };
    if chain.session != end.session() {
        return fail("swapchain of another session");
    }
    if !chain.ever_released || chain.image != Image::Released || !end.follows(chain.last) {
        return fail("swapchain without a released image");
    }
    let [x, y, width, height] = view.rect;
    let inside = x >= 0 && y >= 0 && x + width <= chain.size[0] && y + height <= chain.size[1];
    if width <= 0 || height <= 0 || !inside {
        return fail("bad rectangle");
    }
    if view.layer >= chain.array_size {
        return fail("bad array index");
    }
    let mut all = view
        .orientation
        .iter()
        .chain(&view.position)
        .chain(&view.angles);
    if !all.all(|number| number.is_finite()) {
        return fail("a number is not finite");
    }
    let length = view.orientation.iter().map(|q| q * q).sum::<f64>().sqrt();
    if (length - 1.0).abs() > 0.001 {
        return fail("the rotation is not normalised");
    }
    let [left, right, up, down] = view.angles;
    if left >= right || down >= up {
        return fail("bad field of view");
    }
    Ok(())
}

fn bindings_before_attach(calls: &[Call], broken: &mut Vec<String>) {
    // OxiVR has one instance at a time.
    let mut attached = false;
    for call in calls {
        match call.name.as_str() {
            "xrCreateInstance" => attached = false,
            "xrAttachSessionActionSets" => attached = true,
            "xrCreateAction" | "xrSuggestInteractionProfileBindings" if attached => {
                broken.push(format!(
                    "{} after xrAttachSessionActionSets of the instance",
                    call.label()
                ));
            }
            _ => {}
        }
    }
}

/// `XrTime` of XRMimic is the performance counter in nanoseconds, so a forgotten conversion gives
/// the right number. Only the missing call shows the mistake.
fn clock_conversions(calls: &[Call], broken: &mut Vec<String>) {
    let count = |name| named(calls, name).count();
    let to_counter = count("xrConvertTimeToWin32PerformanceCounterKHR");
    let waits = count("xrWaitFrame");
    if to_counter < waits {
        broken.push(format!(
            "{waits} xrWaitFrame, but only {to_counter} xrConvertTimeToWin32PerformanceCounterKHR"
        ));
    }
    if count("xrLocateSpace") > 0 && count("xrConvertWin32PerformanceCounterToTimeKHR") == 0 {
        broken.push("xrLocateSpace, but no xrConvertWin32PerformanceCounterToTimeKHR".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Name, arguments, result and outputs of a call.
    type Step = [String; 4];

    fn step(name: &str, arguments: &str, result: &str, outputs: &str) -> Step {
        [name, arguments, result, outputs].map(str::to_owned)
    }

    fn line(
        number: usize,
        start_us: usize,
        us: usize,
        [name, args, result, outs]: &Step,
    ) -> String {
        let outs = match outs.as_str() {
            "" => String::new(),
            outs => format!(" => {outs}"),
        };
        let ms = start_us as f64 / 1000.0;
        format!("#{number} {ms:.3} ms [t1] {name}({args}) -> {result} ({us} us){outs}\n")
    }

    /// One call after the other.
    fn text(steps: &[Step]) -> String {
        let lines = steps.iter().enumerate();
        lines.map(|(i, s)| line(i + 1, i * 100, 50, s)).collect()
    }

    fn calls(steps: &[Step]) -> Vec<Call> {
        read(&text(steps)).unwrap()
    }

    fn view(x: f32) -> String {
        format!(
            "{{pose=Posef {{ orientation: Quaternionf {{ x: 0.0, y: 0.0, z: 0.0, w: 1.0 }}, \
             position: Vector3f {{ x: {x:?}, y: 1.6, z: 0.0 }} }}, fov=Fovf {{ angle_left: -0.8, \
             angle_right: 0.7, angle_up: 0.8, angle_down: -0.85 }}, swapchain=Swapchain(9), \
             rect=Rect2Di {{ offset: Offset2Di {{ x: 0, y: 0 }}, extent: Extent2Di {{ width: 512, \
             height: 512 }} }}, layer=0}}"
        )
    }

    fn start(session: u32) -> [Step; 3] {
        [
            step(
                "xrCreateSession",
                "instance=Instance(1), info={system=SystemId(1), flags=0}, out=0x1",
                "SUCCESS",
                &format!("out=Session({session})"),
            ),
            step(
                "xrAttachSessionActionSets",
                &format!("session=Session({session}), info={{action_sets=[ActionSet(2 \"a\")]}}"),
                "SUCCESS",
                "",
            ),
            begin(session),
        ]
    }

    fn begin(session: u32) -> Step {
        let arguments = format!("session=Session({session}), info=SessionBeginInfo {{ .. }}");
        step("xrBeginSession", &arguments, "SUCCESS", "")
    }

    fn call(session: u32, name: &str) -> Step {
        step(name, &format!("session=Session({session})"), "SUCCESS", "")
    }

    fn image(name: &str) -> Step {
        step(name, "swapchain=Swapchain(9), _info=null", "SUCCESS", "")
    }

    /// Wait and begin.
    fn open(session: u32, time: u64) -> [Step; 3] {
        [
            step(
                "xrWaitFrame",
                &format!("session=Session({session}), _info=null, state=0x1"),
                "SUCCESS",
                &format!(
                    "state=FrameState {{ ty: FRAME_STATE, next: 0x0, predicted_display_time: \
                     {time}, predicted_display_period: 11.111111ms, should_render: true }}"
                ),
            ),
            step(
                "xrConvertTimeToWin32PerformanceCounterKHR",
                "_instance=Instance(1), t=1 ns, out=0x1",
                "SUCCESS",
                "out=1",
            ),
            call(session, "xrBeginFrame"),
        ]
    }

    fn end(session: u32, time: u64, layers: &str) -> Step {
        let arguments = format!(
            "session=Session({session}), info={{display_time={time} ns, blend=OPAQUE, \
             layers=[{layers}]}}"
        );
        step("xrEndFrame", &arguments, "SUCCESS", "")
    }

    /// A whole frame of the game session.
    fn frame(time: u64) -> Vec<Step> {
        let layer = format!(
            "Projection{{space=Space(12), flags=CompositionLayerFlags(0), views=[{}, {}]}}",
            view(-0.032),
            view(0.032)
        );
        let mut steps = open(5, time).to_vec();
        steps.push(image("xrAcquireSwapchainImage"));
        steps.push(image("xrWaitSwapchainImage"));
        steps.push(image("xrReleaseSwapchainImage"));
        steps.push(end(5, time, &layer));
        steps
    }

    /// Probe session 3, then game session 5 with a stop while a frame is open, and a restart.
    fn good() -> Vec<Step> {
        let mut steps = vec![
            step(
                "xrCreateInstance",
                "info={app=\"OxiVR\" v1, engine=\"OxiVR\" v1, api=1.0.0, layers=[], \
                 extensions=[]}, out=0xf802b9e03cc0",
                "SUCCESS",
                "out=Instance(1)",
            ),
            step(
                "xrGetInstanceProcAddr",
                "instance=Instance(1), name=\"xrNothing\", out=0x1",
                "ERROR_FUNCTION_UNSUPPORTED",
                "",
            ),
            step(
                "xrGetD3D11GraphicsRequirementsKHR",
                "instance=Instance(1), system=SystemId(1), req=0x1",
                "SUCCESS",
                "req={adapter_luid=0xffffffff:0xa1b2, min_feature_level=0xb000}",
            ),
            step(
                "xrCreateAction",
                "set=ActionSet(2 \"a\"), info={name=\"hand\"}, out=0x1",
                "SUCCESS",
                "out=Action(4)",
            ),
            step(
                "xrSuggestInteractionProfileBindings",
                "instance=Instance(1), info={}",
                "SUCCESS",
                "",
            ),
        ];
        steps.extend(start(3));
        steps.extend(open(3, 10));
        steps.push(end(3, 10, ""));
        steps.push(call(3, "xrLocateViews"));
        steps.push(call(3, "xrDestroySession"));
        steps.extend(start(5));
        steps.push(step(
            "xrCreateSwapchain",
            "session=Session(5), info=SwapchainCreateInfo { ty: SWAPCHAIN_CREATE_INFO, format: \
             29, sample_count: 1, width: 512, height: 512, face_count: 1, array_size: 1, \
             mip_count: 1 }, out=0x1",
            "SUCCESS",
            "out=Swapchain(9)",
        ));
        steps.push(step(
            "xrConvertWin32PerformanceCounterToTimeKHR",
            "_instance=Instance(1), counter=1, out=0x1",
            "SUCCESS",
            "out=1",
        ));
        steps.push(step(
            "xrLocateSpace",
            "space=Space(12), base=Space(13), time=1 ns, loc=0x1",
            "SUCCESS",
            "",
        ));
        steps.extend(frame(20));
        steps.push(step(
            "XRMimic script",
            "<source> PASSED: 0 checks, 0 failed, 3 frames, 0.1 s",
            "SUCCESS",
            "",
        ));
        steps.extend(frame(30));
        steps.extend(open(5, 40));
        steps.push(call(5, "xrEndSession"));
        steps.push(begin(5));
        steps.extend(frame(50));
        steps.push(call(5, "xrEndSession"));
        steps.push(call(5, "xrDestroySession"));
        steps
    }

    /// The runtime goes away while a frame is begun and the next one waited. Everything starts again
    /// with a new instance, whose handles are new.
    #[test]
    fn good_log_with_a_loss() {
        let first = good();
        let mut steps = first[..at(&first, "xrEndSession", 1)].to_vec();
        steps.extend(open(5, 60));
        steps.extend(open(5, 70)[..2].iter().cloned());
        steps.push(call(5, "xrDestroySession"));
        for [name, arguments, result, outputs] in first {
            let new = |text: String| {
                text.replace("Session(3)", "Session(23)")
                    .replace("Session(5)", "Session(25)")
                    .replace("Swapchain(9)", "Swapchain(29)")
            };
            steps.push([name, new(arguments), result, new(outputs)]);
        }
        let calls = calls(&steps);
        assert_eq!(audit(&calls, &[]), Vec::<String>::new());
        assert_eq!(game_session(&calls)[0].session(), Some(25));
    }

    /// Where the k-th call with this name stands.
    fn at(steps: &[Step], name: &str, k: usize) -> usize {
        let mut found = (0..steps.len()).filter(|&i| steps[i][0] == name);
        found.nth(k).unwrap()
    }

    /// Changes the good log and gives back what the audit says about it.
    #[track_caller]
    fn broken(change: impl FnOnce(&mut Vec<Step>)) -> Vec<String> {
        let mut steps = good();
        change(&mut steps);
        let broken = audit(&calls(&steps), &[]);
        assert!(!broken.is_empty(), "the audit found nothing");
        broken
    }

    #[track_caller]
    fn assert_only(broken: Vec<String>, text: &str) {
        assert!(broken.iter().all(|b| b.contains(text)), "{broken:#?}");
    }

    #[test]
    fn sample_lines_of_the_simulator() {
        let text = "\
#2 0.627 ms [t1] xrCreateInstance(info={app=\"OxiVR\" v1, engine=\"OxiVR\" v1, api=1.0.0, layers=[], extensions=[]}, out=0xf802b9e03cc0) -> SUCCESS (1865 us) => out=Instance(1)
#6 2.758 ms [t1] xrPollEvent(instance=Instance(1), buf=0xb66661d963f0) -> EVENT_UNAVAILABLE (10 us)
#7 1.000 ms [t12] xrStringToPath(instance=Instance(1), s=\"odd) -> text (x\", out=0x1) -> SUCCESS (3 us) => out=7 \"/user\"
#512 9123.456 ms [t7] XRMimic script(<source> PASSED: 0 checks, 0 failed, 3 frames, 0.1 s) -> SUCCESS (0 us)
#513 9123.500 ms [t7] xrEndFr";
        let calls = read(text).unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "xrCreateInstance");
        assert_eq!((calls[0].start_us, calls[0].end_us), (627, 2492));
        assert_eq!(calls[0].outputs, "out=Instance(1)");
        assert_eq!(calls[1].outputs, "out=7 \"/user\"");
        assert!(calls[1].arguments.contains("odd) -> text (x"));
        assert_eq!(read("").unwrap(), []);
        assert_eq!(read("#1 0.1").unwrap(), []);
    }

    #[test]
    fn unknown_lines_are_refused() {
        for line in [
            "hello",
            "",
            "#1 0.1 ms [t1] xrWaitFrame",
            "#1 0.1 ms [t1] xrWaitFrame() -> SUCCESS",
            "#1 0.1 ms [t1] xrWaitFrame() -> SUCCESS (1 us) and more",
            "#x 0.1 ms [t1] xrWaitFrame() -> SUCCESS (1 us)",
        ] {
            assert!(read(&format!("{line}\n")).is_err(), "{line}");
        }
    }

    #[test]
    fn good_log_with_stop_and_restart() {
        assert_eq!(audit(&calls(&good()), &[]), Vec::<String>::new());
    }

    #[test]
    fn game_session_is_the_last_one() {
        let all = calls(&good());
        let game = game_session(&all);
        assert!(game.iter().all(|call| call.session() == Some(5)));
        assert_eq!(shown(&game).len(), 3);
        assert_eq!(named(&game, "xrEndSession").count(), 2);
        assert_eq!(begins_without_picture(&game), Vec::<String>::new());
        assert_eq!(game_session(&all[..5]), []);
        // A game without Direct3D 11 stays in the first session.
        let end = at(&good(), "xrDestroySession", 0);
        let only = game_session(&all[..=end]);
        assert!(!only.is_empty() && only.iter().all(|call| call.session() == Some(3)));

        let mut steps = good();
        let last = at(&steps, "xrEndFrame", 3);
        steps.remove(last);
        let game = game_session(&calls(&steps));
        assert_eq!(begins_without_picture(&game).len(), 1);
    }

    #[test]
    fn values_of_a_shown_frame() {
        let all = calls(&good());
        let views = views(shown(&all)[0]).unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].orientation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(views[0].position, [-0.032, 1.6, 0.0]);
        assert_eq!(views[1].position, [0.032, 1.6, 0.0]);
        assert_eq!(views[1].angles, [-0.8, 0.7, 0.8, -0.85]);
        assert_eq!(views[1].rect, [0, 0, 512, 512]);
        assert_eq!((views[1].swapchain, views[1].layer), (9, 0));
        assert_eq!(adapter(&all), Some((0xffff_ffff, 0xa1b2)));
    }

    #[test]
    fn rule_1_results() {
        // After the restart; no test may allow it.
        let discarded = broken(|steps| {
            let i = at(steps, "xrBeginFrame", 4);
            steps[i][2] = "FRAME_DISCARDED".into();
        });
        assert_only(discarded, "FRAME_DISCARDED");

        let mut steps = good();
        steps.push(step(
            "xrDestroySwapchain",
            "swapchain=Swapchain(9)",
            "ERROR_HANDLE_INVALID",
            "",
        ));
        let calls = calls(&steps);
        assert_only(audit(&calls, &[]), "ERROR_HANDLE_INVALID");
        assert_eq!(audit(&calls, &[]).len(), 1);
        assert!(audit(&calls, &["ERROR_HANDLE_INVALID"]).is_empty());
    }

    #[test]
    fn rule_2_one_session() {
        let found = broken(|steps| {
            let i = at(steps, "xrDestroySession", 0);
            let destroy = steps.remove(i);
            steps.insert(i + 1, destroy);
        });
        assert_only(found, "still exists");
    }

    #[test]
    fn rule_3_views_after_begin() {
        let found = broken(|steps| {
            let begin = at(steps, "xrBeginSession", 0);
            steps.insert(begin, call(3, "xrLocateViews"));
        });
        assert_only(found, "xrLocateViews before xrBeginSession");
    }

    #[test]
    fn rule_4_frame_order() {
        let found = broken(|steps| {
            let wait = at(steps, "xrWaitFrame", 1);
            steps.swap(wait, wait + 2);
        });
        assert_only(found, "before its xrWaitFrame");

        let found = broken(|steps| {
            let begin = at(steps, "xrBeginFrame", 1);
            let end = at(steps, "xrEndFrame", 1);
            steps.swap(begin, end);
        });
        assert!(found.iter().any(|b| b.contains("before its xrBeginFrame")));

        // Two begins without an end between them.
        let found = broken(|steps| {
            let end = at(steps, "xrEndFrame", 1);
            steps.remove(end);
        });
        assert!(
            found
                .iter()
                .any(|b| b.contains("the xrEndFrame of the frame before"))
        );

        // The second wait before the first begin.
        let found = broken(|steps| {
            let second = at(steps, "xrWaitFrame", 2);
            let wait = steps.remove(second);
            let begin = at(steps, "xrBeginFrame", 1);
            steps.insert(begin, wait);
        });
        assert_only(found, "the xrBeginFrame of the frame before");

        let found = broken(|steps| {
            let begin = at(steps, "xrBeginSession", 0);
            steps.swap(begin, begin + 3);
        });
        assert!(
            found
                .iter()
                .any(|b| b.contains("xrWaitFrame before xrBeginSession"))
        );
    }

    #[test]
    fn rule_4_overlapping_threads() {
        let render = |third_wait| {
            let steps = good();
            let first_session = at(&steps, "xrDestroySession", 0) + 1;
            let mut log = text(&steps[..first_session]);
            for (i, step) in start(5).iter().enumerate() {
                log += &line(100 + i, 10_000 + i * 100, 50, step);
            }
            // The next wait runs on another thread while the first frame ends.
            for (i, (start, us, step)) in [
                (11_000, 50, &open(5, 20)[0]),
                (11_060, 5, &open(5, 20)[1]),
                (11_100, 50, &open(5, 20)[2]),
                (third_wait, 900, &open(5, 30)[0]),
                (11_300, 200, &end(5, 20, "")),
                (12_100, 5, &open(5, 30)[1]),
                (12_200, 50, &open(5, 30)[2]),
                (12_300, 50, &end(5, 30, "")),
            ]
            .into_iter()
            .enumerate()
            {
                log += &line(200 + i, start, us, step);
            }
            audit(&read(&log).unwrap(), &[])
        };
        assert_eq!(render(11_146), Vec::<String>::new());
        assert_only(render(11_120), "the xrBeginFrame of the frame before");
    }

    #[test]
    fn rule_5_display_time() {
        let found = broken(|steps| {
            let end = at(steps, "xrEndFrame", 1);
            steps[end][1] = steps[end][1].replace("display_time=20 ns", "display_time=21 ns");
        });
        assert_only(found, "display time");
    }

    #[test]
    fn rule_6_image_order() {
        for name in [
            "xrAcquireSwapchainImage",
            "xrWaitSwapchainImage",
            "xrReleaseSwapchainImage",
        ] {
            let found = broken(|steps| {
                let i = at(steps, name, 1);
                steps.remove(i);
            });
            assert!(
                found.iter().any(|b| b.contains("the image was")),
                "{found:?}"
            );
        }
        // A wait that ran out of time does not make the image ready.
        let found = broken(|steps| {
            let i = at(steps, "xrWaitSwapchainImage", 1);
            steps[i][2] = "TIMEOUT_EXPIRED".into();
        });
        assert!(found[0].contains("the image was Acquired"), "{found:?}");
    }

    #[test]
    fn rule_7_views() {
        for (from, to, text) in [
            (
                "swapchain=Swapchain(9)",
                "swapchain=Swapchain(8)",
                "unknown swapchain",
            ),
            ("width: 512", "width: 513", "bad rectangle"),
            ("width: 512", "width: 0", "bad rectangle"),
            ("Offset2Di { x: 0", "Offset2Di { x: -1", "bad rectangle"),
            ("layer=0", "layer=1", "bad array index"),
            ("w: 1.0", "w: 0.99", "not normalised"),
            ("y: 1.6", "y: NaN", "not finite"),
            ("y: 1.6", "y: inf", "not finite"),
            ("angle_left: -0.8", "angle_left: 0.8", "bad field of view"),
            ("angle_down: -0.85", "angle_down: 0.85", "bad field of view"),
            ("angle_up: 0.8", "angle_up: ?", "unreadable view"),
        ] {
            let found = broken(|steps| {
                let end = at(steps, "xrEndFrame", 1);
                steps[end][1] = steps[end][1].replace(from, to);
            });
            assert_only(found, text);
        }
        // The first frame without any released image.
        let found = broken(|steps| {
            let acquire = at(steps, "xrAcquireSwapchainImage", 0);
            steps.drain(acquire..acquire + 3);
        });
        assert_only(found, "without a released image");
        // A chain of the session before.
        let found = broken(|steps| {
            let create = at(steps, "xrCreateSwapchain", 0);
            steps[create][1] = steps[create][1].replace("Session(5)", "Session(3)");
        });
        assert_only(found, "another session");
    }

    #[test]
    fn rule_8_bindings() {
        for name in ["xrCreateAction", "xrSuggestInteractionProfileBindings"] {
            let found = broken(|steps| {
                let i = at(steps, name, 0);
                let late = steps[i].clone();
                steps.push(late);
            });
            assert_only(found, "after xrAttachSessionActionSets");
        }
        // A new instance starts again.
        let mut steps = good();
        let second = [0, 3, 4].map(|i| steps[i].clone());
        steps.extend(second);
        assert!(audit(&calls(&steps), &[]).is_empty());
    }

    #[test]
    fn rule_9_clock() {
        for name in [
            "xrConvertTimeToWin32PerformanceCounterKHR",
            "xrConvertWin32PerformanceCounterToTimeKHR",
        ] {
            let found = broken(|steps| {
                let i = at(steps, name, 0);
                steps.remove(i);
            });
            assert_only(found, name);
        }
    }
}
