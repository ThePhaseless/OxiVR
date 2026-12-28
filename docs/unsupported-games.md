# Unsupported games

OxiVR only works when its library can get into the game that is being started. Some games do not allow that, for example those with anti-cheat protection. This list says which games are not worth trying for now.

OxiVR never bypasses a game's protection.

## The list

The list is empty so far.

| Game | Version | What happens | Date | Evidence |
|---|---|---|---|---|

## When a game goes on the list

All three conditions must hold:

1. Started through OxiVR, the game does not start or closes by itself, on two different computers.
2. The same game starts normally on Meta's software.
3. The OxiVR log shows that OxiVR could not get into the game, or that the game ended right after it got in. A message from the game itself also counts as evidence.

A game leaves the list when a newer version of it works with OxiVR.

## What the program does

OxiVR does not read this list and does not check the names of games. It tries to start every game the same way. When it cannot get into one, it says so on the game's card in the window and writes the reason to the log. A game started from the SteamVR library has no open card, so a message appears on the desktop instead.

- If OxiVR cannot get into the first program of the game, the game does not start. The card or the message gives the reason.
- If it gets into a small starter program but not into the game behind it, the game keeps running without OxiVR. The card or the message says so at once. You can close the game's window, and you can also kill the game from the card.
- A game may also accept OxiVR and then close by itself before it shows the first picture in the headset. The card then shows an error, the step where the game stopped and the end of the log. The exception is a game that had a window and ended with code 0: OxiVR takes it that the player closed it.
- When the same thing happens to a game started from the SteamVR library, there is no message. Only the exit code is left in the log.

An antivirus program that blocks the library swap looks the same. In that case the game is not at fault and does not go on the list.

## How to report a game

Open an issue in the OxiVR repository on GitHub. Give the name and version of the game, describe what happens and attach the logs from the folder `%LOCALAPPDATA%\OxiVR\logs`. Read them before you send them, because they contain paths from your computer.
