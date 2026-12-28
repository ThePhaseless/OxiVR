# OxiVR: detailed plan for milestone 5, states, old SDKs, full test game

Binding source: `docs/project.md`. Reference: Meta's runtime 210. "The behaviour doc" is `docs/libovr-behaviour.md`, "the deviation list" is `docs/differences.md`. M1-M4 are on `main` (`330610e`).

Marks: [O] read in Meta's machine code, [S] public SDK headers or samples, [I] inferred, [U] unknown, [H] run or read on the Linux host while planning, [X] read in the OpenXR spec.

## 0. Facts this plan is built on

### 0.1 Meta's rules for a loss

A lost display and a dead service are different. The loss is final for the `ovrSession` [O].

| Call | Display lost, service alive | Service gone |
|---|---|---|
| `ovr_GetSessionStatus` | 0; DisplayLost 1; IsVisible and HasInputFocus keep their last value; HmdPresent 1 again when the headset is back; HmdMounted follows the sensor | 0; DisplayLost 1, HmdPresent 0, HmdMounted 0 |
| `ovr_WaitToBeginFrame` | -6000 | -1006 for the call that was waiting, then -6000 |
| `ovr_BeginFrame` | -1015 when a frame is begun, else -6000 | same |
| `ovr_EndFrame` | -1015, then layer errors, then -6000; the frame stays begun | same |
| create chain or mirror | -6000 before the description and the device are checked; types 3 and 4 still give -1025 first | same |
| commit, length, index, description, buffer, destroy | as before | as before |
| `ovr_GetTrackingState` | works | last pose, head status 0 |
| `ovr_GetDevicePoses`, `ovr_GetInputState`, the three vibration calls | work | **-3003**; poses identity, input zero |
| `ovr_GetConnectedControllerTypes` | works | 0, last error -3003 |
| `ovr_GetTouchHapticsDesc` | works | zeros |
| `ovr_Detect` | service 1, headset 0 | 0, 0 |
| new `ovr_Create` after `ovr_Destroy` | -1007 until the headset is back, then 0 | **-1006 until `ovr_Shutdown` and a new `ovr_Initialize`**, which gives -3003 while the service is down |

`ovr_Destroy` with living textures records -3010 as last error.

**Three status fields differ on purpose after a loss** (all go into the deviation list):

- `HasInputFocus` is 0, not its last value: no input can come any more, and hands and vibration already depend on it.
- `IsVisible` is 1 for every game that did not ask to be invisible, also when it was hidden before the loss (trap 1 below).
- `HmdMounted` equals `HmdPresent`: OpenXR reports the presence only for a running session (trap 7 below).

### 0.2 What OpenXR says [X]

- `LOSS_PENDING`: destroy the session, ask `xrGetSystem` again, create a new session. The instance stays usable. Calls may succeed for a while and then give `XR_ERROR_SESSION_LOST`.
- `XR_ERROR_INSTANCE_LOST`: every function but the destroying ones fails. Destroy the instance and make a new one. `xrCreateInstance` gives `XR_ERROR_RUNTIME_UNAVAILABLE` until the runtime is back. `XrEventDataInstanceLossPending` announces the same, and calls may go on succeeding.
- `EXITING`: the player wants the app to end. It must not restart by itself.
- `XR_EXT_user_presence`: one event after **each `xrBeginSession`** and at each change, none without a running session. Without the extension or the sensor the user counts as present.

So session lost = "display lost", instance lost = "service gone". `openxr_loader.dll` is never unloaded, and `Xr::create` fetches every function pointer again for each instance, so a new `ovr_Initialize` in the same process needs nothing special in our code.

### 0.3 Simulator at `133fcf8` [H]

- `POST /v1/session {"limit":"LOSS_PENDING"}` moves the session to `LOSS_PENDING` at once. Its calls go on succeeding. The next session starts without a limit.
- `POST /v1/device {"settings":"key=value"}` changes the device. IPD and FOV act in the running session; `default_refresh`, `eye_width` and `eye_height` act in the next one. `headset=0` makes `xrGetSystem` give `ERROR_FORM_FACTOR_UNAVAILABLE` while a running session goes on.
- `POST /v1/presence {"present":false}` only stores the value. **The event and the step from `FOCUSED` to `VISIBLE` come in the next `xrPollEvent` of the app** (`refresh_state`), when `extensions=XR_EXT_user_presence`. A session that is already `LOSS_PENDING` never gets it. So a driver that wants both sends `LOSS_PENDING` only after the game has seen `HmdMounted` 0.
- The next session takes the presence over from the last one. A headset that was off stays off until `{"present":true}`. Sent while no session exists, that command can get lost, because the new session may already have copied the old value.
- A session leaves `READY` only in its first successful `xrEndFrame`. **Until then no change of the presence is reported**; only `xrBeginSession` itself queues one event with the value of that moment.
- No call can be made to fail, the refresh rate cannot change inside a session, and STAGE always exists.
- The trace and validation files are opened for appending, so several processes with the same environment mix their lines in them.

**M5 needs nothing new from XRMimic.**

### 0.4 Traps found while planning

1. **A game that sends frames only while `IsVisible` is 1 never learns of a loss.** The SDK samples judge the code of `ovr_SubmitFrame`, not `DisplayLost` [S]. Today `IsVisible` is 0 after a loss, so such a game stays black for ever.
2. **A game that sends frames only while `HmdMounted` is 1.** Only a frame call begins the session, so the presence is unknown before. And a session in `READY` still needs its first `xrEndFrame`: with `ovr_SubmitFrame`, the first call after a restart only begins the session, and the second one ends the first real frame. A runtime may report no change of the presence before that frame. So `HmdMounted` must be 1 for as long as the state is `READY`, whatever the event of `xrBeginSession` said. This is the same reason that `is_visible` already has.
3. **The exit request gets lost.** `ShouldQuit` is computed from the current state, so `EXITING` followed by `LOSS_PENDING` turns it back to 0. SteamVR may do exactly that when it quits.
4. **A blocked frame call** learns of a loss only when another thread reads events.
5. **An announced loss:** after the event, `xrGetSystem` may still succeed, so "is there a headset" must look at our own flag first.
6. **A lost session without an OpenXR session.** When the change to the game's device fails and the new probe fails too (`move_to`, `stay_home`), the session is lost and its `link` is empty. A question about the headset that needs the link would then say "no headset" for ever.
7. **A loss while the headset is off (traps 1 and 2 together).** After the loss nobody reports the presence any more. A stored "not worn" would then stay for the rest of the `ovrSession`, also when the player wears the headset again. A game that waits for `HmdMounted` makes no frame call, never gets -6000 and stays black. So the presence must not count after a loss.

### 0.5 Kinds of behaviour without a test

All kinds of behaviour that a game can see through LibOVR calls were compared with the suites and unit tests that exist today. Besides the states of this milestone, these had no test, and each gets one:

| Kind | New test | Unit |
|---|---|---|
| A runtime that does not know the floor: start, both origins, 1.675 m, no boundary | stand-in mode `no-floor`, `xr::no_floor` runs the suite `core` with minor 37 | U5, U9 |
| The clock of the library runs on while no frame is sent, and does not jump when the refresh rate changes | group `time`; suite `display-lost` | U6, U7 |
| Velocities and accelerations are finite from the first question on | group `device poses` | U6 |
| Unordered access view with a NULL description in Direct3D 11 | group `textures` | U6 |
| Destroyed, refused and shown textures leave nothing behind on the game's device in Direct3D 11 (Direct3D 12 and OpenGL have such checks, Vulkan has none) | group `textures` | U6 |
| A first short start that only asks questions, then a real start with other flags | group `init` | U6 |
| The place in the room stays after a stop and a restart of the session | `xr::taken_off` | U9 |

