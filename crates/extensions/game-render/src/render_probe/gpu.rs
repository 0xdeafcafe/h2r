//! `profile.gpu`'s source (docs/extensions/agent/agent-api-render.md,
//! "`profile.gpu`"): the native renderer's timestamp queries
//! (`gfx::timing`), armed for the window and read back as the agent's
//! plain frames.

use crate::render_gpu_profile::{GpuDrain, GpuFrame, GpuPass, GpuSource, GpuStage};
use gfx::timing::{self, Source, StageTimes};

/// The process's renderers, through `gfx::timing`'s arming and history.
pub struct RendererGpu;

impl GpuSource for RendererGpu {
    fn adapter(&self) -> Result<agent_proto_render::GpuAdapter, String> {
        let a = timing::adapter().ok_or("no native renderer has started: nothing draws to time")?;
        Ok(agent_proto_render::GpuAdapter {
            name: a.name,
            backend: a.backend,
            pass_timestamps: a.support.in_passes_bounds,
            encoder_timestamps: a.support.in_encoders,
            period_ns: a.period_ns,
        })
    }

    fn arm(&mut self) {
        timing::arm();
    }

    fn drain(&mut self) -> GpuDrain {
        let d = timing::drain();
        GpuDrain { frames: d.frames.iter().map(frame).collect(), dropped: d.dropped, skipped: d.skipped }
    }

    fn disarm(&mut self) {
        timing::disarm();
    }
}

/// A timed frame as the agent reads it: covered is the stages' own time.
pub fn frame(t: &StageTimes) -> GpuFrame {
    GpuFrame {
        frame: t.frame,
        private: t.source == Source::Private,
        span_ns: t.span_ns,
        covered_ns: t.own_nanos(),
        stages: t
            .stages
            .iter()
            .map(|s| GpuStage {
                view: s.key.view,
                slot: s.key.slot,
                stage: s.key.stage,
                mirrored: s.key.mirrored,
                nanos: s.nanos.clone(),
                own_ns: s.own_ns,
                passes: s.passes.iter().map(|p| GpuPass { label: p.label, nanos: p.nanos, own_ns: p.own_ns }).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::timing::{PassTime, StageKey, StageTime};

    #[test]
    fn a_timed_frame_keeps_its_source_span_own_time_and_passes() {
        let key = StageKey { stage: "water", view: 0, slot: "transparents", mirrored: true };
        let t = StageTimes {
            frame: 4,
            late: 2,
            source: Source::Private,
            span_ns: Some(900),
            stages: vec![
                StageTime {
                    key,
                    nanos: Ok(300),
                    start_ns: Some(100),
                    passes: vec![PassTime { label: "water", start_ns: 100, nanos: 300, own_ns: 250 }],
                    own_ns: Some(250),
                },
                StageTime {
                    key: StageKey::frame("copy"),
                    nanos: Err("a copy".into()),
                    start_ns: None,
                    passes: vec![],
                    own_ns: None,
                },
            ],
        };
        let f = frame(&t);
        assert_eq!((f.frame, f.private, f.span_ns, f.covered_ns), (4, true, Some(900), 250));
        assert_eq!(f.stages[0].passes, [GpuPass { label: "water", nanos: 300, own_ns: 250 }]);
        assert_eq!(f.stages[0].own_ns, Some(250));
        assert!(f.stages[0].mirrored);
        assert_eq!(f.stages[1].slot, "frame");
        assert_eq!(f.stages[1].nanos, Err("a copy".into()));
    }
}
