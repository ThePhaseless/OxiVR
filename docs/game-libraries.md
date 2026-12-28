# Meta's game libraries, SteamVR's library, OpenXR runtimes and what Revive leaves

What OxiVR has to know to list the player's games, to enter them into SteamVR and to start them on the OpenXR runtime
that the player wants, and to take over the games of a player who comes from Revive or Revived. Research of 27 and 28
December 2026, for interoperability. No program of Meta was executed. Descriptions are in our own words.

Labels: **[O]** observed in a file, in code or in strings, **[D]** documented by the maker, **[3]** measured or done by
another open project and not by us, **[I]** inferred, **[U]** unknown.

Sources:

- Meta: the library service 1.16.0, the installer 1.115.0, the manifest of the package oculus-runtime 210, and the
  files of one Unreal game from the store.
- SteamVR: strings of `vrserver.exe` and `vrclient_x64.dll` and the web interface, build of 12 December 2026, as the
  project SteamTracking publishes them. A string shows that a feature exists, not its exact rules.
- OpenXR: the source and documentation of the Khronos loader 1.1.65.
- OpenVR: `openvr.h` 2.18.4, the open part of `openvr_api`, the OpenVR wiki and the issues of ValveSoftware/openvr
  (`#106` and so on).
- Other projects: ReviveNext, ed-unofficial-patch, Quest1-SteamOS, VipleStream, bs-manager, MelonLoader,
  MetaQuestTrayTool, Playnite, Revive. Only facts were taken from them, no code.
- For section 10: the public sources and the history of Revive and Revived.

## 1. Where the libraries are

| Fact | Label |
|---|---|
| Folder of Meta's software: HKLM, **32-bit view**, `SOFTWARE\Oculus VR, LLC\Oculus`, `Base` (REG_SZ), with a backslash at the end | [O] |
| New installations go to a folder `Meta Horizon`, old ones to `Oculus`, so no folder name may be assumed | [O] |
| Libraries: **HKCU** `Software\Oculus VR, LLC\Oculus\Libraries\<guid>`, value `Path` (REG_SZ). `DefaultLibrary` on the key `Libraries` holds a guid. Both registry views show the same key there | [O] |
| `Path` has the form `\\?\Volume{guid}\folder`, so it stays right when the drive letter changes | [O] |
| A second value, `OriginalPath`, holds the path with a drive letter. Meta's library service neither writes nor reads it | [3], [O] |
| The default library of old installations is `Base\Software`. Meta's setup enters it into the same list | [O] |
| `Base\CoreData` is a built-in library that is not in the list. It holds covers and programs from unknown sources | [O] |
| The list belongs to one Windows user. A program elevated with another account sees another list | [I] |

`GetVolumePathNamesForVolumeNameW` turns the volume into a drive letter or a mount folder. It wants the volume with a
backslash at the end and returns a list, which is empty for a volume without a letter [D]. `OriginalPath` may be old,
so OxiVR uses it only when `Path` is missing [I].

When a disk is away, its volume does not resolve or the folder is missing. The registry entry stays.

## 2. Folders of a library

