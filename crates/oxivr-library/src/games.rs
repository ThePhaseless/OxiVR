//! Finds the player's games. The list is always built from what is on the disks right now.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::files::{Known, Player};
use crate::manifest::{self, Fault, Manifest};

/// One library folder of Meta's app.
pub struct Library {
    pub id: String,
    /// `None`: its volume is away.
    pub root: Option<PathBuf>,
}

/// What an exe says about itself.
#[derive(Clone, Default)]
pub struct Program {
    pub product: Option<String>,
    pub is_32_bit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Ready,
    /// The disk with its library is not connected.
    Away,
    /// Its manifest cannot be read right now.
    Updating,
    FileMissing,
    Not64Bit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    /// The same text is SteamVR's app key and the argument of `--game`.
    pub key: String,
    /// The player's name, or else the found one.
    pub name: String,
    pub found_name: String,
    pub state: State,
    /// Empty while the game is `Away` or `Updating`, like `folder`.
    pub exe: PathBuf,
    /// The raw rest of the command line.
    pub arguments: String,
    /// `Software\<canonicalName>`, or the folder of an added exe.
    pub folder: PathBuf,
    /// `None`: added by the player.
    pub library: Option<String>,
    pub wide_cover: Option<PathBuf>,
    pub square_cover: Option<PathBuf>,
}

pub struct Scan {
    pub games: Vec<Game>,
    /// One line for the log per file or folder that could not be used.
    pub problems: Vec<String>,
}

/// Remembers what it has read, so that the next scan opens only files that changed.
pub struct Scanner {
    describe: fn(&Path) -> Program,
    /// The error is the reason why we do not accept the manifest.
    manifests: Cache<Result<Option<Manifest>, String>>,
    programs: Cache<Program>,
}

impl Scanner {
    pub fn new(describe: fn(&Path) -> Program) -> Self {
        Self {
            describe,
            manifests: Cache(HashMap::new()),
            programs: Cache(HashMap::new()),
        }
    }

    /// `assets` is the folder with the covers. `known` are the games of an earlier scan, for those
    /// whose disk or manifest cannot be read now.
    pub fn scan(
        &mut self,
        libraries: &[Library],
        assets: Option<&Path>,
        known: &[Known],
        player: &Player,
    ) -> Scan {
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for library in libraries {
            let listed = library.root.as_deref().and_then(|root| {
                let folder = root.join("Manifests");
                match names(&folder) {
                    Ok(names) => Some((root, names)),
                    Err(e) => {
                        problems.push(format!("cannot list {}: {e}", folder.display()));
                        None
                    }
                }
            });
            let Some((root, names)) = listed else {
                let here = |game: &&Known| game.library.as_ref() == Some(&library.id);
                let games = known.iter().filter(here);
                found.extend(games.map(|game| remembered(game, library, State::Away)));
                continue;
            };
            for name in names {
                // Meta's app removes the folder; the manifest may stay.
                if root.join("Software").join(&name).is_dir() {
                    let game = self.library_game(root, &name, library, known, &mut problems);
                    found.extend(game);
                }
            }
        }
        for added in &player.added {
            let exe = PathBuf::from(&added.path);
            let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
            found.push(Game {
                key: added.key.clone(),
                name: String::new(),
                found_name: title(&stem),
                state: State::Ready,
                arguments: String::new(),
                folder: exe.parent().unwrap_or(&exe).to_owned(),
                exe,
                library: None,
                wide_cover: None,
                square_cover: None,
            });
        }

        let mut games: Vec<Game> = Vec::new();
        for mut game in found {
            if game.state == State::Ready {
                let known = known.iter().find(|known| known.key == game.key);
                self.look_at_exe(&mut game, known);
            }
            if let (Some(folder), Some(_)) = (assets, &game.library)
                && let Some(name) = game.folder.file_name()
            {
                let mut assets = name.to_owned();
                assets.push("_assets");
                let cover = |file| Some(folder.join(&assets).join(file)).filter(|f| f.is_file());
                game.wide_cover = cover("cover_landscape_image_large.png")
                    .or_else(|| cover("cover_landscape_image.jpg"));
                game.square_cover = cover("cover_square_image.jpg");
            }
            let own_name = player.names.get(&game.key);
            game.name = own_name.unwrap_or(&game.found_name).clone();

            // A game that moves to another volume is in two libraries for a while.
            match games.iter_mut().find(|other| other.key == game.key) {
                None => games.push(game),
                Some(other) if other.state != State::Ready && game.state == State::Ready => {
                    *other = game;
                }
                Some(_) => {}
            }
        }
        games.sort_by_cached_key(|game| (game.name.to_lowercase(), game.key.clone()));
        Scan { games, problems }
    }

