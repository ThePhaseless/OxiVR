//! The list of games, their start, the window and SteamVR's library.
//!
//! Meta's libraries are found only through the registry of the user, so these tests write there.

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, GetVolumeNameForVolumeMountPointW};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::UI::Controls::LVM_GETEDITCONTROL;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F2, VK_RETURN, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::IDYES;
use windows::core::{HSTRING, Owned};

use crate::run::{Decoy, folder, library_folder, oculus, read, target};
use crate::screen::{Picture, Reader, Window, has_oxivr, image_path, wait};

const LIBRARIES: &str = r"HKCU\Software\Oculus VR, LLC\Oculus\Libraries";
const APP_KEY: &str = "STEAMVR_APPKEY";
/// The first words of the file that lists the calls of the stand-in for SteamVR.
const INIT: &str = "VR_InitInternal2";
const ADD: &str = "AddApplicationManifest";
const CANCEL: &str = "CancelApplicationLaunch";

/// Copies the file and makes the folders above the copy.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(from, to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
}

fn write(file: &Path, content: impl AsRef<[u8]>) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn delete(folder: &Path) {
    if folder.exists() {
        fs::remove_dir_all(folder).unwrap();
    }
}

fn is_below(file: &Path, folder: &Path) -> bool {
    let file = fs::canonicalize(file).unwrap();
    file.starts_with(fs::canonicalize(folder).unwrap())
}

fn same_file(a: &Path, b: &Path) -> bool {
    fs::canonicalize(a).unwrap() == fs::canonicalize(b).unwrap()
}

/// The path in the form in which Meta's app writes it into the registry.
fn volume_path(folder: &Path) -> String {
    // `D:\` and the rest.
    let (drive, rest) = folder.to_str().unwrap().split_at(3);
    let mut volume = [0; 64];
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(drive), &mut volume) }
        .unwrap_or_else(|e| panic!("{drive}: {e}"));
    let end = volume.iter().position(|&c| c == 0).unwrap();
    String::from_utf16(&volume[..end]).unwrap() + rest
}

#[track_caller]
fn exit_code(program: &mut Child) -> i32 {
    let status = wait("the end of a program", || program.try_wait().unwrap());
    status.code().unwrap()
}

/// A made-up computer of a player: SteamVR, Meta's libraries and our data folder.
struct Sandbox {
    /// `LOCALAPPDATA`. CI uploads it, so it holds only small files.
    data: PathBuf,
    /// Everything else
    big: PathBuf,
    /// More variables for the programs
    environment: RefCell<Vec<(&'static str, String)>>,
    /// Every program of the test. It ends them all, also after a failure.
    job: Owned<HANDLE>,
}

impl Sandbox {
    fn new(test: &str) -> Self {
        assert_eq!(
            std::env::var("GITHUB_ACTIONS").as_deref(),
            Ok("true"),
            "this test changes the registry of the user, so it runs only on a GitHub Actions runner"
        );
        // SAFETY: the new handle belongs only to us.
        let job = unsafe { Owned::new(CreateJobObjectW(None, None).unwrap()) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                *job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        }
        .unwrap();
        let sandbox = Self {
            data: folder(test),
            big: library_folder(test),
            environment: RefCell::default(),
            job,
        };
        let stand_in = target().join("oxivr_testopenvr.dll");
        let bin = sandbox.steamvr().join("bin");
        copy(&stand_in, &bin.join(r"win64\openvr_api.dll"));
        write(&bin.join("vrclient_x64.dll"), "");
        sandbox.install_steamvr();
        sandbox
    }

    fn steamvr(&self) -> PathBuf {
        self.big.join("SteamVR")
    }

    /// Writes the file that says where SteamVR is.
    fn install_steamvr(&self) {
        let paths = json!({ "runtime": [self.steamvr()] });
        write(&self.steamvr_paths(), paths.to_string());
    }

    fn steamvr_paths(&self) -> PathBuf {
        self.data.join(r"openvr\openvrpaths.vrpath")
    }

    /// Starts a program with the name of SteamVR's server.
    // The job of the sandbox ends it.
    #[allow(clippy::zombie_processes)]
    fn start_steamvr(&self) {
        let server = self.steamvr().join(r"bin\win64\vrserver.exe");
        copy(&target().join("oxivr-testgame.exe"), &server);
        self.start(self.command(&server).arg("--plain"));
    }

    fn set(&self, name: &'static str, value: &str) {
        self.environment.borrow_mut().push((name, value.to_owned()));
    }

    /// How the stand-in for SteamVR behaves, see `crates/oxivr-testopenvr`.
    fn set_mode(&self, mode: &str) {
        self.set("OXIVR_TEST_OPENVR_MODE", mode);
    }

