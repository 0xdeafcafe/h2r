//! Guilty Spark as the person's Halo 2 has him (docs/apps/studio/spark.md,
//! "His model"): his render model as `app/extract/model.rs` reads one, his
//! skin, what his metal mirrors, and the sound he flies with.
//!
//! | Shader | What it is on him |
//! |---|---|
//! | `monitor` | His metal. The skin's alpha is how much of a mirror it is |
//! | `monitor_illum` | The bars that glow. Its picture is plain white, so they are painted from a strip below the skin ([`Strip`]) |
//! | `monitor_lens` | The glass over his eye. It is left out, for the light in his eye is drawn anew; it says where his eye is ([`eye_lands`]) |

use std::io::{Read, Seek};
use std::path::Path;

use assets::ResourceFiles;
use cmd_live::live_models::Res;
use editor_core::MapSource;
use map::{Map, TagId};
use native_render::load;
use spark_motion::monitor::{EYE, HALF};
use spark_portrait::{Him, METAL, Rgba, Vertex};
use tags::geometry::Vertices;
use tags::model::RenderModelGeometry;
use tags::sound::Gestalt;

use super::Whole;
use super::super::audition::{Raw, decode_permutation, load_tables, needs_executable};
use super::super::spark_sound::Hum;
use super::super::{halo2_disc, tag_browse};

/// The levels he is looked for in first. Any other may have him too.
const LEVELS: [&str; 2] = ["07a_highcharity", "08b_deltacontrol"];
/// His render model.
const TAG: &str = "objects\\characters\\monitor\\monitor";
/// Where the take of the sound he flies with lies.
const HUM: &str = "sound\\vehicles\\monitor\\monitor_move\\";
/// Where the cubes that metal mirrors lie.
const MIRRORS: &str = "\\reflection_maps\\";
/// The least of the sound that is kept, in seconds: it is a loop, and each
/// swell of it begins at another place.
const LONG: usize = 4;
/// How far from [`EYE`] his eye may lie, in halves of him.
const NEAR: f32 = 0.06;
/// What glows is as bright as can be: the shader has the colour.
const LIT: [u8; 4] = [255; 4];

/// Him from the disc image, the disc's folder or the folder of maps at `from`.
pub(super) fn read(from: &Path) -> Result<Whole, String> {
    let at = halo2_disc::shared(from).ok_or_else(|| format!("{} has no maps beside it", from.display()))?;
    let source = MapSource::open(&at).map_err(|e| format!("{} did not open: {e:#}", at.display()))?;
    let mut why = None;
    for level in ordered(source.map_names()) {
        match in_level(&source, &level, from) {
            Ok(Some(whole)) => return Ok(whole),
            Ok(None) => {}
            Err(e) => {
                why.get_or_insert(format!("{level}: {e}"));
            }
        }
    }
    Err(why.unwrap_or_else(|| "This Halo 2 has none of the levels he is in".to_owned()))
}

/// `names` with [`LEVELS`] first.
fn ordered(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|name| LEVELS.iter().position(|level| level.eq_ignore_ascii_case(name)).unwrap_or(LEVELS.len()));
    names
}

/// Him from one level, or nothing where he is not in it.
fn in_level(source: &MapSource, level: &str, disc: &Path) -> Result<Option<Whole>, String> {
    let mut map = source.open_map(level).map_err(|e| format!("{e:#}"))?;
    let Some(model) = find(&map, b"mode", |name| name.eq_ignore_ascii_case(TAG)) else { return Ok(None) };
    let mut files = tag_browse::source_raw_files(source, level);
    let him = monitor(&mut map, &mut files, model)?;
    Ok(Some((him, hum(&mut map, &mut files, disc))))
}

fn find<R: Read + Seek>(map: &Map<R>, group: &[u8; 4], named: impl Fn(&str) -> bool) -> Option<TagId> {
    map.tags().iter().find(|t| t.group.0 == *group && t.name.as_deref().is_some_and(&named)).map(|t| t.id)
}

