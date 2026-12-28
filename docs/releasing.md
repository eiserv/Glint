# Releasing

Releases are automated. Every push to `main` updates a release pull request with the next version and the changelog, based on conventional commits. Merging that pull request creates the tag and the GitHub release, builds the package from the tag, tests the installation and uploads the files.

| Commit type | Version |
| --- | --- |
| `fix:` | Patch |
| `feat:` | Minor |
| `feat!:` or `BREAKING CHANGE:` | Major (minor before 1.0) |
| `docs:`, `chore:`, `refactor:`, `test:`, `ci:` | None |

## Assets

- `glint-setup.exe`: installer
- `glint-portable.zip`: both programs without installation
- `SHA256SUMS.txt`: checksums

## Before going public

- The programs are not signed yet, so SmartScreen shows a warning. Add a certificate and sign the files in `build.ps1` between building and packaging.
- GitHub Actions must be allowed to create pull requests (Settings, Actions, General), otherwise the release pull request cannot be opened.
- Protect `main` and require the `Checks` job.
