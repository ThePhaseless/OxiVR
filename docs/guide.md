# Guide

## What you need

- 64-bit Windows 11.
- An OpenXR runtime for your headset, for example SteamVR, Virtual Desktop or Meta's software.
- Games. Meta's PC app installs the ones from its store, and you choose others yourself.

## Installing

1. Download `OxiVR-Setup.exe` from the [latest release](https://github.com/ThePhaseless/OxiVR/releases/latest).
2. Start it with an ordinary double click, without administrator rights, and click **Install**. If you want another folder, choose it first with **Change…**. After a moment the OxiVR window opens. Later you find it in the Start menu.
3. Check the name of the runtime on the right of the title bar. Your games run on it. Click it to choose another one.
4. Click the cover of a game.

The title bar shows the installed version next to the name OxiVR.

The installer is not signed with a certificate, so Windows may stop it:

- SmartScreen shows a blue warning. Click **More info**, then **Run anyway**.
- Smart App Control, when it is on, blocks the file and offers no way to run it all the same.

## Updating and uninstalling

To update OxiVR, run a newer installer and click **Update**. If the OxiVR window or a game is running, the installer asks you to close it. The folder does not change, and your data stays.

Uninstall OxiVR in the Windows Settings, under **Installed apps**. The uninstaller asks "Keep your OxiVR settings?". This means your added games, their names and the chosen runtimes.

- **Keep** leaves them in `%LOCALAPPDATA%\OxiVR` for the next installation.
- **Delete** removes them together with the program.
- **Cancel** stops uninstalling and changes nothing.

If OxiVR has no such data yet, there is no question. The logs go away with every uninstallation.

If SteamVR is running at that moment, OxiVR disappears from its library at once. If it is not, one path to a file that no longer exists stays on its list. SteamVR removes it at its next start.

If you use OxiVR from an unpacked folder, install it, open the window once from the Start menu, and only then delete the old folder. The entries in SteamVR will then already point to the new place.

## Moving from Revive or Revived

When OxiVR finds traces of Revive or Revived, it shows the page "Move from Revive" or "Move from Revived" when you first open the window. The page lists the games to add, and the `hook.cmd` entries and SteamVR entries to remove. Nothing changes until you click **Move**.

- If there are `hook.cmd` entries, Windows asks for administrator rights. A refusal leaves everything as it was.
- OxiVR does not bring removed entries back, not even when it is uninstalled.
- Games that have a desktop shortcut to Revive are added. OxiVR finds the games in Meta's libraries by itself. Add the rest with **Add game**.
- At the end you can uninstall Revive or Revived right away. A game shortcut that led to it then stops working and can be deleted.

After **Not now** the page waits in the list in the title bar as long as there is something to move.

## Starting a game

The cover fills the window, and a card shows four steps: game, OxiVR, OpenXR runtime, headset. When all are done, the picture is in the headset. Esc or the arrow in the title bar takes you back to the shelf, and the game goes on.

On SteamVR, OxiVR first starts SteamVR if it is off and waits for the headset. The ring is then around the headset. Switch the headset on and connect it, and the game starts by itself. **Play without headset** starts it at once, for a game on the monitor. If no headset comes within three minutes, the card says so and **Retry** waits again.

- **Kill** (the X) ends the game. If the game has a window or a picture in the headset, you have to click twice. While OxiVR waits for the headset, it ends the wait.
- **Show** brings the game's window to the front.
- If the start fails, the card shows the failed step, the reason if OxiVR knows it, and the end of the log. You can copy the log or open its folder. **Retry** tries again, and the arrow next to it lets you choose another runtime for that.

A game that runs on the monitor and has not asked for LibOVR stops at the first step. This is not an error. Games that do not let OxiVR in are on the [list of unsupported games](unsupported-games.md).

## OpenXR runtime

- The list in the title bar sets the runtime of all games. The small laptop icon marks the Windows default.
- The menu of a game (three dots or the right mouse button) sets the runtime of that game only. Its name is then on the cover.
- The arrow next to the start button on the cover starts the game on another runtime just once.

A game started from the SteamVR library always uses SteamVR. A game with administrator rights uses the default runtime of Windows, whatever you chose in the window.

The headset icon next to the name of the runtime is plain when the headset is connected and has a small warning mark in its corner when it is not. Pale means that this is not known, for example because the runtime's program is not running. For this icon OxiVR checks the headset only while its window is in front and no game from the list is running. A start on SteamVR also checks it while it waits.

## Game list

- The last tile, **Add game**, adds a game from outside the library. Choose its `.exe` file.
- **Rename** in the menu of a game, or the F2 key, changes its name. An empty name brings the previous one back.
- **Remove** in the menu takes a game that you added yourself off the list. Its files stay on the disk.

## SteamVR library

Start SteamVR while the OxiVR window is open. The games get into its library by themselves, under "Non Steam". After that the window does not have to be open: changes to the list show up in SteamVR at the latest after its next start.

When a game started from this library does not start, OxiVR shows a message with the reason on the desktop. In the headset you see it in the desktop view.

On Windows 11 older than 24H2 a console window appears when a game is started from SteamVR. Do not close it while the game is running.

## Games without Meta's software

OxiVR also starts games without Meta's software, but for some of them that is not enough:

- In the SDK versions from 1.3 to 1.55 that we checked, the game itself checks the signature of Meta's file, so it needs Meta's app installed. In SDK 1.64 it no longer does. We did not check the versions in between.
- A game that asks Meta's service about the purchase needs the service to run.

OxiVR bypasses neither of these checks. The row below the list of runtimes in the title bar says whether Meta's software is running.

## Logs

The button **Log** below the list of runtimes opens the folder `%LOCALAPPDATA%\OxiVR\logs`. Every program that was started has its own file there. OxiVR keeps the 50 newest of these files and deletes older ones when the window opens and when the SteamVR library is refreshed. Uninstalling OxiVR deletes them too. If you want to keep a log, copy it elsewhere. `oxivr-sync.log` and `oxivr-headset.log` exist only once each and tell about the last entry into SteamVR and the last question about the headset.

In all logs `%USERPROFILE%` stands for your user folder, because its path often has your name in it.

## Debug mode

The debug mode helps to find out why a game does not work as it should. OxiVR then records what the game asked LibOVR for and what the OpenXR runtime answered, and how long these calls took. It does not measure how well the game runs or how busy the computer is.

Click the name of the runtime in the title bar and then **Debug mode**, above **Log**. A small bug in the title bar shows that it is on. The choice holds for all games until you change it, and it counts from the next start of a game: from the window, from the SteamVR library or by path.

The game then has a second file in the folder of the logs, `<game>-<number>.debug.log`, beside its normal log `<game>-<number>.log`. It grows to 32 MB at most, which is enough for about three hours in one run. OxiVR deletes it together with the normal log. OxiVR sends the logs nowhere.

OxiVR writes no names of speakers or microphones into the logs. A game can write texts of its own into them, though, and OxiVR changes nothing in those but the user folder. Look through a log before you give it to somebody.

### Reading the debug log

- A line such as `ovr_GetHmdDesc: …` appears when the value is new or has changed. One name gets at most 20 lines per second. The summary counts the rest as `more changes`.
- `summary` comes once per second in which something happened. Each row has a function, its result code, the number of calls, their time together, and the longest call with the time when it began: `ovr_GetInputState = 0: 240x, 1.046 ms, longest 0.316 ms at 14:03:22.481`.
- `long` marks a call that took at least 1 ms and more than twice the average of the last second that had such calls: `long xrEndFrame: 10.000 ms at 14:03:22.731`.
- Names with `ovr_` are calls of the game to OxiVR. Their time is that of OxiVR alone, without its calls to the runtime and to XInput. Those have rows of their own, with `xr` or `XInput` in front.
- Triggers, sticks and vibration have their lowest and highest value of the second in the summary. A number that stayed 0 has no row.
- A result code of 0 is a success. In the rows with `ovr_` and `xr` a negative one is an error. `XInputGetState = 1167` means that no gamepad is connected in that place.
- All times are in UTC. SteamVR's own logs use local time.

If the game crashes, normally only the calls since the last summary are missing, less than a second.

### Without the window

Close the window and put `"debug": true` into `%LOCALAPPDATA%\OxiVR\player.json`, for example `{"debug": true}` if the file does not exist yet. This is the same choice as in the window and holds for all starts.

For [starts by path](#starting-a-game-from-the-command-line) there is also the variable `OXIVR_DEBUG`. `1` switches the debug mode on and any other value switches it off, whatever you chose in the window. In PowerShell:

```powershell
$env:OXIVR_DEBUG = '1'
```

This holds for every start by path from that PowerShell window, until you close it or remove the variable:

```powershell
Remove-Item Env:OXIVR_DEBUG
```

Starts from the window, from SteamVR and with `--game` ignore the variable.

## Starting a game from the command line

You need Windows 11, an OpenXR runtime set as the default in Windows, and a 64-bit game. Open PowerShell and go to the OxiVR folder. By default it is here; if you chose another one during the installation, use its path:

```powershell
cd "$env:LOCALAPPDATA\Programs\OxiVR"
```

Then start the game by its path:

```powershell
.\oxivr-launch.exe "D:\Games\My game\Game.exe"
```

If the game needs arguments, add them at the end. Such a start does not use the runtime chosen in the window. The variable `XR_RUNTIME_JSON`, with the path of a runtime's `.json` file, selects another one. A start by path does not wait for the headset either, so start SteamVR and connect the headset first.

Many games begin with a small program that then starts the real game. OxiVR gets into every 64-bit program that the game starts with the function `CreateProcess`, and `oxivr-launch.exe` ends only after the last program from the game's folder. If the game is already running, a second start only shows its window. A few special cases remain:

- `oxivr-launch.exe` does not wait for a program from another folder, for example a browser or SteamVR. Such a program does not get in the way of starting the game again either.
- `oxivr-launch.exe` takes the folder of the given `.exe` file as the game's folder. The same goes for a game added in the window. If the game has several programs in different subfolders, choose the one that lies highest.
- A game started in another way, for example by a Windows service or from another user's account, runs without OxiVR.
- A program that the game detached from itself on purpose (`CREATE_BREAKAWAY_FROM_JOB`) gets OxiVR, but `oxivr-launch.exe` does not wait for it.
- 32-bit programs run without OxiVR.

Every program started by the game has a line in the [logs](#logs) with its name and whether OxiVR got into it.
