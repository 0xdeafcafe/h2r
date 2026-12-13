#!/usr/bin/env bash
# Source this file so the SDK, adb and build-only JDK stay on the recipe's
# PATH. A Mac installing a prebuilt kit only enters quest_setup adb.

quest_brew() {
  if ! command -v brew >/dev/null; then
    echo "Quest setup: install Homebrew from https://brew.sh or supply the missing tool ($*)." >&2
    return 1
  fi
  echo "Quest setup: brew install $*" >&2
  brew install "$@"
}

quest_adb() {
  if ! command -v adb >/dev/null; then
    quest_brew --cask android-platform-tools || return 1
  fi
  command -v adb >/dev/null || { echo 'Quest setup: adb is unavailable.' >&2; return 1; }
}

# Prefer Android Studio's embedded tools, a configured JDK, or a Homebrew keg.
# Do not register a system-wide Java VM or edit the user's shell profile.
quest_jdk() {
  local home version
  for home in "${JAVA_HOME:-}" "/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
      "$(/usr/libexec/java_home -v '17+' 2>/dev/null || true)" \
      /opt/homebrew/opt/openjdk{,@21}/libexec/openjdk.jdk/Contents/Home \
      /usr/local/opt/openjdk{,@21}/libexec/openjdk.jdk/Contents/Home; do
    [ -n "$home" ] && [ -x "$home/bin/keytool" ] && [ -x "$home/bin/java" ] || continue
    version=$("$home/bin/java" -version 2>&1 | awk -F'"' '/version "/ { split($2,v,"."); print v[1]; exit }') || continue
    [[ $version =~ ^[0-9]+$ ]] && [ "$version" -ge 17 ] || continue
    export JAVA_HOME="$home" PATH="$home/bin:$PATH"
    return 0
  done
  echo "Quest setup: Android's Mac SDK and APK signer need a build-time JDK. No Java code goes into the app." >&2
  quest_brew openjdk@21 || return 1
  home="$(brew --prefix openjdk@21)/libexec/openjdk.jdk/Contents/Home"
  [ -x "$home/bin/keytool" ] || { echo 'Quest setup: no keytool in OpenJDK.' >&2; return 1; }
  export JAVA_HOME="$home" PATH="$home/bin:$PATH"
}

quest_missing() {
  local sdk=$ANDROID_HOME bt=$ANDROID_HOME/build-tools/34.0.0
  packages=()
  command -v adb >/dev/null || packages+=(platform-tools)
  [ -s "$sdk/platforms/android-34/android.jar" ] || packages+=("platforms;android-34")
  [ -x "$bt/aapt2" ] && [ -x "$bt/apksigner" ] && [ -x "$bt/zipalign" ] || packages+=("build-tools;34.0.0")
  [ -x "$sdk/cmake/3.22.1/bin/cmake" ] && [ -x "$sdk/cmake/3.22.1/bin/ninja" ] || packages+=("cmake;3.22.1")
  [ -x "$H2_ANDROID_NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android32-clang" ] &&
    [ -f "$H2_ANDROID_NDK/build/cmake/android.toolchain.cmake" ] || packages+=("ndk;27.0.12077973")
}