    /// The game of one manifest, before anybody has looked at its exe.
    fn library_game(
        &mut self,
        root: &Path,
        name: &str,
        library: &Library,
        known: &[Known],
        problems: &mut Vec<String>,
    ) -> Option<Game> {
        let full = root.join("Manifests").join(format!("{name}.json"));
        let mini = root.join("Manifests").join(format!("{name}.json.mini"));
        let (last, error) = self
            .manifests
            .get(&[&full, &mini], || read_manifest(name, &full, &mini));
        let manifest = match (last, &error) {
            (Some(Ok(Some(manifest))), _) => Some(manifest),
            (Some(Err(reason)), None) => {
                problems.push(format!("{} is not used: {reason}", full.display()));
                return None;
            }
            (_, None) => return None,
            (_, Some(_)) => None,
        };
        if let Some(error) = error {
            problems.push(format!("cannot read {}: {error}", full.display()));
        }
        let Some(manifest) = manifest else {
            let key = library_key(name);
            let known = known.iter().find(|known| known.key == key)?;
            return Some(remembered(known, library, State::Updating));
        };
        let folder = root.join("Software").join(&manifest.name);
        let mut exe = folder.clone();
        exe.extend(&manifest.launch);
        Some(Game {
            key: library_key(&manifest.name),
            name: String::new(),
            found_name: title(&manifest.name),
            state: State::Ready,
            exe,
            arguments: manifest.parameters,
            folder,
            library: Some(library.id.clone()),
            wide_cover: None,
            square_cover: None,
        })
    }

    /// Sets the state, and a better name than the one from the file name.
    fn look_at_exe(&mut self, game: &mut Game, known: Option<&Known>) {
        if !game.exe.is_file() {
            game.state = State::FileMissing;
            // The name came from the exe, so without it only we still know it.
            if let Some(known) = known {
                game.found_name.clone_from(&known.name);
            }
            return;
        }
        let describe = self.describe;
        let (program, _) = self.programs.get(&[&game.exe], || Ok(describe(&game.exe)));
        let program = program.unwrap_or_default();
        if program.is_32_bit {
            game.state = State::Not64Bit;
        }
        let product = program.product.as_deref().and_then(not_blank);
        let product = product.filter(|name| !ENGINE_NAMES.contains(&&**name));
        if let Some(name) = unity_name(&game.exe).or(product) {
            game.found_name = name;
        }
    }
}

/// What Unreal Engine writes as the product name when the developers of a game leave it empty.
const ENGINE_NAMES: [&str; 2] = ["Unreal Engine", "BootstrapPackagedGame"];

/// Values made from files, each with the size and time that the files had before they were read.
struct Cache<T>(HashMap<PathBuf, (Stamps, T)>);

type Stamps = Vec<Option<(u64, SystemTime)>>;

impl<T: Clone> Cache<T> {
    /// Loads the value when one of the files has changed. After an error it returns the last good
    /// value too, and the next call tries again.
    fn get(
        &mut self,
        files: &[&Path],
        load: impl FnOnce() -> Result<T, String>,
    ) -> (Option<T>, Option<String>) {
        let stamp = |file: &&Path| {
            let data = fs::metadata(file).ok()?;
            Some((data.len(), data.modified().ok()?))
        };
        let stamps: Stamps = files.iter().map(stamp).collect();
        let last = self.0.get(files[0]);
        if let Some((old, value)) = last
            && *old == stamps
        {
            return (Some(value.clone()), None);
        }
        match load() {
            Ok(value) => {
                let entry = (stamps, value.clone());
                self.0.insert(files[0].to_owned(), entry);
                (Some(value), None)
            }
            Err(error) => (last.map(|(_, value)| value.clone()), Some(error)),
        }
    }
}

