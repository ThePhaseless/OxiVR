# What OxiVR needs from XRMimic

OxiVR's CI uses [XRMimic](https://github.com/rdeioris/XRMimic), an OpenXR simulator, as its runtime. The pinned version comes from [a fork](https://github.com/ThePhaseless/XRMimic) with fixes that the original does not have yet. XRMimic is only a test tool and is never part of a package for players. This repository holds no XRMimic code and no patch: gaps are fixed in XRMimic itself, and `ci/xrmimic.json` names the version that CI builds.

The pinned commit `133fcf8` of the fork meets all of them.

## Requirements

| # | Exact behaviour | Switch | Used by | State at `133fcf8` |
|---|---|---|---|---|
| R1 | Runs on a hosted Windows runner without a GPU: the DLL loads, and a D3D11 session, its swapchains, `xrEndFrame` and `GET /v1/capture/eyes` work without a window and without a graphics device of its own | `XRMIMIC_WINDOW=off` | all `xr::` and `runtime::` tests | works |
| R2 | No headset: `xrGetSystem` returns `XR_ERROR_FORM_FACTOR_UNAVAILABLE` | device file `headset=0` | `no_headset`, `runtime::headset` | works |
| R3 | Hides or stops a session and gives it back, without an exit request. `SYNCHRONIZED`: the running session goes there through every state between, and stays there. `IDLE`: it goes on to `STOPPING`; after `xrEndSession` it stays `IDLE`. `FOCUSED`: a hidden session goes back through `VISIBLE`; an ended one gets `READY`. `RESTART`: goes to `STOPPING` at once, and `READY` comes in the same `xrEndSession` call as `IDLE`. | `POST /v1/session {"limit": "..."}` | `visible_gated_hidden`, `visible_gated_interrupted`, `always_sending_interrupted` | works |
| R4 | `XrSpaceVelocity` in the chain of `xrLocateSpace` gets both valid flags for a located space. Linear and angular velocity are the change of the pose since the frame before, divided by the frame period, along the axes of the base space. | always | `poses_and_picture` | works |
| R5 | Each eye has its own FOV and its own turn about the vertical axis. `xrLocateViews` and `session.user.eyes` of `/v1/state` use them. Without these keys the right eye stays the mirror image of the left. | device file `right_fov_left`, `right_fov_right`, `right_fov_up`, `right_fov_down`, `left_eye_yaw`, `right_eye_yaw` (degrees, positive turns left) | `uneven_eyes` | works |
| R6 | `xrBeginSession` resets the frame order. A frame that was begun but not ended when the session stopped is forgotten, so the first `xrBeginFrame` after the restart returns `XR_SUCCESS`. | always | `visible_gated_interrupted`, `always_sending_interrupted` | works |

Milestones 2 to 6 and the new window add no requirement. A game in Direct3D 12, OpenGL or Vulkan reaches XRMimic as a D3D11 session too, because OxiVR shows its pictures through its own D3D11 device.

A missing requirement makes its test **fail**. No test is skipped, and no rule is relaxed, because of XRMimic.

## What must stay as it is

OxiVR also relies on these things, which exist at `133fcf8`:

- Environment variables, also in an elevated process: `XRMIMIC_WINDOW`, `XRMIMIC_CONTROL` (`127.0.0.1:0` picks a free port), `XRMIMIC_CONTROL_FILE`, `XRMIMIC_DEVICE_FILE`, `XRMIMIC_LOG`, `XRMIMIC_TRACE_FILE`.
- The tests `runtime::` start games and questions about the headset from OxiVR's window, as an ordinary user. They rely on this:
  - The variables above also count in a process without administrator rights, and `XR_RUNTIME_JSON` makes the simulator the runtime there.
  - Each new process reads the device file again, so `headset=1` and `headset=0` count from the next question on.
  - `xrCreateInstance` and `xrGetSystem` work without a session and without a graphics device.
  - Each process adds its calls to the file of `XRMIMIC_TRACE_FILE`, and no process empties it. `runtime::headset` counts the `xrGetSystem` calls in it. Until a program loads the simulator there is no file.
  - `xrmimic_runtime.dll` works under another name and in another folder. Two tests copy it as `LibOVRRT64_1.dll`, one of them into the folder where games look for Meta's file.
