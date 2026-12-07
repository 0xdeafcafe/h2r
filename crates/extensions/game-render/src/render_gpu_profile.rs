//! `profile.gpu` (docs/extensions/agent/agent-api-render.md, "`profile.gpu`"):
//! the renderer's timed frames over a window, summed per stage and pass.
//! The host arms the renderer's timestamp queries for the window
//! ([`GpuSource`], `gfx::timing`) and hands over each frame read back;
//! [`summarise`] is the pure aggregation and [`write_csv`] the per-row dump.
//! [`GpuProfiler`] is the method itself, a held one ([`agent::HeldMethod`]):
//! its window outlasts a deferred answer.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use agent_proto::{RpcError, code};
use agent_proto_render::{GpuAdapter, GpuFrameSource, GpuPassRow, GpuProfileStats, GpuSpike, GpuSpikePart, GpuStageRow, GpuUnmeasured, UsStats};
use serde_json::Value;
use timeline::host_clock::Instant;

/// One stage of a timed frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuStage {
    pub view: u8,
    pub slot: &'static str,
    pub stage: &'static str,
    pub mirrored: bool,
    /// Its first pass's start to its last pass's end, or why it has none.
    pub nanos: Result<u64, String>,
    /// What it adds to the frame: its passes after the passes ahead of
    /// them ended (`gfx::timing::StageTime::own_ns`).
    pub own_ns: Option<u64>,
    /// Each pass that wrote both timestamps: its label, start to end, and
    /// own time.
    pub passes: Vec<GpuPass>,
}

/// One pass of a timed stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuPass {
    pub label: &'static str,
    /// Its start to its end.
    pub nanos: u64,
    /// The part of it after every pass begun before it had ended.
    pub own_ns: u64,
}

/// A timed frame, as the renderer read it back.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuFrame {
    /// The renderer's draw number.
    pub frame: u64,
    /// A private capture's walk, not the display's.
    pub private: bool,
    /// First timestamp to last.
    pub span_ns: Option<u64>,
    /// Of the span, the time stamped passes account for: the sum of the
    /// stages' own times.
    pub covered_ns: u64,
    pub stages: Vec<GpuStage>,
}

/// What the host handed over since the last drain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuDrain {
    pub frames: Vec<GpuFrame>,
    /// Frames the host's history dropped before a drain took them.
    pub dropped: u64,
    /// Draws that went untimed because every query set was in flight.
    pub skipped: u64,
}

/// The renderer's timestamp queries, as the host exposes them.
pub trait GpuSource: Send {
    /// The adapter, or why nothing can be timed (no renderer).
    fn adapter(&self) -> Result<GpuAdapter, String>;
    /// Starts timing every frame, with an empty history.
    fn arm(&mut self);
    /// The frames read back since the last drain, oldest first.
    fn drain(&mut self) -> GpuDrain;
    /// Stops timing.
    fn disarm(&mut self);
}

/// How [`summarise`] reads a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub budget_ms: f64,
    pub spikes: usize,
    pub passes: bool,
    pub source: GpuFrameSource,
}

fn us(ns: u64) -> f64 {
    (ns as f64 / 10.0).round() / 100.0
}

/// Nearest rank, as `profile.capture`.
fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn stats(mut v: Vec<u64>) -> UsStats {
    v.sort_unstable();
    let total: u64 = v.iter().sum();
    UsStats {
        mean: us(total / v.len().max(1) as u64),
        p50: us(percentile(&v, 50.0)),
        p95: us(percentile(&v, 95.0)),
        p99: us(percentile(&v, 99.0)),
        max: us(v.last().copied().unwrap_or(0)),
    }
}

type Key = (u8, &'static str, &'static str, bool);

fn key(s: &GpuStage) -> Key {
    (s.view, s.slot, s.stage, s.mirrored)
}

fn name(k: &Key) -> String {
    let m = if k.3 { " (mirrored)" } else { "" };
    format!("{}/{}/{}{m}", k.0, k.1, k.2)
}

