//! The agent API's answefind(|r| r.path == path)s, put into a [`Recording`]
//! (docs/extensions/agent/agent-api-render.md, "`profile`: where a frame
//! goes").

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{Drawing, Frame, Function, GpuFrame, Memory, Part, Pass, Recording, Stage, Sum, Sums, Thread, Tick};

/// `params` of a `profile.capture` that answers every frame of `ms`: each
/// is over a budget this small, and 500 is the most it lists.
pub fn every_frame(ms: u64, sample: bool) -> Value {
    let mut p = serde_json::json!({"ms": ms, "budget_ms": 0.001, "spikes": 500});
    if sample {
        p["sample"] = Value::Bool(true);
    }
    p
}

/// The same for `profile.gpu`.
pub fn every_gpu_frame(ms: u64) -> Value {
    serde_json::json!({"ms": ms, "budget_ms": 0.001, "spikes": 500})
}

/// What the game puts after a stage drawn in a mirror.
pub(crate) const MIRRORED: &str = " (mirrored)";

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// An object's numbers, by name.
pub fn numbers(v: &Value) -> BTreeMap<String, f64> {
    v.as_object().into_iter().flatten().filter_map(|(k, n)| Some((k.clone(), n.as_f64()?))).collect()
}

fn counts(v: &Value) -> BTreeMap<String, u64> {
    v.as_object().into_iter().flatten().filter_map(|(k, n)| Some((k.clone(), n.as_u64()?))).collect()
}

fn parts(v: &Value) -> Vec<Part> {
    list(v)
        .filter_map(|p| {
            Some(Part {
                name: text(&p["name"])?,
                calls: p["calls"].as_u64().unwrap_or(0),
                ms: p["ms"].as_f64()?,
                max_ms: p["max_ms"].as_f64().filter(|ms| *ms > 0.0),
                given: p["slowest"].as_object().into_iter().flatten().filter_map(|(k, w)| Some((k.clone(), text(w)?))).collect(),
            })
        })
        .collect()
}

fn tick(v: &Value) -> Option<Tick> {
    v.as_object()?;
    Some(Tick {
        ticks: v["ticks"].as_u64().unwrap_or(0),
        ms: v["tick_ms"].as_f64().unwrap_or(0.0),
        systems: parts(&v["rows"]),
        calls: parts(&v["callouts"]),
        copies: parts(&v["seams"]),
        waits: parts(&v["lock_waits"]),
        cpu_ms: v["cpu_ms"].as_f64().unwrap_or(0.0),
        faults: v["faults"].as_u64().unwrap_or(0),
        major_faults: v["major_faults"].as_u64().unwrap_or(0),
        preempted: v["preempted"].as_u64().unwrap_or(0),
    })
}

/// A frame of a capture's `spikes`.
pub fn frame(v: &Value) -> Option<Frame> {
    Some(Frame {
        number: v["present"].as_u64()?,
        tick: v["tick"].as_u64(),
        map: text(&v["map"]),
        ms: v["ms"].as_f64()?,
        busy_ms: v["busy_ms"].as_f64(),
        phases: numbers(&v["phases"]),
        counts: counts(&v["counts"]),
        causes: list(&v["causes"]).filter_map(text).collect(),
        sim: tick(&v["sim"]),
    })
}

/// How many triangles `points` vertices make, as `kind` of shape. `None`
/// for one that is not triangles.
pub fn triangles(kind: &str, points: u64) -> Option<u64> {
    match kind {
        "TriangleList" => Some(points / 3),
        "TriangleStrip" => Some(points.saturating_sub(2)),
        _ => None,
    }
}

