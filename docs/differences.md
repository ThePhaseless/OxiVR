# Differences between OxiVR and Meta's software

State: milestone 6. The reference is Meta's library in version 210, described in [libovr-behaviour.md](libovr-behaviour.md). Milestones M1–M8 are described in [milestone-1.md](plans/milestone-1.md), and milestones 2–6 in more detail in [milestone-2.md](plans/milestone-2.md), [milestone-3.md](plans/milestone-3.md), [milestone-4.md](plans/milestone-4.md), [milestone-5.md](plans/milestone-5.md) and [milestone-6.md](plans/milestone-6.md).

The column "Until" says what happens to the difference next:

- **milestone open**: the plan does not say when we will take it on.
- **permanent**: it stays, because we chose it or because OpenXR gives no other way.
- **original unknown**: we do not know what Meta's library does, so we chose a safe behaviour. We will change it when we learn how the original behaves.

## What is still missing

9 functions return -1009 with the text "is not supported" and leave an entry in the log. The first two rows of the table cover seven of them. The other two, `ovr_EnumerateInstanceExtensionProperties` and `ovr_GetInstanceProcAddr`, give -1009 in the original as well, so they are not a difference.

| Difference | Until |
|---|---|
| `ovr_SetExternalCameraProperties` with valid arguments. The original sends the camera settings to its service. | milestone open |
| Hands without controllers (`ovr_GetCurrentHandInputState`, `ovr_GetHandPose`, `ovr_GetHandSkeleton`, `ovr_GetHandMesh`) and the internal functions `ovr_Lookup` and `ovr_QueryDistortion`. The hand functions give -1009 in the original too when the headset is not connected through Link. | milestone open |
| `ovr_SetClientColorDesc` checks its arguments and returns 0, but changes nothing in the picture | permanent |
| Properties whose values in the original we do not know (for example `TextureSwapChainDepth`, `PixelPersistence`, `DK2Latency`) give the default value passed by the game, without an error | permanent |
| Settings written with `ovr_SetInt`, `ovr_SetFloat` and similar functions can be read back, but do not change the picture | permanent |

## Headset and start

| Difference | Until |
|---|---|
| Always "Oculus Rift CV1". The original gives games with SDK 1.37 and newer the real model or another one. | permanent |
| The vendor and product id, the serial number and the firmware version of the headset are zero or empty, and so are `AvailableHmdCaps` and `DefaultHmdCaps`. The numbers of a real Rift would be made up. | permanent |
| `MaxEyeFov` equals `DefaultEyeFov` for every SDK version. The original does this only for SDKs older than 1.17. | permanent |
| Both eyes get mirrored fields of view, and when they differ, the wider of the two | permanent |
| The number of pixels per tangent of the angle is the larger of the values of both eyes. The original also gives one pair for both eyes. | permanent |
| `ovr_GetHmdDesc` without a session remembers its result until the next successful `ovr_Create`, which replaces it. The original asks every time. When there is no headset, the description is empty, as in the original. | permanent |
| The distance between the eyes is the one that OpenXR gives. The original accepts only 50–80 mm and takes 63.5 mm instead of anything else. | permanent |
| In a game started by OxiVR, the event `OculusHMDConnected` always says that the headset is connected. `ovr_Detect`, which is built into the game, uses it. A missing headset shows only in `ovr_Create`, which returns -1007. | permanent |
| `ovr_Create` does not wait 500 ms for the headset. When the headset is there and the OpenXR runtime does not begin the session, it waits up to 30 s for the session and returns -1006. | permanent |
| `ovr_Create` with a null pointer for the session returns -1005, and it skips a null pointer for the LUID. The original crashes the game. | permanent |
| `ovr_Initialize` does not check the Windows version (-3005) or a remote desktop (-3024) | permanent |
| `ovr_Initialize` with the flag `ovrInit_Debug` returns -3003 when there is no OpenXR runtime. The original returns 0 then, and only `ovr_Create` gives the error. | permanent |
| The texts passed to the log function given in `ovr_Initialize` are our own. The thread, the levels and the end of the calls are as in the original. | permanent |
| The log function may also call LibOVR during `ovr_Shutdown`. The original can hang then. | permanent |
| `ovr_Shutdown` also ends a session that the game did not destroy. Later calls with that session give -1002. The original leaves it in the state of a lost service. | permanent |

