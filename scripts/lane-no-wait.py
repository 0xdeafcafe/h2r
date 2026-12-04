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
- Any compile or run: cargo (build, clippy, run, a bare test), rustc,
  clang, make, buck, and `h2 build/emit/run/sim/serve/lab`, except the two
  lane forms below. The coordinator builds, boots and runs the full tests.

Allowed in a lane, alone in its command (`ALLOWED`):

- `cargo check -p <crate>...` with `--tests`, `--all-features`,
  `--no-default-features` or `--features <list>`.
- `cargo xtask test -p <crate>... -E '<filter>'`: the lane's own tests,
  by filter (a run with no `-E` filter is refused).

The coordinator's worktree is named in COORDINATOR_WORKTREES; the main
checkout is never a lane. Exit 2 blocks the call and shows the reason.
"""

import json
import os
import re
import sys

COORDINATOR_WORKTREES = {"d3d-frame-tail", "coord-integ", "6e6d380b"}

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
_TEST_ARGS = r"(?:\s+(?:-p\s+[\w-]+|--disc|-E\s+(?:'[^']*'|\"[^\"]*\")))+"
ALLOWED = [
    re.compile(_PREFIX + r"cargo\s+check" + _CHECK_ARGS + _SUFFIX),
    re.compile(_PREFIX + r"cargo\s+xtask\s+test" + _TEST_ARGS + _SUFFIX),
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
    # Both forms name their crates; a test run names its filter.
    return " -p " in cmd and ("xtask" not in cmd or " -E " in cmd)


WAIT = re.compile(
    r"(?:^|[\s;&|(])(?:sleep|wait)\b"
    r"|\brush\s+watch\b"
    r"|(?:^|[\s;&|(])(?:while|until)\s"
)

REASON = (
    "refused: lanes never wait (no background commands, sleep, wait, polling "
    "loops, Monitor, ScheduleWakeup or TaskOutput) and compile only through "
    "the two allowed forms, each ALONE in its own Bash command, nothing "
    "chained before it: `cargo check -p <crate> [--tests]` and `cargo xtask "
    "test -p <crate> [--disc] -E '<filter>'` (optionally `cd <dir> &&` first "
    "and `2>&1 | tail -N` after). Run your other commands separately; a "
    "refused compound command does not mean cargo is refused\n"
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
        if inp.get("run_in_background") or WAIT.search(code_only(cmd)) or (BUILD.search(code_only(cmd)) and not allowed(code_only(cmd))):
            print(REASON, file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
