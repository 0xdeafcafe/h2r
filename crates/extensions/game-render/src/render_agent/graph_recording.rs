//! The recorder's producer side: one walk of the displayed frame's native
//! frame graph records into it, and the report is published when the whole
//! walk succeeded.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use timeline::host_clock::Instant;

use agent_proto_render::frame_graph::{DisplayStats, FrameGraphStats, PassSlot};
use agent_proto_render::{FrameRecord, OpRecord, PassRecord, SnapRecord};

use super::{DrawInfo, FrameProbe, Recording, Stage};
use agent_proto_render::compare::{Rgba, write_png};

struct State {
    epoch: u64,
    display: Option<DisplayStats>,
}

static STATE: Mutex<State> = Mutex::new(State {
    epoch: 0,
    display: None,
});

pub fn display_stats() -> Option<DisplayStats> {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .display
        .clone()
}

/// A graph may finish recording on its own GPU after a map or renderer
/// reset. Only its original epoch can publish the displayed counters.
#[derive(Clone, Copy)]
pub struct DisplayEpoch(u64);

impl DisplayEpoch {
    pub fn current() -> Self {
        Self(STATE.lock().unwrap_or_else(|e| e.into_inner()).epoch)
    }

    pub fn presented(self, stats: DisplayStats) {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if state.epoch == self.0 {
            state.display = Some(stats);
        }
    }
}

/// The displayed renderer stopped (a map or renderer reset): a walk still
/// recording is abandoned, its arming waits for the next frame, and nothing
/// the old renderer finishes late is published.
pub fn display_stopped() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.epoch = state.epoch.wrapping_add(1);
    state.display = None;
    let mut p = super::PROBE.lock();
    if let Stage::Graph(arming) = &p.stage {
        p.stage = Stage::Waiting(arming.clone());
    }
}

/// A snapshot's file, deleted unless the report that names it is published
/// ([`Self::retain`]).
pub(super) struct Written(Option<PathBuf>);

