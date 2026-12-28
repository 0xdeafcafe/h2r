//! A ground or block-out material's picture, read from the disc's own shader
//! (docs/apps/studio/ground.md, "What it is made of"). The game reads it for
//! its live patches and instances and `level-view` for the sheet: which maps
//! there are is the caller's ([`Open`]).
//!
//! ```text
//!  ground/<id> ──────────────────> tile: a square off the level that has it
//!  starter/<name>, shad:<path> ──> shader_sources ─> picture_from
//! ```

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use assets::ResourceFiles;
use map::{Map, NativeMap};
use native_render::gpu::Image;
use surface_materials::ground::{self, Found, Laid, Picture};
use surface_materials::{Resolved, Source, Starter};

use crate::Raw;

/// A map and the files its pictures are in.
pub type OpenMap = (NativeMap, ResourceFiles);

/// Opens a map by the name its file has.
pub type Open<'a> = &'a mut dyn FnMut(&str) -> Result<OpenMap, String>;

/// Where a material's shader is read from: its tag path, and the maps to
/// look in, the running level's first (a build holds the shaders it used),
/// then the disc map the starter set was picked from. `dev` and a name the
/// starter set does not resolve have none (they draw white).
pub fn shader_sources(starter: &Starter, material: &str, running: Option<&str>) -> Option<(String, Vec<String>)> {
    let Resolved::Base(path) = starter.resolve(material).ok()? else { return None };
    let mut maps: Vec<String> = running.map(str::to_owned).into_iter().collect();
    let source = if material == agent_proto::hot::BEACH_SAND {
        Some("zanzibar")
    } else {
        starter.map_of_path(&path)
    };
    if let Some(picked) = source
        && !maps.iter().any(|m| m.eq_ignore_ascii_case(picked))
    {
        maps.push(picked.to_owned());
    }
    Some((path, maps))
}

/// The starter set, read once.
pub fn starter() -> Option<&'static Starter> {
    static STARTER: OnceLock<Option<Starter>> = OnceLock::new();
    STARTER
        .get_or_init(|| {
            Starter::builtin()
                .inspect_err(|e| logging::warn!(target: "ground_picture", "no starter materials: {e}"))
                .ok()
        })
        .as_ref()
}

/// The world units one repeat of `material`'s own picture spans.
pub fn repeat_of(material: &str) -> f32 {
    starter().map_or(surface_materials::starter::REPEAT, |s| s.repeat(material)) as f32
}

/// Which of a shader's bitmaps (`names`, in parameter order) a face draws,
/// and whether it is a detail: the first that reads as a base map
/// (`native_render::load::is_base_map_name`), as the objects' models take
/// theirs. A `detail_blend` template's base map is a tint and a blend mask
/// laid over the whole level by the structure's own texture coordinates
/// (Coagulation's ground, Delta Halo's), which a face tiled by world
/// position cannot place: there the picture is the first detail after it
/// (the next bitmap that is no default, bump or fade map), which the
/// level's pass draws times its base map times two.
pub fn picture_index(template: &str, names: &[String]) -> Option<(usize, bool)> {
    let base = names.iter().position(|n| !n.is_empty() && native_render::load::is_base_map_name(n))?;
    if template.to_ascii_lowercase().contains("detail_blend") {
        let plain = |n: &String| {
            let lower = n.to_ascii_lowercase();
            let last = lower.rsplit('\\').next().unwrap_or(&lower);
            let stock = lower.split('\\').any(|c| c == "default_bitmaps" || c == "rasterizer");
            !lower.is_empty() && !stock && !["bump", "_bmp", "default", "fade"].iter().any(|w| last.contains(w))
        };
        if let Some(detail) = (base + 1..names.len()).find(|&i| plain(&names[i])) {
            return Some((detail, true));
        }
    }
    Some((base, false))
}

