//! What becomes of a structure's plants (docs/games/h3/plants.md, "The two
//! ways").
//!
//! | A set | Goes | Seen to |
//! |---|---|---|
//! | gone within [`CACHE_REACH`] in Halo 3 | Halo 2's decorator cache | 8, 16 or 24 units |
//! | seen further, or hanging on a wall | the cluster's own geometry, while [`BAKED_TRIANGLES`] last | any distance |
//!
//! [`crate::structure::convert`] and [`crate::lighting::convert`] each ask
//! [`read`], which answers the same for the same structure: the one draws
//! the baked plants, the other holds their light as one more page, a texel a
//! plant.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use h1_convert::structure as h1s;
use h3_map::resource::MapSet;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use h3_tags::shader::Family;
use level_packs::lightmap_bundle::{ShLevel, ShPage, f16_pack};
use map::TagId;
use map::build::{Block, FixupKind, TagSet};
use tags::decorators::{Lit, Plant, PlantGrid, RAW_ALIGN};

use super::{GROUP, Group, Look, Packed, Set, Shape};
use crate::shader::{Chart, Params, Stored, chart_key};
use crate::structure::{Material, to_h1};
use crate::{Result, invalid};

type V3 = [f32; 3];

/// The furthest Halo 2 draws a plant of its cache, in world units.
pub const CACHE_REACH: f32 = 24.0;
/// The most triangles a structure's baked plants add to it.
pub const BAKED_TRIANGLES: usize = 250_000;
/// The most sets a level's list holds: a plant names its set in 7 bits.
pub const MOST_SETS: usize = 128;
/// The sizes a plant of the cache may have: a sixteenth of the way between
/// them a step. No plant of the disc is outside them.
pub const SIZES: [f32; 2] = [0.15, 1.0];
/// A set whose plants point less upwards than this hangs on walls.
const UPRIGHT: f32 = 0.5;
/// The coefficient of a flat light in a page: `L00` times this is the light
/// a surface takes of it (`0.886227 / pi`).
const FLAT: f32 = 0.282_094_8;
/// The albedo the cache's light is matched to Halo 3's at.
const ALBEDO: f32 = 0.2;
/// Halo 3's scale from stops to its frame.
const FRAME: f32 = 0.669_43;

/// One plant of a structure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placed {
    pub cluster: u16,
    pub kind: u8,
    pub position: V3,
    /// A unit quaternion, `i, j, k, w`.
    pub turn: [f32; 4],
    pub size: f32,
    /// How far it moves, or under [`Look::Sun`] how much sun it takes.
    pub motion: f32,
    /// Before the view's exposure.
    pub light: V3,
}

impl Placed {
    /// `None` for a plant of no size.
    pub fn of(group: &Group, p: &Packed) -> Option<Self> {
        let size = p.scale();
        if size < 1e-4 {
            return None;
        }
        Some(Self {
            cluster: group.cluster as u16,
            kind: p.kind,
            position: std::array::from_fn(|k| group.least[k] + f32::from(p.place[k]) * group.step[k]),
            turn: p.quaternion().map(|v| v / size.sqrt()),
            size,
            motion: f32::from(p.motion) / 255.0,
            light: p.light(),
        })
    }

    /// `v` as the plant turns it.
    pub fn rotate(&self, v: V3) -> V3 {
        let [x, y, z, w] = self.turn;
        let q = [x, y, z];
        let t = cross(q, v).map(|c| 2.0 * c);
        let u = cross(q, t);
        std::array::from_fn(|k| v[k] + w * t[k] + u[k])
    }

    pub fn point(&self, v: V3) -> V3 {
        let r = self.rotate(v);
        std::array::from_fn(|k| self.position[k] + self.size * r[k])
    }

    pub fn up(&self) -> V3 {
        self.rotate([0.0, 0.0, 1.0])
    }
}

/// The sun a structure's sky has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    /// Towards it, a unit.
    pub direction: V3,
    /// What a surface that faces it gives back when white.
    pub colour: V3,
}

/// A set as one structure uses it.
#[derive(Debug, Clone, PartialEq)]
pub struct Planted {
    /// Its place in the level's list ([`super::all`]).
    pub place: usize,
    pub set: Set,
    pub shapes: Vec<Shape>,
    pub plants: Vec<Placed>,
    /// Drawn as the structure's own geometry.
    pub is_baked: bool,
}

impl Planted {
    fn triangles(&self) -> usize {
        self.plants.iter().map(|p| self.shapes[usize::from(p.kind)].triangles.len()).sum()
    }

