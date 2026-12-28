# OxiVR: detailed plan for milestone 2, the complete Direct3D 11 picture

Binding source: `docs/project.md`. Reference: Meta's runtime 210. "The behaviour doc" is `docs/libovr-behaviour.md`, "the deviation list" is `docs/differences.md`. M1 is done and the pinned XRMimic is on `main` (`5c88d09`). This plan starts there.

Marks: [O] read in Meta's machine code, [I] inferred, [U] unknown.

## 0. Facts this plan is built on

Unit U14 folds these facts into the behaviour doc.

### 0.1 Meta's rules

**Order of checks**
- Layers are checked in list order and the first error is returned. Within one layer: type, left or only texture NULL (-1005), the type's own checks (-1005), then never-committed chains (-6002) in the order colour left, colour right, depth left, depth right. [O] 180172a40, 1801a13a0
- Types 1, 2, 3, 5, 6 (Direct), 7, 8, 10 are accepted. 4, 11 and 13 give -1005. 9 and 12 are accepted but undocumented. 0, negative numbers and numbers above 13 are an empty slot.
- With a requested minor below 25 a cylinder also fails with -1005, because its short header form is unknown to the runtime. [O] 18018af80
- Cylinder: aspect not > 0, radius not > 0, angle not inside (0, 2 pi) give -1005, in that order. NaN fails. Cube with the bottom-left flag gives -1005.
- More than 16 layers are cut without an error. A layer never survives from the frame before.

**Viewports.** No layer type checks the viewport. [O] SRV 140307850, shader at file offset 0x66b890
- Width or height zero or negative: the layer is not drawn, success. On one eye only: only that eye is empty.
- Partly outside: the inner part is drawn, the rest is transparent black, and the geometry still follows the full rectangle. Wholly outside: nothing, success.
- There is no "zero means the whole texture" rule.
- Quad size 0 or NaN: nothing. Negative quad size: mirrored on that axis.
- A pixel is drawn only when `left < u < right` and `top < v < bottom`, four comparisons that are all false for NaN. So a NaN anywhere in the geometry draws nothing.
- All flat layers fade over the outer 0.2 % of the viewport on each side: colour and alpha are multiplied by `saturate(500 * relative distance to the edge)`.

**Blending.** `result = layer.rgb + below.rgb * (1 - layer.a)` for every type, eye layers and cube included. Colour is clamped to 0..1 first. The background is black and the final alpha is not used. BGRX samples alpha 1. Slot 0 is at the bottom; empty slots are skipped.

**Bottom-left flag.** [O] SRV 1402e7b20, 140304950
- The viewport stays in picture coordinates (y from the top of the picture) and the sample row is mirrored over the whole texture: `v_texture = 1 - v_picture`. So a viewport `y, h` reads the memory rows `H-y-h .. H-y`, bottom row first.
- EyeMatrix: only the viewport is mirrored, the matrix gives texture coordinates as they are.
- Cylinder with a partial viewport uses an offset that does not match its limits, so only the overlap shows. [O] SRV 140308160. OxiVR uses the common rule.

**Head-locked.** The pose is relative to the point between the eyes, without reprojection; each eye still uses its own eye offset. Eye layers use only the orientation of the render pose.

**Eye offsets.** Quad, cylinder and EyeMatrix use `ovrViewScaleDesc.HmdToEyePose` of the frame, so two equal poses give a mono panel. NULL means the runtime's own eye poses. `HmdSpaceToWorldScaleInMeters` is used only in the depth conversion.

**Geometry**
- EyeFov, EyeFovDepth, Multires: only rotation is reprojected; the position of the render pose does not move the picture.
- EyeMatrix: `P = M * (tan right, tan down, 1, 1)` after the rotation, first three rows, by rows; `u = P.x/P.z`, `v = P.y/P.z` are fractions of the whole texture; the viewport only cuts.
- Quad: centre at the pose, width along +X, height along +Y, upright from +Z, visible and mirrored from behind.
- Cylinder: axis +Y through the pose, picture centre at -Z, u grows towards +X, height = radius * angle / aspect. The far crossing of the ray is used, so only the inside is visible.
- Cube: the direction in the cube's axes (x right, y up, z back) goes unchanged into the D3D cube sampler. Straight ahead is face 5. The confusing remark in the public header ("+X face is left") does not match the code; a person confirms it.
- Direct: the viewport is copied to that eye's half of the already distorted picture.

**Depth.** [O] SRV 140305e30, 140308530
- Metres: `z = P23 / (P32 * d - P22)`, distance = -z, multiplied by the world scale [I]. Distances are cut at 100 m with `min(distance / 100, 1)`.
- **A ProjectionDesc of zeros counts as 100 m away.** The division is 0/0 = NaN, and D3D's `min(NaN, 1)` is 1. The scene then hides no panel. [O] shader 0x66b890, `min r0.x, r4.y, l(1)`. When only P23 is 0, the distance is a real 0 and the scene hides every panel, as the same formula gives.
- A frame with at least one EyeFovDepth layer: a layer pixel shows only when it is not farther than the nearest depth so far. Only pixels with alpha above 0.5 write depth. EyeFov, EyeMatrix and cube are never hidden and write nothing. Head-locked quads and cylinders are always in front and write depth 0.
- A frame with an EyeFov layer and no EyeFovDepth layer: plain painter's order.
- A frame with neither type 1 nor type 2: quads and cylinders are depth-tested among themselves.
- The depth texture uses the colour viewport divided by its own size. Right depth NULL: the left one. A colour chain as depth: its red channel.

**Multires.** Any layout except 1 is an EyeFov layer. Nobody checks that the extension was enabled. For layout 1, with clip coordinates x, y in -1..1 (y up):
`w = 1 + |x|*(x<0 ? WarpLeft : WarpRight) + |y|*(y<0 ? WarpDown : WarpUp)`, `x' = x/w`, `y' = y/w`,
`texel x = Viewport.x + SizeLeft + x'*(x<0 ? (1+WarpLeft)*SizeLeft : (1+WarpRight)*SizeRight)`,
`texel y = Viewport.y + SizeUp - y'*(y<0 ? (1+WarpDown)*SizeDown : (1+WarpUp)*SizeUp)`. [O] SRV 14030b650
`ovr_IsExtensionSupported`: NULL output -1005, bad session -1002, extension other than 0 gives -1005. `ovr_EnableExtension`: bad session -1002, other than 0 gives -1005. [O] 18017a060, 18017a140

**Sampling.** HighQuality: 4x anisotropic; else trilinear. Mip bias -0.25. Border colour (0,0,0,0). `_SRGB` is decoded; UNORM values are taken as linear light, so gamma content in a UNORM chain looks too bright. That is Meta's behaviour.

**Textures.** [O] 1801ac910, 1801b2970
- Every layer shows slice 0 for both eyes (cube 0 of a cube array).
- Checks in order, -1005 unless noted: type; width or height equal to 0; AllowGenerateMips without RenderTarget; BC with a bind flag; BC with more than 1 sample; DX_Typeless with R11G11B10 or B8G8R8; 2D array size outside 1..=2048; cube array size not a multiple of 6 in 6..=2048 or samples other than 1; samples > 8; formats 1..3; DepthStencil with a colour format (**-3000**); DepthStencil with RenderTarget; AutoGenerateMips with BC, then with DepthStencil. A failing CreateTexture2D gives -3000; negative sizes, samples below 1 and negative mip counts end there. ProtectedContent without HDCP gives **-6005**.
- AutoGenerateMips and MSAA colour: the compositor reads a private copy made at EndFrame, only when the chain was committed since the last time. Not at commit.
- A layer shows the newest committed image at EndFrame. A static image keeps index 0; a second commit after a frame used it gives -6001 [I].

**Second device.** One use count for all chains and the mirror. Another device or API while the count is above 0: -1005. At 0 the next creation may use any device, and until then calls that need the compositor give -1004. [O] 1801a9720, 1801aa430

**Mirror.** [O] 18019a890, 1801ae9d0, SRV 140311430, 1402fb640
- Create: output, device, description NULL -1005; bad session -1002; device rule -1005; a mirror exists -3008; typeless with an impossible format -1005; any misc flag except DX_Typeless -1005; texture failure (0 size, BC, depth) -3000.
- Options: 0 = both eyes flat, left half and right half. 0x02 / 0x04 = one eye over the whole texture; both = black. 0x08, 0x10, 0x20 = system layers. 0x40 = the smaller of up/down and of left/right for both sides. 0x01 = the lens-distorted picture. 0x01 with 0x40 succeeds although the header says -1005. Unknown bits are ignored. `ovr_CreateMirrorTextureDX` ignores the options field and uses 0x01.
- Crop: always fill, never bars, never stretch. One axis of the FOV is cut and keeps its ratio of up:down or left:right.
- Flat mirrors are composed a second time with the current head pose. All app layers are in it. When the app is not visible the last picture stays.
- GetBuffer: NULL output -1005; NULL mirror -1005; bad session -1002; no compositor -1004; another handle -1005; QueryInterface failure **-3000**. Destroy ignores NULL, a bad session and a wrong handle.

