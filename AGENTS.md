# AGENTS.md

## What is this file?
This file gives a brief overview of the project and sets mandatory rules for agents working on it. If you are an agent reading this with a task in this repository, you confirm that you will adhere to the rules and guidelines described here.

## Project overview
Glint is a native Windows application that restyles the mouse pointer and the text caret and adds motion blur to both. It is a visual layer only: **enhance the appearance, preserve the behavior.** The repository is a Rust workspace without a UI framework. A small background process draws the effects, a separate program shows the settings, and a third one installs and removes both.

## Commands
Run from the repository root on Windows. Requires Rust (stable) and the Visual Studio C++ Build Tools with a Windows SDK.

| Command | Purpose |
| --- | --- |
| `./build.ps1` | Formatting, lints and all tests, the same checks as in CI |
| `./build.ps1 -Package` | The checks plus optimized programs, installer and checksums in `dist` |
| `cargo build --profile quick` | Optimized build without whole-program linking, for local iteration |
| `cargo test -p glint --test recovery -- --ignored --test-threads 1` | Starts the real engine, quits and kills it, checks that the Windows cursors return |
| `cargo test -p glint --test rest -- --ignored` | Starts the real engine and checks that nothing wakes it at rest |
| `cargo test -p glint --test awake -- --ignored` | Starts the real engine and checks that keep awake never clicks on another window |
| `cargo test -p glint --test games -- --ignored` | Starts the real engine next to a full screen window that acts like a game, and checks when the effects pause |
| `./scripts/test-install.ps1` | Installs, updates and removes the package from `dist` |
| `./scripts/test-update.ps1` | Lets an installed copy update itself from a local server. Both scripts refuse to run while Glint is installed, CI runs them on every push |
| `python scripts/readme-images.py` | Recreates the framed pictures of the README |
| `python scripts/third-party.py` | Recreates `THIRD-PARTY-LICENSES.md`, required after a change of dependencies |
| `cargo run --release -p glint-render --example bench` | CPU and GPU time per frame, with `-- economical` or `-- software` on another GPU |
| `cargo run --release -p glint --example drive -- 5` | CPU and memory of the running engine while the pointer moves by itself |
| `cargo run --release -p glint --example typing` | Pointer flicker and caret events while typing into a test field |
| `cargo run -p glint-render --example gallery -- <file.png>` | Picture of all blur styles |
| `cargo run -p glint-render --example effects -- <file.png>` | Film strip of the click animations, sparks, a gradient and the find effect |
| `cargo run -p glint-render --example caret -- <file.png>` | Film strip of the caret smear |
| `cargo run -p glint-core --example assets` | Regenerates the icon and the design overview in `assets` |

`GLINT_HOME` redirects all data of the programs to another folder and `GLINT_THEME=light` or `dark` overrides the theme of the settings window, `GLINT_ACCENT=6EA0FF` its accent color. Use them for tests, never the profile of the user.

## "Where do I find ...?"

| Topic | Location |
| --- | --- |
| Configuration schema, defaults and bounds | `crates/core/src/config.rs` |
| Cursor roles, their Windows ids and file name rules | `crates/core/src/role.rs` |
| Built-in designs and the shape rasterizer | `crates/core/src/designs.rs`, `raster.rs` |
| `.cur` and `.ani` reading and writing | `crates/core/src/curfile.rs` |
| Cursor packs (`.inf`, zip, folder) and profile files | `crates/core/src/pack.rs` |
| Blur styles, trail, path smoothing, prediction | `crates/core/src/motion.rs` |
| Kinetic caret smear | `crates/core/src/caret.rs` |
| Shake detection | `crates/core/src/shake.rs` |
| Replacing, capturing and restoring cursors | `crates/platform/src/cursors.rs` |
| Files below `%APPDATA%\Glint` | `crates/platform/src/store.rs` |
| Messages between the programs | `crates/platform/src/ipc.rs` |
| Shaders, scenes and render passes | `crates/render/src/shaders.hlsl`, `lib.rs` |
| Effects shared by desktop and preview | `crates/render/src/effects.rs` |
| Profile, pause and shortcut decisions, tray | `crates/app/src/engine.rs`, `tray.rs` |
| Drawing thread and frame pacing | `crates/app/src/pointer.rs` |
| Click-through overlay window | `crates/app/src/overlay.rs` |
| When keep awake acts, and its safe click | `crates/core/src/awake.rs`, `crates/app/src/awake.rs` |
| Finding the caret of other applications | `crates/app/src/caret.rs` |
| Restoring cursors after a crash | `crates/app/src/guard.rs` |
| Game, full screen, elevation and power detection | `crates/app/src/environment.rs`, window classes and folders of games in `crates/core/src/games.rs`, the decision to pause in `General::pauses` of `config.rs` |
| UI toolkit, pages, live preview | `crates/settings/src/ui.rs`, `pages.rs`, `preview.rs` |
| Installer and uninstaller | `crates/setup/src/main.rs` |
| Updates from GitHub | `crates/setup/src/update.rs`, started by `search_update` in `crates/app/src/engine.rs` |

