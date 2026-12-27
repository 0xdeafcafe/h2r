//! A sky's pieces built into a sky model the game draws.
//!
//! [`prepare`] finds and dyes everything with the disc at hand; [`Prepared`]
//! then goes into a map with nothing else open.
//!
//! | A piece | Its shader |
//! |---|---|
//! | as its own sky has it | that very shader |
//! | tinted, stronger or weaker, with air before it, or with another picture | a copy of its shader, each bitmap replaced by a dyed one, so it blends, tiles and moves as before |
//! | a mesh of the map's own, and the painted dome | one on the game's sky template, `sky_one_alpha_env` |
//!
//! The template for surfaces, `one_alpha_env`, draws the same picture and then
//! darkens it by the air between the eye and the surface. A sky has its air in
//! its picture, and is as far off as the air goes, so on that template it is
//! drawn at what is left past a level's thickest fog, over black. The game keeps
//! a template for skies which does not (`h2 shader`: no `v0.a`).

use std::collections::HashMap;

use h1_assets::bitmaps::picture::dxt5;
use h1_assets::models::h1::{Geometry, Model, Node, Part, Permutation, Region, ShaderRef, Vertex, triangles_strip};
use h1_assets::models::mode::{ModelOptions, convert_model};
use h1_convert::shad::{Bound, Fixed, Layout, Library, ONE_ALPHA_ENV, Role, SKY_PICTURE, lod_offset};
use map::TagId;
use map::build::{TagPayload, TagSet};
use sky_edit::Sky;
use tag_repo_build::build::add_closure;
use tags::repo::{TagKey, TagSource};

use crate::carried::Carried;
use crate::cut::Cutter;
use crate::haze::FINE;
use crate::picture::{Dye, Paint, Picture};
use crate::record::key;
use crate::scene::{Placed, Scene, What};
use crate::shape::{Point, Shape, cross, dot, long};
use crate::{Result, Sources, bad, of};

/// The most of one section: its indices and its points are counted in 16
/// bits, and the sky pass counts its parts in 8.
const MOST_INDICES: usize = 65_000;
const MOST_POINTS: usize = 65_000;
const MOST_PARTS: usize = 250;
/// The most sections, each a region of the model.
const MOST_SECTIONS: usize = 16;
/// What a triangle takes in a strip that keeps their order.
const INDICES: usize = 6;
/// The shader of a sky's painted clouds, under the folder of its shaders: a
/// game that draws them with depth leaves this part out for those
/// (`level_objects::sky::given_parts`, which knows it by this end).
pub const CLOUDS: &str = "painted\\clouds";
/// How the template of the game's own painted clouds ends.
const CLOUD_TEMPLATE: &str = "two_alpha_clouds";
/// Rings and sides of the painted dome.
const DOME: [usize; 2] = [32, 64];
/// As near as a surface of a sky that goes with the eye is brought: past any
/// level.
pub const PAST_ANY_LEVEL: f32 = 4_000.0;
/// A map of the game with the sky template in it, to bring it from
/// ([`Prepared::bring_template`]). Eight have none: Zanzibar is one.
pub const HAS_TEMPLATE: &str = "coagulation";

/// The shader a part is drawn with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Shader {
    /// One that goes along.
    Taken(TagKey),
    /// One made here over the bitmap at this place ([`template`]).
    Made { called: String, bitmap: usize },
}

#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    pub shape: Shape,
    pub shader: Shader,
}

/// A bitmap to be made.
#[derive(Clone, Debug)]
pub(crate) struct Bitmap {
    key: TagKey,
    pub picture: Picture,
}

/// A sky ready to go into a map.
#[derive(Clone, Debug)]
pub struct Prepared {
    parts: Vec<Drawn>,
    pub(crate) bitmaps: Vec<Bitmap>,
    carried: Carried,
    /// Where its tags go.
    folder: String,
    /// How near its nearest surface is.
    pub nearest: Option<f32>,
    /// How much of the eye's movement it makes.
    pub follows: f32,
    /// What the view is cleared to where nothing of it is drawn, as the game
    /// has a colour; nothing when it is painted all round.
    pub clear: Option<[f32; 3]>,
    /// What of the document is not as it says, a line each.
    pub notes: Vec<String>,
    /// The shaders its clouds are painted with, by their tags' paths.
    pub clouds: Vec<String>,
    /// Of all that makes it: two that are the same build the same.
    key: String,
}

