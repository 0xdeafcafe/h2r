#!/usr/bin/env python3
"""Queue the art in content/ui/art/generate.yaml for review in Studio.

    scripts/ui-art-generate.py            # every job that has no art yet
    scripts/ui-art-generate.py --dry-run  # print the jobs, call nothing
    scripts/ui-art-generate.py icon-video # only these ids

Calls `h2 studio image.generate` with `review:` set; the owner's Accept in
Studio's Review panel writes the slot (docs/extensions/game/adding-ui.md, "Art for a
new screen"). A job whose review is accepted or still open is skipped; one
with changes asked is regenerated with the owner's comment added.
Studio must run with H2_IMAGEGEN=codex and H2_IMAGEGEN_CODEX_MODEL=gpt-6.2-astra.
"""
import json
import os
import subprocess
import sys
import time

try:
    import yaml
except ImportError:
    sys.exit("ui-art-generate: needs PyYAML (python3 -m pip install pyyaml)")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MANIFEST = os.path.join(ROOT, "content/ui/art/generate.yaml")
WANT = {"H2_IMAGEGEN": "codex", "H2_IMAGEGEN_CODEX_MODEL": "gpt-6.2-astra"}


def studio(method, params=None):
    args = ["h2", "studio", method] + ([json.dumps(params)] if params is not None else [])
    r = subprocess.run(args, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"ui-art-generate: `h2 studio {method}` failed: {(r.stderr or r.stdout).strip()}")
    return json.loads(r.stdout) if r.stdout.strip() else {}


def finish(job):
    # Studio makes one picture at a time: wait for this one before the next.
    while True:
        r = studio("image.result", {"id": job})
        if r.get("state") != "running":
            return r
        time.sleep(5)


def wait_idle():
    # A job already running (an earlier run's, or the owner's) goes first.
    r = studio("image.result")
    if r.get("state") == "running":
        finish(r["id"])


def check_studio():
    # No Studio method reports its image source or model, so this checks
    # the environment this shell passes on (Studio is started from it) and
    # that the socket answers. The first answer's `generator` is checked too.
    bad = [f"{k}={v}" for k, v in WANT.items() if os.environ.get(k) != v]
    if bad:
        sys.exit("ui-art-generate: set " + " and ".join(bad) + " on the Studio process "
                 "(docs/runtime/switches.md), restart Studio, and run this from the same environment")
    methods = studio("session.methods")
    if "image.generate" not in json.dumps(methods):
        sys.exit("ui-art-generate: Studio does not offer image.generate")


def main():
    argv = [a for a in sys.argv[1:] if not a.startswith("--")]
    dry = "--dry-run" in sys.argv
    man = yaml.safe_load(open(MANIFEST))
    jobs = [j for j in man["jobs"] if not argv or j["id"] in argv]
    if not dry:
        check_studio()
    reviews = {} if dry else {i["title"]: i for i in studio("review.list").get("items", [])}
    queued = 0
    for j in jobs:
        title = f'{j["id"]}: {j["title"]}'
        if j.get("blocked"):
            print(f'skip {j["id"]}: blocked, {j["blocked"]}')
            continue
        old = reviews.get(title)
        style = man["style"]
        if j.get("style"):
            style = man.get("styles", {}).get(j["style"])
            if not style:
                sys.exit(f'ui-art-generate: job {j["id"]} names style {j["style"]!r}, '
                         f'which is not in styles: in {MANIFEST}')
        prompt = f'{j["prompt"]} {style}'
        if old and old["state"] in ("accepted", "pending"):
            print(f'skip {j["id"]}: review is {old["state"]}')
            continue
        if old and old["state"] == "changes_asked":
            prompt += f' Owner feedback: {old.get("comment", "")}'
        params = {
            "prompt": prompt,
            "references": j.get("references", []),
            "bitmap": j["bitmap"],
            "image": j.get("image", 0),
            "review": {"title": title, "note": j["review"].get("note", "")},
        }
        if j.get("image") == "new":
            params["like"] = j.get("like", 0)
            if "size" in j:
                params["size"] = j["size"]
        if dry:
            print(f'would run {j["id"]}: {json.dumps(params)[:160]}')
            continue
        wait_idle()
        r = studio("image.generate", params)
        if r.get("generator") != "codex":
            sys.exit(f'ui-art-generate: Studio generates with {r.get("generator")!r}, not codex; '
                     f'job {j["id"]} was started, discard it in the Review panel')
        queued += 1
        done = finish(r["id"])
        print(f'queued {j["id"]}: job {r.get("id")}, review {r.get("review")}, '
              f'{done.get("state")} {done.get("error", "")}'.rstrip(), flush=True)
    comp = man.get("composites", {})
    if comp:
        print(f'{len(comp.get("skulls", {}))} skull composites are listed, not run: '
              'they are a package build step (docs/extensions/game/adding-ui.md)')
    print(f"{queued} queued")


if __name__ == "__main__":
    main()