impl Written {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().expect("unclaimed snapshot path")
    }

    fn retain(mut self) {
        self.0 = None;
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A single graph execution. Its report is published after successful
/// completion. A walk dropped before that releases its arming for a retry.
pub struct GraphRecording {
    probe: &'static FrameProbe,
    epoch: u64,
    stats: FrameGraphStats,
    recording: Option<Recording>,
    snaps: Vec<(usize, Result<Rgba, String>)>,
}

impl GraphRecording {
    /// The walk of the displayed frame `stats` describes: it records when
    /// the display recorder is armed and no walk is recording already.
    pub fn begin_display(epoch: DisplayEpoch, stats: impl FnOnce() -> FrameGraphStats) -> Option<Self> {
        Self::begin_display_on(&super::PROBE, epoch, stats)
    }

    /// [`begin_display`](Self::begin_display) over `probe`.
    pub fn begin_display_on(
        probe: &'static FrameProbe,
        epoch: DisplayEpoch,
        stats: impl FnOnce() -> FrameGraphStats,
    ) -> Option<Self> {
        if !probe.armed() {
            return None;
        }
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if epoch.0 != state.epoch {
            return None;
        }
        let mut p = probe.lock();
        let Stage::Waiting(arming) = &p.stage else {
            return None;
        };
        let arming = arming.clone();
        let stats = stats();
        if arming.only_present.is_some_and(|n| n != stats.present) {
            return None;
        }
        p.stage = Stage::Graph(arming.clone());
        let recording = Recording {
            rec: FrameRecord {
                seq: arming.seq,
                from_present: stats.present.saturating_sub(1),
                present: stats.present,
                ..Default::default()
            },
            arming,
            began: Instant::now(),
            targets: BTreeSet::new(),
            files: Vec::new(),
        };
        Some(Self {
            probe,
            epoch: state.epoch,
            stats,
            recording: Some(recording),
            snaps: Vec::new(),
        })
    }

    /// The graph explicitly ended one run of work on these attachments.
    /// It may have split two runs on identical attachments with a copy.
    pub fn pass(&mut self, color: impl FnOnce() -> String, depth: impl FnOnce() -> Option<String>) {
        self.stats.passes += 1;
        if let Some(r) = &mut self.recording {
            let color = color();
            r.targets.insert(color.clone());
            r.rec.passes.push(PassRecord {
                index: r.rec.passes.len(),
                color,
                depth: depth(),
                ..Default::default()
            });
        }
    }

    pub fn slot(&mut self, view: u8, name: &str) {
        if let Some(r) = &mut self.recording {
            let slots = &mut r.pass().slots;
            if slots
                .last()
                .is_none_or(|last| last.view != view || last.slot != name)
            {
                slots.push(PassSlot {
                    view,
                    slot: name.to_owned(),
                });
            }
        }
    }

    pub fn draw(&mut self, info: impl FnOnce() -> DrawInfo) {
        self.stats.draws += 1;
        if let Some(r) = &mut self.recording {
            r.draw(info());
        }
    }

    pub fn stage(&mut self, name: &str) {
        if let Some(r) = &mut self.recording {
            r.pass().stages.push(name.to_owned());
        }
    }

    pub fn clear(&mut self) {
        self.stats.clears += 1;
        if let Some(r) = &mut self.recording {
            r.pass().clears += 1;
            r.rec.totals.clears += 1;
        }
    }

    pub fn copy(&mut self, targets: impl FnOnce() -> (String, String)) {
        self.stats.copies += 1;
        if let Some(r) = &mut self.recording {
            let (from, to) = targets();
            r.rec.ops.push(OpRecord {
                op: "copy".into(),
                surface: from,
                detail: to,
                after_draws: r.rec.totals.draws,
            });
            r.rec.totals.copies += 1;
        }
    }

    fn probe(&self) -> &'static FrameProbe {
        self.probe
    }

    fn owns(&self, stage: &Stage, seq: u64) -> bool {
        matches!(stage, Stage::Graph(active) if active.seq == seq)
    }

    fn active(&self, seq: u64) -> bool {
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.epoch == self.epoch && self.owns(&self.probe().lock().stage, seq)
    }

    /// Read the colour at the pass boundary only for the current request.
    /// A read already in progress can finish after a reset or replacement.
    pub fn snapshot(&mut self, index: usize, read: impl FnOnce() -> Result<Rgba, String>) {
        let Some(r) = self.recording.as_ref() else {
            return;
        };
        if !r.arming.snap.contains(&index) || !self.active(r.arming.seq) {
            return;
        }
        let result = read();
        if self.active(r.arming.seq) {
            self.snaps.push((index, result));
        }
    }

    /// Commit counts and the armed report only after every op and final
    /// target readback succeeded. A reset or rearming ignores late results.
    /// The stage GPU times the frame's walk was handed.
    pub fn set_gpu(&mut self, gpu: Option<agent_proto_render::frame_graph::GpuTimes>) {
        self.stats.gpu = gpu;
    }

    pub fn complete(
        mut self,
        scene_hash: u64,
        render_passes: u64,
        backend_draws: u64,
        submits: u64,
    ) {
        self.stats.scene_hash = format!("{scene_hash:016x}");
        self.stats.render_passes = render_passes;
        self.stats.backend_draws = backend_draws;
        self.stats.submits = submits;
        let report = self
            .recording
            .take()
            .filter(|r| self.active(r.arming.seq))
            .map(|r| self.finish_report(r, &agent_proto::cache_dir().join("frames")));
        self.publish(report);
    }

    fn finish_report(&mut self, mut r: Recording, dir: &Path) -> Recording {
        r.rec.ms = r.began.elapsed().as_secs_f64() * 1000.0;
        r.rec.totals.passes = r.rec.passes.len();
        r.rec.totals.targets = r.targets.len();
        r.rec.display_frame = Some(self.stats.clone());
        for (pass, result) in std::mem::take(&mut self.snaps) {
            if !self.active(r.arming.seq) {
                break;
            }
            let result = result.and_then(|rgba| {
                let name = format!(
                    "display-{}-{}-frame-{}-pass-{pass}.png",
                    timeline::process_id(),
                    r.arming.seq,
                    self.stats.present
                );
                let file = Written::new(dir.join(name));
                write_png(file.path(), &rgba).map_err(|e| e.to_string())?;
                let path = file.path().display().to_string();
                r.files.push(file);
                Ok(path)
            });
            r.rec.snaps.push(match result {
                Ok(file) => SnapRecord {
                    pass,
                    file: Some(file),
                    error: None,
                },
                Err(error) => SnapRecord {
                    pass,
                    file: None,
                    error: Some(error),
                },
            });
        }
        for &pass in r.arming.snap.range(r.rec.passes.len()..) {
            r.rec.snaps.push(SnapRecord {
                pass,
                file: None,
                error: Some("no such graph pass".into()),
            });
        }
        r
    }

    /// Files remain unclaimed until the owning probe accepts this report.
    /// The guards outlive both locks, including on the discard paths.
    fn publish(&self, report: Option<Recording>) {
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if state.epoch != self.epoch {
            return;
        }
        let probe = self.probe();
        let mut p = probe.lock();
        if report
            .as_ref()
            .is_some_and(|r| !self.owns(&p.stage, r.arming.seq))
        {
            return;
        }
        if let Some(r) = report {
            p.last = Some(r.rec);
            let previous = std::mem::replace(&mut p.stage, Stage::Idle);
            probe.armed.store(false, Ordering::Relaxed);
            for file in r.files {
                file.retain();
            }
            drop(p);
            drop(state);
            // The arming it replaces drops outside both locks.
            drop(previous);
        }
    }
}

