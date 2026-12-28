# OxiVR: roadmap to 1.0 and detailed plan for milestone 1

Binding source: `docs/opis.md`. Behaviour reference: `docs/zachowanie-libovr.md` (called "the behaviour doc" below). "Bug N" means row N of our list of Revived defects, which is not part of this repo. "XRMimic" is the OpenXR simulator that CI uses as runtime: https://github.com/rdeioris/XRMimic (Rust, MIT OR Apache-2.0). Everything said about it here was read or run at commit `ffcbb569c7990d449bf7c3b7a937a12c0b02f596` (release 0.1.0, 15 December 2026).

## 0. Roadmap to version 1.0

Each milestone gets its own detailed plan when it starts. Every milestone keeps all earlier automatic checks green.

| # | Milestone | Visible or measurable result | Exit check | Depends on | Human test on Windows with a headset |
|---|---|---|---|---|---|
| M1 | Vertical slice (this plan) | Our test game, started by our launcher, gets our DLL instead of Meta's file, draws two eyes with D3D11, reads head and hand poses and writes a pass/fail report | GitHub Actions Windows job is green: every e2e test passes on XRMimic, the call audit is clean, and the Khronos validation layer ran and reports no error | An XRMimic version that meets section 1.5 (made in another session) | Run the CI artifact on SteamVR: the report has no `fail`, the grid floor stands still, the hand cubes follow the hands. Copy the logs back. |
| M2 | Complete D3D11 picture | Test game room "image and layers": depth, quad, cylinder, cube, head-locked, bottom-left origin, EyeMatrix, multires, MSAA, mips, format conversion, desktop mirror, FOV stencil | Pixel checks of every layer type in CI | M1 | Look at the layer room; confirm text panels, cylinder, cube and mirror |
| M3 | Controls, sound, room; first real games | Touch buttons, gamepad, constant and sampled vibration, headset speakers and microphone, boundary, recentering, helper exports, session properties. Connected controllers are known right after `ovr_Create`. The launcher follows child processes. `ovr_Detect` inside a game sees a headset (event `OculusHMDConnected`). | CI rooms green, and Dance Central VR runs for 30 minutes | M2 | Play Dance Central VR; feel the vibration; listen on headset audio; measure the hand pose offset |
| M4 | D3D12, OpenGL, Vulkan | The test game passes the same rooms with every graphics API | The automatic suite passes with all four APIs (software adapters in CI: WARP, Mesa) | M2 | One short run per API on a real GPU |
| M5 | States, old SDKs, full test game | Headset removed, SteamVR menu open, connection lost, refresh rate or IPD changed in game, log callback, SDK 1.3-1.64 profiles. Measuring mode for Meta's runtime. Every bug from the list that is visible through LibOVR calls has a test. | Suite passes for all version thresholds; a checklist maps each LibOVR-visible bug number to a test | M3, M4 | Take the headset off and on, open the menu, switch SteamVR off. If someone has a Meta headset: run measuring mode. |
| M6 | Game list, launcher window, SteamVR library | The player sees owned games with name and cover in SteamVR and in our window, adds an `.exe`, starts one copy only, reads errors and the log. The window shows whether SteamVR and the Meta software are ready. Oculus library games that do not use LibOVR are listed too and start normally, without the swap. A public list names the games that block the swap; they get a clear message, never a bypass. | Tests on made-up Oculus libraries, including other disks, moved, removed or updated games, and a game without LibOVR that starts and in which the swap does nothing. Tests of the state display with SteamVR or the Meta software missing. | M3 | Start a game from the SteamVR library and from the window; double-click once; start one game without LibOVR; close SteamVR and look at the state display |
| M6b | New window: shelf with covers, steps of a start, choice of the OpenXR runtime (`docs/plan-okno.md`) | The player starts a game with one click and sees how far it has come, ends or retries it there, chooses the OpenXR runtime for all games, for one game or for one start, and sees whether a headset is connected. Games start without Meta's software where their SDK allows it. | The tests `window::` and `runtime::` are green on the runtime files that the package holds, and the pictures of the artifact `window` match the approved design | M6 | Look at the window in Windows 11; start games on SteamVR, Virtual Desktop and Meta's runtime; plug the headset in and out; play a VR game that OxiVR does not know while its window is open |
| M7 | Installer, uninstaller, move from Revive or Revived (`docs/plan-etap-7.md`) | `OxiVR-Setup.exe` installs for one user with one click and opens the window. It updates only when no file of OxiVR is in use. A page in the window lists what the move adds and removes, and changes nothing before a click. The uninstaller asks about the player's data and leaves no other trace, except one path on SteamVR's list when SteamVR is off. | CI builds the installer from release programs, installs, updates, uninstalls and compares registry and files before and after (`install::`). The move runs on a made-up Revive (`takeover::`). | M6, M6b | Install, update and uninstall with SteamVR on and off, note the SmartScreen warning, move on a machine that has Revive or Revived |
| M8 | 1.0 | The agreed game list works at least as well as in Revived through OpenVR | 30 minutes per game, or an entry in the public list of open problems | M5, M7 | Play the agreed games |

Facts found while planning that shape later milestones:

- The Khronos runtime inventory lists the extensions of SteamVR 2.19 on Windows. It has `XR_KHR_composition_layer_depth`, `XR_KHR_visibility_mask`, `XR_EXT_user_presence`, `XR_FB_display_refresh_rate`, `XR_EXT_local_floor`, `XR_META_performance_metrics`, D3D11, D3D12, OpenGL, Vulkan and `XR_KHR_win32_convert_performance_counter_time`. It has **no** cylinder layer, **no** cube layer and **no** audio device extension. M2 must draw cylinder and cube itself. M3 must find the audio devices through Windows.
- The code still asks the runtime which extensions it has. This list never becomes a name or version check.
- XRMimic offers cylinder and cube layers and `XR_OCULUS_audio_device_guid`, which SteamVR does not. Its device file has the key `extensions=`. M1 leaves it empty. M2 and M3 add only names that SteamVR has, so CI follows the path that SteamVR needs.
- XRMimic changes its behaviour for the engine names `Chromium` and `Unity`. OxiVR always sends the neutral application and engine name `OxiVR`, never the game's name.
- XRMimic's `/v1/capture/eyes` shows only the first projection layer of a frame. The other layers appear only in the picture of its window. M2 must plan its pixel checks with that in mind.
- M5 needs a way to make an OpenXR call fail on purpose (session lost). XRMimic has none. M5 asks for it then.
- M2 also settles two rules that M1 leaves simple: what the original shows from a texture array (M1 shows slice 0), and what it does when a game brings a second D3D11 device into the same session (M1 returns -1009).
- `XR_MND_headless` is worth a look in M3: it could make controllers known right after `ovr_Create` (see 1.1).

**Taken by the user separately:** whether the GitHub repository is private or public, and the permission to push. No unit depends on these. Section 4 lists what stays unproven until a push.

---

# Milestone 1

## 1. Approach

### 1.1 Three ways to connect a LibOVR game to OpenXR

LibOVR and OpenXR differ in three ways that decide the design:

- `ovr_Create` has no graphics device, but an OpenXR session needs one. LibOVR must still report FOV and refresh rate at once. OpenXR gives FOV only through `xrLocateViews` in a session that was begun with the same view configuration.
- A LibOVR colour texture has exactly the format the game asked for, so `CreateRenderTargetView(texture, NULL)` works. The OpenXR spec says D3D11 swapchain images are typeless whenever a typeless format exists. A NULL view description then fails (bugs 161, 162, 171).
- LibOVR lets a game commit a texture more than once per frame. OpenXR can then block, because all images are in use (bug 22).

| Approach | Cost | Consequences |
|---|---|---|
| A. Give the runtime's swapchain images to the game (as ReviveXR does) | Least GPU work | Breaks the format promise. Needs hooks on the game's D3D11 device to repair NULL views. Double commits can freeze. Mirror cannot legally read a released image. A new session makes the game's textures invalid. |
| B. **Our own textures on the game's device, copied into the runtime's swapchain in `EndFrame`** | One GPU copy per committed texture per frame, one extra set of textures in memory | Exact format, MSAA and view rules. No D3D hooks. At most one acquire per texture per frame, so no freeze. Mirror and mips become simple later. |
| C. Our own D3D11 device for the whole session, shared textures with the game | The same copy plus cross-device fences and shared handles | One session for the whole run, but D3D11 cannot share MSAA and some depth and compressed formats, so extra paths are needed for exactly the difficult cases. |

**Chosen: B.** It is the least code that keeps LibOVR's texture contract. A copy of two eye textures (about 54 MB for 2 x 2500x2700 RGBA8) is an estimated 0.2-0.3 ms on a current GPU; the human test gives the first real number. `CopySubresourceRegion` and `ResolveSubresource` do not change the game's pipeline state (bug 51).

For the missing device, `ovr_Create` starts a **probe session** with our own small D3D11 device on the adapter the runtime names. It waits for `READY`, begins the session, runs one empty frame and reads FOV, eye poses and the frame period. The probe stays alive, so poses work before the first texture (bug 146). The first `ovr_CreateTextureSwapChainDX` replaces it with a session on the game's device. That needs no name check and no extra extension.

`XR_MND_headless` was checked and rejected for M1. With it a session needs no graphics device. But it is optional, so the D3D11 probe would still be needed as the way that always works (rule 4 of `docs/opis.md`). The spec also ignores the view configuration in a headless session, so FOV from `xrLocateViews` is not promised.

### 1.2 Swapping the library in memory

| Approach | Cost | Consequences |
|---|---|---|
| A. Vendor Microsoft Detours, use `DetourCreateProcessWithDllEx` and `DetourAttach` | About 5 C++ files in the repo and our own build script | Proven, but the DLL path is ANSI, so folders outside the Windows code page fail (bug 109) |
| B. **`CREATE_SUSPENDED` + `CreateRemoteThread(LoadLibraryW)` in the launcher, crate `minhook` in the DLL** | About 80 lines of Rust plus one small crate | Unicode paths work. RenderDoc uses the same method on games. |
| C. `CREATE_SUSPENDED` + `QueueUserAPC` | About the same | Microsoft's documentation advises against queuing APCs to another process |

**Chosen: B.** `minhook` 0.9.0 (MIT, December 2025) contains the MinHook C sources; they compile on this host with mingw. The pure-Rust `retour` is worse here: stable 0.3.1 needs another C library, and 0.4 is an alpha.

One DLL, `oxivr.dll`, is both the injected library and the LibOVR replacement. When it loads, it hooks only `LoadLibraryExW` in `kernelbase.dll`. If the file name is exactly `LibOVRRT64_1.dll`, the hook loads `oxivr.dll` by its own full path instead. The game gets a normal, counted module handle, so its later `FreeLibrary` is balanced. No file is touched, so the signature check on Meta's file still sees Meta's file.

### 1.3 OpenXR binding and loader

- `openxr-sys` 0.15.0 (raw types and function pointers) for our DLL. The typed `openxr` crate ties objects to Rust lifetimes that do not fit C handles.
- The official Khronos `openxr_loader.dll` 1.1.65, placed beside `oxivr.dll` and loaded by full path. Talking to the runtime without the loader would ignore the player's OpenXR API layers.
- The instance asks for OpenXR **1.0** (bug 19).
- The refresh rate is 1 / `predictedDisplayPeriod` of the probe's frame. `XR_FB_display_refresh_rate` is **not** used in M1: every runtime has the period, so the extension would only add a second path. M5 needs the extension when the rate changes in game.

### 1.4 Automatic test without a headset

The user decided that CI uses XRMimic. Its gaps are fixed in XRMimic's own code base, in another session. This repository holds no XRMimic patch; it names one pinned version and says what it needs (1.5).

**What XRMimic gives us** (read in its source):

- A D3D11 runtime that lives in the game's process, with real swapchains on the game's device.
- A trace file with every OpenXR call: number, start time, thread, arguments, result, duration, outputs.
- An HTTP control API on a local port with its own threads, so it answers also when the game stands still.
- `XR_KHR_win32_convert_performance_counter_time`. `xrWaitFrame` returns one period before the predicted display time.
- A device file with size, FOV, IPD, refresh rate and extensions.

Checked on this host while planning: its Linux build was started with an instance but without a session. The device file of step 9, the control API with HTTP/1.0 requests, the control file and the trace format work as written below. `cargo build --locked --release -p xrmimic-runtime --target x86_64-pc-windows-gnu` succeeded in 3 minutes on this 4-core host.

**Who checks the order of frames and images?** XRMimic itself is tolerant: `xrBeginFrame` without `xrWaitFrame` succeeds, `xrWaitFrame` never waits for the earlier frame to begin, and `xrReleaseSwapchainImage` does not need `xrWaitSwapchainImage`. It accepts several sessions, image rectangles outside the image and rotations that are not normalised. The Khronos validation layer checks structures and handles, not all of these rules.

| Approach | Cost | Consequences |
|---|---|---|
| A. Ask XRMimic for strict checks | A bigger list of changes in another project | M1 waits longer for that project |
| B. **An audit in our e2e tests that reads XRMimic's trace file** | About 250 lines of plain Rust with unit tests on Linux | Independent of the DLL: the trace is written by the runtime, the rules come from the OpenXR spec. No change in XRMimic. It depends on the trace format, which the pinned commit fixes. |
| C. Our own OpenXR API layer | A second DLL with its own state machine | Most code; half a runtime again |

**Chosen: B.** Step 9 lists the rules.

**How the tests drive XRMimic:**

| Approach | Cost | Consequences |
|---|---|---|
| A. Rhai scripts through `XRMIMIC_SCRIPT` | One script file per test | The script starts with the *first* session, which is our probe, and holds its frames. When a session is destroyed while a script runs, XRMimic waits up to 5 seconds for the script. Both hit every run of OxiVR. |
| B. **The HTTP control API** | A client of about 60 lines, standard library plus `serde_json` | The driver acts when the game session exists. The driver can compare the game's own data with the runtime's. |

**Chosen: B**, and only B. One operation of that API, `POST /v1/script`, runs a short script text while the frames are held. The drivers use it for everything that must happen on exact frames, because `frames(n)`, `walk` and `turn` step frames exactly. There are no script files.

**Which hosted runner:**

| Label | Cost | Consequences |
|---|---|---|
| `windows-2025` or `windows-latest` | None | Its compiler moves by itself |
| **`windows-2022`** | Older Windows core than Windows 11 | Fixed tools: Visual Studio 2022, Rust 1.100.1, Git 2.56. |

**Chosen: `windows-2022`.** Windows 11 itself is covered by the human test.

The Khronos release zip also contains a ready `x64/bin/api_layers/XrApiLayer_core_validation.dll`. Its source writes the line `Core Validation Layer is initialized` at every instance creation, so a test can prove that the layer was really loaded.

One trap, read in the loader source (`src/common/platform_utils.hpp:310-321`, `src/loader/manifest_file.cpp:477`): in an elevated process the loader ignores `XR_RUNTIME_JSON` and `XR_ENABLE_API_LAYERS`, and it reads layer manifests only from HKLM. Meta's shim ignores `LIBOVR_DLL_DIR` in the same case. Hosted Windows runners run elevated, so CI writes registry keys in HKLM instead. XRMimic reads its own `XRMIMIC_*` variables with plain `std::env`, also when elevated.

### 1.5 What OxiVR needs from XRMimic

`ci/XRMIMIC.md` holds this section, so the other project can work from it. The names of switches are proposals; if the final version uses other names, only `tests/e2e/` changes.

| # | Exact behaviour | Switch | Used by | Blocks |
|---|---|---|---|---|
| R1 | **Runs on a hosted Windows runner without a GPU.** (a) The DLL loads on Windows Server 2022 without the optional feature Media Foundation. A build of `ffcbb56` links `mf.dll`, `mfplat.dll` and `mfreadwrite.dll` directly, and the runner image's feature list does not contain that feature. (b) When no hardware adapter exists, `xrGetD3D11GraphicsRequirementsKHR` names the first adapter of `EnumAdapters1` (the software one). Today it returns `XR_ERROR_RUNTIME_FAILURE`. (c) With `XRMIMIC_HIDDEN=1` no window and no second graphics device are made on Windows, as already on Linux. Today a hidden Direct3D 12 window is made for each session. (d) On the software adapter a D3D11 session, its swapchains, `xrEndFrame` and `GET /v1/capture/eyes` work. | (a), (b), (d) always; (c) `XRMIMIC_HIDDEN=1` | all `xr::` tests | **the whole e2e run on XRMimic** |
| R2 | No headset: `xrGetSystem` returns `XR_ERROR_FORM_FACTOR_UNAVAILABLE` | device file `headset=0` | `no_headset` | one test |
| R3 | The system hides or stops a session and gives it back, without an exit request. `hidden`: the running session goes to `SYNCHRONIZED` through every state between, and stays there. `stopped`: it goes on to `STOPPING`; after `xrEndSession` it stays `IDLE`. `none`: hidden goes back to `FOCUSED` through `VISIBLE`; an ended session gets `READY`. `restart`: like `stopped`, but `READY` comes in the same `xrEndSession` call. Each command acts at once, not at the next `xrPollEvent`. | `POST /v1/session {"hold":"none"\|"hidden"\|"stopped"\|"restart"}` | `visible_gated_hidden`, `visible_gated_interrupted`, `always_sending_interrupted` | three tests |
| R4 | `XrSpaceVelocity` in the chain of `xrLocateSpace` gets both valid flags for a located space. Linear and angular velocity are the change of the pose since the frame before, divided by the frame period, along the axes of the base space. Today the flags are always empty. | always | `poses_and_picture`, velocity part | one test |
| R5 | Each eye has its own FOV and its own turn about the vertical axis. `xrLocateViews` and `session.user.eyes` of `/v1/state` use them. Without these keys the right eye stays the mirror image of the left, as today. | device file `right_fov_left`, `right_fov_right`, `right_fov_up`, `right_fov_down`, `left_eye_yaw`, `right_eye_yaw` (degrees, positive turns left) | `uneven_eyes` | two runs of one test |
| R6 | **`xrBeginSession` resets the frame order.** A frame that was begun but not ended when the session stopped is forgotten, so the first `xrBeginFrame` after the restart returns `XR_SUCCESS`. The spec demands it: no frame state may be carried over from the time when the same session was running before (text of `xrBeginSession` and `xrBeginFrame`). Today `frame_begun` is set in `begin_frame` (`crates/xrmimic-runtime/src/api.rs:1259`) and cleared only in `end_frame` (`api.rs:1584`). It survives `xrEndSession` and `xrBeginSession`, and that first `xrBeginFrame` returns `XR_FRAME_DISCARDED`. | always | `visible_gated_interrupted`, `always_sending_interrupted` | two tests (the first at every stop, the second when a stop falls between Begin and End) |

OxiVR also relies on things that exist at `ffcbb56` and must stay in the pinned version: the environment variables and device keys of step 9, the endpoints `/v1/state`, `/v1/script`, `/v1/close` and `/v1/capture/eyes`, and the line format of `XRMIMIC_TRACE_FILE`, including the names of its own notes, which start with `XRMimic `.

A missing requirement makes its test **fail**. No test is skipped, and no rule is relaxed, because of XRMimic.

**Limits that stay, and what we do about each:**