impl PartialEq for Prepared {
    fn eq(&self, other: &Prepared) -> bool {
        self.key == other.key
    }
}

/// A sky that is in a map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Installed {
    /// Its `mode` tag.
    pub model: TagId,
    /// The sky tag's `model_scale`.
    pub scale: f32,
}

/// Gets the pieces of `sky` at `hour` ready to be built, its tags to go in
/// `folder`. `painted` is the sky's own picture, for one that has any paint
/// ([`Sky::is_painted`]).
pub fn prepare(
    sky: &Sky,
    hour: f32,
    painted: Option<Paint>,
    folder: &str,
    cutter: &mut Cutter,
    sources: &mut dyn Sources,
) -> Result<Prepared> {
    let scene = Scene::at(sky, hour, cutter, sources);
    let mut notes: Vec<String> =
        scene.missing.iter().map(|(id, why)| format!("{id} is left out of the sky: {why}")).collect();
    notes.extend(scene.notes.iter().map(|(id, why)| format!("{id}: {why}")));
    let mut making = Making { folder: folder.trim_matches('\\').to_owned(), ..Making::default() };
    let furthest = scene.pieces.iter().flat_map(|p| &p.shape.points).map(|p| long(p.at)).fold(0.0, f32::max);
    let has_paint = painted.is_some();
    let mut clouds: Vec<String> = Vec::new();
    if let Some(Paint { sky: picture, clouds: over }) = painted {
        let behind = sky.behind_all_the_same();
        if !scene.pieces.is_empty() && !behind.is_empty() {
            notes.push(format!("{} is painted, and so is behind every piece", behind.join(", ")));
        }
        // No layer's id has a `\`, so none is called this.
        let bitmap = making.bitmap("painted\\dome", picture.fitted()?);
        // A sky of nothing else has it as far off as the kit's own.
        let radius = (furthest * 1.05).max(1_000.0);
        making.parts.push(Drawn { shape: dome(radius), shader: Shader::Made { called: "painted\\dome".into(), bitmap } });
        if let Some(over) = over {
            let bitmap = making.bitmap(CLOUDS, over.fitted()?);
            making.parts.push(Drawn { shape: overhead(radius), shader: Shader::Made { called: CLOUDS.into(), bitmap } });
            clouds.push(format!("{}\\shaders\\{CLOUDS}", making.folder));
        }
    }
    for piece in &scene.pieces {
        let shader = making.shader(piece, cutter, sources, &mut notes)?;
        if let Some(shader) = shader {
            // Clouds cut from a sky of the game's are its painted ones too.
            if let (What::Game { cutout, .. }, Shader::Taken(key)) = (&piece.what, &shader)
                && cutout.look.template.ends_with(CLOUD_TEMPLATE)
                && !clouds.contains(&key.path)
            {
                clouds.push(key.path.clone());
            }
            making.parts.push(Drawn { shape: piece.shape.clone(), shader });
        }
    }
    let Making { folder, parts, bitmaps, carried, .. } = making;
    let nearest = parts.iter().filter_map(|p| p.shape.nearest()).reduce(f32::min);
    let clear = match &sky.backdrop {
        sky_edit::Backdrop::Plain(colour) if !has_paint => {
            Some(sky_edit::day::at(colour, hour).map(|v| v.clamp(0.0, 1.0).powf(1.0 / 2.2)))
        }
        _ => None,
    };
    let key = fingerprint(&parts, &bitmaps, &carried, sky.follows, clear);
    Ok(Prepared { parts, bitmaps, carried, folder, nearest, follows: sky.follows, clear, notes, clouds, key })
}

