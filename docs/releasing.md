# Releasing

Releases are automated. Every push to `main` updates a release pull request with the next version and the changelog, based on conventional commits. Merging that pull request creates the tag and the GitHub release, builds the package from the tag, tests installation and update, and attaches the files. Installed copies find the new version within a day.

Builds from `main` have version 0.0.0 until the first release. The workflow stops if the version of the programs and the tag differ.

| Commit type | Version |
| --- | --- |
| `fix:` | Patch |
| `feat:` | Minor |
| `feat!:` or `BREAKING CHANGE:` | Major (minor before 1.0) |
| `docs:`, `chore:`, `refactor:`, `test:`, `ci:` | None |

## Assets

- `glint-setup.exe`: installer. The updater looks for exactly this name.
- `glint-portable.zip`: both programs without installation
- `SHA256SUMS.txt`: checksums

## If something goes wrong

A release without an installer is ignored by the updater. Start the Release workflow by hand with the tag to build and attach the files again.

GitHub does not run the checks on pull requests opened by GitHub Actions without an approval. Approve them in the pull request, or start them with `gh workflow run CI --ref release-please--branches--main--components--glint`. All checks run again before files are attached.

## Before going public

- The programs are not signed yet, so SmartScreen shows a warning. Add a certificate and sign the files in `build.ps1` between building and packaging.
- Turn on private vulnerability reporting (Settings, Advanced Security), which `SECURITY.md` refers to. It is only available for public repositories.
- Updates start to work with the first release after the repository is public. Files are attested from then on, check them with `gh attestation verify <file> --repo eiserv/Glint`.
- Protect `main` and require the jobs `Checks` and `Package`.