#[derive(Default)]
struct StageSum {
    /// Per frame it ran in: its own time (a key twice in a frame sums).
    per_frame: Vec<u64>,
    /// Per frame it ran in: its start to end.
    spans: Vec<u64>,
    /// Per pass label: per frame it ran in, its count, own time and span.
    passes: BTreeMap<&'static str, Vec<PassSum>>,
}

#[derive(Clone, Copy, Default)]
struct PassSum {
    count: u64,
    own: u64,
    span: u64,
}

#[derive(Default)]
struct FrameStage {
    own: u64,
    span: u64,
    passes: BTreeMap<&'static str, PassSum>,
}

/// The window's frames of `p.source`, summed per stage (sorted by what
/// they cost a frame) and per pass, the work that has no time, and the
/// frames whose span went over the budget with their costliest stages.
pub fn summarise(frames: &[GpuFrame], p: &Summary) -> GpuProfileStats {
    let frames: Vec<&GpuFrame> = frames
        .iter()
        .filter(|f| match p.source {
            GpuFrameSource::Display => !f.private,
            GpuFrameSource::Private => f.private,
            GpuFrameSource::All => true,
        })
        .collect();
    let n = frames.len();
    let mut sums: BTreeMap<Key, StageSum> = BTreeMap::new();
    let mut unmeasured: BTreeMap<(Key, String), usize> = BTreeMap::new();
    for f in &frames {
        let mut this: BTreeMap<Key, FrameStage> = BTreeMap::new();
        let mut missing: BTreeMap<(Key, String), ()> = BTreeMap::new();
        for s in &f.stages {
            match &s.nanos {
                Ok(ns) => {
                    let e = this.entry(key(s)).or_default();
                    e.own += s.own_ns.unwrap_or(0);
                    e.span += ns;
                    for pass in &s.passes {
                        let pe = e.passes.entry(pass.label).or_default();
                        pe.count += 1;
                        pe.own += pass.own_ns;
                        pe.span += pass.nanos;
                    }
                }
                Err(why) => {
                    missing.insert((key(s), why.clone()), ());
                }
            }
        }
        for (k, fs) in this {
            let sum = sums.entry(k).or_default();
            sum.per_frame.push(fs.own);
            sum.spans.push(fs.span);
            for (label, v) in fs.passes {
                sum.passes.entry(label).or_default().push(v);
            }
        }
        for (k, ()) in missing {
            *unmeasured.entry(k).or_default() += 1;
        }
    }
    let spans: Vec<u64> = frames.iter().map(|f| f.span_ns.unwrap_or(0)).collect();
    let mean_span = spans.iter().sum::<u64>() as f64 / n.max(1) as f64;
    let per_window = |total: u64| us((total as f64 / n.max(1) as f64).round() as u64);
    let mut stages: Vec<GpuStageRow> = sums
        .into_iter()
        .map(|(k, sum)| {
            let total: u64 = sum.per_frame.iter().sum();
            let ran = sum.per_frame.len();
            GpuStageRow {
                view: k.0,
                slot: k.1.into(),
                stage: k.2.into(),
                mirrored: k.3,
                frames: ran,
                per_frame_us: per_window(total),
                share_pct: if mean_span > 0.0 { (total as f64 / n as f64 / mean_span * 1000.0).round() / 10.0 } else { 0.0 },
                us: stats(sum.per_frame),
                span_us: stats(sum.spans),
                passes: if p.passes {
                    let mut rows: Vec<GpuPassRow> = sum
                        .passes
                        .into_iter()
                        .map(|(label, v)| GpuPassRow {
                            label: label.into(),
                            count: ((v.iter().map(|s| s.count).sum::<u64>() as f64 / ran.max(1) as f64) * 100.0).round() / 100.0,
                            per_frame_us: per_window(v.iter().map(|s| s.own).sum()),
                            span_per_frame_us: per_window(v.iter().map(|s| s.span).sum()),
                            us: stats(v.iter().map(|s| s.own).collect()),
                        })
                        .collect();
                    rows.sort_by(|a, b| b.per_frame_us.total_cmp(&a.per_frame_us));
                    rows
                } else {
                    Vec::new()
                },
            }
        })
        .collect();
    stages.sort_by(|a, b| b.per_frame_us.total_cmp(&a.per_frame_us));
    let unmeasured = unmeasured
        .into_iter()
        .map(|((k, reason), frames)| GpuUnmeasured {
            view: k.0,
            slot: k.1.into(),
            stage: k.2.into(),
            mirrored: k.3,
            reason,
            frames,
        })
        .collect();
    let budget_ns = (p.budget_ms * 1e6) as u64;
    let mut over: Vec<&&GpuFrame> = frames.iter().filter(|f| f.span_ns.is_some_and(|s| s > budget_ns)).collect();
    over.sort_by_key(|f| std::cmp::Reverse(f.span_ns));
    let spikes = over
        .iter()
        .take(p.spikes)
        .map(|f| {
            let mut by: BTreeMap<Key, u64> = BTreeMap::new();
            for s in &f.stages {
                if let (Ok(_), Some(ns)) = (&s.nanos, s.own_ns) {
                    *by.entry(key(s)).or_default() += ns;
                }
            }
            let mut top: Vec<(Key, u64)> = by.into_iter().collect();
            top.sort_by_key(|(_, ns)| std::cmp::Reverse(*ns));
            GpuSpike {
                frame: f.frame,
                source: if f.private { "private" } else { "display" }.into(),
                gpu_us: us(f.span_ns.unwrap_or(0)),
                covered_us: us(f.covered_ns),
                top: top.into_iter().take(5).map(|(k, ns)| GpuSpikePart { stage: name(&k), us: us(ns) }).collect(),
            }
        })
        .collect();
    GpuProfileStats {
        source: p.source,
        frames: n,
        frame_gpu_us: stats(spans.clone()),
        covered_us: stats(frames.iter().map(|f| f.covered_ns).collect()),
        uncovered_us: stats(frames.iter().map(|f| f.span_ns.unwrap_or(0).saturating_sub(f.covered_ns)).collect()),
        stages,
        unmeasured,
        budget_ms: p.budget_ms,
        over_budget: over.len(),
        spikes,
    }
}