## Session status

| Difference | Until |
|---|---|
| `HmdMounted` is 1 from the start of the session until its first frame, and after the display is lost it equals `HmdPresent`. OpenXR says whether the player wears the headset only while a session runs. Otherwise a game that waits for `HmdMounted` would never send a frame. The original asks the sensor all the time. | permanent |
| When the OpenXR runtime does not know the sensor for a worn headset (`XR_EXT_user_presence`), `HmdMounted` always equals `HmdPresent` | permanent |
| `OverlayPresent` is 1 whenever the game is visible without `HasInputFocus`, also after the headset is taken off. OpenXR does not say why the game lost input. | permanent |
| `IsVisible` is true as long as the OpenXR session needs frames to get going, also after a restart. Without this, a game that waits for `IsVisible` would stay with a black picture. | permanent |
| `ovr_GetSessionStatus` itself ends an OpenXR session that the system has stopped. This also brings back a game that only asks for the status meanwhile. The function still does not wait for a frame. | permanent |
| `ShouldRecenter` is always 0. In the original only Meta's app sets it. | permanent |
| `DepthRequested` is always 0. In the original only Meta's app sets it. | permanent |

## Loss of the headset and of the OpenXR runtime

| Difference | Until |
|---|---|
| Unplugging the headset shows only when the OpenXR runtime reports the loss of the session. In the original `HmdPresent` changes at once. | permanent |
| After the display is lost, `IsVisible` is 1, also when the game was hidden before. The exception is a game with `ovrInit_Invisible` that the player did not see. The original keeps the last value. A game that sends frames only while it is visible learns of the loss from the code of the next frame, so with 0 it would stay with a black picture for good. | permanent |
| After the display is lost, `HasInputFocus` is 0, because controller data will not come any more. The original keeps the last value. | permanent |
| `ovr_EndFrame` reports the loss (-6000) at once. In the original the first frame after the loss still returns 0, because the service answers later. | permanent |
| Only the call that itself notices that the OpenXR runtime is gone gets the code -1006. When the runtime announces its end, the frame calls give -6000 at once. | permanent |
| After the display is lost, the head and eye poses stay at the last known ones, there is no room boundary (1001), and the stencil mesh shows the whole field of view. The original keeps answering from the data that it has. OpenXR does not allow questions to a lost session. | permanent |
| When the display is lost while the first texture is being created, the calls for buttons, device poses, vibration and boundary give -6000 too. There is no OpenXR session left to ask then. | permanent |

## Frames and statistics

| Difference | Until |
|---|---|
| The OpenXR runtime sets the frame pacing, not Meta's formula with smoothed CPU and GPU times | permanent |
| The predicted time of a frame comes from OpenXR and is computed anew for every question. The original remembers the results for the last 8 indices. | permanent |
| While the session is stopped, the game gets frames at the previous pace, and the picture is dropped | permanent |
| The statistics have one entry per frame that the game finished, not per refresh of the headset | permanent |
| The refresh and frame numbers, the number of dropped frames and the CPU time of the game are real. Both `CompositorCpuStartToGpuEndElapsedTime` and `CompositorGpuEndToVsyncElapsedTime` are -1, the performance scale is 1, and the rest is 0. | permanent |
| A null pointer in `ovr_GetPerfStats` gives -1005 for every SDK version. The original crashes the game with SDKs older than 1.14. | permanent |

## Tracking

