//! The frame recorder's producer (docs/extensions/agent/agent-api-render.md,
//! "`render.frame`"): the observer each sealed frame carries to the render
//! thread. The frame graph's walk tells it each pass, slot, stage, draw,
//! clear and copy; while `render.frame` is armed it records them through
//! the agent's [`GraphRecording`], and it always publishes the walk's
//! counters as `render.stats`' `display_frame`.

use agent_proto_render::compare::Rgba;
use crate::render_agent::private_graph::{DisplayEpoch, GraphRecording};
use crate::render_agent::DrawInfo;
use agent_proto_render::{CaptureLighting, CaptureOptions};
use agent_proto_render::frame_graph::{
    DisplayStats, FrameGraphStats, GpuTimes, GpuTimingStatus, StageGpuTime, VibeyPass, VibeyPassName, VibeyReport,
};
use gfx::timing::Timing;
use frame_scene::SceneId;
use frame_types::TargetRef;
use native_render::{Lighting, RenderOptions};
use native_render::frame_graph::{DrawNote, FrameReport, Observe, Snapshot, WalkObserver};

fn mode(lighting: Lighting) -> CaptureLighting {
    match lighting {
        Lighting::Retail => CaptureLighting::Retail,
        Lighting::Vibey => CaptureLighting::Vibey,
        Lighting::Dynamic => CaptureLighting::Dynamic,
        Lighting::RelightOn => CaptureLighting::RelightOn,
        Lighting::RelightOff => CaptureLighting::RelightOff,
    }
}

/// The rows `options` holds, by name.
pub fn names(options: &RenderOptions) -> CaptureOptions {
    let name = |field: &str| options.name_of(field).map(str::to_owned);
    CaptureOptions {
        lighting: name("lighting"),
        shadows: name("shadows"),
        reflections: name("reflections"),
        anti_aliasing: name("anti_aliasing"),
        texture_filtering: name("texture_filtering"),
        ambient_occlusion: name("ambient_occlusion"),
        glamour: name("glamour"),
        clouds: name("clouds"),
        sun_glare: name("sun_glare"),
        lightmap_filtering: name("lightmap_filtering"),
        lightmaps: name("lightmaps"),
        sharpen: name("sharpen"),
    }
}

/// The Vibey section of a report: what the render thread chose and the draws
/// of the lights beyond the guest's, the object-shadow stage's sun tiles
/// (`vibey.sun_tiles` its caster draws, `vibey.sun` its receiver draws),
/// and under Shadows Ultra the cones it shadowed. The guest's own tiles
/// and the marks have no stage of their own and report no draws.
fn vibey_report(report: &FrameReport) -> Option<VibeyReport> {
    let vibey = report.vibey?;
    let pass = |name, draws| VibeyPass { name, draws, gpu_ns: None };
    Some(VibeyReport {
        passes: [
            pass(VibeyPassName::Tiles, 0),
            pass(VibeyPassName::SunTiles, vibey.sun_tile_draws),
            pass(VibeyPassName::Sun, vibey.sun_receiver_draws),
            pass(VibeyPassName::Marks, 0),
            pass(VibeyPassName::Lights, vibey.light_draws),
        ],
        lights_lit: vibey.lights_lit,
        lights_shadowed: 0,
        lights_over_cap: vibey.lights_over_cap,
        lights_beyond_guest: vibey.lights_beyond_guest,
        sun_tiles: vibey.sun_tiles,
        sun_tiles_offscreen: vibey.sun_tiles_offscreen,
        sun_tiles_redrawn: vibey.sun_tiles_redrawn,
        atlas_halved: vibey.atlas_halved,
        tiles_refused: 0,
        cones_shadowed: vibey.cones_shadowed,
        cones_flagged_off: vibey.cones_flagged_off,
        flashlight_shadowed: vibey.flashlight_shadowed,
        shadows_over_cap: vibey.shadows_over_cap,
        cones_refused: vibey.cones_refused,
        cones_drawn: vibey.cones_drawn,
        cones_kept: vibey.cones_kept,
    })
}

fn stats(id: SceneId, present: u64, options: RenderOptions) -> FrameGraphStats {
    FrameGraphStats {
        map_epoch: id.map_epoch,
        frame: id.frame,
        tick: id.tick,
        present,
        lighting: mode(options.lighting),
        options: names(&options),
        // Filled when the walk completes.
        scene_hash: String::new(),
        passes: 0,
        draws: 0,
        clears: 0,
        copies: 0,
        render_passes: 0,
        backend_draws: 0,
        submits: 0,
        vibey: None,
        gpu: None,
    }
}

