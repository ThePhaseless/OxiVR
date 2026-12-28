# OxiVR: detailed plan for milestone 3, controls, sound and room

Binding source: `docs/project.md`. Reference: Meta's runtime 210. "The behaviour doc" is `docs/libovr-behaviour.md`, "the deviation list" is `docs/differences.md`. M1 and M2 are on `main` (`2dfb10e`); this plan starts there.

Marks: [O] read in Meta's machine code, [I] inferred, [U] unknown.

## 0. Facts this plan is built on

Unit U18 folds section 0.1 into the behaviour doc in our own words.

### 0.1 Meta's rules

**ovr_GetInputState** [O] 18016f120, 18016f5a0
- Order: bad session -1002 (output untouched); NULL output -1005; then the struct is zeroed and `TimeInSeconds` is written. Bytes written: minor < 7: 0x34; 7-10: 0x54; >= 11: 0x78.
- Type -1 (Active) is replaced by the last active type; none -> 1002.
- Then the focus rule. An app without ovrInit_Invisible and without focus gets **code 0**, everything zero, and ControllerType = the connected Touch bits when any Touch is connected, **whatever was asked for**; else the asked type is echoed.
- Then the type. 1, 2, 3: the connected ones of the asked hands, ControllerType says which; none -> 1002. 0x10: the pad, or 1002. 4: the Remote, or 1002. 0x20, 0x40: code 0, type echoed, no data. **Everything else, also 0, 7 and 0x13: -1005.** With 1002 and -1005 only the time is not zero.
- Buttons per hand. Left: X 0x100, Y 0x200, LThumb 0x400, Enter 0x100000 (menu). Right: A 1, B 2, RThumb 4. Triggers never set a button. Shoulders, Back, D-pad and Home are never set for Touch.
- Touches. Right: A 1, B 2, RThumb 4, RThumbRest 8, RIndexTrigger 0x10, RIndexPointing 0x20, RThumbUp 0x40. Left: the same shifted by 8 bits. Pointing: the trigger finger is not near. ThumbUp: no thumb sensor is near. A disconnected hand has neither.
- Triggers: Raw = p; the plain field is `clamp01((p - 0.025) / 0.925)`.
- Stick, v = raw, r = length(v), d = 0.05: r < d -> 0; else `r2 = min(r, 0.975) / 0.975`, `v / r2 * (r2 - d) / (1 - d)`, each axis cut to -1..1. No limit to the unit circle.
- Xbox pad: raw stick axis `(v + 32768) / 32767.5 - 1`; deadzone field 0 for |v| < 9000, else `(|v| - 9000) / 23767` with sign; trigger raw `v / 255`, deadzone field `(v - 30) / 225`, 0 below 30. A 1, B 2, X 0x100, Y 0x200, up / down / left / right 0x10000 / 0x20000 / 0x40000 / 0x80000, Start = Enter, View = Back 0x200000, shoulders 8 / 0x800, stick press 4 / 0x400.
- Active type: one value. A pad **button** makes the pad active. A Touch hand becomes active by a button, a trigger or stick above 0.5, or 0.3 s of touch. It goes idle after 1 s without touch, or when it is disconnected.

**ovr_GetConnectedControllerTypes** [O] 18016fad0: 1, 2, 4, 0x10. **No focus rule.** Right already after ovr_Create.

**Hand pose** [O] 1801ca370, 180308d80: LibOVR hand = OpenXR aim * {no rotation, (0, 0, **+0.055**) m}. -Z is the pointing direction, so the origin lies 5.5 cm behind the aim point.

**Vibration** [O] 18010a570, 18010a5d0, 180147860
- `ovr_SetControllerVibration`: session -1002; both hands in one call -1005; else it stores the value and returns 0, also for type 0 and for the Remote. The next EndFrame sends a pending value when at least 15 ms passed since the last send and (it differs from the last sent one or 1 s passed). **Sending clears the mark, so one call is one pulse of at most 2.5 s.** The public contract gives the 2.5 s limit for the function, without limiting it to Touch.
- Frequency <= 0 off, below 0.5 -> 160 Hz, else 320 Hz. Amplitude is cut to 0..1.
- Focus lost: stored values go to 0, the mark is cleared, and the last sent value is forgotten.
- Samples: session -1002; not exactly one hand -1005; NULL buffer or samples -1005; more than 256 -1005. Then **1002** without focus, without the controller, for a count <= 0, or without room. FIFO, starts at once, 320 samples per second, quiet when dry. The host queue holds 256; up to 236 more sit on the controller. RemainingQueueSpace = free host places; SamplesQueued = both together. A constant value empties the queue.
- `ovr_GetTouchHapticsDesc`: zeros for a bad session and for every type except 1 and 2.
- Pad motors: `s = clamp01(ln(4 f) / ln 4)`, left `sqrt((1 - s) a)`, right `sqrt(s a)`, times 65535. The sample functions refuse it with -1005.

**Clips** [O] 18003d740, 18003dbd0
- WAV: NULL or size below 45 -1005. Fixed 44-byte header (RIFF 0, WAVE 8, "fmt " 12, "data" 36), else -1015. Format 1 or 3, 1 or 2 channels, 8, 16 or 32 bits, else -1009. 8 bit `v/255*2-1`, 16 bit `v/32767`, 32 bit `v/2^31`, float as it is; the low end is cut at -1. Stereo: channel 1 is right, every other number is left.
- Haptics clip: NULL, mode other than 0, frequency or count below 1, NULL samples -1005. `ceil(count / (frequency / 320))` bytes; byte i = `min(255, round(|sample[floor(i * frequency / 320)]| * 255))`.

**Recentering** [O] 18016e310, 180153b40, 180154040
- `e = (0, 0.075, -0.0805)`, `origin = p - R*e + R_yaw*e`, rotation = yaw only. For a level head that is exactly the head.
- A looking direction within 20 degrees of vertical: Recenter -1011, Specify -1005, nothing changes. The Specify pose is read in the current origin. One call moves both origin types: EyeLevel x, y, z; FloorLevel x and z, its height stays.
- `CalibratedOrigin` = the service's origin seen from the app's origin: identity until the app recenters, then the inverse of the change.
- A recentering in the system menu moves the service origin and drops the app's own.
- Nobody was found who sets ShouldRecenter; it is 0.

**Boundary** [O] 180161610 ff.: one of the types 1 or 0x100, else -1005. No boundary: 1001, and Geometry writes count 0. Walls from the floor to 2.5 m. ClosestDistance is 3D and **negative outside**; triggering at <= 0.25 m; the normal points into the room; the closest point has the height of the tested point, limited to 0..2.5 m. TestBoundary: a hand counts only when it belongs to the active controller type; the head's position-valid flag decides for all devices; nothing usable -> 1002. Dimensions are not turned with the app's yaw. LookAndFeel does nothing. Request then GetVisible -> true; else true when a device is within 0.25 m.

**Properties, audio, small answers**: sections 6, 7 and 9 of the analysis. Their results are written out in steps 6 to 8.

### 0.2 Facts about runtimes, tools and the code
- The OpenXR spec says that `xrGetCurrentInteractionProfile` gives no signal about whether a controller is there. Only `isActive` after an `xrSyncActions` with focus does.
- A change of LOCAL or STAGE counts for every space made from it, old handles included, as soon as the asked time is at or after `changeTime` (spec 7.1.2, 7.1.3). So an old space handle seen from a new one shows only our own offsets, never the move that the runtime made. That move is known only from `poseInPreviousSpace` of the event, which describes the natural origin without our offsets.
- SteamVR 2.19 lists `XR_MND_headless`. It lists no audio device extension, no `XR_FB_touch_controller_proximity` and no PCM vibration.
- The OpenXR runtime runs inside the game process. When SteamVR is off, its server can be started from there, during `xrCreateInstance`, `xrGetSystem` or `xrCreateSession`. It is then a child of the game. Which call and which thread start it is not known, and XRMimic starts nothing, so only a person can prove this case.
- XRMimic at `133fcf8` has all that M3 needs, so **M3 adds no requirement**:
  - `controller("left", #{trigger, squeeze, thumbstick, thumbstick_click, button_lower, button_upper, menu, trigger_touch, thumbstick_touch, thumbrest_touch, button_lower_touch, button_upper_touch, hand_hidden, disconnected})`, `release`, and `device("play_area_m=3x2.5")` (0 = none; the default is 2.5x2.5).
  - `recenter()` moves only LOCAL. The user's numbers in `/v1/state` are in STAGE, so they do **not** change. `recenter(#{stage: true})` moves LOCAL and STAGE to the same spot under the head, and then the user's numbers change: the head has x = z = 0 and yaw 0. The app gets one event per moved space, all with the same time, with the change in `poseInPreviousSpace`.
  - `/v1/state`: `session.user.head`, `session.user.eyes[2]`, `session.user.controllers[2].aim`, all in STAGE.
  - `session.haptics[hand].history` with `seq`, `time_ns` and either `amplitude`, `frequency`, `duration_ns` or `stop`; the last 512 entries.
  - It switches one controller off, which `ci/XRMIMIC.md` still calls impossible.