fn fingerprint(
    parts: &[Drawn],
    bitmaps: &[Bitmap],
    carried: &Carried,
    follows: f32,
    clear: Option<[f32; 3]>,
) -> String {
    let mut bytes = Vec::new();
    let floats = |bytes: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
    for part in parts {
        bytes.extend(format!("{:?}", part.shader).as_bytes());
        for p in &part.shape.points {
            floats(&mut bytes, &p.at);
            floats(&mut bytes, &p.uv);
        }
        part.shape.triangles.iter().flatten().for_each(|i| bytes.extend(i.to_le_bytes()));
    }
    for b in bitmaps {
        bytes.extend(b.key.path.as_bytes());
        bytes.extend(&b.picture.rgba);
    }
    bytes.extend(format!("{} {follows:?} {clear:?}", carried.bytes()).as_bytes());
    tags::repo::hex(&tags::repo::sha256(&bytes))
}

/// What has been got ready so far.
#[derive(Default)]
struct Making {
    folder: String,
    parts: Vec<Drawn>,
    bitmaps: Vec<Bitmap>,
    carried: Carried,
    /// Dyed bitmaps by what they are made of, so one serves many pieces.
    dyed: HashMap<String, usize>,
}

impl Making {
    fn bitmap(&mut self, called: &str, picture: Picture) -> usize {
        self.bitmaps.push(Bitmap { key: key(b"bitm", &format!("{}\\bitmaps\\{called}", self.folder)), picture });
        self.bitmaps.len() - 1
    }

    /// The bitmap `made_of` says, made with `make` when it is the first.
    fn once(&mut self, called: &str, made_of: String, make: impl FnOnce() -> Picture) -> usize {
        if let Some(at) = self.dyed.get(&made_of) {
            return *at;
        }
        let at = self.bitmap(called, make());
        self.dyed.insert(made_of, at);
        at
    }