**FOV stencil.** [O] 1801830a0
- Bad session -1002; eye not 0/1 -1005; type above 3 -1005. Both Used counts are always written. An Alloc count of 0 or a NULL buffer: counts only, success. Vertex buffer too small: -1005, nothing written. Index buffer too small: -1005, vertices already written.
- Coordinates 0..1 over the given FovPort, y down; flag 1: y up. HiddenArea and VisibleArea: triangle list without shared vertices, clockwise on screen. BorderLine: N points, 2N indices, closed. VisibleRectangle: top-left, top-right, bottom-right, bottom-left, indices 0,1,2,0,2,3.
- For another FovPort the mesh is rescaled by tangents. HiddenArea: points on the outer edge stay on the edge, and values are clamped to 0..1.
- No mask is a success: HiddenArea 3 equal vertices at (0,0); VisibleArea two triangles over the square; BorderLine 5 points around the square; VisibleRectangle the full square.
- `ovr_GetViewportStencil` is the older name with a description without the flags field. [O] 180074c20

### 0.2 Facts about runtimes, tools and the code
- SteamVR 2.19 lists the DXGI formats 29, 91, 2, 10, 24, 40, 55, 45, 20 for D3D11, not 28. It has `XR_KHR_visibility_mask` and `XR_KHR_composition_layer_depth`, and no cylinder, cube or equirect layer.
- XRMimic at the pinned commit `53f994d`: `xrEndFrame` ignores every projection layer after the first (`api.rs`, condition `!eyes.is_empty()`), and `/v1/capture/eyes` shows that one as drawn. `XR_KHR_visibility_mask` is an allowed name in `extensions=`; its mask cuts the lower nasal corner. Eye images may be up to 4096 wide.
- **Two of the 14 M1 tests are red at that commit for a known reason:** `no_headset` needs R2 and `uneven_eyes` needs R5, and XRMimic has neither yet (`ci/XRMIMIC.md`). The other 12 pass: `core_minor_3`, `core_minor_16`, `core_minor_20`, `core_minor_24`, `core_minor_37`, `core_minor_64`, `stale_index`, `visible_gated_default`, `visible_gated_hidden`, `visible_gated_interrupted`, `always_sending_interrupted`, `poses_and_picture`.
- `xrDestroySwapchain` may be called only when all submitted GPU commands on it have finished.
- `oxivr-testgame` is a binary crate, and its `allow(dead_code)` covers only other systems than Windows. An unused method, struct or `api!` field fails clippy for `x86_64-pc-windows-gnu`. In `oxivr` all modules are `pub mod` and in `oxivr-core` too, so a `pub` item without a caller gives no warning there (checked with clippy on a scratch copy).
- Checked in the locked crate versions. `windows` 0.101: `ID3D11Device1::CreateDeviceContextState`, `ID3D11DeviceContext1::SwapDeviceContextState`, `ID3D11Multithread::{Enter, Leave}`, `GenerateMips`, `ClearState`, `CreateQuery`, `GetData`, `D3D11_TEX2D_ARRAY_SRV`, `D3D11_TEX2DMS_ARRAY_SRV`, `D3D11_TEXCUBE_ARRAY_SRV`, `D3D_SRV_DIMENSION_TEXTURE2DARRAY / TEXTURE2DMSARRAY / TEXTURECUBEARRAY`, `D3D_DRIVER_TYPE_WARP`, `D3DCompile`, `D3DCOMPILE_IEEE_STRICTNESS`, and `Interface::vtable` of an `IUnknown` with `AddRef` and `Release`. `openxr-sys` 0.15: `pfn::GetVisibilityMaskKHR`, `VisibilityMaskKHR`, `VisibilityMaskTypeKHR::{HIDDEN_TRIANGLE_MESH, VISIBLE_TRIANGLE_MESH, LINE_LOOP}`, `KHR_VISIBILITY_MASK_EXTENSION_NAME`, `pfn::EnumerateInstanceExtensionProperties`, `ExtensionProperties`. All features they need are already enabled in `Cargo.toml`, so **no manifest and no lockfile changes**.

## 1. Approach

| | A. One OpenXR layer per LibOVR layer, draw only the rest | B. Draw every layer ourselves into one picture per eye | C. Hybrid: hand the bottom eye layer and quads over, compose the rest |
|---|---|---|---|
| Meta's rules | Impossible for depth-tested quads (core OpenXR has no such test), edge fade, eye offsets from `ovrViewScaleDesc`, quads seen from behind, mirrored quads, viewports outside the texture | All in one shader | Only frames without any of these can take the fast path, so each frame needs a decision |
| Drawing code | Cylinder, cube, EyeMatrix, multires and every quad next to EyeFovDepth must be drawn anyway, and the mirror needs all types | One shader, one pass per layer | The same shader plus a second path per layer type |
| Text sharpness | Best: the runtime samples the panel once | One extra resampling at eye resolution | Best on the fast path |
| Late frames | World panels get full reprojection | World panels follow the scene's rotation; head-locked panels move with the head only at our frame rate | Mixed: two panels in one scene can move differently |
| GPU cost | A copy or conversion per committed texture | One full-view pass per layer | Between them |
| Paths to test | LibOVR types x runtime support | One | Two for each type |
| Mirror | A separate composer | The same function with another view | The same as B, plus the fast path to keep equal |
| M4 (D3D12, OpenGL, Vulkan) | Conversion per API and layer type | The composer works on any D3D11 device. M4 can run it on our own device and only share textures. | The fast path needs one version per API |

**Chosen: B, with one rule that removes its main weakness: the output has exactly the view of the first eye layer** (its render pose, its FOV, its viewport size). The scene is then sampled one texel to one pixel, so it is not blurred, and the runtime reprojects it as in M1. It is the least new code, because the mirror and the missing cylinder and cube layers need this composer in every approach. A and C only add paths on top of it.

What B costs, with the numbers for 2 x 3728 x 3728 at 120 Hz:
- The bottom pass reads and writes 27.8 million pixels, about 220 MB per frame or 27 GB/s for 8-bit formats. That is the bandwidth M1's copy already has, so a frame with one eye layer gets no more expensive.
- Each further layer runs a short shader over the whole view. The estimate is 0.1-0.2 ms on a current card; pixels outside a panel write nothing. The code carries the comment `shortcut: every layer runs over the whole view; limit it to the panel's rectangle if GPU times show a need`.
- Panels are resampled once at eye resolution. The recommended size is well above the panel's pixels (3728 against 2160 on a Steam Frame), so little is lost. When a game renders the scene below 95 % of the recommended density and has more layers, the output uses the recommended density, so panels stay sharp.
- A late frame moves world panels by rotation only. Meta also corrects their parallax. This is a listed, permanent difference.

Four more decisions:
1. **No depth goes to the runtime.** Meta uses the game's depth only to hide app layers, and so do we. Sending it would let the runtime move panels with the depth of the scene behind them.
2. **The composer draws on the game's own context.** `SwapDeviceContextState` keeps the game's pipeline state, and `ID3D11Multithread::Enter/Leave` keeps other game threads out while our state is active. An own device with shared textures was checked again and rejected for D3D11 games: it needs shared fences and extra paths for MSAA, and M1's session on the game's device is proven on the headset.
3. **The output swapchain is always sRGB or float**: the first entry of the runtime's list among DXGI 29, 91 and 10. Format conversion for games disappears as a topic, because game textures are only sampled.
4. **The shader is compiled at run time with `D3DCompile`**, as the test game does. No compiled shader files are needed, and nothing in the repo is generated. It is compiled with `D3DCOMPILE_IEEE_STRICTNESS`, so the compiler cannot turn a comparison around and change what NaN does.

## 2. Files

