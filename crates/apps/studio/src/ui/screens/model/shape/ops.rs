//! What can be done to what is picked of a mesh, each with its numbers: the
//! operations a key or a button does, what they were done to ([`Seed`]), so
//! they can be done again with other numbers, and what is done to the other
//! side of the model along with it. Nothing here draws or reads input.

use std::collections::BTreeMap;

use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{Affine, EdgeId, MergeAt, Mesh, MeshOp, SelectMode, SliceKeep};

use crate::app::mesh_tool::{self, AdjustUnit};

/// A number of an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Pull,
    Narrower,
    Steps,
    Inset,
    Sink,
    Each,
    Bevel,
    Cuts,
    CutAt,
    Parts,
    Weld,
    Where,
    Keep,
    Faces,
    Flat,
    Round,
    Island,
    Margin,
    SliceAcross,
    SliceThrough,
    SliceBy,
    SliceKeeps,
    SliceCloses,
    MirrorAcross,
    MirrorThrough,
    MirrorBy,
    MirrorKeeps,
    Half,
}

const SLOTS: usize = Slot::Half as usize + 1;

/// How a number is drawn and what it may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Look {
    /// Units of the model, either way when `back`.
    Length { back: bool },
    Percent([f32; 2]),
    Count([f32; 2]),
    Degrees([f32; 2]),
    Yes,
    /// One of these.
    One(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Field {
    pub slot: Slot,
    pub id: &'static str,
    pub words: &'static str,
    pub does: &'static str,
    pub look: Look,
}

const fn field(slot: Slot, id: &'static str, words: &'static str, does: &'static str, look: Look) -> Field {
    Field { slot, id, words, does, look }
}

/// The numbers of every operation, as they were last used. Shares are 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Numbers([f32; SLOTS]);

/// `v` at the nearest 1, 2 or 5 of its size.
fn round_number(v: f32) -> f32 {
    if !(v.is_finite() && v > 0.0) {
        return 0.01;
    }
    // Whole powers of ten: a part of one is divided by it, for 0.05 to be 0.05.
    let places = v.log10().floor() as i32;
    let size = 10f32.powi(places.abs());
    let first = if places < 0 { v * size } else { v / size };
    let round = if first < 1.5 { 1.0 } else if first < 3.5 { 2.0 } else if first < 7.5 { 5.0 } else { 10.0 };
    if places < 0 { round / size } else { round * size }
}

impl Numbers {
    /// Where the numbers start for a part `long` from corner to corner.
    pub(super) fn for_size(long: f32) -> Self {
        let mut n = Self([0.0; SLOTS]);
        for (slot, v) in [
            (Slot::Pull, round_number(long * 0.05)),
            (Slot::Steps, 1.0),
            (Slot::Inset, round_number(long * 0.01)),
            (Slot::Bevel, round_number(long * 0.01)),
            (Slot::Cuts, 1.0),
            (Slot::CutAt, 0.5),
            (Slot::Parts, 1.0),
            (Slot::Weld, round_number(long * 0.001)),
            (Slot::Keep, 0.5),
            (Slot::Faces, 500.0),
            (Slot::Flat, 1.0),
            (Slot::Round, 30.0),
            (Slot::Island, 66.0),
            (Slot::Margin, 0.01),
            (Slot::SliceAcross, 1.0),
            (Slot::SliceCloses, 1.0),
            (Slot::MirrorAcross, 1.0),
            (Slot::MirrorThrough, 1.0),
            (Slot::MirrorKeeps, 1.0),
        ] {
            n.set(slot, v);
        }
        n
    }

    pub(super) fn get(&self, slot: Slot) -> f32 {
        self.0[slot as usize]
    }

    pub(super) fn set(&mut self, slot: Slot, v: f32) {
        self.0[slot as usize] = v;
    }

    fn count(&self, slot: Slot) -> u32 {
        self.get(slot).round().max(1.0) as u32
    }
}

/// Something that is done to what is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Pull,
    Inset,
    Bevel,
    Cut,
    Slice,
    Divide,
    Mirror,
    CopyHalf,
    Join,
    Weld,
    Merge,
    Fewer,
    Even,
    Quads,
    Smooth,
    Unwrap,
}

