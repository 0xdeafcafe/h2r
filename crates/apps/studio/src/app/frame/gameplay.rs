//! Gameplay counts belong to the camera and filters that produced a frame.
//! The API can read them without making another renderer or redoing the projection.

use scenario_edit::{gameplay_view::GameplayStats, geometry::Camera, layers::Layers};
use serde_json::{Value, json};

use crate::App;

#[derive(Default)]
pub(super) struct LastFrame {
    layers: Layers,
    drawn: Option<Drawn>,
}

#[derive(Clone, Copy, PartialEq)]
struct Inputs {
    world: u64,
    markers: u64,
    tags: u64,
    selected_volume: Option<usize>,
    editor_camera: Camera,
    live: u64,
}

impl Inputs {
    fn of(app: &App) -> Self {
        Self {
            world: app.session.world_rev(),
            markers: app.session.markers_rev(),
            tags: app.tags.rev(),
            selected_volume: app.session.selected_volume(),
            editor_camera: *app.session.camera(),
            live: app.pairing.display.revision(),
        }
    }
}

struct Drawn {
    inputs: Inputs,
    camera: Camera,
    size: [u32; 2],
    tiers: [usize; 3],
    clusters: usize,
    batches: GameplayStats,
}

impl App {
    pub(crate) fn record_gameplay_frame(
        &self,
        camera: &Camera,
        size: [u32; 2],
        tiers: [usize; 3],
        clusters: usize,
        batches: GameplayStats,
    ) {
        let mut last = self.frame.gameplay.borrow_mut();
        if last.layers != self.layers {
            last.layers.clone_from(&self.layers);
        }
        last.drawn = Some(Drawn {
            inputs: Inputs::of(self),
            camera: *camera,
            size,
            tiers,
            clusters,
            batches,
        });
    }

    pub(crate) fn gameplay_frame_stats(&self) -> Option<Value> {
        let last = self.frame.gameplay.borrow();
        let drawn = last.drawn.as_ref()?;
        if drawn.inputs != Inputs::of(self) || last.layers != self.layers {
            return None;
        }
        let [near, middle, far] = drawn.tiers;
        let batches = drawn.batches;
        let [w, h] = drawn.size;
        Some(json!({
            "size": drawn.size,
            "view_projection": drawn.camera.view_proj(w as f32 / h.max(1) as f32),
            "tiers": { "near": near, "middle": middle, "far": far },
            "visible": near + middle + far,
            "clusters": drawn.clusters,
            "classes": batches.classes,
            "draws": batches.draws,
            "fill_vertices": batches.fill_vertices,
            "wires": batches.wires,
            "glyph_vertices": batches.glyph_vertices,
            "uploads": batches.uploads,
            "uploaded_bytes": batches.uploaded_bytes,
            "allocations": batches.allocations,
        }))
    }
}
