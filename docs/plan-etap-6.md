# OxiVR: detailed plan for milestone 6, game list, desktop window, SteamVR library

Binding source: `docs/opis.md`. Facts about the Oculus libraries and SteamVR are in `docs/biblioteki-gier.md`, in our own words. M1-M5 are on `main` (`edd5d36`).

Marks: [O] observed in files or strings, [D] documented, [3] measured by another project, [I] inferred, [U] unknown, [H] built or run on the Linux host while planning.

## 0. Facts checked while planning

- **[H] Every Windows call named below exists in `windows` 0.101.0**, the version in `Cargo.lock`. Scratch programs with the list view, WIC, `IFileOpenDialog`, services, ToolHelp, version resources, named job and event, UI Automation, `PrintWindow` and the message loop of 3.7 built for `x86_64-pc-windows-gnu`. Two traps came up:
  - `VARIANT` and `CreatePropertyCondition` also need the feature `Win32_System_Ole`.
  - `JOB_OBJECT_QUERY` is in `Win32_System_SystemServices`.
- **[H] A program named `oxivr` next to the library `oxivr` collides in Cargo**: both write `oxivr.pdb` ("may become a hard error"). So the crate and its program are called `oxivr-app`, and the package step names the file `oxivr.exe`. No code may depend on its own file name; use `current_exe()`.
- **[D] Console allocation policy.** A console program whose manifest says `consoleAllocationPolicy` = `detached` gets no console window when its parent has none, and PowerShell still waits for it. It needs Windows 11 24H2. Older builds ignore the field and show a console window.
- **[D] The name of a job** disappears when its last handle is closed, also while processes are still in the job. So somebody in the game must hold a handle.
- **[O] The order of `IVRApplications_008`** in `openvr.h`, counted from 0: Add 0, Remove 1, IsInstalled 2, CancelApplicationLaunch 10, IdentifyApplication 11, ErrorName 13, SetApplicationAutoLaunch 17. The newest `FnTable:` name is not a literal in SteamVR's strings for any interface, only `FnTable:%s` is, so asking for `FnTable:IVRApplications_008` is right.
- **[3] A multi-line edit control takes Tab and Esc for itself** in a window that uses `IsDialogMessageW`: Tab sends `WM_NEXTDLGCTL` and Esc posts `WM_CLOSE` to the parent (Wine's implementation shows both). Section 3.7 handles these two keys before the control sees them.
- **[D] GitHub's Windows runners are administrators with UAC off.** Their token should therefore not be the elevated half of a split token (section 3.4).

## 1. Approach

### 1.1 Approaches checked

| | Cost | Consequence |
|---|---|---|
| **A. One console launcher with a manifest line, one GUI program with `--sync`, one shared crate (chosen)** | One new product crate for rules and Windows queries, one for the window, one test crate | The console use, README and e2e tests stay as they are. Every start goes through one program, so errors and the guard exist once. |
| B. The launcher becomes a GUI program | Fewer lines in the manifest | PowerShell no longer waits, Ctrl+C and the output of the test game are lost, and README and all e2e runs change |
| C. SteamVR starts `oxivr.exe --game`, which starts a hidden launcher and shows its errors | One more process per start and a channel for the result, because the launcher returns the game's exit code | SteamVR tracks a process that is not the parent of the game. Two programs must agree on errors. |

A is the smallest: one manifest line replaces B's rewrite and C's extra process.

### 1.2 Decisions

1. **The named object is the job that the launcher already makes.** `CreateJobObjectW` gets a name. `oxivr.dll` opens the job by that name when it enters a process of the game and never closes it. This covers a killed launcher and a bootstrap that has already ended. `DuplicateHandle` would cover only the first process. A second start can list the processes of the job with code that exists.
2. **The job name comes from the exe file** (volume serial and file index), for all starts. The window, SteamVR, a path typed in PowerShell, a junction and 8.3 names all give the same object. A new file after an update gives a new name, which is harmless because the game cannot run during the update.
3. **A process belongs to the game when its exe lies in the game's folder.** The folder is always known: `Software\<canonicalName>` for a library game, the folder of the exe for an added exe or a typed path. Only such processes hold the job, and the launcher waits only for them, whether OxiVR got into them or not. So a browser or SteamVR's own programs, started by the game, neither keep the launcher waiting nor block the next start. This replaces the launcher's question "is OxiVR in it?".
4. **`--game <key>` shows errors in a message box, `<game.exe>` writes them to stderr.** The form of the command decides, not a guess about consoles. Both write to the log.
5. **One key per game**: SteamVR's app key, the argument of `--game` and the key of the player's data are the same text, `oxivr.game.<canonicalName>` or `oxivr.added.<hash>`.
6. **The window registers games by starting `oxivr-app.exe --sync`**, the same command that SteamVR runs at its start. Only that process loads SteamVR's library, so the leak of repeated connects and a slow connect never reach the window.
7. **Blocked games: the public list is a document. The program holds no names**, because rule 1 forbids it. The clear message comes from behaviour, in both places where OxiVR can be refused:
   - in the first process: the launcher ends it and shows the message;
   - in a later process, behind a starter program: the DLL in the starter sets a named event, and the launcher shows the same message at once. The game keeps running as today.

   A game that accepts the DLL and later closes itself cannot be told from a normal end. It shows its own message, the log holds its exit code, and the rule in the list covers it.
8. **App identity in SteamVR.** SteamVR passes `STEAMVR_APPKEY` to our launcher [I, logged], and the game inherits it. For other starts the launcher sets it only when `vrserver.exe` already runs, so a SteamVR started by the game never inherits it. `IdentifyApplication` is documented but needs the pid that later connects, which is unknown behind a bootstrap.
9. **"Could not connect" is not "refused".** Any failed connect to SteamVR means "try again while SteamVR runs". Only a refusal after the connect, or a file error, is a failure.
10. **`--sync` has one log file, `oxivr-sync.log`, written anew by each run.** Repeated tries leave one file, and the last reason is always in a known place.
11. **Meta's `.json.mini` is read before the full manifest.** It has all fields we need and is small. The full file must exist; a lone mini file is a leftover.
12. **WIC decodes the covers**, not the shell's thumbnails. Thumbnails depend on a Windows setting and on installed handlers.
13. **State "started from this window"** in the list means that the launcher this window started is still alive. It does not say "running": after a failed start, or after a refused game has ended, the launcher lives until the player closes its message. Until then Start is off for that row. A start from SteamVR or by path still works in that time, because the guard is the job.
14. **Left out on purpose**: a dark theme, an icon file, a search field, arguments for added games, sorting choices, cleaning of old logs, "register now" with SteamVR switched off, OpenVR's path variables, `Base\Software` as an implicit library (Meta's setup registers it [O]), file dates in the state.

### 1.3 Assumptions

- `canonicalName` equals the manifest's file name [O]. When they differ, the file is skipped and logged.
- A game's folder that is missing means removed. Folder present with a missing exe means "program file is missing" and stays listed.
- A path on a volume without a drive letter or mount point is treated like an away disk: such a path must not be a game's folder [I].
- The second line of Unity's `<exe>_Data\app.info` is the product name [I]. If it is wrong, only the shown name suffers, and the player can rename.
- `XR_RUNTIME_JSON` wins over the registry in the state display, as in the OpenXR loader for programs without elevation.
- A refused program that is started after the same process has already loaded LibOVR is a helper, not the game. It gives a log line and no message (section 3.3).

