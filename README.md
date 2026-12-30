<div align="center">

<img src="assets/icon.png" width="104" alt="Glint logo">

# Glint

**Smooth motion blur and modern designs for your Windows cursor.**

[![CI](https://github.com/eiserv/Glint/actions/workflows/ci.yml/badge.svg)](https://github.com/eiserv/Glint/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/eiserv/Glint?color=6EA0FF)](https://github.com/eiserv/Glint/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-7C5CFF)](LICENSE)

[**Download**](https://github.com/eiserv/Glint/releases/latest/download/glint-setup.exe) · [Compatibility](docs/compatibility.md) · [Contributing](CONTRIBUTING.md)

<img src="docs/images/motion.png" alt="Motion settings with a live preview of the blur">

</div>

Glint changes how your cursor looks, never how it works. The native pointer stays in charge and Glint draws behind it, so clicks, gestures and games behave exactly as before, without added latency.

## Features

- **Motion blur** in seven styles that follows the real speed and direction of the pointer, in the colors of the cursor, a color of your own or a gradient
- **Kinetic text cursor** with a trail that stretches, bends and snaps back while you type
- **Sixteen built-in designs** in three collections, sharp at every size, plus every cursor scheme of Windows
- **Your own cursors** from `.cur`, `.ani`, `.inf` or zip files
- **Profiles** per application and separate settings per cursor type
- **Extras** when you want them: shake to find, a shortcut that points to the pointer, three click animations, sparks, glow
- **Keep awake** on request: the computer stays on and you stay present, with clicks that can never hit another window
- **Considerate**: stays in games that are played with the pointer, pauses in all others, saves power, follows your theme and updates itself

## Seven kinds of blur

<div align="center">
<img src="docs/images/styles.png" width="720" alt="Silk, Shutter, Comet, Ink, Mist, Frame blend and Echo">
</div>

## Cursors and text

| Designs | Text cursor |
| :---: | :---: |
| <img src="docs/images/cursors.png" alt="Cursor designs"> | <img src="docs/images/text-cursor.png" alt="Text cursor settings with a live preview of the trail"> |

<div align="center">
<img src="docs/images/designs.png" width="720" alt="All built-in designs with every cursor type on light and dark backgrounds">
</div>

## Install

Run [`glint-setup.exe`](https://github.com/eiserv/Glint/releases/latest/download/glint-setup.exe). It needs Windows 10 (1809) or later on x64 and no administrator rights. Glint then lives next to the clock, and <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>G</kbd> pauses all effects.

Windows may ask for a confirmation because the programs are not signed yet. Your original cursors return when you quit or uninstall Glint, and also after a crash.

## Light by design

| Memory | At rest | Moving at 150 Hz | Installer |
| :---: | :---: | :---: | :---: |
| 19 to 26 MB | 0% CPU | 3 to 6% of one core | 1.5 MB |

[How this was measured](docs/performance.md)

## Privacy

No telemetry and no account. The only connection is a daily look at GitHub for a new version, which you can turn off. Glint never records what you type.

## Development

```powershell
./build.ps1            # check and test
./build.ps1 -Package   # also create the installer in dist
```

[Architecture](docs/architecture.md) · [Guidelines](AGENTS.md) · [Security](SECURITY.md)

## License

[MIT](LICENSE). The text cursor is inspired by [smear-cursor.nvim](https://github.com/sphamba/smear-cursor.nvim).
