//! The debug mode: what the game asks LibOVR for, what OxiVR asks the OpenXR runtime for, and the
//! answers, in a log of its own beside that of `oxivr_core::log`. Off, it is one look at a flag.
//!
//! The log gets a line when a text changes, and once per second a summary of all calls. A thread of
//! its own writes both, so no thread of the game waits for the disk because of the debug mode.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::mem;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use oxivr_core::abi::{LOG_DEBUG, LOG_ERROR, LOG_INFO};
use oxivr_core::log::{DEBUG_LOG, clock, line, open, write_file};
use oxivr_core::names::DEBUG;

const SECOND: Duration = Duration::from_secs(1);

/// The step of the times in the log. A shorter call cannot be lined up with anything.
const STEP: Duration = Duration::from_millis(1);

/// The lines in one second under one name. More than fingers can do, and fewer than a game that
/// changes something in every frame.
const MAX_CHANGES: u32 = 20;

/// Lines that wait for the disk.
const MAX_WAITING: usize = 1024;

/// The size of one log. Hours of play, and 50 logs stay on the disk.
const MAX_BYTES: usize = 32 << 20;

/// Of `Record::changes`, because a game may invent names.
const MAX_NAMES: usize = 1000;

pub fn is_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(DEBUG).is_some_and(|value| value == "1"))
}

/// Writes the name and the text when the text is another one than the last under this name. The
/// arguments are formatted only in the debug mode. What selects something belongs into the name.
#[macro_export]
macro_rules! changed {
    ($name:expr, $($text:tt)+) => {
        if $crate::debug::is_on() {
            $crate::debug::changed(::std::convert::AsRef::<str>::as_ref(&$name), ::std::format!($($text)+));
        }
    };
}

/// See `changed!`.
pub fn changed(name: &str, text: String) {
    // A statement of its own, so its lock ends before the next one.
    let change = record().change(name, text);
    send(change);
}

/// Notes a number that may change in every frame. The summary has its lowest and highest value.
pub fn value(name: String, value: f32) {
    if is_on() {
        record().value(name, value);
    }
}

/// Queues the summary of the last calls. `ovr_Shutdown` calls it, because the process may end soon.
pub fn finish() {
    if is_on() {
        send(summary());
    }
}

