# Contributing

Thank you for helping. Please open an issue before larger changes, so nobody works in vain.

1. Install Rust (stable) and the Visual Studio C++ Build Tools with a Windows SDK.
2. Run `./build.ps1`. It checks formatting, lints and tests.
3. Try your change on the real desktop. Quit an installed Glint first and set `GLINT_HOME` to an empty folder, so your own profile stays untouched.
4. Read [AGENTS.md](AGENTS.md). Its conventions apply to people as well, most of all: never touch input, never hide the native cursor, no work at rest.
5. Use [conventional commits](https://www.conventionalcommits.org). All contributions are in English and under the MIT license.

Reports about flicker, latency or a missing caret are most helpful with the application name, the Windows version, the scaling and refresh rate of the display, and a short recording.