## 1. Approach

### 1.1 Losing the runtime

| Way | Cost and consequence |
|---|---|
| A. Every loss is "display lost", and `ovr_Create` makes a new XrInstance by itself | About 20 lines. After the player closed SteamVR, a game that polls `ovr_Create` would start it again. Not the original's codes. |
| B. Follow the original: an instance loss lasts until the next `ovr_Initialize` | One process-wide flag, one check in `ovr_Create`, one helper for the -3003 calls |
| C. A state machine object for all losses | Large, and the tracker already has the state |

**Chosen: B.** `check` in `xr.rs` is the only place that sees every OpenXR result, so it sets the flag. A process has one instance at a time, so a static is honest and saves passing `Xr` through about 60 call sites. After a loss our exports make no OpenXR call with the session except destroying it. A call that already runs on another thread may still fail; its error is that call's own.

### 1.2 Making OpenXR calls fail in CI

| Way | Cost and consequence |
|---|---|
| A. A new requirement for XRMimic | Work in another project, and M5 waits for it |
| B. An OpenXR API layer | A new DLL, a manifest and a registry entry that acts on every test |
| C. A stand-in for `openxr_loader.dll` in the test's own copy of the programs | A new DLL of about 120 lines. Our DLL loads the loader by path and asks it for one function only. No registry; other tests are untouched. |
| D. A fake function table in unit tests of the DLL | Needs a fake for about 40 functions with swapchains and says nothing about a whole game |

**Chosen: C** for error codes, the lost instance and the missing floor, and plain `LOSS_PENDING` of XRMimic for a lost display. Both a lost display and a lost instance run in all four graphics APIs. A throwaway version of the stand-in was compiled for `x86_64-pc-windows-gnu` against the locked crates; it exports `xrGetInstanceProcAddr` [H].

### 1.3 Measuring mode

| Way | Cost and consequence |
|---|---|
| A. A new program part with its own list of questions | 400 lines or more that repeat the suite `core` |
| B. Run the groups of `core` against the other library, each in its own process, and write a verdict and the value of every answer | About 150 lines. Every present and later check measures too. |

**Chosen: B.** Each check already prints what it expected and what it got, also when it passes, so the values cost nothing extra. Every check states the original's rule as "expected", so a line that is not `ok` on Meta's library is either a wrong belief of ours or a deviation from the list.

### 1.4 Log callback

One worker thread and a channel. `ovr_Shutdown` drops the sender and joins the thread **after** it has let go of the lock `RUNTIME`, so a callback that calls LibOVR cannot block it. The original can hang there; we do not copy that.

### 1.5 Left out on purpose

- `XR_FB_display_refresh_rate` and `XR_EXT_view_configuration_views_change`: the live period comes with each `xrWaitFrame`, and the original keeps the description of a session fixed.
- `ovrInit_Debug` without a runtime returning 0: `ovr_Create` fails next in any case (listed difference).
- A list of versions in the measuring mode: a shell loop does it.
- A placeholder for the missing OpenXR session of trap 6: only `HmdPresent` matters for the recovery, so only it is made independent of the link. The other calls keep answering -6000 there (listed difference).

## 2. Files

| File | Change |
|---|---|
| `crates/oxivr-core/src/abi.rs` | `ERROR_LEAKING_RESOURCES = -3010` |
| `crates/oxivr-core/src/lifecycle.rs` | status rule, presence, sticky exit request, visibility after a loss |
| `crates/oxivr-core/src/frame.rs` | `FrameLoop::period` |
| `crates/oxivr-core/src/layers.rs`, `compose.rs`, `optics.rs`, `tracking.rs` (same folder) | corrections from the analysis |
| `crates/oxivr/src/compose.hlsl`, `compose.rs`, `vulkan.rs` | the middle sample of multisampled depth |
| `crates/oxivr/src/log.rs`, `guard.rs` | log callback; start error as in 210; every failed start is logged |
| `crates/oxivr/src/xr.rs`, `session.rs`, `frame_loop.rs` | loss, presence, live eye poses, sensors in the room |
| `crates/oxivr/src/exports/` `system.rs`, `tracking.rs`, `input.rs`, `textures.rs`, `mirror.rs`, `opengl.rs`, `vulkan.rs`, `stencil.rs` | codes and answers |
| `crates/oxivr-testloader/` (new) | the stand-in loader, a test tool only |
| `crates/oxivr-testgame/src/loss.rs`, `measure.rs` (new) and the existing check files | suites, checks, measuring mode |
| `crates/oxivr-testgame/tests/e2e/main.rs`, `control.rs`, `trace.rs`; `tests/checklist.rs` (new) | end-to-end tests, the check of the public list |
| `.github/workflows/ci.yml` | the stand-in goes with the test programs to the graphics jobs |
| `docs/plans/milestone-5.md`, `docs/test-coverage.md` (new), `docs/libovr-behaviour.md`, `docs/differences.md`, `README.md`, `ci/XRMIMIC.md` | documents |
| `Cargo.lock` | the new workspace member |

No new dependency, no new `windows` feature. `cargo build --workspace` builds the stand-in, and the jobs select tests by prefix. The graphics jobs use programs that the job `windows` built, so `oxivr_testloader.dll` is part of the artifact `e2e-programs`. It is never part of the package `oxivr` for people.

## 3. Steps

### Step 0. The faults, reproduced

Scratch tests in a copy of the repo outside the working tree [H].

`cargo test --offline -p oxivr-core repro`:

```
lifecycle: IsVisible is 0 after the loss                      (Ready, Focused, LossPending; a frame was accepted)
lifecycle: left: LossPending, right: Exiting                  (Ready, Stopping, Idle, Exiting, LossPending; ShouldQuit is state() == Exiting)
lifecycle: xrEndSession is called for a lost session          (Ready, Focused, Stopping, then set_lost; must_end() is true)
layers:    NaN rotation became the identity, so the layer is drawn
optics:    old_render_desc_fov(left FOV, 5 degrees, minor 64) = 1.2337 1.2898 1.4385 0.7963, not 1.10 1.15 1.20 0.95
test result: FAILED, all five
```

Trap 7, with the rule `headset && (worn || state == Ready)` that has no arm for the loss (Ready, Focused, taken off, Visible, LossPending):

```
lifecycle: by event true: HmdMounted stays 0 for good
test result: FAILED. 0 passed; 1 failed
```

`cargo test --offline -p oxivr repro`: two starts that fail in the same way, `OvrError::new(ERROR_LIB_VERSION, text)` and then `not_initialized(Some(error))`, twice:

```
guard: assertion `left == right` failed: this start wrote its failure
  left: 1
 right: 2
```

`log_once` writes each text one time per process, so the second failed start is silent, and its callback would never hear why.

U1, U2 and U3 begin by adding these tests under good names. The other faults are in Windows code; their places are:

- `session.rs`, `Runtime::create_session`: a second session gives `ERROR_INVALID_OPERATION`.
- `exports/tracking.rs`, `ovr_GetSessionStatus`: `mounted: alive`; `ovr_GetTrackerPose`: the same height in both origins.
- `frame_loop.rs`, `end`: takes the rotation of the game's `HmdToEyePose`, and checks the loss before the order of the calls.
- `compose.hlsl`: `depth_ms.Load(..., 0)`.
- `exports/system.rs`, `initialize`: checks flag and version before "already initialised"; the callback is only logged.
- `xr.rs`, `check`: a lost instance and a lost session give the same code.