    /// How far up its plants point, all told: 0 for a wall's.
    fn upright(&self) -> f32 {
        self.plants.iter().map(|p| p.up()[2].abs()).sum::<f32>() / self.plants.len().max(1) as f32
    }

    /// The light plant `p` shows, one value for the whole of it.
    pub fn light(&self, p: &Placed, sun: Option<&Sun>) -> V3 {
        let shape = &self.shapes[usize::from(p.kind)];
        let mean = |of: &dyn Fn(&crate::geometry::Vertex) -> f32| -> f32 {
            shape.vertices.iter().map(of).sum::<f32>() / shape.vertices.len().max(1) as f32
        };
        match (self.set.look, sun) {
            // Lit by where it is about the plant's middle.
            (Look::Shaded, sun) => {
                let facing = sun.map_or(0.25, |s| mean(&|v| dot(unit(p.rotate(v.position)), s.direction).max(0.0)));
                let [dark, bright] = self.set.shade;
                p.light.map(|l| l * (facing * bright + dark))
            }
            (Look::Sun, Some(s)) => {
                let [a, b, c] = self.set.lobe;
                let lobe = mean(&|v| {
                    let cosine = dot(unit(p.rotate(v.normal)), s.direction);
                    ((cosine * a + b) * cosine + c).clamp(0.0, 1.0)
                });
                std::array::from_fn(|k| p.light[k] + p.motion * lobe * s.colour[k])
            }
            _ => p.light,
        }
    }
}

/// The plants of one structure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Field {
    pub sets: Vec<Planted>,
    /// What is not carried, with how many plants it is about.
    pub losses: BTreeMap<String, usize>,
    pub notes: Vec<String>,
}

/// Reads the plants of the structure `id`.
pub fn read<R: Read + Seek>(maps: &mut MapSet<R>, id: H3Id, sbsp: &Struct) -> Result<Field> {
    let groups = super::groups(sbsp)?;
    let mut out = Field::default();
    if groups.is_empty() {
        return Ok(out);
    }
    let sets = super::sets(sbsp)?;
    let level = super::all(&maps.main);
    let buffers = super::buffers(maps, id, sbsp)?;
    let mut by_set: BTreeMap<usize, Vec<Placed>> = BTreeMap::new();
    for g in &groups {
        let bytes = super::instances(&buffers, g)?;
        let placed: Vec<_> = super::packed(bytes).filter_map(|p| Placed::of(g, &p)).collect();
        if placed.len() < g.count {
            *out.losses.entry("a plant of no size (by design: nothing of it is seen)".into()).or_default() += g.count - placed.len();
        }
        by_set.entry(g.set).or_default().extend(placed);
    }
    for (index, mut plants) in by_set {
        let count = plants.len();
        let Some(set) = sets.get(index).copied().flatten() else {
            *out.losses.entry(format!("plants of set {index}, which names no tag")).or_default() += count;
            continue;
        };
        let place = level.iter().position(|id| *id == set).filter(|p| *p < MOST_SETS);
        let name = maps.main.tag_name(set).unwrap_or("?").to_owned();
        let Some(place) = place else {
            *out.losses.entry(format!("{name}: past the {MOST_SETS} sets a level's list holds")).or_default() += count;
            continue;
        };
        let read = super::set(&mut maps.main, set).and_then(|s| Ok((super::source(maps, s.model)?.shapes()?, s)));
        let (shapes, set) = match read {
            Ok(read) => read,
            Err(e) if is_blank(&e) => {
                out.notes.push(format!("{name}: its model is blank on the disc, so Halo 3 draws none of its {count} plants"));
                continue;
            }
            Err(e) => {
                *out.losses.entry(format!("{name}: {e}")).or_default() += count;
                continue;
            }
        };
        plants.retain(|p| usize::from(p.kind) < shapes.len());
        if plants.len() < count {
            *out.losses.entry(format!("{name}: a kind past its {}", shapes.len())).or_default() += count - plants.len();
        }
        if !plants.is_empty() {
            out.sets.push(Planted { place, set, shapes, plants, is_baked: false });
        }
    }
    out.choose();
    Ok(out)
}

/// What the plants of a set lose to Halo 2's limits, every one still drawn.
const SHORT: &str = "seen to";
const STILL: &str = "stands still in the wind";

/// Whether `loss` is of plants that are drawn all the same.
pub fn is_drawn(loss: &str) -> bool {
    [SHORT, STILL].iter().any(|what| loss.contains(&format!(": {what}")))
}

