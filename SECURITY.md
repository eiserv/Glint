# Security

Please report vulnerabilities privately through **Security > Report a vulnerability** in this repository, not in a public issue.

Of particular interest are the parsers for foreign files (`.cur`, `.ani`, `.inf`, `.zip`, `.glintprofile`), the installer and anything that would let another program misuse the window messages of Glint.

Also welcome are reports about the updater. It asks the GitHub API over a validated HTTPS connection, only accepts an installer from the releases of this repository and compares its SHA-256 checksum before running it. The programs are not signed yet, so the security of updates rests on the GitHub account and repository.

Glint collects no data and needs no administrator rights. Only the latest release receives fixes.
