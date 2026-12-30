# Compatibility and limits

Glint supports Windows 10 version 1809 and later on x64. It is developed on Windows 11.

## Pointer

| Situation | Behavior |
| --- | --- |
| Applications with their own cursors | The blur uses the image of whatever cursor is shown. Design and shake effect only apply to the Windows cursor types. |
| Cursors that invert the screen, such as the classic text cursor | An overlay cannot invert what is below it. The blur uses a neutral gray. |
| Animated cursors | The native cursor stays animated, the blur uses its first frame. |
| Start menu, taskbar flyouts, notifications | Windows places them above all normal windows. The blur is covered there, the cursor design still applies. |
| Sign-in screen, lock screen and administrator prompts | Windows shows them on a separate desktop that no application can draw on. |
| Applications running as administrator | Windows does not report their mouse input to normal programs. Unless Glint runs as administrator too, it checks the position 25 times per second there until it moves, so the blur can start slightly later. Click animations do not work. |
| Games played with the pointer, such as strategy and building games | Effects stay. Exclusive full screen is always a game. A window that covers the display is one if it belongs to a known game engine, lies in a folder such as `steamapps` or `Epic Games`, hides the pointer, or has ever confined it. |
| Games that hide the pointer to look around | Effects pause after two to four seconds, so a short turn of the camera changes nothing, and return within two seconds after the pointer is back. |
| Games that draw their own pointer | No effects, because Windows only knows a hidden pointer. |
| Real exclusive full screen | Windows shows no other window above it, so effects are invisible. That is rare since Windows 10, which turns it into borderless full screen unless the full screen optimizations of a game are off. |
| A game that is not recognized | Counts as any other full screen application. Add the rule "Always show effects" or "Pause effects" for it. |
| Hidden pointer | Nothing is drawn, for example while a video plays or a game uses the mouse to look around. |
| Touch and pen | Windows hides the pointer, so there is no effect. |
| Remote desktop | Depends on the client. Some draw the cursor locally and show the blur with a delay. |
| Screen recordings | Effects are visible in recordings unless "Hide effects in recordings" is on. |

### Displays

Several displays, negative coordinates and different refresh rates are supported. Each frame follows the refresh rate of the display the pointer is on. When the pointer enters a display with another scaling, Glint renders its cursors again at the right size. This mixed scaling path is implemented but has not been verified on real hardware yet.

## Text cursor

The position of the caret has to come from the application.

| Application | Support |
| --- | --- |
| Classic Windows text fields | Yes |
| Chromium and Electron: Chrome, Edge, VS Code, many chat applications | Yes |
| Applications that only offer UI Automation, such as Windows Terminal | With "Extended app support" |
| Applications that draw their own caret and tell nobody | No. There is no animation and no side effect. |
| Full screen games | No. They draw their own caret, so Glint does not ask them. |

Extended support is off by default. Asking through UI Automation makes some browsers and editors build additional accessibility data, which costs them memory and time.

The automatic color looks at 12 by 12 pixels next to the caret to decide whether the text field is light or dark. Only this one answer is kept.

## Keep awake

| Situation | Behavior |
| --- | --- |
| Games, full screen videos and presentations | The computer stays awake, but there is no input |
| Open menus, dragging, a held button or modifier key | This round is skipped |
| Locked computer, battery saver | The mode pauses |
| An application running as administrator is in the foreground | Windows rejects the input, only the computer stays awake |
| Another window covers the pad | The pointer moves, but there is no click |

A click can close popups that react to clicks anywhere, without triggering anything in them.

## Settings window

Keyboard operation, visible focus and the high contrast colors of Windows are supported. Screen readers cannot read the window yet because it does not implement a UI Automation provider.

## Restoring the Windows cursors

- Quit Glint, or run `glint.exe --restore`.
- After a crash the guard process restores them on its own.
- If both processes were ended at the same moment, sign out or start and quit Glint once. Your cursor settings in Windows are never changed.

## Undocumented functions

One: an export of `uxtheme.dll` that lets the tray menu follow dark mode. It is looked up at run time, and the menu stays light if it is missing.