## 2. Files

| File | Change and reason |
|---|---|
| `Cargo.toml`, `Cargo.lock` | Members come from `crates/*`; add `oxivr-library` to the workspace dependencies. New `windows` features: `Win32_Globalization`, `Win32_Graphics_Imaging`, `Win32_Storage_Xps`, `Win32_System_Diagnostics_ToolHelp`, `Win32_System_Ole`, `Win32_System_RemoteDesktop`, `Win32_System_Services`, `Win32_UI_Accessibility`, `Win32_UI_Controls`, `Win32_UI_HiDpi`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Shell`, `Win32_UI_Shell_Common`. No new external crate. |
| `crates/oxivr-library/Cargo.toml` | New crate; depends on `serde_json`, on Windows also on `windows` |
| `crates/oxivr-library/src/lib.rs` | Module list |
| `crates/oxivr-library/src/manifest.rs` | Meta's manifest text to a checked game |
| `crates/oxivr-library/src/games.rs` | Keys, names, scan of the libraries |
| `crates/oxivr-library/src/files.rs` | `games.json`, `player.json`, replacing a file, which log to show |
| `crates/oxivr-library/src/steamvr.rs` | Text of `oxivr.vrmanifest`, reading `openvrpaths.vrpath` |
| `crates/oxivr-library/src/texts.rs` | Language, all sentences, state lines |
| `crates/oxivr-library/src/system.rs` | Windows only: registry, volumes, exe facts, services, processes, language |
| `crates/oxivr-library/src/openvr.rs` | Windows only: SteamVR's `openvr_api.dll` |
| `crates/oxivr-library/oxivr.manifest` | Program manifest for both programs |
| `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/log.rs` | New module `log`: the log file, moved from the DLL |
| `crates/oxivr-core/src/names.rs` | Names of the game's job and event, the two environment variables, `in_folder` |
| `crates/oxivr-inject/src/lib.rs` | `image_path`, moved from `swap.rs` because the launcher needs it too; one comment |
| `crates/oxivr/src/log.rs` | Keeps the callback, uses the moved file part |
| `crates/oxivr/src/swap.rs` | Holds the game's job, tells the launcher about a refused program |
| `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/build.rs`, `crates/oxivr-launch/src/main.rs` | `--game`, guard, messages, log, SteamVR release, manifest |
| `crates/oxivr-app/Cargo.toml`, `crates/oxivr-app/build.rs` | New crate of the window |
| `crates/oxivr-app/src/main.rs` | Arguments, one window per user |
| `crates/oxivr-app/src/sync.rs` | `--sync` |
| `crates/oxivr-app/src/worker.rs` | Thread that owns the scan and the player's data |
| `crates/oxivr-app/src/window.rs` | The window |
| `crates/oxivr-app/src/pictures.rs` | Covers and icons into an image list |
| `crates/oxivr-testopenvr/Cargo.toml`, `crates/oxivr-testopenvr/src/lib.rs` | Stand-in for `openvr_api.dll`, test only |
| `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/plain.rs` | `--plain`: a game without LibOVR; `--hide`; the program that `--starts` leaves running |
| `crates/oxivr-testgame/tests/e2e/main.rs` | `mod library; mod screen;`, more files in `no_vc_runtime_needed`, a comment in `follows_children`, a folder helper |
| `crates/oxivr-testgame/tests/e2e/library.rs`, `crates/oxivr-testgame/tests/e2e/screen.rs` | New end-to-end tests and the UI Automation helper |
| `.github/workflows/ci.yml` | Test step, package folder, screenshot artifact |
| `docs/plan-etap-6.md`, `docs/biblioteki-gier.md`, `docs/gry-nieobslugiwane.md` | This plan, the facts, the public list |
| `docs/opis.md`, `docs/plan-etap-1.md`, `docs/lista-zachowan.md`, `docs/roznice-oxivr.md`, `README.md` | Corrections, tests, instructions |

`ci/setup-windows.ps1` needs no change: it already sets `Base` in the 32-bit view of HKLM to `target\debug\e2e\Oculus\`. The crate `oxivr-testloader` stays as it is.

## 3. Steps

Write tests first for every pure rule. Comments and code are English, in the style of the existing files: short, and only for what the code cannot show. No text, comment or test may hold a user name or a private path. ReviveNext has no licence: facts only, no code.

### 3.1 Pure rules (`oxivr-library`, no Windows code)

**`manifest.rs`**

- `pub struct Manifest { pub name: String, pub launch: Vec<String>, pub parameters: String }`.
- `pub fn parse(file_stem: &str, bytes: &[u8]) -> Result<Option<Manifest>, Fault>`. `Fault::Unreadable` is broken JSON, `Fault::Refused(reason)` is a readable manifest with content that we do not accept, and `Ok(None)` is "not a game". Parse with `serde_json::Value`, skip a UTF-8 BOM. Match field names without case. Null, missing and a wrong type mean the same.
- A game has `packageType` = `APP`, `isCore` and `thirdParty` not true, and a non-empty `launchFile`.
- `canonicalName` equals the file stem without case, and is one plain component. Anything else is `Refused`.
- `launchFile` is split at `/` and `\`. Every part must be plain: not empty, not `.` or `..`, no `:`, no trailing dot or blank. Anything else is `Refused`: every logged-in user can write these files.
- `launchParameters`: null, missing and the text `None` give an empty string; otherwise the text is kept unchanged.

**`games.rs`**

```rust
pub struct Library { pub id: String, pub root: Option<PathBuf> }      // None: its volume is away
#[derive(Clone, Default)] pub struct Program { pub product: Option<String>, pub is_32_bit: bool }
#[derive(Clone, Debug, PartialEq)] pub enum State { Ready, Away, Updating, FileMissing, Not64Bit }
#[derive(Clone, Debug, PartialEq)] pub struct Game {
    pub key: String, pub name: String, pub found_name: String, pub state: State,
    pub exe: PathBuf, pub arguments: String,
    pub folder: PathBuf,                // Software\<canonicalName>; the exe's own folder for an added exe
    pub library: Option<String>,        // None: added by the player
    pub wide_cover: Option<PathBuf>, pub square_cover: Option<PathBuf> }