- Checked by compiling against the locked crates for `x86_64-pc-windows-gnu`:
  - `windows` 0.101: `CoIncrementMTAUsage`, `MMDeviceEnumerator`, `GetDefaultAudioEndpoint`, `OpenPropertyStore`, `PKEY_AudioEndpoint_GUID`, `PKEY_Device_FriendlyName`, `IIDFromString`, `CoTaskMemAlloc` / `CoTaskMemFree`, `waveOutGetDevCapsW` / `waveInGetDevCapsW`, `XInputGetState` / `XInputSetState`, `CreateJobObjectW`, `AssignProcessToJobObject`, `SetInformationJobObject` with `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` and `JOB_OBJECT_LIMIT_BREAKAWAY_OK`, `QueryInformationJobObject` with `JobObjectBasicProcessIdList`, `OpenEventW`, `OpenProcess`, `windows::core::Owned<HANDLE>`, `IsWow64Process`, and hook signatures for `CreateProcessW`, `CreateProcessA`, `OpenEventW`. Present in the crate source: `waveOutOpen`, `waveOutWrite`.
  - `openxr-sys` 0.15: `GetActionStateBoolean / Float / Vector2f`, `ApplyHapticFeedback`, `StopHapticFeedback`, `GetReferenceSpaceBoundsRect`, `DestroySpace`, `EventDataReferenceSpaceChangePending` with `change_time`, `pose_valid`, `pose_in_previous_space`.
  - Eight new `windows` features: `Win32_Devices_FunctionDiscovery`, `Win32_Media_Audio`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_JobObjects`, `Win32_System_Variant`, `Win32_UI_Input_XboxController`, `Win32_UI_Shell_PropertiesSystem`. **They do not change `Cargo.lock`.** Only the new workspace crate does (U11, U12).
- Two rules of this plan were tried in scratch programs outside the repo:
  - The sample queue of step 3, with nine tests: short ticks, a lost attack, late frames, and the 128 / 64 / 64 clip at 72, 90 and 120 Hz, at half rate and with uneven frames. All passed.
  - The formula `old_in_new` of step 4, against five random chains of origins. The error was below 1e-14.
- `oxivr-testgame` is a binary crate. An unused method or `api!` entry fails clippy for Windows, so each lands in the unit that first uses it. The same holds for private code of the DLL. No `allow(dead_code)` is added.

## 1. Approach

### 1.1 Which controllers are there before OpenXR can tell

| | A. A headless session (`XR_MND_headless`) inside `ovr_Create` | B. Run frames in the probe until it has focus | C. Say "both Touch" until the first `xrSyncActions` with focus |
|---|---|---|---|
| Truth | Real, if focus comes | Real, if focus comes | An assumption, replaced by the truth as soon as OpenXR gives it |
| Needs a wait | Yes. Focus may never come (SteamVR menu open, headset off), so it needs a guessed limit and still an answer after it | The same | No |
| Cost | One more session per `ovr_Create`, a second state machine, an extension that XRMimic lacks, so the path is untested in CI | Longer start, an empty picture takes the focus | One start value |
| Wrong answer | after the limit | after the limit | A game believes in a controller that sleeps. It gets poses with status 0 and zero input, the same as when both controllers lie on the table |

**Chosen: C.** A and B need C anyway for the case without focus. The opposite default ("none") is what M1 has, and it can lock a game into pad mode. `docs/project.md` also says that OxiVR always presents a Rift with Touch controllers.

The rule: `connected = [true, true]` after `ovr_Create`. Every successful sync with focus sets each hand to "pose or index trigger action is active". Without focus the last known value stays, as in the original. Each change is one log line, so the headset run shows whether SteamVR reports "none" for a moment after the first focus.

### 1.2 Reading input

One snapshot per frame instead of OpenXR calls in every LibOVR call. `ovr_WaitToBeginFrame` syncs and reads all actions into it. A query syncs again only when the snapshot is older than one frame period, so a game that polls without sending frames still sees new input. Reading in every call was rejected: Dance Central asks six times per frame, which would be about 160 OpenXR calls.

The Xbox pad comes from XInput. OpenXR has a pad profile, but SteamVR is not known to serve it, XRMimic accepts and ignores it, and it needs focus.

### 1.3 Playing samples

| | A. Own thread, one pulse per 3.1 ms sample | B. One pulse per frame from a queue that runs by the clock |
|---|---|---|
| Accuracy | Nominally 3 ms, but nothing says that a runtime handles 320 pulses per second and hand | One frame, about 11 ms |
| Code | Thread, wake-up, end with the session, new lock rules | A pure function called at EndFrame |
| `SamplesQueued` | by the clock | by the clock, the same |

**Chosen: B.** The queue length, which games watch, is exact in both. The loudest sample of the coming frame wins, so patterns of alternating values stay strong. A pulse lasts two frames while more samples follow, so a late frame leaves no gap.

The clock starts at the submit, but a pulse can only start at the next EndFrame. The queue therefore remembers the loudest sample whose time passed before any pulse carried it, and the next pulse plays it. Without that, a tick of three samples sent at the start of a frame would be gone 10 ms later without a trace. The cost is one number and one counter. Starting the clock only at the first EndFrame was rejected: `SamplesQueued` would then stand still for a game that tops up its queue by it.

The resolution of one frame is a listed difference. A is the next step only if a person feels a fault.

### 1.4 Hand offset and origins: let OpenXR do the maths

The 5.5 cm go into `pose_in_action_space` of the hand spaces, and the app's origin into `pose_in_reference_space` of the two origin spaces. Poses, velocities at the moved point, boundary results and submitted layers then follow without further code. The alternative, applying both by hand after each `xrLocateSpace` and before each layer, touches every path and is easy to get wrong for velocities.

`aim` is the base, not `grip`: the direction is what games depend on, and for Touch both give the same pose.

Held poses (`Memory`: the last pose of a head or hand that is lost) are the one thing OpenXR does not carry over. They move in one place, the function that replaces the origin spaces, so the app's recentering and the menu's use the same code. Asking `xrLocateSpace` for the old origin from the new one was rejected: by 0.2 it misses the move that the runtime made.

### 1.5 Sound

Windows' default multimedia endpoints through `IMMDeviceEnumerator`. `XR_OCULUS_audio_device_guid` was rejected: the supported runtime does not offer it, so it would be a path no player uses. The GUID comes from the documented property `PKEY_AudioEndpoint_GUID`, not from cutting the endpoint id apart. SteamVR makes the headset the Windows default while it runs, if the player left that option on.

### 1.6 Child processes and `ovr_Detect`

**Getting into a child**

| | A. Launcher as debugger | B. Job object events, inject from the launcher | C. Our DLL hooks `CreateProcessW/A` and injects before the child runs |
|---|---|---|---|
| Child runs before the DLL is in | never | possible (race) | never |
| Side effects | the game sees a debugger | none | two more hooks |

**Chosen: C.** The injection code moves from the launcher into a small workspace crate `oxivr-inject` that the launcher and the DLL share. `oxivr-core` stays free of Windows code.

**Leaving the runtime's own processes alone.** The OpenXR runtime may start SteamVR from inside the game (0.2). OxiVR must not go into it.

| | A. Ask for names or paths | B. A thread-local mark around our OpenXR calls | C. A process-wide mark around the same calls |
|---|---|---|---|
| Rule 1 (no names) | broken | kept | kept |
| The runtime starts its server from a worker thread, as a shell start may do | works | missed: OxiVR goes into SteamVR | works |
| Wrong answer | a renamed or new program | the case above | a child that the game starts on another thread during one of these three calls runs without us |

**Chosen: C.** Its wrong answer costs nothing in practice: the calls run only inside `ovr_Initialize`, `ovr_Create`, the first texture and `ovr_Detect`, and a program that is in one of them already is the VR game, not a starter of it. Such a child gets one log line.

**When the launcher may end.** It must wait for the game that a small starter program starts, and it must not wait for SteamVR.

| | A. Job object, wait until it is empty; the hook adds `CREATE_BREAKAWAY_FROM_JOB` for the runtime | B. Job object, wait only for processes that OxiVR is in |
|---|---|---|
| A runtime process that starts by a way our hooks do not see | joins the job, the launcher hangs until SteamVR ends | has no OxiVR, so it does not count |
| An outer or nested job refuses the breakaway | needs a retry without the flag, then the hang again | does not matter |
| Code | completion port, a look every second because Windows does not promise every message, retry | list the job, wait for one process, look again |

**Chosen: B.** `oxivr.dll` already sets the event `Local\OxiVR-ready-<pid>` in every process it is in. It now keeps the handle until the process ends, so the event is the sign "OxiVR is here", and nothing polls.

**`ovr_Detect`** is compiled into games: it opens the event `OculusHMDConnected` and waits. Meta's service may own an unsignalled event of that name that we may not set, so the hook on `OpenEventW` returns **our own signalled event** for exactly this name. It is always signalled in a game started by OxiVR. Asking OpenXR inside the hook was rejected: games poll `ovr_Detect`, and each question would create an OpenXR instance and could start SteamVR. A missing headset still shows as -1007 from `ovr_Create`. Our exported `ovr_Detect` keeps asking OpenXR and now uses its timeout.

### 1.7 Pure rules and stubs

All formulas and state rules go into `oxivr-core` with unit tests. The stubs of each topic first move into a file of their own (U2), so later DLL units do not share a file.

## 2. Files

| File | Change and reason |
|---|---|
| `Cargo.toml` | eight `windows` features (U2); workspace dependency `oxivr-inject` (U11) |
| `Cargo.lock` | the new workspace crate and its users (U11, U12) |
| `crates/oxivr-core/src/abi.rs`, `lib.rs` | constants, structs, 26 function types; new modules |
| `crates/oxivr-core/src/compose.rs` | `transform` becomes `pub`; nothing else |
| `crates/oxivr-core/src/controls.rs`, `haptics.rs`, `origin.rs`, `boundary.rs`, `properties.rs`, `helpers.rs`, `wav.rs`, `audio.rs` (new) | pure rules with tests |
| `crates/oxivr-core/src/names.rs` | the names of both events; tests |
| `crates/oxivr-core/src/lifecycle.rs`, `tracking.rs` | `is_current`; `rebase` of held poses |
| `crates/oxivr-inject/Cargo.toml`, `src/lib.rs` (new) | injection into a suspended process |
| `crates/oxivr-launch/Cargo.toml`, `src/main.rs` | uses the new crate; waits for the game's processes |
| `crates/oxivr/Cargo.toml` | dependency on `oxivr-inject` |
| `crates/oxivr/src/swap.rs` | the ready event stays open; hook for `OpenEventW`; hooks for `CreateProcessW/A`; the mark for calls into the runtime |
| `crates/oxivr/src/exports/mod.rs`, `stubs.rs` | module list; stubs move out |
| `crates/oxivr/src/exports/input.rs`, `audio.rs`, `boundary.rs`, `properties.rs`, `helpers.rs` (new) | the exports of each topic |
| `crates/oxivr/src/exports/system.rs` | `ovr_Detect` with its timeout |
| `crates/oxivr/src/exports/tracking.rs` | connected types, hand rules, calibrated origin |
| `crates/oxivr/src/input.rs`, `pad.rs` (new), `lib.rs` | all actions, the snapshot, vibration, XInput |
| `crates/oxivr/src/session.rs`, `frame_loop.rs`, `xr.rs` | new fields and lock order, origins, events, OpenXR functions; the mark around the calls that may start the runtime |
| `crates/oxivr-testgame/src/libovr.rs`, `checks.rs`, `main.rs`, `report.rs`, `scene.rs` | new calls, groups, suites, options |
| `crates/oxivr-testgame/src/answers.rs`, `controls.rs`, `space.rs`, `play.rs` (new) | automatic checks and the room for a person |
| `crates/oxivr-testgame/tests/e2e/main.rs` | corrected and new end-to-end tests |
| `docs/plans/milestone-3.md` (new), `docs/libovr-behaviour.md`, `docs/differences.md`, `README.md`, `ci/XRMIMIC.md` | step 12 |

Unchanged: `.github/workflows/ci.yml` (its filters `swap::` and `xr::` reach every new test, and `cargo test --workspace` reaches the new crate), `ci/xrmimic.json`, `crates/oxivr-testgame/tests/e2e/control.rs` and `trace.rs`, `docs/libovr-exports.txt`, `docs/project.md`.

## 3. Steps

### Step 0. The wrong answers of today

Run in a scratch copy of `2dfb10e`: a unit test appended to `crates/oxivr/src/exports/stubs.rs` that calls the exports.

```rust
let pose = Posef { position: Vector3f { x: 1.0, y: 2.0, z: 3.0 }, ..Posef::IDENTITY };
let mut out = Posef::default();
let fov = FovPort { up: 1.0, down: 1.0, left: 1.0, right: 1.0 };
ovrPosef_FlipHandedness(&pose, &mut out);
ovrMatrix4f_Projection(fov, 0.1, 100.0, 0);
ovr_GetTouchHapticsDesc(null_mut(), 0x10);
ovr_GetHmdColorDesc(null_mut());
ovr_GetAudioDeviceOutGuid();
ovr_GetFloat(null_mut(), c"AdaptiveGpuPerformanceScale".as_ptr(), 7.0);
ovr_SetInt(null_mut(), c"PerfHudMode".as_ptr(), 1);
assert_eq!(out.position.x, -1.0);
```

`cargo test -p oxivr repro` printed (the notes on the right are mine):

```text
test exports::stubs::repro::helpers_and_answers ... FAILED
FlipHandedness Posef { orientation: ... w: 1.0 }, position: ... { x: 0.0, y: 0.0, z: 0.0 } }   should be x = -1
Projection Matrix4f { m: [[0.0, 0.0, 0.0, 0.0], ...] }                                          should be 1 at [0][0]
haptics TouchHapticsDesc { sample_rate_hz: 320, ... }                                           should be zeros
color HmdColorDesc { color_space: 0 }                                                           should be 2
audio -1009                                                                                     nothing written: a zero GUID crashes a real game
gpu scale 7                                                                                     should be 1
set hud 0                                                                                       should be 1
```

Two wrong statements run only on Windows, so they are proven by file and line:
- **Controllers without focus.** `crates/oxivr/src/input.rs`, `hand_active` returns false without focus, and `ovr_GetConnectedControllerTypes` uses it. `poses_and_picture` even demands 0 after `presence(false)` (`assert_hands` with status 0).
- **Hand pose.** `input.rs`, `attach` uses `pose_in_action_space: IDENTITY`, and `poses_and_picture` demands that the LibOVR hand equals the aim pose.

Each unit writes its tests first and sees them fail: the seven answers above become unit tests of `helpers.rs`, `haptics.rs` and `properties.rs` in core (U4, U6) and of the export files `exports/properties.rs`, `exports/helpers.rs` and `exports/stubs.rs` (U8). The two e2e rules are corrected in U17.

### Step 1. Types (U1)

`abi.rs`, constants: `ERROR_INSUFFICIENT_ARRAY_SIZE -1016`, `ERROR_NO_EXTERNAL_CAMERA_INFO -1017`, `ERROR_EXTERNAL_CAMERA_NAME_WRONG_SIZE -1024`, `ERROR_AUDIO_DEVICE_NOT_FOUND -2001`; `CONTROLLER_TOUCH 3`, `CONTROLLER_ACTIVE u32::MAX`; `BUTTON_*` and `TOUCH_*` with the values of 0.1; `BOUNDARY_OUTER 1`, `BOUNDARY_PLAY_AREA 0x100`; `COLOR_SPACE_RIFT_CV1 2`; `PROJECTION_LEFT_HANDED 1`, `PROJECTION_FAR_LESS_THAN_NEAR 2`, `PROJECTION_FAR_CLIP_AT_INFINITY 4`, `PROJECTION_CLIP_RANGE_OPENGL 8`. A constant that `abi.rs` already has stays as it is.

Structs with `layout!` tests (size / alignment):

| Type | Layout |
|---|---|
| `HapticsBuffer` | 16/8: samples 0, count 8, submit_mode 12 |
| `HapticsPlaybackState` | 8/4: remaining 0, queued 4 |
| `BoundaryTestResult` | 32/4: triggering (`Bool`) 0, distance 4, point 8, normal 20 |
| `AudioChannelData` | 16/8: samples 0, count 8, frequency 12 |
| `HapticsClip` | 16/8: samples 0, count 8 |

Function types, all `unsafe extern "C"`, result `OvrResult` (S = `Session`). They are **26**:
- 5: `FnGetInputState(S, controller: i32, *mut InputState)`, `FnSetControllerVibration(S, i32, frequency: f32, amplitude: f32)`, `FnSubmitControllerVibration(S, i32, *const HapticsBuffer)`, `FnGetControllerVibrationState(S, i32, *mut HapticsPlaybackState)`, `FnGetControllerPositionUncertainty(S, hand: i32, *mut f64)`
- 2: `FnRecenterTrackingOrigin(S)`, `FnSpecifyTrackingOrigin(S, Posef)`
- 8: `FnTestBoundary(S, devices: i32, boundary: i32, *mut BoundaryTestResult)`, `FnTestBoundaryPoint(S, *const Vector3f, i32, *mut BoundaryTestResult)`, `FnGetBoundaryGeometry(S, i32, *mut Vector3f, *mut i32)`, `FnGetBoundaryDimensions(S, i32, *mut Vector3f)`, `FnGetBoundaryVisible(S, *mut Bool)`, `FnRequestBoundaryVisible(S, Bool)`, `FnSetBoundaryLookAndFeel(S, *const [f32; 4])`, `FnResetBoundaryLookAndFeel(S)`
- 6: `FnGetAudioDeviceOutWaveId(*mut u32)`, `...OutGuid(*mut Guid)`, `...OutGuidStr(*mut u16)`, and the same three for `In`
- 2: `FnReadWavFromBuffer(*mut AudioChannelData, *const c_void, size: i32, channel: i32)`, `FnGenHapticsFromAudioData(*mut HapticsClip, *const AudioChannelData, mode: i32)`
- 3: `FnGetExternalCameras(S, *mut c_void, *mut u32)`, `FnSetExternalCameraProperties(S, *const c_char, *const c_void, *const c_void)`, `FnSetClientColorDesc(S, *const HmdColorDesc)`

The two release types keep `*mut c_void`. The count in `every_function_type_names_an_export` goes from 74 to **100**.

`FnRecenterTrackingOrigin` also exists as a local type in the test game's `libovr.rs`. A local item wins over the glob import, so U1 compiles without touching that file; U13 removes the local one.

`lib.rs` gets the modules `audio, boundary, controls, haptics, helpers, origin, properties, wav`, each a file with only its module comment. `compose::transform` becomes `pub`.

### Step 2. The DLL's layout (U2)

- `Cargo.toml`: the eight features of 0.2.
- `unsupported!` moves to the top of `exports/mod.rs`, before the `pub mod` lines, so the child modules see it. It then uses full paths, and `not_supported` moves with it.
- Moves without a change of behaviour: input and vibration stubs (with `ovr_GetTouchHapticsDesc` and `ovr_GetControllerPositionUncertainty`) to `input.rs`; the six audio functions to `audio.rs`; the eight boundary functions, Recenter and Specify to `boundary.rs`; properties to `properties.rs`; matrices, eye poses, flip, WAV and clip functions to `helpers.rs`.
- Proof: `ci/check-exports.sh` still finds 129.

### Step 3. Pure rules for controls and vibration (U3, U4)

**`controls.rs`**

```rust
pub struct Hand { pub connected: bool, pub located: bool,
    /// The inputs below were read with focus. Without it, "no finger is near" is not known.
    pub sensed: bool,
    pub lower: bool, pub upper: bool, pub stick_click: bool, pub menu: bool,
    pub lower_touch: bool, pub upper_touch: bool, pub stick_touch: bool,
    pub rest_touch: bool, pub trigger_touch: bool,
    pub index_trigger: f32, pub hand_trigger: f32, pub stick: Vector2f }