| Difference | Until |
|---|---|
| The OpenXR runtime predicts poses in the future. The limit of 0.25 s is the same, but there is no extra restriction for a headset that hardly moves. | permanent |
| The time stored with a pose is the time that the game asked for, after limiting. The original counts it from the last sensor sample. | permanent |
| Accelerations are always 0, because OpenXR does not give them | permanent |
| After tracking is lost, the head stays at its last pose with status 0 | original unknown |
| Without `HasInputFocus` both hands have the neutral pose and status 0 in every game, also in one started with `ovrInit_FocusAware` or `ovrInit_Invisible`. The original leaves the hands to those games, but OpenXR gives no controller data then. | permanent |
| `ovr_GetDevicePoses` and `ovr_GetTrackingState` without `HasInputFocus` always give the real pose of the head. The original does the same, unless Meta's app forbids it for the game. | permanent |
| `ovr_GetDevicePoses` with an empty device list returns -1005. The original crashes the game. | permanent |
| The origin of the room on the floor also moves when the view is recentered in the system menu, even when the OpenXR runtime then moves only the origin at eye height | permanent |
| When the OpenXR runtime does not know the floor, we assume it 1.675 m below the eyes | permanent |
| The artificial sensors stand in the room at eye height. They stand still as in the original, but we do not know the original height. | original unknown |

## Controllers and vibration

| Difference | Until |
|---|---|
| Both Touch controllers count as connected until OpenXR first answers whether they are there. It answers only when the game has `HasInputFocus`. Without it the last known answer stays. The original knows the controllers right after `ovr_Create`. | permanent |
| Pointing and thumbs-up end only when the finger touches a button. In the original it is enough that the finger comes near. | permanent |
| The `NoDeadzone` fields equal the `Raw` ones, and the time of the button state is the current time. The original smooths the analog values and gives the time of the sensor sample. | permanent |
| Without `HasInputFocus`, a game started with `ovrInit_Invisible` gets no data from the Touch controllers: `ovr_GetInputState` returns 0 and nothing but zeros, also for pointing and thumbs-up. Its vibration does not work either, constant or from samples, and the sample functions return 1002. OpenXR gives no data then and skips vibration. The original serves such a game normally. | permanent |
| Vibration from samples has the precision of one frame. It begins with the next `ovr_EndFrame`, and a pulse shorter than a frame lasts a whole frame. | permanent |
| We check the limit of 2.5 s for gamepad vibration at the next call that ends a frame or asks for the session status or the buttons. When the game makes none of these calls for a long time, the gamepad vibrates longer. | permanent |
| There is never an Oculus Remote | permanent |
| `ovr_GetControllerPositionUncertainty` always gives 0 for a connected controller, because OpenXR does not know this value | permanent |

## Room boundary and sound

| Difference | Until |
|---|---|
| The room boundary is a rectangle, the same for both boundary types. OpenXR gives only a rectangle. | permanent |
| `ovr_RequestBoundaryVisible` does not show the boundary. The OpenXR runtime decides when it is visible. | permanent |
| The speakers and the microphone are the default devices of Windows. In the original Meta's app chooses them. | permanent |
| A null pointer for the result in the sound functions gives -1005. The original crashes the game. | permanent |
| `ovr_ReadWavFromBuffer` reads data only up to the end of the buffer, even when the header gives a larger size. The original reads on. | permanent |

## Textures

| Difference | Until |
|---|---|
| `ProtectedContent` always gives -6005. The original accepts it when the monitor and the graphics card support HDCP. | permanent |
| The handle of a destroyed texture gives -1005, and `ovr_DestroyTextureSwapChain` skips it. The original uses it all the same and can crash the game. | permanent |
| `ovr_CommitTextureSwapChain` returns -6001 only for a static texture that some frame has already shown. The queue of other textures never fills up: two commits in one frame show the second of them. | permanent |

This is not a difference: a depth texture with the `DepthStencil` flag has no fixed format (it is "typeless") both with us and with Meta. The game must give a format when it creates a depth view. An empty view description works in neither library.

## Direct3D 12, OpenGL and Vulkan

