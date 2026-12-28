# OxiVR: detailed plan for milestone 7, installer, uninstaller, move from Revive or Revived

Binding source: `docs/opis.md`. Facts about the old programs and about SteamVR are also in `docs/biblioteki-gier.md`.

Marks: [O] observed in sources or files, [D] documented by the maker, [H] checked on the Linux host while planning, [U] unknown.

## 0. Facts checked while planning

- [O] The runner image `windows-2025` (build 26100) carries **Inno Setup 6.7.1**, NSIS and WiX 3.14. `windows-2022` has build 20348, which is older than Windows 11.
- [O] Read in the source of Inno Setup 6.7.1:
  - `AllowCancelDuringInstall`, `MinVersion` with a build number, `WizardStyle=modern dynamic`, Polish as an official language, choice of the language by `GetUserDefaultUILanguage` (the call that OxiVR uses too), scripts in UTF-8 without BOM.
  - `SaveStringToFile(file, '', True)` opens a file for writing without sharing and changes nothing. Windows refuses that for an exe or DLL that runs, also in another process.
  - Files are replaced one by one. Setup does not bring old files back after a failure, and it does not delete a file that only the older version had. The uninstaller knows the files of all versions that were installed over each other.
  - `DelTree` never follows a junction or a link.
  - The uninstaller calls `CurUninstallStepChanged(usAppMutexCheck)` after its question and before its first change. `Abort` there ends it with exit code 1 and nothing changed.
  - **Silent runs.** `/SILENT` and `/VERYSILENT` alone do not suppress boxes; that needs `/SUPPRESSMSGBOXES` too. The `QuietUninstallString` that Inno Setup writes for other programs is only `"unins000.exe" /SILENT`. A text returned by `PrepareToInstall` shows a box in a silent run as well. `NextButtonClick` runs in a silent installation too, also for the page `wpReady`; `False` there ends Setup without a box, with exit code 1 and nothing copied.
  - `{%NAME|default}` takes the default when the variable is missing or empty, and the default may be a constant.
- [D] Inno Setup may be used for any purpose. The notices inside its programs must stay.
- [O] `IVRApplications_008`: `RemoveApplicationManifest(const char*)` is function 1, right after `AddApplicationManifest`. `SetApplicationAutoLaunch` is 17, as in `openvr.rs`.
- [D] The connection type Utility is 4. It loads no drivers and is meant for installers. [U] Whether it starts SteamVR for a moment. So OxiVR uses it only after a click of the player, and with a time limit.
- [D] `ShellExecuteExW` called from a thread that has no message loop or ends soon needs `SEE_MASK_NOASYNC`.
- [O] What Revive and Revived leave, from their public sources and history:

| Trace | Where |
|---|---|
| Folder of the program | default value of `HKLM\SOFTWARE\Revive`, 32-bit view; before September 2019 `HKCU\Software\Revive` |
| Injector | `ReviveInjector.exe`; before 2020 `Revive\ReviveInjector_x64.exe` |
| Uninstaller | `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Revive`, 32-bit view, `DisplayName` "Revive Dashboard" or "Revived Dashboard", `UninstallString` = `Uninstall.exe` in the folder. Both programs use the same two keys |
| `hook.cmd` (since 2021) | `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\<exe>`, value `Debugger`, which starts `ReviveInjector.exe` of the folder. It refuses an exe that has a key already, so the key is entirely its own. It holds a file name and no path |
| Games added by hand | only the tray item "Shortcut…" (since 2023) keeps something: a link on the desktop to `ReviveInjector.exe` with the path of the game in its arguments. The icon is the exe itself. "Inject…" keeps nothing |
| SteamVR | `app.vrmanifest`, `revive.vrmanifest`, `support.vrmanifest`, `support-*.vrmanifest` in the folder; every key starts with `revive.` |
| Settings | `HKCU\Software\Revived`: colours, runtime, paths |

- [O] Revive's dashboard enters its manifests into SteamVR again at each start. So removing the entries does not break a Revive that the player keeps.
- [H] A scratch program with `IShellLinkW`, `IPersistFile`, `SHGetKnownFolderPath`, `ShellExecuteExW` and `RegQueryInfoKeyW` builds for `x86_64-pc-windows-gnu` with features that the workspace already has. `Cargo.toml` and `Cargo.lock` stay as they are.
- [H] `InfoBar` of `windows-reactor` 0.101 has no place for a button (`generated_declarations.rs:4685`). So the offer to move is not a bar.
- [O] The window has its handle from its first moment on: `create` in `window.rs` already uses it for the icon. A `Border` with `is_tab_stop(true)` can hold the focus, as the card of a game does.
- [O] The stand-in for SteamVR reads its mode from a variable that only programs started later get. `--forget` is a child of the open window, so a test could not change the mode while the page shows. And the made-up `openvrpaths.vrpath` of the tests has no `config`.
- [D] `actions/upload-artifact` v7 with `archive: false` uploads one file without a zip, under its own name.
- [O] The job `windows` takes 11 to 12 minutes, `graphics` 1 to 2.

## 1. Approach

### 1.1 The installer

| | Cost | Consequence |
|---|---|---|
| **A. Inno Setup, for one user, never elevated (chosen)** | One script of about 110 lines | Goes to `%LOCALAPPDATA%\Programs\OxiVR`. SteamVR's list, the player's data and Meta's libraries belong to one Windows user too, so the uninstaller reaches everything. No program of ours runs with administrator rights. |
| B. Inno Setup for the whole computer, in Program Files | The same script, plus the way back to the ordinary user for the window and for SteamVR | Uninstalling cannot clean the data of other users. The elevated part has to guard itself against files that a user can write. |
| C. WiX/MSI | Two languages need transforms or a bundle; own dialogs need much XML | Windows undoes a failed update by itself, the only real gain |
| MSIX | Little | An unsigned package cannot be installed by a double click. Dropped. |
| NSIS | Like A, with more script for dark mode, languages and the list of installed apps | No gain over A |
| Own installer in Rust | Several hundred lines for unpacking, registry, links and a program that deletes itself | No gain over A |

A is the smallest: the tool is on the runner, brings dark mode, both languages, the entry in "Installed apps" and an uninstaller. The gain of C is replaced by checks before the first file is copied (1.3, decision 2).

### 1.2 The move