## Documentation map

| Document | Read it when |
| --- | --- |
| `docs/architecture.md` | You change code: structure, threads, decisions and their reasons |
| `docs/compatibility.md` | You touch cursors, input, the overlay or the caret: known limits and fallbacks |
| `docs/performance.md` | You touch the drawing path: budgets, measurements and how to repeat them |
| `docs/releasing.md` | You prepare a release |
| `CONTRIBUTING.md`, `SECURITY.md` | You contribute or handle a report |

## Code conventions
- **Never touch input.** No hooks, no injected code, no synthetic events, no moved pointer. The single exception is the keep awake mode in `crates/app/src/awake.rs`: off by default, only while nobody is there, and it clicks on nothing but its own window. Keep it isolated and run the test `awake` after changes. Movement is observed through raw input after the fact, and the position always comes from Windows. Examples that move the pointer are test tools and never part of a shipped program.
- **The native cursor stays the real one.** Glint changes its image with `SetSystemCursor` and draws behind it. Never hide it and never draw a second pointer.
- **Never write the cursor settings in the registry.** This is what makes `SPI_SETCURSORS` a complete restoration at any time.
- Every way out restores the Windows cursors: quitting, signing out, a crash, an uninstall. Run the recovery test after changes to this area.
- The overlay window keeps its visibility while effects are enabled. Showing, hiding or reordering it makes Windows evaluate the pointer again, which causes flicker in text fields.
- Prefer documented Windows APIs. The single exception (dark popup menus in `tray.rs`) is isolated and optional. Discuss any further one first.
- `glint-core` stays free of Windows code. Logic that can be tested without a desktop belongs there.
- Anything visible goes through `effects.rs`, so the preview and the desktop never differ.
- An idle engine must not wake up. No timers and no polling unless a documented situation requires it, and then only while it lasts.
- Treat every imported file as hostile: check sizes and offsets, bound memory, never use names from an archive as paths.
- New configuration fields need a default, a bound in `sanitize`, and must keep older files loading.
- Every new dependency needs a reason that a few lines of code cannot replace.
- Colors come from `theme.rs`, controls from `ui.rs`. Check light and dark mode.

## Way of working
- **English only**, everywhere: code, identifiers, comments, documentation, commit messages, issues, pull requests, workflows, user interface and installer. No exceptions.
- Comments explain _why_, not _what_. Match the density of the surrounding code and keep them as short as possible while still containing all useful information.
- Prevent extensive use of em dashes in code and documentation.
- Reuse the existing controls of the UI toolkit. Extend one that almost fits before you write a new one.
- **Tests**: Tests help to secure the quality of the product, but they are also code that has to be maintained. Test rules, parsers, motion and recovery. Do not test incidental layout.
- **Source control**: Split work into small, comprehensible commits and use conventional commits, for example `feat(render): add a blur style` or `fix(caret): follow the caret in browsers`. The type decides the next version, see `docs/releasing.md`.
- **Clickable elements** show the hand cursor and can be reached with the keyboard. `Ui::clickable` takes care of both.
- **Descriptions in the UI**: Keep explanations out of the interface. Labels are short, and settings that need an explanation get a question mark next to the label that shows it as a tooltip.
- **Defaults**: Enable an effect by default only if most people benefit from it and it costs nothing at rest.
- **Privacy**: No telemetry. The only network access is the updater in `glint-setup.exe`, which sends nothing about the user. The engine and the settings never use the network. Never record keystrokes, window titles or screen content.
- Look at the result. Changes to effects need a look at the pictures from the examples and at the real desktop.

## Ending a run (mandatory)

**Before any run is complete, compare the actual state of the repository against this file and the documents in `docs/`.**

Any meaningful change introduced during this run, and any meaningful earlier change that is not yet documented, must be reflected in `AGENTS.md` or the canonical documentation before you finish. This includes changed commands, dependencies, structure, conventions, scope, architecture decisions and tooling.