/// As XInput gives it.
pub struct Pad { pub buttons: u16, pub triggers: [u8; 2], pub sticks: [[i16; 2]; 2] }
pub struct Controls { pub hands: [Hand; 2], pub pad: Option<Pad>, active: Active }
impl Controls {
    pub fn new() -> Self;                         // both hands connected
    pub fn release_hands(&mut self);              // no focus: everything except `connected` goes to its default
    pub fn update_active(&mut self, now: f64);    // after each refresh
    pub fn active(&self) -> u32;
    pub fn connected(&self) -> u32;
    pub fn read(&self, asked: i32, real: bool, now: f64) -> (OvrResult, InputState);
}
pub fn state_size(minor: u32) -> usize;           // 0x34, 0x54, 0x78
```

- `read` follows the order of 0.1: Active, then `!real`, then the type.
- `touch |= press` for each input: a trigger above 0 counts as a touch of the trigger, a stick outside its dead zone as a touch of the stick. So a controller without touch sensors still gives sensible Pointing and ThumbUp bits.
- **Pointing and ThumbUp need `sensed`** besides `connected`, because they are made from missing touches. `release_hands` and `new` leave it false, and each successful read of the actions sets it with the other fields. So a game with ovrInit_Invisible, which gets `real = true` without focus, sees Touches 0 and no false gestures, also before the first focus.
- `NoDeadzone = Raw`. A number that is not finite counts as 0.
- `Active` keeps per hand "touched since", "last touched" and whether the hand is active, plus one current value: 0, a mask of hands, or the pad. The rules, in this order in each `update_active`:
  1. A pad button that is newly pressed makes the pad current.
  2. A hand that **newly becomes active**, or an active hand with a new strong input (a button newly pressed, or a trigger or stick that newly passes 0.5), makes the mask of all active hands current.
  3. A hand that goes idle changes the current value **only when the hands are current already**: the mask of the remaining active hands follows, or 0. It never takes over from the pad.
  4. When the pad is disconnected while it is current, the mask of the active hands follows, or 0.
- Tests:
  - stick: (0.04, 0) -> 0; (0.05, 0) -> 0.0013; (0.5, 0) -> 0.475; (0.3, -0.4) -> (0.285, -0.38); (0.975, 0) -> 0.975; (1, 0) -> 1; (0.8, 0.8) stays.
  - trigger: 0.02 and 0.025 -> 0; 0.5 -> 0.5135; 0.7 -> 0.7297; 0.95 and 1 -> 1.
  - pad stick 8999 -> 0; 20000 -> 0.4628, raw 0.6104; -32768 -> -1 in both.
  - every bit alone; one hand leaves the fields of the other at 0; types 0, 7, 0x13, 8 -> -1005 with only the time set; without `real` type 4 answers 0 with type 3; Active with nobody -> 1002 also without `real`; Active after 0.3 s of touch, after 1 s idle.
  - no data: after `new()` and after `release_hands()`, `read(3, real = true)` gives code 0, type 3 and Touches 0, not 0x6060; `read(0x10, real = true)` still gives the pad's buttons. A sensed hand with no touch has both gestures.
  - pad against hands: both hands are active and are put down at 0 s and at 0.2 s; a pad button at 0.5 s gives 0x10; the hands go idle at 1.0 s and 1.2 s, and the value stays 0x10 all the time; a new button on the right hand then gives 2. The same without the pad: 3, then the mask of the hand still active, then 0. A trigger that is held at 1.0 does not take the pad's place back.

**`haptics.rs`**

```rust
pub enum Pulse { Stop, Play { amplitude: f32, frequency: f32, seconds: f64 } }
/// The longest time that one `ovr_SetControllerVibration` works, in seconds.
pub const PULSE: f64 = 2.5;
pub struct Constant { .. }  // value, pending, last sent value, time of the last send
impl Constant { pub fn set(&mut self, frequency: f32, amplitude: f32);
                pub fn due(&mut self, now: f64) -> Option<(f32, f32)>; }