| Limit | Decision |
|---|---|
| Weak order rules | The audit (1.4) |
| No way to make a call fail (session lost, `xrBeginFrame` fails once) | No e2e test in M1. `frame.rs` and `lifecycle.rs` have unit tests for the state after such failures. M5 tests it for real. |
| `READY` comes at once, and `VISIBLE` right after `xrBeginSession` without a frame | Late `READY` and `SYNCHRONIZED` at the start are unit tests of `lifecycle.rs`. The human test shows the real order. |
| `xrLocateSpace` ignores the requested time | Prediction itself is not tested. `clamp_time` has unit tests. |
| `xrLocateSpace` still locates the hands when the session is not focused (`input.rs:807-810` looks only at the active action sets) | The spec allows this, so it is **not** a requirement for XRMimic. The DLL has its own rule: it asks for focus and `isActive` first (step 6, `hand_active`). `poses_and_picture` tests that rule. |
| `XrTime` is the performance counter in nanoseconds, so a forgotten conversion gives the right number | The audit requires the conversion calls. All conversions are in two functions. The human run of suite `core` checks the clock on SteamVR. |
| Swapchain images have the exact format; real runtimes give typeless ones | The copy and the MSAA resolve pass the view format, so both work by the D3D11 rules. Only the human run proves it. |
| A single controller cannot be switched off, only both (`hands(true)`) | "One hand off" is a unit test of `tracking.rs` |
| It does not check that the game's device is on the named adapter | `core` compares the adapter LUID from `ovr_Create` with the one in the trace |
| No `XR_FB_display_refresh_rate` | M1 does not use it (1.3) |
| No CI and no conformance results of its own | The validation layer runs in every `xr::` test, the audit takes its rules from the spec, and the human test has the last word |

### 1.6 When may a game stop sending frames?

Many LibOVR games, including Meta's own small sample, send a frame only when `ovr_GetSessionStatus` says `IsVisible = 1`. An OpenXR session becomes visible only after the application has begun it, and it comes back after a stop only when the application has called `xrEndSession`. So a wrong `IsVisible` rule can leave a game black for good.

| Approach | Cost | Consequences |
|---|---|---|
| A. `IsVisible` = OpenXR state `VISIBLE` or `FOCUSED` | None | The game above never starts, or never comes back after a stop |
| B. **Report visible while the session still needs frames to start, and let the status call end a stopping session** | One small pure state type with unit tests | Works for games that always send frames and for games that wait for `IsVisible`. No extra thread. |
| C. Our own thread sends empty frames while the game is silent | A thread that shares the frame order with the game | Solves the same problem and one rare case more (section 5, "hidden"), but adds the hardest kind of concurrency |

**Chosen: B.** Steps 3 and 6 give the exact rule. It also agrees with the behaviour doc, section 2: the start flag clears only when the first frame has been *accepted*.

### 1.7 Session events and threads

Any thread can call `ovr_GetSessionStatus`, and that call reads OpenXR events. If an event for a new session arrives before our own state knows the session, the event is lost and `READY` never comes again.

| Approach | Cost | Consequences |
|---|---|---|
| A. Keep events of unknown sessions and replay them later | A second list and rules for when to clear it | Works, but the state now depends on two places |
| B. **Hold the event lock across each session call and its state update** | Four small functions, no new data | No event can be read in between. The status call uses `try_lock` and only skips one poll. |
| C. Let only the frame thread read events | None | A game that waits for `IsVisible` never calls a frame function and never sees `READY` |

**Chosen: B.** Step 6 gives the rule. The state type is also written so that an early `READY` cannot be overwritten.

### 1.8 Crates

Four workspace crates. Only one holds logic that must be tested without Windows:

| Crate | Output | Why separate |
|---|---|---|
| `oxivr-core` | rlib | Types and rules; no Windows code; unit tests run on Linux |
| `oxivr` | `oxivr.dll` | The LibOVR DLL |
| `oxivr-launch` | `oxivr-launch.exe` | Must not contain the 129 exports |
| `oxivr-testgame` | `oxivr-testgame.exe` + e2e test | An ordinary program that knows only LibOVR |

External crates: `windows` 0.101, `openxr-sys` 0.15, `minhook` 0.9, `serde_json` 1. Nothing else. The versions were checked on crates.io on 26 December 2026. XRMimic is built apart from our workspace and is never a dependency of it.

### 1.9 Assumptions

- A1. mingw-w64 gcc, `dlltool`, `objdump` and the Rust target `x86_64-pc-windows-gnu` are already installed on this host. Nothing else has to be installed.
- A2. The local Windows build uses the `-gnu` target (it links here). CI and shipped files use `-msvc`. Both use the same C calling convention.
- A3. GitHub Windows runners run elevated and allow writes to HKLM. The setup script checks this and fails with a clear message.
- A4. `C:\Windows\System32\vcruntime140.dll` on the runner has an embedded Microsoft signature. The test asserts this first.
- A5. `LoadLibraryW`, `LoadLibraryA` and `LoadLibraryExA` all pass through `LoadLibraryExW`. A test calls all four. If one does not pass, that function gets the same hook.
- A6. `ovr_Create` with a live session returns `ovrError_InvalidOperation` (-1015). The original behaviour is not known.
- A7. The hand pose is OpenXR `input/aim/pose`, the same choice as ReviveXR. The exact offset to LibOVR's hand pose is unknown and is measured in M3.
- A8. The licence and the GitHub repository are not decided, so every manifest has `publish = false` and no `license` field.
- A9. Commit messages carry no AI attribution lines.
- A10. On a runner without a GPU the first adapter of `IDXGIFactory1::EnumAdapters1(0)` is Windows' software adapter, and `D3D11CreateDevice` works on it. `oxivr-testgame --probe-gpu` checks it as the first CI step.
- A11. A runtime moves a session from `SYNCHRONIZED` back to `VISIBLE` by itself, without new frames from the application. The spec only says that the application *should* go on with its frame loop. R3 behaves like this. See section 5, "hidden".
- A12. The reference files under `/tmp` may disappear. Everything an implementer needs from them is written in this plan.
- A13. SteamVR lists RGBA8 sRGB for D3D11. This is likely but not proven. The only list found is a user's list for D3D12 from October 2021. It has RGBA8 sRGB, BGRA8 sRGB and RGBA16F, and it does **not** have plain RGBA8. The human test logs the real D3D11 list.
- A14. The pinned XRMimic version still builds with Rust 1.100.1 and `--locked`.
- A15. The Rust version is fixed at 1.100.1 by `rust-toolchain.toml`. On this host the variable `RUSTUP_TOOLCHAIN=stable` is set and wins over that file. `stable` is 1.100.1 here today, so the compiler is the same. Step 1 checks it.
- A16. The runner facts (label, tool versions, feature list) were read in the `actions/runner-images` repository on 26 December 2026.
- A17. Rules marked O in this plan were read in the machine code of Meta's runtime 210 (the file called IMPL in the behaviour doc). They were not measured on a running system. The exact values of the vendor id, serial number, firmware and capability fields of `HmdDesc` come from Meta's service and are not known.

## 2. Files

All files are new, except `docs/zachowanie-libovr.md`, which gets one correction and one new section (step 10). `docs/opis.md` and `docs/eksporty-libovr.txt` stay unchanged. `docs/plan-etap-1.md` holds an earlier version of this plan; the orchestrator replaces its text when this version is approved, no unit edits it.

| File | Content |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `.gitignore` | Workspace, shared versions and lints |
| `rust-toolchain.toml` | Fixed Rust version with clippy and rustfmt, so that an updated runner image cannot turn CI red |
| `.gitattributes` | `* text=auto eol=lf`, so Windows runners and Linux see the same files |
| `.cargo/config.toml` | Static C runtime for the MSVC build, so our DLL loads on a PC without the VC++ runtime |
| `crates/oxivr-core/Cargo.toml`, `crates/oxivr-core/src/lib.rs` | Module list |
| `crates/oxivr-core/src/abi.rs` | LibOVR types, constants, result codes, function types, size and offset tests |
| `crates/oxivr-core/src/frame.rs` | Wait/Begin/End state machine, predicted time |
| `crates/oxivr-core/src/lifecycle.rs` | OpenXR session state as the DLL sees it, the `IsVisible` rule and the focus rule |
| `crates/oxivr-core/src/stats.rs` | Statistics queue |
| `crates/oxivr-core/src/optics.rs` | Mirrored FOV, canted eyes, pixel density, texture size |
| `crates/oxivr-core/src/tracking.rs` | Time clamp, status bits, velocities, hand rules, device list rules, tracker poses |
| `crates/oxivr-core/src/textures.rs` | Description to D3D11 plan, ring and buffer index, meaning of the image wait result |
| `crates/oxivr-core/src/layers.rs` | Safe reading of game layers per SDK version, pose cleaning |
| `crates/oxivr-core/src/names.rs` | Which file name is swapped; splitting a raw command line |
| `crates/oxivr/Cargo.toml`, `crates/oxivr/src/lib.rs` | DLL crate, module list |
| `crates/oxivr/src/swap.rs` | `DllMain` and the hook |
| `crates/oxivr/src/log.rs` | Log file |
| `crates/oxivr/src/guard.rs` | Panic barrier, last error per thread |
| `crates/oxivr/src/xr.rs` | Loader, instance, function table, error mapping, time conversion |
| `crates/oxivr/src/session.rs` | Runtime and session, locks, probe, events, create and destroy |
| `crates/oxivr/src/input.rs` | Action set (once per instance), hand spaces (once per session) and the one test whether a hand is there |
| `crates/oxivr/src/d3d11.rs` | Textures, copy, runtime swapchain |
| `crates/oxivr/src/frame_loop.rs` | Wait/Begin/End/Submit |
| `crates/oxivr/src/exports/mod.rs`, `system.rs`, `tracking.rs`, `textures.rs`, `frame.rs`, `stubs.rs` | The 129 C functions; `mod.rs` also holds the safety contract of all C exports as its module comment |
| `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/src/main.rs` | Launcher |
| `crates/oxivr-testgame/Cargo.toml`, `crates/oxivr-testgame/src/main.rs`, `libovr.rs`, `d3d11.rs`, `checks.rs`, `report.rs`, `scene.rs` | Test game |
| `crates/oxivr-testgame/tests/e2e/main.rs`, `control.rs`, `trace.rs` | End-to-end tests; client of XRMimic's control API; reader and audit of its trace |
| `ci/xrmimic.json` | The one place that names the XRMimic repository and commit |
| `ci/XRMIMIC.md` | What OxiVR needs from XRMimic (section 1.5) |
| `ci/build-xrmimic.ps1` | Fetches the pinned commit and builds the runtime DLL |
| `ci/setup-windows.ps1` | Downloads the loader and validation layer, writes manifests and CI registry keys |
| `ci/check-exports.sh` | Compares the DLL's exports with `docs/eksporty-libovr.txt` |
| `.github/workflows/ci.yml` | Linux and Windows jobs |
| `README.md`, `docs/roznice-oxivr.md` | How to build and test; list of deviations (in Polish, like `docs/opis.md`) |
| `docs/zachowanie-libovr.md` (changed) | Corrected tracker line in section 4; new section 9 with the facts of steps 3, 6 and 7 |

## 3. Steps

This is new work, so there is no bug to reproduce. Work test-first: write the listed tests, see them fail, then write the code.

Rules for all code:

- Everything that touches Windows is under `cfg(windows)`, so `cargo test --workspace` also works on Linux.
- No check of a game name, file name (other than `LibOVRRT64_1.dll`), runtime name or runtime version.
- Every wait has a real signal and an upper limit. The DLL and the launcher use one constant, `STALL_LIMIT` = 30 s, the original's limit. There is no second limit, also not for the probe.
- **No value from a game is used as an array index, length or pointer before it was checked.** A panic puts the whole process into the permanent error state -7000, and a read through a NULL pointer ends the game; `catch_unwind` cannot stop the second one. An eye number is never an index: 0 means left, every other value means right, as in the original (O, 180150d50).
- Units pass a warning-free clippy one after another. So in `oxivr`, everything that another unit will use is `pub` in a `pub mod`. A test on this host showed that Rust then gives no dead-code warning in a `cdylib`, but `pub(crate)` still gives one. The DLL's exported names do not change, because only `#[unsafe(no_mangle)]` functions are exported. Each unit adds only the OpenXR functions that it calls.
- An OpenXR call failed when its result is negative. Positive results such as `XR_FRAME_DISCARDED` or `XR_SESSION_NOT_FOCUSED` are successes. The one place where a positive result needs its own treatment is `image_wait` (step 3).
- **No Rust type of ours calls an OpenXR destroy function in `Drop`.** `xrDestroySession` also destroys the session's swapchains and spaces, and `xrDestroyInstance` also destroys the action set. A `Drop` that runs later would use a dead handle. Destroy calls are written out at the few places that this plan names.
- No code or comment text from the Meta SDK. Our names are Rust style (`SessionStatus`, `is_visible`); a doc comment gives the LibOVR name.
- Read-only references, for checking only, nothing is copied: (local copy), (local copy), and for non-public signatures `LibOVRProxy/OVR_CAPI.cpp` of the old MIT program in (local copy). XRMimic's source is in (local copy).

### Step 1. Workspace (U1)

- `rust-toolchain.toml`:

  ```toml
  [toolchain]
  channel = "1.100.1"
  profile = "minimal"
  components = ["clippy", "rustfmt"]
  ```

  On this host check that `rustc --version` prints 1.100.1 and that `rustup target list --installed` contains `x86_64-pc-windows-gnu`. If the version is another one, run `unset RUSTUP_TOOLCHAIN`, then `rustup toolchain install` and `rustup target add x86_64-pc-windows-gnu` in the repository folder; the file then decides. Later units run the same check first.
- Edition 2024, `rust-version = "1.100"`, `resolver = "3"`, `publish = false`. Workspace lints: `unsafe_op_in_unsafe_fn = "deny"`, and clippy `missing_safety_doc = "allow"`, because the 129 C exports all have the same contract. Keep the default `panic = "unwind"` in every profile, because the panic barrier needs it.
- Write that contract as the module comment of `crates/oxivr/src/exports/mod.rs`: every pointer that a game passes is NULL or points to memory of the size that LibOVR defines for the SDK version requested in `ovr_Initialize`; handles are compared, never followed; a function may be called from any thread; no panic leaves the function.
- `.cargo/config.toml`: for `[target.x86_64-pc-windows-msvc]`, `rustflags = ["-C", "target-feature=+crt-static"]`. The `cc` crate reads the same setting, so MinHook is built to match. A `RUSTFLAGS` variable would replace this setting, so CI must not set one.
- `windows`, `minhook` and `openxr-sys` in `oxivr`, and `windows` in the other crates, go under `[target.'cfg(windows)'.dependencies]`.
- `windows` features for the whole workspace: `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D_Fxc`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Media`, `Win32_Security`, `Win32_Security_Cryptography`, `Win32_Security_WinTrust`, `Win32_Storage_FileSystem`, `Win32_System_Diagnostics_Debug`, `Win32_System_Environment`, `Win32_System_LibraryLoader`, `Win32_System_Memory`, `Win32_System_Performance`, `Win32_System_Registry`, `Win32_System_SystemInformation`, `Win32_System_SystemServices`, `Win32_System_Threading`.
- `oxivr`: `crate-type = ["cdylib"]`.
- `serde_json` is a dependency of `oxivr-testgame`.
- Create every Rust source file of section 2 as an empty module with its `mod` line, so later units never edit `lib.rs`, `exports/mod.rs` or a manifest. In `oxivr` and `oxivr-core` every line is `pub mod`. Executables get `fn main() {}`. The files under `tests/e2e/` are created by U11.

### Step 2. LibOVR types and function types (U2), `abi.rs`

#### 2a. Structs

All structs are `#[repr(C)]`; booleans are `i8`; enums are `i32` type aliases with constants, because a game may pass any value. The sizes below were measured on this host by compiling a small program against the official 1.64 headers (the program is not in the repo); the `EyeFovDepthBody` row was derived from the field list of the same header and agrees with the size 0xB0 in the behaviour doc. They go into tests with `size_of`, `align_of` and `offset_of!`.

| Our type (LibOVR name) | Size/align | Offsets |
|---|---|---|
| `InitParams` | 32/8 | flags 0, requested_minor 4, log_callback 8, user_data 16, connection_timeout_ms 24 |
| `ErrorInfo` | 516/4 | result 0, text 4 (512 bytes) |
| `Vector2i`, `Sizei`, `Vector2f`, `Vector3f` | 8, 8, 8, 12 / 4 | |
| `Recti`, `Quatf`, `FovPort` | 16/4 | FovPort order: up, down, left, right |
| `Posef` | 28/4 | orientation 0, position 16 |
| `PoseStatef` | 88/8 | pose 0, angular_velocity 28, linear_velocity 40, angular_acceleration 52, linear_acceleration 64, time 80 |
| `GraphicsLuid` | 8/8 | |
| `Guid` (Windows `IID`) | 16/4 | `u32`, `u16`, `u16`, `[u8; 8]` |
| `HmdDesc` | 264/8 | type 0, product_name 8 (64), manufacturer 72 (64), vendor_id 136 (i16), product_id 138 (i16), serial 140 (24), firmware 164, 166 (i16), available_hmd_caps 168, default_hmd_caps 172, available_tracking_caps 176, default_tracking_caps 180, default_eye_fov 184, max_eye_fov 216, resolution 248, refresh_rate 256 (f32) |
| `TrackerDesc` | 16/8 | h_fov 0, v_fov 4, near 8, far 12 |
| `TrackerPose` | 64/8 | flags 0, pose 4, leveled_pose 32 |
| `TrackingState` | 312/8 | head 0, status 88, hands 96, hand_status 272, calibrated_origin 280 |
| `EyeRenderDesc` | 72/4 | eye 0, fov 4, viewport 20, pixels_per_tan 36, hmd_to_eye_pose 44 |
| `EyeRenderDescOld` | 56/4 | same, but at 44 only the offset vector |
| `ViewScaleDesc` | 60/4 | poses 0, scale 56 |
| `ViewScaleDescOld` | 28/4 | offsets 0, scale 24 |
| `TextureSwapChainDesc` | 40/4 | type 0, format 4, array_size 8, width 12, height 16, mips 20, samples 24, static_image 28, misc_flags 32, bind_flags 36 |
| `LayerHeader` | 136/8 | type 0, flags 4, reserved 8 (128 bytes; absent for requested minor < 25) |
| `EyeFovBody` | 144/8 | color 0 (2 pointers), viewport 16, fov 48, render_pose 80, sample_time 136. Whole layer: 280 bytes; its body starts at 136, or at 8 for minor < 25. |
| `EyeFovDepthBody` | 176/8 | eye_fov 0 (an `EyeFovBody`), depth 144 (2 pointers), projection 160 (a `TimewarpProjectionDesc`, 12 bytes), 4 bytes of padding. Whole layer: 312 bytes; its body starts at 136, or at 8 for minor < 25. |
| `PerfFrame` | 72/4 | 18 fields of 4 bytes, in this order: hmd_vsync, app_frame, app_dropped, motion_to_photon, queue_ahead, app_cpu, app_gpu, comp_frame, comp_dropped, comp_latency, comp_cpu, comp_gpu, comp_cpu_start_to_gpu_end, comp_gpu_end_to_vsync, asw_active, asw_toggles, asw_presented, asw_failed |
| `PerfStats` | 380/4 | frames 0, count 360, dropped 364 (i8), adaptive_scale 368, asw_available 372 (i8), visible_pid 376 |
| `SessionStatus` | 9/1 | visible, present, mounted, display_lost, should_quit, should_recenter, input_focus, overlay_present, depth_requested |
| `InputState` | 120/8 | needed only for its size in M1 |
| `DetectResult`, `HmdColorDesc`, `TouchHapticsDesc`, `Matrix4f`, `TimewarpProjectionDesc` | 8/8, 8/8, 24/8, 64/4, 12/4 | `DetectResult`: service_running 0 (i8), hmd_connected 1 (i8) |