pub fn picture_from<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, path: &str) -> Option<(Image, bool)> {
    let shader = map.tag(map::TagQuery::NameInGroup(path, map::FourCC(*b"shad"))).ok()?.id;
    let (template, bitmaps) = native_render::load::shader_bitmaps(map, shader).ok()?;
    let names: Vec<String> =
        bitmaps.iter().map(|&b| map.tag(b).ok().and_then(|t| t.name.clone()).unwrap_or_default()).collect();
    let (index, detail) = picture_index(&template, &names)?;
    let mut image = native_render::load::decode_first(map, files, bitmaps[index])?;
    // `tex_bump` draws base times detail times two (`lightmap_tex_detail`'s
    // stage 2), the detail at its own scale: the base alone is colourless.
    if template.to_ascii_lowercase().ends_with(r"opaque\tex_bump")
        && let Some(at) = names.iter().position(|n| n.to_ascii_lowercase().contains(r"\detail_maps\"))
        && let Some(scale) = native_render::load::shader_vectors(map, shader).ok().and_then(|v| v.get(2).map(|v| v[0]))
        && let Some(grain) = native_render::load::decode_first(map, files, bitmaps[at])
    {
        image = detail_composite(&image, &grain, scale);
    }
    // The level's pass draws detail times base times two.
    if detail
        && let Some(base) = names.iter().position(|n| !n.is_empty() && native_render::load::is_base_map_name(n))
        && let Some(base) = native_render::load::decode_first(map, files, bitmaps[base])
        && let Some(tint) = detail_tint(path, &base.rgba)
    {
        image = tinted(&image, tint);
    }
    Some((image, detail))
}

// The beach atlas includes dark margins, cliff shadows and weed beds.
// Use its sunlit sand for the dry albedo. Live lights supply the shade
// and the ocean pass attenuates the same material below the waterline.
pub fn detail_tint(path: &str, rgba: &[u8]) -> Option<[f32; 3]> {
    if agent_proto::hot::BEACH_SAND.strip_prefix("shad:") != Some(path) {
        return mean_colour(rgba);
    }
    let mut bins = [[0u64; 4]; 256];
    for p in rgba.chunks_exact(4) {
        let luma = (54 * usize::from(p[0]) + 183 * usize::from(p[1]) + 19 * usize::from(p[2])) >> 8;
        let bin = &mut bins[luma];
        for i in 0..3 {
            bin[i] += u64::from(p[i]);
        }
        bin[3] += 1;
    }
    // Average the brightest tenth instead of picking a single highlight.
    let mut sum = [0u64; 4];
    for bin in bins.iter().rev() {
        for i in 0..4 {
            sum[i] += bin[i];
        }
        if sum[3] > 0 && sum[3] * 10 >= (rgba.len() / 4) as u64 {
            return Some(std::array::from_fn(|i| sum[i] as f32 / (255. * sum[3] as f32)));
        }
    }
    None
}

/// The mean colour of RGBA8 pixels, 0 to 1; `None` for none.
pub fn mean_colour(rgba: &[u8]) -> Option<[f32; 3]> {
    let n = rgba.len() / 4;
    if n == 0 {
        return None;
    }
    let mut sum = [0u64; 3];
    for px in rgba.chunks_exact(4) {
        for k in 0..3 {
            sum[k] += u64::from(px[k]);
        }
    }
    Some(sum.map(|s| s as f32 / (255.0 * n as f32)))
}

/// Every level of `image` times `tint` times two, alpha kept: a detail map
/// under its base map's mean colour.
pub fn tinted(image: &Image, tint: [f32; 3]) -> Image {
    let mut rgba = image.rgba.clone();
    let mut mips = image.mips.clone();
    for px in std::iter::once(&mut rgba).chain(&mut mips).flat_map(|level| level.chunks_exact_mut(4)) {
        for k in 0..3 {
            px[k] = (f32::from(px[k]) * 2.0 * tint[k] + 0.5).min(255.0) as u8;
        }
    }
    Image::from_rgba(image.width, image.height, rgba, mips)
}

/// `base` times `detail` repeated `scale` times across it, times two, as
/// one tile: the larger of the base and `scale` details wide, capped at
/// 1024, each level box-filtered from the one above.
pub fn detail_composite(base: &Image, detail: &Image, scale: f32) -> Image {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let size = |b: u32, d: u32| b.max((d as f32 * scale) as u32).next_power_of_two().clamp(1, 1024);
    let (w, h) = (size(base.width, detail.width), size(base.height, detail.height));
    // Bilinear, wrapping, in 0..1 texture space.
    let sample = |img: &Image, u: f32, v: f32| -> [f32; 3] {
        let (iw, ih) = (img.width as usize, img.height as usize);
        let x = u.rem_euclid(1.0) * iw as f32 - 0.5;
        let y = v.rem_euclid(1.0) * ih as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |dx: i32, dy: i32| {
            let px = (x0 as i32 + dx).rem_euclid(iw as i32) as usize;
            let py = (y0 as i32 + dy).rem_euclid(ih as i32) as usize;
            let i = (py * iw + px) * 4;
            [0, 1, 2].map(|k| f32::from(img.rgba[i + k]))
        };
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
    };
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let b = sample(base, u, v);
            let d = sample(detail, u * scale, v * scale);
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                rgba[i + k] = (b[k] * d[k] * 2.0 / 255.0).round().min(255.0) as u8;
            }
        }
    }
    with_sizes(w, h, rgba)
}

