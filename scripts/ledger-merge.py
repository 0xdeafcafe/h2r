#!/usr/bin/env python3
"""Git merge driver for the seam ledgers (crates/rewrites/sim-bridge/*-ledger.toml).

    git config merge.ledger-min.driver 'python3 scripts/ledger-merge.py %O %A %B'

Each `store = n` line is a ratchet ceiling that only falls, and every lane
lowers its own lines, so both sides' edits conflict on every merge. This
merges the text with `git merge-file --union` (comment edits from both sides
are kept), then each table's `store = n` lines collapse to one at the lower
count. A ceiling at or above the true count passes the ratchet test; bless it
down to the measured count after the merge:

    SEAM_LEDGER_BLESS=1 cargo xtask test -p sim-bridge -E 'test(seam_ratchet)'

A side that raised a count loses to the lower one, so the ratchet test fails
and names it: a raise stays a reviewed change.
"""
import os
import re
import subprocess
import sys

LINE = re.compile(r"^(\s*([a-z_]+)\s*=\s*)(\d+)\s*$")
HEAD = re.compile(r"^\s*\[([a-z_]+)\]\s*$")


def counts(text: str) -> dict:
    """Each table's `store = n` lines, by (table, store)."""
    out, table = {}, None
    for line in text.splitlines():
        if h := HEAD.match(line):
            table = h.group(1)
        elif (m := LINE.match(line)) and table is not None:
            out[(table, m.group(2))] = int(m.group(3))
    return out


def blank(path: str, to: str) -> None:
    """`path` with every count replaced by `@`, written to `to`."""
    text = open(path).read()
    open(to, "w").write("\n".join(
        LINE.sub(lambda m: m.group(1) + "@", l) for l in text.splitlines()) + "\n")


def main(base: str, ours: str, theirs: str) -> int:
    o, t = counts(open(ours).read()), counts(open(theirs).read())
    names = [f"{x}.ledger-blank" for x in (base, ours, theirs)]
    for src, dst in zip((base, ours, theirs), names):
        blank(src, dst)
    # The numbers are blanked, so only real comment edits can conflict;
    # --union keeps both sides of those.
    merged = subprocess.run(["git", "merge-file", "-p", "--union", names[1], names[0], names[2]],
                            capture_output=True, text=True).stdout
    out, table = [], None
    for line in merged.splitlines():
        if h := HEAD.match(line):
            table = h.group(1)
        elif (m := re.match(r"^(\s*([a-z_]+)\s*=\s*)@\s*$", line)) and table is not None:
            key = (table, m.group(2))
            vals = [v for v in (o.get(key), t.get(key)) if v is not None]
            line = m.group(1) + str(min(vals))
        out.append(line)
    open(ours, "w").write("\n".join(out) + "\n")
    for n in names:
        os.remove(n)
    return 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:4]))