| File | Change and reason |
|---|---|
| `crates/oxivr-core/src/lib.rs` | Module list: `compose`, `stencil` |
| `crates/oxivr-core/src/abi.rs` | Bodies of all layer types, mirror and stencil structs, constants, six function types, layout tests |
| `crates/oxivr-core/src/layers.rs` | Reads every layer type, one layer at a time, so the first error wins. Old `EyeLayer` goes away in U7. |
| `crates/oxivr-core/src/textures.rs` | BC, cube, readable depth formats, order and codes of the checks, commit counter, static image rule, mirror description. `clip_viewport` goes away in U7. |
| `crates/oxivr-core/src/compose.rs` (new) | Pure geometry: output view, constants of each draw, depth rule, mirror views, swapchain size |
| `crates/oxivr-core/src/stencil.rs` (new) | Runtime mask to LibOVR meshes |
| `crates/oxivr/src/lib.rs` | Modules `compose`, `output` |
| `crates/oxivr/src/compose.hlsl`, `compose.rs` (new) | Shader, pipeline objects, state swap, drawing; tests on WARP |
| `crates/oxivr/src/output.rs` (new) | The two swapchains of the picture: size, acquire, release, retire |
| `crates/oxivr/src/d3d11.rs` | Chains get shader views and the private copy; the runtime swapchain per chain goes away; mirror texture |
| `crates/oxivr/src/frame_loop.rs` | EndFrame: check, snapshot, compose, one projection layer; view scale |
| `crates/oxivr/src/session.rs` | Use count and device switch, compositor and mirror fields, lock order text, raw FOV and largest size in `HmdInfo` |
| `crates/oxivr/src/xr.rs` | Largest image size; optional extension `XR_KHR_visibility_mask` |
| `crates/oxivr/src/exports/mod.rs`, `frame.rs`, `textures.rs`, `stubs.rs`, `mirror.rs` (new), `stencil.rs` (new) | View scale passed on; new exports; stubs removed |
| `crates/oxivr-testgame/src/libovr.rs`, `d3d11.rs`, `checks.rs` | New calls, larger layer memory, picture read-back; M1 checks that hold old assumptions |
| `crates/oxivr-testgame/src/picture.rs`, `stencil.rs`, `room.rs` (new), `scene.rs`, `main.rs` | Automatic picture suite, stencil checks, the room, options |
| `crates/oxivr-testgame/tests/e2e/main.rs` | Tests `picture`, `picture_minor_24`, `room`; judge for expected points |
| `docs/libovr-behaviour.md`, `docs/differences.md`, `docs/project.md`, `docs/plans/milestone-2.md` (new), `README.md`, `ci/XRMIMIC.md` | See step 9 |

Unchanged: `Cargo.toml`, `Cargo.lock`, `.github/workflows/ci.yml` (the filters `xr::` and `cargo test --workspace` already reach every new test), `ci/xrmimic.json` (a new pinned version is a separate change, see section 4), `docs/libovr-exports.txt`.

## 3. Steps

### Step 0. Proof of the wrong assumptions in M1

Run on `main` at `5c88d09`:

```bash
cargo test -p oxivr-core --locked -- viewports not_supported_yet static_image_commits_once other_types invalid_flags depth_is_always_typeless
```

Seen: `test result: ok. 7 passed; 0 failed`. They pass, and they assert the wrong rules:

| Test | What it asserts | Meta |
|---|---|---|
| `viewports` | 0 x 0 is the whole texture; a rectangle outside is -1005 | draws nothing, success |
| `not_supported_yet` | -1009 for BC, cube and ProtectedContent | BC and cube work; -6005 |
| `static_image_commits_once` | -1015 | -6001, and only after a frame used the image |
| `other_types` | -1009 for types 3, 5, 7, 8, 10; -1005 for type 6 | all accepted |
| `invalid_flags` | -1005 for a colour format with both RenderTarget and DepthStencil | -3000 |

`depth_is_always_typeless` holds a correct texture format, but its view numbers (55/45/40/20) change with step 3. The whole workspace is green today (91 core tests). Each unit below first changes these tests to the facts in 0.1, sees them fail, then changes the code.

### Step 1. Types (U1), `abi.rs`

Add, with `layout!` tests (size / alignment, offsets):

| Rust type | Layout |
|---|---|
| `QuadBody` | 64 / 8: `color` 0, `viewport` 8, `pose` 24, `size: Vector2f` 52 |
| `CylinderBody` | 64 / 8: `color` 0, `viewport` 8, `pose` 24, `radius` 52, `angle` 56, `aspect` 60 |
| `CubeBody` | 24 / 8: `orientation` 0, `color` 16 |
| `EyeMatrixBody` | 240 / 8: `color` 0, `viewport` 16, `render_pose` 48, `matrix` 104, `sample_time` 232 |
| `Octilinear` | 32 / 8 (`align(8)`): `warp_left, warp_right, warp_up, warp_down, size_left, size_right, size_up, size_down`, all `f32` |
| `MultiresBody` | 216 / 8: `eye_fov` 0, `layout: i32` 144, `octilinear: [Octilinear; 2]` 152 |
| `DirectBody` | 48 / 8: `color` 0, `viewport` 16 |
| `MirrorTextureDesc` | 20 / 4: `format` 0, `width` 4, `height` 8, `misc_flags` 12, `options` 16 |
| `FovStencilDesc` | 48 / 8: `stencil_type` 0, `flags` 4, `eye` 8, `fov` 12, `rotation` 28 |
| `ViewportStencilDesc` | 40 / 8: `stencil_type` 0, `eye` 4, `fov` 8, `rotation` 24 |
| `StencilMeshBuffer` | 32 / 8: `alloc_vertices` 0, `used_vertices` 4, `vertices: *mut Vector2f` 8, `alloc_indices` 16, `used_indices` 20, `indices: *mut u16` 24 |

Constants: `ERROR_CONTENT_PROTECTION_NOT_AVAILABLE = -6005`; `LAYER_DIRECT = 6`; `TEXTURE_LAYOUT_OCTILINEAR = 1`; `EXTENSION_OCTILINEAR = 0`; `MIRROR_POST_DISTORTION 1, MIRROR_LEFT_EYE_ONLY 2, MIRROR_RIGHT_EYE_ONLY 4, MIRROR_FORCE_SYMMETRIC_FOV 0x40`; `STENCIL_HIDDEN_AREA 0, STENCIL_VISIBLE_AREA 1, STENCIL_BORDER_LINE 2, STENCIL_VISIBLE_RECTANGLE 3, STENCIL_FLAG_BOTTOM_LEFT 1`. `pub type Mirror = *mut c_void`.

Function types: `FnCreateMirrorTextureDX` and `FnCreateMirrorTextureWithOptionsDX` `(Session, *mut c_void, *const MirrorTextureDesc, *mut Mirror) -> OvrResult`; `FnGetMirrorTextureBufferDX (Session, Mirror, Guid, *mut *mut c_void) -> OvrResult`; `FnGetFovStencil (Session, *const FovStencilDesc, *mut StencilMeshBuffer) -> OvrResult`; `FnGetViewportStencil` with `ViewportStencilDesc`; `FnEnableExtension (Session, i32) -> OvrResult`. The count in `every_function_type_names_an_export` goes from 68 to 74.

U1 also adds `pub mod compose; pub mod stencil;` to `lib.rs` with two files that hold only their module comment, so U4 and U5 never touch `lib.rs`.

### Step 2. Reading layers (U2), `layers.rs`

```rust
pub struct Layer {
    pub layer_type: i32,
    pub high_quality: bool,
    pub bottom_left: bool,
    pub head_locked: bool,
    pub color: [SwapChain; 2],         // the right one is the left one when NULL or when the type has only one
    pub depth: Option<[SwapChain; 2]>, // EyeFovDepth only, same rule
    pub shape: Shape,
    pub pose_replaced: bool,           // clean_pose had to change a pose; the DLL logs it once
}
pub enum Shape {
    Eye { viewport: [Recti; 2], fov: [FovPort; 2], pose: [Posef; 2],
          projection: TimewarpProjectionDesc, octilinear: Option<[Octilinear; 2]> },
    Matrix { viewport: [Recti; 2], pose: [Posef; 2], matrix: [Matrix4f; 2] },
    Direct { viewport: [Recti; 2] },
    Quad { viewport: Recti, pose: Posef, size: Vector2f },
    Cylinder { viewport: Recti, pose: Posef, radius: f32, angle: f32, aspect: f32 },
    Cube { orientation: Quatf },
}
/// The layers of a frame, one at a time, so the caller can check the chains of a layer before the next one is read.
pub unsafe fn read_list(ptrs, count, minor)
    -> Result<impl Iterator<Item = Result<Option<Layer>, OvrResult>>, OvrResult>;
```

- `read_list` keeps the rules for count 0, a NULL list and at most 16 entries. All poses pass through `clean_pose`.
- Errors as in 0.1. Types 9 and 12 return -1005, because their bodies are not public. Direct is always `head_locked`. Undocumented flag bits are ignored.
- Multires: `octilinear` is `Some` only for layout 1.
- The old `read` and `EyeLayer` stay until U7 deletes them, so this unit compiles alone.
- Tests: every type for minors 24, 25 and 64 in memory of exactly its size; cylinder at minor 24 gives -1005; NaN, 0 and `2*pi` for the cylinder numbers; cube with the bottom-left flag; NULL textures; right depth NULL; the iterator yields a good first layer before the error of the second.

### Step 3. Texture rules (U3), `textures.rs`