/// RGBA8 rows as an image with its whole mip chain, each level box-filtered
/// from the one above.
pub fn with_sizes(w: u32, h: u32, rgba: Vec<u8>) -> Image {
    let mut mips = Vec::new();
    let (mut lw, mut lh) = (w, h);
    let mut last = rgba.clone();
    while lw > 1 || lh > 1 {
        let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                for k in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (sx, sy) = ((2 * x + dx).min(lw - 1), (2 * y + dy).min(lh - 1));
                        sum += u32::from(last[((sy * lw + sx) * 4 + k) as usize]);
                    }
                    next[((y * nw + x) * 4 + k) as usize] = ((sum + 2) / 4) as u8;
                }
            }
        }
        mips.push(next.clone());
        (last, lw, lh) = (next, nw, nh);
    }
    Image::from_rgba(w, h, rgba, mips)
}

/// How each shader lies on its level, measured once a run: grass and dirt are
/// often one shader's two pictures.
static LAID: LazyLock<Mutex<HashMap<&'static str, Arc<Laid>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// `source`'s square ([`ground::tile`]), or why there is none. Reads the
/// level's file and its faces: for a thread of its own.
pub fn tile(source: &'static Source, open: Open<'_>) -> Result<Image, String> {
    let (mut map, files) = open(source.map)?;
    let mut raw = Raw(files);
    let found = Found::open(&mut map, source).map_err(|e| e.to_string())?;
    let known = LAID.lock().unwrap_or_else(|e| e.into_inner()).get(source.shader).cloned();
    let laid = match known {
        Some(laid) => laid,
        None => {
            let laid = ground::laid(&mut map, &mut raw, found.shader).map_err(|e| e.to_string())?;
            let laid = Arc::new(laid.ok_or("no face of the level is drawn with it")?);
            LAID.lock().unwrap_or_else(|e| e.into_inner()).insert(source.shader, Arc::clone(&laid));
            laid
        }
    };
    let mut picture = |id| {
        let image = native_render::load::decode_first(&mut map, &mut raw.0, id)?;
        Some(Picture { width: image.width, height: image.height, rgba: image.rgba.clone() })
    };
    let tile = found.tile(&laid, &mut picture).ok_or("a picture of it does not read")?;
    logging::info!(
        target: "ground_picture", "{}: one turn is {:.0} by {:.0} units on {}, {} texels a tile",
        source.name(), laid.span[0], laid.span[1], source.map, tile.width
    );
    Ok(image(tile))
}

/// `p` with every smaller size of it.
fn image(p: Picture) -> Image {
    with_sizes(p.width, p.height, p.rgba)
}

/// `material`'s `picture` as it lies in a square of [`ground::TILE`]: turned,
/// and repeated to fill it, as the end of its name says
/// (`surface_materials::lay`) or as the material comes. None when it is such
/// a square already.
pub fn laid(material: &str, picture: &Image) -> Option<Image> {
    let (name, lay) = surface_materials::lay::read(material);
    let own = if name.starts_with(ground::PREFIX) { 1 } else { (ground::TILE / repeat_of(name)).round().max(1.0) as u32 };
    let times = lay.times.map_or(own, u32::from);
    if times == 1 && lay.turns == 0 {
        return None;
    }
    let mut p = Picture { width: picture.width, height: picture.height, rgba: picture.rgba.clone() };
    if lay.turns > 0 {
        p = ground::turned(&p, lay.turns);
    }
    if times > 1 {
        p = ground::repeated(&p, times)?;
    }
    Some(image(p))
}

/// `material`'s `picture` for a set that repeats every `repeat` units: as it
/// is, unless the set is laid by a level's ground and the picture is not
/// ([`super::units_per_repeat`]).
pub fn sized(material: &str, picture: Image, repeat: f32) -> Image {
    if repeat != ground::TILE {
        return picture;
    }
    laid(material, &picture).unwrap_or(picture)
}

