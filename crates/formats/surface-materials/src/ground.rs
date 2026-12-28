//! What a listed ground material (`crate::sources`) looks like, read
//! from the level that has it.
//!
//! A level's ground is one picture laid once over all of it, times pictures
//! that repeat many times over ([`Mix`]). Where the first lies belongs to
//! that level alone, so it cannot be laid on other ground as it is. What can
//! is a square of it, [`TILE`] units across:
//!
//! ```text
//! the level's own faces with the shader ──> Laid   how far one turn of the
//!                                             │    first picture reaches, and
//!                                             │    which of it is on the land
//! the shader's pictures and their repeats     │
//!        └──────────────┬────────────────────┘
//!                       ▼
//!   tile(): a stretch of the first picture where the wanted kind shows and
//!   the colour is the level's usual one, closed so that it repeats, times
//!   the small ones at the size they have on the level
//! ```
//!
//! No size here is chosen by eye: [`laid`] measures each on the level.

use std::io::{Read, Seek};

pub use crate::sources::{PREFIX, Part, Source, source};
use map::{Map, TagId};
use tags::geometry::{RawSource, TagView};
use tags::structure::{StructureRender, scenario_bsp_ids};

use crate::{Error, Result};

/// The world units a [`tile`] is across: some 49 metres, so its first
/// picture's own changes show and its repeat is far apart.
pub const TILE: f32 = 16.0;
/// What the name of every shader starts with that a build makes for the
/// ground of the map it builds.
pub const BUILT: &str = "ground_over_";
/// Cells a side of the first picture's map of what is on the land.
const USED: usize = 64;
/// The most of a tile that may be of the shader's other pictures.
const OTHERS: f32 = 0.3;
/// The share of a tile over which one end of a stretch runs into the other.
const FADE: f32 = 0.3;
/// The least and the most texels a side of a tile.
const SIDES: [u32; 2] = [512, 2048];
/// How much of the first picture's own light and dark a tile keeps. It is
/// drawn for a whole level, a texel to a hand's breadth or two, so up close
/// and again every [`TILE`] its patches are smears.
const PATCHES: f32 = 0.35;
/// Cells a side a picture's colour is taken in ([`grain`]), of which so many
/// together, a share of the side, are one colour.
const CELLS: f32 = 64.0;
const TOGETHER: usize = 16;
/// The darkest a colour is taken to be, so a black picture has a grain.
const DARKEST: f32 = 0.02;
/// Texels a side of a [`relief`] at the most, and how steep it is: the mean
/// lean of its directions, as a slope.
const RELIEF: u32 = 1024;
const STEEP: f32 = 0.25;

/// A picture of a shader and how often it repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    /// Its place among the shader's bitmaps.
    pub picture: usize,
    /// Repeats along each of the level's texture coordinates.
    pub times: [f32; 2],
}

/// How a shader's template puts its pictures together.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    /// Laid once over the level.
    pub base: Lay,
    pub pictures: Vec<Lay>,
    /// Whether the base's alpha chooses between the pictures. Without it
    /// each darkens or lightens the one before.
    pub blended: bool,
    /// One more that darkens and lightens what the blend gives.
    pub over: Option<Lay>,
}

impl Mix {
    /// How `template` lays `names` (the shader's bitmaps by tag path, in
    /// order) at the repeats in `vectors` (its vector parameters). `None` for
    /// a template that is no ground's.
    ///
    /// | Template (`opaque\…`) | Base | Pictures |
    /// |---|---|---|
    /// | `tex_bump`, `_illum`, `_detail_keep` | v1 | v2 |
    /// | `tex_bump_two_detail`, `_detail_overlay` | v2 | v0, v1 |
    /// | `tex_bump_detail_blend…`, `_detail_keep_blend` | once | v0, v1 by alpha; over them v2.zw in `_blend_detail` |
    /// | `tex_bump_three_detail_blend` | v0 | v1, v2, v3.zw by alpha |
    pub fn of(template: &str, names: &[String], vectors: &[[f32; 4]]) -> Option<Mix> {
        let template = template.to_ascii_lowercase();
        let template = template.rsplit('\\').next().unwrap_or_default();
        let engine = |i: usize| names[i].to_ascii_lowercase().starts_with("rasterizer\\");
        let plain = |i: usize| names[i].is_empty() || names[i].to_ascii_lowercase().contains("default_bitmaps\\");
        // The first is the bump map; `tex_bump` has the engine's blank next.
        let own: Vec<usize> = (1..names.len()).skip_while(|&i| engine(i)).collect();
        let times = |v: usize, at: usize| -> [f32; 2] {
            let v = vectors.get(v).map_or([0.0; 2], |v| [v[at], v[at + 1]]);
            v.map(|t| if t.is_finite() && t > 0.0 { t } else { 1.0 })
        };
        let lay = |nth: usize, times: [f32; 2]| {
            own.get(nth).copied().filter(|&i| !engine(i)).map(|picture| Lay { picture, times })
        };
        // A blank detail changes nothing where it is multiplied in.
        let real = |l: Option<Lay>| l.filter(|l| !plain(l.picture));
        let mix = |base: Option<Lay>, pictures: Vec<Option<Lay>>, blended: bool, over: Option<Lay>| {
            let pictures: Vec<Lay> = if blended {
                pictures.into_iter().collect::<Option<_>>()?
            } else {
                pictures.into_iter().filter_map(real).collect()
            };
            Some(Mix { base: base?, pictures, blended, over: real(over) })
        };
        match template {
            "tex_bump" | "tex_bump_illum" | "tex_bump_detail_keep" => {
                mix(lay(0, times(1, 0)), vec![lay(1, times(2, 0))], false, None)
            }
            "tex_bump_two_detail" | "tex_bump_detail_overlay" => {
                mix(lay(0, times(2, 0)), vec![lay(1, times(0, 0)), lay(2, times(1, 0))], false, None)
            }
            "tex_bump_three_detail_blend" => {
                let pictures = vec![lay(1, times(1, 0)), lay(2, times(2, 0)), lay(3, times(3, 2))];
                mix(lay(0, times(0, 0)), pictures, true, None)
            }
            t if t.starts_with("tex_bump_detail_blend") || t == "tex_bump_detail_keep_blend" => {
                let over = t.contains("blend_detail").then(|| lay(3, times(2, 2))).flatten();
                mix(lay(0, [1.0; 2]), vec![lay(1, times(0, 0)), lay(2, times(1, 0))], true, over)
            }
            _ => None,
        }
    }

