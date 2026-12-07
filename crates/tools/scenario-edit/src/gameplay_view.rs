//! The gameplay annotations of the level view
//! (docs/apps/studio/view-gameplay-objects.md, slice GO1): one index of
//! what the open map places for play (the game type markers, the trigger
//! volumes and the placed models' bounds), each logical object drawn once,
//! packed in its rest, hover or selected state into three batch classes
//! (fills, screen-width wires and glyphs) that `render::Viewport` draws
//! with one draw call each, and one more each with x-ray.
//!
//! A placement no marker draws (a flag of an unread type, say) is not in
//! the index: it keeps its generic glyph (`render::glyph_vertices_styled`).
use std::collections::BTreeSet;

use crate::BlockKind;
use crate::geometry::{Bounds, Marker, Vec3, add, scale, sub};
use crate::layers::{LayerId, Layers};
use crate::marker_view::game_markers::{Form, Palette, look};
use crate::marker_view::{self, Placed, Vertex};
use crate::volumes::VolumeKind;

/// What the pointer or the selection names: a placement row or a
/// trigger volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Placement(BlockKind, usize),
    Volume(usize),
}

/// How an annotation draws (docs/apps/studio/view-gameplay-objects.md,
/// "The four states").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Rest,
    Hover,
    Selected,
}

/// The colour family of an annotation (docs/apps/studio/view-gameplay-objects.md,
/// "Colour"): the shared set's, `game_markers::look::Family`. A hovered
/// model's bounds take its colour.
pub use crate::marker_view::game_markers::look::Family;

/// The family of a placement block.
pub fn family_of_block(block: BlockKind) -> Family {
    use BlockKind::*;
    match block {
        StartingLocations => Family::Start,
        NetgameFlags => Family::Objective,
        Weapons | Equipment | NetgameEquipment | StartingEquipment => Family::Item,
        Vehicles => Family::Vehicle,
        Machines => Family::Device,
        SoundScenery => Family::Sound,
        Scenery | Crates => Family::Scenery,
    }
}

/// The family of the layer that shows a marker.
pub fn family_of_layer(layer: LayerId) -> Family {
    match layer {
        LayerId::SpawnPoints => Family::Start,
        LayerId::Flags => Family::Objective,
        LayerId::NetgameItems => Family::Item,
        LayerId::Volume(VolumeKind::Kill) => Family::Danger,
        LayerId::Volume(_) => Family::Trigger,
        LayerId::Placement(block) => family_of_block(block),
        _ => Family::Scenery,
    }
}

/// What an annotation draws.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A game type marker or a trigger volume ([`marker_view::placed_with`]).
    Marker(Box<Placed>),
    /// A placed model's box: its model-space bounds under the placement.
    Bounds { marker: Marker, local: Bounds },
}

/// One logical gameplay object, drawn once.
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    /// What hover and selection name it by: its first member, or its volume.
    pub target: Target,
    /// The placement rows it stands for: one, or a hill's corners.
    pub members: Vec<(BlockKind, usize)>,
    pub volume: Option<usize>,
    pub family: Family,
    pub shape: Shape,
}

impl Annotation {
    /// Whether `target` names this annotation (a hill by any corner).
    pub fn covers(&self, target: Target) -> bool {
        match target {
            Target::Placement(block, index) => self.members.contains(&(block, index)),
            Target::Volume(v) => self.volume == Some(v),
        }
    }

    /// The layer whose visibility decides it.
    pub fn layer(&self) -> LayerId {
        match &self.shape {
            Shape::Marker(p) => p.layer,
            Shape::Bounds { marker, .. } => LayerId::Placement(marker.block),
        }
    }
}