    /// Makes an empty library and enters it into the registry.
    fn library(&self, id: &str, root: &Path) -> PathBuf {
        for folder in ["Manifests", "Software"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let key = format!(r"{LIBRARIES}\{id}");
        let path = volume_path(root);
        let added = Command::new("reg")
            .args([
                "add", &key, "/v", "Path", "/t", "REG_SZ", "/d", &path, "/f", "/reg:64",
            ])
            .output()
            .unwrap();
        assert!(added.status.success(), "{added:?}");
        root.to_owned()
    }

    /// Puts a copy of the test game into the library. Returns its exe.
    fn install(&self, library: &Path, name: &str, launch: &str, parameters: &str) -> PathBuf {
        let exe = library.join("Software").join(name).join(launch);
        copy(&target().join("oxivr-testgame.exe"), &exe);
        write_manifest(
            library,
            json!({
                "canonicalName": name, "launchFile": launch, "launchParameters": parameters,
                "packageType": "APP", "isCore": false, "thirdParty": false,
            }),
        );
        exe
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        for name in [APP_KEY, "OXIVR_TEST_OPENVR_MODE", "XR_RUNTIME_JSON"] {
            command.env_remove(name);
        }
        command
            .env("LOCALAPPDATA", &self.data)
            .env("OXIVR_TEST_OPENVR", self.data.join("openvr.txt"))
            .envs(self.environment.borrow().iter().cloned());
        command
    }

    fn start(&self, command: &mut Command) -> Child {
        let output = self.data.join("output.txt");
        let output = File::options().create(true).append(true).open(output);
        let output = output.unwrap();
        command.stdin(Stdio::null());
        command.stdout(output.try_clone().unwrap()).stderr(output);
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
        // Right after its start the program has not yet had the time to start another one.
        unsafe { AssignProcessToJobObject(*self.job, HANDLE(child.as_raw_handle())) }.unwrap();
        child
    }

    /// Starts a game like SteamVR and the window do.
    fn start_game(&self, key: &str) -> Child {
        self.start_game_with(target(), key)
    }

    fn start_game_with(&self, programs: &Path, key: &str) -> Child {
        let launcher = programs.join("oxivr-launch.exe");
        self.start(self.command(&launcher).args(["--game", key]))
    }

    /// Runs `--sync` and returns its exit code.
    fn sync(&self) -> i32 {
        let app = target().join("oxivr-app.exe");
        exit_code(&mut self.start(self.command(&app).arg("--sync")))
    }

    /// The running programs of the test with this file name.
    fn programs(&self, name: &str) -> Vec<u32> {
        let named = |&id: &u32| {
            image_path(id).is_some_and(|exe| exe.file_name().unwrap().eq_ignore_ascii_case(name))
        };
        self.processes().into_iter().filter(named).collect()
    }

    fn processes(&self) -> Vec<u32> {
        /// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for more than one id.
        #[repr(C)]
        struct List {
            assigned: u32,
            listed: u32,
            ids: [usize; 256],
        }
        let mut list = List {
            assigned: 0,
            listed: 0,
            ids: [0; 256],
        };
        let result = unsafe {
            QueryInformationJobObject(
                Some(*self.job),
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of::<List>() as u32,
                None,
            )
        };
        result.unwrap();
        let ids = list.ids.iter().take(list.listed as usize);
        ids.map(|&id| id as u32).collect()
    }

    /// The visible windows of our programs with this class.
    fn windows(&self, class: &str) -> Vec<Window> {
        let programs = self.processes();
        let mut windows = Window::all();
        windows.retain(|window| window.class() == class && programs.contains(&window.process()));
        windows
    }

    /// The windows of the games, without the one of the made-up `vrserver.exe`.
    fn games(&self) -> Vec<Window> {
        let servers = self.programs("vrserver.exe");
        let mut games = self.windows("oxivr-plain");
        games.retain(|game| !servers.contains(&game.process()));
        games
    }

    #[track_caller]
    fn wait_for_game(&self) -> Window {
        wait("the window of the game", || self.games().first().copied())
    }

    /// The open messages of our programs.
    fn messages(&self) -> Vec<Window> {
        let mut messages = self.windows("#32770");
        messages.retain(|message| message.text() == "OxiVR");
        messages
    }

    /// Waits for a message and checks that it has these words.
    #[track_caller]
    fn message(&self, words: &str) -> Window {
        let message = wait(&format!("a message with: {words}"), || {
            self.messages().first().copied()
        });
        let text = message.message();
        assert!(text.contains(words), "{text}");
        message
    }

    /// Starts the game, sees its window and closes it. Returns the exe that ran.
    #[track_caller]
    fn play(&self, key: &str) -> PathBuf {
        let mut launcher = self.start_game(key);
        let game = self.wait_for_game();
        let exe = image_path(game.process()).unwrap();
        game.close_program();
        assert_eq!(exit_code(&mut launcher), 0);
        exe
    }

    /// The start fails with these words in a message. Returns the log of the launcher.
    #[track_caller]
    fn refused(&self, key: &str, words: &str) -> String {
        let mut launcher = self.start_game(key);
        let message = self.message(words);
        let log = format!("oxivr-launch-{}.log", launcher.id());
        let text = message.message();
        assert!(text.contains("Log: ") && text.contains(&log), "{text}");
        message.close();
        assert_eq!(exit_code(&mut launcher), 1);
        let log = self.logs(&log);
        assert!(log.contains("error: the game was not started: "), "{log}");
        log
    }

    fn own_file(&self, name: &str) -> PathBuf {
        self.data.join("OxiVR").join(name)
    }

    fn log_names(&self, start: &str) -> Vec<String> {
        // Before the first log there is no folder.
        let logs = fs::read_dir(self.own_file("logs")).into_iter().flatten();
        logs.map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(start))
            .collect()
    }

    /// The text of all logs whose name starts like this.
    fn logs(&self, start: &str) -> String {
        let folder = self.own_file("logs");
        let names = self.log_names(start);
        names.iter().map(|name| read(&folder, name)).collect()
    }

    /// The calls that the stand-in for SteamVR got, each as its name and arguments, and at the end
    /// the app key of the calling program.
    fn calls(&self) -> Vec<Vec<String>> {
        // Before the first call there is no file.
        let text = fs::read_to_string(self.data.join("openvr.txt")).unwrap_or_default();
        let split = |line: &str| line.split('\t').map(str::to_owned).collect();
        text.lines().map(split).collect()
    }

    fn call_names(&self) -> Vec<String> {
        let calls = self.calls().into_iter();
        calls.map(|call| call.into_iter().next().unwrap()).collect()
    }

    /// The entries of `oxivr.vrmanifest`.
    fn entries(&self) -> Vec<Value> {
        let manifest = fs::read(self.own_file("oxivr.vrmanifest")).unwrap();
        let manifest: Value = serde_json::from_slice(&manifest).unwrap();
        manifest["applications"].as_array().unwrap().clone()
    }