    /// How much of each of the pictures shows at the base's `alpha`.
    fn shares(&self, alpha: f32) -> [f32; 3] {
        match self.pictures.len() {
            2 => [1.0 - alpha, alpha, 0.0],
            _ => {
                let (low, high) = ((alpha * 2.0).min(1.0), (alpha * 2.0 - 1.0).max(0.0));
                [(1.0 - high) * (1.0 - low), (1.0 - high) * low, high]
            }
        }
    }
}

/// How a level lays a shader on its land.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// World units one turn of each texture coordinate reaches: half of the
    /// area is laid tighter, half wider.
    pub span: [f32; 2],
    /// Square world units drawn with it.
    pub area: f32,
    /// The cells of a turn, row by row, that lie on the land.
    used: Vec<bool>,
}

/// A triangle of a level: its corners and their texture coordinates.
pub type Face = ([[f32; 3]; 3], [[f32; 2]; 3]);

impl Laid {
    /// From the faces drawn with the shader. `None` when none has an area and
    /// a texture.
    pub fn of(faces: &[Face]) -> Option<Laid> {
        let mut used = vec![false; USED * USED];
        let mut reach: [Vec<(f32, f32)>; 2] = [Vec::new(), Vec::new()];
        let mut area = 0.0;
        for (at, uv) in faces {
            let (e1, e2) = (sub(at[1], at[0]), sub(at[2], at[0]));
            let size = len(cross(e1, e2)) / 2.0;
            let (u1, u2) = (uv[1][0] - uv[0][0], uv[2][0] - uv[0][0]);
            let (v1, v2) = (uv[1][1] - uv[0][1], uv[2][1] - uv[0][1]);
            let turn = (u1 * v2 - u2 * v1).abs();
            if !(size > 0.0 && size.is_finite() && turn.is_finite() && turn > 1e-12) {
                continue;
            }
            area += size;
            reach[0].push((len(sub(e1.map(|x| x * v2), e2.map(|x| x * v1))) / turn, size));
            reach[1].push((len(sub(e2.map(|x| x * u1), e1.map(|x| x * u2))) / turn, size));
            mark(uv, &mut used);
        }
        if area <= 0.0 {
            return None;
        }
        let span = reach.map(|mut r| {
            r.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut under = 0.0;
            r.iter()
                .find(|(_, size)| {
                    under += size;
                    under * 2.0 >= area
                })
                .map_or(1.0, |(reach, _)| *reach)
        });
        Some(Laid { span, area, used })
    }

    /// World units one repeat of a picture laid `times` over reaches.
    pub fn repeat(&self, times: [f32; 2]) -> [f32; 2] {
        [self.span[0] / times[0], self.span[1] / times[1]]
    }
}

