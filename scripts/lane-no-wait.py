#!/usr/bin/env python3
"""PreToolUse hook: lane agents never wait.

A lane (a subagent, or any agent in a `.claude/worktrees/<lane>` worktree
other than the coordinator's) writes code and reports. It does not start
background work and then sit idle for the notification, poll, sleep, or
watch: each wake-up reloads its whole context, and the coordinator
compiles and runs everything in one batch anyway.

Refused in a lane:

- Bash with `run_in_background`, or a command that runs `sleep`, `wait`,
  `rush watch` or a `while`/`until` polling loop.
- The Monitor, ScheduleWakeup and TaskOutput tools.
- Any compile or run: cargo (check, test, xtask, build, clippy), rustc,
  clang, make, buck, and `h2 build/emit/run/sim/serve/lab`. Lanes write
  code; only the coordinator compiles and tests, in one batch.

The coordinator's worktree is named in COORDINATOR_WORKTREES; the main
checkout is never a lane. Exit 2 blocks the call and shows the reason.
"""

import json
import os
import re
import sys

COORDINATOR_WORKTREES = {"d3d-frame-tail"}

BUILD = re.compile(
    r"(?:^|[;&|(\n]|\$\()\s*(?:\w+=\S*\s+)*(?:rtk\s+(?:proxy\s+)?)?"
    r"(?:(?:cargo|rustc|clang|ninja|make|buck2?)\b|h2\s+(?:build|emit|run|sim|serve|lab)\b)"
)

WAIT = re.compile(
    r"(?:^|[\s;&|(])(?:sleep|wait)\b"
    r"|\brush\s+watch\b"
    r"|(?:^|[\s;&|(])(?:while|until)\s"
)

REASON = (
    "lanes never wait: no background commands, sleep, wait, polling loops, "
    "Monitor, ScheduleWakeup or TaskOutput, and no compiling or running "
    "(cargo, rustc, clang, h2 build/run). Read the code, commit, push and "
    "report; the coordinator builds and tests"
)


def is_lane(data: dict) -> bool:
    if data.get("agent_id") or data.get("agent_type"):
        return True
    cwd = data.get("cwd") or os.environ.get("CLAUDE_PROJECT_DIR", "")
    m = re.search(r"/\.claude/worktrees/([^/]+)", cwd)
    return bool(m) and m.group(1) not in COORDINATOR_WORKTREES


def main() -> int:
    try:
        data = json.load(sys.stdin)
    except Exception:
        return 0
    if not is_lane(data):
        return 0
    tool = data.get("tool_name", "")
    if tool in ("Monitor", "ScheduleWakeup", "TaskOutput"):
        print(REASON, file=sys.stderr)
        return 2
    if tool == "Bash":
        inp = data.get("tool_input") or {}
        cmd = inp.get("command", "")
        if inp.get("run_in_background") or WAIT.search(cmd) or BUILD.search(cmd):
            print(REASON, file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
