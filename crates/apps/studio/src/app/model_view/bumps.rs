//! What other things hit when they meet a model
//! (docs/apps/studio/design/model.md, "Bumps"): the shapes it moves by, from
//! its `phmo`, and the skin shots hit, from its `coll`, each in the space of
//! the bone it follows ([`App::model_bumps`]), and that skin made again from
//! what is drawn ([`App::skin_from_shape`]).
//!
//! A `coll` holds a BSP for each bone of each version of a part. Making a
//! skin fills the BSPs that are there: a bone without one goes to the
//! nearest bone over it that has.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use geometry_edit::collision_build::coll;
use geometry_edit::mesh_edit::{Mesh, MeshOp, PolygonFace, SelectMode};
use geometry_edit::{Target as MeshTarget, TargetKind, shots};
use map::TagId;
use scenario_edit::native_view::preview::{Matrix, Piece};
use scenario_edit::object_collision::{ShapeKind, body_shapes};
use serde_json::{Value, json};
use tags::StringId;
use tags::collision::shape_edit::{ShapeEdit, used_by_mopp};
use tags::collision::{Bsp, Collision, PhysicsModel, ShapeHeader, ShapeType};

use super::own_health::named;
use super::{Setup, set};
use crate::app::{App, tag_api};

type Point = [f32; 3];
type Line = [Point; 2];

/// The faces a part's skin has at most, until another number is asked for.
pub(crate) const SKIN_FACES: u32 = 120;
/// The least a bone's share of them is.
const LEAST: u32 = 12;

/// How big a shape is, in its bone's space.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Size {
    Ball { radius: f32, at: Point },
    Pill { radius: f32, ends: [Point; 2] },
    Box { half: Point, at: Point },
    Shape { points: usize, half: Point, at: Point },
}

/// A shape it moves by.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Body {
    pub kind: ShapeType,
    /// Which of its kind it is in the tag.
    pub index: usize,
    pub name: String,
    /// The rigid body it is of, what that weighs and how many shapes it has.
    pub body: usize,
    pub mass: f32,
    pub with: usize,
    /// The bone it follows: in the tag's own list, and in the picture's.
    pub node: Option<usize>,
    pub bone: Option<usize>,
    pub material: usize,
    pub size: Size,
    pub lines: Vec<Line>,
    /// Packed with others for speed: its size and place stay.
    pub packed: bool,
}

/// What shots hit of one bone of one part.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Skin {
    pub target: MeshTarget,
    pub part: String,
    pub version: String,
    /// The bone's name, and where it is in the picture.
    pub follows: String,
    pub bone: Option<usize>,
    /// What most of it is made of, and whether some of it is not.
    pub material: Option<usize>,
    pub mixed: bool,
    pub faces: usize,
    pub lines: Vec<Line>,
    /// Why it can't be saved as it is.
    pub refused: Option<String>,
}

/// All of it for the look in the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bumps {
    pub coll: Option<TagId>,
    pub phmo: Option<TagId>,
    pub moves: Vec<Body>,
    pub skins: Vec<Skin>,
    /// What each can be made of, by index.
    pub move_materials: Vec<String>,
    pub skin_materials: Vec<String>,
    /// The bones a shape it moves by can follow.
    pub bones: Vec<String>,
    /// Why none of it can be changed.
    pub off: Option<String>,
    /// What could not be read.
    pub wrong: Vec<String>,
}

/// What [`Bumps`] were read from.
#[derive(Debug, PartialEq)]
struct Of {
    tag: TagId,
    map: Option<String>,
    world: u64,
    tags: u64,
    meshes: u64,
    picks: Vec<(String, Option<String>)>,
    off: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Kept(Option<(Of, Arc<Bumps>)>);

/// What [`App::skin_from_shape`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Made {
    pub skins: usize,
    pub faces: usize,
    /// Bones of the look that nothing is drawn on: their skin stays.
    pub kept: usize,
}

/// The versions the look has of the tag's parts: its region and permutation
/// in the `coll` or `phmo`, and the part's and the version's names.
struct Worn {
    region: usize,
    permutation: usize,
    part: String,
    version: String,
}