/// Marks the cells of a turn a face lies on.
fn mark(uv: &[[f32; 2]; 3], used: &mut [bool]) {
    let cells = USED as f32;
    let longest = (0..3)
        .map(|i| {
            let (a, b) = (uv[i], uv[(i + 1) % 3]);
            (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
        })
        .fold(0.0, f32::max);
    // Two steps a cell. A face over whole turns has marked them all by then.
    let steps = ((longest * cells * 2.0) as usize + 1).min(USED * 4);
    for i in 0..=steps {
        for j in 0..=steps - i {
            let (a, b) = (i as f32 / steps as f32, j as f32 / steps as f32);
            let at = |k: usize| uv[0][k] + (uv[1][k] - uv[0][k]) * a + (uv[2][k] - uv[0][k]) * b;
            let cell = |t: f32| ((t.rem_euclid(1.0) * cells) as usize).min(USED - 1);
            used[cell(at(1)) * USED + cell(at(0))] = true;
        }
    }
}

/// How `map`'s structures lay `shader`. `raw` reads their sections (the map
/// itself and its shared caches). `None` when no face is drawn with it.
pub fn laid<R: Read + Seek>(map: &mut Map<R>, raw: &mut dyn RawSource, shader: TagId) -> Result<Option<Laid>> {
    let base = |e: &dyn std::fmt::Display| Error::Map(format!("the level's faces: {e}"));
    let scenario = map.scenario().map(|s| (s.id, s.location));
    let Some((id, Some(location))) = scenario else { return Err(Error::Map("the map has no scenario".into())) };
    let bytes = map.read_tag_bytes(id).map_err(|e| base(&e))?;
    let bsps = scenario_bsp_ids(&TagView::new(&bytes, location.address)).map_err(|e| base(&e))?;
    let mut faces = Vec::new();
    for bsp in bsps {
        let Some(location) = map.tag(bsp).map_err(|e| base(&e))?.location else { continue };
        let bytes = map.read_tag_bytes(bsp).map_err(|e| base(&e))?;
        let view = TagView::new(&bytes, location.address);
        // The render materials: `sbsp +0xa4`, each with its shader at +0xc.
        let materials = view.at(0, 0xac).and_then(|root| view.block(root, 0xa4, 0x20)).map_err(|e| base(&e))?;
        let wanted: Vec<bool> = materials.into_iter().map(|m| m[0xc..0x10] == shader.0.to_le_bytes()).collect();
        if !wanted.contains(&true) {
            continue;
        }
        let bsp = StructureRender::read(map, bsp).map_err(|e| base(&e))?;
        let still = |p: [f32; 3]| p;
        for c in &bsp.clusters {
            if let Ok(Some(s)) = c.geometry.load(raw, None) {
                drawn(&s, &wanted, &still, &mut faces);
            }
        }
        for (d, definition) in bsp.instance_definitions.iter().enumerate() {
            let placed: Vec<_> =
                bsp.instances.iter().filter(|i| usize::try_from(i.definition) == Ok(d) && i.is_rigid()).collect();
            if placed.is_empty() {
                continue;
            }
            if let Ok(Some(s)) = definition.geometry.load(raw, None) {
                for i in placed {
                    drawn(&s, &wanted, &|p| i.transform(p), &mut faces);
                }
            }
        }
    }
    Ok(Laid::of(&faces))
}

/// Whether the shader at the tag path `shader` is one a build made for a
/// map's own ground.
pub fn draws_built(shader: &str) -> bool {
    shader.rsplit('\\').next().is_some_and(|leaf| leaf.starts_with(BUILT)) && shader.contains("\\import\\")
}

/// The parts of the clusters of `map`'s structures that are drawn with a
/// shader `with` takes by its tag path, each its cluster and its place in it:
/// what the game calls `structure.cluster<C>.part<P>`.
pub fn parts_with<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    with: &dyn Fn(&str) -> bool,
) -> Result<Vec<[usize; 2]>> {
    let base = |e: &dyn std::fmt::Display| Error::Map(format!("the level's parts: {e}"));
    let scenario = map.scenario().map(|s| (s.id, s.location));
    let Some((id, Some(location))) = scenario else { return Err(Error::Map("the map has no scenario".into())) };
    let bytes = map.read_tag_bytes(id).map_err(|e| base(&e))?;
    let bsps = scenario_bsp_ids(&TagView::new(&bytes, location.address)).map_err(|e| base(&e))?;
    let mut out = Vec::new();
    for bsp in bsps {
        let Some(location) = map.tag(bsp).map_err(|e| base(&e))?.location else { continue };
        let bytes = map.read_tag_bytes(bsp).map_err(|e| base(&e))?;
        let view = TagView::new(&bytes, location.address);
        // As in [`laid`].
        let materials = view.at(0, 0xac).and_then(|root| view.block(root, 0xa4, 0x20)).map_err(|e| base(&e))?;
        let shader = |m: &[u8]| TagId(u32::from_le_bytes([m[0xc], m[0xd], m[0xe], m[0xf]]));
        let name = |id: TagId| map.tag(id).ok().and_then(|t| t.name.clone());
        let wanted: Vec<bool> = materials.into_iter().map(|m| name(shader(m)).is_some_and(|n| with(&n))).collect();
        if !wanted.contains(&true) {
            continue;
        }
        let bsp = StructureRender::read(map, bsp).map_err(|e| base(&e))?;
        for (c, cluster) in bsp.clusters.iter().enumerate() {
            let Some(s) = cluster.geometry.load(raw, None).map_err(|e| base(&e))? else { continue };
            let is = |p: &tags::geometry::Part| p.is_drawn() && wanted.get(usize::from(p.material)) == Some(&true);
            out.extend(s.parts.iter().enumerate().filter(|(_, p)| is(p)).map(|(p, _)| [c, p]));
        }
    }
    Ok(out)
}

/// A ground's shader as its level has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// For [`laid`].
    pub shader: TagId,
    pub mix: Mix,
    part: Part,
    bitmaps: Vec<TagId>,
}

impl Found {
    /// `source` in `map`, the map it is listed for.
    pub fn open<R: Read + Seek>(map: &mut Map<R>, source: &Source) -> Result<Found> {
        Self::named(map, source.shader, source.part)
    }

    /// `part` of the shader `path` in `map`.
    pub fn named<R: Read + Seek>(map: &mut Map<R>, path: &str, part: Part) -> Result<Found> {
        let base = |e: &dyn std::fmt::Display| Error::Map(format!("{path}: {e}"));
        let tag = map.tag(map::TagQuery::NameInGroup(path, tags::shader::SHAD)).map_err(|e| base(&e))?;
        let shader = tag.id;
        let address = tag.location.ok_or_else(|| base(&"no payload"))?.address;
        // Shaders share compiled data, so it is read out of the whole map's.
        let meta = tags::shader::Metadata::read(map).map_err(|e| base(&e))?;
        let read = tags::shader::ShaderInstance::decode(&meta, address).map_err(|e| base(&e))?;
        let compiled = read.compiled().map_err(|e| base(&e))?;
        let name = |id: TagId| map.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        let bitmaps: Vec<TagId> = compiled.bitmaps.iter().map(|b| b.bitmap).collect();
        let names: Vec<String> = bitmaps.iter().map(|&b| name(b)).collect();
        let template = name(compiled.template);
        let mix = Mix::of(&template, &names, &compiled.vectors)
            .ok_or_else(|| base(&format!("{template:?} is no ground's template")))?;
        Ok(Found { shader, mix, part, bitmaps })
    }

    /// Its [`tile`]. `decode` gives a bitmap's first picture.
    pub fn tile(&self, laid: &Laid, decode: &mut dyn FnMut(TagId) -> Option<Picture>) -> Option<Picture> {
        tile(&self.mix, self.part, laid, &mut |i| decode(self.bitmaps[i]))
    }
}

/// Adds a section's faces of the wanted materials.
fn drawn(s: &tags::geometry::Section, wanted: &[bool], place: &dyn Fn([f32; 3]) -> [f32; 3], out: &mut Vec<Face>) {
    let is = |p: &&tags::geometry::Part| p.is_drawn() && wanted.get(usize::from(p.material)) == Some(&true);
    if !s.parts.iter().any(|p| is(&p)) {
        return;
    }
    let Ok(v) = s.vertices(None) else { return };
    for part in s.parts.iter().filter(is) {
        for t in s.part_triangles(part) {
            let t = t.map(usize::from);
            if t.iter().all(|&i| i < v.positions.len() && i < v.texcoords.len()) {
                out.push((t.map(|i| place(v.positions[i])), t.map(|i| v.texcoords[i])));
            }
        }
    }
}

/// A picture as rows of RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A picture to read anywhere, 0 to 1 a channel, repeating.
struct Texels {
    width: usize,
    height: usize,
    data: Vec<[f32; 4]>,
}

