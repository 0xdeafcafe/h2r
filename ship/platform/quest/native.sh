# Sourced by build.sh with the APK output lock held. The Android linker,
# flags and std build belong to the cross build only, never to the packer.
set -e -o pipefail
repo="${ROOT:h:h:h}"
iso="${1:-$repo/disc/halo2.iso}"
maps=all
if (( $# )); then shift; fi
if [[ "$1" == --maps && $# == 2 ]]; then maps="$2"; shift 2; fi
if (( $# )) || [[ "$maps" != all && "$maps" != demo ]]; then
  echo "usage: build.sh --native [halo2.iso [--maps all|demo]]" >&2
  exit 2
fi
[[ -f "$iso" ]] || { echo "Provide your Halo 2 ISO after --native (missing $iso)" >&2; exit 2; }
iso="${iso:A}"
triple=aarch64-linux-android
bin="$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin"
[[ -x "$bin/aarch64-linux-android32-clang" ]] || { echo "Missing Android NDK at $NDK" >&2; exit 2; }
pack="$OUT/pack"
host="$repo/target/$triple/release/libquest_host.so"
(
  cd "$repo"
  export CARGO_INCREMENTAL=0
  export H2_ANDROID_NDK="$NDK" H2_TIER=clang
  export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
  # The device computes the stamp with the Android defaults (O2).
  unset H2_OPT
  echo "== Quest packer"
  scripts/agent-build cargo build --locked --release -p h2host --example pack
  echo "== game module and $maps disc files"
  target/release/examples/pack "$iso" "$pack" --platform quest --maps "$maps"
  echo "== Quest runtime"
  export CC_aarch64_linux_android="$bin/aarch64-linux-android32-clang"
  export CXX_aarch64_linux_android="$bin/aarch64-linux-android32-clang++"
  export AR_aarch64_linux_android="$bin/llvm-ar"
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libquest_host.so"
  std=()
  if [[ ! -d "$(rustc --print sysroot)/lib/rustlib/$triple/lib" ]]; then
    [[ -f "$(rustc --print sysroot)/lib/rustlib/src/rust/library/Cargo.toml" ]] ||
      { echo "Install the Android Rust standard library or rust-src" >&2; exit 2; }
    export RUSTC_BOOTSTRAP=1
    std=(-Zbuild-std=std,panic_abort)
  fi
  scripts/agent-build cargo build --locked "${std[@]}" --target "$triple" --release -p quest-host
)
