#!/usr/bin/env python3
"""Move top-level folders and repoint every path that names them.

Usage: python3 scripts/root-move.py [--apply]

The moves are MOVES below. Two kinds of reference are rewritten in every
tracked text file:

- Root-anchored: `platform/apple/...`, `//build-support/buck:...`. Only
  when the segment after the moved prefix exists in the old tree, and the
  prefix starts a token (or follows `//`, or a repo-root variable).
- Relative: `../../platform/...` from any file, and `../..` paths inside a
  moved file that leave it. Each is resolved against the file's old folder;
  when the target or the file moves, the path is recomputed.

Other branches: merge master, then run this script with --apply on the
branch's own new files; it only rewrites paths that still name the old
folders.
"""
import os
import re
import subprocess
import sys

MOVES = [
    ("art/", "content/"),
    ("assets/ui/", "content/ui/"),
    ("build-support/", "build/"),
    ("toolchains/", "build/toolchains/"),
    ("third-party/", "build/third-party/"),
    ("platform/", "ship/platform/"),
    ("deploy/", "ship/deploy/"),
    ("editors/", "crates/tools/rules-editors/"),
]
ROOT_VARS = ("root/", "ROOT/", "root}/", "ROOT}/", "REPO/", "repo/", "REPO}/", "h2recomp/", "h2r/", "workspace/")
TOKEN_BEFORE = set(" \t\n\"'`([<{=,:;*|!>")

REPO = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()


def moved(path):
    """New repo-relative path for an old one, or None."""
    p = path if path.endswith("/") else path + "/"
    for old, new in MOVES:
        if p.startswith(old):
            return (new + p[len(old):]).rstrip("/") if not path.endswith("/") else new + p[len(old):]
    return None


def exists_old(rel):
    return os.path.exists(os.path.join(REPO, rel.rstrip("/")))


ANCHOR = re.compile("|".join(re.escape(o) for o, _ in sorted(MOVES, key=lambda m: -len(m[0]))))
REL = re.compile(r"(?:\./)?(?:\.\./)+[\w@.+\-/]*")


def rewrite(file_rel, text):
    changes = []
    out = []
    i = 0
    file_dir = os.path.dirname(file_rel)
    new_file = moved(file_rel) or file_rel
    new_dir = os.path.dirname(new_file)
    # Relative paths first, then root-anchored, in one left-to-right scan.
    pos = 0
    pieces = []
    for m in REL.finditer(text):
        tok = m.group(0)
        start = m.start()
        if start > 0 and (text[start - 1].isalnum() or text[start - 1] in "_-."):
            continue
        # Trim trailing punctuation that isn't part of a path.
        core = tok
        while core and (core[-1] in ",;:" or core.endswith(".") and not core.endswith("..")):
            core = core[:-1]
        target = os.path.normpath(os.path.join(file_dir, core))
        if target.startswith(".."):
            continue
        if not exists_old(target):
            continue
        new_target = moved(target) or moved(target + "/") or target
        new_target = new_target.rstrip("/")
        if new_target == target and new_file == file_rel:
            continue
        rel = os.path.relpath(new_target, new_dir or ".")
        if core.endswith("/") and not rel.endswith("/"):
            rel += "/"
        if core.startswith("./") and not rel.startswith("."):
            rel = "./" + rel
        if rel == core:
            continue
        pieces.append((start, start + len(core), rel))
    for m in ANCHOR.finditer(text):
        start = m.start()
        if any(a <= start < b for a, b, _ in pieces):
            continue
        before = text[max(0, start - 8):start]
        ok = start == 0 or text[start - 1] in TOKEN_BEFORE or before.endswith("//") and (start < 3 or text[start - 3] in TOKEN_BEFORE) or any(before.endswith(v) for v in ROOT_VARS)
        if not ok:
            continue
        old = m.group(0)
        if old == "toolchains/" and text[m.end():m.end() + 1] == "/":
            continue  # the Buck cell `toolchains//`
        seg = re.match(r"[\w@.+\-]+", text[m.end():])
        if not seg or not exists_old(old + seg.group(0).rstrip(".")):
            continue
        new = dict(MOVES)[old]
        pieces.append((start, m.end(), new))
    pieces.sort()
    for a, b, rep in pieces:
        out.append(text[pos:a])
        out.append(rep)
        changes.append((text[a:b], rep))
        pos = b
    out.append(text[pos:])
    return "".join(out), changes


def main():
    apply = "--apply" in sys.argv
    files = subprocess.check_output(["git", "ls-files"], cwd=REPO, text=True).split("\n")
    total = 0
    edits = {}
    for f in files:
        if not f or f.endswith((".lock", ".pbxproj")) or "/third_party/" in f:
            continue
        p = os.path.join(REPO, f)
        if not os.path.isfile(p) or os.path.islink(p):
            continue
        try:
            text = open(p, encoding="utf-8").read()
        except (UnicodeDecodeError, OSError):
            continue
        new_text, changes = rewrite(f, text)
        if changes:
            total += len(changes)
            edits[f] = new_text
            for a, b in changes:
                print(f"{f}: {a} -> {b}")
    print(f"{total} rewrites in {len(edits)} files", file=sys.stderr)
    if not apply:
        return
    for f, t in edits.items():
        open(os.path.join(REPO, f), "w", encoding="utf-8").write(t)
    for old, new in MOVES:
        src = old.rstrip("/")
        dst = new.rstrip("/")
        if not os.path.exists(os.path.join(REPO, src)):
            continue
        os.makedirs(os.path.dirname(os.path.join(REPO, dst)) or REPO, exist_ok=True)
        if os.path.exists(os.path.join(REPO, dst)):
            for child in sorted(os.listdir(os.path.join(REPO, src))):
                subprocess.check_call(["git", "mv", f"{src}/{child}", f"{dst}/{child}"], cwd=REPO)
        else:
            subprocess.check_call(["git", "mv", src, dst], cwd=REPO)


main()