impl Texels {
    fn new(p: &Picture) -> Option<Texels> {
        let (width, height) = (p.width as usize, p.height as usize);
        if width == 0 || height == 0 || p.rgba.len() != width * height * 4 {
            return None;
        }
        let data = p.rgba.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]].map(|v| f32::from(v) / 255.0)).collect();
        Some(Texels { width, height, data })
    }

    /// Halved until it has at most `width` by `height` texels, so none is
    /// skipped when it is drawn that small.
    fn at_most(mut self, width: f32, height: f32) -> Texels {
        while self.width > 1 && self.width as f32 > width {
            let w = self.width / 2;
            let half = |at: usize| {
                let (row, c) = (at / w * self.width, at % w * 2);
                mean(self.data[row + c], self.data[row + c + 1])
            };
            self.data = (0..w * self.height).map(half).collect();
            self.width = w;
        }
        while self.height > 1 && self.height as f32 > height {
            let (w, h) = (self.width, self.height / 2);
            let half = |at: usize| mean(self.data[at / w * 2 * w + at % w], self.data[(at / w * 2 + 1) * w + at % w]);
            self.data = (0..w * h).map(half).collect();
            self.height = h;
        }
        self
    }

    /// Each texel the mean of those round it, over a share of the picture
    /// ([`TOGETHER`]) either way, twice, and on past its edges as it repeats.
    fn evened(mut self) -> Texels {
        for along in [true, false, true, false] {
            let (w, h) = (self.width, self.height);
            let n = if along { w } else { h };
            let round = n / TOGETHER;
            let even = |at: usize| {
                let (c, r) = (at % w, at / w);
                let mut sum = [0.0; 4];
                for d in 0..=2 * round {
                    let past = |i: usize| (i + n + d - round) % n;
                    let texel = self.data[if along { r * w + past(c) } else { past(r) * w + c }];
                    sum = std::array::from_fn(|k| sum[k] + texel[k]);
                }
                sum.map(|v| v / (2 * round + 1) as f32)
            };
            self.data = (0..w * h).map(even).collect();
        }
        self
    }

    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        let x = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let y = v.rem_euclid(1.0) * self.height as f32 - 0.5;
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let texel = |dx: i64, dy: i64| {
            let c = (x.floor() as i64 + dx).rem_euclid(self.width as i64) as usize;
            let r = (y.floor() as i64 + dy).rem_euclid(self.height as i64) as usize;
            self.data[r * self.width + c]
        };
        let (a, b, c, d) = (texel(0, 0), texel(1, 0), texel(0, 1), texel(1, 1));
        std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
    }
}

fn mean(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|k| (a[k] + b[k]) / 2.0)
}

/// Where along one of its axes a tile reads the base.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stretch {
    /// Whole turns of it, which close by themselves.
    Turns(f32),
    /// Part of one: from here, this far.
    Part { from: f32, size: f32 },
}

impl Stretch {
    /// The one or two places that make up the point `w` (0 to 1) along the
    /// tile, and how much of each. Near its end a part runs into what lies
    /// before its start, so the tile's two ends are the same.
    fn places(self, w: f32) -> [(f32, f32); 2] {
        match self {
            Stretch::Turns(n) => [(w * n, 1.0), (0.0, 0.0)],
            Stretch::Part { from, size } => {
                let t = ((w - (1.0 - FADE)) / FADE).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t);
                [(from + w * size, 1.0 - t), (from + (w - 1.0) * size, t)]
            }
        }
    }
}

/// `source`'s square of ground: [`TILE`] units a side, repeating. `picture`
/// gives a shader's bitmap by its place. `None` when one is missing, or the
/// shader has no such part.
pub fn tile(mix: &Mix, part: Part, laid: &Laid, picture: &mut dyn FnMut(usize) -> Option<Picture>) -> Option<Picture> {
    let wanted = match part {
        Part::Whole if !mix.blended => 0,
        Part::Blended(n) if mix.blended && n < mix.pictures.len() => n,
        _ => return None,
    };
    let turns = |times: [f32; 2]| laid.repeat(times).map(|r| (TILE / r).round().max(1.0));
    // As sharp as the sharpest of the small pictures is on the level.
    let small: Vec<(Picture, [f32; 2])> = mix
        .pictures
        .iter()
        .chain(&mix.over)
        .map(|l| Some((picture(l.picture)?, turns(l.times))))
        .collect::<Option<_>>()?;
    let sharp = small.iter().map(|(p, n)| (p.width as f32 * n[0]).max(p.height as f32 * n[1])).fold(0.0, f32::max);
    let side = ((sharp / 1.5) as u32).next_power_of_two().clamp(SIDES[0], SIDES[1]);
    let small: Vec<(Texels, [f32; 2])> = small
        .iter()
        .map(|(p, n)| Some((Texels::new(p)?.at_most(side as f32 * 1.5 / n[0], side as f32 * 1.5 / n[1]), *n)))
        .collect::<Option<_>>()?;
    let base = Texels::new(&picture(mix.base.picture)?)?;
    let across = laid.repeat(mix.base.times).map(|r| TILE / r);
    let (stretch, others) = stretches(mix, wanted, laid, &base, across);
    let base = base.at_most(
        side as f32 * 1.5 / across[0].max(f32::MIN_POSITIVE),
        side as f32 * 1.5 / across[1].max(f32::MIN_POSITIVE),
    );

    let below = |u: f32, v: f32| {
        let mut under = [0.0; 4];
        for (bv, sv) in stretch[1].places(v) {
            for (bu, su) in stretch[0].places(u) {
                if su * sv > 0.0 {
                    let b = base.at(bu, bv);
                    under = std::array::from_fn(|k| under[k] + b[k] * su * sv);
                }
            }
        }
        under
    };
    let mut usual = [0.0; 4];
    for at in 0..USED * USED {
        let c = below((at % USED) as f32 / USED as f32, (at / USED) as f32 / USED as f32);
        usual = std::array::from_fn(|k| usual[k] + c[k] / (USED * USED) as f32);
    }

    let rows: Vec<_> = (0..side).map(|i| (i as f32 + 0.5) / side as f32).collect();
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for &v in &rows {
        for &u in &rows {
            let mut under = below(u, v);
            for (c, usual) in under.iter_mut().zip(usual).take(3) {
                *c = usual + (*c - usual) * PATCHES;
            }
            let of = |(p, n): &(Texels, [f32; 2])| p.at(u * n[0], v * n[1]);
            let (blend, over) = small.split_at(mix.pictures.len());
            let mut out: [f32; 3] = std::array::from_fn(|k| under[k]);
            if mix.blended {
                let mut shares = mix.shares(under[3]);
                for (n, s) in shares.iter_mut().enumerate() {
                    if n != wanted {
                        *s *= others;
                    }
                }
                shares[wanted] = 1.0 - (0..3).filter(|&n| n != wanted).map(|n| shares[n]).sum::<f32>();
                let mut sum = [0.0; 3];
                for (p, s) in blend.iter().zip(shares).filter(|(_, s)| *s > 0.0) {
                    let c = of(p);
                    sum = std::array::from_fn(|k| sum[k] + c[k] * s);
                }
                out = std::array::from_fn(|k| out[k] * sum[k] * 2.0);
            } else {
                for p in blend {
                    let c = of(p);
                    out = std::array::from_fn(|k| out[k] * c[k] * 2.0);
                }
            }
            for p in over {
                let c = of(p);
                out = std::array::from_fn(|k| out[k] * c[k] * 2.0);
            }
            rgba.extend(out.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8));
            rgba.push(255);
        }
    }
    Some(Picture { width: side, height: side, rgba })
}