/// Whether a set did not read because the disc holds no geometry for it.
pub fn is_blank(e: &crate::Error) -> bool {
    e.to_string().contains(crate::model::BLANK)
}

/// What [`bakes`] weighs of a set.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wish {
    /// Where Halo 3 stops drawing it.
    end: f32,
    is_on_walls: bool,
    triangles: usize,
}

/// Which sets are baked: those seen furthest first, then those on walls, the
/// cheapest first, each whole while the budget lasts.
fn bakes(sets: &[Wish]) -> Vec<bool> {
    let is_far = |w: &Wish| w.end > CACHE_REACH;
    let mut order: Vec<usize> = (0..sets.len()).filter(|&i| is_far(&sets[i]) || sets[i].is_on_walls).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&sets[a], &sets[b]);
        let by_reach = if is_far(a) && is_far(b) { b.end.total_cmp(&a.end) } else { is_far(b).cmp(&is_far(a)) };
        by_reach.then(a.triangles.cmp(&b.triangles))
    });
    let mut out = vec![false; sets.len()];
    let mut left = BAKED_TRIANGLES;
    for i in order {
        if sets[i].triangles <= left {
            left -= sets[i].triangles;
            out[i] = true;
        }
    }
    out
}

impl Field {
    /// Which way each set goes, with what that loses named.
    fn choose(&mut self) {
        let wishes: Vec<_> = self.sets.iter().map(|s| Wish {
            end: s.set.fade[1],
            is_on_walls: s.set.hangs || s.upright() < UPRIGHT,
            triangles: s.triangles(),
        }).collect();
        for ((s, wish), is_baked) in self.sets.iter_mut().zip(&wishes).zip(bakes(&wishes)) {
            s.is_baked = is_baked;
            let (path, count) = (&s.set.path, s.plants.len());
            if is_baked {
                self.notes.push(format!("{path}: {count} plants in the structure's own geometry, {} triangles", wish.triangles));
            }
            if !is_baked && wish.end > CACHE_REACH {
                *self.losses.entry(format!(
                    "{path}: {SHORT} {CACHE_REACH} units and not {}: its {} triangles are past the {BAKED_TRIANGLES} a structure takes",
                    wish.end, wish.triangles
                )).or_default() += count;
            }
            if matches!(s.set.look, Look::Wind | Look::Wavy) {
                *self.losses.entry(format!("{path}: {STILL}")).or_default() += count;
            }
        }
    }

    /// The baked plants with their sets, in the order of the page's texels.
    fn baked(&self) -> impl Iterator<Item = (&Planted, &Placed)> {
        self.sets.iter().filter(|s| s.is_baked).flat_map(|s| s.plants.iter().map(move |p| (s, p)))
    }

    /// The side of the page the baked plants' light is in; `None` with none.
    fn side(&self) -> Option<u32> {
        let count = self.baked().count() as u32;
        (count > 0).then(|| (1..).map(|n| 4u32 << n).find(|side| side * side >= count).expect("a side"))
    }

    /// The baked plants' light as page `index` of the structure's: a texel a
    /// plant, the same whichever way a surface faces.
    pub fn page(&self, index: u32, sun: Option<&Sun>) -> Option<ShPage> {
        let side = self.side()?;
        let mut flat = vec![[0.0f32; 4].map(f16_pack); (side * side) as usize];
        for (texel, (s, p)) in flat.iter_mut().zip(self.baked()) {
            let [r, g, b] = s.light(p, sun).map(|l| l / FLAT);
            *texel = [r, g, b, 0.0].map(f16_pack);
        }
        let none = vec![[0.0f32; 4].map(f16_pack); flat.len()];
        let level = ShLevel { sh: [flat, none.clone(), none.clone(), none] };
        Some(ShPage { index, width: side, height: side, mips: vec![level] })
    }

