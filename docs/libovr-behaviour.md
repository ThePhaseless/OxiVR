# How Meta's PC LibOVR runtime behaves toward games

Static analysis only, for interoperability. No Meta binary was executed. Descriptions are in our own words.

Labels: **[O]** observed in code (binary + function address), **[S]** read in the public SDK headers or
samples, **[I]** inferred from observed code, **[U]** unknown.
Addresses are image-base addresses (0x180000000 for DLLs, 0x140000000 for the EXE).

## 0. Files

Source: `graph.oculus.com/bootstrap_installer_config?channel_name=LIVE`, then `securecdn.oculus.com`, the same
requests Setup.exe 1.16.0 makes. They carry the installer's fixed public client id (its secret part is empty); no
login, no account. Every file matched the SHA-256 in Meta's manifest (package oculus-runtime 210.0.0.139.541).

| Tag | File | Product version | SHA-256 |
|---|---|---|---|
| RT | LibOVRRT64_1.dll (195 640 B) | 64.0.0.489.367, "CAPI: 1.96.0" | f6941275692026b18666bb856d71fe1b19462017b2b2e556fe8df82461f493f5 |
| IMPL | LibOVRRTImpl64_1.dll (6 393 592 B) | 210.0.0.139.541, "CAPI: 1.210.0" | aa15ae786c1d2e5d08389578c8f6e5903529ad43420559365e521539bf150f9a |
| - | LibOVRRT32_1.dll | 64.0.0.489.367 | e6435a297861f781d952ba21fdf009bc7d36fdaad0f96e0d39d3b419e1783983 |
| - | LibOVRRTImpl32_1.dll (exports/version only) | 210.0.0.139.541 | 064067e118750b4a8bba60caad919714c1d583462ab415f1d19b74f016f8cf43 |
| SRV | OVRServer_x64.exe | same package | 84d74e6de67f680d91b273252b4e8ebda0ba463796c5e2743f393acea643cb99 |
| RIFT | server-plugins/Rift.dll | same package | 92c00d16230e20f6b1a095bfffa1549f051313334fe22429cc9509d9ad20f910 |
| RH | server-plugins/RemoteHeadset.dll (Quest Link) | same package | 1be8e16181d7a41303b77c5764dc3ef561b44b1d8f10897bb73cb6db2053f226 |

Unless a tag says otherwise, addresses below are IMPL.

**Structure [O] RT 180001070, 1800012e0 + export table.** LibOVRRT64_1.dll holds no API logic. All 129 exports are
PE *forwarders* to `LibOVRRTImpl64_1.<same name>`. Its DllMain reads `Base` from the 32-bit view of
HKLM\Software\Oculus VR, LLC\Oculus, appends `Support\oculus-runtime\LibOVRRTImpl64_1.dll` and loads it; if that fails,
DllMain returns FALSE, so the game's LoadLibrary of the runtime fails.

IMPL can itself hand every call to another runtime DLL ("Link Tabula CAPI redirect", 180134f80). When that is inactive
(the normal path here) the code below runs. How the alternative DLL is validated was not examined.

**Not covered:** older runtime releases. Behaviour is that of runtime 210 serving old games. Where a 2016-2019 game was
built against an older runtime, the runtime of its day may have differed.

## 1. Performance statistics

### ovr_GetPerfStats [O] 180078a70 -> 1800630d0 -> 180172600 -> 18015ac60; merge 18015ce40; SRV 1401dae30, 1401daff0

Checks, in order:
1. runtime in fatal state -> -7000 (RuntimeException)
2. session NULL, or no live session in the process -> -1002 (InvalidSession)
3. internal compositor object missing -> -3000 (Initialize)
4. **outStats NULL -> -1005 (InvalidParameter), nothing written, no crash** (requested minor >= 14 only; see below)

Bytes written per requested minor version:

| Requested minor | Bytes | Contents |
|---|---|---|
| < 11 | 0x124 (292) | 5 frames x 56 B, count, dropped flag, scale |
| 11-13 | 0x178 (376) | 5 frames x 72 B, count, dropped, scale, AswIsAvailable |
| >= 14 | 0x17C (380) | the above + VisibleProcessId |

- For minor < 14 the runtime fills a local buffer and copies the *whole* struct out without testing the return code or the
  output pointer, so NULL would fault there too, and on an inner error the copied bytes are not meaningful.
- For minor < 11 each frame is repacked: the first 56 bytes of every 72-byte frame, so the ASW fields are dropped.
- AnyFrameStatsDropped is written as one byte.
- The whole FrameStats[5] array is always written; entries at or past FrameStatsCount are zero after the first drain.

Order and count:
- **FrameStats[0] is the newest frame.** Server pops its oldest queued frame into the highest index; the client puts
  newer frames in front of older ones.
- Entries are *compositor* frames, not app frames. The server appends one per compositor vsync to each process's queue.
- Every call drains: count = frames since the previous call, capped at 5. A second call right away returns count 0
  with ovrSuccess.
- More than 5 waiting: oldest are discarded, count = 5, AnyFrameStatsDropped = 1. Flag clears after being reported.
- All of it is under one critical section; calling from any thread is safe.

Where the data comes from:
- Normally stats arrive with the reply to each submitted frame and are only merged locally: no IPC.
- If the app has not completed a frame yet, or is not the visible app, the call makes a **synchronous IPC round trip**
  (`Compositor_PollPerfStats`).
- **Before the first frame: ovrSuccess, FrameStatsCount 0** on the first call [I: the server creates an empty queue for
  the process at the first poll]. Later calls can return entries before the app ever submits, because entries are
  compositor frames.
- If the visible process changed since the last call, old unread entries are thrown away and replaced.

Fields:
- Cumulative counters are reported **relative to a base** kept per VisibleProcessId: HmdVsyncIndex, AppFrameIndex,
  AppDroppedFrameCount, CompositorFrameIndex, CompositorDroppedFrameCount, AswActivatedToggleCount,
  AswPresentedFrameCount, AswFailedFrameCount. The base is taken automatically from the first entry seen, so counters
  start near 0 without any reset call.
- CompositorCpuStartToGpuEndElapsedTime and CompositorGpuEndToVsyncElapsedTime are **-1.0** when the GPU time is not
  known (SRV 1401daff0). AppMotionToPhotonLatency is 0 when there is no latency timestamp.
- AdaptiveGpuPerformanceScale (1802a0f70): 1.0 by default. A different value is reported only when the smoothed ratio is
  < 0.85 or > 1.17647, at most once every 2 s, and it returns to 1.0 at the next WaitToBeginFrame. It is
  active only when the registry value Software\Oculus AdaptiveGpuPerformanceScale is on (default) **and** the service has
  switched it on (`EnableAdaptiveGpuPerfScale`), so constant 1.0 is original-conformant. Not before 2 s after start.

### ovr_ResetPerfStats [O] 1800633c0 -> 1801726a0 -> 18015b030
Local only. Sets the base to the latest raw counters for the current visible process. Does not clear queued entries, does
not touch the server. Returns 0; -1002 for a bad session; -3000 if there is no compositor object.

### Dance Central VR: what could explain the crash
Not proven. Neither the game nor a crash dump was available. Facts:
- Revive's exception (`HACK_DISABLE_STATS`) reads `session->` before returning. It works, so the session pointer is valid.
  A NULL session is ruled out.
- **Candidate A: NULL outStats.** Original returns -1005 for minor >= 14. Revive writes through the pointer.
- **Candidate B: a real memory bug in Revive.** Its count is `int(FrameIndex - StatsIndex)`, with the session's
  FrameIndex assigned from the game's own frameIndex. If the game's index goes backwards the count is negative, and is
  passed as an unsigned count to OpenVR's GetFrameTimings with a 5-element stack array. That overruns the stack.
  Meta's count never derives from the game's index.