- `dxgi_formats` returns three numbers per format: **exact, typeless, shader**. For colour, exact and shader are the same. For depth the shader format is 56 (D16), 46 (D24S8), 41 (D32F), 21 (D32S8). It also gets BC1 70/71/72, BC2 73/74/75, BC3 76/77/78, BC6H 94/95/96, BC7 97/98/99 (typeless / UNORM or UF16 / sRGB or SF16).
- `TexturePlan::texture_format` is still the typeless number with DX_Typeless or the DepthStencil flag, and else the **exact** one. Only `view_format` changes: it is the shader number, the format in which the composer reads. So a D32F chain without the DepthStencil flag stays 40 and `CreateTexture2D` refuses it with -3000 as today.
- New fields: `cube: bool` (then `misc_flags` gets `D3D11_RESOURCE_MISC_TEXTURECUBE`, 4); `copy: bool`, true for AutoGenerateMips and for colour with more than 1 sample; `auto_mips: bool`.
- Checks in the order and with the codes of 0.1. Our own checks for negative sizes, samples below 1 and negative mips go away; the values reach `CreateTexture2D` with `as u32` and fail there with -3000. ProtectedContent: -6005, after all other checks. Format 27 and unknown numbers: -1005.
- `Ring`: new `commits: u64`, raised by each commit. `fn shown(&mut self, commits: u64)` clears `pending` only when no newer commit happened. `commit()` on a static image fails with -6001 only when it was committed and `pending` is false, so a second commit before a frame succeeds.
- `pub fn mirror_plan(desc: &MirrorTextureDesc) -> Result<(u32 /*view*/, u32 /*texture*/), OvrResult>`: misc flags other than DX_Typeless -1005; DX_Typeless with R11G11B10 or B8G8R8 -1005; BC, depth and unknown formats -3000.
- `clip_viewport` stays until U7.
- Tests to update: `invalid_descriptions` (negative numbers and samples below 1 now pass `plan`), `invalid_flags`, `not_supported_yet` (renamed, it now holds the BC, cube and -6005 rules), `static_image_commits_once`, `depth_is_always_typeless` (view numbers 56/46/41/21, texture numbers unchanged), `whole_plan` (the new fields; `copy` and `auto_mips` in its second case), `ring_order` (`commits`). New: each depth format without the DepthStencil flag keeps its exact texture format (55/45/40/20); `mirror_plan`; the cube array sizes; the order of two faults in one description. `viewports` stays until U7.
- Until U7 the DLL still makes a runtime swapchain per colour chain, so BC chains still end with -1009 there. Nothing is released between these units.

### Step 4. Geometry of the picture (U4), `compose.rs` in core

```rust
pub struct Placed { pub layer: Layer, pub color: [Sizei; 2], pub depth: [Sizei; 2] } // texture sizes
pub struct View { pub pose: Posef, pub fov: FovPort, pub size: Sizei }
pub struct Eyes {
    pub head: Posef,           // in the space of the output; IDENTITY when everything is head-locked
    pub offsets: [Posef; 2],   // HmdToEyePose of this frame
    pub world_scale: f32,      // 1 when the game's number is not positive and finite
    pub fov: [FovPort; 2],     // default_eye_fov
    pub density: Vector2f,     // HmdInfo::pixels_per_tan
    pub max_size: [Sizei; 2],
}
pub fn all_head_locked(layers: &[Placed]) -> bool;   // false for an empty list
pub fn output_view(layers: &[Placed], eye: usize, eyes: &Eyes) -> View;
pub fn draws(layers: &[Placed], eye: usize, view: &View, eyes: &Eyes) -> Vec<Draw>;
pub fn depth_test(layers: &[Placed]) -> bool;        // any type 2, or no type 1
pub fn mirror_views(size: Sizei, options: u32, eyes: &Eyes) -> Vec<(usize, Recti, View)>;
pub fn capacity(old: Sizei, wanted: Sizei, max: Sizei) -> Sizei;
```

**`output_view`.** The base is the first `Shape::Eye` layer whose viewport for this eye has a positive size and whose FOV is finite with `left + right > 0` and `up + down > 0`.
- No base: pose = `head * offsets[eye]`, fov = `eyes.fov[eye]`, size = `texture_size(density, fov, 1)`.
- With a base: pose = the render pose, or `head * render_pose` when the base is head-locked and not everything is.
- Only one layer in the list: the base's FOV and viewport size, unchanged. Octilinear: size from the density.
- More layers: the density is the base's own (viewport size / tangents) when both axes reach 95 % of `eyes.density`, else `eyes.density`. Each side of the FOV that is narrower than `eyes.fov[eye]` grows by a whole number of pixels, `ceil((wanted - own) * density - 0.001)`, so the base stays on the pixel grid and panels are not cut by a narrow game FOV.
- The size is limited to `1..=max_size[eye]`.

**`Draw`**

```rust
pub struct Draw {
    pub layer: usize,          // index into `layers`
    pub constants: Constants,  // the bytes of cbuffer Layer, #[repr(C)], 160 bytes
    pub high_quality: bool,
    pub depth: bool,           // takes part in the depth test
}
```

`Constants`: `ray: [[f32;4];3]`, `map: [[f32;4];3]`, `rect: [f32;4]`, `depth_rect: [f32;4]`, `projection: [f32;4]`, `kind: u32`, `bottom_left: u32`, `distance_from: u32`, `solid: u32`.
- `ray`: columns 0-2 turn a direction from the view's axes into the layer's axes (`conjugate(layer rotation) * view rotation`); column 3 is the eye's position in the layer's axes. The eye's position is `head * offsets[eye]`. A head-locked layer has the pose `head * pose`.
- `rect`: viewport x, y, w, h divided by the colour size; `depth_rect`: divided by the depth size.
- `projection`: P22, P23, P32, world scale.
- `kind` and `map`: 0 EYE `(left, left+right, up, up+down)`; 1 OCTILINEAR the same plus `(warp l, r, u, d)` and `(size l/W, r/W, u/H, d/H)`; 2 MATRIX its first three rows, and with the bottom-left flag row 1 becomes row 2 - row 1; 3 QUAD `(w, h)`; 4 CYLINDER `(radius, angle, height)`; 5 CUBE.
- Direct is an EYE draw with `eyes.fov[eye]` and the pose `head * offsets[eye]`: the picture fills the eye's view undistorted.
- `distance_from`: 0 = the ray (quad, cylinder), 1 = depth texture, 2 = multisampled depth (set by the DLL, which knows the texture), 3 = in front of everything (head-locked quad or cylinder), 4 = 100 m away.
- `depth` is true for EyeFovDepth, quads and cylinders when `depth_test` says so.

**Bad numbers are settled here, where unit tests reach them.** No draw at all for:
- a viewport width or height <= 0;
- a quad where `!(w.abs() > 0.0)` or `!(h.abs() > 0.0)`, that is 0 or NaN on either side;
- an eye layer whose FOV has a number that is not finite, or whose `left + right` or `up + down` is 0; an octilinear or matrix number that is not finite;
- a cylinder whose radius or height is not finite, or whose height is 0.

An EyeFovDepth layer gets `distance_from = 4` when P22, P23 and P32 are all 0 or one of them is not finite. It then hides nothing and is hidden by nearer panels, as with Meta. A P23 of 0 beside other numbers keeps the formula, because its result is a real 0 with Meta too.

**`mirror_views`.** Orientation = `head * offsets[eye]`. Both one-eye flags: empty list. One flag: the whole texture. Else two halves, left half `width / 2` wide. Symmetric flag (ignored together with PostDistortion): `up = down = min`, `left = right = min`. Then crop: wanted = width / height of the part; when `(l+r)/(u+d)` is larger, l and r are scaled by the same factor, else u and d.

**`capacity`.** `old` when it is large enough; the exact wanted size when `old` is empty; else per axis `min(max(old, wanted rounded up to 256), max)`. So a game that grows its viewport step by step causes few new swapchains.

**Tests.** A `#[cfg(test)] fn shade(draw: &Draw, tangent: [f32; 2], depth: f32) -> Option<([f32; 2], f32)>` follows the shader line by line and returns texture coordinates and the written depth. It uses the same comparisons as the shader and **no `clamp`**, because Rust's `clamp` keeps NaN and HLSL's `saturate` makes it 0. Cases: base layer hits texel centres within 0.01 pixel at 3728 (alone, and widened by a narrow FOV); a second eye layer with another FOV and rotation; quad centre, corners, behind, negative size; quad with 0 and with NaN on one side only gives no draw; two equal offsets give equal places in both eyes; cylinder centre, both edges, seen from outside, looking straight along its axis (0/0) gives `None`; matrix equal to an EyeFov mapping, matrix of zeros gives `None`; octilinear edges `x = -1` and `x = 1` and the case with all warps 0 equals EYE; bottom-left rows; head-locked with a turned head; no eye layer; viewport zero on one eye; cube axes; the three depth rules; reversed infinite depth; **a ProjectionDesc of zeros and one with NaN write depth 1**, P23 alone 0 writes 0; crop on both axes, symmetric, both flags; `capacity`.