    /// The baked plants as meshes of `materials`, one a set and cluster, lit
    /// from `page` ([`Self::page`]). `is_flipped` turns their triangles.
    pub fn meshes(&self, page: u32, prefix: &str, is_flipped: bool, materials: &mut Vec<Material>) -> Result<Vec<(u16, h1s::Mesh)>> {
        let Some(side) = self.side() else { return Ok(Vec::new()) };
        let texel = |i: usize| [i as u32 % side, i as u32 / side].map(|v| (v as f32 + 0.5) / side as f32);
        let mut out = Vec::new();
        let mut next = 0;
        for s in self.sets.iter().filter(|s| s.is_baked) {
            let chart = Chart::Page(page);
            let material = u16::try_from(materials.len()).map_err(|_| invalid("over 65535 materials"))?;
            let key = chart_key(prefix, &s.set.path, chart);
            materials.push(Material {
                key: key.clone(),
                group: FourCc::new(GROUP).expect("fourcc"),
                part_kind: h1s::PART_KIND,
                path: s.set.path.clone(),
                native: Ok(Family::Standard),
                chart,
            });
            let mut by_cluster: BTreeMap<u16, h1s::Mesh> = BTreeMap::new();
            for p in &s.plants {
                let mesh = by_cluster.entry(p.cluster).or_insert_with(|| h1s::Mesh {
                    shader: key.path.clone(),
                    page: None,
                    cluster: p.cluster,
                    vertices: Vec::new(),
                    triangles: Vec::new(),
                });
                let first = mesh.vertices.len() as u32;
                let shape = &s.shapes[usize::from(p.kind)];
                let light = Some(texel(next));
                mesh.vertices.extend(shape.vertices.iter().map(|v| to_h1(&stood(p, v, light), None)));
                mesh.triangles.extend(shape.triangles.iter().map(|t| {
                    let [a, b, c] = t.map(|i| first + u32::from(i));
                    if is_flipped { [a, c, b] } else { [a, b, c] }
                }));
                next += 1;
            }
            out.extend(by_cluster.into_values().map(|mesh| (material, mesh)));
        }
        Ok(out)
    }

    /// The other plants as the cache takes them, `exposure` being what the
    /// level's camera multiplies light by ([`exposure`]).
    pub fn report(self, exposure: f32, sun: Option<&Sun>) -> Report {
        let mut out = Report { listed: self.sets.iter().map(|s| s.plants.len()).sum(), ..Report::default() };
        for s in &self.sets {
            if s.is_baked {
                out.baked += s.plants.len();
                out.triangles += s.triangles();
                continue;
            }
            let plants = s.plants.iter().map(|p| cached(p, s.light(p, sun), exposure)).collect();
            out.cached.push(Cached { place: s.place as i8, kinds: s.shapes.len(), plants });
        }
        (out.losses, out.notes) = (self.losses, self.notes);
        out.settle();
        out
    }
}

/// Vertex `v` of a kind where plant `p` has it.
fn stood(p: &Placed, v: &crate::geometry::Vertex, light: Option<[f32; 2]>) -> crate::geometry::Vertex {
    let normal = unit(p.rotate(v.normal));
    let tangent = unit(perpendicular(normal));
    crate::geometry::Vertex {
        position: p.point(v.position),
        texcoord: v.texcoord,
        normal,
        tangent,
        binormal: cross(normal, tangent),
        lightmap: light,
        ..crate::geometry::Vertex::default()
    }
}

/// `p` for the cache of [`tags::decorators`].
fn cached(p: &Placed, light: V3, exposure: f32) -> Plant {
    let up = p.up();
    let [r, g, b] = light.map(|l| lit_byte(l * exposure));
    Plant {
        position: p.position,
        up,
        turn: turn_about(up, p.rotate([1.0, 0.0, 0.0])),
        size: (p.size - SIZES[0]) / (SIZES[1] - SIZES[0]),
        tint: 0.0,
        class: Some(0),
        variant: Some(p.kind),
        cluster: p.cluster as i16,
        lit: Some(Lit { ground: 0x00ff_ffff, light: r << 16 | g << 8 | b, fade: 1.0 }),
    }
}

/// The byte of Halo 2's instance light that shows an exposed light as Halo
/// 3's frame does. Halo 2 draws `texel * 2 * byte / 255`, both ends in the
/// frame's gamma; Halo 3 draws the root of its tone curve, `1.5 x - 0.5 x^3`
/// of the lit colour. The two are one at [`ALBEDO`].
fn lit_byte(exposed: f32) -> u32 {
    let x = (exposed.max(0.0) * ALBEDO).min(1.0);
    let screen = (x * (1.5 - 0.5 * x * x)).sqrt();
    (screen / ALBEDO.sqrt() * 0.5 * 255.0).round().min(255.0) as u32
}

/// What a camera of `stops` multiplies light by before the frame.
pub fn exposure(camera: Option<&level_packs::lightmap_bundle::Exposure>) -> f32 {
    let stops = camera.map_or(0.0, |e| match e.auto {
        // It moves between the two with what is seen.
        true => (e.minimum + e.maximum) / 2.0,
        false => e.exposure.clamp(e.minimum.min(e.maximum), e.maximum.max(e.minimum)),
    });
    FRAME * stops.exp2()
}

