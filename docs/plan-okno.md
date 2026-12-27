# OxiVR: detailed plan for milestone 6b, the new window

Binding source: `docs/opis.md`. Milestone 6 with the list view, the launcher and `--sync` is on `main`; its plan is `docs/plan-etap-6.md`. Facts about the OpenXR runtimes, their clients and Meta's libraries are in `docs/biblioteki-gier.md`.

The look follows a page that the owner approved. "The design" means that page. It is not part of this repo, so everything that matters is written here: the table of measures in 3.5 and the deviations in 1.3.

"The trial" means small windows that were built with the library and run on GitHub Actions before this plan. The facts about `windows-reactor` 0.101 come from its source, from that of WinUI, and from the trial.

## 1. Approach

### 1.1 Overall

| Approach | Cost | Consequences |
|---|---|---|
| A. **Keep the worker thread and the launcher, replace only the window.** Named events beside the game's job carry the steps. The worker stays the only place that knows the state. The window is a `windows-reactor` component that draws a `View`. | `window.rs` new, `worker.rs` and `pictures.rs` changed, about 60 lines in the DLL, about 80 in the launcher | A game started from SteamVR shows its steps in the window too, because the names come from the exe. The launcher can die and the state stays, because OxiVR in the game holds the job and all events. |
| B. The launcher reports through a pipe on its stdout | Less code in the DLL's names | The game inherits that handle, so its own output lands in the pipe and the pipe never ends. Games started from SteamVR have no steps. The DLL needs a channel to the launcher anyway. |
| C. Move start, watch and kill from the launcher into the window's program | One program less to talk to | The SteamVR library needs the launcher in any case, so everything would exist twice. |

**Chosen: A.** It reuses the job, `GAME_JOB`, `blocked_event`, `hold_game`, the worker's two-second pass and `View`.

### 1.2 Decisions, each checked in the sources

1. **Lists of runtimes are a native `Flyout` with our rows; the menu of a game is a native `MenuFlyout`.** `MenuItem` of reactor 0.101 has only a text (`declaration.rs:725`), and the drop-down needs the Windows mark, the check, the cross and the warning. A rich `Flyout` cannot be closed by a call, but WinUI hides a flyout when its target leaves the tree (`FlyoutBase::SetPlacementTarget` in microsoft-ui-xaml), so **a new key on the button closes its list**. The game's menu must also open by right click and menu key, and only `.menu()` does that. Its submenu marks the choice with `✓` and a broken runtime with `⚠` in the text.
2. **The window is dark while a game fills it.** Reactor sets the theme per window only (`native/winui/window/mod.rs:264`), and the caption buttons lie on the cover. The theme changes when the cover has finished growing and back when it starts to leave, so the shelf never flashes.
3. **The growing cover is a 16:9 rectangle that covers the window, in a `Canvas`.** Scale is then uniform, so it lies exactly on its tile. A `Grid` would clip it before the scale.
4. **Card material:** `Color::argb(0xD1, 36, 36, 38)`, the dark value of the design. `SystemBackdropElement` shows the desktop behind the window, not the cover.
5. **Own icons are SVG texts in `Image::source_svg`** with the colour written into them. `PathIcon` has no foreground property and draws only fills.
6. **No `ContentDialog` anywhere.** Rename is a `TextBox` in the tile, Remove acts at once as in the design, and errors go into an `InfoBar` below the title bar. This removes the known crash at closing.
7. **Which load of `LibOVRRT64_1.dll` belongs to the OpenXR runtime: the caller decides, never the asked path.** The game's shim and Meta's runtime can ask for the very same file, so the path says nothing. The hook leaves a load alone when one of two libraries is on the call stack of the loading thread:
   - **our own OpenXR loader**, `openxr_loader.dll` beside `oxivr.dll`. It loads the runtime inside `xrCreateInstance`, on the calling thread.
   - **the runtime's library**, whose path the launcher passes in `OXIVR_RUNTIME_LIBRARY`. Meta's `LibOVRRTImpl64_1.dll` 210 looks for `LibOVRRT64_1.dll` from inside its exported functions, whenever one is called.

   Every other load gets OxiVR, also when it asks for exactly the runtime's file. The mark `runtime_call()` is not used here: it counts for the whole process, so a second thread of the game could slip through, and Meta's later loads happen without it. It stays as it is for new processes.
   - A game that brings its own OpenXR loader **and** a runtime whose library has this very name gets OxiVR for that one load. Nothing tells such a load from the game's own. The log line `the game loads <file>, it gets OxiVR` shows it.
8. **Integrity, not elevation, and an ignored choice counts nowhere.** The OpenXR loader and Meta's shim both test for a high integrity level. So does the stand-in for the shim in the test game, which tested `TokenElevation` before. With high integrity the loader takes `ActiveRuntime` and nothing else. So the launcher then drops the choice and the variable of its caller, and tells the DLL the library of `ActiveRuntime`. Otherwise the hook would guard the wrong runtime.
9. **Tests run the window as an ordinary user.** Hosted runners are elevated, and there the loader ignores `XR_RUNTIME_JSON`. The test game gets `--as-user <program> ...`: a restricted copy of its own token with medium integrity.
10. **Kill** ends only programs of the job whose exe lies in the game's folder (today's `programs()`), again and again until none is left. SteamVR or a browser in the same job lives on. **A wish to kill belongs to one run of the game and never outlives it** (rules in 3.5).
11. **A game that plays on the monitor.** Two kinds exist, and no timer tells them apart from a slow start. A visible window does.
    - *It never asks for LibOVR* (`done == 1` with a window, "flat"): the ring stops and step 1 stays filled. A tooltip says that the game has not asked for LibOVR. If it asks later, the steps go on.
    - *It asks for LibOVR and goes on without a headset* (`done` 2 or 3 with a window), as an engine with an optional VR plugin does. The ring stays at the next step, because that step really has not happened.
    - In both cases the game counts as **one that plays**: its badge is the one of a running game, the card has Show, and Kill needs the second click. Closing it with code 0 is a normal end.
12. **SteamVR's library:** such a start (`STEAMVR_APPKEY` equals the key, as today) always uses `steamxr_win64.json` of SteamVR's folder. A choice in OxiVR does not apply, because the player already wears a headset in SteamVR.
13. **Whether the client of a runtime runs:** a process whose exe lies in the runtime's folder tree. The tree starts at the manifest's folder, or at its parent when that holds an `.exe` directly (Virtual Desktop probably keeps its manifest in a subfolder; not checked).
    - **A runtime without a folder of its own is never asked.** When the manifest's folder is the root of a drive or lies in the Windows folder, there is no tree, and the icon stays pale. One example is a manifest directly in `System32`: some program always runs from there.
    - The parent is never taken when it is the root of a drive or the Windows folder or lies in it. The manifest's own folder then counts alone, so `C:\Runtime\x.json` still works.
    - A wrong "no" gives only a pale icon. A wrong "yes" could start a client, so the rule leans to "no".
14. **OxiVR asks for the headset only while its own window is the active one.** It asks at the first look after the window became active, after the client started, after the runtime changed or after a game ended, and then at every fifth pass (10 s) while the window stays active. So a player in another program of the runtime is not disturbed. Each question is one short process `oxivr.exe --headset`. While a game of ours runs nothing is asked: **the last answer stays**, and the icon is pale when there was none. The last answer also stays while another window is the active one.
    - **A failed question leaves no trail.** `oxivr_core::log` makes one file for each process, so a runtime that always fails would leave about 360 files an hour, and they would push the logs of the games out of the 50 that stay (decision 23). `--headset` therefore writes into one file that each question empties, as `--sync` does with `SYNC_LOG`. The window logs a result only when it changes and shows the pale icon for a failure.
15. **Which runtimes a list shows:** all that work, plus the one that is chosen *in this list*, with a warning when it is broken. The Windows default has no exception of its own: broken, it is listed only while this list's choice follows Windows.
16. **What a start has reached is the highest set event, not the unbroken run from the front.** The end of a start is judged by the thread that waited for the launcher, from event handles of its own that outlive the launcher and the job.
17. **Retry repeats the failed start, on the same runtime.** A one-time choice stays with the open game: Retry and the Play of the card use it again, the arrow of Retry replaces it, and a click on the cover on the shelf goes back to the stored choice.
18. **The shimmer is a light band that moves over the skeleton**, as in the design: a translucent SVG gradient in a `Border` with a corner radius, moved by its native `translation_transition`. Such a `Border` clips what lies in it; the pictures of the trial show this for the covers.
19. **Microsoft's two licence texts live in the repository.** The setup crate unpacks the NuGet package with `--strip-components=1` and then deletes the archive, so files at the root of the package never reach its cache.
20. **Retry is two accent `Button`s side by side, as in the design, not a `SplitButton`.** The `SplitButton` of reactor 0.101 (`generated_declarations.rs:6313`) has no style, no colours and one name for both halves, so it would be grey and the arrow could not have its own name. Two buttons can have a name, a flyout, a tooltip and a key each.
21. **The window tests run on exactly the files that players get.** The setup crate puts about 207 runtime files into `target/debug`; the package holds 34. The leaner set is our own test result with other controls than those of this window. So CI removes the rest from `target/debug` before the first window opens (3.7).
22. **A log of any size may not stop the window.** Only the last 64 KB of each log file are ever read, cut at the start of a line, or inside of a line that is longer than that at the border of a character. The card shows the last 200 lines in a box of a fixed greatest height, long lines wrap in it, and Copy takes the lines that the card has.
23. **Old logs go.** Of the files named `<program>-<process id>.log` the 50 newest stay. `--sync` and the start of the window delete the rest. A file that is in use, or that cannot be deleted for another reason, stays without a word to the player. `oxivr-sync.log`, `oxivr-headset.log` and every file with another form of name are never touched.
24. **Texts of the game itself in the log have a limit already.** `ovr_TraceMessage` writes at most 1000 lines per process, each shorter than 1024 bytes, and then one line that the rest is left out. That is below 1 MB, so nothing changes there. Lines of OxiVR itself are always written.

