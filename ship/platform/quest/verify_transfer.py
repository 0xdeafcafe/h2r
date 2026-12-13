"""Check every transferred Quest file before the launcher can use the pack."""

import hashlib
from pathlib import Path
import re
import shlex
import subprocess
import sys


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def prepare(adb, directory, pack, incoming):
    # Some Quest builds let the USB shell create directories in Android/data
    # while the sync service's secure_mkdirs fails there. Make every parent
    # before either push, including empty directories and imported tag trees.
    parents = []
    for name, prefix in (("disc", ""), ("bootcache", f"{incoming}/")):
        root = pack / name
        if not root.is_dir():
            raise SystemExit(f"Missing Quest {name} directory")
        parents.append(prefix + name)
        for path in root.rglob("*"):
            if path.is_symlink():
                raise SystemExit(f"Unexpected link in Quest pack: {path}")
            if path.is_dir():
                parents.append(prefix + path.relative_to(pack).as_posix())
    base = f"cd {shlex.quote(directory)} && mkdir -p"
    command = base
    for parent in parents:
        arg = " " + shlex.quote(parent)
        if len((command + arg).encode()) > 8192:
            subprocess.run([adb, "shell", command], check=True)
            command = base
        command += arg
    subprocess.run([adb, "shell", command], check=True)


def verify(adb, directory, pack, incoming):
    # The command has only fixed paths. Never use a name read from the device
    # as a path on the Mac or as an argument to a remote shell.
    # Imported stores contain many small tag files. Batch hashes instead of
    # starting an Android process per file. NUL delimiters preserve spaces.
    query = f"cd {directory} && find disc {incoming}/bootcache -type f -print0 | xargs -0 -n 128 sha256sum"
    print("Checking the disc and boot cache on the headset…", flush=True)
    remote = subprocess.Popen([adb, "shell", query], stdout=subprocess.PIPE, text=True)
    with remote:
        expected = {
            f"{prefix}{file.relative_to(pack).as_posix()}": digest(file)
            for name, prefix in (("disc", ""), ("bootcache", f"{incoming}/"))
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
        unexpected = [path for path in actual if path.startswith(f"{incoming}/") and path not in expected]
        if unexpected:
            raise SystemExit("Unexpected file in staged Quest boot cache. Run push-game.sh again.")
        if not missing:
            print(f"Verified {len(expected)} game files on Quest.")
            return
        if attempt or not actual.keys() & expected.keys():
            raise SystemExit(f"Quest file check failed for {missing[0]}. Run push-game.sh again.")
        # --sync can skip a stale file with the right timestamp. Retry only
        # the affected files, unconditionally, and check again before publish.
        for path in missing:
            print(f"Recopying {path}", flush=True)
            subprocess.run([adb, "push", pack / path.removeprefix(f"{incoming}/"), f"{directory}/{path}"], check=True)
        output = subprocess.check_output([adb, "shell", query], text=True)


if __name__ == "__main__":
    if not re.fullmatch(r"\.h2-pack-[a-f0-9]{32}", sys.argv[4]):
        raise SystemExit("Invalid Quest staging name")
    action = {"prepare": prepare, "verify": verify}[sys.argv[5] if len(sys.argv) > 5 else "verify"]
    action(sys.argv[1], sys.argv[2], Path(sys.argv[3]), sys.argv[4])
