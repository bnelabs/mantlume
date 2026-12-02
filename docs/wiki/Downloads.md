# Downloads and first launch

**v0.9.0-alpha.7 is a work-in-progress test release.** It provides the Mantlume CLI and the local MCP server for Windows and Linux. See the release report for the exact hosts and checks. The [v0.5.0 Apple Silicon app](https://github.com/bnelabs/mantlume/releases/tag/v0.5.0) is the latest stable desktop download.

| Target | Asset | Architecture labels |
| --- | --- | --- |
| Windows | ZIP | x86_64 (x64), arm64 |
| Linux | Standalone tar.gz | x86_64, aarch64 |
| Ubuntu | Debian package | amd64, arm64 |
| Fedora | RPM package | x86_64, aarch64 |

## Verify and run

Download your architecture from the [test release](https://github.com/bnelabs/mantlume/releases/tag/v0.9.0-alpha.7). Compare the file's SHA-256 with its entry in the release's `SHA256SUMS.txt`.

- Windows PowerShell uses `Get-FileHash -Algorithm SHA256 .\FILE.zip`. Extract the archive, then run `.\mantlume.exe --version` and `.\mantlume.exe --help` from its directory. The ZIP is unsigned. Managed devices may require an administrator-approved build.
- Linux uses `sha256sum FILE`. Extract the standalone archive with `tar -xzf FILE.tar.gz`, then run `./mantlume --version` from the extracted folder.
- Ubuntu uses `sudo apt install ./FILE.deb` for installation or an upgrade. Remove the package with `sudo apt remove mantlume`.
- Fedora uses `sudo dnf install ./FILE.rpm` for a clean install and `sudo dnf upgrade ./FILE.rpm` for an upgrade. Remove it with `sudo dnf remove mantlume`.

Run `mantlume simulate --frames 9` for a local calculation. Set the MCP client to the executable's absolute path with the argument `mcp`. The transport is local standard input and output. [MCP setup](Agent-Integration.md)

## Optional reference data

Some legacy equilibrium calibrations and published observations require matching local source files. Set `MANTLUME_REFERENCE_DATA` to their directory. The CLI checks the files against the recorded SHA-256 values. The release manifest identifies files in this profile and their source terms. [Release data and source terms](Release-Data.md)