### 1.3 Deviations from the design

| Deviation | Reason |
|---|---|
| Card and title bar are dark also under light Windows while a game is open | Theme only per window (decision 2) |
| Kill needs the second click, and Show appears, as soon as the starting game has shown a window, not only after the first picture | Such a game may be one that the player plays on the monitor (decision 11). A start without a window is still ended by one click |
| Menu of a game: no icons beside Rename and Remove. Its submenu "Środowisko": no tooltip on cut names, no headset mark on the shared choice | `MenuItem` has only a text (decision 1). The shared name stands in the title bar |
| Four and more columns from a width of 1240 DIP on | The design has always three, and two up to 560. Ours has the same up to that width. In a maximised window three covers in a row would leave room for only one or two rows of games |
| A broken runtime in the title bar shows the warning glyph, not the small dot | The owner asked for a warning icon |
| Small motions left out: the plus does not turn on hover; play circle, arrow and badges fade but do not grow or slide; a new tile does not fade in and a removed one does not fade out; the card changes its height at once | A `Border` of reactor 0.101 animates opacity, scale and translation, so neither a turn nor a height. The fades are enough for circle, arrow and badges. For tiles the grid has a native add and remove transition, but the grid leaves the tree while a game is open, and it was not tried whether that transition then plays on every tile below the returning cover |
| Colours, icons and controls are those of WinUI | Asked for by the owner |

### 1.4 Assumptions

- `runtime.name` may be missing; then the file stem of the manifest is the name.
- A `library_path` without a folder is searched by Windows, so it never counts as broken.
- The typed start `oxivr-launch.exe <exe>` ignores the choices in the window. It keeps `XR_RUNTIME_JSON` of its caller.
- A game that ends with code 0 without ever asking for LibOVR ended normally, and so did a flat one with any code. A game that asked for LibOVR, had a window and ends with code 0 also ended normally. Any other end before the first picture is a failed start.
- "Had a window" means: seen by one of the worker's looks during this run. It stays true for the run, so a game that closes its window shortly before it ends is judged right. The price: a game that shows a start window, never asks for LibOVR and then crashes gives no error in the card. Its log is in the log folder.
- Nobody knows the exit code of a game whose launcher was not ours or has died. Its end is a normal end for the window. For SteamVR's starts the launcher shows its message box as today.
- The window does not know the runtime of a game that it did not start. It shows the stored choice for it.
- A choice "follow Windows" is stored as `null`, so it stays right when Windows' default changes.
- OxiVR asks for a headset only on the common runtime.
- Without any default in Windows and without a choice, the title bar shows `OpenXR` with a warning and the tooltip `NoRuntime`.
- `Dziennik` in the drop-down opens the log folder.
- The card shows log times in the player's local time. The log files stay in UTC.
- Windows' setting "no animations" also stops the shimmer and the beating skull. The skeleton then shows still bones.
- The scroll bar of the shelf lies over the margin and takes no width from the covers.

## 2. Files

| File | Change |
|---|---|
| `Cargo.toml`, `Cargo.lock` | `windows-reactor = "=0.101.0"`, features `Win32_System_Time`, `UI_ViewManagement`; new dependencies of `oxivr-library` and `oxivr-app` |
| `crates/oxivr-core/src/names.rs` | `Stage`, `stage_event`, `RUNTIME_LIBRARY`, `same_file` |
| `crates/oxivr-library/src/lib.rs` | New modules |
| `crates/oxivr-library/src/runtimes.rs` | New, pure: manifests, list, choice, client's folder |
| `crates/oxivr-library/src/start.rs` | New, pure: end of a start, whether the game plays, order of the drawn steps |
| `crates/oxivr-library/src/layout.rs` | New, pure: where everything is |
| `crates/oxivr-library/src/pixels.rs` | New, pure: blur, grey, BMP |
| `crates/oxivr-library/src/files.rs` | Player's runtimes, the end and the lines of a log, which logs are old, `HEADSET_LOG`, `program_of` public; `log_to_show` goes |
| `crates/oxivr-library/src/texts.rs` | New words, codes of `Problem`, `state_name` as a tooltip; state lines and old labels go |
| `crates/oxivr-library/src/system.rs` | Runtimes in the registry, integrity, client, Meta's library, time zone |
| `crates/oxivr-library/src/running.rs` | New, Windows: the job functions of the launcher, progress, kill, show |
| `crates/oxivr-library/src/headset.rs` | New, Windows: the question to OpenXR |
| `crates/oxivr-library/Cargo.toml` | `oxivr-core` for all systems; `oxivr-inject`, `openxr-sys` for Windows |
| `crates/oxivr/src/swap.rs`, `session.rs`, `frame_loop.rs` | Events of the steps; loads of the runtime |
| `crates/oxivr-launch/src/main.rs` | Runtime, `LIBOVR_DLL_DIR`, events, `--runtime`, `--window` |
| `crates/oxivr-app/Cargo.toml`, `build.rs`, `src/main.rs`, `src/worker.rs`, `src/pictures.rs` | The worker, the pictures, `--headset`, the deletion of old logs |
| `crates/oxivr-app/src/window.rs` | Rewritten: component, messages, frame |
| `crates/oxivr-app/src/shelf.rs`, `card.rs`, `icons.rs` | New: views of the shelf, of the open game, icons |
| `crates/oxivr-testgame/src/main.rs`, `plain.rs`, `libovr.rs`, `user.rs` (new) | `--reach`, `--hidden`, `--exit`, `--as-user`, integrity, `asked` in the report |
| `crates/oxivr-testgame/tests/e2e/main.rs`, `library.rs`, `screen.rs`, `window.rs` (new), `runtime.rs` (new) | End-to-end tests |
| `ci/windows-app-sdk/files.txt` (new) | The 34 files of the runtime with their SHA-256 |
| `ci/windows-app-sdk/license.txt`, `ci/windows-app-sdk/NOTICE.txt` (new) | Microsoft's texts for the package, unchanged |
| `.gitattributes` | The two texts keep their bytes; they have CRLF, and the file turns every text into LF today |
| `ci/app-sdk.ps1` (new), `.github/workflows/ci.yml` | Check and trim of the runtime files, cache, package, pictures |
| `docs/lista-zachowan.md` | The names of the tests; `tests/checklist.rs` fails for every listed test that does not exist |
| `docs/plan-okno.md`, `docs/licencje.md` (new), `docs/opis.md`, `docs/biblioteki-gier.md`, `docs/gry-nieobslugiwane.md`, `docs/plan-etap-1.md`, `README.md`, `ci/XRMIMIC.md` | Documents |

`sync.rs`, `steamvr.rs`, `openvr.rs`, `games.rs`, `manifest.rs`, `xr.rs`, `ci/setup-windows.ps1` and the job `graphics` stay as they are.

## 3. Steps

### 3.1 Pure rules

**`names.rs`**

```rust
/// What a start has reached. The launcher sets the first one, OxiVR in the game the others.
pub enum Stage { Started, Library, Session, Picture }        // Copy, PartialEq, const ALL: [Stage; 4]
pub fn stage_event(job: &str, stage: Stage) -> String        // "<job>-started", "-library", "-session", "-picture"
pub const RUNTIME_LIBRARY: &str = "OXIVR_RUNTIME_LIBRARY";
pub fn same_file(a: &Path, b: &Path) -> bool                 // resolves both, as `in_folder` does
```

**`runtimes.rs`** (`oxivr-library` gets `oxivr-core` as an ordinary dependency for `in_folder`)

```rust
pub struct Runtime { pub file: PathBuf, pub name: String, pub library: Option<PathBuf>, pub is_default: bool }
```

- `library: None` means broken: manifest gone or unreadable, wrong content, or its library file is missing.
- `parse(manifest: &Path, bytes: &[u8]) -> Option<(Option<String>, PathBuf)>`: `runtime.name`, `runtime.library_path`. A path with a separator is relative to the manifest's folder; a bare name stays bare.
- `all(available: Vec<PathBuf>, default: Option<PathBuf>, in_use: &[PathBuf]) -> Vec<Runtime>`: everything we know, broken ones too, without doubles (compared without case), sorted by name without case.
- `shown<'a>(all: &'a [Runtime], chosen: Option<&Path>) -> impl Iterator<Item = &'a Runtime>`: decision 15. **Every list of the window goes through it**, each with its own choice.
- `client_folder(manifest: &Path, windows: &Path) -> Option<PathBuf>`: decision 13. `windows` is the Windows folder, compared with `in_folder`; a root is a folder without a parent. It only reads the one folder.