/// The turn that brings a plant's own forward to `forward`: Halo 2 turns
/// from an axis square to the up it reads back from its instance, 4 bits an
/// axis (`scene_extract::layout::decorators::basis`).
fn turn_about(up: V3, forward: V3) -> f32 {
    let up = up.map(|v| ((v + 1.0) * 7.5).round() / 7.5 - 1.0);
    let ahead = perpendicular(up);
    let left = cross(up, ahead);
    let part = |axis: V3| dot(forward, axis) / dot(axis, axis);
    part(left).atan2(part(ahead))
}

/// Halo 2's axis square to `v`, not a unit
/// (`scene_extract::layout::decorators::perpendicular`).
fn perpendicular(v: V3) -> V3 {
    let [x, y, z] = v.map(f32::abs);
    if y >= x && z >= x {
        return [0.0, v[2], -v[1]];
    }
    if z >= y {
        return [-v[2], 0.0, v[0]];
    }
    [v[1], -v[0], 0.0]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `v` as a unit, or straight up for one of no length.
fn unit(v: V3) -> V3 {
    let long = dot(v, v).sqrt();
    if long < 1e-6 {
        return [0.0, 0.0, 1.0];
    }
    v.map(|c| c / long)
}

/// The plants of one set for the decorator cache.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cached {
    /// The set's place in the level's list.
    pub place: i8,
    pub kinds: usize,
    pub plants: Vec<Plant>,
}

/// What a structure's plants became.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub cached: Vec<Cached>,
    pub listed: usize,
    /// Plants in the structure's own geometry, and their triangles.
    pub baked: usize,
    pub triangles: usize,
    pub losses: BTreeMap<String, usize>,
    pub notes: Vec<String>,
}

impl Report {
    /// A structure whose plants did not read.
    pub fn lost(why: &crate::Error) -> Self {
        Self { losses: BTreeMap::from([(format!("no plant read: {why}"), 1)]), ..Self::default() }
    }

    /// Plants in the cache.
    pub fn cached(&self) -> usize {
        self.cached.iter().map(|c| c.plants.len()).sum()
    }

    /// Joins the plants of `other`, whose clusters are numbered after these.
    pub fn join(&mut self, other: Self) {
        for mut c in other.cached {
            match self.cached.iter_mut().find(|own| own.place == c.place) {
                Some(own) => own.plants.append(&mut c.plants),
                None => self.cached.push(c),
            }
        }
        for (why, n) in other.losses {
            *self.losses.entry(why).or_default() += n;
        }
        self.listed += other.listed;
        self.baked += other.baked;
        self.triangles += other.triangles;
        self.notes.extend(other.notes);
        self.settle();
    }

    /// Leaves out each set the cache refuses, as a loss.
    fn settle(&mut self) {
        let Some(mut grid) = self.empty() else { return };
        let losses = &mut self.losses;
        self.cached.retain(|c| {
            let Err(e) = lay(&mut grid, c) else { return true };
            *losses.entry(format!("set {}: {e}", c.place)).or_default() += c.plants.len();
            false
        });
    }

    /// A cache with nothing in it, about the middle of the plants; `None`
    /// with none.
    fn empty(&self) -> Option<PlantGrid> {
        let mut range = [[f32::MAX; 3], [f32::MIN; 3]];
        for p in self.cached.iter().flat_map(|c| &c.plants) {
            for (k, v) in p.position.into_iter().enumerate() {
                range[0][k] = range[0][k].min(v);
                range[1][k] = range[1][k].max(v);
            }
        }
        (range[0][0] <= range[1][0]).then(|| PlantGrid::empty(std::array::from_fn(|k| (range[0][k] + range[1][k]) / 2.0)))
    }

    /// The decorator cache of the plants, `None` with none.
    pub fn grid(&self) -> Result<Option<PlantGrid>> {
        let Some(mut grid) = self.empty() else { return Ok(None) };
        for c in &self.cached {
            lay(&mut grid, c).map_err(|e| invalid(format!("plants: {e}")))?;
        }
        Ok(Some(grid))
    }

