# How Meta's PC LibOVR runtime behaves toward games

Static analysis only, for interoperability. No Meta binary was executed. Descriptions are in our own words.

Labels: **[O]** observed in code (binary + function address), **[I]** inferred from observed code, **[U]** unknown.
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
- 30 s timeout -> -1003 (Timeout). Lost service -> -1006. Shutdown -> -6000. **Any of these sets display lost
  permanently** for the session.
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
- ovr_GetInputState [O] 18005a900 -> 18016f120: struct zeroed first. NULL -> -1005.
  Bytes: minor < 7: 0x34; 7-10: 0x54; >= 11: 0x78. ControllerType returned = what is really connected among those asked for
  (Touch: 1, 2 or 3). None connected -> zeroed struct and 1002 (DeviceUnavailable, a success code). Without input focus: buttons and axes zero, ControllerType still set. Private button bits are masked.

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
- For minor < 17, DefaultEyeFov and MaxEyeFov are replaced by a second stored pair (Default = Max for each eye). How that
  pair is derived: [U].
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

- The height of these poses in floor-level origin: [U].
- sensor serial "Fake"
- otherwise: count of really connected sensors; Quest and Rift S normally 0.

**ovr_GetRenderDesc / GetRenderDesc2** [O] 180063500, 1800636a0, 180150d50
- GetRenderDesc is the old layout (offset only, 56 B); GetRenderDesc2 has the full eye pose (72 B).
- If an eye pose has rotation (canted displays), the old entry point recomputes the description instead of dropping the
  rotation. The exact recomputation was not decoded. [U]

## 5. Initialise, versions, errors

**ovr_Initialize** [O] 180057290
- params NULL or without ovrInit_RequestVersion -> -3002 (the SDK's own stub always adds it)
- requested minor > 210 -> -3002. **No lower limit**: any minor from 0 up is accepted.
- OS older than Windows 7 SP1 -> -3005; Remote Desktop session -> -3024
- already initialised: same minor or NULL params -> 0 and nothing happens (no reference count: one Shutdown ends it);
  different minor -> -3008
- a failed service connection is tolerated if the Debug flag, or the undocumented flag 2, is set

**Every place where the requested minor changes behaviour** (complete list of reads of that variable):

| Threshold | Effect |
|---|---|
| 7, 11 | ovrInputState size |
| 9 | ovr_GetBoundaryGeometry: at most ~256 points (list thinned evenly) |
| 11, 14 | ovrPerfStats size |
| 17, 21 | ovrSessionStatus size |
| 17 | FOV pair and eye geometry variant |
| 25 | layer header without the 128 reserved bytes |
| 37, 43, 53, 76, 90, 92 | headset type presentation |
| 37 | haptics sample rate on Quest (service side) |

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
- At each EndFrame: a changed value is sent at most every 15 ms; an unchanged value is **re-sent every 1 s**. So a
  constant vibration does not stop after 2.5 s while the game keeps submitting frames. LTouch+RTouch in one Set -> -1005.
- The service can clear stored values (`SignalClearTouchConstantVibration`); when it does so: [U].
- The 2.5 s limit is in neither the DLL nor the host code read in Rift.dll; probably controller firmware. [I]
- CV1 Touch mapping: frequency <= 0 off; 0 < f < 0.5 -> 160 Hz; f >= 0.5 -> 320 Hz; amplitude rounded to 0..255, clamped.
- The service ignores vibration calls from a process without VR focus and input focus (unless Invisible). SRV 140071d70

**Buffered vibration** [O] 180147860; RIFT 18033a910, 180251530, 180339650
- one hand only, else -1005; NULL buffer or samples -> -1005; more than 256 samples -> -1005
- synchronous IPC. Queue holds 256 samples per hand; the whole submission is rejected if it does not fit.
- rejected or controller missing -> ovrSuccess_DeviceUnavailable (1002), a success code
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
- TestBoundary: none of the asked devices usable -> 1002; IsTriggering when distance <= 0.25 m; with several devices the nearest result wins; needs position-valid
- Dimensions = max - min per axis of the stored box

**Tracking origin** [O] 18016e310, 180153b40, 180154040
- Only yaw and position are kept; pitch and roll are removed.
- Looking direction within 20 degrees of straight up/down is refused: Recenter -> -1011, Specify -> -1005.
- One call updates **both** origins. For floor level the previous height is kept.
- Recentering uses a point behind the eyes (profile eye-to-neck distance), not the eye midpoint. [I]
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
- head pose on tracking loss; 2.5 s vibration limit
- which candidate it was in Dance Central VR and AirMech (needs the games)

## 9. Textures, render description, device poses, trace messages

Read in the code of IMPL, not measured on a running system.

**Texture descriptions, D3D11** [O] 1801b2970, 1801ac910
- Checks, in order; each gives -1005 unless noted:
  1. bad texture type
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
  stays identity when a value pushed by the service says so. The normal content of that value: [U].

**Enabled caps and tracking origin** [O] 1801709b0, 180059f70
- ovr_SetEnabledCaps keeps only `caps & 0x3400`.
- ovr_SetTrackingOriginType: an origin above 1 -> -1005.

**ovr_TraceMessage** [O] 180066e90, 180072b70
- NULL, or a text of 1024 bytes or more -> -1. Otherwise the length of the text in bytes.
- The text goes only to Windows event tracing. It does **not** reach the log callback, although the public header says so.

**Log callback of ovr_Initialize** [O] 180057290, 18013a7c0
- It receives the runtime's own log lines.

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
- Quad, cylinder and EyeMatrix use `ovrViewScaleDesc.HmdToEyePose` of the frame, so two equal poses give a mono panel. NULL
  means the runtime's own eye poses. `HmdSpaceToWorldScaleInMeters` is used only in the depth conversion.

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
- A layer shows the newest image that is committed at EndFrame. A static image keeps index 0. A second commit after a frame used
  it -> -6001. [I]

**Second graphics device** [O] 1801a9720, 1801aa430
- One use count covers all chains and the mirror. Another device or API while the count is above 0 -> -1005.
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
- For another FovPort the mesh is rescaled by tangents. HiddenArea: points on the outer edge stay on the edge, and values are
  clamped to 0..1.

| Type | Shape | Without a mask (success) |
|---|---|---|
| 0 HiddenArea | triangle list without shared vertices, clockwise on screen | 3 equal vertices at (0, 0) |
| 1 VisibleArea | the same | two triangles over the square |
| 2 BorderLine | N points, 2N indices, closed | 5 points around the square |
| 3 VisibleRectangle | top-left, top-right, bottom-right, bottom-left; indices 0,1,2,0,2,3 | the full square |

- `ovr_GetViewportStencil` is the older name, with a description without the flags field. [O] 180074c20