#### 2b. Constants

- Results: 0, 1000-1002, and -1000, -1002, -1003, -1004, -1005, -1006, -1007, -1009, -1010, -1011, -1015, -3000, -3001, -3002, -3003, -3008, -3009, -3023, -6000, -6001, -6002, -7000.
- Init flags: Debug 1, RequestVersion 4, Invisible 0x10, MixedRendering 0x20, FocusAware 0x40.
- Log levels: Debug 0, Info 1, Error 2.
- HMD type CV1 = 14. Tracking caps: 0x10, 0x20, 0x40. Status bits: 1, 2, 4, 8. Tracker flags: 0x20, 0x04. Tracking origins: eye level 0, floor level 1.
- Controllers: LTouch 1, RTouch 2, Remote 4, XBox 0x10. Tracked devices: HMD 1, LTouch 2, RTouch 4, objects 0x10, 0x20, 0x40, 0x80.
- Layer types: 0, 1 (EyeFov), 2 (EyeFovDepth), 3, 5, 7, 8, 10. Layer flags: HighQuality 1, BottomLeft 2, HeadLocked 4.
- Texture bind flags: RenderTarget 1, UnorderedAccess 2, DepthStencil 4. Misc flags: DX_Typeless 1, AllowGenerateMips 2, ProtectedContent 4, AutoGenerateMips 8. Texture types: 2D = 0, Cube = 2.
- Formats: B5G6R5 1, B5G5R5A1 2, B4G4R4A4 3, R8G8B8A8_UNORM 4, _SRGB 5, B8G8R8A8 6, _SRGB 7, B8G8R8X8 8, _SRGB 9, R16G16B16A16_FLOAT 10, D16 11, D24S8 12, D32 13, D32S8 14, compressed BC formats 15-24, R11G11B10 25, B8G8R8 27.

#### 2c. Function types

`abi.rs` holds one `pub type` per export in this list. The type name is the export name without `ovr_`, with an `Fn` prefix (`FnInitialize`). Every type is `unsafe extern "C" fn(...)`. The DLL proves each export with a line such as `const _: FnCreate = ovr_Create;`. The test game casts each `GetProcAddress` result to the same type. So the DLL and the test game cannot disagree about a signature, and there is one place to check.

Short names: `S` = session handle `*mut c_void`, `C` = swapchain handle `*mut c_void`, `R` = `i32` result, `B` = `i8` boolean, `Str` = `*const c_char`. Structs are passed and returned by value where no pointer is written; Rust's `extern "C"` then uses the hidden pointer that Windows expects.

System (46 real exports: 11 + 20 + 15):

| Export | Signature |
|---|---|
| `ovr_Initialize` | `(*const InitParams) -> R` |
| `ovr_Shutdown` | `()` |
| `ovr_GetVersionString` | `() -> Str` |
| `ovr_GetLastErrorInfo` | `(*mut ErrorInfo)` |
| `ovr_TraceMessage` | `(level: i32, Str) -> i32` |
| `ovr_IdentifyClient` | `(Str) -> R` |
| `ovr_ReportClientInfo` (non-public) | `(u32, u32, u32, u32, u32, u32) -> R` |
| `ovr_ReportCompilerInfo` (non-public) | `(u32) -> R` |
| `ovr_Detect` | `(timeout_ms: i32) -> DetectResult` |
| `ovr_Create` | `(*mut S, *mut GraphicsLuid) -> R` |
| `ovr_Destroy` | `(S)` |

Headset and tracking:

| Export | Signature |
|---|---|
| `ovr_GetHmdDesc` | `(S) -> HmdDesc` |
| `ovr_GetSessionStatus` | `(S, *mut SessionStatus) -> R` |
| `ovr_GetTrackerCount` | `(S) -> u32` |
| `ovr_GetTrackerDesc` | `(S, index: u32) -> TrackerDesc` |
| `ovr_GetTrackerPose` | `(S, index: u32) -> TrackerPose` |
| `ovr_GetTrackingCaps` (non-public) | `(S) -> u32` |
| `ovr_ConfigureTracking` (non-public) | `(S, requested: u32, required: u32) -> R` |
| `ovr_GetEnabledCaps` (non-public) | `(S) -> u32` |
| `ovr_SetEnabledCaps` (non-public) | `(S, caps: u32)` |
| `ovr_GetTrackingOriginType` | `(S) -> i32` |
| `ovr_SetTrackingOriginType` | `(S, origin: i32) -> R` |
| `ovr_ClearShouldRecenterFlag` | `(S)` |
| `ovr_GetTrackingState` | `(S, time: f64, latency_marker: B) -> TrackingState` |
| `ovr_GetTrackingStateWithSensorData` (non-public) | `(S, time: f64, latency_marker: B, sensor_data: *mut c_void) -> TrackingState` |
| `ovr_GetDevicePoses` | `(S, types: *const i32, count: i32, time: f64, *mut PoseStatef) -> R` |
| `ovr_GetConnectedControllerTypes` | `(S) -> u32` |
| `ovr_GetFovTextureSize` | `(S, eye: i32, FovPort, scale: f32) -> Sizei` |
| `ovr_GetRenderDesc` | `(S, eye: i32, FovPort) -> EyeRenderDescOld` |
| `ovr_GetRenderDesc2` (non-public) | `(S, eye: i32, FovPort) -> EyeRenderDesc` |
| `ovr_GetTimeInSeconds` | `() -> f64` |

Note on `ovr_GetRenderDesc`: the **export** returns the old 56-byte struct. The public header shows a function of the same name that returns 72 bytes; that one lives inside the game and calls `ovr_GetRenderDesc2`. The same holds for `ovr_SubmitFrame` and `ovr_SubmitFrame2`.

Textures, frames, statistics:

| Export | Signature |
|---|---|
| `ovr_CreateTextureSwapChainDX` | `(S, device: *mut c_void, *const TextureSwapChainDesc, *mut C) -> R` |
| `ovr_GetTextureSwapChainBufferDX` | `(S, C, index: i32, iid: Guid, *mut *mut c_void) -> R` (`iid` by value) |
| `ovr_GetTextureSwapChainLength` | `(S, C, *mut i32) -> R` |
| `ovr_GetTextureSwapChainCurrentIndex` | `(S, C, *mut i32) -> R` |
| `ovr_GetTextureSwapChainDesc` | `(S, C, *mut TextureSwapChainDesc) -> R` |
| `ovr_CommitTextureSwapChain` | `(S, C) -> R` |
| `ovr_DestroyTextureSwapChain` | `(S, C)` |
| `ovr_WaitToBeginFrame` | `(S, i64) -> R` |
| `ovr_BeginFrame` | `(S, i64) -> R` |
| `ovr_EndFrame` | `(S, i64, *const ViewScaleDesc, *const *const LayerHeader, u32) -> R` |
| `ovr_SubmitFrame` | `(S, i64, *const ViewScaleDescOld, *const *const LayerHeader, u32) -> R` |
| `ovr_SubmitFrame2` (non-public) | `(S, i64, *const ViewScaleDesc, *const *const LayerHeader, u32) -> R` |
| `ovr_GetPredictedDisplayTime` | `(S, i64) -> f64` |
| `ovr_GetPerfStats` | `(S, *mut PerfStats) -> R` |
| `ovr_ResetPerfStats` | `(S) -> R` |

Properties (10):

| Export | Signature |
|---|---|
| `ovr_GetBool`, `ovr_SetBool` | `(S, Str, B) -> B` |
| `ovr_GetInt` / `ovr_SetInt` | `(S, Str, i32) -> i32` / `-> B` |
| `ovr_GetFloat` / `ovr_SetFloat` | `(S, Str, f32) -> f32` / `-> B` |
| `ovr_GetFloatArray` / `ovr_SetFloatArray` | `(S, Str, *mut f32, u32) -> u32` / `(S, Str, *const f32, u32) -> B` |
| `ovr_GetString` / `ovr_SetString` | `(S, Str, Str) -> Str` / `-> B` |

Special (12):

| Export | Signature |
|---|---|
| `ovr_GetTouchHapticsDesc` | `(S, i32) -> TouchHapticsDesc` |
| `ovr_GetHmdColorDesc` | `(S) -> HmdColorDesc` |
| `ovr_DestroyMirrorTexture` | `(S, *mut c_void)` |
| `ovr_IsExtensionSupported` | `(S, i32, *mut B) -> R` |
| `ovrMatrix4f_Projection` | `(FovPort, near: f32, far: f32, flags: u32) -> Matrix4f` |
| `ovrMatrix4f_OrthoSubProjection` | `(Matrix4f, Vector2f, f32, f32) -> Matrix4f` |
| `ovrTimewarpProjectionDesc_FromProjection` | `(Matrix4f, u32) -> TimewarpProjectionDesc` |
| `ovrPosef_FlipHandedness` | `(*const Posef, *mut Posef)` |
| `ovr_CalcEyePoses` | `(Posef, *const Vector3f, *mut Posef)` |
| `ovr_GetEyePoses` | `(S, i64, B, *const Vector3f, *mut Posef, *mut f64)` |
| `ovr_ReleaseAudioChannelData`, `ovr_ReleaseHapticsClip` | `(*mut c_void)` |

The other 61 exports are not supported in M1 and need no type (step 6, `stubs.rs`). 46 + 10 + 12 + 61 = 129, counted against `docs/eksporty-libovr.txt`.

### Step 3. Pure rules

**`frame.rs` (U3).** No generic parameter.

`FrameTime { display: f64, period: f64, xr_display: i64, in_session: bool }`. `display` and `period` are LibOVR seconds. `xr_display` is the raw `XrTime` for `xrEndFrame`. `in_session` is true when the frame came from `xrWaitFrame` of the session that is running now. A bool is enough, because every session change calls `detach()` under both frame locks (step 6); an epoch number would say the same thing with more state.

`FrameLoop` holds `next: i64`, `cur: i64`, `waited: Option<FrameTime>`, `begun: Option<(i64, FrameTime)>` and `time_base: Option<(i64, FrameTime)>`. Methods:

- `wait_blocked()` is true while an earlier waited frame has not begun.
- `wait_done(i, t)` sets `waited = t`, `cur = i` and `next = i + 1`.
- `can_begin()` returns `AlreadyBegun` (the caller returns -1015), `NeedsWait` (the caller blocks) or `Ready(FrameTime)`. It changes nothing.
- `begin(i)` moves the waited frame to `begun` and sets `time_base`. The caller calls it only after `xrBeginFrame` succeeded or for a local frame, so a failed `xrBeginFrame` leaves the frame waited.
- `check_end(i)` fails with -1015 when nothing has begun or `i` differs from the begun index; state does not change.
- `ended()` clears `begun` and keeps `time_base`.
- `detach()` sets `in_session = false` on the waited and the begun frame. Both can still be begun and ended; they just no longer reach the runtime.
- `resolve(i)` maps 0 to `next`.
- `predicted(i, now)` returns `base + (i as i32).wrapping_sub(begun as i32) * period`. Before the first begin it returns `now` and, when no index is known yet, stores `i` as `next`.
- `FrameTime::local(wake, period, xr_display)` makes a frame without a session: `display = wake + period`, `in_session = false`.

All index arithmetic uses wrapping operations, because a game may pass any 64-bit value.

Tests: normal order; index 0; index backward, repeated and jumping (`1,2,3 | 4..13 | 4 | 15,16` and `4 | 4`); index `i64::MAX`; double begin; wrong end index; linear time for past and future indices; `i32` wrap; values of a local frame; `detach` between wait and begin (begin still works and gives a local frame); `detach` between begin and end; no `begin` after `Ready` keeps the frame waited, and a second `can_begin` gives `Ready` again (this is the state after a failed `xrBeginFrame`, which XRMimic cannot produce).

**`lifecycle.rs` (U3).** `SessionTracker` is the only place that knows the OpenXR session state. Each `ovr_Create` gets a new one. Fields: `current: u64` (raw session handle, 0 = none), `state`, `running`, `reached_visible`, `frame_accepted`, `invisible`, `lost`. States are our own enum, so the file does not need `openxr-sys`. Methods:

- `replace_session(handle)`: state `Idle`, not running, `reached_visible = false`. `frame_accepted`, `invisible` and `lost` stay. Handle 0 means that no session exists.
- `on_event(handle, state)`: an event for another handle is ignored. `Ready` clears `reached_visible`. `Visible` and `Focused` set it. `LossPending` sets `lost`.
- `must_begin()`: state `Ready` and not running. `must_end()`: state `Stopping` and running.
- `begun()`: running; it changes nothing else.
- `ended()`: not running. State becomes `Idle` **only when it is still `Stopping`**, so a `Ready` that arrived earlier is never overwritten. The spec says a session runs until any call to `xrEndSession`, so a failed call also counts.
- `frame_accepted()`: called only after a successful `xrEndFrame` in the game session. A dropped frame and the probe's frame never call it.
- `set_lost()`: used by the 30 s limits, by a lost session or instance, and by the event that announces a lost instance. Nothing clears it.
- `has_focus()`: state `Focused` and not lost. It feeds the status field `input_focus` and the hand rule of step 6.
- `is_visible()`, first match wins:

| Situation | Result |
|---|---|
| lost, `Exiting` or `LossPending` | 0 |
| `Visible` or `Focused` | 1 |
| started with `ovrInit_Invisible` | 0 |
| no frame accepted yet | 1 |
| `Ready` | 1 |
| `Synchronized` | 1 until `reached_visible`, then 0 |
| `Idle`, `Stopping` | 0 |

Tests: every row; the whole path of a normal start with no 0 in between, including `Synchronized` before the first `Visible` and a `Ready` that comes late; a stop and a restart (`1 -> 0 -> 1`); **`Ready` arrives before `ended()`: `must_begin()` is true afterwards**; `Ready` arrives directly after `replace_session`; a dropped frame keeps the start value; `Invisible`; an event of a replaced session is ignored; `LossPending`; after `set_lost` every later event leaves the result 0; `has_focus()` is true only in `Focused`, false again after `Focused -> Visible`, after `replace_session` and after `set_lost`.

**`stats.rs` (U3).** `PerfQueue` keeps finished frames.

- `push(sample)` adds one frame. `drain()` returns the newest frames first, at most 5, plus a `dropped` flag when more than 5 waited. A second `drain` returns count 0. The count is a `usize` from the queue and never comes from a game index.
- Cumulative counters are relative to a base taken from the first entry. `reset()` moves the base and keeps queued entries.
- `encode(minor) -> ([u8; 380], usize)` returns the bytes and the length: minor < 11: 292 bytes with 56-byte frames; 11-13: 376; >= 14: 380.
- Real fields: `hmd_vsync` and `comp_frame` (display time divided by period, minus base), `app_frame` (our own counter), `app_dropped` and `comp_dropped` (gaps in display time: `max(0, round(difference / period) - 1)`, so a display time that goes back never counts), `app_cpu` (wait return to end). Neutral fields: `comp_cpu_start_to_gpu_end` and `comp_gpu_end_to_vsync` = -1.0; the rest = 0. `adaptive_scale` = 1.0 always (bug 26). `visible_pid` = our pid while visible, else 0.

Tests: order, drain, cap, dropped flag, all three sizes, neutral values, counters after `reset`, counters with a backward game index, a display time that goes back.

**`optics.rs` (U4).** Tangents are positive numbers.

- `from_xr_angles(left, right, up, down)`: OpenXR gives angles in radians, left and down negative.
- `mirrored([l, r])`: outer = max(l.left, r.right), inner = max(l.right, r.left), up and down = max of both; the left eye gets left = outer, right = inner; the right eye gets the mirror image.
- `parallel(fov, rotation)`: the smallest upright frustum without rotation that contains the four rotated corner rays. Exactly two places use it, and never both for the same FOV:
  - when `HmdDesc` is built for requested minor < 17, on each raw FOV before `mirrored`;
  - in the old `ovr_GetRenderDesc` for requested minor >= 17, because its result cannot carry eye rotation.
  - For minor < 17 the old `ovr_GetRenderDesc` returns the FOV it was given, because the game passes `HmdDesc.default_eye_fov`, which is already upright. The exact original math is unknown; the deviations document says so.
- `pixels_per_tan(recommended: [Sizei; 2], raw_fov: [FovPort; 2]) -> Vector2f`: for each eye, width / (left + right tangent) and height / (up + down tangent) of the raw FOV; the result takes the larger value of the two eyes on each axis. The original also returns **one** pair for both eyes (O, 180150d50 reads the same two numbers whatever the eye is). Taking the larger one is our choice, so no eye becomes less sharp; for a symmetric headset both eyes give the same number anyway.
- `texture_size(ppt, fov, scale)` = ceil of the product (bug 151).
- `viewport(eye, recommended: [Sizei; 2]) -> Recti`: size = the recommended size of that eye; y = 0; x = 0 for the left eye and the **left** eye's recommended width for the right eye (O, 180283bc0).

Tests: symmetric input unchanged; asymmetric input gives mirrored output that contains both; 5 degree canted eyes; for minor 16 `old_render_desc_fov(default_eye_fov) == default_eye_fov`; texture size scales with `scale`; the pixel density of the two device files of step 9 is 238.14 x 227.56 and 238.14 x 228.57, each within 0.01; viewports of two eyes with different sizes.

**`tracking.rs` (U4).**

- `clamp_time(abs, now)`: past, 0 or not a number gives `now`; more than 0.25 s ahead gives `now + 0.25`.
- `status(bits)` maps the four OpenXR location bits to LibOVR bits (OpenXR valid -> 4 and 8, tracked -> 1 and 2).
- **Velocities use two different frames** (O, 180158cc0 and 1801592b0). OpenXR gives both vectors along the axes of the base space. LibOVR gives linear velocity along the axes of the tracking origin, but **angular velocity along the axes of the device itself**. So `body_angular_velocity(orientation, omega_in_base) = inverse(orientation) * omega_in_base`; linear velocity stays as OpenXR gives it. Angular acceleration uses the device's axes too; it is zero in M1. A vector whose OpenXR valid flag is missing becomes zero.
- `HandMemory::update`: position not valid keeps the last valid position while orientation continues; neither valid gives identity pose, zero velocity, flags 0. The caller passes location flags 0 for a hand that is not there (step 6, `hand_active`), so this one branch also covers "no controller" and "no input focus".
- `HeadMemory::update`: neither valid keeps the last pose with status 0 (the original is unknown).
- `invalid_session_state()`: all zero except head orientation w = 1.
- `device_kind(type) -> Head | Hand(0 or 1) | Object | Unknown`: 1, 2, 4, then 0x10, 0x20, 0x40, 0x80, then everything else.
- `device_list_result(results: impl Iterator<Item = i32>) -> i32` (O, 1801705c0): the last error wins; without an error the first non-zero success code; else 0.
- `tracker_pose(index) -> Posef` (O, 180155560). The original ignores real sensors for a CV1 and places artificial ones, sqrt(2) m from the origin, each turned by a yaw. **The pose depends on the index.** Position (x, y, z) and orientation (x, y, z, w):

  | Index | Yaw | Position | Orientation |
  |---|---|---|---|
  | 0 | 45 degrees | (-1, 0, -1) | (0, 0.382683, 0, 0.923880) |
  | 1 | -45 degrees | (1, 0, -1) | (0, -0.382683, 0, 0.923880) |
  | every other value | 135 degrees | (-1, 0, 1) | (0, 0.923880, 0, 0.382683) |

