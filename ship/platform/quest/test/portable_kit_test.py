#!/usr/bin/env python3
"""Exercise the portable installer offline, with no SDK, Java or attached headset."""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
import zipfile

sys.dont_write_bytecode = True
import verify_native as verify

ROOT = Path(__file__).resolve().parents[1]


class PortableKitTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(prefix="Quest kit ")
        self.addCleanup(work.cleanup)
        self.kit = Path(work.name)
        self.apk = self.kit / "h2quest-game.apk"
        self.receipt = self.kit / "h2quest-game.apk.sha256"
        self.pack = self.kit / "pack"
        (self.pack / "disc/maps").mkdir(parents=True)
        (self.pack / "bootcache").mkdir()
        for name in ("mainmenu.map", "shared.map", "single_player_shared.map"):
            (self.pack / "disc/maps" / name).write_bytes(b"map")
        image = self.pack / "disc/default.xbe"
        image.write_bytes(b"test game")
        stamp = f"xbe {verify.xbe_hash(image)} abi 2 target aarch64-linux-android32\n".encode()
        (self.pack / "libh2game.so.stamp").write_bytes(stamp)
        header = bytearray(64)
        header[:7] = b"\x7fELF\x02\x01\x01"
        header[16:20] = b"\x03\x00\xb7\x00"
        self.entries = {f"lib/arm64-v8a/{name}": bytes(header) for name in verify.LIBS}
        self.entries["AndroidManifest.xml"] = b"test manifest"
        self.entries["assets/libh2game.so.stamp"] = stamp
        self.write_apk(self.entries)
        self.args = ["verify_native.py", str(self.apk), "--pack", str(self.pack)]

    def write_apk(self, entries):
        with zipfile.ZipFile(self.apk, "w") as archive:
            for name, data in entries.items():
                archive.writestr(name, data)

    def sign_fixture(self):
        # Simulate only SDK/NDK calls. Run the real verification flow and
        # check that every library passed the full verifier before publishing.
        with mock.patch.object(sys, "argv", self.args + ["--write-sidecar"]), \
             mock.patch.object(subprocess, "run") as signer, \
             mock.patch.object(subprocess, "check_output", return_value="package: name='com.h2recomp.quest.game'"), \
             mock.patch.object(verify, "verify_elf") as elf:
            verify.main()
            signer.assert_called_once()
            self.assertEqual({c.args[0].name for c in elf.call_args_list}, set(verify.LIBS))
        sha = hashlib.sha256(self.apk.read_bytes()).hexdigest()
        self.assertEqual(self.receipt.read_text(), f"{sha}  h2quest-game.apk\n")

    def check(self):
        with mock.patch.object(sys, "argv", self.args + ["--check-sidecar"]), \
             mock.patch.object(subprocess, "Popen", side_effect=AssertionError("offline verification ran a tool")):
            verify.main()

    def test_unresolved_ndk_builtin_stops_installation(self):
        lib = self.kit / "libquest_host.so"
        info = "Machine: AArch64\nType: DYN\nLOAD segment 0x4000\n"
        info += "".join(f"1: 000100 16 FUNC GLOBAL DEFAULT 11 {name}\n"
                        for name in verify.LIBS[lib.name])
        info += "2: 000000 0 FUNC GLOBAL DEFAULT UND __aarch64_cas4_acq_rel\n"
        with mock.patch.object(subprocess, "check_output", return_value=info):
            with self.assertRaisesRegex(SystemExit, "__aarch64_cas4_acq_rel"):
                verify.verify_elf(lib, self.kit)
        with mock.patch.object(subprocess, "check_output", return_value=info.replace(" UND ", " 11 ")):
            verify.verify_elf(lib, self.kit)

    def test_receipt_requires_full_verification(self):
        with mock.patch.object(sys, "argv", self.args + ["--write-sidecar"]), \
             mock.patch.object(subprocess, "run", side_effect=subprocess.CalledProcessError(1, "apksigner")), \
             self.assertRaises(subprocess.CalledProcessError):
            verify.main()
        self.assertFalse(self.receipt.exists())
        self.sign_fixture()
        self.check()
        with self.apk.open("ab") as stream:
            stream.write(b"changed")
        with self.assertRaisesRegex(SystemExit, "checksum"):
            self.check()

    def test_offline_structure_checks_even_with_matching_hash(self):
        lib = "lib/arm64-v8a/libquest_host.so"
        missing = dict(self.entries)
        missing.pop(lib)
        for entries, message in [
            (missing, "exactly"),
            ({**self.entries, "classes2.dex": b"code"}, "DEX"),
            ({**self.entries, "lib/x86/extra.so": b"code"}, "exactly"),
            ({**self.entries, lib: bytes(64)}, "shared arm64"),
            ({**self.entries, "assets/libh2game.so.stamp": b"other"}, "stamp"),
        ]:
            with self.subTest(message=message):
                self.write_apk(entries)
                self.receipt.write_bytes(verify.checksum(self.apk))
                with self.assertRaisesRegex(SystemExit, message):
                    self.check()
        self.write_apk(self.entries)
        self.receipt.write_bytes(verify.checksum(self.apk))
        (self.pack / "disc/default.xbe").write_bytes(b"different")
        with self.assertRaisesRegex(SystemExit, "executable"):
            self.check()

    def test_installer_pins_the_selected_headset_through_launch(self):
        self.sign_fixture()
        for script in ["install.command", "check.command", "check_launch.py", "setup.sh", "push-game.sh", "verify_transfer.py"]:
            shutil.copy2(ROOT / script, self.kit)
        (self.kit / "test").mkdir()
        shutil.copy2(ROOT / "test/verify_native.py", self.kit / "test")
        for tool in ["brew", "java", "keytool", "sdkmanager"]:
            stub = self.kit / tool
            stub.write_text("#!/bin/sh\nexit 91\n")
            stub.chmod(0o755)
        adb = self.kit / "adb"
        adb.write_text("""#!/usr/bin/env python3
import hashlib, os, pathlib, sys
root = pathlib.Path(__file__).parent
args = sys.argv[1:]
with (root / 'calls').open('a') as log:
    print(' '.join(args), file=log)
if args == ['-d', 'get-serialno']:
    print('fixture-quest')
    sys.exit(0)
assert os.environ['ANDROID_SERIAL'] == 'fixture-quest'
if args[0] == 'shell' and 'head -c 48' in args[1]:
    print('since=1700000000')
    print('pid=909')
    print(os.environ.get('MARKER', 'frame 1452'))
elif args[:2] == ['shell', 'getprop']:
    print('Quest 3')
elif args[:2] == ['shell', 'pidof']:
    sys.exit(1)
elif args[:2] == ['shell', 'pm']:
    print('package:/data/app/base.apk')
elif args[0] == 'shell' and args[1].startswith('cd '):
    for path in (root / 'pack/disc').rglob('*'):
        if path.is_file():
            print(hashlib.sha256(path.read_bytes()).hexdigest(), path.relative_to(root / 'pack'))
elif args[0] == 'install' and os.environ.get('REFUSE'):
    sys.exit(1)
""")
        adb.chmod(0o755)
        env = dict(os.environ, HOME=str(self.kit), PATH=f"{self.kit}:{os.environ['PATH']}",
                   ANDROID_SERIAL="", REFUSE="", JAVA_HOME=str(self.kit / "missing-jdk"),
                   ANDROID_HOME=str(self.kit / "missing-sdk"), H2_ANDROID_NDK=str(self.kit / "missing-ndk"))
        calls = self.kit / "calls"

        def run(**flags):
            calls.write_text("")
            result = subprocess.run([self.kit / "install.command"], env={**env, **flags},
                                    capture_output=True, text=True)
            return result, calls.read_text().splitlines()

        result, log = run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(log.count("-d get-serialno"), 1)
        self.assertIn(f"install -r {self.apk}", log)
        self.assertIn("mv -f libh2game.so.stamp.pending libh2game.so.stamp", "\n".join(log))
        self.assertIn("shell am start -W -n com.h2recomp.quest.game/android.app.NativeActivity", log)
        self.assertIn("game frame in 1.45 s", result.stdout)

        result, log = run(MARKER="failed 23")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("startup or runtime error", result.stderr)
        calls.write_text("")
        report = subprocess.run([self.kit / "check.command"], env={**env, "ANDROID_SERIAL": "fixture-quest"},
                                capture_output=True, text=True, check=True)
        self.assertIn("game frame in 1.45 s", report.stdout)
        self.assertFalse(any(line.startswith(("install ", "push ", "shell am ", "logcat "))
                             for line in calls.read_text().splitlines()))

        result, log = run(ANDROID_SERIAL="fixture-quest", REFUSE="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("-d get-serialno", log)
        self.assertEqual(log[-1], f"install -r {self.apk}")

        self.receipt.write_text("corrupt")
        result, log = run()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum mismatch", result.stderr)
        self.assertFalse(any(line.startswith(("install ", "push ", "shell am ")) for line in log))

        self.receipt.unlink()
        result, log = run()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(log, [])

        viewer = self.kit / "h2quest.apk"
        viewer.write_bytes(b"test viewer")
        receipt = self.kit / "h2quest.apk.sha256"
        receipt.write_bytes(verify.checksum(viewer))
        result, log = run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"install -r {viewer}", log)
        self.assertEqual(log[-1], "shell am start -W -n com.h2recomp.quest/android.app.NativeActivity")
        self.assertFalse(any(line.startswith("push ") for line in log))
        viewer.write_bytes(b"corrupted")
        result, log = run()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(log, [])


if __name__ == "__main__":
    unittest.main()
