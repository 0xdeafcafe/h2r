//! Gameplay counts belong to the camera and filters that produced a frame.
//! The API can read them without making another renderer or redoing the projection.

use scenario_edit::{gameplay_view::GameplayStats, geometry::Camera, layers::Layers, render::Viewport};
use serde_json::{Value, json};

use crate::App;
use crate::viewport::placements::Placements;

#[derive(Default)]
pub(super) struct LastFrame {
    layers: Layers,
    drawn: Option<Drawn>,
    hill: Option<HillLook>,
}

/// What the viewport's hill look read gave, for the map it was read for
/// (`viewport::placements`): the shader's tag, or why there is none.
struct HillLook {
    map: Option<String>,
    read: Result<String, String>,
    /// The strip vertices of the last gameplay upload.
    vertices: usize,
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

#[cfg_attr(test, heard_macro::heard)]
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

    /// Note what reading the hill look for `map` gave: the shader's tag,
    /// or why the hills draw in plain colour.
    pub(crate) fn record_hill_look(&self, map: Option<String>, read: Result<String, String>) {
        self.frame.gameplay.borrow_mut().hill = Some(HillLook { map, read, vertices: 0 });
    }

    /// Note what a frame's marks were drawn with, and from which camera.
    pub(crate) fn record_placements(&self, p: &Placements, vp: &Viewport) {
        if let Some((map, read)) = p.hill_read() {
            self.record_hill_look(map, read);
        }
        if let (Some((camera, size)), Some(p)) = (p.view(), &p.projected) {
            self.record_gameplay_frame(camera, size, p.counts, p.clusters.len(), vp.gameplay_stats());
        }
        self.record_hill_vertices(vp.hill_vertices());
    }

    /// Note how many strip vertices the last gameplay upload holds.
    pub(crate) fn record_hill_vertices(&self, vertices: usize) {
        if let Some(h) = &mut self.frame.gameplay.borrow_mut().hill {
            h.vertices = vertices;
        }
    }

    /// `view.stats`' `hill_look`: whether the viewport read the shown
    /// map's hill shader and bitmap, the shader's tag or why not, and
    /// the strip vertices it last uploaded. Null before any read (no
    /// frame drawn, or the Tags tool browsing).
    pub(crate) fn hill_look_stats(&self) -> Value {
        let last = self.frame.gameplay.borrow();
        let Some(h) = &last.hill else {
            return Value::Null;
        };
        json!({
            "map": h.map,
            "loaded": h.read.is_ok(),
            "shader": h.read.as_ref().ok(),
            "error": h.read.as_ref().err(),
            "strip_vertices": h.vertices,
        })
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
