# Downloads and first launch

**[Download the Palikoi v0.9.0-alpha.8 preview](https://github.com/bnelabs/palikoi/releases/tag/v0.9.0-alpha.8)** for testing. GitHub's **Latest** badge points to the [v0.5.0 stable macOS archive](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0), published under the original Mantlume name. [All releases](https://github.com/bnelabs/palikoi/releases)

| Target | Archive or package | Interface | Preview verification |
| --- | --- | --- | --- |
| macOS arm64 | `.app` ZIP | AppKit desktop, CLI and MCP | Apple Silicon on macOS 27.2.1 |
| Windows x64 and ARM64 | `palikoi.exe` ZIP | CLI and MCP | Windows Server 2025 x64 and Windows 11 ARM64 |
| Linux x86_64 and aarch64 | Standalone tar.gz | CLI and MCP | Ubuntu 22.04 native runners with glibc 2.35 |
| Ubuntu amd64 and arm64 | `.deb` | CLI and MCP | Install, upgrade and remove on Ubuntu 22.04, 24.04 and 26.04 |
| Fedora x86_64 and aarch64 | `.rpm` | CLI and MCP | Install, upgrade and remove on Fedora 44 and 45 |
| Arch Linux x86_64 | `PKGBUILD` and `.SRCINFO` | CLI and MCP | Install and remove in a clean Arch x86_64 user space |

Use `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`. The 32-bit Windows target would require its own archive and native runtime verification. [Rust platform support](https://doc.rust-lang.org/stable/rustc/platform-support.html) · [Ubuntu release lifecycle](https://ubuntu.com/about/release-cycle) · [Fedora releases](https://fedoraproject.org/start/)

## Check the archive

Download from the tagged Palikoi release and compare SHA-256 with that release's `SHA256SUMS.txt` before extracting. Replace the example version and architecture with the exact downloaded asset name.

On macOS:

```sh
shasum -a 256 ~/Downloads/palikoi-X.Y.Z-macos-arm64.zip
```

On Windows PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 .\palikoi-X.Y.Z-windows-x86_64.zip
```

Replace the archive if its checksum differs. For a malware or damage alert, check the asset and source before trying a fresh download. Retain system-wide protections.

## macOS 27

The ad hoc preview build carries a local integrity signature. A downloaded preview can show an unidentified developer warning because it lacks Developer ID signing and Apple notarization. After matching the checksum, expand the ZIP, move Palikoi.app into Applications and try to open it in Finder. If macOS offers **Open Anyway** under **System Settings → Privacy & Security**, choose it for Palikoi and confirm **Open**. If device policy blocks it, request an approved build. [Apple first-launch guidance](https://support.apple.com/en-us/102445)

## Windows

After matching the checksum, extract the ZIP. From its folder in PowerShell run `.\palikoi.exe --version` or `.\palikoi.exe --help`. If SmartScreen identifies the verified publisher as unknown, **More info → Run anyway** is available on some unmanaged devices. If Smart App Control or administrator policy blocks the executable, request a signed or administrator-approved build. [Microsoft SmartScreen documentation](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) · [Smart App Control](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/smart-app-control-frequently-asked-questions)

New Windows archives include a `mantlume.cmd` command-line alias. Use `palikoi.exe` for MCP configurations and other tools that launch the executable directly. Update any saved `mantlume.exe` paths when upgrading.

## Prepare a release

The manual **Package CLI previews** workflow builds the core from a clean tag on the corresponding GitHub-hosted native ISA. It records the target, OS, binary and archive digests. The workflow's run artifacts are for verification. Integrate the checksummed portable Earth projects, archived Apollo and Gale projects, and linked studies before accepting each host. Run the downloaded Finder and Windows security prompts on fresh desktop sessions. Record the specific app version, deployment floor, archive checks, OS build and any blocked launch. [Scientific replay matrix](Compatibility.md) · [Hosted runner types](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

Build the RPM with the host executable on the tested Fedora major version using `tools/package_cli.py --format rpm` and record the Fedora image digest. For Debian and RPM, supply the prior published tag as `upgrade_from`. The workflow checks the downloaded package hashes and tests the upgrade to revision 1 of the new application version. An empty input exercises a local upgrade from revision 1 to 2 of the same application version. From verified Linux archives, `tools/prepare_arch_recipe.py` generates a versioned `PKGBUILD` and `.SRCINFO`. Its epoch allows installed previews with the earlier dotted version to upgrade. Confirm the recipe with `makepkg --printsrcinfo`, then run makepkg, vercmp and pacman on each proposed Arch architecture. [Arch PKGBUILD manual](https://man.archlinux.org/man/PKGBUILD.5.en)

Publish the exact per-OS assets, aggregate SHA-256 inventory, license and notices, source rights, architecture verification and dated changelog under one approved SemVer tag. Re-download the public assets and verify their digests. [Release data rights](Release-Data.md)

## Local reference data and upgrades

Palikoi reads existing pack settings and project formats. macOS migrates open and save dialog preferences into the Palikoi bundle. The preview supports optional SHA-256-pinned reference inputs in the `Reference Data` folder under the Palikoi configuration directory. `PALIKOI_REFERENCE_DATA` selects a different folder. The Mac preview includes the desktop workbench. The optional Palikoi Paper companion can be built separately. [Set up local reference data](Release-Data.md#set-up-local-reference-data) · [Compatibility](Compatibility.md)
