#!/usr/bin/env python3
"""Move docs pages to the crate-mirror layout and repoint every citation.

    scripts/docs-move.py --only graphics/            # dry run (the default)
    scripts/docs-move.py --pages lane-m1.txt         # dry run over a page list
    scripts/docs-move.py --pages lane-m1.txt --apply # do it
    scripts/docs-move.py --all --apply               # every move row

The layout is docs/<group>/<crate>/<page>.md, with free topic folders below a
crate folder (docs/meta/docs-style.md, "Where a page lives"). The map is
scripts/docs-pathmap.tsv: `old<TAB>new<TAB>kind`, paths from the repo root.

  move     git mv now
  merge    a page folded into another; waits for its own lane, skipped here
  repoint  a deleted page; its citations go to `new`, or are dropped when
           `new` is `-` (only with --repoint, and refused while a `-` row
           is still cited)

Select rows with --only PREFIX (an old path prefix, with or without `docs/`;
repeatable), --pages FILE (any text: every `*.md` token is an old path, so a
lane's list from the plan works as it is) or --all. Nothing is selected by
default.

Steps (1 to 4 and 6 are all that is needed; 3 and 4 are idempotent, so rerun
them after a rebase):

  1 check   old exists, new is free, no two rows share a new path, the new
            folder passes docs-check's `tree` rule, no new path is also an old one
  2 move    git mv old new
  3 links   every relative link and image in every tracked .md page (docs,
            crate READMEs, root pages): resolve it from the page's old folder, map the target, write it relative to the
            page's new folder, keep #anchors
  4 paths   every `docs/....md` mention in tracked files under crates,
            platform, scripts, web, editors, content, deploy, .github, .claude,
            docs and the root pages; `§ n` and "Heading" suffixes stay
  5 index   docs/README.md links are repointed in place by step 3; regrouping
            its sections is a hand edit in the last lane
  6 verify  docs-check before and after; links, index, code and tree must be
            clean afterwards, and paths and code-sections may not grow

Dry run prints the summary of 1 to 4 and changes nothing.
"""

import argparse
import importlib.machinery
import importlib.util
import os
import posixpath
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PATHMAP = os.path.join(HERE, "docs-pathmap.tsv")

_loader = importlib.machinery.SourceFileLoader("docs_check", os.path.join(HERE, "docs-check.py"))
_spec = importlib.util.spec_from_loader("docs_check", _loader)
check = importlib.util.module_from_spec(_spec)
_loader.exec_module(check)
ROOT = check.ROOT

LINK = check.LINK
REFDEF = re.compile(r"^(\s{0,3}\[[^\]]+\]:\s*)(\S+)")
SCHEME = re.compile(r"^[a-z][a-z0-9+.-]*:", re.I)
MENTION = re.compile(r"(?<![A-Za-z0-9_/.\-])(docs/[A-Za-z0-9_/.\-]+\.md)(?![A-Za-z0-9_])")
FENCE = re.compile(r"^\s*(```|~~~)")
SCAN_DIRS = ["crates", "platform", "scripts", "web", "editors", "content", "deploy", ".github", ".claude", "docs"]
SCAN_ROOT = ["AGENTS.md", "README.md", "CONTRIBUTING.md", "HANDOVER.md", "justfile", "CLAUDE.md"]
SELF = {"scripts/docs-pathmap.tsv", "scripts/docs-move.py"}


def git(*args, check_rc=True):
    r = subprocess.run(["git", "-C", ROOT, *args], text=True, capture_output=True)
    if check_rc and r.returncode:
        sys.exit(f"git {' '.join(args)} failed: {r.stderr.strip()}")
    return r.stdout


def load_map():
    rows = []
    with open(PATHMAP, encoding="utf-8") as f:
        for line in f:
            if not line.strip() or line.startswith("#"):
                continue
            old, new, kind = line.rstrip("\n").split("\t")
            rows.append((old, new, kind))
    return rows