/// One row per frame (`pass` empty, the stage `span`), per stage and per
/// pass: `frame,source,view,slot,stage,mirrored,pass,us,own_us,reason`.
pub fn write_csv(path: &Path, frames: &[GpuFrame]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(w, "frame,source,view,slot,stage,mirrored,pass,us,own_us,reason")?;
    for f in frames {
        let src = if f.private { "private" } else { "display" };
        let span = f.span_ns.map_or(String::new(), |ns| us(ns).to_string());
        writeln!(w, "{},{src},,frame,span,,,{span},,", f.frame)?;
        writeln!(w, "{},{src},,frame,covered,,,{},,", f.frame, us(f.covered_ns))?;
        for s in &f.stages {
            let m = u8::from(s.mirrored);
            match &s.nanos {
                Ok(ns) => {
                    let own = s.own_ns.map_or(String::new(), |ns| us(ns).to_string());
                    writeln!(w, "{},{src},{},{},{},{m},,{},{own},", f.frame, s.view, s.slot, s.stage, us(*ns))?
                }
                Err(why) => {
                    let why = why.replace('"', "'");
                    writeln!(w, "{},{src},{},{},{},{m},,,,\"{why}\"", f.frame, s.view, s.slot, s.stage)?
                }
            }
            for pass in &s.passes {
                writeln!(
                    w,
                    "{},{src},{},{},{},{m},{},{},{},",
                    f.frame,
                    s.view,
                    s.slot,
                    s.stage,
                    pass.label,
                    us(pass.nanos),
                    us(pass.own_ns)
                )?;
            }
        }
    }
    w.flush()
}

// ---- the held method ----

/// The longest a window by ticks waits, in wall time: a game that stops
/// ticking still answers (`complete: false`).
const TICKS_WALL: Duration = Duration::from_secs(600);