/// Where the tile reads the base: whole turns of it when it repeats often
/// enough on the level, else the stretch that is all on the land, shows most
/// of the wanted picture and is nearest to the level's usual brightness. With
/// it, how far to turn the other pictures down so they stay under [`OTHERS`].
fn stretches(mix: &Mix, wanted: usize, laid: &Laid, base: &Texels, across: [f32; 2]) -> ([Stretch; 2], f32) {
    // One value a cell of `laid.used`.
    let mut light = vec![0.0; USED * USED];
    let mut shows = vec![0.0; USED * USED];
    for (at, (light, shows)) in light.iter_mut().zip(&mut shows).enumerate() {
        let place = |i: usize| (i as f32 + 0.5) / USED as f32;
        let c = base.at(place(at % USED), place(at / USED));
        *light = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        *shows = if mix.blended { mix.shares(c[3])[wanted] } else { 1.0 };
    }
    // Used cells are those of the geometry's own coordinates, which the
    // base may turn over more often than once.
    let once = mix.base.times == [1.0; 2];
    let used = |at: usize| !once || laid.used[at];
    let sum = |f: &dyn Fn(usize) -> f32| (0..USED * USED).filter(|&at| used(at)).map(f).sum::<f32>();
    let usual = sum(&|at| light[at] * shows[at]) / sum(&|at| shows[at]).max(1e-6);

    let whole = across.map(|t| t >= 0.75);
    let cells = |k: usize| {
        if whole[k] { USED } else { ((across[k] * (1.0 + FADE) * USED as f32).ceil() as usize).clamp(1, USED) }
    };
    let (w, h) = (cells(0), cells(1));
    let (columns, rows) = (USED - w + 1, USED - h + 1);
    let mut best = (f32::NEG_INFINITY, [0, 0], 1.0);
    for r in 0..rows {
        for c in 0..columns {
            let (mut off, mut showing, mut sum, mut square) = (0.0, 0.0, 0.0, 0.0);
            for at in (r..r + h).flat_map(|r| (c..c + w).map(move |c| r * USED + c)) {
                off += f32::from(u8::from(!used(at)));
                showing += shows[at];
                sum += light[at];
                square += light[at] * light[at];
            }
            let n = (w * h) as f32;
            let (off, showing, light) = (off / n, showing / n, sum / n);
            let uneven = (square / n - light * light).max(0.0).sqrt();
            let score = showing - 4.0 * off - (light - usual).abs() * 2.0 - uneven * 2.0;
            if score > best.0 {
                best = (score, [c, r], showing);
            }
        }
    }
    let (_, from, showing) = best;
    let stretch = [0, 1].map(|k| {
        if whole[k] {
            Stretch::Turns(across[k].round().max(1.0))
        } else {
            // The fade reads before the start, so the start is in by that.
            Stretch::Part { from: from[k] as f32 / USED as f32 + across[k] * FADE, size: across[k] }
        }
    });
    let others = 1.0 - showing;
    (stretch, if others > OTHERS { OTHERS / others } else { 1.0 })
}

/// A picture that repeats, in two: its colour from far off, and its grain.
#[derive(Clone, Debug, PartialEq)]
pub struct Grain {
    /// The darker and the lighter of its colours, 0 to 1 a channel: the means
    /// of its darkest and its lightest quarter, seen from so far off that no
    /// stone or blade of it shows.
    pub tones: [[f32; 3]; 2],
    /// The picture with that colour taken out: a mid grey everywhere from far
    /// off. Twice a colour times this is ground of that colour.
    pub picture: Picture,
}

