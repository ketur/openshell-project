# Changelog of this fork

What `ketur/openshell-project` changes on top of
[upstream](https://github.com/jonaswre/openshell-project). See `FORK.md`.

## [Unreleased]

### Added
- `scripts/install.sh` and `scripts/build-static.sh` can build with Podman when there is neither
  Rust nor Docker.
- osbx runs on Podman without setup by hand, with OpenShell 0.1.12 or newer. It picks Podman when
  Docker is not installed, and `osbx setup` configures the gateway from OpenShell's package. See
  "Podman" in the README for what this changes on the gateway and what still needs Docker.
- CI scans the dependencies for malware and known vulnerabilities, on every push and once a day.
  `osv-scanner.toml` lists the accepted findings.

### Security
- Dependencies with known vulnerabilities are updated: `zip`, which unpacks kits, `serde_json`,
  `ed25519-dalek` and `p256`. Building osbx now needs Rust 1.89 instead of 1.85.
- The desktop app uses gpui 0.3.0. Three findings remain there, in `zbus` and `zvariant`; see
  `osv-scanner.toml`.

### Fixed
- `osbx template save` could delete the sandbox it saved: the gateway took the helper container for
  the sandbox. Seen on Podman; the fix applies to Docker too.

### Changed
- `osbx setup --package-gateway` stops with an error on OpenShell older than 0.1.12, whose gateway
  ignores the settings osbx writes.
- Installer, README, CI and the Claude Code plugin point to this fork. The installer builds `dev`.
- CI builds binaries only for releases and runs started by hand, and uses a pinned Rust version
  that is updated each quarter. See `FORK.md`.
- `main` is no longer on GitHub, where CI ran upstream's commits a second time.
  `scripts/sync-upstream.sh` still updates it locally.
