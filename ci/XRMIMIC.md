# What OxiVR needs from XRMimic

OxiVR's CI uses [XRMimic](https://github.com/rdeioris/XRMimic), an OpenXR simulator, as its runtime. The pinned version comes from [a fork](https://github.com/ThePhaseless/XRMimic) with fixes that the original does not have yet. XRMimic is only a test tool and is never part of a package for players. This repository holds no XRMimic code and no patch: gaps are fixed in XRMimic itself, and `ci/xrmimic.json` names the version that CI builds.

The first CI run with commit `53f994d` of the fork passed 12 of 14 `xr::` tests. R2 and R5 are the two that fail.

## Requirements

| # | Exact behaviour | Switch | Used by | State at `53f994d` |
|---|---|---|---|---|
| R1 | Runs on a hosted Windows runner without a GPU: the DLL loads, and a D3D11 session, its swapchains, `xrEndFrame` and `GET /v1/capture/eyes` work without a window and without a graphics device of its own | `XRMIMIC_WINDOW=off` | all `xr::` tests | works |
| R2 | No headset: `xrGetSystem` returns `XR_ERROR_FORM_FACTOR_UNAVAILABLE` | device file `headset=0` | `no_headset` | **missing** |
| R3 | Hides or stops a session and gives it back, without an exit request. `SYNCHRONIZED`: the running session goes there through every state between, and stays there. `IDLE`: it goes on to `STOPPING`; after `xrEndSession` it stays `IDLE`. `FOCUSED`: a hidden session goes back through `VISIBLE`; an ended one gets `READY`. | `POST /v1/session {"limit": "..."}` | `visible_gated_hidden`, `visible_gated_interrupted`, `always_sending_interrupted` | works, but acts at the next `xrPollEvent` or `xrEndFrame`. So no test forces `READY` within the `xrEndSession` call. |
| R4 | `XrSpaceVelocity` in the chain of `xrLocateSpace` gets both valid flags for a located space. Linear and angular velocity are the change of the pose since the frame before, divided by the frame period, along the axes of the base space. | always | `poses_and_picture` | works |
| R5 | Each eye has its own FOV and its own turn about the vertical axis. `xrLocateViews` and `session.user.eyes` of `/v1/state` use them. Without these keys the right eye stays the mirror image of the left. | device file `right_fov_left`, `right_fov_right`, `right_fov_up`, `right_fov_down`, `left_eye_yaw`, `right_eye_yaw` (degrees, positive turns left) | `uneven_eyes` | **missing** |
| R6 | `xrBeginSession` resets the frame order. A frame that was begun but not ended when the session stopped is forgotten, so the first `xrBeginFrame` after the restart returns `XR_SUCCESS`. | always | `visible_gated_interrupted`, `always_sending_interrupted` | works |

Milestone 2 adds no requirement. R2 and R5 stay open from milestone 1.

A missing requirement makes its test **fail**. No test is skipped, and no rule is relaxed, because of XRMimic.

## What must stay as it is

OxiVR also relies on these things, which exist at `53f994d`:

- Environment variables, also in an elevated process: `XRMIMIC_WINDOW`, `XRMIMIC_CONTROL` (`127.0.0.1:0` picks a free port), `XRMIMIC_CONTROL_FILE`, `XRMIMIC_DEVICE_FILE`, `XRMIMIC_LOG`, `XRMIMIC_TRACE_FILE`.
- Device file keys: `name`, `eye_width`, `eye_height`, `fov_left`, `fov_right`, `fov_up`, `fov_down`, `ipd_mm`, `eye_height_m`, `refresh_rates`, `default_refresh`, `extensions`. An empty `extensions=` switches off every optional extension.
- `XR_KHR_visibility_mask` is an allowed name in `extensions=`. Its mask cuts the lower nasal corner of each eye. The tests `picture` and `picture_minor_24` use it.
- Control API, with HTTP/1.0 requests: `GET /v1/state`, `POST /v1/script`, `POST /v1/session`, `POST /v1/close` and `GET /v1/capture/eyes?format=bmp`. From `/v1/state` we read `state`, `running`, `frames_shown`, `user.head` and `user.eyes` of `session`.
- Script commands: `head`, `put`, `hands`, `presence`, `walk`, `turn` and `frames`. The frames are held while a script runs, and `frames(n)` returns after exactly n more frames.
- The line format of `XRMIMIC_TRACE_FILE`, including the names of its own notes, which start with `XRMimic `.

## Limits that stay

These are not requirements. The right column says how OxiVR deals with each one.

| Limit | Decision |
|---|---|
| Weak order rules | Our end-to-end tests read the trace file and check the order of frames and images by the rules of the OpenXR spec |
| No way to make a call fail (session lost, `xrBeginFrame` fails once) | No end-to-end test in milestone 1 (M1). `frame.rs` and `lifecycle.rs` have unit tests for the state after such failures. Milestone 5 tests it for real and will ask XRMimic for a way to do it. |
| `READY` comes at once, and `VISIBLE` right after `xrBeginSession` without a frame | Late `READY` and `SYNCHRONIZED` at the start are unit tests of `lifecycle.rs`. The human test shows the real order. |
| `xrLocateSpace` ignores the requested time | Prediction itself is not tested. `clamp_time` has unit tests. |
| `xrLocateSpace` still locates the hands when the session is not focused | The spec allows this, so it is **not** a requirement for XRMimic. The DLL has its own rule: it asks for focus and `isActive` first (`hand_active`). `poses_and_picture` tests that rule. |
| `XrTime` is the performance counter in nanoseconds, so a forgotten conversion gives the right number | The trace check requires the conversion calls. All conversions are in two functions. The human run of suite `core` checks the clock on SteamVR. |
| Swapchain images have the exact format; real runtimes give typeless ones | The render-target views of our output name the format, so they work with both kinds by the D3D11 rules. Only the human run proves it. |
| A single controller cannot be switched off, only both (`hands(true)`) | "One hand off" is a unit test of `tracking.rs` |
| It does not check that the game's device is on the named adapter | `core` compares the adapter LUID from `ovr_Create` with the one in the trace |
| No `XR_FB_display_refresh_rate` | M1 does not use it. The refresh rate comes from the frame period. |
| No CI and no conformance results of its own | The validation layer runs in every `xr::` test, the trace check takes its rules from the spec, and the human test has the last word |

## Changing the pinned version

1. Fill in both fields of `ci/xrmimic.json`: `repository` is the URL that `git fetch` uses, `commit` is the full 40-character hash. No other file names a version. While a field is empty, `ci/build-xrmimic.ps1` stops with an error, so the Windows job is red on purpose.
2. Check that this version still builds with Rust 1.100.1 and `--locked`. `ci/build-xrmimic.ps1 -Out <dir>` does this and copies `xrmimic_runtime.dll` and both licence files to `<dir>`. It needs PowerShell 7, Rust, Git and the network, because the build downloads Microsoft's shader compiler and checks its SHA-256.
3. Run the `xr::` tests. If one fails, compare the trace with the OpenXR spec first. If XRMimic is wrong, add a requirement here. If the spec allows what it does, the rule belongs in our DLL.