quest_android_tools() {
  local manager packages=()
  quest_missing
  if [ ${#packages[@]} -gt 0 ]; then
    if [[ " ${packages[*]} " == *" ndk;27.0.12077973 "* && "$H2_ANDROID_NDK" != "$ANDROID_HOME/ndk/27.0.12077973" ]]; then
      echo "Incomplete NDK at $H2_ANDROID_NDK. Fix or unset H2_ANDROID_NDK." >&2
      return 1
    fi
    manager=$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager
    if [ ! -x "$manager" ]; then
      command -v sdkmanager >/dev/null || quest_brew --cask android-commandlinetools || return 1
      manager=$(command -v sdkmanager) || return 1
    fi
    echo "Quest setup: installing ${packages[*]} in $ANDROID_HOME"
    # Let sdkmanager present the actual SDK terms. Never answer for the user.
    if ! "$manager" --sdk_root="$ANDROID_HOME" --install "${packages[@]}"; then
      echo 'Quest setup: SDK install failed. Run just quest-setup in Terminal to review any licenses.' >&2
      return 1
    fi
    quest_missing
    if [ ${#packages[@]} -gt 0 ]; then
      echo "Missing ${packages[*]}. Run just quest-setup in Terminal and review any SDK license prompt." >&2
      return 1
    fi
  fi
}

quest_rust() {
  local sysroot
  if ! command -v rustc >/dev/null || ! command -v cargo >/dev/null; then
    quest_brew rust || return 1
  fi
  sysroot=$(rustc --print sysroot) || return 1
  if [ ! -d "$sysroot/lib/rustlib/aarch64-linux-android/lib" ] &&
     [ ! -f "$sysroot/lib/rustlib/src/rust/library/Cargo.toml" ]; then
    command -v rustup >/dev/null || { echo 'Quest setup: Rust needs rust-src or the Android standard library.' >&2; return 1; }
    rustup target add aarch64-linux-android || return 1
    [ -d "$sysroot/lib/rustlib/aarch64-linux-android/lib" ] || { echo "Android std missing from $sysroot" >&2; return 1; }
  fi
}

# Fresh clones may contain pointer text instead of icons, textures and
# sounds. Fetch only assets used by this target. Never replace local edits.
quest_assets() {
  local paths='ship/platform/quest/app/src/main/res/**' listing
  [ -d ship/platform/quest/app/src/main/res ] && git rev-parse --git-dir >/dev/null 2>&1 || return 0
  if [ "$1" = game ]; then paths="$paths,content/**,crates/**"; fi
  if ! git lfs version >/dev/null 2>&1; then quest_brew git-lfs || return 1; fi
  if ! git config --get filter.lfs.clean >/dev/null; then
    git lfs install --local --skip-repo || return 1
  fi
  listing=$(git lfs ls-files --include="$paths" --exclude="") || return 1
  if grep -E '^[[:xdigit:]]+ - ' <<<"$listing" >/dev/null; then
    echo "Quest setup: restoring game assets from Git LFS"
    git lfs pull --include="$paths" --exclude="" || return 1
    listing=$(git lfs ls-files --include="$paths" --exclude="") || return 1
    if grep -E '^[[:xdigit:]]+ - ' <<<"$listing" >/dev/null; then
      echo 'Quest assets are missing. Check Git LFS access to this checkout.' >&2
      return 1
    fi
  fi
}

quest_setup() {
  local mode=$1 key="$HOME/.android/debug.keystore"
  export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
  export H2_ANDROID_NDK="${H2_ANDROID_NDK:-$ANDROID_HOME/ndk/27.0.12077973}"
  export PATH="$PATH:$ANDROID_HOME/platform-tools:/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin"
  if ! python3 -c 'import hashlib, pathlib, zipfile' >/dev/null 2>&1; then
    quest_brew python || return 1
    PATH="$(brew --prefix)/bin:$PATH"
    export PATH
    python3 -c 'import hashlib, pathlib, zipfile' || return 1
  fi
  case "$mode" in
    adb) quest_adb; return ;;
    game) quest_rust || return 1 ;;
    viewer) ;;
    *) echo "Unknown Quest setup: $mode" >&2; return 1 ;;
  esac
  quest_assets "$mode" || return 1
  quest_jdk || return 1
  quest_android_tools || return 1
  if [ ! -e "$key" ]; then
    echo "Quest setup: creating a local Android debug signing key"
    (umask 077
      mkdir -p "$HOME/.android" &&
      keytool -genkeypair -keystore "$key" -storepass android -keypass android \
        -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
        -dname 'CN=Android Debug,O=Android,C=US' -noprompt
    ) || return 1
  fi
  [ -s "$key" ] || { echo "Empty Android signing key: $key" >&2; return 1; }
}