| Folder | Content | Label |
|---|---|---|
| `Manifests\<name>.json` | full manifest of an installed package | [O] |
| `Manifests\<name>.json.mini` | the same, but `files` lists only names that end in `.exe` | [O] |
| `Software\<name>\` | files of the game | [O] |
| `Staging`, `tmp`, `swap`, `Downloads` | work in progress, never to be read | [O] |
| `Base\CoreData\Manifests` | `<name>_assets.json` for the pictures of each game, and the manifests of third-party programs | [O] |
| `Base\CoreData\Software\StoreAssets\<name>_assets\` | the pictures | [O] |

## 3. Manifest of a package

JSON in UTF-8 without a byte order mark [O]. Meta's own reader ignores unknown fields, compares names without case and
accepts a mark [I].

| Field | Type | Notes | Label |
|---|---|---|---|
| `canonicalName` | text | id, name of the file and of the folder. Form `<publisher>-<title>`, with no sign where the title starts | [O] |
| `packageType` | text | `APP`, `DLC`, `ASSET_BUNDLE`, `CORE_APP`, `ASSET_FILE` | [O] |
| `isCore` | bool | older mark of Meta's own programs | [O] |
| `thirdParty` | bool | may be missing. True for programs from unknown sources | [O] |
| `launchFile` | text or null | relative path with **either slash**; an absolute path for third-party programs | [O] |
| `launchParameters` | text or null | null in the manifests that ReviveNext met; Revive also met the text `None` | [3] |
| `launchFile2D`, `launchParameters2D` | text or null | a second way to start, without VR | [O] |
| `files` | object | can hold thousands of entries | [O] |
| `appId`, `version`, `versionCode`, `redistributables`, `manifestVersion` | | not needed by OxiVR | [O] |
| `displayName` | text | only in third-party manifests | [3] |

**A game** is a package with `packageType` = `APP`, where `isCore` and `thirdParty` are not true and `launchFile` is not
empty. The rule needs no names. Some points about it:

- DLC of today's packages is part of the game's own manifest [O].
- No field says whether a program is for VR or uses LibOVR [O]. Such programs stay in the list.
- Meta's app makes a third-party manifest for every VR program that it has seen running [D]. Many of them are Steam
  games, so OxiVR leaves these out, and the player can add an exe.
- Every logged-in user can write the manifests [O]. So `canonicalName` must be one plain folder name, and `launchFile`
  must stay inside the folder of the game.

A manifest does not prove that the game is there. See the row "Removal" below. The pictures outlive the game too.

## 4. What Meta's app changes, and in which order

| Event | Order | Label |
|---|---|---|
| Install | files into `Staging`, the folder renamed to `Software\<name>`, both manifests written, all in one transaction of the file system | [O] |
| Update | old folder renamed into `swap`, new one renamed into its place, manifests written, same transaction. The exe may get a new name | [O] |
| Update waits | manifest and mini file cut and written again in place, **without** a transaction, so a reader can meet half a file | [O] |
| Move on one volume | folder and manifests renamed in a transaction | [O] |
| Move to another volume | files copied, then manifests moved, then the old folder deleted. For a while the game is in two places, and rests can stay | [O] |
| Removal | folder deleted, then the manifest, then the mini file. An interrupted removal leaves a manifest without a game | [O] |

**Locks.** Meta opens a manifest without sharing [O]. While we have it open, Meta's step fails; while Meta has it open,
we get a sharing violation. So OxiVR reads the whole file at once, closes it and parses it afterwards. After a
violation or broken JSON it keeps what it knew and reads again on the next pass. An open file inside `Software\<name>`
would stop the rename of an update, so no handle stays open there.

**Notices.** Windows can drop notices about changes in a folder [D], and an open folder handle can stop "safely remove"
of a disk [I]. The window therefore looks at the folders every two seconds.

## 5. Names

No manifest of a store game holds the title [O]. Meta keeps titles in its own databases. One of them also holds data of
the player's account, so OxiVR opens none of them, and it asks no web page.

| Source, in this order | Label |
|---|---|
| Unity: second line of `<exe>_Data\app.info`, beside the exe | [I] |
| `ProductName` in the version resource of the exe. Unreal puts a small starter program first; its resource RCDATA 201 holds the path of the real exe, whose name is the better one | [O] |
| `canonicalName` with blanks and capitals. The publisher stays in it, because nothing marks its end | [O] |

The player's own name wins over all of them.

## 6. Pictures

Files in `StoreAssets\<name>_assets\`. The sizes are those that Meta makes for third-party programs [O]; store packages
use the same names, and probably the same sizes [I].

| File | Size | Used for |
|---|---|---|
| `cover_landscape_image_large.png` | 720 x 405 or 406 | SteamVR, `image_path` |
| `cover_landscape_image.jpg` | 360 x 202 | the same, when the large one is missing |
| `cover_square_image.jpg` | 360 x 360 | SteamVR, `image_path_capsule` |
| `small_landscape_image.jpg`, `icon_image.jpg`, `logo_transparent_image.png`, `original.jpg` | | not used |

## 7. Start of a game

- Program: `Software\<canonicalName>\<launchFile>`. `launchParameters` is one raw text behind the quoted path. Other
  projects start games this way, and they run [3].
- Working folder: the folder of the exe, as in Meta's own shortcuts [O]. What Meta's client itself uses is [U].
- `launchFile` may be a starter program that gives the real exe more arguments [O]. So OxiVR starts exactly this file
  and follows the programs that it starts.
- Whether a game uses LibOVR cannot be known before the start. The name of the library can be in a plugin, put together
  from pieces, and loaded late [O].
- `SteamAppId` and `SteamGameId` in the environment can give the game a wrong identity in SteamVR [3]. The launcher
  removes both.
- Meta's software: installed when `Base` and `Support\oculus-runtime` exist. It runs when the service `OVRService`
  runs, and that can be asked without administrator rights [O]. A stopped service is only a hint: a game may still
  start.

## 8. SteamVR

### Where it is

`%LOCALAPPDATA%\openvr\openvrpaths.vrpath` is JSON; the first element of the array `runtime` is SteamVR's folder [O].
`bin\win64\openvr_api.dll` in there has the exports `VR_InitInternal2`, `VR_GetGenericInterface` and
`VR_ShutdownInternal` [O]. Every program of the player can write the path file, so a process elevated through UAC must
not load a library that it names.

The first element of the array `config` in the same file is the folder of SteamVR's settings [O]. OxiVR uses two things
in it:

- `appconfig.json`: its array `manifest_paths` is SteamVR's list of manifests [O]. OxiVR only reads it, because it is not
  documented and holds the entries of others.
- `vrappconfig\<app_key>.vrappconfig`: what SteamVR keeps about one entry [O]. The uninstaller deletes the files of our
  keys and no others.

SteamVR's own OpenXR runtime is the manifest `steamxr_win64.json` in SteamVR's folder [O]. OxiVR recognises SteamVR's
runtime by this file name.

### Start and a missing headset

From SteamVR's logs on a computer with a wireless headset:

- `bin\win64\vrstartup.exe` starts SteamVR. The sessions that worked began with it [O].
- It does not start Steam. SteamVR then only asked for Steam in a message, and the wireless headset connected 6 s after
  the player had started Steam [O]. So OxiVR starts SteamVR with `steam.exe -silent -applaunch 250820`; the path of
  `steam.exe` is in `SteamExe` of `HKCU\Software\Valve\Steam`. That Steam starts itself and then SteamVR this way, also
  when it was off, is [I].
- With SteamVR up and the headset not connected, SteamVR refused 87 questions of OxiVR in a row, about 25 to 40 ms each,
  and stayed open [O].
- An OpenXR program that finds SteamVR off starts only `vrserver -waitformonitor`. While the wireless headset is not
  connected, SteamVR refuses the program with `VRInitError_Driver_WirelessHmdNotConnected`, and `xrCreateInstance` gives
  `XR_ERROR_RUNTIME_FAILURE` after about 6 s [O]. Such a lone server ends by itself before OxiVR asks again [I].
- The same refusal came with SteamVR up and the headset not connected yet [O].
- The driver of such a headset shows a placeholder device meanwhile, so the presence of a device proves nothing [O].

### Connection

A connection of the type Background never starts SteamVR. When SteamVR does not run, the error is 121 [D]. A SteamVR
that is just starting can give others. Repeated connects leak memory in SteamVR's library (`#195`, `#310`, `#467`), so
a short process of its own (`--sync`) does this work.

