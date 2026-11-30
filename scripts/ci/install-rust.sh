#!/bin/sh
# Installs the Rust toolchain rust-toolchain.toml pins and pins the rest of
# the job to it (every Rust job in .github/workflows). Arguments are extra
# rustup components, and targets as `--target <triple>`, e.g.
# `install-rust.sh clippy` or `install-rust.sh rust-src --target wasm32-unknown-unknown`.
#
# RUSTUP_TOOLCHAIN makes rustup ignore rust-toolchain.toml, so it never
# installs that file's clippy and rustfmt on top (on a runner that install
# collides with the image's own cargo-fmt). Runs on Linux, macOS and the
# Windows runners' Git Bash.
set -eu
here=$(dirname "$0")
channel=$(awk -F'"' '/^channel/ { print $2 }' "$here/../../rust-toolchain.toml")
[ -n "$channel" ] || { echo "no channel in rust-toolchain.toml" >&2; exit 1; }
args=
while [ $# -gt 0 ]; do
  case $1 in
    --target) args="$args --target $2"; shift 2 ;;
    *) args="$args --component $1"; shift ;;
  esac
done
# shellcheck disable=SC2086
rustup toolchain install "$channel" --profile minimal $args
echo "RUSTUP_TOOLCHAIN=$channel" >> "${GITHUB_ENV:-/dev/null}"
RUSTUP_TOOLCHAIN=$channel rustc -V
RUSTUP_TOOLCHAIN=$channel cargo -V