def select(rows, args):
    """The rows this run applies, and the problems with the selection."""
    problems = []
    by_old = {old: (old, new, kind) for old, new, kind in rows}
    chosen = {}
    if args.all:
        for r in rows:
            chosen[r[0]] = r
    for prefix in args.only:
        p = prefix if prefix.startswith("docs/") else "docs/" + prefix
        hit = [r for r in rows if r[0] == p or r[0].startswith(p.rstrip("/") + "/")]
        if not hit:
            problems.append(f"--only {prefix}: no pathmap row")
        for r in hit:
            chosen[r[0]] = r
    if args.pages:
        with open(args.pages, encoding="utf-8") as f:
            text = f.read()
        for tok in re.findall(r"[A-Za-z0-9_./\-]+\.md", text):
            p = tok if tok.startswith("docs/") else "docs/" + tok
            if p in by_old:
                chosen[p] = by_old[p]
            else:
                problems.append(f"{p}: in the page list but not in {os.path.basename(PATHMAP)}")
    kinds = {"move"} | ({"repoint"} if args.repoint else set())
    skipped = [r for r in chosen.values() if r[2] not in kinds]
    return [r for r in chosen.values() if r[2] in kinds], skipped, problems


def tracked_text_files():
    files = git("ls-files", "--", *SCAN_DIRS, *SCAN_ROOT).split("\n")
    return [f for f in files if f and f not in SELF and not f.startswith("docs/images/")]


def read(path):
    try:
        with open(os.path.join(ROOT, path), encoding="utf-8") as f:
            return f.read()
    except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
        return None


def rewrite_links(text, old_page, new_page, mp):
    """Step 3 on one page. Returns the new text and how many links changed."""
    old_dir, new_dir = posixpath.dirname(old_page), posixpath.dirname(new_page)
    count = 0

    def fix(target):
        nonlocal count
        if not target or target.startswith(("#", "/")) or SCHEME.match(target) or "%" in target:
            return target
        path, sep, rest = target.partition("#")
        path, qsep, query = path.partition("?")
        if not path:
            return target
        t0 = posixpath.normpath(posixpath.join(old_dir, path))
        if t0.startswith(".."):
            return target
        t1 = mp.get(t0, t0)
        if t1 == t0 and old_dir == new_dir:
            return target
        link = posixpath.relpath(t1, new_dir)
        if path.endswith("/") and not link.endswith("/"):
            link += "/"
        count += 1
        return link + (qsep + query) + (sep + rest)

    out, fenced = [], False
    for line in text.split("\n"):
        if FENCE.match(line):
            fenced = not fenced
        elif not fenced:
            line = LINK.sub(lambda m: m.group(0)[: m.start(1) - m.start()] + fix(m.group(1)) + m.group(0)[m.end(1) - m.start():], line)
            m = REFDEF.match(line)
            if m:
                line = m.group(1) + fix(m.group(2)) + line[m.end(2):]
        out.append(line)
    return "\n".join(out), count


def rewrite_mentions(text, mp):
    """Step 4 on one file: `docs/....md` mentions through the map."""
    n = 0

    def sub(m):
        nonlocal n
        new = mp.get(m.group(1))
        if new is None:
            return m.group(0)
        n += 1
        return new

    return MENTION.sub(sub, text), n


def check_rows(rows, selected, allrows, tracked):
    """Step 1. Returns the problems."""
    problems = []
    olds = {r[0] for r in allrows}
    seen = {}
    for old, new, kind in selected:
        if kind == "repoint":
            continue
        done = old not in tracked and new in tracked
        if old not in tracked and not done:
            problems.append(f"{old}: does not exist")
        if new in tracked and not done:
            problems.append(f"{old} -> {new}: target exists")
        if new in seen:
            problems.append(f"{old} and {seen[new]} both go to {new}")
        seen[new] = old
        why = check.tree_problem(new)
        if why:
            problems.append(f"{old} -> {new}: {why}")
        if new in olds:
            problems.append(f"{old} -> {new}: the target is also an old path in the map")
    return problems