- Candidate C: something inside the OpenVR statistics calls themselves (Revive's comment says any of them crashes).
OxiVR avoids A, B and C by following the rules above. Only a dump or an argument log tells which one it was.

## 2. Session status and frame pacing

### ovr_GetSessionStatus [O] 180059990 -> 18016d9b0
- **Never sleeps, never yields, never waits for a reply.** It reads bytes the service pushed earlier (in-process), and
  takes one mutex while copying a ~2 KB HMD description.
- There is one optional one-way telemetry message (`Tel_GetSessionStatusEvent`), sent only if the service has named
  this process for frequent telemetry. The default is off, and the message does not wait for a reply.
- Order: NULL struct -> -1005 (checked before the session). Otherwise the struct is zeroed first, then session check
  -> -1002. So a bad session still leaves a zeroed struct.

Bytes written: minor < 17: 6; minor 17-20: 8 (+ HasInputFocus, OverlayPresent); minor >= 21: 9 (+ DepthRequested).

| Field | Rule |
|---|---|
| IsVisible | (no frame completed yet AND not initialised with ovrInit_Invisible) OR service says our pid has VR focus |
| HmdPresent | same as ovr_Detect with 0 ms |
| HmdMounted | present AND (HMD type below 11, or a caps bit, or the proximity state pushed by the service) |
| DisplayLost | sticky flag of the compositor object; also 1 if the service connection is gone |
| ShouldQuit | set by a service push, cleared by a service push |
| ShouldRecenter | set by a service push; cleared by ovr_ClearShouldRecenterFlag, Recenter and Specify |
| HasInputFocus | service says our pid has input focus |
| OverlayPresent, DepthRequested | last value pushed by the service |

Who sends each value, and what it does after a loss: section 13.

**IsVisible is TRUE immediately after ovr_Create**, before any frame [O: constructor 180107da0 sets the flag; init
1801089c0 clears it for Invisible; 18015c740 clears it when the first frame has been accepted]. After the first
accepted frame it follows the service's VR-focus pid. So true -> false -> true around the first frame is possible, if the
focus push arrives later than the first frame.

Who gets VR focus is decided outside the DLL and outside OVRServer: OVRServer only receives "OAF is requesting focus change
to pid" from the Meta desktop app (SRV 140088da0). On that request OVRServer also restores and raises the game's
top-level desktop window. **Timing: [U], needs a real machine.**

### Global side effect that matters for timing [O] 18029e510, 18029fb10
When the compositor client initialises (at the **first texture swapchain or mirror texture creation**), the runtime calls
**timeBeginPeriod(1)**, and timeEndPeriod(1) at teardown. From then on the game's Sleep(1) lasts about 1-2 ms instead of
up to 15.6 ms. Nothing in Revive or ReviveXR source calls it.

### Frame state machine
Per-session values: `next` (next frame index), `cur` (last waited index), `begun` flag, `begunIndex`.
Two frames may be in flight. Each has the state: free -> waited -> begun -> ended -> free.

**WaitToBeginFrame(i)** [O] 180062910 -> 180171de0 -> 1801a1a70 -> 18029ffe0
1. sticky display-lost flag -> -6000
2. compositor client not initialised (no swapchain created yet) -> -1004 (not sticky)
3. wait until the previous waited frame has been *begun* (free on the first call), max 30 s
4. wait until one of the two in-flight slots is free, max 30 s
5. compute the target start time, sleep on a waitable timer until 1.25 ms before it, then spin
6. success: cur = i, next = i + 1
- The index is only stored. It does not select which frame to wait for.
- A slot becomes free when the GPU has finished the frame **and** the service has answered the frame's IPC. That runs on a
  time-critical runtime thread (1802a0ff0), which sends the frame to the service only after the GPU is done.
- Target start = previous start + max(half a refresh interval, smoothed CPU time, smoothed remaining GPU time), then phase
  aligned to the refresh using smoothed measurements. It is not a plain vsync wait.
- 30 s timeout -> -1003 (Timeout). Lost service -> -1006, but only for the call that was waiting; every later one gives -6000.
  Shutdown -> -6000. **Any of these sets display lost permanently** for the session. All codes after a loss: section 13.
- Two registry switches exist: WaitToBeginFrameInterlock (default 1, step 3) and WaitToBeginFrameSkip (default 0).

**BeginFrame(i)** [O] 1800629d0 -> 180171e70 -> 1801a1c30 -> 1802a05c0
- begun already -> -1015 (InvalidOperation) at once
- otherwise waits (max 30 s) until a WaitToBeginFrame has completed. A BeginFrame on another thread that arrives before the
  Wait therefore **blocks**; it does not fail. Timeout -> -1003 and display lost.
- success: begunIndex = i, begun = 1, and the time base for predictions is attached to index i.
- The index is not compared with the waited index.

**EndFrame(i, ...)** [O] 180062b00 -> 1801722f0 -> 180171f00, 1801a1e10, 1802a0970
- not begun -> -1015; i differs from begunIndex -> -1015. Neither changes state.
- viewScaleDesc NULL -> uses the last known eye poses and scale 1.0
- layerCount is capped at 16. **layerCount 0 is accepted** (nothing drawn, frame still ends and is paced).
- Submits GPU work and returns; does not wait for the GPU or the service.
- **Returns 0 (ovrSuccess), also when the app is not visible.** The service's "not visible" answer arrives later on the
  runtime thread and is dropped: WaitToBeginFrame passes on only errors. In this runtime ovrSuccess_NotVisible (1000)
  is not reachable from normal EndFrame/SubmitFrame use; apps learn visibility from ovr_GetSessionStatus.
- A layer error returns the error and leaves `begun` set, so the app may call EndFrame again for the same frame.

**SubmitFrame / SubmitFrame2** [O] 180062e70 (one shared implementation)
```
if frameIndex == 0: frameIndex = next
if not begun:                       # first ever call, or after a failure
    WaitToBeginFrame(frameIndex - 1); GetPredictedDisplayTime(cur); BeginFrame(cur)
r = EndFrame(begunIndex, ...)
if r < 0: return r                  # no wait, no pacing
WaitToBeginFrame(frameIndex)        # <- this is where SubmitFrame blocks
cur = next                          # frameIndex + 1
BeginFrame(cur)
return r                            # or the error of the last two calls
```
SubmitFrame blocks *after* handing over the frame, until the next frame should start. The first calls return quickly, because
two slots are free. A game index that is not consecutive is accepted.

### AirMech: Command: what could explain the 1 ms sleep
Not proven. **Nothing in the original corresponds to a sleep in GetSessionStatus.** Differences that do affect a game with
loose thread synchronisation, strongest first:
1. 1 ms Windows timer resolution from the first swapchain on (above). Revive does not set it.
2. SubmitFrame order and two frames in flight; no ovrSuccess_NotVisible result.
3. IsVisible true from the start. Revive forces it false on the first call to satisfy AirMech, which is the opposite.
   So the "first call must be false" rule is not how the original works; AirMech may be reacting to a true->false->true
   change, which cannot be settled statically.

## 3. Time and tracking

- ovr_GetTimeInSeconds [O] 180133860: QueryPerformanceCounter / frequency, in seconds. No own epoch, no session needed.
- **ovr_GetPredictedDisplayTime(session, i)** [O] 180063480 -> 180178dc0 -> 180151ca0
  - bad session -> 0.0
  - i == 0 -> uses `next`
  - no frame index known yet: i becomes the starting index (`next` = i)
  - result = base + (i - begunIndex) x refresh interval + fixed offset to mid-scanout. Linear for any index, past or far
    future; no clamp. Index is treated as 32-bit.
  - **before the first BeginFrame it returns the current time**, not a future time
  - The last 8 indices are cached, so repeated calls for one index return the same value, until a frame at or past
    the cached base has begun and i is still in the future.
- **ovr_GetTrackingState(session, absTime, latencyMarker)** [O] 18005a550 -> 1801707b0 -> 180154690 -> 1801599b0, 1801592b0
  - bad session -> zeroed struct with HeadPose orientation w = 1
  - Lock-free read of shared memory, prediction computed in-process. No IPC, no wait.
  - dt = absTime - time of the last sample
  - **dt < 0 (absTime 0 or in the past) -> dt = 0**: newest sample, unpredicted. There is no history lookup.
  - **dt > 0.25 s -> 0.25 s** (a log warning at most every 3 s)
  - additionally dt <= 0.2 x (|angular velocity| + |linear velocity|), so a still headset is barely predicted
  - orientation: rotate by angular velocity x dt; position: + linear velocity x dt. No acceleration term.
  - returned TimeInSeconds = sample time + the *unclamped-by-motion* dt (0..0.25 s), so for absTime 0 it is the sample time, not 0
  - neither orientation nor position tracked: absTime is used as the sample time (dt 0)
  - StatusFlags bits: 1 orientation tracked, 2 position tracked, 4 orientation valid, 8 position valid. If the device is not
    connected the low four bits are cleared.
  - Hand with position not valid: **position is held at the last valid value**, orientation continues.
  - Hand with neither valid bit: identity pose, zero velocities.
  - What the head pose does when tracking is lost is decided in the tracking plugin of the service, not in the DLL. [U]
  - No input focus: for apps without ovrInit_FocusAware/Invisible, and when the service has set the matching policy bit,
    both hand poses become identity with status 0.
- ovr_GetInputState [O] 18005a900 -> 18016f120: bad session -> -1002 (output untouched), then NULL -> -1005, then the
  struct is zeroed and TimeInSeconds is set, also when the call then ends with 1002 or -1005.
  Bytes: minor < 7: 0x34; 7-10: 0x54; >= 11: 0x78. A Touch request (1, 2 or 3) returns the connected ones of the asked hands
  in ControllerType, or 1002 (DeviceUnavailable, a success code) when there is none. Mixes such as Touch + Xbox -> -1005.
  Without input focus: code 0, everything zero, ControllerType still set. All rules: section 11.

## 4. Create, HMD description, render description

**ovr_Create** [O] 180058d30
- Writes *session = NULL and *luid = 0 first, without checking the pointers.
- not initialised -> -1004; waits up to 500 ms for service and headset; no service -> -1006; no headset -> -1007.
- The HMD description is fetched synchronously from the service, eye geometry computed, tracking configured. **Everything
  (type, name, FOV, resolution, eye offsets, recommended texture sizes) is available when ovr_Create returns.** Nothing waits
  for the first swapchain. Only the graphics link and frame pacing start with the first swapchain.
- Eye offsets are live: ovr_GetRenderDesc re-reads the lens separation on every call (valid 50-80 mm, else 63.5 mm).

**ovr_GetHmdDesc** [O] 180058970, 18007e000, 180068300
- session NULL, no session in process: if a headset is present, a **temporary session is created and destroyed** to answer.
- no headset: all zero (Type 0 = none).
- **Compatibility presentation** (setting EnableRiftCompatibility, default on): Type is lowered by the *requested minor*:

| Requested minor | Real type above | Reported type | Reported ProductName |
|---|---|---|---|
| <= 36 | 14 | 14 (CV1) | "Oculus Rift CV1" |
| 37-42 | 16 | 16 (Rift S) | "Oculus Rift S" |
| 43-52 | 19 | 19 (Quest) | "Quest" |
| 53-75 / 76-89 / 90-91 | 20 / 22 / 23 | unchanged in HmdDesc; used internally | real name |

- Only Type and ProductName change. Resolution, refresh rate, FOV, Manufacturer, ids and serial stay those of the real headset.
- For minor < 17, DefaultEyeFov and MaxEyeFov are replaced by a second stored pair (Default = Max for each eye), the straight
  FOV. [O] 180150900: the four corners of the eye's FOV, as directions `(-left or right, up or -down, -1)`, are turned with the
  eye's own rotation and divided by their depth, which is never taken below 0.01. Up is the larger of the two upper corners, Down of the
  two lower, Left of the two left and Right of the two right ones: the smallest upright rectangle around the turned
  corners. Each eye is handled alone, and an eye without a turn keeps its normal FOV.
- FOV tangents are multiplied by two service settings (ClientFovTanAngleMultiplierX/Y) when non-zero.

**Trackers for a headset presented as CV1** [O] 180058c20, 180058c90, 18005a7c0, 180155bd0, 180155560
- ovr_GetTrackerCount = **always 3**
- ovr_GetTrackerDesc(0..3): FrustumHFov 1.7453293 (100 deg), VFov 1.2217306 (70 deg), near 0.4 m, far 2.5 m.
  Index 4 and above: all zero.
- ovr_GetTrackerPose(any index): flags 0x24 (connected + pose tracked). Real sensors are ignored. The pose is synthetic,
  level and sqrt(2) m from the tracking origin, and it **depends on the index** (18005a7c0 passes it on to 180155560):

| Index | Yaw | Position (x, y, z) | Orientation (x, y, z, w) |
|---|---|---|---|
| 0 | 45 deg | (-1, 0, -1) | (0, 0.382683, 0, 0.923880) |
| 1 | -45 deg | (1, 0, -1) | (0, -0.382683, 0, 0.923880) |
| every other value | 135 deg | (-1, 0, 1) | (0, 0.923880, 0, 0.382683) |

- The sensors stand still in the room. The table is the place around the service's room origin; the call gives it as seen
  from the app's current origin. So y differs by the eye height between the two origins, and recentering moves the poses.
  The absolute height: [U].
- sensor serial "Fake"
- otherwise: count of really connected sensors; Quest and Rift S normally 0.

**ovr_GetRenderDesc / GetRenderDesc2** [O] 180063500, 1800636a0, 180150d50
- GetRenderDesc is the old layout (offset only, 56 B); GetRenderDesc2 has the full eye pose (72 B).
- The old entry point calls the same function with the same arguments and only leaves the rotation out. The FOV in the answer is
  the one that the game passed, also with turned displays and for every minor.

## 5. Initialise, versions, errors

**ovr_Initialize** [O] 180057290
- params NULL or without ovrInit_RequestVersion -> -3002 (the SDK's own stub always adds it)
- requested minor > 210 -> -3002. **No lower limit**: any minor from 0 up is accepted.
- OS older than Windows 7 SP1 -> -3005; Remote Desktop session -> -3024
- already initialised: same minor or NULL params -> 0 and nothing happens (no reference count: one Shutdown ends it);
  different minor -> -3008
- a failed service connection is forgotten if the Debug flag, or the undocumented flag 2, is set: **the call returns 0**, and
  ovr_Create then gives -1006. All start rules: section 13.

**Every place where the requested minor changes behaviour:** the complete table is in section 13.

**Layers for minor < 25** [O] 18018af80: 8-byte header + body: EyeFov 0x90, EyeFovDepth 0xB0, Quad 0x40, EyeMatrix 0xF0,
Direct 0x30, Multires 0xD8, Cube 0x18 bytes. Other types, the cylinder among
them, are logged here and then fail the layer check with -1005 (section 10).

**Errors** [O] 180053db0, 180053730, 1800587d0
- Last error is **per thread** (keyed by thread id), stored whenever an error object is built. Success does not clear it.
- Before initialisation, and after a failed ovr_Initialize, ovr_GetLastErrorInfo returns one process-wide init error.
- Empty text -> "<unknown>". NULL argument is ignored.
- After an internal exception, the process is in a fatal state: calls return -7000 with the stored text.
- ovr_GetVersionString returns "1.210.0" here.

## 6. Haptics, layers, boundary, origin, stencil

**Descriptor** (chosen by the service plugin)

| | rate | bytes | QueueMin | SubmitMin | SubmitMax | Optimal |
|---|---|---|---|---|---|---|
| Rift Touch [O] RIFT 1800a7db0 | 320 | 1 | 6 | 1 | 256 | 20 |
| Quest via Link [O] RH 1807010b0 | 500; **320 for requested minor <= 36** | 1 | 11 | 1 | 25 | 25 |

**Constant vibration** [O] 18010a570, 18010a5d0, 18016eba0; RIFT 1800a7f00, 18033a830
- ovr_SetControllerVibration only stores the values and returns 0. **It takes effect at the next EndFrame/SubmitFrame.**
- At an EndFrame a waiting value is sent when at least 15 ms passed since the last send and it differs from the last sent
  value or 1 s passed. **Sending clears the "waiting" mark, and only the next Set puts it back.** So one Set is one pulse of
  at most 2.5 s. A game that sets the same value in every frame is re-sent every 1 s and vibrates on.
  LTouch+RTouch in one Set -> -1005.
- The service clears the stored values of all clients when the app with VR focus changes (section 11).
- The 2.5 s limit is part of the public documentation of the function. It is in neither the DLL nor the host code read in
  Rift.dll, so where it is enforced is not known; probably in the controller firmware. [I]
- CV1 Touch mapping: frequency <= 0 off; 0 < f < 0.5 -> 160 Hz; f >= 0.5 -> 320 Hz; amplitude rounded to 0..255, clamped.
- The service ignores vibration calls from a process without VR focus and input focus (unless Invisible). SRV 140071d70

**Buffered vibration** [O] 180147860; RIFT 18033a910, 180251530, 180339650
- one hand only, else -1005; NULL buffer or samples -> -1005; more than 256 samples -> -1005
- synchronous IPC. Queue holds 256 samples per hand; the whole submission is rejected if it does not fit.
- rejected, controller missing or no VR and input focus (unless Invisible) -> ovrSuccess_DeviceUnavailable (1002), a success code
- **constant vibration empties the sample queue**; a submitted buffer does not cancel a stored constant value
- GetControllerVibrationState: RemainingQueueSpace / SamplesQueued from the same 256-sample queue; NULL -> -1005

**Layers** [O] 180172a40, 180171f00, 1801a13a0
- Left/only colour texture NULL -> **-1005**, whole frame rejected. Right-eye texture NULL -> the left one is used.
- EyeFovDepth without depth texture -> -1005
- swapchain never committed -> -6002 (TextureSwapChainInvalid)
- NULL pointer in the layer list, or type outside 1..13 -> that slot is empty, no error; types 4, 11 and 13 -> -1005
- a quad without any eye layer is accepted; no special case exists
- ShowOnlyInLeftEye with ShowOnlyInRightEye -> -1005; negative colour scale -> -1005
- Cylinder: aspect, radius > 0, angle in (0, 2 pi), else -1005; Cube with origin-bottom-left -> -1005
- Origin-bottom-left and head-locked flags are passed to the service per layer; world-locked poses are converted with the
  origin in force at submit time.
- **Viewport of zero size:** passed through unchanged by the client. The compositor draws nothing for that layer, and the call
  succeeds. No rule makes zero mean the whole texture.
- ovr_CommitTextureSwapChain with all images still in use -> -6001 (TextureSwapChainFull)
- The order of the checks and what each layer shows: section 10.

**Boundary** [O] 18005c610, 180161aa0, 18005b5b0, 180161b80
- bad session -1002; bad type or both outputs NULL -> -1005; no boundary configured -> ovrSuccess_BoundaryInvalid (1001)
- count is always written when its pointer is given; points are in the order the service stores them, converted to the
  app's current origin (yaw and position), y relative to the floor. The public header says clockwise.
- TestBoundary: none of the asked devices usable -> 1002; IsTriggering when distance <= 0.25 m; with several devices the
  nearest result wins. The distance is signed: negative outside. The **head's** position-valid flag decides for all devices.
- Dimensions = max - min per axis of the stored box, not turned with the app's yaw
- Walls, closest point and the other calls: section 11.

**Tracking origin** [O] 18016e310, 180153b40, 180154040
- Only yaw and position are kept; pitch and roll are removed.
- Looking direction within 20 degrees of straight up/down is refused: Recenter -> -1011, Specify -> -1005.
- One call updates **both** origins. For floor level the previous height is kept.
- The new origin is the levelled eye point: where the point between the eyes would be if the player looked straight ahead. The
  neck joint is only a step of the calculation (section 11).
- Both calls also clear ShouldRecenter.

**FOV stencil** [O] 1801830a0
- Two-step use: UsedVertexCount and UsedIndexCount are always filled; missing buffers or zero counts -> counts only, success.
- Buffer too small, bad eye, bad type -> -1005. A headset without a mask is a success with full-square shapes.
- Details: section 10.

## 7. Exports

129 exports by name, identical in the 32- and 64-bit DLL. Full list: ../exp64.txt. IMPL additionally exports OpenXR loader entry points
and plugin factories, which games do not import.

Exported but not in the public 1.64 headers:
ovr_ConfigureTracking, ovr_EnableHybridRaycast, ovr_GetControllerPositionUncertainty, ovr_GetCurrentHandInputState, ovr_GetEnabledCaps,
ovr_GetHandMesh, ovr_GetHandPose, ovr_GetHandSkeleton, ovr_GetHybridInputFocus, ovr_GetRenderDesc2, ovr_GetTrackingStateWithSensorData,
ovr_GetViewportStencil, ovr_HideDesktopWindow, ovr_InitDesktopWindow, ovr_Lookup, ovr_QueryDistortion, ovr_ReportClientInfo,
ovr_ReportCompilerInfo, ovr_SetEnabledCaps, ovr_ShowAvatarHands, ovr_ShowDesktopWindow, ovr_ShowKeyboard, ovr_SubmitFrame2

Relevant to old and normal games: ovr_ConfigureTracking, ovr_GetEnabledCaps, ovr_SetEnabledCaps, ovr_GetTrackingCaps (pre-1.17 SDKs),
ovr_GetRenderDesc2 and ovr_SubmitFrame2 (used by the SDK stub since the eye-pose change), ovr_GetTrackingStateWithSensorData,
ovr_Lookup, ovr_ReportClientInfo, and the misspelt ovr_SetSynchonizationQueueVk kept as an alias.
Also exported although normally compiled into the game: ovr_Detect, ovr_GetEyePoses, ovr_CalcEyePoses, ovrMatrix4f_Projection,
ovrMatrix4f_OrthoSubProjection, ovrPosef_FlipHandedness, ovrTimewarpProjectionDesc_FromProjection, ovr_ReadWavFromBuffer,
ovr_GenHapticsFromAudioData, ovr_ReleaseAudioChannelData, ovr_ReleaseHapticsClip. Revive has none of these eleven.

## 8. Only a real machine can answer
- IsVisible sequence and delay around the first frame; delay of HasInputFocus and ShouldQuit
- real numbers from frame pacing (start offset, jitter, behaviour when the app is not visible)
- head pose on tracking loss; which part of the system enforces the documented 2.5 s vibration limit
- which candidate it was in Dance Central VR and AirMech (needs the games)

## 9. Textures, render description, device poses, trace messages

Read in the code of IMPL, not measured on a running system.

**Texture descriptions, D3D11** [O] 1801b2970, 1801ac910
- The other graphics APIs use the same checks; section 12 has what they add.
- Texture types 3 (window) and 4 (camera) -> **-1025**, before the session is looked at. [O] 18005d380, 18005e4e0, 180060b00
- Checks, in order; each gives -1005 unless noted:
  1. any other unknown texture type
  2. width or height equal to 0
  3. AllowGenerateMips without RenderTarget
  4. BC format with a bind flag; BC format with more than 1 sample
  5. DX_Typeless with R11G11B10 or B8G8R8
  6. 2D array size outside 1..=2048; for a cube, array size not a multiple of 6 in 6..=2048, or samples other than 1
  7. more than 8 samples
  8. formats 1-3 (B5G6R5, B5G5R5A1, B4G4R4A4)
  9. DepthStencil with a format that is not a depth format -> **-3000**
  10. DepthStencil together with RenderTarget
  11. AutoGenerateMips with a BC format, then with DepthStencil
- ProtectedContent without HDCP -> **-6005**.
- The mip count is passed to CreateTexture2D unchanged, so 0 means a full mip chain. Negative sizes, a sample count below 1
  and a negative mip count have no check of their own; they fail in CreateTexture2D.
- A failed CreateTexture2D -> -3000.
- Every texture can be bound as a shader resource. Render target, unordered access and depth-stencil are added only when
  asked for.
- With bind flag DepthStencil the texture is **always typeless**, with or without DX_Typeless, so a depth view with a NULL
  description fails:

| LibOVR format | Texture (DXGI) |
|---|---|
| D16_UNORM | R16_TYPELESS (53) |
| D24_UNORM_S8_UINT | R24G8_TYPELESS (44) |
| D32_FLOAT | R32_TYPELESS (39) |
| D32_FLOAT_S8X24_UINT | R32G8X24_TYPELESS (19) |

**ovr_GetTextureSwapChainBufferDX** [O] 18005e030 -> 18019b0a0. Checks, in order:
1. NULL output -> -1005
2. the output is set to NULL
3. NULL chain -> -1005
4. bad session -> -1002
5. no compositor object yet -> -1004
6. index -1 is replaced by the current index; any other index outside 0..length-1 -> -1005
7. QueryInterface with the game's IID; a failure -> -1005

**Length, current index, description, commit, destroy** [O] 180061ba0, 180061dc0, 180062080, 180062240, 180062490

| Export | Checks, in order |
|---|---|
| ovr_GetTextureSwapChainLength | NULL output -> -1005; output = 0; NULL chain -> -1005; bad session -> -1002 |
| ovr_GetTextureSwapChainCurrentIndex | as above, then no compositor object -> -1004 |
| ovr_GetTextureSwapChainDesc | NULL output -> -1005; NULL chain -> -1005; bad session -> -1002. The output is written only on success. |
| ovr_CommitTextureSwapChain | NULL chain -> -1005; bad session -> -1002; no compositor object -> -1004 |
| ovr_DestroyTextureSwapChain | NULL chain or bad session: nothing happens |

The chain handle is a pointer that the runtime follows. A handle that was already destroyed is not detected.

**Render description** [O] 180150d50, 180283bc0, 1800636a0
- The eye number is copied to the result as it is. 0 means the left eye, **every other value the right eye**.
- Viewport: the stored size of that eye, y = 0, x = 0 for the left eye and the left eye's width for the right eye. It does not
  depend on the FOV that the game passes.
- PixelsPerTanAngleAtCenter: **one pair for both eyes**.
- Bad session -> all-zero struct.

**Velocities** [O] 180158cc0, 1801592b0
- Linear velocity and linear acceleration are turned into the axes of the tracking origin.
- **Angular velocity and angular acceleration stay along the axes of the device itself.** Prediction therefore multiplies the
  turn on the right side of the orientation.

**ovr_GetDevicePoses** [O] 18005a370 -> 1801705c0 -> 180154e10
- Bad session -> -1002, then NULL output -> -1005, then a count outside 1..=7 -> -1005. A count of 0 is an error too. The
  type list is read without a NULL check.
- All outputs are first filled with the identity pose and zero velocities. Then each device is handled alone:

| Device | Pose | Result |
|---|---|---|
| connected | its pose | 0 |
| not connected (also the objects 0x10 to 0x80) | identity | 1002 (DeviceUnavailable, a success code) |
| unknown type | identity | -1005 |

- Result of the call: the last error; without an error the first success code that is not 0; else 0.
- No input focus, for apps without ovrInit_FocusAware/Invisible: the hands stay identity and count as 0, not 1002. The head also
  stays identity when a policy bit of the process says so. The bit starts at 0 and only the Meta desktop app can set it, so
  normally the head keeps its real pose. ovr_GetTrackingState has a bit of its own with the same start value and sender.

**Enabled caps and tracking origin** [O] 1801709b0, 180059f70
- ovr_SetEnabledCaps keeps only `caps & 0x3400`.
- ovr_SetTrackingOriginType: an origin above 1 -> -1005.

**ovr_TraceMessage** [O] 180066e90, 180072b70
- NULL, or a text of 1024 bytes or more -> -1. Otherwise the length of the text in bytes.
- The text goes only to Windows event tracing. It does **not** reach the log callback, although the public header says so.

**Log callback of ovr_Initialize** [O] 180057290, 18013a7c0
- It receives the runtime's own log lines. Thread, levels and the end of the calls: section 13.

**NULL layer list with a count above 0** [O] 180062b00, 180171f00
- There is no check. The first entry is read through the NULL pointer, so the game crashes.

## 10. The picture: layers, compositor, mirror, stencil

Read in the code of IMPL and SRV and in the compositor's shader (file offset 0x66b890 in SRV), not measured on a running system.

**Order of the layer checks** [O] 180172a40, 1801a13a0
- Layers are checked in list order and the first error is returned. Within one layer: type, left or only colour texture NULL
  (-1005), the type's own checks (-1005), then chains that were never committed (-6002) in the order colour left, colour right,
  depth left, depth right.
- Types 1, 2, 3, 5, 6 (Direct), 7, 8 and 10 are accepted. 4, 11 and 13 -> -1005. 9 and 12 are accepted but undocumented.
  0, negative numbers and numbers above 13 are an empty slot.
- Requested minor below 25: a cylinder -> -1005, because its short header form is unknown to the runtime. [O] 18018af80
- Cylinder: aspect not > 0, radius not > 0, angle not inside (0, 2 pi) -> -1005, in that order. NaN fails.
- More than 16 layers are cut without an error. A layer never survives from the frame before.

**Viewports** [O] SRV 140307850, shader 0x66b890. No layer type checks the viewport.
- Width or height zero or negative: the layer is not drawn, success. On one eye only: only that eye is empty.
- Partly outside the texture: the inner part is drawn, the rest is transparent black, and the geometry still follows the full
  rectangle. Wholly outside: nothing, success.
- Quad size 0 or NaN: nothing. Negative quad size: mirrored on that axis.
- A pixel is drawn only when `left < u < right` and `top < v < bottom`. All four comparisons are false for NaN, so a NaN
  anywhere in the geometry draws nothing.
- All flat layers fade over the outer 0.2 % of the viewport on each side: colour and alpha are multiplied by
  `saturate(500 * relative distance to the edge)`.

**Blending** [O] shader 0x66b890
- `result = layer.rgb + below.rgb * (1 - layer.a)` for every type, eye layers and cube included. Colour is clamped to 0..1 first.
- The background is black and the final alpha is not used. BGRX samples alpha 1.
- Slot 0 is at the bottom. Empty slots are skipped.

**Origin-bottom-left** [O] SRV 1402e7b20, 140304950
- The viewport stays in picture coordinates (y from the top of the picture) and the sample row is mirrored over the whole
  texture: `v_texture = 1 - v_picture`. A viewport `y, h` therefore reads the memory rows `H-y-h .. H-y`, bottom row first.
- EyeMatrix: only the viewport is mirrored. The matrix gives texture coordinates as they are.
- Cylinder with a partial viewport uses an offset that does not match its limits, so only the overlap shows. [O] SRV 140308160

**Head-locked layers and eye offsets**
- A head-locked pose is relative to the point between the eyes, without reprojection. Each eye still uses its own eye offset.
  Eye layers use only the orientation of the render pose.
- Quad, cylinder and EyeMatrix use the **position** in `ovrViewScaleDesc.HmdToEyePose` of the frame, so two equal positions give a
  mono panel. The rotation in it is ignored: the runtime always puts in its own two eye rotations. [O] 180062d10
  NULL means the runtime's own eye poses. `HmdSpaceToWorldScaleInMeters` is used only in the depth conversion.

**Rotations of layer poses** [O] 1801726d0
- For a layer that is not head-locked the rotation is normalised. A NaN stays a NaN, and the layer then draws nothing. A zero
  rotation stays zero; what the compositor makes of it: [U].
- The pose of a head-locked layer is passed on as it is.

**Geometry**
- EyeFov, EyeFovDepth, Multires: only rotation is reprojected. The position of the render pose does not move the picture.
- EyeMatrix: `P = M * (tan right, tan down, 1, 1)` after the rotation, first three rows, by rows. `u = P.x/P.z` and
  `v = P.y/P.z` are fractions of the whole texture. The viewport only cuts.
- Quad: centre at the pose, width along +X, height along +Y, upright from +Z, visible and mirrored from behind.
- Cylinder: axis +Y through the pose, picture centre at -Z, u grows towards +X, height = radius * angle / aspect. The far
  crossing of the ray is used, so only the inside is visible.
- Cube: the direction in the cube's axes (x right, y up, z back) goes unchanged into the D3D cube sampler, so straight ahead
  is face 5. The remark in the public header ("+X face is left") does not match the code. Not yet confirmed by eye.
- Direct: the viewport is copied to that eye's half of the already distorted picture.

**Depth** [O] SRV 140305e30, 140308530
- `z = P23 / (P32 * d - P22)`, distance = -z in metres, multiplied by the world scale [I]. Distances are cut at 100 m with
  `min(distance / 100, 1)`.
- **A ProjectionDesc of zeros counts as 100 m away.** The division is 0/0 = NaN, and D3D's `min(NaN, 1)` is 1 (shader
  0x66b890, `min r0.x, r4.y, l(1)`). The scene then hides no panel. When only P23 is 0, the distance is a real 0 and the scene
  hides every panel.
- The depth texture uses the colour viewport divided by its own size. Right depth texture NULL: the left one is used. A colour
  chain as depth: its red channel.
- A depth texture with several samples per pixel: one sample is read, number `SampleCount / 2`. [O] shaders of IMPL at the file
  offsets 0x4981e0 and 0x498510

| Layers in the frame | Rule |
|---|---|
| at least one EyeFovDepth | A layer pixel shows only when it is not farther than the nearest depth so far. Only pixels with alpha above 0.5 write depth. EyeFov, EyeMatrix and cube are never hidden and write nothing. Head-locked quads and cylinders are always in front and write depth 0. |
| EyeFov, but no EyeFovDepth | plain painter's order |
| neither type 1 nor type 2 | quads and cylinders are depth-tested among themselves |

**Multires** [O] SRV 14030b650
- Any layout except 1 is an EyeFov layer. Nobody checks that the extension was enabled.
- Layout 1, with clip coordinates x, y in -1..1 (y up):

```
w  = 1 + |x| * (x<0 ? WarpLeft : WarpRight) + |y| * (y<0 ? WarpDown : WarpUp)
x' = x / w
y' = y / w
texel x = Viewport.x + SizeLeft + x' * (x<0 ? (1+WarpLeft)*SizeLeft : (1+WarpRight)*SizeRight)
texel y = Viewport.y + SizeUp   - y' * (y<0 ? (1+WarpDown)*SizeDown : (1+WarpUp)*SizeUp)
```

**Extension calls** [O] 18017a060, 18017a140
- ovr_IsExtensionSupported: NULL output -> -1005; bad session -> -1002; extension other than 0 -> -1005.
- ovr_EnableExtension: bad session -> -1002; extension other than 0 -> -1005.

**Sampling**
- HighQuality: 4x anisotropic, else trilinear. Mip bias -0.25. Border colour (0, 0, 0, 0).
- `_SRGB` formats are decoded. UNORM values are taken as linear light, so gamma content in a UNORM chain looks too bright.

**What a layer shows of a chain** [O] 1801ac910, 1801b2970
- Every layer shows slice 0 of an array for both eyes, and cube 0 of a cube array.
- AutoGenerateMips and MSAA colour: the compositor reads a private copy. It is made at EndFrame, not at commit, and only when
  the chain was committed since the last time.
- Depth: the compositor reads D16 and D32 without extra samples directly, except on AMD cards. Every other depth chain is
  copied into an R32_FLOAT texture first: with more than 1 sample, on AMD, and **D24S8 and D32S8 on every card**.
- A layer shows the newest image that is committed at EndFrame. A static image keeps index 0. A second commit after a frame used
  it -> -6001. [I]

**Second graphics device** [O] 1801a9720, 1801aa430
- One use count covers all chains and the mirror. Another device or API while the count is above 0 -> -1005.
- What is compared: D3D11 the IUnknown of the device; D3D12 the IUnknown of the **command queue**, not of its device; Vulkan the
  VkDevice handle; OpenGL nothing, so any context counts as the same.
- At 0 the next creation may use any device. Until then calls that need the compositor give -1004.

**Mirror texture** [O] 18019a890, 1801ae9d0, SRV 140311430, 1402fb640
- Create: output, device or description NULL -> -1005; bad session -> -1002; device rule -> -1005; a mirror exists -> -3008;
  typeless with an impossible format -> -1005; any misc flag except DX_Typeless -> -1005; texture failure (size 0, BC, depth)
  -> -3000.
- `ovr_CreateMirrorTextureDX` ignores the options field and uses 0x01.

| Option | Picture |
|---|---|
| 0 | both eyes flat, left half and right half |
| 0x01 | the lens-distorted picture. Together with 0x40 it succeeds, although the header says -1005. |
| 0x02, 0x04 | the left or the right eye over the whole texture; both flags: black |
| 0x08, 0x10, 0x20 | adds system layers |
| 0x40 | the smaller of up/down and of left/right for both sides |
| other bits | ignored |

- Crop: always fill, never bars, never stretch. One axis of the FOV is cut and keeps its ratio of up:down or left:right.
- Flat mirrors are composed a second time with the current head pose and hold all app layers. When the app is not visible, the
  last picture stays.
- GetBuffer: NULL output -> -1005; NULL mirror -> -1005; bad session -> -1002; no compositor -> -1004; another handle -> -1005;
  QueryInterface failure -> **-3000**.
- Destroy ignores NULL, a bad session and a wrong handle.

**FOV stencil** [O] 1801830a0
- Bad session -> -1002; eye not 0 or 1 -> -1005; type above 3 -> -1005.
- Both Used counts are always written. An Alloc count of 0 or a NULL buffer: counts only, success.
- Vertex buffer too small -> -1005, nothing written. Index buffer too small -> -1005, vertices already written.
- Coordinates are 0..1 over the given FovPort, y down. Flag 1: y up.
- `HmdToEyeRotation` of the description is never read. The mesh belongs to the headset's own eye. [O] 180183fc0
- For another FovPort the mesh is rescaled by tangents. HiddenArea: points on the outer edge stay on the edge, and values are
  clamped to 0..1.

| Type | Shape | Without a mask (success) |
|---|---|---|
| 0 HiddenArea | triangle list without shared vertices, clockwise on screen | 3 equal vertices at (0, 0) |
| 1 VisibleArea | the same | two triangles over the square |
| 2 BorderLine | N points, 2N indices, closed | 5 points around the square |
| 3 VisibleRectangle | top-left, top-right, bottom-right, bottom-left; indices 0,1,2,0,2,3 | the full square |

- `ovr_GetViewportStencil` is the older name, with a description without the flags field. [O] 180074c20

## 11. Controls, vibration, sound, room, properties

Read in the code of IMPL, SRV and RIFT, not measured on a running system.

**ovr_GetInputState** [O] 18005a900, 18016f120, 18016f5a0. Checks and sizes: section 3. Then, in this order:
1. Type -1 (Active) is replaced by the last active type. There is none -> 1002.
2. The focus rule. An app without ovrInit_Invisible and without input focus gets **code 0** and zeros. ControllerType = the
   connected Touch bits when any Touch is connected, **whatever was asked for**; otherwise the asked type is echoed.
3. The type:

| Asked type | Result |
|---|---|
| 1, 2, 3 (Touch) | the connected ones of the asked hands, named in ControllerType; none -> 1002. The other hand's fields stay 0. |
| 0x10 (Xbox) | the pad, or 1002 |
| 4 (Remote) | buttons only, or 1002 |
| 0x20, 0x40 | code 0, type echoed, data only from tracked hands |
| **everything else, also 0, 7 and 0x13** | **-1005** |

- An app without ovrInit_Invisible and ovrInit_FocusAware can instead get 1002 without focus, and connected types 0, when the
  service has set a policy bit for its process. The bit starts at 0 and comes from the Meta desktop app. [O] 18010f420,
  18010f450, SRV 1400cf550. Which games get it: [U].
- TimeInSeconds is the time of the head's newest sensor sample, on the clock of ovr_GetTimeInSeconds. For the pad it is the
  time of its last change.

**Buttons and touches of Touch** [O] 18016f5a0, RIFT 18021cb90, 18021e100

| Hand | Buttons | Touches |
|---|---|---|
| right | A 1, B 2, RThumb 4 | A 1, B 2, RThumb 4, RThumbRest 8, RIndexTrigger 0x10, RIndexPointing 0x20, RThumbUp 0x40 |
| left | X 0x100, Y 0x200, LThumb 0x400, Enter 0x100000 (menu) | the same, shifted left by 8 bits |

- **Triggers never set a button.** Shoulders, Back and the D-pad are never set for Touch, and Home is hidden from games.
- Every sensor has a "touch" and a lower "near" limit. Pointing: the trigger finger is not even near. ThumbUp: none of
  A/X, B/Y, stick and thumb rest is near. A hovering finger ends the gesture without setting a touch bit.
- A disconnected hand has neither gesture.

**Analogue values of Touch** [O] RIFT 18019e880, 18019ef90, 18019e340
- Trigger pull p in 0..1: Raw = p, NoDeadzone = smoothed p, the plain field = smoothed `clamp01((p - 0.025) / 0.925)`.
- Stick v, r = length(v), d = 0.05 (more when the calibration says so): r < d -> 0. Else `r2 = min(r, 0.975) / 0.975` and
  the result is `v / r2 * (r2 - d) / (1 - d)`, with each axis cut to -1..1. There is no limit to the unit circle.
- ThumbstickRaw = v; ThumbstickNoDeadzone = smoothed v. X is positive to the right, Y upwards.
- The smoothing is the published "1 euro" filter at 500 Hz. Raw fields skip it.

**Xbox pad** [O] SRV 140299880, 14029b0a0
- Stick axis: Raw and NoDeadzone `(v + 32768) / 32767.5 - 1`. Plain field: 0 for |v| < 9000, else `(|v| - 9000) / 23767` with
  the sign of v, per axis.
- Trigger: Raw and NoDeadzone `v / 255`. Plain field: `(v - 30) / 225`, 0 below 30. HandTrigger stays 0.
- A 1, B 2, X 0x100, Y 0x200; up, down, left, right 0x10000, 0x20000, 0x40000, 0x80000; Start = Enter 0x100000, View = Back
  0x200000; shoulders 8 (right) and 0x800 (left); stick press 4 and 0x400.

**Active controller** [O] SRV 14028e400, 14028e620, 14028e700, RIFT 18021cb90
- One value for the whole service. A pad or Remote **button** makes that type active; sticks and triggers do not.
- A Touch hand becomes active by a button, by a trigger or stick above 0.5, or after 150 samples (0.3 s) of touch. It goes idle
  after 500 samples (1 s) without touch, or when it is disconnected. Both hands active: 3.

**ovr_GetConnectedControllerTypes** [O] 18005ac70, 18016fad0
- LTouch 1, RTouch 2, Remote 4, Xbox 0x10, from the same shared memory. Bad session -> 0.
- No focus rule, except the policy bit above. The answer is right already after ovr_Create. A sleeping Touch counts as not
  connected. [I]

**Hand pose compared with OpenXR** [O] 1801ca370, 180308d80, 1802b4b60
- LibOVR gives the tracked pose of the controller model without an offset of its own. Meta's OpenXR runtime is in the same DLL and builds its
  poses on it, equal for both hands:

| OpenXR pose, seen from the LibOVR hand (x right, y up, z back) | Rotation | Position in m |
|---|---|---|
| aim | none | (0, 0, -0.055) |
| grip | +60 deg about +X | (0, -0.03, 0.04) |

- Turned round: **LibOVR hand = aim * {no rotation, (0, 0, +0.055)}**. -Z is the pointing direction, and the origin lies
  5.5 cm behind the aim point.
- Whether another runtime's aim points the same way as Meta's: [U].

**Constant vibration**, in addition to section 6 [O] 18010a570, 18010a5d0, 18010f1a0; SRV 1400698f0, 140088090
- Set: bad session -1002; both hands in one call -1005; else 0, also for type 0, for the Remote, without focus and for a
  missing controller. Values are kept only for LTouch, RTouch and Xbox.
- When the app with VR focus changes, the stored value becomes 0, nothing waits any more, and the last sent value is forgotten,
  so the next Set is always sent.
- Pad motors [O] SRV 14029b8f0, 1402993b0: `s = clamp01(ln(4 f) / ln 4)`, left `sqrt((1 - s) a)`, right `sqrt(s a)`, times 65535.
  An amplitude not above 0 stops both.

**Samples** [O] 180147860, 18016ece0; SRV 140071e20, 140071f30; RIFT 18033a910, 18033bb40, 18033b7c0, 180251530
- Submit, in order: session -1002; not exactly one hand -1005, which covers the pad; NULL buffer or samples -1005; more than 256 -1005.
  SubmitMode is not checked. Then **1002** without VR and input focus (unless ovrInit_Invisible), without the
  controller, for a count <= 0, or without room. Nothing of a refused buffer is kept.
- First in, first out. Playback starts at once, 320 samples per second, and is quiet when the queue is dry. There is no loop.
- The host queue holds 256 samples; up to 236 more wait on the controller. RemainingQueueSpace = free places of the host queue.
  SamplesQueued = both together, so it can be above 256. Without focus or controller both are 0, with 1002.
- ovr_GetTouchHapticsDesc [O] 18005ad30, 1801474a0: zeros for a bad session and for every type except LTouch and RTouch. It does
  not ask for focus or for a connected controller.
- ovr_GetControllerPositionUncertainty [O] 18016f9b0: NULL -> -1005; the output becomes 0; no usable device -> 1002; else the
  uncertainty in metres.

**Clips** [O] 18003d740, 18003dbd0, 18003dd40, 18003dd70
- ovr_ReadWavFromBuffer: NULL or a size below 45 -> -1005. Only the plain 44-byte header is known (RIFF at 0, WAVE at 8, "fmt "
  at 12, "data" at 36), else -1015. Format 1 (integer) or 3 (float), 1 or 2 channels, 8, 16 or 32 bits, else -1009.
- 8 bit `v / 255 * 2 - 1`, 16 bit `v / 32767`, 32 bit `v / 2^31`, float unchanged; the low end is cut at -1. In stereo
  channel 1 is the right one and every other number the left one. **The data size in the header is not compared with the buffer size.**
- ovr_GenHapticsFromAudioData: NULL, mode other than 0, frequency or count below 1, or NULL samples -> -1005. The clip has
  `ceil(count / (frequency / 320))` bytes; byte i = `min(255, round(|sample[floor(i * frequency / 320)]| * 255))`.
- The release functions zero the struct and ignore NULL and empty structs.

**Recentering**, in addition to section 6 [O] 18016e310, 180153b40, 180154040, 180148c40, 180181ad0
- With `e = (0, 0.075, -0.0805)` from the profile, the head pose (p, R) and R_yaw = its heading:
  `origin = p - R * e + R_yaw * e`, turned by the yaw only. For a level head that is exactly the head position.
- Recenter takes the newest head sample without prediction. Specify reads the given pose in the **current** origin and uses the same formula.
- EyeLevel takes x, y and z. FloorLevel takes x and z and keeps its height. A refused direction changes nothing.
- `CalibratedOrigin` = the service's origin seen from the app's current origin: identity until the app recenters, then the
  inverse of the change.
- Recentering in the system menu moves the service's origin and drops the app's own. [O] SRV 1400d4e60, 140087bb0; IMPL
  18016d650, 180155ea0
- The Meta desktop app can set ShouldRecenter for one process through the service. [O] SRV 1400d39f0, 140089eb0. The runtime
  itself never does, and the start value is 0. When the app does it: [U].

**Boundary**, in addition to section 6 [O] 180161610, 180161e00, 180162e30, 180163060, 1801640e0, 1801626c0
- The type must be 1 (outer) or 0x100 (play area), else -1005. Without a boundary: 1001, and Geometry sets the count to 0.
  Points are made clockwise as seen from above when they are loaded.
- The walls stand on the polygon's edges, from the floor to 2.5 m. ClosestDistance is the 3D distance to the nearest wall,
  **negative outside**, so a point outside always triggers. The closest point has the height of the tested point, limited to
  0..2.5 m. The normal is horizontal and points into the room.
- TestBoundary counts a hand only when it belongs to the active controller type. TestBoundaryPoint: NULL point or result -> -1005.
- GetBoundaryVisible: true after a Request, else true when a device is within 0.25 m of the outer boundary. The user's setting
  "off" wins over both.
- Set and ResetBoundaryLookAndFeel do nothing. A bad session gives -1002, a NULL argument -1005, no boundary 1001.

**Properties** [O] 180063900, 180063cc0, 1800640a0, 180064440, 180064820, 180064bd0, 180064fc0, 180065420, 180065900,
180065f20, 180104450; tables 180176df0 and SRV 140081390
- A getter returns the game's default for a NULL name (silently) and for an unknown key or a key of another type (last error
  -1005). A setter returns 1 only for a writable key of its type, else 0 with -1005.