/// The queue runs by the clock from the submit on, but a pulse can start only at `ovr_EndFrame`.
#[derive(Default)]
struct Samples {
    left: VecDeque<u8>,
    /// When the first of `left` starts to play.
    start: f64,
    /// How many of `left` the last pulse already plays, at least as strong as they are.
    carried: usize,
    /// The loudest sample whose time passed before any pulse played it.
    missed: Option<u8>,
}

#[derive(Default)]
pub struct HandHaptics { pub constant: Constant, samples: Samples }
impl HandHaptics {
    pub fn submit(&mut self, samples: &[u8], now: f64) -> bool;          // false: no room, nothing kept
    pub fn state(&mut self, now: f64) -> HapticsPlaybackState;
    pub fn next(&mut self, now: f64, period: f64) -> Option<Pulse>;
}
/// OpenXR ends a pulse by itself. XInput motors run until they are changed, so the end is ours.
pub struct PadPulse { pub constant: Constant, end: Option<f64> }
impl PadPulse {
    pub fn due(&mut self, now: f64) -> Option<[u16; 2]>;   // motors to set; moves or clears `end`
    pub fn expired(&mut self, now: f64) -> bool;           // true once, when `end` has passed
    pub fn reset(&mut self) -> bool;                       // focus lost; true when the motors run
}
pub fn motors(frequency: f32, amplitude: f32) -> [u16; 2];               // left, right
pub fn desc(controller: i32) -> TouchHapticsDesc;
```

- `advance(now)`, called first by `submit`, `state` and `next`: n = `min(floor((now - start) * 320), len)` samples leave the front, and `start` moves by exactly n / 320. Of these, the ones behind the first `carried` were never played, so `missed = missed.max(their largest)`. `carried` falls by n, not below 0.
- An empty queue starts its clock at the submit. On the controller are `min(len, 236)`, the rest is in the host queue; room = `256 - host`. `missed` changes neither the state nor the room.
- `next`:
  1. A due constant sets `samples` to its default, which also clears `missed`, and gives 2.5 s, or `Stop` when frequency or amplitude is not above 0.
  2. Else n = `max(1, ceil(period * 320))`. The loudest value is the largest of `missed` (taken out) and the next n samples. Neither there -> `None`.
  3. `carried` = how many of the next 2n samples in a row are not louder than that value. A louder one in a late frame is so found again as `missed`; an equal or softer one is not, so a clip does not get longer.
  4. Value 0 -> `Stop`. Else amplitude = value / 255, frequency 320, seconds = `min(len, 2n) / 320`, but at least `n / 320` when `missed` was there.
- `missed` is an `Option`, so three samples of silence that nobody played still give one `Stop`.
- `PadPulse::due`: a due value whose motors are not both 0 sets `end = now + PULSE`; a due 0 clears `end`.
- Focus loss is `HandHaptics::default()` and `PadPulse::reset()`.
- Tests of the constant: one Set is one pulse and nothing after 1 s or 3 s; the same value every 11 ms goes out at 0, 1 and 2 s; a new value within 15 ms waits; frequencies 0, 0.25, 0.5; NaN; `motors(1, 0.5)` = [0, 46340], `motors(0.5, 0.5)` = [32768, 32768], `motors(0.25, 0.5)` = [46340, 0].
- Tests of the queue: 256 samples accepted, then 236 more, then 1 refused; `queued` falls by 320 per second, is 0 at 0.8 s and never plays again; eight clips of 32 samples in a row end; a constant empties the queue.
- Tests of samples between submit and frame, period 1/90 s:
  - 3 x 255 at 0 s, `next` at 10 ms: exactly one pulse, amplitude 1, 12.5 ms; `None` at 21 ms and later. The same with `state` at 9.5 ms in between, which says 0 queued.
  - 1 x 255 and 31 x 10 at 0 s, `next` at 8 ms: amplitude 1 for 25 ms first, then only 10 / 255; no pulse ends more than one sample after 0.1 s.
  - 4 x 10, 255, 3 x 10 with a late second frame at 22.5 ms: amplitude 10 / 255, then 1 for 12.5 ms, then `None`.
  - 32 x 200 with `next` at 0, 80 and 100.1 ms: no third pulse, because everything was carried.
  - 3 x 0: one `Stop`, then `None`.
  - A due constant and `HandHaptics::default()` both clear a missed sample.
  - The clip 128 x 255, 64 x 0, 64 x 128 with the first `next` 0 to 20 ms after the submit, at 72, 90 and 120 Hz, at half rate and with uneven steps up to four frames: only full pulses, then only stops, then only 0.502, and the end is at 0.8 s to within one frame.
- Tests of the pad: one Set at 0 s is not expired at 2.49 s, is expired once at 2.5 s and not again; the same value set every 11 ms for 4 s never expires, and expires 2.5 s after its last send; a new Set at 2 s moves the end to 4.5 s; a Set with 0 gives [0, 0] and no end; `reset` says true only while a pulse runs.

### Step 4. Pure rules for the room (U5)

**`origin.rs`**

```rust
pub fn inverse(pose: Posef) -> Posef;
/// `None` when the pose looks within 20 degrees of straight up or down.
pub fn level(pose: Posef) -> Option<Posef>;
/// The origin after a move by `by`, which is given in the origin itself.
pub fn moved(origin: Posef, by: Posef, keep_height: bool) -> Posef;
/// The old origin seen from the new one. `before` and `after` are the origin in its reference
/// space, and `change` is that reference space after a move, seen from where it was.
pub fn old_in_new(before: Posef, change: Posef, after: Posef) -> Posef;
// = transform(inverse(transform(change, after)), before)
```

Tests:
- `level`: a level head stays exactly where it is; a pitch of 30 degrees down moves the origin by (0, 0.0503, 0.0267), 30 degrees up by (0, -0.0302, -0.0483); roll disappears; 69 degrees is accepted and 71 refused, up and down; a yaw-only pose is unchanged.
- `moved` twice; `keep_height`; `transform(inverse(p), p)` is the identity.
- `old_in_new`: with `change` = identity and `before` = identity it is `inverse(after)`. With `change` = yaw 90 degrees at (1, 0, 0) and `after` = identity, the point (1, 1.5, -2) of an old origin at identity becomes (2, 1.5, 0), and so does (0.5, 1.5, -2) of an old origin at (0.5, 0, 0), because both are the same place.

**`boundary.rs`**

```rust
pub struct Boundary { pub place: Posef /* the room's centre on the floor, in the app's origin */, pub size: [f32; 2] }
impl Boundary {
    pub fn points(&self) -> [Vector3f; 4];       // clockwise from above: far left, far right, near right, near left
    pub fn dimensions(&self) -> Vector3f;        // width, 0, depth
    pub fn test(&self, point: Vector3f) -> BoundaryTestResult;
}
pub fn nearest(results: impl Iterator<Item = BoundaryTestResult>) -> Option<BoundaryTestResult>;
```

Tests for 3 x 2.5 m: (0, 1, 0) -> 1.25, point (0, 1, -1.25), normal (0, 0, 1); (2, 1, 0) -> -0.5, point (1.5, 1, 0), normal (-1, 0, 0), triggering; (0, 3, 0) -> 1.346, point height 2.5; 0.25 triggers and 0.26 does not; a corner from outside; a turned and moved room; the smallest distance wins, negative first.

### Step 5. Properties, helpers, WAV (U6)

**`properties.rs`.** One table of name, kind, writable and start value.

| Kind | Read and write (start) | Read only |
|---|---|---|
| Int | PerfHudMode 0, PerfHudModeAll 0, LayerHudMode 0, LayerHudCurrentLayer 0, DebugHudStereoMode 0 | TextureSwapChainDepth -, TrackingTrackerCountForHmd -, EyeReliefDial 0 |
| Bool | LayerHudShowAll 0, DebugHudStereoGuideInfoEnable 0, QueueAheadEnabled - | HSWVisible 0, CustomEyeRender 0, UseFovStencil -, PlayspaceIs360 -, ForceMipGenOnAllLayers - |
| Float | ClientFovTanAngleMultiplierX 0, ClientFovTanAngleMultiplierY 0, PixelsPerDisplayPixelOverride 0 | PlayerHeight 1.778, EyeHeight 1.675, IPD 0.064, LensSeparation (session), VsyncToNextVsync (session), PixelPersistence -, CpuStartToGpuEndSeconds 0, AdaptiveGpuPerformanceScale 1, PixelsPerDisplayPixel 0 |
| Floats | DebugHudStereoGuideSize2f (2), DebugHudStereoGuidePosition3f (3), DebugHudStereoGuideYawPitchRoll3f (3), DebugHudStereoGuideColor4f (4), DistortionClearColor (4), all zeros | NeckEyeDistance {0.0805, 0.075}, EyeToNoseDist {0.032, 0.032}, NeckModelVector3f {0, 0.075, -0.0805}, EyeLevelCenteredFromWorld and FloorLevelCenteredFromWorld {0, 0, 0, 1, 0, 0, 0}, MaxEyeToPlateDist -, ScreenSize -, DK2Latency - |
| Text | | Gender "Unknown" |

"-" means that the key exists and its number is unknown: the reader gives the game's default **without** an error. An unknown name, or a name of another kind, gives the default and an error. The prefix `server:` is cut off.

```rust
pub struct Facts { pub period: f64, pub lens_separation: f32 }
pub enum Answer<T> { Value(T), Default, Unknown }
```

`Properties` offers `get_*` per kind (with `Option<Facts>`) and `set_*` that return whether the key exists as writable of that kind. A setter for floats keeps at most the length of the property. Values survive a session, as in the service of the original. The two session keys give `Default` without a session.

**`helpers.rs`**: projection (all six cases), timewarp description, ortho sub-projection, flip, eye poses, each by the formulas of the public utility sources. With `h` = 1 for left-handed, else -1:
- M00 = 2/(L+R); M02 = h(L-R)/(L+R); M11 = 2/(U+D); M12 = h(D-U)/(U+D); M32 = h.
- M22, M23: D3D `-h f/(n-f)`, `f n/(n-f)`; reversed `h n/(n-f)`, `-f n/(n-f)`; reversed and infinite `0`, `n`; OpenGL `-h(n+f)/(n-f)`, `2fn/(n-f)`; reversed `h(n+f)/(n-f)`, `-2fn/(n-f)`; reversed and infinite `-h`, `2n`. The infinite flag counts only together with the reversed one.
- Timewarp: {P22, P23, P32}; with the OpenGL flag {(P22+P32)/2, P23/2, P32}.
- Ortho: M00 = P00 sx; M03 = -P02 - eye_x/distance * P00; M11 = -P11 sy; M13 = -P12; M33 = 1; the rest 0.
- Flip: orientation (-x, y, z, -w), position (-x, y, z).
- Eye poses: head orientation; head position + R * offset.

**`wav.rs`**: `read(&[u8], channel) -> Result<(Vec<f32>, i32), OvrResult>` and `haptics(&[f32], frequency) -> Vec<u8>`. A data size larger than the buffer is cut to the buffer; the original reads on.

Tests: points on the near and far plane for each projection case; every WAV format and channel; bad headers; 44 and 45 bytes; a cut file; 48000 Hz -> every 150th sample; 44100 Hz length; a clip of one sample.

### Step 6. The DLL: sound (U7), properties and helpers (U8)

**U7**
- `audio.rs` in core: `wave_id(friendly: &[u16], names: &[[u16; 32]]) -> u32`. The first name that is not empty and is contained in the friendly name wins; none -> `u32::MAX`. Tests include a friendly name longer than 31 letters and a non-ASCII one.
- `exports/audio.rs`: `device(flow) -> Result<Device { id, name, guid }>` with `eMultimedia`. COM: `CoIncrementMTAUsage` once per process, so no thread of the game changes its apartment. **Any** Windows error, a missing property or a zero GUID is "no device": -2001, with the Windows error in the log.
- The six exports: before `ovr_Initialize` -1004; NULL output -1005 (the original crashes). On -2001 the GUID is zero, the string empty and the wave id untouched. The string has at most 128 characters with its end. No wave match: `0xFFFFFFFF` and code 0.
- One log line per direction with the name and the GUID.

**U8**
- `properties.rs`: one static `Mutex<Properties>`. Facts come from `session::find(handle)`: `info.period`, and the distance of `eye_poses()`. A bad session is not an error by itself. Names are read with `guard::short_text`; NULL: a getter returns the default silently, a setter 0 with -1005. Errors only set the last error -1005. `ovr_GetString` returns a constant text or the game's pointer.
- `helpers.rs`: `ovr_GetEyePoses` asks `ovr_GetPredictedDisplayTime` and `ovr_GetTrackingState`; the sample time is now. NULL offsets or outputs: nothing. `FlipHandedness` ignores NULL and works in place. WAV and clip memory comes from `CoTaskMemAlloc` (failure -1000) and goes back with `CoTaskMemFree`, so a game that changed the count does no harm. Release zeroes the struct and ignores NULL and empty structs.
- `stubs.rs`:
  - `ovr_GetHmdColorDesc` = 2.
  - `ovr_SetClientColorDesc`: -1002; NULL or outside 0..=8 -1005; else 0 and no effect.
  - `ovr_GetExternalCameras`: NULL count -1005, -1002, count = 0, -1017. `ovr_SetExternalCameraProperties`: -1002; NULL name -1005; name of 32 bytes or more -1024; else -1009.
  - `ovr_InitDesktopWindow`, `ShowDesktopWindow`, `HideDesktopWindow`, `ShowKeyboard`, `ShowAvatarHands`, `EnableHybridRaycast`, `GetHybridInputFocus` -> **-1006**.
  - `ovr_GetCurrentHandInputState`, `GetHandPose`, `GetHandSkeleton`, `GetHandMesh`, `ovr_Lookup`, `ovr_QueryDistortion` stay -1009. The text becomes "is not supported".

### Step 7. The DLL: controllers and vibration (U9)

**Actions** (`input.rs`), all with both hands as subactions, created once per instance:

| Action | Type | Touch profile | Simple profile |
|---|---|---|---|
| hand_pose | pose | aim/pose | aim/pose |
| haptic | vibration | output/haptic | output/haptic |
| index_trigger | float | trigger/value | select/click |
| hand_trigger | float | squeeze/value | - |
| thumbstick | vector | thumbstick | - |
| thumbstick_click, thumbstick_touch | bool | thumbstick/click, /touch | - |
| lower, lower_touch | bool | left x, right a: /click, /touch | - |
| upper, upper_touch | bool | left y, right b: /click, /touch | - |
| menu | bool | left menu/click | menu/click |
| trigger_touch, thumbrest_touch | bool | trigger/touch, thumbrest/touch | - |

A const table holds them, so creating, binding and reading are three loops. The hand spaces get `position: (0, 0, 0.055)`.

**State**

```rust
pub struct Controllers { pub state: Controls, pub hands: [HandHaptics; 2], pub pad: PadPulse, pads: Pads, synced: f64 }
```

It is `Session::controllers: Mutex<Controllers>`. Lock order: a new entry between `poll_lock` and `frames`. It may be held during short input calls and before `frames`, `tracker` and the rest, never while taking `link` or `poll_lock`.

- `refresh(session, link, force)`: returns when not forced and the last one is younger than `session.info.period`. With focus: `xrSyncActions`; only with the result `XR_SUCCESS` read all actions, set `sensed`, `located` = pose active and `connected` = pose or index trigger active, and log a changed mask. `SESSION_NOT_FOCUSED`, no focus or an error -> `release_hands()`. Then the pad and `end_pad_pulse`, then `update_active`.
- `controllers(session, link) -> MutexGuard<Controllers>`: refresh, not forced.
- `hand_active` = focus and `located` from the snapshot. The rule "no locate without focus" stays.
- `pad.rs`: `Pads { slot: Option<u32>, searched: f64 }`. It asks only the slot in use. Without one it searches the four slots, at most once per second, because XInput is slow for empty slots; the first question searches at once. `set(motors)` and `stop()` call `XInputSetState` on the slot in use.
- `vibrate(session, link, period)`, called at the end of `frame_loop::end` after the link of `show` is released, for every ended frame. Without focus it resets all haptics and stops the pad. Otherwise it sends `next()` of each hand with `xrApplyHapticFeedback` or `xrStopHapticFeedback`, a due pad value with `Pads::set`, and then calls `end_pad_pulse`.
- `end_pad_pulse(controllers, now)`: `PadPulse::expired` -> `Pads::stop`. It runs in `vibrate`, in `refresh` and at the start of `pump`, so a loading screen that sends no frames but asks for the status or the input still ends the pulse after 2.5 s. `pump` uses `try_lock`, because whoever holds the lock does the same check itself.
- `pump`: when a state event takes the focus away, the hands and the pad are reset at once and running motors stop. `Session::close` stops the pad too. `close_link` calls `release_hands()`.
- `frame_loop::wait`: `input.sync` becomes a forced refresh inside `with_link`; an error stays in the log only.

**Exports**
- `ovr_GetInputState`: order of 0.1, output by `state_size`, `real = has_focus || flags & INIT_INVISIBLE`.
- `ovr_GetConnectedControllerTypes`: `state.connected()`.
- `ovr_GetDevicePoses`: a hand that is `located` -> its pose, 0. A connected one that cannot be located, or a hidden one -> identity, 0. A missing one -> identity, 1002.
- `ovr_SetControllerVibration` stores for each bit of LTouch, RTouch and XBox; both hands -1005.
- `ovr_SubmitControllerVibration`, `ovr_GetControllerVibrationState`: order of 0.1; 1002 without focus or controller, with both numbers 0.
- `ovr_GetControllerPositionUncertainty`: -1002, NULL -1005, output 0.0, 1002 for a hand that is not connected or a number other than 0 and 1, else 0.

`Functions` in `xr.rs` gets the three action state calls and the two haptic calls.

### Step 8. The DLL: origins and boundary (U10)

**State**

```rust
struct Origins { app: [Posef; 2] /* eye, floor */, floor_base: Posef }   // all identity at the start
/// A move of LOCAL or STAGE that the runtime announced.
struct SpaceChange { time: i64, pose: Option<Posef> /* the new origin in the old one; None = unknown */ }
```

- `Session::origins: Mutex<Origins>` and `Session::announced: Mutex<[Option<SpaceChange>; 2]>` (LOCAL, STAGE). Both are field access and belong to the last group of the lock order.
- `Link` gets `stage_space`, the untouched STAGE, null when the runtime does not know it.
- The offset of an origin space in its reference space. Eye: `app[0]` in LOCAL. Floor: `transform(floor_base, app[1])` in STAGE, or `transform((0, -1.675, 0), app[1])` in LOCAL without STAGE. `make_spaces` and `set_origins` use the same small function for it.

**`set_origins(link: &mut Link, new: Origins, change: [Option<Posef>; 2])`**, under the write lock of `link`, is the only place that replaces the origin spaces:
1. Create both new spaces. If one fails, destroy what was made; nothing else changes.
2. Destroy the old two and store the new two and `new`.
3. Held poses: for the **current** origin type take its offset before and after, and `change` of the reference space it stands on. When `change` is known, `Memory` moves by `old_in_new(before, change, after)`. When it is `None`, `Memory` stays as it is.

`tracking.rs` gets `rebase(&mut self, old_origin: Posef)` on `LastPose`, `HeadMemory` and `HandMemory`: `pose = transform(old_origin, pose)`. Its tests: after a rebase, an update without the position flag gives the moved position; one with only the orientation flag gives the new orientation and the moved position; a completely lost hand is still the identity.

**The game recenters**: `move_origin(target: Option<Posef>) -> Result<bool>`, under the write lock:
1. The pose is the target after `clean_pose`, or the head now (through `HeadMemory`, so a lost head uses its last pose).
2. `level`; `None` -> `Ok(false)`, and the export returns -1011 or -1005.
3. For each kind: `by` = the levelled pose, for the other kind seen through `xrLocateSpace(current space, base = other space)`. If that cannot be located, only the current kind moves, with one log line. `moved(app, by, ..)`; floor uses `keep_height`.
4. `set_origins` with `change = [Some(IDENTITY); 2]`.

**The player recenters in the system menu**
- `pump` handles `REFERENCE_SPACE_CHANGE_PENDING` for LOCAL and STAGE of the current session (`SessionTracker::is_current`) and stores it in `announced`. A LOCAL event whose valid pose is the identity is ignored.
- `wait`, after `xrWaitFrame` and before the refresh: when the display time has reached the time of the LOCAL entry, take it out. Take the STAGE entry too: with the same time it counts, otherwise STAGE did not move (`Some(IDENTITY)`). STAGE alone starts nothing.
- `floor_base` = yaw, x and z of LOCAL in STAGE, **asked at the display time of this frame**, because a question for an earlier time would still get the old place. It is `transform(eye_level_space seen from stage_space, inverse(app[0]))`. When it cannot be located, `floor_base` stays.
- `set_origins` with `app` back to identity, this `floor_base` and the two changes.

So a floor-level game follows the menu too, and `CalibratedOrigin` is the identity again. When the runtime moves STAGE together with LOCAL, `floor_base` becomes the identity and nothing is counted twice. A held pose stays at the same place in the room in both cases.

`ovr_SetTrackingOriginType` stays as in M1.

**The rest**
- `CalibratedOrigin` = `inverse(app[current])`.
- `boundary(link)`: `xrGetReferenceSpaceBoundsRect(STAGE)`; `SPACE_BOUNDS_UNAVAILABLE`, a side <= 0, no STAGE, or an unlocatable STAGE -> none. `place` = STAGE seen from the current origin space.
- The eight boundary exports follow 0.1. `ovr_RequestBoundaryVisible` keeps a flag in the session. Recenter and Specify live in `boundary.rs` beside them.
- `ShouldRecenter` stays 0.

### Step 9. Child processes and detection

**U11: the shared crate, the launcher, detection**
- `names.rs`: `ready_event(id: u32) -> String` (`Local\OxiVR-ready-<id>`, today written twice) and `is_hmd_event(name: &[u16]) -> bool` (exactly `OculusHMDConnected`), with tests: another case, a prefix `Global\`, a longer and a shorter name are not it.
- `oxivr-inject`: `pub fn inject(process: HANDLE, id: u32, dll: &HSTRING) -> Result<(), String>`, moved from the launcher (`inject`, `wait_until_loaded`, `failed`). `#![cfg(windows)]`, dependencies `oxivr-core` and `windows`. One change: its handles become `windows::core::Owned`, so they close at the end. Otherwise a parent that lives on would keep the ready event of a child that has ended.
- `swap.rs`:
  - `tell_launcher` sets the event and **does not close it**. The event then exists for as long as the process does, which is the sign "OxiVR is in this process".
  - A hook for `OpenEventW` in `kernelbase.dll`: `is_hmd_event` -> a new unnamed, manual-reset, signalled event, which the caller closes. Everything else goes through. All hooks are created and stored in `SWAP` before any is switched on.
