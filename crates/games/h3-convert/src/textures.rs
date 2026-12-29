//! The texture pack of a structure BSP: the maps its native Halo 3
//! materials and the level's object materials read, out of the map (docs/games/h3/materials.md, "The
//! texture pack").
//!
//! | Halo 3 image 0 | Pack |
//! |---|---|
//! | `dxt1`, `dxt3`, `dxt5`, `dxn` | `Bc1`, `Bc2`, `Bc3`, `Bc5`: the blocks as read, untiled, in PC byte order |
//! | any other format | `Rgba8`, decoded by [`h3_map::bitmap::Level::to_rgba8`] (`v8u8` biased by 128, read linear) |
//! | its levels | the contiguous levels from 0 the reader gives (the mip tail's smallest are not read) |
//! | `curve` 1, 2 (gamma 2), 0 (unknown) | [`Curve::Gamma2`]; 0 is **S** |
//! | `curve` 3, 4 (linear, offset log) | [`Curve::Linear`]; offset log is a named loss |
//! | `curve` 5 | [`Curve::Srgb`] |
//!
//! A water method's arrays and cube are stacked into one 2D texture each,
//! their mips made here (`crate::water::texture`); its flat maps are packed
//! as any. A map whose image a material picks at the draw (the assault
//! rifle's digits, [`crate::shader::Stored::framed`]) is packed whole:
//! image `i` under [`frame_key`]`(map_key(path), i)`. A map that does not
//! read (a cube or array no water method names, no pixels in the map) is
//! left out and named; its materials draw the family's default for it.
//! [`array_readers`] tells the import's bitmap step which arrays and cubes
//! the lightmap bundle and the water pack read.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use level_packs::texture_pack::{Curve, Format as PackFormat, Pack, Texture};
use level_packs::water_pack::Layout;
use h3_map::FourCc;
use h3_map::bitmap::{Bitmap, Format, Kind, Pages, read_levels};
use h3_map::resource::MapSet;
use h3_tags::shader::{frame_key, map_key};

use crate::Result;
use crate::shader::{self, Chart};

/// A BSP's pack and what it left out.
#[derive(Debug, Default)]
pub struct Packed {
    pub pack: Pack,
    /// Each map packed: its Halo 3 path, its source format and the bytes
    /// it takes.
    pub maps: Vec<(String, Format, usize)>,
    /// Each map left out or packed with a loss, named.
    pub losses: Vec<String>,
}

/// The pack curve of a Halo 3 image's `curve`, and the loss when it is
/// drawn as another.
pub fn curve(raw: u8) -> (Curve, Option<&'static str>) {
    match raw {
        1 | 2 => (Curve::Gamma2, None),
        0 => (Curve::Gamma2, None),
        3 => (Curve::Linear, None),
        4 => (Curve::Linear, Some("curve offset_log: read as linear")),
        5 => (Curve::Srgb, None),
        _ => (Curve::Gamma2, Some("an unknown curve: read as gamma 2")),
    }
}

/// The maps of `bsp`'s render methods that the native family draws, of
/// the render methods named `objects` (the level's object models'
/// materials, [`shader::find`]; one not in the map is skipped) and of the
/// scenario's decal systems the decal family draws
/// ([`crate::decals::methods`]), in path order: every bitmap
/// [`shader::stored`] names.
pub fn map_paths<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, objects: &[String]) -> Result<BTreeMap<String, Vec<String>>> {
    Ok(paths(set, bsp, objects)?.0)
}

/// [`map_paths`], and the bitmaps of them whose image a material picks at
/// the draw ([`shader::Stored::framed`]): the pack holds each of their
/// images.
pub fn paths<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, objects: &[String]) -> Result<(BTreeMap<String, Vec<String>>, BTreeSet<String>)> {
    let plan = texture_plan(set, &[bsp], objects)?;
    Ok((plan.by_path, plan.framed))
}

#[derive(Default)]
struct TexturePlan {
    by_path: BTreeMap<String, Vec<String>>,
    framed: BTreeSet<String>,
    layouts: BTreeMap<String, Layout>,
}