Tests: broken and not chosen is absent; broken and chosen is present with `library: None`; a broken default is absent while another runtime is chosen, and present when the choice follows Windows. For `client_folder`: a manifest in `<windows>/System32` while `<windows>` holds an exe gives `None`, a manifest in the root gives `None`, a parent with an exe is taken, and a parent that is the Windows folder is not.

**`files.rs`**: `Player` gets `runtime: Option<PathBuf>` (None: follow Windows) and `runtimes: BTreeMap<String, Option<PathBuf>>`. Missing fields load as empty; the file keeps its form. Add

```rust
/// Beside `SYNC_LOG`: the one log of all questions about the headset.
pub const HEADSET_LOG: &str = "oxivr-headset.log";
pub fn used_runtime(&self, key: &str) -> Option<&Path>                    // own choice, else the common one
pub fn choose(&mut self, key: Option<&str>, file: Option<PathBuf>)        // equal to the common one: the own choice goes
pub struct LogLine { pub time: String /* HH:MM:SS, local */, pub text: String, pub is_error: bool }
/// `start` is the second of the UTC day when the start began, `zone` the minutes to add for local time.
pub fn log_lines(logs: &[String], start: u32, zone: i32) -> Vec<LogLine>  // the last 200
pub fn end_of_log(log: &Path) -> io::Result<String>                       // decision 22
pub fn old_logs(logs: Vec<(String, SystemTime)>) -> Vec<String>           // decision 23: the names to delete
```

Lines are ordered by their distance from the start, at most half a day before or after it. So a start over midnight stays in order, and lines from before the start come first. Only then are they turned into local time. A line in another form keeps its text with the time of the line before. Tests: two logs mixed, over midnight, lines from before the start, zones +60, -210 and +345; a log of several MB, and one line of 200 KB that is cut inside of a character; 52 logs of single processes between files with other names.

`program_of` becomes public. It knows only names of the form `<program>-<process id>.log`, so it already returns `None` for `SYNC_LOG` and `HEADSET_LOG`. A new test says so for both.

**`start.rs`**

```rust
pub const STEPS: usize = 4;
/// How a start ended. `done` counts the steps that it reached.
pub struct End { pub code: i32, pub done: usize, pub is_blocked: bool, pub had_window: bool, pub was_killed: bool }
impl End { pub fn failed_step(&self) -> Option<usize> }        // None: the game ended as it should
/// From the highest set stage.
pub fn done(set: [bool; STEPS]) -> usize
/// The player may be playing already: in the headset, or on the monitor in a visible window.
pub fn plays(done: usize, had_window: bool) -> bool            // done == STEPS || (done > 0 && had_window)
```

Steps are counted from 0: game, OxiVR, OpenXR, headset. The first row that fits counts:

| State at the end | Result |
|---|---|
| killed, or `done == 4` | `None` |
| `done == 0` | code 0 or `Running`: `None` (the game ran already). `Blocked` or `Incomplete`: step 1. Any other code: step 0 |
| `done == 1`, blocked | step 1 |
| `done == 1`, code 0 or had a window | `None` |
| `done` 2 or 3, code 0 **and** had a window | `None` |
| anything else | `Some(done)` |

`impl End { pub fn problem(&self) -> Option<Problem> }`: the code is read as a `Problem` **only when `done == 0`**. From step 1 on it is the exit code of the game, whatever its number.

Tests:
- code 12 with `done == 1` and no window is step 1 without a `Problem`; a flat game with code 5 did not fail; a set `Library` without `Started` gives `done == 2`;
- `done` 2 and 3 with code 0: `None` with a window, `Some(done)` without one; with code 5 and a window `Some(done)`;
- `plays`: false for 0 with a window and for 1 to 3 without one, true for 1 to 3 with one and for 4.

The drawing uses half steps: `target(done) = if done == 4 { 7 } else { 2 * done }`; `next(shown, target)` goes one up, or down at once. Circle `i` is filled from `2i + 1`, line `i` from `2i + 2`, and the ring is at `done` once `shown == 2 * done`. Test that nothing is ever drawn ahead of `done`.

**`texts.rs`**: `Problem::code(self) -> i32` (10 and up, one each) and `Problem::from_code`. The words of the window, Polish / English:

| Label | Polish | English |
|---|---|---|
| Add | Dodaj grę | Add game |
| Rename / Remove | Zmień nazwę / Usuń | Rename / Remove |
| Play | Graj | Play |
| PlayOn | Graj raz na… | Play once on… |
| More | Więcej | More |
| Runtime | Środowisko | Runtime |
| Kill, KillGame | Zabij, Zabij grę | Kill, Kill the game |
| Show | Pokaż | Show |
| Retry, RetryOn | Ponów, Ponów na innym środowisku | Retry, Retry on another runtime |
| Copy / LogFolder / Log | Kopiuj / Folder dziennika / Dziennik | Copy / Log folder / Log |
| WindowsDefault | Domyślne w Windows | Default in Windows |
| RuntimeBroken | To środowisko nie działa. Brakuje jego plików. | This runtime does not work. Its files are missing. |
| NoRuntime | W Windows nie wybrano środowiska OpenXR. | No OpenXR runtime is chosen in Windows. |
| HeadsetOn / HeadsetOut | Gogle podpięte / Gogle niepodpięte | Headset connected / Headset not connected |
| RunsNow / StartsNow | Działa / Startuje | Running / Starting |
| StepGame / StepHeadset | Gra / Gogle | Game / Headset |
| StepDone / StepNow / StepWaits / StepFailed | Gotowe / Trwa / Czeka / Nie udało się | Done / In progress / Waiting / Failed |
| MetaRunning / MetaStopped / MetaMissing | Meta działa / Meta jest zainstalowana, ale jej usługa nie działa / Meta nie jest zainstalowana | Meta is running / Meta is installed, but its service is not running / Meta is not installed |
| NoLibOvr | Gra działa i nie poprosiła o LibOVR. | The game runs and has not asked for LibOVR. |
| NoWindow | Gra nie ma okna na pulpicie. | The game has no window on the desktop. |
| NotKilled | Windows nie pozwolił zakończyć gry. | Windows did not allow the game to be ended. |
| Administrator | OxiVR działa jako administrator, więc gry pominą wybrane środowisko. Uruchom OxiVR zwykłym kliknięciem. | OxiVR runs as administrator, so games ignore the chosen runtime. Start OxiVR normally. |
| SyncFailed | Nie udało się wpisać gier do biblioteki SteamVR. | The games could not be entered into SteamVR's library. |

`state_name` is the tooltip of the badge:

| State | Polish | English |
|---|---|---|
| Ready | Gotowa | Ready |
| Away | Dysk odłączony | Disk not connected |
| Updating | W trakcie aktualizacji | Being updated |
| FileMissing | Brak pliku programu | Program file missing |
| Not64Bit | 32-bitowa, nieobsługiwana | 32-bit, not supported |

Plus `play_name(game)`: „{gra}, uruchom” / “{game}, start”, and `cut(name, 40)` with an ellipsis for the native menu.

**`layout.rs`** (DIP, from the design):

- Title bar 48. A window up to 560 wide is narrow. `margin` 24, narrow 8; `gap` between cells 8, narrow 0; `inner` is the width without both margins.
- `columns = if narrow { 2 } else { max(3, (inner + 8) / 300) }`. Tests: 480 gives 2; 600, 960 and 1239 give 3; 1240 and 1280 give 4.
- The grid has no gap of its own, so the gap is part of the cell: `cell = (inner + gap) / columns` wide. The grid begins at `x = margin - gap / 2` and, in window coordinates, at `y = 48 + 4 - gap / 2 - scroll`. The plate (the part that lights up on hover) is the cell without `gap / 2` on each side. The picture lies 8 inside the plate at the left, right and top. Below it come 8 of space, a line of 20 for the name and 12 of padding, so a cell is `picture height + 48 + gap` high. Test at 960: the first picture begins at x = 32 and y = 60, and 24 lie between two pictures.
- `hero` = smallest 16:9 rectangle that covers the window, centred. `tile(index, scroll)` is the picture in window coordinates, `over(tile) -> (scale, dx, dy)` around the middle. Test: `over` puts the hero exactly on the tile in several sizes.
- Card: `min(520, w - 32)` wide, 28 from the bottom.
- Every length is finite and at least 1, because reactor 0.101 ends the process on a refused value.

**`pixels.rs`**: `Picture { width, height, pixels: Vec<[u8; 4]> }` (BGRA), `blurred(radius)` (three box blurs, edges clamped), `grey(brightness, colour)`, `bmp()` (32 bit, opaque). The backdrops are made from a 320x180 picture: radii 7, 5, 3, 1 for steps 0 to 3, and radius 4 with 30 % colour and 60 % brightness for an error.