- `POST /v1/session {"limit": "LOSS_PENDING"}` moves the session there at once, also while no frame call runs. Its calls go on succeeding, and the next session starts without a limit. The four `display_lost` tests use it.
- `POST /v1/device {"settings": "key=value"}`, with one key per line. We use `ipd_mm` and `fov_left`, which act in the running session, `default_refresh` and `eye_width`, which act in the next one, and `headset`. `headset=0` makes `xrGetSystem` return `XR_ERROR_FORM_FACTOR_UNAVAILABLE` while a running session goes on.
- `XR_EXT_user_presence` is an allowed name in `extensions=`. `POST /v1/presence {"present": false}` stores the value. The event and the step from `FOCUSED` to `VISIBLE` come in the next `xrPollEvent` of the app, and `xrBeginSession` queues one event with the value of that moment. A session that is already `LOSS_PENDING` gets none.
- The next session takes the presence over from the last one, so a headset that was off stays off. A command that comes while no session exists can get lost.
- A session leaves `READY` only with its first successful `xrEndFrame`. Until then it reports no change of the presence. `mounted_gated` depends on it.
- Device file keys: `name`, `eye_width`, `eye_height`, `fov_left`, `fov_right`, `fov_up`, `fov_down`, `ipd_mm`, `eye_height_m`, `refresh_rates`, `default_refresh`, `extensions`. An empty `extensions=` switches off every optional extension.
- `XR_KHR_visibility_mask` is an allowed name in `extensions=`. Its mask cuts the lower nasal corner of each eye. The tests `picture` and `picture_minor_24` use it.
- Control API, with HTTP/1.0 requests: `GET /v1/state`, `POST /v1/script`, `POST /v1/session`, `POST /v1/close` and `GET /v1/capture/eyes?format=bmp`. From `/v1/state` we read `state`, `running`, `frames_shown`, `user` and `haptics` of `session`.
- `session.user` has `head`, `eyes[2]` and `controllers[2].aim`, all in STAGE.
- `session.haptics[hand]` has the current `amplitude` and the `history` of the last 512 entries. Each entry has `seq`, `time_ns` and either `amplitude`, `frequency` and `duration_ns`, or `stop`.
- The device file key `play_area_m`: `3x2.5` is width and depth, `0` is no play area. The default is `2.5x2.5`.
- `controller("left", #{...})` and `controller("right", #{...})` hold inputs until `release("left")` or `release("right")`. The names are `trigger`, `squeeze`, `thumbstick`, `thumbstick_click`, `button_lower`, `button_upper`, `menu`, `trigger_touch`, `thumbstick_touch`, `thumbrest_touch`, `button_lower_touch` and `button_upper_touch`. `hand_hidden` takes the poses away and leaves the buttons working; `disconnected` switches that controller off.
- `recenter()` moves only LOCAL, so the numbers of `session.user` do not change. `recenter(#{stage: true})` moves LOCAL and STAGE to the same spot under the head, so the head then has x = z = 0 and yaw 0. The app gets one event per moved space, all with the same time, and `poseInPreviousSpace` holds the change.
- Script commands: `head`, `put`, `hands`, `presence`, `walk`, `turn`, `frames`, `controller`, `release` and `recenter`. The frames are held while a script runs, and `frames(n)` returns after exactly n more frames.
- The line format of `XRMIMIC_TRACE_FILE`, including the names of its own notes, which start with `XRMimic `.

## Limits that stay

These are not requirements. The right column says how OxiVR deals with each one.

| Limit | Decision |
|---|---|
| Weak order rules | Our end-to-end tests read the trace file and check the order of frames and images by the rules of the OpenXR spec |
| No way to make a call fail (session lost, instance lost, `xrBeginFrame` fails once), and STAGE always exists | The stand-in `crates/oxivr-testloader` takes the place of `openxr_loader.dll` in the test's own copy of the programs. It makes calls fail with a lost session or a lost instance, announces the end of the instance, or leaves STAGE out. The tests `session_lost`, `runtime_gone`, `runtime_going`, `no_floor` and `graphics::<api>_runtime_gone` use it. A single failed `xrBeginFrame` stays a unit test of `frame.rs`. |
| `READY` comes at once; `SYNCHRONIZED` and later states only with the first `xrEndFrame` | Late `READY` is a unit test of `lifecycle.rs`. `mounted_gated` tests the start of a session that needs a frame first. The human test shows the real order. |
| `xrLocateSpace` ignores the requested time | Prediction itself is not tested. `clamp_time` has unit tests. |
| `xrLocateSpace` still locates the hands when the session is not focused | The spec allows this, so it is **not** a requirement for XRMimic. The DLL has its own rule: it locates a hand only with focus and an active pose action (`Controllers::located`). Without focus the controllers stay connected and their poses have status 0. `poses_and_picture` tests that rule. |
| `XrTime` is the performance counter in nanoseconds, so a forgotten conversion gives the right number | The trace check requires the conversion calls. All conversions are in two functions. The human run of suite `core` checks the clock on SteamVR. |
| Swapchain images have the exact format; real runtimes give typeless ones | The render-target views of our output name the format, so they work with both kinds by the D3D11 rules. Only the human run proves it. |
| `hands(true)` switches off both controllers | For a single one, `controls` uses `disconnected` and `hand_hidden` |
| It starts no process of its own, unlike a runtime that starts its server from inside the game | The mark that keeps OxiVR out of the runtime's own programs has a unit test in `swap.rs`. The human test proves the rest. |
| It gives a hand's position or loses the hand completely, never only the orientation | Held positions after a recentering are unit tests of `origin.rs` and `tracking.rs` |
| It does not check that the game's device is on the named adapter | `core` compares the adapter LUID from `ovr_Create` with the one in the trace |
| No `XR_FB_display_refresh_rate` | We do not use it. Each `xrWaitFrame` gives the period, and a changed rate shows in the next session, which `display_lost` tests. |
| No CI and no conformance results of its own | The validation layer runs in every `xr::` test, the trace check takes its rules from the spec, and the human test has the last word |

## Changing the pinned version

1. Fill in both fields of `ci/xrmimic.json`: `repository` is the URL that `git fetch` uses, `commit` is the full 40-character hash. No other file names a version. While a field is empty, `ci/build-xrmimic.ps1` stops with an error, so the Windows job is red on purpose.
2. Check that this version still builds with Rust 1.100.1 and `--locked`. `ci/build-xrmimic.ps1 -Out <dir>` does this and copies `xrmimic_runtime.dll` and both licence files to `<dir>`. It needs PowerShell 7, Rust, Git and the network, because the build downloads Microsoft's shader compiler and checks its SHA-256.
3. Run the `xr::` and `runtime::` tests. If one fails, compare the trace with the OpenXR spec first. If XRMimic is wrong, add a requirement here. If the spec allows what it does, the rule belongs in our DLL.