/// The index of the shown gameplay objects: each visible marker of
/// `placed`, a trigger volume with several roles once in its most specific
/// visible role ([`crate::volumes::Volumes::kinds`] order), and the box of
/// each modelled placement in `bounds` (model-space) while the Placement
/// markers layer and its placement layer are visible.
pub fn index(placed: Vec<Placed>, bounds: &[(Marker, Bounds)], layers: &Layers) -> Vec<Annotation> {
    let mut out = Vec::new();
    let mut volumes = BTreeSet::<usize>::new();
    for p in placed {
        if !layers.visible(p.layer) {
            continue;
        }
        let target = match (p.volume, p.members.first()) {
            (Some(v), _) => {
                // `placed_with` gives a volume's roles most specific first:
                // the first visible one draws it.
                if !volumes.insert(v) {
                    continue;
                }
                Target::Volume(v)
            }
            (None, Some(&(block, index))) => Target::Placement(block, index),
            (None, None) => continue,
        };
        out.push(Annotation {
            target,
            members: p.members.clone(),
            volume: p.volume,
            family: family_of_layer(p.layer),
            shape: Shape::Marker(Box::new(p)),
        });
    }
    if layers.visible(LayerId::Markers) {
        for (m, local) in bounds {
            let finite = local.min.iter().chain(&local.max).all(|v| v.is_finite());
            if local.is_empty() || !finite || !layers.placement(m.block) {
                continue;
            }
            out.push(Annotation {
                target: Target::Placement(m.block, m.index),
                members: vec![(m.block, m.index)],
                volume: None,
                family: family_of_block(m.block),
                shape: Shape::Bounds {
                    marker: *m,
                    local: *local,
                },
            });
        }
    }
    out
}

/// One wire segment, drawn as a quad `width` pixels wide whatever its
/// distance: `a` and `b` with the width in `a`'s w, and its display
/// (sRGB) colour with straight alpha.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Wire {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub color: [f32; 4],
}

impl Wire {
    pub fn new(a: Vec3, b: Vec3, color: [f32; 3], alpha: f32, width: f32) -> Self {
        Self {
            a: [a[0], a[1], a[2], width],
            b: [b[0], b[1], b[2], 0.0],
            color: [color[0], color[1], color[2], alpha],
        }
    }

    pub fn width(&self) -> f32 {
        self.a[3]
    }
}

/// The three batch classes: translucent fills, wires and glyphs, each
/// glyph soft at rest ([`GLYPH_REST`]) (fills draw first, so a fill never
/// covers an outline).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batches {
    /// Triangle list.
    pub fills: Vec<Vertex>,
    pub wires: Vec<Wire>,
    /// Triangle list.
    pub glyphs: Vec<Vertex>,
}

impl Batches {
    /// How many classes have something to draw (0 to 3).
    pub fn classes(&self) -> u32 {
        [!self.fills.is_empty(), !self.wires.is_empty(), !self.glyphs.is_empty()]
            .into_iter()
            .map(u32::from)
            .sum()
    }

    /// The draw calls they take: one per nonempty class, two with x-ray.
    pub fn draws(&self, xray: bool) -> u32 {
        self.classes() * if xray { 2 } else { 1 }
    }

    pub fn extend(&mut self, other: Batches) {
        self.fills.extend(other.fills);
        self.wires.extend(other.wires);
        self.glyphs.extend(other.glyphs);
    }
}

/// The counters of the gameplay batches on the GPU
/// (`render::Viewport::gameplay_stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameplayStats {
    /// What the last upload holds: fill and glyph vertices, wire segments.
    pub fill_vertices: u32,
    pub wires: u32,
    pub glyph_vertices: u32,
    /// Nonempty classes of the last upload (0 to 3).
    pub classes: u32,
    /// Draw calls the last render issued for them.
    pub draws: u32,
    /// Buffer writes and their bytes since the viewport was made.
    pub uploads: u64,
    pub uploaded_bytes: u64,
    /// GPU buffers made: a class's buffer is made again only to grow.
    pub allocations: u64,
}