/// The versions `picks` have by the model's own fields for `kind`
/// (`collision` or `physics`). `None` when it lists no parts.
fn worn_by(hlmt: &Value, picks: &[(String, Option<String>)], kind: &str) -> Option<Vec<Worn>> {
    let rows = hlmt["regions"].as_array().filter(|rows| !rows.is_empty())?;
    let at = |v: &Value| v.as_i64().and_then(|n| usize::try_from(n).ok());
    let mut out: Vec<Worn> = Vec::new();
    for (part, version) in picks {
        let Some(version) = version else { continue };
        let Some(region) = rows.iter().find(|r| r["name"] == **part) else { continue };
        let permutations = region["permutations"].as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(permutation) = permutations.iter().find(|p| p["name"] == **version) else { continue };
        let (Some(r), Some(p)) = (at(&region[format!("{kind}_region")]), at(&permutation[format!("{kind}_permutation")])) else { continue };
        if !out.iter().any(|w| (w.region, w.permutation) == (r, p)) {
            out.push(Worn { region: r, permutation: p, part: part.clone(), version: version.clone() });
        }
    }
    Some(out)
}

/// The same by the names the `coll` itself has for them.
fn worn_by_name(regions: &[(String, Vec<String>)], picks: &[(String, Option<String>)]) -> Vec<Worn> {
    let one = |(part, version): &(String, Option<String>)| {
        let version = version.as_ref()?;
        let region = regions.iter().position(|(name, _)| name == part)?;
        let permutation = regions[region].1.iter().position(|name| name == version)?;
        Some(Worn { region, permutation, part: part.clone(), version: version.clone() })
    };
    picks.iter().filter_map(one).collect()
}

/// The edges of what shots hit, as the file has it.
fn bsp_lines(bsp: &Bsp) -> Vec<Line> {
    let point = |v: u16| bsp.vertices.get(usize::from(v)).map(|v| v.point);
    bsp.edges.iter().filter_map(|e| Some([point(e.start_vertex)?, point(e.end_vertex)?])).collect()
}

/// The edges of `mesh`, each once.
fn mesh_lines(mesh: &Mesh) -> Vec<Line> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for f in mesh.face_ids() {
        let points = mesh.face_positions(f);
        for (i, &a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            let key = |p: Point| p.map(f32::to_bits);
            let (a_key, b_key) = (key(a), key(b));
            if seen.insert((a_key.min(b_key), a_key.max(b_key))) {
                out.push([a, b]);
            }
        }
    }
    out
}

/// What most of `materials` is, and whether some is something else.
fn most_of(materials: impl IntoIterator<Item = u16>) -> (Option<usize>, bool) {
    let mut count = BTreeMap::<u16, usize>::new();
    for m in materials {
        *count.entry(m).or_default() += 1;
    }
    // The first of two that are as common.
    let most = count.iter().max_by_key(|(m, n)| (**n, std::cmp::Reverse(**m))).map(|(m, _)| usize::from(*m));
    (most, count.len() > 1)
}

/// The middle of `points` and half their extent.
fn boxed(points: &[Point]) -> (Point, Point) {
    let Some(first) = points.first() else { return ([0.0; 3], [0.0; 3]) };
    let (lo, hi) = points.iter().fold((*first, *first), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    });
    (std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0), std::array::from_fn(|k| (hi[k] - lo[k]) / 2.0))
}

/// What a shape's list of the `phmo` is called.
fn list_of(kind: ShapeType) -> Option<&'static str> {
    Some(match kind {
        ShapeType::Sphere => "spheres",
        ShapeType::Pill => "pills",
        ShapeType::Box => "boxes",
        ShapeType::Polyhedron => "polyhedra",
        _ => return None,
    })
}