    /// The keys of all entries, without the last one, which is not a game.
    fn keys(&self) -> Vec<String> {
        let entries = self.entries();
        let keys = entries
            .iter()
            .map(|entry| entry["app_key"].as_str().unwrap());
        let mut keys: Vec<_> = keys.map(str::to_owned).collect();
        assert_eq!(keys.pop().as_deref(), Some("oxivr.sync"));
        keys
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // The next test looks for programs by their names, so these must be gone. No panic here,
        // because the test may have failed already.
        let _ = unsafe { TerminateJobObject(*self.job, 1) };
        let begin = Instant::now();
        while !self.processes().is_empty() && begin.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        // Without a library in this test there is no such key.
        let _ = Command::new("reg")
            .args(["delete", LIBRARIES, "/f", "/reg:64"])
            .output();
    }
}

/// Writes the manifest of the package `canonicalName`.
fn write_manifest(library: &Path, manifest: Value) {
    let name = manifest["canonicalName"].as_str().unwrap();
    let file = library.join("Manifests").join(format!("{name}.json"));
    write(&file, manifest.to_string());
}

/// Our window.
struct App {
    program: Child,
    frame: Window,
    reader: Reader,
}

impl App {
    #[track_caller]
    fn open(sandbox: &Sandbox) -> Self {
        let program = sandbox.start(&mut sandbox.command(&target().join("oxivr-app.exe")));
        let frame = wait("the window", || sandbox.windows("OxiVR").first().copied());
        Self {
            program,
            frame,
            reader: Reader::new(),
        }
    }

    #[track_caller]
    fn close(mut self) {
        self.frame.close();
        assert_eq!(exit_code(&mut self.program), 0);
    }

    fn list(&self) -> Window {
        self.frame.child("SysListView32")
    }

    fn log(&self) -> Window {
        self.frame.child("Edit")
    }

    /// The names as a screen reader gets them, and the states. `None` while the list changes.
    fn rows(&self) -> Option<Vec<(String, String)>> {
        let names = self.reader.rows(self.list())?.into_iter().enumerate();
        names
            .map(|(row, name)| Some((name, self.list().cell(row, 1)?)))
            .collect()
    }

    #[track_caller]
    fn wait_for_rows(&self, rows: &[(&str, &str)]) {
        let mut last = None;
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(60) {
            last = self.rows().or(last);
            let shown = last.iter().flatten();
            if shown
                .map(|(name, state)| (name.as_str(), state.as_str()))
                .eq(rows.iter().copied())
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the list shows {last:?}, not {rows:?}");
    }

    /// Waits until the line about SteamVR, OpenXR or Meta's software has these words.
    #[track_caller]
    fn wait_for_line(&self, line: usize, words: &str) {
        let texts = self.frame.children().into_iter();
        let line = texts.filter(|text| text.class() == "Static").nth(line);
        let line = line.unwrap();
        wait(&format!("the line with: {words}"), || {
            line.text().contains(words).then_some(())
        });
    }

    fn select(&self, name: &str) {
        self.reader.select(self.list(), name);
    }

    #[track_caller]
    fn click(&self, button: &str) {
        self.reader.click(self.frame, button);
    }

    /// The open field for a new name.
    #[track_caller]
    fn name_field(&self) -> Window {
        wait("the field for the name", || {
            let field = Window::from_message(self.list().ask(LVM_GETEDITCONTROL, 0, 0)?)?;
            (self.frame.focus() == Some(field)).then_some(field)
        })
    }

    /// Types a name into the open field and ends with Enter or Esc.
    #[track_caller]
    fn type_name(&self, name: &str, is_kept: bool) {
        let field = self.name_field();
        field.type_text(name);
        wait("the typed name", || (field.text() == name).then_some(()));
        self.frame
            .press(if is_kept { VK_RETURN } else { VK_ESCAPE });
        wait("the end of the field", || (!field.exists()).then_some(()));
    }

    /// Presses Tab and returns the control that gets the focus.
    #[track_caller]
    fn tab(&self) -> Window {
        let last = wait("a control with the focus", || self.frame.focus());
        self.frame.press(VK_TAB);
        wait("another control with the focus", || {
            self.frame.focus().filter(|&next| next != last)
        })
    }
}

/// A disk in a file, which can be plugged in and out.
struct Disk {
    folder: PathBuf,
    letter: char,
}

impl Disk {
    /// Makes the disk and plugs it in.
    fn new(folder: &Path) -> Self {
        let used = unsafe { GetLogicalDrives() };
        let is_free = |letter: &char| used & (1 << (*letter as u32 - 'A' as u32)) == 0;
        let disk = Self {
            folder: folder.to_owned(),
            letter: ('G'..='Z').find(is_free).expect("a free drive letter"),
        };
        let file = disk.file();
        disk.run(&[
            &format!(
                "create vdisk file=\"{}\" maximum=256 type=expandable",
                file.display()
            ),
            "attach vdisk",
            "convert mbr",
            "create partition primary",
            "format fs=ntfs quick",
            &format!("assign letter={}", disk.letter),
        ])
        .unwrap();
        disk.wait_for_root();
        disk
    }

    fn file(&self) -> PathBuf {
        self.folder.join("disk.vhdx")
    }