pub struct Scan { pub games: Vec<Game>, pub problems: Vec<String> }
pub struct Scanner { /* caches, describe */ }
impl Scanner {
    pub fn new(describe: fn(&Path) -> Program) -> Self;
    pub fn scan(&mut self, libraries: &[Library], assets: Option<&Path>, known: &[Known], player: &Player) -> Scan;
}
pub fn library_key(canonical_name: &str) -> String;
pub fn added_key(path: &str) -> String;
pub fn volume_and_rest(path: &str) -> Option<(String, &str)>;
```

- `library_key`: `oxivr.game.` + lower case. When the name holds anything other than `a-z 0-9 . - _`, or the key would pass 128 characters, it is `oxivr.game.x` + 16 hex digits of FNV-1a over the lower-case name. `added_key`: `oxivr.added.` + the same hash of the lower-case path. Write FNV here (four lines); the hasher of `std` may change between versions.
- `volume_and_rest`: normalise `\??\` to `\\?\`, cut after `}\`. `None` when the path is not of the volume form.
- `scan` builds the whole list from disk every time. For each library:
  1. No root, or `Manifests` cannot be listed: all `known` games with this library id become `Away` (exe and folder empty).
  2. Otherwise take each `*.json` file that does not end in `_assets.json`. Skip it when `Software\<stem>` is no folder (removed).
  3. Read `<stem>.json.mini`; when it is missing or broken read `<stem>.json`. Read the whole file with `fs::read`, then parse, so no handle stays open.
  4. A refused manifest is left out, with one line in `problems`. Its stamp is remembered like that of a good one. So a known game whose manifest is refused does not stay in the list as "being updated".
  5. A read or JSON error uses the last good result of this `Scanner`; else the `known` entry with the state `Updating`; else no entry. Add one line to `problems`. Do not remember the stamp, so the next pass reads again.
  6. The state is `FileMissing` when the exe is not there, `Not64Bit` when `describe` says so, else `Ready`.
- One private generic cache for manifests and programs: path to (length, write time, value). It only saves work; the list itself is always new.
- The same key twice (move between volumes): `Ready` wins over the others, else the first one stays.
- Found name, first that gives text: line 2 of `<exe stem>_Data/app.info`; `Program::product`; `canonicalName` with dashes as blanks and capital initials. For an added exe the file stem replaces `canonicalName`. The player's name replaces the result in `name` only.
- Covers under `<assets>/<canonicalName>_assets/`: wide is `cover_landscape_image_large.png`, else `cover_landscape_image.jpg`; square is `cover_square_image.jpg`. `None` when no file is there.
- Added games come from `Player`; a file that is gone gives `FileMissing`. They never disappear by themselves.
- Sort by lower-case name, then key.

**`files.rs`** (folder `%LOCALAPPDATA%\OxiVR`)

- `Known { key, name, library, wide_cover, square_cover }`, read and written as `games.json` (`{"games":[...]}`). Only `--sync` writes it. It is a cache: a broken file counts as empty and is logged.
- `Player { names: BTreeMap<String, String>, added: Vec<Added { key, path }> }` as `player.json`. Only the window writes it. A missing file is empty data. A broken file is an error that the window shows; before the first write after that, rename the broken file to `player.broken.json`, so nothing is lost. The two other readers never take a broken file for an empty one: `--sync` stops before it writes anything (3.6), and the launcher refuses only added games (3.5).
- `pub fn replace(path: &Path, text: &str) -> io::Result<()>`: create the folder, write `<file>.<pid>.tmp` beside it, then `fs::rename`. Skip the write when the content is the same. UTF-8 without BOM.
- `pub const SYNC_LOG: &str = "oxivr-sync.log"` and

  ```rust
  /// The log that helps the player most. `logs` are names with their times, in any order.
  pub fn log_to_show(logs: Vec<(String, SystemTime)>, own: &str, sync_failed: bool,
      has_error: impl Fn(&str) -> bool) -> Option<String>
  ```

  1. After a failed `--sync` it is `SYNC_LOG`, when it is there. Otherwise that file never counts.
  2. Logs of the window itself (`own`, its exe stem) never count.
  3. Of the rest the newest wins, but a log of `oxivr-launch` counts only when `has_error` says so. The launcher writes the exit code after the game has ended; without this rule its short log would hide the log of the game.

  A log belongs to a program only when its name is exactly `<stem>-<digits>.log`. A test of the start of the name is wrong: in the package our own stem is `oxivr`, and `oxivr-launch-…` starts with it.

**`steamvr.rs`**

- `pub fn runtime_folder(vrpath: &str) -> Option<PathBuf>`: first text in the array `runtime`.
- `pub fn manifest(games: &[Game], launcher: &Path, own: &Path) -> String` with `source` = `oxivr`. Each game gets `app_key`, `launch_type: "binary"`, `binary_path_windows` (the launcher), `arguments: "--game <key>"`, `strings.en_us.name`, `image_path` (wide cover) and `image_path_capsule` (square cover) when they exist. Absolute paths, only backslashes. Never a library id, exe or parameter of the game.
- The last entry is `oxivr.sync`: our own program with `--sync`, `is_dashboard_overlay: true`, `is_internal: true`, name `OxiVR`. SteamVR starts only overlay entries by itself [D]. The program draws no overlay and ends at once.
- All listed games are written, whatever their state. A start then gives the clear message.

**`texts.rs`**

- `pub enum Language { Polish, English }` with `pub fn of(id: u16) -> Self` (primary language `0x15` is Polish) and `fn pick`.
- `pub enum Problem { NotListed, Away, Updating, FileMissing, Not64Bit, NotAProgram, NeedsAdministrator, Blocked, Incomplete, Windows, Running }` with `pub fn text(&self, game: &str, language) -> String`. Two or three short sentences each: what happened, what the player can do.
  - `Blocked` must be true for both places of decision 7: OxiVR could not get into the game; the game itself or an antivirus program does not allow it; OxiVR bypasses no protection, so for now the game does not work with it; if its window is open, it can be closed. It names `gry-nieobslugiwane.md` beside the program.
  - `Running` says that the game is already starting or running.
- `Facts { steamvr: SteamVr { Missing, Stopped, Running }, runtime: Runtime { None, SteamVr, Other(String) }, meta: Meta { Missing, Stopped, Running }, sync: Sync { Done, Waiting, Failed } }` and `pub fn state_lines(&Facts, Language) -> [String; 3]`. SteamVR stopped: "installed, not running", and that the list there is refreshed at its next start. SteamVR running with `Waiting`: OxiVR is still connecting to it, the games appear after that. `Failed`: the games could not be entered, the reason is in the log below. Meta stopped: "the game may refuse to start". Never call that a fault.
- State names for the list, all labels of the window, and the texts for the empty list, the file dialog and the message boxes.

Unit tests here run on Linux with made-up folders under the temp folder. Cover at least:

- a mini file with thousands of entries in `files`; both slashes; null, missing and wrong types; BOM; broken JSON with and without a last good entry; `..`, drive and stream names in `launchFile`
- DLC, core, third-party and assets files
- a game removed, moved, updated to another exe name, and present in two libraries
- a library that is away and comes back; a game renamed by the player
- a known game whose manifest now has `launchFile` = `..\x.exe`: not listed, and not as `Updating`
- keys with odd characters and 200 characters; `ż`, Cyrillic and Chinese folder names
- the manifest read back as JSON; both languages for every `Problem` and every `Facts` value (no empty text, languages differ)
- the log: a game's log before a newer launcher log without an error; a launcher log with an error before an older game log; own stem `oxivr` beside `oxivr-launch-1.log` and `oxivr-testgame-1.log`; the sync log only after a failure; no log at all

### 3.2 Manifest and build scripts

`crates/oxivr-library/oxivr.manifest`: `asInvoker`, ComCtl32 6.0, `PerMonitorV2`, Windows 10/11 compatibility id, and `consoleAllocationPolicy` = `detached` (namespace `http://schemas.microsoft.com/SMI/2024/WindowsSettings`). The GUI program ignores the last one.

`build.rs` of `oxivr-launch` and `oxivr-app`: only when `CARGO_CFG_TARGET_ENV` is `msvc`, print `cargo:rustc-link-arg-bins=/MANIFEST:EMBED` and `/MANIFESTINPUT:<absolute path>`, plus `rerun-if-changed`. The gnu build is only a check and goes without, and so do the unit test programs. So do not import anything that may exist only in ComCtl32 6, such as `TaskDialogIndirect` or `SetWindowSubclass`; otherwise those programs do not start.

