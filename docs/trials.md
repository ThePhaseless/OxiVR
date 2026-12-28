# Trials

GitHub Actions cannot check everything. These trials need a person, a headset or a real graphics card.

| Trial | Time |
|---|---|
| [Installer](#installer-trial) | about 15 minutes |
| [Game list](#game-list-trial) | about 20 minutes |
| [Window](#window-trial) | about 45 minutes |
| [Headset](#headset-trial) | about 45 minutes for points 3 and 8–10 |
| [Graphics APIs](#graphics-api-trial) | about 15 minutes |
| [Status changes](#status-change-trial) | about 15 minutes for points 1–6 |
| [Comparison with Meta's library](#comparison-with-metas-library) | needs a Meta headset |

## Installer trial

This trial checks milestone 7. It is best done on a computer with Revive or Revived. Before every uninstallation, copy the folder `%LOCALAPPDATA%\OxiVR\logs`, because the uninstaller deletes it.

1. Download `OxiVR-Setup.exe` and install OxiVR. If you have a second disk, choose a folder on it with **Change…**. Write down exactly what SmartScreen showed.
2. If you have Revive or Revived, click **Move**. Note which program Windows asks about. Check the game list, then click **Uninstall Revive** or **Uninstall Revived**.
3. Start SteamVR and one game in the headset.
4. While the game is running, start the installer again. It should ask you to close OxiVR and your games. Close them and click **Try again**: the installation should finish.
5. Uninstall OxiVR while SteamVR is running. Close SteamVR and start it again. There must be no OxiVR entries in its library. Also look for `oxivr.*` files in SteamVR's folder `config\vrappconfig`, usually `C:\Program Files (x86)\Steam\config\vrappconfig`, and note whether any came back.
6. Install OxiVR once more, start SteamVR, wait for the games in its library and close it. Uninstall OxiVR while SteamVR is off, then repeat the check from point 5.

Send back your notes and the copied logs.

## Game list trial

This trial checks milestone 6 with the real SteamVR and real games. You need Meta's app and at least one game from its library.

1. With SteamVR off, install OxiVR and leave its window open. Then start SteamVR. The games should appear in its library without a single click. Note which ones have a wrong name and whether the covers are visible.
2. Start one game from the SteamVR library and another from the window. In the file `logs\vrserver.txt` in the Steam folder, both should have a key that begins with `oxivr.game.`
3. Click a game in the window twice quickly, then start it once more from the SteamVR library. One copy should be running.
4. Start a game that does not use LibOVR, if you have one.
5. Rename the `.exe` file of a game and start the game from the SteamVR library. There should be a message on the desktop. Start it from the window too: the card should give the reason, without a separate message. Restore the name and start the game again. SteamVR must not claim that the game is already running.
6. Leave the game through the SteamVR menu and note whether SteamVR closed as well.
7. Open the list of runtimes in the title bar and stop Meta's service (`OVRService`). The row about Meta should change. Then start the service again.
8. Close the window, install or remove a game in Meta's app and start SteamVR anew. The list in its library should be up to date.

Send back the folder `%LOCALAPPDATA%\OxiVR\logs`, your notes and a description of what was different.

## Window trial

This trial checks what GitHub Actions cannot show. You need Windows 11, a headset and at least two OpenXR runtimes, ideally SteamVR, Virtual Desktop and Meta's software.

1. Install OxiVR and open the window in the light and in the dark theme of Windows. The wallpaper should show through the background of the window. Also switch Windows to high contrast.
2. Click a cover and go back to the shelf. The cover should grow smoothly out of its tile and return to it.
3. Add a game. A band of light should run over the empty tile. Click **Kill** in a running game: the button should turn red and pulse, and the game should go on until the second click.
4. Go through the window with the keyboard only and with Narrator. Narrator should read the names of games, the buttons and the steps of a start.
5. Start the same game on every runtime. If it does not get to the end, note the step where it stops.
6. With the window in front, unplug the headset and plug it in again. The icon should change within a dozen seconds or so. Close the runtime's program: the icon should turn pale, and OxiVR must not start the program by itself while you start no game.
7. Start a VR game from Steam that is not on the OxiVR list. Play for a few minutes with the OxiVR window in the background and then a few minutes with it in front. Nothing may interrupt the game.
8. Start a game in which VR is an extra, with the headset unplugged. On SteamVR, click **Play without headset**. Play on the monitor and close it. The card must not show an error.
9. If you have a game built with SDK 1.64, start it on a computer without Meta's software.
10. Set SteamVR as the runtime and check how a start waits for the headset. SteamVR must stay open until you close it yourself, and it must show no error window and no repeated notification while the headset is off.
    - Close SteamVR, switch the headset off and click a game. SteamVR should start normally, and the ring should be around the headset. Switch the headset on: the game should start by itself. Note how many seconds after the connection.
    - Close the game and start it again with the headset connected. The card should look like an ordinary start, with no ring around the headset and no **Play without headset** flashing up. Note how long the first step takes.
    - Close the game, switch the headset off, leave SteamVR on and start the game. Note how long it takes until the ring is around the headset; it can be there at once when the headset icon already has its warning mark. Try **Kill** during that wait.
    - Close SteamVR and start the game with the headset off, so that OxiVR starts SteamVR. Once SteamVR is up, close it while the start waits. The card must say within seconds that the headset is not connected.
    - Repeat the first check with Steam closed as well.

Send back the folder `%LOCALAPPDATA%\OxiVR\logs`, your notes and pictures of anything that looks wrong.

## Headset trial

You need Windows 11, any headset, and SteamVR set as the OpenXR runtime. The part from milestone 3 is points 3 and 8–10.

1. [Install OxiVR](guide.md#installing) and start SteamVR. Enter the commands in PowerShell without administrator rights, in the program's folder. By default it is here; if you chose another one during the installation, use its path:

```powershell
cd "$env:LOCALAPPDATA\Programs\OxiVR"
```

The reports and `mirror.bmp` are saved in this folder. Delete them yourself after sending them, because uninstalling removes only the files that it installed.

2. If you do not have Meta's app, leave `--check-signature` out of the commands below. The swap does not need Meta's file.

3. Put the headset on and run the main test. Do not take it off before the test ends, because some checks wait for controller data, and a headset that is not worn gives none.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite core --minor 64 --check-signature --report core.json
```

4. Without taking the headset off, run the test of a game that sends frames only while it is visible and the headset is worn. It ends by itself after 10 seconds, so `"ended_by": "time_limit"` in the report is correct here.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite visible-gated --minor 64 --check-signature --report visible.json
```

5. Run the scene. Ctrl+C ends it.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --scene
```

6. Put the headset down so that it lies still and run the picture test:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --minor 64 --report picture.json
```

7. Run the room with layers. The program prints what should be visible. After 300 frames it saves the file `mirror.bmp` in the current folder. Ctrl+C ends the room.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room
```

8. Run the room with controls and check it against the list below. The report prints the names of the speakers and the microphone.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --play
```

9. Play Dance Central VR for 30 minutes, started with `oxivr-launch.exe`. The game should start and run without a crash, with sound, hands, menus and vibration.

10. Close SteamVR completely and repeat the command from point 8, so that the game itself starts SteamVR. Then close the game's window. `oxivr-launch.exe` should end at once, and SteamVR should go on running. In the log of the test game the programs of the OpenXR runtime are marked as "left alone". No log may have the name of a SteamVR program. This needs a headset on a cable. SteamVR refuses a program that starts it while a wireless headset is not connected.

In the scene, check that:

- the floor stands still when you move your head;
- the cubes follow your hands;
- each eye sees a different mark in the corner;
- the picture and the hands come back after you open the SteamVR menu and after you take the headset off for a minute.

In the room, check that:

- the floor and the pillar stand still and are as sharp as in the scene;
- the pillar hides a part of the test chart;
- lines 2 pixels wide can be told apart on the chart, and its half-transparent edge has no dark outline;
- the striped cylinder on the right bends around you;
- the colours of the cube are on the sides that the program printed;
- the arrow points up;
- the small panel stays in the bottom right corner when you move your head;
- `mirror.bmp` shows both eyes, not upside down and without bars at the sides.

In the room with controls, check that:

- the rays point where your hands do, and the cubes lie in your hands;
- every button, touch, trigger and stick lights its own field;
- the trigger under the index finger starts vibration, and releasing it ends it;
- the side button gives three separate short pulses;
- A or X plays a sound in the headset;
- B or Y puts you in the middle, facing forward, and recentering the view in SteamVR does the same;
- the posts stand on the edge of the play area;
- the room copes with one controller being switched off and on again;
- the fields of the Xbox gamepad light up when you use it, and one press of A on the gamepad starts vibration for about 2.5 s.

During the room with layers, note the GPU time and the number of dropped frames at the normal refresh rate from SteamVR's frame graph.

In the reports from points 3, 4 and 6 no test may have the result `fail` or `needs_human`. The `audio` sample in `core.json` should name the headset or the default sound devices of Windows. Also compare `refresh_rate` in the report `core.json` with the refresh rate in the SteamVR settings.

Send back `core.json`, `visible.json`, `picture.json`, `mirror.bmp`, the folder `%LOCALAPPDATA%\OxiVR\logs`, the numbers you noted and a description of what you saw in the scene and in both rooms. In the log, the lines about connected controllers, sound devices and started programs matter.

## Graphics API trial

This trial checks the test game in Direct3D 12, OpenGL and Vulkan on a real graphics card. Prepare as in points 1 and 2 of the [headset trial](#headset-trial).

1. Run the room in Direct3D 11, to have a picture to compare with. Note the GPU time from SteamVR's frame graph. Ctrl+C ends every room.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics d3d11
```

2. Direct3D 12: put the headset down so that it lies still and run the picture test, then the room.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics d3d12 --report d3d12.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics d3d12
```

3. OpenGL, the same way:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics opengl --report opengl.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics opengl
```

4. Vulkan, the same way:

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --auto --suite picture --graphics vulkan --report vulkan.json
```

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --room --graphics vulkan
```

In every room from points 2–4, check that:

- it looks the same as in Direct3D 11;
- nothing flickers, tears or lags;
- there are no coloured squares anywhere;
- `mirror.bmp` is not upside down. Every room writes this file anew, so look at it before you run the next one.

Note the GPU time of every room, as in point 1.

After the OpenGL trial and after the Vulkan trial, open the newest log of the test game in the folder `%LOCALAPPDATA%\OxiVR\logs` and find the line about sharing textures. For Vulkan it begins with `Vulkan` instead of `OpenGL`:

| Line in the log | What it means |
|---|---|
| `OpenGL shares textures with Direct3D 11` and no line with `goes through memory` | Good: the picture stays on the card. |
| `OpenGL cannot share a texture (...), so its picture goes through memory` | One kind of texture takes the slower way, through the computer's memory. Worth reporting. |
| `OpenGL cannot share textures (...), so every picture goes through memory` | All textures take the slower way. Worth reporting. |

The text in brackets gives the reason. Direct3D 12 always shares textures, so it has no such line.

In the reports no test may have the result `fail`. Test names that end in `is refused` are fine: they name formats that the card does not have in that API, for example D24S8 in Vulkan on AMD cards.

Send back `d3d12.json`, `opengl.json`, `vulkan.json`, the times you noted, the folder `%LOCALAPPDATA%\OxiVR\logs` and a description of what you saw.

## Status change trial

This trial checks milestone 5 on a headset. Prepare as in points 1 and 2 of the [headset trial](#headset-trial).

1. Run the room with controls. Take the headset off for a minute and put it back on. The picture, the hands and your place in the room should be the same as before.

```powershell
.\oxivr-launch.exe .\oxivr-testgame.exe --play
```

2. Open and close the SteamVR menu. The hands should disappear and come back.
3. If the headset allows it, change the eye distance and the refresh rate. The picture should still look right.
4. Close SteamVR while the room is running. The program should end by itself or say what it lost. It must not hang. Then start SteamVR and the room again.
5. Repeat point 4 in a real game.
6. Send back the folder `%LOCALAPPDATA%\OxiVR\logs` and a description of what you saw.

## Comparison with Meta's library

The test game can record how a library answers all questions of the `core` set. You need a Meta headset with its software, and unknown sources allowed in Meta's app. No other VR program may be running. The measurement skips anything that would change your settings or close Meta's library.

1. Measure Meta's library. Without `oxivr-launch.exe` the test game finds it by itself.

```powershell
foreach ($minor in 3,16,24,37,64) { .\oxivr-testgame.exe --measure "meta-$minor.txt" --minor $minor }
```

2. Measure OxiVR the same way:

```powershell
foreach ($minor in 3,16,24,37,64) { .\oxivr-launch.exe .\oxivr-testgame.exe --measure "oxivr-$minor.txt" --minor $minor }
```

3. Compare the files of the same version:

```powershell
Compare-Object (Get-Content oxivr-64.txt) (Get-Content meta-64.txt)
```

The first line of a file gives the version of the library. Only differences above the heading `# values` can be faults. Some of them are intended and described in [differences.md](differences.md). Below it are values, for example poses and times, which are compared by eye. The files contain only the answers of the library, without paths and names of sound devices.

The option `--library` names another library file, and the option `--graphics` another graphics API.