- `tracker_desc(index)`: 1.7453293, 1.2217306, 0.4, 2.5 for index 0 to 3; all zero from 4 on (O, 180155bd0).

Tests: each rule above. `body_angular_velocity`: with the identity nothing changes; with an orientation of 30 degrees about X, (0, 1.5708, 0) becomes (0, 1.3603, -0.7854); an extra yaw before that pitch changes nothing. Missing velocity flags. `HandMemory`: a valid pose, then flags 0 (identity, zero velocity, status 0), then a valid pose again (the new pose, all bits). `device_list_result` for `[0, 0]`, `[0, 1002]`, `[1002, 0]`, `[1002, -1005]`, `[-1005, 0]`. The cases "position lost, orientation goes on" and "only one hand is there" exist only here, because XRMimic cannot produce them.

**`textures.rs` (U5).** `plan(desc) -> Result<TexturePlan, i32>`. The rules marked O were read in Meta's runtime 210 (functions 1801b2970 and 1801ac910 of the file called IMPL in the behaviour doc).

- NULL description, unknown type or format (this includes 0, 26 and 27), size < 1, samples < 1, mips < 0 -> -1005. The limits for samples and negative mips are our choice; no such check was found in the original.
- **Mips 0 is accepted** and passed on to `CreateTexture2D`, where it means a full mip chain. The original passes the value unchanged. With more than one sample the plan uses 1 level.
- O: formats 1-3 -> -1005. More than 8 samples -> -1005. 2D array size outside 1..=2048 -> -1005.
- O: bind flags RenderTarget and DepthStencil together -> -1005. DepthStencil with a format that is not a depth format -> -3000.
- O: `AllowGenerateMips` without RenderTarget -> -1005. `AutoGenerateMips` with DepthStencil -> -1005. Without it, `AutoGenerateMips` is accepted, but M1 shows only mip 0 (deviation, M2).
- O: `DX_Typeless` with R11G11B10 -> -1005.
- Cube, `ProtectedContent` and compressed formats -> -1009 in M1.
- `TexturePlan` holds the view format, the texture format, array size, D3D11 bind and misc flags, `is_depth` and length (3, or 1 for static).
- **Colour:** the texture has exactly the requested format, so a NULL view description works. With `DX_Typeless` it has the typeless format of the same group.
- **Depth (O):** with bind flag DepthStencil the texture is **always** typeless, with or without `DX_Typeless`: D16 -> `R16_TYPELESS` (53), D24S8 -> `R24G8_TYPELESS` (44), D32 -> `R32_TYPELESS` (39), D32S8 -> `R32G8X24_TYPELESS` (19). The bind flags are depth-stencil and shader-resource. The view format stays the D format. D3D11 refuses a D format together with shader-resource binding, so this is also the only way that works. A NULL depth view description fails here and in Meta's runtime; games give the format themselves, as Meta's own sample does.
- **Binds (O):** always shader-resource; render target, unordered access and depth-stencil only when asked for.
- The DXGI numbers are written here as `u32` constants, so this file has no Windows dependency.
- `Ring { len, current, committed, pending }`: `commit()` sets `committed = current`, `pending = true`, `current = (current + 1) % len`. A second commit of a static image returns -1015.
- **`Ring::buffer_index(index: i32) -> Result<usize, i32>`** (O, 18019b0a0): -1 gives `current`; 0 up to `len - 1` is used as given; every other value gives -1005. -1 is a normal, documented value of the public API: "the buffer at the current index".
- `clip_viewport(rect, size)`: width or height 0 means the whole texture; other rectangles are cut to the texture; an empty result returns -1005. The sums are computed as `i64`, because a game may pass any numbers.
- `image_wait(xr_result: i32) -> ImageWait`: 0 (`XR_SUCCESS`) and 3 (`XR_SESSION_LOSS_PENDING`) -> `Ready`; 1 (`XR_TIMEOUT_EXPIRED`) -> `Stalled`; every other value -> `Failed`. `XR_TIMEOUT_EXPIRED` is a success code in OpenXR, which is easy to miss.

Tests: each error line above; mips 0 with and without MSAA; the typeless format, view format and binds of all four depth formats, with and without `DX_Typeless`; colour with and without `DX_Typeless`; ring order; static image; `buffer_index` for -1 before a commit, after one commit and after `len` commits, for 0 and `len - 1`, and for `len`, -2, `i32::MIN` and `i32::MAX`; -1 on a static image before and after its commit; viewport cases including `i32::MAX`; `image_wait` for 0, 1, 3 and -17.

**`layers.rs` (U5).** `unsafe fn read(ptrs, count, minor) -> Result<Vec<Option<EyeLayer>>, i32>`.

- **The list pointer itself:** with `count` 0 it is never read, so NULL is accepted and gives an empty frame. With `count` > 0 a NULL list returns -1005. The original has no check here: 180062b00 and 180171f00 read the first entry through the NULL pointer, so the game would crash. An error is safer. It goes into the deviations document.
- At most 16 entries. A NULL entry, type 0 or a type outside 1..=13 gives `None`. Types 1 and 2 give an `EyeLayer`. Other types the original supports (3, 5, 7, 8, 10) return -1009 in M1. The remaining types return -1005.
- The body starts at 136, or at 8 for minor < 25. Read it with `read_unaligned`: an `EyeFovBody` (144 bytes) for type 1, an `EyeFovDepthBody` (176 bytes) for type 2. Never read 176 bytes for type 1; the memory behind it is not ours.
- Left texture NULL -> -1005. Right texture NULL -> use the left one (bug 21). Type 2 with `depth[0]` NULL -> -1005. The depth textures and the projection are otherwise ignored in M1.
- Flag BottomLeft -> -1009 in M1. Flag HeadLocked is passed on.
- `clean_pose(pose) -> (Posef, bool)`: the OpenXR spec lets a runtime refuse a rotation whose length differs from 1 by more than 1%, which would fail every later frame with the same data. So the rotation is always normalised. A zero or non-finite rotation becomes identity and a non-finite position becomes zero; the bool is then true and the DLL logs it once. What the original does is unknown; it goes into the deviations document.
- Tests build real byte buffers for minor 24 and 64, for type 1 and for type 2 with and without the left depth texture. A NULL list with count 0, 1 and 17; a list of 17 entries reads only 16. `clean_pose`: unit, slightly long, all zero, NaN.

**`names.rs` (U6).**

- `is_libovr(path: &[u16]) -> bool`: the last path part, split at `\` or `/`, equals `LibOVRRT64_1.dll` or `LibOVRRT64_1` without ASCII case. Empty names, prefixes and `LibOVRRTImpl64_1.dll` are false (bug 39).
- `after_first_argument(raw: &[u16]) -> &[u16]`: skips one argument by the Windows quoting rule for the program name and returns the rest unchanged (bugs 1 and 110).

### Step 4. Swap and launcher (U6)

**`log.rs`**: `pub fn write(level, text)` with standard library only. The file is `%LOCALAPPDATA%\OxiVR\logs\<exe name>-<pid>.log`, opened at the first message. A failed log never fails a call. The exe name appears only in the file name. `once!` logs a message one time per process; it is `#[macro_export]`, so it gives no warning before U8 uses it.

**`swap.rs`**: exports `DllMain`. On process attach:

1. Get our own path with `GetModuleFileNameW` (growing buffer).
2. Hook `LoadLibraryExW` from `kernelbase.dll` with `MinHook::create_hook` and `enable_hook`. On an error, log it and return FALSE.
3. If an event `Local\OxiVR-ready-<pid>` exists, open and set it.

The hook passes a NULL name, a datafile or image-resource load, or any other name through unchanged. For a match it calls the original with our own path, a null file handle and `LOAD_WITH_ALTERED_SEARCH_PATH`, and writes one log line.

**`oxivr-launch`**: `oxivr-launch.exe <game.exe> [arguments]`.

1. Take the raw command line and skip our own name; the game path is the next argument and the rest stays exactly as typed.
2. `GetBinaryTypeW` must say 64-bit. Otherwise print a clear error.
3. `CreateProcessW` with the full path, a quoted path plus the raw arguments, `CREATE_SUSPENDED`, the current environment, and the game's folder as working directory.
4. Create the ready event for that pid. Write the UTF-16 path of `oxivr.dll` (beside the launcher) into the child with `VirtualAllocEx` and `WriteProcessMemory`. Run `LoadLibraryW` there with `CreateRemoteThread`.
5. Wait for the remote thread or the process to end, with the 30 s limit. Then the event must be set. Any failure: `TerminateProcess`, message with the Windows error text on stderr, exit code 1.
6. `ResumeThread`, wait for the game, return its exit code. (Waiting for the game itself has no limit; its signal is the process end.)

Elevated games (error 740) and child processes only get a clear message in M1. Following child processes is M3.

### Step 5. XRMimic as a pinned build (U7)

- **`ci/xrmimic.json`**: `{ "repository": "", "commit": "" }`. Both are filled in when the version that meets section 1.5 exists. It is the only place in the repository that names a version. `commit` is a full 40-character hash.
- **`ci/XRMIMIC.md`** (English): the table of requirements R1 to R6, the list of things we rely on and the table of limits from section 1.5, plus how to change the pin.
- **`ci/build-xrmimic.ps1 -Out <dir>`** (PowerShell 7, stops at the first error; check `$LASTEXITCODE` after every native command):
  1. Read `ci/xrmimic.json`. An empty field or a hash of another length ends the script with "ci/xrmimic.json names no XRMimic version yet; see ci/XRMIMIC.md".
  2. In a new folder under `$env:RUNNER_TEMP` (or `$env:TEMP`): `git init`, `git fetch --depth 1 <repository> <commit>`, `git checkout FETCH_HEAD`. The folder must lie outside our repository; otherwise Cargo would also apply our `.cargo/config.toml` and `rust-toolchain.toml` there.
  3. `cargo +1.100.1 build --locked --release -p xrmimic-runtime`. Only this package; the other tools of XRMimic are not needed.
  4. Copy `target/release/xrmimic_runtime.dll`, `LICENSE-MIT` and `LICENSE-APACHE` to `-Out`.

What the build needs: Rust, Git and the network. `Cargo.lock` pins `compushady` from GitHub (`3beafec`), and its build script downloads Microsoft's shader compiler (`dxc-1.9.2609`) from a GitHub release and checks its SHA-256. No Vulkan SDK, CMake, Ninja or Python.

XRMimic is a test tool. It is never part of a package for players.

Check on this host: `python3 -m json.tool ci/xrmimic.json`. There is no PowerShell here, so the script itself is proven only on the runner. Its cargo command was run on this host with the `-gnu` target while planning.

### Step 6. The DLL: system, session and tracking (U8)

**`guard.rs`**: every export runs inside `guard(default, || ...)`, which uses `catch_unwind`. A panic marks the process fatal; later calls return -7000 and the stored text. Errors are `OvrError { code, text }`. Building one stores it as the last error of the **current thread** (`thread_local!`). Success never clears it (bug 130). Before initialisation and after a failed `ovr_Initialize`, one process-wide error is returned (bug 139). `ovr_GetLastErrorInfo` ignores a NULL argument.

**`xr.rs`**

- Load `openxr_loader.dll` from our own folder by full path, then fetch the functions through `xrGetInstanceProcAddr` into one struct built by a macro. The macro takes a list of names. U8 lists the functions that step 6 needs; U9 adds the swapchain functions to the same list.
- Application name and engine name of the instance are both `OxiVR`.
- Required extensions: `XR_KHR_D3D11_enable`, `XR_KHR_win32_convert_performance_counter_time`. No optional ones in M1.
- Error mapping: session or instance lost -> -6000; `FORM_FACTOR_UNAVAILABLE` -> -1007; wrong graphics device -> -3009; everything else -> -1006 with the OpenXR result in the text. A missing loader or runtime at `ovr_Initialize` -> -3003.
- `now()` = counter / frequency; `to_xr_time(seconds)`, `from_xr_time(time)`. These two functions are the only place where the clocks meet. Both call the runtime's conversion functions every time and keep no fixed offset, because a runtime may shift the relation between the two clocks.
- The environment blend mode is the first one that `xrEnumerateEnvironmentBlendModes` returns.

#### Locks (`session.rs`)

One fixed order. A thread that holds a lock takes only locks further down the list.

| Order | Lock | Protects | Held during |
|---|---|---|---|
| 1 | `lifecycle` (global) | The `Runtime`: `ovr_Initialize`, `ovr_Shutdown`, `ovr_Create`, `ovr_Destroy`, `ovr_Detect`, the probe of `ovr_GetHmdDesc(NULL)` | The whole call |
| 2 | `wait_lock` | `xrWaitFrame` | `xrWaitFrame`, or the sleep of a frame without a session |
| 3 | `submit_lock` | `xrBeginFrame`, `xrEndFrame`, texture destruction | Those calls and the texture copy |
| 4 | `link` (`RwLock`) | Which `XrSession`, spaces and swapchains exist | Read: one short OpenXR call, or the copy and `xrEndFrame`. Write: replacing or destroying the session |
| 5 | `chains` (added by U9) | The map of texture chains and their rings | Field access only |
| 6 | `poll_lock` | `xrPollEvent`, and every session call together with its tracker update | The poll loop, or one session call |
| 7 | `frames` (with a condition variable) | `FrameLoop` | Field access only |
| 8 | `tracker`, statistics queue, session slot | `SessionTracker`, `PerfQueue`, the global `Arc<Session>` | Field access only |

Rules that follow, each one a review check:

- **`xrBeginSession`, `xrEndSession`, replacing and destroying a session need `wait_lock` and `submit_lock` together.** So a session can never end between another thread's check and its `xrBeginFrame`, `xrEndFrame` or `xrWaitFrame` (bug 143). Each of them calls `FrameLoop::detach()` before it releases the locks.
- **`ovr_WaitToBeginFrame` takes `submit_lock` only when the session must begin or end.** `EndFrame` holds `submit_lock` during the image wait, the copy and `xrEndFrame`. A game that waits on one thread and ends frames on another must be able to start the next `xrWaitFrame` during that time.
- **No event is read between a session call and its tracker update.** `xrCreateSession`, `xrBeginSession`, `xrEndSession` and `xrDestroySession` are called in exactly four functions, listed below. Each takes `poll_lock` itself, makes the OpenXR call, updates the tracker and only then releases `poll_lock`. The caller must not hold `poll_lock`, because Rust's `Mutex` cannot be locked twice by one thread.
- Nobody waits on the condition variable while holding any lock other than `frames`.
- The `link` guard is never held across `xrWaitFrame` or a condition-variable wait. `xrWaitFrame` uses a copied raw handle; `wait_lock` keeps that handle alive.
- A `link` writer already holds `wait_lock` and `submit_lock`, so it never queues behind a frame call and never makes tracking calls wait longer than the replacement itself.

| Function | Under `poll_lock` |
|---|---|
| `create_session(device)` | `xrCreateSession`, then `tracker.replace_session(handle)` |
| `begin_session()` | `xrBeginSession`, then `tracker.begun()` when it succeeded |
| `end_session()` | `xrEndSession`, then `tracker.ended()`. Before it: `FrameLoop::detach()`. A frame that was waited or begun becomes a local frame. No extra `xrEndFrame` is needed, because the spec resets the frame order at the next `xrBeginSession` (XRMimic needs R6 for this). |
| `close_link()` | `xrDestroySession`, then `tracker.replace_session(0)`. The session's spaces and swapchains go away with it: there is no `xrDestroySpace` and no `xrDestroySwapchain`, neither before nor after this call. |

`xrDestroySession` is allowed in every state, but the spec calls the graceful way better. If SteamVR reacts badly, only `close_link()` changes: `xrRequestExitSession`, poll until `EXITING`, then destroy.

#### `Runtime`, `Session`, `Link`

- `Runtime` (one per `ovr_Initialize`): instance, the action set with its hand pose action (see `input.rs`), requested minor, flags, optional cached `HmdInfo`. `ovr_Shutdown` runs the steps of `ovr_Destroy` below for a live session first, then calls `xrDestroyInstance`, so a second full cycle works (Dance Central does this).
- `Session` is held as `Arc` in one global slot. The game's handle is its address. Every call compares the handle with the slot, clones the `Arc` and never follows the game's pointer. The session enters the slot only when it is complete (bugs 141, 166).
- `Link`: `XrSession`, device, view space, LOCAL space, floor space, hand spaces, kind `Probe` or `Game`. Floor space = STAGE if `xrEnumerateReferenceSpaces` lists it; otherwise LOCAL lowered by 1.675 m, the SDK's default eye height (bug 167).
- `probe()`: find the adapter by LUID, create the device, `create_session`, call `pump` until `tracker.must_begin()` (check every 2 ms, limit `STALL_LIMIT`, then -1006), `begin_session`, run one frame with zero layers, `xrLocateViews` at its display time in view space, take the refresh rate as 1 / period of that frame. It looks only at the tracker, never at the events it read itself, because another thread may have read them. It runs with `wait_lock` and `submit_lock` held; in `ovr_Create` nobody else can want them. It logs how long `READY` took. When a later step of the probe fails, `close_link()` runs before the error is returned.
- `HmdInfo` holds the finished `HmdDesc`, the raw FOV, eye pose and recommended size of both eyes, and the pixel density. The recommended sizes come from `xrEnumerateViewConfigurationViews`. Every field of `HmdDesc` has a defined value:

  | Field | Value |
  |---|---|
  | type, product_name, manufacturer | 14, "Oculus Rift CV1", "Oculus VR" |
  | available_tracking_caps, default_tracking_caps | both 0x70 |
  | default_eye_fov | mirrored FOV; for requested minor < 17, `parallel` is applied to each raw FOV before `mirrored` |
  | max_eye_fov | equal to `default_eye_fov` for every minor. The original does this for minor < 17 (O, 18007e000). For newer ones OpenXR offers no larger FOV that our runtime swapchains could show. |
  | resolution | sum of both recommended widths by the larger recommended height |
  | refresh_rate | from the probe |
  | vendor_id, product_id, serial, both firmware fields | 0 and empty. The original gives the values of the connected headset. Copying the numbers of a real Rift would invent data, so they stay neutral (deviation). |
  | available_hmd_caps, default_hmd_caps | 0. The only public flag means "virtual debug device". |

  The pixel density is `optics::pixels_per_tan` of the raw FOVs, for every minor.
- `ovr_Destroy`:
  1. Under `lifecycle`, take the session out of the slot. New calls now get -1002.
  2. Set the atomic `closing` flag; lock `frames` and notify. Threads blocked in Wait or Begin return -6000, as the original does on shutdown.
  3. Take `wait_lock`, `submit_lock` and `link` for writing. This waits at most for one running `xrWaitFrame`.
  4. **Empty the chain map**, still under these locks and before the session goes away. This releases our references to the game's textures. It makes no OpenXR call: the runtime swapchains go away with `xrDestroySession`. (U9 adds the map and this line; see step 7.)
  5. Call `close_link()`. It takes `poll_lock`, so no other thread is still polling after it.
  6. `timeEndPeriod(1)` if it was started. Return. The OpenXR session is gone, so the next `ovr_Create` cannot hit a one-session limit. Another thread may still hold a clone of the `Arc<Session>`; when it lets go, nothing calls OpenXR.
  - Every path that gets a lock re-checks `closing` first. This includes `pump` after it got `poll_lock`, and `ovr_DestroyTextureSwapChain` after it got `submit_lock`.

