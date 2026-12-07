//! `load.timeline`: each level load (or BSP switch, or long stall) from
//! the game's ticks, with what the frames in it counted.
//!
//! A load is a stall (no tick for [`STALL`], or a change of map or BSP
//! between two ticks), then a settle (the next
//! [`LoadRecord::SETTLE_TICKS`] ticks). Each part gets the difference of
//! the frame-stats running totals ([`timeline::phase::totals`]) across it:
//! file bytes read, uploads, shader and pipeline compiles, phase times. The
//! first tick of the run is a `boot` load from when the agent started.

use std::collections::VecDeque;
use std::time::Duration;
use timeline::host_clock::Instant;

use agent_proto::{LoadParams, LoadRecord, LoadSegment, SetsMs};
use timeline::phase::{Phase, Totals};

/// A gap between ticks at least this long is a stall (the agent's
/// `loading` phase starts at the same point).
pub const STALL: Duration = crate::exec::TICK_STALE;

/// Where running totals come from: frame stats in the game, a fake in tests.
pub trait TotalsSource: Send {
    fn totals(&mut self) -> Option<Totals>;
}

/// The game's frame stats.
pub struct TimelineTotals;

impl TotalsSource for TimelineTotals {
    fn totals(&mut self) -> Option<Totals> {
        timeline::phase::totals()
    }
}

struct LastTick {
    at: Instant,
    map: Option<String>,
    bsp: Option<u32>,
    totals: Option<Totals>,
}

struct Settling {
    rec: LoadRecord,
    from: Instant,
    totals: Option<Totals>,
    ticks: u64,
}

pub struct LoadTracker {
    started: Instant,
    last: Option<LastTick>,
    settling: Option<Settling>,
    done: VecDeque<LoadRecord>,
    /// Frame stats were off at some point a load needed them.
    pub no_frame_stats: bool,
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e5).round() / 100.0
}

/// `t` as the wire's per-set map.
pub fn sets_ms(t: &render_bridge::load_progress::SetTimes) -> SetsMs {
    SetsMs {
        world: t.get("world"),
        objects: t.get("objects"),
        lights: t.get("lights"),
        post: t.get("post"),
    }
}

/// The stall segment, with the last map load's set times on it.
fn stall_segment(d: Duration, a: Option<&Totals>, b: Option<&Totals>) -> LoadSegment {
    let t = render_bridge::load_progress::set_times();
    let mut s = segment("stall", d, a, b);
    s.sets_ms = Some(sets_ms(&t));
    s.finish_wait_ms = Some(t.finish_wait_ms);
    s
}

/// The launch so far, for `load.timeline`'s `launch`.
pub fn launch_timeline() -> agent_proto::LaunchTimeline {
    let now = timeline::launch::elapsed();
    agent_proto::LaunchTimeline { now_ms: ms(now), steps: launch_steps(now, &timeline::launch::recorded()) }
}

/// The steps that began before the first tick, in the order they began.
fn launch_steps(ticks: Duration, steps: &[timeline::launch::Step]) -> Vec<agent_proto::LaunchStep> {
    let mut out: Vec<_> = steps
        .iter()
        .filter(|s| s.at <= ticks)
        .map(|s| agent_proto::LaunchStep { name: s.name.into(), at_ms: ms(s.at), ms: ms(s.took) })
        .collect();
    out.sort_by(|a, b| a.at_ms.total_cmp(&b.at_ms));
    out
}

fn segment(name: &str, d: Duration, a: Option<&Totals>, b: Option<&Totals>) -> LoadSegment {
    let mut s = LoadSegment {
        name: name.into(),
        ms: ms(d),
        ..Default::default()
    };
    let zero = Totals::default();
    if let Some(b) = b {
        let t = b.since(a.unwrap_or(&zero));
        s.frames = t.frames;
        for p in Phase::ALL {
            let ns = t.phase_ns[p as usize];
            if ns > 0 {
                s.phases_ms
                    .insert(p.label().into(), ms(Duration::from_nanos(ns)));
            }
        }
        for (i, label) in timeline::phase::counter_columns() {
            let n = t.counts[i];
            if n > 0 {
                s.counts.insert(label.into(), n);
            }
        }
    }
    s
}

