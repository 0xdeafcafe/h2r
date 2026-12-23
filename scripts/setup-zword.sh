#!/usr/bin/env bash
# Install the Zword CLI for h2 zword. Digests are from the release's SHA256SUMS.
set -euo pipefail

version=0.2.4
case "$(uname -m)" in
  arm64|aarch64) arch=aarch64 ;;
  x86_64|amd64) arch=x86_64 ;;
  *) echo "Unsupported CPU $(uname -m)" >&2; exit 1 ;;
esac
exe=zword
ext=tar.gz
case "$(uname -s)" in
  Darwin) target=$arch-apple-darwin ;;
  Linux) target=$arch-unknown-linux-gnu ;;
  MINGW*|MSYS*|CYGWIN*) target=$arch-pc-windows-msvc; exe=zword.exe; ext=zip ;;
  *) echo "Unsupported OS $(uname -s)" >&2; exit 1 ;;
esac
case "$target" in
  aarch64-apple-darwin)      sha=ed4fc73bfc40b5ebf6b3590a2a4677ba171c714743fe470ae47fe666f948d067 ;;
  x86_64-apple-darwin)       sha=bb0c50b4df0fbd66ed25c0ac8cbb90748172b7916e114678adfd5a0834464c3e ;;
  aarch64-unknown-linux-gnu) sha=73d9cfb1f8e43dd7cb5b670102c50aa26209a4f20406b695c98caf1044e86610 ;;
  x86_64-unknown-linux-gnu)  sha=fc0be176b38b44ad92f2dbb2c28f6dd021b75d61ebed87bec10da95458811e1c ;;
  aarch64-pc-windows-msvc)   sha=c2e98aba936cf450f3a477f0ef9c63f4fa12a2be29bfbf5be7c8c7e39666311b ;;
  x86_64-pc-windows-msvc)    sha=c05e379e4aa4bff5a2a45cf4117b1c5998e27c1670c566e9cf01c7ffcdbf9179 ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="$root/.tools/zword/bin"
if [[ -x "$bin/$exe" && "$("$bin/$exe" --version)" == "zword $version "*"$target)" ]]; then
  echo "Zword $version already installed at $bin/$exe"
  exit 0
fi

package=zword-v$version-$target
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
curl -fL --retry 3 --progress-bar -o "$package.$ext" \
  "https://github.com/sai2fast/zword/releases/download/v$version/$package.$ext"
if command -v sha256sum >/dev/null; then
  echo "$sha  $package.$ext" | sha256sum -c -
else
  echo "$sha  $package.$ext" | shasum -a 256 -c -
fi
if [[ $ext == zip ]]; then
  unzip -q "$package.zip" "$package/$exe"
else
  tar -xzf "$package.tar.gz" "$package/$exe"
fi
"$package/$exe" --version
mkdir -p "$bin"
install -m 755 "$package/$exe" "$bin/$exe"
echo "Installed $bin/$exe"