A connection of the type Utility (4) also works while SteamVR is off. It loads no drivers and is meant for installers
[D]. Whether it starts SteamVR for a moment is [U], so OxiVR uses it only for the move from Revive, after a click of the
player and with a time limit.

### Entries

A `.vrmanifest` is JSON with `source` and the array `applications`. Fields that OxiVR writes [O]:

| Field | Rule |
|---|---|
| `app_key` | ASCII letters, digits, `.`, `-`, `_`, at most 128 characters. SteamVR also uses it as a file name, so OxiVR writes it in lower case. A key that is already in another manifest is skipped |
| `launch_type` | `binary` |
| `binary_path_windows` | absolute path; SteamVR skips an entry with a wrong one |
| `arguments` | one text |
| `image_path`, `image_path_capsule` | absolute path. The interface prefers the second one |
| `strings.en_us.name` | the name. Which language SteamVR takes when one is missing is [U], so there is always `en_us` |
| `is_dashboard_overlay`, `is_internal` | only for our entry `oxivr.sync` |

- The file is UTF-8 **without** a byte order mark (`#1382`). `AddApplicationManifest` wants an absolute path with
  backslashes only [3].
- An entry with `bTemporary` = false stays after a restart of SteamVR [D].
- SteamVR does not watch the file. It reads it at its own start [O] and after another `AddApplicationManifest` [D,
  `#106`]. Whether an open list changes at once is [U], so OxiVR promises only "after the next start".
- **A manifest that is missing at the start of SteamVR leaves its list** [O], [3]. OxiVR therefore replaces the file and
  never deletes it.