### Step 5. Stencil meshes (U5), `stencil.rs` in core

```rust
pub struct Mask { pub vertices: Vec<[f32; 2]>, pub indices: Vec<u32> } // tangents, x right, y up
pub struct Mesh { pub vertices: Vec<Vector2f>, pub indices: Vec<u16> }
/// Which runtime mask a LibOVR type needs: 1 hidden, 2 visible, 3 line loop.
pub fn source(stencil_type: i32) -> Result<i32, OvrResult>;
pub fn mesh(stencil_type: i32, mask: Option<&Mask>, runtime_fov: FovPort, port: FovPort, bottom_left: bool) -> Mesh;
```

- `x = (tx + port.left) / (port.left + port.right)`, `y = (port.up - ty) / (port.up + port.down)`. For HiddenArea a point within 0.1 % of an edge of `runtime_fov` goes to that edge (0 or 1) first, then all values are clamped.
- Triangles: one vertex per index, indices 0, 1, 2, ...; the last two vertices are swapped when the triangle is not clockwise on screen (`cross > 0` with y down).
- VisibleRectangle: 64 horizontal levels between the lowest and highest point of the loop, each with its left and right crossing; for every pair of levels the rectangle between the largest left and the smallest right crossing; the largest area wins.
- No mask, an empty one, an index outside the vertices or more than 65535 output vertices: the full-square shapes of 0.1.
- The bottom-left flag is applied last: `y = 1 - y`.
- Tests: each type with a small mask and without one, winding, rim points with a wider port, flip, rectangle inside a circle and inside a shape with a cut corner.

### Step 6. The composer (U6), `compose.hlsl` and `compose.rs` in the DLL

The shader (complete logic; the implementer may only rename):

```hlsl
// Compiled with IEEE strictness: every comparison with NaN is false, and the code relies on it.
cbuffer View : register(b0) { float4 view; };   // tangents: left, right, up, down
cbuffer Layer : register(b1) {
    row_major float3x4 ray; row_major float3x4 map;
    float4 rect; float4 depth_rect; float4 projection;
    uint kind; uint bottom_left; uint distance_from; uint solid;
};
Texture2DArray<float4> picture : register(t0);
TextureCubeArray<float4> cube : register(t1);
Texture2DArray<float> depth : register(t2);
Texture2DMSArray<float> depth_ms : register(t3);
SamplerState sampling : register(s0);

struct Pixel { float4 position : SV_Position; float2 tangent : TANGENT; };

Pixel vs_main(uint id : SV_VertexID) {          // one triangle that covers the target
    float2 corner = float2((id << 1) & 2, id & 2);
    Pixel p;
    p.position = float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
    p.tangent = float2(corner.x * (view.x + view.y) - view.x, view.z - corner.y * (view.z + view.w));
    return p;
}

float4 ps_main(Pixel p, out float out_depth : SV_Depth) : SV_Target {
    float3 d = mul((float3x3)ray, float3(p.tangent, -1));
    float3 eye = float3(ray[0].w, ray[1].w, ray[2].w);
    float2 tangent = d.xy / -d.z;
    float2 place = 0.5, uv = 0;
    float t = 0;            // metres along the view axis of the output eye
    bool hit = true;
    switch (kind) {
    case 0: case 1: {
        place = float2(tangent.x + map[0].x, map[0].z - tangent.y) / map[0].yw;
        hit = -d.z > 0.01;
        uv = rect.xy + place * rect.zw;
        if (kind == 1) {
            float2 clip = float2(2 * place.x - 1, 1 - 2 * place.y);
            float2 warp = float2(clip.x < 0 ? map[1].x : map[1].y, clip.y < 0 ? map[1].w : map[1].z);
            float2 size = float2(clip.x < 0 ? map[2].x : map[2].y, clip.y < 0 ? map[2].w : map[2].z);
            clip /= 1 + dot(abs(clip), warp);
            uv = rect.xy + map[2].xz + clip * float2(1, -1) * (1 + warp) * size;
            place = (uv - rect.xy) / rect.zw;
        }
        break; }
    case 2: {
        float3 q = mul(map, float4(d.x, -d.y, -d.z, 1));
        hit = -d.z > 0.01;
        uv = q.xy / q.z;
        place = (uv - rect.xy) / rect.zw;
        break; }
    case 3: {
        t = -eye.z / d.z;
        float2 at = eye.xy + t * d.xy;
        hit = t > 0;
        place = float2(at.x / map[0].x + 0.5, 0.5 - at.y / map[0].y);
        uv = rect.xy + place * rect.zw;
        break; }
    case 4: {
        float a = dot(d.xz, d.xz), b = dot(eye.xz, d.xz), c = dot(eye.xz, eye.xz) - map[0].x * map[0].x;
        float root = b * b - a * c;
        t = (sqrt(max(root, 0)) - b) / a;
        float3 at = eye + t * d;
        hit = root >= 0 && t > 0;
        place = float2(atan2(at.x, -at.z) / map[0].y + 0.5, 0.5 - at.y / map[0].z);
        uv = rect.xy + place * rect.zw;
        break; }
    }
    float4 color;
    if (kind == 5) color = cube.Sample(sampling, float4(d, 0));
    else color = picture.Sample(sampling, float3(uv.x, bottom_left ? 1 - uv.y : uv.y, 0));
    // One by one: min() would drop a NaN and let the pixel through.
    bool inside = hit && place.x > 0 && place.x < 1 && place.y > 0 && place.y < 1;
    if (!inside) discard;
    float edge = min(min(place.x, 1 - place.x), min(place.y, 1 - place.y));
    color = saturate(color) * saturate(500 * edge);
    if (distance_from == 1 || distance_from == 2) {
        float2 at = depth_rect.xy + place * depth_rect.zw;
        if (bottom_left) at.y = 1 - at.y;
        uint w, h, n, s; float z;
        if (distance_from == 1) { depth.GetDimensions(w, h, n); z = depth.Load(int4(at * float2(w, h), 0, 0)); }
        else { depth_ms.GetDimensions(w, h, n, s); z = depth_ms.Load(int3(at * float2(w, h), 0), 0); }
        t = projection.y / (projection.x - projection.z * z) * projection.w / -d.z;
    }
    // Not saturate(): it makes 0 of NaN, and the scene would hide every panel. NaN means far away.
    out_depth = distance_from == 3 ? 0 : distance_from != 4 && t < 100 ? max(t, 0) / 100 : 1;
    if (solid && color.a <= 0.5) discard;
    return color;
}
```

`compose.rs`:

```rust
pub struct Source { pub flat: Option<ID3D11ShaderResourceView>, pub cube: Option<..>, pub depth: Option<..>, pub depth_ms: Option<..> }
pub struct Target<'a> { pub color: &'a ID3D11RenderTargetView, pub depth: Option<&'a ID3D11DepthStencilView>, pub part: Recti }
pub struct Copy { pub from: ID3D11Texture2D, pub to: ID3D11Texture2D, pub view: ID3D11ShaderResourceView, pub plan: TexturePlan, pub from_mips: u32 }
impl Compositor {
    pub fn new(device: &ID3D11Device) -> Result<Self>;
    /// Runs `body` with our pipeline state; no other thread of the game can draw meanwhile.
    pub fn with_state<T>(&self, body: impl FnOnce(&Painter) -> T) -> T;
}
impl Painter<'_> {
    pub fn copy(&self, copy: &Copy);
    pub fn clear(&self, target: &Target);
    pub fn draw(&self, target: &Target, view: &View, draws: &[Draw], sources: &[Source]);
}
pub fn depth_view(device: &ID3D11Device, size: Sizei) -> Result<ID3D11DepthStencilView>; // D32_FLOAT
```

