//! The gameplay annotations of the level view
//! (docs/apps/studio/view-gameplay-objects.md, slice GO1): one index of
//! what the open map places for play (the game type markers, the trigger
//! volumes and the placed models' bounds), each logical object drawn once,
//! packed in its rest, hover or selected state into three batch classes
//! (fills, screen-width wires and glyphs) that `render::Viewport` draws
//! with one draw call each, and one more each with x-ray.
//!
//! Studio includes a generic glyph for unmodelled placements of unknown kinds.
mod density;
mod fallback;
pub use density::{Cluster, Projected, pack_projected};
use std::collections::{BTreeMap, BTreeSet};

use crate::BlockKind;
use crate::geometry::{Bounds, Marker, Vec3, add, scale, sub};
use crate::layers::{LayerId, Layers};
use crate::marker_view::game_markers::{AreaState, Line, Palette, ZoneState, look};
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
/// "The states"). A hidden layer draws nothing: it never reaches the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Rest,
    /// Named by the outliner's filter ([`Marks::filtered`]).
    Filtered,
    /// An area live in the paired game ([`Marks::active`]).
    Active,
    Hover,
    Selected,
}

/// The annotations drawn filtered in or active rather than at rest: the
/// ones the outliner's filter names, and the areas live in a paired game
/// (the current hill). Hover and selection win over both, and active over
/// filtered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub filtered: BTreeSet<Target>,
    pub active: BTreeSet<Target>,
}

impl Marks {
    /// The state of `a`, whose selection state is `s`.
    pub fn state(&self, a: &Annotation, s: State) -> State {
        if s != State::Rest {
            return s;
        }
        let named = |set: &BTreeSet<Target>| set.iter().any(|&t| a.covers(t));
        if named(&self.active) {
            State::Active
        } else if named(&self.filtered) {
            State::Filtered
        } else {
            State::Rest
        }
    }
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
        Machines | Controls | DeviceGroups => Family::Device,
        SoundScenery => Family::Sound,
        Scenery | Crates | LightFixtures | Decals => Family::Scenery,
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
    Marker {
        placed: Box<Placed>,
        /// The actual model extent, shown alongside its marker on hover or selection.
        model_bounds: Option<(Marker, Bounds)>,
    },
    /// A placed model's box: its model-space bounds under the placement.
    Bounds { marker: Marker, local: Bounds },
    /// A placement with neither a known marker kind nor a displayed model.
    Fallback { marker: Marker, team: Option<u8> },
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
    /// Authored team for clustering, including ordinary model placements.
    pub team: Option<u8>,
    /// World-space extent for culling and framing members of a cluster.
    pub bounds: Bounds,
    /// Geometry is invariant across views. Colour and opacity come from the frame.
    rest: Batches,
}

impl Annotation {
    fn new(
        target: Target,
        members: Vec<(BlockKind, usize)>,
        volume: Option<usize>,
        family: Family,
        team: Option<u8>,
        shape: Shape,
    ) -> Self {
        let mut rest = Batches::default();
        let palette = Palette::default();
        let mut bounds = Bounds::EMPTY;
        let model = match &shape {
            Shape::Marker { placed, model_bounds } => {
                if !push_zone(&mut rest, placed, &palette, State::Rest) {
                    push_marker(&mut rest, placed, &palette, None, State::Rest);
                }
                if let Some((min, max)) = placed.bounds() {
                    bounds.add(min);
                    bounds.add(max);
                }
                bounds.add(placed.place.at);
                model_bounds.as_ref().map(|(m, b)| (m, b))
            }
            Shape::Bounds { marker, local } => {
                push_bounds(&mut rest, marker, local, family, State::Rest);
                Some((marker, local))
            }
            Shape::Fallback { marker, team } => {
                fallback::push(&mut rest, marker, *team, &palette, State::Rest);
                for point in crate::geometry::marker_triangles(marker).into_iter().flatten() {
                    bounds.add(point);
                }
                for w in &rest.wires {
                    bounds.add([w.a[0], w.a[1], w.a[2]]);
                    bounds.add([w.b[0], w.b[1], w.b[2]]);
                }
                bounds.add(marker.position);
                None
            }
        };
        if let Some((marker, local)) = model {
            for corner in box_corners(marker, local) {
                bounds.add(corner);
            }
        }
        Self { target, members, volume, family, team, shape, bounds, rest }
    }

    fn rest_colour(&self, palette: &Palette) -> [f32; 3] {
        match &self.shape {
            Shape::Marker { placed, .. } => placed.rest_colour(palette),
            Shape::Bounds { .. } => BOUNDS_REST,
            Shape::Fallback { marker, team } if marker.block == BlockKind::NetgameFlags => {
                palette.colour(marker_view::game_markers::Tint::Team, *team)
            }
            Shape::Fallback { .. } => self.family.colour(),
        }
    }