/// Outline width in pixels at rest, and hovered or selected. The wire
/// shader feathers each side over a pixel (`render::gameplay_batches`), so
/// a resting outline under a pixel wide reads as a soft hairline.
pub const REST_WIDTH: f32 = 0.8;
pub const HOVER_WIDTH: f32 = 2.0;
/// The most alpha a resting outline and a resting fill take.
pub const REST_LINE: f32 = 0.55;
pub const REST_FILL: f32 = 0.04;
/// A glyph's alpha at rest, hovered and selected: soft over the level at
/// rest, near solid when it is the one being looked at.
pub const GLYPH_REST: f32 = 0.6;
pub const GLYPH_HOVER: f32 = 0.85;
pub const GLYPH_SELECTED: f32 = 0.95;
/// How dark a glyph face square to the floor's normal is: a face is lit
/// by how far it turns up, from this at a side to 1 lying flat, so a cone
/// or a diamond reads as a shape rather than a flat slab.
pub const GLYPH_SHADE: f32 = 0.7;
/// How far a hovered marker's colour goes toward white.
pub const HOVER_LIFT: f32 = 0.35;
/// A triangle at or above this alpha is a glyph, else a fill.
pub const GLYPH_ALPHA: f32 = 0.99;
/// How far a hovered or selected wire's dark fringe reaches past each of
/// its sides, in pixels (`game_markers::look::FRINGE_WIDTH`).
pub const FRINGE_WIDTH: f32 = look::FRINGE_WIDTH;
/// A resting model box: corner ticks this fraction of each edge, in a
/// muted grey (decision 1: always drawn, muted and small).
pub const BOUNDS_TICK: f32 = 0.2;
pub const BOUNDS_REST: [f32; 3] = [0.62, 0.64, 0.66];
pub const BOUNDS_REST_ALPHA: f32 = 0.45;

/// The annotations packed into the three classes, each in the state
/// `state` gives it; marker plates turn to `eye` as
/// [`Placed::mesh_toward`] turns them.
pub fn pack(
    annotations: &[Annotation],
    palette: &Palette,
    eye: Option<Vec3>,
    state: impl Fn(&Annotation) -> State,
) -> Batches {
    let mut out = Batches::default();
    for a in annotations {
        let s = state(a);
        match &a.shape {
            Shape::Marker(p) => push_marker(&mut out, p, palette, eye, s),
            Shape::Bounds { marker, local } => push_bounds(&mut out, marker, local, a.family, s),
        }
    }
    out
}

/// [`pack`] with the state from the selection, the selected volume and
/// the hovered target.
pub fn pack_selection(
    annotations: &[Annotation],
    palette: &Palette,
    eye: Option<Vec3>,
    selected: &[(BlockKind, usize)],
    selected_volume: Option<usize>,
    hover: Option<Target>,
) -> Batches {
    pack(annotations, palette, eye, |a| {
        if a.members.iter().any(|m| selected.contains(m))
            || selected_volume.is_some_and(|v| a.volume == Some(v))
        {
            State::Selected
        } else if hover.is_some_and(|h| a.covers(h)) {
            State::Hover
        } else {
            State::Rest
        }
    })
}

fn lift(c: [f32; 3], by: f32) -> [f32; 3] {
    c.map(|x| x + (1.0 - x) * by)
}

fn push_marker(out: &mut Batches, p: &Placed, palette: &Palette, eye: Option<Vec3>, s: State) {
    let selected = s == State::Selected;
    let mesh = p.mesh_toward(palette, selected, Form::Edit, eye);
    let (mut faces, mut lines) = marker_view::vertices(&mesh);
    marker_view::soften(p, selected, &mut faces, &mut lines);
    for tri in faces.chunks_exact(3) {
        let opaque = tri.iter().all(|v| v.alpha >= GLYPH_ALPHA);
        for v in tri {
            let mut v = *v;
            if s == State::Hover {
                v.color = lift(v.color, HOVER_LIFT);
            }
            if opaque {
                v.alpha = match s {
                    State::Rest => GLYPH_REST,
                    State::Hover => GLYPH_HOVER,
                    State::Selected => GLYPH_SELECTED,
                };
                let up = v.normal[2].abs().min(1.0);
                v.color = v.color.map(|c| c * (GLYPH_SHADE + (1.0 - GLYPH_SHADE) * up));
                out.glyphs.push(v);
            } else {
                if s == State::Rest {
                    v.alpha = v.alpha.min(REST_FILL);
                }
                out.fills.push(v);
            }
        }
    }
    let wires = lines.chunks_exact(2).map(|l| {
        let (color, alpha, width) = match s {
            State::Rest => (l[0].color, l[0].alpha.min(REST_LINE), REST_WIDTH),
            State::Hover => (lift(l[0].color, HOVER_LIFT), 1.0, HOVER_WIDTH),
            State::Selected => (l[0].color, 1.0, HOVER_WIDTH),
        };
        Wire::new(l[0].position, l[1].position, color, alpha, width)
    });
    push_wires(out, wires.collect(), s);
}

