"""Check every transferred Quest file before the launcher can use the pack."""

import hashlib
from pathlib import Path
import subprocess
import sys


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def verify(adb, directory, pack):
    # The command has only fixed paths. Never use a name read from the device
    # as a path on the Mac or as an argument to a remote shell.
    query = rf"cd {directory} && find disc bootcache -type f -exec sha256sum {{}} \;"
    print("Checking the disc and boot cache on the headset…", flush=True)
    remote = subprocess.Popen([adb, "shell", query], stdout=subprocess.PIPE, text=True)
    with remote:
        expected = {
            file.relative_to(pack).as_posix(): digest(file)
            for name in ("disc", "bootcache")
            for file in (pack / name).rglob("*")
            if file.is_file()
        }
        output, _ = remote.communicate()
        if remote.returncode:
            raise SystemExit("Could not read headset checksums. Reconnect and run push-game.sh.")
    for attempt in range(2):
        actual = {}
        for row in output.splitlines():
            fields = row.split(maxsplit=1)
            if len(fields) == 2:
                actual[fields[1]] = fields[0]
        missing = [path for path, sha in expected.items() if actual.get(path) != sha]
        if not missing:
            print(f"Verified {len(expected)} game files on Quest.")
            return
        if attempt or not actual.keys() & expected.keys():
            raise SystemExit(f"Quest file check failed for {missing[0]}. Run push-game.sh again.")
        # --sync can skip a stale file with the right timestamp. Retry only
        # the affected files, unconditionally, and check again before publish.
        for path in missing:
            print(f"Recopying {path}", flush=True)
            subprocess.run([adb, "push", pack / path, f"{directory}/{path}"], check=True)
        output = subprocess.check_output([adb, "shell", query], text=True)


if __name__ == "__main__":
    verify(sys.argv[1], sys.argv[2], Path(sys.argv[3]))
