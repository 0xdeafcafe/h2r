#!/usr/bin/env python3
"""Replay page for a Director run (docs/apps/studio/director.md, "Replay").

    director-replay.py TRACE.jsonl [--video FILE.mp4]
        [--frames FRAMES.jsonl | --video-start-tick N --video-fps F] -o OUT.html

Writes one self-contained HTML file: the game's video on the left (a
scrubber when there is none), what the Director saw, said, called and got
back on the right, in step with the video. The trace is embedded as JSON;
the video is referenced by a path relative to the page. Standard library
only; the page loads nothing from a network.
"""

import argparse
import json
import os
import sys
import urllib.parse

TICKS_PER_S = 30


def read_jsonl(path):
    rows = []
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError as e:
                sys.exit(f"{path}:{n}: not JSON: {e}")
    return rows


class Clock:
    """Run milliseconds to game ticks, through the obs rows (`t` seconds,
    `tick`), with the game's 30 ticks a second beyond them."""

    def __init__(self, obs):
        self.pts = sorted((o["t"] * 1000, o["tick"]) for o in obs)

    def tick(self, ms):
        pts = self.pts
        if not pts:
            return int(ms * TICKS_PER_S / 1000)
        if ms <= pts[0][0]:
            return pts[0][1] - int((pts[0][0] - ms) * TICKS_PER_S / 1000)
        if ms >= pts[-1][0]:
            return pts[-1][1] + int((ms - pts[-1][0]) * TICKS_PER_S / 1000)
        lo, hi = 0, len(pts) - 1
        while hi - lo > 1:
            mid = (lo + hi) // 2
            if pts[mid][0] <= ms:
                lo = mid
            else:
                hi = mid
        (m0, t0), (m1, t1) = pts[lo], pts[hi]
        return int(t0 + (t1 - t0) * (ms - m0) / (m1 - m0))


def slim_obs(o):
    """What the page needs of an observation: the pace line and a summary."""
    pace = o.get("pace") or {}
    threat = o.get("threat") or {}
    team = o.get("team") or {}
    return {
        "t": o["t"],
        "tick": o["tick"],
        "phase": o.get("phase"),
        "wave": o.get("wave"),
        "round": o.get("round"),
        "now": pace.get("now"),
        "avg": pace.get("avg_30s"),
        "target": pace.get("target"),
        "live": threat.get("live"),
        "mine": threat.get("mine"),
        "engaging": threat.get("engaging"),
        "lives": team.get("lives"),
        "score": team.get("score"),
        "players": [
            {
                "id": p.get("id"),
                "alive": p.get("alive"),
                "hp": p.get("hp"),
                "shield": p.get("shield"),
                "zone": p.get("zone"),
                "vehicle": p.get("vehicle"),
            }
            for p in (o.get("players") or [])
        ],
        "events": o.get("events") or [],
        "gaps": o.get("gaps") or [],
    }