    /// The shader `piece` is drawn with; nothing for one that is left out,
    /// which a note is made of.
    fn shader(
        &mut self,
        piece: &Placed,
        cutter: &mut Cutter,
        sources: &mut dyn Sources,
        notes: &mut Vec<String>,
    ) -> Result<Option<Shader>> {
        let id = &piece.id;
        let art = match &piece.art {
            Some(name) => match cutter.own_picture(sources, name) {
                Ok(picture) => Some((name.clone(), picture)),
                Err(why) => {
                    notes.push(format!("{id} keeps its own picture: {why}"));
                    None
                }
            },
            None => None,
        };
        let dye = |d: Dye| format!("{:?} {}", d.tint.map(f32::to_bits), d.strength.to_bits());
        let haze = piece.haze.as_ref();
        let air = haze.map(|h| h.key(id)).unwrap_or_default();
        // A foot is painted in, so there have to be texels to paint.
        let fine = |p: Picture| if haze.is_some_and(|h| !h.is_even()) { p.at_least(FINE) } else { p };
        let (map, cutout) = match &piece.what {
            What::Own { mesh } => {
                let (from, picture) = match art {
                    Some((name, picture)) => (format!("own {name}"), (*picture).clone()),
                    None => match &mesh.picture {
                        Some(picture) => (format!("mesh {id}"), picture.clone().fitted()?),
                        None => ("white".to_owned(), Picture::plain([255; 4])),
                    },
                };
                let bitmap = self.once(id, format!("{from} covers {} {air}", dye(piece.dye)), || {
                    let dyed = fine(picture).dyed(piece.dye, false, 1);
                    match haze {
                        Some(haze) => haze.painted(dyed, false, [1.0; 3], 1),
                        None => dyed,
                    }
                });
                return Ok(Some(Shader::Made { called: id.clone(), bitmap }));
            }
            What::Game { map, cutout } => (map, cutout),
        };
        if let Err(why) = sources.map(map).and_then(|src| self.carried.take(src, &cutout.shader)) {
            notes.push(format!("{id} is left out of the sky: {why}"));
            return Ok(None);
        }
        let own = Shader::Taken(cutout.shader.clone());
        if piece.dye == Dye::NONE && art.is_none() && haze.is_none() {
            return Ok(Some(own));
        }
        let look = &cutout.look;
        if look.pictures.is_empty() {
            notes.push(format!("{id} is as it was in its own sky: its shader has no picture to dye"));
            return Ok(Some(own));
        }
        let among = look.pictures.len();
        // Each picture once, however often it is laid.
        let mut coats: Vec<(TagKey, String, Picture, usize)> = Vec::new();
        for (i, laid) in look.pictures.iter().enumerate() {
            if let Some(coat) = coats.iter_mut().find(|c| c.0 == laid.picture) {
                coat.3 += 1;
                continue;
            }
            let (from, picture) = match &art {
                Some((name, picture)) if i == 0 => (format!("own {name}"), picture.clone()),
                _ => match cutter.picture(sources, map, &laid.picture) {
                    Ok(picture) => (laid.picture.path.clone(), picture),
                    Err(why) => {
                        notes.push(format!("{id} is as it was in its own sky: {why}"));
                        return Ok(Some(own));
                    }
                },
            };
            let picture = (*picture).clone().fitted()?;
            let picture = if i == 0 { fine(picture) } else { picture };
            coats.push((laid.picture.clone(), from, picture.dyed(piece.dye, look.adds, among), 1));
        }
        // The colour the first is multiplied by, on the whole.
        let means: Vec<[f32; 3]> = coats.iter().map(|c| c.2.mean()).collect();
        let times = |i: usize| means[i].map(|v| v.powi(coats[i].3 as i32));
        let rest = (1..coats.len()).map(times).fold([1.0; 3], |a, b| std::array::from_fn(|k| a[k] * b[k]));
        let mut swaps: Vec<(TagKey, TagKey, f32)> = Vec::new();
        for (i, (key, from, picture, laid)) in coats.into_iter().enumerate() {
            let lod = lod_offset(picture.width as u16, picture.height as u16);
            let called = if i == 0 { id.clone() } else { format!("{id}\\{}", i + 1) };
            // What the first is multiplied by is in how the air is put in it.
            let with = if haze.is_some() { format!("{air} {i} {:?}", rest.map(f32::to_bits)) } else { String::new() };
            let made_of = format!("{from} {} {among} {} {with}", look.adds, dye(piece.dye));
            let at = self.once(&called, made_of, || match haze {
                Some(haze) if i == 0 => haze.painted(picture, look.adds, rest, laid),
                Some(haze) if !look.adds => haze.calmed(picture, means[i]),
                _ => picture,
            });
            swaps.push((key, self.bitmaps[at].key.clone(), lod));
        }
        // The last word of the shader stays: the 3D sky knows a ring and a
        // moon by it.
        let word = cutout.shader.path.rsplit('\\').next().unwrap_or_default();
        let to = key(b"shad", &format!("{}\\shaders\\{id}\\{word}", self.folder));
        self.carried.copy_shader(&cutout.shader, to.clone(), &swaps)?;
        Ok(Some(Shader::Taken(to)))
    }
}

/// A ball seen from inside, laid as [`sky_edit::Panorama`] is: its left edge
/// is south, and it goes round by west, north and east.
pub fn dome(radius: f32) -> Shape {
    ball(radius, DOME[0], 180.0)
}

/// Its half over the horizon, laid as [`sky_edit::Overlay`] is.
pub fn overhead(radius: f32) -> Shape {
    ball(radius, DOME[0] / 2, 90.0)
}