- Launcher:
  1. Before it resumes the game it creates a job object with `JOB_OBJECT_LIMIT_BREAKAWAY_OK` (extended limits) and puts the game into it. The limit keeps `CREATE_BREAKAWAY_FROM_JOB` working for a game that uses it. Nothing ends the processes when the job is closed.
  2. It waits for the game that it started and keeps its exit code.
  3. Then in a loop: list the job (`JobObjectBasicProcessIdList`, a buffer for 1024 ids); take the first process whose ready event can be opened and that `OpenProcess(PROCESS_SYNCHRONIZE)` gives; wait for its end; look again. No such process -> done, with the kept exit code.
  4. A process without OxiVR, such as SteamVR's server, does not count. There is no completion port and no repeated look by time.
  5. The old message about other processes goes away.

  There is no gap: the parent waits in its own `CreateProcess` call until the DLL in the child is ready, so when the parent has ended the child already has its event.
- `ovr_Detect(timeout)`: a loop. Ask once (as today, the `RUNTIME` lock is held only for the question). Return when a headset is there, when no runtime answers, or when the time is over. Otherwise sleep 100 ms or the rest of the time. 0 asks once, a negative number waits for ever. The sleep is the polling step that OpenXR forces on us, because it has no event for "headset connected".

**U12: following children**
- `swap.rs`, the mark:

  ```rust
  /// How many calls into the OpenXR runtime are open that may start its own programs.
  static RUNTIME_CALLS: AtomicU32 = AtomicU32::new(0);
  /// Until it is dropped, a new process belongs to the runtime and not to the game.
  pub struct RuntimeCall;
  pub fn runtime_call() -> RuntimeCall;   // adds 1; Drop takes it back, also after a panic
  ```

  It is process-wide and not per thread, because the runtime may start its server from a thread of its own (1.6). Used in three places: the whole of `Xr::create` (`xrCreateInstance`, and the loader that loads the runtime), `Xr::system` (`xrGetSystem`) and `Session::create_session` (`xrCreateSession`). `ovr_Detect` and `ovr_GetHmdDesc` go through the same three.
