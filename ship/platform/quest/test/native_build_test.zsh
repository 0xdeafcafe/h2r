#!/bin/zsh
# Exercise the real build argument and artifact paths with offline tools.
set -e -o pipefail
here=${0:A:h}
work=$(mktemp -d "${TMPDIR:?}/quest-build.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
root="${work:A}/Project Name"
ROOT="$root/ship/platform/quest"
OUT="$ROOT/app/build/native"
NDK="$work/NDK"
export SYS="$work/Rust"
ndk_bin="$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin"
mkdir -p "$ROOT" "$ndk_bin" "$root/scripts" "$SYS/lib/rustlib/src/rust/library"
cp "$here/../../device-content.sh" "$ROOT/../"
touch "$work/game.iso" "$SYS/lib/rustlib/src/rust/library/Cargo.toml"
cp /usr/bin/true "$ndk_bin/aarch64-linux-android32-clang"
cp /usr/bin/true "$ROOT/../pack-content.sh"
rustc() { [[ "$*" == '--print sysroot' ]] && echo "$SYS"; }
cat > "$root/scripts/agent-build" <<'BUILD'
#!/bin/zsh
set -e
[[ "$1 $2 $3" == 'cargo build --locked' ]]
shift 3
if [[ "$1" == -Zbuild-std=* ]]; then
    [[ "$1" == -Zbuild-std=std,panic_abort && "$RUSTC_BOOTSTRAP" == 1 ]]
    touch std-requested
    shift
fi
[[ "$1" == --target-dir ]]
dir=$2
shift 2
case "$*" in
    '--release -p h2host --example pack')
        [[ "$dir" == "$PWD/target" && -z "$RUSTC_BOOTSTRAP" ]]
        mkdir -p "$dir/release/examples"
        cp /usr/bin/true "$dir/release/examples/pack" ;;
    '--target aarch64-linux-android --release -p quest-host')
        [[ "$dir" == "$PWD/target/quest-cross" ]]
        mkdir -p "$dir/$2/release"
        touch "$dir/$2/release/libquest_host.so" ;;
    *) exit 1 ;;
esac
BUILD
chmod +x "$root/scripts/agent-build"
unset RUSTC_BOOTSTRAP
source "$here/../native.sh" "$work/game.iso"
[[ -f "$host" && -f "$root/std-requested" ]]
mv "$root/std-requested" "$root/first"
mkdir -p "$SYS/lib/rustlib/aarch64-linux-android/lib"
source "$here/../native.sh" "$work/game.iso"
[[ -f "$host" && ! -e "$root/std-requested" ]]
echo 'Quest native build paths passed'