- `Compositor::new` compiles both shaders with `D3DCOMPILE_IEEE_STRICTNESS` and creates: the context state (`CreateDeviceContextState` with the device's feature level, `ID3D11Device::IID`, and the single-threaded flag when the device has it), two constant buffers (DEFAULT, filled by `UpdateSubresource`), two samplers (trilinear and `ANISOTROPIC` with 4; `BORDER`, border 0, `MipLODBias -0.25`, `MaxLOD = f32::MAX`), a rasterizer state without culling, two blend states (`ONE / INV_SRC_ALPHA` writing only red, green and blue; one that writes nothing), and three depth states (off; `LESS_EQUAL` without write; `LESS_EQUAL` with write). It logs how long this took.
- `with_state`: `Enter`, swap in our state, run, `ClearState` (so our state keeps no game texture alive), swap back, `Leave`. Both ends sit in `Drop` guards, so an early return or a panic also restores the game.
- `clear`: colour (0, 0, 0, 1), depth 1.
- `draw`: when `target.depth` is `Some`, a draw with `depth` first draws colour with the test and without a depth write, then draws again with `solid = 1`, no colour and depth write; the last draw skips the second pass. Otherwise one pass without depth. A source without the view its kind needs is skipped, so a cube chain in a flat layer shows nothing.
- `copy`: for a cube 6 faces, else slice 0: `ResolveSubresource` with the view format for more than 1 sample, else `CopySubresourceRegion`; then `GenerateMips` for AutoGenerateMips.
- Every item that U7 will call is `pub`; the module is `pub mod compose`, so clippy sees no dead code before U7 lands.
- Tests in this file use a WARP device (`D3D_DRIVER_TYPE_WARP`), so `cargo test --workspace` on Windows runs them without OpenXR: both shaders compile; each kind puts its colour at the expected pixel; premultiplied blending; the depth rules with a D32 and a 4x MSAA depth texture. **NaN tests, with constants written by hand so that the shader and not `draws` decides:** a quad constant with one NaN side draws no pixel; a projection of zeros with `distance_from = 1` leaves a quad visible that is drawn after the scene at 2 m. Further: sRGB 0..255 passes through a one-to-one draw unchanged; UNORM 128 becomes sRGB 188 +-1; a context with a bound target, viewport, blend factor, shader resource and topology has the same ones afterwards. On this host they are only compiled.

### Step 7. Switch-over in the DLL (U7)

**Chains (`d3d11.rs`).** `Chain { desc, plan, buffers, ring, views: Vec<View>, copy: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)> }`.
- One shader view per buffer with `plan.view_format`: `TEXTURE2DARRAY` with slice 0 only and all mips; `TEXTURECUBEARRAY` with the first cube; `TEXTURE2DMSARRAY` for multisampled depth. Multisampled colour needs no view of its own.
- `plan.copy` makes one private texture with `view_format`, one sample, a full mip chain and `GENERATE_MIPS` with render-target binding for AutoGenerateMips, else one level, plus its view. Everything is made in `create_chain`, so nothing can fail later in the middle of a frame.
- `create_runtime_chain`, `RuntimeChain`, `publish`, `format_name` and the `acquired` field go away. `destroy_chain` only removes the entry; a running frame holds its own COM references, so it no longer takes `submit_lock`.
- A depth chain used as the picture is no longer an error; its view shows red.

**Output (`output.rs`).**

```rust
pub struct Output { handle: sys::Swapchain, images: Vec<ID3D11RenderTargetView>, size: Sizei, depth: Option<ID3D11DepthStencilView>, acquired: Option<u32> }
pub struct Outputs { pub compositor: Compositor, format: i64, eyes: [Option<Output>; 2], retired: Vec<(Output, ID3D11Query)> }
```

- `Outputs::new(xr, link)`: builds the compositor and picks the first runtime format among 29, 91 and 10. None of them: -1009 with the runtime's list in the text.
- `prepare(eye, wanted, max, needs_depth)`: creates or grows the swapchain by `capacity`. Usage `COLOR_ATTACHMENT`, one sample, one slice, one mip. Render-target views name the format, because real runtimes give typeless images. An old swapchain goes to `retired` with an event query ended on the context.
- `acquire(eye)`: acquire and wait as in M1's `publish`, with the 30 s limit, `image_wait` and the kept `acquired` index after a failure. `release(eye)`.
- `sweep()` at the start of each frame destroys retired swapchains whose query is done (`GetData` into a `BOOL`; `S_FALSE` leaves it 0). Nothing waits.

**Session (`session.rs`, `xr.rs`).**
- New field: `outputs: Mutex<Option<Outputs>>` (taken only with `submit_lock` held). The lock order text gets it between 4 and 5. The mirror field comes with its type in U8.
- `HmdInfo` gets `max_size: [Sizei; 2]` (`max_image_rect_width/height`; `recommended_sizes` becomes `view_sizes` and returns both) and `raw_fov: [FovPort; 2]`.
- `close_link` drops `outputs` before `xrDestroySession`. `use_game_device` makes `Outputs` right after `open_link`; an error there is handled like an error of `open_link`.
- Device rule: `in_use()` = any chain (U8 adds "or a mirror"). `use_game_device(device)`: same device (compared as `IUnknown`) and a game link: done. Another device while in use: -1005 at once, without a lock on the frame. Otherwise the locks as in M1, check again, close the link and open one on the new device. The check inside `create_chain` stays for the race of two threads and becomes -1005.
- `need_chain` in `frame_loop.rs` returns -1004 also when nothing is in use. The OpenXR session stays open meanwhile, so poses go on and a game that makes new chains on the same device loses nothing.

**Frame (`frame_loop.rs`).** `end` and `submit` take `view_scale: Option<ViewScaleDesc>`; `ovr_SubmitFrame` turns the old struct into poses without rotation. In `end`, after the index check:

1. For each item of `read_list`: return its error; lock `chains`; check colour left, right, depth left, right (unknown handle -1005, never committed -6002); keep the texture sizes, clones of the views and buffers, and `ring.commits`. Log once for a replaced pose and for an eye layer whose viewport is empty (the text names the layer slot).
2. Without a session: the picture is dropped and the commits stay pending, as in M1.
3. `head` = `session.memory.head.update(locate(view_space, time.display))`, or `IDENTITY` when all layers are head-locked. Offsets from the view scale after `clean_pose`, or `session.eye_poses()`.
4. No layer at all: `xrEndFrame` without layers, as in M1. (U8: the mirror becomes black.)
5. Else for both eyes: `output_view`, `draws`, `prepare`, `acquire`. The waits end before the game's device is locked.
6. `with_state`: the copies of pending chains, once per chain; for each eye clear and draw. (U8: then the mirror.) Depth buffers only when `depth_test` is true and an eye has two or more draws.
7. Release both images, then `ring.shown(commits)` for every used chain.
8. `xrEndFrame` with one projection layer, flags empty, in `view_space` when all layers are head-locked, else in the base space, with the two views and `image_rect` = the used size. The error path keeps `detach_begun`.

A failed step before `xrEndFrame` leaves the frame open, and its images stay acquired for the next try, as in M1.

This unit deletes `layers::read`, `EyeLayer`, `textures::clip_viewport` and their tests (`viewports` and the ones that call `read`; their cases live on in the tests of `read_list` and `draws`).

### Step 8. Mirror, stencil, extension (U8, U9)

**U8, `exports/mirror.rs`, `session.rs`, `frame_loop.rs`, `d3d11.rs`.**
- `Mirror { texture, view, depth: Option<..>, size, options, handle }` in `d3d11.rs`; handles come from the same counter as chain handles.
- `Session` gets `mirror: Mutex<Option<Mirror>>`. The lock order text puts it beside `chains`: field access, and neither is taken while the other is held. `in_use()` now means "any chain or a mirror". `Session::close` clears the mirror together with the chains, before `close_link`.
- Create and get follow the order in 0.1. `ovr_CreateMirrorTextureDX` reads only the first 16 bytes of the description, because old SDKs end there, and uses `MIRROR_POST_DISTORTION`. Texture: one mip, one sample, one slice, render target and shader resource; the render-target view has the requested format. A device that is not D3D11 gives -1009 like the chains. A failed creation leaves no use of the device behind.
- Step 6 of the frame clears the texture and draws `mirror_views`; step 4 clears it to black.
- `ovr_DestroyMirrorTexture` and the three stubs move out of `stubs.rs`.

**U9, `exports/stencil.rs` and `xr.rs`.** `Xr::create` lists the instance extensions and enables `XR_KHR_visibility_mask` when it is offered; `Xr` gets `visibility_mask: Option<pfn::GetVisibilityMaskKHR>`. `ovr_GetFovStencil` asks the runtime for the mask on every call (two calls: sizes, then data), builds the mesh and writes it by the rules in 0.1. A NULL description or mesh pointer gives -1005. A failing runtime call is logged and treated as "no mask". `ovr_GetViewportStencil` does the same with flags 0. `ovr_EnableExtension` and `ovr_IsExtensionSupported` follow 0.1 with extension 0 supported. The properties and helper stubs stay for M3.

### Step 9. Test game and documents

**Rule for U10-U12:** a helper, struct, `api!` entry or `Suite` variant lands in the unit that first uses it. No `allow(dead_code)` is added.

**U10, base.** `libovr.rs`: `api!` gets `ovr_IsExtensionSupported` and `ovr_EnableExtension`; `Layer` memory becomes `[u64; 47]` (136 + 240 bytes, the largest is now `ovrLayerEyeMatrix`; the assert becomes 376).

`checks.rs`, new expectations:
- `textures`: all formats give `pass`; the `needs_human` branch goes away. Add zero, negative and too large numbers with the codes of 0.1, ProtectedContent -6005, both bind flags on a colour format -3000, a depth format without the DepthStencil flag -3000, the static image rule. The check "texture on a second device" moves to the next group.
- New group `second device`: -1005 while a chain lives; after all chains are gone wait and begin give -1004, the second device works and shows a frame, and then the first device is refused.
- `layers`: viewport 0 x 0 and outside succeed; type 3 with a valid body succeeds; type 6 succeeds; cylinder numbers, cube with the bottom-left flag, uncommitted depth -6002; an uncommitted first layer wins over a bad second one.
- `errors`: `ovr_IsExtensionSupported` and `ovr_EnableExtension`.

**U11, suite `picture`** (`picture.rs`, `stencil.rs`, `--suite picture`). It first adds what only it uses:
- `libovr.rs`: the mirror and stencil calls in `api!`; `Game::end_with(index, layers, Option<&ViewScaleDesc>)`; `MirrorTexture` that is destroyed on drop.
- `d3d11.rs`: `read_back(texture) -> Picture { size, format, bytes }` through a staging texture with `Map`, `Picture::rgb([x, y]) -> [u8; 3]` as the mean of 3 x 3 pixels, `upload(texture, subresource, bytes, row pitch)`.

It works only through LibOVR. Every case ends two frames with the same layers, then reads the mirror and compares points within +-6 per channel. The mirror is `R8G8B8A8_UNORM_SRGB`, options 0, each half with the aspect of the eye's FOV, so nothing is cropped. Expected places come from the game's own `math` module, which projects points forward; the DLL traces rays backward, so a shared mistake is unlikely. World-locked cases use the head pose of the same frame and sample the middle of areas at least 0.1 tangents wide, so the suite also works on a headset that lies still.

| Group | Cases |
|---|---|
| eye | own texture per eye; right texture NULL; one texture with two viewports; viewport partly outside, wholly outside, zero for one eye; layer pose turned by 20 degrees; head-locked; right view narrower than the headset with a quad beside it; second eye layer with another FOV |
| flags | bottom-left with a full and a partial viewport for eye, quad and matrix; HighQuality accepted for each type |
| quad | place and size in both eyes; behind; negative and zero size; **NaN width alone and NaN height alone draw nothing**; sub-rectangle; floor-level origin; equal eye offsets give no stereo; NULL view scale does |
| cylinder | centre, edges, from outside, partial viewport; bad numbers -1005; minor below 25 -1005 |
| cube | six colours through six orientations; four quarters of face 5; head-locked; cube array shows cube 0 |
| matrix, multires, direct | a matrix equal to an EyeFov layer; octilinear with four different warps on a texture with known rectangles; layout 0 equals EyeFov; Direct fills the view |
| order | three layers; NULL and Disabled between them; 17 layers; quad below an eye layer; a frame without eye layer after one with it shows black behind the panel; alpha 0.5, alpha 0 with colour (adds); **a static base, committed once, under a half-transparent second eye layer: five frames give the same pixels, and the base texture read back afterwards still has its own bytes** |
| depth | quad before and behind; reversed depth; one depth chain for both eyes; right depth NULL; D16, D24S8, D32, D32S8; 4x MSAA depth; head-locked quad always visible; scene with alpha 0 hides nothing; EyeFov without depth; quads only, the nearer one wins; world scale 0.5; **a ProjectionDesc of zeros: a quad in front of the scene stays visible, drawn after and before the scene** |
| textures | each colour format; BC1, BC2, BC3, BC6H, BC7 blocks of one colour with sRGB and UNORM; UNORM 128 shows as 188; mip levels with different colours on a far quad; AutoGenerateMips; 4x MSAA eye and quad; array slice 1 never visible; static image; chain without render-target binding filled by `UpdateSubresource`; DX_Typeless; two commits in one frame show the second |
| state | target, viewport, blend factor, shader resource, constant buffer and topology of the game are the same after EndFrame; **the COM reference counts of a bound rasterizer state, a bound shader view and its texture are the same before and after five EndFrame calls** |
| mirror | every option; wide and tall textures against the crop rule; UNORM is linear (sRGB 188 reads 128); typeless; `ovr_CreateMirrorTextureDX`; all error codes; second mirror -3008; destroy, make a new one; the last picture stays without a frame |
| stencil | counts first; too small buffers; indices 0, 1, 2, ...; clockwise; hidden + visible area = 1 +-0.01; border closed; rectangle inside the visible area; bottom-left flag; another FovPort; bad eye and type; the old function name |

The reference count is read in `picture.rs` with `AddRef` and `Release` through `Interface::vtable` of the borrowed `IUnknown`; `Release` returns the count. The objects stay bound between the two readings, and one frame runs before the first reading.

The stencil group also runs in `core`, where the simulator offers no mask, and expects the full-square shapes when `HiddenArea` has 3 equal vertices. Sample `stencil` in the report: per eye the hidden area and the x of its centre.

**U12, the room** (`room.rs`, `--room` for a person, `--suite room` for the driver). Both show one fixed set of layers at floor level: slot 0 cube with six plain colours; slot 1 EyeFovDepth with the floor grid and a pillar, cleared to alpha 0 so the cube shows; slot 2 a test chart 2 m ahead, half behind the pillar, with line pairs of 1, 2 and 4 pixels and a half-transparent border; slot 3 a cylinder with coloured stripes on the right; slot 4 a bottom-left quad with an arrow up; slot 5 a small head-locked quad at the lower right. `scene.rs` lends its painter and gets an optional depth view.

| | `--room` | `--suite room` |
|---|---|---|
| Report | `needs_human` entries: what a person should see | only pass/fail checks (the frames end without an error) and the sample `room`: `[{eye, name, x, y, rgb}]`, places as fractions of the eye's picture. No `needs_human`, because the driver's `assert_passed` counts it as a failure |
| `mirror.bmp` | written after 300 frames beside the report or in the current folder | not written |
| End | Ctrl+C or `ShouldQuit` | `ShouldQuit` or `--seconds` |

A live desktop window was considered and left out: the pixel checks cover the content, and the file shows it.

**U13, e2e.** `xr::picture` and `xr::picture_minor_24` run the suite with `extensions=XR_KHR_visibility_mask`; for minor 64 the hidden area is above 0.05 and its centre lies right of the middle for the left eye and left of it for the right eye. `xr::room` starts the suite with the driver, waits for frames, takes `/v1/capture/eyes`, closes the headset and compares the picture with the sample. All three demand a clean trace, and every shown `xrEndFrame` has exactly one projection layer with two views. `judge::points` gets unit tests with a made-up picture.

**U14, documents.**
- `libovr-behaviour.md`: sections 0.1 above in its style with the marks and addresses, as a new section 10; correct sections 6 (layers, zero viewport, FOV stencil), 8 and 9 where they say "unknown" or differ.
- `differences.md`: state "milestone 2". Remove the rows that are gone: mirror and stencil, unknown formats, BC and cube, AutoGenerateMips, arrays, second device, samples below 1, unsupported layer types, unused depth, HighQuality, unused `ovrViewScaleDesc`, viewport rule, `ovr_IsExtensionSupported`. The row about -6001 says that only a static image gives it. The count of unsupported functions becomes 55. `DepthRequested` becomes "original unknown". New rows, "permanent" unless noted: all layers become one picture, so late frames move panels by rotation only; PostDistortion gives the flat picture; the system options of the mirror show nothing extra; Direct is shown undistorted; ProtectedContent always -6005; types 9 and 12 -1005 and undocumented flags ignored; wrong texture kind in a layer shows nothing (original unknown); depth is read without smoothing; cylinder with bottom-left and a partial viewport follows the common rule; several multires layers all work; stencil shapes come from the runtime's mask and the rectangle is our own calculation; a failed mirror creation does not hold the device.
- **`project.md`: an edit to the binding document, which the orchestrator reports to the owner.** Reason: runtime 210 was read, and it draws nothing for an empty size, so the present text contradicts the reference that `project.md` itself names. Two places, nothing else: (1) the row about Defense Grid 2 (line 84): solution "like the original: an empty size shows nothing, and the log records it", cause "not established"; (2) the first point of "Risks" (line 149): "a picture of zero size" leaves the list of things that only real hardware can show.
- `README.md`: state, commands for `--suite picture` and `--room`, what to look at; the sentence about the allowed `needs_human` goes away. The sentence about the two tests that wait for XRMimic stays while R2 and R5 are missing.
- `ci/XRMIMIC.md`: `XR_KHR_visibility_mask` joins "What must stay as it is". The row about exact swapchain formats now says that the render-target views of our output name the format. **M2 adds no requirement for XRMimic**; R2 and R5 stay open M1 requirements.
- `plans/milestone-2.md`: this plan.

### Assumptions
- A1. The depth conversion multiplies by `HmdSpaceToWorldScaleInMeters`; the header describes it that way, the code was not followed to the end.
- A2. The current head pose for quads and the mirror is the pose at the frame's predicted display time.
- A3. A left-handed projection gives a negative distance and so hides every panel, as the formula in Meta's shader does.
- A4. SteamVR accepts a projection layer whose FOV and size differ from the recommended ones. M1 already sent such layers.
- A5. The runner's software adapter supports every BC format, MSAA 4x, cube arrays and `CreateDeviceContextState`. The WARP tests of U6 show it first.
- A6. The exact rounding of octilinear sizes is not copied; the numbers of the game are used as they are.
- A7. Infinite numbers in a ProjectionDesc count as 100 m away like NaN. Meta's result would depend on which number is infinite; no game sends that on purpose.

## 4. Verification

On this host, for every unit (Rust from `rust-toolchain.toml`):

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo build --workspace --target x86_64-pc-windows-gnu && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

They prove the rules, the geometry, the layouts, the signatures and that all Windows code compiles. No shader runs here.

On GitHub Actions (`windows-2022`), after the orchestrator's push:
1. `cargo test --workspace`: the composer on WARP. If it is red, look here before the e2e tests.
2. `swap::` stays green.
3. `xr::`: `picture`, `picture_minor_24`, `room` and the 12 M1 tests named in 0.2 are green. The validation layer reports no error, and the trace audit is clean.

**M2's own gate is these three points.** `no_headset` and `uneven_eyes` are red before M2 and stay red until XRMimic has R2 and R5, so the job `windows` as a whole can still be red when M2 is done. The fully green run needs a new commit in `ci/xrmimic.json`. That is a separate change by the steps in `ci/XRMIMIC.md`, and it can come before, during or after M2. If it comes first, all 14 M1 tests belong to the gate.

The headset part, short, on SteamVR with any headset:
1. `.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --minor 64 --report picture.json` with the headset lying still: no `fail`. Suite `core`: no `fail`, no `needs_human`.
2. `.\oxivr-launch.exe .\oxivr-testgame.exe --room`: the floor and pillar stand still and look as sharp as in M1's scene; the pillar hides part of the chart; the 2-pixel lines of the chart can be told apart and its border has no dark fringe; the cylinder curves around the viewer; the cube's colours are where the report says (this settles the header's "+X is left"); the arrow points up; the head-locked panel stays at the lower right.
3. `mirror.bmp` shows both eyes, upright, without bars.
4. SteamVR's frame timing during `--room`: note the GPU time and dropped frames at the usual refresh rate.
5. Send back the reports, `mirror.bmp` and the logs.

## 5. Risks

| Risk | What we do |
|---|---|
| The shader cannot be compiled or run on this host | Its steps are mirrored by `shade` in the core tests; the first CI run has the WARP tests, which need no OpenXR |
| `shade` and the shader treat NaN differently | Bad constants are settled in `draws`, before either of them; the shader uses only comparisons, compiled with IEEE strictness; WARP tests feed NaN to the shader itself |
| A driver or overlay dislikes `SwapDeviceContextState` | It is plain D3D11.1 and required on Windows 11. The state check of the picture suite runs on the headset too. The fallback is a deferred context with `ExecuteCommandList(.., true)`, a change inside `with_state` only |
| Another game thread draws during EndFrame | `Enter/Leave` around the whole composition; no OpenXR wait inside it |
| The game made its device for one thread only | Same limit as in M1, logged once |
| A game with an empty viewport worked on old Meta runtimes (possibly Defense Grid 2) | We follow runtime 210 and log it with the slot, so the first real run shows the cause |
| GPU time at very high resolution with many layers | The lone eye layer costs what M1's copy cost; the shortcut comment names the next step; the human test gives numbers |
| A head-locked panel shakes when frames are late | Listed difference. A second projection layer in head space would fix it without touching the composer, if real games show a need |
| Games with a UNORM texture look too bright | It is Meta's behaviour. The behaviour doc says so, and the picture suite holds the number |
| Changing the device destroys the OpenXR session in the middle of a game | It is the same code path as the first texture in M1, proven on the headset; the e2e trace checks that sessions never overlap |
| The two known red tests hide a new failure in the same job | The gate names the tests that must pass; read the test list of the run, not only the colour of the job |
| WARP is slow | 512 x 512 eyes and two frames per case; the 180 s limit of a run stays. If `picture` gets near it, split the suite by group, do not raise the limit |
| Static analysis is wrong in a detail | Marks in the behaviour doc; the measuring mode in M5 compares with a real Meta runtime |

## 6. Units

Every unit follows the test-first order of step 0, keeps the file's conventions (short English comments that say why, `#![cfg(windows)]`, no `unwrap` on foreign data) and passes the three host commands of section 4 by itself, without a new `allow(dead_code)`. Commits are made by the orchestrator.

| id | goal | files | dependsOn |
|---|---|---|---|
| U1 | Types, constants and function types of step 1 with layout tests; empty modules `compose` and `stencil` | `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/compose.rs`, `crates/oxivr-core/src/stencil.rs` | none |
| U2 | `Layer`, `Shape`, `read_list` with tests (step 2); the old reader stays | `crates/oxivr-core/src/layers.rs` | U1 |
| U3 | Texture plan, ring and mirror description with corrected tests (step 3) | `crates/oxivr-core/src/textures.rs` | U1 |
| U4 | Geometry of the picture, the rules for bad numbers and the `shade` tests (step 4) | `crates/oxivr-core/src/compose.rs` | U1, U2 |
| U5 | Stencil meshes with tests (step 5) | `crates/oxivr-core/src/stencil.rs` | U1 |
| U6 | Shader and composer with WARP tests (step 6) | `crates/oxivr/src/compose.hlsl`, `crates/oxivr/src/compose.rs`, `crates/oxivr/src/lib.rs` | U3, U4 |
| U7 | Chains, output swapchains, device rule and EndFrame use the composer; old copy path and old core functions removed (step 7, without the mirror) | `crates/oxivr/src/output.rs`, `crates/oxivr/src/lib.rs`, `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/exports/frame.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr-core/src/layers.rs`, `crates/oxivr-core/src/textures.rs` | U2, U3, U4, U6 |
| U8 | Mirror texture with all options, its field in `Session`, its part of `in_use()` and of `close` (step 8) | `crates/oxivr/src/exports/mirror.rs`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/frame_loop.rs` | U7 |
| U9 | FOV stencil, its old name and the extension calls (step 8) | `crates/oxivr/src/exports/stencil.rs`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr/src/xr.rs`, `crates/oxivr/src/session.rs` | U5, U8 |
| U10 | Test game: larger layer memory, the two extension calls, corrected and new checks in `core` (step 9) | `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs` | U1 |
| U11 | Suite `picture` and the stencil group, also called from `core`, with the mirror wrapper, `end_with`, read-back and upload that they need (step 9) | `crates/oxivr-testgame/src/picture.rs`, `crates/oxivr-testgame/src/stencil.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs` | U10 |
| U12 | The room for a person and for the driver (step 9) | `crates/oxivr-testgame/src/room.rs`, `crates/oxivr-testgame/src/scene.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/main.rs` | U11 |
| U13 | End-to-end tests `picture`, `picture_minor_24`, `room` and the judge for points (step 9) | `crates/oxivr-testgame/tests/e2e/main.rs` | U12 |
| U14 | Documents (step 9), including the reported edit to `docs/project.md` | `docs/libovr-behaviour.md`, `docs/differences.md`, `docs/project.md`, `docs/plans/milestone-2.md`, `README.md`, `ci/XRMIMIC.md` | none |

Order of work: U1 and U14 start at once; then U2, U3, U5 and U10; then U4 and U11; then U6 and U12; then U7 and U13; then U8; then U9. The new e2e tests can only be green when all of U1-U13 are in, so the first push comes after U13 and U9.

## 7. Binding corrections from the last review

These override the text above where they differ.

1. **U7, eye offsets.** The offsets are settled before `with_link` is entered: the view scale after `clean_pose`, else `session.eye_poses()`. The body gets them as a finished value. `eye_poses` calls `with_link` itself, and nested read locks are not allowed.
2. **U14, head-locked panels.** `docs/differences.md` gets one more row marked "permanent": a head-locked layer beside other layers follows the head only at the game's frame rate, so it can shake when frames are late; frames with only head-locked layers are not affected. The sentence above the table of missing functions ("The first four rows of the table say which ones") is corrected together with the count of 55.
3. **U6 and U11, bound textures.** The WARP state test and the `state` group keep the just committed colour texture bound as render target and the committed depth texture bound as depth target during EndFrame. They check the pixels of the picture and that both bindings are the same afterwards.
4. **U6, HighQuality.** One more WARP test: a quad seen at a steep angle, with a different colour in each mip level, gives a different pixel with `high_quality` than without it.
5. **U11 and U12, report keys.** `crates/oxivr-testgame/src/report.rs` belongs to the files of both units. Its head comment describes the new samples `stencil` (U11) and `room` (U12).
6. **Public repository.** No unit writes user names, machine names, local home or temp paths, or the location of the private defect list into any file.