| | Cost | Consequence |
|---|---|---|
| **A. A page in the window. `hook.cmd` entries go through Windows' own `reg.exe` with administrator rights, everything else runs as the player (chosen)** | One text module, one Windows module, one view, one short command | Exactly one question of Windows, and only when there are `hook.cmd` entries. No file that the player's programs can change runs with administrator rights. |
| B. `oxivr.exe` starts itself elevated for the entries | A few lines less | It lies in a folder of the player, with 35 DLLs beside it that are not protected either |
| C. The installer does the move | Own pages in Pascal | Not reachable later, not in the style of the window, no tests on Linux |

PowerShell instead of `reg.exe` was dropped: its search for modules and .NET's variables follow the settings of the user, also when it is elevated.

### 1.3 Decisions

> Changed since: the page of the installer, its texts, the choice of the folder and the question about the player's data. For these, `docs/opis.md` and `installer/oxivr.iss` are valid, and the plan below stays as it was written.

1. **One click installs.** Setup shows one page with "Install", then the progress, and then the window of OxiVR opens. No licence, folder or finish page. The language follows Windows at every run, also at an update.
2. **An update never starts while a file of OxiVR is in use.** After the click on "Install", Setup asks Windows for write access to `{app}\oxivr*`. That covers the window (`oxivr.exe`), the launcher (`oxivr-launch.exe`) and every running game (`oxivr.dll`), also one started from SteamVR. A box with "Retry" and "Cancel" asks to close them; "Cancel" leaves the player on the page with "Install". Nothing is closed by force and nothing is copied before all files are free. Cancel is off while files are copied. What stays open: a power cut or a start in that second leaves a mix, which the same installer repairs.
3. **A version that drops a file names it in `[InstallDelete]`**, file by file and never with a pattern. Today there is none, so the section is missing. A forgotten one does no harm: it stays until the uninstaller removes it. A pattern would take away the uninstaller itself, and foreign files when somebody installs with `/DIR=`.
4. **Setup refuses two cases.** Older than Windows 11 or not 64-bit (`MinVersion=10.0.22000`, `x64compatible`). And started "as administrator" through UAC, the same rule as in `openvr.rs`: OxiVR would land in the account of the administrator and the window would run elevated. With UAC off there is no such border, so it goes on. The uninstaller has the same rule.
5. **SteamVR when OxiVR is uninstalled.** `oxivr.exe --unregister` uses the connection that never starts SteamVR. When SteamVR runs, it turns the automatic start off and removes the manifest. In every case it deletes OxiVR's per-app files. When SteamVR does not run, its list keeps one path to a file that is gone, and SteamVR drops it at its next start [O]. We do not edit SteamVR's list ourselves, because it is not documented and holds the entries of others. The documents say so plainly.
6. **The player's data** (`player.json`, `player.broken.json`): the uninstaller asks, "No" is the default. Everything else in `%LOCALAPPDATA%\OxiVR` goes without a question.
7. **Our script never shows a box in a silent run**, with or without `/SUPPRESSMSGBOXES`. It asks `WizardSilent` or `UninstallSilent` itself, writes the reason into Setup's log and ends with exit code 1 and nothing changed. A silent uninstall keeps the player's data. Only Inno Setup's own refusal of an unsupported Windows still shows its box.
8. **The page of the move opens by itself once**, at the first start of the window that finds something. After any answer it stays reachable from the list in the title bar as long as something is found. `player.json` gets `move_settled`.
9. **Order: `hook.cmd` entries, games, SteamVR entries, then the offer to uninstall.** The question of Windows is the only step that the player can still refuse, so it comes first. A refusal leaves everything as it was. Every step can be repeated: a second run does only what is left. A window elevated through UAC cannot do the SteamVR step, so then the move stops before its first step and says how to start OxiVR.
10. **Only what was shown is changed, and it is read again right before.** A `Debugger` value counts only when the program it starts is `ReviveInjector.exe`. A manifest counts only when SteamVR lists it, it has one of the four names, its folder holds a Revive injector and every key starts with `revive.`. An empty file with such a name in such a folder counts too, because the old installer writes one. What OxiVR could not remove is not shown either; it goes to the log.
11. **`hook.cmd` entries without an installed Revive are found too.** The page works without an uninstall offer then.
12. **Games**: the desktop links to `ReviveInjector.exe` whose exe exists, is 64-bit and is not in the list. The link's name becomes the name of the game, unless it is only the name of the exe; then OxiVR looks for a better one itself. Library games are found anyway. A game that is known only from `hook.cmd` has no path anywhere, so its entry is shown by name and the player adds the game.
13. **The links stay, so the list of games decides what is offered.** Every look compares the found links with OxiVR's present list. A game that was taken over, or that the player added by hand, is not offered again. Taking over checks each game once more: one that is listed by now counts as done, and one that cannot be added any more is skipped and logged. Neither stops the move.
14. **Not taken over and not touched**: colours, runtime choice, the two path settings of Revived (OxiVR reads all of Meta's libraries itself), arguments behind the path in a link, the links, `HKCU\Software\Revived`, logs, Revive's files, and files that Revive before 2020 copied into game folders.
15. **The uninstall offer** starts the `Uninstall.exe` that the registry names, only when it lies in the found folder. That program asks for its rights itself.
16. **The installer carries release programs.** A new job `installer` builds only the four programs in release and takes the test programs from the job `windows`. Then `swap::`, `install::` and `xr::` run on the release files. `library::`, `window::`, `runtime::` and `graphics` stay on debug, which checks overflows. Longest way through CI: about 25 minutes.
17. **Left out**: an own setting for the folder, a desktop link, network updates, a GitHub release, a signature, a separate portable package, a check of `MinVersion` in CI (it is a line of Inno Setup).

### 1.4 Assumptions

- `ReviveInjector.exe` and `ReviveInjector_x64.exe` are names of Revive only.
- `hook.cmd` ran in the 64-bit `cmd`, so its entries are in the 64-bit view.
- SteamVR takes a path for removal exactly as its list has it, so the text goes back unchanged.
- SteamVR may write `vrappconfig\oxivr.*` again when it ends after an uninstall [U]. A person checks it.
- `ShellExecuteExW` with `runas` works on a runner without UAC. The copied token of `--as-user` keeps the group of administrators, so `reg.exe` can write there.
- The version stays 0.1.0 until 1.0. Setup replaces files whatever their version is.
- The test game stays in the package, because the trials in the README use it.
- On the Linux host `x86_64-pc-windows-gnu` is installed for the toolchain `stable`, which is the same 1.100.1. Use `RUSTUP_TOOLCHAIN=stable` there.

## 2. Files

| File | Change and reason |
|---|---|
| `crates/oxivr-library/src/revive.rs` | New, pure: reads the texts that Revive leaves |
| `crates/oxivr-library/src/old.rs` | New, Windows: finds the old program, removes `hook.cmd` entries, starts its uninstaller |
| `crates/oxivr-library/src/lib.rs` | The two modules |
| `crates/oxivr-library/src/files.rs` | `Player::move_settled` |
| `crates/oxivr-library/src/steamvr.rs` | SteamVR's `config` folder, its list, our per-app files, `MANIFEST` |
| `crates/oxivr-library/src/system.rs` | Registry helpers for `old.rs`, `steamvr_config` |
| `crates/oxivr-library/src/openvr.rs` | Removal of a manifest, connection of the type Utility, `is_elevated` |
| `crates/oxivr-library/src/texts.rs` | Texts of the page; `Incomplete` says "install" instead of "unpack" |
| `crates/oxivr-app/src/main.rs`, `crates/oxivr-app/src/sync.rs` | `--unregister`, `--forget` |
| `crates/oxivr-app/src/moving.rs` | New: the page |
| `crates/oxivr-app/src/worker.rs`, `crates/oxivr-app/src/window.rs`, `crates/oxivr-app/src/icons.rs` | Carry the move out, page and row in the title bar, icons |
| `installer/oxivr.iss` | New: installer and uninstaller |
| `ci/installer.ps1` | New: collects the package, builds the installer and an older one for the update test |
| `ci/pictures.ps1` | New: turns pictures into PNGs, taken out of the workflow, used three times |
| `ci/sandbox.ps1` | Group `takeover::`, `ci/pictures.ps1` |
| `.github/workflows/ci.yml` | Step `takeover::`, job `installer`, artifact |
| `crates/oxivr-testopenvr/src/lib.rs` | `RemoveApplicationManifest`, two modes, mode from a file |
| `crates/oxivr-testgame/tests/e2e/main.rs`, `library.rs`, `window.rs` | New modules, helpers public, SteamVR's `config` folder, other ways to open the window |
| `crates/oxivr-testgame/tests/e2e/state.rs`, `takeover.rs`, `install.rs` | New: comparison of files and registry, tests of the move, tests of the installer |
| `docs/plan-etap-7.md`, `docs/opis.md`, `README.md`, `docs/lista-zachowan.md`, `docs/licencje.md`, `docs/biblioteki-gier.md`, `docs/plan-etap-1.md` | Documents |

`crates/oxivr-launch`, `crates/oxivr`, `ci/setup-windows.ps1` and `ci/app-sdk.ps1` stay as they are.

## 3. Steps

Tests first for every pure rule. Code and comments in English, short, in the style of the files around.

### 3.1 Pure rules (`oxivr-library`)

**`revive.rs`**

```rust
/// A game that the player had added to the old program.
pub struct Found { pub name: Option<String>, pub path: String }

/// What the old program has left and what the move changes. All of it is proven to come from it.
/// Empty when there is nothing.
pub struct Old {
    pub name: String,                 // "Revive" or "Revived"
    pub games: Vec<Found>,
    pub hooks: Vec<String>,           // names of exe files
    pub manifests: Vec<String>,       // as SteamVR's list has them
    pub uninstaller: Option<PathBuf>,
}
impl Old {
    pub fn has_changes(&self) -> bool    // games, hooks or manifests
}

pub fn is_injector(program: &str) -> bool
pub fn is_hook(debugger: &str) -> bool
pub fn is_removable(exe: &str) -> bool
pub fn game_of(link: &str, arguments: &str) -> Option<Found>
pub fn is_manifest(file: &str, text: &str) -> bool
pub fn uninstaller(command: &str) -> Option<PathBuf>
pub struct Hook { pub exe: String, pub is_whole_key: bool }
pub fn unhook_command(system: &str, hooks: &[Hook]) -> Option<String>
```
All types derive `Clone, Debug, PartialEq`; `Old` also `Default`.

- `is_injector`: the file name is `ReviveInjector.exe` or `ReviveInjector_x64.exe`, without case.
- One private helper `program(text) -> Option<(&str, &str)>` gives the program of a command line and the rest: between the quotes when it starts with one, else up to the first `.exe` (without case) that is followed by a blank or the end. `is_hook`, `game_of` and `uninstaller` use it.
- `game_of`: drops the leading `/openxr`, `/openvr`, `/proxy`, `/debug`, and `/app` with its value. `/library` or `/base` gives `None`, because that is a game of a library. The rest goes through `program`, `/` becomes `\`, and the path must be absolute (`X:\` or `\\server\`). `name` is the link's name, or `None` when it equals the exe's file name up to its first dot, without case.
- `is_manifest`: one of the four names, and the text is empty, or JSON whose `applications` all have an `app_key` that starts with `revive.`.
- `is_removable`: the name is not empty and has no `"`, no `%`, no `\` and no control character. `cmd` would read some of them, and an empty name or one with `\` would mean another key. It is the one rule for what `old::find` shows and for what `unhook_command` writes.
- `unhook_command`: the arguments of `cmd.exe`: `/d /v:off /c "<reg> & <reg>"`. Each part is `"<system>\reg.exe" delete "HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\<exe>" /f /reg:64`, with `/v Debugger` when it is not the whole key. A name that is not `is_removable` is left out. Parts beyond 8000 characters are left out too (`shortcut:` comment: about 40 entries fit, the next Retry removes the rest). `None` when nothing is left.

Unit tests: both kinds of slashes, quotes, blanks and `.EXE` inside of folder names, text behind the path, relative paths, library games; a debugger that only has Revive's injector as an argument, one with another program, one with quotes; a manifest with a foreign key, broken JSON, an empty file with the right and with a wrong name; the exact command for one whole key and one value; for a list of names, `is_removable` and "is in the command" always agree.

**`files.rs`**: `pub move_settled: bool` in `Player`, saved as `"move_settled"`, `false` when missing, another type is an error like the others.

**`steamvr.rs`**
- `pub const MANIFEST: &str = "oxivr.vrmanifest"`, used by `sync.rs`.
- `pub fn config_folder(vrpath: &str) -> Option<PathBuf>`: first text of the array `config`; shares its body with `runtime_folder`.
- `pub fn listed(appconfig: &str) -> Vec<String>`: the texts of `manifest_paths`; broken JSON gives an empty list.
- `pub fn is_our_state(file: &str) -> bool`: `oxivr.sync`, `oxivr.game.…` or `oxivr.added.…` with the ending `.vrappconfig`. Tests with `oxivr.vrappconfig`, `oxivr-x.vrappconfig` and `steam.app.1.vrappconfig` as foreign ones.

**`texts.rs`**: new `Label`s, in the test list too, and functions with the old program's name:

| | Polish | English |
|---|---|---|
| `move_title(old)` | Przejdź z {old} | Move from {old} |
| `MoveGames` | Dodane gry | Added games |
| `MoveHooks` | Wpisy hook.cmd | hook.cmd entries |
| `MoveSteamVr` | Pozycje w SteamVR | SteamVR entries |
| `MoveAsks` (tooltip of the shield) | Windows zapyta o zgodę | Windows will ask you |
| `MoveNoReturn` | OxiVR nie przywróci usuniętych wpisów, także po odinstalowaniu. | OxiVR does not bring removed entries back, not even when it is uninstalled. |
| `Move`, `NotNow`, `Keep` | Przenieś, Nie teraz, Zostaw | Move, Not now, Keep |
| `uninstall_old(old)` | Odinstaluj {old} | Uninstall {old} |
| `HooksStay` | Windows nie usunął wpisów. | Windows did not remove the entries. |
| `SteamVrSilent` | SteamVR nie odpowiada. Uruchom go i ponów. | SteamVR does not answer. Start it and retry. |
| `SteamVrKeeps` | Nie udało się usunąć pozycji. | The entries could not be removed. |
| `StartNormally` | Uruchom OxiVR zwykłym kliknięciem. | Start OxiVR normally. |
| `OldNotStarted` | Nie udało się uruchomić dezinstalatora. | The uninstaller could not be started. |

`StartNormally` is new because the existing `Administrator` speaks of the chosen runtime, which has nothing to do with the move.

`Incomplete` ends with „Zainstaluj OxiVR jeszcze raz.” / "Install OxiVR again."

### 3.2 Windows half (`oxivr-library`)

**`system.rs`**: `subkeys`, `open_key`, `until_zero` become `pub(crate)`. New `pub fn steamvr_config() -> Result<Option<PathBuf>, String>`, which shares the reading of `openvrpaths.vrpath` with `steamvr_folder`.

**`openvr.rs`**: `connect()` keeps its meaning. A private `connect_as(kind)` takes the body, and `pub fn connect_even_if_off()` uses Utility (4). Its doc comment says: only after a click of the player. The table gets `remove_manifest` at index 1, with its `offset_of` check and the filler shortened to 8. New `pub fn remove(&self, manifest: &str) -> Result<(), String>` and `pub fn no_auto_launch(&self) -> Result<(), String>` for `SYNC_KEY`. The refusal in a process elevated through UAC stays for both kinds; its question becomes `pub fn is_elevated() -> Result<bool, String>`, which `connect_as` and the move use.

**`old.rs`**
- `pub fn find(problems: &mut Vec<String>) -> Result<Old, String>`. It knows nothing of OxiVR's list of games. What it leaves out for a reason worth knowing goes to `problems`.
  1. Folders: the default values of `Software\Revive` in HKLM (32-bit, then 64-bit view) and in HKCU. A folder counts when it has one of the two injectors.
  2. Manifests: `listed` of `<config>\appconfig.json`; keep those that `is_manifest` accepts and whose folder counts by the rule of step 1. Such a folder joins the folders.
  3. Hooks: subkeys of `Image File Execution Options` (64-bit view) whose `Debugger` passes `is_hook`. A `Debugger` of another type is skipped. One whose name is not `is_removable` becomes a problem and is not in the result.
  4. Links: `*.lnk` directly on the desktop (`FOLDERID_Desktop`) whose target passes `is_injector`, read with `SLGP_RAWPATH`. `Resolve` is never called, because it searches disks. A link that cannot be read is skipped.
  5. Name: "Revived" when the uninstall entry's `DisplayName` starts so, or, without one, when a folder's last part contains "revived"; else "Revive".
  6. Uninstaller: `UninstallString` in HKLM (32-bit, then 64-bit view), only when the file exists and lies directly in one of the folders.
- `pub fn is_listed_manifest(path: &str) -> Result<bool, String>`: the checks of step 2 for one path, shared with `--forget`.
- `pub fn remove_hooks(hooks: &[String], owner: isize) -> Result<(), String>`: reads each one again and drops those that no longer pass. When none is left, it is done without a question. `is_whole_key` when `RegQueryInfoKeyW` counts no subkey and one value. Starts `cmd.exe` by its full path from `GetSystemDirectoryW` with verb `runas` and `SW_HIDE`, waits for its end, then reads again. Whatever is still there is an error with its name. A refusal of the player (`ERROR_CANCELLED`) is an error like any other.
- `pub fn uninstall(program: &Path, owner: isize) -> Result<(), String>`: verb `open`, waits for nothing.
- One private helper makes both starts: `ShellExecuteExW` with `hwnd` = the window (`owner`, a number like in `choose_program`; 0 is none), so the question of Windows comes in front of it, and always `SEE_MASK_NOASYNC`, because its thread has no message loop and ends right after it. The hooks add `SEE_MASK_NOCLOSEPROCESS`.
- Links and both starts run in a short thread of their own with `COINIT_APARTMENTTHREADED`, as `choose_program` does.
- Windows unit tests, which change nothing: a link made in the temp folder comes back with target, arguments and blanks; `find` returns without an error.

### 3.3 Commands of `oxivr.exe` (`sync.rs`)

One helper for both: `fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T>` runs the work in a thread and waits for its answer; `None` when time is over. Both commands use `STALL_LIMIT`. After a `None` the command does its last steps, writes one line to the log and ends its own process with `TerminateProcess(GetCurrentProcess(), code)`, because an ordinary end can wait for the library that is stuck. Unit test with a limit of zero and work that waits for a channel.

- `--unregister`, only for the uninstaller:
  1. take the mutex of `--sync`;
  2. within the limit: `SteamVr::connect()`; when ready, `no_auto_launch`, then `remove(<data folder>\oxivr.vrmanifest)`; drop the connection;
  3. delete the files in `<config>\vrappconfig` that pass `is_our_state`, also when time was over.

  Each failure is logged and the next step still runs. Exit code 0 or 1.
- `--forget <manifest>...`, only for the move, within the limit: `connect_even_if_off()`; for each path `old::is_listed_manifest`, then `remove`. A path that is no longer listed counts as done. `NotYet` or time over gives `NOT_YET`, an error `FAILED`, else `DONE`.

`main.rs` takes `--forget` only with at least one path.

### 3.4 The move in the window

**Worker**

```rust
pub enum Part { Hooks, Games, SteamVr }                 // Copy
/// The step that failed, and why, unless the bar at the top says it.
pub type Fault = (Part, Option<Label>);
pub enum Move { Offered, Running, Failed(Fault), Done } // Clone, Default: Offered
// View gets:
pub old: Option<Old>, pub moving: Move, pub is_move_settled: bool
// Command gets (`isize` is the window):
LookForOld, MovePage(bool), Move(Old, isize), Take(Vec<Found>, Sender<bool>), Moved(Option<Fault>),
UninstallOld(isize), OldNotStarted(String)
```

The worker keeps three things apart:
- `found: Old`: what the last look offers;
- `asked: Option<Old>`: what the player has agreed to, from `Move` until the page closes. The page shows it while the move runs, after a failure and at the end, so the names stay readable although they are done;
- `forgotten: Vec<String>`: manifests that `--forget` has removed.

`View::old` is `asked`, else `found`; `None` when that has no changes and no uninstaller. `View::is_move_settled` is also true while `player.json` could not be read, so the page does not open by itself then. The row in the title bar and the move work as usual.

**Looking.** A pass looks when a flag is set, when `scan` says that the list of games changed, and in each pass while the page is open and `asked` is `None`. The flag is set at the start and by `LookForOld`, `MovePage` and `Moved`. Without a first good scan the flag waits, because games of a library would be offered otherwise. One look:
1. `old::find`. On an error the last result stays and the error is a problem.
2. The games go through `addable` (below); only its result is offered.
3. Manifests in `forgotten` are left out, because SteamVR may write its list later. A `forgotten` one that `find` no longer sees is taken off that list, so an entry that Revive makes anew is offered again.
4. The problems of a look are kept in `old_problems` and join the problems of every pass. The present rule of `pass` then logs each one once.

**`addable(&self, found: &[Found], problems) -> Vec<(Found, Added)>`** runs `check_added` on each game against the list, the added ones and those that it has accepted before (new parameter for the last ones). So two links to one exe give one game. For this `check_added` returns `Err(Refusal)` with `enum Refusal { Listed, Not64Bit, NoProgram(String) }` and no longer logs itself; `Command::Add` turns it into the same text and the same line in the log as today. `Listed` is no problem, the other two are.

**The move.** `Move(old, owner)` sets `asked` and `Running` and starts one thread. It works on what the page showed:
1. When there are manifests and `openvr::is_elevated()` says yes: `Moved(Some((Part::SteamVr, Some(StartNormally))))`, and nothing is changed at all. An error of that question is only logged; step 4 then says what fails.
2. `old::remove_hooks`, when there are hooks. Failure: `(Part::Hooks, Some(HooksStay))`, and nothing else happens.
3. `Take(games, reply)`, when there are games: the worker runs `addable` again and adds the result with the names in one `change`, so `player.json` has all or nothing. A game that is listed by now counts as done; another refused one is logged and skipped. `change` now returns whether the data is as wanted; `false` only when the file could not be written (the other callers ignore it). Failure: `(Part::Games, None)`, because `change` already shows `PlayerFileNotSaved` in the bar at the top.
4. `oxivr.exe --forget <manifests>`, when there are any. `NOT_YET` gives `(Part::SteamVr, Some(SteamVrSilent))`; every other code but 0, and a failed start, `(Part::SteamVr, Some(SteamVrKeeps))`.
5. `Moved(None)`.

- `Moved(None)` gives `Done`, sets `move_settled` and puts the manifests of `asked` into `forgotten`.
- Retry sends `Move` with the same `asked`. Each step skips what is done already.
- `MovePage(false)` does nothing while `Running`. Else it sets `move_settled` when something was found, clears `asked` and sets `Offered`. While `player.json` could not be read (`broken`), it writes nothing, because `change` would push that file aside.
- `UninstallOld` runs `old::uninstall` in a thread, because the question of Windows holds it up. An error comes back as `OldNotStarted(text)`, which logs it and shows the label.
- A window closed during the move ends with its process. The elevated command finishes by itself, `move_settled` is still false, and the page comes back at the next start with what is left.

**Window**
- Handle: the call of `run_window` in `create` returns `Message::Handle(isize)` instead of `Redraw`, and the window keeps the number. `Message::Owner` goes: `Add` starts the file dialog with the kept handle at once.
- `is_move_page: bool`, `was_move_offered: bool` and `is_from_row: bool`. `show` opens the page once, when `old` is there, `is_move_settled` is false and no game is open. It closes the page when `old` is gone and nothing runs.
- While the page shows, the shelf is not in the tree, so the keyboard and screen readers have only the page. When it closes, `is_restoring` brings the scroll place back, as after a game. The title bar shows the back button. Back, Esc and "Not now" close the page. While the move runs they do nothing; then the question of Windows is the place to refuse, and the SteamVR step ends after `STALL_LIMIT` at the latest.
- **Focus.** Opening the page calls `focus_on` for its card (`page: ElementRef`, a tab stop like the card of a game) and never for a button, so a held Enter presses nothing and Esc works at once, also after the page has opened by itself. The same after a click on "Move" and "Retry", whose button goes away. Closing gives the focus to `common_list` when the page was opened from the row, else to the first tile (the one for adding when there is no game). `keys` takes Esc also while the page shows.
- The list in the title bar gets a row between Meta and the log, with the icon and `move_title`, only while `old` is there and no game is open. Id `move-row`. Opening the list sends `LookForOld`. The row closes the list with `close_list` and opens the page.

**`moving.rs`**: one card in the middle, width `layout.card`, made like the card of a game (corner 8, border 1, `with_shadow`), but in the colours of the shelf (`colours.flyout`, `colours.line`), because the window follows the theme here.
- Head: icon and `move_title`, 20, semi-bold, heading level 1.
- Up to three groups, each only when it has something. On the left a plus (added) or a bin (removed), then the title, below it the names in `muted`, one line each with an ellipsis; the tooltip of a game is its full path. SteamVR shows only its title. On the right the shield with its tooltip for the hooks; after the move a check, or a cross in `critical` with the reason below, when there is one. The groups lie in a `ScrollView` of at most 260.
- `MoveNoReturn` with the warning icon, when hooks or manifests are there and nothing is done yet.
- Buttons on the right: "Not now" and "Move" (accent). While it runs, a `ProgressRing` in their place. After a failure "Not now" and "Retry". After the move, or when only the uninstaller is left, "Keep" and `uninstall_old` (accent), which starts it and closes the page.
- Without an uninstaller the page closes when the move is done.
- Ids: `move` (the card), `move-games`, `move-hooks`, `move-steamvr`, `move-start`, `move-later`, `move-uninstall`. The groups carry their state as help text, like the steps of a start. The end of the move and a failure are announced like the steps.

New icons, all from Segoe Fluent Icons: import `E8B5`, bin `E74D`, shield `EA18`. Look at them in the pictures of CI and change the number when the wrong one shows.

### 3.5 Installer (`installer/oxivr.iss`)

```ini
#if Ver < 0x06070000
  #error Inno Setup 6.7 or newer is needed
#endif
[Setup]
AppId={{<one new GUID, never changed later>}
AppName=OxiVR
AppVersion={#Version}
AppPublisher=ThePhaseless
AppPublisherURL=https://github.com/ThePhaseless/OxiVR
PrivilegesRequired=lowest
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={autopf}\OxiVR
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableFinishedPage=yes
DirExistsWarning=no
AllowCancelDuringInstall=no
CloseApplications=no
SetupMutex=OxiVR-Setup
UsePreviousLanguage=no
WizardStyle=modern dynamic
SetupIconFile=..\crates\oxivr-app\oxivr.ico
WizardSmallImageFile=..\crates\oxivr-app\oxivr.png
WizardSmallImageFileDynamicDark=..\crates\oxivr-app\oxivr.png
UninstallDisplayName=OxiVR
UninstallDisplayIcon={app}\oxivr.exe
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=OxiVR-Setup
[Languages]   ; en = compiler:Default.isl (first, so it is the fallback), pl = compiler:Languages\Polish.isl, ShowLanguageDialog=no
[Files]       ; Source: "{#Package}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]       ; Name: "{autoprograms}\OxiVR"; Filename: "{app}\oxivr.exe"
[Run]         ; Filename: "{app}\oxivr.exe"; Flags: nowait skipifsilent
```

A comment at `[Files]` says decision 3: a dropped file gets its own line in `[InstallDelete]`, never a pattern.

`WizardStyle` stays without `windows11`: that one replaces the message boxes of Windows in the light theme.

Messages in both languages, short: `WizardReady` = `OxiVR`; `ReadyLabel1` „Jedno kliknięcie i gotowe.” / "One click and it is done."; `ReadyLabel2b` empty; `WinVersionTooLowError` and `OnlyOnTheseArchitectures` „OxiVR wymaga 64-bitowego Windows 11.” / "OxiVR needs 64-bit Windows 11."; `ConfirmUninstall` „Odinstalować OxiVR?” / "Uninstall OxiVR?"; `UninstalledAll` „OxiVR odinstalowane.” / "OxiVR is uninstalled."; `UninstalledMost` „OxiVR odinstalowane. Część plików została.” / "OxiVR is uninstalled. Some files are left.". Inno Setup shows one of the last two at the end of every uninstall that is not silent. Own messages: `InUse` „Zamknij OxiVR i uruchomione gry.” / "Close OxiVR and the running games."; `Elevated` „Uruchom bez uprawnień administratora.” / "Start it without administrator rights."; `KeepData` „Usunąć też Twoje nazwy gier, dodane gry i wybrane środowiska?” / "Also delete your names of games, added games and chosen runtimes?".

`[Code]`, about 70 lines:
- `IsSilent`: `UninstallSilent` when `IsUninstaller`, else `WizardSilent`. Each of the two exists only in its own program.
- `IsElevated`: `GetTokenInformation(TokenElevationType = 18)` of the own token gives 2 (full half of a UAC pair).
- `MayRun`: `False` when `IsElevated`, with a `MsgBox(Elevated)`, or only a line in the log when `IsSilent`.
- `IsFree`: a loop over `{app}\oxivr*` with `SaveStringToFile(File, '', True)`. When one fails: with `IsSilent` a line in the log and `False` at once; else `MsgBox(InUse, mbError, MB_RETRYCANCEL)`, "Retry" looks again, "Cancel" gives `False`. No folder means free.
- `InitializeSetup`: `MayRun`, and `not (WizardSilent and CheckForMutexes('OxiVR-Setup'))`, because Inno Setup would show a box for a second installer.
- `NextButtonClick(CurPageID)`: `(CurPageID <> wpReady) or IsFree`. A comment says why this is not in `PrepareToInstall`: its text would be a box in a silent run.
- `InitializeUninstall`: `MayRun and IsFree`, so a running game is named before any question.
- `CurUninstallStepChanged`:
  - `usAppMutexCheck` (after the question of Inno Setup, before the first change): when not `UninstallSilent` and `player.json` or `player.broken.json` exists, `MsgBox(KeepData, mbConfirmation, MB_YESNO or MB_DEFBUTTON2)`; in every other case the data stays. Then `IsFree` again, and `Abort` when it stays busy: a game may have started while a question was open.
  - `usUninstall` (before the first file goes): `Exec('{app}\oxivr.exe', '--unregister', …, SW_HIDE, ewWaitUntilTerminated)`; the code goes to `Log`.
  - `usPostUninstall`: in `{%LOCALAPPDATA|{localappdata}}\OxiVR`: `DelTree` of `logs`, delete `games.json`, `oxivr.vrmanifest`, `*.tmp`, and with "Yes" the two files of the player; then `RemoveDir`, which works only for an empty folder. The variable comes first because our programs use it too. The default keeps an empty one from pointing at the root of a drive. One constant function gives this folder, so all places agree.

**`ci/installer.ps1 -Target <folder> -Out <folder> [-Older <folder>]`**: makes a new package folder beside `-Out` and fills it like today's step "Collect the package" (the same renaming, `app-sdk.ps1 -Package`, documents). Reads the version from `Cargo.toml` and runs `ISCC.exe` from `Program Files (x86)\Inno Setup 6` with `/DPackage`, `/DVersion`, `/O`. `-Older` also builds an installer with the version `0.0.1` from a copy whose `gry-nieobslugiwane.md` has another text, whose `oxivr.exe`, `oxivr-launch.exe` and `oxivr.dll` have one more byte at the end, and which has one more file, `dropped.txt`. It leaves the package folder for the tests and stops at every exit code other than 0.

### 3.6 Test tools and tests

**`oxivr-testopenvr`**
- Function 1 writes `RemoveApplicationManifest<TAB>path`. Mode `keep` makes it fail. Mode `deaf` makes every connection fail. In `off` a Utility connection works and a Background one does not. Every call still notes the kind of the connection.
- The mode comes from a file and no longer from `OXIVR_TEST_OPENVR_MODE`: `openvr.mode` beside the file that `OXIVR_TEST_OPENVR` names (`with_extension("mode")`), read at each call. So a test can change it while the window is open. No file means that all works; an unknown word still ends the process. Unit tests with a file in the temp folder: missing, a known mode, changed between two reads.

**`library.rs`**
- `set_mode` writes `openvr.mode`; the line for the old variable in `command` goes. `steamvr_answers` and `registers_a_starting_steamvr` stay as they are and must still pass.
- `install_steamvr` also writes `"config": [<big>\SteamVR-config]` and makes that folder. `pub fn steamvr_config(&self) -> PathBuf` returns it, for `appconfig.json` and `vrappconfig\*`.
- `calls`, `reg`, `start_steamvr`, `set_mode` and `start_game_with` become public.

**`state.rs`**: `State::of(folders, keys)` reads files (path, length, content or hash) and registry keys (`reg query <key> /s`) into a `BTreeMap<String, String>`. `assert_same(before, after)` lists what is new, gone or different. A second function counts entries with `oxivr` in all of `HKCU\Software` and `HKLM\SOFTWARE`, except for a short constant list of places where Windows itself notes programs that ran (`MuiCache`, `AppCompatFlags`, `Explorer\FeatureUsage` and the like, each with a comment). Complete the list from the first CI run only with places that Windows writes.

**`window.rs`**: today `App` always starts `oxivr-app.exe` of the target folder and waits for the tile `ADD`. Its opening is split into the start and the wait, which gives:
- `App::open`, as today;
- `App::open_on_move`, which waits for the element `move`, because the shelf is not in the tree while the page shows;
- a way with another program file, and one that takes over a window that something else opened. Both wait for `ADD`.

The helper that sets the rights of an object becomes public and gets the rights and a handle, so it works for a registry key. The helper that waits for the focus gets a form that looks at the id.

**`takeover.rs`** (job `windows`). A made-up Revive from names and texts alone: `ReviveInjector.exe`, `ReviveOverlay.exe` with any content, `Uninstall.exe` as a copy of Windows' `cmd.exe`, manifests, registry, links on the desktop, `appconfig.json` in `steamvr_config()` with Revive's paths, ours and a foreign one. A guard removes keys and links also after a failure. The stand-in does not change `appconfig.json`, so a test that opens the window again first takes the removed paths out, as SteamVR does.

| Test | Shows |
|---|---|
| `moves_from_revived` | The page opens by itself, the focus is on its card, and it names two games, one hook, SteamVR. A third link, to a game that `player.json` has already, and a second link to one of the two are not offered. After Move: names and paths in `player.json`; the hook's key is gone; a key with a second value keeps that value; a foreign debugger stays; the stand-in saw exactly Revive's manifests; colours, links, files of Revive, the foreign manifest and everything else are the same. After "Keep" the row opens the page again: no games, no hooks, no SteamVR, only the uninstall offer, and it starts `Uninstall.exe`. After a restart no page opens. Pictures of each state in both themes |
| `closing_the_page_changes_nothing` | Esc right after the page has opened, without a click before it; Back; "Not now"; each compared, only `move_settled` is new. The row in the title bar opens the page again, and after closing it the focus is on the button of the list. A game that disappears from the disk while the page is open is no longer offered. With a broken `player.json` no page opens by itself, and the file stays as it is, also after the page was opened from the row and closed |
| `refused_rights_change_nothing` | The key forbids changes: the page shows the failed part, no game was added, SteamVR was not asked. With the rights back, Retry finishes |
| `steamvr_does_not_answer` | One open page. `set_mode("deaf")`, Move: failed part with "SteamVR does not answer", no uninstall offer. `set_mode("keep")`, Retry: failed part with "The entries could not be removed". `set_mode("")`, Retry: done. `player.json` has each game exactly once although the move ran three times |
| `the_old_layout_of_revive` | HKCU key, `Revive\ReviveInjector_x64.exe`, `support.vrmanifest` |
| `hooks_without_an_old_program` | Only a hook is left: it is offered and removed. A second one whose name has a `%` is not offered, stays, is in the log once and does not stop the move |
| `nothing_without_revive` | No page, no row, also with a foreign debugger and a foreign desktop link |

**`install.rs`** (job `installer`; `OXIVR_TEST_SETUP`, `OXIVR_TEST_OLDER`, `OXIVR_TEST_PACKAGE` name the files; everything runs `--as-user`). Silent runs use only `/VERYSILENT`, and never `/SUPPRESSMSGBOXES`. A silent uninstall runs exactly the `QuietUninstallString` from the registry. So a box would hold the program up and the test would fail. An uninstall with pages ends with the box `UninstalledAll`, which the tests wait for and close.

| Test | Shows |
|---|---|
| `one_click_installs` | The page in English, and in Polish with `/LANG=pl`; the button; the window of the installed `oxivr.exe` opens; the installed files equal the package; Start menu link with our exe; entry in "Installed apps" with name, version, icon. Pictures |
| `an_update_replaces_all` | Older with `/LANG=pl`, then new without it: every file of the package is there with its content, the version is the new one, the page is in the language of Windows, the player's data stays. `dropped.txt` may still be there. A silent uninstall then removes the whole folder, `dropped.txt` too |
| `an_update_waits` | Once with the open window, once with a running game started from the installed launcher. Silent: exit code 1 without a box, every file is still the old one, the program still runs. With pages: the box shows; Cancel leads back to the page with "Install" and nothing has changed; again, the program is closed, Retry finishes |
| `uninstall_leaves_nothing` | State before; install; games into SteamVR; one start of a game; the window; made-up per-app files in `steamvr_config()`, ours and foreign; uninstall. State after equals the one before: programs folder, Start menu, desktop, data folder, SteamVR's folders, Meta's library with its game, registry. The stand-in saw the automatic start off and the removal |
| `uninstall_without_steamvr` | Modes `off` and `deaf`: exit code 0, nothing left |
| `uninstall_asks_for_the_data` | Buttons "No" and "Yes" of the question; the silent uninstall keeps the data and shows no box |
| `uninstall_waits` | With a running game nothing is changed, with the box and silently (exit code 1). Once more with a game that starts while the question about the data is open: after the answer the box shows, Cancel ends with exit code 1, and every file, the registry and the data are still there |

The uninstaller deletes its own exe after its process has ended, so the tests wait for the folder to go. All waits use `wait`.

### 3.7 CI

- Job `windows`: step "Move tests" (`takeover::`) after the window tests. The package steps go. `oxivr_testopenvr.dll` joins `e2e-programs`. Pictures through `ci/pictures.ps1`.
- New job `installer`: `needs: windows`, `windows-2025`, limit 30 minutes:
  1. checkout, toolchain, cache of the Windows App SDK (same key);
  2. `cargo build --release -p oxivr -p oxivr-launch -p oxivr-app -p oxivr-testgame`;
  3. download `e2e-programs`; copy `e2e.exe`, `oxivr_testloader.dll`, `oxivr_testopenvr.dll` from `target/debug` to `target/release`; set `OXIVR_TEST_TARGET` to the full path of `target/release`;
  4. `ci/app-sdk.ps1` and `ci/setup-windows.ps1` for `target/release`;
  5. `ci/installer.ps1 -Older`;
  6. `swap::`, `install::`;
  7. upload `OxiVR-Setup.exe` with `archive: false`;
  8. `ci/setup-windows.ps1 -XRMimic xrmimic-dist`, `xr::`;
  9. pictures, logs and reports as in the other jobs, also after a failure.

  Before each group check with `--list` that it has tests, as the job `graphics` does.
- `ci/sandbox.ps1`: add `takeover::` to the default groups. `install::` runs only in the job.

### 3.8 Documents

- `docs/opis.md`:
  - Short parts "Instalacja" and "Przejście z Revive lub Revived" in "Co widzi gracz"; "Migrator" with decisions 8 to 15; "Wymagania": what the installer refuses, all other states are in the window; "Zostawione wykonawcy" no longer lists the installer.
  - Two sentences promise a clean uninstall: „Odinstalowanie cofa wszystkie zmiany w systemie.” in "Co widzi gracz" and „Po odinstalowaniu nie ma śladów OxiVR w systemie.” in "Kiedy uznajemy projekt za udany". Both get the same exception: „Wyjątki: dane gracza, gdy zdecyduje się je zostawić, i jedna ścieżka na liście SteamVR, gdy był wyłączony. SteamVR usunie ją przy następnym starcie.”
- `README.md`: "Stan" says stage 7 of 8 and what was and was not tried on a real computer. "Jak używać" starts with the installer: download `OxiVR-Setup.exe` from GitHub Actions, one click, update by running the newer one, uninstall in "Zainstalowane aplikacje", what happens to the data, the move. The effect of an unsigned file, plainly: SmartScreen shows a blue warning, "Więcej informacji" and "Uruchom mimo to" go on; with Smart App Control switched on Windows blocks the file and offers no way past it. Folder of the programs for the command line: `cd "$env:LOCALAPPDATA\Programs\OxiVR"`. A player who used the unpacked folder installs, opens the window once and deletes that folder. A desktop link of Revive is dead after Revive's uninstaller and may be deleted. The table of crates, the test groups and the building of an installer.
- `README.md`, one short list "Próba instalatora", about 15 minutes: install and note the SmartScreen text; start SteamVR and one game in the headset; run the installer again while the game runs, then after closing it; the move on a computer with Revive, including the question of Windows, and Revive's uninstaller; uninstall with SteamVR running, close and start SteamVR, look for OxiVR entries and `vrappconfig\oxivr.*`; once more with SteamVR off. Send back notes and logs, which must be copied before uninstalling.
- The older trials say "zainstaluj" instead of "rozpakuj paczkę".
- `docs/lista-zachowan.md`: a table "Instalator i przejście z Revive" with every new test, the new groups in the list at the top; `tests/checklist.rs` finds `install::` and `takeover::` by their file names. "Czego nie sprawdza żaden test": Windows older than 11, SmartScreen, the real question of UAC, the move in a window started as administrator.
- `docs/licencje.md`: "instalator" instead of "paczka"; new part on Inno Setup, whose code is in the installer and the uninstaller, with its copyright lines and link; the texts of Microsoft are in the installed folder.
- `docs/biblioteki-gier.md`: the table of traces of section 0 as it stands there, removal of a manifest, the `config` folder, open question about `vrappconfig`.
- `docs/plan-etap-1.md`: row M7 as built; the line about code signing: no certificate for now.

## 4. Verification

On the Linux host, for every unit with Rust code:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```
```bash
RUSTUP_TOOLCHAIN=stable CARGO_TARGET_DIR=target/wingnu cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
```

- Unit tests of 3.1 and of the stand-in run there. Windows unit tests and all e2e tests are built there and run in CI.
- `installer/oxivr.iss` and the PowerShell scripts cannot run on the host. Their proof is the job `installer`.
- `cargo test -p oxivr-testgame --test checklist` after the documents.
- `git grep OXIVR_TEST_OPENVR_MODE crates ci` finds nothing.
- Exit check: all jobs `linux`, `windows`, `installer` and the three `graphics` are green on the last commit of `main`; the numbers of tests in `swap`, `library`, `window`, `xr`, `runtime` and `graphics` are not smaller than before.
- Look at the pictures of the installer and of the page in both themes: icons, cut texts, space.

## 5. Risks

- **The first CI runs find errors in the script** that no one could see here. The script is small, and the job shows Inno Setup's own error lines.
- **`runas` or the window of Setup behaves differently on the runner.** Then the tests show it at once. Do not skip them; `refused_rights_change_nothing` must still prove the refused way.
- **Noise of Windows in the comparison of the registry.** Compare chosen keys completely and search everything else only for `oxivr`.
- **An antivirus program holds a file for a moment**, so the installer asks to close OxiVR although nothing runs. Retry goes on.
- **A Utility connection may start parts of SteamVR** during the move. It happens only after the click, only when old entries are there, and for at most 30 seconds.
- **SteamVR may bring per-app files back** when it ends after the uninstall. The person's trial shows it.
- **An unsigned program that starts a hidden `cmd.exe` with administrator rights** may look strange to an antivirus program. The question of Windows names Microsoft's program, and the page says before what it is for.
- **Two copies of the old program**: only the one that Windows lists gets an uninstall offer. The SteamVR entries of both are found.
- **Unsigned installer**: SmartScreen for everybody, a full block with Smart App Control. Only a certificate changes that, and it is not in this milestone.