- GetFloatArray returns how many floats it wrote: the smaller of the property's length and the capacity. Unknown: 0, output untouched.
- GetString returns a copy that belongs to the thread and lasts until its next call. Keys are case-sensitive and cut at 63 characters. The
  prefix `server:` asks the service directly. A bad session is not an error by itself.

| Kind | Read and write | Read only |
|---|---|---|
| Int | PerfHudMode, PerfHudModeAll, LayerHudMode, LayerHudCurrentLayer, DebugHudStereoMode: 0 | TextureSwapChainDepth [U], TrackingTrackerCountForHmd [U], EyeReliefDial 0 or 10 |
| Bool | LayerHudShowAll, DebugHudStereoGuideInfoEnable, QueueAheadEnabled: service settings | HSWVisible and CustomEyeRender false; UseFovStencil, PlayspaceIs360, ForceMipGenOnAllLayers: service settings |
| Float | ClientFovTanAngleMultiplierX and Y, PixelsPerDisplayPixelOverride: 0 = not set | PlayerHeight 1.778, EyeHeight 1.675, IPD 0.064 (default profile); LensSeparation = distance of the eye offsets; VsyncToNextVsync = 1 / refresh rate; PixelPersistence from the panel; CpuStartToGpuEndSeconds 0 before frames; AdaptiveGpuPerformanceScale 1; PixelsPerDisplayPixel 0 |
| Floats | DebugHudStereoGuideSize2f, Position3f, YawPitchRoll3f, Color4f (all four names start with DebugHudStereoGuide), DistortionClearColor (4) | NeckEyeDistance {0.0805, 0.075}; EyeToNoseDist {0.032, 0.032}; NeckModelVector3f {0, 0.075, -0.0805}; EyeLevelCenteredFromWorld and FloorLevelCenteredFromWorld, 7 values each; MaxEyeToPlateDist, ScreenSize (2) and DK2Latency [U] |
| Text | | Gender "Unknown". User and Name are unknown keys in 210. |