fn shape_of(phmo: &PhysicsModel, kind: ShapeKind, index: usize) -> Option<(ShapeType, ShapeHeader, Size)> {
    Some(match kind {
        ShapeKind::Sphere => {
            let s = phmo.spheres.get(index)?;
            (ShapeType::Sphere, s.header, Size::Ball { radius: s.radius, at: s.transform.translation })
        }
        ShapeKind::Pill => {
            let s = phmo.pills.get(index)?;
            (ShapeType::Pill, s.header, Size::Pill { radius: s.radius, ends: [s.bottom, s.top] })
        }
        ShapeKind::Box => {
            let s = phmo.boxes.get(index)?;
            (ShapeType::Box, s.header, Size::Box { half: s.half_extents, at: s.transform.translation })
        }
        ShapeKind::Polyhedron => {
            let s = phmo.polyhedra.get(index)?;
            let (at, half) = boxed(&s.vertices);
            (ShapeType::Polyhedron, s.header, Size::Shape { points: s.vertices.len(), half, at })
        }
        ShapeKind::Bsp => return None,
    })
}

/// The bone in `has` that `bone` goes to: itself, or the nearest over it.
fn nearest(bone: usize, parents: &[i16], has: &BTreeMap<usize, usize>) -> Option<usize> {
    let mut at = Some(bone);
    // As many steps as there are bones: a list that goes round ends too.
    for _ in 0..=parents.len() {
        let b = at?;
        if let Some(n) = has.get(&b) {
            return Some(*n);
        }
        at = parents.get(b).and_then(|p| usize::try_from(*p).ok());
    }
    None
}

/// The drawn triangles of `piece` by which of `bones` they go to (the
/// picture's bone of each BSP), each in the space of that bone.
fn by_bone(piece: &Piece, bones: &[Option<usize>]) -> Vec<(Vec<Point>, Vec<[u32; 3]>)> {
    let model = &piece.model.model;
    let mut has = BTreeMap::new();
    for (n, bone) in bones.iter().enumerate() {
        has.entry(bone.unwrap_or(0)).or_insert(n);
    }
    let parents: Vec<i16> = piece.skeleton.iter().map(|n| n.parent).collect();
    let mut out = vec![(Vec::new(), Vec::new()); bones.len()];
    let mut moved = vec![BTreeMap::<u32, u32>::new(); bones.len()];
    for t in model.indices.chunks_exact(3) {
        let mut pull = BTreeMap::<usize, f32>::new();
        for &v in t {
            let Some(v) = model.vertices.get(v as usize) else { continue };
            model.influences(v, |bone, w| *pull.entry(bone).or_default() += w);
        }
        let bone = pull.iter().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(bone, _)| *bone);
        let Some(n) = nearest(bone, &parents, &has).or_else(|| (!bones.is_empty()).then_some(0)) else { continue };
        let rest = model.inverse_binds.get(bones[n].unwrap_or(0)).copied().unwrap_or(Matrix::IDENTITY);
        let (points, triangles) = &mut out[n];
        let mut corner = |v: u32| {
            *moved[n].entry(v).or_insert_with(|| {
                points.push(rest.point(model.vertices[v as usize].position));
                points.len() as u32 - 1
            })
        };
        if t.iter().all(|v| (*v as usize) < model.vertices.len()) {
            triangles.push([corner(t[0]), corner(t[1]), corner(t[2])]);
        }
    }
    out
}

/// A version's skins to be: the part it is, its first BSP's number in the
/// tag, and for each BSP the picture's bone and what it is made of.
struct Blank {
    worn: (String, String),
    first: u32,
    bones: Vec<Option<usize>>,
    materials: Vec<u16>,
}

impl App {
    /// What the look of `tag` in the picture bumps into things with.
    pub(crate) fn model_bumps(&mut self, tag: TagId) -> Result<Arc<Bumps>, String> {
        let setup = self.model_setup(tag)?;
        let of = Of {
            tag,
            map: self.browsing().map(str::to_owned),
            world: self.session.world_rev(),
            tags: self.shown_tags().rev(),
            meshes: self.modeling.session.rev(),
            picks: setup.picks(),
            off: self.no_bumps_edit(),
        };
        if let Some((was, bumps)) = &self.model_view.bumps.0
            && *was == of
        {
            return Ok(bumps.clone());
        }
        let bumps = Arc::new(self.read_bumps(&setup)?);
        self.model_view.bumps.0 = Some((of, bumps.clone()));
        Ok(bumps)
    }