| Difference | Until |
|---|---|
| The picture of a Direct3D 12, OpenGL or Vulkan game is copied once per frame, on the graphics card, into our textures. In the original the game draws straight into the textures of the library. | permanent |
| When an OpenGL or Vulkan driver cannot share one texture or any of them, their picture goes through the computer's memory. This is slower, and the reason is in the log. The original refuses such a game. | permanent |
| The first use of OpenGL or Vulkan checks once whether synchronization shared with Direct3D 11 works. With a broken driver this takes up to 5 s. | permanent |
| An error while the picture is copied into the mirror texture of a Direct3D 12, OpenGL or Vulkan game does not fail the frame. The headset already has its picture, the mirror keeps the last one, and the error is in the log. | original unknown |
| A Vulkan game on another graphics card than the one the headset is connected to works through the computer's memory or not at all, depending on the driver. The original gives -1009 or -1015. | permanent |
| Without a current OpenGL context, creating a texture and a frame with a new picture give -3000, and destroying skips the cleanup in OpenGL. The original crashes the game. | permanent |
| After our calls the OpenGL state is always the same as before them. The original leaves it changed on AMD cards. | permanent |
| An OpenGL or Vulkan texture has exactly the format and the number of samples that the game asked for. When the Vulkan driver does not have them, the game gets -1009. On AMD cards the original gives some textures 1 sample and the format D32, and loses the stencil or the alpha channel. | permanent |
| Cube textures in Vulkan allow a cube view. The original does not set the flag that this needs. | permanent |
| A function that gets a texture for another API than the one it was created in gives -1005. The original crashes the game or gives a texture that the game cannot use. | permanent |
| `ovr_SetSynchronizationQueueVk` can be called before `ovr_GetSessionPhysicalDeviceVk`. The original crashes the game then. | permanent |
| Of a depth texture with several samples per pixel we show one sample, the same one as the original, only in Direct3D 11 and Vulkan. In Direct3D 12 we take the smallest value, and in OpenGL the driver chooses the sample. | permanent |

## Layers

| Difference | Until |
|---|---|
| We combine all layers into one picture per eye. When a frame is late, panels in the world are corrected only by rotation. The original also corrects their position. | permanent |
| A head-locked layer beside other layers follows the head only at the frame rate of the game, so it can shake when frames are late. Frames in which all layers are head-locked are not affected. | permanent |
| A `Direct` layer is shown without distortion, over the whole field of view of the eye. In the original the game passes a picture in it that is already distorted for the lenses. | permanent |
| The undocumented layer types 9 and 12 give -1005, and undocumented flags are ignored. The original accepts these types. | permanent |
| A texture of the wrong kind in a layer, for example a cube in a panel, shows nothing | original unknown |
| We read depth from one point of the texture, without smoothing | permanent |
| A cylinder with the origin of the picture at the bottom left and with a part of the texture shows the whole part, like the other layers. The original computes the offset wrongly and shows only some of it. | permanent |
| Several `EyeFovMultires` layers in one frame work at the same time | permanent |
| A zero rotation of a layer becomes the neutral one, and an eye layer position that is not a number becomes zero. OpenXR would refuse a frame with such a pose. | original unknown |
| An empty layer list with a count above 0 gives -1005. The original crashes the game. | permanent |

## Mirror on the monitor and field-of-view stencil

| Difference | Until |
|---|---|
| `PostDistortion` and `ovr_CreateMirrorTextureDX` give a flat picture. The original shows a picture distorted for the lenses in them. | permanent |
| The mirror options that add system layers (0x08, 0x10 and 0x20) add nothing | permanent |
| A failed creation of the mirror does not bind the session to the game's graphics device | permanent |
| The shapes of the stencil mesh come from the mask that the OpenXR runtime gives, and we compute `VisibleRectangle` ourselves. Without a mask the whole field is visible. | permanent |
| When the game passes a rotation in `HmdToEyeRotation` that differs from the real rotation of the eye, the mesh is converted to it. The original ignores this rotation. On a headset with rotated displays the mesh would then cover visible parts of the picture. | permanent |