**Sound devices** [O] 180067760, 180067480, 180067ce0, 180067a40, 180068140, 180067f80, 18010f130
- The service sends one output and one input device with name, endpoint id and GUID. The Meta desktop app chooses them; the DLL
  lists no devices itself. Only ovr_Initialize is needed, no session. **The output pointer is not checked for NULL.**
- GuidStr is the endpoint id, at most 128 characters with its end. Guid is the GUID of the endpoint as DirectSound lists it. [I]
- WaveId is the first waveOut or waveIn device whose name (at most 31 characters) is contained in the device's full name. No
  match: 0xFFFFFFFF and **code 0**.
- No device: **-2001** for all six. The GUID is zeroed, the string is emptied and the wave id is untouched.

**Formulas that games usually have built in** [O] 18003d300, 18003d3c0, 18003d410, 18003d490, 18003d660, 18003d6f0
- The public utility sources describe the same formulas. None depends on the requested minor. Entries that are not named are 0.
- ovrMatrix4f_Projection, with h = 1 for left-handed (flag 1), else -1: M00 = 2/(L+R), M02 = h(L-R)/(L+R), M11 = 2/(U+D),
  M12 = h(D-U)/(U+D), M32 = h. Flag 2 reverses the depth range; flag 4 (far plane at infinity) counts only together with flag 2.