/// So many degrees of a ball, from straight up.
fn ball(radius: f32, rings: usize, down: f32) -> Shape {
    let sides = DOME[1];
    let mut out = Shape::default();
    for i in 0..=rings {
        for j in 0..=sides {
            let (u, v) = (j as f32 / sides as f32, i as f32 / rings as f32);
            let way = sky_edit::way(180.0 - 360.0 * u, 90.0 - down * v);
            // Short of the picture's top and bottom, which are next to each
            // other when it repeats.
            let uv = [u, v.clamp(0.002, 0.998)];
            out.points.push(Point { at: way.map(|c| c * radius), normal: way.map(|c| -c), uv });
        }
    }
    let at = |i: usize, j: usize| (i * (sides + 1) + j) as u32;
    for i in 0..rings {
        for j in 0..sides {
            let [a, b, c, d] = [at(i, j), at(i, j + 1), at(i + 1, j), at(i + 1, j + 1)];
            // The poles are one point each, so half of what is there is none.
            if i > 0 {
                out.triangles.push([a, c, b]);
            }
            if i + 1 < rings || down < 180.0 {
                out.triangles.push([b, c, d]);
            }
        }
    }
    out
}

/// Which ways a point's picture runs, square to its normal.
pub(crate) fn runs(shape: &Shape) -> Vec<[[f32; 3]; 2]> {
    let mut along = vec![[0.0f32; 3]; shape.points.len()];
    for &t in &shape.triangles {
        let [a, b, c] = shape.corners(t);
        let ab: [f32; 3] = std::array::from_fn(|i| b.at[i] - a.at[i]);
        let ac: [f32; 3] = std::array::from_fn(|i| c.at[i] - a.at[i]);
        let (u1, v1) = (b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
        let (u2, v2) = (c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
        let det = u1 * v2 - u2 * v1;
        if det.abs() < 1e-12 {
            continue;
        }
        let run: [f32; 3] = std::array::from_fn(|i| (ab[i] * v2 - ac[i] * v1) / det);
        for i in t {
            let sum = &mut along[i as usize];
            *sum = std::array::from_fn(|k| sum[k] + run[k]);
        }
    }
    let unit = |v: [f32; 3]| {
        let l = long(v);
        (l > 1e-9).then(|| v.map(|c| c / l))
    };
    along
        .iter()
        .zip(&shape.points)
        .map(|(run, p)| {
            let n = unit(p.normal).unwrap_or([0.0, 0.0, 1.0]);
            let flat = |v: [f32; 3]| {
                let off = dot(v, n);
                unit(std::array::from_fn(|i| v[i] - n[i] * off))
            };
            let any = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let tangent = flat(*run).or_else(|| flat(any)).unwrap_or([1.0, 0.0, 0.0]);
            [tangent, cross(n, tangent)]
        })
        .collect()
}

/// One draw of the model: a shader and no more triangles than fit.
pub(crate) struct Chunk {
    pub shader: usize,
    pub shape: Shape,
}

/// The parts, cut so that each fits a section, and which section each is in.
pub(crate) fn sections(parts: &[Drawn], shaders: &[Shader]) -> Result<Vec<Vec<Chunk>>> {
    let mut out: Vec<Vec<Chunk>> = Vec::new();
    let (mut indices, mut points) = (MOST_INDICES, MOST_POINTS);
    for part in parts {
        let shader = shaders.iter().position(|s| *s == part.shader).unwrap_or_default();
        // A piece larger than a section goes in as many as it takes.
        for some in part.shape.triangles.chunks(MOST_INDICES / INDICES) {
            let shape = part.shape.only(some.iter().copied());
            let (more, corners) = (some.len() * INDICES, shape.points.len());
            let full = out.last().is_none_or(|s| {
                indices + more > MOST_INDICES || points + corners > MOST_POINTS || s.len() >= MOST_PARTS
            });
            if full {
                out.push(Vec::new());
                (indices, points) = (0, 0);
            }
            indices += more;
            points += corners;
            if let Some(last) = out.last_mut() {
                last.push(Chunk { shader, shape });
            }
        }
    }
    if out.len() > MOST_SECTIONS {
        let triangles: usize = parts.iter().map(|p| p.shape.triangles.len()).sum();
        return Err(bad(format!(
            "the sky has {triangles} triangles, which takes {} groups of parts, and a model has {MOST_SECTIONS}",
            out.len()
        )));
    }
    Ok(out)
}

fn section(chunks: &[Chunk]) -> Result<Geometry> {
    let mut parts = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let runs = runs(&chunk.shape);
        let small = |i: u32| u16::try_from(i).map_err(|_| bad("a part of the sky has over 65,536 points"));
        let triangles: Vec<[u16; 3]> = chunk
            .shape
            .triangles
            .iter()
            .map(|&[a, b, c]| Ok([small(a)?, small(b)?, small(c)?]))
            .collect::<Result<_>>()?;
        let vertices = chunk
            .shape
            .points
            .iter()
            .zip(&runs)
            .map(|(p, [tangent, binormal])| Vertex {
                position: p.at,
                normal: p.normal,
                binormal: *binormal,
                tangent: *tangent,
                texcoord: p.uv,
                nodes: [0, -1],
                weights: [1.0, 0.0],
            })
            .collect();
        parts.push(Part {
            flags: 0,
            shader: chunk.shader as i16,
            centroid_nodes: [0, -1],
            centroid_weights: [1.0, 0.0],
            centroid: [0.0; 3],
            vertices,
            strip: triangles_strip(&triangles),
        });
    }
    Ok(Geometry { flags: 0, parts })
}

/// The model, its materials in the order of `shaders`.
pub(crate) fn model(parts: &[Drawn], shaders: &[Shader]) -> Result<Model> {
    let geometries = sections(parts, shaders)?.iter().map(|s| section(s)).collect::<Result<Vec<_>>>()?;
    let regions = (0..geometries.len())
        .map(|i| Region {
            name: format!("sky{i}"),
            permutations: vec![Permutation { name: "default".into(), flags: 0, lods: [i as i16; 5] }],
        })
        .collect();
    // A model's base map scale multiplies its places on a picture.
    Ok(Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers: Vec::new(),
        nodes: vec![Node {
            name: "sky".into(),
            next_sibling: -1,
            first_child: -1,
            parent: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            distance_from_parent: 0.0,
        }],
        regions,
        geometries,
        // Not a `soso`, whose parts are written opaque: the sky draws only
        // transparent ones.
        shaders: shaders
            .iter()
            .map(|_| ShaderRef { group: h1_map::Group::new(b"schi"), tag: h1_map::TagId::NONE, permutation: 0 })
            .collect(),
    })
}

