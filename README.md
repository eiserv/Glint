<p align="center"><img src="assets/icon.png" width="96" alt=""></p>
<h1 align="center">Glint</h1>
<p align="center">Smooth motion blur and modern designs for the Windows mouse pointer and text cursor.</p>

![Settings window](docs/images/settings-dark.png)

Glint changes how your cursor looks, never how it works. The native pointer stays in place and Glint draws behind it. Clicks, drag and drop, selections, gestures and games behave exactly as before, without added latency.

## Features

- **Motion blur** that follows the real speed and direction of the pointer, in five styles
- **Text cursor** with a kinetic trail that stretches, bends and snaps back while you type and navigate, inspired by [smear-cursor.nvim](https://github.com/sphamba/smear-cursor.nvim)
- **Seven built-in designs**, drawn sharply at every size, plus all cursor schemes of Windows
- **Import** of `.cur` and `.ani` files and of complete packs as zip archive, folder or `.inf`
- **Profiles** with separate designs and blur per cursor type, switched automatically per application
- **Optional effects**: shake to find, click rings, glow
- **Considerate**: pauses in games, saves power, follows light mode, dark mode, accent color and the animation setting of Windows

### Blur styles

From top to bottom: Silk (default), Shutter, Comet, Frame blend, Echo.

![Blur styles](docs/images/styles.png)

### Text cursor

A word jump, a jump across the line and a change of direction, 16 ms between rows.

![Text cursor](docs/images/caret.png)

## Installation

Download `glint-setup.exe` from the [releases](https://github.com/eiserv/Glint/releases) and run it. It installs for your user account and needs no administrator rights. Glint then lives in the notification area next to the clock. `Ctrl + Alt + Shift + G` pauses all effects.

The programs are not signed yet, so Windows may ask for a confirmation. Windows 10 version 1809 or later on x64 is required.

To remove Glint, use **Settings > Apps > Installed apps**. Your Windows cursors come back when you quit or uninstall Glint and also after a crash. Glint never changes the cursor settings of Windows.

## Resource usage

| | Measured |
| --- | --- |
| Memory of the background process | 19 to 26 MB |
| Processor at rest | 0.00% |
| Processor while moving, 150 Hz | 3 to 6% of one core |
| Installer | 1.4 MB |

Details and how to repeat the measurement: [docs/performance.md](docs/performance.md).

## Privacy

No telemetry, no account, no network access. Glint does not record keystrokes and stores only its settings.

## Limits

Windows does not let any application draw over the Start menu, the lock screen or administrator prompts, and some programs do not reveal their text cursor. See [docs/compatibility.md](docs/compatibility.md) for the full list.

## Development

```powershell
./build.ps1            # check and test
./build.ps1 -Package   # also create the installer in dist
```

Start with [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/architecture.md](docs/architecture.md).

## License

[MIT](LICENSE)