impl TexturePlan {
    fn layout(&mut self, path: &str, layout: Layout) -> Result<()> {
        if let Some(old) = self.layouts.get(path) {
            if *old != layout {
                return Err(crate::invalid(format!("{path}: incompatible texture layouts {old:?} and {layout:?}")));
            }
        } else {
            self.layouts.insert(path.to_owned(), layout);
        }
        Ok(())
    }
}

/// Collect all members before decoding any image. A method shared across
/// structures is read once and an animated map keeps all requested frames.
fn texture_plan<R: Read + Seek>(set: &mut MapSet<R>, bsps: &[usize], objects: &[String]) -> Result<TexturePlan> {
    let mut plan = TexturePlan::default();
    let scnr = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scenario = set.main.read_typed(scnr)?;
    let entries = scenario.root.block("structure_bsps").unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut methods = Vec::new();
    for &bsp in bsps {
        if let Some(entry) = entries.get(bsp)
            && let Some(path) = crate::lighting::reflections::group(set, entry)?
        {
            plan.layout(&path, Layout::Cube)?;
            plan.framed.insert(path.clone());
            plan.by_path.entry(path).or_default().push(format!("BSP {bsp} reflection probes"));
        }
        for (name, id) in crate::structure::render_methods(set, bsp)? {
            if seen.insert(id.0) {
                methods.push((name, id));
            }
        }
    }
    for name in objects {
        if methods.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            continue;
        }
        if let Some(id) = shader::find(&set.main, name) && seen.insert(id.0) {
            methods.push((name.clone(), id));
        }
    }
    let mut has_water = false;
    for (name, id) in methods {
        if set.main.tag_group(id).ok() == FourCc::new(crate::water::RMW) {
            has_water = true;
            let Ok((_, maps, _)) = crate::water::look(&mut set.main, id) else { continue };
            for (p, layout) in maps {
                plan.layout(&p, layout)?;
                let users = plan.by_path.entry(p).or_default();
                if !users.contains(&name) {
                    users.push(name.clone());
                }
            }
            continue;
        }
        let Ok(family) = shader::family_of(&mut set.main, id) else { continue };
        let rm = shader::read(&mut set.main, id)?;
        let s = shader::stored(family, &rm.picks, &rm.params, Chart::None);
        for cube in &s.cubes {
            plan.layout(cube, Layout::Cube)?;
        }
        plan.framed.extend(s.framed);
        for p in s.bitmaps {
            let users = plan.by_path.entry(p).or_default();
            if !users.contains(&name) {
                users.push(name.clone());
            }
        }
    }
    // A BSP with water also holds the ripple pass's pattern array
    // (`water::ripples`).
    if has_water {
        plan.layout(crate::water::RIPPLE_PATTERN, Layout::Array)?;
        plan.by_path.entry(crate::water::RIPPLE_PATTERN.to_owned()).or_default().push("water ripples".to_owned());
    }
    // The scenario's decals the decal family draws (docs/games/h3/decals.md),
    // and the plants drawn as geometry (docs/games/h3/plants.md).
    let plants = crate::plants::field::methods(set)?;
    for (name, s) in crate::decals::methods(&mut set.main)?.into_iter().chain(plants) {
        for cube in &s.cubes {
            plan.layout(cube, Layout::Cube)?;
        }
        plan.framed.extend(s.framed);
        for p in s.bitmaps {
            let users = plan.by_path.entry(p).or_default();
            if !users.contains(&name) {
                users.push(name.clone());
            }
        }
    }
    Ok(plan)
}

