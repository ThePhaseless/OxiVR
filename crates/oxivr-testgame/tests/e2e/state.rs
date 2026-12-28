//! Compares files and the registry before and after something.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

/// Where Windows itself notes programs that ran.
const NOTES_OF_WINDOWS: [&str; 6] = [
    // The names of programs whose windows it has shown
    r"\MuiCache",
    // Programs that it has looked at for known problems
    r"\AppCompatFlags",
    // How often each program was used from the taskbar
    r"\Explorer\FeatureUsage",
    // When each program with a window was opened last, for the search
    r"\Search\JumplistData",
    // Links in the Start menu that it marks as new
    r"\UFH\SHC",
    // Programs that have used much memory
    r"\RADAR\HeapLeakDetection",
];

/// What was in folders and in the registry: the place of each entry and what it held. A value of the
/// registry is `<key> : <name>`.
#[derive(Clone, Default)]
pub struct State(BTreeMap<String, String>);

impl State {
    /// Everything in these folders and registry keys. Those that do not exist count as empty.
    pub fn of(folders: &[&Path], keys: &[&str]) -> Self {
        let mut state = Self::default();
        for folder in folders {
            state.add_file(folder);
        }
        for key in keys {
            state.add_key(key, &[]);
        }
        state
    }

    /// Everything in the registry that has our name, without what Windows notes itself.
    pub fn of_oxivr() -> Self {
        let mut state = Self::default();
        for key in [r"HKCU\Software", r"HKLM\SOFTWARE"] {
            state.add_key(key, &["/f", "oxivr"]);
        }
        let is_note = |entry: &str| NOTES_OF_WINDOWS.iter().any(|place| entry.contains(place));
        state.0.retain(|entry, _| !is_note(entry));
        state
    }

    /// Without the entries whose place has this text. There must be some.
    #[track_caller]
    pub fn without(mut self, text: &str) -> Self {
        let before = self.0.len();
        self.0.retain(|place, _| !place.contains(text));
        assert!(self.0.len() < before, "nothing with {text}");
        self
    }

    /// With places as seen from this folder, to compare it with another one.
    pub fn relative_to(self, folder: &Path) -> Self {
        let folder = folder.display().to_string();
        let relative = |place: String| place.strip_prefix(&folder).unwrap_or(&place).to_owned();
        let places = self.0.into_iter();
        Self(
            places
                .map(|(place, content)| (relative(place), content))
                .collect(),
        )
    }

    fn add_file(&mut self, path: &Path) {
        let failed = |e| -> ! { panic!("{}: {e}", path.display()) };
        let kind = match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            found => found.unwrap_or_else(|e| failed(e)).file_type(),
        };
        let content = if kind.is_symlink() {
            "a link".to_owned()
        } else if kind.is_dir() {
            for entry in fs::read_dir(path).unwrap_or_else(|e| failed(e)) {
                self.add_file(&entry.unwrap_or_else(|e| failed(e)).path());
            }
            "a folder".to_owned()
        } else {
            let content = fs::read(path).unwrap_or_else(|e| failed(e));
            let mut hasher = DefaultHasher::new();
            content.hash(&mut hasher);
            format!("{} bytes, hash {:x}", content.len(), hasher.finish())
        };
        self.0.insert(path.display().to_string(), content);
    }

    /// Reads the key with everything below it, or searches it.
    fn add_key(&mut self, key: &str, search: &[&str]) {
        let mut command = Command::new("reg");
        command.args(["query", key, "/s"]).args(search);
        let done = command.arg("/reg:64").output().unwrap();
        let text = String::from_utf8_lossy(&done.stdout);
        let text = text.trim_end();
        self.0.extend(match search {
            [] => entries(text),
            // The last line of a search is how much it has found.
            _ => entries(
                text.rsplit_once('\n')
                    .map_or("", |(found, _)| found.trim_end()),
            ),
        });
        // Also for a key that does not exist, so that it differs from one that does.
        let error = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        if !error.is_empty() {
            self.0.insert(format!("{key}, not read"), error);
        }
    }
}