/// `render.frame` and `render.stats`' `gpu` for what the timestamp ring
/// has (docs/extensions/agent/agent-api-render.md, "GPU time per stage").
fn gpu_times(timing: &Timing, skipped: u64) -> GpuTimes {
    let empty = |status, reason: &str| GpuTimes {
        status,
        reason: Some(reason.to_owned()),
        measured_frame: None,
        frames_late: None,
        total_us: 0,
        skipped_frames: skipped,
        stages: Vec::new(),
    };
    match timing {
        Timing::NoTimestamps(why) => empty(GpuTimingStatus::NoTimestamps, why),
        Timing::Unarmed => empty(GpuTimingStatus::Unarmed, "GPU timing is off; profile.gpu arms it for its window"),
        Timing::Pending => empty(GpuTimingStatus::Pending, "no timed frame has been read back yet"),
        Timing::Measured(t) => GpuTimes {
            status: GpuTimingStatus::Timed,
            reason: None,
            measured_frame: Some(t.frame),
            frames_late: Some(t.late),
            total_us: t.total_nanos() / 1000,
            skipped_frames: skipped,
            stages: t
                .stages
                .iter()
                .map(|s| StageGpuTime {
                    view: s.key.view,
                    slot: s.key.slot.to_owned(),
                    stage: s.key.stage.to_owned(),
                    us: s.nanos.as_ref().ok().map(|n| n / 1000),
                    own_us: s.own_ns.map(|n| n / 1000),
                    reason: s.nanos.as_ref().err().cloned(),
                })
                .collect(),
        },
    }
}

/// The observer for the frame sealed at present `present`: made on the
/// render thread when the frame is first drawn.
pub fn observe(present: u64) -> Observe {
    let epoch = DisplayEpoch::current();
    Box::new(move |id, options| Box::new(Display::begin(epoch, present, id, options)))
}

/// One walk of a displayed frame.
struct Display {
    epoch: DisplayEpoch,
    present: u64,
    id: SceneId,
    options: RenderOptions,
    /// Present while `render.frame` is armed for this frame.
    graph: Option<GraphRecording>,
    colour: TargetRef,
    depth: TargetRef,
    gpu: Option<GpuTimes>,
}

impl Display {
    fn begin(epoch: DisplayEpoch, present: u64, id: SceneId, options: RenderOptions) -> Self {
        let graph = GraphRecording::begin_display(epoch, || stats(id, present, options));
        Self { epoch, present, id, options, graph, colour: TargetRef::None, depth: TargetRef::None, gpu: None }
    }
}

/// `DrawInfo` for `note` on the pass's attachments.
fn info(note: &DrawNote, colour: TargetRef, depth: TargetRef) -> DrawInfo {
    let s = &note.summary;
    DrawInfo {
        color: format!("{colour:?}"),
        depth: (depth != TargetRef::None).then(|| format!("{depth:?}")),
        target: note.target.clone(),
        entry: note.stage.to_owned(),
        primitive: s.topology.clone(),
        vertices: s.vertices,
        indices: if s.indexed { s.vertices } else { 0 },
        outcome: "drawn".into(),
        textures: Vec::new(),
        program: true,
        blend: s.blend,
        depth_write: s.depth_write,
        vs: s.shader.clone(),
        depth_func: s.depth_func.clone(),
        constants: note.constants.clone(),
        samples: note.samples.iter().map(|r| format!("{r:?}")).collect(),
    }
}

impl WalkObserver for Display {
    fn recording(&self) -> bool {
        self.graph.is_some()
    }

    fn pass(&mut self, colour: TargetRef, depth: TargetRef) {
        self.colour = colour;
        self.depth = depth;
        if let Some(g) = &mut self.graph {
            g.pass(|| format!("{colour:?}"), || (depth != TargetRef::None).then(|| format!("{depth:?}")));
        }
    }

    fn slot(&mut self, view: u8, slot: &'static str) {
        if let Some(g) = &mut self.graph {
            g.slot(view, slot);
        }
    }

    fn stage(&mut self, name: &'static str) {
        if let Some(g) = &mut self.graph {
            g.stage(name);
        }
    }

    fn draw(&mut self, note: &DrawNote) {
        let (colour, depth) = (self.colour, self.depth);
        if let Some(g) = &mut self.graph {
            g.draw(|| info(note, colour, depth));
        }
    }

    fn clear(&mut self) {
        if let Some(g) = &mut self.graph {
            g.clear();
        }
    }