/// The array and cube map bitmaps another output of the import reads, by
/// lower-case path, with the reader named: the lightmap bundle's SH and
/// dominant light arrays ([`crate::lighting::array_bitmaps`]) and each water
/// method's arrays and cube ([`crate::water::look`]). The bitmap step leaves
/// these out of the Halo 2 tags by name (docs/games/h3/bitmaps.md, "Arrays").
pub fn array_readers<R: Read + Seek>(set: &mut MapSet<R>) -> Result<BTreeMap<String, &'static str>> {
    let mut out = BTreeMap::new();
    let scnr = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scenario = set.main.read_typed(scnr)?;
    for entry in scenario.root.block("structure_bsps").unwrap_or_default() {
        if let Some(path) = crate::lighting::reflections::group(set, entry)? {
            out.insert(path, "stacked into the texture pack as cluster reflection probes (h3_convert::lighting)");
        }
    }
    for id in crate::lighting::array_bitmaps(set)? {
        if let Some(name) = set.main.tag_name(id) {
            out.insert(name.to_ascii_lowercase(), "read by the lightmap bundle (h3_convert::lighting)");
        }
    }
    let methods = set.main.tags_of_group(FourCc::new(crate::water::RMW).expect("fourcc"));
    if !methods.is_empty() {
        out.insert(crate::water::RIPPLE_PATTERN.to_owned(), "stacked into the water pack's ripples (h3_convert::water::ripples)");
    }
    for id in methods {
        let Ok((_, maps, _)) = crate::water::look(&mut set.main, id) else { continue };
        for (path, layout) in maps {
            if matches!(layout, Layout::Array | Layout::Cube) {
                out.insert(path.to_ascii_lowercase(), "stacked into the water pack (h3_convert::water)");
            }
        }
    }
    for id in set.main.tags_of_group(FourCc::new(shader::RMTR).expect("fourcc")) {
        for path in terrain_cubes(set, id) {
            out.insert(path.to_ascii_lowercase(), "stacked into the texture pack as a terrain's environment cube (h3_convert::shader)");
        }
    }
    Ok(out)
}

/// The cube maps the terrain render method `id` reads (its
/// `environment_map`, [`shader::Stored::cubes`]); none for any other method.
fn terrain_cubes<R: Read + Seek>(set: &mut MapSet<R>, id: h3_map::TagId) -> Vec<String> {
    if set.main.tag_group(id).ok() != FourCc::new(shader::RMTR) {
        return Vec::new();
    }
    let Ok(family) = shader::family_of(&mut set.main, id) else { return Vec::new() };
    let Ok(rm) = shader::read(&mut set.main, id) else { return Vec::new() };
    shader::stored(family, &rm.picks, &rm.params, Chart::None).cubes
}

/// Image 0 of the bitmap at `path` as a pack texture.
pub fn texture<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str) -> std::result::Result<(Texture, Format, Option<&'static str>), String> {
    image(set, pages, path, 0)
}

/// The images of the bitmap at `path`.
pub fn image_count<R: Read + Seek>(set: &mut MapSet<R>, path: &str) -> std::result::Result<usize, String> {
    let id = set.main.find_tag(path, FourCc::new("bitm").expect("fourcc")).ok_or("no such bitmap in the map")?;
    let tag = set.main.read_typed(id).map_err(|e| e.to_string())?;
    Ok(Bitmap::read(&tag).map_err(|e| e.to_string())?.images.len())
}

/// Whether a 2D map can be read from an image of `kind`. A cube gives its
/// first face, which starts at the texture's own address (020_base's blank
/// monitor screens name one).
fn has_flat_face(kind: Kind) -> bool {
    matches!(kind, Kind::D2 | Kind::Cube)
}