    /// Why none of it can be changed: it is not the open level's, or Forge
    /// mode is on (`app::forge_mode`).
    fn no_bumps_edit(&self) -> Option<String> {
        if self.forge_mode.on {
            return Some(format!("Forge mode: {}", crate::app::forge_mode::GEOMETRY));
        }
        self.browsing().is_some().then(|| "It is in a map that is only being looked at. Open that map to change what it bumps into".into())
    }

    /// The names of the picture's bones. None of a look that draws nothing.
    fn drawn_bones(&mut self, setup: &Setup) -> Vec<Option<String>> {
        self.model_view_piece(&setup.picks()).map(|p| p.node_names.clone()).unwrap_or_default()
    }

    fn string_of(&self, id: StringId) -> String {
        self.shown_tags().string(id.0).unwrap_or_default().to_owned()
    }

    fn read_bumps(&mut self, setup: &Setup) -> Result<Bumps, String> {
        let hlmt = setup.target.hlmt.ok_or("a render model by itself bumps into nothing")?;
        let mut out = Bumps { off: self.no_bumps_edit(), ..Bumps::default() };
        (out.coll, out.phmo) = (named(self.shown_tags(), hlmt, "collision_model"), named(self.shown_tags(), hlmt, "physics_model"));
        let fields = tag_api::read_tag(self.shown_tags(), hlmt)?["fields"].take();
        let drawn = self.drawn_bones(setup);
        let mut map = self.open_shown_map_edited()?;
        if let Some(phmo) = out.phmo {
            match PhysicsModel::read(&mut map, phmo) {
                Ok(model) => self.read_moves(&model, worn_by(&fields, &setup.picks(), "physics"), &drawn, &mut out),
                Err(e) => out.wrong.push(format!("How it moves can't be read: {e}")),
            }
        }
        if let Some(coll) = out.coll {
            match Collision::read(&mut map, coll) {
                Ok(model) => self.read_skins(coll, &model, &fields, setup, &drawn, &mut out),
                Err(e) => out.wrong.push(format!("What shots hit can't be read: {e}")),
            }
        }
        Ok(out)
    }

    fn read_moves(&self, phmo: &PhysicsModel, worn: Option<Vec<Worn>>, drawn: &[Option<String>], out: &mut Bumps) {
        out.move_materials = phmo.materials.iter().map(|m| self.string_of(m.name)).collect();
        out.bones = phmo.nodes.iter().map(|n| self.string_of(n.name)).collect();
        let version = |raw: &[u8], at: usize| raw.get(at..at + 2).and_then(|b| usize::try_from(i16::from_le_bytes([b[0], b[1]])).ok());
        for (body, b) in phmo.rigid_bodies.iter().enumerate() {
            // One of a version that is not worn is not there.
            let of = version(&b.raw, 2).zip(version(&b.raw, 4));
            if let (Some((r, p)), Some(worn)) = (of, &worn)
                && !worn.is_empty()
                && !worn.iter().any(|w| (w.region, w.permutation) == (r, p))
            {
                continue;
            }
            let node = usize::try_from(b.node).ok().filter(|n| *n < out.bones.len());
            let bone = node.and_then(|n| drawn.iter().position(|d| d.as_deref() == Some(out.bones[n].as_str())));
            let shapes = body_shapes(phmo, b.shape);
            let with = shapes.len();
            for (kind, index, lines) in shapes {
                let Some((kind, header, size)) = shape_of(phmo, kind, index) else { continue };
                let packed = used_by_mopp(phmo, kind, index);
                let (name, material) = (self.string_of(header.name), usize::from(header.material));
                out.moves.push(Body { kind, index, name, body, mass: b.mass, with, node, bone, material, size, lines, packed });
            }
        }
    }

    /// The versions the look has in `coll`.
    fn skins_worn(&self, model: &Collision, fields: &Value, setup: &Setup) -> Vec<Worn> {
        let by_name = || {
            let names: Vec<_> = model.regions.iter().map(|r| (self.string_of(r.name), r.permutations.iter().map(|p| self.string_of(p.name)).collect())).collect();
            worn_by_name(&names, &setup.picks())
        };
        // One made before its collision was has none by number.
        worn_by(fields, &setup.picks(), "collision").filter(|worn| !worn.is_empty()).unwrap_or_else(by_name)
    }