/// The names of all manifests in the folder, without those of the covers.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        // A name that is not Unicode cannot be equal to a `canonicalName`.
        let Ok(file) = entry?.file_name().into_string() else {
            continue;
        };
        if let Some((name, extension)) = file.rsplit_once('.')
            && extension.eq_ignore_ascii_case("json")
            && !name.to_lowercase().ends_with("_assets")
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// The mini file has all fields that we need and no list of files, so it is read first.
fn read_manifest(
    name: &str,
    full: &Path,
    mini: &Path,
) -> Result<Result<Option<Manifest>, String>, String> {
    let read = |file| {
        let bytes = fs::read(file).map_err(|e| Fault::Unreadable(e.to_string()))?;
        manifest::parse(name, &bytes)
    };
    let result = match read(mini) {
        Err(Fault::Unreadable(_)) => read(full),
        result => result,
    };
    match result {
        Ok(manifest) => Ok(Ok(manifest)),
        Err(Fault::Refused(reason)) => Ok(Err(reason)),
        Err(Fault::Unreadable(error)) => Err(error),
    }
}

fn remembered(known: &Known, library: &Library, state: State) -> Game {
    Game {
        key: known.key.clone(),
        name: String::new(),
        found_name: known.name.clone(),
        state,
        exe: PathBuf::new(),
        arguments: String::new(),
        folder: PathBuf::new(),
        library: Some(library.id.clone()),
        wide_cover: known.wide_cover.clone(),
        square_cover: known.square_cover.clone(),
    }
}

/// Unity writes the company and the product name into the data folder beside the exe.
fn unity_name(exe: &Path) -> Option<String> {
    let mut data = exe.file_stem()?.to_owned();
    data.push("_Data");
    let info = fs::read(exe.with_file_name(data).join("app.info")).ok()?;
    not_blank(String::from_utf8_lossy(&info).lines().nth(1)?)
}

fn not_blank(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// `some-game` becomes `Some Game`.
fn title(name: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(letters).collect::<String>()
    };
    let words: Vec<String> = name
        .split(['-', ' '])
        .filter(|part| !part.is_empty())
        .map(word)
        .collect();
    words.join(" ")
}

pub fn library_key(canonical_name: &str) -> String {
    let name = canonical_name.to_lowercase();
    let is_simple = |c| matches!(c, 'a'..='z' | '0'..='9' | '.' | '-' | '_');
    let key = format!("oxivr.game.{name}");
    // SteamVR's limit for a key is 128 characters.
    if name.chars().all(is_simple) && key.len() <= 128 {
        key
    } else {
        format!("oxivr.game.x{:016x}", hash(&name))
    }
}

pub fn added_key(path: &str) -> String {
    format!("oxivr.added.{:016x}", hash(&path.to_lowercase()))
}