#### Events

`pump(try_only)`: take `poll_lock` (status calls use `try_lock` and skip the poll when another thread holds it), stop if `closing`, call `xrPollEvent` until empty. State events go to `SessionTracker::on_event`; an event for a session that is not the current one is ignored there. `XrEventDataInstanceLossPending` calls `tracker.set_lost()`. `pump` itself changes no session.

#### `ovr_GetSessionStatus`

1. NULL struct -> -1005. Zero the struct. Bad session -> -1002.
2. `pump(try_only)`.
3. If `tracker.must_end()`: `try_lock` on `wait_lock`, then on `submit_lock`. With both, check `closing` and `must_end()` again and call `end_session()`. Without both, skip; a frame call is running and does it itself. This brings back a game that only polls the status. `end_session()` may wait here for another thread's short event poll, but never for a frame.
4. Fill the fields from the tracker and write as many bytes as the SDK version has: minor < 17: 6; 17-20: 8; >= 21: 9 (bug 71).

It never waits for a frame, a condition variable or `lifecycle`.

| Field | Value |
|---|---|
| visible | `SessionTracker::is_visible()` |
| present, mounted | session not lost (real "mounted" comes in M5; listed as deviation) |
| display_lost | sticky flag |
| should_quit | state EXITING |
| should_recenter, depth_requested | 0 |
| input_focus | `SessionTracker::has_focus()` |
| overlay_present | state VISIBLE |

#### `input.rs`

One action set, one pose action with both hands as subactions on `input/aim/pose`. The work is split by lifetime:

- **Once per `XrInstance`**, in `ovr_Initialize` directly after `xrCreateInstance` and so before any session exists: `xrCreateActionSet`, `xrCreateAction`, and one `xrSuggestInteractionProfileBindings` call each for `/interaction_profiles/oculus/touch_controller` and `/interaction_profiles/khr/simple_controller`. The handles live in `Runtime`.
- **Once per session** (probe and game session alike), right after `create_session`: one `xrAttachSessionActionSets`, then one action space per hand, kept in `Link`.

Never suggest bindings or create actions per session. After an action set has been attached to any session, OpenXR answers both calls with `XR_ERROR_ACTIONSETS_ALREADY_ATTACHED`, also when that session is already destroyed. Every run attaches at least twice, so this would be an error in every run. Attaching the same set to the next session is allowed after the previous one was destroyed; `close_link()` always runs first.

**`hand_active(link, tracker, hand) -> bool`: the one test whether a hand is there.** It serves `ovr_GetTrackingState`, `ovr_GetTrackingStateWithSensorData`, `ovr_GetDevicePoses` and `ovr_GetConnectedControllerTypes`.

1. `tracker.has_focus()` is false -> false, without an OpenXR call.
2. Call `xrGetActionStatePose` for the hand pose action with that hand's subaction path. The answer is its `isActive`. A failed call -> false, logged once.

For a hand that is not there, do **not** call `xrLocateSpace`. Pass location flags 0 and no velocity to `HandMemory::update`. The hand becomes identity with status 0.

Both parts are needed. Write the reasons as a comment:

- Without focus the OpenXR spec makes only action *states* inactive. An action *space* may still be located, because it depends only on which action sets the last `xrSyncActions` named. XRMimic really does locate it (`input.rs:480` and `807-810`). The behaviour doc, section 3, says that without input focus both hands become identity with status 0.
- `isActive` changes only in `xrSyncActions`, and we call that only in a running frame loop. A game that stops sending frames while it has no focus would keep an old `isActive = true`. The tracker knows the state from the events.

**Other exports in this step**

- `ovr_Initialize` with these checks, in this order: already initialised and params NULL -> 0; params NULL or no RequestVersion -> -3002; minor > 210 -> -3002; already initialised with the same minor -> 0; with a different minor -> -3008. A second successful call changes nothing, and one `ovr_Shutdown` ends it.
- `InitParams.log_callback` is accepted and **not called** in M1; the DLL writes one log line that a callback was given. In runtime 210 the callback receives the runtime's own log lines (O, 180057290 and 18013a7c0). M5 adds this. Calling into a game from our log lines needs care, because many of them are written while a lock is held, and nothing in M1 depends on it.
- `ovr_TraceMessage` (O, 180066e90): NULL -> -1; a text of 1024 bytes or more -> -1, nothing logged; otherwise write it to our log with its level and return its length in bytes. Read at most 1024 bytes while looking for the end. The public header says the text also goes to the log callback, but runtime 210 sends it only to Windows event tracing (`EventWrite`), so not calling the callback here **is** the reference behaviour. A text that is not UTF-8 is logged with replacement characters.
- `ovr_Shutdown`, `ovr_GetVersionString` ("1.210.0", also before initialisation), `ovr_GetLastErrorInfo`, `ovr_IdentifyClient`, `ovr_ReportClientInfo`, `ovr_ReportCompilerInfo` (the last three return 0; a NULL text is ignored).
- `ovr_Detect`: service running = an `XrInstance` exists or can be created; headset connected = `xrGetSystem` succeeds. It answers at once and does not use the timeout in M1. Games normally use the copy built into them, which looks for the event `OculusHMDConnected`; that is M3.
- `ovr_Create` sets both outputs to zero first; a NULL session pointer returns -1005 instead of a crash, and a NULL LUID pointer is ignored. Not initialised -> **-1004**. A live session -> -1015 (A6). It returns after `probe()`.
- `ovr_GetHmdDesc`: with a valid handle, or with NULL while a session is live, it returns the live session's data and starts no second probe. With NULL and no session it runs a probe, destroys it and caches the result until `ovr_Shutdown`. "No headset" gives an all-zero struct and is **not** cached, so a headset connected later is found. A non-NULL wrong handle gives an all-zero struct and last error -1002.
- Trackers: `ovr_GetTrackerCount` 3, or 0 for a bad session. `ovr_GetTrackerDesc` = `tracker_desc(index)`; index 4 and above and a bad session give all zero. `ovr_GetTrackerPose`: flags 0x24, `pose` = `tracker_pose(index)`, `leveled_pose` equal to `pose`; a bad session gives all zero. The numbers are the same in both tracking origins, because the original's height in floor-level origin is unknown (deviation).
- Old and small functions, each with its defined result:

  | Export | Result |
  |---|---|
  | `ovr_GetTrackingCaps` | 0x70; bad session 0 |
  | `ovr_ConfigureTracking` | 0; bad session -1002. The two values are not used. Old games stop when it fails. |
  | `ovr_SetEnabledCaps` | Keeps `caps & 0x3400`, as the original does (O, 1801709b0) |
  | `ovr_GetEnabledCaps` | That kept value, 0 at the start; bad session 0 |
  | `ovr_SetTrackingOriginType` | Bad session -1002, a value other than 0 or 1 -> -1005 (O, 180059f70), else 0 |
  | `ovr_GetTrackingOriginType` | The set value, 0 (eye level) at the start and for a bad session |
  | `ovr_ClearShouldRecenterFlag` | Nothing to clear in M1 |

- `ovr_GetTrackingState` and `ovr_GetTrackingStateWithSensorData` (sensor data untouched): clamp the time; `xrLocateSpace` with `XrSpaceVelocity` for the view space, and for each hand space only when `hand_active` says that the hand is there; all in the current origin space; then the pure rules. **One function, `pose_state`, turns an OpenXR location into a `PoseStatef` for the head, both hands and `ovr_GetDevicePoses`**, so the angular velocity is turned into the device's axes in one place. Accelerations are zero in M1. `calibrated_origin` is the identity pose (a zeroed rotation would be invalid). A hand that is not there, also because the session has no input focus, is identity with status 0. The original keeps the hands of a game that started with FocusAware or Invisible; OpenXR gives no controller input without focus, so ours are identity there too (deviation).
- `ovr_GetDevicePoses` (O, 18005a370, 1801705c0, 180154e10), in this order:
  1. Bad session -> -1002. NULL output -> -1005. Count outside 1..=7 -> -1005, so 0 is an error too. A NULL type list -> -1005 (our check; the original would crash).
  2. Fill all outputs with the identity pose and zero velocities.
  3. Handle each device alone (bug 63). Head -> its pose, 0. A hand that is there (`hand_active`) -> its pose, 0. A hand that is not there, or one of the four objects -> stays identity, **1002**. That is a success code, so a game that checks for failure keeps its other poses. An unknown type -> stays identity, -1005.
  4. The result is `device_list_result`.
  - Input focus: when `has_focus()` is false and the game started with neither FocusAware nor Invisible, the hands stay identity and count as 0, not 1002. The original then also gives the identity for the head, but only when a value from its service allows it, and the normal value is unknown. A head that stands still is the worse error, so our head pose stays real (deviation).
- `ovr_GetConnectedControllerTypes`: a bit is set when `hand_active` is true for that hand. The spec defines `isActive` as true only while an input source is tracked. (`xrGetCurrentInteractionProfile` is not used: the spec says it gives no signal about a controller being present.) So the result is 0 until the game session has focus and the first `xrSyncActions` has run, and 0 while the session has no focus. The original answers right after `ovr_Create`. This is a deviation that M3 closes.
- `ovr_GetFovTextureSize`: `optics::texture_size` with the pixel density of `HmdInfo`. Bad session -> 0 x 0.
- `ovr_GetRenderDesc`, `ovr_GetRenderDesc2`. Bad session -> all zero (O, 1800636a0). Otherwise every field has a defined value:

  | Field | Value |
  |---|---|
  | eye | the number that the game passed, unchanged; 0 is treated as left, every other value as right |
  | fov | `ovr_GetRenderDesc2`: the given FOV. Old `ovr_GetRenderDesc`: the given FOV for minor < 17, `parallel(given FOV, eye rotation)` for minor >= 17. |
  | viewport | `optics::viewport`: for the left eye x 0, for the right eye x = the left eye's recommended width; y 0; size = the eye's recommended size. It does not depend on the given FOV. |
  | pixels_per_tan | the pixel density of `HmdInfo`, the same number for both eyes and the same that `ovr_GetFovTextureSize` uses |
  | eye pose or offset | `xrLocateViews` live in view space; if that fails or no session runs, the probe values. The old struct gets only the position. |
- `ovr_GetTimeInSeconds`.

**`stubs.rs`**: the remaining names, so all 129 exist.

- *Not supported yet* (61 functions, all return an `i32` result): last error "<name> is not supported yet", one log line, result **-1009**. They are: the DX, GL and Vk mirror functions, GL and Vk swapchains, `ovr_EnableExtension`, `ovr_EnumerateInstanceExtensionProperties`, `ovr_GetInstanceProcAddr`, both Vulkan extension lists, `ovr_GetSessionPhysicalDeviceVk`, both spellings of the Vulkan queue function, all six audio device functions, all boundary functions, the external camera functions, both stencil functions, `ovr_GetInputState`, the three vibration functions, `ovr_RecenterTrackingOrigin`, `ovr_SpecifyTrackingOrigin`, `ovr_Lookup`, `ovr_QueryDistortion`, `ovr_SetClientColorDesc`, the hybrid window, keyboard and hand functions, `ovr_GetControllerPositionUncertainty`, `ovr_ReadWavFromBuffer`, `ovr_GenHapticsFromAudioData`. A macro makes them without parameters, which is safe because on x64 the caller cleans the stack. Functions with an output pointer do not write to it.
- *Properties* (10 functions): getters return the caller's default (`ovr_GetFloatArray` returns 0), setters return false. No name or array pointer is read.
- *Special* (12 functions):
  - `ovr_GetTouchHapticsDesc` (320, 1, 6, 1, 256, 20), `ovr_GetHmdColorDesc` (zero), `ovr_DestroyMirrorTexture` (nothing), `ovr_IsExtensionSupported` (NULL output -> -1005, otherwise writes false and returns 0).
  - The four matrix and pose helpers, the two eye pose helpers and the two release helpers use the types of step 2c, because Windows returns large structs through a hidden pointer. In M1 they return zero or identity and set the last error to -1009. They write only to output pointers that are not NULL.

**`ci/check-exports.sh <dll>`**: lists the exports with `x86_64-w64-mingw32-objdump -p` and compares them with `docs/eksporty-libovr.txt`. Missing names fail. The only allowed extra name is `DllMain`. The script passes only after U9.

### Step 7. The DLL: D3D11 textures and frames (U9)

U9 adds to the list in `xr.rs`: `xrEnumerateSwapchainFormats`, `xrCreateSwapchain`, `xrDestroySwapchain`, `xrEnumerateSwapchainImages`, `xrAcquireSwapchainImage`, `xrWaitSwapchainImage`, `xrReleaseSwapchainImage`.

U9 adds to `session.rs`: the chain map with its lock (order 5) and point 4 of `ovr_Destroy`, which empties the map before `close_link()`.

**Life of a runtime swapchain.** `xrDestroySwapchain` is called in exactly two places, both while the session lives:

- in `ovr_DestroyTextureSwapChain`;
- in `ovr_CreateTextureSwapChainDX`, when a step after `xrCreateSwapchain` fails.

In every other case the swapchain goes away with `xrDestroySession`. A call on a dead handle returns `ERROR_HANDLE_INVALID` in XRMimic, which audit rule 1 reports, and is undefined behaviour in other runtimes.

**`ovr_CreateTextureSwapChainDX`**

1. Check the arguments: NULL output, NULL device or NULL description -> -1005; set the output to NULL first. A D3D12 queue returns -1009. Run `textures::plan` before anything else, so a bad description never replaces the session.
2. When the link is still the probe: take `wait_lock`, `submit_lock`, then `link` for writing. **Check again that the link kind is still `Probe`**, because another thread may have made its first chain meanwhile. If it is not, go on with point 3. Otherwise `close_link()` for the probe, `create_session` on the game's device with the per-session part of `input.rs`, `detach()`, call `timeBeginPeriod(1)`. Write the list from `xrEnumerateSwapchainFormats` to the log once. If session creation fails, run `probe()` again and return the error, so the game can try again (bug 162). No chain can exist at this point, because a chain needs the game session.
3. A chain on another device than the session's returns -1009 with a clear text (bug 87). This also holds when the game has destroyed all its textures and made a new device but kept the LibOVR session. It is a listed deviation; M2 settles it.
4. Turn on `ID3D11Multithread` protection, because `EndFrame` may run on another thread than the game's drawing.
5. Create the textures with the format, array size, bind flags and mip count from the plan. A failed `CreateTexture2D` returns -3000, as the original does, with the HRESULT in the text.
6. For colour: create the runtime swapchain (same width and height, **array size 1**, 1 mip, 1 sample, usage `COLOR_ATTACHMENT | SAMPLED | TRANSFER_DST`). If the runtime does not list the exact format, return -1009 and name the format. Depth chains get no runtime swapchain in M1.
7. Points 3 to 6 hold `link` for reading. Before the chain enters the map, check `closing`; if it is set, return -6000. `ovr_Destroy` waits for `link`, so it always finds the finished map.

**Texture arrays: only slice 0 is shown.** A LibOVR layer has no field that selects a slice, so a game cannot ask for another one. The game's texture has all the slices it asked for, but only slice 0 is copied, and both projection views use `imageArrayIndex` 0. ReviveXR also uses index 0. What the original draws is unknown, so the deviations document lists it for M2.

**Access to a chain.** A chain handle is a key into the map, never a pointer that we follow. The order of the checks is that of the original (O, functions 18005e030 with 18019b0a0, 180061ba0, 180061dc0, 180062080, 180062240, 180062490):

| Export | Checks and result, in this order |
|---|---|
| `ovr_GetTextureSwapChainBufferDX` | NULL output -> -1005. **Set the output to NULL.** NULL chain -> -1005. Bad session -> -1002. Unknown chain -> -1005. `Ring::buffer_index(index)`, so -1 means the current buffer and an index out of range gives -1005. `QueryInterface` with the game's IID; a failure -> -1005 with the HRESULT in the text, and the output stays NULL. The returned pointer carries one reference that belongs to the game. |
| `ovr_GetTextureSwapChainLength`, `ovr_GetTextureSwapChainCurrentIndex` | NULL output -> -1005. Set the output to 0. NULL chain -> -1005. Bad session -> -1002. Unknown chain -> -1005. |
| `ovr_GetTextureSwapChainDesc` | NULL output -> -1005. NULL chain -> -1005. Bad session -> -1002. Unknown chain -> -1005. On success the description that the game passed at creation, unchanged. The output is written only on success. |
| `ovr_CommitTextureSwapChain` | NULL chain -> -1005. Bad session -> -1002. Unknown chain -> -1005. Then `Ring::commit()`. It only moves the ring and does not wait. |
| `ovr_DestroyTextureSwapChain` | Bad session, NULL or unknown chain: do nothing. Take `submit_lock`, so it cannot destroy a chain that `EndFrame` is using. `closing` is set: do nothing. Take `link` for reading, remove the chain from the map, call `xrDestroySwapchain` when it has a runtime swapchain, release the textures. |

"Unknown chain" is a handle that is not in the map, for example one that was already destroyed. The original follows such a pointer; we return an error.

**Copy in `EndFrame`** for each used chain with a pending commit:

1. `xrAcquireSwapchainImage`, unless the chain already holds an image. The chain remembers it in `acquired: Option<u32>`, so a repeated `EndFrame` after an error waits for the same image and does not acquire a second one.
2. `xrWaitSwapchainImage` with the limit `STALL_LIMIT`, then `textures::image_wait(result)`:
   - `Ready`: go on.
   - `Stalled`: do not copy, do not release, call `tracker.set_lost()` and return -1003, like every other 30 s limit (bug 22).
   - `Failed`: return the mapped error.
3. `CopySubresourceRegion` of mip 0 of slice 0, or `ResolveSubresource` with the view format for MSAA.
4. `xrReleaseSwapchainImage`, clear `acquired`, clear `pending`.

Without a new commit the last released image is shown again. Comment it in code: `shortcut: one GPU copy per texture and frame; use the runtime image directly if measurements show a problem`.

**`frame_loop.rs`**. The lock names are those of step 6.

`WaitToBeginFrame(i)`:

1. Display lost -> -6000. No chain yet -> -1004.
2. Loop: take `wait_lock`, then `frames`. `closing` or lost -> -6000. If `wait_blocked()` is false, keep `wait_lock` and go on. Otherwise release `wait_lock` and wait on the condition variable, then try again. After 30 s in total: display lost, -1003.
3. `pump()`. Then look at the tracker. Only when `must_end()` or `must_begin()` is true: take `submit_lock`, check again, call `end_session()` or `begin_session()`, release `submit_lock`. In the normal case `submit_lock` is not touched, so this call never waits for `EndFrame`.
4. Session running: `xrWaitFrame`, `xrSyncActions`; the frame has `in_session = true`. `XR_SESSION_NOT_FOCUSED` from `xrSyncActions` is a success.
   Not running: a local frame. Its wake time is the previous wake time plus one refresh period, or now if that is in the past or there is no previous frame. Sleep until then. `display` = wake time + one refresh period, `period` = the refresh period from the probe, `xr_display` = `to_xr_time(display)`, `in_session = false`. This keeps the game's rhythm while the headset is off and does not return an error.
5. `wait_done(i, frame_time)`, notify. A failed `xrWaitFrame` changes no frame state, returns the mapped error and sets display lost, as in the original.

`BeginFrame(i)`:

1. Loop: take `submit_lock`, then `frames`. `closing` or lost -> -6000. Ask `can_begin()`.
2. `AlreadyBegun` -> -1015 at once.
3. `NeedsWait` -> release `submit_lock`, wait on the condition variable, then try again (30 s in total, then display lost and -1003).
4. `Ready(t)` -> release `frames`, keep `submit_lock`. With `t.in_session`, call `xrBeginFrame`; `submit_lock` guarantees that the session still runs. On an error, return it; the frame stays waited and the game may call again.
5. `begin(i)`, notify, return 0. A frame detached by a stop starts as a local frame and also returns 0.

`EndFrame(i, scale, layers, count)`, all under `submit_lock`:

1. `closing` or lost -> -6000. `check_end`. Read the layers with `layers::read`, which also handles a NULL list. Resolve handles: an unknown handle -> -1005; a chain that was never committed -> -6002. On any error here the frame stays begun, so the game may call again. The view scale data is accepted, may be NULL, and is not used in M1, because every eye layer brings its own poses.
2. `in_session` frame: copy, build one `XrCompositionLayerProjection` per eye layer: for each eye the game's pose through `clean_pose`, its FOV as angles, the clipped rectangle and `imageArrayIndex` 0; the space of the current tracking origin, or view space for HeadLocked; source-alpha blending from the second layer on. Then `xrEndFrame` with the display time of this frame. On success call `tracker.frame_accepted()`. If the copy fails, the frame stays begun. If `xrEndFrame` itself fails, turn the frame into a local one and return the error; a repeated call then ends it instead of failing forever. Local frame: drop the picture, keep the commit pending, do **not** call `frame_accepted()`.
3. `ended()`, push statistics. Return 0, also when not visible.

`SubmitFrame` and `SubmitFrame2` share one body, exactly as in section 2 of the behaviour doc: index 0 -> `next`; if nothing has begun: wait(index - 1), begin(cur); end(begun index); on error return without waiting; wait(index); `cur = next`; begin(cur). It holds no lock between these calls.

`ovr_GetPredictedDisplayTime`: bad session -> 0.0, else `FrameLoop::predicted`. The value is returned as it is, also when it already lies in the past; only pose requests are clamped. `ovr_GetPerfStats`: bad session -> -1002, NULL -> -1005 for every minor (safer than the original for old minors), then copy exactly the encoded length. `ovr_ResetPerfStats`.

### Step 8. Test game, first part (U10)

The test game knows only LibOVR. It does not know XRMimic, the control API or the swap.

**`libovr.rs`** does what a game's built-in loader does, in our own code:

1. Folder from `LIBOVR_DLL_DIR` when not elevated, otherwise the 32-bit registry view of `HKLM\Software\Oculus VR, LLC\Oculus`, value `Base`, plus `Support\oculus-runtime\`.
2. With `--check-signature`: `WinVerifyTrust` on the file.
3. `LoadLibraryW` on the full path, then `GetProcAddress` for all names in `docs/eksporty-libovr.txt` (`include_str!`, read with `lines()`). A missing name -> report `-3023`. The calls use the function types of `oxivr-core::abi`.

It never links to `oxivr`. The report contains `GetModuleFileNameW` of the module it got.

**Modes**

- `--auto --suite <load|core|stale-index|visible-gated|always-sending|no-headset|follow> --minor <N> --report <file> [--seconds <S>] [--check-signature] [--echo <text>]...`. The suites `visible-gated`, `always-sending` and `follow` run until `ShouldQuit` is 1 or `S` seconds of wall-clock time have passed (default 10, for a human run).
- `--scene`
- `--probe-gpu`: take the first adapter of `EnumAdapters1`, print its name and LUID, check that `EnumAdapterByLuid` finds it again, and create a D3D11 device with feature level 11_0 on it. It needs no LibOVR. Exit code 0 when all works, 2 otherwise, with the failing step on stderr.

`--echo <text>` may be repeated. It takes exactly one value, also when that value starts with `-`, and has no effect: the text only appears in `arguments` of the report. It exists so that a test can send arguments with spaces, quotes and backslashes through the launcher. An option that the test game does not know ends it with exit code 2 and a message.

Exit code of the other modes: 0 no failure, 1 failures, 2 could not start. `needs_human` is not a failure. Ending through the time limit is also not a failure for the game itself; the report says it in `ended_by`, and the driver tests judge it.

**Report** (JSON): `library { path, version }`, `arguments` (a list of all arguments after the program name, in order, exactly as `std::env::args` gives them, known options included), `minor`, `adapter` (name and LUID), `ended_by: "done" | "should_quit" | "time_limit"`, `tests [ { name, result: "pass" | "fail" | "needs_human", expected, actual } ]`, `samples` (head position in both tracking origins; FOV, viewport and pixels per tangent of both eyes; refresh rate; every change of `IsVisible` with its time; frame times; the median of 50 Win32 `Sleep(1)` calls before the first texture, only for information).

**`load`**: proves the swap and needs no OpenXR runtime. Four `LoadLibrary` variants return the same module; other DLL names are not swapped; all 129 names are found; `ovr_GetVersionString` works; `ovr_Create` before `ovr_Initialize` gives -1004 and both outputs zero; NULL params give -3002.

**`core` checks** (`checks.rs`); each names its rule. Every check that only needs *some* colour chain uses RGBA8 sRGB.

- *Errors*: NULL session gives -1002; NULL status with NULL session gives -1005; last error stays after a success; last error of another thread is separate; a non-supported function gives -1009 and its name in the text. `ovr_TraceMessage` returns the length of a text of 1023 bytes, and -1 for a text of 1024 bytes and for NULL.
- *Init*: no RequestVersion -> -3002; minor 211 -> -3002; second init with the same minor -> 0; NULL params after initialisation -> 0; another minor -> -3008; two full init, create, destroy, shutdown cycles; shutdown with a live session, then a new cycle.
- *Destroy with live textures*: with two colour chains and one depth chain alive, one frame shown and one more commit pending, call `ovr_Destroy`; `ovr_DestroyTextureSwapChain` with the old session and an old chain then does nothing; the next `ovr_Create`, chain and frame work. The same once with `ovr_Shutdown` instead of `ovr_Destroy`. The audit finds any destroy call on a dead handle.
- *Headset*: name, type 14, mirrored FOV, `max_eye_fov` equal to `default_eye_fov`, both tracking caps 0x70, non-zero resolution and refresh rate before any texture; `ovr_GetHmdDesc(NULL)` with a live session gives the same data; adapter LUID not zero, and a D3D11 device can be made on it; `ovr_Detect` says service and headset; for minor < 17, `ovr_GetRenderDesc(default_eye_fov).fov == default_eye_fov`.
- *Trackers and old functions*: 3 trackers; description values for index 0 and all zero for index 4; pose of index 0, 1 and 2 as in the table of step 3, flags 0x24, leveled pose equal; `ovr_ConfigureTracking` -> 0 and `ovr_GetTrackingCaps` -> 0x70; origin type 2 -> -1005 and the old origin stays; `ovr_SetEnabledCaps(0xFFFF)` then `ovr_GetEnabledCaps` -> 0x3400; `calibrated_origin` is the identity.
- *Render description*, for both `ovr_GetRenderDesc` and `ovr_GetRenderDesc2`: `eye` is the number passed; the viewport is not empty, starts at x 0 for the left eye and at the left viewport's width for the right eye, y 0; `pixels_per_tan` is positive and equal for both eyes; `ovr_GetFovTextureSize(default_eye_fov, 1.0)` equals the rounded-up product of `pixels_per_tan` and the FOV within 1 pixel; a NULL session gives an all-zero struct and an empty size.
- *Sizes*: status and statistics for minors 3, 10, 11, 13, 14, 16, 17, 20, 21, 64, with guard bytes behind the struct.
- *Status*: visible and present before the first frame, and no value 0 in between until the picture is shown. **A second thread calls `ovr_GetSessionStatus` in a loop from before the first texture chain until 10 frames later**; the picture must still start, and this is repeated for 20 create and destroy cycles. A second thread calls it while the main thread is blocked in `ovr_WaitToBeginFrame`; its calls finish during that block.
- *Textures*: RGBA8 sRGB must work. RGBA8, BGRA8 sRGB and RGBA16F: success is `pass`; -1009 with the format name in the error text is `needs_human` ("the runtime does not list this format; conversion comes in M2"); anything else is `fail`. Mips 0 is accepted. A colour chain with array size 2 is accepted, its texture reports 2 slices, and a frame that uses it returns 0. D32F depth without `DX_Typeless`: the depth view is created with an explicit `D32_FLOAT` description, and a shader view with `R32_FLOAT` works too. Render target plus depth bind -> -1005. A NULL-description render target view works on a colour chain; `DX_Typeless` gives a typeless texture; an MSAA 4x chain works and a frame with it returns 0; ring index 0, 1, 2, 0; double commit without a frame does not block. Two threads that create the first two chains at the same time both succeed. A chain on a second D3D11 device -> -1009, and the first device's chains still work.
- *Buffer access*: index -1 returns the same texture as the index from `ovr_GetTextureSwapChainCurrentIndex`, before the first commit and after each of 3 commits. The buffers 0, 1 and 2 are three different textures. Index = length, index -2 and a wrong IID (`IID_ID3D11Buffer`) each give -1005, and the output, which the test fills with a non-zero value first, is NULL afterwards. NULL output with a NULL session -> -1005; NULL chain with a NULL session -> -1005; a valid chain with a NULL session -> -1002. The same three argument checks run for length, current index and description. A destroyed chain -> -1005. After all of this a normal frame still returns 0, which proves that no error made the library permanently unusable.
- *Layers*: uncommitted chain -> -6002; left texture NULL -> -1005; `EyeFovDepth` with left depth texture NULL -> -1005, and with a committed depth chain -> 0; the frame can still be ended after such an error; 0 layers -> 0; **a NULL list with count 0 -> 0, a NULL list with count 1 -> -1005**, and that frame can then be ended; viewport 0 x 0 is accepted; one shared texture for both eyes; an all-zero render pose is accepted and the next frame works; type 4 -> -1005; type 3 -> -1009; old 8-byte header for minor 20.
- *Device poses* (`ovr_GetDevicePoses`): NULL output, count 0 and count 8 -> -1005; {HMD, 0x10} -> 1002, with a valid head pose equal to that of `ovr_GetTrackingState` within 1 cm and an identity pose for the object; {HMD, 0x8} -> -1005 and the head pose is still filled; {HMD} works before the first texture chain exists.
- *Frames*: double begin -> -1015; end with a wrong index -> -1015; begin before wait on another thread blocks, then succeeds; 90 frames with `SubmitFrame2`; 90 frames with wait on one thread and begin and end on another; `ovr_Destroy` while another thread is blocked in `ovr_WaitToBeginFrame` ends that call with -6000 and the next `ovr_Create` works at once.
- *Statistics*: count 0..=5; second read gives 0; more than 5 unread frames give 5 plus the dropped flag; newest first; scale 1.0; NULL -> -1005.
- *Time*:
  - Index 0 = next frame; linear for past and future.
  - The predicted display time belongs to the same clock as `ovr_GetTimeInSeconds`. In 90 frames, directly after `ovr_BeginFrame`, take `ovr_GetPredictedDisplayTime(current index) - ovr_GetTimeInSeconds()`. The **median** lies between **-0.05 s and +0.2 s**. A small past value is allowed, because a runtime may return late from `xrWaitFrame`. Write as a comment that XRMimic cannot show a forgotten clock conversion (its `XrTime` is the performance counter), so this check has its full value only on a real runtime.
  - A pose request 10 s in the future is limited to 0.25 s: `TimeInSeconds` of the head pose lies between `t0 + 0.25` and `t1 + 0.25`, with 1 ms tolerance, where `t0` and `t1` are the times read directly before and after the call.
- *Timer*: the median of 50 calls of the **Win32 function `Sleep(1)`** (`windows::Win32::System::Threading::Sleep`) is below 5 ms after the first texture. Never use `std::thread::sleep` here: Rust uses its own high-resolution timer on current Windows, so the check would pass even without `timeBeginPeriod(1)`. XRMimic's source does not call `timeBeginPeriod`, so it cannot hide a missing call.

The threads that call `ovr_GetSessionStatus` in a loop make 10 calls and then one `Sleep(1)`. That is still thousands of calls per second, but it keeps XRMimic's trace file, which gets a line for each call, at some megabytes.

**`stale-index`** (minor 37): the Dance Central order `1,2,3 | 4..13 | 4 | 15,16`, then `4 | 4`, with statistics after each end on the ending thread and the wait on another thread.

**`visible-gated`**: the loop of a typical LibOVR game. Ask `ovr_GetSessionStatus`; when `IsVisible` is 1, draw and call `ovr_SubmitFrame2`; when it is 0, sleep one refresh period and ask again. It makes no other frame call. It passes with at least 100 submitted frames and no error.

**`always-sending`**: always sends frames, also when not visible, with the wait on another thread than begin and end. A third thread calls `ovr_GetSessionStatus` in the loop described above. This is the opposite kind of game and the one that can meet the begin/stop race and the early `READY`. It passes when no call returns an error.

**`no-headset`**: `ovr_Initialize` works, `ovr_Detect` says no headset, `ovr_GetHmdDesc(NULL)` is all zero, `ovr_Create` gives -1007 with both outputs zero.

**`follow`**: for a driver outside the process. One thread, floor-level origin, separate Wait, Begin and End calls. Per frame, between Begin and End: `ovr_GetSessionStatus`, then `ovr_GetTrackingState` at `ovr_GetPredictedDisplayTime` of this frame, `ovr_GetDevicePoses` for both hands, `ovr_GetConnectedControllerTypes`, `ovr_GetRenderDesc2` for both eyes. It writes one JSON line per frame to `<report file>.frames.jsonl` and flushes it before End: head and hand poses, velocities, status bits, the result and both poses of `ovr_GetDevicePoses`, controller types, all status fields, and for both eyes the `FovPort` it draws with and the render pose. The render poses are the head pose times each eye's `hmd_to_eye_pose`. The suite starts with neither FocusAware nor Invisible.

**`scene`** (for a human): a floor grid, a cube on each hand, a different corner mark per eye, `needs_human` entries, until Ctrl+C or `ShouldQuit`. One small shader compiled with `D3DCompile`. It sends frames only while `IsVisible` is 1.

**Picture of the automatic suites:** the left eye is red, the right eye green. Each eye also gets a white square of 0.06 x 0.06 tangent units, centred 0.3 to the right and 0.2 above the view direction. The game computes its pixels from the `FovPort` it uses. `ID3D11DeviceContext1::ClearView` with rectangles draws all of this without a shader. The textures for drawing are fetched with index -1, as some games do. Every frame of `visible-gated`, `always-sending` and `follow` carries exactly one eye layer, because the drivers count such frames.

### Step 9. End-to-end tests and CI (U11)

**`tests/e2e/main.rs`** has two test modules. `swap::` needs no OpenXR runtime, so it proves the swap also before the XRMimic version exists. `xr::` needs XRMimic. The tests that start programs are `cfg(windows)` and `#[ignore]`, because they need the prepared folder. "Target folder" is the folder of the built files (the parent of `CARGO_BIN_EXE_oxivr-testgame`). For each run the test:

1. deletes the folder `<target>\e2e\runs\<test name>\` if it exists, then creates it empty; a failed delete fails the test. An old folder would mix two runs: XRMimic and the validation layer append to their files, and an old `control.txt` names a port that no longer answers. A test that starts the program more than once (`uneven_eyes`) gives each start its own subfolder. This path is always ASCII, because the validation layer opens its file with a narrow-character path;
2. creates `<target>\e2e\Oculus\Support\oculus-runtime\LibOVRRT64_1.dll` as a copy of `C:\Windows\System32\vcruntime140.dll` (a signed file with no LibOVR functions);
3. removes every inherited `XRMIMIC_*` variable; used only when not elevated, sets `LIBOVR_DLL_DIR` and `XR_RUNTIME_JSON`;
4. for `xr::` writes `device.ini` (below) into the run folder and sets `XRMIMIC_HIDDEN=1`, `XRMIMIC_CONTROL=127.0.0.1:0`, and with full paths in the run folder `XRMIMIC_DEVICE_FILE` (`device.ini`), `XRMIMIC_LOG` (`xrmimic.log`), `XRMIMIC_TRACE_FILE` (`trace.txt`), `XRMIMIC_CONTROL_FILE` (`control.txt`) and `XR_CORE_VALIDATION_FILE_NAME`;
5. runs the program with a 180 s limit and reads the report, the trace and the validation log. At the limit it ends the program and fails.

The base `device.ini` (keys and values were accepted by XRMimic `ffcbb56` on this host):

```ini
name=OxiVR CI headset
eye_width=512
eye_height=512
fov_left=-50.1944
fov_right=43.5312
fov_up=47.7263
fov_down=-48.9909
ipd_mm=64
eye_height_m=1.6
refresh_rates=90
default_refresh=90
extensions=
```

- The angles are the tangents left 1.20, right 0.95, up 1.10, down 1.15 for the left eye; the right eye is its mirror image.
- 512 x 512 keeps the software renderer fast.
- The empty `extensions` line switches off every optional extension. What remains are the graphics and clock extensions.
- **Clock:** every test uses XRMimic's default real-time clock. Only while a short script runs does XRMimic hold the frames and step them.

**`control.rs`**: client of the control API, standard library plus `serde_json`.

1. Wait for `control.txt` (20 ms steps, at most 30 s, or until the program ends) until its content parses as an address.
2. One connection per request, HTTP/**1.0** with `Content-Length`; read until the server closes. With HTTP/1.0 the server never uses chunked transfer, so no more HTTP code is needed. A status other than 200 fails the test with the reply's text. Read limit 60 s.
3. `state()` = `GET /v1/state`. Used fields of `session` (null when no session exists): `state`, `running`, `frames_shown`, `user.head`, `user.eyes`.
4. `script(text)` = `POST /v1/script {"source": text}`. It returns when the script has ended; the report must say `passed: true`. XRMimic holds the frames while it runs, and `frames(n)` returns only after the game has ended exactly n more frames.
5. `hold(name)` = `POST /v1/session` (R3), `close()` = `POST /v1/close`, `eyes()` = `GET /v1/capture/eyes?format=bmp&timeout_ms=10000`: a 54-byte header with width at byte 18 and height at byte 22 (negative = top down), then 4 bytes B, G, R, A per pixel; left eye in the left half. BMP needs no extra crate.

**`trace.rs`**: reads lines such as these. XRMimic wrote the first two on this host; the others follow from its source:

```text
#2 0.627 ms [t1] xrCreateInstance(info={app="OxiVR" v1, engine="OxiVR" v1, api=1.0.0, layers=[], extensions=[]}, out=0xf802b9e03cc0) -> SUCCESS (1865 us) => out=Instance(1)
#6 2.758 ms [t1] xrPollEvent(instance=Instance(1), buf=0xb66661d963f0) -> EVENT_UNAVAILABLE (10 us)
#90 812.300 ms [t1] xrWaitFrame(session=Session(5), _info=null, state=0x1) -> SUCCESS (9011 us) => state=FrameState { ty: FRAME_STATE, next: 0x0, predicted_display_time: 123456789012, predicted_display_period: 11.111111ms, should_render: true }
#94 815.100 ms [t2] xrEndFrame(session=Session(5), info={display_time=123456789012 ns, blend=OPAQUE, layers=[Projection{space=Space(12), flags=CompositionLayerFlags(0), views=[{pose=Posef { orientation: Quaternionf { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, position: Vector3f { x: 0.0, y: 1.6, z: 0.0 } }, fov=Fovf { angle_left: -0.8, angle_right: 0.7, angle_up: 0.8, angle_down: -0.85 }, swapchain=Swapchain(9), rect=Rect2Di { offset: Offset2Di { x: 0, y: 0 }, extent: Extent2Di { width: 512, height: 512 } }, layer=0}, {...}]}]}) -> SUCCESS (640 us)
#512 9123.456 ms [t7] XRMimic script(<source> PASSED: 0 checks, 0 failed, 3 frames, 0.1 s) -> SUCCESS (0 us)
```

A line has a number (order of completion), the **start** time, the thread, name, arguments, result without the `XR_` prefix, duration, and after ` => ` the outputs. The name is everything between `] ` and the first `(`. End time = start + duration; both are cut to microseconds, so every time comparison allows 5 microseconds. Handles are numbers that are never used twice.

The reader drops three kinds of lines:

- empty `xrPollEvent` lines;
- lines whose name starts with `XRMimic ` (the last sample). They are notes of the simulator, not calls; it writes one after every script (`script.rs:197-214`), so `poses_and_picture` and `uneven_eyes` always have some;
- an incomplete last line.

Any other line that it cannot read fails the test.

`audit(lines, allowed) -> Vec<String>` returns every broken rule. It is the independent check of what milestone 1 must prove. After each `xr::` run:

1. No result `ERROR_...` and no `FRAME_DISCARDED`, except those that the test allows. **No test allows `FRAME_DISCARDED`**, also not the tests with stops: it would hide a real order error in OxiVR, and a correct runtime does not return it after a restart (R6). `xrGetInstanceProcAddr` is left out, because the OpenXR loader asks for functions that no runtime has.
2. Never two sessions at once: between two successful `xrCreateSession` there is an `xrDestroySession` of the first.
3. The first `xrLocateViews` of a session starts after its `xrBeginSession` ended.
4. Frame order in each session, counted from each `xrBeginSession`: the k-th `xrBeginFrame` starts after the k-th `xrWaitFrame` ended; the (k+1)-th `xrWaitFrame` starts after the k-th `xrBeginFrame` ended; the k-th `xrEndFrame` starts after the k-th `xrBeginFrame` ended; the (k+1)-th `xrBeginFrame` starts after the k-th `xrEndFrame` ended. A frame that was open when the session ended does not count.
5. `display_time` of the k-th `xrEndFrame` equals `predicted_display_time` of the k-th `xrWaitFrame`.
6. Images, for each swapchain: acquire, wait, release, always in this order and one at a time.
7. Each projection view in `xrEndFrame`: its swapchain belongs to this session, was released at least once and holds no acquired image; the rectangle is not empty and lies inside the size from `xrCreateSwapchain`; `layer` is below its array size; the rotation's length is 1 within 0.001; every number is finite; left angle < right angle and down angle < up angle.
8. No `xrCreateAction` and no `xrSuggestInteractionProfileBindings` after the first `xrAttachSessionActionSets` of an instance.
9. There are at least as many `xrConvertTimeToWin32PerformanceCounterKHR` calls as `xrWaitFrame` calls, and at least one `xrConvertWin32PerformanceCounterToTimeKHR` call when a pose was asked for.

`game_session(lines)` returns the lines of the session of the **second** successful `xrCreateSession`; the first one is the probe. It is used only for suites that create one LibOVR session. `shown(lines)` lists its `xrEndFrame` lines with a projection layer.

`trace.rs` and `control.rs` have unit tests on Linux with sample lines: a good log that also contains the `XRMimic script(...)` line above, a line with an unknown shape (must be refused), a good log with a stop while a frame is open and a restart, one broken log per audit rule (rule 1 also with `FRAME_DISCARDED` after a restart, and with `xrDestroySwapchain` -> `ERROR_HANDLE_INVALID` after `xrDestroySession`), two threads with overlapping calls that are still right, `game_session`, an incomplete last line, and a small local TCP server for the client.

#### Rules for driven runs

A driven run is one where the test talks to the control API: `poses_and_picture`, `uneven_eyes`, all `visible_gated_*` tests and `always_sending_interrupted`.

- **Start rule.** The driver sends **no command that changes anything until `state()` shows a session with `frames_shown` >= 10**. Reason, to be written as a comment: XRMimic answers for the newest session, and during `ovr_Create` that is the probe. The probe sends no projection layer, so its `frames_shown` stays 0. A hold or a script sent to the probe would stop `ovr_Create`.
- **Waiting.** Every wait of a driver looks at its signal every 20 ms and ends when the signal is there, when the program has ended, or after 60 s. The last two fail the test and name the signal that was missing.
- **Time limits.** Each driven run passes `--seconds 150`, far above the driver's normal work and below the 180 s run limit. All of them end with `close()`, and the report must then say `ended_by: "should_quit"`. `"time_limit"` fails the test with the text "the driver was too slow or ShouldQuit never came".
- **Enough frames.** The suite `visible-gated` passes only with 100 submitted frames. So in all three `visible_gated_*` tests the last wait before `close()` is `frames_shown` >= 100.

What each driver does after the start rule:

| Test | Driver |
|---|---|
| `visible_gated_default` | Wait for 100 shown frames, `close()` |
| `visible_gated_hidden` | `hold("hidden")`; wait for state `SYNCHRONIZED`; keep it for 1 s, so that the game's status poll (once per refresh period) must see the 0; `hold("none")`; wait for `FOCUSED` and a higher `frames_shown`; wait for 100 shown frames; `close()` |
| `visible_gated_interrupted` | The three stops (below); wait for 100 shown frames; `close()` |
| `always_sending_interrupted` | The three stops, `close()` |

**The three stops.**

1. Stops 1 and 2: `hold("stopped")`; wait until `running` is false and the state is `IDLE`, so our DLL has called `xrEndSession`; keep the stop for 1 s; `hold("none")`; wait for `FOCUSED` and a higher `frames_shown`.
2. Stop 3: `hold("restart")`, so `READY` is in the queue when `xrEndSession` returns. Wait until the trace file shows the third `xrEndSession` and a new `xrBeginSession` of the game session, then for `FOCUSED` and a higher `frames_shown`.
3. `close()` moves the session to `STOPPING`, our DLL calls `xrEndSession` for the fourth time, and the runtime sends `EXITING`. The game must see `ShouldQuit` and leave with code 0.

In `visible_gated_interrupted` a frame is always open at a stop, because each `ovr_SubmitFrame2` ends with Wait and Begin of the next frame. So this test also proves that OxiVR drops an open frame correctly.

**The tests**

| Test | Passes when |
|---|---|
| `swap::without_launcher_fails` | The test game started alone with suite `load` reports -3023. This proves the swap does the work. Exit code 2. |
| `swap::swap_works` | Suite `load`, `--check-signature`. Through the launcher the module path ends in `oxivr.dll`, the signature check on the decoy passed, and the decoy's bytes are unchanged. |
| `swap::unicode_path_and_quotes` | See below |
| `swap::no_vc_runtime_needed` | The bytes of `oxivr.dll` and `oxivr-launch.exe` (MSVC build) contain no import name `VCRUNTIME140` or `MSVCP140` |
| `xr::core_minor_N` for 3, 16, 20, 24, 37, 64 | All report tests are `pass`; no `needs_human`, because XRMimic lists all tested formats. FOV is 1.20 / 0.95 / 1.10 / 1.15 mirrored. The viewports are (0, 0, 512, 512) and (512, 0, 512, 512), and pixels per tangent are 238.14 x 227.56 within 0.1 for both eyes. The head is 1.6 m higher in floor-level origin than in eye-level origin. The adapter LUID in the report equals `adapter_luid` of `xrGetD3D11GraphicsRequirementsKHR` in the trace. Refresh rate 90 Hz; minor 3 runs with 72 in the device file and must report 72 (each within 0.01). Minor 64 runs from its own copied folder with the same kind of name as in `unicode_path_and_quotes`, so the OpenXR loader is also loaded through such a path. |
| `xr::poses_and_picture` (suite `follow`) | See below |
| `xr::uneven_eyes` (suite `follow`, minor 16 and 64) | See below |
| `xr::stale_index` | The suite passes |
| `xr::visible_gated_default` | The suite passes; `IsVisible` was never 0 before `close()` (the only allowed 0 is the last entry of the list of changes) |
| `xr::visible_gated_interrupted` | The suite passes. `IsVisible` went 1 -> 0 -> 1 at least for the two long stops (the third can be too short for the game to see). In the game session every `xrBeginSession` is followed by a shown frame, and `xrEndSession` was called exactly 4 times. |
| `xr::visible_gated_hidden` | The suite passes. `IsVisible` went 1 -> 0 -> 1, `xrEndSession` was called only once (after `close()`), and shown frames follow the hidden time. |
| `xr::always_sending_interrupted` | No error from any frame call; during the two long stops the game goes on at 60 to 100 frames per second. In the game session a shown frame after every `xrBeginSession`, also the one whose `READY` comes at once, and exactly 4 calls of `xrEndSession`. |
| `xr::no_headset` | Device file with `headset=0`: the suite passes. Allowed: `ERROR_FORM_FACTOR_UNAVAILABLE`. |

Every `xr::` run also requires: the audit is clean, the exit code is 0, and the validation log exists, contains `Core Validation Layer is initialized`, and contains no line with `[VALID_ERROR`. A missing log or start line is a failure, so a layer that was not loaded cannot give a green result.

**Copied program folder.** One helper function makes it for `unicode_path_and_quotes` and `core_minor_64`: `<target>\e2e\żółć 测试 dir\<test name>\`. It deletes the folder if it exists, creates it empty and copies `oxivr-launch.exe`, `oxivr-testgame.exe`, `oxivr.dll` and, when it is there, `openxr_loader.dll` into it. So a later local run never uses old programs, and no test depends on another test.

**`unicode_path_and_quotes`.** Make the copied program folder and start the copied launcher with the copied test game. The arguments, passed with `std::process::Command::args`, which does the Windows quoting:

```text
--auto  --suite  load  --minor  64  --report  <run folder>\report.json
--echo  two words
--echo  say "hi"
--echo  C:\dir with space\
```

It passes when the suite passes, the module path in the report lies in the new folder, and `arguments` in the report equals the complete list that the test passed, element by element. Quoting an argument that has both a space and a trailing backslash needs a doubled backslash before the closing quote, so this list finds a launcher that rebuilds the command line instead of passing it on unchanged.

**`poses_and_picture`** (driver). The truth is what the driver sets or what `state()` reports. XRMimic gives poses as they are now, whatever time is asked for, so late frames cannot disturb a comparison. "The last line" is the last complete line of `frames.jsonl` after `script()` returned; the game writes it before it ends the frame, so it belongs to a frame after the change.

1. *Still poses.* `head(#{position: [0.2, 1.5, -0.3], yaw: 0.5, pitch: 0.2}); put("left", #{...}); put("right", #{...}); frames(3);` with two different positions and rotations for the hands. In the last line the head pose equals `state().session.user.head`, and each hand pose equals the pose that was put (aim pose, floor-level origin), within 1 mm and 0.1 degree. All velocities are 0. All four status bits are set for head and hands, the controller types are LTouch and RTouch, and `ovr_GetDevicePoses` returned 0 with the same hand poses.
2. *What the runtime got.* In the last shown frame of the trace: view poses equal `state().session.user.eyes` (1 mm, 0.1 degree), and the four angles equal the arc tangents of the `FovPort` in the last line, with left and down negative (0.001). This finds wrong FOV signs, swapped eyes and a lost eye pose.
3. *Picture.* `eyes()`. The centre is red in the left half and green in the right half. The white square is centred at x = (left + 0.3) / (left + right) x width and y = (up - 0.2) / (up + down) x height, with the `FovPort` tangents of that eye, within 3 pixels. This finds swapped, mirrored or upside-down pictures.
4. *Velocities* (R4), in **two** `script()` calls:
   - *Start pose:* `head(#{position: [0.0, 1.6, 0.0], yaw: 0.0, pitch: 0.5236}); frames(3);`. The head jumps here from the pose of point 1, so the first frame has a large and correct velocity. **No line up to the end of this call is judged.** After the call the driver remembers the number N of complete lines in `frames.jsonl`. Line N already has the start pose, and so has every line that the game writes between the two calls.
   - *Motion:* `walk([0.0, 0.0, -0.111111], 10); frames(3); turn(#{yaw: 0.174533}, 10); frames(3);`. That is 1 m/s and 1.5708 rad/s at 90 Hz, with the head pitched up by 30 degrees all the time.
   - *Judged lines:* all lines after line N; the first of them is compared with line N. A line whose head position differs from the line before by more than 1 mm must have linear velocity (0, 0, -1) m/s within 0.01. A line whose head rotation differs from the line before by more than 0.1 degree must have angular velocity **(0, 1.3603, -0.7854) rad/s** within 0.02. There must be at least 8 lines of each kind. (One step is 11 mm or 1 degree, so the two limits separate steps from rounding.)
   - The pitch separates the two frames: an angular velocity that was not turned into the head's axes would be (0, 1.5708, 0), and a linear velocity that was turned by mistake would not be (0, 0, -1). An identity head pose would hide both errors.
   - The judgement is one plain function over the parsed lines and N, without Windows code, in `main.rs`. It has unit tests on Linux: a made-up run with the jump before line N, still lines, 10 walk lines and 10 turn lines passes; the same run fails when it is judged from the start, with an angular velocity that was not turned, and with only 7 moving lines.
5. *No controllers.* `hands(true); frames(5);`: status 0 and identity pose for both hands, controller types 0, and `ovr_GetDevicePoses` returned 1002. `hands(false); frames(5);`: both hands are back.
6. *Focus lost.* `presence(false); frames(5);`: `HasInputFocus` 0, `OverlayPresent` 1, `IsVisible` 1; status 0 and identity pose for both hands, controller types 0; `ovr_GetDevicePoses` returned **0** (not 1002) with identity poses. XRMimic still locates the hand spaces in this state, so this point tests the rule of `hand_active` in our DLL and not the runtime. `presence(true); frames(5);`: focus and both hands are back.
7. `close()`: the game ends through `ShouldQuit` with code 0.

**`uneven_eyes`** (R5). The base device file plus `right_fov_left=-44.1275`, `right_fov_right=50.6595`, `right_fov_up=47.2026`, `right_fov_down=-49.2364`, `left_eye_yaw=5`, `right_eye_yaw=-5`. The right eye's tangents are 0.97, 1.22, 1.08, 1.16, and both eyes are turned 5 degrees outward. After the start rule and `frames(3)`:

- Minor 64: the FOV in the report is mirrored and contains both eyes: outer 1.22, inner 0.97, up 1.10, down 1.16 (within 0.001). Pixels per tangent are 238.14 x 228.57. The view poses in the trace, with their rotation, equal `state().session.user.eyes`.
- Minor 16: the FOV is mirrored, upright and at least as large as each eye's turned view, that is `parallel` and then `mirrored` of the tangents above (the test calls `oxivr-core::optics`, whose math has its own unit tests).

**`ci/setup-windows.ps1 -Target <dir> [-XRMimic <dir>] [-DownloadOnly]`**:

- Download release `release-1.1.65` of `KhronosGroup/OpenXR-SDK-Source`, check SHA-256, unpack. `OpenXR.Loader.1.1.65.nupkg`: `05638c526f07ba3a5f1084bbc3308d654d5167f844ffa1e35515325cb72e0c34`, file `native/x64/release/bin/openxr_loader.dll`. `openxr_loader_windows-1.1.65.zip`: `859d7de35b7a968112db770b09ed8bddeed3cb16fd8ae070643a857676bea6fd`, folder `x64/bin/api_layers`. Copy the loader into the target folder.
- Without `-DownloadOnly`: refuse unless `GITHUB_ACTIONS` is `true`, and refuse if the Oculus value `Base` (32-bit view of HKLM) exists with another value than ours. Then write `Base` = `<target>\e2e\Oculus\`.
- With `-XRMimic`: first load `xrmimic_runtime.dll` once with `[System.Runtime.InteropServices.NativeLibrary]::Load` and stop with the Windows error text if that fails, so a missing system DLL (R1a) is named here and not deep in a test. Write two manifests into the target folder. `xrmimic-runtime.json`: `file_format_version` "1.0.0", `runtime` with `library_path` = full path of `xrmimic_runtime.dll`. `core_validation.json`: `file_format_version` "1.0.0", `api_layer` with `name` "XR_APILAYER_LUNARG_core_validation", `library_path` = full path of the DLL, `api_version` "1.1", `implementation_version` "1", `description`, and `disable_environment` "OXIVR_DISABLE_CORE_VALIDATION". The loader refuses an implicit layer without the last field. The version fields must be strings. Then write in HKLM: `SOFTWARE\Khronos\OpenXR\1`, value `ActiveRuntime` = path of `xrmimic-runtime.json`; `SOFTWARE\Khronos\OpenXR\1\ApiLayers\Implicit`, a DWORD value 0 whose *name* is the path of `core_validation.json`. The layer is implicit, because the loader ignores the enable variable in elevated processes.

**`.github/workflows/ci.yml`**, on push and pull request, `permissions: contents: read`, actions pinned by commit hash, no `RUSTFLAGS` and no `RUSTUP_TOOLCHAIN` variable. Runner labels name a version, never `-latest`. Each job first runs `rustup toolchain install`, which without an argument installs what `rust-toolchain.toml` names.

- `linux` (`ubuntu-24.04`): `cargo fmt --check`, clippy with `-D warnings`, `cargo test --workspace`.
- `windows` (`windows-2022`, limit 60 minutes):
  1. `cargo build --workspace`; `oxivr-testgame --probe-gpu` as the first run, so a missing software adapter (A10) fails early and clearly; clippy;
  2. `ci/setup-windows.ps1 -Target target/debug`; the `swap::` tests. Everything up to here works without XRMimic;
  3. restore the cache of `xrmimic-dist\` with key `xrmimic-windows-2022-${{ hashFiles('ci/xrmimic.json', 'ci/build-xrmimic.ps1') }}`; on a miss run `ci/build-xrmimic.ps1 -Out xrmimic-dist` and save the cache at once, also when a later step fails. While `ci/xrmimic.json` is empty this step fails with its clear message. The job is then red on purpose: M1 is not done, and no skipped test looks like a green one;
  4. `ci/setup-windows.ps1 -Target target/debug -XRMimic xrmimic-dist`; the `xr::` tests;
  5. upload of reports, traces, logs and pictures (always); upload of a zip with `oxivr.dll`, `openxr_loader.dll` and both programs, made after point 2, so it exists also when point 3 fails.

### Step 10. Documents (U12)

- `README.md` (Polish): what OxiVR is, state, how to build, how to run the checks, how to fill in `ci/xrmimic.json`, how to do the human test.
- `docs/zachowanie-libovr.md`, in the style and language of that file, label [O], in our own words:
  - *Correction in section 4, trackers.* The file says that every index gets the same synthetic pose. The code (180155560; 18005a7c0 passes the index on) uses yaw 45, -45 and 135 degrees for index 0, 1 and the rest. Write the table of step 3. Add that an index of 4 and more gives an all-zero description (180155bd0).
  - *New last section, "9. Textures, render description, device poses, trace messages"*:
    - *Texture descriptions* (1801b2970, 1801ac910): the rules marked O in the part `textures.rs` of step 3; the mip count is passed on unchanged; a failed `CreateTexture2D` gives -3000.
    - *Buffer access* (18005e030, then 18019b0a0): the order NULL output -> -1005, output set to NULL, NULL chain -> -1005, bad session -> -1002, no compositor yet -> -1004; index -1 is replaced by the current index; any other index outside 0..length -> -1005; a failed `QueryInterface` -> -1005.
    - *Length, current index, description, commit, destroy* (180061ba0, 180061dc0, 180062080, 180062240, 180062490): the order of checks from the table in step 7; current index and commit also return -1004 without a compositor.
    - *Render description* (180150d50, 180283bc0, 1800636a0): the eye number is echoed, and every value except 0 means the right eye; the viewport is the eye's stored size, with x = the left width for the right eye and y = 0; one pair of pixels per tangent for both eyes; a bad session gives an all-zero struct.
    - *Velocities* (180158cc0, 1801592b0): linear velocity and acceleration are turned into the tracking origin; angular velocity and acceleration stay along the device's own axes; prediction multiplies the turn on the right side.
    - *`ovr_GetDevicePoses`* (18005a370, 1801705c0, 180154e10): the order and results of step 6, including the count limit 1..=7, 1002 for a device that is not connected, -1005 for an unknown type, the result rule, and the case without input focus with its unknown service value.
    - *Enabled caps and tracking origin* (1801709b0, 180059f70): the mask 0x3400; -1005 for an origin above 1.
    - *`ovr_TraceMessage`* (180066e90, 180072b70): NULL or 1024 bytes and more -> -1, otherwise the length; the text goes only to Windows event tracing, not to the log callback, although the public header says so. *Log callback* (180057290, 18013a7c0): it receives the runtime's own log lines.
    - *NULL layer list with count > 0* (180062b00, 180171f00): no check, the pointer is read.
- `docs/roznice-oxivr.md` (Polish): every deviation from Meta's runtime in M1. Say for each which milestone closes it, or "original unknown". The list:
  - neutral statistics fields; one statistics entry per finished frame; NULL statistics pointer for old SDKs
  - prediction done by the runtime; accelerations zero
  - `calibrated_origin` is always the identity (M3); height of the artificial trackers in floor-level origin (original unknown)
  - `ovr_GetDevicePoses` without input focus keeps the head pose, where the original can return the identity; a NULL type list gives -1005
  - without input focus the hands are identity for every game, also for one started with FocusAware or Invisible, where the original keeps them (permanent: OpenXR gives no controller input without focus)
  - mounted = present; `IsVisible` during session start; `ovr_GetSessionStatus` ending a stopped session
  - `ovr_GetConnectedControllerTypes` is 0 until the game session has focus, and while it has none (closed in M3)
  - canted eyes for old SDKs; cleaned render poses (original unknown); view scale data not used
  - vendor id, product id, serial number and firmware of the headset are 0 or empty, headset caps 0; `max_eye_fov` equals `default_eye_fov` for all SDK versions; pixels per tangent is the larger value of both eyes (permanent)
  - the log callback of `ovr_Initialize` is accepted but not called (closed in M5)
  - a NULL layer list with a count above 0 returns -1005, where the original would crash the game; the same for chain handles that were already destroyed (permanent)
  - `ovr_CommitTextureSwapChain` never returns -6001, because our ring never fills
  - `AutoGenerateMips` accepted, only mip 0 shown (M2); a colour format that the runtime does not list gives -1009 (M2); sample count and negative mip count are checked by us
  - the depth textures of `EyeFovDepth` are checked but not used (M2)
  - texture arrays: both eyes show slice 0, the other slices are never shown (original unknown, M2)
  - a second D3D11 device in one session: -1009, also when all textures of the first device are gone (original unknown, M2)
  - `ovr_Detect` without its timeout; second `ovr_Create` (original unknown); the functions that return -1009
  - Not a deviation, but worth one line there: depth chains are typeless in both runtimes, so a NULL depth view description fails in both.

## 4. Verification

### On this Linux host

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Proves the pure rules (frame order, `IsVisible`, focus, early and late `READY`, texture formats, buffer index, layer reading, pixel density, velocities, hands that go away and come back, device list, tracker poses, statistics), struct layouts, and of the e2e tests the audit, the trace reader with the simulator's own notes, the control client and the velocity judgement.

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

Proves that all Windows code compiles and links, and that every typed export has the signature written in `abi.rs`.

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

Proves that all 129 names are exported.

None of these three needs XRMimic.

### On the GitHub Windows runner (`windows-2022`)

Without XRMimic:

```powershell
cargo build --workspace; ./target/debug/oxivr-testgame.exe --probe-gpu; ./ci/setup-windows.ps1 -Target target/debug; cargo test -p oxivr-testgame --test e2e -- --ignored --test-threads=1 swap::
```

With the pinned XRMimic version:

```powershell
./ci/build-xrmimic.ps1 -Out xrmimic-dist; ./ci/setup-windows.ps1 -Target target/debug -XRMimic xrmimic-dist; cargo test -p oxivr-testgame --test e2e -- --ignored --test-threads=1 xr::
```

**Unproven until the user allows a push**, because no Windows program can run on this host:

- the injection and the hook, including A4 and A5;
- that arguments with quotes and backslashes arrive unchanged through the launcher;
- the build with the MSVC linker and the static C runtime;
- D3D11 on the runner's software adapter (A10).

**Unproven until a push and until `ci/xrmimic.json` names a version that meets R1**:

- `oxivr.dll` working at all with the OpenXR loader and a runtime;
- textures (colour and depth), buffer access with `QueryInterface`, copies, pixels, and the order in which textures and session go away;
- frame pacing, the lock rules under real threads, session events read by another thread, start and stop of a visible-gated game (this also needs R3 and R6), and the timer rule in real time;
- poses, hands without input focus, velocities (R4), uneven eyes (R5), "no headset" (R2), and the drivers against the real game process;
- that the validation layer loads, and its verdict.

**Not proven by any automatic test in M1** (see the limits in 1.5): the reaction to a lost session and to a single failing frame call in the running DLL, prediction to a future time, a forgotten clock conversion, typeless runtime images, one missing controller. The first two are planned for M5, the others are covered by unit tests or by the human test.

Until then M1 is "code complete", not "done". The runner is Windows Server 2022, so a green CI still does not prove Windows 11.

### Human test with a headset

**Unproven until a human runs it on SteamVR on Windows**: Windows 11 itself, the change from probe session to game session, `READY` time at `ovr_Create`, FOV on the first probe frame, the refresh rate from the frame period, two instance cycles in one process, the swapchain formats that SteamVR lists for D3D11 (A13), typeless images with the copy and the MSAA resolve, the clock conversion, real poses, velocities and hand offset, picture in the headset, whether a hidden session comes back without frames (A11), the real signed Meta file, the non-elevated path, antivirus reaction, the cost of the texture copy.

When someone has Windows 11, SteamVR as OpenXR runtime and any headset:

1. Unpack the CI zip and start SteamVR.
2. Run the two automatic suites and send back both reports and `%LOCALAPPDATA%\OxiVR\logs`. No test may say `fail`. `needs_human` for a texture format is allowed; it says that SteamVR does not list that format. The second suite ends by itself after 10 seconds, so `ended_by: "time_limit"` is normal there. Compare the refresh rate in the report with the one in SteamVR's settings.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --check-signature --report core.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite visible-gated --minor 64 --check-signature --report visible.json
```

3. Run the scene. Check that the floor does not swim, the hands follow, each eye shows its own mark, and the picture and the hands come back after opening the SteamVR menu and after taking the headset off for a minute:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --scene
```

Without the Meta app, set `LIBOVR_DLL_DIR` to any folder and drop `--check-signature`; the swap does not need the file.

M1 is done when CI is green. The human test is reported separately and does not block M2, but a failure of the probe-to-game session change is fixed before M2.

## 5. Risks

| Risk | Effect | What we do |
|---|---|---|
| The XRMimic version that meets R1 comes late | No e2e run on an OpenXR runtime, M1 stays "code complete" | Units U1-U12 do not wait for it. The `swap::` tests run without it. R2-R6 block only single tests, so the first run can start with R1 alone. |
| XRMimic's Direct3D 11 frame path uses shared textures and fences that nobody has tried on the software adapter | R1 is more work than expected | R1(d) names it. XRMimic already returns success from `xrEndFrame` when its own copy fails, so without it only the picture check would fail. |
| XRMimic is young: no CI, no conformance results, one author | Wrong behaviour that we take for right, or a further gap like R6 that shows only on the runner | The audit takes its rules from the OpenXR spec, the Khronos validation layer runs in every test with proof that it was loaded, limits are listed in 1.5, and the human test runs on SteamVR. When a test turns red, compare the trace with the spec first. If XRMimic is wrong, add a requirement to `ci/XRMIMIC.md`; do not relax the audit. If the spec allows what it does, the rule belongs in our DLL, as with the hands without focus. |
| The trace format changes in a new XRMimic version | The audit cannot read it | The version is pinned. An unreadable line fails the test instead of being skipped. |
| SteamVR reacts badly to destroying one session and creating another | Black picture or an error at the first texture | It is the first human test. Step 1 of a fix: the graceful exit inside `close_link()`. Fallback: approach C, one session on our own device, which changes only `d3d11.rs` and the session start. |
| The headset lies unused and SteamVR does not send `READY` within 30 s (the spec allows a runtime to wait for the user) | `ovr_Create` waits, then fails | Clear log and error text. The human test measures the real time. |
| "Hidden": a runtime moves a session from SYNCHRONIZED back to VISIBLE only when it gets frames, but the game has stopped sending them | Picture does not return for games that wait for `IsVisible` | The scene in the human test covers it (SteamVR menu, headset off). If it happens: send empty frames from our own thread while the session is synchronised and the game is silent (approach C in 1.6). It is not built now, because nothing shows that it is needed. |
| SteamVR's frame period differs from the headset's refresh rate, for example while it halves the frame rate | Wrong refresh rate in `HmdDesc` | The probe reads it before the game has any load. The human test compares it. If it is wrong, add `XR_FB_display_refresh_rate`, which SteamVR has. |
| SteamVR does not list a format that a game uses, probably plain RGBA8 | That game gets -1009 at its first texture | No real game is promised before M3, and M2 brings format conversion. The log and the human test show the real list, so M2 is planned with facts. |
| A game makes a new D3D11 device and keeps the LibOVR session | That game gets -1009 with a clear text | Listed deviation. M2 settles it before the first real games in M3. |
| GitHub retires the label `windows-2022` one day | CI stops until the label is changed | No retirement is announced on 26 December 2026. The change is then one deliberate commit with its own CI run. |
| The software renderer is slow | Fewer than 90 frames per second | Eye size 512 x 512, no window. No test asks for 90 frames per second while a picture is drawn. The longest frame wait of a driver, 100 frames in 60 s, needs only 2 frames per second. Motions run on exact frames inside a script. |
| The runner stops the game for a moment | A time check fails by chance | Time checks use a median and a wide window. Pose checks do not depend on time. Driven runs have 150 s and wait for signals, not for guessed times. |
| The validation layer reports an error that is not our fault | Red CI | Look at the source of that message. If it is not a rule of the OpenXR spec, the test gets a named exception with the reason in a comment. |
| Test game and library share the types and signatures of `abi.rs` | A wrong layout or signature stays hidden | Size and offset tests with numbers measured from the official headers; signatures are listed in this plan and U2's reviewer compares them with `OVR_CAPI_Prototypes.h`; first real game in M3 |
| Our loader code in the test game differs from Meta's shim | A real game behaves differently | The swap works at `LoadLibraryExW`, below all known shim versions. First real game in M3. |
| A game uses the log callback or the headset's vendor id | It gets no callback, or sees 0 | Both are listed deviations. No known game depends on them, and the DLL's log shows when a callback was given. |
| Antivirus blocks remote threads | Game does not start | The launcher reports the exact failing step. The programs and the installer are not signed: there is no certificate for now (M7). |
| Loading order: our DLL loads in a remote thread before the main thread runs | A rare start-up problem in a game | RenderDoc uses the same order on games. `DllMain` does only the hook and the event. |
| A deadlock between frame calls, status and destroy | Frozen game | One lock order, `poll_lock` taken only inside `pump` and the four session functions, no condition wait with another lock held, `try_lock` in the status call, three-stop and destroy-while-blocked tests, 180 s limit per e2e run |
| The 5 ms timer check is unstable on the runner | Random red CI | The check uses a median. No other test compares wall-clock time tightly. |
| The game's own D3D11 device was created single-threaded | Copy on another thread is unsafe | The same limit applies to every OpenXR runtime. Logged once. |

## 5a. Binding corrections from the last review

They override the text above wherever the two differ.

1. After one failed `xrBeginFrame`, a game that uses `ovr_SubmitFrame` or `ovr_SubmitFrame2` freezes for 30 s and then loses the display for good. Step 7 says that on such an error "the frame stays waited and the game may call again". Games that call Wait, Begin and End themselves can do that. A SubmitFrame game cannot, because Wait and Begin happen inside our shared body.

Failure scenario:
1. The last step of `SubmitFrame2`, `begin(cur)`, gets a non-loss error from `xrBeginFrame`, for example a runtime failure. `FrameLoop` then has `waited = Some` and `begun = None`.
2. The game calls `SubmitFrame2` again. The body says: "if nothing has begun: wait(index - 1), begin(cur)".
3. `wait_blocked()` is true, because the earlier waited frame never began. Nobody else will begin it, so the call waits 30 s, sets display lost and returns -1003.

In Meta's runtime this state cannot come from a single failed call, because its BeginFrame fails only by a timeout that already sets display lost. No M1 test covers it, because XRMimic cannot make `xrBeginFrame` fail.

   **Do this:** In step 7, change the shared body to: "if nothing has begun: call wait(index - 1) only when no frame is waited already; then begin(cur)". Add one unit test to `frame.rs`: after a `Ready` without `begin`, the submit path begins the waited frame and does not wait again. A small pure helper on `FrameLoop`, for example `needs_wait_before_submit()`, makes this testable on Linux.

2. The lock table in step 6 does not cover all state that several threads change. `HandMemory` (last valid position) and `HeadMemory` (last pose) are written by every `ovr_GetTrackingState`, `ovr_GetTrackingStateWithSensorData` and `ovr_GetDevicePoses` call. The tracking origin and the enabled caps are written by their setters. The table names only the tracker, the statistics queue and the session slot at order 8. The implementer of U8 has to guess where these four live. A wrong choice, such as holding their lock across `xrLocateSpace`, breaks the "field access only" rule that the reviewers check.

   **Do this:** Extend row 8 of the lock table: "`tracker`, statistics queue, session slot, head and hand memory: field access only". Add one sentence: "The tracking origin and the enabled caps are atomics in `Session`. The head and hand memory is locked only for `update`, after `xrLocateSpace` has returned."

## 6. Units

| id | goal | files | dependsOn |
|---|---|---|---|
| U1 | Workspace with final manifests, fixed Rust version, lints, lockfile, static C runtime setting, line-ending rule, the safety contract in `exports/mod.rs` and empty `pub` modules that builds and tests on Linux and for `x86_64-pc-windows-gnu` (step 1) | `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.gitignore`, `.gitattributes`, `.cargo/config.toml`, `crates/oxivr-core/Cargo.toml`, `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/frame.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/stats.rs`, `crates/oxivr-core/src/optics.rs`, `crates/oxivr-core/src/tracking.rs`, `crates/oxivr-core/src/textures.rs`, `crates/oxivr-core/src/layers.rs`, `crates/oxivr-core/src/names.rs`, `crates/oxivr/Cargo.toml`, `crates/oxivr/src/lib.rs`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/log.rs`, `crates/oxivr/src/guard.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/input.rs`, `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/frame.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/src/main.rs`, `crates/oxivr-testgame/Cargo.toml`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/scene.rs` | none |
| U2 | LibOVR types (including the `EyeFovDepth` body), constants, one function type per typed export (68 in total), layout tests (step 2) | `crates/oxivr-core/src/abi.rs` | U1 |
| U3 | Frame state machine, session state with the `IsVisible` rule, `has_focus` and the early and late `READY` tests, statistics queue, all with tests (step 3) | `crates/oxivr-core/src/frame.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/stats.rs` | U2 |
| U4 | FOV, pixel density and viewport rules; tracking rules with the two velocity frames, the hand that goes away and comes back, the device list result and the tracker poses; all with tests (step 3) | `crates/oxivr-core/src/optics.rs`, `crates/oxivr-core/src/tracking.rs` | U2 |
| U5 | Texture plan with the depth and mip rules, ring with `buffer_index`, viewport clipping, image wait result, layer reading with the NULL list rule and pose cleaning, with tests (step 3) | `crates/oxivr-core/src/textures.rs`, `crates/oxivr-core/src/layers.rs` | U2 |
| U6 | Library swap: name rule with tests, log, hook with `DllMain`, launcher (steps 3 and 4) | `crates/oxivr-core/src/names.rs`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/log.rs`, `crates/oxivr-launch/src/main.rs` | U1 |
| U7 | XRMimic as CI runtime: the one file that names repository and commit (still empty), the list of what OxiVR needs from it (R1 to R6) with the limits, and the script that fetches and builds the pinned commit; no XRMimic code or patch (section 1.5, step 5) | `ci/xrmimic.json`, `ci/XRMIMIC.md`, `ci/build-xrmimic.ps1` | none |
| U8 | DLL part 1: panic barrier, OpenXR instance with the action set and its bindings, `hand_active` as the one test whether a hand is there, locks, the four session functions, probe session, create and destroy, events, status, headset and render description with every field defined, tracking with one `pose_state` for all devices, `ovr_GetDevicePoses`, trackers, old functions, trace messages, stubs, export check script (step 6) | `crates/oxivr/src/guard.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/input.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/stubs.rs`, `ci/check-exports.sh` | U2, U3, U4, U6 |
| U9 | DLL part 2: swapchain functions in the table, D3D11 textures, the chain map and its emptying in `ovr_Destroy` before the session goes away, chain access with the check order of step 7, session on the game's device, frame loop, statistics; all 129 exports present, `ci/check-exports.sh` passes (step 7) | `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/frame.rs` | U5, U8 |
| U10 | Test game, first part: all seven suites including `load`, the device pose, tracker, buffer access, render description and destroy-with-live-textures checks, the `--probe-gpu` mode, the `--echo` option, report with `arguments` and `ended_by`, and scene (step 8) | `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/scene.rs` | U2 |
| U11 | End-to-end tests in the modules `swap::` and `xr::` with a clean folder for each run, HTTP control client, trace reader that drops the simulator's own notes, the audit rules, the velocity judgement as a plain function, unit tests for these, the start rule for every driver, Windows setup script, CI workflow (step 9) | `crates/oxivr-testgame/tests/e2e/main.rs`, `crates/oxivr-testgame/tests/e2e/control.rs`, `crates/oxivr-testgame/tests/e2e/trace.rs`, `ci/setup-windows.ps1`, `.github/workflows/ci.yml` | U4, U6, U7, U9, U10 |
| U12 | README, deviations document, and in the behaviour doc the tracker correction and the new section 9 (step 10) | `README.md`, `docs/roznice-oxivr.md`, `docs/zachowanie-libovr.md` | U9, U11 |

U1 and U7 start at once. After U1, units U2 and U6 run at once. After U2, units U3, U4, U5 and U10 run at once. A unit that finds a missing dependency or `windows` feature reports it to the orchestrator instead of editing a manifest while other units run. No unit waits for the new XRMimic version; filling in `ci/xrmimic.json` is a later one-line change.