### 3.2 What Windows tells

`system.rs`:

- `is_high_integrity() -> WinResult<bool>`: last subauthority of `TokenIntegrityLevel` above 0x2000.
- `default_runtime() -> Result<Option<PathBuf>, String>`: `XR_RUNTIME_JSON` when it is set, not empty and `is_high_integrity()` is false; else `ActiveRuntime` of the machine. So it names what the OpenXR loader really takes for our own rights.
- `runtimes(in_use) -> Result<Vec<Runtime>, String>`: values of `HKLM\SOFTWARE\Khronos\OpenXR\1\AvailableRuntimes`, 64-bit view, type DWORD, only those with 0; a missing key is an empty list. The default comes from `default_runtime()`. This replaces `runtime()`.
- `client_runs(manifest) -> WinResult<bool>`: `client_folder` with `GetSystemWindowsDirectoryW`; no folder is `false`. Then `CreateToolhelp32Snapshot`, `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `image_path`, compared in lower case by path parts. Processes that cannot be opened are skipped.
- `meta_library() -> Result<Option<PathBuf>, String>`: `Base\Support\oculus-runtime\LibOVRRT64_1.dll` when it is a file.
- `steamvr_runtime() -> Result<Option<PathBuf>, String>`: `steamvr_folder()\steamxr_win64.json` when it is a file.
- `minutes_from_utc() -> i32`: `GetTimeZoneInformation`, minus `Bias` and the bias of the part of the year that it returns.

`running.rs`: `programs`, `processes` and `show_window` come from the launcher with the test `only_programs_of_the_folder_count`. They become `pub`, and the search inside `show_window` becomes a function of its own, `main_window(job, folder) -> Result<Option<HWND>, String>`, because `progress` asks the same question without bringing the window to the front. Nothing else changes in them. The launcher uses them from here. Add

```rust
/// The events of one game: the four stages and `blocked`. Manual reset; creates or opens them.
pub struct Events { pub stages: [Owned<HANDLE>; 4], pub blocked: Owned<HANDLE> }
impl Events { pub fn open(job: &str) -> Result<Self, String>; pub fn done(&self) -> usize; pub fn is_blocked(&self) -> bool; pub fn reset(&self) }
pub struct Progress { pub done: usize, pub is_blocked: bool, pub has_window: bool }
pub fn progress(exe: &Path, folder: &Path) -> Result<Option<Progress>, String>  // None: it does not run
pub fn end_programs(job: &str, folder: &Path) -> Result<(), String>             // decision 10
```

`progress` opens the job by `game_job(file_id(exe))`; missing means not running. `done` is `start::done` of the set events, so the highest one counts. `has_window` is `main_window(..).is_some()`, asked for `done` 1 to 3 and `false` otherwise. A job or event that denies access counts as running with what is known.

`end_programs`, for each entry of `programs()`, whose handle stays open and so keeps the id valid:

1. Open the program again with `PROCESS_TERMINATE`. A refusal is an error only when the program still runs (`WaitForSingleObject(process, 0)` on the first handle is not signalled).
2. `TerminateProcess`. Windows also refuses this call for a program that is already ending, although the handle has the right. So a refusal alone is no error.
3. Wait on the first handle for the end, at most `STALL_LIMIT`. A program that still runs then is the error; it names the refusal of step 2 when there was one.

Then it looks again until `programs()` is empty. A missing job is `Ok` (nothing runs yet, or no more). A job that cannot be opened is an error. Step 2 has its comment, because a zero wait there would be wrong: a game that is just ending needs a moment until Windows reports its end.

`headset.rs`: `ask() -> Result<bool, String>`. Loads `openxr_loader.dll` beside the exe by full path, `xrCreateInstance` without extensions (name `OxiVR`), `xrGetSystem(HEAD_MOUNTED_DISPLAY)`, `xrDestroyInstance`. `ERROR_FORM_FACTOR_UNAVAILABLE` is `Ok(false)`. No session.

Unit tests for Windows: own process is found in its own folder and not in another; integrity can be read; events that are set stay set for a second handle after the first is closed; a job with a stand-in child is ended while a second child with an exe outside of the folder lives on; ending a job that does not exist is no error; ending a job whose child has already ended, while the test still holds the child's handle, is no error.

### 3.3 The DLL

- **`hold_game` also opens and keeps the four stage events**, beside the job and under the same conditions (`GAME_JOB` set, own exe in `GAME_FOLDER`). They go into a `static OnceLock<[isize; 4]>` and are never closed. `Started` therefore lives as long as the game, also without its launcher. `hold_game` runs before the game's first instruction, and the launcher makes the events before the process, so they exist.
- `pub fn reached(stage: Stage)` in `swap.rs`: `SetEvent` on the kept handle, once per stage (`AtomicBool`), nothing without kept handles.
- Calls: `Library` where the hook gives OxiVR; `Session` after a successful `xrCreateSession` in `Session::create_session`; `Picture` in `frame_loop::show` after the `end_frame` with the projection layer.
- `load_library`: before `HAS_LIBOVR` is set, pass the call on when `called_from(&libraries)`. `libraries` are `own_path` with the file name `openxr_loader.dll` and the path in `RUNTIME_LIBRARY`, when it is set. `called_from` takes up to 256 frames with `RtlCaptureStackBackTrace`, finds the module of each (`GetModuleHandleExW` from address with unchanged count, `module_path`) and compares with `same_file`. It runs only for LibOVR's file name, so the cost does not matter. Log: `the OpenXR runtime loads <file>, left alone`. The comment says why the asked path does not decide.
- Unit tests of `called_from`: true for our own test program, which is on the stack; false for a file that is loaded but not on the stack (`version.dll` by full path); false for one that is not loaded.

### 3.4 The launcher

- Arguments: `--game <key> [--runtime <manifest>] [--window]`, any order after the key; anything else is the usage error.
- **Runtime, in this order:**
  1. The choice: SteamVR's start uses `steamvr_runtime()`; else `--runtime`; else `player.used_runtime(key)`; else there is none.
  2. With `is_high_integrity()` a choice is logged as an error ("the OpenXR loader ignores the chosen runtime for a program with administrator rights") and dropped. When the integrity cannot be read, log it and go on as an ordinary user.
  3. The runtime in use is the choice that is left, else `default_runtime()`. This also holds for a typed path. Read it before any variable changes.
  4. Log its manifest, and set `RUNTIME_LIBRARY` to its library when it is known. A choice that is left also sets `XR_RUNTIME_JSON`.
- **`LIBOVR_DLL_DIR`:** when `meta_library()` is `None` and the variable is not set, set it to our own folder and log that. Nothing else about Meta's file or its signature is touched.
- **Events:** where `blocked` is made today (after the new job, before the process), `Events::open(&name)` and `reset()`; hold them in `Started`. Set `Started` right after `ResumeThread` succeeded.
- **`--window`:** no message boxes. A failed start returns `Problem::code()` instead of 1. `Watch::tell` only logs, because the window sees the event `blocked`. Without `--window` everything stays as today, including exit code 1.
- All `set_var` calls stay before the first thread.
- `programs`, `processes`, `show_window` and their test are now in `running.rs`.

### 3.5 The window

**Measures of the design** (DIP).

| Part | Values |
|---|---|
| Title bar | 48 high, text 12. Back button 40x36, 4 from the left. Logo: headset icon in accent, 12 before and 10 after it. Runtime button 36 high, padding 10 left and right, 8 between its parts, headset 22, chevron 12, then 6 of space before the caption buttons |
| Tile | Plate with corner radius 8, lit on hover. Picture with radius 6 and an inner line of 1 in `rgb(128 128 128 / 22 %)`; pressed it shrinks to 0.97 in 167 ms. Name semibold 14/20, one line with an ellipsis, 30 free at its right for the three dots |
| Disk away | Picture grey with opacity 0.45 |
| Hover on a picture | Veil `rgb(0 0 0 / 18 %)`. Play circle of 54 in the middle, `rgb(20 20 22 / 72 %)`, white triangle of about 26 |
| Arrow for another runtime | Circle of 32, the same dark colour; its middle is 52 to the right of the picture's middle, so 9 lie between the two circles. Accent on hover and while its list is open |
| Three dots | 30x30, 6 from the right and the bottom edge of the plate |
| Badge | Circle of 30, 8 from the right and the bottom edge of the picture, shadow. Flyout colour with a ring of 16 or an icon of 20; accent with the full headset for a running game |
| Pill | 24 high, radius 12, 8 from the left and the bottom edge of the picture, at most the picture's width minus 54. Padding 7 left and 9 right, headset 14, gap 6, text 12/16 white on `rgb(20 20 22 / 72 %)` |
| Skeleton | Picture in the bone colour (`rgb(0 0 0 / 7.5 %)`, dark `rgb(255 255 255 / 7.5 %)`) with radius 6. **Thin dashed outline of 1.5** (dashes of 4, gaps of 3) in `rgb(0 0 0 / 16 %)`, dark `rgb(255 255 255 / 9.3 %)`. Plus of 28, muted, in the text colour on hover. Bone for the name: 12 high, 58 % of the width, radius 4, 12 below the picture |
| Shimmer | Gradient at 100°, transparent to 30 %, bone colour at 50 %, transparent from 70 %; 1.1 s for one way |
| Lists | 212 wide in the title bar, 236 beside a cover or Retry; padding 4; rows 36 with 11 at the sides, 8 between the parts, radius 4. Accent bar 3x16 at the left edge, only in the title bar. Marks 14, muted. At most 234 high, then the list scrolls |
| Veil over an open cover | From top to bottom: black 55 %, clear from 22 % to 45 %, black 60 %; it fades in 0.3 s |
| Card | Radius 8, border 1 in `rgb(255 255 255 / 8 %)`, shadow. It comes up by 24 with a fade of 0.25 s, 0.15 s after the cover began to grow |
| Top line of the card | At least 64 high, padding 12, at the left 20, gap 8. Name semibold 20/28 in the display font, one line with an ellipsis |
| Buttons of the card | 32 high, radius 4, padding 5 and 12, icon and word 8 apart. Kill: padding 5 and 8, the word 8 after the skull. The arrow of Retry: padding 7 at the sides |
| Steps | Padding 4 above, 28 at the sides (narrow 18), 20 below (narrow 18). Circles of 40 with a border of 1.5, icon 20; ring of 50 around the running one, 2 thick. Lines 2 high, 8 of space at both ends, filled in 0.45 s |
| Log | Line of 1 above it, padding 12, at the left 20. Monospace 12/18, muted, errors critical, at most 112 high. Copy and folder are subtle buttons of 40x36 at the top right |
| Cover | Grows in 0.5 s, goes back in 0.32 s. Zoom of the picture 1.14, 1.10, 1.06, 1.03 for steps 0 to 3, 1.0 when the game runs, 1.10 for an error |

**Build:** `build.rs` keeps our manifest. The setup crate downloads the runtime (172 MB), so its `as_self_contained()` runs only when the building computer is Windows and the target is MSVC; the build for `x86_64-pc-windows-gnu` on Linux is only a check and needs none of it. `build.rs` also links `delayimp.lib` with `/DELAYLOAD:api-ms-win-appmodel-runtime-l1-1-5.dll`, because Windows before 11 lacks this library and a self-contained program never calls it. These two are printed with `cargo:rustc-link-arg=` and not with `-bins`: the job runs `cargo test --workspace` on `windows-2022`, where a program that imports this library does not start, and only the general form reaches the unit-test program of `oxivr-app`. Where nothing imports the library, the linker only warns (LNK4199). The setup crate is a build dependency under `[target.'cfg(windows)'.build-dependencies]`.

**`main.rs`:** `--headset` does, in this order:
1. `use_file(HEADSET_LOG)`, before anything else can write a line, so each question overwrites the one file;
2. `SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX)`, because a runtime that crashes or misses a library would otherwise bring up a box of Windows with every question;
3. `headset::ask()`, with the answer as one line in that log and as the exit code: 0 yes, 1 no, 2 error.

A failed `App::run_component` shows the message box as today.

**`worker.rs`**

```rust
pub enum Command { Rename(String, String), Add(PathBuf), Remove(String), Start(String, Option<PathBuf>), Kill(String),
    Show(String), Choose(Option<String>, Option<PathBuf>), Open(Option<String>), Look,
    Ended { key: String, code: i32, done: usize, is_blocked: bool }, Quit }