/// A `render.frame` answer that lists its draws. `None` until it has a
/// frame.
pub fn drawing(v: &Value) -> Option<Drawing> {
    let f = &v["frame"];
    f.as_object()?;
    // A pass's triangles are counted from its own draws, and only when
    // every one of them is listed.
    let mut listed: BTreeMap<u64, (u64, u64)> = BTreeMap::new();
    for d in list(&f["draws"]) {
        let (Some(pass), Some(points)) = (d["pass"].as_u64(), d["vertices"].as_u64()) else { continue };
        let of = listed.entry(pass).or_default();
        of.0 += 1;
        of.1 += triangles(d["primitive"].as_str().unwrap_or(""), points).unwrap_or(0);
    }
    let passes: Vec<Pass> = list(&f["passes"])
        .filter_map(|p| {
            let index = p["index"].as_u64()?;
            let draws = p["draws"].as_u64().unwrap_or(0);
            let (seen, made) = listed.get(&index).copied().unwrap_or_default();
            Some(Pass {
                index,
                stages: list(&p["stages"]).filter_map(text).collect(),
                target: text(&p["target"]).or_else(|| text(&p["color"])).unwrap_or_default(),
                draws,
                vertices: p["vertices"].as_u64().unwrap_or(0),
                triangles: (seen == draws).then_some(made),
                textures: counts(&p["textures"]),
                blended: p["blended"].as_u64().unwrap_or(0),
                depth_writes: p["depth_writes"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    Some(Drawing {
        number: f["present"].as_u64().unwrap_or(0),
        ms: f["ms"].as_f64().unwrap_or(0.0),
        draws: f["totals"]["draws"].as_u64().unwrap_or(0),
        vertices: f["totals"]["vertices"].as_u64().unwrap_or(0),
        triangles: passes.iter().map(|p| p.triangles).sum(),
        passes,
    })
}

/// A reading of totals the game only adds to: `sim.ledger` or the
/// `sim_frame_*` rows of `profile.counters`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    /// Ticks for the systems, frames for the steps.
    pub count: f64,
    /// Nanoseconds and calls, by name.
    pub rows: BTreeMap<String, (f64, u64)>,
}

impl Totals {
    /// `sim.ledger`.
    pub fn systems(v: &Value) -> Option<Totals> {
        let rows = v["phases"].as_array()?;
        let row = |p: &Value| Some((text(&p["name"])?, (p["ns"].as_f64()?, p["calls"].as_u64().unwrap_or(0))));
        Some(Totals { count: v["ticks"].as_f64()?, rows: rows.iter().filter_map(row).collect() })
    }

    /// The `sim_frame_*` rows of `profile.counters`, each a mean over every
    /// frame since the game started.
    pub fn steps(v: &Value) -> Option<Totals> {
        let all = numbers(&v["counts"]);
        let count = *all.get("sim_frame_count")?;
        let name = |k: &str| Some(k.strip_prefix("sim_frame_")?.strip_suffix("_ns")?.to_owned());
        let rows = all.iter().filter_map(|(k, mean)| Some((name(k)?, (mean * count, 0)))).collect();
        Some(Totals { count, rows })
    }

    /// What was added since `before`; `None` when the counts went back, as
    /// they do in a game started again.
    fn since(&self, before: &Totals) -> Option<Vec<Sum>> {
        if self.count < before.count {
            return None;
        }
        let rows = self.rows.iter().map(|(name, (ns, calls))| {
            let (was, had) = before.rows.get(name).copied().unwrap_or_default();
            Sum { name: name.clone(), total_ms: ((ns - was) / 1e6).max(0.0), calls: calls.saturating_sub(had) }
        });
        Some(rows.filter(|s| s.total_ms > 0.0).collect())
    }
}

impl Sums {
    /// Add what happened between two readings, over `frames` frames.
    pub fn add(&mut self, before: &Totals, now: &Totals, frames: f64) {
        let Some(rows) = now.since(before).filter(|_| frames > 0.0) else { return };
        self.frames += frames;
        for row in rows {
            match self.rows.iter_mut().find(|r| r.name == row.name) {
                Some(r) => {
                    r.total_ms += row.total_ms;
                    r.calls += row.calls;
                }
                None => self.rows.push(row),
            }
        }
    }
}

impl Recording {
    /// The frames of a `profile.capture` answer. How many were added.
    pub fn take_capture(&mut self, v: &Value) -> usize {
        let last = self.frames.last().map(|f| f.number);
        let mut new: Vec<Frame> = list(&v["spikes"]).filter_map(frame).collect();
        new.sort_by_key(|f| f.number);
        new.retain(|f| last.is_none_or(|l| f.number > l));
        let added = new.len();
        self.frames.extend(new);
        self.take_functions(&v["sampling"]);
        added
    }

    fn take_functions(&mut self, v: &Value) {
        if v.is_null() {
            return;
        }
        if let Some(why) = text(&v["unavailable"]).or_else(|| text(&v["error"])) {
            self.no_functions = Some(why);
            return;
        }
        // `self` is the time in the function's own body, so rows do not
        // count one another.
        let whole = if v["spikes"].is_object() { &v["spikes"] } else { v };
        self.samples += whole["samples"].as_u64().unwrap_or(0);
        for row in list(&whole["top"]["self"]) {
            let (Some(name), Some(samples)) = (text(&row["name"]), row["samples"].as_u64()) else { continue };
            match self.functions.iter_mut().find(|f| f.name == name) {
                Some(f) => f.samples += samples,
                None => self.functions.push(Function { name, samples }),
            }
        }
        self.no_functions = None;
    }

    /// The frames and stages of a `profile.gpu` answer.
    pub fn take_gpu(&mut self, v: &Value) -> usize {
        let last = self.gpu.last().map(|f| f.number);
        let ms = |v: &Value| Some(v.as_f64()? / 1000.0);
        let mut new: Vec<GpuFrame> = list(&v["spikes"])
            .filter_map(|f| {
                let stage = |s: &Value| Some((text(&s["stage"])?, ms(&s["us"])?));
                Some(GpuFrame { number: f["frame"].as_u64()?, ms: ms(&f["gpu_us"])?, stages: list(&f["top"]).filter_map(stage).collect() })
            })
            .collect();
        new.sort_by_key(|f| f.number);
        new.retain(|f| last.is_none_or(|l| f.number > l));
        let added = new.len();
        self.gpu.extend(new);
        let frames = v["frames"].as_u64().unwrap_or(added as u64);
        self.gpu_frames += frames as f64;
        for s in list(&v["stages"]) {
            let (Some(name), Some(each)) = (text(&s["stage"]), ms(&s["per_frame_us"])) else { continue };
            let mirrored = if s["mirrored"].as_bool() == Some(true) { MIRRORED } else { "" };
            let path = format!("{}/{}/{name}{mirrored}", s["view"].as_u64().unwrap_or(0), s["slot"].as_str().unwrap_or(""));
            let total = each * frames as f64;
            match self.stages.iter_mut().find(|r| r.path == path) {
                Some(r) => r.total_ms += total,
                None => self.stages.push(Stage { name, path, total_ms: total }),
            }
        }
        if added > 0 {
            self.no_gpu = None;
        }
        added
    }

    /// `host.threads`: the last reading is kept.
    pub fn take_threads(&mut self, v: &Value) {
        let row = |t: &Value| Some(Thread { name: text(&t["name"])?, count: t["count"].as_u64().unwrap_or(1), cpu: t["cpu_percent"].as_f64()? });
        self.threads = list(&v["threads"]).filter_map(row).collect();
        self.cpu = v["process_cpu_percent"].as_f64();
    }

    /// `host.memory`.
    pub fn take_memory(&mut self, v: &Value) {
        let Some(bytes) = v["footprint_bytes"].as_u64() else { return };
        let peak = v["peak_bytes"].as_u64().unwrap_or(bytes);
        self.memory.push(Memory { at_ms: self.length_ms(), bytes, peak });
    }

    /// `host.memory.gpu`, whose names are the game's.
    pub fn take_census(&mut self, v: &Value) {
        self.census = numbers(v);
    }

    /// `render.stats`: the bytes of the targets.
    pub fn take_targets(&mut self, v: &Value) {
        let bytes = |t: &Value| t["bytes"].as_u64().or_else(|| t.as_u64());
        self.targets = v["targets"].as_object().into_iter().flatten().filter_map(|(k, t)| Some((k.clone(), bytes(t)?))).collect();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn capture(numbers: &[u64]) -> Value {
        let spikes: Vec<Value> = numbers
            .iter()
            .map(|n| {
                json!({"present": n, "tick": 100, "map": "coagulation", "ms": 9.5, "busy_ms": 8.0,
                    "phases": {"cpu": 6.0, "gpu-wait": 2.0}, "counts": {"draws": 480}, "top": ["cpu"], "causes": ["guest_cpu"],
                    "sim": {"ticks": 1, "tick_ms": 4.0, "rows": [{"name": "ai", "calls": 1, "ms": 3.0}], "seams": [],
                        "callouts": [{"name": "ai_update", "calls": 3, "ms": 2.0, "max_ms": 1.5, "slowest": {"actor": "0xe1740003"}}]}})
            })
            .collect();
        json!({"frames": numbers.len(), "spikes": spikes})
    }

    #[test]
    fn a_capture_s_frames_come_in_order_and_none_twice() {
        let mut r = Recording::default();
        // Spikes are the longest first.
        assert_eq!(r.take_capture(&capture(&[7, 5, 6])), 3);
        assert_eq!(r.take_capture(&capture(&[8, 7])), 1);
        assert_eq!(r.frames.iter().map(|f| f.number).collect::<Vec<_>>(), [5, 6, 7, 8]);
        let f = &r.frames[0];
        assert_eq!((f.ms, f.busy_ms, f.phases["cpu"], f.counts["draws"]), (9.5, Some(8.0), 6.0, 480));
        let sim = f.sim.as_ref().unwrap();
        assert_eq!((sim.systems[0].name.as_str(), sim.systems[0].max_ms), ("ai", None));
        assert_eq!((sim.calls[0].max_ms, sim.calls[0].given["actor"].as_str()), (Some(1.5), "0xe1740003"));
    }

    #[test]
    fn a_frame_no_tick_ended_in_has_no_tick() {
        let f = frame(&json!({"present": 3, "ms": 4.0, "phases": {}})).unwrap();
        assert_eq!((f.sim, f.map, f.busy_ms), (None, None, None));
        assert!(frame(&json!({"ms": 4.0})).is_none(), "a frame has a number");
    }

    #[test]
    fn gpu_windows_add_up_by_stage() {
        let answer = |n: u64, us: f64| {
            json!({"frames": 10, "spikes": [{"frame": n, "gpu_us": 6000, "top": [{"stage": "0/main/world", "us": us}]}],
                "stages": [{"view": 0, "slot": "main", "stage": "world", "per_frame_us": us}]})
        };
        let mut r = Recording::default();
        r.take_gpu(&answer(20, 2000.0));
        r.take_gpu(&answer(31, 4000.0));
        assert_eq!((r.gpu.len(), r.gpu_frames), (2, 20.0));
        assert_eq!(r.stages, [Stage { name: "world".into(), path: "0/main/world".into(), total_ms: 60.0 }]);
        assert_eq!(r.gpu[1].stages, [("0/main/world".to_owned(), 4.0)]);
    }

    #[test]
    fn totals_are_what_was_added_between_two_readings() {
        let ledger = |ticks: u64, ns: u64| json!({"ticks": ticks, "phases": [{"name": "ai", "calls": ticks, "ns": ns}, {"name": "idle", "calls": 0, "ns": 0}]});
        let before = Totals::systems(&ledger(100, 5_000_000)).unwrap();
        let now = Totals::systems(&ledger(130, 65_000_000)).unwrap();
        let mut sums = Sums::default();
        sums.add(&before, &now, 60.0);
        assert_eq!(sums, Sums { frames: 60.0, rows: vec![Sum { name: "ai".into(), total_ms: 60.0, calls: 30 }] });
        // A game started again counts from nothing.
        sums.add(&now, &before, 60.0);
        assert_eq!(sums.frames, 60.0);
    }

    #[test]
    fn a_step_is_a_mean_over_every_frame_until_two_are_taken_apart() {
        let counters = |frames: f64, mean: f64| json!({"counts": {"draws": 400, "sim_frame_count": frames, "sim_frame_gather_ns": mean, "sim_frame_world_live_reads": 9}});
        let before = Totals::steps(&counters(100.0, 1_000_000.0)).unwrap();
        let now = Totals::steps(&counters(200.0, 2_000_000.0)).unwrap();
        assert_eq!(now.rows.len(), 1);
        let mut sums = Sums::default();
        sums.add(&before, &now, now.count - before.count);
        // The last hundred took 3 ms each to make the mean of all 2 ms.
        assert_eq!((sums.frames, sums.rows[0].total_ms), (100.0, 300.0));
        assert_eq!(Totals::steps(&json!({"counts": {}})), None);
    }

    #[test]
    fn a_pass_has_its_triangles_only_when_every_draw_is_listed() {
        let answer = json!({"armed": false, "frame": {"present": 9, "ms": 8.0, "totals": {"draws": 3, "vertices": 36},
            "passes": [{"index": 0, "stages": ["world"], "color": "Game(1)", "target": "scene", "draws": 2, "vertices": 24, "textures": {"DXT1": 2}, "blended": 0, "depth_writes": 2},
                {"index": 1, "stages": ["hud"], "color": "Game(1)", "draws": 1, "vertices": 12}],
            "draws": [{"pass": 0, "primitive": "TriangleList", "vertices": 12}, {"pass": 0, "primitive": "TriangleStrip", "vertices": 12}]}});
        let d = drawing(&answer).unwrap();
        assert_eq!((d.passes[0].triangles, d.passes[1].triangles, d.triangles), (Some(14), None, None));
        assert_eq!((d.passes[0].target.as_str(), d.passes[1].target.as_str()), ("scene", "Game(1)"));
        assert!(drawing(&json!({"armed": true})).is_none());
        assert_eq!(triangles("LineList", 12), None);
    }

    #[test]
    fn a_build_that_cannot_sample_says_why() {
        let mut r = Recording::default();
        r.take_capture(&json!({"spikes": [], "sampling": {"unavailable": "built without perf"}}));
        assert_eq!((r.no_functions.as_deref(), r.functions.len()), (Some("built without perf"), 0));
    }
}