impl Default for LoadTracker {
    /// Started now: the agent is made before the game runs.
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl LoadTracker {
    pub fn new(started: Instant) -> LoadTracker {
        LoadTracker {
            started,
            last: None,
            settling: None,
            done: VecDeque::new(),
            no_frame_stats: false,
        }
    }

    fn finish(&mut self, s: Settling, now: Instant, totals: Option<&Totals>, settled: bool) {
        let mut rec = s.rec;
        let d = now.saturating_duration_since(s.from);
        rec.settle_ms = ms(d);
        rec.settled = settled;
        rec.segments
            .push(segment("settle", d, s.totals.as_ref(), totals));
        if self.done.len() == LoadParams::KEEP {
            self.done.pop_front();
        }
        self.done.push_back(rec);
    }

    /// After each game tick.
    pub fn on_tick(
        &mut self,
        now: Instant,
        map: Option<String>,
        bsp: Option<u32>,
        present: u64,
        totals: Option<Totals>,
    ) {
        if totals.is_none() {
            self.no_frame_stats = true;
        }
        let (kind, from, from_map, from_bsp, before) = match &self.last {
            None => (
                Some("boot"),
                self.started,
                None,
                None,
                Some(Totals::default()),
            ),
            Some(l) => {
                let kind = if l.map != map {
                    Some("map")
                } else if l.bsp != bsp {
                    Some("bsp")
                } else if now.saturating_duration_since(l.at) >= STALL {
                    Some("stall")
                } else {
                    None
                };
                (kind, l.at, l.map.clone(), l.bsp, l.totals)
            }
        };
        if let Some(kind) = kind {
            if let Some(s) = self.settling.take() {
                // Another load before this one settled: it ends at the
                // tick before.
                self.finish(s, from, before.as_ref(), false);
            }
            let stall = now.saturating_duration_since(from);
            let mut rec = LoadRecord {
                kind: kind.into(),
                from_map,
                map: map.clone(),
                from_bsp,
                bsp,
                present,
                stall_ms: ms(stall),
                segments: vec![stall_segment(stall, before.as_ref(), totals.as_ref())],
                ..Default::default()
            };
            if kind == "boot" {
                // The whole launch, from `main`: says the `launch:` line once.
                let (ticks, steps) = timeline::launch::report();
                rec.launch_ms = Some(ms(ticks));
                rec.launch_steps = launch_steps(ticks, &steps);
            }
            self.settling = Some(Settling {
                rec,
                from: now,
                totals,
                ticks: 0,
            });
        } else if let Some(s) = &mut self.settling {
            s.ticks += 1;
            if s.ticks >= LoadRecord::SETTLE_TICKS {
                let s = self.settling.take().expect("settling");
                self.finish(s, now, totals.as_ref(), true);
            }
        }
        self.last = Some(LastTick {
            at: now,
            map,
            bsp,
            totals,
        });
    }

    /// The last `n` loads, oldest first; and the stall going on now, if
    /// the game hasn't ticked for [`STALL`].
    pub fn report(
        &self,
        n: usize,
        now: Instant,
        totals: Option<Totals>,
    ) -> (Vec<LoadRecord>, Option<LoadRecord>) {
        let mut loads: Vec<LoadRecord> = self.done.iter().rev().take(n).cloned().collect();
        loads.reverse();
        let current = match &self.last {
            Some(l) if now.saturating_duration_since(l.at) >= STALL => {
                let d = now.saturating_duration_since(l.at);
                Some(LoadRecord {
                    kind: "stall".into(),
                    from_map: l.map.clone(),
                    from_bsp: l.bsp,
                    stall_ms: ms(d),
                    segments: vec![stall_segment(d, l.totals.as_ref(), totals.as_ref())],
                    ..Default::default()
                })
            }
            None => {
                let d = now.saturating_duration_since(self.started);
                Some(LoadRecord {
                    kind: "boot".into(),
                    stall_ms: ms(d),
                    segments: vec![stall_segment(
                        d,
                        Some(&Totals::default()),
                        totals.as_ref(),
                    )],
                    ..Default::default()
                })
            }
            _ => None,
        };
        (loads, current)
    }
}

/// `load.progress`'s answer: the host's progress through the map load
/// (`render_bridge::load_progress`), which the guest thread writes as it
/// passes the load's steps and nothing in the game reads.
pub fn progress_reply(
    p: render_bridge::load_progress::Progress,
    t: &render_bridge::load_progress::SetTimes,
) -> serde_json::Value {
    serde_json::json!({
        "phase": p.phase.name(),
        "fraction": p.fraction,
        "guest_share": p.guest_share,
        "sets_resident": p.sets_resident,
        "sets_total": p.sets_total,
        "elapsed_ms": p.elapsed_ms,
        "loads": p.loads,
        "sets_ms": sets_ms(t),
    })
}

impl crate::Agent {
    /// Registers `load.progress` as a connection read: answered on the
    /// connection's own thread, so a client asking during a load gets an
    /// answer while the guest thread is still inside it.
    pub fn install_load_progress(&self) {
        self.add_connection_read(agent_proto::method::LOAD_PROGRESS, |_| {
            Ok(progress_reply(
                render_bridge::load_progress::snapshot(),
                &render_bridge::load_progress::set_times(),
            ))
        });
    }
}

#[cfg(test)]
mod tests {
    use timeline::phase::Counter;