def docs_check_counts():
    r = subprocess.run([sys.executable, os.path.join(HERE, "docs-check.py")], cwd=ROOT, text=True, capture_output=True)
    counts = {}
    for line in r.stderr.split("\n"):
        m = re.match(r"(\S+): (\d+) finding", line)
        if m:
            counts[m.group(1)] = int(m.group(2))
    return counts


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--apply", action="store_true", help="do it (the default is a dry run)")
    ap.add_argument("--only", action="append", default=[], metavar="PREFIX")
    ap.add_argument("--pages", metavar="FILE")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--repoint", action="store_true", help="also repoint citations of deleted pages")
    args = ap.parse_args()
    if not (args.only or args.pages or args.all):
        ap.error("select rows with --only, --pages or --all")

    allrows = load_map()
    selected, skipped, problems = select(allrows, args)
    tracked = set(git("ls-files", "docs").split("\n"))
    problems += check_rows(allrows, selected, allrows, tracked)

    moves = [(o, n) for o, n, k in selected if k == "move" and o in tracked]
    already = [(o, n) for o, n, k in selected if k == "move" and o not in tracked]
    mp = {o: n for o, n, k in selected if n != "-" and k in ("move", "repoint")}
    mp_all = {o: n for o, n, k in selected if k in ("move", "repoint")}

    # Step 3 and 4 over every tracked text file, computed from the state before the move.
    files = tracked_text_files()
    edits = {}  # old path -> (new path, new text)
    link_n = link_files = ment_n = ment_files = 0
    cite_code = cite_docs = 0
    dropped = {}
    for path in files:
        text = read(path)
        if text is None:
            continue
        new_path = mp.get(path, path)
        out = text
        if path.endswith(".md"):
            out, n = rewrite_links(out, path, new_path, mp)
            if n:
                link_n += n
                link_files += 1
        out, n = rewrite_mentions(out, mp)
        if n:
            ment_n += n
            ment_files += 1
            if path.startswith("docs/"):
                cite_docs += n
            else:
                cite_code += n
        for old, new in mp_all.items():
            if new == "-" and old in text:
                dropped[old] = dropped.get(old, 0) + text.count(old)
        if out != text or new_path != path:
            edits[path] = (new_path, out)
    for old, new, kind in selected:
        if kind == "repoint" and new == "-" and dropped.get(old):
            problems.append(f"{old}: a `-` row is still cited {dropped[old]} time(s); pick a target")

    groups = {}
    for _, n in moves:
        key = "/".join(n.split("/")[1:3]) if n.count("/") >= 3 else n.split("/")[1]
        groups[key] = groups.get(key, 0) + 1

    mode = "APPLY" if args.apply else "DRY RUN"
    print(f"docs-move ({mode})")
    print(f"  rows selected        {len(selected)}  (move {len(moves)}, already moved {len(already)}, skipped {len(skipped)}: " +
          ", ".join(sorted({k for *_, k in skipped})) + ")" if skipped else
          f"  rows selected        {len(selected)}  (move {len(moves)}, already moved {len(already)})")
    print(f"  pages to git mv      {len(moves)}")
    print(f"  relative links       {link_n} rewritten in {link_files} pages")
    print(f"  `docs/...md` mentions {ment_n} rewritten in {ment_files} files ({cite_code} outside docs, {cite_docs} inside)")
    print(f"  files written        {len(edits)}")
    print("  new folders          " + ", ".join(f"{k} {v}" for k, v in sorted(groups.items())))
    for p in problems:
        print(f"  PROBLEM {p}")
    if problems:
        print(f"{len(problems)} problem(s); nothing changed")
        return 1
    if not args.apply:
        return 0

    before = docs_check_counts()
    for old, new in moves:
        os.makedirs(os.path.dirname(os.path.join(ROOT, new)), exist_ok=True)
        if old.lower() == new.lower():
            tmp = old + ".docs-move"
            git("mv", old, tmp)
            git("mv", tmp, new)
        else:
            git("mv", old, new)
    for old, (new, text) in edits.items():
        with open(os.path.join(ROOT, new), "w", encoding="utf-8") as f:
            f.write(text)
    after = docs_check_counts()
    print("  verify (docs-check findings, before -> after)")
    bad = []
    for name in sorted(set(before) | set(after)):
        b, a = before.get(name, 0), after.get(name, 0)
        print(f"    {name:14} {b} -> {a}")
        if name in ("links", "index", "code", "tree") and a:
            bad.append(name)
        if name in ("paths", "code-sections") and a > b:
            bad.append(name)
    if bad:
        print("verify failed: " + ", ".join(bad))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