/// A `profile.gpu` waiting for its window to pass, holding the frames
/// read back so far.
struct Capturing {
    from_ticks: u64,
    tick_limit: Option<u64>,
    deadline: Instant,
    summary: Summary,
    adapter: GpuAdapter,
    frames: Vec<GpuFrame>,
    dropped: u64,
    skipped: u64,
}

/// `profile.gpu` as the agent holds it ([`agent::HeldMethod`]): it arms
/// the renderer's timestamp queries, drains them at each boundary and
/// answers once its ticks or milliseconds have passed.
pub struct GpuProfiler {
    source: Option<Box<dyn GpuSource>>,
    capture: Option<Capturing>,
}

impl GpuProfiler {
    /// Over `source`, the renderer's timestamp queries; `None` where the
    /// game has no native renderer (every call is refused `UNAVAILABLE`).
    pub fn new(source: Option<Box<dyn GpuSource>>) -> Self {
        Self { source, capture: None }
    }

    fn disarm(&mut self) {
        if let Some(g) = self.source.as_mut() {
            g.disarm();
        }
    }

    /// Takes what the renderer read back into the running window.
    fn drain(&mut self) {
        let (Some(c), Some(g)) = (self.capture.as_mut(), self.source.as_mut()) else { return };
        let d = g.drain();
        c.frames.extend(d.frames);
        c.dropped += d.dropped;
        c.skipped += d.skipped;
    }
}

impl agent::HeldMethod for GpuProfiler {
    fn start(&mut self, params: Value, ctx: &agent::HeldCtx<'_>) -> Result<(), RpcError> {
        use agent_proto_render::GpuProfileParams as P;
        let p: P = serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
        let bad = |m: String| Err(RpcError::new(code::INVALID_PARAMS, m));
        let (tick_limit, window) = match (p.ticks, p.ms) {
            (Some(t), None) if (1..=P::MAX_TICKS).contains(&t) => (Some(t), TICKS_WALL),
            (None, Some(ms)) if (1..=P::MAX_MS).contains(&ms) => (None, Duration::from_millis(ms)),
            (Some(_), None) => return bad(format!("ticks must be 1 to {}", P::MAX_TICKS)),
            (None, Some(_)) => return bad(format!("ms must be 1 to {}", P::MAX_MS)),
            _ => return bad("give ticks or ms (one of them)".into()),
        };
        let budget_ms = p.budget_ms.unwrap_or(P::DEFAULT_BUDGET_MS);
        if !(budget_ms.is_finite() && budget_ms > 0.0) {
            return bad("budget_ms must be more than 0".into());
        }
        let spikes = p.spikes.unwrap_or(P::DEFAULT_SPIKES);
        if spikes > P::MAX_SPIKES {
            return bad(format!("spikes must be at most {}", P::MAX_SPIKES));
        }
        let source = self.source.as_mut().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "no native renderer: GPU timing needs one (h2 play, not a headless run)")
        })?;
        let adapter = source.adapter().map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        if !adapter.pass_timestamps {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                format!("the adapter {} lacks TIMESTAMP_QUERY: nothing can be timed", adapter.name),
            ));
        }
        source.arm();
        self.capture = Some(Capturing {
            from_ticks: ctx.ticks,
            tick_limit,
            deadline: Instant::now() + window,
            summary: Summary { budget_ms, spikes, passes: p.passes, source: p.source.unwrap_or_default() },
            adapter,
            frames: Vec::new(),
            dropped: 0,
            skipped: 0,
        });
        Ok(())
    }

    fn settle(&mut self, ctx: &agent::HeldCtx<'_>) -> Option<Result<Value, RpcError>> {
        self.drain();
        let c = self.capture.as_ref()?;
        let by_ticks = c.tick_limit.is_some_and(|n| ctx.ticks - c.from_ticks >= n);
        if !by_ticks && Instant::now() < c.deadline {
            return None;
        }
        let c = self.capture.take()?;
        self.disarm();
        let stats = summarise(&c.frames, &c.summary);
        let stem = format!(
            "gpu-{}",
            timeline::host_clock::system_now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
        );
        let csv = ctx.dir.join("captures").join(format!("{stem}.csv"));
        Some(match write_csv(&csv, &c.frames) {
            Ok(()) => Ok(serde_json::to_value(agent_proto_render::GpuProfile {
                at: ctx.at.clone(),
                ticks: ctx.ticks - c.from_ticks,
                complete: c.tick_limit.is_none() || by_ticks,
                adapter: c.adapter,
                dropped: c.dropped,
                skipped: c.skipped,
                stats,
                csv: csv.display().to_string(),
            })
            .expect("results serialise")),
            Err(e) => Err(RpcError::new(code::UNAVAILABLE, format!("writing {}: {e}", csv.display()))),
        })
    }

    fn cancel(&mut self) {
        self.capture = None;
        self.disarm();
    }
}