/// The bitmaps the templates take where they are given none, which every map
/// of the game has.
pub const FIXED: [Fixed; 4] =
    [Fixed::DefaultCube, Fixed::DefaultMultiplicative, Fixed::DefaultAdditive, Fixed::ColorWhite];

fn stem(layout: &Layout) -> TagKey {
    key(b"stem", layout.stem)
}

/// The template a dome or a mesh of its own is made on in `set`, and its tag:
/// the game's for skies, or on a map without that the one for surfaces, which
/// every map has.
fn template(set: &TagSet) -> Result<(&'static Layout, TagId)> {
    let had = |layout: &'static Layout| {
        let key = stem(layout);
        set.find(key.group, &key.path).map(|id| (layout, id))
    };
    had(&SKY_PICTURE).or_else(|| had(&ONE_ALPHA_ENV)).ok_or_else(|| bad(format!("the map has no {}", stem(&SKY_PICTURE))))
}

/// What a dome or a mesh of its own is made of: the template and the bitmaps
/// it takes.
pub fn needs() -> Vec<TagKey> {
    let fixed = FIXED.iter().map(|f| key(b"bitm", f.path()));
    std::iter::once(stem(&SKY_PICTURE)).chain(fixed).collect()
}

impl Prepared {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Two that are the same have the same.
    pub fn key(&self) -> &str {
        &self.key
    }

    fn makes_any(&self) -> bool {
        self.parts.iter().any(|p| matches!(p.shader, Shader::Made { .. }))
    }

    /// Whether a part of it is made on the game's sky template and `set` has
    /// none: it is dimmed there by the level's fog, unless one is brought.
    pub fn lacks_template(&self, set: &TagSet) -> bool {
        let sky = stem(&SKY_PICTURE);
        self.makes_any() && self.carried.get(&sky).is_none() && set.find(sky.group, &sky.path).is_none()
    }

