#!/usr/bin/env python3
"""A level boot's load phases from a lab run's frames.csv and run.log.

    python3 scripts/load-phases.py RUN_DIR [RUN_DIR ...]

RUN_DIR is a fetched `h2 lab run|bench` directory (frames.csv, run.log) of
a `--level` boot. The phases, on the frame-stats clock (zero at the
process's first frame-stats use, after the module loads):

- menu:      the first present to the last one before the loading widget;
- open:      the widget's first frame (the frame that opens it);
- copy:      the widget's other frames, up to the activation (the map's
             copy into its cache slot, stepped by the main loop);
- activate:  the frame after the widget's last, in which GAME_ACTIVATE
             runs and map_load::finish waits for the native sets;
- menu->gameplay: open + copy + activate.

Widget frames are those with `native_ui_loading_frames` > 0;
`level_boot`'s "loaded at present N" line names the level's start.

From run.log's `launch:` line (`timeline::launch`, timed from `main`):

- launch:    process start to the first game tick (the menu ticking);
- each timed launch step, as `<step>=<seconds>`.

See docs/runtime/notes/2026-12-05-load-cpu-waits.md.
"""

import csv
import re
import sys
from pathlib import Path


def num(x):
    try:
        return float(x)
    except (TypeError, ValueError):
        return 0.0


def phases(run: Path):
    rows = list(csv.DictReader(open(run / "frames.csv")))
    loaded = None
    launch = {}
    log = run / "run.log"
    if log.exists():
        text = log.read_text(errors="replace")
        m = re.search(r"loaded at present (\d+)", text)
        loaded = int(m.group(1)) if m else None
        m = re.search(r"^launch: the game ticks at ([\d.]+) s(.*)$", text, re.M)
        if m:
            launch["launch_s"] = float(m.group(1))
            for step in m.group(2).split("; "):
                t = re.match(r"(.+?) ([\d.]+) s at [\d.]+ s$", step.strip())
                if t:
                    launch[t.group(1).replace(" ", "_")] = float(t.group(2))
    start = lambda r: num(r["end_ms"]) - num(r["total_us"]) / 1000
    widget = [i for i, r in enumerate(rows) if num(r.get("native_ui_loading_frames")) > 0]
    if not widget:
        return {"run": run.name, "error": "no loading-widget frames", **launch}
    first = widget[0]
    # The widget's run of frames: until the first frame without it.
    last = first
    while last + 1 < len(rows) and num(rows[last + 1].get("native_ui_loading_frames")) > 0:
        last += 1
    # The activation: the slowest of the few frames after the widget.
    after = rows[last + 1 : last + 4]
    act = max(after, key=lambda r: num(r["total_us"])) if after else rows[last]
    copy = rows[first + 1 : last + 1]
    read = sum(num(r.get("read_bytes")) for r in copy)
    pace = sum(num(r.get("pace_us")) for r in copy) / 1000
    cpu = sum(num(r.get("cpu_us")) for r in copy) / 1000
    o = rows[first]
    return {
        "run": run.name,
        "first_present_s": num(rows[0]["end_ms"]) / 1000,
        "menu_end_s": start(o) / 1000,
        "open_s": num(o["total_us"]) / 1e6,
        "copy_s": (num(rows[last]["end_ms"]) - num(o["end_ms"])) / 1000,
        "copy_frames": len(copy),
        "copy_mb": read / 1e6,
        "copy_cpu_ms_per_frame": cpu / max(len(copy), 1),
        "copy_pace_ms_per_frame": pace / max(len(copy), 1),
        "activate_s": num(act["total_us"]) / 1e6,
        "menu_to_gameplay_s": (num(act["end_ms"]) - start(o)) / 1000,
        "loaded_at_present": loaded,
        **launch,
    }


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for d in sys.argv[1:]:
        p = phases(Path(d))
        print("  ".join(f"{k}={v:.2f}" if isinstance(v, float) else f"{k}={v}" for k, v in p.items()))


if __name__ == "__main__":
    main()