const LENGTH: Look = Look::Length { back: false };
/// The axis a plane stands across, as the model stands.
const ACROSS: Look = Look::One(&["X, front to back", "Y, side to side", "Z, up and down"]);
const THROUGH: Look = Look::One(&["What is picked", "The model's middle"]);

impl Op {
    pub(super) const ALL: [Self; 16] = [
        Self::Pull,
        Self::Inset,
        Self::Bevel,
        Self::Cut,
        Self::Slice,
        Self::Divide,
        Self::Mirror,
        Self::CopyHalf,
        Self::Join,
        Self::Weld,
        Self::Merge,
        Self::Fewer,
        Self::Even,
        Self::Quads,
        Self::Smooth,
        Self::Unwrap,
    ];

    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Pull => "Pull out",
            Self::Inset => "Inset",
            Self::Bevel => "Bevel",
            Self::Cut => "Cut",
            Self::Slice => "Slice",
            Self::Mirror => "Mirror",
            Self::CopyHalf => "Copy half",
            Self::Divide => "Divide",
            Self::Join => "Bridge",
            Self::Weld => "Weld",
            Self::Merge => "Merge",
            Self::Fewer => "Fewer faces",
            Self::Even => "Even faces",
            Self::Quads => "Join triangles",
            Self::Smooth => "Smooth",
            Self::Unwrap => "Unwrap",
        }
    }

    pub(super) fn does(self) -> &'static str {
        match self {
            Self::Pull => "Moves the faces out and makes sides behind them. Open edges get a face each",
            Self::Inset => "Makes smaller faces inside the ones picked, with a ring round them",
            Self::Bevel => "Turns each edge into a narrow face",
            Self::Cut => "Cuts all the way round through the edge under the pointer, or the one picked",
            Self::Slice => "Cuts straight through the faces picked, whatever their sides are",
            Self::Mirror => "Turns the faces picked over, or adds their mirror image",
            Self::CopyHalf => "Copies one half of the faces picked over the other, turned over",
            Self::Divide => "Puts points along the edges",
            Self::Join => "Joins two open edges with faces, or fills the hole the edges go round",
            Self::Weld => "Makes one point of points that are nearly in the same place",
            Self::Merge => "Makes one point of all that are picked",
            Self::Fewer => "Takes faces away where they change the shape least",
            Self::Even => "Makes the surface again of triangles of one size",
            Self::Quads => "Makes one face of two triangles that lie flat",
            Self::Smooth => "Shades faces as one round surface where they meet at less than the angle",
            Self::Unwrap => "Lays the faces out flat again, for a picture to go on",
        }
    }

    /// Its keys, as the screen has them.
    pub(super) fn key(self) -> Option<&'static str> {
        Some(match self {
            Self::Pull => "E",
            Self::Inset => "I",
            Self::Bevel => "Cmd+B",
            Self::Cut => "Cmd+R",
            Self::Slice => "K",
            Self::Mirror => "Shift+M",
            Self::CopyHalf => "Shift+K",
            Self::Join => "J",
            Self::Merge => "M",
            Self::Quads => "Alt+J",
            _ => return None,
        })
    }

    pub(super) fn fields(self) -> &'static [Field] {
        match self {
            Self::Pull => {
                const F: [Field; 3] = [
                    field(Slot::Pull, "by", "By", "How far out", Look::Length { back: true }),
                    field(Slot::Narrower, "narrower", "Narrower", "How much smaller the end is than the start. Less than nothing is wider", Look::Percent([-300.0, 99.0])),
                    field(Slot::Steps, "steps", "In steps", "How many rings of faces the sides are made of", Look::Count([1.0, 32.0])),
                ];
                &F
            }
            Self::Inset => {
                const F: [Field; 3] = [
                    field(Slot::Inset, "inset", "By", "How wide the ring is", LENGTH),
                    field(Slot::Sink, "sink", "Out", "How far the smaller faces move out. Less than nothing is in", Look::Length { back: true }),
                    field(Slot::Each, "each", "Each face", "Every face gets a ring of its own", Look::Yes),
                ];
                &F
            }
            Self::Bevel => {
                const F: [Field; 1] = [field(Slot::Bevel, "bevel", "By", "How wide the new faces are", LENGTH)];
                &F
            }
            Self::Cut => {
                const F: [Field; 2] = [
                    field(Slot::Cuts, "cuts", "Cuts", "How many, side by side", Look::Count([1.0, 32.0])),
                    field(Slot::CutAt, "cut-at", "At", "Where one cut goes, along the edges it crosses", Look::Percent([0.0, 100.0])),
                ];
                &F
            }
            Self::Slice => {
                const F: [Field; 5] = [
                    field(Slot::SliceAcross, "slice-across", "Across", "The axis the cut stands across", ACROSS),
                    field(Slot::SliceThrough, "slice-through", "Through", "Where the cut stands before it is moved", THROUGH),
                    field(Slot::SliceBy, "slice-by", "Moved by", "How far along its axis the cut is from there", Look::Length { back: true }),
                    field(Slot::SliceKeeps, "slice-keeps", "Keeps", "What is left. The far half is the one with the larger numbers on the axis", Look::One(&["Both halves", "The far half", "The near half"])),
                    field(Slot::SliceCloses, "slice-closes", "Close it", "Puts a face over the cut when a half goes", Look::Yes),
                ];
                &F
            }
            Self::Mirror => {
                const F: [Field; 4] = [
                    field(Slot::MirrorAcross, "mirror-across", "Across", "The axis the mirror stands across", ACROSS),
                    field(Slot::MirrorThrough, "mirror-through", "Through", "Where the mirror stands before it is moved", THROUGH),
                    field(Slot::MirrorBy, "mirror-by", "Moved by", "How far along its axis the mirror is from there", Look::Length { back: true }),
                    field(Slot::MirrorKeeps, "mirror-keeps", "Keep both", "Leaves what is picked where it is and adds its mirror image", Look::Yes),
                ];
                &F
            }
            Self::CopyHalf => {
                const F: [Field; 4] = [
                    field(Slot::MirrorAcross, "half-across", "Across", "The axis the two halves lie along", ACROSS),
                    field(Slot::MirrorThrough, "half-through", "Through", "Where the halves meet before that is moved", THROUGH),
                    field(Slot::MirrorBy, "half-by", "Moved by", "How far along its axis the halves meet from there", Look::Length { back: true }),
                    field(Slot::Half, "half", "Copies", "The half that stays. The far one has the larger numbers on the axis", Look::One(&["The far half", "The near half"])),
                ];
                &F
            }
            Self::Divide => {
                const F: [Field; 1] = [field(Slot::Parts, "parts", "Points", "How many new points each edge gets", Look::Count([1.0, 32.0]))];
                &F
            }
            Self::Weld => {
                const F: [Field; 1] = [field(Slot::Weld, "weld", "Closer than", "Points nearer to each other than this become one", LENGTH)];
                &F
            }
            Self::Merge => {
                const F: [Field; 1] = [field(Slot::Where, "where", "At", "Where the one point goes", Look::One(&["The middle", "The first", "The last"]))];
                &F
            }
            Self::Fewer => {
                const F: [Field; 1] = [field(Slot::Keep, "keep", "Keeps", "How many of the triangles are left", Look::Percent([1.0, 100.0]))];
                &F
            }
            Self::Even => {
                const F: [Field; 1] = [field(Slot::Faces, "faces", "Faces", "About how many there will be", Look::Count([4.0, 20_000.0]))];
                &F
            }
            Self::Quads => {
                const F: [Field; 1] = [field(Slot::Flat, "flat", "Up to", "Triangles that meet at more than this stay as they are", Look::Degrees([0.0, 90.0]))];
                &F
            }
            Self::Smooth => {
                const F: [Field; 1] = [field(Slot::Round, "round", "Up to", "Edges sharper than this stay sharp", Look::Degrees([0.0, 180.0]))];
                &F
            }
            Self::Unwrap => {
                const F: [Field; 2] = [
                    field(Slot::Island, "island", "Bends", "How far a piece bends before it is cut from the next", Look::Degrees([1.0, 89.0])),
                    field(Slot::Margin, "margin", "Room", "The room round each piece, of the whole picture", Look::Percent([0.0, 10.0])),
                ];
                &F
            }
            Self::Join => &[],
        }
    }

    /// The number that follows the pointer once a key did it.
    pub(super) fn follows(self) -> Option<(Slot, AdjustUnit)> {
        Some(match self {
            Self::Pull => (Slot::Pull, AdjustUnit::Length),
            Self::Inset => (Slot::Inset, AdjustUnit::Length),
            Self::Bevel => (Slot::Bevel, AdjustUnit::Length),
            Self::Cut => (Slot::CutAt, AdjustUnit::Factor),
            Self::Divide => (Slot::Parts, AdjustUnit::Count),
            Self::Weld => (Slot::Weld, AdjustUnit::Length),
            _ => return None,
        })
    }

    /// Why there is nothing for it to do, with the pointer over edge `near`.
    pub(super) fn off(self, mesh: &Mesh, near: Option<EdgeId>) -> Option<&'static str> {
        let sel = mesh.selection();
        let faces = sel.faces().filter(|f| mesh.is_face(*f)).count();
        let edges = sel.edges().filter(|e| mesh.is_edge(*e)).count();
        let points = sel.verts().filter(|v| mesh.is_vert(*v)).count();
        let open = || sel.edges().any(|e| mesh.is_edge(e) && mesh.edge_face_count(e) < 2);
        match self {
            Self::Pull if sel.mode() == SelectMode::Face => (faces == 0).then_some("Pick the faces to pull out first"),
            Self::Pull => (!open()).then_some("Pick faces, or edges with a face on one side only"),
            Self::Bevel | Self::Divide if edges == 0 => Some("Pick the edges first"),
            Self::Bevel => mesh.can_bevel().is_err().then_some("Pick edges between two faces"),
            Self::Divide => None,
            Self::Cut => match near.or_else(|| sel.edges().filter(|e| mesh.is_edge(*e)).min()) {
                None => Some("Point at the edge to cut across, or pick it"),
                // The game's own shapes are all triangles.
                Some(edge) => (mesh.edge_ring(edge).len() < 2).then_some("A cut goes round faces with four sides. Pick the faces and Join triangles first, or Slice them"),
            },
            Self::Join => (edges < 2).then_some("Pick two open edges to join, or the edges round a hole"),
            Self::Weld | Self::Merge => (points < 2).then_some("Pick two or more points first"),
            Self::Inset | Self::Slice | Self::Mirror | Self::CopyHalf | Self::Fewer | Self::Even | Self::Quads | Self::Smooth | Self::Unwrap => (faces == 0).then_some("Pick the faces first"),
        }
    }

    /// What it does to what `seed` is of.
    pub(super) fn build(self, n: &Numbers, seed: &Seed) -> Vec<MeshOp> {
        vec![match self {
            Self::Pull => return pull(n, seed),
            Self::Inset => MeshOp::Inset { thickness: n.get(Slot::Inset).max(0.0), depth: n.get(Slot::Sink), individual: n.get(Slot::Each) > 0.5 },
            Self::Bevel => MeshOp::Bevel { width: n.get(Slot::Bevel).max(0.0) },
            Self::Cut => match seed.edge {
                Some(edge) => MeshOp::LoopCut { edge, cuts: n.count(Slot::Cuts), factor: n.get(Slot::CutAt).clamp(0.0, 1.0) },
                None => return Vec::new(),
            },
            Self::Slice => {
                let (point, normal) = plane(n, seed, [Slot::SliceAcross, Slot::SliceThrough, Slot::SliceBy], false);
                let keep = match n.get(Slot::SliceKeeps).round() as i32 {
                    1 => SliceKeep::Front,
                    2 => SliceKeep::Back,
                    _ => SliceKeep::Both,
                };
                MeshOp::Slice { point, normal, keep, fill: n.get(Slot::SliceCloses) > 0.5 }
            }
            Self::Mirror => {
                let (point, normal) = plane(n, seed, MIRROR, false);
                MeshOp::Mirror { point, normal, copy: n.get(Slot::MirrorKeeps) > 0.5 }
            }
            Self::CopyHalf => {
                let (point, normal) = plane(n, seed, MIRROR, n.get(Slot::Half) > 0.5);
                return vec![MeshOp::Slice { point, normal, keep: SliceKeep::Front, fill: false }, MeshOp::Mirror { point, normal, copy: true }];
            }
            Self::Divide => MeshOp::Subdivide { cuts: n.count(Slot::Parts) },
            Self::Join => match seed.pair {
                Some((a, b)) => MeshOp::Bridge { a, b },
                None => MeshOp::Fill { verts: None },
            },
            Self::Weld => MeshOp::Weld { distance: n.get(Slot::Weld).max(0.0) },
            Self::Merge => MeshOp::Merge {
                at: match n.get(Slot::Where).round() as i32 {
                    1 => MergeAt::First,
                    2 => MergeAt::Last,
                    _ => MergeAt::Center,
                },
            },
            Self::Fewer => MeshOp::Simplify { ratio: Some(n.get(Slot::Keep).clamp(0.01, 1.0)), faces: None },
            Self::Even => MeshOp::Remesh { edge_length: None, faces: Some(n.count(Slot::Faces)), sharp: 30.0, iterations: 5 },
            Self::Quads => MeshOp::TrisToQuads { angle: n.get(Slot::Flat) },
            Self::Smooth => MeshOp::SmoothNormals { angle: n.get(Slot::Round) },
            Self::Unwrap => MeshOp::UvUnwrap { angle: n.get(Slot::Island), margin: n.get(Slot::Margin) },
        }]
    }
}