U1 creates the crates `oxivr-app` and `oxivr-testopenvr` with an empty `main` and an empty library, and the new dependency of `oxivr-launch`. Until later units use them, Cargo prints "unused dependency" warnings. They do not fail `clippy -D warnings` [H].

### 3.3 Core and DLL

- `oxivr_core::log`: move `write_file`, `open` and `line` out of `crates/oxivr/src/log.rs`, with a public `folder()`. The file handle becomes a static of the module, so that `pub fn use_file(name: &str)` can create that file empty and take it for all lines of this process; it must be called before the first line. Without it the name stays `<exe name>-<pid>.log`. The DLL's module keeps the callback and re-exports `write_file`; every caller stays as it is. The panic rule stays: a log that cannot be written is ignored.
- `oxivr_core::names`, with tests:
  - `pub fn game_job(volume: u32, file: u64) -> String` = `Local\OxiVR-game-<8 hex>-<16 hex>`
  - `pub fn blocked_event(job: &str) -> String` = `<job>-blocked`
  - `pub const GAME_JOB: &str = "OXIVR_GAME"`, `pub const GAME_FOLDER: &str = "OXIVR_GAME_FOLDER"`
  - `pub fn in_folder(exe: &Path, folder: &Path) -> bool`: both through `fs::canonicalize`, each keeps its plain path when that fails (volume without a letter), then `starts_with`. So two spellings of one path compare equal. Test on Linux with a symbolic link, a sibling with the same start of the name (`Game` and `Game 2`) and a missing file.
- `oxivr_inject::image_path(process: HANDLE) -> Result<PathBuf>`: the query from `file_name` in `swap.rs`; `file_name` then uses it and keeps its test.
- `swap.rs`:
  - `hold_game()` at the end of `attach`. When `GAME_JOB` and `GAME_FOLDER` are set and `in_folder(current_exe, folder)`, call `OpenJobObjectW(JOB_OBJECT_QUERY, false, name)` and never close it. A failure is logged and does not fail the swap.
  - A static `AtomicBool` `HAS_LIBOVR`, set in the hook `load_library` where the game gets OxiVR.
  - `tell_blocked(child: HANDLE)`: called in both branches of `follow` that log "it runs without OxiVR", before the child is resumed. It does nothing when the variables are missing, when `HAS_LIBOVR` is set, or when the child's image is not `in_folder`. Otherwise it opens `blocked_event(job)` with `EVENT_MODIFY_STATE` and sets it. A failure is logged. The child still runs, as today. A 32-bit child, a debugged one and one of the runtime are not "blocked". Keep this inside the part of `follow` that saves the last Windows error.
  - `tell_launcher` closes the event after setting it. Until now it stayed open because the launcher looked for it; `inject` holds its own handle and is the only reader left. Correct the comments that say otherwise: here, at `ready_event` in `names.rs`, and at `CreateEventW` in `oxivr-inject`.

### 3.4 Windows half of `oxivr-library`

**`system.rs`** (each function returns the Windows error, none hides it)

- `registry_text(root, key, value, view)` with `RegGetValueW`, only `REG_SZ`.
- `libraries() -> Result<(Vec<Library>, Vec<String>), String>`: subkeys of `HKCU\Software\Oculus VR, LLC\Oculus\Libraries`. A missing key is an empty list. For each: `Path`, resolved with `GetVolumePathNamesForVolumeNameW` (volume with trailing backslash, grow on `ERROR_MORE_DATA`, first name of the list). An empty list or an unknown volume gives `root: None`. `OriginalPath` is used only when `Path` is missing. A library whose entry cannot be read gets `root: None` and a line in the second list, so the others keep working.
- `base()`: `Base` from HKLM, 32-bit view. `assets(base)`: `CoreData\Software\StoreAssets`.
- `describe(&Path) -> Program`: product name from the version resource (`\VarFileInfo\Translation`, then `ProductName`), and `GetBinaryTypeW`. When the exe has RCDATA 201, that is the path of the real exe beside it: take the product of that one, unless it is empty or equal to the product of the bootstrap. Load with `LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE` and free at once. `is_32_bit` is true only when Windows says so; an error leaves it false, and the launcher judges at the start.
- `file_id(&Path) -> Result<(u32, u64)>` with `GetFileInformationByHandle`; it also works on exFAT. Comment: `shortcut:` 64-bit ids may repeat on ReFS, use `FileIdInfo` if that ever happens.
- `program_runs(name)` with ToolHelp, only our session. Used for `vrserver.exe`.
- The system part of `Facts` (all but `sync`): SteamVR is installed when `<runtime>\bin\vrclient_x64.dll` exists. The active runtime is `XR_RUNTIME_JSON`, else `ActiveRuntime` in the 64-bit view of HKLM. It is SteamVR when the folder of that file is the runtime folder (compare canonical paths). Meta is installed when `Base` and `Support\oculus-runtime` exist, and runs when the service `OVRService` runs (`SERVICE_QUERY_STATUS` only).
- `language()` with `GetUserDefaultUILanguage`; `data_folder()` from the variable `LOCALAPPDATA`, as the log does.

**`openvr.rs`**

- `SteamVr::connect() -> Result<Connection, String>` with `enum Connection { Ready(SteamVr), NotYet(String) }`:
  1. Find the runtime folder. No `openvrpaths.vrpath` or no folder: `NotYet` ("SteamVR is not installed").
  2. Load `bin\win64\openvr_api.dll` by full path with `LOAD_WITH_ALTERED_SEARCH_PATH`. A failure is `Err`.
  3. `VR_InitInternal2(&mut error, 3, null)` (Background: never starts SteamVR). **Every** error is `NotYet` with its number: 121 means that SteamVR does not run, and a SteamVR that is just starting gives others, such as 300, 301 or 308. No list of good and bad numbers.
  4. `VR_GetGenericInterface("FnTable:IVRApplications_008")`. A refusal is `Err`.

  `Drop` calls `VR_ShutdownInternal`.
- The function table is a `#[repr(C)]` struct with `usize` fillers and compile-time `offset_of!` checks for the indices in section 0. The functions are `extern "system"`; `bool` is one byte.
- `register(&self, manifest: &Path)`: Add with `bTemporary` false, then auto-launch for `oxivr.sync`. `cancel(&self, key)`.
- Before loading, refuse when `TokenElevationType` is `TokenElevationTypeFull`. An ordinary program can write `openvrpaths.vrpath`, so a process elevated through UAC must not load a library named there. Without UAC there is no such border.

