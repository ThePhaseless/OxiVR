<p align="center">
  <img src="./docs/oxivr.svg" width="80" height="80" alt="OxiVR logo">
</p>

<h1 align="center">OxiVR</h1>

<p align="center">Play your Oculus PC games on any OpenXR headset.</p>

<p align="center">
  <a href="https://github.com/ThePhaseless/OxiVR/releases/latest"><strong>Download</strong></a> ·
  <a href="./docs/guide.md">Guide</a> ·
  <a href="./docs/README.md">Docs</a> ·
  <a href="./docs/development.md">Build</a> ·
  <a href="https://github.com/ThePhaseless/OxiVR/issues">Issues</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/images/shelf-dark.png">
    <img src="./docs/images/shelf-light.png" width="800" alt="The OxiVR window: a shelf of game covers, with the OpenXR runtime in the title bar">
  </picture>
</p>

Games from the Oculus PC library talk to Meta's LibOVR. OxiVR gives them its own LibOVR, written from scratch in Rust, which sends the picture to your headset through OpenXR. SteamVR, Virtual Desktop and Meta's own runtime can all be on the other end.

> [!WARNING]
> OxiVR is at an early stage. Its tests pass on a simulated headset, but no real game has been confirmed to work yet. [Status](./docs/status.md) says what was tried where.

## What you get

- **Your games on one shelf.** OxiVR finds the games in every Oculus library, on every disk, and you can add others by their `.exe` file.
- **In SteamVR too.** The same games appear in the SteamVR library, with their covers (SteamVR shows none on a Steam Frame).
- **Any OpenXR runtime.** Choose one for all games, for one game or for a single start.
- **A start you can follow.** You see which step a game has reached. If it fails, you get the step, the reason if it is known, and the log.
- **Files left alone.** The library is swapped in memory. Game files and Meta's files are never changed.
- **One behaviour for all games.** There are no fixes for single games. When something breaks, OxiVR gets closer to the original for every game.
- **Open.** MIT licensed.

Direct3D 11, Direct3D 12, OpenGL and Vulkan are supported, with games built on SDK 1.3 to 1.64.

## Install

You need 64-bit Windows 11, an OpenXR runtime for your headset, and your games.

1. Download [`OxiVR-Setup.exe`](https://github.com/ThePhaseless/OxiVR/releases/latest/download/OxiVR-Setup.exe) from the latest [release](https://github.com/ThePhaseless/OxiVR/releases).
2. Run it and click **Install**. It needs no administrator rights.
3. Click a cover to play.

The installer is not signed. If SmartScreen stops it, choose **More info**, then **Run anyway**. Smart App Control blocks it with no way around.

Coming from Revive or Revived? OxiVR offers to [take over your added games](./docs/guide.md#moving-from-revive-or-revived) the first time you open it.

## What it does not do

OxiVR does not bypass purchase checks, copy protection or anti-cheat. Some games need Meta's PC software installed because they [check for it themselves](./docs/guide.md#games-without-metas-software). 32-bit games and standalone Quest games are not supported.

## Documentation

- [Guide](./docs/guide.md): installing, playing, runtimes, logs, command line
- [Status](./docs/status.md): what works and where it was tested
- [Unsupported games](./docs/unsupported-games.md)
- [Differences from Meta's software](./docs/differences.md)
- [Building and testing](./docs/development.md)

[All docs](./docs/README.md) has the full list.

## Contributing

The most useful help right now is a [trial on a real headset](./docs/trials.md). Report a problem in [Issues](https://github.com/ThePhaseless/OxiVR/issues) with the logs from `%LOCALAPPDATA%\OxiVR\logs`; read them first, because they contain paths from your computer.

To change the code, start with [Building and testing](./docs/development.md).

## License

[MIT](./LICENSE). The installer also contains files under other terms, such as Microsoft's Windows App SDK; [Licenses](./docs/licenses.md) lists them.

OxiVR is not affiliated with Meta, Valve or Microsoft.