/// What `reg query` has printed: the lines of the keys, and those of their values behind 4 blanks.
fn entries(text: &str) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let (mut key, mut last) = ("", String::new());
    for line in text.lines() {
        if line.starts_with("HKEY_") {
            key = line;
            last = key.to_owned();
            entries.insert(last.clone(), "a key".to_owned());
        } else if let Some(value) = line.strip_prefix("    ") {
            let (name, content) = value.split_once("    ").unwrap_or((value, ""));
            last = format!("{key} : {name}");
            entries.insert(last.clone(), content.to_owned());
        } else if !line.is_empty()
            && let Some(content) = entries.get_mut(&last)
        {
            // A text with more than one line.
            content.push('\n');
            content.push_str(line);
        }
    }
    entries
}

fn differences(before: &State, after: &State) -> Vec<String> {
    let mut differences = Vec::new();
    for (place, old) in &before.0 {
        match after.0.get(place) {
            None => differences.push(format!("gone: {place}: {old}")),
            Some(new) if new != old => {
                differences.push(format!("different: {place}: {old}, now {new}"));
            }
            Some(_) => {}
        }
    }
    let new = after.0.iter();
    let new = new.filter(|(place, _)| !before.0.contains_key(*place));
    differences.extend(new.map(|(place, content)| format!("new: {place}: {content}")));
    differences
}

#[track_caller]
pub fn assert_same(before: &State, after: &State) {
    let differences = differences(before, after);
    assert!(differences.is_empty(), "{differences:#?}");
}

#[test]
fn registry_text_is_read() {
    let text = "\r\nHKEY_CURRENT_USER\\Software\\A\r\n    (Default)    REG_SZ    C:\\a b\r\n\
                \x20   Two words    REG_SZ    one\r\ntwo\r\n    Empty    REG_SZ    \r\n\r\n\
                HKEY_CURRENT_USER\\Software\\A\\B\r\n";
    let expected = [
        (r"HKEY_CURRENT_USER\Software\A", "a key"),
        (
            r"HKEY_CURRENT_USER\Software\A : (Default)",
            r"REG_SZ    C:\a b",
        ),
        (r"HKEY_CURRENT_USER\Software\A : Empty", "REG_SZ    "),
        (
            r"HKEY_CURRENT_USER\Software\A : Two words",
            "REG_SZ    one\ntwo",
        ),
        (r"HKEY_CURRENT_USER\Software\A\B", "a key"),
    ];
    let expected = expected.map(|(place, content)| (place.to_owned(), content.to_owned()));
    assert_eq!(entries(text), BTreeMap::from(expected));
}

#[test]
fn every_difference_is_named() {
    let folder = std::env::temp_dir().join(format!("oxivr-state-{}", std::process::id()));
    fs::create_dir_all(folder.join("inner")).unwrap();
    let write = |name: &str, content: &str| fs::write(folder.join(name), content).unwrap();
    write("same", "1");
    write("changed", "1");
    write("inner/gone", "1");
    let before = State::of(&[&folder, &folder.join("none")], &[]);
    assert_same(&before, &before);
    write("changed", "2");
    write("new", "1");
    fs::remove_dir_all(folder.join("inner")).unwrap();
    let after = State::of(&[&folder], &[]);
    fs::remove_dir_all(&folder).unwrap();

    let mut found = differences(&before, &after).into_iter();
    for (kind, name) in [
        ("different: ", "changed: "),
        ("gone: ", "inner: "),
        ("gone: ", "gone: "),
        ("new: ", "new: "),
    ] {
        let line = found.next().unwrap();
        assert!(line.starts_with(kind) && line.contains(name), "{line}");
    }
    assert_eq!(found.next(), None);
    let relative = before.clone().relative_to(&folder);
    let same = format!("{}same", std::path::MAIN_SEPARATOR);
    assert!(relative.0.contains_key("") && relative.0.contains_key(&same));
    let left = differences(&before.without("inner"), &after);
    assert_eq!(left.len(), 2, "{left:?}");
}