| Case | M22 | M23 |
|---|---|---|
| D3D | -h f/(n-f) | f n/(n-f) |
| D3D, reversed | h n/(n-f) | -f n/(n-f) |
| D3D, reversed, infinite | 0 | n |
| OpenGL (flag 8) | -h (n+f)/(n-f) | 2 f n/(n-f) |
| OpenGL, reversed | h (n+f)/(n-f) | -2 f n/(n-f) |
| OpenGL, reversed, infinite | -h | 2 n |

- ovrTimewarpProjectionDesc_FromProjection: {P22, P23, P32}; with flag 8 {(P22 + P32)/2, P23/2, P32}.
- ovrMatrix4f_OrthoSubProjection: M00 = P00 sx, M03 = -P02 - eye_x/distance * P00, M11 = -P11 sy, M13 = -P12, M33 = 1.
- ovrPosef_FlipHandedness: orientation (-x, y, z, -w), position (-x, y, z). Input and output may be the same.
- ovr_CalcEyePoses: head orientation, and head position + R * offset. NULL offsets or outputs: nothing. ovr_GetEyePoses does
  it for the predicted time of the frame; its sample time is the current time.

**ovr_Detect** [O] 18003d280, SRV 140250900, 1402503e0
- The function and its copy in games open the event `OculusHMDConnected`. The event exists: the service runs. It is signalled
  within the timeout: a headset is there. Without the event the answer comes at once. 0 asks once, a negative number waits for ever.