- `swap.rs`, hooks for `CreateProcessW` and `CreateProcessA` in `kernelbase.dll` with one shared body: call the original with `CREATE_SUSPENDED` added; on success inject; resume unless the caller asked for a suspended process. A failed injection is one log line, and the child runs without us. The last Windows error that the caller sees is the one of the original call.
- The call goes straight through, unchanged, when the mark is set, or when the caller passes `DEBUG_PROCESS` or `DEBUG_ONLY_THIS_PROCESS` (it could not answer debug events meanwhile). A 32-bit child (`IsWow64Process`) is resumed without injection.
- Log: one line per child with its process id, its file name (`QueryFullProcessImageNameW`) and what was done: "OxiVR goes into it", "32-bit, left alone", or "started by the OpenXR runtime, left alone". Never the command line, because it can hold login data.
- Unit test (runs on Windows): no mark -> not set; one mark -> set, also seen from another thread; two marks, one dropped -> still set; both dropped -> not set.

### Step 10. Test game (U13 - U16)

**U13, `answers.rs` and the base**
- `libovr::detect(timeout)`: the game's own copy of the function, as games have it. Suite `load` checks it before anything else: service 1, headset 1, for 0 and 100 ms, and a second call after the first handle was closed. An unknown event name still fails.
- Functions without a type in `abi` get a local alias in `libovr.rs`, under one comment: "not in the public headers, so they have no type in `abi`; the call only checks the answer". `FnHandFunction = unsafe extern "C" fn(Session, i32, *mut c_void) -> OvrResult` for the four hand functions, `FnHybridFunction = unsafe extern "C" fn(Session) -> OvrResult` for the seven hybrid ones. On x64 the caller cleans the stack, so too few or too many arguments are safe for exports that read none.
- The old local `FnRecenterTrackingOrigin` with its comment about milestone 1 and its `api!` entry go away. U15 adds the entry again with the type of `abi`.
- `--starts <n>`: the program starts itself with n - 1 and ends at once with code 0. Odd n uses `std::process` (CreateProcessW), even n uses `CreateProcessA`. At n = 1 it also
  - runs the 32-bit `C:\Windows\SysWOW64\cmd.exe /c exit 7`, waits for it and passes `--child-code 7` on; the last program checks that number;
  - starts the 32-bit `C:\Windows\SysWOW64\PING.EXE -n 120 127.0.0.1` without input and output, does not wait for it and passes `--left-running <pid>` on; the last program writes the number as sample `left_running`.
- Suite `core`, new groups:
  - `properties`: defaults, read back, wrong kind, unknown, `server:`, short arrays, NULL, read-only keys, VsyncToNextVsync = 1 / refresh rate.
  - `helpers`: against the game's own `math`; WAV and clip round trip; release twice.
  - `audio`: with `waveOutGetNumDevs() > 0` (and the same for In) code 0, a non-zero GUID, a string that ends with that GUID, a wave id below the count or `0xFFFFFFFF`; with none **-2001** for all three with zero, empty and untouched. If Windows counts devices but has no default endpoint, -2001 is accepted when all three agree. Sample `audio` in the report.
  - `small answers`: colour, cameras, the seven hybrid functions, the four hand functions.
- `errors`: "function without support" now uses `ovr_GetHandPose`.
- `no_headset`: exported `ovr_Detect(300)` takes at least 300 ms and gives 0; `ovr_Detect(0)` answers at once.

**U14, `controls.rs`**
- Group `controllers`: right after `ovr_Create`, before any texture, `types & 3 == 3`; `ovr_GetInputState` of Touch, Remote and XBox gives 0, type 3, zeros and a time above 0; Active 1002; bad types; NULL; the order of the errors. After the picture has started: Remote 1002, XBox 1002 unless its bit is set. Checks that depend on real controllers follow the connected types, so the suite also passes on a headset.
- Group `vibration`: descriptor, all codes, 1002 before focus, `SamplesQueued` against the clock (320/s within 4 samples plus one frame), 256 + 236 samples, a refused buffer changes nothing.
- `sizes`: the bytes of `ovr_GetInputState` for minors 3, 6, 7, 10, 11, 64.
- Suite `follow`: each line also gets `input` with the results of types 1, 2, 3, 4, 0x10 and Active (all fields).
- Suite `vibrate`: waits for focus, then with normal frames. Left: one Set(1.0, 0.5) and 3 s of nothing; Set(1.0, 0.25) in every frame for 2.5 s; Set(1.0, 0). Right, first a tick: directly after `ovr_BeginFrame` it submits 3 samples of 255, sleeps 10 ms as the game's own work, and then ends the frame; 0.5 s of frames follow. That sleep is the case under test, a slow frame, not a wait for something. Then 256 samples, 128 x 255, 64 x 0, 64 x 128. It writes the times of each phase as sample `vibration` and then sends frames until `ShouldQuit`.