/// FNV-1a. The keys are stored, and the hasher of `std` may change between versions.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Splits `\\?\Volume{...}\folder` into the volume's name, in the form that Windows' functions
/// want, and the rest. `None` when the path has another form.
pub fn volume_and_rest(path: &str) -> Option<(String, &str)> {
    let path = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\??\"))?;
    let (volume, rest) = path.split_once('}')?;
    let is_volume = volume.get(..7)?.eq_ignore_ascii_case("Volume{");
    let rest = rest.strip_prefix('\\').or(rest.is_empty().then_some(""))?;
    is_volume.then(|| (format!(r"\\?\{volume}}}\"), rest))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::Added;
    use crate::temp::Temp;

    fn describe(exe: &Path) -> Program {
        let content = fs::read_to_string(exe).unwrap();
        Program {
            product: content.strip_prefix("product:").map(str::to_owned),
            is_32_bit: content == "32",
        }
    }

    /// Makes the manifest, and the exe with this content.
    fn install(disk: &Temp, library: &str, name: &str, launch: &str, content: &str) {
        let manifest = json!({ "packageType": "APP", "canonicalName": name, "launchFile": launch });
        let path = format!("{library}/Manifests/{name}.json");
        disk.write(&path, manifest.to_string());
        disk.write(&format!("{library}/Software/{name}/{launch}"), content);
    }

    fn library(disk: &Temp, id: &str) -> Library {
        Library {
            id: id.to_owned(),
            root: Some(disk.join(id)),
        }
    }

    fn away(id: &str) -> Library {
        Library {
            id: id.to_owned(),
            root: None,
        }
    }

    fn known(games: &[Game]) -> Vec<Known> {
        games.iter().map(Known::from).collect()
    }

    fn only(scan: Scan) -> Game {
        assert_eq!(scan.games.len(), 1, "{:?}", scan.games);
        scan.games.into_iter().next().unwrap()
    }

    #[test]
    fn a_library() {
        let disk = Temp::new("library");
        install(&disk, "A ż 测试", "zulu-game", "bin/zulu.exe", "product:  ");
        install(&disk, "A ż 测试", "игра", "a.exe", "product: Alpha ");
        install(&disk, "A ż 测试", "unity", "u.exe", "product:not this");
        disk.write(
            "A ż 测试/Software/unity/u_Data/app.info",
            "Company\r\nMy Unity\r\n",
        );
        install(&disk, "A ż 测试", "old", "old.exe", "32");
        let extra = [
            (
                "dlc",
                json!({ "packageType": "DLC", "canonicalName": "dlc", "launchFile": "a.exe" }),
            ),
            (
                "core",
                json!({ "packageType": "APP", "canonicalName": "core", "launchFile": "a.exe", "isCore": true }),
            ),
            (
                "third",
                json!({ "packageType": "APP", "canonicalName": "third", "launchFile": "a.exe", "thirdParty": true }),
            ),
            (
                "zulu-game_assets",
                json!({ "packageType": "APP", "canonicalName": "zulu-game_assets", "launchFile": "a.exe" }),
            ),
        ];
        for (name, manifest) in extra {
            disk.write(
                &format!("A ż 测试/Manifests/{name}.json"),
                manifest.to_string(),
            );
            disk.write(&format!("A ż 测试/Software/{name}/a.exe"), "");
        }
        // A lone mini file is a leftover.
        disk.write("A ż 测试/Manifests/left.json.mini", "{}");
        disk.write("A ż 测试/Software/left/a.exe", "");
        let square = disk.write("assets/zulu-game_assets/cover_square_image.jpg", "");
        let small = disk.write("assets/zulu-game_assets/cover_landscape_image.jpg", "");
        let large = disk.write("assets/unity_assets/cover_landscape_image_large.png", "");
        disk.write("assets/unity_assets/cover_landscape_image.jpg", "");

        let mut scanner = Scanner::new(describe);
        let libraries = [library(&disk, "A ż 测试")];
        let assets = disk.join("assets");
        let mut scan = || scanner.scan(&libraries, Some(&assets), &[], &Player::default());
        let first = scan();
        assert_eq!(first.problems, [""; 0]);
        let names: Vec<_> = first.games.iter().map(|game| &*game.name).collect();
        assert_eq!(names, ["Alpha", "My Unity", "Old", "Zulu Game"]);
        let [alpha, unity, old, zulu] = &first.games[..] else {
            unreachable!()
        };
        assert_eq!(old.state, State::Not64Bit);
        assert_eq!(alpha.state, State::Ready);
        assert_eq!(alpha.key, library_key("игра"));
        assert_eq!(alpha.wide_cover, None);
        assert_eq!(unity.wide_cover, Some(large));
        assert_eq!(zulu.wide_cover, Some(small));
        assert_eq!(zulu.square_cover, Some(square));
        assert_eq!(zulu.library.as_deref(), Some("A ż 测试"));
        assert_eq!(zulu.folder, disk.join("A ż 测试/Software/zulu-game"));
        assert_eq!(zulu.exe, zulu.folder.join("bin").join("zulu.exe"));
        assert_eq!(scan().games, first.games);
    }

    #[test]
    fn name_of_the_engine_is_no_name_of_a_game() {
        let disk = Temp::new("engine");
        for (product, name) in [
            ("Unreal Engine", "Some Game"),
            ("BootstrapPackagedGame", "Some Game"),
            ("Unreal Engine Tales", "Unreal Engine Tales"),
        ] {
            install(
                &disk,
                "A",
                "some-game",
                "a.exe",
                &format!("product:{product}"),
            );
            let mut scanner = Scanner::new(describe);
            let game = only(scanner.scan(&[library(&disk, "A")], None, &[], &Player::default()));
            assert_eq!(game.name, name, "{product}");
        }
    }

    #[test]
    fn mini_file_first() {
        let disk = Temp::new("mini");
        install(&disk, "A", "game", "full.exe", "");
        disk.write("A/Software/game/mini.exe", "");
        let mini = json!({ "packageType": "APP", "canonicalName": "game", "launchFile": "mini.exe",
            "launchParameters": " -a \"b\"" });
        let mini = mini.to_string();
        let mut scanner = Scanner::new(describe);
        let mut scan = || only(scanner.scan(&[library(&disk, "A")], None, &[], &Player::default()));
        assert!(scan().exe.ends_with("full.exe"));
        disk.write("A/Manifests/game.json.mini", &mini);
        let game = scan();
        assert!(game.exe.ends_with("mini.exe"));
        assert_eq!(game.arguments, " -a \"b\"");
        disk.write("A/Manifests/game.json.mini", &mini[..20]);
        assert!(scan().exe.ends_with("full.exe"));
    }

    #[test]
    fn broken_manifest() {
        let disk = Temp::new("broken");
        install(&disk, "A", "game", "old.exe", "product:Name");
        let manifest = disk.join("A/Manifests/game.json");
        let whole = fs::read_to_string(&manifest).unwrap();
        let libraries = [library(&disk, "A")];
        let player = Player::default();
        let mut scanner = Scanner::new(describe);
        let good = scanner.scan(&libraries, None, &[], &player);

        fs::write(&manifest, &whole[..10]).unwrap();
        // This scanner has seen the good file.
        for _ in 0..2 {
            let scan = scanner.scan(&libraries, None, &[], &player);
            assert_eq!(scan.problems.len(), 1);
            assert_eq!(scan.games, good.games);
        }
        // Another one has only the list of an earlier run, or nothing.
        let mut other = Scanner::new(describe);
        let scan = other.scan(&libraries, None, &known(&good.games), &player);
        assert_eq!(scan.problems.len(), 1);
        let game = only(scan);
        assert_eq!((game.state, &*game.name), (State::Updating, "Name"));
        assert!(other.scan(&libraries, None, &[], &player).games.is_empty());

        // An update to another exe.
        fs::write(&manifest, whole.replace("old.exe", "newer.exe")).unwrap();
        let game = only(scanner.scan(&libraries, None, &known(&good.games), &player));
        assert_eq!((game.state, &*game.name), (State::FileMissing, "Name"));
        disk.write("A/Software/game/newer.exe", "product:Newer");
        let game = only(scanner.scan(&libraries, None, &known(&good.games), &player));
        assert_eq!((game.state, &*game.name), (State::Ready, "Newer"));
        assert!(game.exe.ends_with("newer.exe"));
    }

    #[test]
    fn refused_manifest_is_not_an_update() {
        let disk = Temp::new("refused");
        install(&disk, "A", "game", "game.exe", "");
        let libraries = [library(&disk, "A")];
        let player = Player::default();
        let mut scanner = Scanner::new(describe);
        let known = known(&scanner.scan(&libraries, None, &[], &player).games);
        assert_eq!(known.len(), 1);
        for (name, launch) in [("game", r"..\x.exe"), ("other", "game.exe")] {
            let manifest =
                json!({ "packageType": "APP", "canonicalName": name, "launchFile": launch });
            disk.write("A/Manifests/game.json", manifest.to_string());
            for scanner in [&mut scanner, &mut Scanner::new(describe)] {
                // The second pass takes the answer from the cache.
                for _ in 0..2 {
                    let scan = scanner.scan(&libraries, None, &known, &player);
                    assert!(scan.games.is_empty(), "{:?}", scan.games);
                    assert_eq!(scan.problems.len(), 1);
                }
            }
        }
    }

    #[test]
    fn removed_and_moved() {
        let disk = Temp::new("moved");
        install(&disk, "A", "game", "game.exe", "");
        fs::create_dir_all(disk.join("B/Manifests")).unwrap();
        let libraries = [library(&disk, "A"), library(&disk, "B")];
        let player = Player::default();
        let mut scanner = Scanner::new(describe);
        let known = known(&scanner.scan(&libraries, None, &[], &player).games);
        let mut scan = || scanner.scan(&libraries, None, &known, &player);

        // In both libraries: the first one, as long as it can be started.
        install(&disk, "B", "game", "game.exe", "");
        assert_eq!(only(scan()).library.as_deref(), Some("A"));
        fs::remove_file(disk.join("A/Software/game/game.exe")).unwrap();
        let game = only(scan());
        assert_eq!(
            (game.state, game.library.as_deref()),
            (State::Ready, Some("B"))
        );

        // The manifest may outlive the folder.
        fs::remove_dir_all(disk.join("A/Software/game")).unwrap();
        fs::remove_dir_all(disk.join("B/Software/game")).unwrap();
        let empty = scan();
        assert!(empty.games.is_empty() && empty.problems.is_empty());
    }

    #[test]
    fn library_goes_away_and_comes_back() {
        let disk = Temp::new("away");
        install(&disk, "A", "a", "a.exe", "product:Alpha");
        install(&disk, "B", "b", "b.exe", "");
        let cover = disk.write("assets/a_assets/cover_square_image.jpg", "");
        let assets = disk.join("assets");
        let mut player = Player::default();
        let mut scanner = Scanner::new(describe);
        let here = [library(&disk, "A"), library(&disk, "B")];
        let before = scanner.scan(&here, Some(&assets), &[], &player).games;
        let known = known(&before);

        let gone = [away("A"), library(&disk, "B")];
        let scan = scanner.scan(&gone, Some(&assets), &known, &player);
        assert!(scan.problems.is_empty());
        let states: Vec<_> = scan.games.iter().map(|g| (&*g.name, &g.state)).collect();
        assert_eq!(states, [("Alpha", &State::Away), ("B", &State::Ready)]);
        assert_eq!(scan.games[0].square_cover, Some(cover));
        assert_eq!(scan.games[0].exe, PathBuf::new());

        // The volume is there, but the folder is not.
        let missing = [library(&disk, "A")].map(|library| Library {
            root: Some(disk.join("nothing")),
            ..library
        });
        let scan = scanner.scan(&missing, None, &known, &player);
        assert_eq!(scan.problems.len(), 1);
        assert_eq!(only(scan).state, State::Away);

        assert_eq!(
            scanner.scan(&here, Some(&assets), &known, &player).games,
            before
        );
        // A library that Meta's app has forgotten.
        assert_eq!(
            scanner.scan(&here[1..], None, &known, &player).games.len(),
            1
        );

        player.names.insert(library_key("a"), "Zebra".to_owned());
        for libraries in [&here, &gone] {
            let games = scanner.scan(libraries, None, &known, &player).games;
            assert_eq!((&*games[1].name, &*games[1].found_name), ("Zebra", "Alpha"));
        }
    }

    #[test]
    fn added_games() {
        let disk = Temp::new("added");
        let exe = disk.write("own ż/my-tool.exe", "product:Tool");
        let path = exe.to_str().unwrap().to_owned();
        let key = added_key(&path);
        let mut player = Player::default();
        player.added.push(Added {
            key: key.clone(),
            path,
        });
        let mut scanner = Scanner::new(describe);
        let scan = scanner.scan(&[], Some(&disk), &[], &player);
        let known = known(&scan.games);
        let game = only(scan);
        assert_eq!((&*game.name, &game.state), ("Tool", &State::Ready));
        assert_eq!((&game.key, &game.library), (&key, &None));
        assert_eq!((&game.exe, &*game.folder), (&exe, exe.parent().unwrap()));

        fs::remove_file(&exe).unwrap();
        for (known, name) in [(&known[..], "Tool"), (&[], "My Tool")] {
            let game = only(scanner.scan(&[], None, known, &player));
            assert_eq!((&*game.name, game.state), (name, State::FileMissing));
        }
    }

    #[test]
    fn keys() {
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(library_key("Some-Game_1.2"), "oxivr.game.some-game_1.2");
        let longest = "a".repeat(117);
        assert_eq!(library_key(&longest).len(), 128);
        assert!(library_key(&longest).ends_with(&longest));
        for name in [
            "a b",
            "żółw",
            "игра",
            "测试",
            "a/b",
            &"a".repeat(118),
            &"a".repeat(200),
        ] {
            let key = library_key(name);
            assert_eq!(key.len(), "oxivr.game.x".len() + 16, "{name}");
            assert_eq!(key, library_key(&name.to_uppercase()));
        }
        assert_ne!(library_key("a b"), library_key("a c"));
        assert_eq!(added_key(r"C:\Ż\A.exe"), added_key(r"c:\ż\a.EXE"));
        assert_ne!(added_key(r"C:\a.exe"), added_key(r"D:\a.exe"));
    }

    #[test]
    fn volumes() {
        let volume = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\";
        let bare = volume.trim_end_matches('\\');
        for (path, rest) in [
            (format!(r"{volume}Gry ż\Oculus"), r"Gry ż\Oculus"),
            (format!("{volume}x").replace(r"\\?\", r"\??\"), "x"),
            (volume.to_owned(), ""),
            (bare.to_owned(), ""),
        ] {
            assert_eq!(
                volume_and_rest(&path),
                Some((volume.to_owned(), rest)),
                "{path}"
            );
        }
        for path in [
            "",
            r"C:\Oculus",
            r"\\?\C:\{a}\b",
            r"\\?\Volume{a",
            r"\\?\żżżżżż}\a",
        ] {
            assert_eq!(volume_and_rest(path), None, "{path}");
        }
        assert_eq!(volume_and_rest(&format!("{bare}x")), None);
    }
}