    fn root(&self) -> PathBuf {
        PathBuf::from(format!(r"{}:\", self.letter))
    }

    #[track_caller]
    fn wait_for_root(&self) {
        wait("the disk", || self.root().is_dir().then_some(()));
    }

    fn select(&self) -> String {
        format!("select vdisk file=\"{}\"", self.file().display())
    }

    fn remove_letter(&self) {
        let remove = format!("remove letter={}", self.letter);
        self.run(&[&self.select(), "select partition 1", &remove])
            .unwrap();
    }

    fn pull_out(&self) -> Result<(), String> {
        self.run(&[&self.select(), "detach vdisk"])
    }

    fn plug_in(&self) {
        self.run(&[&self.select(), "attach vdisk"]).unwrap();
        // Windows finds the partition a moment later.
        let assign = format!("assign letter={}", self.letter);
        wait("the partition of the disk", || {
            self.run(&[&self.select(), "select partition 1", &assign])
                .ok()
        });
        self.wait_for_root();
    }

    /// Runs `diskpart` with these lines. The error is its output.
    fn run(&self, lines: &[&str]) -> Result<(), String> {
        let script = self.folder.join("diskpart.txt");
        fs::write(&script, lines.join("\r\n")).map_err(|e| e.to_string())?;
        let output = Command::new("diskpart").arg("/s").arg(&script).output();
        let output = output.map_err(|e| e.to_string())?;
        match output.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&output.stdout).into_owned()),
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = self.pull_out();
    }
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn finds_games_and_registers() {
    let sandbox = Sandbox::new("finds_games_and_registers");
    let first = sandbox.library("first", &sandbox.big.join("first"));
    let second = sandbox.library("second", &sandbox.big.join("żółć 测试"));
    let exe = sandbox.install(&first, "first-game", "Game.exe", "");
    let info = exe.with_file_name("Game_Data").join("app.info");
    write(&info, "Company\nThe First: Ż & 测试\n");
    sandbox.install(&second, "second-game", r"bin\x64\Game.exe", "--plain");
    let assets = oculus().join(r"CoreData\Software\StoreAssets");
    let assets = assets.join("first-game_assets");
    for cover in ["cover_landscape_image_large.png", "cover_square_image.jpg"] {
        write(&assets.join(cover), "a picture");
    }
    // Packages that are not games.
    for (name, field, value) in [
        ("a-dlc", "packageType", json!("DLC")),
        ("a-core-package", "isCore", json!(true)),
        ("a-third-party-game", "thirdParty", json!(true)),
        ("first-game_assets", "packageType", json!("ASSET_BUNDLE")),
    ] {
        let exe = sandbox.install(&first, name, "Game.exe", "");
        assert!(exe.exists());
        let mut manifest = json!({
            "canonicalName": name, "launchFile": "Game.exe", "packageType": "APP",
            "isCore": false, "thirdParty": false,
        });
        manifest[field] = value;
        write_manifest(&first, manifest);
    }

    // A library that cannot be read does not hide the others.
    let broken = format!(r"{LIBRARIES}\broken");
    let added = Command::new("reg")
        .args([
            "add",
            &broken,
            "/v",
            "Path",
            "/t",
            "REG_DWORD",
            "/d",
            "1",
            "/f",
            "/reg:64",
        ])
        .output()
        .unwrap();
    assert!(added.status.success(), "{added:?}");

    let code = sandbox.sync();
    let log = sandbox.logs("oxivr-");
    assert_eq!(code, 0, "{log}");
    assert!(
        log.contains("cannot read Path of the library broken"),
        "{log}"
    );
    let keys = ["oxivr.game.second-game", "oxivr.game.first-game"];
    assert_eq!(sandbox.keys(), keys);
    let entries = sandbox.entries();
    for (entry, name) in entries.iter().zip(["Second Game", "The First: Ż & 测试"]) {
        let key = entry["app_key"].as_str().unwrap();
        assert_eq!(entry["strings"]["en_us"]["name"], name);
        assert_eq!(entry["arguments"], format!("--game {key}"));
        let launcher = Path::new(entry["binary_path_windows"].as_str().unwrap());
        assert!(same_file(launcher, &target().join("oxivr-launch.exe")));
        for (field, cover) in [
            ("image_path", "cover_landscape_image_large.png"),
            ("image_path_capsule", "cover_square_image.jpg"),
        ] {
            match entry[field].as_str() {
                Some(path) => assert!(same_file(Path::new(path), &assets.join(cover))),
                None => assert_ne!(key, "oxivr.game.first-game", "no {field}"),
            }
        }
    }

    let calls = sandbox.calls();
    let without_key: Vec<_> = calls.iter().map(|call| &call[..call.len() - 1]).collect();
    let manifest = sandbox.own_file("oxivr.vrmanifest");
    let expected: [&[&str]; 5] = [
        &[INIT, "3", "null"],
        &["VR_GetGenericInterface", "FnTable:IVRApplications_008"],
        &[ADD, manifest.to_str().unwrap(), "false"],
        &["SetApplicationAutoLaunch", "oxivr.sync", "true"],
        &["VR_ShutdownInternal"],
    ];
    assert!(manifest.is_absolute());
    assert_eq!(without_key, expected);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn follows_the_disk() {
    const KEY: &str = "oxivr.game.a-game";
    // An antivirus program may still look at the exe that has just run.
    let remove_game = |library: &Path| {
        wait("the removal of the game", || {
            fs::remove_dir_all(library.join(r"Software\a-game")).ok()
        });
    };
    let sandbox = Sandbox::new("follows_the_disk");
    let disk = Disk::new(&sandbox.big);
    let library = sandbox.library("disk", &disk.root().join("Games"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    assert_eq!(sandbox.sync(), 0);
    assert_eq!(sandbox.keys(), [KEY]);

    let is_away = || {
        assert_eq!(sandbox.sync(), 0);
        assert_eq!(sandbox.keys(), [KEY]);
        sandbox.refused(KEY, "is not connected");
    };
    disk.remove_letter();
    is_away();
    disk.pull_out().unwrap();
    is_away();
    disk.plug_in();
    assert_eq!(sandbox.sync(), 0);
    assert_eq!(sandbox.keys(), [KEY]);
    assert!(is_below(&sandbox.play(KEY), &disk.root()));

    // From here on SteamVR has an old entry at each start, because no `--sync` runs before it.
    let first = sandbox.library("first", &sandbox.big.join("first"));
    let second = sandbox.library("second", &sandbox.big.join("second"));
    remove_game(&library);
    sandbox.install(&first, "a-game", "Game.exe", "--plain");
    assert!(is_below(&sandbox.play(KEY), &first));

    for folder in ["Software", "Manifests"] {
        let name = match folder {
            "Software" => "a-game",
            _ => "a-game.json",
        };
        let (from, to) = (
            first.join(folder).join(name),
            second.join(folder).join(name),
        );
        wait("the move of the game", || fs::rename(&from, &to).ok());
    }
    assert!(is_below(&sandbox.play(KEY), &second));

    remove_game(&second);
    let exe = sandbox.install(&second, "a-game", r"bin\New name.exe", "--plain");
    assert!(same_file(&sandbox.play(KEY), &exe));
    assert_eq!(sandbox.sync(), 0);
    assert_eq!(sandbox.keys(), [KEY]);

    // Meta's app removes the folder, and the manifest may stay.
    remove_game(&second);
    sandbox.refused(KEY, "is no longer in the list");
    assert_eq!(sandbox.sync(), 0);
    assert!(sandbox.keys().is_empty());
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn locked_manifest_keeps_the_game() {
    let sandbox = Sandbox::new("locked_manifest_keeps_the_game");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "");
    assert_eq!(sandbox.sync(), 0);

    let manifest = library.join(r"Manifests\a-game.json");
    let lock = OpenOptions::new().read(true).share_mode(0).open(manifest);
    let lock = lock.unwrap();
    assert_eq!(sandbox.sync(), 0);
    assert_eq!(sandbox.keys(), ["oxivr.game.a-game"]);
    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", "being updated")]);
    drop(lock);
    app.wait_for_rows(&[("A Game", "ready")]);

    // Windows refuses this as long as anybody has a file of the folder open.
    let folder = library.join(r"Software\a-game");
    let other = library.join(r"Software\other");
    wait("the new name of the folder", || {
        fs::rename(&folder, &other).ok()
    });
    app.wait_for_rows(&[]);
    fs::rename(&other, &folder).unwrap();
    app.wait_for_rows(&[("A Game", "ready")]);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn steamvr_answers() {
    let sandbox = Sandbox::new("steamvr_answers");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "");
    for (mode, code, reason) in [
        (
            "off",
            2,
            "info: not entered into SteamVR yet: no connection to SteamVR: error 121",
        ),
        (
            "refuse",
            1,
            "error: SteamVR refused the list of games: error 107",
        ),
        (
            "old",
            1,
            "error: SteamVR refused FnTable:IVRApplications_008",
        ),
        ("", 0, "info: SteamVR has the list of games"),
    ] {
        sandbox.set_mode(mode);
        assert_eq!(sandbox.sync(), code, "{mode}");
        // Each run starts the file anew.
        let log = sandbox.logs("oxivr-sync.log");
        assert!(
            log.lines().last().unwrap().contains(reason),
            "{mode}: {log}"
        );
        assert_eq!(sandbox.keys(), ["oxivr.game.a-game"]);
        assert!(sandbox.own_file("games.json").is_file());
    }
}

/// With empty data in its place, SteamVR would forget the names and the added games.
#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn broken_player_file_changes_nothing() {
    let sandbox = Sandbox::new("broken_player_file_changes_nothing");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let names = json!({ "names": { "oxivr.game.a-game": "My name" } });
    write(&sandbox.own_file("player.json"), names.to_string());
    assert_eq!(sandbox.sync(), 0);
    assert_eq!(sandbox.entries()[0]["strings"]["en_us"]["name"], "My name");

    let files = ["games.json", "oxivr.vrmanifest"].map(|name| sandbox.own_file(name));
    let before = files.each_ref().map(|file| fs::read(file).unwrap());
    write(&sandbox.own_file("player.json"), "{");
    sandbox.install(&library, "another-game", "Game.exe", "");
    assert_eq!(sandbox.sync(), 1);
    let log = sandbox.logs("oxivr-sync.log");
    assert!(log.contains("player.json is broken"), "{log}");
    assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
    // The launcher needs the file only for the games that the player added.
    sandbox.play("oxivr.game.a-game");
    sandbox.refused("oxivr.added.0", "is no longer in the list");
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn registers_a_starting_steamvr() {
    let sandbox = Sandbox::new("registers_a_starting_steamvr");
    sandbox.set_mode("late");
    let app = App::open(&sandbox);
    app.wait_for_line(0, "SteamVR: installed, not running.");
    // The first try, which the window makes without SteamVR too.
    wait("the first call", || {
        (sandbox.call_names() == [INIT]).then_some(())
    });
    sandbox.start_steamvr();
    app.wait_for_line(0, "SteamVR: running. OxiVR is still connecting to it.");
    app.wait_for_line(
        0,
        "SteamVR: running. The list of games there is up to date.",
    );
    let expected = [
        INIT,
        INIT,
        INIT,
        "VR_GetGenericInterface",
        ADD,
        "SetApplicationAutoLaunch",
        "VR_ShutdownInternal",
    ];
    assert_eq!(sandbox.call_names(), expected);
    // Many tries, but one log of them and one of the window.
    assert_eq!(sandbox.log_names("oxivr-sync"), ["oxivr-sync.log"]);
    assert!(sandbox.log_names("oxivr-app").len() <= 1);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn library_game_gets_the_swap() {
    let sandbox = Sandbox::new("library_game_gets_the_swap");
    let library = sandbox.library("first", &sandbox.big.join("żółć 测试"));
    let report = sandbox.data.join("the report.json");
    // Only a launcher that passes the text on unchanged keeps all of these.
    let parameters = format!(
        r#"--auto --suite load --minor 64  --report "{}" --echo "two words" --echo "say \"hi\"" --echo "C:\dir with space\\""#,
        report.display()
    );
    sandbox.install(&library, "a-game", r"bin\Game.exe", &parameters);
    let _decoy = Decoy::new();
    let runtime = oculus().join(r"Support\oculus-runtime");
    // An elevated process ignores this and reads the registry instead.
    sandbox.set("LIBOVR_DLL_DIR", runtime.to_str().unwrap());

    let code = exit_code(&mut sandbox.start_game("oxivr.game.a-game"));
    let report: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    assert_eq!(code, 0, "{report:#}");
    let path = Path::new(report["library"]["path"].as_str().unwrap());
    assert_eq!(path.file_name().unwrap(), "oxivr.dll");
    let expected = json!([
        "--auto",
        "--suite",
        "load",
        "--minor",
        "64",
        "--report",
        sandbox.data.join("the report.json"),
        "--echo",
        "two words",
        "--echo",
        "say \"hi\"",
        "--echo",
        r"C:\dir with space\",
    ]);
    assert_eq!(report["arguments"], expected);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn game_without_libovr() {
    let sandbox = Sandbox::new("game_without_libovr");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let mut launcher = sandbox.start_game("oxivr.game.a-game");
    let game = sandbox.wait_for_game();
    wait("oxivr.dll in the game", || {
        has_oxivr(game.process()).then_some(())
    });
    game.close_program();
    assert_eq!(exit_code(&mut launcher), 0);
    // OxiVR has nothing to do there, so there may be no log at all.
    let log = sandbox.logs("Game-");
    assert!(!log.contains("the game loads"), "{log}");
    assert!(sandbox.messages().is_empty());
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn one_running_copy() {
    const KEY: &str = "oxivr.game.a-game";
    let sandbox = Sandbox::new("one_running_copy");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let exe = sandbox.install(&library, "a-game", "Game.exe", "--plain");
    let by_path = || {
        let launcher = target().join("oxivr-launch.exe");
        sandbox.start(sandbox.command(&launcher).arg(&exe).arg("--plain"))
    };
    let mut starts = vec![sandbox.start_game(KEY), sandbox.start_game(KEY), by_path()];

    let game = sandbox.wait_for_game();
    wait("the end of the two late starts", || {
        // A start that finds no window yet says so.
        for message in sandbox.messages() {
            let text = message.message();
            // Empty when it is just closing.
            let is_right = text.is_empty() || text.contains("is already running or starting");
            assert!(is_right, "{text}");
            message.close();
        }
        let ended = starts
            .iter_mut()
            .filter_map(|start| start.try_wait().unwrap());
        let codes: Vec<_> = ended.map(|status| status.code()).collect();
        assert!(codes.iter().all(|&code| code == Some(0)), "{codes:?}");
        (codes.len() == 2).then_some(())
    });
    let is_alone = || {
        assert_eq!(sandbox.programs("Game.exe"), [game.process()]);
        assert_eq!(sandbox.games(), [game]);
    };
    is_alone();

    // Without its launcher the game goes on, and it still counts.
    starts.retain_mut(|start| start.try_wait().unwrap().is_none());
    starts[0].kill().unwrap();
    starts[0].wait().unwrap();
    assert_eq!(exit_code(&mut sandbox.start_game(KEY)), 0);
    is_alone();
    assert_eq!(exit_code(&mut by_path()), 0);
    is_alone();

    let old = game.process();
    game.close_program();
    let mut again = sandbox.start_game(KEY);
    let game = sandbox.wait_for_game();
    assert_ne!(game.process(), old);
    game.close_program();
    assert_eq!(exit_code(&mut again), 0);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn other_programs_do_not_block() {
    let sandbox = Sandbox::new("other_programs_do_not_block");
    let exe = sandbox.big.join(r"game\Game.exe");
    copy(&target().join("oxivr-testgame.exe"), &exe);
    let start = || {
        let launcher = target().join("oxivr-launch.exe");
        let arguments = ["--plain", "--starts", "1"];
        sandbox.start(sandbox.command(&launcher).arg(&exe).args(arguments))
    };
    let mut launcher = start();
    let game = sandbox.wait_for_game();
    let others = sandbox.programs("PING.EXE");
    let [other] = others[..] else {
        panic!("{others:?}")
    };
    wait("oxivr.dll in the other program", || {
        has_oxivr(other).then_some(())
    });
    game.close_program();
    assert_eq!(exit_code(&mut launcher), 0);
    assert_eq!(sandbox.programs("PING.EXE"), [other]);

    // The end of the test also ends the other programs.
    let mut launcher = start();
    sandbox.wait_for_game().close_program();
    assert_eq!(exit_code(&mut launcher), 0);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn failed_starts_are_shown() {
    let sandbox = Sandbox::new("failed_starts_are_shown");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let log = sandbox.refused("oxivr.game.unknown", "is no longer in the list of OxiVR");
    assert!(log.contains("the key is oxivr.game.unknown"), "{log}");

    let missing = sandbox.install(&library, "missing-exe", "Game.exe", "");
    fs::remove_file(missing).unwrap();
    let log = sandbox.refused("oxivr.game.missing-exe", "The program file of the game");
    assert!(log.contains("FileMissing"), "{log}");

    let old = sandbox.install(&library, "old-game", "Game.exe", "");
    copy(Path::new(r"C:\Windows\SysWOW64\PING.EXE"), &old);
    let log = sandbox.refused("oxivr.game.old-game", "is a 32-bit program");
    assert!(log.contains("is not a 64-bit program"), "{log}");
    assert!(sandbox.calls().is_empty(), "SteamVR did not start these");

    // A good library that never says that it is ready, so OxiVR is not in the game.
    let programs = sandbox.big.join("programs");
    copy(
        &target().join("oxivr-launch.exe"),
        &programs.join("oxivr-launch.exe"),
    );
    let stand_in = target().join("oxivr_testopenvr.dll");
    copy(&stand_in, &programs.join("oxivr.dll"));
    let key = "oxivr.game.locked-game";
    sandbox.install(&library, "locked-game", "Game.exe", "--plain");
    sandbox.set(APP_KEY, key);
    let mut launcher = sandbox.start_game_with(&programs, key);
    let message = sandbox.message("OxiVR cannot get into the game");
    // Before the message, because the player may leave it open.
    let expected = [
        INIT,
        "VR_GetGenericInterface",
        CANCEL,
        "VR_ShutdownInternal",
    ];
    assert_eq!(sandbox.call_names(), expected);
    assert_eq!(
        sandbox.calls()[2],
        [CANCEL, key, &format!("{APP_KEY}={key}")]
    );
    assert!(sandbox.programs("Game.exe").is_empty());
    message.close();
    assert_eq!(exit_code(&mut launcher), 1);
    let log = sandbox.logs(&format!("oxivr-launch-{}.log", launcher.id()));
    assert!(log.contains("did not load or its hooks failed"), "{log}");
    wait("the end of all programs", || {
        sandbox.processes().is_empty().then_some(())
    });
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn blocked_behind_a_starter() {
    const KEY: &str = "oxivr.game.a-game";
    let sandbox = Sandbox::new("blocked_behind_a_starter");
    let programs = sandbox.big.join("programs");
    for file in ["oxivr-launch.exe", "oxivr.dll"] {
        copy(&target().join(file), &programs.join(file));
    }
    let dll = programs.join("oxivr.dll");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    let parameters = format!(r#"--plain --starts 1 --hide "{}""#, dll.display());
    let exe = sandbox.install(&library, "a-game", "Game.exe", &parameters);
    sandbox.set(APP_KEY, KEY);

    let mut launcher = sandbox.start_game_with(&programs, KEY);
    let message = sandbox.message("OxiVR cannot get into the game");
    let game = sandbox.wait_for_game();
    assert!(message.exists());
    assert!(!has_oxivr(game.process()));
    let log = sandbox.logs(&format!("oxivr-launch-{}.log", launcher.id()));
    assert!(
        log.contains("a program of the game runs without OxiVR"),
        "{log}"
    );
    // The window shows this log only when it has an error.
    assert!(!log.contains(" error: "), "{log}");
    let log = sandbox.logs("Game-");
    assert!(log.contains("it runs without OxiVR: "), "{log}");
    assert!(sandbox.calls().is_empty(), "the game still runs");

    // The launcher must find the job of the game, so it needs all of its files.
    fs::rename(programs.join("oxivr.dll.hidden"), &dll).unwrap();
    let second = programs.join("oxivr-launch.exe");
    let mut second = sandbox.start(sandbox.command(&second).arg(&exe).arg("--plain"));
    assert_eq!(exit_code(&mut second), 0);
    let log = sandbox.logs(&format!("oxivr-launch-{}.log", second.id()));
    assert!(log.contains("the game already runs"), "{log}");
    assert_eq!(sandbox.programs("Game.exe"), [game.process()]);

    // The message is still open, and nothing waits for it.
    game.close_program();
    wait("the cancelled start", || {
        let names = sandbox.call_names();
        names.contains(&CANCEL.to_owned()).then_some(())
    });
    assert_eq!(
        sandbox.calls()[2],
        [CANCEL, KEY, &format!("{APP_KEY}={KEY}")]
    );
    assert!(message.exists());
    let third = target().join("oxivr-launch.exe");
    let mut third = sandbox.start(sandbox.command(&third).arg(&exe).arg("--plain"));
    sandbox.wait_for_game().close_program();
    assert_eq!(exit_code(&mut third), 0);
    assert!(message.exists());
    message.close();
    assert_eq!(exit_code(&mut launcher), 0);
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn state_display() {
    let sandbox = Sandbox::new("state_display");
    // Tests that need this folder make it again.
    let runtime = oculus().join(r"Support\oculus-runtime");
    delete(&runtime);
    fs::remove_file(sandbox.steamvr_paths()).unwrap();

    let app = App::open(&sandbox);
    app.wait_for_line(0, "SteamVR: not found.");
    app.wait_for_line(1, "OpenXR runtime: none is set.");
    app.wait_for_line(2, "Meta software: not found.");
    sandbox.install_steamvr();
    app.wait_for_line(
        0,
        "SteamVR: installed, not running. The list of games there is refreshed at its next start.",
    );
    fs::create_dir_all(&runtime).unwrap();
    app.wait_for_line(2, "Meta software: installed, its service is not running.");
    sandbox.start_steamvr();
    app.wait_for_line(0, "SteamVR: running.");
    app.close();

    let other = sandbox.big.join("other.json");
    sandbox.set("XR_RUNTIME_JSON", other.to_str().unwrap());
    let app = App::open(&sandbox);
    let words = format!("OpenXR runtime: {}. OxiVR needs SteamVR.", other.display());
    app.wait_for_line(1, &words);
    app.close();

    let steamvr = sandbox.steamvr().join("steamxr_win64.json");
    sandbox.set("XR_RUNTIME_JSON", steamvr.to_str().unwrap());
    let app = App::open(&sandbox);
    app.wait_for_line(1, "OpenXR runtime: SteamVR.");
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn window() {
    const STARTED: &str = "started from this window";
    let sandbox = Sandbox::new("window");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    // The starter program writes a log, and the game itself stays open.
    sandbox.install(&library, "a-game", "Game.exe", "--plain --starts 1");
    let cover = Picture {
        width: 64,
        pixels: vec![[255, 0, 255, 0]; 64 * 64],
    };
    let assets = oculus().join(r"CoreData\Software\StoreAssets\a-game_assets");
    // Windows looks at the content, not at the ending.
    write(&assets.join("cover_square_image.jpg"), cover.file());

    let app = App::open(&sandbox);
    app.wait_for_rows(&[("A Game", "ready")]);
    assert_eq!(app.reader.name(app.list()), "Games");
    assert!(app.reader.name(app.log()).starts_with("Log: "));
    wait("the cover", || {
        // The selection may give it another shade.
        let is_cover = |[blue, green, red, _]: &&[u8; 4]| {
            *blue > green.saturating_add(50) && *red > green.saturating_add(50)
        };
        let shown = app.frame.picture().pixels.iter().filter(is_cover).count();
        (shown > 2000).then_some(())
    });

    app.select("A Game");
    app.click("Start");
    let game = sandbox.wait_for_game();
    app.wait_for_rows(&[("A Game", STARTED)]);
    let shows_the_game = || {
        let texts = app.frame.children().into_iter().map(Window::text);
        let label = texts.into_iter().find(|text| text.starts_with("&Log: "));
        label.is_some_and(|label| label.starts_with("&Log: Game-"))
            && app.log().text().contains("OxiVR goes into it")
    };
    wait("the log of the game", || shows_the_game().then_some(()));
    let picture = app.frame.picture().file();
    fs::write(sandbox.data.join("window.bmp"), picture).unwrap();

    // Another start of the window only shows this one.
    let mut second = sandbox.start(&mut sandbox.command(&target().join("oxivr-app.exe")));
    assert_eq!(exit_code(&mut second), 0);
    assert_eq!(sandbox.windows("OxiVR"), [app.frame]);

    game.close_program();
    app.wait_for_rows(&[("A Game", "ready")]);
    app.click("Rename");
    app.type_name("Żółw 测试", true);
    app.wait_for_rows(&[("Żółw 测试", "ready")]);

    let added = sandbox.big.join(r"żółć 测试\Added Game.exe");
    copy(&target().join("oxivr-testgame.exe"), &added);
    app.click("Add game…");
    let dialog = wait("the file dialog", || {
        let mut dialogs = sandbox.windows("#32770").into_iter();
        dialogs.find(|dialog| dialog.text() == "Choose the file of the game")
    });
    app.reader.choose_file(dialog, added.to_str().unwrap());
    app.wait_for_rows(&[("Added Game", "ready"), ("Żółw 测试", "ready")]);
    sandbox.install(&library, "b-game", "Game.exe", "");
    let rows = [
        ("Added Game", "ready"),
        ("B Game", "ready"),
        ("Żółw 测试", "ready"),
    ];
    app.wait_for_rows(&rows);
    // The launcher has written its last line long ago.
    assert!(shows_the_game(), "{}", app.log().text());

    app.select("Added Game");
    app.click("Start");
    wait("the end of the added game", || {
        let names = sandbox.log_names("oxivr-launch-").into_iter();
        let mut logs = names.map(|name| sandbox.logs(&name));
        // Without arguments the test game ends at once with this code.
        logs.find(|log| {
            log.contains("the key is oxivr.added.")
                && log.contains("the game ended with exit code 2")
        })
    });
    app.close();

    let app = App::open(&sandbox);
    app.wait_for_rows(&rows);
    app.select("Added Game");
    app.click("Remove");
    let question = sandbox.message("Remove “Added Game” from the list?");
    question.answer(IDYES.0);
    app.wait_for_rows(&rows[1..]);
    app.close();
    let app = App::open(&sandbox);
    app.wait_for_rows(&rows[1..]);
    app.close();
}

#[test]
#[ignore = "needs the folder that ci/setup-windows.ps1 prepares"]
fn keyboard() {
    let sandbox = Sandbox::new("keyboard");
    let library = sandbox.library("first", &sandbox.big.join("first"));
    sandbox.install(&library, "b-game", "Game.exe", "");
    let added = sandbox.big.join("Added.exe");
    copy(&target().join("oxivr-testgame.exe"), &added);
    let player = json!({ "added": [{ "key": "oxivr.added.0", "path": added }] });
    write(&sandbox.own_file("player.json"), player.to_string());

    let app = App::open(&sandbox);
    app.wait_for_rows(&[("Added", "ready"), ("B Game", "ready")]);
    // Every button is on for a game that the player added.
    app.select("Added");
    app.reader.set_focus(app.list());
    let controls = wait("all buttons are on", || {
        let mut controls = app.frame.children();
        controls.retain(|control| control.is_tab_stop());
        (controls.len() == 7).then_some(controls)
    });
    let mut seen = vec![app.list()];
    loop {
        let next = app.tab();
        if next == app.list() {
            break;
        }
        seen.push(next);
        assert!(seen.len() <= controls.len(), "{seen:?}, not {controls:?}");
    }
    assert_eq!(seen, controls);
    assert!(seen.contains(&app.log()));

    for control in [app.log(), app.list()] {
        app.reader.set_focus(control);
        app.frame.press(VK_ESCAPE);
        // The window takes its messages in order. If Esc asked it to close, it is gone before the
        // second Tab moves the focus.
        app.tab();
        app.tab();
        assert!(app.frame.exists());
    }

    app.select("B Game");
    app.reader.set_focus(app.list());
    app.frame.press(VK_F2);
    app.type_name("Renamed", true);
    app.wait_for_rows(&[("Added", "ready"), ("Renamed", "ready")]);
    app.reader.set_focus(app.list());
    app.frame.press(VK_F2);
    app.type_name("Wrong", false);
    // A row that comes after the key shows that the key has been handled.
    sandbox.install(&library, "z-game", "Game.exe", "");
    let rows = [
        ("Added", "ready"),
        ("Renamed", "ready"),
        ("Z Game", "ready"),
    ];
    app.wait_for_rows(&rows);
    app.close();
}