/// The fringe under an expanded wire (`game_markers::look::FRINGE`): the
/// same segment [`FRINGE_WIDTH`] pixels wider each side, dark, so a white
/// or bright outline stands off a bright surface.
pub fn fringe(w: &Wire) -> Wire {
    let a = [w.a[0], w.a[1], w.a[2]];
    let b = [w.b[0], w.b[1], w.b[2]];
    Wire::new(a, b, look::FRINGE, look::FRINGE_ALPHA, w.width() + 2.0 * FRINGE_WIDTH)
}

/// Whether `w` is a fringe ([`fringe`]).
pub fn is_fringe(w: &Wire) -> bool {
    w.color == [look::FRINGE[0], look::FRINGE[1], look::FRINGE[2], look::FRINGE_ALPHA]
}

/// One annotation's wires: hovered or selected, all its fringes first,
/// then the wires over them, so no fringe darkens its own outline.
fn push_wires(out: &mut Batches, wires: Vec<Wire>, s: State) {
    if s != State::Rest {
        out.wires.extend(wires.iter().map(fringe));
    }
    out.wires.extend(wires);
}

/// The eight corners of `local` under the placement: corner `i` takes
/// the max along axis `k` where bit `k` of `i` is set.
pub fn box_corners(marker: &Marker, local: &Bounds) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let p: Vec3 = std::array::from_fn(|k| if i & (1 << k) != 0 { local.max[k] } else { local.min[k] });
        crate::scene::model_to_world(marker, p)
    })
}

/// The twelve edges of a box of [`box_corners`].
pub fn box_edges() -> impl Iterator<Item = (usize, usize)> {
    (0..8usize).flat_map(|i| {
        (0..3usize)
            .filter(move |&k| i & (1 << k) == 0)
            .map(move |k| (i, i | (1 << k)))
    })
}

/// A model's box: at rest, short muted corner ticks; hovered, the whole
/// box in its family colour; selected, the whole box in white.
fn push_bounds(out: &mut Batches, marker: &Marker, local: &Bounds, family: Family, s: State) {
    let c = box_corners(marker, local);
    let mut wires = Vec::new();
    for (i, j) in box_edges() {
        let (a, b) = (c[i], c[j]);
        match s {
            State::Rest => {
                let tick = scale(sub(b, a), BOUNDS_TICK);
                for (from, dir) in [(a, tick), (b, scale(tick, -1.0))] {
                    wires.push(Wire::new(from, add(from, dir), BOUNDS_REST, BOUNDS_REST_ALPHA, REST_WIDTH));
                }
            }
            State::Hover => wires.push(Wire::new(a, b, family.colour(), 1.0, HOVER_WIDTH)),
            State::Selected => wires.push(Wire::new(a, b, marker_view::SELECTED, 1.0, HOVER_WIDTH)),
        }
    }
    push_wires(out, wires, s);
}

impl crate::Session {
    /// The model-space box of the model `marker` draws: the scene's mesh,
    /// else the native renderer's model. `None` with no model.
    pub fn placement_bounds(&self, marker: &Marker) -> Option<Bounds> {
        if let Some(scene) = self.scene()
            && let Some(mesh) = scene.model_of(marker).and_then(|i| scene.models.get(i))
            && !mesh.bounds.is_empty()
        {
            return Some(mesh.bounds);
        }
        #[cfg(feature = "native-preview")]
        if let Some(object) = marker.object
            && let Some(model) = self.native_models().and_then(|n| n.of(object))
            && let Some(b) = model.model.bounds
        {
            return Some(Bounds {
                min: b.min,
                max: b.max,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests;