- The service creates the event unsignalled, sets it while a headset is attached, and lets other users only wait on it.

**Small answers**

| Export | Answer |
|---|---|
| ovr_GetHmdColorDesc [O] 180058a50, 18016e850 | the value of the headset, also without a session; 2 on a CV1 [I] |
| ovr_SetClientColorDesc [O] 18016e860 | bad session -1002; NULL or a colour space above 8 -1005; else stored, 0 |
| ovr_GetExternalCameras [O] 1800663f0 | NULL count -1005; bad session -1002; the count is always set; no camera **-1017**; too little room -1016; NULL list -1005 |
| ovr_SetExternalCameraProperties [O] 1800669c0 | bad session -1002; NULL name -1005; name too long -1024; else sent to the service |
| ovr_GetCurrentHandInputState, GetHandPose, GetHandSkeleton, GetHandMesh [O] 18005b480 | **-1009** on every headset without Link, output untouched |
| ovr_InitDesktopWindow, ShowDesktopWindow, HideDesktopWindow, ShowKeyboard, ShowAvatarHands, EnableHybridRaycast, GetHybridInputFocus [O] 18007e350 | **-1006** without the undocumented init flag 0x80 |
| ovr_Lookup [O] 18014dd70 | a failure value for an unknown name or NULL; the list is normally empty |