/// Image `index` of the bitmap at `path` as a pack texture, under its
/// [`frame_key`] (image 0's is the path's [`map_key`]).
pub fn image<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str, index: usize) -> std::result::Result<(Texture, Format, Option<&'static str>), String> {
    let id = set.main.find_tag(path, FourCc::new("bitm").expect("fourcc")).ok_or("no such bitmap in the map")?;
    let tag = set.main.read_typed(id).map_err(|e| e.to_string())?;
    let bm = Bitmap::read(&tag).map_err(|e| e.to_string())?;
    let img = bm.images.get(index).ok_or_else(|| format!("no image {index} of {}", bm.images.len()))?.clone();
    if !has_flat_face(img.kind) {
        return Err(format!("image {index} is {:?}, not a 2D texture", img.kind));
    }
    let (zone, play) = (set.main.zone().map_err(|e| e.to_string())?, set.main.play().map_err(|e| e.to_string())?);
    let mut levels = read_levels(set, &play, &zone, pages, &bm, id, index).map_err(|e| e.to_string())?;
    levels.retain(|l| l.face == 0);
    levels.sort_by_key(|l| l.level);
    let format = match img.format {
        Format::Dxt1 => PackFormat::Bc1,
        Format::Dxt3 => PackFormat::Bc2,
        Format::Dxt5 => PackFormat::Bc3,
        Format::Dxn => PackFormat::Bc5,
        _ => PackFormat::Rgba8,
    };
    let (curve, loss) = curve(img.curve);
    // A signed bump map (`v8u8`, biased by the reader) is a vector, not a
    // colour: read it linear, as the water pack does.
    let (curve, loss) = if img.format == Format::V8U8 { (Curve::Linear, None) } else { (curve, loss) };
    let mut t = Texture { key: frame_key(map_key(path), index as u32), width: img.width, height: img.height, format, curve, levels: Vec::new() };
    for (m, l) in levels.into_iter().enumerate() {
        if l.level as usize != m || (l.width, l.height) != t.level_size(m) || m >= 16 {
            break;
        }
        let bytes = if format == PackFormat::Rgba8 { l.to_rgba8().map_err(|e| e.to_string())? } else { l.data };
        if bytes.len() != format.level_len(l.width, l.height) {
            break;
        }
        t.levels.push(bytes);
    }
    if t.levels.is_empty() {
        return Err("level 0 does not read".into());
    }
    Ok((t, img.format, loss))
}

/// The texture pack of structure BSP `bsp`, whose structure checksum is
/// `checksum`: its native materials' maps and those of the render methods
/// `objects` names (the level's object materials, drawn while the BSP is
/// loaded; docs/games/h3/materials.md, "Object materials").
pub fn pack<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, checksum: u32, objects: &[String]) -> Result<Packed> {
    let mut packs = BspPacks::new(set);
    packs.build(bsp, checksum, objects)?;
    Ok(packs.current)
}

/// Pack the active source structures and the shared objects under the checksum
/// used by the composed structure and its lighting bundle.
pub fn pack_zone<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &crate::structure::zone::Geometry,
    objects: &[String],
) -> Result<Packed> {
    let members: Vec<_> = zone.members.iter().map(|m| m.source.bsp_index).collect();
    let mut packs = BspPacks::new(set);
    packs.build_members(&members, zone.structure.checksum, objects)?;
    Ok(packs.current)
}

/// A single map's sequence of packs. Retain the most recent successful
/// pack until its successor takes the common mip buffers. Borrowing the
/// map keeps identical paths in different maps from aliasing.
pub struct BspPacks<'a, R> {
    set: &'a mut MapSet<R>,
    current: Packed,
    frames: Vec<Frame>,
}

struct Frame {
    path: String,
    index: usize,
    layout: Layout,
    loss: Option<&'static str>,
}