    fn copy(&mut self, from: TargetRef, to: TargetRef) {
        if let Some(g) = &mut self.graph {
            g.copy(|| (format!("{from:?}"), format!("{to:?}")));
        }
    }

    fn snapshot(&mut self, index: usize, read: &mut dyn FnMut() -> Result<Snapshot, String>) {
        if let Some(g) = &mut self.graph {
            g.snapshot(index, || {
                let Snapshot { size: (width, height), rgba } = read()?;
                Ok(Rgba { width, height, pixels: rgba })
            });
        }
    }

    fn gpu_times(&mut self, timing: &Timing, skipped: u64) {
        self.gpu = Some(gpu_times(timing, skipped));
    }

    fn complete(self: Box<Self>, report: &FrameReport, scene_hash: u64) {
        let Self { epoch, present, id, options, graph, gpu, .. } = *self;
        if let Some(mut graph) = graph {
            graph.set_gpu(gpu.clone());
            graph.complete(scene_hash, report.render_passes, report.draws, report.submits, vibey_report(report));
        }
        epoch.presented(DisplayStats {
            map_epoch: id.map_epoch,
            frame: id.frame,
            tick: id.tick,
            present,
            lighting: mode(options.lighting),
            options: names(&options),
            vibey: vibey_report(report),
            render_passes: report.render_passes,
            backend_draws: report.draws,
            submits: report.submits,
            gpu,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_publishes_the_displayed_counters_and_an_armed_walk_records() {
        let id = SceneId { map_epoch: 2, frame: 30, tick: 7 };
        let options = RenderOptions::default();
        let report = FrameReport { id, options, stages: 1, draws: 5, render_passes: 3, submits: 2, vibey: None };
        // Unarmed: counters only.
        let walk = observe(41)(id, options);
        assert!(!walk.recording());
        walk.complete(&report, 9);
        let shown = crate::render_agent::private_graph::display_stats().unwrap();
        assert_eq!((shown.present, shown.tick, shown.backend_draws, shown.submits), (41, 7, 5, 2));
        assert_eq!(shown.lighting, CaptureLighting::Retail);
        // The report names every row the frame was drawn with.
        assert_eq!(shown.options.named().len(), CaptureOptions::VALUES.len());
        assert_eq!(shown.options.shadows.as_deref(), Some("retail"));
        assert_eq!(shown.vibey, None, "retail reports no Vibey section");
    }

    #[test]
    fn an_vibey_walk_reports_its_choice_and_the_draws_of_its_lights() {
        use native_render::frame_graph::VibeyCounts;
        let vibey = VibeyCounts {
            lights_lit: 16,
            lights_over_cap: 4,
            lights_beyond_guest: 3,
            first_person_lights: 8,
            light_draws: 5,
            cones_shadowed: 3,
            cones_flagged_off: 3,
            flashlight_shadowed: 1,
            shadows_over_cap: 2,
            cones_refused: 0,
            cones_drawn: 3,
            cones_kept: 1,
            sun_tiles: 4,
            sun_tiles_offscreen: 1,
            sun_tiles_redrawn: 2,
            atlas_halved: 0,
            sun_refused: 0,
            sun_tile_draws: 2,
            sun_receiver_draws: 6,
        };
        let report = FrameReport {
            id: SceneId::default(),
            options: RenderOptions { lighting: Lighting::Vibey, ..Default::default() },
            stages: 1,
            draws: 5,
            render_passes: 1,
            submits: 1,
            vibey: Some(vibey),
        };
        let got = vibey_report(&report).unwrap();
        assert_eq!((got.lights_lit, got.lights_over_cap, got.lights_beyond_guest), (16, 4, 3));
        assert_eq!((got.cones_shadowed, got.cones_drawn, got.cones_kept), (3, 3, 1));
        assert_eq!((got.cones_flagged_off, got.flashlight_shadowed, got.shadows_over_cap), (3, 1, 2));
        assert_eq!((got.sun_tiles, got.sun_tiles_offscreen, got.sun_tiles_redrawn), (4, 1, 2));
        let draws = |name| got.passes.iter().find(|p| p.name == name).unwrap().draws;
        assert_eq!(draws(VibeyPassName::Lights), 5);
        assert_eq!((draws(VibeyPassName::SunTiles), draws(VibeyPassName::Sun)), (2, 6));
        assert_eq!(got.passes.iter().map(|p| p.draws).sum::<u32>(), 13, "the guest's tiles and the marks draw nothing here");
        assert_eq!(vibey_report(&FrameReport { vibey: None, ..report }), None);
    }

    /// The names the proto checks capture options against are the
    /// renderer's own.
    #[test]
    fn the_proto_names_are_the_renderers() {
        for (field, values) in CaptureOptions::VALUES {
            let mut o = RenderOptions::default();
            for v in values {
                o.apply(field, v).unwrap_or_else(|e| panic!("{e}"));
                assert_eq!(o.name_of(field), Some(*v), "{field}");
            }
        }
        assert_eq!(CaptureOptions::VALUES.map(|(f, _)| f), native_render::options::FIELDS);
        assert_eq!(names(&RenderOptions::ENHANCED).shadows.as_deref(), Some("high"));
    }

    #[test]
    fn stage_times_become_microseconds_and_a_failed_stage_keeps_its_reason() {
        use gfx::timing::{StageKey, StageTime, StageTimes};
        let key = |stage| StageKey { stage, view: 1, slot: "opaque", mirrored: false };
        let t = Timing::Measured(StageTimes {
            frame: 7,
            late: 3,
            source: gfx::timing::Source::Display,
            span_ns: Some(2_600_000),
            stages: vec![
                StageTime { key: key("world"), nanos: Ok(2_500_000), start_ns: Some(0), passes: Vec::new(), own_ns: Some(2_500_000) },
                StageTime {
                    key: key("fog"),
                    nanos: Err("no encoder timestamps".into()),
                    start_ns: None,
                    passes: Vec::new(),
                    own_ns: None,
                },
            ],
        });
        let g = gpu_times(&t, 2);
        assert_eq!((g.status, g.measured_frame, g.frames_late, g.total_us, g.skipped_frames), (GpuTimingStatus::Timed, Some(7), Some(3), 2500, 2));
        assert_eq!((g.stages[0].us, g.stages[0].reason.as_deref()), (Some(2500), None));
        assert_eq!((g.stages[1].us, g.stages[1].reason.as_deref()), (None, Some("no encoder timestamps")));
        assert_eq!((g.stages[0].view, g.stages[0].slot.as_str(), g.stages[0].stage.as_str()), (1, "opaque", "world"));
    }

    #[test]
    fn no_timestamps_and_pending_are_named_never_a_zero() {
        let none = gpu_times(&Timing::NoTimestamps("the adapter lacks TIMESTAMP_QUERY".into()), 0);
        assert_eq!(none.status, GpuTimingStatus::NoTimestamps);
        assert_eq!(none.reason.as_deref(), Some("the adapter lacks TIMESTAMP_QUERY"));
        assert!(none.stages.is_empty() && none.measured_frame.is_none());
        let pending = gpu_times(&Timing::Pending, 0);
        assert_eq!(pending.status, GpuTimingStatus::Pending);
        assert!(pending.reason.is_some());
        let off = gpu_times(&Timing::Unarmed, 0);
        assert_eq!(off.status, GpuTimingStatus::Unarmed);
        assert!(off.reason.as_deref().is_some_and(|r| r.contains("profile.gpu")));
    }

    #[test]
    fn a_draw_note_becomes_a_draw_on_the_pass_attachments() {
        let note = DrawNote {
            stage: "world",
            target: "640x480 Rgba8Unorm".into(),
            summary: gfx::DrawSummary {
                shader: "ShaderId(3)".into(),
                topology: "TriangleList".into(),
                vertices: 36,
                indexed: true,
                instances: 1,
                blend: true,
                depth_write: false,
                depth_func: Some("LessEqual".into()),
            },
            constants: None,
            samples: [TargetRef::Game(1), TargetRef::Game(0x16)].into(),
        };
        let d = info(&note, TargetRef::SceneColour, TargetRef::SceneDepth);
        assert_eq!(d.samples, ["Game(1)", "Game(22)"], "engine texture 3 is Game(1), the refraction target Game(0x16)");
        assert_eq!((d.color.as_str(), d.depth.as_deref()), ("SceneColour", Some("SceneDepth")));
        assert_eq!((d.entry.as_str(), d.primitive.as_str(), d.vs.as_str()), ("world", "TriangleList", "ShaderId(3)"));
        assert_eq!((d.vertices, d.indices, d.blend, d.depth_write), (36, 36, true, false));
        assert_eq!(d.depth_func.as_deref(), Some("LessEqual"));
        let colour_only = info(&note, TargetRef::SceneColour, TargetRef::None);
        assert_eq!(colour_only.depth, None);
    }
}
