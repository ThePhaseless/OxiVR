# OxiVR: roadmap to 1.0 and detailed plan for milestone 1

Binding source: `docs/opis.md`. Behaviour reference: `docs/zachowanie-libovr.md` (called "the behaviour doc" below). "Bug N" means row N of `docs/bledy-revived.md`.

## 0. Roadmap to version 1.0

Each milestone gets its own detailed plan when it starts. Every milestone keeps all earlier automatic checks green.

| # | Milestone | Visible or measurable result | Exit check | Depends on | Human test on Windows with a headset |
|---|---|---|---|---|---|
| M1 | Vertical slice (this plan) | Our test game, started by our launcher, gets our DLL instead of Meta's file, draws two eyes with D3D11, reads head and hand poses and writes a pass/fail report | GitHub Actions Windows job is green: every e2e test passes against our fake OpenXR runtime, and the Khronos validation layer ran and reports no error | nothing | Run the CI artifact on SteamVR: the report has no `fail`, the grid floor stands still, the hand cubes follow the hands. Copy the logs back. |
| M2 | Complete D3D11 picture | Test game room "image and layers": depth, quad, cylinder, cube, head-locked, bottom-left origin, EyeMatrix, multires, MSAA, mips, format conversion, desktop mirror, FOV stencil | Pixel checks of every layer type in CI | M1 | Look at the layer room; confirm text panels, cylinder, cube and mirror |
| M3 | Controls, sound, room; first real games | Touch buttons, gamepad, constant and sampled vibration, headset speakers and microphone, boundary, recentering, helper exports, session properties. Connected controllers are known right after `ovr_Create`. The launcher follows child processes. `ovr_Detect` inside a game sees a headset (event `OculusHMDConnected`). | CI rooms green, and Dance Central VR runs for 30 minutes | M2 | Play Dance Central VR; feel the vibration; listen on headset audio; measure the hand pose offset |
| M4 | D3D12, OpenGL, Vulkan | The test game passes the same rooms with every graphics API | The automatic suite passes with all four APIs (software adapters in CI: WARP, Mesa) | M2 | One short run per API on a real GPU |
| M5 | States, old SDKs, full test game | Headset removed, SteamVR menu open, connection lost, refresh rate or IPD changed in game, SDK 1.3-1.64 profiles. Measuring mode for Meta's runtime. Every bug from the list that is visible through LibOVR calls has a test. | Suite passes for all version thresholds; a checklist maps each LibOVR-visible bug number to a test | M3, M4 | Take the headset off and on, open the menu, switch SteamVR off. If someone has a Meta headset: run measuring mode. |
| M6 | Game list, launcher window, SteamVR library | The player sees owned games with name and cover in SteamVR and in our window, adds an `.exe`, starts one copy only, reads errors and the log. The window shows whether SteamVR and the Meta software are ready. Oculus library games that do not use LibOVR are listed too and start normally, without the swap. A public list names the games that block the swap; they get a clear message, never a bypass. | Tests on fake Oculus libraries, including other disks, moved, removed or updated games, and a game without LibOVR that starts without `oxivr.dll` in its process. Tests of the state display with SteamVR or the Meta software missing. | M3 | Start a game from the SteamVR library and from the window; double-click once; start one game without LibOVR; close SteamVR and look at the state display |
| M7 | Installer, uninstaller, migrator | Install, take over data from Revive or Revived after consent, uninstall without traces | CI installs, uninstalls and compares registry and files before and after | M6 | Real migration on a machine that had Revived |
| M8 | 1.0 | The agreed game list works at least as well as in Revived through OpenVR | 30 minutes per game, or an entry in the public list of open problems | M5, M7 | Play the agreed games |

Two facts found while planning shape later milestones. The Khronos runtime inventory lists the extensions of SteamVR 2.19 on Windows:

- It has `XR_KHR_composition_layer_depth`, `XR_KHR_visibility_mask`, `XR_EXT_user_presence`, `XR_FB_display_refresh_rate`, `XR_EXT_local_floor`, `XR_META_performance_metrics`, D3D11, D3D12, OpenGL, Vulkan and `XR_KHR_win32_convert_performance_counter_time`.
- It has **no** cylinder layer, **no** cube layer and **no** audio device extension. M2 must draw cylinder and cube itself. M3 must find the audio devices through Windows.

The code still asks the runtime which extensions it has. This list never becomes a name or version check.

**Open decision, taken by the user separately:** whether the GitHub repository is private or public, and the permission to push. No unit depends on it. Section 4 lists what stays unproven until then.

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

For the missing device, `ovr_Create` starts a **probe session** with our own small D3D11 device on the adapter the runtime names. It waits for `READY`, begins the session, runs one empty frame and reads FOV, eye poses and refresh rate. The probe stays alive, so poses work before the first texture (bug 146). The first `ovr_CreateTextureSwapChainDX` replaces it with a session on the game's device. That needs no name check and no extra extension.

### 1.2 Swapping the library in memory

| Approach | Cost | Consequences |
|---|---|---|
| A. Vendor Microsoft Detours, use `DetourCreateProcessWithDllEx` and `DetourAttach` | About 5 C++ files in the repo and our own build script | Proven, but the DLL path is ANSI, so folders outside the Windows code page fail (bug 109) |
| B. **`CREATE_SUSPENDED` + `CreateRemoteThread(LoadLibraryW)` in the launcher, crate `minhook` in the DLL** | About 80 lines of Rust plus one small crate | Unicode paths work. RenderDoc uses the same method on games. |
| C. `CREATE_SUSPENDED` + `QueueUserAPC` | About the same | Microsoft's documentation advises against queuing APCs to another process |

**Chosen: B.** `minhook` 0.9.0 (MIT, December 2025) contains the MinHook C sources; they compile on this host with mingw. The pure-Rust `retour` is worse here: stable 0.3.1 needs another C library, and 0.4 is an alpha.

One DLL, `oxivr.dll`, is both the injected library and the LibOVR replacement. When it loads, it hooks only `LoadLibraryExW` in `kernelbase.dll`. If the file name is exactly `LibOVRRT64_1.dll`, the hook loads `oxivr.dll` by its own full path instead. The game gets a normal, counted module handle, so its later `FreeLibrary` is balanced. No file is touched, so the signature check on Meta's file still sees Meta's file.

### 1.3 OpenXR binding and loader

- `openxr-sys` 0.15.0 (raw types and function pointers) for our DLL and for the fake runtime. The typed `openxr` crate ties objects to Rust lifetimes that do not fit C handles, and it cannot be used to write a runtime.
- The official Khronos `openxr_loader.dll` 1.1.65, placed beside `oxivr.dll` and loaded by full path. Talking to the runtime without the loader would ignore the player's OpenXR API layers.
- The instance asks for OpenXR **1.0** (bug 19).

### 1.4 Automatic test without a headset

It looks feasible. Evidence:

- D3D11 on WARP already runs on hosted Windows runners in other projects' workflows (RetroArch `Windows-d3d-harness.yml`, PlotJuggler `windows-ci.yml`).
- The runner `windows-2025` is Windows build 26100 and has Rust 1.100.1, the same version as this host.
- Several Rust projects implement `xrNegotiateLoaderRuntimeInterface`, and `openxr-sys` has all negotiation types.
- The Khronos release zip contains a ready `x64/bin/api_layers/XrApiLayer_core_validation.dll`. It checks our OpenXR calls independently of our own fake runtime. Its source writes the line `Core Validation Layer is initialized` at every instance creation, so a test can prove that the layer was really loaded.

One trap, read in the loader source (`src/common/platform_utils.hpp:310-321`, `src/loader/manifest_file.cpp:477`): in an elevated process the loader ignores `XR_RUNTIME_JSON` and `XR_ENABLE_API_LAYERS`, and it reads layer manifests only from HKLM. Meta's shim ignores `LIBOVR_DLL_DIR` in the same case. Hosted Windows runners run elevated (assumption A3), so CI writes registry keys in HKLM instead.

### 1.5 When may a game stop sending frames?

Many LibOVR games, including Meta's own small sample, send a frame only when `ovr_GetSessionStatus` says `IsVisible = 1`. An OpenXR session becomes visible only after the application has sent frames, and it comes back after a stop only when the application has called `xrEndSession`. So a wrong `IsVisible` rule can leave a game black for good.

| Approach | Cost | Consequences |
|---|---|---|
| A. `IsVisible` = OpenXR state `VISIBLE` or `FOCUSED` | None | The game above never starts, or never comes back after a stop |
| B. **Report visible while the session still needs frames to start, and let the status call end a stopping session** | One small pure state type with unit tests | Works for games that always send frames and for games that wait for `IsVisible`. No extra thread. |
| C. Our own thread sends empty frames while the game is silent | A thread that shares the frame order with the game | Solves the same problem and one rare case more (section 5, "hidden"), but adds the hardest kind of concurrency |

**Chosen: B.** Steps 3 and 6 give the exact rule. It also agrees with the behaviour doc, section 2: the start flag clears only when the first frame has been *accepted*.

### 1.6 Session events and threads

Any thread can call `ovr_GetSessionStatus`, and that call reads OpenXR events. If an event for a new session arrives before our own state knows the session, the event is lost and `READY` never comes again.

| Approach | Cost | Consequences |
|---|---|---|
| A. Keep events of unknown sessions and replay them later | A second list and rules for when to clear it | Works, but the state now depends on two places |
| B. **Hold the event lock across each session call and its state update** | Four small functions, no new data | No event can be read in between. The status call uses `try_lock` and only skips one poll. |
| C. Let only the frame thread read events | None | A game that waits for `IsVisible` never calls a frame function and never sees `READY` |

**Chosen: B.** Step 6 gives the rule. The state type is also written so that an early `READY` cannot be overwritten.

### 1.7 Crates

Five workspace crates. Only one holds logic that must be tested without Windows:

