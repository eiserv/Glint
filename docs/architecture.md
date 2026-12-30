# Architecture

## Principle

Enhance the appearance, preserve the behavior. Windows and the active application stay in charge of the pointer position, of all input and of every cursor state. Only the keep awake mode creates input, and only if it was turned on and nobody is there. If Glint draws slowly, fails or disappears, the mouse works exactly as before.

## Programs

| Program | Role | Lifetime |
| --- | --- | --- |
| `glint.exe` | Engine: cursors, overlay, caret, tray icon | Runs in the background |
| `glint.exe --guard <pid>` | Waits for the engine to end and restores the cursors after a crash | As long as the engine |
| `glint-settings.exe` | Settings window with live preview | Only while it is open |
| `glint-setup.exe` | Installer. A copy of it stays installed, updates and uninstalls | On demand |

The settings are a separate program, so their memory is only in use while the window is open and a problem in them cannot affect the pointer. They write `config.json` and post a window message, the engine reads the file again.

## Crates

```
glint-core       rules without Windows: configuration, formats, designs, motion
  glint-platform   cursors, files, registry, messages
  glint-render     Direct3D 11 renderer and the effects shared by desktop and preview
    glint            engine
    glint-settings   settings window
    glint-setup      installer (uses only glint-platform)
```

## Threads of the engine

- **Main**: hidden window for the tray icon, the shortcut and system messages. Decides which profile applies and whether effects are paused, and publishes that as one immutable state.
- **Pointer**: owns the overlay. Sleeps until raw input, a caret event or a new state arrives, then draws one frame per compositor tick until nothing moves. Raw input is only registered while the thread sleeps or click animations need it, because each frame reads the position anyway.
- **Caret**: receives accessibility events of the foreground process. Its COM calls can block on a hanging application, which is why it is separate from drawing. It sleeps while a game is in the foreground.

## One frame

1. Read position, visibility and image of the current cursor with `GetCursorInfo`.
2. Add the position to the trail, smooth the path and turn it into weighted copies of the cursor.
3. Add up the copies in a 16 bit float target, then convert the sum to a premultiplied color with a little noise against banding.
4. Draw into a DirectComposition surface that is just large enough and commit pixels and position together.

The blur is an integral over the path, so its density does not depend on the frame rate or on the sampling density. Each copy stands in the middle of its piece of the path, and their distance follows the size of the cursor: 1 to 3 pixels for the diffused styles, 1 to 2 for the sharp ones.

## Decisions

**Rust with the Windows API.** Small static programs without a runtime, and memory safety for a process that runs all day and reads foreign files. Direct dependencies are the Windows bindings, `serde` for the configuration and `miniz_oxide` for archives and the installer. HTTPS and checksums come from Windows.

**Direct3D 11 with DirectComposition.** A measured comparison came before the choice. A layered window drawn by the CPU needs even less memory, but its cost grows with resolution, scaling and trail length. The Direct3D route needs about 11 MB and stays cheap in every situation. A full screen swap chain was rejected because it costs memory for every pixel of every display.

**The GPU of the main display draws.** Any other one, even a more economical one, needs a copy of each picture for the display, and the GPU of the display is awake anyway. If another one takes over, for example at a docking station, Glint follows. After five minutes of rest it lets go of the GPU, because some drivers keep a thread busy. The window stays, and the next movement opens the GPU again. The settings window keeps the most economical one.

**The native cursor remains.** Hiding it and drawing an own pointer would add at least one frame of latency and would leave people without a pointer after a failure. The blur sits behind the native cursor, where a frame of delay is not visible. The shake effect enlarges the native cursor itself for the same reason.

**`SetSystemCursor` instead of cursor settings.** The registry is never changed, therefore `SPI_SETCURSORS` always brings back exactly what the user has configured, and so does signing out.

**Raw input instead of a hook.** A low level mouse hook sits in the input path and can delay every event of the system. Raw input is a copy. Glint uses it as a wake-up call and for click animations. It is not free either: at 1000 reports per second the messages cost more than the drawing, so the registration ends with the first frame of a movement.

**Accessibility events for the caret.** They are delivered into the process of Glint and need no code in other applications. The front of the smear is attached to the caret of the application, which is already at its destination, so typing is never delayed.

**Games pause the effects only without a pointer.** Without a topmost window in the way, Windows can hand the pictures of a game directly to the display. A game that hides the pointer shows no effects anyway, so it gets this advantage. While a game is in the foreground, the main thread looks at it every two seconds, because nothing announces that a pointer appears or disappears.

**Games are recognized by their window.** Confining the pointer proves a game, but Windows drops the limits as soon as another window appears, and many games do not set them again at once. The proof is therefore kept for the window, and `glint_core::games` knows the window classes of common engines and the folders of game libraries. Glint reads nothing from the process of a game, which its cheat protection could take for an attack.

**A click that cannot hit anything.** Keep awake uses `SetThreadExecutionState` for the computer and the display. Chat applications look at the time of the last input instead, so it also moves the pointer 12 pixels and back, and clicks if that is turned on. No rule could tell a harmless place on the screen from a dangerous one, so Glint brings its own: a tiny, practically invisible window below the pointer. The click only happens if

1. nobody used the mouse or keyboard since the pointer went there,
2. there is no game, full screen window, open menu, drag or held button, and no window has captured the mouse,
3. Windows confirms with `WindowFromPoint` that the position belongs to the window of Glint.

Moving there, pressing, releasing and moving back is one `SendInput` call, and Windows never mixes other input into one. If the window does not report the click afterwards, there are no more clicks. The mode pauses on the lock screen and with the battery saver.

**Own UI toolkit.** WinUI needs a separate runtime and more than 100 MB of memory. The window uses Direct2D and about two dozen controls in immediate mode. The price is that screen readers cannot read it yet, see `compatibility.md`.

**Own installer.** It installs per user, needs no administrator rights and no additional tool to build, and shares the code that restores cursors.

**Updates by the installer.** The engine starts the installed `glint-setup.exe --update` at most once a day, together with a change of the foreground window, so no timer wakes the computer. The network code is therefore never loaded into the engine. The updater accepts only a newer version from this repository whose SHA-256 checksum matches, and then runs its installer silently. It waits for another day while effects are paused, a game runs or the settings are open. A failed update starts the installed version again. The checksum protects against damaged downloads, not against a compromised GitHub account. That needs signed programs, see `releasing.md`.

## Data

Everything is below `%APPDATA%\Glint`:

- `config.json`: settings, written atomically. A damaged file is kept as `config.damaged.json`.
- `packs/<id>/`: imported cursors with a `pack.json`.
- `update-check`: time of the last search for an update.
- `glint.log`: errors of Glint itself, limited to 64 KB.

Profiles are exported as a single `.glintprofile` file (JSON) that includes imported cursors.
