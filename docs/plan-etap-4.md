# OxiVR: detailed plan for milestone 4, Direct3D 12, OpenGL and Vulkan games

Binding source: `docs/opis.md`. Reference: Meta's runtime 210. "The behaviour doc" is `docs/zachowanie-libovr.md`, "the deviation list" is `docs/roznice-oxivr.md`. M1-M3 are on `main` (`84fe159`); this plan starts there.

Marks: [O] read in Meta's machine code, [S] read in the public SDK headers or samples, [I] inferred, [U] unknown, [M] measured by a throwaway probe on GitHub Actions, [H] run or read on the Linux host while planning.

## 0. Facts this plan is built on

Unit U11 folds 0.1 into the behaviour doc in our own words.

### 0.1 Meta's rules that a game can see

**One idea for all APIs** [O]. The runtime keeps an internal D3D11 device. The description checks, their order and codes, chain length (3, or 1 for StaticImage), index rules, -6001 and -6002 are the same for every API. Texture types 3 and 4 (window, camera) give -1025 before the session is looked at.

**Identity** [O]

| API | What must be the same while any chain or mirror lives |
|---|---|
| D3D11 | IUnknown of the device |
| D3D12 | IUnknown of the **command queue**. A second queue of the same device gives -1005. |
| OpenGL | nothing: any context counts as the same |
| Vulkan | the VkDevice handle |

Another object or another API while the count is above 0: -1005. At count 0 everything is released and the next creation may use any API. Wrong adapter: -3009.

**Order of the NULL checks** (-1005 each; then -1002)

| Export | Order |
|---|---|
| CreateTextureSwapChainDX | output, description, device |
| CreateTextureSwapChainGL, CreateMirrorTexture(WithOptions)GL | output, description |
| CreateTextureSwapChainVk, CreateMirrorTextureWithOptionsVk | **device**, output, description |
| GetXxxBufferXxx | output, chain or mirror |

The output is set to NULL or 0 before the later checks.

**When GPU work happens** [O]. Commit only moves the index. Copies, resolves and mips happen at EndFrame/SubmitFrame, on the game's queue or context and on the thread of EndFrame. The game must have submitted its work before EndFrame. The SDK sample says so in a comment [S].

**D3D12** [O, S]
- The pointer is asked for `ID3D11Device`, then `ID3D12CommandQueue`. Neither (an `ID3D12Device` for example): -1005. A COMPUTE or COPY queue: -3006.
- Chains are handed over and expected back in PIXEL_SHADER_RESOURCE, the mirror in RENDER_TARGET. Meta's textures are shared D3D11 textures with simultaneous access. They really are in COMMON when they are handed over and fall back to it after each `ExecuteCommandLists`, so a game that leaves another state also works.
- Depth is always typeless. R11G11B10 has no check of its own.
- GetBufferDX is a plain QueryInterface: failure -1005 for a chain, -3000 for a mirror. `ID3D11Texture2D` of a D3D12 chain: -1005.
- Destroy waits on the CPU until the queue has finished everything already executed.

**OpenGL** [O, S]
- All calls use the current context of the calling thread. Creation, EndFrame and destruction need it.
- Only for type 2D, before the device rule: BindFlags other than RenderTarget and DepthStencil, DX_Typeless, and formats 7, 8, 9 (BGRA sRGB, BGRX, BGRX sRGB) give -1005. BGRA UNORM (6) is allowed.
- Depth formats: MiscFlags is reduced to DX_Typeless and BindFlags becomes DepthStencil. `ovr_GetTextureSwapChainDesc` returns these rewritten values.
- Colour with BindFlags 0 is legal and can be rendered to.
- With AutoGenerateMips the game's texture has the levels that the description asks for; the runtime fills them in on its own side.
- Targets: 2D 0x0DE1, 2D array 0x8C1A, multisample 0x9100, multisample array 0x9102, cube 0x8513, cube array 0x9009, mirror 0x0DE1.
- Nothing is flipped. The game sets TextureOriginAtBottomLeft. The mirror has its first row at the top.
- The GL-only checks do not exist for the mirror.
- No context at creation crashes Meta's runtime.

**Vulkan** [O, S]
- Instance list, 184 characters: `VK_KHR_surface VK_KHR_external_memory_capabilities VK_KHR_win32_surface VK_KHR_external_fence_capabilities VK_KHR_external_semaphore_capabilities VK_KHR_get_physical_device_properties2`
- Device list, 236 characters: `VK_KHR_swapchain VK_KHR_external_memory VK_KHR_external_memory_win32 VK_KHR_external_fence VK_KHR_external_fence_win32 VK_KHR_external_semaphore VK_KHR_external_semaphore_win32 VK_KHR_get_memory_requirements2 VK_KHR_dedicated_allocation`
- They work without a session and without `ovr_Initialize`. The instance LUID is ignored. The device LUID must be a DXGI adapter, else -1005; a DXGI failure gives -1009. Then:

| names | size pointer | Result |
|---|---|---|
| any | NULL | -1005 |
| NULL | valid | size = length + 1, success |
| valid | value too small | size = length + 1, -1016, text untouched |
| valid | value large enough | text with its zero byte, size = length + 1, success |

- `ovr_GetSessionPhysicalDeviceVk`: NULL instance, NULL output -1005; output = NULL; bad session -1002; Vulkan functions missing -3025; a second instance in the same session -3008; the first device whose LUID equals the **argument**; none -1010. Without this call the first chain or mirror gives -3025.
- `ovr_SetSynchronizationQueueVk` and the misspelt `ovr_SetSynchonizationQueueVk`: NULL -1005, bad session -1002, else the queue is stored. It may change between frames and stays set when the last chain is gone.
- Queue never set: creation succeeds; EndFrame with a texture layer gives -3000, without one -1004.
- Layout after creation and expected at EndFrame: colour TRANSFER_SRC_OPTIMAL, depth DEPTH_STENCIL_ATTACHMENT_OPTIMAL, BC GENERAL. The mirror starts UNDEFINED; the game moves it once to TRANSFER_SRC_OPTIMAL. Its image is made like a colour chain with one level, slice and sample.
- At EndFrame the runtime records a barrier on the sync queue for every image that a layer uses. The game records none for LibOVR.
- Usage: colour 0x17, depth 0x27, BC 0x07. sRGB formats are MUTABLE_FORMAT. `mipLevels` is the number that the description asks for.
- Formats the driver cannot do: -1009. The runtime asks the driver. BGRX maps to a 24-bit colour format that no current card has, and AMD cards have no 24-bit depth for Vulkan [I]. Vulkan calls that fail: -1015. A failed creation gives the use count back.
- Destroying a chain or mirror waits for the runtime's own last work on that image, not for the game's work. Only the release of the last one waits until the sync queue is idle.
- The game must not use the sync queue on another thread during creation, destruction and EndFrame. **It promises nothing for commit, and nothing for a queue that it had set before.**

### 0.2 What was measured or checked

- The runner `windows-2022` has two software adapters. XRMimic names number 0. Mesa's OpenGL runs on number 0 (its LUID matches), Mesa's Vulkan driver only on number 1. Sharing between the two works in all three APIs [M].
- A D3D11 texture made with `MISC_SHARED | MISC_SHARED_NTHANDLE` and render-target plus shader binding can be imported by D3D12, by Mesa's OpenGL (`GL_EXT_memory_object_win32`) and by Mesa's Vulkan for RGBA8, BGRA8 (D3D12, Vulkan), RGBA16F, R11G11B10F, R32 and R16 typeless, with mips [M]. MSAA, D24S8, D32S8, BC7 and cubes cannot be shared at all [M].
- Direct3D 11 itself may refuse a shared texture on a weaker driver. Microsoft's documents promise R11G11B10F only from shared-resource tier 3, the typeless depth stand-ins from tier 1, and mips only with extended resource sharing. The software adapter has tier 3, so CI never sees such a refusal.
- A shared `ID3D11Fence` orders both queues in both directions in all three APIs [M]. **Trap:** `ID3D11DeviceContext4::Signal` refuses a value older than one that the other side has already queued.
- Copies of every LibOVR kind from a private texture into shared ones gave right pixels in all three APIs, MSAA depth in Vulkan excepted [M]. MSAA depth in D3D12 was measured for D32 only. The way back (mirror) worked too [M].
- **An OpenGL semaphore call makes memory available or visible only for the textures that it names.** `EXT_external_objects` says it for both calls ("memory will also be made visible in the specified buffer and texture objects", 4.2.3, and the same in 4.2.4), and Mesa's source does exactly this per named texture, after the wait and before the signal [H]. The probe named all shared textures with `GL_LAYOUT_GENERAL_EXT` in the signal; its wait had no list [M]. This is why step 5 has a table for these lists.
- The function `glGetUnsignedBytevEXT` can exist while the driver has no answer: Mesa's llvmpipe leaves 8 zero bytes and raises the error 0x502 [M, logs]. The same driver refuses the import of the fence with 0x502, so it takes the way through memory.
- Mesa's Vulkan driver reports the D3D12 fence as importable only for a timeline semaphore, not for a binary one, and a timeline works there with the feature off [M]. So CI never runs the binary way.
- Mesa's Vulkan driver offers D16, D24S8, D32 and D32S8 with 1 to 16 samples [M], and four queues in its graphics family (its source, `queueCount = 4`) [H]. So CI refuses no depth format and can change the sync queue between two real queues.
- Mesa's OpenGL fails on `D3D12_FENCE_VALUE_EXT` because a constant has two meanings; `MESA_EXTENSION_OVERRIDE=+GL_NV_timeline_semaphore` avoids it [M]. Its context on `windows-2022` is **4.2 core**. The list of its extensions there has no `GL_ARB_texture_view` (only `windows-2025` has it), so a query for `GL_TEXTURE_IMMUTABLE_LEVELS`, which is OpenGL 4.3, raises an error [M, logs]. This is why steps 5 and 8 stay within 4.2.
- Intel documents that importing memory in OpenGL is not supported although the driver lists the extension. An extension string proves nothing. A working fence proves nothing about textures either: the two are separate imports.
- The compute shader of step 6 (MSAA depth) and the two pass-through shaders of step 9 are written as SPIR-V words. They ran on a software Vulkan driver on the Linux host: D32, D16 and D32S8 with 4 samples, 60 x 44, 0 wrong of 2640 pixels each; the triangle was right [H].
- `windows` 0.101 and `ash` 0.38 (default features off) compile for `x86_64-pc-windows-gnu` with every call that this plan names, including `CreateTexture2D(desc, None, None)`, `Owned<HANDLE>`, `ID3D12CommandQueue::GetDevice`, `GetAdapterLuid`, `ResolveSubresourceRegion`, `ID3D11Device5::{CreateFence, OpenSharedFence}`, `ID3D11Fence::{SetEventOnCompletion, GetCompletedValue}`, `ID3D11DeviceContext4::{Wait, Signal}`, `IDXGIResource1::CreateSharedHandle`, `ash::Device::{wait_for_fences, queue_wait_idle}` [H]. `ash` adds exactly one package to `Cargo.lock`. An unused `ash` gives only a Cargo warning; clippy with `-D warnings` exits 0 [H].
- **Threads** [H]. The D3D11 and D3D12 interfaces of `windows` 0.101, `ash::Device`, `ash::Instance` and the Vulkan handles of `ash` are `Send` and `Sync`. `HANDLE`, `Owned<HANDLE>`, raw pointers, `HWND`, `HDC` and `HGLRC` are not. A `Turns` and a `Box<dyn Api>` with the type `SharedHandle` of step 3 compile as `Send`.
- With `pub trait Gpu: Any + Send + Sync`, `(gpu as &dyn Any).downcast_ref::<T>()` compiles for a `&dyn Gpu` with the pinned toolchain [H].
- Cargo 1.100.1 puts test programs into `target/debug/build/oxivr-testgame/<hash>/out/e2e-<hash>.exe`, **not** into `target/debug/deps`. `cargo test -p oxivr-testgame --test e2e --no-run --message-format=json` names the file: exactly one `compiler-artifact` message has the target `e2e` and an `executable` [H]. The only path compiled into that program is `CARGO_BIN_EXE_oxivr-testgame`, that is `target/debug/oxivr-testgame.exe` of the workspace.

### 0.3 State of the code

The probe session of `ovr_Create` already runs on **our own** D3D11 device on the headset's adapter (`session.rs::probe`, `device_on`). It is a full session that has begun and shown an empty frame. The composer, the swapchains and the mirror work on any D3D11 device. `Chain.copy` already means "the picture is copied into a private texture during EndFrame when it was committed since the last frame" (`TexturePlan::copy`, `Ring::pending`). M4 builds on these three things.

`guard::OvrError::new` writes every error to the log, each different line once per process (`guard::log_once`). `frame_loop::end` already has a place where an error after the finished frame does not reach the game (`input::vibrate`). Both are reused.

This is new function, not a bug fix, so there is nothing to reproduce. Today 14 exports and every D3D12 queue return -1009 (`exports/stubs.rs`, `d3d11.rs::d3d11_device`).

## 1. Approach

### 1.1 How a game's picture reaches the composer