impl Drop for GraphRecording {
    fn drop(&mut self) {
        if let Some(r) = self.recording.take() {
            let mut p = self.probe().lock();
            if matches!(&p.stage, Stage::Graph(active) if active.seq == r.arming.seq) {
                p.stage = Stage::Waiting(r.arming);
            }
        }
    }
}

/// Tests share the recorder's global state (its epoch): each takes this.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Tests: one walk of present `present`'s frame over `probe`, which `f`
/// fills in. Whether the probe took the walk.
#[cfg(test)]
pub(super) fn test_walk(probe: &'static FrameProbe, present: u64, f: impl FnOnce(&mut GraphRecording)) -> bool {
    let stats = || FrameGraphStats {
        map_epoch: 1,
        frame: 1,
        tick: 1,
        present,
        lighting: agent_proto_render::CaptureLighting::Retail,
        options: Default::default(),
        scene_hash: String::new(),
        passes: 0,
        draws: 0,
        clears: 0,
        copies: 0,
        render_passes: 0,
        backend_draws: 0,
        submits: 0,
        gpu: None,
    };
    let Some(mut graph) = GraphRecording::begin_display_on(probe, DisplayEpoch::current(), stats) else {
        return false;
    };
    f(&mut graph);
    graph.complete(1, 1, 1, 1);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto_render::{CaptureLighting, FrameParams};

    /// These tests' own recorder; the game's is shared with other tests.
    static WALK: FrameProbe = FrameProbe::new();

    fn stats() -> FrameGraphStats {
        FrameGraphStats {
            map_epoch: 4,
            frame: 8,
            tick: 14,
            present: 9,
            lighting: CaptureLighting::Dynamic,
            options: Default::default(),
            scene_hash: String::new(),
            passes: 0,
            draws: 0,
            clears: 0,
            copies: 0,
            render_passes: 0,
            backend_draws: 0,
            submits: 0,
                gpu: None,
        }
    }

    fn begin() -> GraphRecording {
        GraphRecording::begin_display_on(&WALK, DisplayEpoch::current(), stats).expect("armed")
    }

    #[test]
    fn an_armed_walk_reports_only_the_completed_draw_and_requested_snapshots() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        display_stopped();
        let p = FrameParams {
            arm: true,
            draws: true,
            max_draws: Some(1),
            snap: vec![1, 4],
            ..FrameParams::default()
        };
        let old = WALK.arm(&p).unwrap().seq.unwrap();
        let mut interrupted = begin();
        interrupted.pass(|| "SceneColour".into(), || None);
        let current = WALK.arm(&p).unwrap().seq.unwrap();
        assert_ne!(old, current);
        interrupted.snapshot(1, || panic!("superseded graph read the GPU"));
        interrupted.complete(10, 1, 0, 1);
        assert_eq!(WALK.reply().seq, Some(current));
        assert!(WALK.reply().frame.is_none());

        // A refusal partway through the graph also leaves the request pending.
        let aborted = begin();
        drop(aborted);
        assert_eq!(WALK.reply().seq, Some(current));
        let mut graph = begin();
        let target = || "SceneColour".to_owned();
        graph.pass(target, || None);
        graph.slot(0, "opaque");
        graph.clear();
        graph.snapshot(0, || panic!("the first pass was not requested"));
        graph.copy(|| (target(), "Aux(0)".into()));
        graph.pass(target, || None);
        graph.slot(0, "opaque");
        graph.slot(0, "after_opaque");
        graph.slot(0, "after_opaque");
        for _ in 0..2 {
            graph.draw(|| DrawInfo {
                color: target(),
                vertices: 3,
                entry: "example".into(),
                outcome: "drawn".into(),
                ..Default::default()
            });
        }
        graph.stage("fog");
        graph.snapshot(1, || Err("test readback failed".into()));
        graph.complete(11, 3, 2, 1);

        let frame = WALK.reply().frame.unwrap();
        assert_eq!(
            (frame.seq, frame.from_present, frame.present),
            (current, 8, 9)
        );
        assert_eq!(
            frame.totals.passes, 2,
            "a copy separates runs on identical attachments"
        );
        assert_eq!(
            (frame.totals.draws, frame.totals.clears, frame.totals.copies),
            (2, 1, 1)
        );
        assert_eq!(
            frame.passes[1]
                .slots
                .iter()
                .map(|s| s.slot.as_str())
                .collect::<Vec<_>>(),
            ["opaque", "after_opaque"]
        );
        assert_eq!(frame.passes[1].stages, ["fog"]);
        assert_eq!(frame.draws.len(), 1);
        assert!(frame.truncated);
        assert_eq!(frame.draws[0].pass, 1);
        assert_eq!(
            frame.snaps[0].error.as_deref(),
            Some("test readback failed")
        );
        assert_eq!(frame.snaps[1].error.as_deref(), Some("no such graph pass"));
        assert_eq!(frame.ops[0].after_draws, 0);
        let stats = frame.display_frame.unwrap();
        assert_eq!(stats.scene_hash, "000000000000000b");
        assert_eq!(
            (stats.render_passes, stats.backend_draws, stats.submits),
            (3, 2, 1)
        );

        WALK.arm(&p).unwrap();
        let before_reset = begin();
        display_stopped();
        before_reset.complete(12, 1, 1, 1);
        assert!(WALK.reply().frame.is_none(), "a retired renderer cannot publish");
    }

    #[test]
    fn graph_snapshots_live_only_when_the_owning_report_is_published() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        display_stopped();
        let dir = std::env::temp_dir().join(format!("h2-graph-snapshot-{}", std::process::id()));
        let arm = FrameParams {
            arm: true,
            snap: vec![0],
            ..Default::default()
        };
        let image = || {
            Ok(Rgba {
                width: 1,
                height: 1,
                pixels: vec![1, 2, 3, 255],
            })
        };
        WALK.arm(&arm).unwrap();
        let mut interrupted = begin();
        interrupted.pass(|| "SceneColour".into(), || None);
        interrupted.snapshot(0, || {
            // An external arming can arrive while the GPU read is in progress.
            WALK.arm(&arm).unwrap();
            image()
        });
        assert!(interrupted.snaps.is_empty());
        interrupted.complete(10, 1, 0, 1);

        for cancellation in ["replace", "reset", "publish"] {
            WALK.arm(&arm).unwrap();
            let mut graph = begin();
            graph.pass(|| "SceneColour".into(), || None);
            graph.snapshot(0, image);
            let recording = graph.recording.take().unwrap();
            let report = graph.finish_report(recording, &dir);
            let path = report.files[0].path().to_owned();
            assert!(path.is_file());
            assert_eq!(report.rec.snaps[0].file.as_deref(), path.to_str());
            match cancellation {
                "replace" => {
                    WALK.arm(&arm).unwrap();
                }
                "reset" => display_stopped(),
                _ => {}
            }
            graph.publish(Some(report));
            if cancellation == "publish" {
                let published = WALK.reply().frame.unwrap();
                assert_eq!(published.snaps[0].file.as_deref(), path.to_str());
                assert!(path.is_file());
                std::fs::remove_file(path).unwrap();
            } else {
                assert!(WALK.reply().frame.is_none());
                assert!(
                    !path.exists(),
                    "unpublished snapshot survived {cancellation}"
                );
            }
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn the_display_recorder_records_the_next_walk_and_waits_again_when_a_walk_is_lost() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        display_stopped();
        let p = &super::super::PROBE;
        let arm = FrameParams {
            arm: true,
            draws: true,
            snap: vec![0],
            constants: vec![1],
            ..Default::default()
        };
        assert!(
            GraphRecording::begin_display(DisplayEpoch::current(), stats).is_none(),
            "nothing armed"
        );
        p.arm(&arm).unwrap();
        let mut graph = GraphRecording::begin_display(DisplayEpoch::current(), stats).unwrap();
        assert!(
            GraphRecording::begin_display(DisplayEpoch::current(), stats).is_none(),
            "one walk records at a time"
        );
        graph.pass(|| "SceneColour".into(), || Some("SceneDepth".into()));
        graph.slot(0, "opaque");
        graph.stage("world");
        graph.draw(|| DrawInfo {
            color: "SceneColour".into(),
            depth: Some("SceneDepth".into()),
            target: "640x480 Rgba8Unorm".into(),
            entry: "world".into(),
            vertices: 3,
            outcome: "drawn".into(),
            constants: Some(vec![[0.0; 4], [1.0, 2.0, 3.0, 4.0]].into()),
            ..Default::default()
        });
        graph.snapshot(0, || Err("no gpu in this test".into()));
        graph.complete(77, 1, 1, 1);
        let frame = p.reply().frame.unwrap();
        assert_eq!((frame.from_present, frame.present), (8, 9));
        assert_eq!(frame.passes[0].entries["world"], 1);
        assert_eq!(frame.draws[0].constants[&1], [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(frame.snaps[0].error.as_deref(), Some("no gpu in this test"));
        assert_eq!(frame.display_frame.unwrap().scene_hash, "000000000000004d");
        assert!(!p.reply().armed, "one frame, then disarmed");

        // A walk dropped before it completes hands its arming back.
        p.arm(&arm).unwrap();
        drop(GraphRecording::begin_display(DisplayEpoch::current(), stats).unwrap());
        assert!(p.reply().armed);
        // A reset while a walk records abandons it; the arming waits.
        let retired = GraphRecording::begin_display(DisplayEpoch::current(), stats).unwrap();
        display_stopped();
        retired.complete(1, 1, 0, 1);
        assert!(p.reply().armed);
        assert!(p.reply().frame.is_none(), "a retired renderer cannot publish");
        let replacement = DisplayStats {
            map_epoch: 11,
            frame: 4,
            tick: 8,
            present: 8,
            lighting: CaptureLighting::Retail,
            options: Default::default(),
                gpu: None,
            render_passes: 0,
            backend_draws: 0,
            submits: 0,
        };
        let old = DisplayEpoch::current();
        display_stopped();
        DisplayEpoch::current().presented(replacement.clone());
        old.presented(DisplayStats { tick: 7, ..replacement.clone() });
        assert_eq!(display_stats(), Some(replacement));
        // The game's recorder is shared with other tests: leave it idle.
        p.lock().stage = Stage::Idle;
        p.armed.store(false, Ordering::Relaxed);
    }
}
