//! The build (docs/apps/studio/blockout.md, "From brushes to a structure"):
//! the document's brushes to the faces drawn, their materials and the
//! level's collision. A pure function of the document and the starter set:
//! the same input gives the same bytes.
//!
//! 1. Each `structure` and `clip` brush is its definition's convex hulls
//!    placed in the world; each `cut` brush is subtracted from the solids
//!    laid before it ([`Convex::subtract`]); a `piece` brush is a crate and
//!    is not here.
//! 2. A face of a structure solid that lies inside another structure
//!    solid (every corner, a hair off the face) is not drawn; it stays in
//!    collision.
//! 3. The drawn faces are a one-bay stage mesh, lit by the layout's sun and
//!    sky fill (`content_kit::stage::light`), with the texture coordinates
//!    of the world position, so tiles run on across brushes.
//! 4. The collision is each solid compiled on its own and merged, one
//!    after another, into planes that part the solids
//!    (`collision_build::scaffold`) or into the first solid of a few: the
//!    level (`collision_build::merge`), so brushes that touch never give
//!    the compiler coplanar overlapping surfaces; each is checked with
//!    `collision_build::verify::check`.

use std::collections::BTreeMap;

use collision_build::scaffold::{Box3, scaffold};
use collision_build::{Polygon, verify};
use content_kit::stage::brushed::{Brushed, Lighting, Material};
use content_kit::stage::mesh::{Face, Mesh, Surface};
use forge_shapes::Shape;
use serde::Serialize;
use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::doc::{Brush, Document, Form, WATER_ROLE, role_name};
use crate::materials::{Resolved, Starter};
use crate::solid::{Convex, Placement, newell, scale, dot};
use crate::{Error, Result};

/// The build's version: part of its key. Bump it when the same document
/// would give other bytes.
pub const VERSION: u32 = 2;

/// How far off a face a point is tried for being buried, world units.
const OFFSET: f64 = 0.01;
/// How near a plane a point still counts inside.
const INSIDE: f64 = 1e-4;

/// What the build made and counted.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub version: u32,
    /// Brushes by form.
    pub structure_brushes: usize,
    pub clip_brushes: usize,
    pub cut_brushes: usize,
    pub piece_brushes: usize,
    /// Water surfaces: one flat face a water brush, no collision.
    pub water_brushes: usize,
    /// Convex solids after the cuts, drawn or not.
    pub solids: usize,
    /// Faces of the structure solids, and how many are not drawn for
    /// lying inside another solid.
    pub faces: usize,
    pub buried: usize,
    pub triangles: usize,
    pub collision_surfaces: usize,
    /// The materials, in index order: `dev`, or the shader's tag path.
    pub materials: Vec<String>,
    /// What `collision_build::verify::check` says of the merged level; empty when it passes.
    pub problems: Vec<String>,
}

/// Who a drawn face belongs to: the index into `doc.brushes` of the brush
/// that made it (a cut's cap is the cutter's) and the role its material is
/// chosen by (`floor`, `wall`, `ceiling`, `trim`). The concept passes read
/// it for their brush-ID buffer (docs/apps/studio/concepts.md, "Flow 2").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceOwner {
    pub brush: usize,
    pub role: &'static str,
}

/// What a document builds to.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub brushed: Brushed,
    pub report: Report,
    /// One per face of `brushed.mesh.faces`, in the same order.
    pub owners: Vec<FaceOwner>,
}

/// The brushes that are crates, as the starter map places them.
pub fn pieces(doc: &Document) -> Vec<&Brush> {
    doc.of_form(Form::Piece).collect()
}

/// A solid in the level.
struct Solid {
    convex: Convex,
    form: Form,
}

/// A face point's texture coordinates: its world position along the
/// face's dominant axis over `tile`, the material's repeat
/// (`Starter::repeat`), the second axis flipped.
pub(crate) fn texture_coordinates(p: [f32; 3], n: [f32; 3], tile: f64) -> [f32; 2] {
    let a = [n[0].abs(), n[1].abs(), n[2].abs()];
    let t = tile as f32;
    if a[2] >= a[0] && a[2] >= a[1] {
        [p[0] / t, -p[1] / t]
    } else if a[0] >= a[1] {
        [p[1] / t, -p[2] / t]
    } else {
        [p[0] / t, -p[2] / t]
    }
}