**U15, `space.rs`**
- Group `origin`, in both origin types: Recenter puts the head at x = z = 0 and yaw 0 (eye level also y = 0), within 2 cm and 1 degree; "the head in the service's origin does not change": `inverse(calibrated) * head` is the same before and after; Specify with a yaw-only pose, with pitch and roll, straight up -1005 and nothing changes; the height of the floor origin stays; bad session. The old check in `trackers` stays, because nothing was recentered there.
- Group `boundary`: with 1001 the count is 0 and the outputs are untouched; else four clockwise points, dimensions, a point 1 cm outside is negative, both types equal, results after a recentering differ exactly by it, Request and Visible, LookAndFeel, all bad inputs. Sample `boundary`.

**U16, `--play`: the room for a person** (`play.rs`, floor level, frames only while `IsVisible`, with a depth texture). It reuses `scene::Painter`.
- Each hand: a cube at the LibOVR pose and a thin ray along -Z. A row of small boxes lights up for each button and touch, bars show both triggers, a dot shows the stick.
- Index trigger pulled: constant vibration, set in every frame. Grip pressed: a clip of three ticks through `ovr_SubmitControllerVibration`. Pad button A: one single `ovr_SetControllerVibration` for the pad.
- A or X on Touch: a one second tone with `waveOutOpen` on the wave id from `ovr_GetAudioDeviceOutWaveId`.
- B or Y: `ovr_RecenterTrackingOrigin`. Four posts and lines show the boundary, and a small cube the closest point of the right hand.
- The report shows the names of the speaker and the microphone and `needs_human` entries for each point of the human test.

### Step 11. End-to-end tests (U17)

`DEVICE` gets `play_area_m=3x2.5`. `core_minor_3` runs with `play_area_m=0`.

New in `judge`, with unit tests that run on Linux: `floor_origin(head: Pose) -> Pose` (x and z of the quaternion set to 0 and normalised, which leaves exactly the yaw for a head without roll; position (x, 0, z)), `seen_from(origin: Pose, pose: Pose) -> Pose` (the inverse of the origin times the pose), `history`, `inputs`.

`last_views` gets an origin: `last_views(driver, origin)` compares the layer views with `seen_from(origin, user.eyes[i])`. The normal case, and both old callers, pass `IDENTITY`.

| Test | What it proves |
|---|---|
| `swap::follows_children` | `--starts 2 --auto --suite load`: the launcher returns only after the last program, the report exists, the library is `oxivr.dll`, and the 32-bit child returned 7. The process of the sample `left_running` **still runs** when the launcher has returned: `taskkill /PID <pid> /F` must succeed. So the launcher does not wait for a process without OxiVR |
| `swap::swap_works` (extended suite) | detection inside a game, without OpenXR |
| `xr::core_*` | all new groups; the sample `boundary` is 3 x 2.5 and none in `core_minor_3` |
| `xr::poses_and_picture`, corrected | the expected hand is the put pose times (0, 0, 0.055); after `presence(false)` the controllers stay 3 and the status is 0; with `hands(true)` they are 0 |
| `xr::controls` | with `follow`: every input alone and all together on each hand, dead zones, one hand off (`disconnected`), one hand hidden (`hand_hidden`: connected, status 0, buttons work), trigger held while the focus goes (code 0, zeros, type 3) and comes back, Active |
| `xr::vibration` | the simulator's history: left 0.5 / 320 Hz / 2.5 s exactly once; 0.25 three times about 1 s apart; a stop. Right, tick phase: exactly one pulse with amplitude 1, shorter than 50 ms. Right, clip phase: only full pulses, then only stops, then only 0.502; the whole clip lasts 0.8 s within 60 ms |
| `xr::recenter` | both ways of a system recentering, see below |
| `xr::no_headset` | the timeout |

`xr::recenter`, suite `follow`, minor 64 (floor level):
1. Head to (0.6, 1.5, -0.4) with yaw 0.7 and pitch 0.2, both hands put, `frames(3)`. Read the user and set `origin = floor_origin(user.head)`.
2. `recenter(); frames(5);`. In XRMimic only LOCAL moves, so the user's own numbers are still the old ones. The last frame line must show the head at `seen_from(origin, user.head)`, that is x = z = 0, yaw 0, height 1.5, the pitch unchanged. Each hand is at `seen_from(origin, aim)` times (0, 0, 0.055). `last_views(origin)` fits.
3. Head to (-0.3, 1.6, 0.2) with yaw -0.4, `frames(3)`: the same comparisons with the **same** `origin`. The origin stays where it was put.
4. `recenter(#{stage: true}); frames(5);`. Now the user's own numbers move: the head has x = z = 0 and yaw 0. The same comparisons with `IDENTITY`. A DLL that adds LOCAL's change on top of STAGE's fails here. It is the automatic proof for a runtime that moves STAGE too.

A failure here is a fault of the DLL; neither the rule of step 8 nor the comparison may be loosened.

`Control` needs no new request; `session()` already returns `haptics` and `user`. The trace rules stay as they are.

Two things cannot be proven in CI. XRMimic starts no process, so the runtime mark of U12 has a unit test for its counter, and point 4 of the human test proves the rest. XRMimic always gives a position or loses the hand completely, so held positions after a recentering are proven by the unit tests of `old_in_new` and `rebase`.

### Step 12. Documents (U18)

- `docs/plans/milestone-3.md`: this plan.
- `docs/libovr-behaviour.md`: section 11 with 0.1 and the properties, audio and small answers, with marks and addresses, in our own words. Corrections in place:
  - section 3: `ovr_GetInputState` (session before NULL, time set also with 1002, type mixes, focus rule);
  - section 6: the constant vibration ("re-sent every 1 s ... does not stop" is wrong), 1002 also without focus, the recentering point is the levelled eye point, TestBoundary reads the head's flag and the distance is signed;
  - section 8: the 2.5 s limit is public documentation, only its place is unknown.
- `docs/differences.md`. State "milestone 3". The first table: **23** functions give -1009 (16 for OpenGL and Vulkan, `ovr_SetExternalCameraProperties`, four hand functions, `ovr_Lookup`, `ovr_QueryDistortion`). All rows marked M3 go away. New rows, "permanent" unless noted:
  - controllers count as connected until OpenXR answers for the first time;
  - pointing and thumb-up need a real touch, not nearness;
  - sample vibration has the resolution of one frame: it starts at the next `ovr_EndFrame`, and a tick shorter than a frame lasts one frame;
  - the pad's 2.5 s limit is checked at the game's next LibOVR call that ends a frame or asks for the status or the input;
  - `ovrInit_Invisible` gets no Touch input without focus: code 0 and zeros, also no pointing and thumb-up;
  - the event `OculusHMDConnected` always says "connected" in a game started by OxiVR;
  - the boundary is a rectangle and is not shown on request;
  - sound devices are Windows' defaults;
  - `ovr_SetClientColorDesc` changes nothing;
  - the Remote is never there;
  - unknown property numbers give the game's default;
  - the floor origin follows a recentering in the menu;
  - NULL outputs of the audio functions give -1005, and WAV sizes beyond the buffer are cut;
  - `ShouldRecenter` is always 0 (original unknown).
- `README.md`: state, `--play`, the list of section 4, how to start a real game, the new crate in the table, the link to this plan, and what the launcher waits for: every 64-bit program that the game starts through `CreateProcess`, not SteamVR.
- `ci/XRMIMIC.md`: M3 adds no requirement. "What must stay" gets the controller inputs, `release`, both forms of `recenter` with what they move, `play_area_m`, `session.user` and `session.haptics`. The rows about a single controller and about the hand rule are corrected.
- No user name, machine name, local path or place of private files in any of them.

### Assumptions
- A1. SteamVR maps the Touch bindings to every controller it supports, as seen on the headset in M1.
- A2. SteamVR's `aim` points the same way as Meta's. The human test judges it; nothing in the code depends on the controller model.
- A3. The runtime computes the velocity of an action space at its shifted origin. The spec defines it that way.
- A4. `xinput1_4.dll` is part of Windows 11 (Microsoft ships it since Windows 8) and of the runner's Windows Server with desktop. If the first Windows run fails to load `oxivr.dll`, load it with `LoadLibraryExW` and treat a missing one as "no pad".
- A5. The runner has no pad. A pad, with its 2.5 s limit, is proven by unit tests and by a person.
- A6. `IPD` stays 0.064 as in the original's default profile; `LensSeparation` is the measured distance.
- A7. A recentering during `ovr_Create`'s probe session is kept, because `origins` and `announced` belong to the session, not to the link.
- A8. The runtime starts its programs during `xrCreateInstance`, `xrGetSystem` or `xrCreateSession`. If it does so later, OxiVR goes into them, which is harmless but keeps the launcher waiting; the log names them, and the mark then goes around the call that did it.
- A9. `C:\Windows\SysWOW64` with `cmd.exe` and `PING.EXE` exists on the runner, as on every 64-bit Windows with desktop.
- A10. A runtime that moves LOCAL and STAGE in one recentering gives both events the same time, as XRMimic does. If it does not, only held poses of lost devices are off until they are tracked again; the origins themselves are measured and stay right.

## 4. Verification

On this host, for every unit, with `$HOME/.cargo/bin` first in `PATH`:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

On GitHub Actions (`windows-2022`), after the orchestrator's push: the whole job is green, that is the unit and WARP tests, 5 `swap::` tests (4 old, 1 new) and 20 `xr::` tests (17 old, 3 new). The runner has no sound device, so CI proves the -2001 side; the other side is proven by the unit tests, and by suite `core` on a normal PC.