| Crate | Output | Why separate |
|---|---|---|
| `oxivr-core` | rlib | Types and rules; no Windows code; unit tests run on Linux |
| `oxivr` | `oxivr.dll` | The LibOVR DLL |
| `oxivr-launch` | `oxivr-launch.exe` | Must not contain the 129 exports |
| `fake-openxr` | `fake_openxr.dll` + rlib | Test only; never shipped |
| `oxivr-testgame` | `oxivr-testgame.exe` + e2e test | An ordinary program that knows only LibOVR |

External crates: `windows` 0.101, `openxr-sys` 0.15, `minhook` 0.9, `serde_json` 1. Nothing else. All four versions were checked on crates.io on 26 December 2026.

### 1.8 Assumptions

- A1. The implementers may install the Rust target `x86_64-pc-windows-gnu` on this host. mingw-w64 gcc, `dlltool` and `objdump` are already installed.
- A2. The local Windows build uses the `-gnu` target (it links here). CI and shipped files use `-msvc`. Both use the same C calling convention.
- A3. GitHub Windows runners run elevated and allow writes to HKLM. The setup script checks this and fails with a clear message.
- A4. `C:\Windows\System32\vcruntime140.dll` on the runner has an embedded Microsoft signature. The test asserts this first.
- A5. `LoadLibraryW`, `LoadLibraryA` and `LoadLibraryExA` all pass through `LoadLibraryExW`. A test calls all four. If one does not pass, that function gets the same hook.
- A6. `ovr_Create` with a live session returns `ovrError_InvalidOperation` (-1015). The original behaviour is not known.
- A7. The hand pose is OpenXR `input/aim/pose`, the same choice as ReviveXR. The exact offset to LibOVR's hand pose is unknown and is measured in M3.
- A8. The licence and the GitHub repository are not decided, so every manifest has `publish = false` and no `license` field.
- A9. Commit messages carry no AI attribution lines.
- A10. The LUID that `IDXGIFactory4::EnumWarpAdapter` reports can be found again with `EnumAdapterByLuid`. No source confirms this, so `oxivr-testgame --probe-gpu` checks it as the first CI step. If it is false, the fake runtime takes the LUID of the software adapter from `EnumAdapters1` (`DXGI_ADAPTER_FLAG_SOFTWARE`) instead.
- A11. A runtime moves a session from `SYNCHRONIZED` back to `VISIBLE` by itself, without new frames from the application. The spec only says that the application *should* go on with its frame loop. See section 5, "hidden".
- A12. The reference files under `/tmp` may disappear. Everything an implementer needs from them is written in this plan.
- A13. SteamVR lists RGBA8 sRGB for D3D11. This is likely but not proven. The only list found is a user's list for D3D12 from October 2021. It has RGBA8 sRGB, BGRA8 sRGB and RGBA16F, and it does **not** have plain RGBA8. The human test logs the real D3D11 list.

## 2. Files

All files are new, except `docs/zachowanie-libovr.md`, which gets one new section (step 10). `docs/opis.md`, `docs/gra-dance-central.md`, `docs/bledy-revived.md` and `docs/eksporty-libovr.txt` stay unchanged.

| File | Content |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `.gitignore` | Workspace, shared versions and lints |
| `.cargo/config.toml` | Static C runtime for the MSVC build, so our DLL loads on a PC without the VC++ runtime |
| `crates/oxivr-core/Cargo.toml`, `crates/oxivr-core/src/lib.rs` | Module list |
| `crates/oxivr-core/src/abi.rs` | LibOVR types, constants, result codes, function types, size and offset tests |
| `crates/oxivr-core/src/frame.rs` | Wait/Begin/End state machine, predicted time |
| `crates/oxivr-core/src/lifecycle.rs` | OpenXR session state as the DLL sees it, and the `IsVisible` rule |
| `crates/oxivr-core/src/stats.rs` | Statistics queue |
| `crates/oxivr-core/src/optics.rs` | Mirrored FOV, canted eyes, texture size |
| `crates/oxivr-core/src/tracking.rs` | Time clamp, status bits, hand rules |
| `crates/oxivr-core/src/textures.rs` | Description to D3D11 plan, ring index |
| `crates/oxivr-core/src/layers.rs` | Safe reading of game layers per SDK version, pose cleaning |
| `crates/oxivr-core/src/names.rs` | Which file name is swapped; splitting a raw command line |
| `crates/oxivr/Cargo.toml`, `crates/oxivr/src/lib.rs` | DLL crate, module list |
| `crates/oxivr/src/swap.rs` | `DllMain` and the hook |
| `crates/oxivr/src/log.rs` | Log file |
| `crates/oxivr/src/guard.rs` | Panic barrier, last error per thread |
| `crates/oxivr/src/xr.rs` | Loader, instance, function table, error mapping, time conversion |
| `crates/oxivr/src/session.rs` | Runtime and session, locks, probe, events, create and destroy |
| `crates/oxivr/src/input.rs` | Action set and hand spaces |
| `crates/oxivr/src/d3d11.rs` | Textures, copy, runtime swapchain |
| `crates/oxivr/src/frame_loop.rs` | Wait/Begin/End/Submit |
| `crates/oxivr/src/exports/mod.rs`, `system.rs`, `tracking.rs`, `textures.rs`, `frame.rs`, `stubs.rs` | The 129 C functions |
| `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/src/main.rs` | Launcher |
| `crates/fake-openxr/Cargo.toml`, `crates/fake-openxr/src/lib.rs`, `state.rs`, `world.rs`, `api.rs`, `d3d11.rs` | Fake runtime |
| `crates/oxivr-testgame/Cargo.toml`, `crates/oxivr-testgame/src/main.rs`, `libovr.rs`, `d3d11.rs`, `checks.rs`, `report.rs`, `scene.rs` | Test game |
| `crates/oxivr-testgame/tests/e2e.rs` | End-to-end tests |
| `ci/setup-windows.ps1` | Downloads the loader and validation layer, writes manifests and CI registry keys |
| `ci/check-exports.sh` | Compares the DLL's exports with `docs/eksporty-libovr.txt` |
| `.github/workflows/ci.yml` | Linux and Windows jobs |
| `README.md`, `docs/roznice-oxivr.md` | How to build and test; list of deviations (in Polish, like `docs/opis.md`) |
| `docs/zachowanie-libovr.md` (changed) | New section "D3D11 texture descriptions" with the facts of step 3 |

## 3. Steps

This is new work, so there is no bug to reproduce. Work test-first: write the listed tests, see them fail, then write the code.

Rules for all code:

- Everything that touches Windows is under `cfg(windows)`, so `cargo test --workspace` also works on Linux.
- No check of a game name, file name (other than `LibOVRRT64_1.dll`), runtime name or runtime version.
- Every wait has a real signal and an upper limit. The DLL and the launcher use one constant, `STALL_LIMIT` = 30 s, the original's limit. There is no second limit, also not for the probe.
- Units pass a warning-free clippy one after another. So in `oxivr`, everything that another unit will use is `pub` in a `pub mod`. A test on this host showed that Rust then gives no dead-code warning in a `cdylib`, but `pub(crate)` still gives one. The DLL's exported names do not change, because only `#[unsafe(no_mangle)]` functions are exported. Each unit adds only the OpenXR functions that it calls.
- No code or comment text from the Meta SDK. Our names are Rust style (`SessionStatus`, `is_visible`); a doc comment gives the LibOVR name.
- Read-only references, for checking only, nothing is copied: `/tmp/revive-review.AhzC/sdk/LibOVR/Include`, `/tmp/revive-review.AhzC/sdk/LibOVR/Shim/OVR_CAPI_Prototypes.h`, and for non-public signatures `LibOVRProxy/OVR_CAPI.cpp` of the old MIT program in `/home/ubuntu/.t3/worktrees/Revived/t3-a155720b-1035cee94c533454`.

### Step 1. Workspace (U1)

- Install the target: `rustup target add x86_64-pc-windows-gnu`.
- Edition 2024, `rust-version = "1.100"`, `resolver = "3"`, `publish = false`. Workspace lints: `unsafe_op_in_unsafe_fn = "deny"`, and clippy `missing_safety_doc = "allow"`, because the 129 C exports all have the same contract, which is written once in `exports/mod.rs`. Keep the default `panic = "unwind"` in every profile, because the panic barrier needs it.
- `.cargo/config.toml`: for `[target.x86_64-pc-windows-msvc]`, `rustflags = ["-C", "target-feature=+crt-static"]`. The `cc` crate reads the same setting, so MinHook is built to match. A `RUSTFLAGS` variable would replace this setting, so CI must not set one.
- `windows`, `minhook` and `openxr-sys` in `oxivr`, and `windows` in the other crates, go under `[target.'cfg(windows)'.dependencies]`. `fake-openxr` uses `openxr-sys` on every platform.
- `windows` features for the whole workspace: `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D_Fxc`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Media`, `Win32_Security`, `Win32_Security_Cryptography`, `Win32_Security_WinTrust`, `Win32_Storage_FileSystem`, `Win32_System_Diagnostics_Debug`, `Win32_System_Environment`, `Win32_System_LibraryLoader`, `Win32_System_Memory`, `Win32_System_Performance`, `Win32_System_Registry`, `Win32_System_SystemInformation`, `Win32_System_SystemServices`, `Win32_System_Threading`.
- `oxivr`: `crate-type = ["cdylib"]`. `fake-openxr`: `["cdylib", "rlib"]`.
- `serde_json` in `fake-openxr` and `oxivr-testgame`. `fake-openxr` is a dev-dependency of `oxivr-testgame`.
- Create every source file of section 2 as an empty module with its `mod` line, so later units never edit `lib.rs`, `exports/mod.rs` or a manifest. In `oxivr`, `oxivr-core` and `fake-openxr` every line is `pub mod`. Executables get `fn main() {}`.

### Step 2. LibOVR types and function types (U2), `abi.rs`

#### 2a. Structs

All structs are `#[repr(C)]`; booleans are `i8`; enums are `i32` type aliases with constants, because a game may pass any value. The sizes below were measured on this host by compiling a small program against the official 1.64 headers (the program is not in the repo). They go into tests with `size_of`, `align_of` and `offset_of!`.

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
| `PerfFrame` | 72/4 | 18 fields of 4 bytes, in this order: hmd_vsync, app_frame, app_dropped, motion_to_photon, queue_ahead, app_cpu, app_gpu, comp_frame, comp_dropped, comp_latency, comp_cpu, comp_gpu, comp_cpu_start_to_gpu_end, comp_gpu_end_to_vsync, asw_active, asw_toggles, asw_presented, asw_failed |
| `PerfStats` | 380/4 | frames 0, count 360, dropped 364 (i8), adaptive_scale 368, asw_available 372 (i8), visible_pid 376 |
| `SessionStatus` | 9/1 | visible, present, mounted, display_lost, should_quit, should_recenter, input_focus, overlay_present, depth_requested |
| `InputState` | 120/8 | needed only for its size in M1 |
| `DetectResult`, `HmdColorDesc`, `TouchHapticsDesc`, `Matrix4f`, `TimewarpProjectionDesc` | 8/8, 8/8, 24/8, 64/4, 12/4 | `DetectResult`: service_running 0 (i8), hmd_connected 1 (i8) |