type Decoded = (Texture, Format, Option<&'static str>);

impl<'a, R: Read + Seek> BspPacks<'a, R> {
    pub fn new(set: &'a mut MapSet<R>) -> Self {
        Self { set, current: Packed::default(), frames: Vec::new() }
    }

    /// Each call builds its own material plan, checksum, order and diagnostics.
    pub fn build(&mut self, bsp: usize, checksum: u32, objects: &[String]) -> Result<&Packed> {
        self.build_members(&[bsp], checksum, objects)?;
        Ok(&self.current)
    }

    fn build_members(&mut self, bsps: &[usize], checksum: u32, objects: &[String]) -> Result<()> {
        let TexturePlan { layouts, by_path, framed } = texture_plan(self.set, bsps, objects)?;
        let old = std::mem::take(&mut self.current);
        let mut previous: BTreeMap<_, _> = self.frames.drain(..)
            .zip(old.maps).zip(old.pack.textures)
            .map(|((frame, (_, source, _)), texture)| {
                ((frame.path, frame.index), (frame.layout, (texture, source, frame.loss)))
            })
            .collect();
        let mut pages = Pages::default();
        let mut out = Packed { pack: Pack { structure_checksum: checksum, textures: Vec::new() }, ..Default::default() };
        let mut frames = Vec::new();
        for (path, users) in by_path {
            let layout = layouts.get(&path).copied().unwrap_or(Layout::Flat);
            let count = if framed.contains(&path) { image_count(self.set, &path).unwrap_or(1).max(1) } else { 1 };
            for index in 0..count {
                let cached = previous.remove(&(path.clone(), index));
                let read = reuse_or_decode(cached, layout, || {
                    if layout == Layout::Flat {
                        image(self.set, &mut pages, &path, index)
                    } else {
                        crate::water::texture_at(self.set, &mut pages, &path, layout, index).map(|(t, f, _)| (t, f, None))
                    }
                });
                match read {
                    Ok((t, source, loss)) => {
                        if let Some(why) = loss {
                            out.losses.push(format!("{path}: {why}"));
                        }
                        let name = if index == 0 { path.clone() } else { format!("{path} image {index}") };
                        frames.push(Frame { path: path.clone(), index, layout, loss });
                        out.maps.push((name, source, t.bytes()));
                        out.pack.textures.push(t);
                    }
                    Err(why) => out.losses.push(format!("{path} image {index} (for {}): {why}; drawn as the family's default", users.join(", "))),
                }
            }
        }
        self.current = out;
        self.frames = frames;
        Ok(())
    }
}

fn reuse_or_decode(
    cached: Option<(Layout, Decoded)>,
    layout: Layout,
    decode: impl FnOnce() -> std::result::Result<Decoded, String>,
) -> std::result::Result<Decoded, String> {
    match cached {
        Some((old, image)) if old == layout => Ok(image),
        _ => decode(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_water_image_requires_a_consistent_layout() {
        let mut plan = TexturePlan::default();
        plan.layout("water", Layout::Array).unwrap();
        plan.layout("water", Layout::Array).unwrap();
        assert_eq!(plan.layouts.len(), 1);
        assert!(plan.layout("water", Layout::Cube).is_err());
        assert_eq!(plan.layouts["water"], Layout::Array);
    }

    #[test]
    fn a_2d_map_naming_a_cube_reads_a_face_and_an_array_is_refused() {
        assert!(has_flat_face(Kind::D2) && has_flat_face(Kind::Cube));
        assert!(!has_flat_face(Kind::Array));
    }

    #[test]
    fn only_matching_layouts_reuse_mips_and_curve_losses() {
        let texture = Texture {
            key: 1, width: 1, height: 1, format: PackFormat::Rgba8, curve: Curve::Linear,
            levels: vec![vec![0, 1, 2, 3]],
        };
        let ptr = texture.levels[0].as_ptr();
        let cached = (texture, Format::V8U8, Some("curve"));
        let reused = reuse_or_decode(Some((Layout::Flat, cached)), Layout::Flat, || panic!("decoded twice")).unwrap();
        assert_eq!(reused.0.levels[0].as_ptr(), ptr);
        assert_eq!(reused.2, Some("curve"));
        let changed = reuse_or_decode(Some((Layout::Flat, reused)), Layout::Cube, || Err("decode cube".into()));
        assert_eq!(changed.unwrap_err(), "decode cube");
    }

    #[test]
    #[ignore = "reads the Halo 3 disc ($H3_ISO)"]
    fn disc_sierra_shared_mips_keep_the_next_pack_identical() {
        let path = crate::tests::iso_path().expect("set H3_ISO");
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let mut set = h3_map::disc::open_set(open, "010_jungle").unwrap();
        let cold = pack(&mut set, 1, 42, &[]).unwrap();
        let mut packs = BspPacks::new(&mut set);
        let first = packs.build(0, 41, &[]).unwrap();
        let buffers: BTreeMap<_, _> = first.pack.textures.iter().map(|t| (t.key, t.levels[0].as_ptr())).collect();
        let reused = packs.build(1, 42, &[]).unwrap();
        assert!(reused.pack.textures.iter().any(|t| buffers.get(&t.key) == Some(&t.levels[0].as_ptr())));
        assert_eq!(reused.maps, cold.maps);
        assert_eq!(reused.losses, cold.losses);
        assert_eq!(reused.pack.structure_checksum, cold.pack.structure_checksum);
        assert_eq!(reused.pack.textures.len(), cold.pack.textures.len());
        for (a, b) in reused.pack.textures.iter().zip(&cold.pack.textures) {
            assert!(a == b, "texture mismatch for key {}", b.key);
        }
    }
}
