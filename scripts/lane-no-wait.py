#!/usr/bin/env python3
"""PreToolUse hook: lane agents never wait.

A lane (a subagent) writes code and reports. It does not start
background work and then sit idle for the notification, poll, sleep, or
watch: each wake-up reloads its whole context, and the coordinator
compiles and runs everything in one batch anyway.

Refused in a lane:

- Bash with `run_in_background`, or a command that runs `sleep`, `wait`,
  `rush watch` or a `while`/`until` polling loop.
- The Monitor, ScheduleWakeup and TaskOutput tools.
- Any compile or run: cargo (build, clippy, run, a bare test), rustc,
  clang, make, buck, `cargo xtask test`, and `h2 build/emit/run/sim/serve/lab`,
  except the lane form below. The coordinator builds, boots and runs the
  tests: a lane's test binaries linked 30 GB or more per lane target and
  filled the Builds volume.

Allowed in a lane, alone in its command (`ALLOWED`):

- `cargo check -p <crate>...` with `--tests`, `--all-features`,
  `--no-default-features` or `--features <list>`.

A main session is never a lane. Exit 2 blocks the call and shows the reason.
"""

import json
import os
import re
import sys

BUILD = re.compile(
    r"(?:^|[;&|(\n]|\$\()\s*(?:\w+=\S*\s+)*(?:rtk\s+(?:proxy\s+)?)?"
    r"(?:(?:cargo|rustc|clang|ninja|make|buck2?)\b|h2\s+(?:build|emit|run|sim|serve|lab)\b)"
)

# The two lane forms, as the whole command (an optional `cd <dir> &&`
# first, an optional `2>&1 | tail/head/grep ...` after).
_CRATES = r"(?:\s+-p\s+[\w-]+)+"
# The job pool hook puts its assignment and `nice -n 10` before the cargo.
_PREFIX = r"^\s*(?:cd\s+\S+\s*&&\s*)?(?:\w+=\S*\s+)*(?:nice\s+-n\s+\d+\s+)?(?:rtk\s+(?:proxy\s+)?)?"
_SUFFIX = r"(?:\s+2>&1)?(?:\s*\|\s*(?:tail|head|grep|rg)\b[^;&|`$()]*)*\s*$"
# `-p <crate>` and the flags in any order.
_CHECK_ARGS = r"(?:\s+(?:-p\s+[\w-]+|--tests|--all-features|--no-default-features|--features[ =][\w,-]+|--quiet|-q))+"
ALLOWED = [
    re.compile(_PREFIX + r"cargo\s+check" + _CHECK_ARGS + _SUFFIX),
]


def code_only(cmd: str) -> str:
    """The command with heredoc bodies and quoted strings blanked: a word
    like `wait` in a file being written, a commit message or a python
    edit is text, not a command."""
    out, lines, i = [], cmd.split("\n"), 0
    while i < len(lines):
        line = lines[i]
        out.append(line)
        m = re.search(r"<<-?\s*['\"]?(\w+)['\"]?", line)
        i += 1
        if m:
            end = m.group(1)
            while i < len(lines) and lines[i].strip() != end:
                i += 1
            i += 1
    text = "\n".join(out)
    return re.sub(r"'[^']*'|\"(?:[^\"\\\\]|\\\\.)*\"", "''", text)


def allowed(cmd: str) -> bool:
    if "\n" in cmd.strip() or not any(a.match(cmd) for a in ALLOWED):
        return False
    # The form names its crates.
    return " -p " in cmd


WAIT = re.compile(
    r"(?:^|[\s;&|(])(?:sleep|wait)\b"
    r"|\brush\s+watch\b"
    r"|(?:^|[\s;&|(])(?:while|until)\s"
)

REASON = (
    "refused: lanes never wait (no background commands, sleep, wait, polling "
    "loops, Monitor, ScheduleWakeup or TaskOutput) and compile only through "
    "`cargo check -p <crate> [--tests]`, ALONE in its own Bash command "
    "(optionally `cd <dir> &&` first and `2>&1 | tail -N` after). Lanes run "
    "no tests: write them and name them in the report; the coordinator runs "
    "them (test binaries filled the shared build disk)\n"
)


def is_lane(data: dict) -> bool:
    # Only a subagent is a lane: Claude Code names it in the hook's input.
    # A main session is never one, whatever worktree it runs in (a
    # coordinator in `.claude/worktrees/<name>` was refused builds, runs
    # and waits it needed).
    return bool(data.get("agent_id") or data.get("agent_type"))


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
        if inp.get("run_in_background") or WAIT.search(code_only(cmd)) or (BUILD.search(code_only(cmd)) and not allowed(code_only(cmd))):
            print(REASON, file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