## 12. Direct3D 12, OpenGL and Vulkan

Read in the code of IMPL and SRV and in the public SDK, not measured on a running system.

**Common to all** [O] 1801a6d80, 1801b2970, 1801ac910, 1801a9720
- Behind every API the runtime works with a D3D11 device. Description checks, chain length (3, or 1 for StaticImage), index rules,
  -6001 and -6002 therefore do not depend on the API.
- Which object may not change while a chain or mirror lives: section 10. After the last one is gone everything is released, and
  the next creation may use any API.
- A device on another adapter than the headset -> **-3009**. [O] SRV 14031cc90
- Commit only moves the index. Copies, MSAA resolves and mips wait until EndFrame or SubmitFrame and run on the game's queue or
  context, on the thread of that call. The game has to submit its drawing before EndFrame, not before the commit. [O, S]
- No export here looks at the requested minor version.

NULL arguments give -1005 in this order; a bad session comes after them with -1002:

| Export | Order |
|---|---|
| ovr_CreateTextureSwapChainDX | output, description, device |
| ovr_CreateTextureSwapChainGL, ovr_CreateMirrorTextureGL, ovr_CreateMirrorTextureWithOptionsGL | output, description |
| ovr_CreateTextureSwapChainVk, ovr_CreateMirrorTextureWithOptionsVk | **device**, output, description |
| all buffer functions | output, chain or mirror |

The output becomes NULL or 0 as soon as it is known to be there.

**Buffer function of another API** [O] 18019b0a0, 18019ca40, 1801a06f0
- The DX function on a GL or Vulkan chain succeeds for D3D11 interfaces and returns the hidden texture, which the game cannot use.
- The GL or Vulkan function on a chain of another API reads an empty list and crashes. [I]
- The GL or Vulkan function on a mirror of another API -> -1005.

### Direct3D 12

**Queue** [O] 1801b2ce0, 1801a9720
- The pointer is asked for ID3D11Device, then for ID3D12CommandQueue. An object with neither, such as an ID3D12Device -> -1005.
- A COMPUTE or COPY queue -> **-3006**, because the runtime builds D3D11On12 on it. [I]

**Textures and states** [O] 1801ac910, 180199f30, 1801ad5a1
- The game gets shared D3D11 textures, opened in D3D12. A failed opening -> -3000.
- Contract: chains are handed over in PIXEL_SHADER_RESOURCE and must be back in it; the mirror is in RENDER_TARGET. [O, S]
- In fact these textures have simultaneous access. They start in COMMON and return to it after each ExecuteCommandLists, so a
  game that leaves another state also works. [I]
- Depth is always typeless. R11G11B10 passes without a check of its own, although the header calls it unsupported.
- ovr_GetTextureSwapChainBufferDX and the one for the mirror are a plain QueryInterface. A refused interface -> -1005 for a chain,
  -3000 for the mirror. ID3D11Texture2D of a D3D12 chain is refused.

**Order on the GPU** [O] 1802a0970, 1801a0950, 1801b2fd0
- EndFrame signals a fence on the game's queue. Failure -> -1006.
- Destroy blocks the CPU until the queue has finished everything that was executed on it. Recorded but unexecuted work is not
  covered.

### OpenGL

**Context** [O] 18019b360, 1801b8a10, 1801bb480
- The runtime never makes or switches a context. Creation, EndFrame and destruction use the one that is current on the calling
  thread. Length, index, description and buffer need none.
- No context at the first creation: the runtime crashes. [I]

**Description** [O] 18019b360, 180062080
- Only for type 2D, and before the device rule, these give -1005: a bind flag other than RenderTarget or DepthStencil; DX_Typeless;
  formats 7, 8 and 9 (BGRA sRGB, BGRX, BGRX sRGB). BGRA UNORM (6) passes.
- For a depth format the description is rewritten: MiscFlags keeps only DX_Typeless, BindFlags becomes DepthStencil.
  ovr_GetTextureSwapChainDesc returns the new values.
- Colour with BindFlags 0 is legal and can be rendered to. [S]
- With AutoGenerateMips the game's texture has the levels of the description. The runtime fills them on its own side.

| Texture | Target |
|---|---|
| 2D; the mirror | 0x0DE1 |
| 2D array | 0x8C1A |
| 2D with more samples | 0x9100 |
| 2D array with more samples | 0x9102 |
| cube | 0x8513 |
| cube array | 0x9009 |

**Picture and mirror** [O] 18019c480, 18005e9d0
- Nothing is flipped for the game. It has to set ovrLayerFlag_TextureOriginAtBottomLeft itself.
- The first row of the mirror is the top one, so the game flips it when it draws it. [S]
- The mirror does not have the checks that only OpenGL chains have: DX_Typeless and BGRA sRGB pass.
- ovr_CreateMirrorTextureGL always uses PostDistortion, like the DX call without options.

**AMD cards** [O] 1802a5c80, 1802a61b0, 1802a68b0
- MSAA and depth chains with one slice are plain GL textures that are copied at commit. ovr_GetTextureSwapChainDesc then reports
  1 sample, and D32_FLOAT for depth. RGBA16F with samples loses its alpha, D32S8 its stencil.
- The GL state that these copies change is not restored.

### Vulkan

**Extension lists** [O] 18005fb90, 18005fc90, 18007c2a0
- Instance, 184 characters:

```
VK_KHR_surface VK_KHR_external_memory_capabilities VK_KHR_win32_surface VK_KHR_external_fence_capabilities VK_KHR_external_semaphore_capabilities VK_KHR_get_physical_device_properties2
```

- Device, 236 characters:

```
VK_KHR_swapchain VK_KHR_external_memory VK_KHR_external_memory_win32 VK_KHR_external_fence VK_KHR_external_fence_win32 VK_KHR_external_semaphore VK_KHR_external_semaphore_win32 VK_KHR_get_memory_requirements2 VK_KHR_dedicated_allocation
```

- Both work without a session and without ovr_Initialize. The instance list ignores the LUID. The device list wants the LUID of a
  DXGI adapter, else -1005; a failure of DXGI -> -1009. This check comes first. Then:

| Names | Size pointer | Result |
|---|---|---|
| any | NULL | -1005 |
| NULL | valid | size = length + 1, success |
| valid | value too small | size = length + 1, **-1016**, text untouched |
| valid | value large enough | text with its zero byte, size = length + 1, success |

**ovr_GetSessionPhysicalDeviceVk** [O] 180060130, 18019ce70. Checks, in order:
1. NULL instance, then NULL output -> -1005
2. the output is set to NULL
3. bad session -> -1002
4. a different instance from the one that this session already used -> **-3008**
5. Vulkan or one of its functions is missing -> **-3025**
6. the first device with the LUID of the **argument** is returned; none -> **-1010**

Without this call the first chain or mirror gives -3025.

**ovr_SetSynchronizationQueueVk**, also exported as ovr_SetSynchonizationQueueVk [O] 1800607b0, 18007a4e0, 18019d3d0
- NULL queue -> -1005; bad session -> -1002; else the queue is only stored. It may change between frames, and it stays after the
  last chain is gone.
- Called before ovr_GetSessionPhysicalDeviceVk it crashes. [I]
- Without a queue a chain can still be made. EndFrame then gives **-3000** with a texture layer and **-1004** without one.
  [O] 180197950, 1802a0970
- The runtime cannot move the images of such a chain, so they stay in UNDEFINED and not in the layout of the table below.
  [O] 1801976d0. Setting the queue later does not change that: the game's own first barrier has to start from UNDEFINED. [I]
- The game must not use this queue on another thread during creation, destruction and EndFrame. Commit is not in that list, and
  neither is a queue that was set earlier.

**Images** [O] 180060b00, 18019d940, 1801b2f10

| Chain | Layout after creation and at EndFrame | Usage |
|---|---|---|
| colour | TRANSFER_SRC_OPTIMAL | 0x17 |
| depth | DEPTH_STENCIL_ATTACHMENT_OPTIMAL | 0x27 |
| BC | GENERAL | 0x07 |

- At EndFrame the runtime records a barrier on the sync queue for every image that a layer uses. The game records none for LibOVR.
- The mirror is made like a colour chain with one level, slice and sample. It starts in UNDEFINED, and the game moves it once to
  TRANSFER_SRC_OPTIMAL. [O 18019f760, S]
- sRGB formats have MUTABLE_FORMAT. `mipLevels` is the number in the description. Cubes lack CUBE_COMPATIBLE, so a cube view of
  them is not valid Vulkan.
- The driver is asked for every format; one that it cannot share -> **-1009**. Both BGRX formats become 24-bit colour, which no
  current card offers. AMD cards have no 24-bit depth in Vulkan. [I]
- A failed Vulkan call -> **-1015**. A failed creation gives the use count back.
- On AMD cards, chains with more samples and depth chains are private images, copied at commit, with a changed description as in
  OpenGL. [O] 1802a8020

**Destroy** [O] 1801a0950, 180197c60, 1801aa430
- It waits for the runtime's own last work on the image, not for the work of the game. Only the release of the last chain or
  mirror waits until the sync queue is idle, and the VkDevice must still exist then.

## 13. Changing and failing states

Read in the code of IMPL, SRV and RIFT, not measured on a running system. "Desktop app" is Meta's PC app. It was not part of
the material, so what each of its messages does is [O] and when it sends them is [U].

**Who changes the status** [O] handlers 1801109f0, copy 18016d9b0. The service overwrites single bytes in the game's process, and
ovr_GetSessionStatus only copies them.

| Field | Sender and moment |
|---|---|
| IsVisible | A start mark OR "our pid has VR focus". The mark is 1 when the library is initialised, 0 with ovrInit_Invisible (1801089c0), and 0 for good after the first accepted frame (18015c740). |
| HmdPresent | connected to the service AND the headset is attached (18010e9f0; SRV 140250680) |
| HmdMounted | the headset's sensor (SRV 1401a6120, 140086920) |
| DisplayLost | no compositor object OR its lost mark OR not connected to the service |
| ShouldQuit | only the desktop app sets it and takes it back, for one pid (SRV 1400d3990, 1400d39c0) |
| ShouldRecenter | only the desktop app sets it, for one pid (SRV 1400d39f0); the game's own recentering calls clear it (18010a860) |
| HasInputFocus | only the desktop app (SRV 1400ce330) |
| OverlayPresent | only the desktop app, for all clients (SRV 1400ce3a0) |
| DepthRequested | only the desktop app, for all clients (SRV 1400cf4f0) |