- **Removal.** `RemoveApplicationManifest` takes a manifest off the list [D]. It is function 1 of `IVRApplications_008`,
  right after `AddApplicationManifest` [O]. OxiVR gives it the path exactly as the list has it [I]. Without a running
  SteamVR the uninstaller of OxiVR leaves its path on the list, and SteamVR drops it at its next start, as above.
- SteamVR starts only entries with `is_dashboard_overlay` by itself [D]. `is_internal` hides the entry. `oxivr.sync` is
  such an entry: it draws nothing and ends at once. ReviveNext works in the same way [3].

### Keys of OxiVR

| Key | Game |
|---|---|
| `oxivr.game.<canonicalName>` | from a library, in lower case |
| `oxivr.game.x<16 hex digits>` | the same, when the name has other characters or is too long. The digits are the FNV-1a hash of the name |
| `oxivr.added.<16 hex digits>` | added by the player. The digits are the hash of the path |

An entry holds only the key. The launcher looks for the game at each start, so an old entry still works after a move or
an update.

### Identity and a failed start

- SteamVR gives the program that it starts the variable `STEAMVR_APPKEY`, and its library in the game reads it [O], [3].
  The game inherits it from our launcher [I]. Without it, an OpenXR program gets a generated key and no picture [3].
- SteamVR's own programs would inherit the variable too when a game starts SteamVR. The launcher sets it by itself only
  when `vrserver.exe` runs already [I].
- SteamVR waits for a program that it started and that never connects. The next start can then fail as "already running"
  [3, on SteamOS]. The launcher cancels such a start with `CancelApplicationLaunch`.
- After a game started from the library has ended, SteamVR may end too [3].

### On the headset

The games are in the library under "Non Steam", called "Other Apps" before autumn 2026 [3]. On the Steam Frame these
entries show no picture, whatever the manifest says. The same build of SteamVR shows them on a Quest through Steam
Link [3].

## 9. OpenXR runtimes

### Which ones there are

All keys are in HKLM, 64-bit view, under `SOFTWARE\Khronos\OpenXR\1`.

| Fact | Label |
|---|---|
| `ActiveRuntime` (REG_SZ) is the manifest of the runtime that Windows uses | [D], [O] |
| `AvailableRuntimes` is a key. The name of each value is a manifest, the value a DWORD; every number but 0 switches the runtime off | [D] |
| A manifest is JSON. `runtime.library_path` is the library, relative to the manifest's folder. A bare file name is searched by Windows. `runtime.name` may be missing | [D] |
| The variable `XR_RUNTIME_JSON` names a manifest and wins over `ActiveRuntime` | [D] |
| A process with a high integrity level ignores this variable. The level decides, not the elevation of the token | [O] |

A runtime whose manifest or library cannot be read is broken. The window lists it only while it is chosen.

### Which one a game gets

| Start | Runtime |
|---|---|
| From SteamVR's library | SteamVR's own one. The player wears a headset in SteamVR already |
| From the window, "Play once on…" | the one picked there |
| Any other start by key | the game's own choice, else the common one, else that of Windows |
| By path, `oxivr-launch.exe <game.exe>` | `XR_RUNTIME_JSON` of the caller, else that of Windows |
| With administrator rights, by any way | `ActiveRuntime`. The launcher logs that a choice was ignored |

The launcher passes the choice in `XR_RUNTIME_JSON`, so nothing in the registry changes.

### Does its client run?

Asking a runtime for a headset can start its programs. So for the headset icon OxiVR first looks for a running program
from the folder of the runtime's manifest, or from the folder above it when that one holds an exe [I]. This rule needs
no names. It has two limits:

- A service that always runs, such as Meta's, always counts as a running client.
- A runtime whose manifest lies in the Windows folder or in the root of a drive is never asked, because some program
  always runs from there. The headset icon then stays pale.

A start on SteamVR is different: there the player wants SteamVR to run. OxiVR starts it when no program from its folder
runs, and asks only once `vrserver.exe` is there, because an earlier question would start a second server [I].

### Is a headset connected?

`oxivr.exe --headset` makes an OpenXR instance without a session and calls `xrGetSystem`. The error
`XR_ERROR_FORM_FACTOR_UNAVAILABLE` means that no headset is there [D]. It is a process of its own, because a runtime's
libraries can crash and may stay loaded.

For the icon OxiVR asks only the common runtime and only while its own window is the active one: when it becomes active,
when the client starts, when the runtime changes, when a game has ended, and then about every ten seconds. While a
game from the list runs it does not ask, and the last answer stays. Whether every runtime leaves another VR program
alone during such a question is [U].

