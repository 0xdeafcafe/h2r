#!/usr/bin/env python3
"""Verify the packaged Android ABI, disc identity and libraries without a device."""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "app/build/native"
LIBS = {
    "libh2quest.so": {"ANativeActivity_onCreate"},
    "libopenxr_loader.so": {"xrGetInstanceProcAddr", "xrInitializeLoaderKHR"},
    "libquest_host.so": {"quest_init", "quest_release", "quest_start", "quest_frame", "quest_pause", "quest_stop"},
    "libh2game.so": {"h2gen_module", "h2gen_module_abi_version", "h2boot_install_v3", "h2x87bridge_install"},
}


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def xbe_hash(path):
    # Same identity as recomp::fallback::fnv64 in the game stamp.
    value = 0xCBF29CE484222325
    for byte in path.read_bytes():
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{value:016x}"


def verify_elf(lib, ndk):
    """Reject desktop artifacts, invisible entry points and stray host paths."""
    name = lib.name
    tools = ndk / "toolchains/llvm/prebuilt/darwin-x86_64"
    readelf = tools / "bin/llvm-readelf"
    platform = tools / "sysroot/usr/lib/aarch64-linux-android/32"
    info = subprocess.check_output(
        [readelf, "--wide", "-h", "-l", "-d", "--dyn-syms", lib], text=True
    )
    require(re.search(r"Machine:\s+AArch64", info) and re.search(r"Type:\s+DYN", info),
            f"{name} is not a shared arm64 library")
    segments = [line.split()[-1] for line in info.splitlines() if line.lstrip().startswith("LOAD ")]
    require(segments and all(int(align, 0) >= 16384 for align in segments),
            f"{name} has no 16 KiB segment alignment")
    exports = set()
    for line in info.splitlines():
        row = line.split()
        if len(row) >= 8 and row[4] in ("GLOBAL", "WEAK") and row[5] == "DEFAULT" and row[6] != "UND":
            exports.add(row[7].split("@")[0])
    missing = LIBS[name] - exports
    require(not missing, f"{name} lacks exports {sorted(missing)}")
    needed = set(re.findall(r"\(NEEDED\)\s+Shared library: \[([^]]+)\]", info))
    for dep in needed:
        require("/" not in dep and (dep in LIBS or (platform / dep).is_file()),
                f"{name} needs unpackaged library {dep}")
    if name == "libh2quest.so":
        require({"libquest_host.so", "libopenxr_loader.so"} <= needed,
                "Expected standalone activity with OpenXR and Rust game dependencies")
    print(f"{name}: arm64, {len(segments)} aligned segments, {len(LIBS[name])} required exports")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path, nargs="?", default=OUT / "h2quest-game.apk")
    parser.add_argument("--pack", type=Path, default=OUT / "pack")
    args = parser.parse_args()
    sdk = Path(os.environ.get("ANDROID_HOME", Path.home() / "Library/Android/sdk"))
    ndk = Path(os.environ.get("H2_ANDROID_NDK", sdk / "ndk/27.0.12077973"))
    bt = sdk / "build-tools/34.0.0"
    subprocess.run([bt / "apksigner", "verify", args.apk], check=True)
    manifest = subprocess.check_output([bt / "aapt2", "dump", "badging", args.apk], text=True)
    require("package: name='com.h2recomp.quest.game'" in manifest, "Wrong application ID")
    with zipfile.ZipFile(args.apk) as archive, tempfile.TemporaryDirectory() as scratch:
        stamp = archive.read("assets/libh2game.so.stamp")
        require(stamp == (args.pack / "libh2game.so.stamp").read_bytes()
                and stamp.rstrip().endswith(b" target aarch64-linux-android32"),
                "Missing or mismatched Android stamp")
        for name in ["default.xbe", "maps/mainmenu.map", "maps/shared.map", "maps/single_player_shared.map"]:
            path = args.pack / "disc" / name
            require(path.is_file() and path.stat().st_size > 0, f"Missing disc file {name}")
        image = xbe_hash(args.pack / "disc/default.xbe")
        require(stamp.startswith(f"xbe {image} ".encode()), "Game executable does not match the APK")
        for name in LIBS:
            lib = Path(scratch) / name
            with archive.open(f"lib/arm64-v8a/{name}") as source, lib.open("wb") as dest:
                shutil.copyfileobj(source, dest)
            verify_elf(lib, ndk)
    print("Verified signed standalone APK and matching pack")


if __name__ == "__main__":
    main()