- Every byte except the start mark begins with 0. Input focus is not sent when a client connects, so HasInputFocus is 0 until the
  next change of focus. [O] SRV 140069a60
- The start mark belongs to the initialised library, not to the session. After ovr_Destroy and ovr_Create it is already 0; after
  ovr_Shutdown and ovr_Initialize it is 1 again. [I]
- ovrInit_FocusAware changes no field by itself. The desktop app learns of the flag. [O]
- The call returns 0 for a lost session too.

| Event | What the game sees |
|---|---|
| headset taken off | HmdMounted 0. Nothing else is changed by the runtime. On a CV1 the sensor has to be free for 0.5 s, and covered for 0.5 s on the way back. [O] RIFT 1800f7ca0, 1800f7b00 |
| off for a long time | The code that was read never makes a lost display or lost visibility of it. [I] |
| another app takes VR focus | IsVisible 0 at once |
| headset unplugged | HmdPresent and HmdMounted 0. DisplayLost 1 only after the next frame has reached the service, so a game without frame calls sees only HmdPresent. |
| plugged in again | HmdPresent 1, HmdMounted by the sensor. DisplayLost stays 1 for this session. |
| service gone | DisplayLost 1, HmdPresent and HmdMounted 0. IsVisible and HasInputFocus keep their last value. The client never connects again by itself. |

**How a session gets lost** [O]
- The mark is set by any error of WaitToBeginFrame or BeginFrame after their "not initialised" check, the 30 s limit included
  (1801a1a70, 1801a1c30); by a failed submission (1801a1e10); and by any error in the service's answer to a frame (1801b9da0). It is
  never cleared.
- The service stores its side of the loss for the client too, and only ovr_Destroy clears it (SRV 14006fbb0). **The old session
  stays lost, also when the headset is back.**
- A service that ends wakes the frame calls that are waiting at once (180112980, 18029ffe0, 1802a05c0).

**Codes after a loss** [O]

| Call | Display lost, service alive | Service gone |
|---|---|---|
| ovr_GetSessionStatus | 0 | 0 |
| ovr_WaitToBeginFrame | -6000 | -1006 for the call that was waiting or comes first, then -6000 |
| ovr_BeginFrame | -1015 when a frame is begun, else -6000 | the same; -1006 when it was waiting |
| ovr_EndFrame | the first one after the loss still 0, because the service answers later; then -1015, layer errors, -6000, in this order. The frame stays begun. | the same |
| ovr_SubmitFrame, ovr_SubmitFrame2 | -6000. The first one can end its frame and fail in the wait behind it. | the same; -1006 when it was waiting |
| create a chain or a mirror | -6000 before the description and the device are checked (1801a9720, 1801a9c90, 1801aa050). Types 3 and 4 still give -1025 first. | the same; -3003 while the mark is not set yet |
| commit | 0; -6001 once the chain is full, because no frame frees an image | the same |
| length, index, description, buffers, destroy | as before | as before |
| ovr_GetTrackingState | live | the last pose, head status 0 (1801707b0) |
| ovr_GetDevicePoses | works | **-3003**, identity poses |
| ovr_GetInputState | works | **-3003**, a struct of zeros |
| ovr_SetControllerVibration, ovr_SubmitControllerVibration, ovr_GetControllerVibrationState | work | **-3003** (18016ea40, 18016ece0, 18016ef80) |
| ovr_GetConnectedControllerTypes | works | 0, last error -3003 |
| ovr_GetTouchHapticsDesc | works | zeros |
| ovr_GetPerfStats | local data, or -6000 when it has to ask the service | local data, or -3003 |
| ovr_GetHmdDesc with the session, render description, texture sizes, predicted time | as before, from the process | the same |
| origins, boundary, properties | as before | the same [I] |
| ovr_GetHmdDesc without a session, while a session lives | that session's stored description, also without a headset | the same |
| ovr_Detect | service 1, headset 0 | 0 and 0 |

**The way back**
- The samples look at the code of ovr_SubmitFrame, not at DisplayLost. They destroy the textures and the session and then call
  ovr_Create in a loop. [S]
- Headset away: ovr_Create gives -1007 until it is back, and then works without an ovr_Shutdown. [O]
- Service gone: ovr_Create gives **-1006 for ever**, because only ovr_Initialize connects (1801089c0). It takes ovr_Shutdown and
  ovr_Initialize, which gives -3003 while the service is down. [O]
- ovr_Destroy and ovr_Shutdown work in every state. ovr_Destroy with living textures releases them and records **-3010** as last
  error. [O] 180199470
- ovr_Destroy while another thread waits in a frame call: that call gets -6000, but the object is freed under it. This is a race in
  the original. [O the event, I the race] 180059680, 18016bcd0

**Several sessions** [O] 180058d30, SRV 14006e960
- A second ovr_Create while a session of the process lives -> **-1006**, session NULL and LUID 0, from every thread. The first
  session goes on.
- Two processes each have a session of their own. Focus decides which one is seen.

**Changes of the headset during a session**

| Value | Changes in a live session? |
|---|---|
| resolution, refresh rate, name and caps in ovr_GetHmdDesc | No, copied at ovr_Create (18007e000) |
| eye offsets of the render description | Yes, at the next call (180171d20, 180170cf0). Valid from 50 to 80 mm, else 63.5 mm; half for each eye. |
| eye offsets that EndFrame uses for a NULL ovrViewScaleDesc | those of the last render description call |
| ovr_GetFovTextureSize | No, except for two settings of the service (18005d160) |
| predicted times and the rhythm of the frames | Yes, the refresh interval is read at every call (180151ca0, 180151c20) |
| property VsyncToNextVsync | No [I] |
| property IPD | never, it belongs to the profile. LensSeparation follows the eye offsets. |

- Nothing tells the game that a value has changed. A new refresh rate or resolution most likely ends the display. [I]

**Start** [O] 180057290
- Order of the checks: parameters and RequestVersion flag, minor above 210 (both -3002), Windows version (-3005), Remote Desktop
  (-3024), connection to the service (-3003; -3011 when the versions do not fit).

| Flag | Effect in the runtime |
|---|---|
| 0x01 Debug, 0x02 (undocumented) | a failed connection is forgotten and the call returns 0 |
| 0x04 RequestVersion | required |
| 0x10 Invisible | IsVisible starts at 0; input, hands and vibration also without focus |
| 0x20 MixedRendering | passed on to the service and the desktop app |
| 0x40 FocusAware | hands also without input focus |
| 0x80 (undocumented) | hybrid apps |
| other bits | no error |

- **ConnectionTimeoutMS is never read.** Without the service the call fails at once; a busy one is given up to 10 s. [O] 1802ca6f0
- When already initialised: NULL or the same minor -> 0, another minor -> -3008. The RequestVersion flag is not looked at, and new
  flags, a new callback and new user data are ignored.
- After ovr_Shutdown a new ovr_Initialize is a whole new start and may ask for another minor, other flags and another callback.
- Start error of ovr_GetLastErrorInfo (1800587d0): `{0, "<unknown>"}` before any try, the failure after a failed start,
  `{0, "ovr_Initialize"}` after a good start that was shut down.
- ovr_TraceMessage counts every level except 0, 1 and 2 as 1 (Info). [O] 180066e90

**Log callback** [O] 18013a7f0, 18011f800, 18011f580
- It gets the user data, the level (0 Debug, 1 Info, 2 Error) and the text, one line at a time, on **one worker thread of the
  runtime**, never on the thread of the game's call. The text has no time and no line break at its end. An error comes as a block of
  several lines.
- It hears most errors of API calls, "ovr_Initialize success", display loss, headset changes and lines from the service. The result
  -1007 of ovr_Create is silent.
- The queue holds 1000 lines. The rest is counted, and the callback is told how many were lost.
- ovr_Shutdown waits until the queue is empty and then removes the callback, so **no call comes after it has returned**. A failed
  ovr_Initialize does the same, so the lines about the failure arrive before it returns. [O the order, I the guarantee]
- A callback that calls LibOVR during ovr_Shutdown can hang the game. [I]

**Everything that depends on the requested minor version** [O]. These are all places that read it in the DLL, and the client version
in the service. "Below" means a requested minor under the threshold.

| Minor | Export | Effect |
|---|---|---|
| above 210 | ovr_Initialize | -3002 |
| other than the first | second ovr_Initialize | -3008 |
| 7, 11 | ovr_GetInputState | 0x34 bytes below 7, 0x54 up to 10, 0x78 from 11 on |
| 9 | ovr_GetBoundaryGeometry | below: at most about 256 points, thinned evenly |
| 9 | service | below: one more telemetry event; a game sees nothing of it |
| 11, 14 | ovr_GetPerfStats | 0x124 bytes below 11, 0x178 up to 13, 0x17C from 14 on. A NULL output is checked only from 14 on. |
| 17 | ovr_GetHmdDesc | below: the straight FOV pair of section 4, Default = Max |
| 17 | ovr_GetRenderDesc2 | below: the eye pose has no rotation (180283e80) |
| 17, 21 | ovr_GetSessionStatus | 6 bytes below 17, 8 up to 20, 9 from 21 on |
| 25 | ovr_EndFrame, ovr_SubmitFrame, ovr_SubmitFrame2 | below: a layer header of 8 bytes without the 128 reserved ones, and a cylinder -> -1005 |
| 37, 43, 53, 76, 90, 92 | ovr_GetHmdDesc, trackers, haptics description | the headset is presented as an older one (section 4) |
| 37 | ovr_GetTouchHapticsDesc on Quest | 320 samples per second below, 500 from there on |

Frame calls, codes, chains, mirror, tracking state, properties, stencil and sound are the same for every minor. Other layouts depend
on the export and not on the minor:

| Struct | Rule |
|---|---|
| ovrEyeRenderDesc | ovr_GetRenderDesc: offset only, 56 bytes. ovr_GetRenderDesc2: whole pose, 72 bytes. [O] 180063500 |
| ovrViewScaleDesc | ovr_SubmitFrame: two offsets and the scale, 28 bytes. ovr_SubmitFrame2 and ovr_EndFrame: two poses and the scale. [O] 180075220 |
| ovrMirrorTextureDesc | the exports without "WithOptions" ignore the last field |
| ovrFovStencilDesc | ovr_GetViewportStencil knows no flags field |