pub enum Run { Idle, Going { done: usize, had_window: bool },
    Failed { step: usize, reason: Option<String>, log: Vec<LogLine>, still_runs: bool } }
impl Run { /// The game has a process or a launcher of ours.
    pub fn is_running(&self) -> bool }      // Going, or Failed with still_runs
pub struct Row { key, name, added, state: State, cover: Option<EncodedImage>, run: Run,
    runtime: Option<PathBuf> /* stored choice */, is_own: bool,
    once: Option<PathBuf> /* the runtime of the last start, when it was for one time */ }
pub struct View { rows, runtimes: Vec<Runtime> /* all, the lists use `shown` */, common: Option<PathBuf>,
    headset: Option<bool>, meta: Meta, answered: bool, errors: Vec<String> }
```

- The worker sends `Message::View` through `context.completion()` when something changed, after `Add`, or with an error. `Message::Backdrop(key, [EncodedImage; 5])` answers `Open(Some(key))`.
- **A game runs while the window waits for a launcher of it or `progress` finds it.** Such a game is `Failed { step: 1, still_runs: true }` when `is_blocked` with `done < 2`, and `Going` otherwise. The worker keeps the keys that it waits for: `Start` puts one in, `Ended` takes it out.
- **`had_window` is kept for the run:** the new value is `progress.has_window` or the one of the row's last `Going`. A game that did not run before begins with `false`.
- `Start(key, once)`: first asks `progress` anew, because the last pass may be two seconds old. **While the game runs, in either of the two forms, the command does nothing but a look**: no second launcher, `once` and a wish to kill stay as they are. Otherwise it sets the game's `once` and drops an old wish to kill. The worker then takes `Events::open` for the exe (without an exe there are none) and spawns `oxivr-launch.exe --game <key> --window [--runtime <once>]` with `CREATE_NO_WINDOW` and `AllowSetForegroundWindow`, as today. It never resets events; only the launcher does, after it has made the job.
- `once` also goes when `progress` finds a game that was `Idle` before and has no launcher of ours: somebody else started that run.
- A small thread owns the launcher and these events. It waits with `WaitForMultipleObjects` on the launcher and on the events that are not set yet, and sends `Look` at each signal. When the launcher has ended it reads `done` and `is_blocked` **from its own handles**, closes them, and only then sends both with the exit code as `Command::Ended`. So a game that is over before the worker looks is still judged right. The order matters: the names of the events live as long as one handle is open, and a Retry that follows at once would otherwise open the old events with their old state. A launcher that then fails before its own `reset()` would seem to have come as far as the start before it. Without events `done` is 0.
- `Ended`: when `progress` still finds the game, only the launcher is gone. The game goes on and the passes watch it; its later end is `Idle`. Otherwise `End { .. }.failed_step()` decides, with `had_window` of the row and `was_killed` from the wish below. The reason is `End::problem()` as text, or `Problem::Blocked` for a blocked game. The log is `log_lines` of the ends (`end_of_log`) of all logs changed since the start for which `program_of` names a program other than our own exe. That leaves out our own log, `SYNC_LOG` and `HEADSET_LOG`.
- Each pass asks `running::progress` for every `Ready` game. Flat is `done == 1 && had_window` without `is_blocked`.
- **`Kill(key)` is a wish**, kept in a set of keys and taken only for a game that runs. Every look carries out the wishes first (`end_programs`) and asks `progress` afterwards. A wish ends
  1. when nothing of this run is left: the window waits for no launcher of the game and `progress` is `None`. This holds for our own starts, for a start from SteamVR or by path, and for a game whose launcher died. For our own start, `Ended` reads `was_killed` before the wish goes;
  2. at once when `end_programs` returns an error. The error is logged, the player sees one `NotKilled` and may click again;
  3. always when a new `Start` of this key is accepted.

  While our launcher runs the wish stays, so a kill during the start has no race with a game that is just being made: `Started` is set only after the game is in its job, and that signal brings the next look.
- `Choose` stores the choice. With high integrity it also reports `Administrator`.
- **Headset:** a small struct like `Schedule`, decision 14, with these fields: passes since the last question, the last answer, the runtime it was for, and the last logged result.
  - It never asks while our window is not the active one (`GetForegroundWindow` belongs to our process), while any game of ours runs, while the client does not run (then the answer is `None`), with high integrity, or for a broken runtime. While a game runs it keeps the last answer.
  - The child gets `XR_RUNTIME_JSON`, is looked at in each pass and ended after `STALL_LIMIT`. No second one starts while it runs.
  - Exit code 0 is `Some(true)`, 1 is `Some(false)`. Everything else is `None`, the pale icon: code 2, a crash, a child that was ended, one that did not start.
  - **The result is logged only when it is another one than the last logged one**, exactly as `sync_ended` does, with the runtime's manifest and the name of `HEADSET_LOG` in the line. A new runtime forgets the last logged result.
  - Unit test: when it asks; the answer that stays during a game; a failure gives `None`; three failures in a row are one line, and a failure after a good answer or on another runtime is a new one.
- `Quit` ends the thread. The watchers hold senders, so a dropped sender is no signal any more. `window::run` sends `Quit` after `run_component` returns and joins the thread.
- A failed `--sync` becomes `SyncFailed` in the `InfoBar`, once per change of the result.

**`pictures.rs`:** output is `EncodedImage` instead of an image list. The sharp picture is the file itself when WIC can open it (wide cover first, then the square one), else the program's icon at 128 px in the middle of a 640x360 picture in `#3b4250`. A game that is not `Ready` gets the grey version. The cache by file, size and time stays.

