# What OxiVR needs from XRMimic

Copied from section 1.5 of plans/milestone-1.md. XRMimic: https://github.com/rdeioris/XRMimic, checked at commit ffcbb569c7990d449bf7c3b7a937a12c0b02f596.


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