fn monitor<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, model: TagId) -> Result<Him, String> {
    let read = RenderModelGeometry::read(map, model, &mut Res(files)).map_err(|e| format!("his model does not read: {e}"))?;
    let middle = read.nodes.first().map_or([0.0; 3], |n| n.wire.translation);
    let mut skin = None;
    let mut parts = Vec::new();
    for region in &read.regions {
        let Some(section) = region.permutations.first().and_then(|p| p.best_section()).and_then(|n| read.sections.get(n)) else { continue };
        for part in section.geometry.parts.iter().filter(|p| p.is_drawn()) {
            let shader = read.materials.get(usize::from(part.material)).ok_or("a part of him has no shader")?.shader.id;
            let name = map.tag(shader).ok().and_then(|t| t.name.clone()).unwrap_or_default();
            let of = Of::named(&name).ok_or_else(|| format!("he wears a shader ick does not know, {name}"))?;
            if of == Of::Metal {
                skin = Some(shader);
            }
            parts.push(Part { of, vertices: &section.vertices, triangles: section.geometry.part_triangles(part) });
        }
    }
    let skin = skin.ok_or("his model has no metal")?;
    eye_lands(&parts, middle)?;

    let picture = load::base_map(map, skin).ok_or("his metal has no skin")?;
    let picture = faces(map, files, picture).map_err(|e| format!("his skin does not read: {e}"))?;
    let picture = picture.into_iter().next().ok_or("his skin has no picture")?;
    let (_, worn) = load::shader_bitmaps(map, skin).map_err(|e| format!("his shader does not read: {e}"))?;
    let is_mirror = |id: &TagId| map.tag(*id).ok().and_then(|t| t.name.as_deref()).is_some_and(|name| name.to_ascii_lowercase().contains(MIRRORS));
    let cube = worn.into_iter().find(is_mirror).ok_or("his shader has no mirror")?;
    let cube = faces(map, files, cube).map_err(|e| format!("what he mirrors does not read: {e}"))?;
    let cube = <[Rgba; 6]>::try_from(cube).map_err(|cube| format!("what he mirrors has {} sides, not six", cube.len()))?;

    let strip = Strip::below(picture.size);
    let (vertices, indices) = joined(&parts, &strip)?;
    let sorts = Rgba { size: picture.size, bytes: picture.bytes.chunks_exact(4).flat_map(|p| [p[3], 0, 0, 255]).collect() };
    let (base, sorts) = (strip.painted(&picture, LIT), strip.painted(&sorts, [0, 255, 0, 255]));
    Ok(Him { vertices, indices, middle, base, sorts, room: stood_up(&cube)?, mirror: METAL })
}

/// The first image of a bitmap at its largest: one picture, or a cube's six.
fn faces<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, bitmap: TagId) -> Result<Vec<Rgba>, String> {
    let image = tags::Image::read(map, bitmap, 0).map_err(|e| e.to_string())?;
    let read = assets::decode_image(&image, files).map_err(|e| e.to_string())?;
    let mut faces: Vec<_> = read.levels.into_iter().filter(|l| l.level == 0).collect();
    faces.sort_by_key(|l| l.face);
    Ok(faces.into_iter().map(|l| Rgba { size: [l.width, l.height], bytes: l.rgba }).collect())
}

/// What a part of him is made of, by its shader's name.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    Metal,
    Glow,
    Lens,
}

impl Of {
    fn named(shader: &str) -> Option<Self> {
        match shader.rsplit('\\').next()?.to_ascii_lowercase().as_str() {
            "monitor" => Some(Self::Metal),
            "monitor_illum" => Some(Self::Glow),
            "monitor_lens" => Some(Self::Lens),
            _ => None,
        }
    }
}

struct Part<'a> {
    of: Of,
    /// All of its section's.
    vertices: &'a Vertices,
    triangles: Vec<[u16; 3]>,
}