def build(rows):
    """The data the page embeds: the run, the pace line and the cards."""
    run = next((r for r in rows if r["kind"] == "run"), None)
    if run is None:
        sys.exit("no run row: not a director-trace/1 file")
    obs = [r for r in rows if r["kind"] == "obs"]
    clock = Clock(obs)
    obs_by_tick = {o["tick"]: slim_obs(o) for o in obs}
    pace = [slim_obs(o) for o in obs]
    last_tick = max([o["tick"] for o in obs] or [0])
    first_tick = min([o["tick"] for o in obs] or [0])

    cards = []
    decision_tick = {}

    def add(kind, tick, order, **kw):
        cards.append({"kind": kind, "tick": tick, "order": order, **kw})

    order = {"plan": 0, "push": 1, "words": 2, "decision": 3, "gate": 4,
             "turn": 5, "outcome": 6, "reaction": 7, "fallback": 8, "score": 9}
    # Pushes first, so a decision can name its trigger.
    pushes = {r["id"]: r for r in rows if r["kind"] == "push"}
    applies = {}
    for r in rows:
        if r["kind"] == "apply":
            applies.setdefault(r["decision"], {})[r["index"]] = r["applied"]
    decisions = {r["id"]: r for r in rows if r["kind"] == "decision"}
    for r in decisions.values():
        decision_tick[r["id"]] = clock.tick(r["replied_ms"])

    for r in rows:
        k = r["kind"]
        if k == "plan":
            p = r["plan"]
            add("plan", r["tick"], order[k], reason=r["reason"], id=p.get("id"),
                note=p.get("note"), target=p.get("pace_target"),
                threat_points=p.get("threat_points"), verbs=p.get("verbs"))
        elif k == "push":
            add("push", r["tick"], order[k], id=r["id"], trigger=r["trigger"],
                mid_turn=r["mid_turn"], bytes=r["bytes"],
                obs=obs_by_tick.get(r["tick"]))
        elif k == "session":
            pass
        elif k == "words":
            items = r.get("items") or []
            if items:
                tick = clock.tick(items[0]["at_ms"])
            else:
                p = pushes.get(r["push"])
                tick = p["tick"] if p else first_tick
            for it in items:
                it["tick"] = clock.tick(it["at_ms"])
            add("words", tick, order[k], push=r["push"], items=items,
                error=r.get("error"))
        elif k == "decision":
            p = pushes.get(r.get("push"))
            add("decision", decision_tick[r["id"]], order[k], id=r["id"],
                source=r["source"], push=r.get("push"), trigger=r["trigger"],
                latency_ms=r["latency_ms"], actions=r["reply"]["actions"],
                why=r["reply"].get("why"), push_tick=p["tick"] if p else None)
        elif k == "gate":
            tick = decision_tick.get(r["decision"], last_tick)
            ap = applies.get(r["decision"], {})
            vs = []
            for v in r["verdicts"]:
                a = v.get("applied") or ap.get(v["index"])
                vs.append({**v, "applied": a})
            add("gate", tick, order[k], decision=r["decision"], verdicts=vs)
        elif k == "turn":
            add("turn", clock.tick(r["ended_ms"]), order[k], push=r["push"],
                length_ms=r["length_ms"], acts=r["acts"], reply=r["reply"],
                interrupted=r["interrupted"])
        elif k == "outcome":
            base = decision_tick.get(r["decision"], first_tick)
            add("outcome", base + r["after_s"] * TICKS_PER_S, order[k],
                **{x: r[x] for x in r if x != "kind"})
        elif k == "reaction":
            base = decision_tick.get(r["decision"], first_tick)
            add("reaction", base + 5 * TICKS_PER_S, order[k],
                **{x: r[x] for x in r if x != "kind"})
        elif k == "fallback":
            add("fallback", r["tick"], order[k], why=r["why"], push=r.get("push"))
        elif k == "score":
            add("score", last_tick + 1, order[k],
                **{x: r[x] for x in r if x != "kind"})
    cards.sort(key=lambda c: (c["tick"], c["order"]))

    verdicts = [v for r in rows if r["kind"] == "gate" for v in r["verdicts"]]
    applied = sum(1 for v in verdicts if v["kind"] in ("ok", "clipped"))
    refused = sum(1 for v in verdicts if v["kind"] in ("refused", "stale"))
    lat = sorted(r["latency_ms"] for r in decisions.values() if r["source"] == "rush")
    median = None
    if lat:
        m = len(lat) // 2
        median = lat[m] if len(lat) % 2 else (lat[m - 1] + lat[m]) / 2
    score = next((r for r in rows if r["kind"] == "score"), None)
    seconds = score["seconds"] if score else (obs[-1]["t"] if obs else 0)
    turns = sum(1 for r in rows if r["kind"] == "turn")
    marks = []
    for d in decisions.values():
        gate = next((r for r in rows if r["kind"] == "gate" and r["decision"] == d["id"]), None)
        kinds = [v["kind"] for v in gate["verdicts"]] if gate else []
        state = "none"
        if kinds:
            state = ("refused" if all(x in ("refused", "stale") for x in kinds)
                     else "mixed" if any(x in ("refused", "stale") for x in kinds)
                     else "ok")
        marks.append({"tick": decision_tick[d["id"]], "id": d["id"],
                      "source": d["source"], "state": state})
    return {
        "run": run,
        "header": {"run": run["run"], "agent": run.get("agent"),
                   "model": run.get("model"), "effort": run.get("effort"),
                   "session": run.get("session"), "source": run["source"],
                   "seconds": seconds, "turns": turns, "applied": applied,
                   "refused": refused, "median_latency_ms": median},
        "pace": pace,
        "marks": marks,
        "cards": cards,
        "ticks": [first_tick, last_tick],
    }


