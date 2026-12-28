# Status

Milestone 7 of 8 is in progress. The features are there for trials with the first 64-bit games, but **no real game has been played in a headset yet**. 32-bit games are not supported.

| Milestone | What it added | Tested in GitHub Actions | Still needs a person |
|---|---|---|---|
| 1 | Library swap, first picture, head and hands | Yes | Return of the picture after a longer break without the headset |
| 2 | Complete Direct3D 11 picture | Yes | [Headset trial](trials.md#headset-trial) |
| 3 | Controls, sound, room | Yes | [Headset trial](trials.md#headset-trial), with 30 minutes of Dance Central VR |
| 4 | Direct3D 12, OpenGL, Vulkan | Yes, on software drivers only | [Graphics API trial](trials.md#graphics-api-trial) |
| 5 | Headset taken off, lost headset or runtime, changed headset settings, every SDK version threshold, a tool for comparing with Meta's library | Yes | [Status change trial](trials.md#status-change-trial), [comparison with Meta's library](trials.md#comparison-with-metas-library) |
| 6 | Game list, desktop window, SteamVR library, choice of the OpenXR runtime, games without Meta's software | Yes, on made-up libraries and a made-up SteamVR | [Game list trial](trials.md#game-list-trial), [window trial](trials.md#window-trial) |
| 7 | Installer, uninstaller, move from Revive or Revived | Yes, with a made-up Revive | [Installer trial](trials.md#installer-trial) |

GitHub Actions uses [XRMimic](../ci/XRMIMIC.md), a simulated headset. A software driver shows no flicker, no torn picture and no cost of copying, which is why milestone 4 needs a real graphics card.

## Tried on real hardware

- The code of milestone 1 worked on Windows 11 with a Steam Frame and SteamVR 2.19.7 on 27 December 2026: the library swap, the main test, the visibility test and the scene. That build was made on Linux. The headset was off for only about 3 seconds.
- The window was opened on Windows 11 on 28 December 2026, without a headset. Its automatic tests run on Windows Server 2025.
- On 28 December 2026 the installer and the window worked on Windows 11 with Meta's software 210 installed. OxiVR found the first real game, Oculus First Contact, with its cover, and the game asked for LibOVR and got OxiVR. No headset was connected, so the game ended with its own message about a missing headset.