/// His model has to have the axes and the size the poses are made for:
/// forward, left and up, in the units of [`HALF`]. The glass over his eye
/// lies at [`EYE`] when it has.
fn eye_lands(parts: &[Part], middle: [f32; 3]) -> Result<(), String> {
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for part in parts.iter().filter(|p| p.of == Of::Lens) {
        for at in part.triangles.iter().flatten().filter_map(|&i| part.vertices.positions.get(usize::from(i))) {
            low = std::array::from_fn(|i| low[i].min(at[i]));
            high = std::array::from_fn(|i| high[i].max(at[i]));
        }
    }
    if low[0] > high[0] {
        return Err("his model has no eye".to_owned());
    }
    let [right, up, front] = EYE;
    let off = [front, right, up];
    let off: [f32; 3] = std::array::from_fn(|i| ((low[i] + high[i]) * 0.5 - middle[i]) / HALF - off[i]);
    if off.iter().map(|v| v * v).sum::<f32>().sqrt() > NEAR {
        return Err("his model has another shape: his eye is not where it should be".to_owned());
    }
    Ok(())
}

/// The metal and what glows as one stiff model, painted from the one picture
/// [`Strip`] makes.
fn joined(parts: &[Part], strip: &Strip) -> Result<(Vec<Vertex>, Vec<u32>), String> {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for part in parts.iter().filter(|p| p.of != Of::Lens) {
        let from = part.vertices;
        let mut at = vec![None; from.positions.len()];
        for &corner in part.triangles.iter().flatten() {
            let corner = usize::from(corner);
            let slot = at.get_mut(corner).ok_or("his model names a point it does not have")?;
            if slot.is_none() {
                let normal = *from.normals.get(corner).ok_or("his model does not say which way it faces")?;
                let uv = match part.of {
                    Of::Glow => strip.lit(),
                    _ => strip.skin(*from.texcoords.get(corner).ok_or("his model does not say how his skin lies")?)?,
                };
                *slot = Some(vertices.len() as u32);
                vertices.push(Vertex { position: from.positions[corner], normal, uv });
            }
            indices.extend(*slot);
        }
    }
    if indices.is_empty() {
        return Err("his model has nothing to draw".to_owned());
    }
    Ok((vertices, indices))
}

/// His skin with a strip below it for what glows. The sampler repeats, so
/// rows of the skin go on past each of its ends: the light in the strip does
/// not run into its first and last rows where he is drawn small.
struct Strip {
    size: [u32; 2],
    /// Rows of the skin that go on past each end.
    more: u32,
    /// Rows that glow.
    glow: u32,
}

impl Strip {
    fn below(size: [u32; 2]) -> Self {
        Self { size, more: (size[1] / 16).max(1), glow: (size[1] / 8).max(1) }
    }

    fn tall(&self) -> u32 {
        self.size[1] + 2 * self.more + self.glow
    }

    /// Where a place on the skin is in the whole.
    fn skin(&self, [u, v]: [f32; 2]) -> Result<[f32; 2], String> {
        let more = self.more as f32 / self.size[1] as f32;
        if !(-more..=1.0 + more).contains(&v) {
            return Err("his skin goes on past its picture".to_owned());
        }
        Ok([u, v * self.size[1] as f32 / self.tall() as f32])
    }

    /// The middle of what glows. All of a part that glows is painted from
    /// this one place.
    fn lit(&self) -> [f32; 2] {
        [0.5, ((self.size[1] + self.more) as f32 + self.glow as f32 * 0.5) / self.tall() as f32]
    }

    fn painted(&self, skin: &Rgba, lit: [u8; 4]) -> Rgba {
        let [wide, high] = self.size;
        let row = |y: u32| {
            let from = (y * wide * 4) as usize;
            skin.bytes[from..from + (wide * 4) as usize].to_vec()
        };
        let bytes = (0..self.tall()).flat_map(|y| match y {
            y if y < high => row(y),
            y if y < high + self.more => row(y - high),
            y if y < high + self.more + self.glow => lit.repeat(wide as usize),
            y => row(y + high - self.tall()),
        });
        Rgba { size: [wide, self.tall()], bytes: bytes.collect() }
    }
}

