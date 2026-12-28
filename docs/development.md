# Building and testing

| Part | Task |
|---|---|
| `crates/oxivr-core` | Types and rules of LibOVR, without Windows code |
| `crates/oxivr` | `oxivr.dll`, the library that the game gets |
| `crates/oxivr-inject` | Puts `oxivr.dll` into a program that is being started; used by `oxivr` and `oxivr-launch` |
| `crates/oxivr-launch` | `oxivr-launch.exe`, which starts a game with this library |
| `crates/oxivr-library` | Finds games, OpenXR runtimes and traces of Revive, asks Windows and SteamVR about their state; used by `oxivr-launch` and `oxivr-app` |
| `crates/oxivr-app` | The window with the game shelf and the page for the move from Revive, built on `windows-reactor`, that is, on WinUI 3 controls. It is called `oxivr-app.exe` when built and `oxivr.exe` when installed |
| `crates/oxivr-testgame` | The test game and the end-to-end tests |
| `crates/oxivr-testloader` | Replaces `openxr_loader.dll` in tests and breaks OpenXR calls. Not part of the installer |
| `crates/oxivr-testopenvr` | Replaces SteamVR's `openvr_api.dll` in tests and records the calls. Not part of the installer |

The script of the installer and uninstaller is `installer/oxivr.iss`.

## Building

`rust-toolchain.toml` sets the Rust version. The variable `RUSTUP_TOOLCHAIN` overrides that file, so remove it if it names another version. The variable `RUSTFLAGS` would switch off the settings in `.cargo/config.toml`, so it must not be set either.

On Windows you need the C++ tools of Visual Studio 2022:

```powershell
cargo build --workspace
```

The first build on Windows downloads 172 MB of Windows App SDK files and keeps them in `%LOCALAPPDATA%\windows-reactor-setup`. It then copies about 207 files next to the programs. The window needs 34 of them, listed in `ci/windows-app-sdk/files.txt`. A PowerShell 7 script checks their sums and removes the rest:

```powershell
./ci/app-sdk.ps1 -Target target/debug
```

Without these files `oxivr-app.exe` does not open. They are not under the MIT license; [licenses.md](licenses.md) describes their terms.

`openxr_loader.dll` has to be next to `oxivr.dll`. A PowerShell 7 script downloads it, and with this parameter it does not change the registry:

```powershell
./ci/setup-windows.ps1 -Target target/debug -DownloadOnly
```

On Linux you need mingw-w64. That build only checks that the code compiles. The files for players are made on Windows.

```bash
rustup target add x86_64-pc-windows-gnu && cargo build --workspace --target x86_64-pc-windows-gnu
```

### Installer

On Windows you also need [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7 or newer and PowerShell 7. First build the release programs and download `openxr_loader.dll`:

```powershell
cargo build --release -p oxivr -p oxivr-launch -p oxivr-app -p oxivr-testgame
```

```powershell
./ci/setup-windows.ps1 -Target target/release -DownloadOnly
```

Then build the installer:

```powershell
./ci/installer.ps1 -Target target/release -Out target/setup
```

The finished file is `target/setup/OxiVR-Setup.exe`. Next to it, `target/setup-package` keeps the files that went into it. Delete that folder before the next build.

## Checks

On Linux and Windows, without a headset and without OpenXR:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

On Windows the same command also checks the drawing of layers on a software graphics card (WARP). On Linux that code is only compiled.

Windows code checked on Linux:

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings && cargo test --workspace --no-run --target x86_64-pc-windows-gnu
```

Whether the library has all 129 functions of the original (after a build on Linux):

```bash
bash ci/check-exports.sh target/x86_64-pc-windows-gnu/debug/oxivr.dll
```

[test-coverage.md](test-coverage.md) says which test checks which behaviour. Plain `cargo test` makes sure that the tests in that list exist.

## End-to-end tests

They run in the jobs of `.github/workflows/ci.yml`.

| Tests | What they check |
|---|---|
| `swap::` | The library swap. They do not need OpenXR |
| `library::` | The game list, starting games and the entries in SteamVR |
| `window::` | The real window, clicked and typed into as a player would |
| `takeover::` | The move from a made-up Revive, in the window |
| `xr::` | The library on XRMimic, a simulated headset |
| `runtime::` | Games started from the window on XRMimic |
| `graphics::` | Direct3D 12, OpenGL and Vulkan on XRMimic |
| `install::` | The real installer and uninstaller |

Some of the `xr::` and `runtime::` tests take `oxivr_testloader.dll` instead of the real `openxr_loader.dll`, to lose the session or the whole OpenXR runtime.

The job `installer` builds the release programs and makes the installer from them. The `install::` tests install OxiVR with it, also in a chosen folder, update it and remove it, and then compare the files and the registry with the state before the installation. The `swap::` and `xr::` tests run a second time on the same programs.

The job `graphics` takes the programs built in the job `windows` and runs the `graphics::` tests separately for each API. OpenGL and Vulkan run on the software drivers of Mesa, which is used only for tests and is not part of the installer. The Direct3D 12 picture test runs a second time with the Windows debug layer (`ci/check-d3d12.ps1`), which must not report any error.

`library::`, `window::`, `takeover::` and `runtime::` change the registry, and the window tests also change the theme and animations of Windows. So they run only in GitHub Actions and in Windows Sandbox. `install::` runs only in GitHub Actions. The window runs in them with the rights of an ordinary user and on exactly those Windows App SDK files that are in the installer.

Pictures of the window in its states are in the artifact `window`, for example `shelf-light.png` and `start-dark.png`. The names of pictures of the move from Revive begin with `move-`. Pictures of the pages and messages of the installer and uninstaller, in the light and the dark theme, are in the artifact `installer-pictures`.

The full `ci/setup-windows.ps1` changes the registry of the computer, so it runs only in GitHub Actions and in Windows Sandbox. `ci/sandbox.ps1` opens the Sandbox, runs the tests in it and saves the results.

### Options of the test game

- `--as-user <program>` starts a program with the rights of an ordinary user.
- `--plain` is a game without LibOVR. With it, `--reach library`, `--reach session` or `--reach picture` takes the steps of a start up to the given one, `--hidden` hides its window, and `--exit <code>` ends it at once with that code.

## Version of XRMimic

`ci/xrmimic.json` is the only place that names the version of XRMimic. While its fields are empty, the job `windows` fails on purpose before the `xr::` tests.

1. Find a version that meets the requirements in [XRMIMIC.md](../ci/XRMIMIC.md). A missing requirement breaks only the tests named in that table.
2. Put the address of the repository into `repository`, and the full 40-character hash in lower case into `commit`.
3. Check that this version builds:

```powershell
./ci/build-xrmimic.ps1 -Out xrmimic-dist
```

XRMimic is used only for tests and is not part of the installer.