**`icons.rs`:** `Drawings`, which makes an SVG from a shape, a colour and a size and keeps it, and `Palette` by colour scheme: text, on-accent (white in light, black in dark), warning (`#9d5d00` / `#fce100`), accent (`UISettings::GetColorValue`, `AccentDark1` in light, `AccentLight2` in dark, read again when the scheme changes). `viewBox="0 0 20 20"`:

```text
HEADSET  M4.2 5.6H15.8A2.7 2.7 0 0 1 18.5 8.3V11.7A2.7 2.7 0 0 1 15.8 14.4H13.9C13.3 14.4 12.7 14.15 12.25 13.72L11.3 12.8A1.9 1.9 0 0 0 8.7 12.8L7.75 13.72C7.3 14.15 6.7 14.4 6.1 14.4H4.2A2.7 2.7 0 0 1 1.5 11.7V8.3A2.7 2.7 0 0 1 4.2 5.6Z
CROSSED  two strokes of 1.1, then the line with 1.3 and round ends:
         M11.85 5.6H4.2A2.7 2.7 0 0 0 1.5 8.3V11.7A2.7 2.7 0 0 0 3.23 14.22
         M16.77 5.78A2.7 2.7 0 0 1 18.5 8.3V11.7A2.7 2.7 0 0 1 15.8 14.4H13.9C13.3 14.4 12.7 14.15 12.25 13.72L11.3 12.8A1.9 1.9 0 0 0 10.24 12.3
         M3.5 16.5L16.5 3.5
SKULL    (fill-rule evenodd) M10 1.7C5.7 1.7 2.6 4.7 2.6 8.5C2.6 10.9 3.75 12.65 5.4 13.7V16C5.4 16.95 6.15 17.7 7.1 17.7H7.75V15.9A.55 .55 0 0 1 8.85 15.9V17.7H11.15V15.9A.55 .55 0 0 1 12.25 15.9V17.7H12.9C13.85 17.7 14.6 16.95 14.6 16V13.7C16.25 12.65 17.4 10.9 17.4 8.5C17.4 4.7 14.3 1.7 10 1.7ZM6.9 7.2A1.8 1.8 0 1 1 6.9 10.8A1.8 1.8 0 1 1 6.9 7.2ZM13.1 7.2A1.8 1.8 0 1 1 13.1 10.8A1.8 1.8 0 1 1 13.1 7.2ZM10 10.7L11.15 12.8H8.85Z
WINDOWS  M2.5 2.5h7v7h-7zM10.5 2.5h7v7h-7zM2.5 10.5h7v7h-7zM10.5 10.5h7v7h-7z
```

The pale headset is `HEADSET` as a stroke of 1.1 with opacity 0.5. The dashed outline of the skeleton is also an SVG: one `rect` with a corner radius of 6, inset by half of its stroke of 1.5, with a `stroke-dasharray`. Its `viewBox` is the size of the picture from `Layout`, so the dashes never stretch; it is made anew when that size changes. All other icons are `FontIcon`s: play E768, plus E710, more E712, chevron E70D, log E9F9, folder E838, copy E8C8, show E8A7, retry E72C, check E73E, cross E711, warning E7BA, disk away E8CD, being updated E895, steps E7FC, E71B, E7F4.

**`window.rs`:** size 960x600, at least 480x420, Mica, class name for the open copy `WinUIDesktopWin32WindowClass` with the title. What the trial has shown to work or to be needed:

- the cover goes through the phases `AtTile` (almost invisible over its tile, being decoded), `Growing`, `Filled` and `Leaving`; it grows after `on_opened` or `on_failed` of its picture;
- one timer for each purpose, because a new one in the same field cancels the old one;
- opacity 0.01 instead of 0 for a picture that must be decoded;
- the grid leaves the tree while a game fills the window, else screen readers still read all tiles. It scrolls back only after an extent is reported;
- the library has neither arrow keys for the grid nor a file dialog, so both are ours, the dialog in a thread of its own;
- its transitions ignore Windows' setting for animations, so we read `SPI_GETCLIENTAREAANIMATION`.

Order in one `Grid`, from below: shelf (margin top 48), `Canvas` with the cover, veil (an SVG gradient, stretched), card, `InfoBar`, `TitleBar` (Tall). Title bar: back button while a game is open, headset in accent as the left header, title, and on the right one subtle button with headset icon, name (max 200, ellipsis), warning when broken, chevron, and the list as its flyout. Its tooltip is the state of the headset, and its name for screen readers is „{środowisko}, {gogle}”; both leave the headset out while the icon is pale. A warning takes the place of the headset in both. While a game is open the button shows that game's runtime: `once` when it is set, else the stored choice. The list below it always holds the common choice, as in the design.

**`shelf.rs`**