/// What an operation was done to, for it to be done to the same again: the
/// mesh is not the same after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seed {
    /// Faces are picked, not edges or points.
    faces: bool,
    /// The way out of them, and their middle.
    pub out: Vec3,
    centre: Vec3,
    /// The edge a cut goes across.
    edge: Option<EdgeId>,
    pair: Option<(EdgeId, EdgeId)>,
}

impl Seed {
    pub(super) fn of(mesh: &Mesh, near: Option<EdgeId>) -> Self {
        let picked = || mesh.selection().edges().filter(|&e| mesh.is_edge(e)).min();
        Self {
            faces: mesh.selection().mode() == SelectMode::Face,
            out: mesh_tool::extrude_offset(mesh, 1.0),
            centre: mesh_tool::selection_centre(mesh).unwrap_or_default(),
            edge: near.filter(|&e| mesh.is_edge(e)).or_else(picked),
            pair: mesh_tool::bridge_pair(mesh),
        }
    }
}

const MIRROR: [Slot; 3] = [Slot::MirrorAcross, Slot::MirrorThrough, Slot::MirrorBy];

/// The plane an operation goes by, as a point on it and the way it faces:
/// to the far half, or to the near one when `back`.
fn plane(n: &Numbers, seed: &Seed, [across, through, by]: [Slot; 3], back: bool) -> (Vec3, Vec3) {
    let k = (n.get(across).round().max(0.0) as usize).min(2);
    let mut point = if n.get(through) > 0.5 { [0.0; 3] } else { seed.centre };
    point[k] += n.get(by);
    let mut normal = [0.0; 3];
    normal[k] = if back { -1.0 } else { 1.0 };
    (point, normal)
}