/// The material of a face of brush `b` looking along `n`: the brush's own
/// by role, else the level's, the ceiling then following the wall, else dev.
/// The look flow compares it before and after a patch
/// (docs/apps/studio/concepts.md, "Flow 3").
pub fn material_name(doc: &Document, b: &Brush, role: &str) -> String {
    let by = |m: &BTreeMap<String, String>, r: &str| m.get(r).cloned();
    by(&b.faces, role)
        .or_else(|| by(&doc.materials, role))
        .or_else(|| {
            (role == "ceiling")
                .then(|| by(&b.faces, "wall").or_else(|| by(&doc.materials, "wall")))
                .flatten()
        })
        .unwrap_or_else(|| "dev".to_owned())
}

/// The distinct materials, in first-use order.
#[derive(Default)]
struct Palette {
    names: Vec<String>,
    materials: Vec<Material>,
}

impl Palette {
    fn index(&mut self, starter: &Starter, name: &str) -> Result<u16> {
        let (shown, material) = match starter.resolve(name)? {
            Resolved::Dev => ("dev".to_owned(), Material::Stage(Surface::Ruler)),
            Resolved::Base(path) => (
                path.clone(),
                Material::Base(TagKey::new(map::FourCC(*b"shad"), path)),
            ),
        };
        // A shader named two ways is one material.
        if let Some(i) = self.names.iter().position(|n| *n == shown) {
            return Ok(i as u16);
        }
        self.names.push(shown);
        self.materials.push(material);
        Ok((self.names.len() - 1) as u16)
    }
}

/// The solids of the document, cuts applied.
fn solids(doc: &Document) -> Result<Vec<Solid>> {
    let mut out: Vec<Solid> = Vec::new();
    for (i, b) in doc.brushes.iter().enumerate() {
        if matches!(b.form, Form::Piece | Form::Water) {
            continue;
        }
        let def = b.def();
        let shape = def
            .generate()
            .map_err(|e| Error::Build(format!("brush {}: {e}", b.id)))?;
        let size = b.size.map(|u| f32::from(u) / 100.0);
        let place = Placement::new(b.at, size, b.yaw);
        let hulls: Vec<Convex> = shape
            .hulls
            .iter()
            .map(|h| Convex::from_hull(h, i, &place))
            .collect();
        if b.form == Form::Cut {
            for cutter in &hulls {
                let mut next = Vec::with_capacity(out.len());
                for s in out {
                    for piece in s.convex.subtract(cutter, i) {
                        next.push(Solid {
                            convex: piece,
                            form: s.form,
                        });
                    }
                }
                out = next;
            }
        } else {
            out.extend(hulls.into_iter().map(|convex| Solid { convex, form: b.form }));
        }
    }
    Ok(out)
}

/// The corners of a water brush's surface, counter-clockwise seen from
/// above: its bounds' plan turned by its yaw about the plan's middle, at the
/// height of the bounds' top.
pub fn water_ring(b: &Brush) -> [[f32; 3]; 4] {
    let [x, y, z] = b.bounds();
    let mid = [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0];
    let (s, c) = b.yaw.to_radians().sin_cos();
    let corner = |px: f32, py: f32| {
        let (dx, dy) = (px - mid[0], py - mid[1]);
        [mid[0] + c * dx - s * dy, mid[1] + s * dx + c * dy, z[1]]
    };
    [corner(x[0], y[0]), corner(x[1], y[0]), corner(x[1], y[1]), corner(x[0], y[1])]
}

/// Whether a face lies inside one of the other structure solids.
fn buried(all: &[Solid], me: usize, ring: &[[f64; 3]], n: [f64; 3]) -> bool {
    let off = scale(n, OFFSET);
    all.iter().enumerate().any(|(j, s)| {
        j != me
            && s.form == Form::Structure
            && ring.iter().all(|p| {
                let q = [p[0] + off[0], p[1] + off[1], p[2] + off[2]];
                s.convex.contains(q, INSIDE)
            })
    })
}

fn narrow(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

/// One face of a live instance: its ring, wound counter-clockwise seen
/// from outside, and the material it takes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InstanceFace {
    pub ring: Vec<[f32; 3]>,
    pub normal: [f32; 3],
    pub material: String,
}

/// One convex piece of a live instance: its faces and its planes
/// (`[nx, ny, nz, d]`, `n . p = d` on the plane, outward), which are its
/// collision.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InstanceHull {
    pub faces: Vec<InstanceFace>,
    pub planes: Vec<[f32; 4]>,
}