#### 2b. Constants

- Results: 0, 1000-1002, and -1000, -1002, -1003, -1004, -1005, -1006, -1007, -1009, -1010, -1011, -1015, -3000, -3001, -3002, -3003, -3008, -3009, -3023, -6000, -6001, -6002, -7000.
- Init flags: Debug 1, RequestVersion 4, Invisible 0x10, MixedRendering 0x20, FocusAware 0x40.
- HMD type CV1 = 14. Tracking caps: 0x10, 0x20, 0x40. Status bits: 1, 2, 4, 8. Tracker flags: 0x20, 0x04.
- Controllers: LTouch 1, RTouch 2, Remote 4, XBox 0x10. Tracked devices: HMD 1, LTouch 2, RTouch 4.
- Layer types: 0, 1, 2, 3, 5, 7, 8, 10. Layer flags: HighQuality 1, BottomLeft 2, HeadLocked 4.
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

Tests: normal order; index 0; index backward, repeated and jumping (`1,2,3 | 4..13 | 4 | 15,16` and `4 | 4`); double begin; wrong end index; linear time for past and future indices; `i32` wrap; values of a local frame; `detach` between wait and begin (begin still works and gives a local frame); `detach` between begin and end; no `begin` after `Ready` keeps the frame waited.

**`lifecycle.rs` (U3).** `SessionTracker` is the only place that knows the OpenXR session state. Each `ovr_Create` gets a new one. Fields: `current: u64` (raw session handle, 0 = none), `state`, `running`, `reached_visible`, `frame_accepted`, `invisible`, `lost`. States are our own enum, so the file does not need `openxr-sys`. Methods:

- `replace_session(handle)`: state `Idle`, not running, `reached_visible = false`. `frame_accepted`, `invisible` and `lost` stay. Handle 0 means that no session exists.
- `on_event(handle, state)`: an event for another handle is ignored. `Ready` clears `reached_visible`. `Visible` and `Focused` set it. `LossPending` sets `lost`.
- `must_begin()`: state `Ready` and not running. `must_end()`: state `Stopping` and running.
- `begun()`: running; it changes nothing else.
- `ended()`: not running. State becomes `Idle` **only when it is still `Stopping`**, so a `Ready` that arrived earlier is never overwritten. The spec says a session runs until any call to `xrEndSession`, so a failed call also counts.
- `frame_accepted()`: called only after a successful `xrEndFrame` in the game session. A dropped frame and the probe's frame never call it.
- `set_lost()`: used by the 30 s limits and by a lost session or instance. Nothing clears it.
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

Tests: every row; the whole path of a normal start with no 0 in between; a stop and a restart (`1 -> 0 -> 1`); **`Ready` arrives before `ended()`: `must_begin()` is true afterwards**; `Ready` arrives directly after `replace_session`; a dropped frame keeps the start value; `Invisible`; an event of a replaced session is ignored.

**`stats.rs` (U3).** `PerfQueue` keeps finished frames.

- `push(sample)` adds one frame. `drain()` returns the newest frames first, at most 5, plus a `dropped` flag when more than 5 waited. A second `drain` returns count 0. The count is a `usize` from the queue and never comes from a game index.
- Cumulative counters are relative to a base taken from the first entry. `reset()` moves the base and keeps queued entries.
- `encode(minor) -> ([u8; 380], usize)` returns the bytes and the length: minor < 11: 292 bytes with 56-byte frames; 11-13: 376; >= 14: 380.
- Real fields: `hmd_vsync` and `comp_frame` (display time divided by period, minus base), `app_frame` (our own counter), `app_dropped` and `comp_dropped` (gaps in display time), `app_cpu` (wait return to end). Neutral fields: `comp_cpu_start_to_gpu_end` and `comp_gpu_end_to_vsync` = -1.0; the rest = 0. `adaptive_scale` = 1.0 always (bug 26). `visible_pid` = our pid while visible, else 0.

Tests: order, drain, cap, dropped flag, all three sizes, neutral values, counters after `reset`, counters with a backward game index.

**`optics.rs` (U4).** Tangents are positive numbers.

- `from_xr_angles(left, right, up, down)`.
- `mirrored([l, r])`: outer = max(l.left, r.right), inner = max(l.right, r.left), up and down = max of both; the left eye gets left = outer, right = inner; the right eye gets the mirror image.
- `parallel(fov, rotation)`: the smallest upright frustum without rotation that contains the four rotated corner rays. It is used for requested minor < 17 and for the old `ovr_GetRenderDesc`, which cannot carry eye rotation (its exact original math is unknown; note this in the deviations doc).
- `pixels_per_tan(recommended_size, raw_fov)` and `texture_size(ppt, fov, scale)` = ceil of the product (bug 151).

Tests: symmetric input unchanged; asymmetric input gives mirrored output that contains both; 5 degree canted eyes; texture size scales with `scale`.

**`tracking.rs` (U4).**

- `clamp_time(abs, now)`: past or 0 gives `now`; more than 0.25 s ahead gives `now + 0.25`.
- `status(bits)` maps the four OpenXR location bits to LibOVR bits (OpenXR valid -> 4 and 8, tracked -> 1 and 2).
- `HandMemory::update`: position not valid keeps the last valid position while orientation continues; neither valid gives identity pose, zero velocity, flags 0.
- `HeadMemory::update`: neither valid keeps the last pose with status 0 (the original is unknown).
- `invalid_session_state()`: all zero except head orientation w = 1.

**`textures.rs` (U5).** `plan(desc) -> Result<TexturePlan, i32>`. The rules marked O were read in Meta's runtime 210 while this plan was written (functions 1801b2970 and 1801ac910 of the file called IMPL in the behaviour doc).

- NULL description, unknown type or format (this includes 0, 26 and 27), size < 1, samples < 1, mips < 1 -> -1005.
- O: formats 1-3 -> -1005. More than 8 samples -> -1005. 2D array size outside 1..=2048 -> -1005.
- O: bind flags RenderTarget and DepthStencil together -> -1005. DepthStencil with a format that is not a depth format -> -3000.
- O: `AllowGenerateMips` without RenderTarget -> -1005. `AutoGenerateMips` with DepthStencil -> -1005. Without it, `AutoGenerateMips` is accepted, but M1 shows only mip 0 (deviation, M2).
- O: `DX_Typeless` with R11G11B10 -> -1005.
- Cube, `ProtectedContent` and compressed formats -> -1009 in M1.
- `TexturePlan` holds the view format, the texture format, D3D11 bind and misc flags, `is_depth` and length (3, or 1 for static).
- **Colour:** the texture has exactly the requested format, so a NULL view description works. With `DX_Typeless` it has the typeless format of the same group.
- **Depth (O):** with bind flag DepthStencil the texture is **always** typeless, with or without `DX_Typeless`: D16 -> `R16_TYPELESS` (53), D24S8 -> `R24G8_TYPELESS` (44), D32 -> `R32_TYPELESS` (39), D32S8 -> `R32G8X24_TYPELESS` (19). The bind flags are depth-stencil and shader-resource. The view format stays the D format. D3D11 refuses a D format together with shader-resource binding, so this is also the only way that works. A NULL depth view description fails here and in Meta's runtime; games give the format themselves, as Meta's own sample does.
- **Binds (O):** always shader-resource; render target, unordered access and depth-stencil only when asked for.
- The DXGI numbers are written here as `u32` constants, so this file has no Windows dependency.
- `Ring { len, current, committed, pending }`: `commit()` sets `committed = current`, `pending = true`, `current = (current + 1) % len`. A second commit of a static image returns -1015.
- `clip_viewport(rect, size)`: width or height 0 means the whole texture; other rectangles are cut to the texture; an empty result returns -1005.

Tests: each error line above; the typeless format, view format and binds of all four depth formats, with and without `DX_Typeless`; colour with and without `DX_Typeless`; ring order; static image; viewport cases.

**`layers.rs` (U5).** `unsafe fn read(ptrs, count, minor) -> Result<Vec<Option<EyeLayer>>, i32>`.

- At most 16 entries. A NULL entry, type 0 or a type outside 1..=13 gives `None`. Types 1 and 2 give an `EyeLayer`. Other types the original supports (3, 5, 7, 8, 10) return -1009 in M1. The remaining types return -1005.
- The body starts at 136, or at 8 for minor < 25. Read it with `read_unaligned`.
- Left texture NULL -> -1005. Right texture NULL -> use the left one (bug 21). `EyeFovDepth` without its left depth texture -> -1005. The depth itself is ignored in M1.
- Flag BottomLeft -> -1009 in M1. Flag HeadLocked is passed on.
- `clean_pose(pose) -> (Posef, bool)`: OpenXR refuses a rotation whose length is more than 1% away from 1, which would fail every later frame with the same data. So the rotation is normalised. A zero or non-finite rotation becomes identity and a non-finite position becomes zero; the bool is then true and the DLL logs it once. What the original does is unknown; it goes into the deviations document.
- Tests build real byte buffers for minor 24 and 64. `clean_pose`: unit, slightly long, all zero, NaN.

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