/// `p` as [`Grain`]; `None` when its pixels are not its size.
pub fn grain(p: &Picture) -> Option<Grain> {
    let far = Texels::new(p)?.at_most(CELLS, CELLS).evened();
    let light = |c: &[f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mut colours = far.data.clone();
    colours.sort_by(|a, b| light(a).total_cmp(&light(b)));
    let quarter = (colours.len() / 4).max(1);
    let usual = |of: &[[f32; 4]]| -> [f32; 3] {
        std::array::from_fn(|k| of.iter().map(|c| c[k]).sum::<f32>() / of.len() as f32)
    };
    let tones = [usual(&colours[..quarter]), usual(&colours[colours.len() - quarter..])];
    let (w, h) = (p.width as usize, p.height as usize);
    let mut rgba = Vec::with_capacity(p.rgba.len());
    for (at, texel) in p.rgba.chunks_exact(4).enumerate() {
        let c = far.at(((at % w) as f32 + 0.5) / w as f32, ((at / w) as f32 + 0.5) / h as f32);
        let part = |k: usize| f32::from(texel[k]) * 0.5 / c[k].max(DARKEST);
        rgba.extend([part(0), part(1), part(2)].map(|v| v.round().min(255.0) as u8));
        rgba.push(255);
    }
    Some(Grain { tones, picture: Picture { width: p.width, height: p.height, rgba } })
}

/// The bumps of ground that is of these pictures ([`Grain::picture`]), which
/// repeat together: a bump map, red along it, green down it and blue out of
/// it. What is light in a picture stands out and what is dark lies in, all of
/// them at once, so ground has one relief whichever of them shows and no edge
/// of a triangle is lit another way than its neighbour's.
pub fn relief(of: &[&Picture]) -> Option<Picture> {
    let side = of.iter().map(|p| p.width.max(p.height)).max()?.next_power_of_two().min(RELIEF) as usize;
    let mut high = vec![0.0f32; side * side];
    for p in of {
        let p = Texels::new(p)?.at_most(side as f32, side as f32);
        for (at, high) in high.iter_mut().enumerate() {
            let c = p.at(((at % side) as f32 + 0.5) / side as f32, ((at / side) as f32 + 0.5) / side as f32);
            *high += (c[0] + c[1] + c[2]) / 3.0;
        }
    }
    let slope = |at: usize| {
        let (c, r) = (at % side, at / side);
        let high = |c: usize, r: usize| high[r % side * side + c % side];
        [high(c + 1, r) - high(c + side - 1, r), high(c, r + 1) - high(c, r + side - 1)]
    };
    let square: f32 = (0..side * side).map(|at| slope(at).iter().map(|s| s * s).sum::<f32>()).sum();
    let usual = (square / (side * side) as f32).sqrt();
    let by = if usual > 1e-6 { STEEP / usual } else { 0.0 };
    let lean = |at: usize| {
        let [along, down] = slope(at).map(|s| (s * by).clamp(-1.0, 1.0));
        let long = (along * along + down * down + 1.0).sqrt();
        [-along, -down, 1.0].map(|v| ((v / long + 1.0) * 127.5).round() as u8)
    };
    let rgba = (0..side * side).flat_map(|at| {
        let [r, g, b] = lean(at);
        [r, g, b, 255]
    });
    Some(Picture { width: side as u32, height: side as u32, rgba: rgba.collect() })
}

/// `p` turned anticlockwise by `turns` quarters, its first row on top.
pub fn turned(p: &Picture, turns: u8) -> Picture {
    let (w, h) = (p.width as usize, p.height as usize);
    let (width, height) = if turns % 2 == 0 { (w, h) } else { (h, w) };
    let mut rgba = Vec::with_capacity(p.rgba.len());
    for y in 0..height {
        for x in 0..width {
            let (c, r) = match turns % 4 {
                0 => (x, y),
                1 => (w - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (y, h - 1 - x),
            };
            let at = (r * w + c) * 4;
            rgba.extend_from_slice(&p.rgba[at..at + 4]);
        }
    }
    Picture { width: width as u32, height: height as u32, rgba }
}

/// `p` repeated `times` by `times` in one picture, for a material whose own
/// repeat is shorter than a [`TILE`].
pub fn repeated(p: &Picture, times: u32) -> Option<Picture> {
    let side = (p.width.max(p.height) * times.max(1)).next_power_of_two().clamp(1, SIDES[1] / 2);
    let n = times.max(1) as f32;
    let texels = Texels::new(p)?.at_most(side as f32 * 1.5 / n, side as f32 * 1.5 / n);
    let place = |i: u32| (i as f32 + 0.5) / side as f32 * n;
    let rgba = (0..side)
        .flat_map(|r| (0..side).map(move |c| (c, r)))
        .flat_map(|(c, r)| texels.at(place(c), place(r)).map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8))
        .collect();
    Some(Picture { width: side, height: side, rgba })
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_turns_by_quarters_and_comes_round_again() {
        let texel = |n: u8| [n, n, n, 255];
        let p = Picture { width: 3, height: 2, rgba: (0..6).flat_map(texel).collect() };
        let shown = |p: &Picture| (p.width, p.height, p.rgba.chunks(4).map(|c| c[0]).collect::<Vec<_>>());
        // 0 1 2      2 5
        // 3 4 5  ->  1 4
        //            0 3
        assert_eq!(shown(&turned(&p, 1)), (2, 3, vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(shown(&turned(&p, 2)), (3, 2, vec![5, 4, 3, 2, 1, 0]));
        assert_eq!(shown(&turned(&turned(&p, 1), 3)), shown(&p));
    }

    fn names(rest: &[&str]) -> Vec<String> {
        ["maps\\some_bump"].iter().chain(rest).map(|n| (*n).to_owned()).collect()
    }

    /// A square of land `side` units across, once over the texture.
    fn square(side: f32) -> Vec<Face> {
        let corner = |u: f32, v: f32| ([u * side, v * side, 0.0], [u, v]);
        let face = |a: ([f32; 3], [f32; 2]), b: ([f32; 3], [f32; 2]), c: ([f32; 3], [f32; 2])| {
            ([a.0, b.0, c.0], [a.1, b.1, c.1])
        };
        let (a, b, c, d) = (corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0));
        vec![face(a, b, c), face(a, c, d)]
    }

    fn plain(rgba: [u8; 4], side: u32) -> Picture {
        Picture { width: side, height: side, rgba: rgba.repeat((side * side) as usize) }
    }

    #[test]
    fn each_template_lays_its_pictures_as_the_game_does() {
        // The parameters of retail shaders of each template.
        let blend = Mix::of(
            r"shaders\shader_templates\opaque\tex_bump_detail_blend_detail",
            &names(&[
                "base",
                "grass",
                "pebbles",
                r"shaders\default_bitmaps\bitmaps\default_detail",
                r"rasterizer\linear_corner_fade",
            ]),
            &[[60.0, 60.0, 0.0, 0.0], [30.0, 30.0, 0.0, 0.0], [0.0, 0.0, 10.0, 10.0]],
        )
        .unwrap();
        assert_eq!(blend.base, Lay { picture: 1, times: [1.0; 2] });
        assert_eq!(blend.pictures, [Lay { picture: 2, times: [60.0; 2] }, Lay { picture: 3, times: [30.0; 2] }]);
        assert!(blend.blended && blend.over.is_none(), "a blank over it changes nothing");

        let one = Mix::of(
            r"shaders\shader_templates\opaque\tex_bump",
            &names(&[r"rasterizer\default_2d", "cliff", "sandstone", r"rasterizer\linear_corner_fade"]),
            &[[1.0, 1.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0], [12.0, 6.0, 0.0, 0.0]],
        )
        .unwrap();
        assert_eq!((one.base.picture, &one.pictures[..]), (2, &[Lay { picture: 3, times: [12.0, 6.0] }][..]));
        assert!(!one.blended);

        let three = Mix::of(
            r"shaders\shader_templates\opaque\tex_bump_three_detail_blend",
            &names(&["base", "grass", "dirt", "slate"]),
            &[[1.0, 1.0, 0.0, 0.0], [60.0, 60.0, 0.0, 0.0], [100.0, 100.0, 0.0, 0.0], [0.0, 0.0, 50.0, 25.0]],
        )
        .unwrap();
        assert_eq!(three.pictures[2], Lay { picture: 4, times: [50.0, 25.0] });
        assert_eq!(
            (three.shares(0.0), three.shares(0.5), three.shares(1.0)),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])
        );

        assert!(Mix::of(r"shaders\shader_templates\opaque\tex_alpha_test", &names(&["leaf"]), &[]).is_none());
    }

    #[test]
    fn a_picture_s_size_is_measured_on_the_land() {
        let laid = Laid::of(&square(240.0)).unwrap();
        assert!(laid.span.iter().all(|s| (s - 240.0).abs() < 0.01), "{:?}", laid.span);
        assert!((laid.area - 240.0 * 240.0).abs() < 1.0);
        assert!(laid.repeat([60.0, 30.0]).iter().zip([4.0, 8.0]).all(|(a, b)| (a - b).abs() < 0.01));
        assert!(laid.used.iter().all(|u| *u));
        // A sliver laid far too tight does not speak for the rest.
        let mut faces = square(240.0);
        faces.push(([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], [[0.0; 2], [9.0, 0.0], [0.0, 9.0]]));
        assert!((Laid::of(&faces).unwrap().span[0] - 240.0).abs() < 0.01);
        assert!(Laid::of(&[]).is_none());
        assert!(Laid::of(&[([[0.0; 3]; 3], [[0.0; 2]; 3])]).is_none());
    }

    fn mix() -> Mix {
        Mix {
            base: Lay { picture: 0, times: [1.0; 2] },
            pictures: vec![Lay { picture: 1, times: [60.0; 2] }, Lay { picture: 2, times: [60.0; 2] }],
            blended: true,
            over: None,
        }
    }

    #[test]
    fn a_tile_is_mostly_the_kind_it_is_named_for() {
        // The base is grass on its left half and dirt on its right.
        let mut base = plain([128, 128, 128, 0], 64);
        for (at, texel) in base.rgba.chunks_exact_mut(4).enumerate() {
            texel[3] = if at % 64 < 32 { 0 } else { 255 };
        }
        let laid = Laid::of(&square(240.0)).unwrap();
        let mut pictures =
            |i: usize| Some([base.clone(), plain([0, 128, 0, 255], 64), plain([128, 0, 0, 255], 64)][i].clone());
        for (part, on) in [(0, 1), (1, 0)] {
            let t = tile(&mix(), Part::Blended(part), &laid, &mut pictures).unwrap();
            assert!(t.rgba.chunks_exact(4).all(|c| c[on] > 120 && c[1 - on] < 8), "part {part}");
        }
        assert!(tile(&mix(), Part::Blended(2), &laid, &mut pictures).is_none());
        assert!(tile(&mix(), Part::Whole, &laid, &mut pictures).is_none());

        // All of it dirt: the grass still shows more than the dirt.
        let mut dirt = |i: usize| {
            Some([plain([128, 128, 128, 255], 64), plain([0, 128, 0, 255], 64), plain([128, 0, 0, 255], 64)][i].clone())
        };
        let t = tile(&mix(), Part::Blended(0), &laid, &mut dirt).unwrap();
        assert!(t.rgba.chunks_exact(4).all(|c| c[1] > 2 * c[0]));
    }

    #[test]
    fn a_tile_repeats_without_a_seam_at_the_level_s_own_size() {
        // A base that brightens from side to side, and a hard check.
        let mut base = plain([0, 0, 0, 0], 256);
        for (at, texel) in base.rgba.chunks_exact_mut(4).enumerate() {
            texel[..3].fill(64 + (at % 256) as u8 / 2);
        }
        let mut check = plain([128, 128, 128, 255], 64);
        for (at, texel) in check.rgba.chunks_exact_mut(4).enumerate() {
            if at % 64 < 32 {
                texel[..3].fill(0);
            }
        }
        let laid = Laid::of(&square(240.0)).unwrap();
        let t = tile(&mix(), Part::Blended(0), &laid, &mut |i| {
            Some([base.clone(), check.clone(), check.clone()][i].clone())
        })
        .unwrap();
        // 240 units over 60 is 4 a repeat: four in a tile of 16.
        let row = &t.rgba[..t.width as usize * 4];
        let dark = |c: usize| row[c * 4] < 20;
        let rises = (0..t.width as usize).filter(|&c| dark(c) && !dark((c + 1) % t.width as usize)).count();
        assert_eq!(rises, 4);
        // The light checks nearest its two ends are as bright.
        let quarter = t.width as usize / 4;
        let (first, last) = (row[(quarter - 2) * 4], row[(t.width as usize - 2) * 4]);
        assert!(first.abs_diff(last) < 24, "{first} {last}");
    }

    #[test]
    fn what_no_face_shows_is_left_out() {
        // Land on the lower left quarter of the turn; the rest of the base is
        // bright filler.
        let mut faces = square(60.0);
        for (_, uv) in &mut faces {
            for c in uv {
                *c = c.map(|t| t * 0.25);
            }
        }
        let laid = Laid::of(&faces).unwrap();
        assert!((laid.span[0] - 240.0).abs() < 0.01);
        let mut base = plain([255, 0, 255, 0], 256);
        for (at, texel) in base.rgba.chunks_exact_mut(4).enumerate() {
            if at % 256 < 72 && at / 256 < 72 {
                texel.copy_from_slice(&[0, 128, 0, 0]);
            }
        }
        let grey = plain([128, 128, 128, 255], 64);
        let t =
            tile(&mix(), Part::Blended(0), &laid, &mut |i| Some([base.clone(), grey.clone(), grey.clone()][i].clone()))
                .unwrap();
        assert!(t.rgba.chunks_exact(4).all(|c| c[0] < 4 && c[1] > 120));
    }

    /// A picture of patches 16 texels wide, dark and light, with a fine check
    /// on them.
    fn patched() -> Picture {
        let mut p = plain([0, 0, 0, 255], 256);
        for (at, texel) in p.rgba.chunks_exact_mut(4).enumerate() {
            let (c, r) = (at % 256, at / 256);
            let light = if c < 128 { 60 } else { 140 };
            let fine = if (c + r) % 2 == 0 { 20 } else { 0 };
            texel[..3].copy_from_slice(&[light + fine, light + fine, (light + fine) / 2]);
        }
        p
    }

    #[test]
    fn a_grain_has_no_colour_and_no_patches_of_its_own() {
        let g = grain(&patched()).unwrap();
        assert_eq!((g.picture.width, g.picture.height), (256, 256));
        let mean = |k: usize, from: usize| {
            let rows = g.picture.rgba.chunks_exact(4 * 256).flat_map(|row| row.chunks_exact(4).skip(from).take(32));
            rows.map(|c| f32::from(c[k])).sum::<f32>() / (32.0 * 256.0)
        };
        // The middles of the dark half and of the light one, red and blue.
        for from in [48, 176] {
            for k in [0, 2] {
                assert!((mean(k, from) - 127.5).abs() < 6.0, "{} at {from}", mean(k, from));
            }
        }
        let [dark, light] = g.tones;
        assert!((dark[0] - 70.0 / 255.0).abs() < 0.05 && (light[0] - 150.0 / 255.0).abs() < 0.05, "{dark:?} {light:?}");
        assert!((dark[2] * 2.0 - dark[0]).abs() < 0.01, "in its own colour");
        // The check is there still.
        assert!(g.picture.rgba[48 * 4].abs_diff(g.picture.rgba[49 * 4]) > 20);
        let one = grain(&plain([80, 120, 40, 255], 64)).unwrap();
        assert!(one.picture.rgba.chunks_exact(4).all(|c| c[..3].iter().all(|v| (127..=128).contains(v))));
        assert_eq!(one.tones[0].map(|v| (v * 255.0).round() as u8), [80, 120, 40]);
        assert!(grain(&Picture { width: 4, height: 4, rgba: vec![0; 3] }).is_none());
    }

    #[test]
    fn what_is_light_stands_out_and_the_relief_repeats() {
        // A ridge down the middle.
        let mut ridge = plain([0, 0, 0, 255], 64);
        for (at, texel) in ridge.rgba.chunks_exact_mut(4).enumerate() {
            texel[..3].fill(255 - ((at % 64) as i32 - 32).unsigned_abs() as u8 * 7);
        }
        let r = relief(&[&ridge]).unwrap();
        let texel = |c: usize| [r.rgba[c * 4], r.rgba[c * 4 + 1], r.rgba[c * 4 + 2]];
        let ([left, level, up], [right, ..]) = (texel(16), texel(48));
        assert!(left < 110 && right > 145, "its sides lean away from it: {left} {right}");
        assert!((127..=128).contains(&level) && up > 230);
        // Two alike are as steep as one, and flat ground is level.
        assert_eq!(relief(&[&ridge, &ridge]), relief(&[&ridge]));
        let flat = relief(&[&plain([9, 9, 9, 255], 64)]).unwrap();
        assert!(flat.rgba.chunks_exact(4).all(|c| *c == [128, 128, 255, 255]));
        assert_eq!(relief(&[]), None);
    }

    #[test]
    fn a_tile_keeps_little_of_the_level_s_own_patches() {
        // The base is dark on one side of the stretch and light on the other.
        let mut base = plain([0, 0, 0, 0], 256);
        for (at, texel) in base.rgba.chunks_exact_mut(4).enumerate() {
            texel[..3].fill(if at % 256 % 16 < 8 { 60 } else { 120 });
        }
        let grey = plain([128, 128, 128, 255], 64);
        let laid = Laid::of(&square(240.0)).unwrap();
        let t = tile(&mix(), Part::Blended(0), &laid, &mut |i| Some([base.clone(), grey.clone(), grey.clone()][i].clone()));
        let t = t.unwrap();
        let light = t.rgba.chunks_exact(4).map(|c| c[0]);
        let (low, high) = (light.clone().min().unwrap(), light.max().unwrap());
        assert!(high - low >= 10 && high - low <= 24, "{low} to {high}");
        assert!(low > 70 && high < 112, "about as bright as it was: {low} to {high}");
    }

    #[test]
    fn a_shorter_repeat_fills_a_tile() {
        let mut p = plain([0, 0, 0, 255], 64);
        for (at, texel) in p.rgba.chunks_exact_mut(4).enumerate() {
            texel[0] = if at % 64 < 32 { 255 } else { 0 };
        }
        let r = repeated(&p, 4).unwrap();
        assert_eq!((r.width, r.height), (256, 256));
        let row = &r.rgba[..256 * 4];
        assert_eq!((0..256).filter(|&c| row[c * 4] < 128 && row[((c + 1) % 256) * 4] >= 128).count(), 4);
    }
}