thread_local! {
    /// The time in calls that have a row of their own, since the running `game_call` began.
    static OUTSIDE: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Runs a call of the game. `closure` is the type name of a closure in the export. Only our own
/// time counts, without the calls that have a row of their own.
pub fn game_call<T>(
    closure: &'static str,
    answer: impl FnOnce(&T) -> Option<i32>,
    run: impl FnOnce() -> T,
) -> T {
    if !is_on() {
        return run();
    }
    // `try_with`, because a game may call us from a thread that is already ending.
    let before = OUTSIDE.try_with(Cell::take).unwrap_or_default();
    let start = Instant::now();
    let result = run();
    let took = start.elapsed();
    // For an export that calls this one, all of it is outside.
    let outside = OUTSIDE.try_with(|outside| outside.replace(before + took));
    let own = took.saturating_sub(outside.unwrap_or_default());
    note((export(closure), answer(&result)), own, took);
    result
}

/// Runs a call that we make to the OpenXR runtime or to XInput.
pub fn outside<T>(
    name: &'static str,
    answer: impl FnOnce(&T) -> i32,
    run: impl FnOnce() -> T,
) -> T {
    if !is_on() {
        return run();
    }
    let start = Instant::now();
    let result = run();
    let took = start.elapsed();
    let _ = OUTSIDE.try_with(|outside| outside.set(outside.get() + took));
    note((name, Some(answer(&result))), took, took);
    result
}

/// `took` is what counts, and the call began `since` ago.
fn note(call: Call, took: Duration, since: Duration) {
    let long = record().call(call, took, SystemTime::now() - since);
    send(long);
}

/// `ovr_EndFrame` from `oxivr::exports::frame::ovr_EndFrame::{{closure}}`.
fn export(closure: &'static str) -> &'static str {
    let mut parts = closure.rsplit("::");
    parts.find(|part| *part != "{{closure}}").unwrap_or(closure)
}

/// The name and the answer.
type Call = (&'static str, Option<i32>);

/// The calls of one kind.
struct Calls {
    count: u32,
    sum: Duration,
    longest: Duration,
    /// When the longest one began.
    at: SystemTime,
}

/// What one summary tells.
#[derive(Default)]
struct Second {
    calls: BTreeMap<Call, Calls>,
    /// The lowest and the highest one.
    values: BTreeMap<String, [f32; 2]>,
    /// The names with more than `MAX_CHANGES`, how many more, and the last text.
    more: Vec<(String, u32, String)>,
    /// Texts under new names beyond `MAX_NAMES`.
    nameless: u32,
}

#[derive(Default)]
struct Change {
    last: String,
    /// Since the last summary.
    count: u32,
}

/// Its lock is held only for a moment, below every other one, and never while a text is made of it.
#[derive(Default)]
struct Record {
    second: Second,
    /// The average call of each kind in the last second that had one.
    usual: BTreeMap<Call, Duration>,
    changes: BTreeMap<String, Change>,
}

fn record() -> MutexGuard<'static, Record> {
    static RECORD: LazyLock<Mutex<Record>> = LazyLock::new(Mutex::default);
    RECORD.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Record {
    /// The line for the log. `None`: nothing new, or too much of it in this second.
    fn change(&mut self, name: &str, text: String) -> Option<String> {
        let is_new = !self.changes.contains_key(name);
        if is_new && self.changes.len() >= MAX_NAMES {
            self.second.nameless += 1;
            return None;
        }
        let change = self.changes.entry(name.to_owned()).or_default();
        if !is_new && change.last == text {
            return None;
        }
        change.last = text;
        change.count += 1;
        (change.count <= MAX_CHANGES).then(|| format!("{name}: {}", change.last))
    }

    fn value(&mut self, name: String, value: f32) {
        let [low, high] = self.second.values.entry(name).or_insert([value; 2]);
        *low = low.min(value);
        *high = high.max(value);
    }

    /// The line for a call that is unusually long: it took more than twice the average call of its
    /// kind in the last second that had one. An average, because the longest one would hide a stall
    /// that comes back in every second.
    fn call(&mut self, call: Call, took: Duration, at: SystemTime) -> Option<String> {
        let calls = self.second.calls.entry(call).or_insert(Calls {
            count: 0,
            sum: Duration::ZERO,
            longest: Duration::ZERO,
            at,
        });
        calls.count += 1;
        calls.sum += took;
        if took > calls.longest {
            (calls.longest, calls.at) = (took, at);
        }
        let usual = self.usual.get(&call)?;
        if took < STEP || took <= *usual * 2 {
            return None;
        }
        let text = format!("{:.3} ms at {}", ms(took), clock(at));
        self.change(&format!("long {}", call.0), text)
    }

    /// Begins a new second and gives the old one.
    fn take(&mut self) -> Second {
        let mut second = mem::take(&mut self.second);
        let usual = second.calls.iter();
        // A kind without a call keeps its average: a call that hangs for longer than a second leaves
        // such a second behind, and it must still count as long.
        self.usual
            .extend(usual.map(|(call, calls)| (*call, calls.sum / calls.count)));
        for (name, change) in &mut self.changes {
            let count = mem::take(&mut change.count);
            if count > MAX_CHANGES {
                let more = (name.clone(), count - MAX_CHANGES, change.last.clone());
                second.more.push(more);
            }
        }
        second
    }
}

impl Second {
    /// One row for each call, number and name. Empty when nothing has happened.
    fn text(&self) -> String {
        let mut text = String::new();
        // Writing into a text cannot fail.
        for ((name, answer), calls) in &self.calls {
            let answer = answer.map_or(String::new(), |answer| format!(" = {answer}"));
            let _ = write!(
                text,
                "\n  {name}{answer}: {}x, {:.3} ms, longest {:.3} ms at {}",
                calls.count,
                ms(calls.sum),
                ms(calls.longest),
                clock(calls.at),
            );
        }
        for (name, [low, high]) in &self.values {
            // Most triggers and sticks rest most of the time.
            if [*low, *high] != [0.0; 2] {
                let _ = write!(text, "\n  {name}: {low:.3} to {high:.3}");
            }
        }
        for (name, more, last) in &self.more {
            let _ = write!(text, "\n  {name}: {more} more changes, now {last}");
        }
        if self.nameless > 0 {
            let _ = write!(
                text,
                "\n  {} lines were left out, too many names",
                self.nameless
            );
        }
        text
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Lines that found no place in the queue.
static LEFT_OUT: AtomicU32 = AtomicU32::new(0);

/// `None` when nothing has happened since the last one.
fn summary() -> Option<String> {
    // A statement of its own, so the lock ends before the text is made.
    let second = record().take();
    let mut text = second.text();
    let lost = LEFT_OUT.swap(0, Ordering::Relaxed);
    if lost > 0 {
        let _ = write!(
            text,
            "\n  {lost} lines were left out, the disk was too slow"
        );
    }
    (!text.is_empty()).then(|| format!("summary{text}"))
}

/// Queues a line for the thread that writes, without waiting.
fn send(text: Option<String>) {
    let Some(text) = text else { return };
    static LINES: OnceLock<Option<SyncSender<String>>> = OnceLock::new();
    let lines = LINES.get_or_init(|| {
        let (lines, queue) = sync_channel(MAX_WAITING);
        let writer = thread::Builder::new().spawn(move || write(&queue));
        writer
            .map(|_| lines)
            .map_err(|e| write_file(LOG_ERROR, &format!("no thread for the debug mode: {e}")))
            .ok()
    });
    if let Some(lines) = lines
        && lines.try_send(line(LOG_DEBUG, &text)).is_err()
    {
        LEFT_OUT.fetch_add(1, Ordering::Relaxed);
    }
}

/// The thread that writes, until the process ends. Each line goes to Windows at once, so a crash of
/// the game loses only the lines in the queue and the calls since the last summary.
fn write(queue: &Receiver<String>) {
    let Some(mut file) = open(DEBUG_LOG) else {
        return write_file(LOG_ERROR, "the debug mode cannot open its log");
    };
    write_file(
        LOG_INFO,
        &format!("the debug mode is on; its log lies beside this one and ends with {DEBUG_LOG}"),
    );
    let mut left = MAX_BYTES;
    let mut put = |text: String| {
        let text = if text.len() <= left {
            left -= text.len();
            text
        } else if left > 0 {
            left = 0;
            line(LOG_DEBUG, "this log is full, the rest is left out")
        } else {
            return;
        };
        // Like every log: one that cannot be written is ignored.
        let _ = file.write_all(text.as_bytes());
    };
    let mut next = Instant::now() + SECOND;
    loop {
        if let Ok(line) = queue.recv_timeout(next.saturating_duration_since(Instant::now())) {
            put(line);
        }
        if Instant::now() >= next {
            next = Instant::now() + SECOND;
            if let Some(text) = summary() {
                put(line(LOG_DEBUG, &text));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::type_name_of_val;

    fn at(ms: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_millis(ms)
    }

    const fn us(us: u64) -> Duration {
        Duration::from_micros(us)
    }

    const FRAME: Call = ("xrEndFrame", Some(0));

    /// The lines of 120 calls in the second that begins at `start`.
    fn frames(record: &mut Record, start: u64, took: impl Fn(u64) -> Duration) -> Vec<String> {
        let calls = 0..120;
        calls
            .filter_map(|i| record.call(FRAME, took(i), at(start + i * 1000 / 120)))
            .collect()
    }

    #[test]
    fn only_changes_are_written() {
        let mut record = Record::default();
        let mut change = |name, text: &str| record.change(name, text.to_owned());
        assert_eq!(change("a", "1").unwrap(), "a: 1");
        assert_eq!(change("a", "1"), None);
        assert_eq!(change("a", "2").unwrap(), "a: 2");
        assert_eq!(change("b", "2").unwrap(), "b: 2");
        assert_eq!(change("a", "2"), None);
        assert_eq!(record.take().text(), "");
        assert_eq!(record.change("a", "2".to_owned()), None);
        // The first text counts, even an empty one.
        assert_eq!(record.change("c", String::new()).unwrap(), "c: ");
    }

    #[test]
    fn a_text_that_changes_in_every_frame() {
        let mut record = Record::default();
        for second in 0..2 {
            let lines = (0..120).filter_map(|i| record.change("a", format!("{second} {i}")));
            assert_eq!(lines.count(), 20);
            assert_eq!(
                record.take().text(),
                format!("\n  a: 100 more changes, now {second} 119")
            );
        }

        let mut record = Record::default();
        let lines = (0..2000).filter_map(|i| record.change(&i.to_string(), "1".to_owned()));
        assert_eq!(lines.count(), 1000);
        assert_eq!(record.changes.len(), 1000);
        assert_eq!(
            record.take().text(),
            "\n  1000 lines were left out, too many names"
        );
        assert_eq!(record.take().text(), "");
        // The known names still work.
        assert!(record.change("0", "2".to_owned()).is_some());
    }

    #[test]
    fn calls_of_a_second() {
        let mut record = Record::default();
        for (call, took, ms) in [
            (("b", Some(0)), 20, 1000),
            (("b", Some(0)), 3000, 1250),
            (("b", Some(0)), 30, 1500),
            (("b", Some(-1)), 5, 2000),
            (("a", None), 1, 3_600_000),
        ] {
            assert_eq!(record.call(call, us(took), at(ms)), None);
        }
        for value in [0.0, 0.25, -0.5] {
            record.value("stick".to_owned(), value);
            record.value("trigger".to_owned(), 0.0);
        }
        assert_eq!(
            record.take().text(),
            "\n  a: 1x, 0.001 ms, longest 0.001 ms at 01:00:00.000\
             \n  b = -1: 1x, 0.005 ms, longest 0.005 ms at 00:00:02.000\
             \n  b = 0: 3x, 3.050 ms, longest 3.000 ms at 00:00:01.250\
             \n  stick: -0.500 to 0.250"
        );
        assert_eq!(record.take().text(), "");
    }

    #[test]
    fn unusually_long_calls() {
        let mut record = Record::default();
        let stalls = |i| match i % 30 {
            7 => us(10_000),
            _ => us(250 + i % 3),
        };
        assert_eq!(frames(&mut record, 0, stalls), [""; 0]);
        for second in 1..3 {
            record.take();
            let lines = frames(&mut record, second * 1000, stalls);
            assert_eq!(lines.len(), 4);
            let first = format!("long xrEndFrame: 10.000 ms at 00:00:0{second}.058");
            assert_eq!(lines[0], first);
        }

        // All are slow: that is usual after one second.
        for (second, lines) in [(3, 20), (4, 0)] {
            record.take();
            let all = frames(&mut record, second * 1000, |_| us(10_000));
            assert_eq!(all.len(), lines);
        }

        record.take();
        frames(&mut record, 5000, |_| us(100));
        record.take();
        assert_eq!(record.call(FRAME, us(999), at(6000)), None);
        assert!(record.call(FRAME, us(1000), at(6001)).is_some());
    }

    #[test]
    fn a_call_that_hangs_for_seconds() {
        let mut record = Record::default();
        frames(&mut record, 0, |_| us(250));
        record.take();
        record.take();
        let hung = record.call(FRAME, us(2_000_000), at(1000)).unwrap();
        assert!(hung.starts_with("long xrEndFrame: 2000.000 ms at "));
        assert_eq!(record.call(FRAME, us(250), at(3000)), None);
        assert!(record.call(FRAME, us(10_000), at(3001)).is_some());
    }

    #[test]
    fn a_closure_names_its_export() {
        fn ovr_test() -> [&'static str; 2] {
            let outer = || type_name_of_val(&|| 0);
            [type_name_of_val(&outer), outer()]
        }
        assert_eq!(ovr_test().map(export), ["ovr_test"; 2]);

        // Off, a call only runs.
        let run = || outside("x", |_| 0, || 7);
        assert_eq!(game_call(type_name_of_val(&run), |_| None, run), 7);
        assert!(record().second.calls.is_empty());
    }
}