/// One structure brush as the paired game draws and collides with it
/// before the structure is built again (docs/apps/studio/blockout.md, "Into
/// the running game"): its convex hulls placed in the world, no cut
/// applied. The same brush gives the same instance.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Instance {
    pub id: String,
    pub hulls: Vec<InstanceHull>,
}

/// The instance of structure brush `id` of `doc`.
pub fn instance(doc: &Document, id: &str) -> Result<Instance> {
    let b = doc
        .brush(id)
        .ok_or_else(|| Error::Build(format!("brush {id}: not in the document")))?;
    if b.form != Form::Structure {
        return Err(Error::Build(format!(
            "brush {id}: only a structure brush is an instance, this one is a {}",
            b.form.name()
        )));
    }
    let shape = b
        .def()
        .generate()
        .map_err(|e| Error::Build(format!("brush {id}: {e}")))?;
    let size = b.size.map(|u| f32::from(u) / 100.0);
    let place = Placement::new(b.at, size, b.yaw);
    let mut hulls = Vec::new();
    for h in &shape.hulls {
        let convex = Convex::from_hull(h, 0, &place);
        let mut faces = Vec::new();
        for f in &convex.faces {
            let Some(n) = f.normal() else { continue };
            let normal = [n[0] as f32, n[1] as f32, n[2] as f32];
            faces.push(InstanceFace {
                ring: f.ring.iter().map(|p| narrow(*p)).collect(),
                normal,
                material: material_name(doc, b, role_name(normal)),
            });
        }
        let planes = convex
            .planes()
            .into_iter()
            .map(|(n, d)| [n[0] as f32, n[1] as f32, n[2] as f32, d as f32])
            .collect();
        hulls.push(InstanceHull { faces, planes });
    }
    Ok(Instance { id: b.id.clone(), hulls })
}