def read_frames(path):
    frames = []
    for r in read_jsonl(path):
        frames.append([int(r["frame"]), int(r["tick"])])
    frames.sort()
    return frames


PAGE = r"""<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<title>Director replay __TITLE__</title>
<style>
:root{--bg:#14161a;--panel:#1b1e24;--line:#2b2f38;--fg:#d7dae0;--dim:#8a909c;
--ok:#3fb26b;--bad:#e5534b;--warn:#d9a441;--blue:#5aa0e6;--hi:#252b36}
*{box-sizing:border-box}
html,body{height:100%;margin:0;background:var(--bg);color:var(--fg);
font:14px/1.45 -apple-system,"Segoe UI",Helvetica,Arial,sans-serif}
header{padding:10px 16px;border-bottom:1px solid var(--line);display:flex;gap:22px;
flex-wrap:wrap;align-items:baseline}
header .id{font:600 15px ui-monospace,Menlo,monospace}
header .stat{color:var(--dim)}header .stat b{color:var(--fg);font-weight:600}
header .ok b{color:var(--ok)}header .bad b{color:var(--bad)}
main{display:grid;grid-template-columns:minmax(0,1.25fr) minmax(0,1fr);
height:calc(100% - 46px)}
#left{padding:14px 16px;border-right:1px solid var(--line);overflow:auto}
video{width:100%;background:#000;display:block;border:1px solid var(--line)}
#novideo{border:1px solid var(--line);background:var(--panel);padding:30px 16px;
text-align:center;color:var(--dim)}
#bar{margin-top:10px;background:var(--panel);border:1px solid var(--line);cursor:pointer}
#bar svg{display:block;width:100%;height:120px}
#scrub{width:100%;margin-top:8px}
.row{display:flex;gap:12px;align-items:center;margin-top:8px;color:var(--dim)}
button{background:var(--panel);color:var(--fg);border:1px solid var(--line);
padding:3px 12px;cursor:pointer;font:inherit}
.legend{display:flex;gap:16px;flex-wrap:wrap;color:var(--dim);font-size:12px;margin-top:6px}
.legend i{display:inline-block;width:10px;height:10px;margin-right:5px;vertical-align:middle}
#now{margin-top:10px;font:13px ui-monospace,Menlo,monospace;color:var(--dim)}
#right{overflow:auto;padding:10px 14px}
.card{border:1px solid var(--line);border-left:4px solid var(--line);background:var(--panel);
padding:8px 12px;margin:0 0 8px;cursor:pointer}
.card.cur{background:var(--hi);border-color:var(--blue);border-left-color:var(--blue)}
.card h4{margin:0 0 4px;font-size:12px;font-weight:600;letter-spacing:.04em;
text-transform:uppercase;display:flex;justify-content:space-between;color:var(--dim)}
.card h4 span:last-child{font:12px ui-monospace,Menlo,monospace;text-transform:none;
letter-spacing:0}
.card.push{border-left-color:var(--blue)}
.card.words{border-left-color:#9b7fe0}
.card.decision{border-left-color:var(--warn)}
.card.gate{border-left-color:var(--dim)}
.card.fallback{border-left-color:var(--bad)}
.card.score{border-left-color:var(--ok)}
.card.plan{border-left-color:#4fb8b0}
.dim{color:var(--dim)}
.mono{font-family:ui-monospace,Menlo,monospace;font-size:13px}
.say{white-space:pre-wrap;margin:3px 0}
.call{margin:4px 0;padding:4px 8px;background:#15181d;border:1px solid var(--line)}
.call pre{margin:2px 0;white-space:pre-wrap;word-break:break-word;
font:12px ui-monospace,Menlo,monospace;color:#b9bec8;max-height:160px;overflow:auto}
.v{margin:2px 0;padding:2px 8px;border-left:3px solid var(--dim)}
.v.ok{border-left-color:var(--ok);color:var(--ok)}
.v.clipped{border-left-color:var(--warn);color:var(--warn)}
.v.refused,.v.stale{border-left-color:var(--bad);color:var(--bad)}
.verb{margin:2px 0}.verb b{color:var(--warn)}
.why{color:var(--fg);font-style:italic;margin-top:4px}
.empty{color:var(--dim);padding:20px}
</style></head><body>
<header id="hd"></header>
<main>
<section id="left">
<div id="stage"></div>
<div id="bar"></div>
<div class="legend">
<span><i style="background:var(--blue)"></i>pace now</span>
<span><i style="background:var(--dim)"></i>target</span>
<span><i style="background:var(--ok)"></i>decision applied</span>
<span><i style="background:var(--bad)"></i>decision refused</span>
<span><i style="background:var(--warn)"></i>mixed</span>
</div>
<div id="now"></div>
</section>
<section id="right"></section>
</main>
<script id="data" type="application/json">__DATA__</script>
<script>
"use strict";
const D = JSON.parse(document.getElementById("data").textContent);
const H = D.header, VIDEO = D.video, FRAMES = D.frames, SPAN = D.ticks;
const HZ = 30;
const $ = (id) => document.getElementById(id);
function h(tag, cls, text, kids) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined && text !== null) e.textContent = text;
  (kids || []).forEach((k) => k && e.appendChild(k));
  return e;
}
const fmt = (n, d) => (n === null || n === undefined ? "-" : Number(n).toFixed(d === undefined ? 2 : d));
const clock = (tick) => {
  const s = Math.max(0, (tick - SPAN[0]) / HZ);
  return Math.floor(s / 60) + ":" + String(Math.floor(s % 60)).padStart(2, "0");
};

/* ---- header ---- */
(function () {
  const stat = (label, value, cls) => h("span", "stat " + (cls || ""), label + " ", [h("b", "", value)]);
  const hd = $("hd");
  hd.appendChild(h("span", "id", H.run));
  hd.appendChild(stat("model", [H.agent, H.model].filter(Boolean).join(" / ") || H.source));
  hd.appendChild(stat("effort", H.effort || "-"));
  hd.appendChild(stat("seconds", String(H.seconds)));
  hd.appendChild(stat("turns", String(H.turns)));
  hd.appendChild(stat("applied", String(H.applied), "ok"));
  hd.appendChild(stat("refused", String(H.refused), H.refused ? "bad" : ""));
  hd.appendChild(stat("push to decision (median)",
    H.median_latency_ms === null ? "-" : (H.median_latency_ms / 1000).toFixed(1) + " s"));
  if (H.session) hd.appendChild(stat("session", H.session.slice(0, 8)));
})();

/* ---- time: ticks are the common axis ---- */
let video = null;
function tickToVideo(tick) {
  if (FRAMES && FRAMES.length) {
    let lo = 0, hi = FRAMES.length - 1;
    while (lo < hi) {
      const m = (lo + hi) >> 1;
      if (FRAMES[m][1] >= tick) hi = m; else lo = m + 1;
    }
    return FRAMES[lo][0] / VIDEO.fps;
  }
  return Math.max(0, (tick - VIDEO.start_tick) / VIDEO.fps);
}
function videoToTick(t) {
  if (FRAMES && FRAMES.length) {
    const f = Math.floor(t * VIDEO.fps + 1e-6);
    let lo = 0, hi = FRAMES.length - 1;
    while (lo < hi) {
      const m = (lo + hi + 1) >> 1;
      if (FRAMES[m][0] <= f) lo = m; else hi = m - 1;
    }
    return FRAMES[lo][1];
  }
  return VIDEO.start_tick + Math.round(t * VIDEO.fps);
}

/* ---- the stage: video, or a scrubber in its place ---- */
let cur = SPAN[0], playing = false, lastFrame = 0, follow = true;
const stage = $("stage");
let scrub = null, playBtn = null, followBox = null;
if (VIDEO && VIDEO.src) {
  video = h("video");
  video.src = VIDEO.src;
  video.controls = true;
  video.preload = "auto";
  stage.appendChild(video);
  video.addEventListener("seeked", () => setTick(videoToTick(video.currentTime), false));
  video.addEventListener("timeupdate", () => setTick(videoToTick(video.currentTime), false));
} else {
  const nv = h("div", "", "No video. The scrubber moves through the run.");
  nv.id = "novideo";
  stage.appendChild(nv);
}
(function () {
  const row = h("div", "row");
  if (!video) {
    scrub = h("input");
    scrub.type = "range";
    scrub.id = "scrub";
    scrub.min = SPAN[0];
    scrub.max = SPAN[1];
    scrub.value = SPAN[0];
    scrub.addEventListener("input", () => setTick(Number(scrub.value), true));
    $("left").insertBefore(scrub, $("bar").nextSibling);
    playBtn = h("button", "", "Play");
    playBtn.addEventListener("click", () => {
      playing = !playing;
      playBtn.textContent = playing ? "Pause" : "Play";
      lastFrame = performance.now();
      if (playing) requestAnimationFrame(tickLoop);
    });
    row.appendChild(playBtn);
  }
  followBox = h("input");
  followBox.type = "checkbox";
  followBox.checked = true;
  followBox.addEventListener("change", () => { follow = followBox.checked; });
  row.appendChild(h("label", "", null, [followBox, document.createTextNode(" follow the video in the list")]));
  $("left").insertBefore(row, $("now"));
})();
function tickLoop(now) {
  if (!playing) return;
  const dt = (now - lastFrame) / 1000;
  lastFrame = now;
  const next = cur + dt * HZ;
  if (next >= SPAN[1] + 1) {
    playing = false;
    playBtn.textContent = "Play";
    setTick(SPAN[1] + 1, true);
    return;
  }
  setTick(next, true);
  requestAnimationFrame(tickLoop);
}

/* ---- the time bar: pace against target, a marker a decision ---- */
const NS = "http://www.w3.org/2000/svg";
function svg(tag, attrs) {
  const e = document.createElementNS(NS, tag);
  for (const k in attrs) e.setAttribute(k, attrs[k]);
  return e;
}
const BW = 1000, BH = 120, PAD = 6;
const barSvg = svg("svg", { viewBox: "0 0 " + BW + " " + BH, preserveAspectRatio: "none" });
const span = Math.max(1, SPAN[1] - SPAN[0]);
const bx = (tick) => PAD + ((tick - SPAN[0]) / span) * (BW - 2 * PAD);
const by = (v) => BH - 18 - Math.max(0, Math.min(1, v)) * (BH - 40);
let playhead = null;
(function () {
  const pts = (key) => D.pace.filter((o) => o[key] !== null && o[key] !== undefined)
    .map((o) => bx(o.tick).toFixed(1) + "," + by(o[key]).toFixed(1)).join(" ");
  for (let g = 0; g <= 4; g++) {
    barSvg.appendChild(svg("line", { x1: 0, x2: BW, y1: by(g / 4), y2: by(g / 4), stroke: "#262a33", "stroke-width": 1, "vector-effect": "non-scaling-stroke" }));
  }
  barSvg.appendChild(svg("polyline", { points: pts("target"), fill: "none", stroke: "#8a909c", "stroke-width": 1.5, "stroke-dasharray": "5 4", "vector-effect": "non-scaling-stroke" }));
  barSvg.appendChild(svg("polyline", { points: pts("now"), fill: "none", stroke: "#5aa0e6", "stroke-width": 1.8, "vector-effect": "non-scaling-stroke" }));
  const colour = { ok: "#3fb26b", refused: "#e5534b", mixed: "#d9a441", none: "#8a909c" };
  D.marks.forEach((m) => {
    const x = bx(m.tick);
    const dash = m.source === "rush" ? "" : "3 3";
    const l = svg("line", { x1: x, x2: x, y1: 4, y2: BH - 4, stroke: colour[m.state], "stroke-width": 2, "stroke-dasharray": dash, "vector-effect": "non-scaling-stroke" });
    const t = svg("title", {});
    t.textContent = "decision " + m.id + " (" + m.source + ", " + m.state + ") at " + clock(m.tick);
    l.appendChild(t);
    barSvg.appendChild(l);
  });
  playhead = svg("line", { x1: 0, x2: 0, y1: 0, y2: BH, stroke: "#fff", "stroke-width": 2, "vector-effect": "non-scaling-stroke" });
  barSvg.appendChild(playhead);
  $("bar").appendChild(barSvg);
  $("bar").addEventListener("click", (ev) => {
    const r = $("bar").getBoundingClientRect();
    const f = (ev.clientX - r.left) / r.width;
    setTick(SPAN[0] + Math.max(0, Math.min(1, (f * BW - PAD) / (BW - 2 * PAD))) * span, true);
  });
})();

/* ---- the cards ---- */
const list = $("right");
const els = [];
function verbText(a) {
  const parts = [];
  Object.keys(a).forEach((k) => {
    if (k === "verb") return;
    const v = a[k];
    parts.push(k + "=" + (typeof v === "object" && v !== null ? JSON.stringify(v) : v));
  });
  return parts.join(" ");
}
function head(title, tick) {
  return h("h4", "", null, [h("span", "", title), h("span", "", clock(tick) + "  tick " + tick)]);
}
function pretty(v) {
  if (v === null || v === undefined) return "";
  return typeof v === "string" ? v : JSON.stringify(v, null, 1);
}
function obsLine(o) {
  if (!o) return "";
  const ps = o.players.map((p) => "p" + p.id + (p.alive ? "" : " down") + " hp " + fmt(p.hp, 1) + " sh " + fmt(p.shield, 1) + " zone " + p.zone + (p.vehicle ? " in " + p.vehicle : "")).join("; ");
  return "pace " + fmt(o.now) + " / target " + fmt(o.target) + " (30 s " + fmt(o.avg) + "); threat live " + o.live + ", mine " + o.mine + ", engaging " + o.engaging + "; lives " + o.lives + "; " + ps +
    (o.events.length ? "; events " + o.events.length : "") + (o.gaps.length ? "; gaps " + o.gaps.join(",") : "");
}
const build = {
  plan: (c) => [head("plan: " + c.reason, c.tick),
    h("div", "", c.id + " (threat points " + c.threat_points + ", verbs " + (c.verbs || []).join(", ") + ")"),
    c.note ? h("div", "dim", c.note) : null],
  push: (c) => [head("push " + c.id + ": " + c.trigger + (c.mid_turn ? " (mid-turn)" : ""), c.tick),
    h("div", "dim", "sent " + c.bytes + " bytes"),
    c.obs ? h("div", "mono dim", obsLine(c.obs)) : null],
  words: (c) => {
    const kids = [head("model, push " + c.push, c.tick)];
    if (c.error) kids.push(h("div", "dim", "not read: " + c.error));
    (c.items || []).forEach((it) => {
      if (it.tool) {
        const box = h("div", "call", null, [h("div", "mono", "call " + it.tool + (it.text && it.text !== it.tool ? "  " + it.text : ""))]);
        if (it.args !== undefined && it.args !== null) box.appendChild(h("pre", "", pretty(it.args)));
        if (it.result !== undefined && it.result !== null) box.appendChild(h("pre", "", "-> " + pretty(it.result)));
        kids.push(box);
      } else if (it.text) {
        kids.push(h("div", "say", it.text));
      }
    });
    if (!c.error && !(c.items || []).length) kids.push(h("div", "dim", "nothing read"));
    return kids;
  },
  decision: (c) => {
    const kids = [head("decision " + c.id + " (" + c.source + ", " + c.trigger + ")", c.tick)];
    if (!c.actions.length) kids.push(h("div", "dim", "no actions"));
    c.actions.forEach((a) => kids.push(h("div", "verb mono", null, [h("b", "", a.verb), document.createTextNode(" " + verbText(a))])));
    if (c.why) kids.push(h("div", "why", c.why));
    kids.push(h("div", "dim", "answered in " + (c.latency_ms / 1000).toFixed(1) + " s"));
    return kids;
  },
  gate: (c) => {
    const kids = [head("gate, decision " + c.decision, c.tick)];
    if (!c.verdicts.length) kids.push(h("div", "dim", "no verdicts"));
    c.verdicts.forEach((v) => {
      const applied = v.kind === "ok" || v.kind === "clipped";
      let text = "#" + v.index + " " + (applied ? "applied" : v.kind) + " [" + v.check + "]";
      if (v.reason) text += " " + v.reason;
      if (v.applied) text += "  seq " + v.applied.seq + " tick " + v.applied.tick + (v.applied.engine_error ? " engine error: " + v.applied.engine_error : "");
      kids.push(h("div", "v " + v.kind, text));
    });
    return kids;
  },
  turn: (c) => [head("turn end, push " + c.push + (c.interrupted ? " (interrupted)" : ""), c.tick),
    h("div", "dim", (c.length_ms / 1000).toFixed(1) + " s, " + c.acts + " call" + (c.acts === 1 ? "" : "s")),
    c.reply ? h("div", "say dim", c.reply) : null],
  outcome: (c) => [head("outcome after " + c.after_s + " s (decision " + c.decision + "#" + c.index + ")", c.tick),
    h("div", "mono dim", "pace " + fmt(c.pace) + " (" + (c.pace_delta >= 0 ? "+" : "") + fmt(c.pace_delta) + "), vitals lost " + fmt(c.vitals_lost) + ", deaths " + c.deaths + ", kills " + c.kills + ", live " + (c.live_delta >= 0 ? "+" : "") + c.live_delta)],
  reaction: (c) => [head("reaction (decision " + c.decision + "#" + c.index + ")", c.tick),
    h("div", "mono dim", "looked " + (c.looked_3s === null ? "-" : c.looked_3s) + ", moved " + (c.moved || "-") + ", died " + c.died_2s + ", idle " + c.idle_5s)],
  fallback: (c) => [head("fallback: " + c.why, c.tick), c.push !== null && c.push !== undefined ? h("div", "dim", "push " + c.push) : null],
  score: (c) => [head("final score", c.tick),
    h("div", "", "total " + fmt(c.total) + "  flow " + fmt(c.flow) + "  deaths " + c.deaths + "  close calls " + c.close_calls),
    h("div", "mono dim", c.seconds + " s, " + c.turns + " turns, refused " + c.refused + ", stale " + c.stale + ", fallbacks " + c.fallbacks + ", idle " + c.idle_s + " s, skipped " + c.skipped + (c.rating ? ", rating " + JSON.stringify(c.rating) : ""))],
};
D.cards.forEach((c, i) => {
  const e = h("div", "card " + c.kind, null, (build[c.kind] || (() => []))(c));
  e.addEventListener("click", () => setTick(c.tick, true));
  list.appendChild(e);
  els.push(e);
});
if (!D.cards.length) list.appendChild(h("div", "empty", "The trace has no rows to show."));

/* ---- the one state: the current tick ---- */
let curCard = -1;
function setTick(tick, seek) {
  cur = tick;
  const x = bx(tick);
  playhead.setAttribute("x1", x);
  playhead.setAttribute("x2", x);
  if (seek) {
    if (video) {
      const t = tickToVideo(tick);
      if (Math.abs(video.currentTime - t) > 0.02) video.currentTime = t;
    } else if (scrub) {
      scrub.value = tick;
    }
  }
  let idx = -1;
  for (let i = 0; i < D.cards.length; i++) {
    if (D.cards[i].tick <= tick) idx = i; else break;
  }
  $("now").textContent = "t " + clock(tick) + "   tick " + Math.round(tick) +
    (idx >= 0 ? "   card " + (idx + 1) + " of " + D.cards.length : "");
  if (idx !== curCard) {
    if (curCard >= 0) els[curCard].classList.remove("cur");
    curCard = idx;
    if (idx >= 0) {
      els[idx].classList.add("cur");
      if (follow) els[idx].scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }
}
setTick(SPAN[0], true);
</script></body></html>
"""