### Step 5. Fake OpenXR runtime (U7)

`fake_openxr.dll` exports only `xrNegotiateLoaderRuntimeInterface`. It returns `XR_ERROR_FUNCTION_UNSUPPORTED` for anything unknown.

**`state.rs`** (pure, tested on Linux): the strict OpenXR rules. Every broken rule returns the error code the spec demands and writes a `violation` line.

- Session states IDLE -> READY -> SYNCHRONIZED -> VISIBLE -> FOCUSED -> STOPPING -> IDLE -> EXITING, or LOSS_PENDING.
- **Events come as early as the spec allows.** IDLE and READY are in the queue before `xrCreateSession` returns.
- **The start needs frames.** After `xrBeginSession` the fake stays in READY until the first complete wait-begin-end cycle, then sends SYNCHRONIZED. The second cycle gives VISIBLE, the third FOCUSED. Without frames nothing moves.
- **The way back needs `xrEndSession`.** From STOPPING the fake goes to IDLE, and later READY, only after `xrEndSession`.
- `xrBeginFrame` without a wait -> `CALL_ORDER_INVALID`. A second begin -> `FRAME_DISCARDED`. `xrWaitFrame` waits until the previous frame has begun. Frame calls outside a running session -> `SESSION_NOT_RUNNING`. `xrBeginSession` resets the frame order.
- `xrEndFrame` with a rotation more than 1% away from length 1 -> `POSE_INVALID`.
- Acquire, wait and release order. Releasing an image whose wait did not return `XR_SUCCESS` -> `CALL_ORDER_INVALID`. After `XR_TIMEOUT_EXPIRED` the image stays acquired and the next wait is for the same image. A layer with a swapchain that never released an image, or a rectangle outside the image -> error.
- Only one session at a time -> `LIMIT_REACHED`. `xrLocateViews` before begin -> validation failure. Destroying a session destroys its children and removes its queued events. The spec forbids events of destroyed sessions, so the fake does not send them; the "old event" case is a unit test of `lifecycle.rs`.
- A call that uses a session while another thread destroys it -> `violation`.
- Session creation needs an earlier graphics requirements call and a device on the right adapter.

**`world.rs`** (pure, public for the e2e test): the known truth.

- `head(t)`, `hand(side, t)` and their velocities as simple sine functions of `t` = performance counter seconds. STAGE is the floor; LOCAL is STAGE raised by 1.6 m.
- Raw FOV tangents: left eye left 1.20, right 0.95, up 1.10, down 1.15; right eye left 0.97, right 1.22, up 1.08, down 1.16. Eyes turned 5 degrees outward, 64 mm apart. Recommended size 1440 x 1600. 90 Hz.
- `XrTime` = counter in ns + 1 000 000 000 000, so a missing time conversion is visible.

**`d3d11.rs`**: adapter LUID from `IDXGIFactory4::EnumWarpAdapter` (assumption A10 and its fallback). Swapchains have 3 typeless textures on the app's device. Formats: RGBA8 and BGRA8 (both sRGB and UNORM) and RGBA16F. At `xrEndFrame` it reads the centre pixel of every view.

**`api.rs`**: these functions.

- Instance and system: instance create, destroy, properties; `xrEnumerateInstanceExtensionProperties`; `xrPollEvent`; `xrResultToString`; `xrStructureTypeToString`; `xrGetSystem`; `xrGetSystemProperties`; view configuration and blend mode enumeration.
- Session and spaces: create, destroy, begin, end, request exit; `xrEnumerateReferenceSpaces` (VIEW, LOCAL, STAGE); reference and action spaces; `xrLocateSpace` with velocity; `xrLocateViews`.
- Swapchains and frames: `xrEnumerateSwapchainFormats` and the other swapchain functions; wait, begin and end frame.
- Actions: paths, action set and action create and destroy, suggested bindings, attach, sync, `xrGetActionStatePose`, `xrGetCurrentInteractionProfile`.
- Extensions: `xrGetD3D11GraphicsRequirementsKHR`, both counter time conversions, `xrGetDisplayRefreshRateFB`.

`xrWaitFrame` really waits for the next 90 Hz slot.

Environment variables (read by the fake directly): `OXIVR_FAKE_LOG` = JSON lines file (state changes, `xrEndSession`, image releases, `xrEndFrame` with layers and pixels, poses, violations); `OXIVR_FAKE_SCENARIO`, where "frame" means a frame with at least one layer:

| Scenario | What happens |
|---|---|
| `default` | Normal run |
| `no-headset` | `xrGetSystem` returns `FORM_FACTOR_UNAVAILABLE` |
| `interrupted` | After every 30 frames, three times: VISIBLE, SYNCHRONIZED, STOPPING. After the first and second `xrEndSession`, READY comes 200 ms later, like a menu that closes. After the third, IDLE and READY are in the queue before `xrEndSession` returns. |
| `hidden` | After 30 frames: VISIBLE, SYNCHRONIZED; after 200 ms VISIBLE and FOCUSED, also without frames |
| `lost` | Session lost after 30 frames |
| `hand-lost` | Left hand position invalid after 30 frames |
| `stuck-image` | After 30 frames, in the first game session only, every `xrWaitSwapchainImage` returns `XR_TIMEOUT_EXPIRED` after 100 ms instead of the real timeout, so the test is fast |

### Step 6. The DLL: system, session and tracking (U8)

**`guard.rs`**: every export runs inside `guard(default, || ...)`, which uses `catch_unwind`. A panic marks the process fatal; later calls return -7000 and the stored text. Errors are `OvrError { code, text }`. Building one stores it as the last error of the **current thread** (`thread_local!`). Success never clears it (bug 130). Before initialisation and after a failed `ovr_Initialize`, one process-wide error is returned (bug 139).

**`xr.rs`**

- Load `openxr_loader.dll` from our own folder by full path, then fetch the functions through `xrGetInstanceProcAddr` into one struct built by a macro. The macro takes a list of names. U8 lists the functions that steps 6 needs; U9 adds the swapchain functions to the same list.
- Required extensions: `XR_KHR_D3D11_enable`, `XR_KHR_win32_convert_performance_counter_time`. Optional: `XR_FB_display_refresh_rate`.
- Error mapping: session or instance lost -> -6000; `FORM_FACTOR_UNAVAILABLE` -> -1007; wrong graphics device -> -3009; everything else -> -1006 with the OpenXR result in the text. A missing loader or runtime at `ovr_Initialize` -> -3003.
- `now()` = counter / frequency; `to_xr_time(seconds)`, `from_xr_time(time)`.

#### Locks (`session.rs`)

One fixed order. A thread that holds a lock takes only locks further down the list.

| Order | Lock | Protects | Held during |
|---|---|---|---|
| 1 | `lifecycle` (global) | The `Runtime`: `ovr_Initialize`, `ovr_Shutdown`, `ovr_Create`, `ovr_Destroy`, `ovr_Detect`, the probe of `ovr_GetHmdDesc(NULL)` | The whole call |
| 2 | `wait_lock` | `xrWaitFrame` | `xrWaitFrame`, or the sleep of a frame without a session |
| 3 | `submit_lock` | `xrBeginFrame`, `xrEndFrame`, texture destruction | Those calls and the texture copy |
| 4 | `link` (`RwLock`) | Which `XrSession`, spaces and swapchains exist | Read: one short OpenXR call, or the copy and `xrEndFrame`. Write: replacing or destroying the session |
| 5 | `chains` | The map of texture chains and their rings | Field access only |
| 6 | `poll_lock` | `xrPollEvent`, and every session call together with its tracker update | The poll loop, or one session call |
| 7 | `frames` (with a condition variable) | `FrameLoop` | Field access only |
| 8 | `tracker`, statistics queue, session slot | `SessionTracker`, `PerfQueue`, the global `Arc<Session>` | Field access only |

Rules that follow, each one a review check:

- **`xrBeginSession`, `xrEndSession`, replacing and destroying a session need `wait_lock` and `submit_lock` together.** So a session can never end between another thread's check and its `xrBeginFrame`, `xrEndFrame` or `xrWaitFrame` (bug 143). Each of them calls `FrameLoop::detach()` before it releases the locks.
- **No event is read between a session call and its tracker update.** `xrCreateSession`, `xrBeginSession`, `xrEndSession` and `xrDestroySession` are called in exactly four functions, listed below. Each takes `poll_lock` itself, makes the OpenXR call, updates the tracker and only then releases `poll_lock`. The caller must not hold `poll_lock`, because Rust's `Mutex` cannot be locked twice by one thread.
- Nobody waits on the condition variable while holding any lock other than `frames`.
- The `link` guard is never held across `xrWaitFrame` or a condition-variable wait. `xrWaitFrame` uses a copied raw handle; `wait_lock` keeps that handle alive.
- A `link` writer already holds `wait_lock` and `submit_lock`, so it never queues behind a frame call and never makes tracking calls wait longer than the replacement itself.

| Function | Under `poll_lock` |
|---|---|
| `create_session(device)` | `xrCreateSession`, then `tracker.replace_session(handle)` |
| `begin_session()` | `xrBeginSession`, then `tracker.begun()` when it succeeded |
| `end_session()` | `xrEndSession`, then `tracker.ended()`. Before it: `FrameLoop::detach()`. A frame that was waited or begun becomes a local frame. No extra `xrEndFrame` is needed, because the spec resets the frame order at the next `xrBeginSession`. |
| `close_link()` | `xrDestroySession`, then `tracker.replace_session(0)` |

`xrDestroySession` is allowed in every state, but the spec calls the graceful way better. If SteamVR reacts badly, only `close_link()` changes: `xrRequestExitSession`, poll until `EXITING`, then destroy.

#### `Runtime`, `Session`, `Link`