/// Builds `doc` (module docs). A document with no structure or clip brush
/// builds nothing and is refused.
pub fn build(doc: &Document, starter: &Starter) -> Result<Built> {
    doc.check()?;
    let all = solids(doc)?;
    if all.is_empty() {
        return Err(Error::Build(
            "no structure or clip brush is left to build".into(),
        ));
    }
    let mut palette = Palette::default();
    // Dev is material 0 whatever the faces use, so a level that names no
    // material still has the grid to fall back on.
    palette.index(starter, "dev")?;

    let mut faces: Vec<Face> = Vec::new();
    let mut material: Vec<u16> = Vec::new();
    let mut owners: Vec<FaceOwner> = Vec::new();
    // Polygons per solid, in order, for the level.
    let mut per_solid: Vec<(usize, Vec<Polygon>)> = Vec::new();
    let (mut total, mut hidden) = (0usize, 0usize);
    for (si, s) in all.iter().enumerate() {
        let mut polys = Vec::new();
        for f in &s.convex.faces {
            let Some(n) = f.normal() else { continue };
            let owner = &doc.brushes[f.owner];
            let nf = [n[0] as f32, n[1] as f32, n[2] as f32];
            let role = role_name(nf);
            let name = material_name(doc, owner, role);
            let m = palette.index(starter, &name)?;
            let tile = starter.repeat(&name);
            let ring: Vec<[f32; 3]> = f.ring.iter().map(|p| narrow(*p)).collect();
            polys.push(Polygon::new(ring.clone(), m));
            if s.form != Form::Structure {
                continue;
            }
            total += 1;
            if buried(&all, si, &f.ring, n) {
                hidden += 1;
                continue;
            }
            let normal = {
                let w = newell(&f.ring);
                let l = dot(w, w).sqrt();
                [(w[0] / l) as f32, (w[1] / l) as f32, (w[2] / l) as f32]
            };
            let uvs = ring.iter().map(|p| texture_coordinates(*p, normal, tile)).collect();
            faces.push(Face {
                points: ring,
                uvs,
                normal,
                surface: Surface::Ruler,
                bay: 0,
            });
            material.push(m);
            owners.push(FaceOwner { brush: f.owner, role });
        }
        per_solid.push((si, polys));
    }
    if faces.is_empty() {
        return Err(Error::Build(
            "every face is inside another: nothing is left to draw (clip brushes alone are not a structure)".into(),
        ));
    }

    // The water brushes: each a flat face drawn from above and from below,
    // with the look its brush names. No collision, so nothing here is a
    // solid and nothing above counts it among the drawn faces' burials.
    for (i, b) in doc.brushes.iter().enumerate().filter(|(_, b)| b.form == Form::Water) {
        let name = material_name(doc, b, WATER_ROLE);
        let m = palette.index(starter, &name)?;
        let tile = starter.repeat(&name);
        let top = water_ring(b);
        let up: Vec<[f32; 3]> = top.to_vec();
        let down: Vec<[f32; 3]> = top.iter().rev().copied().collect();
        for (ring, normal) in [(up, [0.0, 0.0, 1.0]), (down, [0.0, 0.0, -1.0])] {
            let uvs = ring.iter().map(|p| texture_coordinates(*p, normal, tile)).collect();
            faces.push(Face { points: ring, uvs, normal, surface: Surface::Ruler, bay: 0 });
            material.push(m);
            owners.push(FaceOwner { brush: i, role: WATER_ROLE });
        }
    }

    // The level: each solid compiled and merged into the space the planes
    // between them part, or into the first when they are few.
    let count = palette.materials.len();
    let boxes: Vec<Box3> = per_solid.iter().map(|(_, polys)| box_of(polys)).collect();
    let mut level: Option<Bsp> = scaffold(&boxes);
    for (si, polys) in &per_solid {
        let id = brush_of(doc, &all[*si]);
        let compiled = collision_build::build(polys)
            .map_err(|e| Error::Build(format!("brush {id}: collision does not compile: {e}")))?;
        let problems = verify::check(&compiled.bsp, count);
        if !problems.is_empty() {
            return Err(Error::Build(format!(
                "brush {id}: collision fails its check: {}",
                problems.join("; ")
            )));
        }
        match level.as_mut() {
            None => level = Some(compiled.bsp),
            Some(l) => {
                collision_build::merge::merge(l, &compiled.bsp)
                    .map_err(|e| Error::Build(format!("brush {id}: merging its collision: {e}")))?;
            }
        }
    }
    let level = level.ok_or_else(|| Error::Build("no collision".into()))?;
    if let Some(deep) = collision_build::too_deep(&level) {
        return Err(Error::Build(deep.to_string()));
    }
    // Each merge leaves path-clean references, so the full check holds.
    let problems = verify::check(&level, count);

    let triangles = faces.iter().map(|f| f.points.len().saturating_sub(2)).sum();
    let report = Report {
        version: VERSION,
        structure_brushes: doc.of_form(Form::Structure).count(),
        clip_brushes: doc.of_form(Form::Clip).count(),
        cut_brushes: doc.of_form(Form::Cut).count(),
        piece_brushes: doc.of_form(Form::Piece).count(),
        water_brushes: doc.of_form(Form::Water).count(),
        solids: all.len(),
        faces: total,
        buried: hidden,
        triangles,
        collision_surfaces: level.surfaces.len(),
        materials: palette.names.clone(),
        problems,
    };
    let brushed = Brushed {
        mesh: Mesh { faces },
        material,
        materials: palette.materials,
        props: Vec::new(),
        normals: Vec::new(),
        collision: level,
        placed: Vec::new(),
        zones: None,
        lighting: Lighting::Quick,
        chart: None,
    };
    Ok(Built { brushed, report, owners })
}

/// The least and the greatest corner of a solid's faces.
fn box_of(polygons: &[Polygon]) -> Box3 {
    let mut out = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    for p in polygons.iter().flat_map(|p| &p.points) {
        for k in 0..3 {
            out[0][k] = out[0][k].min(p[k]);
            out[1][k] = out[1][k].max(p[k]);
        }
    }
    out
}

/// The id of the brush a solid's first face belongs to.
fn brush_of(doc: &Document, s: &Solid) -> String {
    s.convex
        .faces
        .first()
        .map_or_else(|| "?".to_owned(), |f| doc.brushes[f.owner].id.clone())
}

/// The shapes a brush can be, for a message.
pub fn shape_names() -> String {
    Shape::ALL
        .iter()
        .map(|s| s.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A key over the document and the build's version: the same input, the
/// same key (the derived map's build key takes it).
pub fn key(doc: &Document) -> Result<String> {
    let text = doc.to_yaml()?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in VERSION.to_le_bytes().iter().chain(text.as_bytes()) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(format!("{h:016x}"))
}