Windows unit tests: a known registry text; `C:\` through its volume name and back; product name of a system DLL; RCDATA 201 written into a copy of the test program with `UpdateResourceW`; `file_id` equal for two spellings; `program_runs` for the test's own exe name.

### 3.5 Launcher

`oxivr-launch.exe <game.exe> [arguments]` stays as it is for the caller. New: `oxivr-launch.exe --game <key>`.

1. `--game`: load `Known` and `Player`, scan with `|_| Program::default()` (no exe is opened), and find the key. The name for messages is the player's, else the known one, else the found one. Every state except `Ready` ends with its `Problem`. A broken `player.json` is logged; keys of `oxivr.game.` go on with empty data, and only keys of `oxivr.added.` are refused with a message. This resolves the game anew at each start, so an old SteamVR entry still finds a moved or updated game. The folder of the game is `Game::folder`; for a typed path it is the folder of the exe.
2. For `--game` remove `SteamAppId` and `SteamGameId` from the environment. If `STEAMVR_APPKEY` equals the key, SteamVR started us; note it in the log. Otherwise, set it when `vrserver.exe` runs and remove it when not.
3. Make the job with the name from `file_id` before the process exists (`SetLastError(0)`, then `CreateJobObjectW`). `ERROR_ALREADY_EXISTS` or access denied means the game runs. Then look in the game's processes of that job (step 6) for a visible top-level window without an owner (`EnumWindows`), restore it if minimised, and call `SetForegroundWindow`. Without such a window give `Problem::Running` as information. Close the job **before** the message box: an open box must not keep the name alive after the game has ended. Exit code 0. No second process is started in any case.
4. Create the event `blocked_event(job)` (manual reset, not set). Set `GAME_JOB` and `GAME_FOLDER` in the environment, always both, so a launcher that SteamVR started inside another game's process tree does not pass on old values. Then the existing path: suspended process, `inject`, job, resume. Arguments of a library game are the raw `launchParameters` behind the quoted exe. The working folder stays the folder of the exe. A failure of `inject` is `Problem::Blocked`.
5. Waiting: `wait_for_end` waits with `WaitForMultipleObjects` for the event and the process, **the event first**: a starter sets it before it resumes the child, so also a starter that ends at once is seen. When it is set, log "a program of the game runs without OxiVR; the reason is in the log of the program that started it", tell the player once, and go on waiting for the process alone.
   - With `--game` the message box runs in a thread of its own (`thread::Builder`, a failure is logged), because the game runs and the launcher must see its end. With a typed path the text goes to stderr.
   - At the end: read the exit code, close the job, do step 8 if it applies, then join that thread. An open box never blocks a new start.
6. `wait_for_children` counts every process of the job whose image is `in_folder` of the game, with or without OxiVR. Open it with `PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION` and ask `oxivr_inject::image_path`; one that cannot be opened does not count. This replaces `open_with_oxivr`. A process is in the job from its creation, so no child is missed after its parent has ended. The refused game of step 5 is thereby also guarded against a second start.
7. Errors before the resume are failed starts. Errors after it go only to the log, because the game did run. The event of step 5 is not an error of the launcher.
8. A failed or refused start through SteamVR leaves SteamVR waiting [3]. When SteamVR started us, connect once, `cancel(key)`, disconnect: after a failed start, after `Running`, and at the end of a game that had the event of step 5. `NotYet` and a failure go to the log.
9. Order at a failed start: end the process, close the job, log the reason, step 8, then the message. With `--game`: `MessageBoxW` with the plain text and the log path, `MB_ICONERROR` (`MB_ICONINFORMATION` for `Running`), `MB_SETFOREGROUND | MB_TOPMOST`. With a path: text and reason to stderr. Exit code 1.

The log file is `oxivr-launch-<pid>.log`: key and exe at the start, whether SteamVR gave a key, the exit code at the end. Failures use `LOG_ERROR`, so `log_to_show` finds them. Never the game's arguments: they can hold login data.

`set_var` and `remove_var` are `unsafe` in this edition; the launcher has only one thread until the message of step 5, say so in the SAFETY line.

### 3.6 `--sync`

`oxivr-app.exe --sync`: take the named mutex `Local\OxiVR-sync` (wait at most `STALL_LIMIT`; an abandoned one counts as taken). Then `log::use_file(SYNC_LOG)`, load both files. A broken `player.json` ends the run here with 1 and the reason in the log: with empty data in its place, SteamVR would forget the added games and the player's names. Then scan with `describe`, `replace` `games.json` and `oxivr.vrmanifest`, then connect and register. One line in the log with the number of games, one per problem, one with the result. When the mutex does not come in time, the line goes into the usual log with the pid, because the other run owns `SYNC_LOG`.

Exit codes:

- 0: registered.
- 2: no connection to SteamVR (`NotYet`), with the number in the log. The files are fresh, and SteamVR reads a known manifest at its start. The same code is for `ERROR_SHARING_VIOLATION` and `ERROR_ACCESS_DENIED` from the last rename of a file: SteamVR or an antivirus program reads it at this moment, and the next pass of the window tries again.
- 1: failure with the reason in the log: a broken `player.json`, a file that cannot be written for another reason, SteamVR's library that cannot be loaded, a refused interface, a refused Add or auto-launch.

No message box: nobody asked for this run. The manifest is always present once written, because SteamVR forgets a manifest that is missing at its start [O].

### 3.7 The window

**`main.rs`**: `#![windows_subsystem = "windows"]`. `--sync` or no argument; anything else is an error in the log and a message. The window takes the mutex `Local\OxiVR-window`; a second start finds the class `OxiVR` with `FindWindowW`, restores it and brings it to the front, then ends with 0.

**`worker.rs`**: one thread owns `Scanner`, `Player` and the sync state, so no data is held twice.

- Commands over `mpsc`: `Rename(key, text)`, `Add(PathBuf)`, `Remove(key)`, `PictureSize(u32)`. The loop applies all waiting commands, makes a pass, posts a `Box<View>` with `WM_APP`, then `recv_timeout(2 s)`. When the sender is gone it has applied everything and ends; the window joins it on close, so the last rename is not lost. If posting fails, free the box.
- The 2 s are a check of the real folders. Directory notifications can overflow, need a full pass anyway [D], and an open handle can block "safely remove" [I].
- A pass: read `games.json` again (so a game that was found in this session becomes "away" and does not vanish when its disk goes), libraries, scan, facts, log. The log: list the log folder, take each time with `fs::metadata(path)` (the times of the folder listing are old while a file is open), ask `log_to_show`, show the last 64 KB.
- `View { rows, images, lines: [String; 3], log_name, log, error }`; `rows` and `images` only when something changed. `images` is a finished `HIMAGELIST`; ownership moves with the box.
- `--sync` runs as a child process: on the first pass, whenever the list changed, whenever SteamVR turns to running, and on the next pass while SteamVR runs and the last result was 2. Never two at once; each pass only asks `try_wait`. After result 1 it runs again only on the next change or the next start of SteamVR. `Facts::sync` is `Failed` after 1, `Waiting` after 2 while SteamVR runs, else `Done`. The window writes a changed result once to its own log.
- `Add`: `GetBinaryTypeW` must say 64-bit, and `file_id` must differ from every listed exe; otherwise `error`. `Rename` with an empty text goes back to the found name. `Remove` works only for added games and also drops their name.
- Problems of a scan are logged once, when their text changes.

**`pictures.rs`**: WIC decoder, `IWICBitmapScaler` with Fant into a square (keep the aspect ratio, transparent rest), converter to 32bppPBGRA, DIB section, `ImageList_Add`. Without a cover or with a broken one: `SHDefExtractIconW` on the exe, else the Windows program icon. A cache by path, stamp and size.

**`window.rs`**: plain controls, all texts from `texts.rs`.

