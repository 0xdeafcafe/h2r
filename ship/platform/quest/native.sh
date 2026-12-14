# Sourced by build.sh with the APK output lock held. The Android linker,
# flags and std build belong to the cross build only, never to the packer.
set -e -o pipefail
repo="${ROOT:h:h:h}"
iso="${1:-$repo/disc/halo2.iso}"
if (( $# )); then shift; fi
source "$ROOT/../device-content.sh"
device_build_args quest "$@"
[[ -f "$iso" ]] || { echo "Provide your Halo 2 ISO after --native (missing $iso)" >&2; exit 2; }
iso="${iso:A}"
triple=aarch64-linux-android
bin="$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin"
[[ -x "$bin/aarch64-linux-android32-clang" ]] || { echo "Missing Android NDK at $NDK" >&2; exit 2; }
pack="$OUT/pack"
# Cargo also compiles procedural macros for the Mac during an Android
# build. Their build scripts track RUSTC_BOOTSTRAP, so sharing the packer's
# release directory invalidates it on every switch to and from build-std.
cross_target="$repo/target/quest-cross"
host="$cross_target/$triple/release/libquest_host.so"
(
  cd "$repo"
  export CARGO_INCREMENTAL=0
  export H2_ANDROID_NDK="$NDK" H2_TIER=clang
  export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
  # The device computes the stamp with the Android defaults (O2).
  unset H2_OPT
  echo "== Quest packer"
  scripts/agent-build cargo build --locked --target-dir "$repo/target" --release -p device-pack
  echo "== game module and $maps disc files"
  target/release/device-pack "$iso" "$pack" --platform quest --maps "$maps"
  "$repo/ship/platform/pack-content.sh" "$repo" "$repo/target" "$pack/bootcache/h2data" "$iso" "$mappack" "$halo1" "$halo3" "$customdata" "$custom"
  echo "== Quest runtime"
  export CC_aarch64_linux_android="$bin/aarch64-linux-android32-clang"
  export CXX_aarch64_linux_android="$bin/aarch64-linux-android32-clang++"
  export AR_aarch64_linux_android="$bin/llvm-ar"
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
  # rustc links with -nodefaultlibs, so clang's builtins never join the
  # link. NDK clang builds the C dependencies with outline atomics
  # (__aarch64_cas4_acq_rel and friends); without this archive the device's
  # dlopen of libquest_host.so fails on the first such symbol.
  ndk_builtins="$("$CC_aarch64_linux_android" -print-libgcc-file-name)"
  [[ -f "$ndk_builtins" ]] || { echo "Missing NDK compiler-rt builtins at $ndk_builtins" >&2; exit 2; }
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libquest_host.so -C link-arg=$ndk_builtins"
  std=()
  if [[ ! -d "$(rustc --print sysroot)/lib/rustlib/$triple/lib" ]]; then
    [[ -f "$(rustc --print sysroot)/lib/rustlib/src/rust/library/Cargo.toml" ]] ||
      { echo "Install the Android Rust standard library or rust-src" >&2; exit 2; }
    export RUSTC_BOOTSTRAP=1
    std=(-Zbuild-std=std,panic_abort)
  fi
  scripts/agent-build cargo build --locked "${std[@]}" --target-dir "$cross_target" --target "$triple" --release -p quest-host
)