    fn read_skins(&self, coll: TagId, model: &Collision, fields: &Value, setup: &Setup, drawn: &[Option<String>], out: &mut Bumps) {
        out.skin_materials = model.materials.iter().map(|m| self.string_of(*m)).collect();
        for worn in self.skins_worn(model, fields, setup) {
            let Some((first, bsps)) = bsps_of(model, worn.region, worn.permutation) else { continue };
            for (n, bsp) in bsps.iter().enumerate() {
                let target = MeshTarget::new(TargetKind::Coll, coll, (first + n) as u32);
                let follows = model.nodes.get(node_of(bsp)).map(|n| self.string_of(n.name)).unwrap_or_default();
                let bone = drawn.iter().position(|d| d.as_deref() == Some(follows.as_str()));
                let edited = Some(&self.modeling.session).filter(|s| !s.ops(target).is_empty());
                let mesh = edited.and_then(|s| s.mesh(target));
                let (faces, lines, (material, mixed)) = match mesh {
                    Some(mesh) => {
                        let polygons = coll::polygons_from_mesh(mesh);
                        (polygons.len(), mesh_lines(mesh), most_of(polygons.iter().map(|p| p.material)))
                    }
                    None => (bsp.surfaces.len(), bsp_lines(bsp), most_of(bsp.surfaces.iter().map(|s| s.material))),
                };
                let refused = edited.and_then(|s| s.check(Some(target)).into_iter().find_map(|c| c.refused));
                out.skins.push(Skin { target, part: worn.part.clone(), version: worn.version.clone(), follows, bone, material, mixed, faces, lines, refused });
            }
        }
    }

    /// Why what shots hit can't be made from what is drawn, before trying.
    pub(crate) fn no_skin_from_shape(bumps: &Bumps) -> Option<&str> {
        let lacks = if bumps.coll.is_none() {
            "It has no collision model for shots: name one in its form first"
        } else if bumps.skin_materials.is_empty() {
            "Its collision model has no materials: add one in its form first"
        } else if bumps.skins.is_empty() {
            "Its collision model has nothing for this look's parts"
        } else {
            return bumps.off.as_deref();
        };
        Some(bumps.off.as_deref().unwrap_or(lacks))
    }

    /// What shots hit made again from what the look draws: at most `most`
    /// faces for each part, each bone's in its own skin. What it is made of
    /// stays. One step of Undo.
    pub(crate) fn skin_from_shape(&mut self, tag: TagId, most: u32) -> Result<Made, String> {
        let bumps = self.model_bumps(tag)?;
        if let Some(why) = Self::no_skin_from_shape(&bumps) {
            return Err(why.to_owned());
        }
        let mut blanks: Vec<Blank> = Vec::new();
        for skin in &bumps.skins {
            let worn = (skin.part.clone(), skin.version.clone());
            if blanks.last().is_none_or(|b| b.worn != worn) {
                blanks.push(Blank { worn, first: skin.target.index, bones: Vec::new(), materials: Vec::new() });
            }
            let blank = blanks.last_mut().expect("just pushed");
            blank.bones.push(skin.bone);
            blank.materials.push(skin.material.and_then(|m| u16::try_from(m).ok()).unwrap_or(0));
        }
        let worn: Vec<_> = blanks.iter().map(|b| b.worn.clone()).collect();
        let pieces = self.model_parts(tag, &worn)?;
        let coll = bumps.coll.ok_or("no collision model")?;
        let (mut done, mut made) = (Made::default(), Vec::new());
        for (blank, piece) in blanks.iter().zip(pieces) {
            let piece = piece.map_err(|e| format!("{}: {e}", blank.worn.0))?;
            let split = by_bone(&piece, &blank.bones);
            let all: usize = split.iter().map(|(_, t)| t.len()).sum();
            for (n, (points, triangles)) in split.iter().enumerate() {
                if triangles.is_empty() {
                    done.kept += 1;
                    continue;
                }
                let share = (most as usize * triangles.len() / all.max(1)) as u32;
                let faces: Vec<PolygonFace> = shots::faces_over(points, triangles, share.max(LEAST), blank.materials[n])
                    .map_err(|e| format!("{}: {e}", blank.worn.0))?;
                done.skins += 1;
                done.faces += faces.len();
                made.push((MeshTarget::new(TargetKind::Coll, coll, blank.first + n as u32), faces));
            }
        }
        if made.is_empty() {
            return Err("The look draws nothing to make it from".into());
        }
        self.with_skins(made.iter().map(|(t, _)| *t).collect(), |app| app.modeling.session.replace_collision(made).map_err(|e| e.to_string()))?;
        Ok(done)
    }