/// Registers `profile.gpu` over `source` (`None` where the game has no
/// native renderer: the method is listed and refuses).
pub fn add_method(agent: &agent::Agent, source: Option<Box<dyn GpuSource>>) {
    agent.add_held_method(
        agent_proto_render::method::PROFILE_GPU,
        agent::Access::Read,
        Box::new(GpuProfiler::new(source)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(slot: &'static str, name: &'static str, ns: Result<u64, &str>, passes: &[(&'static str, u64)]) -> GpuStage {
        GpuStage {
            view: 0,
            slot,
            stage: name,
            mirrored: false,
            own_ns: ns.ok(),
            nanos: ns.map_err(Into::into),
            passes: passes.iter().map(|&(label, ns)| GpuPass { label, nanos: ns, own_ns: ns }).collect(),
        }
    }

    fn frame(n: u64, span_us: u64, stages: Vec<GpuStage>) -> GpuFrame {
        GpuFrame { frame: n, private: false, span_ns: Some(span_us * 1000), covered_ns: span_us * 900, stages }
    }

    fn summary() -> Summary {
        Summary { budget_ms: 10.0, spikes: 5, passes: true, source: GpuFrameSource::Display }
    }

    /// Three display frames and one private capture: the world in every
    /// display frame, post in two, the clear never timed.
    fn window() -> Vec<GpuFrame> {
        let world = |us: u64| stage("opaque", "world", Ok(us * 1000), &[("world", us * 1000)]);
        let post = |a: u64, b: u64| {
            stage("after_post", "post", Ok((a + b) * 1000), &[("bloom", a * 1000), ("bloom", b * 1000)])
        };
        let clear = || stage("frame", "clear", Err("no draws"), &[]);
        vec![
            frame(1, 6000, vec![clear(), world(4000), post(500, 500)]),
            frame(2, 5000, vec![clear(), world(3000)]),
            frame(3, 14000, vec![clear(), world(11000), post(1000, 1000)]),
            GpuFrame { private: true, ..frame(4, 90000, vec![world(80000)]) },
        ]
    }

    #[test]
    fn stages_sort_by_what_they_cost_a_frame_with_percentiles_and_passes() {
        let g = summarise(&window(), &summary());
        assert_eq!(g.frames, 3, "the private capture is kept apart");
        assert_eq!(g.frame_gpu_us.mean, 8333.33);
        assert_eq!((g.frame_gpu_us.p50, g.frame_gpu_us.max), (6000.0, 14000.0));
        let names: Vec<_> = g.stages.iter().map(|s| s.stage.as_str()).collect();
        assert_eq!(names, ["world", "post"]);
        let world = &g.stages[0];
        assert_eq!((world.frames, world.per_frame_us, world.us.max), (3, 6000.0, 11000.0));
        assert_eq!(world.share_pct, 72.0);
        let post = &g.stages[1];
        assert_eq!(post.frames, 2);
        assert_eq!(post.per_frame_us, 1000.0, "3000 us over three frames");
        assert_eq!(post.us.mean, 1500.0, "per frame it ran in");
        assert_eq!(post.passes[0].label, "bloom");
        assert_eq!(post.passes[0].count, 2.0);
        assert_eq!(g.unmeasured.len(), 1);
        assert_eq!((g.unmeasured[0].stage.as_str(), g.unmeasured[0].frames), ("clear", 3));
        assert_eq!(g.unmeasured[0].reason, "no draws");
        assert_eq!(g.uncovered_us.max, 1400.0);
    }

    #[test]
    fn stages_rank_by_their_own_time_not_their_overlapping_span() {
        // The HUD's passes start while the world still runs: a long span,
        // little of its own.
        let hud = GpuStage {
            own_ns: Some(300_000),
            passes: vec![
                GpuPass { label: "hud", nanos: 4_000_000, own_ns: 100_000 },
                GpuPass { label: "hud", nanos: 4_100_000, own_ns: 200_000 },
            ],
            ..stage("overlay", "hud", Ok(4_100_000), &[])
        };
        let world = stage("opaque", "world", Ok(3_000_000), &[("world", 3_000_000)]);
        let g = summarise(&[frame(1, 3300, vec![world, hud])], &summary());
        let names: Vec<_> = g.stages.iter().map(|s| s.stage.as_str()).collect();
        assert_eq!(names, ["world", "hud"]);
        let hud = &g.stages[1];
        assert_eq!((hud.per_frame_us, hud.span_us.max), (300.0, 4100.0));
        assert_eq!((hud.passes[0].per_frame_us, hud.passes[0].span_per_frame_us, hud.passes[0].count), (300.0, 8100.0, 2.0));
    }

    #[test]
    fn a_frame_over_the_budget_is_a_spike_with_its_top_stages() {
        let g = summarise(&window(), &summary());
        assert_eq!(g.over_budget, 1);
        assert_eq!(g.spikes[0].frame, 3);
        assert_eq!(g.spikes[0].gpu_us, 14000.0);
        assert_eq!(g.spikes[0].top[0], GpuSpikePart { stage: "0/opaque/world".into(), us: 11000.0 });
        assert_eq!(g.spikes[0].top[1].stage, "0/after_post/post");
        let none = summarise(&window(), &Summary { spikes: 0, ..summary() });
        assert!(none.spikes.is_empty() && none.over_budget == 1, "listed or not, every spike counts");
    }

    #[test]
    fn the_source_picks_whose_frames_and_passes_can_be_left_out() {
        let private = summarise(&window(), &Summary { source: GpuFrameSource::Private, ..summary() });
        assert_eq!((private.frames, private.stages.len()), (1, 1));
        assert_eq!(private.over_budget, 1);
        let all = summarise(&window(), &Summary { source: GpuFrameSource::All, passes: false, ..summary() });
        assert_eq!(all.frames, 4);
        assert!(all.stages.iter().all(|s| s.passes.is_empty()));
        let empty = summarise(&[], &summary());
        assert_eq!((empty.frames, empty.frame_gpu_us.mean, empty.stages.len()), (0, 0.0, 0));
    }

    #[test]
    fn the_csv_has_a_span_row_per_frame_and_a_row_per_stage_and_pass() {
        let dir = std::env::temp_dir().join(format!("h2-agent-gpu-csv-{}", std::process::id()));
        let path = dir.join("gpu.csv");
        write_csv(&path, &window()[..1]).unwrap();
        let csv = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "frame,source,view,slot,stage,mirrored,pass,us,own_us,reason");
        assert_eq!(lines[1], "1,display,,frame,span,,,6000,,");
        assert!(lines.contains(&"1,display,0,frame,clear,0,,,,\"no draws\""));
        assert!(lines.contains(&"1,display,0,opaque,world,0,,4000,4000,"));
        assert!(lines.contains(&"1,display,0,after_post,post,0,bloom,500,500,"));
        assert_eq!(lines.len(), 1 + 2 + 1 + 2 + 3);
        let _ = std::fs::remove_dir_all(dir);
    }
    /// A renderer's timestamp queries in a jar: the test hands frames over
    /// as they are "read back", and sees the arming.
    #[derive(Clone, Default)]
    struct Jar {
        calls: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
        frames: std::sync::Arc<std::sync::Mutex<Vec<GpuFrame>>>,
    }

    impl Jar {
        fn read_back(&self, frame: u64, span_us: u64) {
            let stage = GpuStage {
                view: 0,
                slot: "opaque",
                stage: "world",
                mirrored: false,
                nanos: Ok(span_us * 800),
                own_ns: Some(span_us * 800),
                passes: vec![GpuPass { label: "world", nanos: span_us * 800, own_ns: span_us * 800 }],
            };
            let f = GpuFrame { frame, private: false, span_ns: Some(span_us * 1000), covered_ns: span_us * 800, stages: vec![stage] };
            self.frames.lock().unwrap().push(f);
        }
    }

    impl GpuSource for Jar {
        fn adapter(&self) -> Result<GpuAdapter, String> {
            Ok(GpuAdapter { name: "test gpu".into(), backend: "Metal".into(), pass_timestamps: true, ..Default::default() })
        }
        fn arm(&mut self) {
            self.calls.lock().unwrap().push("arm");
        }
        fn drain(&mut self) -> GpuDrain {
            GpuDrain { frames: std::mem::take(&mut *self.frames.lock().unwrap()), dropped: 0, skipped: 1 }
        }
        fn disarm(&mut self) {
            self.calls.lock().unwrap().push("disarm");
        }
    }

    fn at(ticks: u64) -> agent_proto::At {
        agent_proto::At {
            tick: Some(ticks),
            ticks,
            activation: 1,
            map_ticks: ticks,
            present: ticks,
            map: None,
            mode: None,
            bsp: None,
            phase: agent_proto::Phase::Gameplay,
            paused: false,
            boundary: agent_proto::Boundary::Tick,
        }
    }

    #[test]
    fn profile_gpu_arms_for_its_ticks_and_answers_stage_times_and_a_csv() {
        use agent::{HeldCtx, HeldMethod};
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("h2-gpu-held-{}", std::process::id()));
        let ctx = |ticks| HeldCtx { ticks, at: at(ticks), dir: &dir };
        let mut none = GpuProfiler::new(None);
        let refused = none.start(json!({"ticks": 2}), &ctx(0)).unwrap_err();
        assert_eq!(refused.code, code::UNAVAILABLE, "no renderer: {}", refused.message);
        let jar = Jar::default();
        let mut p = GpuProfiler::new(Some(Box::new(jar.clone())));
        p.start(json!({"ticks": 2, "passes": true, "budget_ms": 10.0}), &ctx(10)).unwrap();
        assert_eq!(*jar.calls.lock().unwrap(), ["arm"]);
        // The server settles at the end of the tick the call started on too:
        // one drain per settle, and the jar skips one frame per drain.
        assert!(p.settle(&ctx(10)).is_none());
        jar.read_back(1, 8000);
        assert!(p.settle(&ctx(11)).is_none());
        jar.read_back(2, 12000);
        let r = p.settle(&ctx(12)).expect("two ticks passed").unwrap();
        assert_eq!(*jar.calls.lock().unwrap(), ["arm", "disarm"]);
        assert_eq!((r["frames"].clone(), r["ticks"].clone(), r["skipped"].clone()), (json!(2), json!(2), json!(3)), "{r}");
        assert_eq!(r["adapter"]["name"], "test gpu");
        assert_eq!(r["frame_gpu_us"]["max"], 12000.0);
        assert_eq!(r["stages"][0]["stage"], "world");
        assert_eq!(r["stages"][0]["passes"][0]["label"], "world");
        assert_eq!(r["over_budget"], 1);
        assert_eq!(r["spikes"][0]["frame"], 2);
        let csv = std::fs::read_to_string(r["csv"].as_str().unwrap()).unwrap();
        assert!(csv.lines().any(|l| l == "2,display,,frame,span,,,12000,,"), "{csv}");
        assert!(p.settle(&ctx(13)).is_none(), "answered once");
        let e = p.start(json!({"ticks": 0}), &ctx(13)).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
        p.start(json!({"ms": 60000}), &ctx(13)).unwrap();
        p.cancel();
        assert_eq!(*jar.calls.lock().unwrap(), ["arm", "disarm", "arm", "disarm"]);
        assert!(p.settle(&ctx(14)).is_none(), "a cancelled window never answers");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