- A cell is a `Border` with pointer, focus and `.menu()` handlers. In it: the tile button (picture and name), play circle, arrow button, three dots, badge, pill, and while renaming a `TextBox` over the name. Hover sets the key on *entered* and *moved*, and clears it on *exited* only for the same key. Play circle, arrow and badge fade with `opacity_transition(150 ms)`. Hidden buttons are not hit by the pointer but take the keyboard focus, which shows them.
- **Play circle and arrow exist only for a `Ready` game that does not run**, as in the design.
- Badge, each with its tooltip and name: accent circle with headset and `RunsNow` when `start::plays(..)`, `ProgressRing` and `StartsNow` for any other running game, or the icon of the state with `state_name`. Pill: headset and runtime name when the stored choice differs from the common one.
- Menu: `Środowisko: {name}` with the submenu (`shown` with the game's choice), separator, rename, and remove for added games.
- Rename: focus into the field, Enter or a lost focus saves, Esc gives up. F2 starts it, as today.
- **Last cell: the skeleton** with the dashed outline, the plus and one bone for the name. While a game is added the outline and the plus go, and **a light band runs over the picture and over the bone** (decision 18). Each of the two is a `Border` with a corner radius; in it an `Image` of the same size holds the SVG gradient. Its translation goes from minus one width to plus one width in 1.1 s. One timer drives it with two messages in turn: *run* (`translation_transition` 1.1 s, to the right end) and, when that time is over, *back* (transition `ZERO`, to the left end), 16 ms later *run* again. Outside of the `Border` the band is clipped, so the jump back is not seen. Without animations there is no band. The new tile gets the focus, which scrolls it into view.
- Click or Enter opens the game, and sends `Start(key, None)` unless `run.is_running()`. So a click on a game that runs, also on a blocked one whose process is still there, only opens its card, and a game whose start failed and that is gone starts anew on its stored choice. The arrow beside Play sends `Start(key, Some(runtime))`. A tile that is not `Ready` starts too; the launcher then names the reason.
- `runtime_list(chosen, mark, starts)`: `Flyout::rich` with a `ScrollView` of subtle buttons, one for each of `runtimes::shown(all, chosen)`: name with ellipsis and tooltip, mark, warning, and a play icon on hover where a click starts. In the title bar the chosen runtime has the accent bar and the default of Windows has the Windows icon. In a list that starts a game the stored choice has a headset instead of the bar. Below it in the title bar: Meta with a check, or with a cross that is grey when the software is missing, a line, `Dziennik` with its icon. After a choice the button gets a new key and then the focus.

**`card.rs`**

- Cover: sharp picture and five backdrops, each in a `Border` with `opacity_transition(1 s)`, plus the slow zoom of the table. Until the backdrops arrive the sharp one shows.
- Card: it is a tab stop and takes the focus, so a held Enter cannot reach Kill. Top line: name and buttons. Kill is red (`ResourceOverrides`: c42b1c, b3271a, a4170b, white text) with the skull.
- **Buttons of a `Going` game follow `start::plays(done, had_window)`.** False: Kill alone, and one click kills. True: Kill and Show; the first click on Kill shows its word, the second one kills, and a lost focus takes the word away. When the change to `true` arrives between two clicks, the next click counts as the first.
- **While Kill shows its word the skull beats**, as in the design: it lies in a `Border` whose `scale` changes between 1 and 1.18 with `scale_transition(600 ms)`, driven by a timer of its own with the same length. Without animations it stays still.
- Steps: circles with an accent layer that fades in, the `ProgressRing` around the running one, lines that fill from the left (scale and translation of the same length, fixed width from `Layout`), driven by `start::next` with a 300 ms timer. An error is drawn at once, border and icon with the critical brush. **Tooltip and name of the four steps:** `StepGame`, `OxiVR` (`TITLE`), the name of the runtime that the title bar shows for this game, `StepHeadset`.
- Running after half step 7: only name, Kill, Show. Flat and `done` 2 or 3 with a window: decision 11, the steps stay. Idle after a normal end: name and Play.
- Error: the reason, then the log lines in Consolas (decision 22), scrolled to the end, copy (UTF-16 with mark into `clip.exe`), log folder, and Retry. With `still_runs`: Kill (second click needed) and Show instead of Retry.
- **Retry is two `Button`s with `ButtonStyle::Accent`, 1 apart in a horizontal `StackPanel`** (decision 20). The first has the icon and the word `Retry`. The second is narrow, holds only the chevron, has `RetryOn` as `automation_name` and tooltip, and opens `runtime_list` through `flyout_with`; a new key closes it as with the other arrows. The outer corners stay round and the inner ones are square: `ControlCornerRadius` in `resource_overrides`, (4, 0, 0, 4) and (0, 4, 4, 0).
- **Retry and the card's Play send `Start(key, row.once)`** (decision 17). The arrow of Retry sends `Start(key, Some(runtime))`, which becomes the new `once`.
- After a kill the window goes back to the shelf when the worker reports `Idle`.
- Every change of a step is also an `AutomationNotification` with name and state, and every icon has a tooltip and a name.

**Clean-up:** `Add`, `Rename`, `Remove` and `state_name` get the texts of 3.1. What goes: the list view code, `state_lines`, `Facts`, `Runtime` and the `SteamVr` states of `texts.rs` with `system::steamvr` (the worker needs only `steamvr_runs`), `log_label`, `remove_question`, unused labels, `log_to_show`, `system::runtime`, unused `windows` features, and the tests that only checked these: `access_keys_are_unique`, `state_of_the_system`, `which_log`, `errors_in_a_log`, `text_for_the_log_field`. `docs/lista-zachowan.md` names their successors.

### 3.6 Test tools

- `--as-user <program> [arguments...]` in `user.rs`: `CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE`, integrity label from `CreateWellKnownSid(WinMediumLabelSid)`, `CreateProcessAsUserW` with inherited handles and environment, wait, same exit code. It must be the first argument, and the rest is passed on raw (`after_first_argument` of `names.rs` twice).
- `--plain --reach <library|session|picture>`: shows the window as today, then does the steps up to that one and stays until its window is closed. `picture` submits one frame. An error is printed and ends the program with code 1.
- `--plain --hidden`: the window is made without `WS_VISIBLE`, so the game runs and shows nothing. It works together with `--reach`.
- `--plain --exit <code>`: ends at once with this code, without a window.
- `libovr.rs`: integrity instead of elevation; `asked` in the report's `library`.
- Parser tests for all four options.

### 3.7 End-to-end tests and CI

`screen.rs`: UI Automation for one window without child controls: search by process over all top-level windows (popups are windows of their own), by name, type or automation id; press, focus, patterns; `screen()` copies the screen, so popups are in the picture. The list-view helpers go. `window.rs` gets `App`, always started with `--as-user`; `Sandbox` in `library.rs` gets `runtime(name, library)` and `default_runtime(..)`, which write HKLM, and `Drop` restores both. Each test has its own folders. No test sleeps for a fixed time to let something happen: every wait looks for an element, a window, a file or an event and has a deadline. A launcher that a test starts outside of the window runs with `--as-user` too, unless the table says otherwise.

| Test | Proves |
|---|---|
| `window::shelf` | Names, covers, badges with their words (`Dysk odłączony`), pill, skeleton; no arrow on a game whose disk is away; a second start shows this window; pictures in light and dark |
| `window::one_click_starts` | Click and Enter start; a game without LibOVR ends in "running" with Show and Kill; back and again |
| `window::steps_of_a_game_that_loads_libovr` | `--reach library`: two steps done, ring at the third, whose name is the runtime's. The game has a window, so Show appears and the badge on the shelf is the one of a running game. The first click on Kill shows only its word and the game lives on. The test then closes the game's window: the game is `Idle`, without an error in the card |
| `window::steps_without_the_launcher` | The same game started by `--game` outside of the window, then its launcher is killed: the window, also one opened afterwards, still shows two steps done; its end gives `Idle` |
| `window::game_that_ends_at_once` | `--exit 12`: step 1 is red, not step 0, and the card has the log but no reason of a `Problem` ("disk not connected"); `--exit 0` is no error |
| `window::kill` | One click ends a game without a window, once with `--hidden` and once with `--hidden --reach library`; in a game with a window only the second click does; the program outside of the folder lives on |
| `window::kill_ends_one_run_only` | A game started with `--game` outside of the window is killed from the window. A click then starts it again: the card reaches "running" with a new process, and that process lives. The card can only show this after a look, and a look carries out wishes first, so no extra wait is needed. The same once more after the game's own launcher was killed |
| `window::kill_that_windows_refuses` | The game's process forbids its end (below): Kill gives one `NotKilled` and the game lives on. The test then closes the game's window, waits for `Idle`, and finds exactly one line about it in the window's log |
| `window::failed_start` | Wrong exe, missing exe, away disk, blocked game: the right step is red, reason, log, copy, retry, and no message box. For a blocked game that still runs: back and a click on its tile only open the card again, with Kill and Show, and there is still one launcher and one process of the game |
| `window::add_rename_remove` | File dialog, skeleton, rename with Enter and Esc, remove, all after a restart too |
| `window::runtimes` | Names and order; gone and broken ones that are not chosen are absent; a broken chosen one has a warning; a broken Windows default is absent as soon as another one is chosen; Windows' mark; "follow Windows" stored as null; own choice and pill; play once changes nothing stored |
| `window::retry_keeps_the_runtime` | A start that fails (`--exit 12`) with "play once" on a second runtime: Retry starts on that runtime again (log of the launcher), the arrow of Retry, found by its own name `RetryOn`, takes the third one and the next Retry keeps it, a click on the cover goes back to the stored choice |
| `window::long_log` | A log of several MB and one line of 100 000 characters: the window answers, the card keeps its size, shows the end of the log and scrolls up |
| `window::old_logs` | Once for `--sync` and once for the start of the window: of 60 logs the old ones go, one in use stays, and the logs with other names stay |
| `window::meta` | Row with check, cross and grey |
| `window::headset_question_that_fails` | A chosen runtime whose library is a copy of `oxivr_testopenvr.dll`, which is no OpenXR runtime, and a program that runs from its folder: the test waits until `oxivr-headset.log` was written by two different questions. Then the icon is pale, `oxivr-headset.log` is the only file of its kind, the window's log is the only `oxivr-app-*.log`, and it has exactly one line about the question |
| `window::keyboard` | Tab, arrows, Enter, Esc, F2, menu key |
| `window::closes_with_an_open_list` | Exit code 0, and the last change is on the disk |
| `library::runtime_of_a_start` | Log and environment of the launcher: own choice, common choice, `--runtime`, SteamVR's own runtime for its start. Once more elevated, without `--as-user`, with a choice and with `XR_RUNTIME_JSON` of the caller: the log says that the choice is ignored and names the manifest of `ActiveRuntime` as the one in use |
| `library::without_metas_library` | As a user: `asked` lies in the launcher's folder, the suite `load` passes; with the decoy there the variable stays unset |
| `runtime::steps_to_the_picture` | `--reach session` and `--reach picture` with XRMimic, up to the badge of a running game and its normal end |
| `runtime::a_runtime_with_the_name_of_libovr` | XRMimic copied as `LibOVRRT64_1.dll` into a folder of its own, chosen in the window: the game has both that file and `oxivr.dll` loaded and shows a picture |
| `runtime::a_runtime_in_the_very_place_that_games_ask` | The same with the copy at exactly `Base\Support\oculus-runtime\LibOVRRT64_1.dll`, where `asked` of the game also points: the game gets `oxivr.dll`, the runtime its own file, and all four steps are done. A guard puts the decoy back, also after a failure |
| `runtime::headset` | `headset=1`, `headset=0`; without a client XRMimic is never called (no trace file); while a game runs there is no question and the last answer stays; a new question after its end, with the window in front |

**How `kill_that_windows_refuses` makes the refusal.** Different integrity levels are not enough: Windows lets a lower process end a higher one when the access list allows it. So the test sets the list itself. A helper in `window.rs` opens the game's process with `PROCESS_WRITE_DAC` and replaces its list by one entry that allows everyone (`WinWorldSid`) `PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`. What a list does not name is denied, so `PROCESS_TERMINATE` is. The functions are `InitializeAcl`, `AddAccessAllowedAce`, `InitializeSecurityDescriptor`, `SetSecurityDescriptorDacl` and `SetKernelObjectSecurity`, all in the feature `Win32_Security` that is on already. The window comes from `--as-user` and has no debug privilege, so its `OpenProcess` is refused. Launcher and game run with `--as-user` like in the other tests. The test itself may hold the debug privilege from its shell, so it must not try the refusal on its own. The clean-up of the sandbox ends the game through its job and is not touched by the list.

`library::state_display`, `library::window` and `library::keyboard` go; the others that use `App` get its new form. `failed_starts_are_shown` and all `swap::`, `xr::` and `graphics::` tests stay unchanged. `docs/lista-zachowan.md` has these names.

**The two texts of Microsoft** lie in `ci/windows-app-sdk/`, byte for byte as in the package `Microsoft.WindowsAppSDK.Runtime` 2.6.4. Their SHA-256 are `5b11e6347756e40fe0274bc08c97f89201b94f0d50181a09a00f1f4740840501` (`license.txt`) and `572b43d41dea717dae7dc5de69acb20a74df025e8f5a3c0aa6f7bca02615e23c` (`NOTICE.txt`). `.gitattributes` has `-text` for both, because they have CRLF and the rule there would change them. No step reads these texts from the cache of the setup crate.

**`ci/app-sdk.ps1`** reads `ci/windows-app-sdk/files.txt`: the 34 files that the window needs, one line each, hash and path.
- `-Target <folder>`: every listed file exists there with its SHA-256, else it throws and names the file. **Then it removes the other files of the runtime**: every file named `Microsoft.*`, `*.pri` or `*.mui` that lies directly in the folder or in a folder directly below it and is not in the list, and each language folder that is empty afterwards. These are `Microsoft.UI.Xaml.Phone.dll`, `Microsoft.Web.WebView2.Core.dll` and the other languages. It prints how many went. Nothing of ours has such a name. From here on `target/debug` holds exactly the shipped set, so a missing file breaks the window tests and not the player.
- `-Target <folder> -Package <folder>`: checks again and copies exactly the listed files, and `license.txt` and `NOTICE.txt` into `<package>/Windows App SDK`.

CI, job `windows`:

1. `actions/cache` (same pinned commit as the two parts used today) for `~\AppData\Local\windows-reactor-setup`, key with the hash of `ci/windows-app-sdk/files.txt`, before the build.
2. `ci/app-sdk.ps1 -Target target/debug` **right after `cargo test --workspace` and before `ci/setup-windows.ps1`**. No later step builds `oxivr-app`, and its build script runs again only when `build.rs` changes, so the removed files do not come back. No window opens before this step.
3. New step `window::` after `library::`; `runtime::` after `xr::`.
4. All BMPs of `e2e/runs/window*` and `runtime*` become PNGs in the artifact `window`. The window is 960 pixels wide in all but the last of them, as in the design, so the pairs can be laid side by side.

   | Picture | State |
   |---|---|
   | `shelf-light`, `shelf-dark` | All games |
   | `list-light`, `list-dark` | The runtimes in the title bar |
   | `menu-light`, `menu-dark` | The runtimes in the menu of a game |
   | `once-light`, `once-dark` | The runtimes for one start |
   | `adding-light`, `adding-dark` | The band over the skeleton, the only pictures with animations |
   | `start-dark` | A game **without a window** that has loaded LibOVR (`--hidden --reach library`): two filled steps, the ring at the third, and Kill alone, as in the design |
   | `start-with-show-dark` | A game with a window and a session, so Show is there too (decision 11). The design has no such state |
   | `running-dark` | A game in the headset |
   | `error-dark` | A game that ended at once |
   | `narrow-light` | The shelf in the narrowest window |

   An open game is always dark (1.3). The tests switch the theme in HKCU and broadcast `ImmersiveColorSet`, and turn animations off except in one test.
5. Package: `ci/app-sdk.ps1 -Target target/debug -Package package`; also `docs/licencje.md`.

### 3.8 Documents

- `docs/opis.md`: what the player sees, the choice of the runtime, the headset icon, the start without Meta's software, the new requirements.
- `docs/biblioteki-gier.md`: runtimes in the registry, their clients, the question about the headset, the runtime of each kind of start, and how Meta's OpenXR library loads LibOVR.
- `docs/gry-nieobslugiwane.md`: what the window shows for a game that ends too early.
- `docs/licencje.md`: what in the package is not ours, and its terms. An update of the SDK replaces the list and both texts together; the window tests then prove that the short list is still enough.
- `README.md`: use of the window, the package as a folder, build, tests, the checks for a person. `ci/XRMIMIC.md`: what the new tests use. `docs/plan-etap-1.md`: a row M6b.

## 4. Verification

On Linux, for every unit:

```bash
export PATH="$HOME/.cargo/bin:$PATH" RUSTUP_TOOLCHAIN=stable && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

`cargo test --workspace` includes `every_behaviour_names_its_tests`, so a renamed or removed test without its row in the list fails here. After U3 also `bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll`. After U7 also check that git would store the two texts unchanged; both numbers of a pair must be equal:

```bash
for f in license.txt NOTICE.txt; do git hash-object --path "ci/windows-app-sdk/$f" "ci/windows-app-sdk/$f"; git hash-object --no-filters "ci/windows-app-sdk/$f"; done
```

In GitHub Actions: all jobs green, with the numbers of `swap::` 5, `xr::` 29 and `graphics::` 17 unchanged. The step `cargo test --workspace` of the job `windows` also shows that the unit-test program of `oxivr-app` starts there (delay load, 3.5). The step with `app-sdk.ps1` names a number of removed files above 0, so all window tests ran on the shipped set. The artifact `oxivr` holds the 34 files and `Windows App SDK/license.txt` and `NOTICE.txt`.

Then each PNG of the artifact `window` is compared with the same state of the design, and motion and the narrow window with the page itself. The table of measures is gone through row by row. The rows of 1.3 and `start-with-show-dark` are expected differences.

Before the push: `git grep` for user names, home and temp paths finds nothing new, and no game, runtime or driver name stands in a condition.

For a person with Windows 11: Mica, smooth growth, shimmer and beating skull, high contrast, a screen reader; SteamVR, Virtual Desktop and Meta as runtimes; the headset icon while plugging in and out; **a VR game of Steam that OxiVR does not know, played for a few minutes, first with the OxiVR window behind it and then with that window in front: it is not interrupted**; a start from SteamVR's library; a game with an optional VR mode, started without a headset; a game on SDK 1.64 without Meta's software.

## 5. Risks

- **`windows-reactor` is a preview.** Both crates are pinned. If a view refuses a value, the process ends; `Layout` is the only source of sizes.
- **Two manifests in one exe** (ours and that of the setup crate) are merged by the linker. They share no element. If it refuses, put our entries into the copy of the setup crate, not the other way round.
- **A control of this window may need one of the removed runtime files.** The window tests then fail in CI. The fix is a new line in `files.txt` for that file, with its hash and the licence check, never a skipped removal.
- **SVG in `Image`:** gradients, dashes or thin strokes may look different on Windows Server. The pictures show it. The veil and the band of the shimmer can become translucent strips, and the dashed outline short `Border`s along the edge.
- **The square inner corners of Retry** were compiled but not seen before the first run on Windows. If WinUI ignores the override for the corner radius of a single button, both halves are round on all sides; nothing else depends on it.
- **The jump back of the band** relies on a transition of length zero. The trial used that only for "no animations". If the band is seen running backwards, give it a new key for each run, because the first values of a new element never animate.
- **An open flyout while the window closes** was not tried before. `window::closes_with_an_open_list` tests it. If it shows a crash, a way that the trial has proven is: `WM_CLOSE` in a subclass, `Quit`, join, then `TerminateProcess` of ourselves.
- **A runtime that loads LibOVR from a thread that starts in another of its libraries** has neither known library on the stack and would get OxiVR. Meta's 210 was seen to load it only from its exported functions. The log line names every such load.
- **Asking for the headset while SteamVR is just closing** could start it again. The gap is one snapshot of the process list. Each question also makes a line in SteamVR's log.
- **Asking for the headset while a VR program that OxiVR does not know is running**, such as a Steam game. A question makes an OpenXR instance without a session in the same runtime. What is left of this risk is the player who has OxiVR's window in front while such a program runs, because nothing is asked otherwise. Whether each runtime leaves the running program undisturbed then is not known, so it is a check for a person (section 4). If a runtime does disturb it, the answer is to ask only at the events of decision 14 and no more every fifth pass.
- **A client folder that holds other programs** gives a wrong "runs". The rule goes up one level at most and never into the Windows folder or a root.
- **`CreateProcessAsUserW` on the runner:** the token is a restricted copy of our own, which needs no special right. If it is refused, the test fails and says so; do not run the window tests elevated instead.
- **A game with administrator rights** ignores the chosen runtime and `LIBOVR_DLL_DIR`, and Kill may be denied. The window and the log say it.
- **A game that hangs in its start with a window open** has the badge of a running game. The ring in its card still shows the step that does not come, and Kill takes two clicks.
- **A kill waits for the end of the programs in the worker's thread**, at most `STALL_LIMIT` for each. The window stays alive meanwhile, but its state stands still. The full time passes only for a game whose handle Windows gives but whose end something blocks, for example a protection driver; `NotKilled` then comes after 30 s.
- **A crash handler outside of the game's folder** survives a kill. On purpose: it cannot be told from a foreign program.
- **A process id that Windows gives again** appends to an old log file, so old lines can show up in the card. This exists today.
- **CI time:** about 5 minutes more, plus the first download. The limit of 60 minutes is far.

## 6. Units

| Unit | Work | After |
|---|---|---|
| U1 | 3.1, only additions | - |
| U2 | 3.2 | U1 |
| U3 | 3.3 | U1 |
| U4 | 3.4 | U1, U2 |
| U5 | 3.5, and the end of the old window's code, texts and tests | U1, U2 |
| U6 | 3.6 | - |
| U7 | 3.7 | U2 to U6 |
| U8 | 3.8, written from the finished code and tests | U4 to U7 |

U7 and U8 land in one push, because the package step copies `docs/licencje.md`.
