# OxiVR: project description

State: approved on 26 December 2026, revised on 27 December 2026 after the game libraries and SteamVR had been examined, and again after the new window was approved and during the work on the installer. This describes what the program should do. The work is planned separately.

## Goal

OxiVR runs games from the Oculus PC library on headsets of other makers. The player installs the program, sees their games in the SteamVR library and starts them.

It is written from scratch, with tests for the behaviour that we found in Meta's original software.

## Principles

1. **One behaviour for all games.** The program does not check the name or the file of a game. So a fix for one game also helps the ones whose problems we do not know.
2. **Meta's software is the model.** When a game breaks, we look for the difference between OxiVR and the original and remove it for everyone. We learn how the original behaves from public documentation and from an analysis of its library; a measurement on a Meta headset is extra confirmation. A missing measurement does not hold up the work. The reference is Meta's library in version 210; the rules found are in [libovr-behaviour.md](libovr-behaviour.md).
3. **We remove causes.** Artificial pauses, guessed delays and hidden errors are not allowed. An unknown cause goes on the list of open problems.
4. **SteamVR gets no special treatment.** We do not check its name or version to switch on a workaround. We ask what it can do and use the way that always works. Starting SteamVR for the player is no such workaround: see [Waiting for the headset](#waiting-for-the-headset).
5. **An error leaves a trace.** The player sees what failed, and the log says why.

## What the player sees

- The program finds the games in all Oculus libraries by itself, also on other disks.
- The games are in the SteamVR library with a name and a cover, and in a window on the desktop. Meta does not store the titles of games from its store in files that we may read. That is why some names look odd, and the player can change them.
- A game from outside the library is added by choosing its `.exe` file.
- One start gives one copy of the game, also after a double click. This holds for starts through OxiVR: from the window, from the SteamVR library and from the command line. OxiVR does not watch a game started from Meta's app or from Explorer.
- A game that was moved, removed or updated is noticed without the player's help. The window shows the change at once, and the SteamVR library at the latest after its next start.
- Uninstalling undoes all changes to the system. The exceptions are the player's data, when they decide to keep it, and one path in SteamVR's list, when SteamVR was not running. SteamVR removes that path at its next start. Afterwards the games work as they did before the installation.

There is no tab of our own in the headset, because the SteamVR library has that role.

### Installation

The installer has one page, "Install OxiVR?", with the version, the folder and the button "Install". One click is enough: the installer shows its progress and then opens the OxiVR window. The default folder is `%LOCALAPPDATA%\Programs\OxiVR`. "Change…" lets the player choose another one, and OxiVR gets its own folder `OxiVR` in it. If the chosen place cannot be written to, the installer asks for another one before it changes anything.

The program is for one Windows user only, and the installer never asks for administrator rights. The player's data and the logs are always in `%LOCALAPPDATA%\OxiVR`, whatever folder was chosen. The installer takes its language from Windows.

The title bar of the window shows the installed version next to the name. An update means running a newer installer. It shows the old and the new version and does not ask for a folder, because it updates the program where it is. The same version can be installed again. So can an older one, but the installer then asks "Install an older version?". When the OxiVR window or a game is running, the installer asks the player to close them and waits. It closes nothing by itself, and until then it changes no file.

The program is removed in "Installed apps" of Windows. The uninstaller asks whether to keep the player's data: added games, their names and the chosen runtimes. The default answer is "Keep". "Cancel" stops the whole uninstallation and changes nothing. The uninstaller removes the rest of its files without asking.

### Moving from Revive or Revived

When OxiVR finds traces of Revive or Revived, it shows a page with a list of changes when the window is first opened: which games it will add and which entries it will remove. Nothing changes until the player clicks "Move". After "Not now" the player can return to the page from the list in the title bar as long as there is something to move. The details are under [Migrator](#migrator).

### Desktop window

The window looks like a Windows 11 program and has a light and a dark theme. It shows a shelf of covers, and the last tile adds a game. A badge on a cover says that the game is running, is starting or cannot be started, for example because its disk is not connected.

A click on a cover starts the game. The cover grows to fill the window, and a card shows the four steps of the start: the game runs, it got OxiVR, it connected to the OpenXR runtime, the first picture reached the headset. A game started from the SteamVR library looks the same when its tile is opened. When the start fails, the card shows the step where it stopped, the reason if OxiVR knows it, and the end of the log. The game can be retried from there.

A game can also run on the monitor, without the headset:

- A game that showed a window and has not asked for LibOVR has only the first step done. A tooltip says that it has not asked for LibOVR. If it does so later, the steps go on.
- A game that loaded LibOVR but keeps running on the monitor stops at the step that it did not take.
- Both count as running. Closing them with code 0 is a normal end, not an error.
- On SteamVR without a connected headset, "Play without headset" starts such a game.

The game can be killed from the card. While it has no window, one click is enough. When it has a window or a picture in the headset, two are needed, so that nobody interrupts their game by accident. OxiVR ends only programs from the game's folder, so SteamVR keeps running.

### Waiting for the headset

When the player starts a game from the window and the game's runtime is SteamVR, OxiVR first makes sure that a headset is connected. SteamVR lets no game in before that, and the game would only show its own misleading message.

- When SteamVR is off, OxiVR starts it through Steam, because a wireless headset needs Steam too. Without Steam it starts SteamVR's own program.
- While the start waits, the ring on the card is around the headset. The game has not been started yet.
- OxiVR asks the runtime itself, with the same first calls as the game. The game starts as soon as the answer is yes, never after a guessed time. When the headset is already connected, the first question is enough and the card looks like at any other start.
- A game that cannot be started, for example because its disk is not connected, says so at once, without a wait.
- Kill ends the wait with one click. SteamVR goes on.
- "Play without headset" starts the game at once. It is for games on the monitor, because before the start there is no telling whether a game will use the headset.
- When no headset comes within three minutes, or the SteamVR that OxiVR started is closed during the wait, the game is not started and the card says that the headset is not connected. Retry waits again.
- When Windows cannot start SteamVR, the window says so and the start goes on waiting. The player can start SteamVR themselves or play without the headset. When SteamVR's program is missing altogether, the game starts at once.
- Only one start waits. A newer one takes its place, and closing the window ends the wait. So does starting the same game in another way: the card then shows that game. Choosing another runtime during the wait starts the game on that one.

The rule is to start a runtime's own program where OxiVR knows it. So far that is only SteamVR: the program lies in SteamVR's folder, like the manifest, while the manifest of an OpenXR runtime itself names no such program. On the other runtimes a game starts at once. The same goes for games started from the SteamVR library, by path from the command line, and from a window with administrator rights.

### Choice of the OpenXR runtime

An OpenXR runtime, for example SteamVR, Virtual Desktop or Meta's software, sends the picture to the headset. Without a choice, games use the default runtime of Windows. In the window the player can choose another one: shared by all games, for one game only, or for a single start. OxiVR changes nothing in the Windows settings for this. The list has the runtimes that work. A broken one shows only when it is chosen, and has a warning.

Two cases do not follow this choice:

- A game started from the SteamVR library uses SteamVR, because the player is already wearing a headset in SteamVR.
- A game with administrator rights uses the default runtime of Windows. That is how the OpenXR loader works, and the window and the log say so.

The headset icon in the title bar says whether the headset is connected. Plain means "connected", a small warning mark in its corner "not connected", and a pale icon that this is not known. OxiVR asks the shared runtime about it only when the runtime's program is already running, the OxiVR window is in front and no game from the list is running. So this question does not start SteamVR and does not disturb another VR program. Only a start of a game by the player starts SteamVR, and its answer goes to the icon too. During a game the last answer stays.

### Logs

Every program that is started has its own log. OxiVR keeps the 50 newest and deletes the older ones. The questions about the headset share one file, `oxivr-headset.log`, which each question writes anew. The window's log records the answer only when it changes. In no log does the path of the user folder appear, nor does OxiVR write the names of sound devices there, because both can hold a person's name.

The debug mode is off by default, and the player switches it on in the window for all games. The library then also writes down what the game and the OpenXR runtime were asked and answered, and how long each call took. It covers only the library, not the performance of the game or the load of the computer. These lines go into a file of their own beside the game's normal log, and a thread of its own writes them, so the game never waits for the disk because of them. Nothing leaves the computer.

### SteamVR library

Good to know about the SteamVR library:

- The window has to be opened once while SteamVR is running. Then the games get into the library.
- One of the entries is hidden. SteamVR runs OxiVR through it for a moment at each of its starts, to refresh the list of games.
- On a Steam Frame, SteamVR does not show covers for such entries. Another project measured this, and we cannot change it.
- After the player leaves a game that was started from the library, SteamVR may close. Another project measured this too.

## How it works

A game calls the functions of LibOVR, the Oculus library. OxiVR puts its own library with the same functions in its place and translates the calls to OpenXR, the common standard for VR headsets. The chosen OpenXR runtime sends the picture to the headset.

The swap happens in memory when the game starts. The files of the game and of Meta stay untouched. Just pointing the game to another folder is not enough: in the SDK versions from 1.3 to 1.55 that we checked, code built into the games checks the signature of Meta's file before it loads the library, and in SDK 1.64 it no longer does. We did not check the versions in between. Meta's file stays the original one, so this check passes, and the game then gets the library of OxiVR.

A game that does not find LibOVR does not try to load it at all, and some games look for it only in the `PATH` that they were started with. So the launcher tells the game the folder in the variable `LIBOVR_DLL_DIR`: Meta's folder, or OxiVR's own when Meta's software is not there. That is how OxiVR also starts games without Meta's software. A game that checks the signature does not start without Meta's file in any case. A game that asks Meta's service about the purchase needs the service to run. OxiVR touches neither of these checks.

The library of an OpenXR runtime may have the same name as LibOVR or load LibOVR itself; Meta's runtime does. OxiVR recognises such a load by its caller and leaves it alone.

OpenVR serves only the SteamVR library: it enters the games there and cancels a start that failed. The launcher also tells SteamVR which game is running. The library that works inside the game uses OpenXR only.

Games from the Oculus library that do not use LibOVR are on the list too and start the same way as the others. Before the start there is no telling whether a game will use LibOVR. So our library is also in such a game, but does nothing there.

| Part | Task |
|---|---|
| Library | Stands in for LibOVR and talks to OpenXR |
| Launcher | Starts the game with our library |
| Window and game list | Finds games, enters them into SteamVR, chooses the runtime, shows the start and errors |
| Installer | Installs, updates and removes OxiVR |
| Migrator | With the player's consent, takes over games added in Revive or Revived and removes the old entries |
| Test game | Checks the library and measures the original |

## Scope of compatibility

| Area | What should work |
|---|---|
| Graphics | Direct3D 11, Direct3D 12, OpenGL, Vulkan |
| Layers | Eye picture, depth, flat panels, cylinder, cube, head-locked layers |
| Mirror | The headset's picture in the game's window on the monitor |
| Tracking | Head, hands, trackers, prediction of poses, origin and boundary of the room |
| Input | Touch controllers, gamepad, constant vibration and vibration from samples |
| Sound | Telling the game which speakers and microphone belong to the headset |
| Status | Headset taken off, SteamVR menu open, connection lost, frame statistics |
| API versions | SDK 1.3–1.64, because old games no longer change |

To games OxiVR always presents itself as one fixed set: an "Oculus Rift CV1" with Touch controllers and three sensors. Meta's software presents newer headsets the same way to games built with SDKs up to 1.36. It gives newer games a Rift S or a Quest; OxiVR simplifies this and always gives a CV1. The resolution, the refresh rate and the fields of view come from the real headset. When the eyes have different angles, both get the wider field, mirrored, so the picture is not cut.

OpenXR does not give everything that the Rift had. The known differences:

- Statistics: the fields known from measurement in the game are real, the others have a neutral value described in the documentation of OxiVR. We do not make up numbers.
- Room boundary: a rectangle instead of the exact shape. SteamVR draws the boundary itself, so the game can neither show nor hide it.
- Mirror on the monitor: made from the layers of the game, without the SteamVR menu and the room boundary.
- Sound: when SteamVR does not name the headset's devices, the game gets the default speakers and microphone of Windows.

Rules taken over from the original:

- From the creation of the first texture for the headset, the Windows clock runs with a precision of 1 ms. This is a system setting, not a pause in the game.
- A question about the state of the headset never waits. Only waiting for the next frame holds the game.
- The game is visible as soon as it has connected to VR.
- The statistics begin with the newest frame, and every question returns only new ones. A bad pointer gives an error code instead of closing the game.
- Frame index 0 means the next frame. Otherwise the number from the game is only a label: it can repeat, go back or jump, so no size, counter or waiting time depends on it.
- The description of the last error is separate for every thread.

Examples of solutions for all games in place of exceptions for single ones:

| Known problem | Solution | Cause |
|---|---|---|
| Ultrawings looks for the word "Oculus" in the name of the headset | The fixed name of the Rift | known |
| Stormland computes depth wrongly when the eyes have different fields of view | Always mirrored fields | known |
| Echo VR and Lone Echo ask about the picture too early | The complete data is ready before the game gets the session | known |
| Defense Grid 2 does not give the size of the picture | Like the original: an empty size shows nothing, and the log records it | not established |
| Dance Central VR closes when it asks for statistics | The number of statistics comes from our queue (0–5), never from the frame number given by the game | probable: the frame number goes back after the loading screen |
| AirMech: Command loses the synchronization of its threads | Frame pacing and clock precision as in the original | not established, because we do not have this game; possibly another frame pacing or a Windows clock without the 1 ms precision |

## Test game

This is a separate program in the same repository. It uses all public LibOVR functions that OxiVR supports.

- Rooms: picture and layers, tracking, controllers and gamepad, vibration, sound, room boundary, failures. Each shows what should happen and what did.
- The automatic mode runs the tests without a player and writes a report with three results: works, does not work, needs a person to judge.
- The measuring mode runs on Meta's software. It records returned values, the order of events and times, and the report of OxiVR is compared with them.
- The graphics API and the API version that the game claims to have can be chosen.
- [test-coverage.md](test-coverage.md) lists the kinds of behaviour that a game sees through LibOVR calls, with the tests for each, and says what no test checks. The installer and the window have their own tests.

The test game does not replace trials with real games.

## Migrator

This is a page in the OxiVR window. It opens by itself only once, when OxiVR finds Revive, Revived or entries left by them. First it shows the list of changes and waits for consent.

After consent it does the following in order:

1. It removes the `hook.cmd` entries. Windows then asks for administrator rights. This is the only such question, and without `hook.cmd` entries there is none at all. A refusal leaves everything as it was.
2. It adds the games that have a desktop shortcut to Revive to the list. It takes the name from the shortcut. It skips games that are already on the list, are not on the disk or are 32-bit.
3. It removes the Revive entries from SteamVR's list. SteamVR may start for a moment while this happens.
4. It offers to uninstall Revive or Revived, if Windows knows its uninstaller.

Rules:

- It changes only what it has shown, and checks it once more right before the change.
- An interrupted move can be retried. The second attempt does only what is left.
- A game known only from a `hook.cmd` entry has no path stored anywhere. The page shows its entry with the name, and the player adds the game.
- When OxiVR runs with administrator rights and there are entries to remove from SteamVR, the move does not begin. The page then asks the player to start the window normally.
- OxiVR does not bring removed entries back, not even when it is uninstalled. It says so before consent.
- It does not take over colours, the OpenXR/OpenVR choice, configured paths or arguments from shortcuts. OxiVR finds Meta's libraries by itself.
- It does not touch desktop shortcuts, settings, logs or files of Revive and Revived.

## Requirements

- Windows 11, 64-bit. On an older or a 32-bit system the installer refuses. It also refuses when it was started as administrator. Everything else that is missing is shown only by the window.
- An OpenXR runtime that supports your headset and controllers. Most of our trials are on SteamVR, from version 2.17. Games in the SteamVR library need SteamVR.
- Purchased games. Meta's PC app is needed to install them, and by games that check the signature of its file or ask its service about the purchase.

## Out of scope

- Bypassing copy protection, purchase checks and anti-cheat protection. A game that blocks the library swap goes on the [list of unsupported games](unsupported-games.md). The list is a document, and the program does not read it. When the swap fails, the player sees a message or an error on the card in the window, also when the game is started only by its starter program. In that second case the game may keep running without the swap.
- 32-bit games, OpenVR as a second way to the headset, Windows Mixed Reality, the Oculus Remote.
- Games for standalone Quest headsets and SteamVR games.
- Repairing games that also break on Meta's software.
- Compatibility with files and parameters of Revive or Revived outside the migrator.

## Options considered

| Option | Advantage | Drawback |
|---|---|---|
| **From scratch in Rust, OpenXR only (chosen)** | One library to check, ordinary code without memory errors | Fewer games work at first than in Revived |
| From scratch, OpenXR and OpenVR | A second way when a game does not work through OpenXR | Almost everything is built and tested twice |
| Continue Revived | The fastest result | Two libraries and exceptions for games remain |

The user chose to write from scratch, no support for old hardware and settings, no exceptions for games, and the name OxiVR. Rust was allowed by the user and proposed by the agent. The agent also proposed having no tab in the headset, presenting a Rift CV1 and leaving out 32-bit games.

## Law

- The repository contains no code or files of Meta's SDK. Its license allows use with approved hardware and software, unless the documentation permits more. We write the definitions of functions and structures ourselves.
- We analyse Meta's library only as far as compatibility needs it. The repository gets descriptions of the behaviour in our own words, without Meta's code or files. EU law allows this under the conditions of [Article 6 of Directive 2009/24/EC](https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX:32009L0024). It is worth confirming this with a lawyer before publication.
- The code is not copied from Revive. Should any part carry over, the notice of the MIT license stays with it.

## When the project counts as successful

- The test game passes all automatic tests in every supported graphics API.
- In version 1.0 the games on the agreed list work at least as well as in Revived through OpenVR. "Works" means: it starts, has a correct picture in both eyes, input and sound, and runs for 30 minutes without closing. A game whose fault has an unknown cause goes on a public list and does not hold up the release.
- The code has no condition that depends on the name of a game, and pauses come only from the API.
- After uninstalling there are no traces of OxiVR in the system. The exceptions are the player's data, when they decide to keep it, and one path in SteamVR's list, when SteamVR was not running. SteamVR removes that path at its next start.

## Risks

- The analysis of Meta's library gave rules, but not all timings. Only real hardware can show the moment when the visibility of a game changes, the pose of the head after tracking is lost, and the vibration limit of 2.5 s. The cause in Dance Central VR is probable, but only running the game will confirm it. The cause in AirMech is unknown.
- A person with Windows and a headset has to check the picture, the vibration and real games.
- It is not known yet whether the automatic tests can run on GitHub with a simulated headset.
- An antivirus program may block the library swap when a game starts.
- It is not known which OpenXR extensions SteamVR offers. Depth, sound and statistics depend on them. The limit of 2.17 is an assumed minimum, so that older releases need no support.

## Open points

1. The list of real games to check and the people who have them.
2. The license of OxiVR: decided, MIT.

## Left to the implementer

The structure of the code, the Rust libraries, the look of the window, the format of the log and the report, the way the library is swapped in memory, the order of the work.