    use super::*;

    #[test]
    fn the_progress_reply_names_the_phase_and_counts() {
        use render_bridge::load_progress::{Phase, Progress};
        let times = render_bridge::load_progress::SetTimes {
            sets: vec![("world", 4200), ("objects", 900)],
            finish_wait_ms: 4300,
        };
        let v = progress_reply(Progress {
            phase: Phase::Sets,
            fraction: 0.75,
            guest_share: 1.0,
            sets_resident: 2,
            sets_total: 4,
            elapsed_ms: 1200,
            loads: 3,
        }, &times);
        assert_eq!(v["phase"], "sets");
        assert_eq!(v["fraction"], 0.75);
        assert_eq!((v["sets_resident"].as_u64(), v["sets_total"].as_u64()), (Some(2), Some(4)));
        assert_eq!((v["elapsed_ms"].as_u64(), v["loads"].as_u64()), (Some(1200), Some(3)));
        assert_eq!(v["sets_ms"], serde_json::json!({"world": 4200, "objects": 900, "lights": null, "post": null}));
        let seg = LoadSegment {
            sets_ms: Some(sets_ms(&times)),
            finish_wait_ms: Some(times.finish_wait_ms),
            ..Default::default()
        };
        let v = serde_json::to_value(&seg).unwrap();
        assert_eq!(v["sets_ms"]["world"], 4200);
        assert!(v["sets_ms"]["post"].is_null());
        assert_eq!(v["finish_wait_ms"], 4300);
        // The timeline's stall segment carries the same map and the wait.
        let stall = stall_segment(Duration::from_millis(5), None, None);
        assert_eq!(stall.name, "stall");
        assert!(stall.sets_ms.is_some() && stall.finish_wait_ms.is_some());
    }

    fn totals(frames: u64, read: u64, shaders: u64) -> Option<Totals> {
        let mut t = Totals {
            frames,
            ..Default::default()
        };
        t.counts[Counter::ReadBytes as usize] = read;
        t.counts[Counter::Shaders as usize] = shaders;
        t.phase_ns[Phase::Guest as usize] = frames * 1_000_000;
        Some(t)
    }