/// Out in steps, each a ring of faces, the end narrower than the start.
fn pull(n: &Numbers, seed: &Seed) -> Vec<MeshOp> {
    let steps = n.count(Slot::Steps).min(64);
    let narrower = n.get(Slot::Narrower).min(0.99);
    let offset = math::scale(seed.out, n.get(Slot::Pull) / steps as f32);
    let wide = |step: u32| 1.0 - narrower * step as f32 / steps as f32;
    let mut ops = Vec::new();
    for step in 1..=steps {
        ops.push(if seed.faces { MeshOp::ExtrudeFaces { offset } } else { MeshOp::ExtrudeEdges { offset } });
        if narrower != 0.0 {
            let pivot = math::add(seed.centre, math::scale(offset, step as f32));
            ops.push(MeshOp::Transform { matrix: Affine::scale([wide(step) / wide(step - 1); 3]).rows, pivot: Some(pivot) });
        }
    }
    ops
}

/// How near a point is to the middle to be on it, and to its twin's place to
/// be there.
const NEAR: f32 = 0.002;

fn turned_over(p: Vec3) -> Vec3 {
    [p[0], -p[1], p[2]]
}

/// What the points on the other side of the model do when the ones picked go
/// where `to` puts them: the same, turned over. One on the middle stays on
/// it. A point picked on both sides is left to itself.
pub(super) fn other_side(mesh: &Mesh, to: impl Fn(Vec3) -> Vec3) -> Vec<(u32, Vec3)> {
    let cell = |p: Vec3| p.map(|v| (v / NEAR).floor() as i32);
    let mut places: BTreeMap<[i32; 3], Vec<u32>> = BTreeMap::new();
    for v in mesh.vert_ids() {
        places.entry(cell(mesh.position(v))).or_default().push(v.0);
    }
    let sel = mesh.selection();
    let near = |p: Vec3| -> Vec<u32> {
        let [x, y, z] = cell(p);
        let round = (-1..=1).flat_map(|i| (-1..=1).flat_map(move |j| (-1..=1).map(move |k| [x + i, y + j, z + k])));
        let all = round.filter_map(|c| places.get(&c)).flatten().copied();
        all.filter(|v| math::dist2(mesh.position(geometry_edit::mesh_edit::VertId(*v)), p) <= NEAR * NEAR).collect()
    };
    let mut out = BTreeMap::new();
    for v in sel.verts().filter(|&v| mesh.is_vert(v)) {
        let p = mesh.position(v);
        let gone = to(p);
        if p[1].abs() <= NEAR {
            out.insert(v.0, [gone[0], 0.0, gone[2]]);
            continue;
        }
        for twin in near(turned_over(p)) {
            if !sel.has_vert(geometry_edit::mesh_edit::VertId(twin)) {
                out.insert(twin, turned_over(gone));
            }
        }
    }
    out.into_iter().collect()
}