/// `material`'s picture in the level `running`, or why it has none: `dev`
/// and a name that comes to no shader draw white.
pub fn read(material: &str, running: Option<&str>, open: Open<'_>) -> Result<Image, String> {
    if let Some(source) = ground::source(material) {
        return tile(source, open);
    }
    let starter = starter().ok_or("the starter materials do not read")?;
    let (path, maps) = shader_sources(starter, material, running).ok_or("it names no shader")?;
    let mut whys = Vec::new();
    for name in maps {
        match open(&name) {
            Ok((mut map, mut files)) => match picture_from(&mut map, &mut files, &path) {
                Some((image, _)) => return Ok(image),
                None => whys.push(format!("{name} has no picture of {path}")),
            },
            Err(why) => whys.push(format!("{name}: {why}")),
        }
    }
    Err(whys.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_of_a_size_and_a_turn_of_its_own_is_repeated_and_turned() {
        let quarter = |n: u8| [n * 60, 0, 0, 255];
        let p = with_sizes(2, 2, (0..4).flat_map(quarter).collect());
        let reds = |i: &Image, c: usize, r: usize| i.rgba[(r * i.width as usize + c) * 4];
        assert!(laid("ground/coagulation_grass", &p).is_none(), "it is a square of ground as it comes");
        let turned = laid("ground/coagulation_grass?turns=1", &p).unwrap();
        assert_eq!([(0, 0), (1, 0), (0, 1), (1, 1)].map(|(c, r)| reds(&turned, c, r)), [60, 180, 0, 120]);
        let small = laid("ground/coagulation_grass?times=4", &p).unwrap();
        assert_eq!(small.width, 8);
        let names = ["ground/coagulation_grass?times=4".to_owned()];
        assert_eq!(super::super::units_per_repeat(names.iter()), ground::TILE);
        assert_eq!(super::super::units_per_repeat(["starter/grass?turns=2".to_owned()].iter()), ground::TILE);
        assert_eq!(repeat_of("starter/grass?turns=2"), repeat_of("starter/grass"));
    }

    #[test]
    fn beach_sand_uses_the_exposed_part_of_its_atlas_only() {
        let path = agent_proto::hot::BEACH_SAND.strip_prefix("shad:").unwrap();
        let mut pixels = [40, 35, 29, 255].repeat(18);
        pixels.extend([190, 160, 130, 0, 210, 180, 150, 255]);
        assert_eq!(detail_tint(path, &pixels), Some([200., 170., 140.].map(|c| c / 255.)));
        assert_eq!(detail_tint("other", &pixels), mean_colour(&pixels));
        assert_eq!(detail_tint(path, &[]), None);
    }

    #[test]
    fn a_detail_is_tinted_by_twice_its_base_maps_mean_colour() {
        assert_eq!(mean_colour(&[]), None);
        let mean = mean_colour(&[255, 0, 0, 9, 0, 255, 0, 9]).unwrap();
        assert_eq!(mean, [0.5, 0.5, 0.0]);
        let detail = Image::from_rgba(2, 1, vec![100, 100, 100, 7, 200, 40, 255, 8], vec![vec![150, 70, 178, 9]]);
        // Twice a mean of a half leaves the detail as it is; a darker base
        // darkens it, a brighter one stops at white. Alpha is kept.
        assert_eq!(tinted(&detail, [0.5; 3]).rgba, detail.rgba);
        let warm = tinted(&detail, [0.75, 0.25, 0.0]);
        assert_eq!(warm.rgba, vec![150, 50, 0, 7, 255, 20, 0, 8]);
        assert_eq!(warm.mips, vec![vec![225, 35, 0, 9]]);
        assert_eq!((warm.width, warm.height), (2, 1));
    }

    #[test]
    fn a_detail_blend_shader_draws_its_first_detail_and_any_other_its_base_map() {
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        // Coagulation's ground (`h2 shader coagulation ...\coag_ground`).
        let ground = names(&[
            r"scenarios\bitmaps\detail_maps\nature\ground\dirt_pebble_bmp",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_ground",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_grass",
            r"scenarios\bitmaps\detail_maps\nature\ground\dirt_pebble",
            r"shaders\default_bitmaps\bitmaps\default_detail",
        ]);
        let blend = r"shaders\shader_templates\opaque\tex_bump_detail_blend_detail";
        assert_eq!(picture_index(blend, &ground), Some((2, true)), "the grass, not the level-wide tint");
        assert_eq!(picture_index(r"shaders\shader_templates\opaque\tex_bump", &ground), Some((1, false)));
        // Its cliffs: a plain template keeps its base map.
        let cliffs = names(&[
            r"scenarios\bitmaps\multi\halo\coagulation\coag_cliffs_bump",
            r"rasterizer\default_2d",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_cliffs",
            r"scenarios\bitmaps\detail_maps\nature\rock\sandstone",
        ]);
        assert_eq!(picture_index(r"shaders\shader_templates\opaque\tex_bump", &cliffs), Some((2, false)));
        // A blend with nothing after its base map keeps the base map.
        let alone = names(&[r"a\b\ground", r"shaders\default_bitmaps\bitmaps\default_detail", r"rasterizer\linear_corner_fade"]);
        assert_eq!(picture_index(blend, &alone), Some((0, false)));
        assert_eq!(picture_index(blend, &names(&["", r"a\b_bump"])), None, "no base map, no picture");
    }
}
