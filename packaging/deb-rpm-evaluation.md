# Secondary `.deb` / `.rpm` Packaging Evaluation (BEG-160)

## Context & Observed Host Tooling

Observed on the release build host (Linux Fedora-based atomic gaming/dev image, `7.3.6-ogc4.1.fc45.x86_64`):

| Tool | Observed Status |
|---|---|
| `cargo-zigbuild` + `zig 0.17.1` | Present (cross-builds `x86_64` and `aarch64`, glibc floor `2.28`) |
| `tar 1.35`, `zstd 1.6.0`, `sha256sum` | Present |
| `brew 7.0.21` | Present (Linux Homebrew user-space prefix) |
| `rpm 6.1.0` | Present |
| `dpkg-deb` | **Absent** |
| `cargo-deb` / `cargo-generate-rpm` | **Absent** |

## Target Environment Comparison

| Environment | Primary Channel Fit | `.deb` / `.rpm` Trade-offs |
|---|---|---|
| **Bazzite / Fedora Atomic (OSTree)** | `install.sh` (`~/.local/bin`) and Homebrew Linux work without `sudo` or `rpm-ostree` layering. | Installing an `.rpm` via `rpm-ostree install` requires image layering, reboot, and manual repo maintenance. Not ideal as primary UX. |
| **Fedora / RHEL / openSUSE (mutable)** | `install.sh`, tarballs, Homebrew Linux all work immediately in user space. | `.rpm` helps enterprise/system-wide installs (`/usr/bin/begira`) and package-manager upgrades, once signed YUM/DNF repos or COPR exist. |
| **Debian / Ubuntu (mutable)** | `install.sh`, tarballs, Homebrew Linux all work immediately in user space. | `.deb` helps system-wide installs once apt repo or release attachment workflows are maintained. |

## Derived Packaging Without Rebuilding

Both `.deb` and `.rpm` should **never** trigger a second Cargo compilation. They should repackage the exact verified release binary already built once per SHA (`target/<triple>/release/begira`), preserving digest traceability to `SHA256SUMS`:

- **`.deb` (`cargo-deb --no-build`)**: packages `begira` into `/usr/bin/begira`, companion extension zip into `/usr/share/begira/`, plus `LICENSE`/`README.md`. Requires `cargo-deb` (or `dpkg-deb` / `fpm`).
- **`.rpm` (`cargo-generate-rpm`)**: uses the same pre-built binary with metadata under `[package.metadata.generate-rpm]`, emitting an `.rpm` linked to glibc `>= 2.28`. Can run on hosts with `rpm` tooling or pure-Rust `cargo-generate-rpm`.

## Recommendation

**Keep `.deb` and `.rpm` deferred / secondary** until the primary distribution channels stabilize:

1. **Primary:** GitHub Releases tarballs (`.tar.gz` + `.tar.zst` with `SHA256SUMS`, CycloneDX SBOM, optional cosign signatures), universal POSIX `packaging/install.sh` (online + air-gap `--from-bundle`), and `cargo-binstall` metadata.
2. **Secondary (implemented scaffold):** Homebrew Linux formula (`packaging/homebrew/begira.rb`).
3. **Deferred:** `.deb` / `.rpm` derived packages added as a downstream stage consuming the staged release binaries once release tagging, signing keys, and consumer demand justify maintaining distro metadata and upgrade paths.