**For a person with a headset** (Windows 11, SteamVR, about 45 minutes):
1. `.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --report core.json`: no `fail`. The sample `audio` names the headset or the Windows default devices.
2. `.\oxivr-launch.exe .\oxivr-testgame.exe --play`:
   - the rays point where the hands point, and the cubes sit in the hands;
   - each button, touch, trigger and stick lights the right box;
   - constant vibration follows the trigger and stops with it; the grip gives three separate ticks;
   - the tone comes from the headset;
   - B or Y puts the player in the middle, looking ahead; the SteamVR recentering does the same;
   - the posts stand on the edge of the play area;
   - switch one controller off and on;
   - with an Xbox pad: its boxes light up without looking at the Touch controllers, and one press of A lets it rumble for about 2.5 s and then stop.
3. Dance Central VR through `oxivr-launch.exe`: it starts, sound and hands work, the menu can be used, vibration is felt; play **30 minutes** without a crash.
4. **Quit SteamVR completely.** Run the command of point 2 again, so that the game itself starts SteamVR, then close the game's window. The prompt of `oxivr-launch.exe` comes back at once while SteamVR **still runs**. In `%LOCALAPPDATA%\OxiVR\logs`, the log of the test game says that the processes of the OpenXR runtime were left alone, and no log is named after a SteamVR program.
5. Send back the reports and the folder `%LOCALAPPDATA%\OxiVR\logs`. In the log look at the lines about connected controllers, sound devices and started processes.

Until points 3 and 4 are done, M3 is "automatic part done".

## 5. Risks

| Risk | What we do |
|---|---|
| The OpenXR runtime starts SteamVR from inside the game | The mark keeps OxiVR out of it, and the launcher waits only for processes that OxiVR is in. CI cannot show it; point 4 of the human test does |
| The runtime starts its server after the marked call has returned (A8) | OxiVR loads there and does nothing, because LibOVR is never loaded. The launcher then waits until SteamVR ends. The log names the process |
| SteamVR stays in the launcher's job object after the game | The job has no limit except "breakaway allowed", and closing it ends nothing. Jobs nest since Windows 8 |
| SteamVR says "no controller" for some frames after the first focus, and a game pauses | The change is logged with its time. If a person sees it, the known state may start later; that is one condition in `refresh` |
| Another program in the tree dislikes our DLL (browser sandboxes, anti-cheat, crash reporters) | A failed injection never stops the child, waiting is limited to 30 s, the DLL does nothing until LibOVR is loaded. No check of names. Games that block it go to the public list |
| A browser that the game opened keeps the launcher waiting | Listed in README. The game itself is not affected |
| A hook runs while the parent holds its loader lock | The body waits only for the child, never for our own process |
| A game starts its real program in a way other than `CreateProcessW/A` (a service, another user, breakaway from the job) | Listed in README. A breakaway child still gets OxiVR; only the launcher does not wait for it |
| `XInputGetState` is slow on empty slots | At most one search per second, never per call |
| A game blocks its only thread for seconds without any LibOVR call while the pad rumbles | The pulse ends at its next call. A timer thread for this one case would cost more than it gives; listed difference |
| Frame-rate vibration feels rough | Listed difference; the thread of 1.3 is the known next step |
| A game sends samples and then no frame for a while | The queue empties by the clock as in the original, and the next frame plays only the loudest missed sample for one frame, not the whole clip late |
| Reading 26 action states per frame | Once per frame, with one lock; the trace files grow, and the 180 s limit of a run stays |
| Swapping the origin spaces waits for an `xrEndFrame` on another thread | A recentering is rare, and the wait is as long as one submit |
| SteamVR also moves STAGE on a recentering | `floor_base` is measured after the change, so both cases give the same result; step 4 of `xr::recenter` proves it |
| The runtime does not know how far its origin moved (`poseValid` false) | The origins are still right. Only the held pose of a lost device stays as it was until the device is tracked again |
| The game asks for sound devices on its audio thread with another COM mode | The enumerator works from any apartment; only the process-wide MTA is raised |
| Dance Central fails for a reason outside M3 | Its log and the report show the last call; the cause goes to the list of open problems, and no game check is added |
| Static analysis is wrong in a detail | Marks in the behaviour doc; the measuring mode of M5 |

## 6. Units

Every unit writes its tests first, keeps the conventions of the file (short English comments that say why, `#![cfg(windows)]`, no `unwrap` on foreign data) and passes the three commands of section 4 by itself. Commits are made by the orchestrator, without attribution lines.

| id | goal | files | dependsOn |
|---|---|---|---|
| U1 | Constants, structs and 26 function types with layout tests; empty core modules; `transform` public (step 1) | `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/compose.rs`, `crates/oxivr-core/src/audio.rs`, `crates/oxivr-core/src/boundary.rs`, `crates/oxivr-core/src/controls.rs`, `crates/oxivr-core/src/haptics.rs`, `crates/oxivr-core/src/helpers.rs`, `crates/oxivr-core/src/origin.rs`, `crates/oxivr-core/src/properties.rs`, `crates/oxivr-core/src/wav.rs` | none |
| U2 | `windows` features; the stubs move into one file per topic, same behaviour (step 2) | `Cargo.toml`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr/src/exports/input.rs`, `crates/oxivr/src/exports/audio.rs`, `crates/oxivr/src/exports/boundary.rs`, `crates/oxivr/src/exports/properties.rs`, `crates/oxivr/src/exports/helpers.rs` | none |
| U3 | Input rules: bits, dead zones, types, focus, hands without data, active controller, pad (step 3) | `crates/oxivr-core/src/controls.rs` | U1 |
| U4 | Vibration rules: constant value, sample queue with missed samples, pulses, the pad's 2.5 s limit, motors, descriptor (step 3) | `crates/oxivr-core/src/haptics.rs` | U1 |
| U5 | Recentering maths with `old_in_new`, and boundary geometry (step 4) | `crates/oxivr-core/src/origin.rs`, `crates/oxivr-core/src/boundary.rs` | U1 |
| U6 | Property table, helper formulas, WAV and clips (step 5) | `crates/oxivr-core/src/properties.rs`, `crates/oxivr-core/src/helpers.rs`, `crates/oxivr-core/src/wav.rs` | U1 |
| U7 | The six audio exports from Windows' default devices, with the wave id rule (step 6) | `crates/oxivr-core/src/audio.rs`, `crates/oxivr/src/exports/audio.rs` | U1, U2 |
| U8 | Property and helper exports, small Meta-like answers (step 6) | `crates/oxivr/src/exports/properties.rs`, `crates/oxivr/src/exports/helpers.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr/src/exports/mod.rs` | U1, U2, U6 |
| U9 | All actions, hand offset, snapshot, connected controllers, pad, vibration (step 7) | `crates/oxivr/src/input.rs`, `crates/oxivr/src/pad.rs`, `crates/oxivr/src/lib.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/input.rs`, `crates/oxivr/src/exports/tracking.rs` | U1, U2, U3, U4 |
| U10 | Origins, recentering by the game and by the system menu with held poses, calibrated origin, boundary exports (step 8) | `crates/oxivr/src/session.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/boundary.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/tracking.rs` | U5, U9 |
| U11 | Shared injection crate, the ready event as the sign of OxiVR, the launcher waits for the game's processes, event hook, `ovr_Detect` timeout (step 9) | `Cargo.toml`, `Cargo.lock`, `crates/oxivr-inject/Cargo.toml`, `crates/oxivr-inject/src/lib.rs`, `crates/oxivr-launch/Cargo.toml`, `crates/oxivr-launch/src/main.rs`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr-core/src/names.rs` | U2 |
| U12 | Hooks for `CreateProcessW/A`, and the mark that keeps OxiVR out of the runtime's own processes (step 9) | `Cargo.lock`, `crates/oxivr/Cargo.toml`, `crates/oxivr/src/swap.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs` | U10, U11 |
| U13 | Test game: detection, `--starts`, groups properties, helpers, audio and small answers, local types for functions without one in `abi`, corrected `errors` and `no_headset` (step 10) | `crates/oxivr-testgame/src/answers.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/report.rs` | U1, U2 |
| U14 | Test game: groups controllers and vibration, input sizes, `follow` with input, suite `vibrate` with the short tick (step 10) | `crates/oxivr-testgame/src/controls.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/report.rs` | U13 |
| U15 | Test game: groups origin and boundary (step 10) | `crates/oxivr-testgame/src/space.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/report.rs` | U14 |
| U16 | The room `--play` for a person (step 10) | `crates/oxivr-testgame/src/play.rs`, `crates/oxivr-testgame/src/scene.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/main.rs` | U15 |
| U17 | End-to-end tests and their judges (step 11) | `crates/oxivr-testgame/tests/e2e/main.rs` | U15 |
| U18 | Documents (step 12) | `docs/plans/milestone-3.md`, `docs/libovr-behaviour.md`, `docs/differences.md`, `README.md`, `ci/XRMIMIC.md` | none |

Order of work: U1, U2 and U18 start at once. Then U3, U4, U5, U6, U7, U11 and U13. Then U8, U9 and U14. Then U10 and U15. Then U12, U16 and U17. The new Windows tests can only be green when all of U1-U17 are in, so the first push comes after U8, U12, U16 and U17.

## 7. Binding corrections from the last review

These override the text above where they differ.

1. **U10, display time.** In step 8 the comparison with `SpaceChange::time` and the call `xrLocateSpace(eye_level_space, stage_space)` that measures `floor_base` both use the raw `FrameTime::xr_display` (`sys::Time::from_nanos`), never `FrameTime::display` or `Session::locate`, whose rounding can fall just before the change.
2. **U18, samples without focus.** The rule in 0.1 reads: 1002 without focus, unless the app was started with ovrInit_Invisible. The deviation row for ovrInit_Invisible also names vibration: such a game gets no constant or sample vibration without focus (1002), because OpenXR discards haptics of a session without focus.
3. **U17, `xr::vibration`.** The driver waits with `wait_for_session` until the last event of the right hand's `history` has amplitude 0.502 (within 0.01) and `haptics[1].amplitude` is 0. Then it reads the history, calls `close()` and compares it with the phase times in the report. No guessed sleep.
4. **U9, `pad.rs`.** After the first search, which looks at all four slots, one slot is asked per search, in turn, one every 250 ms.
5. **U15, group `origin`.** One more case for assumption A7: directly after `ovr_Create`, before any texture, `ovr_SpecifyTrackingOrigin` moves the origin (a yaw-only pose away from the head). Then a texture is made and the picture starts. The head pose and `CalibratedOrigin` are the same as before the texture, in both origin types.
6. **Public repository.** No unit writes user names, machine names, local home or temp paths, or the location of private files into any file.