def main():
    ap = argparse.ArgumentParser(description="Replay page for a Director run.")
    ap.add_argument("trace")
    ap.add_argument("--video", help="the run's video, referenced by a relative path")
    ap.add_argument("--frames", help="FRAMES.jsonl: one {frame, tick} a video frame")
    ap.add_argument("--video-start-tick", type=int,
                    help="the game tick of the video's first frame")
    ap.add_argument("--video-fps", type=float,
                    help="video frames a second; one frame is one game tick (default 30)")
    ap.add_argument("-o", "--out", required=True)
    a = ap.parse_args()

    data = build(read_jsonl(a.trace))
    data["video"] = None
    data["frames"] = None
    if a.video:
        rel = os.path.relpath(os.path.abspath(a.video),
                              os.path.dirname(os.path.abspath(a.out)))
        fps = a.video_fps or float(TICKS_PER_S)
        video = {"src": urllib.parse.quote(rel.replace(os.sep, "/")), "fps": fps,
                 "start_tick": a.video_start_tick
                 if a.video_start_tick is not None else data["ticks"][0]}
        data["video"] = video
        if a.frames:
            data["frames"] = read_frames(a.frames)
    elif a.frames or a.video_start_tick is not None or a.video_fps:
        sys.exit("--frames, --video-start-tick and --video-fps need --video")

    blob = json.dumps(data, separators=(",", ":")).replace("</", "<\\/")
    blob = blob.replace("\u2028", "\\u2028").replace("\u2029", "\\u2029")
    title = data["header"]["run"]
    page = PAGE.replace("__TITLE__", title).replace("__DATA__", blob)
    with open(a.out, "w", encoding="utf-8") as f:
        f.write(page)
    print(f"{a.out}: {len(data['cards'])} cards, {len(data['marks'])} decisions")


if __name__ == "__main__":
    main()