/// A cube of the game's, whose axes are forward, left and up, as
/// [`Him::room`] has it: right, up and towards the person, who sees his left
/// at their right.
fn stood_up(cube: &[Rgba; 6]) -> Result<[Rgba; 6], String> {
    let side = cube[0].size[0];
    if side == 0 || cube.iter().any(|face| face.size != [side; 2]) {
        return Err("the sides of what he mirrors are not alike".to_owned());
    }
    let most = side as i32;
    Ok(std::array::from_fn(|face| {
        let bytes = (0..most * most).flat_map(|n| {
            // From the middle of the side, in halves of a pixel.
            let (a, b) = (2 * (n % most) + 1 - most, 2 * (n / most) + 1 - most);
            let [right, up, near] = towards(face, a, b, most);
            let (face, a, b) = seen([near, right, up], most);
            let at = (((b + most - 1) / 2 * most + (a + most - 1) / 2) * 4) as usize;
            <[u8; 4]>::try_from(&cube[face].bytes[at..at + 4]).unwrap_or_default()
        });
        Rgba { size: [side; 2], bytes: bytes.collect() }
    }))
}

/// Which way the place `a` across and `b` down on side `face` of a cube lies.
fn towards(face: usize, a: i32, b: i32, most: i32) -> [i32; 3] {
    match face {
        0 => [most, -b, -a],
        1 => [-most, -b, a],
        2 => [a, most, b],
        3 => [a, -most, -b],
        4 => [a, -b, most],
        _ => [-a, -b, -most],
    }
}

/// The side seen that way, and the place on it: [`towards`] turned round.
fn seen([x, y, z]: [i32; 3], most: i32) -> (usize, i32, i32) {
    match [x, y, z] {
        [x, ..] if x == most => (0, -z, -y),
        [x, ..] if x == -most => (1, z, -y),
        [_, y, _] if y == most => (2, x, z),
        [_, y, _] if y == -most => (3, x, -z),
        [.., z] if z == most => (4, x, -y),
        _ => (5, -x, -y),
    }
}

/// The sound he flies with, or why he has none.
fn hum<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, disc: &Path) -> Result<Hum, String> {
    let is_his = |name: &str| name.get(..HUM.len()).is_some_and(|start| start.eq_ignore_ascii_case(HUM));
    let tag = find(map, b"snd!", is_his).ok_or("This Halo 2 has no sound of his")?;
    take(map, files, disc, tag).map_err(|e| format!("His sound does not read: {e}"))
}

fn take<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, disc: &Path, tag: TagId) -> Result<Hum, String> {
    let header = tags::sound::read_header(map, tag).map_err(|e| e.to_string())?;
    let gestalt = Gestalt::read(map).map_err(|e| e.to_string())?;
    let sound = gestalt.resolve(&header).map_err(|e| e.to_string())?;
    let first = sound.ranges.iter().find_map(|r| r.permutations.first()).ok_or("it has no take")?;
    let tables = if needs_executable(&header) {
        Some(load_tables(&halo2_disc::executable(disc)?.1).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let clip = decode_permutation(&header, &gestalt, first, &mut Raw(files), tables.as_ref()).map_err(|e| e.to_string())?;
    let samples: Vec<f32> = clip.pcm.chunks_exact(usize::from(clip.channels.max(1))).map(|frame| f32::from(frame[0]) / 32768.0).collect();
    if samples.is_empty() {
        return Err("there is nothing in it".to_owned());
    }
    Ok(Hum::new(clip.rate, round(samples, clip.rate as usize * LONG)))
}

/// The loop as often as it takes to be `least` samples.
fn round(once: Vec<f32>, least: usize) -> Vec<f32> {
    let times = least.div_ceil(once.len().max(1)).max(1);
    once.repeat(times)
}

#[cfg(test)]
#[path = "halo2_tests.rs"]
mod tests;