While a start waits, OxiVR asks the runtime of that start with the same program, also when its window is in the
background. Any end but "yes" means "not yet", because a refusal is SteamVR's way to say that no headset is connected.

### Runtimes that load LibOVR

- Meta's OpenXR runtime loads LibOVR by its usual name, `LibOVRRT64_1.dll`, and it can do so whenever one of its
  functions is called [O]. A game asks for the same file, so the path does not tell who wants it.
- OxiVR in the game therefore looks at the call stack of the loading thread. When our own OpenXR loader or the library of
  the runtime is on it, the load is left alone. Every other one gets OxiVR. The launcher names the runtime's library in
  `OXIVR_RUNTIME_LIBRARY`.
- The limit: a game can bring an OpenXR loader of its own. If the library of its runtime has the name of LibOVR too, that
  one load gets OxiVR, because nothing tells it from a load of the game. The log line `the game loads <file>, it gets
  OxiVR` shows it.

### Games without Meta's software

The code for LibOVR inside a game looks in `LIBOVR_DLL_DIR` first and then in Meta's folder [O]. The one of SDK 1.9 does
not know that folder: after the variable it uses only the search of Windows, which includes `PATH` [O]. Meta's setup adds
its folder to `PATH`, but programs that were already running then keep the old one and pass it on to the games that they
start. A process with a high integrity level ignores the variable [O]. When the variable is not set, the launcher sets it
to Meta's folder, or to OxiVR's folder when Meta's file is missing. SDKs 1.3 to 1.55 that we checked also want Meta's signature on the file; 1.64 does not. The versions
between were not checked [O]. OxiVR changes nothing about that check, so such a game needs Meta's software.

## 10. What Revive and Revived leave

All of it is [O]. OxiVR reads it to offer the move, and section "Migrator" of `project.md` says what it changes.

| Trace | Where |
|---|---|
| Folder of the program | default value of `HKLM\SOFTWARE\Revive`, 32-bit view; before September 2019 `HKCU\Software\Revive` |
| Injector | `ReviveInjector.exe`; before 2020 `Revive\ReviveInjector_x64.exe` |
| Uninstaller | `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Revive`, 32-bit view, `DisplayName` "Revive Dashboard" or "Revived Dashboard", `UninstallString` = `Uninstall.exe` in the folder. Both programs use the same two keys |
| `hook.cmd` (since 2021) | `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\<exe>`, value `Debugger`, which starts `ReviveInjector.exe` of the folder. It refuses an exe that has a key already, so the key is entirely its own. It holds a file name and no path |
| Games added by hand | only the tray item "Shortcut…" (since 2023) keeps something: a link on the desktop to `ReviveInjector.exe` with the path of the game in its arguments. The icon is the exe itself. "Inject…" keeps nothing |
| SteamVR | `app.vrmanifest`, `revive.vrmanifest`, `support.vrmanifest`, `support-*.vrmanifest` in the folder; every key starts with `revive.` |
| Settings | `HKCU\Software\Revived`: colours, runtime, paths |

Revive's dashboard enters its manifests into SteamVR again at each start. So removing the entries does not break a
Revive that the player keeps.

## 11. Open points

| Unknown | What OxiVR does |
|---|---|
| Does SteamVR pass `STEAMVR_APPKEY` to our launcher on Windows? | The launcher logs it. A person compares the keys in SteamVR's log |
| Does a cancelled start free SteamVR on Windows? | It cancels in any case. A person checks a second start |
| Does the list in SteamVR change at once? | It says "after the next start" |
| Does a question about the headset disturb another VR program of the same runtime? | For the icon it asks only while its own window is active. A start that waits asks until it has a headset. A person plays a game that OxiVR does not know with the window open |
| Does a refused question leave SteamVR quiet, also while SteamVR is still starting? | It asks again at a later look, and the wait ends at its limit. A person watches SteamVR during a wait |
| Does Steam start SteamVR with `-applaunch` when Steam itself was off? | When Steam cannot be started, OxiVR starts `vrstartup.exe`. Otherwise the wait ends at its limit. A person tries a start with Steam closed |
| Does SteamVR write `vrappconfig\oxivr.*` again when it ends after OxiVR was uninstalled? | The uninstaller deletes the files once. A person looks after the next start of SteamVR |
| Where does Virtual Desktop keep its manifest? | The rule for the client also looks one folder up |
| Which sizes do covers of store games have? | The window scales them, SteamVR gets the file as it is |