    /// The cache as the block a structure's root holds at
    /// [`tags::decorators::CACHE_BLOCK`], owned by the tag `owner`. Its raw
    /// blocks are added to `set`.
    pub fn block(&self, owner: TagId, set: &mut TagSet) -> Result<Option<Block>> {
        let Some(grid) = self.grid()? else { return Ok(None) };
        let mut head = grid
            .block(TagId(0), &mut |bytes| set.add_raw(bytes, RAW_ALIGN))
            .map_err(|e| invalid(format!("plants: {e}")))?;
        // Each record's owner, by name so that a build gives it the
        // structure's own datum.
        for f in head.fixups.iter_mut().filter(|f| f.offset == RECORDS) {
            let FixupKind::Block { count, child } = &mut f.kind else { continue };
            for i in 0..*count {
                child.fixup(i * RECORD + RECORD_OWNER, FixupKind::TagId(owner));
            }
        }
        Ok(Some(head))
    }
}

/// The records of the cache's element, and the owner of each.
const RECORDS: u32 = 0x10;
const RECORD: u32 = 0x2c;
const RECORD_OWNER: u32 = 0x18;

fn lay(grid: &mut PlantGrid, c: &Cached) -> tags::Result<()> {
    grid.add(c.place, &super::tags::look(c.kinds), &c.plants, &mut NoRaw)
}

/// A new cache reads nothing back.
struct NoRaw;

impl tags::geometry::RawSource for NoRaw {
    fn read_raw(&mut self, _: map::RawPointer, _: u32) -> tags::Result<Vec<u8>> {
        Err(tags::Error::Invalid("a new decorator cache has no raw block to read"))
    }
}

/// The material of a set drawn as a structure's geometry: its texture, cut
/// out by its alpha, lit by `chart`.
pub fn stored<R: Read + Seek>(maps: &H3Map<R>, set: &Set, chart: Chart) -> Result<Stored> {
    let texture = set.texture.and_then(|t| maps.tag_name(t)).ok_or_else(|| invalid(format!("{}: names no texture", set.path)))?;
    let map = |name: &str| (name.to_owned(), Some(texture.to_owned()), None);
    let params = Params { textures: vec![map("base_map"), map("alpha_test_map")], ..Params::default() };
    let picks = [("albedo", "default"), ("alpha_test", "simple")].map(|(c, o)| (c.to_owned(), o.to_owned()));
    Ok(crate::shader::stored(Family::Standard, &picks, &params, chart))
}

/// The set of `path` in the map, case folded.
pub fn find<R: Read + Seek>(maps: &H3Map<R>, path: &str) -> Option<H3Id> {
    super::all(maps).into_iter().find(|&id| maps.tag_name(id).is_some_and(|n| n.eq_ignore_ascii_case(path)))
}

/// The path and material of every set of the map: a structure may draw any
/// as its own geometry.
pub fn methods<R: Read + Seek>(maps: &mut MapSet<R>) -> Result<Vec<(String, Stored)>> {
    let mut out = Vec::new();
    for id in super::all(&maps.main) {
        let Ok(set) = super::set(&mut maps.main, id) else { continue };
        let Ok(stored) = stored(&maps.main, &set, Chart::None) else { continue };
        out.push((set.path, stored));
    }
    Ok(out)
}

/// The sun and exposure structure `bsp` of the scenario `scnr` is lit by.
pub fn light<R: Read + Seek>(maps: &mut MapSet<R>, scnr: &Struct, bsp: usize) -> Result<(Option<Sun>, f32)> {
    let sun = crate::lighting::sky_sun(maps, scnr, bsp)?.ok().map(|s| Sun {
        direction: s.direction,
        colour: s.colour.map(|c| c / std::f32::consts::PI),
    });
    let camera = scnr.tag_ref("camera_effects").map(|r| r.datum).filter(|d| !d.is_none());
    let Some(camera) = camera else { return Ok((sun, exposure(None))) };
    let globals = crate::lighting::globals_camera(maps)?;
    let camera = crate::lighting::exposure(&maps.main.read_typed(camera)?.root, globals.as_ref().map(|t| &t.root))?;
    Ok((sun, exposure(camera.as_ref())))
}

/// How many pages of its own the lighting element `lit` has: the baked
/// plants' comes after them.
pub fn pages<R: Read + Seek>(maps: &mut MapSet<R>, lit: &Struct) -> Result<u32> {
    let probes = lit.tag_ref("lightprobe_texture_reference").ok_or_else(|| invalid("lightmap_bsp_s has no lightprobe_texture_reference"))?.datum;
    let tag = maps.main.read_typed(probes)?;
    Ok(h3_map::bitmap::Bitmap::read(&tag)?.images.len() as u32)
}

#[cfg(test)]
#[path = "field_tests.rs"]
mod tests;