- `Runtime` (one per `ovr_Initialize`): instance, requested minor, flags, optional cached `HmdInfo`. `ovr_Shutdown` destroys a live session first, then the instance, so a second full cycle works (Dance Central does this).
- `Session` is held as `Arc` in one global slot. The game's handle is its address. Every call compares the handle with the slot, clones the `Arc` and never follows the game's pointer. The session enters the slot only when it is complete (bugs 141, 166).
- `Link`: `XrSession`, device, view space, LOCAL space, floor space, hand spaces, kind `Probe` or `Game`. Floor space = STAGE if `xrEnumerateReferenceSpaces` lists it; otherwise LOCAL lowered by 1.675 m, the SDK's default eye height (bug 167).
- `probe()`: find the adapter by LUID, create the device, `create_session`, call `pump` until `tracker.must_begin()` (check every 2 ms, limit `STALL_LIMIT`, then -1006), `begin_session`, run one frame with zero layers, `xrLocateViews` at its display time in view space, read the refresh rate (extension, else 1 / period). It looks only at the tracker, never at the events it read itself, because another thread may have read them. It runs with `wait_lock` and `submit_lock` held; in `ovr_Create` nobody else can want them.
- `HmdInfo`: name "Oculus Rift CV1", type 14, manufacturer "Oculus VR", tracking caps 0x70, mirrored FOV, resolution = 2 x recommended width by recommended height, refresh rate.
- `ovr_Destroy`:
  1. Under `lifecycle`, take the session out of the slot. New calls now get -1002.
  2. Set the atomic `closing` flag; lock `frames` and notify. Threads blocked in Wait or Begin return -6000, as the original does on shutdown.
  3. Take `wait_lock`, `submit_lock` and `link` for writing. This waits at most for one running `xrWaitFrame`. Call `close_link()`. It takes `poll_lock`, so no other thread is still polling after it.
  4. `timeEndPeriod(1)` if it was started. Return. The OpenXR session is gone, so the next `ovr_Create` cannot hit a one-session limit.
  - Every path that gets a lock re-checks `closing` first. This includes `pump` after it got `poll_lock`.

#### Events

- `pump(try_only)`: take `poll_lock` (status calls use `try_lock` and skip the poll when another thread holds it), stop if `closing`, call `xrPollEvent` until empty, pass state events to `SessionTracker::on_event`. An event for a session that is not the current one is ignored there. `pump` itself changes no session.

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
| input_focus | state FOCUSED |
| overlay_present | state VISIBLE |

**Other exports in this step**

- `ovr_Initialize` with these checks, in this order: already initialised and params NULL -> 0; params NULL or no RequestVersion -> -3002; minor > 210 -> -3002; already initialised with the same minor -> 0; with a different minor -> -3008. A second successful call changes nothing, and one `ovr_Shutdown` ends it.
- `ovr_Shutdown`, `ovr_GetVersionString` ("1.210.0"), `ovr_GetLastErrorInfo`, `ovr_TraceMessage` (to our log), `ovr_IdentifyClient`, `ovr_ReportClientInfo`, `ovr_ReportCompilerInfo` (the last three return 0).
- `ovr_Detect`: service running = an `XrInstance` exists or can be created; headset connected = `xrGetSystem` succeeds. It answers at once and does not use the timeout in M1. Games normally use the copy built into them, which looks for the event `OculusHMDConnected`; that is M3.
- `ovr_Create` sets both outputs to zero first; a NULL session pointer returns -1005 instead of a crash. Not initialised -> **-1004**. A live session -> -1015 (A6). It returns after `probe()`.
- `ovr_GetHmdDesc`: with a valid handle, or with NULL while a session is live, it returns the live session's data and starts no second probe. With NULL and no session it runs a probe, destroys it and caches the result until `ovr_Shutdown`. "No headset" gives an all-zero struct and is **not** cached, so a headset connected later is found. A non-NULL wrong handle gives an all-zero struct and last error -1002.
- Trackers: count 3; description 1.7453293, 1.2217306, 0.4, 2.5; pose flags 0x24 and one fixed level pose sqrt(2) m from the origin.
- `ovr_GetTrackingCaps`, `ovr_ConfigureTracking`, `ovr_GetEnabledCaps`, `ovr_SetEnabledCaps`, tracking origin get and set, `ovr_ClearShouldRecenterFlag`.
- `ovr_GetTrackingState` and `ovr_GetTrackingStateWithSensorData` (sensor data untouched): clamp the time, `xrLocateSpace` with velocity for view and hands in the current origin space, then the pure rules. Accelerations are zero in M1.
- `ovr_GetDevicePoses`: NULL -> -1005; each device is handled alone (bug 63); an unknown device gives identity and result -1010.
- `ovr_GetConnectedControllerTypes`: a bit is set when `xrGetCurrentInteractionProfile` is not NULL for that hand. So it is 0 until the game session has focus and the first `xrSyncActions` has run. The original answers right after `ovr_Create`. This is a deviation that M3 closes.
- `ovr_GetFovTextureSize`, `ovr_GetRenderDesc`, `ovr_GetRenderDesc2`: call `xrLocateViews` live; if that fails, use the probe values.
- `ovr_GetTimeInSeconds`.

**`input.rs`**: one action set, one pose action with both hands as subactions on `input/aim/pose`. Bindings are suggested for `/interaction_profiles/oculus/touch_controller` and `/interaction_profiles/khr/simple_controller`. Attach it to each new session.

**`stubs.rs`**: the remaining names, so all 129 exist.

- *Not supported yet* (61 functions, all return an `i32` result): last error "<name> is not supported yet", one log line, result **-1009**. They are: the DX, GL and Vk mirror functions, GL and Vk swapchains, `ovr_EnableExtension`, `ovr_EnumerateInstanceExtensionProperties`, `ovr_GetInstanceProcAddr`, both Vulkan extension lists, `ovr_GetSessionPhysicalDeviceVk`, both spellings of the Vulkan queue function, all six audio device functions, all boundary functions, the external camera functions, both stencil functions, `ovr_GetInputState`, the three vibration functions, `ovr_RecenterTrackingOrigin`, `ovr_SpecifyTrackingOrigin`, `ovr_Lookup`, `ovr_QueryDistortion`, `ovr_SetClientColorDesc`, the hybrid window, keyboard and hand functions, `ovr_GetControllerPositionUncertainty`, `ovr_ReadWavFromBuffer`, `ovr_GenHapticsFromAudioData`. A macro makes them without parameters, which is safe because on x64 the caller cleans the stack. Functions with an output pointer do not write to it.
- *Properties* (10 functions): getters return the caller's default (`ovr_GetFloatArray` returns 0), setters return false.
- *Special* (12 functions):
  - `ovr_GetTouchHapticsDesc` (320, 1, 6, 1, 256, 20), `ovr_GetHmdColorDesc` (zero), `ovr_DestroyMirrorTexture` (nothing), `ovr_IsExtensionSupported` (writes false, returns 0).
  - The four matrix and pose helpers, the two eye pose helpers and the two release helpers use the types of step 2c, because Windows returns large structs through a hidden pointer. In M1 they return zero or identity and set the last error to -1009.

### Step 7. The DLL: D3D11 textures and frames (U9)

U9 adds to the list in `xr.rs`: `xrEnumerateSwapchainFormats`, `xrCreateSwapchain`, `xrDestroySwapchain`, `xrEnumerateSwapchainImages`, `xrAcquireSwapchainImage`, `xrWaitSwapchainImage`, `xrReleaseSwapchainImage`.

**`ovr_CreateTextureSwapChainDX`**

1. Check the arguments and set the output to NULL. A D3D12 queue returns -1009. Run `textures::plan` before anything else, so a bad description never replaces the session.
2. First chain: take `wait_lock`, `submit_lock`, then `link` for writing. `close_link()` for the probe, `create_session` on the game's device, `detach()`, call `timeBeginPeriod(1)`. Write the list from `xrEnumerateSwapchainFormats` to the log once. If session creation fails, run `probe()` again and return the error, so the game can try again (bug 162).
3. A chain on another device than the session's returns -1009 with a clear text (bug 87).
4. Turn on `ID3D11Multithread` protection, because `EndFrame` may run on another thread than the game's drawing.
5. Create the textures with the format and bind flags from the plan. A failed `CreateTexture2D` returns -3000, as the original does, with the HRESULT in the text.
6. For colour: create the runtime swapchain (same size and array size, 1 mip, 1 sample, usage `COLOR_ATTACHMENT | SAMPLED | TRANSFER_DST`). If the runtime does not list the exact format, return -1009 and name the format. Depth chains get no runtime swapchain in M1.

A chain handle is a key into the map, never a pointer that we follow. An unknown handle returns -1005. `ovr_DestroyTextureSwapChain` takes `submit_lock`, so it cannot destroy a chain that `EndFrame` is using.

Buffer access uses `QueryInterface` with the game's IID. Length, current index, description and destroy are simple. `ovr_CommitTextureSwapChain` only moves the ring and does not wait.

**Copy in `EndFrame`** for each used chain with a pending commit:

1. `xrAcquireSwapchainImage`, unless the chain already holds an image. The chain remembers it in `acquired: Option<u32>`, so a repeated `EndFrame` after an error waits for the same image and does not acquire a second one.
2. `xrWaitSwapchainImage` with the limit `STALL_LIMIT`. `XR_TIMEOUT_EXPIRED` is a *success* code in OpenXR, so check for it by name: do not copy, do not release, call `tracker.set_lost()` and return -1003, like every other 30 s limit (bug 22). Continue only on `XR_SUCCESS`; on `XR_SESSION_LOSS_PENDING` also continue, because the image is ready.
3. `CopySubresourceRegion` of mip 0 for each array slice, or `ResolveSubresource` with the view format for MSAA.
4. `xrReleaseSwapchainImage`, clear `acquired`, clear `pending`.

Without a new commit the last released image is shown again. Comment it in code: `shortcut: one GPU copy per texture and frame; use the runtime image directly if measurements show a problem`.

**`frame_loop.rs`**. The lock names are those of step 6.

`WaitToBeginFrame(i)`:

1. Display lost -> -6000. No chain yet -> -1004.
2. Loop: take `wait_lock`, then `frames`. `closing` or lost -> -6000. If `wait_blocked()` is false, keep `wait_lock` and go on. Otherwise release `wait_lock` and wait on the condition variable, then try again. After 30 s in total: display lost, -1003.
3. `pump()`. Under `submit_lock`: `must_end()` -> `end_session()`; `must_begin()` -> `begin_session()`. Release `submit_lock`.
4. Session running: `xrWaitFrame`, `xrSyncActions`; the frame has `in_session = true`.
   Not running: a local frame. Its wake time is the previous wake time plus one refresh period, or now if that is in the past or there is no previous frame. Sleep until then. `display` = wake time + one refresh period, `period` = the refresh period from the probe, `xr_display` = `to_xr_time(display)`, `in_session = false`. This keeps the game's rhythm while the headset is off and does not return an error.
5. `wait_done(i, frame_time)`, notify. A failed `xrWaitFrame` changes no frame state, returns the mapped error and sets display lost, as in the original.

`BeginFrame(i)`:

1. Loop: take `submit_lock`, then `frames`. `closing` or lost -> -6000. Ask `can_begin()`.
2. `AlreadyBegun` -> -1015 at once.
3. `NeedsWait` -> release `submit_lock`, wait on the condition variable, then try again (30 s in total, then display lost and -1003).
4. `Ready(t)` -> release `frames`, keep `submit_lock`. With `t.in_session`, call `xrBeginFrame`; `submit_lock` guarantees that the session still runs. On an error, return it; the frame stays waited and the game may call again.
5. `begin(i)`, notify, return 0. A frame detached by a stop starts as a local frame and also returns 0.

`EndFrame(i, scale, layers, count)`, all under `submit_lock`:

1. `closing` or lost -> -6000. `check_end`. Read the layers. Resolve handles; a chain that was never committed -> -6002. On any error here the frame stays begun, so the game may call again. The view scale data is accepted and not used in M1, because every eye layer brings its own poses.
2. `in_session` frame: copy, build one `XrCompositionLayerProjection` per eye layer (the game's poses through `clean_pose`, its FOV as angles, the clipped rectangle, the space of the current tracking origin or view space for HeadLocked, source-alpha blending from the second layer on), `xrEndFrame`. On success call `tracker.frame_accepted()`. If the copy fails, the frame stays begun. If `xrEndFrame` itself fails, turn the frame into a local one and return the error; a repeated call then ends it instead of failing forever. Local frame: drop the picture, keep the commit pending, do **not** call `frame_accepted()`.
3. `ended()`, push statistics. Return 0, also when not visible.

`SubmitFrame` and `SubmitFrame2` share one body, exactly as in section 2 of the behaviour doc: index 0 -> `next`; if nothing has begun: wait(index - 1), begin(cur); end(begun index); on error return without waiting; wait(index); `cur = next`; begin(cur). It holds no lock between these calls.

`ovr_GetPredictedDisplayTime`: bad session -> 0.0, else `FrameLoop::predicted`. `ovr_GetPerfStats`: bad session -> -1002, NULL -> -1005 for every minor (safer than the original for old minors), then copy exactly the encoded length. `ovr_ResetPerfStats`.

**`ci/check-exports.sh <dll>`** (U8): lists the exports with `x86_64-w64-mingw32-objdump -p` and compares them with `docs/eksporty-libovr.txt`. Missing names fail. The only allowed extra name is `DllMain`. The script passes only after U9.

### Step 8. Test game, first part (U10)

**`libovr.rs`** does what a game's built-in loader does, in our own code:

1. Folder from `LIBOVR_DLL_DIR` when not elevated, otherwise the 32-bit registry view of `HKLM\Software\Oculus VR, LLC\Oculus`, value `Base`, plus `Support\oculus-runtime\`.
2. With `--check-signature`: `WinVerifyTrust` on the file.
3. `LoadLibraryW` on the full path, then `GetProcAddress` for all names in `docs/eksporty-libovr.txt` (`include_str!`). A missing name -> report `-3023`. The calls use the function types of `oxivr-core::abi`.

It never links to `oxivr` and does not know that a swap exists. The report contains `GetModuleFileNameW` of the module it got.

**Modes**

- `--auto --suite <core|stale-index|visible-gated|no-headset|interrupted|lost|hand-lost|stuck-image> --minor <N> --report <file>`
- `--scene`
- `--probe-gpu`: create a D3D11 device on the adapter from `EnumWarpAdapter`, print the adapter name and LUID, check that `EnumAdapterByLuid` finds the same LUID. It needs no LibOVR. Exit code 0 when all works, 2 otherwise, with the failing step on stderr.

Exit code of the other modes: 0 no failure, 1 failures, 2 could not start. `needs_human` is not a failure.

**Report** (JSON): `library { path, version }`, `arguments`, `minor`, `adapter`, `tests [ { name, result: "pass" | "fail" | "needs_human", expected, actual } ]`, `samples` (poses with their times and the render poses the game submitted; the median of 50 Win32 `Sleep(1)` calls before the first texture, only for information).

**`core` checks** (`checks.rs`); each names its rule. Every check that only needs *some* colour chain uses RGBA8 sRGB.

- *Load*: four `LoadLibrary` variants return the same module; other DLL names are not swapped.
- *Errors*: NULL session gives -1002; NULL status with NULL session gives -1005; last error stays after a success; last error of another thread is separate; a non-supported function gives -1009 and its name in the text.
- *Init*: `ovr_Create` before `ovr_Initialize` -> -1004 and both outputs zero; NULL params before initialisation -> -3002; no RequestVersion -> -3002; minor 211 -> -3002; second init with the same minor -> 0; NULL params after initialisation -> 0; another minor -> -3008; two full init, create, destroy, shutdown cycles; shutdown with a live session, then a new cycle.
- *Headset*: name, type 14, mirrored FOV, non-zero resolution and refresh rate before any texture; `ovr_GetHmdDesc(NULL)` with a live session gives the same data; adapter LUID not zero; 3 trackers; `ovr_Detect` says service and headset.
- *Sizes*: status and statistics for minors 3, 10, 11, 13, 14, 16, 17, 20, 21, 64, with guard bytes behind the struct.
- *Status*: visible and present before the first frame, and no value 0 in between until the picture is shown. **A second thread calls `ovr_GetSessionStatus` in a loop from before the first texture chain until 10 frames later**; the picture must still start, and this is repeated for 20 create and destroy cycles. A second thread calls it while the main thread is blocked in `ovr_WaitToBeginFrame`; its calls finish during that block.
- *Textures*: RGBA8 sRGB must work. RGBA8, BGRA8 sRGB and RGBA16F: success is `pass`; -1009 with the format name in the error text is `needs_human` ("the runtime does not list this format; conversion comes in M2"); anything else is `fail`. D32F depth without `DX_Typeless`: the depth view is created with an explicit `D32_FLOAT` description, and a shader view with `R32_FLOAT` works too. Render target plus depth bind -> -1005. A NULL-description render target view works on a colour chain; `DX_Typeless` gives a typeless texture; MSAA 4x; ring index 0, 1, 2, 0; double commit without a frame does not block.
- *Layers*: uncommitted chain -> -6002; left texture NULL -> -1005; the frame can still be ended after that error; 0 layers -> 0; viewport 0 x 0 is accepted; one shared texture for both eyes; an all-zero render pose is accepted and the next frame works; type 4 -> -1005; type 3 -> -1009; old 8-byte header for minor 20.
- *Frames*: double begin -> -1015; end with a wrong index -> -1015; begin before wait on another thread blocks, then succeeds; 90 frames with `SubmitFrame2`; 90 frames with wait on one thread and begin and end on another; `ovr_Destroy` while another thread is blocked in `ovr_WaitToBeginFrame` ends that call with -6000 and the next `ovr_Create` works at once.
- *Statistics*: count 0..=5; second read gives 0; more than 5 unread frames give 5 plus the dropped flag; newest first; scale 1.0; NULL -> -1005.
- *Time*: index 0 = next frame; linear for past and future; far-future pose request is limited to 0.25 s.
- *Timer*: the median of 50 calls of the **Win32 function `Sleep(1)`** (`windows::Win32::System::Threading::Sleep`) is below 5 ms after the first texture. Never use `std::thread::sleep` here: Rust uses its own high-resolution timer on current Windows, so the check would pass even without `timeBeginPeriod(1)`.

**`stale-index`** (minor 37): the Dance Central order `1,2,3 | 4..13 | 4 | 15,16`, then `4 | 4`, with statistics after each end on the ending thread and the wait on another thread.

**`visible-gated`**: the loop of a typical LibOVR game. Ask `ovr_GetSessionStatus`; when `IsVisible` is 1, draw and call `ovr_SubmitFrame2`; when it is 0, sleep one refresh period and ask again. It makes no other frame call. It ends after 200 submitted frames, or fails after 60 s. The report lists every change of `IsVisible` with its time.

**`interrupted`**: always sends frames, also when not visible, with the wait on another thread than begin and end. A third thread calls `ovr_GetSessionStatus` without a pause between calls. This is the opposite kind of game and the one that can meet the begin/stop race and the early `READY`.

**`stuck-image`**: send frames until `ovr_SubmitFrame2` returns an error. It must be -1003, then `DisplayLost` = 1 and the next frame call gives -6000. Destroy, create again, 30 frames work.

**`scene`** (for a human): a floor grid, a cube on each hand, a different corner mark per eye, `needs_human` entries, until Ctrl+C or `ShouldQuit`. One small shader compiled with `D3DCompile`. It sends frames only while `IsVisible` is 1.

In automatic suites the left eye is cleared red and the right eye green, so swapped eyes are visible.

### Step 9. End-to-end tests and CI (U11)

`tests/e2e.rs` is `cfg(windows)` and every test is `#[ignore]`, because it needs the prepared folder. "Target folder" is the folder of the built files (the parent of `CARGO_BIN_EXE_oxivr-testgame`). For each run the test:

1. creates `<target>\e2e\Oculus\Support\oculus-runtime\LibOVRRT64_1.dll` as a copy of `C:\Windows\System32\vcruntime140.dll` (a signed file with no LibOVR functions);
2. sets `LIBOVR_DLL_DIR` and `XR_RUNTIME_JSON` (used only when not elevated), the fake's variables, and `XR_CORE_VALIDATION_FILE_NAME`;
3. runs the programs with a 120 s limit and reads the report, the fake log and the validation log.

The validation log is a **new file per run** in `<target>\e2e\validation\`, always an ASCII path, also for `unicode_path_and_quotes`, because the layer opens its file with a narrow-character path and appends to it.

| Test | Passes when |
|---|---|
| `without_launcher_fails` | The test game started alone reports -3023. This proves the swap does the work. |
| `swap_works` | Through the launcher the module path ends in `oxivr.dll`, the signature check on the decoy passed, and the decoy's bytes are unchanged |
| `unicode_path_and_quotes` | Everything copied into a folder named `żółć 测试 dir`; arguments with spaces, quotes and a trailing backslash arrive unchanged |
| `no_vc_runtime_needed` | The bytes of `oxivr.dll` and `oxivr-launch.exe` (MSVC build) contain no import name `VCRUNTIME140` or `MSVCP140` |
| `core_minor_N` for 3, 16, 20, 24, 37, 64 | All report tests are `pass`; **no `needs_human`** appears, because the fake lists all tested formats |
| `picture_and_poses` | The fake log shows red left and green right pixels; layer poses equal the submitted render poses; sampled head and hand poses equal `world.rs` at the same time (1 mm, 0.1 degree); FOV equals 1.22 / 0.97 / 1.10 / 1.16 mirrored |
| `stale_index` | The suite passes |
| `visible_gated_default` | 200 frames submitted; the fake log shows VISIBLE and a picture; `IsVisible` was never 0 |
| `visible_gated_interrupted` | 200 frames submitted; `IsVisible` went 1 -> 0 -> 1 at least for the two stops with a 200 ms pause (the third can be too short for the game to see); the fake log shows a picture after every READY and one `xrEndSession` per stop |
| `visible_gated_hidden` | `IsVisible` went 1 -> 0 -> 1 and the picture came back |
| `no_headset` | `ovr_Create` = -1007, `ovr_GetHmdDesc` = zero |
| `interrupted` | No error from any frame call during three stops, about 90 frames per second, one `xrEndSession` per stop, picture returns after every READY, also the one that comes at once |
| `lost` | -6000, `DisplayLost` = 1, a new session works after destroy and create |
| `hand_lost` | Left hand position holds, orientation moves, status bit 8 is clear |
| `stuck_image` | The suite passes; the fake log shows no release of the stuck image |

Every run also requires: no `violation` line and exit code 0. `without_launcher_fails` is the exception: it expects exit code 2 and creates no OpenXR instance. Every other run that starts the test game must also find that the validation log exists, contains `Core Validation Layer is initialized`, and contains no line with `[VALID_ERROR`. A missing log or start line is a failure, so a layer that was not loaded cannot give a green result.

`ci/setup-windows.ps1 -Target <dir> [-DownloadOnly]`:

- Download release `release-1.1.65` of `KhronosGroup/OpenXR-SDK-Source`, check SHA-256, unpack. `OpenXR.Loader.1.1.65.nupkg`: `05638c526f07ba3a5f1084bbc3308d654d5167f844ffa1e35515325cb72e0c34`, file `native/x64/release/bin/openxr_loader.dll`. `openxr_loader_windows-1.1.65.zip`: `859d7de35b7a968112db770b09ed8bddeed3cb16fd8ae070643a857676bea6fd`, folder `x64/bin/api_layers`. Copy the loader into the target folder.
- Write two manifests into the target folder. `fake_openxr.json`: `file_format_version` "1.0.0", `runtime` with `library_path` = full path of `fake_openxr.dll`. `core_validation.json`: `file_format_version` "1.0.0", `api_layer` with `name` "XR_APILAYER_LUNARG_core_validation", `library_path` = full path of the DLL, `api_version` "1.1", `implementation_version` "1", `description`, and `disable_environment` "OXIVR_DISABLE_CORE_VALIDATION". The loader refuses an implicit layer without the last field. The version fields must be strings.
- Without `-DownloadOnly`: refuse unless `GITHUB_ACTIONS` is `true` and refuse if the Oculus `Base` value already exists. Then write in HKLM: `Base` (32-bit view) = `<target>\e2e\Oculus\`; `SOFTWARE\Khronos\OpenXR\1`, value `ActiveRuntime` = path of `fake_openxr.json`; `SOFTWARE\Khronos\OpenXR\1\ApiLayers\Implicit`, a DWORD value 0 whose *name* is the path of `core_validation.json`. The layer is implicit, because the loader ignores the enable variable in elevated processes.

`.github/workflows/ci.yml`, on push and pull request, third-party actions pinned by commit hash, no `RUSTFLAGS` variable:

- `linux` (`ubuntu-latest`): `cargo fmt --check`, clippy with `-D warnings`, `cargo test --workspace`.
- `windows` (`windows-2025`): build; `oxivr-testgame --probe-gpu` as the first run on the runner, so a missing WARP device or assumption A10 fails early and clearly; clippy; the setup script; e2e; upload of reports and logs (always); upload of a zip with `oxivr.dll`, `openxr_loader.dll`, both programs.

### Step 10. Documents (U12)

- `README.md` (Polish): what OxiVR is, state, how to build, how to run the checks, how to do the human test.
- `docs/zachowanie-libovr.md`: a new section "D3D11 texture descriptions" in the style of that file, label [O], functions 1801b2970 and 1801ac910, in our own words: the rules marked O in step 3, and that a failed `CreateTexture2D` gives -3000. No other section changes.
- `docs/roznice-oxivr.md` (Polish): every deviation from Meta's runtime in M1. Say for each which milestone closes it, or "original unknown". The list:
  - neutral statistics fields; one statistics entry per finished frame; NULL statistics pointer for old SDKs
  - prediction done by the runtime; accelerations zero; tracker pose
  - mounted = present; `IsVisible` during session start; `ovr_GetSessionStatus` ending a stopped session
  - `ovr_GetConnectedControllerTypes` is 0 until the game session has focus (closed in M3)
  - canted eyes for old SDKs; cleaned render poses (original unknown); view scale data not used
  - `ovr_CommitTextureSwapChain` never returns -6001, because our ring never fills
  - `AutoGenerateMips` accepted, only mip 0 shown (M2); a colour format that the runtime does not list gives -1009 (M2)
  - `ovr_Detect` without its timeout; second `ovr_Create` (original unknown); the functions that return -1009
  - Not a deviation, but worth one line there: depth chains are typeless in both runtimes, so a NULL depth view description fails in both.

## 4. Verification

On this Linux host:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Proves the pure rules (frame order, `IsVisible`, early `READY`, texture formats, statistics), struct layouts and the fake runtime's state machine.

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

Proves that all Windows code compiles and links, and that every typed export has the signature written in `abi.rs`.

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

Proves that all 129 names are exported.

On the GitHub Windows runner:

```powershell
cargo build --workspace; ./ci/setup-windows.ps1 -Target target/debug; cargo test -p oxivr-testgame --test e2e -- --ignored --test-threads=1
```

**Unproven until the user allows a push**, because no Windows program can run on this host:

- the injection and the hook, including A4 and A5;
- `oxivr.dll` loading at all, the OpenXR loader and the fake runtime together;
- D3D11 on WARP on the runner including A10, textures (colour and depth), copies, pixels;
- frame pacing, the lock rules under real threads, session events read by another thread, start and stop of a visible-gated game, and the timer rule in real time;
- that the validation layer loads, and its verdict;
- the build with the MSVC linker and the static C runtime.

Until then M1 is "code complete", not "done".

**Unproven until a human runs it on SteamVR**: the change from probe session to game session, `READY` time at `ovr_Create`, FOV on the first probe frame, two instance cycles in one process, the swapchain formats that SteamVR lists for D3D11 (A13), real poses and hand offset, picture in the headset, whether a hidden session comes back without frames (A11), the real signed Meta file, the non-elevated path, antivirus reaction, the cost of the texture copy.

Human test, when someone has Windows 11, SteamVR as OpenXR runtime and any headset:

1. Unpack the CI zip and start SteamVR.
2. Run the two automatic suites and send back both reports and `%LOCALAPPDATA%\OxiVR\logs`. No test may say `fail`. `needs_human` for a texture format is allowed; it says that SteamVR does not list that format.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --check-signature --report core.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite visible-gated --minor 64 --check-signature --report visible.json
```

3. Run the scene. Check that the floor does not swim, the hands follow, each eye shows its own mark, and the picture comes back after opening the SteamVR menu and after taking the headset off for a minute:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --scene
```

Without the Meta app, set `LIBOVR_DLL_DIR` to any folder and drop `--check-signature`; the swap does not need the file.

M1 is done when CI is green. The human test is reported separately and does not block M2, but a failure of the probe-to-game session change is fixed before M2.

## 5. Risks

| Risk | Effect | What we do |
|---|---|---|
| SteamVR reacts badly to destroying one session and creating another | Black picture or an error at the first texture | It is the first human test. Step 1 of a fix: the graceful exit inside `close_link()`. Fallback: approach C, one session on our own device, which changes only `d3d11.rs` and the session start. |
| The headset lies unused and SteamVR does not send `READY` within 30 s (the spec allows a runtime to wait for the user) | `ovr_Create` waits, then fails | Clear log and error text. The human test measures the real time. |
| "Hidden": a runtime moves a session from SYNCHRONIZED back to VISIBLE only when it gets frames, but the game has stopped sending them | Picture does not return for games that wait for `IsVisible` | The scene in the human test covers it. If it happens: send empty frames from our own thread while the session is synchronised and the game is silent (approach C in 1.5). It is not built now, because nothing shows that it is needed. |
| SteamVR does not list a format that a game uses, probably plain RGBA8 | That game gets -1009 at its first texture | No real game is promised before M3, and M2 brings format conversion. The log and the human test show the real list, so M2 is planned with facts. |
| Fake runtime and library share the same misunderstanding | Green tests, broken game | Khronos validation layer in every run, with proof that it was loaded; strict state machine written from the spec; human test |
| Test game and library share the types and signatures of `abi.rs` | A wrong layout or signature stays hidden | Size and offset tests with numbers measured from the official headers; signatures are listed in this plan and U2's reviewer compares them with `OVR_CAPI_Prototypes.h`; first real game in M3 |
| Our loader code in the test game differs from Meta's shim | A real game behaves differently | The swap works at `LoadLibraryExW`, below all known shim versions. First real game in M3. |
| Antivirus blocks remote threads | Game does not start | The launcher reports the exact failing step. Code signing is decided in M7. |
| Loading order: our DLL loads in a remote thread before the main thread runs | A rare start-up problem in a game | RenderDoc uses the same order on games. `DllMain` does only the hook and the event. |
| A deadlock between frame calls, status and destroy | Frozen game | One lock order, `poll_lock` taken only inside `pump` and the four session functions, no condition wait with another lock held, `try_lock` in the status call, three-stop and destroy-while-blocked tests, 120 s limit per e2e run |
| WARP or the 5 ms timer check is unstable on the runner | Random red CI | `--probe-gpu` shows the adapter first. The timer check uses a median. No other test compares wall-clock time tightly. |
| The game's own D3D11 device was created single-threaded | Copy on another thread is unsafe | The same limit applies to every OpenXR runtime. Logged once. |

## 5a. Binding corrections from the last review

They override the text above wherever the two differ.

1. `ovr_WaitToBeginFrame` step 3 takes `submit_lock` on every call, even when no session change is due. `EndFrame` holds `submit_lock` during `xrWaitSwapchainImage`, the copy and `xrEndFrame`. A game that waits on one thread and ends frames on another therefore cannot start `xrWaitFrame` for frame k+1 until `EndFrame(k)` is finished. The OpenXR spec says `xrWaitFrame` must unblock independently of `xrEndFrame`, and in the behaviour doc the wait depends only on `BeginFrame` and a free slot. No deadlock follows, but pipelined games such as Dance Central lose their overlap.

   **Do this:** Step 7, WaitToBeginFrame 3: call `pump()`, then check the tracker. Take `submit_lock` only when `must_end()` or `must_begin()` is true, and check again under the lock. Otherwise go straight to `xrWaitFrame`.

2. `ovr_GetConnectedControllerTypes` uses `xrGetCurrentInteractionProfile` not being NULL as the sign that a controller is connected. The OpenXR spec says that this value does not provide any signal about presence or absence of a controller, and that the runtime may return an anticipated profile when no controllers are active. A game could see both Touch controllers as connected while they are switched off.

   **Do this:** Use `xrGetActionStatePose` on the pose action for each hand and set the bit from `isActive`. The spec defines it as true if and only if an input source is being tracked by that action. The fake runtime already implements this call. Drop `xrGetCurrentInteractionProfile` from the DLL and the fake if nothing else needs it.

3. For canted displays the plan can widen the FOV twice. Step 3 uses `parallel(fov, rotation)` both for requested minor < 17 (the FOV in `HmdDesc`) and for the old `ovr_GetRenderDesc`. A game with SDK < 1.17 normally passes `HmdDesc.default_eye_fov`, which is already the upright frustum, into `ovr_GetRenderDesc`. That call would apply the rotation again. The returned FOV is then wider than the one the game used for `ovr_GetFovTextureSize`, so the picture loses sharpness.

   **Do this:** Say which function does what. For example: `parallel` is applied to the raw FOV once, when `HmdDesc` is built for minor < 17. The old `ovr_GetRenderDesc` returns the FOV it was given for minor < 17 and applies `parallel` only for minor >= 17. Add a unit test or a `core` check on canted eyes: for minor 16, `ovr_GetRenderDesc(default_eye_fov).fov == default_eye_fov`.

4. `textures::plan` rejects `mips < 1` with -1005. This is not marked as observed, and I found no such check in the runtime 210 functions the plan cites (1801b2970, 1801ac910) or in their callers for D3D11 (18005d380, 180199f30). They pass `MipLevels` unchanged to `CreateTexture2D`. In D3D11 the value 0 means a full mip chain, so a game that uses this convention works on Meta's runtime but fails at its first texture here.

   **Do this:** Accept 0 and pass it on to `CreateTexture2D`. Reject only negative values. M1 copies mip 0 only, so nothing else changes. For MSAA chains keep 1 level. Add a unit test for mips = 0. For the remaining unobserved limits (samples < 1), say that they are our choice.

5. Section 1.1 does not mention `XR_MND_headless`. The same SteamVR 2.19 inventory that the plan cites lists it. With it, `xrCreateSession` needs no graphics device and the session reaches FOCUSED without frames, so it looks like a direct answer to the missing device in `ovr_Create`. A reader or a later milestone will ask why it was not used.

   **Do this:** Add one line to 1.1: headless was checked and rejected for M1. It is optional, so the D3D11 probe would still be needed as the way that always works (rule 4 of `docs/opis.md`). The spec also ignores the view configuration in a headless session, so FOV from `xrLocateViews` is not promised. Note it as an option to examine in M3, because it could make controllers known right after `ovr_Create`.

6. Small gaps for the implementers:
- The safety contract of the C exports 'is written once in `exports/mod.rs`', but U1 creates that file as an empty module and no later unit may edit it. Nobody writes the text that justifies `missing_safety_doc = "allow"`.
- `set_lost()` is said to cover a lost instance, but `pump` passes on only session state events. `XrEventDataInstanceLossPending` would be ignored.
- Two threads can both see 'first chain' in `ovr_CreateTextureSwapChainDX`. The plan does not say that the second one must check again after it gets the locks, so it could replace the new game session.

   **Do this:** - Let U1 write the contract as the module comment of `crates/oxivr/src/exports/mod.rs`.
- In `pump`, call `tracker.set_lost()` on `XrEventDataInstanceLossPending`.
- In step 7.2, after taking `wait_lock`, `submit_lock` and `link`, check again that the link kind is still `Probe`. If not, continue as for a second chain (step 7.3).

## 6. Units

| id | goal | files | dependsOn |
|---|---|---|---|
| U1 | Workspace with final manifests, lints, lockfile, static C runtime setting and empty `pub` modules that builds and tests on Linux and for `x86_64-pc-windows-gnu` (step 1) | `Cargo.toml`, `Cargo.lock`, `.gitignore`, `.cargo/config.toml`, `crates/oxivr-core/Cargo.toml`, `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/frame.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/stats.rs`, `crates/oxivr-core/src/optics.rs`, `crates/oxivr-core/src/tracking.rs`, `crates/oxivr-core/src/textures.rs`, `crates/oxivr-core/src/layers.rs`, `crates/oxivr-core/src/names.rs`, `crates/oxivr/Cargo.toml`, `crates/oxivr/src/lib.rs`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/log.rs`, `crates/oxivr/src/guard.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/input.rs`, `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/frame.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/src/main.rs`, `crates/fake-openxr/Cargo.toml`, `crates/fake-openxr/src/lib.rs`, `crates/fake-openxr/src/state.rs`, `crates/fake-openxr/src/world.rs`, `crates/fake-openxr/src/api.rs`, `crates/fake-openxr/src/d3d11.rs`, `crates/oxivr-testgame/Cargo.toml`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/scene.rs` | none |
| U2 | LibOVR types, constants, one function type per typed export (68 in total), layout tests (step 2) | `crates/oxivr-core/src/abi.rs` | U1 |
| U3 | Frame state machine, session state with the `IsVisible` rule and the early-`READY` test, statistics queue, all with tests (step 3) | `crates/oxivr-core/src/frame.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/stats.rs` | U2 |
| U4 | FOV and tracking rules with tests (step 3) | `crates/oxivr-core/src/optics.rs`, `crates/oxivr-core/src/tracking.rs` | U2 |
| U5 | Texture plan with the depth rule, ring, viewport, layer reading and pose cleaning with tests (step 3) | `crates/oxivr-core/src/textures.rs`, `crates/oxivr-core/src/layers.rs` | U2 |
| U6 | Library swap: name rule with tests, log, hook with `DllMain`, launcher (steps 3 and 4) | `crates/oxivr-core/src/names.rs`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/log.rs`, `crates/oxivr-launch/src/main.rs` | U1 |
| U7 | Fake OpenXR runtime with seven scenarios and tests of its state machine (step 5) | `crates/fake-openxr/src/lib.rs`, `crates/fake-openxr/src/state.rs`, `crates/fake-openxr/src/world.rs`, `crates/fake-openxr/src/api.rs`, `crates/fake-openxr/src/d3d11.rs` | U1 |
| U8 | DLL part 1: panic barrier, OpenXR instance, locks, the four session functions, probe session, create and destroy, events, status, tracking, stubs, export check script (step 6) | `crates/oxivr/src/guard.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/input.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/stubs.rs`, `ci/check-exports.sh` | U2, U3, U4, U6 |
| U9 | DLL part 2: swapchain functions in the table, D3D11 textures, session on the game's device, frame loop, statistics; all 129 exports present, `ci/check-exports.sh` passes (step 7) | `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/frame.rs` | U5, U8 |
| U10 | Test game, first part: all eight suites, the `--probe-gpu` mode, report and scene (step 8) | `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/scene.rs` | U2 |
| U11 | End-to-end tests, Windows setup script, CI workflow (step 9) | `crates/oxivr-testgame/tests/e2e.rs`, `ci/setup-windows.ps1`, `.github/workflows/ci.yml` | U6, U7, U9, U10 |
| U12 | README, deviations document, and the new texture section in the behaviour doc (step 10) | `README.md`, `docs/roznice-oxivr.md`, `docs/zachowanie-libovr.md` | U9, U11 |

After U1, units U2, U6 and U7 run at once. After U2, units U3, U4, U5 and U10 run at once. A unit that finds a missing dependency or `windows` feature reports it to the orchestrator instead of editing a manifest while other units run.