    /// Runs `edit` with these skins open to it, and the mesh that was in
    /// edit mode still in it after.
    fn with_skins(&mut self, targets: Vec<MeshTarget>, edit: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        if let Some(why) = self.no_bumps_edit() {
            return Err(why);
        }
        self.sync_modeling();
        let source = self.session.source().cloned().ok_or("no level is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        let mut raw = scenario_edit::geometry::RawFiles::open(&source).map_err(|e| e.to_string())?;
        let active = self.modeling.session.active;
        let mut opened = Vec::new();
        let mut done = Ok(());
        for &t in &targets {
            if self.modeling.session.is_open(t) {
                continue;
            }
            if let Err(e) = self.modeling.session.open(&mut map, &mut raw, t) {
                done = Err(e.to_string());
                break;
            }
            opened.push(t);
        }
        let done = done.and_then(|()| edit(self));
        // One that was not changed is let go of again.
        for t in opened {
            self.modeling.session.close(t);
        }
        self.modeling.session.active = active;
        self.push_geometry_changes();
        done
    }

    /// All of skin `target` made of its collision model's `material`.
    pub(crate) fn skin_material(&mut self, target: MeshTarget, material: usize) -> Result<(), String> {
        let material = u16::try_from(material).map_err(|_| "no such material")?;
        let ops = [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::SetMaterial { material }];
        self.with_skins(vec![target], |app| app.modeling.session.apply(target, &ops, None).map(|_| ()).map_err(|e| e.to_string()))
    }

    /// Changes the size or place of shape `body` it moves by.
    pub(crate) fn body_shape(&mut self, phmo: TagId, body: &Body, edit: ShapeEdit) -> Result<(), String> {
        if let Some(why) = self.no_bumps_edit().or(body.packed.then(|| PACKED.into())) {
            return Err(why);
        }
        let (kind, index) = (body.kind, body.index);
        self.tag_step("the size or place of a shape".into(), |app| app.edit_physics_shape(phmo, kind, index, &edit))
    }

    /// What shape `body` is made of.
    pub(crate) fn body_material(&mut self, phmo: TagId, body: &Body, material: usize) -> Result<(), String> {
        if let Some(why) = self.no_bumps_edit() {
            return Err(why);
        }
        let list = list_of(body.kind).ok_or("no such shape")?;
        let path = format!("{list}[{}].header.material", body.index);
        self.tag_step("what a shape is made of".into(), |app| set(app, phmo, &path, json!(material)))
    }

    /// The bone that `body` follows, with every shape of the same body.
    pub(crate) fn body_follows(&mut self, phmo: TagId, body: &Body, node: usize) -> Result<(), String> {
        if let Some(why) = self.no_bumps_edit() {
            return Err(why);
        }
        let path = format!("rigid_bodies[{}].node", body.body);
        self.tag_step("the bone a shape follows".into(), |app| set(app, phmo, &path, json!(node)))
    }
}

/// Why a packed shape's size and place stay.
pub(crate) const PACKED: &str = "It is packed with others to be found fast, and that can't be packed again here";

/// Which of the tag's bones a BSP is of: the element's first word.
fn node_of(bsp: &Bsp) -> usize {
    usize::from(bsp.unknown_00 as u16)
}

/// The BSPs of one version, and the number of the first in the whole tag.
fn bsps_of(model: &Collision, region: usize, permutation: usize) -> Option<(usize, &[Bsp])> {
    let mut first = 0;
    for (r, one) in model.regions.iter().enumerate() {
        for (p, version) in one.permutations.iter().enumerate() {
            if (r, p) == (region, permutation) {
                return Some((first, &version.bsps));
            }
            first += version.bsps.len();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::fixtures;

    fn picks(of: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        of.iter().map(|(part, version)| ((*part).to_owned(), version.map(str::to_owned))).collect()
    }

    #[test]
    fn a_looks_versions_are_found_by_number_and_else_by_name() {
        let hlmt = json!({"regions": [
            {"name": "hull", "collision_region": 1, "permutations": [
                {"name": "base", "collision_permutation": 0},
                {"name": "minor", "collision_permutation": 0},
                {"name": "damaged", "collision_permutation": 2},
            ]},
            {"name": "glass", "collision_region": -1, "permutations": [{"name": "base", "collision_permutation": -1}]},
        ]});
        let worn = |of: &[(&str, Option<&str>)]| -> Vec<(usize, usize, String)> {
            worn_by(&hlmt, &picks(of), "collision").unwrap().into_iter().map(|w| (w.region, w.permutation, w.version)).collect()
        };
        assert_eq!(worn(&[("hull", Some("damaged")), ("glass", Some("base"))]), [(1, 2, "damaged".to_owned())]);
        assert_eq!(worn(&[("hull", None)]), []);
        assert!(worn_by(&json!({"regions": []}), &picks(&[("hull", Some("base"))]), "collision").is_none());

        let regions = [("glass".to_owned(), vec!["base".to_owned()]), ("hull".to_owned(), vec!["base".to_owned(), "damaged".to_owned()])];
        let named = worn_by_name(&regions, &picks(&[("hull", Some("damaged")), ("door", Some("base"))]));
        assert_eq!(named.iter().map(|w| (w.region, w.permutation)).collect::<Vec<_>>(), [(1, 1)]);
    }

    #[test]
    fn a_bone_without_a_skin_goes_to_the_nearest_over_it() {
        // root - arm - hand, root - leg.
        let parents = [-1, 0, 1, 0];
        let has = BTreeMap::from([(0, 4), (1, 5)]);
        assert_eq!([0, 1, 2, 3].map(|b| nearest(b, &parents, &has)), [Some(4), Some(5), Some(5), Some(4)]);
        assert_eq!(nearest(3, &parents, &BTreeMap::from([(1, 5)])), None);
        // A list that goes round ends.
        assert_eq!(nearest(0, &[1, 0], &BTreeMap::from([(7, 0)])), None);
    }

    #[test]
    fn what_most_of_a_skin_is_made_of_is_what_it_keeps() {
        assert_eq!(most_of([2, 1, 2]), (Some(2), true));
        assert_eq!(most_of([3, 1]), (Some(1), true));
        assert_eq!(most_of([0, 0]), (Some(0), false));
        assert_eq!(most_of([]), (None, false));
    }

    #[test]
    fn a_versions_skins_are_numbered_through_the_whole_tag() {
        let version = |n| tags::collision::Permutation { name: StringId(0), bsps: vec![Bsp::default(); n], bsp_physics_count: 0, bsp_physics: Vec::new() };
        let region = |of: &[usize]| tags::collision::Region { name: StringId(0), permutations: of.iter().map(|n| version(*n)).collect() };
        let model = Collision { reserved: [0; 5], materials: Vec::new(), regions: vec![region(&[2, 1]), region(&[3])], pathfinding_spheres: Vec::new(), nodes: Vec::new() };
        let found = |r, p| bsps_of(&model, r, p).map(|(first, bsps)| (first, bsps.len()));
        assert_eq!([found(0, 0), found(0, 1), found(1, 0), found(1, 1)], [Some((0, 2)), Some((2, 1)), Some((3, 3)), None]);
    }

    #[test]
    fn an_edge_two_faces_share_is_one_line() {
        assert_eq!(mesh_lines(&fixtures::cube(1.0)).len(), 12);
        let file = scenario_edit::fixture::collision_cube();
        assert_eq!(bsp_lines(&file).len(), file.edges.len());
    }
}