- From the top: three state lines; label and list view (`LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_EDITLABELS | LVS_NOCOLUMNHEADER`, full row, double buffer, theme `Explorer`) with a 64 px picture and name, and a state column; buttons Start, Add game, Rename, Remove; label with the log's file name, read-only edit with the log, button Open log folder.
- 12 px margins and 8 px gaps at 96 DPI, scaled. Buttons at least 88 x 28, wider when the text needs it. System colours only, `COLOR_WINDOW` as background, message font from `SystemParametersInfoForDpi`. Starts at 760 x 640, minimum 560 x 420. The list takes the free height, the log about a quarter.
- `WM_DPICHANGED`: take the given rectangle, make a new font, ask the worker for pictures in the new size.
- Keyboard: `WS_TABSTOP` on all controls, access keys in the button texts. Start has the id `IDOK`, so Enter starts. F2 renames, Delete removes an added game after a question. Each label stands directly before its control, so screen readers read it as the name. The message loop asks in this order:
  1. `WM_KEYDOWN` for the log field: Tab moves the focus with `GetNextDlgTabItem` (backwards with Shift) and Esc does nothing. The control never sees these two; otherwise Tab would be stuck in it and Esc would close the window (section 0).
  2. While the list view edits a name (`LVM_GETEDITCONTROL` is not 0), no `IsDialogMessageW`, so Enter and Esc reach that edit field.
  3. Otherwise `IsDialogMessageW`. The window ignores `IDCANCEL`, so Esc never closes it.
- Renaming uses the list view's own edit field. `LVN_BEGINLABELEDITW` is refused unless F2 or the button asked for it, so a slow double click does not rename. New rows that arrive during an edit wait until it ends.
- New rows keep the selection by key, the focus and the scroll position. An empty list shows its hint through `LVN_GETEMPTYMARKUP`.
- Start (button, Enter, double click through `LVN_ITEMACTIVATE`): run `oxivr-launch.exe --game <key>` from our own folder with `CREATE_NO_WINDOW`, then `AllowSetForegroundWindow` for it. Keep the `Child`; while it lives the row says "started from this window" and Start is off for that row (decision 13). That is comfort only, the guard is the job. A launcher that cannot be started gives a message. Errors of the start itself come from the launcher, so they show once.
- Start is allowed for every state except "started from this window"; the launcher explains what is wrong.
- Add uses `IFileOpenDialog` with `FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR` and `*.exe`.
- The log edit is changed only when its text changed and then scrolled to the end. The folder opens with `ShellExecuteW`.

### 3.8 Test tools

- `oxivr-testopenvr` builds `oxivr_testopenvr.dll` with the exports `VR_InitInternal2`, `VR_ShutdownInternal`, `VR_GetGenericInterface`. It appends one line per call to the file in `OXIVR_TEST_OPENVR`: name, arguments, and `STEAMVR_APPKEY`. The table has all places of the interface; those we do not use write `unexpected` and abort. `OXIVR_TEST_OPENVR_MODE`: `off` gives 121; `late` gives 301 while the file holds fewer than two earlier `VR_InitInternal2` lines and then works (each `--sync` is a new process, so the file is the memory); `refuse` makes Add return 107; `old` refuses the interface.
- `oxivr-testgame --plain`: no LibOVR at all. A visible window with the title `oxivr-plain <pid>` that runs until it is closed, exit code 0. New `Mode::Plain` in `options` with a parser test; `main` handles it after `--starts` and before `start`, because `play` loads LibOVR. So `--plain --starts 1` is such a game behind a starter that ends at once. The window goes into `plain.rs`.
- `oxivr-testgame --hide <file>`: the last starter (`n == 1`) renames the file to `<file>.hidden` before it starts the game. Windows lets a loaded DLL be renamed. With `oxivr.dll` as the file, OxiVR is in the starter and cannot get into the game: exactly the case of a game that refuses it behind a starter. Parser test.
- `starts::next` leaves `C:\Windows\System32\PING.EXE` running instead of the one in `SysWOW64`. So it is a 64-bit program from another folder that gets OxiVR, like a browser. The 32-bit case stays covered by the 32-bit `cmd.exe`.

### 3.9 End-to-end tests

`library.rs` has a `Sandbox`: `LOCALAPPDATA` pointing into the folder of the run under `e2e\runs`, a made-up `openvr\openvrpaths.vrpath`, a runtime folder with the stand-in as `bin\win64\openvr_api.dll` and an empty `bin\vrclient_x64.dll`, and made-up libraries. Everything big (libraries with copies of the test game, the VHD, copied programs) lies under `e2e\library\<test>`, because `e2e\runs` is uploaded whole; `runs` keeps only logs, JSON files and `window.bmp`. Library registry keys must be real: `HKCU\...\Libraries`. The sandbox therefore panics unless `GITHUB_ACTIONS` is `true`, removes its keys when dropped, and the module runs with one thread. The made-up `StoreAssets` lie under the `Base` that `setup-windows.ps1` has set.

All tests are `#[ignore]` like the others:

