# Downloads and first launch

**v0.9.0-alpha.7 is a work-in-progress test release.** It provides the Palikoi CLI and the local MCP server for Windows and Linux. See the release report for the exact hosts and checks. The [v0.5.0 Apple Silicon app](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0) is the latest stable desktop download, released as Mantlume.

| Target | Asset | Architecture labels |
| --- | --- | --- |
| Windows | ZIP | x86_64 (x64), arm64 |
| Linux | Standalone tar.gz | x86_64, aarch64 |
| Ubuntu | Debian package | amd64, arm64 |
| Fedora | RPM package | x86_64, aarch64 |

## Verify and run

Download your architecture from the [test release](https://github.com/bnelabs/palikoi/releases/tag/v0.9.0-alpha.7). Compare the file's SHA-256 with its entry in the release's `SHA256SUMS.txt`.

- Windows PowerShell uses `Get-FileHash -Algorithm SHA256 .\FILE.zip`. Extract the archive, then run `.\palikoi.exe --version` and `.\palikoi.exe --help` from its directory. The ZIP is unsigned. Managed devices may require an administrator-approved build.
- Linux uses `sha256sum FILE`. Extract the standalone archive with `tar -xzf FILE.tar.gz`, then run `./palikoi --version` from the extracted folder.
- Ubuntu uses `sudo apt install ./FILE.deb` for installation or an upgrade. Remove the package with `sudo apt remove palikoi`.
- Fedora uses `sudo dnf install ./FILE.rpm` for a clean install and `sudo dnf upgrade ./FILE.rpm` for an upgrade. Remove it with `sudo dnf remove palikoi`.

Run `palikoi simulate --frames 9` for a local calculation. Set the MCP client to the executable's absolute path with the argument `mcp`. The transport is local standard input and output. [MCP setup](Agent-Integration.md)

## Optional reference data

Some legacy equilibrium calibrations and published observations require matching local source files. Set `PALIKOI_REFERENCE_DATA` to their directory. The CLI checks the files against the recorded SHA-256 values. The release manifest identifies files in this profile and their source terms. [Release data and source terms](Release-Data.md)

## Compatibility with Mantlume

Use `palikoi` in new commands and MCP configurations. The downloads also provide the `mantlume` command as a compatibility alias. Existing projects, pack formats and MCP tool names continue to work with the same data and model versions. `PALIKOI_ATLAS_PACKS` takes priority and the legacy `MANTLUME_ATLAS_PACKS` setting still works.

## Arch Linux x86_64

The preview includes the `palikoi-bin` PKGBUILD, generated .SRCINFO and verification log. The recipe pins the x86_64 Linux archive to its SHA-256. It passed source verification, makepkg, pacman install and removal, and the CLI and MCP checks inside a clean Arch Linux container. [Arch recipe download](https://github.com/bnelabs/palikoi/releases/download/v0.9.0-alpha.7/palikoi-bin-0.9.0-alpha.7-arch-x86_64-recipe.tar.gz)
