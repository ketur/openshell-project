# Changelog of this fork

What `ketur/openshell-project` changes on top of
[upstream](https://github.com/jonaswre/openshell-project). See `FORK.md`.

## [Unreleased]

### Added
- `scripts/install.sh` and `scripts/build-static.sh` can build with Podman when there is neither
  Rust nor Docker. This is about building osbx only; running it on Podman still needs setup by hand.

### Changed
- Installer, README, CI and the Claude Code plugin point to this fork. The installer builds `dev`.