| Test | What it proves |
|---|---|
| `library::finds_games_and_registers` | Two libraries through `\\?\Volume{...}` paths, one in `żółć 测试`; names, covers, `--game` arguments; Add got an absolute path, auto-launch on; DLC, core and third-party files left out |
| `library::follows_the_disk` | A VHD made with `diskpart`: found; without a letter and detached: entry stays, start says the disk is away; attached again: ready. Then a game moved between libraries, updated to another exe name, and removed |
| `library::locked_manifest_keeps_the_game` | Test opens the manifest without sharing: the game stays; afterwards it is read again; no handle of ours blocks renaming the game folder while the window runs |
| `library::steamvr_answers` | Modes `off` (exit 2, files written), `refuse` and `old` (exit 1, reason in `oxivr-sync.log`) |
| `library::broken_player_file_changes_nothing` | `--sync` with a broken `player.json` ends with 1 and leaves `games.json` and `oxivr.vrmanifest` as they are; a library game still starts, an added one is refused with a message |
| `library::registers_a_starting_steamvr` | The window is open without SteamVR; then `vrserver.exe` appears (a copy of the test game with `--plain`) and the stand-in is in the mode `late`: after two failed connects Add and auto-launch arrive without any click, the state line says "connecting" and then no longer, and the log folder holds one sync log |
| `library::library_game_gets_the_swap` | `launchParameters` with quotes and blanks arrive unchanged; the report names `oxivr.dll` |
| `library::game_without_libovr` | `--plain` runs with `oxivr.dll` loaded in its process. There is no log of the game, or one without a line about loading LibOVR: the DLL is there and does nothing |
| `library::one_running_copy` | Two `--game` starts at the same time and one by path: one game window. A start that finds no window yet shows the `Running` box, so the test closes such a box whenever it appears and only then checks that all exit codes are 0. Then the launcher alone is killed: a new start still makes no second copy. After closing the window a start works again |
| `library::other_programs_do_not_block` | `--plain --starts 1` by path, the same folder rule as for an added game: the window is closed, the launcher ends, `PING.EXE` still runs with OxiVR in it, and a new start opens a new window. The test ends `PING.EXE` |
| `library::failed_starts_are_shown` | Unknown key, missing exe, 32-bit exe, and a blocked first process: copied programs with `oxivr_testopenvr.dll` in the place of `oxivr.dll`, a valid DLL that never reports ready, so no Windows box and no time limit is involved. Text of the message box, reason in the log, no process left; with `STEAMVR_APPKEY` set also init, cancel, shutdown at the stand-in, before the message |
| `library::blocked_behind_a_starter` | `--plain --starts 1 --hide <oxivr.dll of the copied programs>` as `launchParameters`, with `STEAMVR_APPKEY`: the game's window is open and the `Blocked` box is there at the same time; the launcher's log and the starter's log ("it runs without OxiVR") say why; the test gives `oxivr.dll` its name back, and a second start of the same exe by path ends with 0, makes no second copy, and its log says that the game already runs. Without the renaming the launcher would stop at the missing DLL and never ask for the job. After closing the game with the box still open the job is gone, and the stand-in has got the cancel |
| `library::state_display` | First deletes `e2e\Oculus\Support\oculus-runtime`, which `Decoy::new` of the earlier `swap::` tests leaves behind and the later ones make again. SteamVR missing, installed, running (a copy of the test game named `vrserver.exe`); runtime none, other, SteamVR; Meta missing and stopped |
| `library::window` | The game is `--plain --starts 1`: the starter writes a log, and the window of the game stays open. Rows, state and picture; Start opens the game and the row says "started from this window"; rename, add through the file dialog, remove, all kept after a restart; Start of the added game reaches it (launcher's log with key and exit code); a second start of the window ends and leaves one window; a new game appears without a click; the log field shows the game's log and not the launcher's; saves `window.bmp` |
| `library::keyboard` | Tab until the focus has gone round all controls, including the log, and back to the list; the same backwards is not needed. Esc in the log and in the list: the window still exists. F2, new text, Enter: renamed; F2, Esc: unchanged |

`screen.rs`: find a top-level window by process and class; UI Automation through `CUIAutomation` for names, selection, `Invoke` and `Value` (the file dialog's field has the automation id `1148`, its button `1`); read and close a message box (class `#32770`); a key press as `PostMessageW(WM_KEYDOWN)` to the focused control that `GetGUIThreadInfo` names, which passes through the program's own message loop; `PrintWindow` with `PW_RENDERFULLCONTENT` into a BMP. No test sleeps for a fixed time: every wait looks for the real signal (a window, a file, a line, the end of a process) every 20 ms with a limit and names what was missing, like `Program::wait`. UI Automation also shows that a screen reader can read the window.

In `main.rs`:

- `no_vc_runtime_needed` also checks `oxivr-app.exe`.
- `follows_children` keeps its checks; the comment about the program left running now says that it is not from the game's folder.
- a function like `with_stand_in` that gives an empty folder under `e2e\library`, through the existing `clean`.

### 3.10 CI

In the job `windows`, after the swap tests:

1. `cargo test -p oxivr-testgame --test e2e -- --ignored --test-threads=1 library::`
2. With `if: always()`: turn `target/debug/e2e/runs/window/window.bmp` into a PNG with `System.Drawing` when it exists, and upload it as the artifact `window`.
3. Package: make the folder `package` with `oxivr-app.exe` as `oxivr.exe`, `oxivr-launch.exe`, `oxivr.dll`, `openxr_loader.dll`, `oxivr-testgame.exe` and `docs/gry-nieobslugiwane.md`; upload that folder as the artifact `oxivr`.

The job `graphics` and the artifact `e2e-programs` stay as they are.

### 3.11 Documents

- `docs/plan-etap-6.md`: this plan, with section 7 for M7.
- `docs/biblioteki-gier.md` (English, like `zachowanie-libovr.md`): registry, folders, manifest fields, what Meta's app changes and in which order, locking, covers, SteamVR manifest and app keys, with the marks. No location of private files, no code of others.
- `docs/gry-nieobslugiwane.md` (Polish): what the list is for, the empty table (game, version, what happens, date, proof), and the rule. A game gets on it when it does not start or closes itself with OxiVR on two machines, starts with Meta's own software, and the log shows that OxiVR could not enter or that the game ended right after it. The game's own message counts as proof. OxiVR never bypasses a protection. The program does not read this list. A game leaves it when a new version works.
- `docs/opis.md`, plainly:
  1. Meta stores no title for store games in files we may read, so some names are odd and the player can change them.
  2. SteamVR shows no cover for such entries on the Steam Frame, as another project measured; we cannot change that.
  3. A hidden SteamVR entry runs OxiVR for a moment at each SteamVR start. The window must be opened once while SteamVR runs; changes show at the latest after the next SteamVR start.
  4. Games without LibOVR start the same way; our library is in the process and does nothing, because the use of LibOVR cannot be known before the start.
  5. OpenVR also names the running game and clears a failed start. In the game only OpenXR is used.
  6. "One copy" holds for starts through OxiVR, not for the Meta app or Explorer.
  7. The list of unsupported games is a document; the message appears when the swap fails, also when a starter program came first. In that case the game may run without the swap.
  8. After quitting a game started from the SteamVR library, SteamVR may close.
- `docs/plan-etap-1.md`, row M6: replace "without `oxivr.dll` in its process" by "in which the swap does nothing".
- `docs/lista-zachowan.md`: a section on the game list, the start and SteamVR that names the tests above and the pure ones; adjust its title sentence. `every_behaviour_names_its_tests` checks the names.
- `docs/roznice-oxivr.md`: "Stan: etap 6" and the link; no new difference.
- `README.md`: stage 6 of 8; the new crates; "Jak używać" in short steps (unpack to a folder that stays, start SteamVR, open `oxivr.exe`, check the state, start; add, rename, where the log is); the development name `oxivr-app.exe`; the console window on Windows older than 24H2; "Próba listy gier" with the list from section 4; the new documents. In "Uruchamianie gry" two texts become wrong and are replaced:
  - `oxivr-launch.exe` waits for the programs from the game's folder, no longer for every program with OxiVR;
  - the browser line: a program from another folder, such as a browser, keeps neither the launcher waiting nor a new start of the game from working.

  Run the humanizer over Polish prose.

## 4. Verification

On the Linux host, for every unit:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

After U2 and U7 also `bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll`: the DLL still has all its exports.

The Linux host cannot run Windows programs, so code that is only for Windows is read twice against the documentation.

In GitHub Actions: `linux`, `windows` with `swap::`, `library::` and `xr::`, and the three `graphics` jobs are green. Look at the artifact `window`: nothing cut off, covers there, text readable.

| Defect kind of the old program | Test |
|---|---|
| Stale entry after a move or update; library id or exe frozen in SteamVR's entry | `follows_the_disk`, `finds_games_and_registers` |
| The same game twice; overlapping scans | pure scan tests, `one_running_copy` |
| Second start after a refused or slow first one; no single-instance guard | `one_running_copy`, `window` |
| A start refused although the game has ended | `other_programs_do_not_block`, `blocked_behind_a_starter` |
| Cut or changed command line; ANSI paths | `library_game_gets_the_swap`, `finds_games_and_registers` |
| Failure reported as success or not at all; hidden behind other windows | `failed_starts_are_shown`, `blocked_behind_a_starter` |
| A registration that fails once and is never tried again | `registers_a_starting_steamvr` |
| Library on another disk refused | `follows_the_disk` |
| Names, exe names or parameters of games in the code | review: no game name outside docs and tests |

For a person with Windows and a headset, package `oxivr`:

1. Open the window first, then start SteamVR. The games appear in the SteamVR library without a click; note names and covers.
2. Start one game from the SteamVR library and one from the window. In `<Steam>\logs\vrserver.txt` both have an `oxivr.game.` key.
3. Double-click a game, then start it again from the SteamVR library: one copy.
4. Start a game that does not use LibOVR.
5. Rename the exe of a game, start it from the SteamVR library, read the message on the desktop, rename it back and start again: SteamVR must not be stuck.
6. Quit a game from the SteamVR menu and note whether SteamVR closes too.
7. Close SteamVR and look at the state in the window; switch off the Meta service and look again.
8. Restart SteamVR after installing or removing a game without opening the window: the list there is right.

## 5. Risks

- **SteamVR's real behaviour** is known from strings, headers and other projects. The stand-in proves only our calls. The checks for a person cover the app key, the release of a failed start, refresh and covers.
- **A game that starts and ends by itself before it connects to SteamVR** may leave SteamVR waiting for it, because the launcher cannot see whether a connection was made. If check 5 or normal use shows this, release SteamVR after every start that it made.
- **A helper program of the game that refuses OxiVR** before the game has loaded LibOVR gives the `Blocked` message although the game works. The message is shown once and stops nothing. The log names the program.
- **The guard has two limits.** A starter in a subfolder that starts the game in a sibling folder and then ends is not covered for added games and typed paths; choosing the exe in the upper folder avoids it. A refused game (`Blocked`) is guarded only while the launcher lives, because no DLL of ours is in it.
- **A helper from the game's own folder that outlives the game**, such as an open crash report, counts as the game until it is closed. Its window comes to the front at the next start, so the player sees the reason.
- **A SteamVR that runs but never accepts a connection** makes the open window start one short `--sync` per pass. The state line says that it is still connecting, and one log file is rewritten.
- **UI Automation or the file dialog may behave differently on `windows-2022`** [I]. If a control does not answer, use its window message in `screen.rs`; do not weaken what is checked.
- **The runner's token.** If it is the elevated half of a split token after all, `--sync` refuses to load the stand-in and `finds_games_and_registers` names that reason. Then test as a normal user; do not remove the check.
- **`diskpart`** takes some seconds. If the runner refuses it, that test fails visibly; do not skip it.
- **A console window** flashes at a start from SteamVR on Windows 11 before 24H2. The Windows Server 2022 runner cannot show the policy; a person sees it in check 2.
- **An error message shows on the desktop, not in the headset.** OxiVR has no overlay on purpose; SteamVR goes back to its library, and the player sees the message in the desktop view.
- **A game that writes no log** leaves the log of an earlier game in the window. The label above it shows the file name.
- **Moving the unpacked folder** leaves dead entries in SteamVR until the window is opened from the new place.
- **Log files add up**, one more per start of a game. Not new, only more; cleaning is left out.

## 6. Units

### U1: pure rules and crate skeletons
- goal: `oxivr-library` with section 3.1 and the manifest file of 3.2, all tested on Linux; workspace features and dependencies; empty crates `oxivr-app` (binary `oxivr-app`, no `build.rs` yet) and `oxivr-testopenvr` (library `oxivr_testopenvr`, `cdylib`) with their final dependencies; the dependency of `oxivr-launch` on `oxivr-library`. All changes to `Cargo.lock` of this milestone are here.
- files: `Cargo.toml`, `Cargo.lock`, `crates/oxivr-library/Cargo.toml`, `crates/oxivr-library/oxivr.manifest`, `crates/oxivr-library/src/lib.rs`, `crates/oxivr-library/src/manifest.rs`, `crates/oxivr-library/src/games.rs`, `crates/oxivr-library/src/files.rs`, `crates/oxivr-library/src/steamvr.rs`, `crates/oxivr-library/src/texts.rs`, `crates/oxivr-app/Cargo.toml`, `crates/oxivr-app/src/main.rs`, `crates/oxivr-testopenvr/Cargo.toml`, `crates/oxivr-testopenvr/src/lib.rs`, `crates/oxivr-launch/Cargo.toml`
- dependsOn: none

### U2: shared log, game job and blocked signal in the DLL
- goal: section 3.3 with unit tests for the new names and `in_folder`; all existing tests unchanged. No new dependency. Until U4 the old launcher no longer waits for children of the game; only the end-to-end tests in CI see that, and all units land in one push.
- files: `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/log.rs`, `crates/oxivr-core/src/names.rs`, `crates/oxivr-inject/src/lib.rs`, `crates/oxivr/src/log.rs`, `crates/oxivr/src/swap.rs`
- dependsOn: none

### U3: Windows half of the library crate
- goal: section 3.4 with its Windows unit tests (built here, run in CI).
- files: `crates/oxivr-library/src/lib.rs`, `crates/oxivr-library/src/system.rs`, `crates/oxivr-library/src/openvr.rs`
- dependsOn: U1, U2

### U4: launcher
- goal: section 3.5 and its part of 3.2.
- files: `crates/oxivr-launch/build.rs`, `crates/oxivr-launch/src/main.rs`
- dependsOn: U2, U3

### U5: window and `--sync`
- goal: sections 3.6 and 3.7 and their part of 3.2. It knows the launcher only by its command line (`--game <key>`).
- files: `crates/oxivr-app/build.rs`, `crates/oxivr-app/src/main.rs`, `crates/oxivr-app/src/sync.rs`, `crates/oxivr-app/src/worker.rs`, `crates/oxivr-app/src/window.rs`, `crates/oxivr-app/src/pictures.rs`
- dependsOn: U2, U3

### U6: test tools
- goal: section 3.8 with parser tests for `--plain` and `--hide`.
- files: `crates/oxivr-testopenvr/src/lib.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/plain.rs`
- dependsOn: U1

### U7: end-to-end tests and CI
- goal: sections 3.9 and 3.10. The package step copies `docs/gry-nieobslugiwane.md` from U8; both land in the same push.
- files: `crates/oxivr-testgame/tests/e2e/main.rs`, `crates/oxivr-testgame/tests/e2e/library.rs`, `crates/oxivr-testgame/tests/e2e/screen.rs`, `.github/workflows/ci.yml`
- dependsOn: U4, U5, U6

### U8: documents
- goal: section 3.11; `cargo test -p oxivr-testgame --test checklist` passes with the new names.
- files: `docs/plan-etap-6.md`, `docs/biblioteki-gier.md`, `docs/gry-nieobslugiwane.md`, `docs/opis.md`, `docs/plan-etap-1.md`, `docs/lista-zachowan.md`, `docs/roznice-oxivr.md`, `README.md`
- dependsOn: U7

## 7. For M7: what must be undone

M6 has no installer. It works from an unpacked folder and leaves these traces, which the uninstaller must remove:

- The entries in SteamVR: auto-launch of `oxivr.sync` off, then `RemoveApplicationManifest` for `%LOCALAPPDATA%\OxiVR\oxivr.vrmanifest`. Both need a running SteamVR or a connection of the type Utility. Do this before the file is deleted.
- What SteamVR keeps for each entry: `<Steam>\config\vrappconfig\oxivr.*`.
- The folder `%LOCALAPPDATA%\OxiVR` with the logs, `games.json`, `player.json`, perhaps `player.broken.json`, and `oxivr.vrmanifest`.

M6 writes nothing into the registry, into the folders of games or into those of Meta's software.

M7 must not start `--sync` or the window elevated. The registry list of libraries and `%LOCALAPPDATA%` belong to one Windows user, and `--sync` refuses to load SteamVR's library in a process elevated through UAC.
