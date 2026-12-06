//! The texture pack of a structure BSP: the maps its native Halo 3
//! materials and the level's object materials read, out of the map (docs/tools/h3/materials.md, "The
//! texture pack").
//!
//! | Halo 3 image 0 | Pack |
//! |---|---|
//! | `dxt1`, `dxt3`, `dxt5`, `dxn` | `Bc1`, `Bc2`, `Bc3`, `Bc5`: the blocks as read, untiled, in PC byte order |
//! | any other format | `Rgba8`, decoded by [`h3map::bitmap::Level::to_rgba8`] |
//! | its levels | the contiguous levels from 0 the reader gives (the mip tail's smallest are not read) |
//! | `curve` 1, 2 (gamma 2), 0 (unknown) | [`Curve::Gamma2`]; 0 is **S** |
//! | `curve` 3, 4 (linear, offset log) | [`Curve::Linear`]; offset log is a named loss |
//! | `curve` 5 | [`Curve::Srgb`] |
//!
//! A water method's arrays and cube are stacked into one 2D texture each,
//! their mips made here (`crate::water::texture`); its flat maps are packed
//! as any. A map that does not read (a cube or array no water method names,
//! an interleaved texture, no pixels) is left out and named; its materials
//! draw the family's default for it.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use content::texture_pack::{Curve, Format as PackFormat, Pack, Texture};
use content::water_pack::Layout;
use h3map::FourCc;
use h3map::bitmap::{Bitmap, Format, Kind, Pages, read_levels};
use h3map::resource::MapSet;
use tags::h3_shader::map_key;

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
    let mut by_path: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut methods = crate::structure::render_methods(set, bsp)?;
    for name in objects {
        if methods.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            continue;
        }
        if let Some(id) = shader::find(&set.main, name) {
            methods.push((name.clone(), id));
        }
    }
    for (name, id) in methods {
        if set.main.tag_group(id).ok() == FourCc::new(crate::water::RMW) {
            let Ok((_, maps, _)) = crate::water::look(&mut set.main, id) else { continue };
            for (p, _) in maps {
                let users = by_path.entry(p).or_default();
                if !users.contains(&name) {
                    users.push(name.clone());
                }
            }
            continue;
        }
        let Ok(family) = shader::family_of(&mut set.main, id) else { continue };
        let rm = shader::read(&mut set.main, id)?;
        let s = shader::stored(family, &rm.picks, &rm.params, Chart::None);
        for p in s.bitmaps {
            let users = by_path.entry(p).or_default();
            if !users.contains(&name) {
                users.push(name.clone());
            }
        }
    }
    // The scenario's decals the decal family draws (docs/tools/h3/decals.md).
    for (name, s) in crate::decals::methods(&mut set.main)? {
        for p in s.bitmaps {
            let users = by_path.entry(p).or_default();
            if !users.contains(&name) {
                users.push(name.clone());
            }
        }
    }
    Ok(by_path)
}

/// How the water methods of `bsp` lay out each map they name.
fn water_layouts<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize) -> Result<BTreeMap<String, Layout>> {
    let mut out = BTreeMap::new();
    for (_, id) in crate::structure::render_methods(set, bsp)? {
        if set.main.tag_group(id).ok() != FourCc::new(crate::water::RMW) {
            continue;
        }
        if let Ok((_, maps, _)) = crate::water::look(&mut set.main, id) {
            out.extend(maps);
        }
    }
    Ok(out)
}

/// Image 0 of the bitmap at `path` as a pack texture.
pub fn texture<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str) -> std::result::Result<(Texture, Format, Option<&'static str>), String> {
    let id = set.main.find_tag(path, FourCc::new("bitm").expect("fourcc")).ok_or("no such bitmap in the map")?;
    let tag = set.main.read_typed(id).map_err(|e| e.to_string())?;
    let bm = Bitmap::read(&tag).map_err(|e| e.to_string())?;
    let img = bm.images.first().ok_or("a bitmap with no image")?.clone();
    if img.kind != Kind::D2 {
        return Err(format!("image 0 is {:?}, not a 2D texture", img.kind));
    }
    let (zone, play) = (set.main.zone().map_err(|e| e.to_string())?, set.main.play().map_err(|e| e.to_string())?);
    let mut levels = read_levels(set, &play, &zone, pages, &bm, id, 0).map_err(|e| e.to_string())?;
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
    let mut t = Texture { key: map_key(path), width: img.width, height: img.height, format, curve, levels: Vec::new() };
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
/// loaded; docs/tools/h3/materials.md, "Object materials").
pub fn pack<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, checksum: u32, objects: &[String]) -> Result<Packed> {
    let mut out = Packed { pack: Pack { structure_checksum: checksum, textures: Vec::new() }, ..Default::default() };
    let mut pages = Pages::default();
    let layouts = water_layouts(set, bsp)?;
    for (path, users) in map_paths(set, bsp, objects)? {
        let read = match layouts.get(&path) {
            Some(&layout) if layout != Layout::Flat => crate::water::texture(set, &mut pages, &path, layout).map(|(t, f, _)| (t, f, None)),
            _ => texture(set, &mut pages, &path),
        };
        match read {
            Ok((t, source, loss)) => {
                if let Some(why) = loss {
                    out.losses.push(format!("{path}: {why}"));
                }
                out.maps.push((path, source, t.bytes()));
                out.pack.textures.push(t);
            }
            Err(why) => out.losses.push(format!("{path} (for {}): {why}; drawn as the family's default", users.join(", "))),
        }
    }
    Ok(out)
}