| | A. A composer and an OpenXR binding per API | B. The game draws directly into shared D3D11 textures (Meta's way) | C. Private textures in the game's API, copied into plain shared textures |
|---|---|---|---|
| New drawing code | Three more composers, mirrors and swapchain paths | None | None |
| Formats | All | MSAA, D24S8, D32S8, BC7 and cubes cannot be shared, so C is needed beside it | All, one path |
| GPU cost | None extra | None extra; the texture loses compression because it is simultaneous-access | One copy per committed picture, estimated 0.2-0.4 ms for two eyes of 2500 x 2500 (a resolve for MSAA costs nothing extra) |
| Testable in CI | OpenGL not at all: XRMimic's binding needs an extension that no software driver has | Yes | Yes |
| D3D11 games | Unchanged | Unchanged | Unchanged |

**Chosen: C.** It is the least new code that covers everything: one path per API for all formats, and the existing composer, mirror, swapchains and private-copy rule stay as they are. B saves one copy but needs all of C beside it. If a real GPU shows that the copy matters, B can be added for single-sample colour in one place (`Api::create_chain`).

### 1.2 When the copy happens: EndFrame, not commit

The probe report proposed the copy at commit. EndFrame is right:

- A game may commit before it submits its command lists. Meta's commit only moves an index, so this works there. A copy at commit would show the previous content.
- A game that commits several times shows only the last picture. EndFrame copies once.
- The Vulkan sync queue may be set after a commit, and Meta's contract forbids its use on another thread only during creation, destruction and EndFrame. A submit at commit could race with the game.
- OpenGL needs its context at EndFrame in Meta's runtime too, but not at commit on NVIDIA and Intel.
- OxiVR already has the rule "copy what was committed since the last frame" in EndFrame (`Ring::pending`).

So **one** shared texture per chain is enough (six for a cube), not one per place in the ring, because it holds only the last shown picture. That also saves memory against the report's proposal.

### 1.3 The device and the session

For D3D12, OpenGL and Vulkan the session stays on our own device. When the game makes its first texture the probe session simply gets its composer. No second `xrCreateSession`, no second start, no black gap. D3D11 games keep today's path: the session moves to the game's device.

When the last texture of such a game is gone, everything in the game's API is released at once (Meta does the same). This is needed: the game may destroy its VkDevice or context before `ovr_Destroy`.

### 1.4 Order on the GPU: taking turns on one fence

One shared `ID3D11Fence` and one counter. Whoever works next waits for the counter's value and signals the next one:

1. game's queue: wait(v), copy the committed pictures, signal(v+1)
2. our D3D11 context: wait(v+1), compose, signal(v+2), flush
3. both eye images are released and `xrEndFrame` is called: the headset has its picture
4. only with a visible mirror, game's queue: wait(v+2), copy into the game's mirror, signal(v+3); our context waits for v+3 before it draws anything else

Values rise in queue order, so the trap of 0.2 cannot happen. No CPU waits for a GPU. Step 1 is skipped when nothing is pending. The mirror shows this frame; the game's queue then waits on the GPU for our composer, which has to run on the same GPU anyway.

**The mirror comes last on purpose.** Its turn puts a GPU wait on our D3D11 context, and in the way through memory the CPU waits for the composer. The runtime uses the same context when images are released and frames are ended, so an earlier mirror turn would hold back the headset for the preview on the monitor. For the same reason an error of the mirror copy never stops a frame: the frame counts as shown, the mirror keeps its last picture, and the error is in the log.

The fence orders us and the game's queue. It does **not** by itself make the memory of one side visible to the other in OpenGL and Vulkan, and it does not order our copy after the game's own drawing on that queue. OpenGL needs the texture lists of step 5 for this, Vulkan the barriers of step 6.

**The fence is proven once before it is trusted.** A driver could accept the import and then ignore the values. Our D3D11 context would wait for a value that never comes, and the headset would stay black without any error. So in OpenGL and Vulkan the first turn is empty: D3D11 has signalled 1 and flushed, the game's side waits for 1 and signals 2, and the CPU waits for 2 on an event, at most 5 s. Windows resets a GPU after about 2 s of one piece of work, so a healthy driver always answers in time, also while the game loads. This wait ends at the signal and happens once per use of an API. If it fails, D3D11 signals a value above all others, which frees a queue that still waits, everything goes through memory, the log says why, and `ID3D11DeviceContext4::Wait` is never called. D3D12 needs no proof: `ID3D11Fence` and `ID3D12Fence` are the same object of the system.

What the proof does not show: a wait that returns too early. That gives a torn picture, not a black one; the person's run looks for it. Nor does it show that textures can be shared. That is known only after each import, so the log speaks about textures only then (1.5).

### 1.5 Second way: through memory

Some drivers cannot share, and BC textures cannot be shared portably. Then the game's API reads the pixels back and D3D11 uploads them. This always works for OpenGL and Vulkan.

- BC: always this way, once per commit. Such textures are nearly always static. This is the plan, not a fallback, so nothing is logged.
- OpenGL: when an import or the proof fails, or when Direct3D 11 refuses the shared texture. The import is **tried** once per texture; no extension string is trusted.
- Vulkan: the same, and when the game did not enable the extensions.
- D3D12: only BC. Sharing with D3D11 is part of the system; a failure gives -3000 as in Meta's runtime.

**The log says which way was taken**, for a person with a real card and for CI. There are exactly three lines, all written by functions of `shared.rs`; `<API>` is `OpenGL` or `Vulkan`:

| When | Line |
|---|---|
| after an import that succeeded, chain or mirror | `<API> shares textures with Direct3D 11` |
| one chain or mirror cannot be shared: Direct3D 11 refuses the shared texture, or its import fails | `<API> cannot share a texture (<why>), so its picture goes through memory` |
| the game's API cannot share at all: extensions missing, fence not imported or not proven, or a semaphore call that fails later | `<API> cannot share textures (<why>), so every picture goes through memory` |

The proof of the fence alone writes nothing when it succeeds, because it says nothing about textures. `<why>` names the call, its error, and for the second line the size and DXGI format. Each different line is written once per process, so a game that makes its textures again and again does not fill the log.

`WGL_NV_DX_interop2` (Meta's way for OpenGL) was weighed as another way for Intel and is **left out**: no software driver has it, so it would ship untested, and the memory way already works everywhere. Add it if a person's run shows a driver in use that needs it.

### 1.6 Vulkan: which extension list

OxiVR returns Meta's two lists unchanged. They already hold everything our method needs. A timeline semaphore would need a **feature**, which a list of names cannot switch on. The semaphore is chosen by asking the driver:

1. a binary semaphore can import a D3D12 fence: use it with `VkD3D12FenceSubmitInfoKHR` (legal without any feature);
2. else a timeline semaphore can: make and import one. Strictly the spec wants the feature, which a game does not enable for LibOVR. Mesa accepts it [M];
3. else, or when any call or the proof of 1.4 fails: through memory.

A game that ignores the functions has no `vkImportSemaphoreWin32HandleKHR` (`vkGetDeviceProcAddr` returns NULL) and goes through memory. Meta's runtime refuses such a game with -1009 or -1015; ours works.

### 1.7 D3D12 textures and compression

Single-sample colour textures and the mirror get `ALLOW_SIMULTANEOUS_ACCESS` and are created in COMMON. From there they are promoted to whatever state the game names and fall back after each execution, exactly as Meta's textures do. A game that hands back another state still works, and our copy needs no barrier. The flag can prevent compression, which costs the game some bandwidth. That is the same cost as in the original, and it buys the original's tolerance. MSAA, depth and BC cannot have the flag; they are created in PIXEL_SHADER_RESOURCE and follow the sample's contract with real barriers.

### 1.8 Dependencies

| | `ash` 0.38 (Vulkan types and tables) | Hand-written declarations |
|---|---|---|
| Code | One line; no link and no forced load with default features off | About 45 structs and 60 function types, in the DLL and again in the test game: more than 1000 lines |
| Risk | MIT/Apache-2.0, one package, no further dependencies | A wrong field is silent memory corruption |

**`ash` it is.** OpenGL needs about 45 functions with plain integer arguments and no structs, so a small table in the style of `xr.rs::functions!` is shorter than a crate. All functions are looked up at run time in the library the game has loaded (`GetModuleHandleW`), never linked or loaded by us. Only types come from `windows::Win32::Graphics::OpenGL`, because its functions would link `opengl32.dll`.

### 1.9 The test game

Every suite talks to a small trait `Gpu` instead of D3D11. Four choices keep it small:

- **One painter for all APIs.** Today's room shader would need ports to GLSL and SPIR-V. Instead the CPU turns the boxes into triangles in clip space, and each API draws coloured triangles with a pass-through shader. Hidden faces are dropped by geometry, so no API needs a culling rule.
- **Row 0 is the top row in every API.** The suites check memory rows, and OxiVR never flips on its own. So their expectations hold unchanged for OpenGL, whose drawing is turned over by the CPU step.
- **D3D12 and Vulkan submit their work right before EndFrame**, after the commits. So every suite proves the hardest order of 1.2 without a special test. The only other moments are a read back and the destruction of a texture or session (step 2).
- **What an API refuses is asked, not listed.** A card may lack a format that another one has. The suites ask `Gpu::refuses`, check that OxiVR gives the same code, and go on with the next case.

## 2. Files

| File | Change and reason |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `crates/oxivr/Cargo.toml`, `crates/oxivr-testgame/Cargo.toml` | `ash`; `windows` features `Win32_Graphics_Direct3D12`, `Win32_Graphics_Gdi`, `Win32_Graphics_OpenGL`, `Win32_UI_WindowsAndMessaging` |
| `crates/oxivr-core/src/abi.rs` | 13 function types, constants -3006, -3025, -1025 |
| `crates/oxivr-core/src/graphics.rs` (new), `lib.rs` | Pure rules: identity, share plan, GL and Vulkan numbers, extension lists |
| `crates/oxivr-core/src/compose.rs` | `DISTANCE_DEPTH_24` |
| `crates/oxivr/src/shared.rs` (new) | Trait `Api`, the D3D11 side of sharing, the turns and their proof, the memory way, the three log lines |
| `crates/oxivr/src/guard.rs` | `log_once` takes a level and a line and is `pub`, so the three lines use it too |
| `crates/oxivr/src/d3d12.rs`, `opengl.rs`, `vulkan.rs` (new) | One implementation of `Api` each |
| `crates/oxivr/src/d3d11.rs` | `Buffers`, chains and mirrors of all APIs, views by format, copy of all mips |
| `crates/oxivr/src/compose.rs`, `compose.hlsl` | Copy from six faces and of all mips; depth as raw 24 bits |
| `crates/oxivr/src/session.rs` | `use_device` for all APIs, `LinkKind` goes away, release at count 0, Vulkan setup, lock order text |
| `crates/oxivr/src/frame_loop.rs`, `output.rs` | The turns around the composer, the mirror after the frame; the Vulkan queue rule |
| `crates/oxivr/src/exports/textures.rs`, `mirror.rs`, `stubs.rs`, `mod.rs`, `opengl.rs` (new), `vulkan.rs` (new), `crates/oxivr/src/lib.rs` | 14 real exports; the DX exports take a queue |
| `crates/oxivr-testgame/src/graphics.rs`, `geometry.rs` (new) | Trait `Gpu`, the choice of the API, triangles |
| `crates/oxivr-testgame/src/d3d11.rs`, `libovr.rs`, `checks.rs`, `picture.rs`, `room.rs`, `scene.rs`, `play.rs`, `report.rs`, `main.rs` | Suites over the trait; option `--graphics` |
| `crates/oxivr-testgame/src/d3d12.rs`, `opengl.rs`, `vulkan.rs` (new) | The game in each API with its own checks |
| `crates/oxivr-testgame/tests/e2e/main.rs`, `trace.rs` | Module `graphics` with 11 runs, which also judge the log; the game session is the last one |
| `.github/workflows/ci.yml`, `ci/setup-windows.ps1` | Job `graphics` with three parts; Mesa and the Vulkan loader, pinned |
| `docs/plan-etap-4.md` (new), `docs/zachowanie-libovr.md`, `docs/roznice-oxivr.md`, `README.md`, `ci/XRMIMIC.md` | See step 11 |

`docs/eksporty-libovr.txt`, `ci/check-exports.sh`, `ci/xrmimic.json` and the package for people stay as they are.

## 3. Steps

### Step 1. Manifests, types and pure rules (U1)

**Manifests.** In `[workspace.dependencies]`: `ash = { version = "0.38", default-features = false, features = ["std"] }`; the four `windows` features. `ash.workspace = true` under `[target.'cfg(windows)'.dependencies]` of `oxivr` and `oxivr-testgame`.

**`abi.rs`.** Constants `ERROR_ACCESS_DENIED = -1025`, `ERROR_DISPLAY_INIT = -3006`, `ERROR_INITIALIZE_VULKAN = -3025`. Function types (Vulkan's dispatchable handles are `*mut c_void`, a VkImage is `u64`, the LUID goes by value):

- `FnCreateTextureSwapChainGL(Session, *const TextureSwapChainDesc, *mut SwapChain)`
- `FnGetTextureSwapChainBufferGL(Session, SwapChain, i32, *mut u32)`
- `FnCreateMirrorTextureGL`, `FnCreateMirrorTextureWithOptionsGL` `(Session, *const MirrorTextureDesc, *mut Mirror)`
- `FnGetMirrorTextureBufferGL(Session, Mirror, *mut u32)`
- `FnGetInstanceExtensionsVk`, `FnGetDeviceExtensionsVk` `(GraphicsLuid, *mut c_char, *mut u32)`
- `FnGetSessionPhysicalDeviceVk(Session, GraphicsLuid, instance: *mut c_void, *mut *mut c_void)`
- `FnSetSynchronizationQueueVk(Session, *mut c_void)`, used for both spellings
- `FnCreateTextureSwapChainVk(Session, device, *const TextureSwapChainDesc, *mut SwapChain)`
- `FnGetTextureSwapChainBufferVk(Session, SwapChain, i32, *mut u64)`
- `FnCreateMirrorTextureWithOptionsVk(Session, device, *const MirrorTextureDesc, *mut Mirror)`
- `FnGetMirrorTextureBufferVk(Session, Mirror, *mut u64)`

**`graphics.rs`** (no Windows or Vulkan crate; plain numbers as in `textures.rs`):

```rust
/// The graphics object to which all textures of a session belong. Numbers are only compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity { D3D11(usize), D3D12(usize), OpenGl, Vulkan(u64) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameApi { D3D12, OpenGl, Vulkan }
impl GameApi {
    /// For the log: "Direct3D 12", "OpenGL", "Vulkan".
    pub fn name(self) -> &'static str
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content { Color, Depth, Blocks }

/// The plain textures on our device that take the picture of a chain.
pub struct SharePlan {
    pub texture_format: u32, // DXGI, of the texture
    pub view_format: u32,    // DXGI, of its view
    /// Levels of the game's own texture, never 0.
    pub game_mips: u32,
    /// Levels that are copied into our texture, which has exactly these. Never 0.
    pub mips: u32,
    pub faces: usize,        // 6 for a cube, else 1
    pub content: Content,
}
/// The description has passed `CreateTexture2D`.
pub fn share_plan(desc: &TextureSwapChainDesc, plan: &TexturePlan, api: GameApi) -> SharePlan
/// The number of levels that D3D11 makes: 0 asks for all.
pub fn mip_count(width: u32, height: u32, mips: u32) -> u32   // 0 -> floor(log2(max)) + 1
```

Rules of `share_plan`:
- `game_mips`: 1 with more than 1 sample, else `mip_count(w, h, plan.mips)`, **also with AutoGenerateMips**. The level count of every texture in the game's API and every source index (`f * game_mips + m`) use this number, never `plan.mips` or `mips`.
- Colour: format = `plan.view_format`; for OpenGL BGRA and BGRX (87, 88, 91, 93) become 28 or 29. `mips` = 1 with AutoGenerateMips, else `game_mips`.
- Depth (`plan.is_depth`): `mips` 1. OpenGL: 39/41. Vulkan with more than 1 sample: 39/41. Else D16: 53/56; D24S8: 39/42 (`DXGI_FORMAT_R32_UINT`, raw bits); D32, D32S8: 39/41.
- BC: `plan.view_format` for both, `mips` = `game_mips`, `Content::Blocks`.
- `faces`: 6 for `plan.cube`. A cube of a depth format gets 0: it can show nothing in any layer.

Tests for the two numbers: 512 x 256 with mips 0 gives 10/10, with AutoGenerateMips 10/1; mips 3 with AutoGenerateMips 3/1; 4 samples with mips 0 give 1/1; a 64 x 64 cube with mips 0 and AutoGenerateMips 7/1; depth with mips 0 gives 10/1.

Further functions, each with a unit test over all formats and edge values:
- `check_type(texture_type) -> Result<(), OvrResult>`: 3 and 4 give -1025.
- `gl_desc(&desc) -> Result<TextureSwapChainDesc, OvrResult>`: the 2D-only checks of 0.1, then the rewrite for depth.
- `gl_target(&desc) -> u32`, `gl_format(format) -> Option<u32>`:

| LibOVR | GL | LibOVR | GL | LibOVR | GL |
|---|---|---|---|---|---|
| 4, 6, 8 | 0x8058 | 13 | 0x8CAC | 19 / 20 | 0x83F3 / 0x8C4F |
| 5, 7, 9 | 0x8C43 | 14 | 0x8CAD | 21 / 22 | 0x8E8F / 0x8E8E |
| 10 | 0x881A | 15 / 16 | 0x83F1 / 0x8C4D | 23 / 24 | 0x8E8C / 0x8E8D |
| 11 / 12 | 0x81A5 / 0x88F0 | 17 / 18 | 0x83F2 / 0x8C4E | 25 | 0x8C3A |

- `gl_transfer(view_format) -> (internal, format, type, bytes per texel)`: 28 (0x8058, 0x1908, 0x1401, 4); 29 (0x8C43, same); 10 (0x881A, 0x1908, 0x140B, 8); 26 (0x8C3A, 0x1907, 0x8C3B, 4); 41 (0x822E, 0x1903, 0x1406, 4).
- `vk_format(format) -> Option<i32>`: 4→37, 5→43, 6→44, 7→50, 8→30, 9→36, 10→97, 11→124, 12→129, 13→126, 14→130, 15→133, 16→134, 17..20→135..138, 21→143, 22→144, 23→145, 24→146, 25→122. `vk_share_format(view_format, format)`: 56→70, 42→98, 41→100, else `vk_format(format)`.
- `vk_image(&desc) -> (flags, usage)`: usage of 0.1; MUTABLE_FORMAT (0x8) for sRGB colour formats and for DX_Typeless, CUBE_COMPATIBLE (0x10) for cubes. Meta leaves the cube flag out, which makes cube views illegal. The flag harms nobody.
- `block_bytes(format)`: 8 for BC1, else 16.
- `INSTANCE_EXTENSIONS`, `DEVICE_EXTENSIONS` and `extension_answer(text, has_buffer, size: Option<u32>) -> ExtensionAnswer { code, size: Option<u32>, write: bool }` with the table of 0.1. The test pins 185 and 237.

**`compose.rs`.** `pub const DISTANCE_DEPTH_24: u32 = 5;` ("A depth texture with 24 raw bits. Only the DLL knows the texture, so it sets this one."). The test function `shade` treats it like the other two depth values.

### Step 2. The test game over a trait (U2)

No change in what D3D11 checks, only additions; all `swap::` and `xr::` tests stay green.

**`main.rs`, module `options`.** `--graphics d3d11|d3d12|opengl|vulkan|vulkan-no-extensions`, default `d3d11`; field `graphics: Graphics` (enum in `options`, so its tests run on Linux). An unknown name is an error.

**`geometry.rs`** (`#[cfg(any(windows, test))]`, tests on Linux):

```rust
/// A corner in Direct3D's clip space (y up, depth 0 to 1) and its linear colour.
#[repr(C)] pub struct Vertex { pub place: [f32; 4], pub color: [f32; 4] }
pub struct Object { place, half_size, color, grid }      // moves here from scene.rs, with FLOOR
/// Two triangles for each face of the objects that the eye can see.
pub fn vertices(projection: Matrix, eye: Posef, objects: &[Object]) -> Vec<Vertex>
/// The same corners for an API whose clip space has row 0 at y = -1; `gl_depth`: depth -1 to 1.
#[allow(dead_code)] // until every API has its file
pub fn turned(vertices: &[Vertex], gl_depth: bool) -> Vec<Vertex>   // y = -y; z = 2z - w
```

A box face is visible when the eye, moved into the box's axes, lies beyond that face. Its light is `0.5 + 0.25 * axis`, as in today's shader. A floor (`grid > 0`) becomes dark cells (`color * 0.1`) with lines 2 cm wide in `color` between them, all in one plane and without overlap. Tests: a box in front shows 1 to 3 faces; from below the floor nothing; a known corner lands where `math::projection` puts it; `turned` twice for y gives the original.

**`graphics.rs`**

```rust
#[derive(Clone, Debug, PartialEq)]
pub enum Texture { D3D11(ID3D11Texture2D), D3D12(ID3D12Resource), OpenGl(u32), Vulkan(ash::vk::Image) }

/// Mips, slices and samples as the graphics API reports them. A cube has 6 slices.
pub struct Shape { pub mips: u32, pub slices: u32, pub samples: u32 }

/// The game's side of one graphics API. Rows count from the first one in memory.
pub trait Gpu: Any + Send + Sync {
    fn adapter_name(&self) -> &str;
    fn luid(&self) -> LUID;                       // the one that ovr_Create gave
    /// Another device (D3D12: another queue of the same device). `None` for OpenGL.
    fn second(&self) -> Result<Option<Box<dyn Gpu>>, String>;
    /// What this API needs after each ovr_Create.
    fn attach(&self, _: &Api, _: Session) -> Outcome { Ok(()) }
    fn create_chain(&self, api: &Api, session: Session, desc: *const TextureSwapChainDesc, chain: *mut SwapChain) -> OvrResult;
    fn chain_buffer(&self, api: &Api, session: Session, chain: SwapChain, index: i32) -> (OvrResult, Option<Texture>);
    /// `None` when this API has no older call without options.
    fn create_mirror(&self, api: &Api, session: Session, desc: *const MirrorTextureDesc, mirror: *mut Mirror, with_options: bool) -> Option<OvrResult>;
    fn mirror_buffer(&self, api: &Api, session: Session, mirror: Mirror) -> (OvrResult, Option<Texture>);
    /// The code for a description that Direct3D 11 takes and this API or its driver does not.
    fn refuses(&self, _: &TextureSwapChainDesc) -> Option<OvrResult> { None }
    /// `desc` tells OpenGL what kind of texture it is.
    fn shape(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Option<Shape>;
    /// Fills the largest level of slice 0, or rectangles (left, top, right, bottom) of it.
    fn fill(&self, texture: &Texture, desc: &TextureSwapChainDesc, parts: &[(Option<[i32; 4]>, [f32; 4])]) -> Outcome;
    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome;
    /// Subresources count as in Direct3D: slice * levels + level.
    fn upload(&self, texture: &Texture, desc: &TextureSwapChainDesc, subresource: u32, bytes: &[u8], row_pitch: u32) -> Outcome;
    /// Draws on what is there. `depth` has no level but one.
    fn draw(&self, color: (&Texture, &TextureSwapChainDesc), depth: Option<(&Texture, &TextureSwapChainDesc)>, vertices: &[Vertex]) -> Outcome;
    /// The largest level of slice 0 of an R8G8B8A8 texture. Submits first and waits for the GPU.
    fn read_back(&self, texture: &Texture, desc: &TextureSwapChainDesc) -> Result<Picture, String>;
    /// Gives the recorded work to the GPU. Does nothing when there is none.
    fn submit(&self) -> Outcome { Ok(()) }
    /// Prepares one other thread of the game for LibOVR calls that use textures.
    fn enter_thread(&self) -> Outcome { Ok(()) }
    /// Undoes `enter_thread`, on the same thread and before it ends.
    fn leave_thread(&self) -> Outcome { Ok(()) }
}
/// The device of one API, for checks that only this API has.
pub fn own<T: Gpu>(gpu: &dyn Gpu) -> Option<&T> { (gpu as &dyn Any).downcast_ref() }

impl Graphics {
    pub fn open(self, api: &Api, session: Session, luid: GraphicsLuid) -> Result<Box<dyn Gpu>, String>;
    /// Groups of the suite `core` that only this API has.
    pub fn checks(self) -> &'static [(&'static str, Check)];
}
```

Checks for one API call `own::<d3d11::Gpu>(game.gpu.as_ref())`, or the type of their own file. `Picture` and the colours move here from `d3d11.rs`. `Picture` keeps `size` and `bytes` and **loses its field `format`**: OpenGL and Vulkan have no DXGI format to report, and the only reader is the D3D11 check named below. A mirror is described to `read_back` by a `TextureSwapChainDesc` with its format and size.

`d3d12.rs`, `opengl.rs`, `vulkan.rs` start as stubs: `open` returns `Err("... is not built yet")`, `CHECKS` is empty.

**When recorded work is submitted.** This rule lives in `libovr.rs`, so no check can forget it:

| Call of the test game | `gpu.submit()` |
|---|---|
| every EndFrame and SubmitFrame of `Game` | right before the LibOVR call, after the commits |
| `Game::destroy`, `Game::shutdown` | right before `ovr_Destroy` and `ovr_Shutdown` |
| `Chain::drop`, `MirrorTexture::drop` | right before the destroying call |

The last two rows are LibOVR's contract: it protects work that the queue has, not work that is still in an open command list. `destroy_with_live_textures` draws once more after its last frame and then destroys the session. Without the submit the next frame would run commands on destroyed images. Frames without a texture layer submit as well. `submit` takes `&self` and may be called from any thread, because `destroy_during_wait` destroys from another one. In a `drop` and in the two functions without a result, a failed submit is printed with `eprintln!` in the form that `d3d11.rs` uses, and the LibOVR call still happens.

Every living chain belongs to `Game.gpu`: `gpu` can only be exchanged while no `Chain` borrows the game, and `try_chain` with another `Gpu` is used only for calls that must fail. So one submit reaches all recorded work.

**Refused descriptions.** One helper on `Game` in `libovr.rs`, used by every loop over formats, sample counts or flags:

```rust
/// True when the graphics API does not take this description. The library must then give the same
/// code, so this also adds the test "<name> is refused".
pub fn refused(&self, r: &mut Report, name: &str, desc: &TextureSwapChainDesc) -> bool
```

It asks `gpu.refuses(desc)`; for `Some(code)` it calls `try_chain` with the game's own `Gpu` and compares the codes. The loop then does `if game.refused(r, name, &desc) { continue; }`, so one missing format never ends the rest of a group. The names of these tests are how a reader and the end-to-end tests see which formats were left out.

**Temporary allows.** The test game is a program, so clippy reports what nobody calls yet. Exactly three places get `allow(dead_code)`, each with the comment "until every API has its file": `#![allow(dead_code)]` in `graphics.rs`, `turned` in `geometry.rs`, and the struct `Api` inside the macro `api!` in `libovr.rs` (its fields for OpenGL and Vulkan). U10 removes all three. No other file gets one.

**`libovr.rs`.** `Api` gets the field `graphics` (set in `open`), so no signature of the checks changes. `api!` gets the 14 new functions. `Game.gpu: Box<dyn Gpu>`; `Game::start` and `recreate` call `attach`. `Chain` keeps its `desc`; `texture()` gives a `Texture`. `try_chain(&dyn Gpu, desc)`.

**Suites.** `picture.rs`, `room.rs`, `scene.rs`, `play.rs` and `checks.rs` use the trait. `scene::Painter` and its shader go away; `d3d11.rs` gets the small pass-through pipeline. Differences between the APIs stay explicit:
- `Game::refused` guards: the format loop of `checks::textures`; the format loop, the BC blocks and the typeless case of `picture::textures`; every row of the format loop in `picture::depth` (before its loop over the distances; the description comes from a small `depth_desc(format, samples)` that `depth_chain` uses too); the single "DX_Typeless" check of `checks::textures`. "BGRX has alpha 1" runs only when `refuses` gives `None` for BGRX, because the loop has already reported the format. The other depth cases use D32 without samples, which every desktop card has.
- **DXGI formats are compared only with D3D11**, by matching `Texture::D3D11(texture)` and asking `texture_desc(texture).Format`. There are exactly two such checks:
  - `checks::textures`, "DX_Typeless": every API that does not refuse the description makes the chain and shows it, with the new test "frame with DX_Typeless" (`show_chain`, `Ok(SUCCESS)`). Only D3D11 also compares the format with `DXGI_FORMAT_R8G8B8A8_TYPELESS`. D3D12 compares its own in check 4 of step 7; Vulkan and OpenGL have nothing to ask.
  - `picture::mirror`, "its format": every API makes the DX_Typeless mirror and checks its pixels ("DX_Typeless"), also OpenGL, because the OpenGL-only checks do not exist for the mirror. Only D3D11 also compares the format, read from the texture of the mirror instead of the old `Picture.format`.
- `picture::state` runs only with D3D11. `textures`: "view with a NULL description" and `depth_views` only with D3D11; the three checks of mips, slices and samples use `shape` and run where it gives one. The frames after them run with every API.
- `refused_textures`: for OpenGL the rows "depth format as render target and depth" and "depth format without the depth flag" expect success, because the flags are rewritten.
- `mirror_errors` and `buffer_access` use the trait. NULL-device and IID cases run where the call has these arguments.
- `first_two_chains`: the second thread calls `enter_thread` before the barrier and `leave_thread` after its chain is made, also when the creation failed. The first thread then fills and shows both chains, as today, so in OpenGL one of them is used in a context that did not make it.
- `second_device` is skipped when `second()` is `None`; after the swap it calls `attach`.
- New group for all APIs, "another API": while a chain lives, a chain of another API gives -1005 (D3D11 beside the three others, D3D12 beside D3D11). The other two buffer functions give -1005 for this chain. After the chain is destroyed the other API works and shows a frame, and then the first one again. When the other API cannot be opened, the group **fails** with that text; it never skips. So the `core` runs are green only when U4 and U7 are in (section 6).

**New picture cases for all APIs**, because no suite covers them today:
- in `cube`: a 64 x 64 cube with `mips: 0` and AutoGenerateMips. `uploaded` writes 6 x 7 subresources: level 0 of face `f` in the colour of the face, levels 1 to 6 white. Turns +X and -Z must show their face colour. A copy that takes mip `f` of face 0 instead of face `f` shows white or the first face.
- in `depth`: "D24S8 with 4 samples" and "D32S8 with 4 samples" beside the row for D32.

The report gets the key `graphics` with the name of the option.

### Step 3. Shared plumbing in the DLL (U3)

**`guard.rs`.** `log_once` becomes `pub fn log_once(level: i32, line: String)`; its comment loses the words about errors only ("Something can repeat in every frame, so each line is logged only one time."). `OvrError::new` builds the line `"{text} (result {code})"` and passes `LOG_ERROR`. What errors write stays the same.

**`shared.rs`**

```rust
/// The graphics object that a game brings with its textures.
pub enum GameDevice { D3D11(ID3D11Device), D3D12(ID3D12CommandQueue), OpenGl, Vulkan(vk::Device) }
impl GameDevice {
    /// Asks for a D3D11 device, then for a D3D12 queue. Neither: ERROR_INVALID_PARAMETER.
    pub fn from_com(object: &IUnknown) -> Result<Self>;
    pub fn identity(&self) -> Identity;   // pointers of IUnknown for COM objects
}

/// The handle of a shared texture or fence, closed when it is dropped.
pub struct SharedHandle(Owned<HANDLE>);
// SAFETY: a kernel handle is a number that any thread of the process may use and close.
unsafe impl Send for SharedHandle {}
impl SharedHandle { pub fn get(&self) -> HANDLE }

// How pictures travel. The end-to-end tests and the README look for these three lines.
pub fn log_shared(api: GameApi);                       // "<API> shares textures with Direct3D 11"
pub fn log_texture_in_memory(api: GameApi, why: &str); // "<API> cannot share a texture (<why>), so its picture goes through memory"
pub fn log_all_in_memory(api: GameApi, why: &str);     // "<API> cannot share textures (<why>), so every picture goes through memory"

/// Our textures for a chain, one per face, or the one for a mirror, and their handles: one for
/// each, or none at all when the pictures go through memory.
pub fn shared_textures(device: &ID3D11Device, api: GameApi, faces: usize, size: Sizei, mips: u32, format: u32, content: Content) -> Result<(Vec<ID3D11Texture2D>, Vec<SharedHandle>)>;

/// One turn of the game's queue on the shared fence.
#[derive(Clone, Copy)] pub struct Turn { pub wait: u64, pub signal: u64 }

/// The shared fence and whose turn it is. Only the last value lives here.
pub struct Turns { context: ID3D11DeviceContext4, fence: ID3D11Fence, handle: SharedHandle, value: u64, broken: bool }
impl Turns {
    /// Makes the fence, signals 1 on our context and flushes, so the first turn has something to wait for.
    pub fn new(device: &ID3D11Device) -> Result<Self>;
    pub fn handle(&self) -> HANDLE;               // borrowed, for the import
    /// `wait` is the last value, `signal` the one after it.
    pub fn next(&self) -> Turn;
    /// The game's queue has this turn, so our context waits for its end on the GPU.
    pub fn taken(&mut self, turn: Turn);          // value = signal; context.Wait(fence, value)
    /// Our context has finished its turn: Signal(value + 1), value += 1, Flush. Only Flush when broken.
    pub fn ours(&mut self) -> Result<()>;
    /// The game's side has queued an empty turn and flushed. True when its signal arrives within
    /// 5 s; Windows resets a GPU after about 2 s, so only a broken driver takes longer.
    pub fn proven(&mut self, turn: Turn) -> bool; // true: value = signal; false: give_up()
    /// Frees a queue that still waits and never touches the fence again.
    pub fn give_up(&mut self);                    // broken = true; Signal(u64::MAX - 1); Flush
}

/// A picture that must come over from the game.
pub struct Bring { pub chain: usize, pub index: usize, pub targets: Vec<ID3D11Texture2D> }

/// Rows of one face and mip on their way through memory.
pub struct Rows<'a> { pub face: usize, pub mip: u32, pub bytes: &'a [u8], pub pitch: u32 }

/// What OxiVR does in the graphics API of a game that does not use Direct3D 11. Every call comes
/// from a call of the game and holds `submit_lock`. Dropping it waits for the GPU and releases
/// everything.
pub trait Api: Send {
    /// Makes the ring of game textures and takes our textures in. Without handles the pictures of
    /// this chain go through memory.
    fn create_chain(&mut self, id: usize, desc: &TextureSwapChainDesc, plan: &TexturePlan, share: &SharePlan, handles: Vec<SharedHandle>) -> Result<Buffers>;
    fn create_mirror(&mut self, id: usize, desc: &MirrorTextureDesc, texture_format: u32, view_format: u32, handle: Option<SharedHandle>) -> Result<Buffers>;
    /// Work that needs the queue of the game: proves the fence once and finishes the textures that
    /// were made before it. Does nothing while the game has set no queue.
    fn prepare(&mut self, _: &mut Turns) -> Result<()> { Ok(()) }
    /// Copies pictures into our textures. Takes a turn when at least one of them is shared; gives
    /// the others to `memory`.
    fn bring(&mut self, pictures: &[Bring], turns: &mut Turns, memory: &mut dyn FnMut(&Bring, Rows)) -> Result<()>;
    /// The mirror goes through memory, so `show` needs the rows. Asked again for every frame.
    fn mirror_in_memory(&self) -> bool { false }
    /// Copies our picture into the mirror of the game.
    fn show(&mut self, mirror: usize, turns: &mut Turns, rows: Option<Rows>) -> Result<()>;
    /// Waits until the GPU has finished our work with the textures, then releases them.
    fn destroy(&mut self, id: usize);
}

pub struct Share { pub api: Box<dyn Api>, context: ID3D11DeviceContext4, turns: Turns }
```

- **Threads.** `Share` sits in `Outputs`, that in `Session`, and `Session` in a static, so all of it must be `Send`. COM objects and the types of `ash` are; a bare `HANDLE`, `Owned<HANDLE>` or raw pointer is not (0.2). Shared handles therefore always travel as `SharedHandle`. The only other raw pointer is mapped memory in Vulkan, see `Mapped` in step 6. No other type gets an `unsafe impl`.
- **Rule for the counter**: an API calls `turns.next()`, queues wait, work and signal, and calls `turns.taken(turn)` only after the submit or flush succeeded. After an error the counter has not moved, so the next try uses the same values.
- `Share::new(session, device, &GameDevice)`: cast to `ID3D11Device5` and `ID3D11DeviceContext4`; `CreateFence(0, D3D11_FENCE_FLAG_SHARED)`; then `d3d12::open(queue, session.luid, &turns)`, `opengl::open(session.luid, &mut turns)` or `vulkan::open(device, &session.vulkan, &turns)`.
- `receive(&mut self, pictures)`: first `api.prepare(&mut turns)`, so the fence is proven before anything is shared; then nothing for an empty list; else `bring`. The closure calls `UpdateSubresource(targets[face], mip, None, bytes, pitch, 0)`.
- `composed(&mut self)`: `turns.ours()`.
- `show_mirror(&mut self, mirror)`: when `api.mirror_in_memory()`, copy into the staging texture `mirror.download` and map it. Then `api.show`. Its `taken` makes the next drawing into the shared mirror wait for the copy.
- **`shared_textures`**: `BIND_RENDER_TARGET | BIND_SHADER_RESOURCE`, `MISC_SHARED | MISC_SHARED_NTHANDLE`, and the handle from `IDXGIResource1::CreateSharedHandle(None, READ | WRITE, None)`. For `Blocks` normal textures with only the shader binding and no handles. Mesa's Vulkan needs the render-target binding for any shared image [M]. The type of all six faces is the same, so either all have a handle or none.
  - When Direct3D 11 refuses the texture or its handle: for D3D12 that error (-3000). For OpenGL and Vulkan all faces are made again with the same description but without the two sharing flags, and the list of handles is empty. `log_texture_in_memory` gets the text of the first error, but only after **all** plain textures were made. If one of them fails too, its error goes to the game and no line about memory is written. A comment says why: `// Sharing of some formats and of mips is optional for a driver, ordinary textures are not.`
- **Who logs what**: an `Api` that gets no handles logs nothing, because this function has done it, or it is a BC chain. An `Api` whose import fails calls `log_texture_in_memory`; after one that succeeds it calls `log_shared`.
- Tests on WARP:
  - a second D3D11 device opens the fence and plays the game's side. `proven` is true after wait 1, signal 2; two full rounds of `next`, `taken`, `ours` then end at the expected value;
  - `shared_textures` gives as many handles as faces for each DXGI format that `share_plan` can name for colour and depth, with 1 and with several levels, and a second device opens one of them; for BC1 it gives textures and no handles. So a wrong flag shows here and not as a silent way through memory;
    - size 0 gives an error for OpenGL and Vulkan and no log line. The row "width 0" of `mirror_errors` in the picture suite reaches the same path.

**`d3d11.rs`.** `Buffers { D3D11(Vec<ID3D11Texture2D>), D3D12(Vec<ID3D12Resource>), OpenGl(Vec<u32>), Vulkan(Vec<u64>) }`, `Clone`. `Chain { desc, plan, buffers, ring, sources: Vec<ID3D11Texture2D>, views, depth_24: bool, copy }`: `sources` are the buffers themselves for D3D11, else our textures, one per face. `create_chain(session, &GameDevice, desc)`:

1. `plan(desc)` as today.
2. `session.use_device(device)`.
3. D3D11: exactly today's code.
4. Others: take `submit_lock` and keep it to the end. Then run the body inside `with_link`, with `outputs` locked:
   - the identity of the link is still the wanted one, else -1005; when there is none because another thread has just destroyed the last texture, `use_device` runs again first;
   - `CreateTexture2D(desc, None, None)` with today's D3D11 description, which only validates: every bad size, sample or mip count gives the same -3000 as in D3D11. `share_plan` runs after it;
   - `shared_textures`, `api.create_chain`, `api.prepare(&mut turns)` (an error there destroys the new textures again), the views;
   - one view for a flat chain; with a cube or AutoGenerateMips the private copy of today (`create_copy` with `share.view_format` and `share.mips`; full chain for AutoGenerateMips).
5. The body ends and **both guards (link and outputs) are dropped**. Only then, on an error and still under `submit_lock`, call `session.release_unused()`, so the use count is given back. `RwLock` and `Mutex` are not reentrant: a call from inside the closure would hang on the first refused description. `create_mirror` has the same order.

`picture()`: with other APIs `bring = pending.then_some(index)`; `copy` when there is a private copy; the view goes to `flat`, `cube` or `depth_24` (view format R32_UINT). `faces == 0` leaves all views empty.

`destroy_chain`/`destroy_mirror`: for the other APIs take `submit_lock` first (a running EndFrame has no references of its own there), remove from the map, `api.destroy(id)`, end the guards, `release_unused()`. D3D11 stays without the lock.

`Mirror` gets `buffer: Buffers` and `download: Option<ID3D11Texture2D>`, a staging texture that is made with every OpenGL and Vulkan mirror, because nothing is created in a frame and the proof may come later. For the other APIs `texture` comes from `shared_textures` in the exact format (OpenGL: BGR formats as RGBA), and `mirror_plan` gives the game's format.

**`compose.rs`, `compose.hlsl`.** `Copy.from: Vec<ID3D11Texture2D>`: one texture with slices, or one per face. `levels` = 1 with AutoGenerateMips, else the mips of the target; every level is copied. `Source.depth_24`, a fifth view `Texture2DArray<uint> depth_24 : register(t4)`; `draw` sets `DISTANCE_DEPTH_24`; in the shader `z = (depth_24.Load(...) & 0xFFFFFF) / 16777215.0`. Two tests on WARP: `private_copies` gets a cube from six textures with two mips; `layers_hide_each_other_by_distance` runs a third time with an R32_UINT texture whose upper 8 bits are set.

**`session.rs`.** `LinkKind` goes away. `Link { own: bool, game: Option<Identity>, .. }`: `own` means our device. `use_game_device` becomes `use_device(&GameDevice)`:

```
there = link.game == Some(wanted); in use and not there -> -1005 (as today, under the same locks)
D3D11:  today's path; game = Some(..), own = false
others: if !own { close_link; probe }          // back from a D3D11 device
        if no outputs { d3d11::protect(device); make_outputs }
        outputs.share = Some(Share::new(..)?); game = Some(wanted)
timeBeginPeriod as today
```

Errors keep today's rule. When the new probe on the way back from a D3D11 device fails, call `self.lose()` and return the error of the probe once more as the last error. When only the outputs or the `Share` fail, `game` stays `None`, the session on our own device goes on, and the game may try again.

`release_unused()` (caller holds `submit_lock` and no lock after it in the order): with the link's write lock, when nothing is in use and `game` is not D3D11, set `game = None` and `outputs.share = None`. `Outputs` gets `share: Option<Share>`. The identity of a D3D11 device or D3D12 queue stays valid as a number because `link.device` or the `Api` object holds a reference. New field `vulkan: Mutex<vulkan::Setup>` at level 10 of the lock order. The text of the lock order names `submit_lock` for creation and destruction in other APIs. The error text of `other_device` says "one graphics device".

**`frame_loop.rs`.** In `end`, after `Frame::read` and before anything else: when the link's game is Vulkan and no queue is set, -3000 with a texture layer and -1004 without one. Order in `show` with the `Share` of the outputs:

1. `outputs.receive(..)` between the acquired images and `with_state`;
2. `with_state` as today, then `outputs.composed()?`;
3. `outputs.release` of both eyes and `ring.shown`, as today;
4. `end_frame(..)?`, as today;
5. for a visible mirror, `outputs.show_mirror(..)`. The guard of `outputs` is still held, as it is today during `end_frame`.

The comment at step 5 says why it is last: `// The headset has its picture. Only now, because the runtime works on this context too and must not wait for the picture on the monitor. The frame counts as shown, so an error here must not reach the game. It is in the log.` The result is dropped with `let _ =`, as `end` does for `input::vibrate`. `OvrError::new` logs a repeated error once. The mirror keeps its last picture then, and the next frame tries again. When `end_frame` or anything before it fails, the mirror is not touched.

The branch without layers follows the same order: `receive` with an empty list (it lets `prepare` finish a new mirror), the clear, `composed()`, `end_frame`, `show_mirror`. It keeps the guard of `outputs` to its end for this. For D3D11 `share` is `None`, all three calls return at once, and nothing changes. `sources` passes `depth_24` on.

**Exports.** `exports/opengl.rs`: four creation and getter functions plus the older mirror call, which copies the first four fields and forces PostDistortion like the DX one. `gl_desc` runs after `find(session)` and before the device rule. `exports/vulkan.rs`: seven functions and the misspelt alias, which calls the right one. `check_type` runs after the NULL checks and before `find(session)` in all chain exports. A getter for another API gives -1005. The device LUID check for `ovr_GetDeviceExtensionsVk` asks `IDXGIFactory4::EnumAdapterByLuid`. `stubs.rs` keeps `ovr_EnumerateInstanceExtensionProperties` and `ovr_GetInstanceProcAddr`, which give -1009 in Meta's library too.

`d3d12.rs`, `opengl.rs`, `vulkan.rs` start with their public functions and an `ERROR_UNSUPPORTED` body: `d3d12::open`, `opengl::open`, `vulkan::{open, Setup, physical_device, set_queue}`. The DLL's modules are `pub mod`, so they need no `allow(dead_code)`.

### Step 4. Direct3D 12 (U4)

`open`: `queue.GetDesc().Type` is DIRECT, else -3006; device from `GetDevice`, failure -3006; `GetAdapterLuid()` equals the headset's, else -3009; `OpenSharedHandle` of the fence, else -3000. Objects: one closed `ID3D12GraphicsCommandList1`, allocators as `Vec<(u64, ID3D12CommandAllocator)>`, an own fence for CPU waits, `BTreeMap<usize, Textures>`. `shared_textures` never leaves D3D12 without handles, except for BC; a missing mirror handle gives -3000. The three log lines are not used here.

**Textures.** `CreateCommittedResource` in a default heap; format and slices from the plan, `MipLevels` = `game_mips`, flags from `bind_flags` (render target, unordered access, depth-stencil). Failure: -3000.

| Texture | Extra flag | Initial state |
|---|---|---|
| Game texture: 1 sample, no depth, no BC; the mirror | `ALLOW_SIMULTANEOUS_ACCESS` | COMMON, see 1.7 |
| Game texture: more samples, depth, BC | - | PIXEL_SHADER_RESOURCE |
| Our shared texture, opened from D3D11 | it has simultaneous access already | COMMON |
| Private one-sample depth texture, only for depth with more samples: `plan.texture_format`, 1 mip, 1 slice | `ALLOW_DEPTH_STENCIL` | RESOLVE_DEST |
| Buffer for depth, default heap | - | COMMON, the only one that D3D12 has for buffers |
| Buffer for BC, readback heap | - | COPY_DEST, and it stays there for good |

**`bring`.** An allocator whose value the shared fence has completed is reused, else a new one is made. Record, `Close`, then on the game's queue `Wait(turn.wait)`, `ExecuteCommandLists`, `Signal(turn.signal)`, `turns.taken(turn)`. A failure gives -1006. Per picture, with face `f`, level `m` and the source subresource `f * game_mips + m`. **This table is the contract; no software driver shows a mistake in it.** Barriers name all subresources.

| Content | Transitions and work, in this order |
|---|---|
| Colour, 1 sample | `CopyTextureRegion` per face and level. No barrier: both sides are simultaneous-access and are promoted from COMMON. |
| Colour, more samples | game PIXEL_SHADER_RESOURCE → RESOLVE_SOURCE; shared COMMON → RESOLVE_DEST; `ResolveSubresource(.., view_format)`; shared RESOLVE_DEST → COMMON; game RESOLVE_SOURCE → PIXEL_SHADER_RESOURCE |
| Depth, 1 sample | game PIXEL_SHADER_RESOURCE → COPY_SOURCE; plane 0 into the buffer (`GetCopyableFootprints`; the buffer is promoted to COPY_DEST); buffer COPY_DEST → COPY_SOURCE; buffer into the shared texture with the footprint format `share.view_format`; game COPY_SOURCE → PIXEL_SHADER_RESOURCE. The buffer falls back to COMMON after the execution. |
| Depth, more samples | game PIXEL_SHADER_RESOURCE → RESOLVE_SOURCE; `ResolveSubresourceRegion(private, 0, 0, 0, game, 0, None, plan.view_format, D3D12_RESOLVE_MODE_MIN)`; game RESOLVE_SOURCE → PIXEL_SHADER_RESOURCE; private RESOLVE_DEST → COPY_SOURCE; plane 0 of the private texture into the buffer; buffer COPY_DEST → COPY_SOURCE; buffer into the shared texture as above; private COPY_SOURCE → RESOLVE_DEST |
| BC | game PIXEL_SHADER_RESOURCE → COPY_SOURCE; all faces and levels into one readback buffer, which needs no barrier; game COPY_SOURCE → PIXEL_SHADER_RESOURCE; execute; wait on the CPU with `finish()`; map; `memory(..)` |

BC pictures alone take no turn on the shared fence. Buffers and helper textures are made with the chain, so nothing is created in a frame. `show`: `CopyTextureRegion` from the shared mirror into the game's, no barriers.

`finish()`: `Signal` of the own fence on the game's queue, then `SetEventOnCompletion(value, HANDLE::default())`, which blocks until the GPU is there. `destroy` and `Drop` call it first. This is Meta's wait for a real signal, not a delay. The queue cannot change under it: a D3D12 queue is the identity of the textures (0.1).

### Step 5. OpenGL (U5)

A `functions!` table in the style of `xr.rs`: `GetModuleHandleW("opengl32.dll")`; `wglGetProcAddress` and `wglGetCurrentContext` from it with `GetProcAddress`; each function first through `wglGetProcAddress` (values 0 to 3 and -1 count as missing), then through `GetProcAddress`. A missing required function gives -3000 with its name. The interop functions are one `Option`.

**Version rule: the code calls and queries nothing that came after OpenGL 4.2**, except these extensions: `GL_EXT_memory_object`, `GL_EXT_memory_object_win32`, `GL_EXT_semaphore`, `GL_EXT_semaphore_win32`, and the compressed formats of S3TC. So there is no direct state access (4.5), no `glTexStorage2DMultisample` or `glTexStorage3DMultisample` (4.3) and no `GL_TEXTURE_IMMUTABLE_LEVELS` (4.3). A driver may offer them in a newer context, but games and the CI driver have older ones.

**How the `Api` object knows the way.** `sharing: bool` says whether the fence is usable. Each of our textures on the OpenGL side is either *imported* (it has a memory object) or *ordinary* (it has none), and this alone decides the way of its chain: imported means a turn, ordinary means memory. A mirror that was not imported has no texture of ours at all.

- **Context.** No current context at creation or when pictures must be copied: -3000, "no OpenGL context is current on this thread". At destruction: the names are left to the context, with a log line. No context or window handle is kept, only names and function pointers.
- **Adapter.** One helper `luid() -> Option<LUID>`: drain `glGetError` (at most 32 times), call `glGetUnsignedBytevEXT(GL_DEVICE_LUID_EXT)` into 8 zero bytes, ask `glGetError` once. It gives `None` when the function is missing, when the call left an error, or when all bytes are 0. `Some` LUID other than the headset's gives -3009. `None` means unknown, and creation goes on; the proof and the imports then decide how pictures travel. The comment says why: a driver may have the function and no answer.
- **Proof** (1.4), in `open`: import the fence as a semaphore; `let turn = turns.next()`; `glSemaphoreParameterui64vEXT(turn.wait)`, `glWaitSemaphoreEXT` with empty lists, `glSemaphoreParameterui64vEXT(turn.signal)`, `glSignalSemaphoreEXT` with empty lists, **`glFlush`, never `glFinish`**, which could block for good on a broken driver. No GL error and `turns.proven(turn)`: `sharing = true`, and nothing is logged yet. Otherwise `turns.give_up()` (`proven` has done it already in its own case), `sharing = false`, and `log_all_in_memory(OpenGl, why)`.
- **Game textures.** Target of `gl_target`, internal format of `gl_format`. One sample: `glTexStorage2D` or `glTexStorage3D` with `game_mips` levels. More samples: `glTexImage2DMultisample` or `glTexImage3DMultisample` (OpenGL 3.2) with fixed sample locations; such textures have no levels. The probe used the storage form of the last two; the parameters are the same, and the picture suite shows the result in CI. No sampler state is set. Textures with all the levels they were made with are complete, so OpenGL's default filter works.
- **Our textures.** With `sharing` and handles: a dedicated memory object, `glImportMemoryWin32HandleEXT(memory, 0, GL_HANDLE_TYPE_D3D11_IMAGE_EXT, handle)`, `glTexStorageMem2DEXT` with `share.mips` levels, for every face. All faces without a GL error: `log_shared(OpenGl)`. An error in one of them: delete the names and memory objects of all faces, `log_texture_in_memory(OpenGl, why)`, and make ordinary textures of the same format, levels and count with `glTexStorage2D`. Without `sharing` or without handles: ordinary textures, no log line. The mirror does the same, but needs no ordinary texture. One function `ordinary(..)` makes them; `stop_sharing` below uses it too.
- **End of creation.** `create_chain` and `create_mirror` end with `glFlush`, on success and after a fallback to memory, with the comment `// Another context of the share group may use the textures next; it sees them only when these commands have left this one.` A game may make its textures on a loading thread and draw and end its frames on another one. The flush also covers our own textures and pixel buffers, which `bring` then uses in the context of EndFrame.
- **Semaphore calls. The table below is the contract, and no software driver shows a mistake in it.** The value on the fence orders the queues only. The texture list is OpenGL's one memory barrier towards another API: the signal makes the contents of the named textures available outside, the wait makes them visible inside. A texture that is not named may stay in a cache or in a compressed form of the driver.

| Turn | `glWaitSemaphoreEXT` names | `glSignalSemaphoreEXT` names |
|---|---|---|
| Proof | nothing | nothing |
| `bring` | every imported texture that this turn writes: all faces of all shared pictures | the same textures |
| `show` | the imported mirror | the imported mirror |

  Each texture has the layout `GL_LAYOUT_GENERAL_EXT` (0x958D) in `srcLayouts` and `dstLayouts`, the only layout that fits a D3D11 texture. Buffer lists are always empty. Only imported textures are named; the game's own textures, private textures and ordinary ones never are. To keep the two calls equal by construction there is one function for a turn, and nothing else in the file calls the two semaphore functions:

  ```rust
  /// Runs `work` as one turn of the game's side. `textures` are all shared textures that it touches:
  /// the driver hands over the memory of these and of no others.
  ///
  /// The outer error is one of the semaphore calls: the turn is lost, and so is sharing.
  /// The inner result is the one of `work`: the turn has happened in any case.
  fn turn(&self, turn: Turn, textures: &[u32], work: impl FnOnce() -> Result<()>) -> std::result::Result<Result<()>, String>
  ```

  It sets `turn.wait` and waits with the list, runs `work`, sets `turn.signal`, signals with the same list and ends with `glFlush`. `glGetError` is drained before the wait and asked after the wait and after the signal. An error of the wait returns before `work`. The signal and the flush also happen when `work` fails: the wait is already in the stream, and a queue that got no signal would hang our side. So on the outer `Ok` the caller calls `turns.taken(turn)` first and then returns the inner error, if any.
- **Sharing that ends in a running session.** The outer error of `turn` leads to one function, `stop_sharing(&mut self, turns, why)`: `turns.give_up()`, `sharing = false`, the imported textures of **every** existing chain are deleted with their memory objects and replaced by ordinary ones (`ordinary(..)`), the imported mirror is deleted, and `log_all_in_memory(OpenGl, why)`. After it no imported texture exists, so chains and mirrors that were made before travel like new ones. This is the only case in which a frame creates textures. Then:
  - `bring` starts again from the top in the same call. It now finds no imported texture, so it takes the way through memory and cannot come here a second time. The game sees no error and loses no frame.
  - `show` returns -1006, which step 3 drops after it is in the log. From the next frame on `mirror_in_memory` is true, so `show` gets rows.
  - Pictures that need no new copy stay right: they are in the D3D11 textures, whose memory does not depend on the names in OpenGL. The one frame of the change may show a torn picture, because the failed turn may still write while the upload runs.
- **`bring`.** Drain `glGetError` (at most 32 times), save the state, make the list of the imported textures, call `turn` with their copies as its work, `turns.taken`; then the chains that go through memory; restore. Without an imported texture there is no turn; the copies run alone and end with `glFlush`. Two framebuffer objects are made and deleted each time, because they do not belong to the share group. OpenGL orders the commands of one context by itself, so between the game's drawing and our copy no barrier is needed. When the game draws in another context than the one of EndFrame, flushing that context is the game's duty, as with Meta's runtime.
  - Colour: `glBlitFramebuffer` per face and level with `GL_FRAMEBUFFER_SRGB` on; it resolves MSAA too. Attach with `glFramebufferTexture2D` (2D, multisample, cube face) or `glFramebufferTextureLayer` (arrays, cube arrays).
  - Depth: when the target is not plain 2D, first a depth blit into a private 2D texture. Then `glGetTexImage(DEPTH_COMPONENT, FLOAT)` into a pixel buffer and `glTexSubImage2D(RED, FLOAT)` from it into the R32F texture. No shader.
  - BC: `glGetCompressedTexImage` into memory; for array targets room for all slices, the first is used.
  - Through memory: the same copies into the ordinary texture, then `glGetTexImage` with `gl_transfer` and `memory(..)`. This part runs after the turn, so our side never waits for it.
  - A GL error after the copies gives -1006.
- **State kept** by every call that changes it (create, `bring`, `show`, destroy): read and draw framebuffer, `FRAMEBUFFER_SRGB`, scissor test of viewport 0 (`glIsEnabledi`), texture bindings of the used targets on the active unit, pixel pack and unpack buffer, and **every** pixel-store value. It is restored on the error paths too, `stop_sharing` included. Meta does not restore its state on AMD; ours is always restored.
- **Pixel store.** One constant table of (name, value that our copies need). `glGetIntegerv` saves each, `glPixelStorei` sets ours and later puts the game's back. All are 0 except both alignments, which are 1:

| Value | Pack | Unpack |
|---|---|---|
| SWAP_BYTES, LSB_FIRST | 0x0D00, 0x0D01 | 0x0CF0, 0x0CF1 |
| ROW_LENGTH, SKIP_ROWS, SKIP_PIXELS, ALIGNMENT | 0x0D02, 0x0D03, 0x0D04, 0x0D05 | 0x0CF2, 0x0CF3, 0x0CF4, 0x0CF5 |
| SKIP_IMAGES, IMAGE_HEIGHT | 0x806B, 0x806C | 0x806D, 0x806E |
| COMPRESSED_BLOCK_WIDTH, _HEIGHT, _DEPTH, _SIZE | 0x912B to 0x912E | 0x9127 to 0x912A |

  The last row exists from OpenGL 4.2, so it is used only when `GL_MAJOR_VERSION` and `GL_MINOR_VERSION` say at least 4.2; else reading it would raise an error. Pitches follow from alignment 1.
- `mirror_in_memory`: true when there is a mirror and it has no imported texture. `show`: one `turn` that names the imported mirror and blits it into the game's, then `turns.taken`; or `glTexSubImage2D` from rows without a turn, which ends with `glFlush`.

### Step 6. Vulkan (U6)

**`Setup`** per session: instance, physical device, `ash::Instance`, `queue: Arc<AtomicU64>`. `physical_device(session, luid, instance)`: `GetModuleHandleW("vulkan-1.dll")` and `vkGetInstanceProcAddr`, else -3025; `ash::Instance::load(&ash::StaticFn { .. }, instance)`; `vkGetPhysicalDeviceProperties2KHR`, or the core name, else -3025; enumeration failure -3025; LUID rule of 0.1. The remembered instance is only compared.

`open(device, setup, turns)`: no physical device -3025. `ash::Device::load(instance.fp_v1_0(), device)`. **Every extension function is looked up with `vkGetDeviceProcAddr` or `vkGetInstanceProcAddr` before use**, because the stand-in of `ash` for a missing one ends the process. Queue family: the first with graphics (a queue does not tell its family; every desktop driver has one). Command pool with single resets. The semaphore of 1.6 is made and the fence imported here; `sharing: Sharing` is then `Unproven`, or `No` with `log_all_in_memory(Vulkan, why)` when a step failed.

**One way to submit.** All our work (layouts after creation, the proof, `bring`, `show`) goes through one function, and the `Api` object remembers it. The value in `Setup` is only "the queue for the next submit": the game may change it at any time, and it may already belong to its next VkDevice.

```rust
/// One submit of ours. The fence tells when the GPU has finished it.
struct Work { commands: vk::CommandBuffer, fence: vk::Fence, pending: bool }

works: Vec<Work>,
/// The queue of our last submit. The game may have set another one since.
last_queue: Option<vk::Queue>,
/// The empty turn never ended, so the queue takes no more work.
stuck: bool,
```

- `submit(..)`: reads the queue from `Setup` once. When it differs from `last_queue`, first `finish()`: barriers and the order of submits order nothing between two queues, and our helper images and buffers were last used on the old one. That CPU wait ends with a real signal and happens only when a game changes its queue. Then `vkQueueSubmit` with the `VkFence` of the work; only on success `pending = true` and `last_queue = Some(queue)`. The CPU waits of `bring` and `show` through memory wait for the fence of that one work and set `pending = false`.
- `finish()`: `vkWaitForFences` for **all** pending fences without a time limit (as Meta's runtime does), then `pending = false`. `VK_ERROR_DEVICE_LOST` ends the wait too: nothing runs any more, a log line says so, and the release goes on. A signalled fence also covers the semaphore signals of its submit and everything that was submitted to the same queue before it, so the game's drawing before our last submit is finished as well.
- `destroy(id)` and `Drop`: first `finish()`. Then, only when the queue in `Setup` still is `last_queue`, `vkQueueWaitIdle` on it, which also ends what the game has drawn there since our last submit. Then images, memory, buffers; `Drop` also frees the pool, the VkFences, the pipelines and the semaphore. When the game has set another queue, neither queue is touched: LibOVR forbids the game to use a queue on another thread during destruction only for the queue that is set (0.1), so waiting for the old one could race with the game, and the new one may belong to another device. The fences already protect everything of ours, and Meta's runtime does not wait for the game's own later work on an image either. Without any submit of ours there is nothing to wait for.
- `stuck` (see `prepare`): both waits leave out the fence of the proof, `vkQueueWaitIdle` is skipped, and the semaphore, that VkFence and the pool stay alive, because Vulkan forbids destroying objects in use.

**`prepare`**, called after each creation and at the start of each EndFrame:

1. No sync queue: return. EndFrame never gets here without one (rule of `frame_loop.rs`), so at the latest the first frame does the work.
2. `Unproven`: `let turn = turns.next()`; one submit without command buffers that waits for `turn.wait` and signals `turn.signal` with the values in `VkD3D12FenceSubmitInfoKHR` or `VkTimelineSemaphoreSubmitInfo`. An error of the submit: `turns.give_up()`. Else `turns.proven(turn)`, then `vkWaitForFences` on its VkFence with a limit of 5 s, also after a failed proof, because `give_up` frees the queue. `sharing` becomes `Yes`, or `No` with `log_all_in_memory(Vulkan, why)`. When the VkFence does not come even then, the queue of the game itself hangs in the driver: `stuck = true`, and this and every later creation and EndFrame with this `Api` object gives -1015 with that text instead of a wait without end.
3. Each chain and mirror that has no way over yet gets one:
   - `sharing` is `Yes` and it has its `SharedHandle`s: shared images. All of them imported: `log_shared(Vulkan)`. A failed import: destroy the images of all faces, `log_texture_in_memory(Vulkan, why)`, then the next line;
   - else ordinary images and mapped buffers. A failure there gives -1015.

So nothing is imported before the fence is proven, and a chain that was made before the queue was set takes the same path as the others. The decision is made once per chain. Vulkan has no counterpart to `stop_sharing` of step 5: a semaphore is only a part of `vkQueueSubmit`, whose errors are lack of memory and a lost device, and neither gets better through memory. A failed submit gives -1006, the counter has not moved, and the next frame tries again.

**Images.** `vkGetPhysicalDeviceImageFormatProperties` with OPTIMAL tiling and the flags and usage of `vk_image` (the mirror: those of a colour chain): an error or a missing sample count gives -1009. Then image with `mipLevels` = `game_mips`, memory and bind; a failure gives -1015. EXCLUSIVE sharing, device-local memory, one allocation per image. With a queue set, one submit moves the ring from UNDEFINED to the layout of 0.1 with ALL_COMMANDS / 0 → ALL_COMMANDS / MEMORY_READ, MEMORY_WRITE; without one it is left out with a log line, as in Meta's runtime.

**Shared images**: ask `vkGetPhysicalDeviceImageFormatProperties2` for the handle type D3D11_TEXTURE (importable), create with `VkExternalMemoryImageCreateInfo` and `share.mips` levels, usage COLOR_ATTACHMENT, SAMPLED, TRANSFER_SRC and DST, `vkGetMemoryWin32HandlePropertiesKHR`, a dedicated import, bind. Any failure is a failed import in the sense of `prepare`, point 3; `<why>` names the step.

**Mapped buffers.** `struct Mapped { buffer, memory, bytes: *mut u8, size }` with `unsafe impl Send` and the line `// SAFETY: the memory stays mapped until the drop, and only the holder of submit_lock touches it.` Memory type HOST_VISIBLE, HOST_COHERENT and HOST_CACHED, else without HOST_CACHED; Vulkan guarantees the second kind, so `vkInvalidateMappedMemoryRanges` is never needed.

**`bring`.** A `Work` whose VkFence is signalled is reused, else a new one is made. One submit on the current sync queue; when a shared picture is in it, with the semaphore values of the turn (wait stage ALL_COMMANDS), and `turns.taken(turn)` after it; -1006 on failure.

**Barriers. The table below is the contract, and no software driver shows a mistake in it.** In Vulkan the order of submits alone orders nothing: without a barrier our copy may start before the game's drawing of an earlier submit has reached memory. The semaphore does not help, because it only orders us after D3D11. So every row starts with a barrier on the game's image, also where the layout stays the same, and ends with one that makes the game's next work wait for our read.

- `first` is one `vkCmdPipelineBarrier` with source ALL_COMMANDS / MEMORY_WRITE. It holds the image barriers of the row and one `VkMemoryBarrier` with the same masks. That one orders this submit after our own earlier writes and reads of the same buffer on the same queue; `submit` covers a change of the queue.
- `last` is one `vkCmdPipelineBarrier` with destination ALL_COMMANDS / MEMORY_READ, MEMORY_WRITE.
- "to host" adds the stage HOST and the access HOST_READ to the destination of `last`, with a `VkMemoryBarrier`. Coherent memory needs it too. The CPU then waits for the VkFence and calls `memory(..)`.
- Image barriers name all levels and slices, and for D24S8 and D32S8 the aspects DEPTH and STENCIL. Copies name only DEPTH.
- "Release" means a barrier TRANSFER_DST → GENERAL from our queue family to `VK_QUEUE_FAMILY_EXTERNAL`. Shared images need no acquire here, because UNDEFINED drops the old content. The game's images never change their family.

| Content | `first`: destination, layouts | Work and barriers between, in this order | `last`: source, layouts |
|---|---|---|---|
| Colour, shared | TRANSFER / TRANSFER_READ, TRANSFER_WRITE. Game TRANSFER_SRC → TRANSFER_SRC; shared UNDEFINED → TRANSFER_DST | `vkCmdCopyImage` per face and level, or `vkCmdResolveImage` with more samples | TRANSFER / TRANSFER_WRITE. Shared: release. The game's image needs no barrier of its own: the destination ALL_COMMANDS makes its next writes wait. |
| Colour, through memory | the same, with the ordinary image instead of the shared one | copy or resolve into the ordinary image; TRANSFER / TRANSFER_WRITE → TRANSFER / TRANSFER_READ with ordinary TRANSFER_DST → TRANSFER_SRC; ordinary image into the mapped buffer | TRANSFER / TRANSFER_WRITE, to host |
| Depth, 1 sample, shared | TRANSFER / TRANSFER_READ, TRANSFER_WRITE. Game DEPTH_STENCIL_ATTACHMENT → TRANSFER_SRC; shared UNDEFINED → TRANSFER_DST | depth aspect into the buffer; buffer: TRANSFER / TRANSFER_WRITE → TRANSFER / TRANSFER_READ; buffer into the shared image | TRANSFER / TRANSFER_WRITE. Game TRANSFER_SRC → DEPTH_STENCIL_ATTACHMENT; shared: release |
| Depth, more samples, shared | COMPUTE_SHADER and TRANSFER / SHADER_READ, SHADER_WRITE, TRANSFER_WRITE. Game DEPTH_STENCIL_ATTACHMENT → DEPTH_STENCIL_READ_ONLY; shared UNDEFINED → TRANSFER_DST | the compute shader below into the buffer; buffer: COMPUTE_SHADER / SHADER_WRITE → TRANSFER / TRANSFER_READ; buffer into the shared image | COMPUTE_SHADER and TRANSFER / TRANSFER_WRITE. Game DEPTH_STENCIL_READ_ONLY → DEPTH_STENCIL_ATTACHMENT; shared: release |
| Depth, through memory | as in the two rows above, without the shared image | depth copy or compute shader into the buffer, which is mapped itself | TRANSFER / TRANSFER_WRITE, or COMPUTE_SHADER / SHADER_WRITE, to host. Game back as above |
| BC | TRANSFER / TRANSFER_READ, TRANSFER_WRITE. Game GENERAL → TRANSFER_SRC | all faces and levels into the mapped buffer | TRANSFER / TRANSFER_WRITE, to host. Game TRANSFER_SRC → GENERAL |

**`show`**, on the sync queue:

| Mirror | `first`: destination, layouts | Work | `last`: source, layouts |
|---|---|---|---|
| shared | TRANSFER / TRANSFER_READ, TRANSFER_WRITE. Game's mirror UNDEFINED → TRANSFER_DST (the source stage also waits for the game's earlier reads); shared mirror GENERAL → GENERAL, from EXTERNAL to our family | `vkCmdCopyImage` | TRANSFER / TRANSFER_WRITE. Game's mirror TRANSFER_DST → TRANSFER_SRC; shared mirror GENERAL → GENERAL, from our family to EXTERNAL |
| from memory | the same for the game's mirror | `vkCmdCopyBufferToImage` from the mapped buffer | the same for the game's mirror |

Before the CPU writes rows into the mapped buffer of the mirror, it waits for the VkFence of the previous `show`, or it would change a copy that still runs. Host writes before `vkQueueSubmit` are visible to the submitted commands by Vulkan's own rule, so this copy needs no HOST barrier. A comment says so. `mirror_in_memory`: true when there is a mirror and it has no shared image.

**MSAA depth.** Vulkan has no copy for it, and the render pass that resolves depth is an extension that games do not enable. The shader takes sample 0, as the D3D11 path does. One pipeline per chain with the row length as specialization constant 0; one descriptor set per image: binding 0 SAMPLED_IMAGE (depth aspect, slice 0, layout DEPTH_STENCIL_READ_ONLY), binding 1 STORAGE_BUFFER. Rows and columns are rounded up to 8, `vkCmdDispatch(columns / 8, rows / 8, 1)`, and `bufferRowLength` is the rounded width. GLSL for the comment:

```glsl
layout(local_size_x = 8, local_size_y = 8) in;
layout(constant_id = 0) const uint width = 0;
layout(binding = 0) uniform texture2DMS depth;
layout(binding = 1) buffer Rows { float rows[]; };
void main() {
    uvec2 at = gl_GlobalInvocationID.xy;
    rows[at.y * width + at.x] = texelFetch(depth, ivec2(at), 0).x;
}
```

```rust
const DEPTH_SHADER: [u32; 198] = [
    0x07230203, 0x00010000, 0x00000000, 0x00000020, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0006000f, 0x00000005, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00060010, 0x00000001, 0x00000011, 0x00000008, 0x00000008, 0x00000001, 0x00040047, 0x00000002,
    0x0000000b, 0x0000001c, 0x00040047, 0x00000003, 0x00000006, 0x00000004, 0x00050048, 0x00000004,
    0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x00000004, 0x00000003, 0x00040047, 0x00000005,
    0x00000022, 0x00000000, 0x00040047, 0x00000005, 0x00000021, 0x00000000, 0x00040047, 0x00000006,
    0x00000022, 0x00000000, 0x00040047, 0x00000006, 0x00000021, 0x00000001, 0x00040047, 0x00000007,
    0x00000001, 0x00000000, 0x00020013, 0x00000008, 0x00030021, 0x00000009, 0x00000008, 0x00040015,
    0x0000000a, 0x00000020, 0x00000000, 0x00030016, 0x0000000b, 0x00000020, 0x00040017, 0x0000000c,
    0x0000000a, 0x00000002, 0x00040017, 0x0000000d, 0x0000000a, 0x00000003, 0x00040017, 0x0000000e,
    0x0000000b, 0x00000004, 0x00040020, 0x0000000f, 0x00000001, 0x0000000d, 0x0004003b, 0x0000000f,
    0x00000002, 0x00000001, 0x00090019, 0x00000010, 0x0000000b, 0x00000001, 0x00000002, 0x00000000,
    0x00000001, 0x00000001, 0x00000000, 0x00040020, 0x00000011, 0x00000000, 0x00000010, 0x0004003b,
    0x00000011, 0x00000005, 0x00000000, 0x0003001d, 0x00000003, 0x0000000b, 0x0003001e, 0x00000004,
    0x00000003, 0x00040020, 0x00000012, 0x00000002, 0x00000004, 0x0004003b, 0x00000012, 0x00000006,
    0x00000002, 0x00040020, 0x00000013, 0x00000002, 0x0000000b, 0x0004002b, 0x0000000a, 0x00000014,
    0x00000000, 0x00040032, 0x0000000a, 0x00000007, 0x00000000, 0x00050036, 0x00000008, 0x00000001,
    0x00000000, 0x00000009, 0x000200f8, 0x00000015, 0x0004003d, 0x0000000d, 0x00000016, 0x00000002,
    0x0007004f, 0x0000000c, 0x00000017, 0x00000016, 0x00000016, 0x00000000, 0x00000001, 0x0004003d,
    0x00000010, 0x00000018, 0x00000005, 0x0007005f, 0x0000000e, 0x00000019, 0x00000018, 0x00000017,
    0x00000040, 0x00000014, 0x00050051, 0x0000000b, 0x0000001a, 0x00000019, 0x00000000, 0x00050051,
    0x0000000a, 0x0000001b, 0x00000016, 0x00000000, 0x00050051, 0x0000000a, 0x0000001c, 0x00000016,
    0x00000001, 0x00050084, 0x0000000a, 0x0000001d, 0x0000001c, 0x00000007, 0x00050080, 0x0000000a,
    0x0000001e, 0x0000001d, 0x0000001b, 0x00060041, 0x00000013, 0x0000001f, 0x00000006, 0x00000014,
    0x0000001e, 0x0003003e, 0x0000001f, 0x0000001a, 0x000100fd, 0x00010038,
];
```

A mistyped word would show only at run time, so the compiler checks it: a `const fn checksum(words: &[u32]) -> u32` with `sum = sum.rotate_left(5) ^ word` from 0, and `const _: () = assert!(checksum(&DEPTH_SHADER) == 0x475e_1c12);`.

### Step 7. The game in Direct3D 12 (U7)

Device on the adapter of `ovr_Create`, one DIRECT queue. The recording state sits in one `Mutex`, because `Gpu` works through `&self` from several threads: three slots, each with an allocator, a fence value and a list of objects to keep (the game's texture references included); one open command list. `submit` closes, executes and signals, and does nothing when nothing is recorded; the next recording takes the next slot and waits on the CPU until its old value is reached. Each operation does the sample's barriers: PIXEL_SHADER_RESOURCE → RENDER_TARGET, DEPTH_WRITE or COPY_DEST, and back. The mirror goes RENDER_TARGET → COPY_SOURCE and back. `draw`: root signature with only the input layout flag, the shaders of `d3d11.rs`, one pipeline per depth choice. Dropping the `Gpu` waits for all slots.

Own checks (`CHECKS`):
1. An `ID3D12Device` as device: -1005; a COMPUTE queue: -3006; for a chain and both mirror calls. Afterwards a normal chain works.
2. When Windows lists an adapter with another LUID, a queue on it: -3009 (the runner has one). Else the sample says that there is none.
3. `ID3D12Resource`, `ID3D12Object` and `IUnknown` of a buffer succeed; `ID3D11Texture2D` gives -1005 for a chain and -3000 for the mirror.
4. Resource flags, formats and levels: render target; `DXGI_FORMAT_R8G8B8A8_TYPELESS` for an RGBA8 chain and a mirror with DX_Typeless; unordered access on a typeless RGBA8 chain; depth-stencil with a typeless format; `mips: 0` with AutoGenerateMips on 512 x 512 has 10 levels.
5. 30 times: make, fill, submit and destroy a chain at once. The device is not removed.
6. After the last texture is gone, the queue has as many references as before the first one.

### Step 8. The game in OpenGL (U8)

The version rule of step 5 holds here too: nothing newer than OpenGL 4.2 is called or queried.

**Windows and contexts.** Two hidden windows and two core contexts per process, kept over all sessions in a `OnceLock`. The first `Graphics::open` makes everything on its thread, in this order:

1. both windows, with their own device contexts (`CS_OWNDC`) and the same pixel format;
2. an old-style context on the first window, made current only to look up `wglCreateContextAttribsARB`;
3. the first core context, versions 4.6 down to 4.2, as games do; then the second one with the same version and the first as its share context. The first one is not current on any thread at that moment: some Windows drivers refuse to share with a context that is current elsewhere;
4. the first context becomes current, the old-style one is deleted.

Every later `open` only makes the first context current on its thread. `enter_thread` makes the second context current on the second window, `leave_thread` releases it with `wglMakeCurrent(NULL, NULL)`. So no context is ever made while another thread works, and one thread at a time holds the second one.

All functions come through `GetModuleHandleW`/`LoadLibraryW("opengl32.dll")`, so a D3D11 run never loads OpenGL. `HWND`, `HDC` and `HGLRC` are not `Send` (0.2), so the struct that owns them gets `unsafe impl Send` and `Sync` with the line `// SAFETY: the handles are numbers; each thread makes only its own context current, and the windows live until the process ends.`

`fill` and `fill_depth`: framebuffer, scissor, `glClearBufferfv`, sRGB on. `upload`: `glTexSubImage2D/3D` or the compressed form. `draw`: GLSL 1.50 pass-through, `turned(.., true)`. `submit` stays empty. `refuses` is `gl_desc(desc).err()` from `oxivr-core`: formats 7, 8, 9, DX_Typeless and unordered access for 2D give -1005.

**`shape`** binds the texture to `gl_target(desc)`, asks `glGetTexLevelParameteriv` and puts the binding back:
- `mips`: one helper `levels(target, width, height)` counts them, with the comment `// GL_TEXTURE_IMMUTABLE_LEVELS needs OpenGL 4.3; a level that does not exist has width 0.` It asks for `GL_TEXTURE_WIDTH` (0x1000) of level 0, 1, 2 and so on, stops at the first 0, and asks at most one level more than `mip_count(width, height, 0)`. For 512 x 512 level 9 has width 1 and level 10 has 0, so the answer is 10. A cube asks its first face (0x8515). A multisample target has 1 level.
- `slices`: `GL_TEXTURE_DEPTH` (0x8071) of level 0 for array targets, 6 for a cube, else 1.
- `samples`: `GL_TEXTURE_SAMPLES` (0x9106) of level 0 for multisample targets, else 1.

Own checks:
1. The three refusals above, and that a cube does not have them.
2. Description of a depth chain made with BindFlags 0 and AllowGenerateMips: DepthStencil and no other flag.
3. Without a current context creation gives -3000 with a text; with it again it works.
4. The saved state of step 5 is the same before and after create, commit, EndFrame with every layer texture, and destroy. Before the frame the game sets every pack and unpack value of step 5 to an odd one (swap bytes, image height, skip images and the compressed block values too) and binds a pixel buffer of its own to both points. The depth and the BC picture of that frame are right all the same.
5. Each description gives a texture of the right target: `glBindTexture` with it raises no error. `levels` gives 10 for 512 x 512 with `mips: 0`, with and without AutoGenerateMips.
6. A colour chain with BindFlags 0 can be rendered to and is shown.
7. A thread between `enter_thread` and `leave_thread` makes, fills, commits, shows and destroys a chain. Then a second thread enters, only makes a chain and a mirror, without a `glFlush` of its own, and waits with its context current; the main thread fills and shows the chain and finds the right picture in the mirror. Then the thread leaves and ends.
8. After destroy the names are gone (`glIsTexture`).
9. `ovr_Destroy` with live chains and no current context: no crash, and the next session works.

### Step 9. The game in Vulkan (U9)

`vulkan-1.dll` through `LoadLibraryW`, API version 1.1. Extensions come from the two LibOVR calls and are filtered by what the driver offers, with a sample for each one left out. The physical device is the one with the LUID of `ovr_Create`; when Vulkan has none, the first one with a valid LUID is used and **its** LUID goes into `ovr_GetSessionPhysicalDeviceVk`. That is legal for LibOVR and needed on the runner, where Mesa's Vulkan lives on the other software adapter. The product keeps Meta's strict rule. The device gets up to two queues of the first graphics family (`min(2, queueCount)`); the first is used until a check calls `use_queue(1)`, which submits what is recorded and then changes the queue for the next submits. `attach`: physical device call and `ovr_SetSynchronizationQueueVk` with the queue in use. The only feature that is enabled is `textureCompressionBC` when the device has it, because Vulkan demands it for BC images. No timeline feature is enabled, as in a real LibOVR game. `vulkan-no-extensions` enables no extension at all.

**`refuses` asks the driver**, with no list of formats: `vkGetPhysicalDeviceImageFormatProperties` for a 2D image with OPTIMAL tiling, the format of `vk_format(desc.format)` and the flags and usage of `vk_image(desc)`, both from `oxivr-core`. An error, or a sample count that is missing in `sampleCounts`, gives `Some(ERROR_UNSUPPORTED)` (-1009). This is the rule of step 6, so on every card the suites expect exactly what the driver can do. BGRX is refused everywhere, D24S8 on AMD cards.

Recording as in step 7 with three slots in one `Mutex`. The images belong to OxiVR; a slot keeps and frees only the game's **own** views and framebuffers, after its VkFence. These may outlive an image that OxiVR has destroyed: nothing uses them any more, they are only destroyed. Because of the submits of step 2 no open command buffer ever names a destroyed image.

Layouts of 0.1: each operation goes from and back to the contract layout, and between two operations of the game's own on one image there is an ALL_COMMANDS barrier; the mirror goes UNDEFINED → TRANSFER_SRC once after its creation. The game records nothing extra for OxiVR's copy, as a real game does not. `fill`: render pass with clear and `vkCmdClearAttachments`. `draw`: `turned(.., false)` and the shaders below. `second()`: another VkDevice on the same instance. `shape` gives `None`.

```rust
// Copies place and colour through: locations 0 and 1, then location 0.
const VERTEX: [u32; 94] = [
    0x07230203, 0x00010000, 0x00000000, 0x0000000f, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0009000f, 0x00000000, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00000003, 0x00000004, 0x00000005, 0x00040047, 0x00000002, 0x0000001e, 0x00000000, 0x00040047,
    0x00000003, 0x0000001e, 0x00000001, 0x00040047, 0x00000004, 0x0000000b, 0x00000000, 0x00040047,
    0x00000005, 0x0000001e, 0x00000000, 0x00020013, 0x00000006, 0x00030021, 0x00000007, 0x00000006,
    0x00030016, 0x00000008, 0x00000020, 0x00040017, 0x00000009, 0x00000008, 0x00000004, 0x00040020,
    0x0000000a, 0x00000001, 0x00000009, 0x00040020, 0x0000000b, 0x00000003, 0x00000009, 0x0004003b,
    0x0000000a, 0x00000002, 0x00000001, 0x0004003b, 0x0000000a, 0x00000003, 0x00000001, 0x0004003b,
    0x0000000b, 0x00000004, 0x00000003, 0x0004003b, 0x0000000b, 0x00000005, 0x00000003, 0x00050036,
    0x00000006, 0x00000001, 0x00000000, 0x00000007, 0x000200f8, 0x0000000c, 0x0004003d, 0x00000009,
    0x0000000d, 0x00000002, 0x0003003e, 0x00000004, 0x0000000d, 0x0004003d, 0x00000009, 0x0000000e,
    0x00000003, 0x0003003e, 0x00000005, 0x0000000e, 0x000100fd, 0x00010038,
];
const PIXEL: [u32; 72] = [
    0x07230203, 0x00010000, 0x00000000, 0x0000000c, 0x00000000, 0x00020011, 0x00000001, 0x0003000e,
    0x00000000, 0x00000001, 0x0007000f, 0x00000004, 0x00000001, 0x6e69616d, 0x00000000, 0x00000002,
    0x00000003, 0x00030010, 0x00000001, 0x00000007, 0x00040047, 0x00000002, 0x0000001e, 0x00000000,
    0x00040047, 0x00000003, 0x0000001e, 0x00000000, 0x00020013, 0x00000004, 0x00030021, 0x00000005,
    0x00000004, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000004,
    0x00040020, 0x00000008, 0x00000001, 0x00000007, 0x00040020, 0x00000009, 0x00000003, 0x00000007,
    0x0004003b, 0x00000008, 0x00000002, 0x00000001, 0x0004003b, 0x00000009, 0x00000003, 0x00000003,
    0x00050036, 0x00000004, 0x00000001, 0x00000000, 0x00000005, 0x000200f8, 0x0000000a, 0x0004003d,
    0x00000007, 0x0000000b, 0x00000002, 0x0003003e, 0x00000003, 0x0000000b, 0x000100fd, 0x00010038,
];
```

The same compile-time check as in step 6: `VERTEX` gives `0x74c6_c5d0`, `PIXEL` gives `0x2e7a_a8d1`.

Own checks:
1. Both lists: exact text, sizes 185 and 237, every row of the size table, no session needed, a LUID that is no adapter gives -1005 for the device list only.
2. NULL cases of all seven functions in the order of 0.1; both spellings of the queue function.
3. A chain before `ovr_GetSessionPhysicalDeviceVk`: -3025. An unknown LUID: -1010. A second instance: -3008. The same instance again: success.
4. Without a queue: creation succeeds, EndFrame with a layer -3000 and without one -1004. After the queue is set the same frame ends **and shows the right picture**. This is the path where the fence is proven only at EndFrame. The game moves the images of this chain out of UNDEFINED itself.
5. For both BGRX formats, a chain and a mirror give the code of `refuses`, or success when the driver has the format after all. A normal chain works afterwards.
6. After the last texture is gone the game destroys its VkDevice, then calls `ovr_Destroy`: no crash, and the next session works.
7. Both queue functions between two frames with the same queue: the picture stays right. Then a real change, with a visible mirror: end a frame on the first queue, `use_queue(1)` and set it, end the next frame with the same chain: the picture is right. Set the first queue again and destroy the chain and the mirror at once, while the copies of the last frame may still run; a new chain shows the right picture. When the driver has only one graphics queue, a sample says so and this half is left out (Mesa's driver has four).
8. The queue of the next device comes early: with a chain and a mirror of the first VkDevice alive and just shown, `second.attach(..)` sets the queue of the second VkDevice; then the chain and the mirror are destroyed, the first device is idle and destroyed, and a chain on the second device shows the right picture. No crash, no lost device.

### Step 10. End-to-end tests and CI (U10)

**`tests/e2e/main.rs`.** `arguments` gets the name of the graphics option, `Program::start` a list of environment variables; the existing tests pass `d3d11` and none. New module `graphics`:

| Test | Option | Suite | Environment |
|---|---|---|---|
| `d3d12_core`, `d3d12_picture`, `d3d12_room` | `d3d12` | core, picture, room | - |
| `opengl_core`, `opengl_picture`, `opengl_room` | `opengl` | the same | `GALLIUM_DRIVER=d3d12`, `MESA_EXTENSION_OVERRIDE=+GL_NV_timeline_semaphore` |
| `opengl_picture_through_memory` | `opengl` | picture | `GALLIUM_DRIVER=llvmpipe`, a driver that cannot share and does not know its LUID |
| `vulkan_core`, `vulkan_picture`, `vulkan_room` | `vulkan` | the same | - |
| `vulkan_picture_without_extensions` | `vulkan-no-extensions` | picture | - |

All with SDK minor 64, the validation layer, the trace check, and `assert_one_layer` for picture and room; `room` compares pixels from outside. `core` compares the adapter LUID as today.

**No silent way through memory.** Right pixels do not show how they travelled. So each OpenGL and Vulkan test reads the log that its run wrote (files `oxivr-testgame-*.log` changed since its start) and gives it to one helper in the module `judge`:

```rust
/// Checks which way the pictures took, by the lines of `shared.rs` in the DLL.
pub fn travelled(log: &str, api: &str, shared: bool) -> Result<(), String>
```

| Run | Must be in the log | Must not be in the log |
|---|---|---|
| the six normal ones (`shared` true) | `<API> shares textures with Direct3D 11` | any line with `goes through memory`, for one texture or for all |
| the two memory runs (`shared` false) | `<API> cannot share textures (` and `every picture goes through memory` in one line | `<API> shares textures with Direct3D 11` |

The error text quotes the offending line, so a failed run names the call and the format. A wrong handle type, usage or dedicated flag in the import code therefore turns the normal runs red although every picture is right. BC chains write no line, so they do not disturb the check. The unit test of the helper covers: the good log of each kind, one texture through memory beside others that are shared, all through memory, neither line, and an empty log.

**No silent gaps in CI.** The rule of `refuses` could hide a format that CI is meant to test. So the two Vulkan picture tests also collect the test names of the report that end in `is refused` and demand exactly the two BGRX rows of the format loop. The driver of the runner has all the others (0.2). The helper that collects the names sits in the module `judge` with a unit test. The other APIs need no such check: their refusals are fixed rules, not answers of a driver.

**`trace.rs`.** `game_session` takes the **last** session instead of the second: a game that does not use D3D11 stays in the first one. Its unit test follows.

**Test game.** The three temporary allows of step 2 go away (`graphics.rs`, `turned` in `geometry.rs`, `api!` in `libovr.rs`). Whatever clippy then reports as unused is deleted, not allowed again.

**`ci/setup-windows.ps1`.** New parameter `-Mesa opengl|vulkan`, refused together with `-DownloadOnly`. The download function takes a full URL; `.7z` files are unpacked with the runner's `7z`.

| File | SHA-256 |
|---|---|
| https://github.com/pal1000/mesa-dist-win/releases/download/26.3.3/mesa3d-26.3.3-release-msvc.7z | 13e1eac06eae95235d9fc539479e76249aae620073db2a9f3724c25a4d92f48c |
| https://sdk.lunarg.com/sdk/download/1.4.370.0/windows/VulkanRT-X64-1.4.370.0-Components.zip | c6da9e9a9cd77302e93fa4d1c5e1bbe7587abad80108d5dbebebe0d9ee9dd82f |

Both kinds copy `x64/*` of Mesa beside the test game (a smaller set was never tested). `vulkan` also copies `vulkan-1.dll` from `VulkanRT-X64-1.4.370.0-Components/x64` and writes a DWORD 0 under `HKLM\SOFTWARE\Khronos\Vulkan\Drivers` named with the full path of `dzn_icd.x86_64.json`, and no other driver.

**Found by the first CI runs.**
- Mesa 26.3.3 writes the subgroup size of a compute shader into the `PSV0` part of the program for every shader model, but into the module only from model 6.6. Microsoft's validator compares the two, so `vkCreateComputePipelines` fails for each compute shader with an older model, also for ours. The shader is right: with `DZN_DEBUG=experimental` (no validator) and the developer mode of Windows its pixels are right too. So the Vulkan tests set this variable and `-Mesa vulkan` turns the developer mode on. Nothing in the DLL depends on it.
- The debug layer of Direct3D 12 (`DZN_DEBUG=d3d12`) found a mirror that was destroyed while the queue still used it. The DLL waited for the queue only when it had submitted something itself, and with a mirror alone and no frame it had not. It now remembers the queue that is set when the first texture is made. The layer stays on in the Vulkan tests and ends the game in such a case.
- `ci/check-d3d12.ps1` runs `d3d12_picture` once more with the same layer and allows no error. So the resource states of step 4 are proven in CI, not only read. The barriers for Vulkan and the lists for OpenGL are not: the drivers of Mesa translate them.

**`ci.yml`, job `windows`.** After the step that calls `setup-windows.ps1` with `-XRMimic` and before the OpenXR tests, two steps. Cargo says where it put the test program; nobody guesses its private folders, and two builds of the same test cannot both match:

```yaml
      # Cargo alone knows where the test program is, so it is asked and the copy gets a fixed name.
      - name: Collect the programs for the other graphics APIs
        run: |
          $lines = cargo test -p oxivr-testgame --test e2e --no-run --message-format=json
          if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
          $programs = @($lines | ConvertFrom-Json | Where-Object {
              $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'e2e' -and $_.executable
            } | ForEach-Object { $_.executable })
          if ($programs.Count -ne 1) { throw "expected one program of the test e2e, got: $programs" }
          Copy-Item $programs[0] target/debug/e2e.exe
          foreach ($file in 'target/debug/oxivr.dll', 'target/debug/oxivr-launch.exe',
              'target/debug/oxivr-testgame.exe', 'target/debug/e2e.exe', 'xrmimic-dist/xrmimic_runtime.dll') {
            if (-not (Test-Path $file)) { throw "$file is missing" }
          }
      - name: Programs for the other graphics APIs
        uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: e2e-programs
          if-no-files-found: error
          path: |
            target/debug/oxivr.dll
            target/debug/oxivr-launch.exe
            target/debug/oxivr-testgame.exe
            target/debug/e2e.exe
            xrmimic-dist
```

The upload keeps the folders below the workspace, because `target` and `xrmimic-dist` have only the workspace in common.

**New job:**

```yaml
  graphics:
    needs: windows
    strategy:
      fail-fast: false
      matrix:
        include:
          - { api: d3d12, setup: '' }
          - { api: opengl, setup: '-Mesa opengl' }
          - { api: vulkan, setup: '-Mesa vulkan' }
    name: graphics ${{ matrix.api }}
    runs-on: windows-2022
    timeout-minutes: 30
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
      # Into the workspace: the test program knows the path of the test game from its build.
      - uses: actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333 # v8.0.2
        with:
          name: e2e-programs
          path: .
      - run: ./ci/setup-windows.ps1 -Target target/debug -XRMimic xrmimic-dist ${{ matrix.setup }}
      - name: OpenXR tests
        run: ./target/debug/e2e.exe --ignored --test-threads=1 graphics::${{ matrix.api }}_
      # then the two steps "Collect the logs of OxiVR" and "Reports, traces, logs and pictures" as in
      # `windows`, artifact e2e-${{ matrix.api }}
```

A run that finds no test ends with success, so the step also fails when the output of `e2e.exe --list --ignored graphics::<api>_` names no test. The workspace path of hosted Windows runners is the same in every job. The package `oxivr` for people is made before any of this and never sees Mesa. The three parts run beside each other; each has its own machine, so no D3D11 test meets Mesa's `opengl32.dll`. The whole `xr::` suite took 95 s in M2, so the new parts are expected to stay well below 30 minutes.

### Step 11. Documents (U11)

- **`docs/plan-etap-4.md`**: this plan.
- **`docs/zachowanie-libovr.md`** (English): new section 12 with 0.1 in our own words and its marks. Corrections in place: section 9, texture type 3 and 4 give -1025 before the session check, only other types -1005; section 10, what identifies the device in each API, and that depth is also copied for D24S8 and D32S8 on every card.
- **`docs/roznice-oxivr.md`** (Polish): state "etap 4". The first table: **9** functions give -1009. Wrong until now: two of the 16 "OpenGL and Vulkan" functions, `ovr_EnumerateInstanceExtensionProperties` and `ovr_GetInstanceProcAddr`, give -1009 in the original too, so they are no difference. The row marked M4 goes away, and so does M4 in the list of milestones. New rows, all "stała" unless noted:
  - Pictures of D3D12, OpenGL and Vulkan games are copied once per frame on the card into textures of our own; the original lets the game draw into its textures directly.
  - OpenGL and Vulkan textures that the driver cannot share, one of them or all: the picture goes through memory, slower. The original refuses such a game.
  - The first use of OpenGL or Vulkan checks once whether the shared fence works; with a broken driver this takes up to 5 s.
  - An error while the picture is copied into the mirror texture of a D3D12, OpenGL or Vulkan game does not fail the frame: the headset has its picture, the mirror keeps the last one, and the error is in the log ("oryginał nieznany").
  - Vulkan game on another card than the headset: works through memory or not at all, depending on the driver; the original gives -1009 or -1015.
  - OpenGL without a current context: -3000, or skipped cleanup; the original closes the game.
  - The state of OpenGL is always restored; the original leaves it changed on AMD.
  - On AMD the original reports 1 sample and D32 for some OpenGL and Vulkan chains and drops the stencil or alpha; OxiVR gives exactly the format and samples that the game asked for, or -1009 when the Vulkan driver does not have them.
  - Vulkan cube textures allow cube views; the original forgets the flag.
  - The buffer function of another API gives -1005; the original closes the game or gives a texture that the game cannot use.
  - `ovr_SetSynchronizationQueueVk` before `ovr_GetSessionPhysicalDeviceVk` is accepted; the original closes the game.
  - MSAA depth: one sample is shown ("oryginał nieznany").
- **`README.md`** (Polish): state "etap 4 z 8", what works, what was not seen on a real card. A section "Próba bibliotek graficznych na prawdziwej karcie", about 15 minutes, for `d3d12`, `opengl` and `vulkan`, each with two one-line commands: `.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics d3d12 --report d3d12.json` with the headset lying still, and `.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics d3d12`.
  - What to look at: the room looks as with D3D11, nothing flickers, tears, lags or shows coloured blocks, `mirror.bmp` is upright.
  - What to note: the GPU time of the SteamVR frame graph for `--graphics d3d11` and each other API.
  - Which line to look for in the newest log of the logs folder, for `opengl` and `vulkan`. Good: `OpenGL shares textures with Direct3D 11` (or `Vulkan shares ...`) and no line with `goes through memory`. Slower, and worth a report: `... cannot share a texture (...)`, one kind of texture takes the long way, or `... cannot share textures (...)`, all of them do. The text in the brackets is the reason. For D3D12 there is no such line; it always shares.
  - A line that says that rows ending in `is refused` are normal: they name formats that the card does not have in this API, for example D24S8 with Vulkan on AMD cards.
  - What to send back: the three reports, the numbers, the logs folder.
  - The CI description names the job `graphics`. The document list gets the new plan.
- **`ci/XRMIMIC.md`**: "Milestones 2, 3 and 4 add no requirement", and that games in every API reach XRMimic as D3D11 sessions.

Polish and English prose stays plain and short, in the style of these files.

### Assumptions

- A1. A D3D11 session that was begun for the probe may later show pictures. XRMimic and the OpenXR spec allow it; the human run proves it on SteamVR.
- A2. The graphics family of a Vulkan sync queue is the first one with graphics.
- A3. NVIDIA and AMD import D3D11 textures and D3D fences in OpenGL and Vulkan. If not, the picture goes through memory and the log says so.
- A4. `D3D12_RESOLVE_MODE_MIN` works for depth on every current card. Measured for D32 on the software adapter; the new picture cases show D24S8 and D32S8 there. A failure shows as an error of EndFrame with a text.
- A5. `VK_KHR_dedicated_allocation` is enabled whenever the two external-memory functions exist, because both are in the list that a game enables.
- A6. One thread may destroy the last texture while another one makes the next on the same device. The creation then prepares the device again and succeeds.
- A7. The mirror's copy waits on the GPU for our composer. No game thread waits, except when the mirror of an OpenGL or Vulkan game goes through memory; that wait comes after `xrEndFrame`.
- A8. A working driver answers the empty turn of 1.4 within 5 s. The probes saw their fences well inside that limit.
- A9. A Vulkan game draws its eye pictures on the sync queue, or has ordered its other queues before it, as LibOVR demands. Our barrier covers everything that was submitted earlier to the sync queue.
- A10. When a Vulkan game makes a texture or ends a frame, the queue that it has set belongs to the VkDevice of its textures and is alive. LibOVR demands it, and Meta's runtime submits to it too. Destruction does not need this assumption.
- A11. Every current desktop card has D32 without samples and RGBA8 with 4 samples in Vulkan, so the cases outside the guarded loops of step 2 need no question to the driver.
- A12. Naming textures in an OpenGL wait is accepted by every driver that accepts it in a signal. The extension demands both; the probe ran only the signal with names, Mesa's source handles both in the same way [H], and the OpenGL runs in CI show the wait. A driver that raises an error there goes through memory from that frame on (`stop_sharing`, step 5).
- A13. Every texture that the suites make, except BC, can be imported by both Mesa drivers. The probe measured every format of `share_plan` (0.2). If the first CI run shows a fallback line for one, its cause is found first; only a proven limit of the driver may be allowed in `travelled`, by its exact text and with the reason in a comment.

### Known traps from the review of Revived, and where each is covered

Extension size without the zero byte, NULL checks that do not return, a second Vulkan instance (step 9, 1-3); OpenGL below 4.5 (steps 5, 8); MSAA and HDR in OpenGL, R11G11B10 (picture suite); empty mirrors in OpenGL and Vulkan (mirror group); static Vulkan images that cannot be filled, views in another format, wrong layouts (step 6, picture suite); D3D12 states and leaked resources (steps 4, 7); a static image used after its release (step 7, 5; step 9, 7 and 8); a missing window extension in the instance list (step 9, 1); a device that is ignored after the first texture ("another API", `second_device`).

## 4. Verification

On the Linux host, for every unit and at the end (the independent ones at the same time, with separate target directories):

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
cargo build --workspace --target x86_64-pc-windows-gnu && bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

The exports script must say that all 129 are there. `x86_64-w64-mingw32-objdump -p` on `oxivr.dll` must show no import of `opengl32.dll`, `vulkan-1.dll` or `d3d12.dll`; on `oxivr-testgame.exe` none of the first two. The three SPIR-V checksums are checked by the second line at compile time.

`grep -rn "unsafe impl" crates` must find exactly three types: `SharedHandle` in `shared.rs`, `Mapped` in the DLL's `vulkan.rs`, and the window struct of the test game's `opengl.rs`. When the test game's Vulkan file keeps mapped memory, it maps it only for the copy and unmaps it, so it needs none.

`grep -n "queue_submit\|queue_wait_idle" crates/oxivr/src/vulkan.rs` must find one call of each: every submit passes the function that keeps its fence and its queue.

`grep -n "glWaitSemaphoreEXT\|glSignalSemaphoreEXT" crates/oxivr/src/opengl.rs` must find, beside the function table and comments, one call of each, in the function `turn`. The proof uses the same function with an empty list and empty work.

`grep -rn "through memory" crates/oxivr/src` must find the two texts only in `shared.rs`, beside comments. `grep -n "log_shared\|log_texture_in_memory\|log_all_in_memory" crates/oxivr/src/opengl.rs crates/oxivr/src/vulkan.rs` must show `log_shared` only behind a finished import and never beside the proof.

`grep -n "DXGI_FORMAT_R8G8B8A8_TYPELESS" crates/oxivr-testgame/src/checks.rs crates/oxivr-testgame/src/picture.rs` must find each comparison only inside a match on `Texture::D3D11`.

For the version rule of OpenGL, `grep -nE "glTexStorage[23]DMultisample|glTextureStorage|glNamed|glCreateTextures|glCreateFramebuffers|glCopyImageSubData|glTextureView|0x82DF" crates/oxivr/src/opengl.rs crates/oxivr-testgame/src/opengl.rs` must find nothing (0x82DF is `GL_TEXTURE_IMMUTABLE_LEVELS`). The reviewer checks every other name of the two function tables against the list of OpenGL 4.2 and the extensions of step 5.

For U10 also: `cargo test -p oxivr-testgame --test e2e --no-run --message-format=json --target x86_64-pc-windows-gnu` must give exactly one message with the target `e2e` and an `executable`, the same filter as in `ci.yml`. `grep -rn "until every API" crates/oxivr-testgame/src` must find nothing.

In GitHub Actions, after the orchestrator pushes:

- `linux`: all old unit tests and the new ones of `graphics.rs`, `geometry.rs` and the two helpers in `judge`.
- `windows`: unit tests on WARP with the two new composer cases, the fence test and the test of `shared_textures`, 5 `swap::` tests, 20 `xr::` tests, all as before. This proves that D3D11 kept its path; its trace still shows two sessions.
- `graphics d3d12`, `graphics opengl`, `graphics vulkan`: 3, 4 and 4 tests, 11 together; the numbers in the logs must be these. Each has a clean trace and no error of the validation layer. The six normal OpenGL and Vulkan runs prove by their logs that textures were imported and that none went through memory. The Vulkan picture reports name only the two BGRX formats as refused. `opengl_picture_through_memory` proves the case of an unknown LUID.

By hand, in the implementation review: every transition of the D3D12 table in step 4, every row of the semaphore table in step 5 and every barrier of the two Vulkan tables in step 6 against the code, named one by one:
- the texture lists of the OpenGL semaphore calls: wait and signal of `bring` name every imported texture that the turn writes, all six faces of a cube included; wait and signal of `show` name the imported mirror; each with `GL_LAYOUT_GENERAL_EXT`; only the proof has empty lists, and no ordinary texture is ever named;
- the barrier on the game's colour image in Vulkan although its layout stays the same;
- the dependency after the copy that holds back the game's next writes;
- the barrier on the buffer between writing and reading, for the copy and for the compute shader;
- HOST_READ for every mapped buffer before the submit ends;
- the wait for the previous `show` before new rows are written.

The order of a frame in `frame_loop.rs`: `show_mirror` is the last call in both branches, after a successful `end_frame`, and its error is dropped.

The ways that no software driver forces, read in the code:
- `shared_textures` when Direct3D 11 refuses: plain textures without a single handle for OpenGL and Vulkan, the error for D3D12. The way behind it, a chain without handles, is the same code that BC and the memory runs take;
- `stop_sharing`: after it no chain and no mirror has an imported texture, `bring` starts again exactly once, `mirror_in_memory` is true, and the state of the game is restored.

And the ends of lifetimes, which software drivers forgive as well:
- Vulkan's `destroy` and `Drop` wait for **every** pending fence of our own submits before the first `vkDestroy*` or `vkFree*`, the submit after creation included;
- neither of them takes the queue from `Setup` without comparing it with `last_queue`;
- a submit on another queue than the last one waits for the pending fences first;
- OpenGL's `create_chain` and `create_mirror` reach `glFlush` on every successful path;
- an OpenGL turn whose copies fail still signals and flushes, and the counter moves with it;
- the test game makes both OpenGL contexts in the first `open`, the second one while the first is current nowhere, and every `enter_thread` has its `leave_thread`, also after an error.

By a person: the README section of step 11. Only this proves real barriers, compression, two hardware queues, sharing on real drivers and the cost.

## 5. Risks

| Risk | Answer |
|---|---|
| A missing or wrong barrier or texture list changes nothing on software drivers, but flickers, tears or shows old blocks on a real card | The tables of steps 4, 5 and 6 are the contract; the implementation review checks every row by hand with the list of section 4; the human run looks at the picture |
| Every import fails because of a mistake of ours, and right pixels hide it | The log speaks of sharing only after an import; the normal runs in CI refuse any line about memory (step 10); the test of `shared_textures` checks our half on WARP; the README names the lines for a person |
| Vulkan objects are destroyed while a queue that the game has left still uses them | Waits follow our own fences, never the queue that is set now; checks 7 and 8 of step 9 run both cases in CI, and the review reads the code, because a software driver may forgive it |
| A driver accepts the fence but ignores its values | The empty first turn (1.4) finds a signal that never comes, before anything depends on it, and the game goes on through memory. CI runs the good case; no software driver shows the bad one, so the review reads `give_up` and `stuck` with care |
| A driver lets a wait return too early | Nothing hangs, but the picture can tear. The README asks the person to look for it |
| A driver accepts an import but shows garbage | Pixels are proven only by the picture suite on a real card, which the README asks for |
| OpenGL semaphore calls start to fail in a running session | `stop_sharing` moves everything that exists to memory in the same call. No software driver shows it; the review reads it |
| Direct3D 11 on a weaker driver refuses a shared texture | OpenGL and Vulkan go through memory for this texture (step 3); D3D12 gives -3000 as Meta's runtime does |
| The mirror copy fails or is slow | It runs after `xrEndFrame`, so the headset does not wait for it, and its error does not end the frame |
| An OpenGL driver has the LUID function but no answer | Error or zeros count as unknown (step 5); the run with llvmpipe covers it in CI |
| A card lacks a format in one API, and the run of a person looks broken | `refuses` asks the driver, the suite checks the code and goes on; the README explains the rows |
| `refuses` and the DLL share `vk_image`, so a mistake there would agree with itself | The unit test of U1 pins the numbers of 0.1, and the Vulkan picture tests in CI allow only the two BGRX refusals |
| A call newer than OpenGL 4.2 slips in and works on the developer's card only | The version rule of step 5, the search in section 4, and the 4.2 context of the runner |
| Neither semaphore kind works on a real Vulkan driver | The picture goes through memory, the log says why, and the next step is a decision with data |
| Timeline semaphore without its feature | Used only when the driver itself reports it as importable and the empty turn succeeds |
| The software adapter refuses the resolve of D24S8 or D32S8 with samples | The new picture case shows it in the first CI run. The answer is then a compute shader for this one case, as in Vulkan |
| Depth with several samples in the Vulkan compute shader was never run on the runner's driver | If the first CI run shows a failure, its cause is found first. Only a proven limit of the driver may be excused, by its exact text and with the reason in a comment |
| The game's queue hangs because our side never signals | Every value is signalled and flushed in the same EndFrame that uses it; the counter moves only after a successful submit |
| The test game runs commands on destroyed images, and the crash looks like a fault of OxiVR | The submits before every destroying call sit in `libovr.rs` (step 2), not in the checks |
| Deadlock between destroy and EndFrame, or inside a failed creation | `submit_lock` is taken before any other lock of the list; `release_unused` runs only after the guards of the link and the outputs have ended; `refused_textures` runs that path in every API |
| Mesa on the runner is slower than expected | Each run has its limit of 180 s; the OpenGL game keeps its contexts for the whole process; the parts are split by API |
| Mesa's bug around `D3D12_FENCE_VALUE_EXT` | One environment variable in the test harness only; drop it when a pinned Mesa has the fix |
| `ash` stand-ins end the process | Rule of step 6: look every extension function up first; reviewers check it |
| The simpler room looks different with D3D11 | The outside pixel test of `room` compares the same places; lines are 2 cm wide instead of one pixel |
| The copy costs more than estimated | The human run notes GPU times per API; sharing directly for single-sample colour can then be added in `Api::create_chain` |
| Static analysis is wrong in a detail | Marks in the behaviour doc; the measuring mode of M5 |

Left out on purpose: `WGL_NV_DX_interop2`, OpenXR bindings of the other APIs, a setting to choose the way, multi-GPU nodes in D3D12, keyed mutexes, renderdoc's exception in Meta's identity rule (it checks a name), and Vulkan's own validation layer in CI (it is not in the small runtime package that is pinned here, and it was never tried with Mesa's driver on the runner; it can be added later without a change to the code).

## 6. Units

Every unit keeps the conventions of its files (short English comments that say why, `#![cfg(windows)]`, no `unwrap` on foreign data), writes tests for its pure rules first, and passes the commands of section 4 by itself. No unit writes user names, machine names, local home or temp paths, or the location of private files into any file. Commits are made by the orchestrator, without attribution lines.

| id | goal | files | dependsOn |
|---|---|---|---|
| U1 | Manifests and lockfile, 13 function types and three codes, pure rules of `graphics.rs` with tests (with both mip numbers), `DISTANCE_DEPTH_24` (step 1) | `Cargo.toml`, `Cargo.lock`, `crates/oxivr/Cargo.toml`, `crates/oxivr-testgame/Cargo.toml`, `crates/oxivr-core/src/lib.rs`, `crates/oxivr-core/src/abi.rs`, `crates/oxivr-core/src/graphics.rs`, `crates/oxivr-core/src/compose.rs` | none |
| U2 | Test game over the trait `Gpu` with D3D11 unchanged in its checks, `--graphics`, the submits before frames and destroying calls, `Game::refused` in every format loop, DXGI formats compared only with D3D11, `enter_thread` and `leave_thread`, triangles on the CPU, group "another API", three new picture cases, stubs of three APIs, three temporary allows (step 2) | `crates/oxivr-testgame/src/graphics.rs`, `crates/oxivr-testgame/src/geometry.rs`, `crates/oxivr-testgame/src/d3d11.rs`, `crates/oxivr-testgame/src/d3d12.rs`, `crates/oxivr-testgame/src/opengl.rs`, `crates/oxivr-testgame/src/vulkan.rs`, `crates/oxivr-testgame/src/libovr.rs`, `crates/oxivr-testgame/src/checks.rs`, `crates/oxivr-testgame/src/picture.rs`, `crates/oxivr-testgame/src/room.rs`, `crates/oxivr-testgame/src/scene.rs`, `crates/oxivr-testgame/src/play.rs`, `crates/oxivr-testgame/src/report.rs`, `crates/oxivr-testgame/src/main.rs` | U1 |
| U3 | DLL plumbing: trait `Api`, `Share`, `SharedHandle`, `Turns` with the proof and its test, `shared_textures` with plain textures as its second try and its test, the three log lines through `log_once`, the memory way, `Buffers`, `use_device`, release at count 0, frame loop with the mirror after `xrEndFrame`, all exports, stubs of three APIs (step 3) | `crates/oxivr/src/shared.rs`, `crates/oxivr/src/guard.rs`, `crates/oxivr/src/d3d12.rs`, `crates/oxivr/src/opengl.rs`, `crates/oxivr/src/vulkan.rs`, `crates/oxivr/src/lib.rs`, `crates/oxivr/src/d3d11.rs`, `crates/oxivr/src/compose.rs`, `crates/oxivr/src/compose.hlsl`, `crates/oxivr/src/session.rs`, `crates/oxivr/src/frame_loop.rs`, `crates/oxivr/src/output.rs`, `crates/oxivr/src/exports/mod.rs`, `crates/oxivr/src/exports/textures.rs`, `crates/oxivr/src/exports/mirror.rs`, `crates/oxivr/src/exports/stubs.rs`, `crates/oxivr/src/exports/opengl.rs`, `crates/oxivr/src/exports/vulkan.rs` | U1 |
| U4 | DLL: Direct3D 12 (step 4) | `crates/oxivr/src/d3d12.rs` | U3 |
| U5 | DLL: OpenGL within version 4.2, with the one `turn` function and its texture lists, a logged fallback per texture, `stop_sharing` for a running session, the LUID that may be unknown, and the flush after creation (step 5) | `crates/oxivr/src/opengl.rs` | U3 |
| U6 | DLL: Vulkan with the one submit function, its waits, a logged fallback per texture and both barrier tables (step 6) | `crates/oxivr/src/vulkan.rs` | U3 |
| U7 | Test game: Direct3D 12 and its checks (step 7) | `crates/oxivr-testgame/src/d3d12.rs` | U2 |
| U8 | Test game: OpenGL within version 4.2, both contexts made in `open`, and its checks (step 8) | `crates/oxivr-testgame/src/opengl.rs` | U2 |
| U9 | Test game: Vulkan with two queues, `refuses` from the driver, and its checks (step 9) | `crates/oxivr-testgame/src/vulkan.rs` | U2 |
| U10 | End-to-end tests with the check of the way in the log and the list of refused formats, CI job `graphics`, pinned drivers, end of the three temporary allows (step 10) | `crates/oxivr-testgame/tests/e2e/main.rs`, `crates/oxivr-testgame/tests/e2e/trace.rs`, `crates/oxivr-testgame/src/graphics.rs`, `crates/oxivr-testgame/src/geometry.rs`, `crates/oxivr-testgame/src/libovr.rs`, `.github/workflows/ci.yml`, `ci/setup-windows.ps1` | U2, U7, U8, U9 |
| U11 | Documents (step 11) | `docs/plan-etap-4.md`, `docs/zachowanie-libovr.md`, `docs/roznice-oxivr.md`, `README.md`, `ci/XRMIMIC.md` | none |

Order of work: U1 and U11 start at once. Then U2 and U3 beside each other. Then U4, U5, U6, U7, U8 and U9 beside each other. Then U10. The new Windows tests can only be green when U1-U10 are all in, so the full push comes after U10.

An early push that checks whether D3D11 kept its behaviour makes sense only when U1, U2, U3, **U4 and U7** are in. Before that every `core_minor_*` run is red for another reason: the group "another API" opens Direct3D 12 beside D3D11, and both sides of it are still stubs.