    /// Takes the sky template along out of `src`, a map that has it.
    pub fn bring_template(&mut self, src: &mut dyn TagSource) -> Result<()> {
        self.carried.take(src, &stem(&SKY_PICTURE))
    }

    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|p| p.shape.triangles.len()).sum()
    }

    /// Puts it in `set`. What is under `reach` units from the eye would be
    /// drawn over the level, so a sky that goes with the eye is made larger
    /// about it, which looks the same.
    pub fn install(&self, set: &mut TagSet, reach: f32) -> Result<Installed> {
        if self.parts.is_empty() {
            return Err(bad("the sky has nothing in it"));
        }
        let mut bitmaps = Vec::with_capacity(self.bitmaps.len());
        for b in &self.bitmaps {
            let made = dxt5(b.picture.width, b.picture.height, &b.picture.rgba, true).map_err(of(&b.key))?;
            bitmaps.push(made.install(set, &b.key.path).map_err(of(&b.key))?);
        }
        let mut shaders: Vec<Shader> = Vec::new();
        for p in &self.parts {
            if !shaders.contains(&p.shader) {
                shaders.push(p.shader.clone());
            }
        }
        let taken = |s: &Shader| if let Shader::Taken(key) = s { Some(key.clone()) } else { None };
        let mut roots: Vec<TagKey> = shaders.iter().filter_map(taken).collect();
        // A map that has the template keeps its own.
        roots.extend(Some(stem(&SKY_PICTURE)).filter(|key| self.makes_any() && self.carried.get(key).is_some()));
        add_closure(set, &mut self.carried.source(), &roots, None).map_err(of("the sky's shaders"))?;
        let mut library = None;
        let mut ids = Vec::with_capacity(shaders.len());
        for shader in &shaders {
            ids.push(match shader {
                Shader::Taken(key) => {
                    set.find(key.group, &key.path).ok_or_else(|| bad(format!("{key} did not go into the map")))?
                }
                Shader::Made { called, bitmap } => {
                    let (layout, library) = match &mut library {
                        Some(library) => library,
                        none => none.insert(templates(set)?),
                    };
                    let picture = &self.bitmaps[*bitmap].picture;
                    let lod_offset = lod_offset(picture.width as u16, picture.height as u16);
                    let base = Bound { id: bitmaps[*bitmap], scale: [1.0, 1.0], lod_offset };
                    let what = key(b"shad", &format!("{}\\shaders\\{called}", self.folder));
                    let tree =
                        library.build(layout, &HashMap::from([(Role::Base, base)])).map_err(of(&what))?;
                    set.add_group(what.group, None, None);
                    set.add_tag(what.group, &what.path, TagPayload::Built(tree)).map_err(of(&what))?
                }
            });
        }
        let what = format!("{}\\sky", self.folder);
        let options = ModelOptions { shaders: ids, strips: true };
        let model = convert_model(&model(&self.parts, &shaders)?, "sky", &options).map_err(of("the sky's model"))?;
        let model = model.install(set, &what).map_err(of("the sky's model"))?;
        let scale = if self.follows == 1.0 { tag_writers::sky::model_scale(self.nearest, reach) } else { 1.0 };
        Ok(Installed { model, scale })
    }
}

/// The template for shaders of our own, as `set` has it.
fn templates(set: &TagSet) -> Result<(&'static Layout, Library)> {
    let (layout, stem) = template(set)?;
    let mut fixed = Vec::new();
    for f in FIXED {
        // The game's stand-ins are 8 pixels a side, but for the white one.
        let side = if f == Fixed::ColorWhite { 8 } else { 4 };
        let key = key(b"bitm", f.path());
        let id = set.find(key.group, &key.path).ok_or_else(|| bad(format!("the map has no {key}")))?;
        fixed.push((f, Bound { id, scale: [1.0, 1.0], lod_offset: lod_offset(side, side) }));
    }
    Ok((layout, Library::new(&[(layout.stem, stem)], &fixed)))
}