    /// A hill's retail strip in state `s` ([`Placed::hill_strip`]), its
    /// alpha scaled by `opacity`; nothing for anything but a hill.
    pub(crate) fn push_hill(&self, out: &mut Batches, palette: &Palette, s: State, opacity: f32) {
        if let Shape::Marker { placed, .. } = &self.shape
            && let Some(strip) = placed.hill_strip(palette, strip_state(s))
        {
            out.hill.extend(strip.into_iter().map(|mut v| {
                v.colour[3] *= opacity;
                v
            }));
        }
    }

    /// Append the cached compact geometry at this view's opacity: a
    /// zone's faint face rims, then glyphs and wires.
    fn push_rest(&self, out: &mut Batches, palette: &Palette, opacity: f32) {
        let color = self.rest_colour(palette);
        out.fills.extend(self.rest.fills.iter().map(|v| Vertex {
            color, alpha: v.alpha * opacity, ..*v
        }));
        out.glyphs.extend(self.rest.glyphs.iter().map(|v| Vertex {
            color, alpha: v.alpha * opacity, ..*v
        }));
        out.wires.extend(self.rest.wires.iter().map(|w| Wire {
            color: [color[0], color[1], color[2], w.color[3] * opacity], ..*w
        }));
    }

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
            Shape::Marker { placed, .. } => placed.layer,
            Shape::Bounds { marker, .. } => LayerId::Placement(marker.block),
            Shape::Fallback { marker, .. } => {
                LayerId::gameplay(marker.block).unwrap_or(LayerId::Placement(marker.block))
            }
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
    let mut model_bounds = BTreeMap::new();
    if layers.visible(LayerId::Markers) {
        for &(m, local) in bounds {
            let finite = local.min.iter().chain(&local.max).all(|v| v.is_finite());
            if finite && !local.is_empty() && layers.placement(m.block) {
                model_bounds.insert((m.block, m.index), (m, local));
            }
        }
    }
    for p in placed {
        if !layers.visible(p.layer) || (p.volume.is_none() && !layers.visible(LayerId::Markers)) {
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
        out.push(Annotation::new(
            target,
            p.members.clone(),
            p.volume,
            family_of_layer(p.layer),
            p.marker.team,
            Shape::Marker {
                model_bounds: p.members.first().and_then(|row| model_bounds.remove(row)),
                placed: Box::new(p),
            },
        ));
    }
    for (row, (marker, local)) in model_bounds {
        out.push(Annotation::new(
            Target::Placement(row.0, row.1),
            vec![row],
            None,
            family_of_block(marker.block),
            None,
            Shape::Bounds { marker, local },
        ));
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

    /// The same wire, its part behind the scene drawn too, dashed and
    /// dim, whether or not x-ray is on: a zone's edge
    /// ([`look::ZONE_HIDDEN`], [`look::ZONE_DASH`]).
    /// The mark is `b`'s w.
    pub fn seen_through(mut self) -> Self {
        self.b[3] = 1.0;
        self
    }

    /// Whether its hidden part draws dashed ([`Wire::seen_through`]).
    pub fn is_seen_through(&self) -> bool {
        self.b[3] > 0.5
    }
}

/// The three batch classes in draw order: translucent fills, wires and glyphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batches {
    /// Triangle list.
    pub fills: Vec<Vertex>,
    pub wires: Vec<Wire>,
    /// Triangle list.
    pub glyphs: Vec<Vertex>,
    /// The hills' retail strips ([`Placed::hill_strip`]), a triangle list
    /// the viewport draws with the open map's hill look and leaves out
    /// without one. Not one of the three classes.
    pub hill: Vec<crate::marker_view::game_markers::hill_strip::StripVertex>,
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
    /// Without x-ray, the wires take a second draw for the hidden parts of
    /// zone edges ([`Wire::seen_through`]) when there are any.
    pub fn draws(&self, xray: bool) -> u32 {
        let hidden = !xray && self.wires.iter().any(Wire::is_seen_through);
        self.classes() * if xray { 2 } else { 1 } + u32::from(hidden)
    }

    pub fn extend(&mut self, other: Batches) {
        self.fills.extend(other.fills);
        self.wires.extend(other.wires);
        self.glyphs.extend(other.glyphs);
        self.hill.extend(other.hill);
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

/// Screen widths of the antialiased ground outlines and their focused detail.
pub const REST_WIDTH: f32 = 1.0;
pub const HOVER_WIDTH: f32 = 2.0;
/// Maximum resting wire opacity. Resting glyph faces use their solid mesh colour.
pub const REST_LINE: f32 = 0.55;
/// Screen width of a filtered-in or active annotation's wires: firmer
/// than rest, short of the focused detail.
pub const MARKED_WIDTH: f32 = 1.5;
/// Glyph opacity when hovered or selected.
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
/// A resting model box keeps this fraction of its dimensions around its centre.
pub const BOUNDS_REST_SCALE: f32 = 0.35;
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
        push_annotation(&mut out, a, palette, eye, state(a));
    }
    out
}

/// The area state a hill's strip draws in for annotation state `s`
/// (`game_markers::hill_strip::intensity`): hover and selection are the
/// edit form's.
fn strip_state(s: State) -> AreaState {
    match s {
        State::Rest => AreaState::Rest,
        State::Filtered => AreaState::Filtered,
        State::Active => AreaState::Active,
        State::Hover | State::Selected => AreaState::Edit,
    }
}

fn push_annotation(out: &mut Batches, a: &Annotation, palette: &Palette, eye: Option<Vec3>, s: State) {
    // A hill's retail strip in every state, its intensity the state's,
    // under the state's own look.
    a.push_hill(out, palette, s, 1.0);
    match s {
        State::Rest => {
            a.push_rest(out, palette, 1.0);
            return;
        }
        State::Filtered | State::Active => {
            push_marked(out, a, palette, s);
            return;
        }
        State::Hover | State::Selected => {}
    }
    match &a.shape {
        Shape::Marker { placed, model_bounds } => {
            if !push_zone(out, placed, palette, s) {
                push_marker(out, placed, palette, eye, s);
            }
            if let Some((marker, local)) = model_bounds {
                push_bounds(out, marker, local, family_of_block(marker.block), s);
            }
        }
        Shape::Bounds { marker, local } => push_bounds(out, marker, local, a.family, s),
        Shape::Fallback { marker, team } => fallback::push(out, marker, *team, palette, s),
    }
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
    pack(annotations, palette, eye, |a| selection_state(a, selected, selected_volume, hover))
}

fn selection_state(a: &Annotation, selected: &[(BlockKind, usize)], volume: Option<usize>, hover: Option<Target>) -> State {
    if a.members.iter().any(|m| selected.contains(m)) || volume.is_some_and(|v| a.volume == Some(v)) {
        State::Selected
    } else if hover.is_some_and(|h| a.covers(h)) {
        State::Hover
    } else {
        State::Rest
    }
}

/// A filtered-in or active annotation. An area draws its floor in that
/// state (`game_markers::area_look`): filtered in, a firm outline and a
/// narrow glow band; active, what the game draws for it, the wall and
/// the active floor. Anything else draws its rest geometry with its wires
/// at full strength and [`MARKED_WIDTH`]: only an area goes live.
fn push_marked(out: &mut Batches, a: &Annotation, palette: &Palette, s: State) {
    if let Shape::Marker { placed, .. } = &a.shape
        && push_zone(out, placed, palette, s)
    {
        return;
    }
    let state = if s == State::Active {
        AreaState::Active
    } else {
        AreaState::Filtered
    };
    if let Shape::Marker { placed, .. } = &a.shape
        && let Some(mesh) = placed.area_mesh(palette, state)
    {
        let (mut faces, lines) = marker_view::vertices(&mesh);
        marker_view::soften(placed, &mut faces);
        out.fills.extend(faces);
        out.wires.extend(lines.chunks_exact(2).map(|l| {
            Wire::new(l[0].position, l[1].position, l[0].color, l[0].alpha, MARKED_WIDTH)
        }));
        return;
    }
    let mut rest = Batches::default();
    a.push_rest(&mut rest, palette, 1.0);
    if s == State::Filtered {
        for w in &mut rest.wires {
            w.color[3] = 1.0;
            w.a[3] = MARKED_WIDTH;
        }
    }
    out.extend(rest);
}

/// The zone state (`game_markers::volume_look`) of annotation state `s`:
/// an active volume (none goes live yet) draws as filtered in.
pub fn zone_state(s: State) -> ZoneState {
    match s {
        State::Rest => ZoneState::Rest,
        State::Filtered | State::Active => ZoneState::Filtered,
        State::Hover => ZoneState::Hover,
        State::Selected => ZoneState::Selected,
    }
}

/// A zone's edge width in pixels in state `s`.
fn zone_width(s: State) -> f32 {
    match s {
        State::Rest => REST_WIDTH,
        State::Filtered | State::Active => MARKED_WIDTH,
        State::Hover | State::Selected => HOVER_WIDTH,
    }
}

/// A volume's zone in state `s` (docs/apps/studio/view-gameplay-objects.md,
/// "Zones"): its face rims as fills, its edges as wires whose hidden
/// part draws dashed ([`Wire::seen_through`]), hovered or selected over
/// their fringes, and a kill zone's hatch as hairlines. False, drawing
/// nothing, for anything but a volume.
fn push_zone(out: &mut Batches, p: &Placed, palette: &Palette, s: State) -> bool {
    let Some(zone) = p.zone_mesh(palette, zone_state(s)) else {
        return false;
    };
    out.fills.extend(marker_view::face_vertices(&zone.faces));
    let width = zone_width(s);
    let wire = |l: &Line, width: f32| {
        let [r, g, b, alpha] = l.colour;
        Wire::new(l.a, l.b, [r, g, b], alpha, width)
    };
    let edges = zone.edges.lines.iter().map(|l| wire(l, width).seen_through()).collect();
    push_wires(out, edges, s);
    out.wires.extend(zone.hatch.lines.iter().map(|l| wire(l, REST_WIDTH)));
    true
}

fn lift(c: [f32; 3], by: f32) -> [f32; 3] {
    c.map(|x| x + (1.0 - x) * by)
}

fn push_marker(out: &mut Batches, p: &Placed, palette: &Palette, eye: Option<Vec3>, s: State) {
    if s == State::Rest {
        let mesh = p.rest_mesh(palette);
        out.glyphs.extend(marker_view::face_vertices(&mesh));
        out.wires.extend(mesh.lines.iter().map(|l| {
            let [r, g, b, alpha] = l.colour;
            Wire::new(l.a, l.b, [r, g, b], alpha.min(REST_LINE), REST_WIDTH)
        }));
        return;
    }
    let selected = s == State::Selected;
    let mesh = p.focused_mesh(palette, selected, eye);
    let (mut faces, lines) = marker_view::vertices(&mesh);
    marker_view::soften(p, &mut faces);
    for tri in faces.chunks_exact(3) {
        let opaque = tri.iter().all(|v| v.alpha >= GLYPH_ALPHA);
        for v in tri {
            let mut v = *v;
            if !selected {
                v.color = lift(v.color, HOVER_LIFT);
            }
            if opaque {
                v.alpha = if selected { GLYPH_SELECTED } else { GLYPH_HOVER };
                let up = v.normal[2].abs().min(1.0);
                v.color = v.color.map(|c| c * (GLYPH_SHADE + (1.0 - GLYPH_SHADE) * up));
                out.glyphs.push(v);
            } else {
                out.fills.push(v);
            }
        }
    }
    let wires = lines.chunks_exact(2).map(|l| {
        let color = if selected { l[0].color } else { lift(l[0].color, HOVER_LIFT) };
        Wire::new(l[0].position, l[1].position, color, 1.0, HOVER_WIDTH)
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

/// The share of each box edge a corner bracket covers from each end.
pub const BRACKET: f32 = 0.22;
/// The opacity of the hairline box under a selected model's brackets.
pub const SELECTED_OUTLINE_ALPHA: f32 = 0.3;

/// The corner brackets of a box of [`box_corners`]: from each end of
/// each edge, the `share` of it nearest that corner (at most half), so
/// each corner has three short strokes along its edges. 24 segments.
pub fn bracket_edges(c: &[Vec3; 8], share: f32) -> Vec<(Vec3, Vec3)> {
    let share = share.clamp(0.0, 0.5);
    box_edges()
        .flat_map(|(i, j)| {
            let d = scale(sub(c[j], c[i]), share);
            [(c[i], add(c[i], d)), (c[j], sub(c[j], d))]
        })
        .collect()
}

/// At rest a model has a compact grey wire box. Hover draws its full
/// extent's corner brackets in the family colour, lifted; selection the
/// same brackets in white, wider, over a hairline of the whole box.
fn push_bounds(out: &mut Batches, marker: &Marker, local: &Bounds, family: Family, s: State) {
    let mut c = box_corners(marker, local);
    let (color, width) = match s {
        State::Rest | State::Filtered | State::Active => {
            if s == State::Rest {
                let centre = crate::scene::model_to_world(marker, local.center());
                for point in &mut c {
                    *point = add(centre, scale(sub(*point, centre), BOUNDS_REST_SCALE));
                }
            }
            let wires = box_edges()
                .map(|(i, j)| Wire::new(c[i], c[j], BOUNDS_REST, BOUNDS_REST_ALPHA, REST_WIDTH))
                .collect();
            push_wires(out, wires, s);
            return;
        }
        State::Hover => (lift(family.colour(), HOVER_LIFT), MARKED_WIDTH),
        State::Selected => {
            out.wires.extend(box_edges().map(|(i, j)| {
                Wire::new(c[i], c[j], marker_view::SELECTED, SELECTED_OUTLINE_ALPHA, REST_WIDTH)
            }));
            (marker_view::SELECTED, HOVER_WIDTH)
        }
    };
    let wires = bracket_edges(&c, BRACKET)
        .into_iter()
        .map(|(a, b)| Wire::new(a, b, color, 1.0, width))
        .collect();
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