/// A stroke's points and its way up, on the other side.
pub(super) fn stroke_over(points: &[Vec3], axis: Vec3) -> (Vec<Vec3>, Vec3) {
    (points.iter().copied().map(turned_over).collect(), turned_over(axis))
}

/// The box round what is picked, or round all of it with nothing picked.
pub(super) fn extent(mesh: &Mesh) -> Option<(Vec3, Vec3)> {
    let picked: Vec<Vec3> = mesh.selection().verts().filter(|&v| mesh.is_vert(v)).map(|v| mesh.position(v)).collect();
    let all = if picked.is_empty() { mesh.vert_ids().map(|v| mesh.position(v)).collect() } else { picked };
    let first = *all.first()?;
    Some(all.iter().fold((first, first), |(lo, hi), p| ([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i])))))
}

/// `1.42 × 0.61`: its two longest sides.
pub(super) fn across(lo: Vec3, hi: Vec3) -> String {
    let mut sides = [0, 1, 2].map(|i| hi[i] - lo[i]);
    sides.sort_by(|a, b| b.total_cmp(a));
    format!("{:.2} \u{d7} {:.2}", sides[0], sides[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::{FaceId, SelectHow, fixtures};

    fn top(m: &mut Mesh) -> FaceId {
        let f = m.face_ids().find(|f| m.face_normal(*f)[2] > 0.9).unwrap();
        m.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m.apply(&MeshOp::Select { ids: vec![f.0], how: SelectHow::Set }).unwrap();
        f
    }

    fn run(m: &mut Mesh, ops: &[MeshOp]) {
        for op in ops {
            m.apply(op).unwrap();
        }
    }

    #[test]
    fn a_pull_goes_out_in_steps_and_ends_narrower() {
        let mut m = fixtures::cube(1.0);
        top(&mut m);
        let (lo, hi) = extent(&m).unwrap();
        let mut n = Numbers::for_size(1.0);
        n.set(Slot::Pull, 0.6);
        n.set(Slot::Steps, 3.0);
        n.set(Slot::Narrower, 0.5);
        let ops = Op::Pull.build(&n, &Seed::of(&m, None));
        assert_eq!(ops.len(), 6);
        run(&mut m, &ops);
        let (a, b) = extent(&m).unwrap();
        assert!((a[2] - (lo[2] + 0.6)).abs() < 1e-4, "{a:?}");
        for i in 0..2 {
            assert!(((b[i] - a[i]) - (hi[i] - lo[i]) * 0.5).abs() < 1e-4);
            assert!(((b[i] + a[i]) - (hi[i] + lo[i])).abs() < 1e-4, "about its middle");
        }
        assert_eq!(m.face_count(), 6 + 3 * 4);
    }

    #[test]
    fn a_straight_pull_is_one_operation() {
        let mut m = fixtures::cube(1.0);
        top(&mut m);
        let ops = Op::Pull.build(&Numbers::for_size(1.0), &Seed::of(&m, None));
        assert_eq!(ops.len(), 1);
        assert!(crate::app::mesh_tool::redoable(&ops));
    }

    #[test]
    fn each_operation_says_what_it_needs_or_does_it() {
        for op in Op::ALL {
            let mut m = fixtures::cube(1.0);
            m.apply(&MeshOp::SelectNone).unwrap();
            assert!(op.off(&m, None).is_some(), "{op:?} with nothing picked");
            assert!(!op.words().is_empty() && !op.does().ends_with('.'));
            if let Some((slot, _)) = op.follows() {
                assert!(op.fields().iter().any(|f| f.slot == slot), "{op:?}");
            }
        }
        let mut m = fixtures::cube(1.0);
        top(&mut m);
        let mut n = Numbers::for_size(1.0);
        // Far enough for the corners of the face to meet.
        n.set(Slot::Weld, 2.0);
        for op in [Op::Pull, Op::Inset, Op::Bevel, Op::Cut, Op::Slice, Op::Divide, Op::Mirror, Op::Weld, Op::Merge, Op::Smooth, Op::Unwrap] {
            let mut m = m.clone();
            assert_eq!(op.off(&m, None), None, "{op:?}");
            let steps = op.build(&n, &Seed::of(&m, None));
            run(&mut m, &steps);
        }
        // Edges that meet are bevelled together. One with a face on one side
        // only has nothing to lay a strip between.
        let mut open = fixtures::grid(2, 2, 1.0);
        let side = open.edge_ids().find(|&e| open.edge_face_count(e) == 1).unwrap();
        run(&mut open, &[MeshOp::Mode { mode: SelectMode::Edge }, MeshOp::Select { ids: vec![side.0], how: SelectHow::Set }]);
        assert_eq!(Op::Bevel.off(&open, None), Some("Pick edges between two faces"));
    }

    /// A cube with its middle on nought and all of it picked.
    fn middle_cube() -> Mesh {
        let mut m = fixtures::cube(2.0);
        let (lo, hi) = extent(&m).unwrap();
        let mid = [0, 1, 2].map(|i| -(lo[i] + hi[i]) * 0.5);
        run(&mut m, &[MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::Transform { matrix: Affine::translate(mid).rows, pivot: Some([0.0; 3]) }]);
        m
    }

    #[test]
    fn a_slice_goes_where_it_is_moved_and_keeps_the_half_asked_for() {
        let mut m = middle_cube();
        let mut n = Numbers::for_size(1.0);
        n.set(Slot::SliceAcross, 2.0);
        n.set(Slot::SliceBy, 0.5);
        n.set(Slot::SliceKeeps, 2.0);
        let ops = Op::Slice.build(&n, &Seed::of(&m, None));
        assert!(mesh_tool::redoable(&ops));
        run(&mut m, &ops);
        let (lo, hi) = extent(&m).unwrap();
        assert!((hi[2] - 0.5).abs() < 1e-4 && (lo[2] + 1.0).abs() < 1e-4, "{lo:?} {hi:?}");
        assert!(m.edge_ids().all(|e| m.edge_face_count(e) == 2), "the cut is closed");
    }

    #[test]
    fn a_mirror_turns_over_what_is_picked_or_adds_to_it() {
        let away = |m: &mut Mesh| run(m, &[MeshOp::Transform { matrix: Affine::translate([0.0, 3.0, 0.0]).rows, pivot: Some([0.0; 3]) }]);
        for (both, faces, least) in [(1.0, 12, -4.0), (0.0, 6, -4.0)] {
            let mut m = middle_cube();
            away(&mut m);
            let mut n = Numbers::for_size(1.0);
            n.set(Slot::MirrorKeeps, both);
            let ops = Op::Mirror.build(&n, &Seed::of(&m, None));
            run(&mut m, &ops);
            let (lo, hi) = extent(&m).unwrap();
            assert_eq!(m.face_count(), faces);
            assert!((lo[1] - least).abs() < 1e-4 && (hi[1] - if both > 0.5 { 4.0 } else { -2.0 }).abs() < 1e-4, "{lo:?} {hi:?}");
        }
    }

    #[test]
    fn a_half_is_copied_over_the_other() {
        let mut m = middle_cube();
        // One corner of the far half stands out.
        let far = m.vert_ids().find(|v| m.position(*v).iter().all(|p| *p > 0.0)).unwrap();
        run(&mut m, &[MeshOp::MoveVerts { moves: vec![(far.0, [1.0, 2.0, 1.0])] }]);
        let mut near = m.clone();
        run(&mut m, &Op::CopyHalf.build(&Numbers::for_size(1.0), &Seed::of(&near, None)));
        let (lo, hi) = extent(&m).unwrap();
        assert!((lo[1] + 2.0).abs() < 1e-4 && (hi[1] - 2.0).abs() < 1e-4, "{lo:?} {hi:?}");
        let mut n = Numbers::for_size(1.0);
        n.set(Slot::Half, 1.0);
        let ops = Op::CopyHalf.build(&n, &Seed::of(&near, None));
        run(&mut near, &ops);
        let (lo, hi) = extent(&near).unwrap();
        assert!((lo[1] + 1.0).abs() < 1e-4 && (hi[1] - 1.0).abs() < 1e-4, "{lo:?} {hi:?}");
    }

    #[test]
    fn a_cut_round_triangles_says_what_to_do_first() {
        let mut m = middle_cube();
        run(&mut m, &[MeshOp::Triangulate]);
        let why = Op::Cut.off(&m, None).unwrap();
        assert!(why.contains(Op::Quads.words()) && why.contains(Op::Slice.words()), "{why}");
        assert_eq!(Op::Cut.off(&middle_cube(), None), None);
    }

    #[test]
    fn numbers_start_round_and_fit_the_part() {
        assert_eq!(round_number(0.0723), 0.05);
        assert!((round_number(0.013) - 0.01).abs() < 1e-7);
        assert_eq!(round_number(8.0), 10.0);
        assert_eq!(round_number(0.0), 0.01);
        assert!(Numbers::for_size(10.0).get(Slot::Pull) > Numbers::for_size(1.0).get(Slot::Pull));
    }

    #[test]
    fn the_other_side_does_the_same_turned_over() {
        let mut m = fixtures::cube(2.0);
        // The cube goes from corner to corner: put its middle on nought.
        let (lo, hi) = extent(&m).unwrap();
        let mid = [0, 1, 2].map(|i| -(lo[i] + hi[i]) * 0.5);
        m.apply(&MeshOp::SelectAll).unwrap();
        m.apply(&MeshOp::Transform { matrix: Affine::translate(mid).rows, pivot: Some([0.0; 3]) }).unwrap();
        m.apply(&MeshOp::Mode { mode: SelectMode::Vert }).unwrap();
        let one = m.vert_ids().find(|v| m.position(*v).iter().all(|p| *p > 0.0)).unwrap();
        m.apply(&MeshOp::Select { ids: vec![one.0], how: SelectHow::Set }).unwrap();
        let moves = other_side(&m, |p| math::add(p, [0.1, 0.2, 0.3]));
        assert_eq!(moves.len(), 1);
        let (twin, at) = moves[0];
        let (was, from) = (m.position(one), m.position(geometry_edit::mesh_edit::VertId(twin)));
        assert_eq!(from, turned_over(was));
        assert_eq!(at, turned_over(math::add(was, [0.1, 0.2, 0.3])));
        // Both picked: each goes its own way.
        m.apply(&MeshOp::Select { ids: vec![one.0, twin], how: SelectHow::Set }).unwrap();
        assert!(other_side(&m, |p| p).is_empty());
    }

    #[test]
    fn the_two_longest_sides_are_said() {
        assert_eq!(across([0.0; 3], [0.1, 1.42, 0.61]), "1.42 \u{d7} 0.61");
    }
}
