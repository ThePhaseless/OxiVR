//! Checks `docs/lista-zachowan.md`: every kind of behaviour names tests that exist.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The mark of a behaviour that only a person with a headset can judge.
const PERSON: &str = "człowiek";

/// All names that the list may use, as they stand there.
#[derive(Default)]
struct Names {
    /// `module::test`; the module is the file or a `mod` in it.
    tests: BTreeSet<String>,
    /// `suite/group` of the test game
    groups: BTreeSet<String>,
}

impl Names {
    fn read(crates: &Path) -> Self {
        let mut names = Self::default();
        let mut folders = vec![crates.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let text = fs::read_to_string(&path).unwrap();
                    let file = path.file_stem().unwrap().to_str().unwrap();
                    names.add_tests(file, &text);
                    if path.starts_with(crates.join("oxivr-testgame").join("src")) {
                        names.add_groups(file, &text);
                    }
                }
            }
        }
        names
    }

    fn add_tests(&mut self, file: &str, text: &str) {
        let mut module = file;
        let mut is_test = false;
        for line in text.lines() {
            // Only modules at the left edge; the inner ones are all called `tests`.
            if let Some(name) = line.strip_prefix("mod ")
                && let Some(name) = name.strip_suffix(" {")
                && name != "tests"
            {
                module = name;
            }
            let line = line.trim_start();
            if line.starts_with("#[test]") {
                is_test = true;
            } else if let Some(rest) = line.strip_prefix("fn ")
                && std::mem::take(&mut is_test)
            {
                let name = rest.split('(').next().unwrap();
                self.tests.insert(format!("{module}::{name}"));
            }
        }
    }

    /// The lists of groups are the only ones of the type `(&str, Check)`, and each entry starts with
    /// `("name", `.
    fn add_groups(&mut self, file: &str, text: &str) {
        let suite = if file == "picture" { "picture" } else { "core" };
        for list in text.split("(&str, Check)").skip(1) {
            let list = list.split("];").next().unwrap();
            for entry in list.split("(\"").skip(1) {
                let name = entry.split('"').next().unwrap();
                self.groups.insert(format!("{suite}/{name}"));
            }
        }
    }

    fn has(&self, name: &str) -> bool {
        self.tests.contains(name) || self.groups.contains(name)
    }
}

/// The two cells of every row, without the heads of the tables.
fn rows(list: &str) -> Vec<(&str, &str)> {
    list.lines()
        .filter_map(|line| {
            line.strip_prefix("| ")?
                .strip_suffix(" |")?
                .split_once(" | ")
        })
        .filter(|&row| row != ("Zachowanie", "Testy"))
        .collect()
}

/// What is wrong in the list.
fn faults(list: &str, names: &Names) -> Vec<String> {
    let mut faults = Vec::new();
    for (behaviour, tests) in rows(list) {
        for test in tests.split(", ") {
            let name = test
                .strip_prefix('`')
                .and_then(|name| name.strip_suffix('`'));
            if test != PERSON && !name.is_some_and(|name| names.has(name)) {
                faults.push(format!("{behaviour}: no test {test:?}"));
            }
        }
    }
    // A row in another form would not be checked at all.
    for line in list.lines().filter(|line| line.starts_with('|')) {
        if line != "|---|---|" && line.matches(" | ").count() != 1 {
            faults.push(format!("not two cells: {line}"));
        }
    }
    faults
}

#[test]
fn every_behaviour_names_its_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("docs/lista-zachowan.md");
    let list = fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    assert!(!rows(&list).is_empty(), "the list has no rows");
    let faults = faults(&list, &Names::read(&root.join("crates")));
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn faults_are_found() {
    let mut names = Names::default();
    let source =
        "mod xr {\n    #[test]\n    #[ignore = \"x\"]\n    fn room() {\n    fn helper() {\n";
    names.add_tests("main", source);
    let groups = "const GROUPS: [(&str, Check); 2] = [(\"time\", time), (\"vulkan: NULL\", nulls)];\n\
                  let other = [(\"no group\", 1)];";
    names.add_groups("checks", groups);

    let check = |tests: &str| {
        let list = format!("| Zachowanie | Testy |\n|---|---|\n| obraz | {tests} |\n");
        faults(&list, &names)
    };
    let good = "`xr::room`, `core/time`, `core/vulkan: NULL`, człowiek";
    assert_eq!(check(good), Vec::<String>::new());
    for bad in [
        "",
        "`xr::gone`",
        "`graphics::room`",
        "`xr::helper`",
        "xr::room",
        "`core/no group`",
        "`picture/time`",
        "`core/time`, nikt",
        "`core/time` | człowiek",
    ] {
        assert!(!check(bad).is_empty(), "{bad:?} passed");
    }
}
