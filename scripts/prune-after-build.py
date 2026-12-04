#!/usr/bin/env python3
"""PostToolUse hook for coding agents: sweep the target after a build.

After a Bash command that ran `cargo` or `h2 build`/`h2 emit`
(.claude/settings.json), starts scripts/prune-target-after in the
background for the worktree the command ran in. The sweep drops what the
build left behind (docs/dev/build-speed.md, "After every build"). Never
blocks and never fails the command.
"""

import json
import os
import re
import subprocess
import sys

BUILD = re.compile(r"(?:^|[\s;&|(])(?:cargo\s|(?:\S*/)?h2\s+(?:build|emit)\b)")
# Sweeping or pruning is not a build.
SKIP = re.compile(r"cargo\s+xtask\s+prune|prune-target-after|cargo-after")


def is_build(command: str) -> bool:
    return bool(BUILD.search(command)) and not SKIP.search(command)


def worktree_dir(command: str, cwd: str) -> str:
    m = re.match(r"^\s*cd\s+(\S+)\s*(?:&&|;)", command)
    if m:
        d = os.path.expanduser(m.group(1).strip("'\""))
        return d if os.path.isabs(d) else os.path.join(cwd, d)
    return cwd


def main() -> int:
    try:
        event = json.load(sys.stdin)
    except ValueError:
        return 0
    command = (event.get("tool_input") or {}).get("command") or ""
    if not is_build(command):
        return 0
    here = os.path.dirname(os.path.abspath(__file__))
    try:
        top = subprocess.run(
            ["git", "-C", worktree_dir(command, event.get("cwd") or os.getcwd()), "rev-parse", "--show-toplevel"],
            capture_output=True, text=True, timeout=10,
        ).stdout.strip()
        if top:
            subprocess.Popen(
                [os.path.join(here, "prune-target-after"), top],
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
    except Exception:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