### Step 1. State rules (U1)

`lifecycle.rs`, `SessionTracker`:

- New fields `worn: bool` (starts true), `should_quit: bool` and `visible_at_loss: bool`. `replace_session` keeps them.
- `on_event(Exiting)` sets `should_quit`. Nothing clears it; a new `ovrSession` has a new tracker.
- `on_event(Ready)` sets `worn = true`. Comment: what was known belongs to the time before the stop, and OpenXR counts an unknown user as present; the event after `xrBeginSession` tells the truth.
- `pub fn user_present(&mut self, handle: u64, present: bool)`: stores `worn` when the handle is current.
- `set_lost`: when not lost yet, first `visible_at_loss = is_visible()`, then `lost = true`. `on_event(LossPending)` calls it **before** it stores the new state.
- `is_visible`: first arm `_ if self.lost => !self.invisible || self.visible_at_loss`. Comment: a game that sends only while visible learns of the loss from the code of its next frame.
- `must_begin` and `must_end` are false after a loss.
- `pub fn status(&self, headset: bool) -> SessionStatus`:

| Field | Rule |
|---|---|
| visible | `is_visible()` |
| present | `headset` |
| mounted | `headset && (worn \|\| lost \|\| state == Ready)`. Comment: a session in `Ready` still needs frames, and the runtime may report no change of the presence before the first one. After a loss nobody reports it any more, and a game that waits for it would never make the frame call that tells it of the loss |
| display_lost | `lost` |
| should_quit | `should_quit` |
| input_focus | `has_focus()`, so 0 after a loss |
| overlay_present | state is `Visible` and not lost |
| should_recenter, depth_requested | 0 |

The loss stands in the rule itself instead of changing `worn` in `set_lost`: another thread can mark the loss while `pump` is just storing a presence event, and that late event must not bring the 0 back.

The event that follows `xrBeginSession` is read before the state leaves `Ready`, so the value goes from 1 to the true one in one step and does not flicker.

`frame.rs`: `pub fn period(&self) -> Option<f64>`, the period of the last begun frame (`time_base`).

Tests:

- a table over all states for `status` with worn and not worn, lost and not lost, headset there and gone; after a loss `mounted` equals `headset` in every row;
- **taken off, then lost by event and by `set_lost`: headset there gives mounted 1, headset gone gives 0; a `user_present(false)` that comes after the loss changes nothing**;
- an invisible game that was `Focused` before the loss stays visible, one that was never shown does not; a loss by event and by `set_lost` give the same;
- presence of a replaced session is ignored;
- **taken off (mounted 0), standby, `Ready` (1), `begun` (1), presence false (still 1), `Synchronized` (0), presence true (1)**; and without any event after `begun` it stays 1;
- exit request, then loss; nothing to begin or end after a loss;
- `period` follows a frame with another period, and `predicted` uses it.

Correct the old tests that expect "not visible" after a loss.

### Step 2. Corrections of picture and geometry (U2)

1. **Layer poses**, `layers.rs`: a private `layer_pose(pose, panel: bool) -> (Posef, bool)` around `clean_pose`. A rotation with a NaN or infinite part stays as given; a position that is no number stays only for quads and cylinders (`panel`), else it becomes 0 as today. Zero rotation still becomes the identity, and other lengths are normalised. `clean_pose` itself stays for the origins and the stencil.
   `compose.rs`: `output_view` takes only an eye layer whose rotation is finite as its base. `constants` returns `None` for a non-finite rotation, and for quads and cylinders with a non-finite position. Only the eye with the bad pose stays empty.
2. **Eye poses**, `session.rs`: a field `eyes: Mutex<[Posef; 2]>` (level 10 of the lock order) starts with the poses of the probe. `eye_poses()` stores each live answer there and returns the stored one when OpenXR cannot answer, so the IPD does not jump back while the session is stopped. For a requested minor below 17 it returns the identity as rotation. `info.eye_poses` keeps the real rotation for `default_eye_fov` and the stencil.
3. **`HmdToEyePose` of the game**, `frame_loop.rs`, `end`: `let own = session.eye_poses();` then position from the game through `usable_pose`, rotation from `own`; NULL gives `own` and 1.0. The comment of `Eyes::offsets` says so.
4. **`ovr_GetRenderDesc`**: returns the FOV that the game passed, for every minor. Delete `optics::old_render_desc_fov` and its test. `parallel` stays; it is Meta's formula, including the depth limit 0.01.
5. **Sensors**, `tracking.rs`: `tracker_pose(index, room: Posef)` = `transform(room, fixed pose)`. `Session::room_origin(&self, link) -> Posef`: LOCAL seen from the current origin.
   - Eye level: `inverse(app[EYE])`.
   - Floor level: `transform(pose_in(eye_level_space, floor_space, now), inverse(app[EYE]))`. When that pose is unknown: `transform(inverse(app[FLOOR]), 1.675 m up)`.
   - `ovr_GetTrackerPose` uses it through `with_link`, else the identity. The absolute height of the original is [U]; eye level is chosen because the player then stands in the sensors' view in both origins.
6. **Depth with samples**: `compose.hlsl` loads sample `s / 2`. In `vulkan.rs` the compute shader gets a second specialisation constant for the sample. Changes to `DEPTH_SHADER`:
   - word 3 (bound) becomes `0x21`;
   - after `0x00040047, 0x07, 0x01, 0x00` insert `0x00040047, 0x20, 0x01, 0x01`;
   - after `0x00040032, 0x0a, 0x07, 0x00` insert `0x00040032, 0x0a, 0x20, 0x00`;
   - in `0x0007005f, 0x0e, 0x19, 0x18, 0x17, 0x40, 0x14` the last word becomes `0x20`.

   The result has 206 words and the checksum `0xa5ac_3c4f` [H]. The specialisation data are `[row_texels, samples / 2]` with entries at the offsets 0 and 4. Direct3D 12 (MIN resolve) and OpenGL (blit) let the driver choose; that stays and is listed.
7. **Stencil**: a usable `HmdToEyeRotation` is still honoured, because ignoring it hides visible parts on turned displays. A zero or non-finite one now counts as the eye's own rotation (`replaced` of `clean_pose`).

Tests: NaN in one eye and in both; NaN position of a panel and of an eye layer; `tracker_pose` with a moved and turned room; a WARP test that draws depth with `OMSetBlendState(None, None, 1 << 2)` into only sample 2 of 4 and expects that depth in the picture.

### Step 3. Start, last error, log callback (U3)

`log.rs`:

- `write` = `write_file` (today's body) and then a copy to the game's callback, when there is one: level and text, no time, no line break, zero bytes replaced by blanks.
- `pub fn start_callback(callback: LogCallback, user_data: usize)` starts one thread that calls it for each line of an `mpsc` channel.
- `pub fn take_callback() -> Option<GameLog>`; `GameLog::finish(self)` drops the sender and joins the thread, unless it runs on that thread itself.
- The static `Mutex<Option<GameLog>>` is held only for the send and is read with `PoisonError::into_inner`, because the panic hook writes too.

`guard.rs`:

- The start error is `{0, "<unknown>"}` before any try, the failure after a failed `ovr_Initialize`, and `{0, "ovr_Initialize"}` after a good start that was shut down. Correct the unit test.
- **`not_initialized` empties `LOGGED` for both arguments**, so also after a failed start. Comment: each start has its own callback, and it must hear of a failure that an earlier one had too. The error of a start is made before this call, so it is written exactly once per try. A game that tries again and again gets one more line per try in the log file, beside the line "ovr_Initialize: SDK ..." that each try writes already.

`system.rs`:

- `initialize`: when already initialised, NULL or the same minor gives 0 and everything else -3008, with no look at flag or limit. New flags and a new callback are ignored.
- First start: the callback starts before the parameters are checked, so failures reach it. Success writes `ovr_Initialize success`. On failure and in `ovr_Shutdown`: take the callback while `RUNTIME` is held, release `RUNTIME`, then `finish`. No call comes after either function has returned.
- `ovr_TraceMessage`: levels other than 0, 1 and 2 count as Info. It uses `write_file`, so it never reaches the callback.

Tests, also on Linux: lines arrive in order on one other thread with the user data; `finish` waits for a slow callback and nothing comes later; `finish` from inside the callback returns; `write_file` does not reach it; the three start errors; the same failed start twice writes its line twice. The last two belong into the existing test `errors_of_a_whole_run`, before its panic, because these values belong to the whole process.

### Step 4. Loss in the DLL (U4)

`xr.rs`:

- `static INSTANCE_LOST: AtomicBool`, `pub fn instance_lost()`, `pub fn set_instance_lost()`. `Xr::create` clears it first.
- `check`: `ERROR_INSTANCE_LOST` sets it and gives **-1006**. `ERROR_SESSION_LOST` stays -6000.
- The list of extensions is read once. `XR_EXT_user_presence` is enabled when offered (`EXT_USER_PRESENCE_EXTENSION_NAME`; the struct `EventDataUserPresenceChangedEXT` exists in openxr-sys 0.15.0 [H]).
- `pub fn has_headset(&self) -> bool`: **false at once when `instance_lost()`, without asking OpenXR**, because after an announced loss `xrGetSystem` may still succeed. Else `xrGetSystem` without an `OvrError`, so a question does not change the last error. A result other than success and `ERROR_FORM_FACTOR_UNAVAILABLE` is written once to the log; a lost instance also sets the flag. `system` shares the raw call.
  Status, `ovr_Detect` and `ovr_GetHmdDesc(NULL)` all use this one rule.

`session.rs`:

- `alive(&self)` moves here from `frame_loop.rs`. New `find_alive(handle)` = `find` + `alive`. `ovr_CreateTextureSwapChainDX`, `GL`, `Vk` and all mirror creation use it, at the place where they look for the session today.
- `watch` also calls `lose` when `instance_lost()`.
- `pump`: reads no more events once the display is lost (`end_pad_pulse` still runs). New arm for the presence event. `INSTANCE_LOSS_PENDING` sets the flag and loses the session.
- `headset_there()`, which needs no link and makes no `OvrError`:

  ```rust
  /// `HmdPresent`. A lost session may have no OpenXR session left, so this asks without one.
  pub fn headset_there(&self) -> bool {
      if !self.tracker().is_lost() {
          return true;
      }
      // While it is held, `close` cannot finish, so the instance stays.
      let _link = self.link.read().unwrap();
      !self.is_closing() && self.xr.has_headset()
  }
  ```

  It is safe because `close` sets `closing` before it takes the write lock, and `Runtime::stop` destroys the instance only after `close`.
- `need_runtime()`: -3003 when `instance_lost()`.
- **No session call after a loss.** `locate` returns no flags with the asked time, so the head stays at its last pose with status 0. `boundary` returns `None`. `eye_poses` returns the stored poses. `move_origin` returns `Ok(true)` without doing anything, because the origins end with this session. `room_origin` uses its fallback. `begin`, `end` and event reading are covered by the tracker and `pump`; controllers are not read without focus. `fov_stencil` in `exports/stencil.rs` takes no mask, so the game gets the full view.
- In the state of trap 6 (lost and without a link) the calls that go through `with_link` keep today's answer -6000, and `ovr_GetTrackingState` the one for a bad session. The game has just got an error from the creation of its texture and `DisplayLost` is 1, so its way out is the same.
- `Runtime::create_session(&mut self)`: a living session gives **-1006**; `instance_lost()` gives -1006 without asking OpenXR; a loss while the probe runs gives -1007, or -1006 when the instance is gone. Success stores the new description in `hmd_info`.
- `headset_without_session`: a living session answers as today. Without one, `has_headset()` is asked before the stored description is used; false gives the empty description.
- `destroy_session`: living textures make an `OvrError` with -3010 before the end.

`frame_loop.rs`:

- `begin`: "a frame has begun already" (-1015) comes before the loss and before the check for textures. It depends on the begun frame alone, not on whether the next one is waited.
- `end`: closing gives -6000; then the order of the calls, the layers, the loss, the Vulkan queue.
- `wait`: `alive` again directly after `pump(false)`, so an announced loss does not lead to `xrWaitFrame` in a dying runtime.
- `wait` without a running session: the period is `frames.period()`, else `info.period`.
- `sleep_until_changed` waits at most 100 ms at a time and then, with no lock held, calls `pump(true)`. OpenXR has no way to wait for an event, and otherwise a blocked call would learn of a loss only from another thread. The limit of 30 s stays.

Exports:

- `ovr_GetSessionStatus`, after `pump(true)` and `end_if_stopping()`, in exactly this order, because `headset_there` locks the tracker itself and takes `link`, which stands above it in the lock order:

  ```rust
  let headset = session.headset_there();
  let filled = session.tracker().status(headset);
  ```

  Never `session.tracker().status(session.headset_there())`: Rust makes the guard first, and the thread would lock itself out. The comment in the code says so in one line.
- `ovr_GetDevicePoses` (after the identity poses are written), `ovr_GetInputState` (after a struct of zeros is written), the three vibration calls, `ovr_GetConnectedControllerTypes` and `ovr_GetTouchHapticsDesc` ask `need_runtime`.
- `ovr_Detect` with a running library: service = `!instance_lost()`, headset = `has_headset()`.

Lock order: `eyes` is new at level 10. `has_headset` is called with `RUNTIME` or the read lock of `link` and no lock below them.

### Step 5. The stand-in loader (U5)

New crate `oxivr-testloader`: `crate-type = ["cdylib"]`, workspace lints and versions, dependencies `openxr-sys` and `windows` under `cfg(windows)`. The first lines say that it is a test tool and never part of a package.

It exports `xrGetInstanceProcAddr`, loads `openxr_loader_real.dll` from the program's folder and passes everything on. A macro makes one wrapper for `xrCreateInstance` and for each name in the list `functions!` of `xr.rs`. All OpenXR parameters are pointers or whole numbers, at most six of them, so one type with six `usize` parameters fits every function; on x64 the caller cleans the stack, as `libovr.rs` already relies on. Each wrapper asks `before(name, second argument)` for a forced result, else it calls the real function.

`OXIVR_TEST_LOADER` chooses the mode. The first three act at the 60th `xrWaitFrame` of the process, once:

| Value | Effect |
|---|---|
| `session` | that call and every later non-destroying call give `ERROR_SESSION_LOST`, until `xrDestroySession` |
| `instance` | the same with `ERROR_INSTANCE_LOST`, until `xrDestroyInstance` |
| `event` | the next `xrPollEvent` gives `XrEventDataInstanceLossPending`; calls go on |
| `no-floor` | `xrEnumerateReferenceSpaces` leaves STAGE out of its list and its count; nothing else changes |

In the first row the functions of the instance itself still work: `xrCreateInstance`, `xrGetSystem`, `xrPollEvent`, `xrStringToPath`, both time conversions, `xrGetD3D11GraphicsRequirementsKHR`, the two `xrEnumerate*` questions about the system, `xrCreateActionSet`, `xrCreateAction`, `xrSuggestInteractionProfileBindings` and `xrCreateSession`. After `instance` and `event`, the first `xrDestroyInstance` makes the next three `xrCreateInstance` calls give `ERROR_RUNTIME_UNAVAILABLE`.

`no-floor` works on the filled list after the real call. The first question, which asks only for the count, may keep the larger number; our `enumerate` cuts the list to the second count.

### Step 6. Checks of the test game (U6)

`report.rs`: `Report::left_out(name)` writes only the line `left_out  <group>: <name>` to stderr and nothing into the report, so "every test passed" keeps its meaning.

Group by group in `core` and `picture`:

- `init`: error info before any start `(0, "<unknown>")`, after -3002 `(-3002, a text)`, after shutdown `(0, "ovr_Initialize")`. When initialised: no `RequestVersion` with the same minor gives 0, minor 211 gives -3008. Then two different starts: the first with `ovrInit_FocusAware` only creates a session, asks for the audio device and the headset and ends without a texture; the second has other flags, another minor and another callback, and makes a texture and a stencil question. Both together prove fresh function pointers.
- New group `log callback`: a callback notes thread, level, text and user data. Lines come, all from one thread that is not ours, levels 0 to 2, right user data, no line break at the end; an API error arrives as level 2; the text of `ovr_TraceMessage` does not; none comes after `ovr_Shutdown`, also not during a later start without a callback; a failed start delivers its lines before it returns. **The same failed start (minor 211) twice, each with its own callback: each callback gets an error line.** A callback that asks `ovr_GetHmdDesc(NULL)` does not block the shutdown.
- `errors`: second `ovr_Create` gives -1006 with NULL and a zero LUID, from the same and from another thread, and the first session goes on. `ovr_TraceMessage` with level 7 returns the length. `ovr_Destroy` with a living chain leaves -3010.
- `headset`: the old render description keeps the FOV for every minor.
- `trackers`: in the floor origin each sensor is higher by the head's height difference between the origins; after `ovr_RecenterTrackingOrigin` its pose seen from the head is unchanged. Sample `sensors {eye_level [pose; 3], floor_level [pose; 3]}` holds the absolute poses.
- `status`: sample `start {first_texture, first_frame, status [{time, visible, present, mounted, input_focus, overlay_present}]}`, all times in seconds since the session exists. It holds the first status and every change until the picture has started. For it, the body of `start_picture` becomes a helper with the smallest number of frames (10 today, 90 for the sample) and an observer of the status. **The end condition of `start_picture` stays as it is:** enough frames, and `game.minor < 17 ||` input focus or overlay, because older SDKs have neither field; at most 10 s. So below minor 17 the sample ends after 90 frames.
- `sizes` becomes the threshold check. It starts every version itself, so it runs only when the suite was started with minor 64; else it is `left_out`. That is one run per graphics API. Minors 3, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 20, 21, 24, 25, 36, 37, 42, 43, 52, 53, 64. For each: the three struct sizes as today; name, type 14, three sensors, 320 samples per second; at most 256 boundary points; one eye layer ends with 0 in the header layout of that minor; a cylinder gives -1005 below 25 and 0 from 25 on; another minor gives -3008.
- `samples.eyes` gets `pose` from `ovr_GetRenderDesc2`. `report.rs` documents all new samples.
- `time`: while 50 `Sleep(1)` run without any frame, the library's clock and `Instant` advance by the same time within 10 ms.
- `device poses`: all velocities and accelerations of head and hands are finite in the first answer after `ovr_Create`.
- `textures`, Direct3D 11 only:
  - `CreateUnorderedAccessView` with a NULL description works on an `R8G8B8A8_UNORM` chain with render target and unordered access;
  - 12 rounds, each with a colour chain that is shown, a depth chain, a mirror and a refused description, all destroyed at the end of the round. After each round `ClearState` and `Flush`. From round 2 to round 12 the reference count of the game's device grows by less than one per round. `references` of `picture.rs` becomes `pub`.
- `picture`: a view scale with the right positions and a 30 degree turn gives the same picture; a quad and one eye with a NaN rotation show nothing; a quad with a rotation of length 2 shows as usual.

### Step 7. Loss suites (U7)

New `loss.rs` with the suites `display-lost`, `session-lost`, `runtime-gone` and `runtime-gone-shutdown`. They tell the driver where they are with fixed, numbered lines on stderr.

`codes(game, chain, last_head, gone: bool, r)` checks the table of 0.1. It needs only a begun frame `n`; `n + 1` need not be waited. Wait -6000; begin `n + 1` -1015; end with a wrong index -1015; end `n` with a NULL texture -1005; end `n` twice -6000; both submits -6000; bad description -6000, type 3 -1025, mirror -6000; commit 0, length, index and buffer as before; head at its last pose with status 0; description of the headset unchanged; statistics 0; stencil 0; boundary 1001; second `ovr_Create` -1006. Status: `DisplayLost` 1, `IsVisible` 1, `HasInputFocus` 0, `OverlayPresent` 0, `HmdMounted` equal to `HmdPresent`, and a status call leaves the last error as it was. Then, when `gone`: the calls that give -3003, `HmdPresent` 0, `ovr_Detect` 0 and 0.

**`display-lost`**, twice in a row. Start the picture, wait and begin `n`, wait `n + 1`; a second thread calls wait `n + 2`. After 100 ms it must still be blocked, as in `destroy_during_wait`; then the suite prints `loss 1: blocked`. The suite confirms each state by itself, so the driver never has to guess what the game has seen.

- First loss, **while the headset is off** (trap 7): the main thread polls the status until `HmdMounted` is 0, at most 5 s. `DisplayLost` must still be 0 in that answer, which proves that the headset was off before the loss. Then it prints `loss 1: headset off` and polls until `DisplayLost` is 1. The blocked wait must have returned -6000 within 5 s. `HmdPresent` and `HmdMounted` are 0. `codes`. Print `loss 1: waiting for the headset`, poll until `HmdPresent` is 1; **in that same answer `HmdMounted` is 1**, although nobody has put the headset on, and `DisplayLost` stays 1. Destroy the textures and the session; `ovr_Create` succeeds and the picture starts. The new session tells the truth: `HmdMounted` is 0 as soon as `OverlayPresent` is 1. Print `loss 1: put the headset on`.
- Second loss, after `loss 2: blocked`: **the main thread makes no LibOVR call until the blocked wait has returned -6000**, within 5 s. So the blocked call itself found the loss. Only then the status and `codes`. Leave the textures alive, `ovr_Destroy`, then `ovr_Create` in a loop with one refresh period between two tries. Every failure is -1007; after the first one print `loss 2: no headset yet`, and `ovr_GetHmdDesc(NULL)` has type 0. At the end it succeeds, and the picture starts.
- After each: the game sends frames until `HasInputFocus` is 1, at most 10 s, because the start of a picture may already end while the session is only visible. Then all status fields are normal, the predicted time of index 0 of a new session, asked right after `ovr_Create`, lay between 0.05 s before and 0.5 s after that moment, and the sample `sessions` gets refresh rate and resolution.
- At the end the library's clock and `Instant` have advanced by the same time within 10 ms, although the refresh rate changed. The suite then prints `loss 2: over`, so that the driver closes the headset only after the last check, and ends with `ShouldQuit`.

**The other three** send frames with an overlap until a call fails: wait `n + 1` while `n` is begun, then end `n` and begin `n + 1`. The failing wait therefore always leaves `n` begun. The first code goes into the sample `first_code`. Then `codes`, and:

| Suite | End of the lost session | Then |
|---|---|---|
| `session-lost` | `ovr_Shutdown` alone, session and textures alive | `ovr_Initialize` succeeds at once, picture |
| `runtime-gone` | textures and session destroyed; `ovr_Create` -1006 twice; `ovr_GetHmdDesc(NULL)` empty; `ovr_Shutdown` | `ovr_Initialize` in a loop with one refresh period between tries; each failure -3003 with a text, at least one failure; then picture, stencil question, clean end |
| `runtime-gone-shutdown` | `ovr_Shutdown` alone, session and textures alive | the same loop |

With `display-lost` this covers `ovr_Destroy` with and without textures and `ovr_Shutdown` on a living session, for a lost session and for a lost instance.

`visible_gated` waits while `IsVisible` **or** `HmdMounted` is 0.

### Step 8. Measuring mode (U8)

- `--library <path>`: load exactly this file. Without it the search stays as it is, which finds Meta's library when the program is started without OxiVR.
- `--group <name>`: only this group of `core`; an unknown name is an error. The list of groups becomes `checks::groups(graphics)`, which the parent uses too.
- `--gentle`: see below.
- `--measure <file>`, with `--minor`, `--graphics` and `--library`: for each group of `core` the program starts itself with `--auto --suite core --group <name> --gentle --report <temporary file>`, one child at a time. The child's stderr goes to a file beside the result, so a crash still leaves the answers before it. A child that runs longer than 120 s is ended and named. The parent loads no library itself and takes the version from a child's report. The temporary files are numbered, because group names hold spaces and colons, and deleted at the end.

The result has two parts:

```
# library 1.210.0, minor 64, d3d11
# verdicts, compare line by line
status: visible before the first frame | ok
trackers: count | expected 3, got 0
sizes: every version | left out
buffer access: | ended with exit code 0xc0000005
# values, not to be compared line by line
status: visible before the first frame = 1
trackers: sensors = {"eye_level":[...],"floor_level":[...]}
status: start = {"first_texture":0.012,...}
```

- `answers(group, stderr) -> (verdicts, values)` is a pure function. It takes lines that start with `pass`, `fail`, `needs_human` or `left_out` and two blanks, splits them at the double blanks, `expected ` and the last `, got `, and ignores all other lines.
- The samples of the child's report follow as `group: key = JSON`. For the group `audio` no values are written, because they are names of devices of this PC.
- Only the version of the library goes into the file, no path. With `--report` it also writes the usual report with one test per group, "ran to its end". Exit code 0 when every child did, else 1.

`Report::gentle` leaves out what would change the player's setup or can end the process in the original; each such check is a `left_out` line. To cover:

- setup and others: every property setter and the checks that read the value back, the camera call with a valid name, `ovr_RequestBoundaryVisible`;
- crashes and races of the original: NULL outputs of `ovr_Create`, statistics below minor 14 and sound; NULL device list; NULL layer list with a count; use of a destroyed chain; buffer functions of another API; OpenGL calls without a context; the Vulkan queue before the physical device; the callback that calls LibOVR; **`ovr_Destroy` while another thread waits in a frame call** (`destroy_during_wait` of the group `frames`: the original frees the session under the waiting thread, so the result could change from run to run).

Never in the measuring mode: HUD settings, telemetry calls, stopping a service.

Unit tests on Linux: the new options and their bad combinations; `answers` with all four results, foreign lines, texts that contain ` expected ` and a cut last line; the writing of samples and the missing values of `audio`.

### Step 9. End-to-end tests (U9)

`Control::device(settings)` posts to `/v1/device`, `Control::presence(present)` to `/v1/presence`. `Driver::close` gets a variant that takes allowed results and returns the whole trace. `run::with_stand_in(name)` copies the programs and all DLLs beside them into a folder of the test, because Mesa's drivers must come along. There `openxr_loader.dll` is called `openxr_loader_real.dll`, and `oxivr_testloader.dll` takes its place. The mode goes through `Graphics::environment`.

| Test | What it proves |
|---|---|
| `xr::taken_off` | `follow` with `XR_EXT_user_presence`: recenter first; taken off: mounted 0, present 1, focus 0, visible 1; on: 1. `VISIBLE` (menu): visible 1, focus 0, overlay 1, mounted 1. `SYNCHRONIZED`: visible 0, overlay 0. Standby and back: the picture returns and head and hands are in the same origin as before |
| `xr::mounted_gated` | suite `visible-gated` with `XR_EXT_user_presence`: taken off, standby, limit lifted while still off. The driver waits until the session is `VISIBLE`, so the game did end its first frame of the restarted session (trap 2), then until no frame comes for 0.5 s; then the headset is put on and frames come back |
| `xr::changed_headset` | `ipd_mm=70`: the next eye poses are 70 mm apart and the views fit the simulator; `fov_left=-55`: the game's FOV and the angles of the views stay |
| `xr::display_lost`, `graphics::d3d12_display_lost`, `opengl_display_lost`, `vulkan_display_lost` | the exchange below, with `XR_EXT_user_presence` |
| `xr::session_lost`, `xr::runtime_gone`, `xr::runtime_going` | the stand-in with `session` and suite `session-lost`, `instance` and `runtime-gone`, `event` and `runtime-gone-shutdown`; `first_code` is -6000, -1006 and -6000 |
| `graphics::d3d12_runtime_gone`, `opengl_runtime_gone`, `vulkan_runtime_gone` | the stand-in with `instance` and suite `runtime-gone-shutdown`: a lost instance, and `ovr_Shutdown` on a lost session with living textures, in every graphics API; `first_code` is -1006 |
| `xr::no_floor` | the stand-in with `no-floor` and the suite `core` with minor 37, so that `sizes` is left out: everything passes, the head is 1.675 m higher in the floor origin, the sample `boundary` is null |
| `xr::measure` | `--measure` at minor 16 through the launcher: exit code 0, every group ran to its end, every verdict is `ok` or `left out`, and the values hold `sensors` and `start` |
| `xr::uneven_eyes`, extended | minor 16: both poses of `ovr_GetRenderDesc2` have no rotation; minor 64: 5 and -5 degrees |

The driver of the four `display_lost` tests answers the suite's lines:

| Line of the suite | Driver |
|---|---|
| `loss 1: blocked` | presence false |
| `loss 1: headset off` | `headset=0`, then `LOSS_PENDING`. Only now, because a lost session never gets the presence event (0.3) |
| `loss 1: waiting for the headset` | `headset=1`; the presence stays false |
| `loss 1: put the headset on` | presence true; the new session runs by then, so the command cannot get lost |
| `loss 2: blocked` | `default_refresh=72` and `eye_width=640`, which only the new session reports; `headset=0`, then `LOSS_PENDING` |
| `loss 2: no headset yet` | `headset=1` |
| `loss 2: over` | closes the headset |

`ERROR_FORM_FACTOR_UNAVAILABLE` is an allowed result there.

**`xr::measure` does not audit the trace.** About 30 processes write into one trace file with their own clocks and handles, so its rules cannot be applied; `core_minor_16` applies them to the same groups. The test judges the exit code, the measurement, the report and the validation log; the check of that log becomes a function of its own that `assert_clean` calls too.

Time: one run of `core` is a small part of the `xr::` suite, which took 95 s in all in M2. About 30 process starts add roughly 1 s each. The estimate is below 90 s, but a limit must not depend on it, so `Program::finish_within(limit)` is new, `finish` calls it with 180 s, and this test uses 300 s.

The trace rules stay strict for all other tests. If a run with several `ovrSession` breaks a rule of `trace.rs`, the rule is corrected only when the spec allows the order.

### Step 10. Documents (U10)

- `docs/plans/milestone-5.md`: this plan.
- `docs/libovr-behaviour.md`: a section 13 "Changing and failing states" with 0.1, the sources of the status fields, what changes in a live session, the start and callback rules, and the complete table of version thresholds, with marks and addresses, in our own words. Corrections in place:
  - section 2: a lost service gives -1006 only to the waiting call, later calls -6000;
  - section 4: the straight FOV formula; the old render description only leaves the rotation out;
  - section 5: with `ovrInit_Debug` a failed connection returns 0;
  - section 10: only the position of `HmdToEyePose` counts; depth uses sample `SampleCount / 2`; rotations are normalised, NaN draws nothing;
  - section 11: the desktop app can set `ShouldRecenter`; the policy bit of the head pose starts at 0.
- `docs/differences.md`: state "milestone 5".
  - Removed: log callback, second `ovr_Create`, `ovr_BeginFrame` before the first texture, sensors, the row on turned displays below SDK 1.17 (the formula is known now and the old render description follows the original), and the old row on `HmdMounted`.
  - **Reworded:** the row that says that `ovr_GetHmdDesc` without a session keeps its result until `ovr_Shutdown`. New meaning: the result is kept until the next successful `ovr_Create`, which replaces it, and the answer is empty while the headset is gone.
  - "permanent" instead of "original unknown": `ShouldRecenter` and `DepthRequested` (only Meta's app sets them), the head pose without focus, the stencil rotation with its reason, depth samples (exact in D3D11 and Vulkan, the driver's choice in D3D12 and OpenGL).
  - Split: a NaN pose behaves as in the original; the zero rotation stays "original unknown".
  - New, each with its reason: after a loss `IsVisible` is 1 also when the game was hidden before; after a loss `HasInputFocus` is 0, the original keeps the last value; **`HmdMounted` is 1 while a session starts, until its first frame, and after a loss it equals `HmdPresent`, because OpenXR reports the presence only for a running session; the original goes on asking the sensor**; `OverlayPresent` is 1 whenever the game is visible without focus, also with the headset off, because OpenXR does not say why; an unplugged headset shows only when OpenXR reports the session as lost; `ovr_EndFrame` reports the loss at once; -1006 only for the call that finds the lost runtime itself, -6000 when the loss was announced; after a loss no live poses, no boundary (1001) and the stencil of a full view; a loss during the creation of the first texture also makes input, pose, vibration and boundary calls give -6000; `ovr_Shutdown` ends a living session, later calls give -1002; `ovrInit_Debug`; texts of the log callback are ours; the IPD is not limited to 50-80 mm.
- `docs/test-coverage.md` (new): a table "Behaviour | Tests". One row per kind of behaviour that a game can see through LibOVR, in our own words, without numbers from or references to other lists. Areas: loading and exports; start, versions, errors, log; clock and prediction; status and each kind of loss, also with the headset off; frame order, blocking, pacing; statistics; headset description, FOV, eye poses, texture sizes; head, hands, held poses, origins, recentering, sensors, missing floor; controllers, dead zones, active controller, pad; constant and sample vibration; boundary; sound devices, WAV and clips; properties; textures per API, formats, views, samples, mips, cubes, arrays, second device, failed creation and leftovers; every layer type, viewport, origin at the bottom, blending, depth, head-locked; mirror; stencil; Vulkan lists; repeated start and end in one process; IPD, FOV, refresh rate and size changes. Tests are named as `module::test` or `suite/group`. What only a person can judge says "person". The rows of 0.5 name their new tests. This unit only writes down what exists; if a row still has no test, that is a finding for the orchestrator and never a silent "person".
- `crates/oxivr-testgame/tests/checklist.rs`: reads the list and fails when a named test has no `fn` with that name below `crates/`, when a named group is missing in the test game, or when a row has no test and no "person".
- `README.md`: state; point list for M5 (section 4); how to measure Meta's library; the new crate in the table; links. The old points with `core` and `visible-gated` now say that the headset must be worn, because `HmdMounted` is real now.
- `ci/XRMIMIC.md`:
  - M5 adds no requirement either ("Milestones 2 to 5").
  - "What must stay as it is" gets `LOSS_PENDING`, `/v1/presence`, `/v1/device` with the keys used, `XR_EXT_user_presence` with the moments of its event, the presence that the next session takes over, and **that a session leaves `READY` only with its first successful `xrEndFrame`**.
  - "Limits that stay": the row that says that `VISIBLE` comes right after `xrBeginSession` without a frame is wrong at `133fcf8`. It becomes "`READY` comes at once; `SYNCHRONIZED` and later states only with the first `xrEndFrame`". Its decision keeps the late `READY` as a unit test and names `xr::mounted_gated` for the start with a frame. The row about failing calls names the stand-in, and the row about the refresh rate says what replaces the extension.
  - `docs/xrmimic-requirements.md` stays: it is a dated copy for an older commit, as its first line says.
- No user name, machine name, local path or place of files outside the repo in any of them.

### Assumptions

- A1. SteamVR reports a loss by the state, the event or the error codes of the spec. If it returns another error for ever, `ovr_Create` gives -1006 or -1007 and a new `ovr_Initialize` still helps.
- A2. SteamVR sends the presence event as the spec demands. Without it `HmdMounted` equals `HmdPresent`, as today.
- A3. The simulator sends `LOSS_PENDING` at once also while no frame call runs, and the presence event at the next `xrPollEvent`; its source says so. The status polls of the main thread make that call.
- A4. A call that is blocked inside `xrWaitFrame` ends when the runtime ends. Nobody can end it from outside.
- A5. Sixty calls of `xrWaitFrame` lie after the start of the picture and before the end of any suite that uses the first three modes of the stand-in; those suites send frames until the loss.
- A6. Meta's runtime may be newer than 210 on the player's PC; the first line of the measurement names it.
- A7. On Meta's library, listed deviations show as verdicts that are not `ok`. That is wanted: the list explains them.
- A8. Trap 6 has no end-to-end test: the simulator cannot fail exactly the change of the device and the probe after it. The rule is five lines that use neither the link nor an `OvrError`, and the review reads them.

## 4. Verification

On the Linux host, for every unit:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

On GitHub Actions: all jobs green. 5 `swap::` tests, **29 `xr::` tests** (20 old, 9 new), **17 graphics tests** (D3D12 5, OpenGL 6, Vulkan 6), the unit and WARP tests and the D3D12 debug layer check. Every threshold of the behaviour doc appears on both sides in `sizes`; the one at 17 for eye poses in `uneven_eyes`; the ones above 64 change only the headset's name, which OxiVR keeps fixed.

**For a person with a headset** (about 15 minutes):

1. `.\oxivr-launch.exe .\oxivr-testgame.exe --play`: take the headset off for a minute and put it on again. Picture, hands and place in the room are as before.
2. Open and close the SteamVR menu. The hands disappear and come back.
3. If the headset allows it: change IPD and refresh rate. The picture stays right.
4. Close SteamVR while the room runs. The program ends by itself or says what was lost; it does not hang. Start SteamVR and the room again.
5. The same as point 4 in a real game.
6. Send the folder `%LOCALAPPDATA%\OxiVR\logs`.
7. Only with a Meta headset and its software, with no other VR program running and unknown sources allowed: `foreach ($minor in 3,16,24,37,64) { .\oxivr-testgame.exe --measure "meta-$minor.txt" --minor $minor }`, and the same through `oxivr-launch.exe` with `oxivr-$minor.txt`. `Compare-Object (Get-Content oxivr-64.txt) (Get-Content meta-64.txt)` shows the differences; only those above the heading of the values count as faults.

## 5. Risks

| Risk | What we do |
|---|---|
| `IsVisible` and `HmdMounted` are 1 after a loss, so a game may render for nothing while nobody wears the headset | One frame call later it has -6000. The other way round it would hang for ever |
| SteamVR ends the game's process when it quits | Then no code of ours runs. Point 4 of the human list shows it |
| SteamVR keeps state of the old instance in the process | Destroying and creating follows the spec; `runtime_gone` proves our side. If a real SteamVR refuses, `ovr_Initialize` gives -3003 and the log names the code |
| `HmdMounted` is 1 while a session restarts and nobody wears the headset, until the session has its first frame | A game that waits for it would otherwise never start again. The presence decides as soon as the state leaves `READY` |
| `xrGetSystem` is slow | It runs in the status call only after a loss, and in `ovr_GetHmdDesc(NULL)` only without a session |
| The callback of a game blocks for ever | `ovr_Shutdown` waits for it, as in the original. No lock of ours is held meanwhile |
| A game that calls `ovr_Initialize` without a pause while the runtime is down fills the log | Two lines per try instead of one. Each try also loads the runtime, which limits the number of tries |
| The stand-in hides a fault of the real loader | Only seven tests use it; all others use the Khronos loader |
| `sizes` starts the library 22 times | Only in the four runs of `core` with minor 64, one per graphics API; the limits of the jobs are 30 and 60 minutes |
| The reference count of the device is noisy, because Direct3D 11 destroys objects late | The check allows less than one reference per round over 10 rounds, so only a real leak in every round fails it |
| The changed SPIR-V fails on a real driver | It is the same instruction with another constant; the checksum guards the words, CI runs it on Mesa, and the room test on a real card shows depth |
| A check for the measuring mode still ends Meta's process | Its group ends with the exit code in the file; the other groups run |
| The list of behaviours grows stale | `checklist.rs` fails when a test is renamed or removed |

## 6. Units

The Linux host cannot run Windows programs, so facts that only Windows shows are checked by reading the code twice. Tests have no fixed sleeps where a line, a state or an event can be waited for, and every wait has a deadline.

Every unit writes its tests first, keeps the conventions of the file (short English comments that say why, `#![cfg(windows)]`, no `unwrap` on foreign data) and passes the commands of section 4 by itself. Commits are made by the orchestrator, without attribution lines.

- **U1**
  - goal: State rules: status, presence with the rules for `Ready` and for a loss, sticky exit request, visibility after a loss, nothing to begin or end after a loss, live period, the constant -3010 (step 1).
  - files: `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/lifecycle.rs`, `crates/oxivr-core/src/frame.rs`
  - dependsOn: none
- **U2**
  - goal: Corrections of picture and geometry: layer poses, live eye poses, `HmdToEyePose`, old render description, sensors, depth sample, stencil rotation (step 2).
  - files: `crates/oxivr-core/src/layers.rs`, `crates/oxivr-core/src/compose.rs`, `crates/oxivr-core/src/optics.rs`, `crates/oxivr-core/src/tracking.rs`, `crates/oxivr/src/compose.hlsl`, `crates/oxivr/src/compose.rs`, `crates/oxivr/src/vulkan.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/stencil.rs`
  - dependsOn: none
- **U3**
  - goal: Log callback, start errors, a log line for every failed start, rules of a second `ovr_Initialize`, trace levels (step 3).
  - files: `crates/oxivr/src/log.rs`, `crates/oxivr/src/guard.rs`, `crates/oxivr/src/exports/system.rs`
  - dependsOn: none
- **U4**
  - goal: Loss of session, instance and headset in the DLL: codes, waking, recovery, headset question without a link, no session call after a loss, presence event (step 4).
  - files: `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/exports/system.rs`, `crates/oxivr/src/exports/tracking.rs`, `crates/oxivr/src/exports/input.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/mirror.rs`, `crates/oxivr/src/exports/opengl.rs`, `crates/oxivr/src/exports/vulkan.rs`, `crates/oxivr/src/exports/stencil.rs`
  - dependsOn: U1, U2, U3
- **U5**
  - goal: The stand-in for the OpenXR loader with its four modes (step 5).
  - files: `Cargo.lock`, `crates/oxivr-testloader/Cargo.toml`, `crates/oxivr-testloader/src/lib.rs`
  - dependsOn: none
- **U6**
  - goal: Test game: start, log callback, errors, sensors, all version thresholds, corrected picture rules, the missing checks of 0.5 and the samples for the measuring mode (step 6).
  - files: `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/picture.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/report.rs`
  - dependsOn: U1
- **U7**
  - goal: Suites `display-lost` (first loss with the headset off), `session-lost`, `runtime-gone` and `runtime-gone-shutdown`; `visible-gated` also waits for `HmdMounted` (step 7).
  - files: `crates/oxivr-testgame/src/loss.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/report.rs`
  - dependsOn: U6
- **U8**
  - goal: Measuring mode with `--library`, `--group`, `--gentle` and `--measure`, verdicts and values (step 8).
  - files: `crates/oxivr-testgame/src/measure.rs`, `crates/oxivr-testgame/src/main.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/answers.rs`, `crates/oxivr-testgame/src/controls.rs`, `crates/oxivr-testgame/src/space.rs`, `crates/oxivr-testgame/src/stencil.rs`, `crates/oxivr-testgame/src/d3d12.rs`, `crates/oxivr-testgame/src/opengl.rs`, `crates/oxivr-testgame/src/vulkan.rs`
  - dependsOn: U7
- **U9**
  - goal: End-to-end tests for states, losses in all four graphics APIs, changed headset, missing floor and measuring mode; the stand-in in the artifact of the graphics jobs (step 9).
  - files: `.github/workflows/ci.yml`, `crates/oxivr-testgame/tests/e2e/main.rs`, `crates/oxivr-testgame/tests/e2e/control.rs`, `crates/oxivr-testgame/tests/e2e/trace.rs`
  - dependsOn: U4, U5, U8
- **U10**
  - goal: Documents, the public list of behaviours and the test that checks it (step 10).
  - files: `docs/plans/milestone-5.md`, `docs/test-coverage.md`, `docs/libovr-behaviour.md`, `docs/differences.md`, `README.md`, `ci/XRMIMIC.md`, `crates/oxivr-testgame/tests/checklist.rs`
  - dependsOn: U9

Order of work: U1, U2, U3 and U5 start at once. U6 follows U1, and U4 follows U1, U2 and U3. Then U7, U8, U9, U10. The new Windows tests can only be green when U1-U9 are in, so the first push comes after U9.
