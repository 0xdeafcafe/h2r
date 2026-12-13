#!/usr/bin/env python3
"""Verify the packaged Android ABI, disc identity and libraries without a device."""

import argparse
import hashlib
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
    "libquest_host.so": {
        "quest_init", "quest_release", "quest_start", "quest_frame", "quest_pause", "quest_stop",
        "quest_screen_new", "quest_screen_step", "quest_screen_free",
    },
    "libh2game.so": {"h2gen_module", "h2gen_module_abi_version", "h2boot_install_v3", "h2x87bridge_install"},
}


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def checksum(apk):
    digest = hashlib.sha256()
    with apk.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return f"{digest.hexdigest()}  {apk.name}\n".encode()


def check_contents(archive, pack):
    """Checks shared by full SDK verification and an offline install."""
    names = archive.namelist()
    require(len(names) == len(set(names)), "Duplicate APK entries")
    require("AndroidManifest.xml" in names, "Missing Android manifest")
    require(not any(name.lower().endswith(".dex") for name in names),
            "Unexpected DEX code in standalone APK")
    expected = {f"lib/arm64-v8a/{name}" for name in LIBS}
    actual = {entry.filename for entry in archive.infolist()
              if not entry.is_dir() and entry.filename.startswith("lib/")}
    require(actual == expected, "Expected exactly the standalone arm64-v8a libraries")
    for path in expected:
        # ELF64, little endian, ET_DYN, EM_AARCH64. The full verifier
        # additionally checks exports, dependencies and alignment.
        with archive.open(path) as stream:
            header = stream.read(64)
        require(len(header) == 64 and header[:7] == b"\x7fELF\x02\x01\x01"
                and header[16:20] == b"\x03\x00\xb7\x00",
                f"{path} is not a shared arm64 library")
    stamp_path = "assets/libh2game.so.stamp"
    require(stamp_path in names and archive.getinfo(stamp_path).file_size <= 65536,
            "Missing or invalid Android stamp")
    stamp = archive.read(stamp_path)
    require(stamp == (pack / "libh2game.so.stamp").read_bytes()
            and stamp.rstrip().endswith(b" target aarch64-linux-android32"),
            "Missing or mismatched Android stamp")
    for name in ["default.xbe", "maps/mainmenu.map", "maps/shared.map", "maps/single_player_shared.map"]:
        path = pack / "disc" / name
        require(path.is_file() and path.stat().st_size > 0, f"Missing disc file {name}")
    image = xbe_hash(pack / "disc/default.xbe")
    require(stamp.startswith(f"xbe {image} ".encode()), "Game executable does not match the APK")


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
    # The Android loader cannot supply compiler-rt's outline atomic helpers.
    # A Rust cdylib may still link successfully with those imports unresolved.
    builtins = set()
    exports = set()
    for line in info.splitlines():
        row = line.split()
        if len(row) < 8 or row[4] not in ("GLOBAL", "WEAK") or row[5] != "DEFAULT":
            continue
        symbol = row[7].split("@")[0]
        if row[6] != "UND":
            exports.add(symbol)
        elif row[4] == "GLOBAL" and symbol.startswith("__aarch64_"):
            builtins.add(symbol)
    require(not builtins, f"{name} needs unresolved NDK builtins {sorted(builtins)}. "
            "Rebuild the standalone APK with the NDK compiler-rt archive.")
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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write-sidecar", action="store_true",
                      help="publish APK.sha256 after full SDK and NDK verification")
    mode.add_argument("--check-sidecar", action="store_true",
                      help="check a trusted preverified kit without Java or Android build tools")
    args = parser.parse_args()
    sidecar = args.apk.with_name(args.apk.name + ".sha256")
    if args.check_sidecar:
        # The receipt detects corruption in transit. The APK and receipt
        # must come from the same trusted builder. Android verifies signing
        # at install time.
        require(sidecar.is_file() and not sidecar.is_symlink()
                and sidecar.stat().st_size < 1024 and sidecar.read_bytes() == checksum(args.apk),
                "Quest APK checksum mismatch. Copy a fresh kit from the build Mac.")
        with zipfile.ZipFile(args.apk) as archive:
            check_contents(archive, args.pack)
        print("Verified prebuilt standalone APK and matching pack")
        return

    if args.write_sidecar:
        before = checksum(args.apk)
    sdk = Path(os.environ.get("ANDROID_HOME", Path.home() / "Library/Android/sdk"))
    ndk = Path(os.environ.get("H2_ANDROID_NDK", sdk / "ndk/27.0.12077973"))
    bt = sdk / "build-tools/34.0.0"
    subprocess.run([bt / "apksigner", "verify", args.apk], check=True)
    manifest = subprocess.check_output([bt / "aapt2", "dump", "badging", args.apk], text=True)
    require("package: name='com.h2recomp.quest.game'" in manifest, "Wrong application ID")
    with zipfile.ZipFile(args.apk) as archive, tempfile.TemporaryDirectory() as scratch:
        check_contents(archive, args.pack)
        for name in LIBS:
            lib = Path(scratch) / name
            with archive.open(f"lib/arm64-v8a/{name}") as source, lib.open("wb") as dest:
                shutil.copyfileobj(source, dest)
            verify_elf(lib, ndk)
    if args.write_sidecar:
        require(before == checksum(args.apk), "APK changed during verification. Retry with a stable build.")
        with tempfile.TemporaryDirectory(dir=args.apk.parent) as scratch:
            receipt = Path(scratch) / sidecar.name
            receipt.write_bytes(before)
            receipt.replace(sidecar)
        print(f"Wrote {sidecar}")
    print("Verified signed standalone APK and matching pack")


if __name__ == "__main__":
    try:
        main()
    except (OSError, zipfile.BadZipFile) as error:
        raise SystemExit(f"Could not verify Quest package: {error}") from None