    #[test]
    fn boot_then_a_map_load_in_two_segments() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut l = LoadTracker::new(t0);
        // The first tick, 2 s after start: the boot load.
        l.on_tick(
            at(2000),
            Some("mainmenu".into()),
            None,
            50,
            totals(50, 9000, 4),
        );
        for i in 1..=30 {
            l.on_tick(
                at(2000 + i * 33),
                Some("mainmenu".into()),
                None,
                50 + i,
                totals(50 + i, 9000, 4),
            );
        }
        // No tick for 3 s, then the level, which reads 5 MB and compiles
        // shaders as it settles.
        let t = 2000 + 30 * 33;
        l.on_tick(
            at(t + 3000),
            Some("01a_tutorial".into()),
            Some(0),
            200,
            totals(150, 5_009_000, 10),
        );
        for i in 1..=29 {
            l.on_tick(
                at(t + 3000 + i * 33),
                Some("01a_tutorial".into()),
                Some(0),
                200 + i,
                totals(150 + i, 5_009_000, 10),
            );
        }
        let (loads, current) = l.report(8, at(t + 3000 + 29 * 33 + 10), None);
        assert!(current.is_none());
        assert_eq!(loads.len(), 1, "the level hasn't settled yet");
        let boot = &loads[0];
        assert_eq!(
            (boot.kind.as_str(), boot.stall_ms, boot.settled),
            ("boot", 2000.0, true)
        );
        assert_eq!(boot.segments[0].counts["read_bytes"], 9000);
        l.on_tick(
            at(t + 3000 + 30 * 33),
            Some("01a_tutorial".into()),
            Some(0),
            230,
            totals(181, 5_009_100, 12),
        );
        let (loads, _) = l.report(8, at(t + 5000), None);
        let lvl = &loads[1];
        assert_eq!(lvl.kind, "map");
        assert_eq!(lvl.from_map.as_deref(), Some("mainmenu"));
        assert_eq!(
            (lvl.map.as_deref(), lvl.bsp),
            (Some("01a_tutorial"), Some(0))
        );
        assert_eq!(lvl.stall_ms, 3000.0);
        assert!(lvl.settled);
        assert_eq!(lvl.settle_ms, 990.0);
        let stall = &lvl.segments[0];
        assert_eq!((stall.name.as_str(), stall.frames), ("stall", 70));
        assert_eq!(stall.counts["read_bytes"], 5_000_000);
        assert_eq!(stall.counts["shaders"], 6);
        let settle = &lvl.segments[1];
        assert_eq!(settle.counts["read_bytes"], 100);
        assert_eq!(settle.counts["shaders"], 2);
        assert_eq!(l.report(1, at(t + 5000), None).0.len(), 1, "last n");
    }

    #[test]
    fn a_bsp_switch_and_a_stall_now() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut l = LoadTracker::new(t0);
        l.on_tick(at(10), Some("03a".into()), Some(0), 1, None);
        // The BSP changes after 100 ms: a load though short; then a second
        // switch before it settles.
        l.on_tick(at(110), Some("03a".into()), Some(1), 2, None);
        l.on_tick(at(140), Some("03a".into()), Some(2), 3, None);
        let (loads, current) = l.report(8, at(150), None);
        assert_eq!(loads.len(), 2);
        assert_eq!(
            (loads[1].kind.as_str(), loads[1].from_bsp, loads[1].bsp),
            ("bsp", Some(0), Some(1))
        );
        assert!(!loads[1].settled, "cut short by the next switch");
        assert_eq!(loads[1].stall_ms, 100.0);
        assert!(current.is_none());
        assert!(l.no_frame_stats);
        let (_, current) = l.report(8, at(1140), None);
        let c = current.unwrap();
        assert_eq!(
            (c.kind.as_str(), c.stall_ms, c.from_bsp),
            ("stall", 1000.0, Some(2))
        );
    }

    #[test]
    fn before_the_first_tick_the_boot_is_current() {
        let t0 = Instant::now();
        let l = LoadTracker::new(t0);
        let (loads, current) = l.report(8, t0 + Duration::from_millis(400), totals(3, 10, 0));
        assert!(loads.is_empty());
        let c = current.unwrap();
        assert_eq!((c.kind.as_str(), c.stall_ms), ("boot", 400.0));
        assert_eq!(c.segments[0].counts["read_bytes"], 10);
    }
}
