#!/bin/sh
# Build a fully static (musl) osbx binary in a rust:alpine container, with
# Docker or, when that is missing, Podman.
# Output: dist/osbx-<arch>-linux-musl
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
arch=$(uname -m)
image=${RUST_IMAGE:-docker.io/library/rust:1-alpine}
# podman-docker installs a `docker` command that is Podman.
if command -v docker >/dev/null 2>&1 && ! docker --version 2>/dev/null | grep -qi podman; then
  run="docker run"
else
  # keep-id: rootless Podman would map our user ID to one that cannot write to /src.
  run="podman run --userns=keep-id --security-opt label=disable"
fi
mkdir -p "$root/dist"
$run --rm -u "$(id -u):$(id -g)" \
  -e CARGO_HOME=/tmp/cargo -e CARGO_TARGET_DIR=/src/target/musl \
  -v "$root:/src" -w /src "$image" \
  sh -c 'cargo build --release --locked'
cp "$root/target/musl/release/osbx" "$root/dist/osbx-$arch-linux-musl"
echo "built $root/dist/osbx-$arch-linux-musl"
