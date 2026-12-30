//! Water with a mesh of its own (`level_packs::water_sheets`): each sheet a
//! surface of the level's water pack, under a look made from its document's
//! numbers.
//!
//! The look is Halo 3's water ([`crate::styles`]) with its numbers set
//! ([`look_of`]): the same waves, slopes and foam, sized to the document. Its shape map is a ramp ([`ramp`]), so what a corner says of
//! its waves and foam (water values 6 and 7) is what it gets, and its cube is
//! the map's own sky when the document has one ([`cube`]).
//!
//! A sheet of another game's water ([`Sheet`]'s `look.style`) has that
//! game's preset in its place ([`flat_look_of`]): flat, with the numbers the
//! game's water has a use for.

use std::collections::{BTreeMap, HashSet};

use h3_water::Pictures;
use h3_water::looks::LAST_RESORT;
use level_packs::texture_pack::{Curve, Format, Texture, stacked};
use level_packs::water_authored::{self as authored, Appended};
use level_packs::water_pack::{Layout, Look, MapRef, Pack, map, param as q};
use level_packs::water_sheets::{Mirror, Sheet};

use crate::shore::{HARDLY, Wanted};
use crate::styles::{self, KEYS};

/// Texels a side of the ramp.
const RAMP: u32 = 32;
/// How high waves are over how far apart, from which on they are as steep as
/// Halo 3's own. Lower ones are flatter.
const STEEP: f32 = 0.03;
/// The cube's alpha off the sun where the map's own sky is in it.
const SKY_ALPHA: f32 = 0.8;
/// How strong the ripples of a look are where a flat preset is as it came.
const PRESET_RIPPLES: f32 = 0.5;
/// The depth over which water fades in at its shore, world units.
const SHORE: f32 = 0.12;

/// Lays the document's sheets into `pack`, with the textures their looks
/// name. Nothing changes without one. Those of Halo 3's water that say how they
/// meet their bank are returned, and of every surface laid its place in the
/// pack and its sheet's in the document.
pub(crate) fn lay(
    pack: &mut Pack,
    doc: &authored::Doc,
    done: &mut Appended,
    extra: &mut Vec<Texture>,
    pictures: &mut Pictures,
) -> (Vec<Wanted>, Vec<(usize, usize)>) {
    let mut wanted = Vec::new();
    let mut laid = Vec::new();
    if doc.sheets.is_empty() {
        return (wanted, laid);
    }
    let mut used: HashSet<u64> = crate::surfaces::map_keys(pack);
    used.extend(extra.iter().map(|t| t.key));
    let first = free_keys(&used);
    used.extend((0..KEYS).map(|n| first + n));
    let Some((mut base, mut textures, _)) = styles::make_from("halo3", first, pictures) else { return (wanted, laid) };
    if let Some(sky) = &doc.sky {
        match cube(sky) {
            Ok(levels) => {
                if let Some(t) = textures.iter_mut().find(|t| t.key == base.maps[map::ENVIRONMENT].key) {
                    let (key, width, height) = (t.key, sky.side, sky.side * 6);
                    *t = Texture { key, width, height, format: Format::Rgba8, curve: Curve::Linear, levels };
                }
                // This sky is as bright as the map's, where Halo 3's cube is
                // dark and its settings make up for it.
                base.params[q::REFLECTION_COEFFICIENT] = 1.0;
                base.params[q::SUNSPOT_CUT] = SKY_ALPHA;
                base.params[q::SHADOW_INTENSITY_MARK] = 0.25;
            }
            Err(why) => done.skipped.push(format!("the sky the water reflects: {why}")),
        }
    } else if doc.sheets.iter().all(|s| s.look.style.is_none())
        && let Some(t) = textures.iter_mut().find(|t| t.key == base.maps[map::ENVIRONMENT].key)
    {
        // Last Resort's own cube has empty texels in it, which its choppy sea
        // hides and calm water shows as black holes: the painted one has none.
        // Water that is asked to be Halo 3's keeps its own.
        *t = h3_water::stand_in::sky().texture(t.key);
    }
    let key = first + map::SHAPE as u64;
    base.maps[map::SHAPE] = MapRef { key, layout: Layout::Flat, layers: 1, clamp: true };
    textures.retain(|t| t.key != key);
    textures.push(Texture {
        key,
        width: RAMP,
        height: RAMP,
        format: Format::Rgba8,
        curve: Curve::Linear,
        levels: vec![ramp()],
    });
    let mut own = false;
    let mut flat: BTreeMap<&str, Flat> = BTreeMap::new();
    for style in doc.sheets.iter().filter_map(|s| s.look.style.as_deref()).filter(|&s| s != "halo3") {
        if flat.contains_key(style) {
            continue;
        }
        let first = free_keys(&used);
        let Some((look, mut textures, wave)) = styles::make(style, first) else {
            done.skipped.push(format!("unknown water style {style:?}: drawn as Halo 3's"));
            continue;
        };
        used.extend((0..KEYS).map(|n| first + n));
        if let Some(Ok(levels)) = doc.sky.as_ref().map(cube) {
            wear_sky(&look, &mut textures, doc.sky.as_ref().map_or(0, |sky| sky.side), levels);
        }
        flat.insert(style, Flat { look, textures, wave, used: false });
    }
    for (of, sheet) in doc.sheets.iter().enumerate() {
        let named = sheet.look.material.as_ref().and_then(|m| pack.looks.iter().position(|l| l.name == *m));
        let (at, amplitude) = match named {
            // A material of the level's own has a shape map of its own, so
            // the shares are not read from it: it lies flat, as it is.
            Some(at) => (at, 0.0),
            None if let Some(preset) = sheet.look.style.as_deref().and_then(|s| flat.get_mut(s)) => {
                preset.used = true;
                pack.looks.push(flat_look_of(&preset.look, sheet));
                (pack.looks.len() - 1, 0.0)
            }
            None => {
                own = true;
                let (look, amplitude) = look_of(&base, sheet);
                pack.looks.push(look);
                (pack.looks.len() - 1, amplitude)
            }
        };
        let Ok(look) = u16::try_from(at) else {
            done.skipped.push(format!("{}: the pack has too many looks", sheet.id));
            continue;
        };
        let mut surface = sheet.surface(look, amplitude);
        let preset = sheet.look.style.as_deref().and_then(|s| flat.get(s)).filter(|_| named.is_none());
        if let Some(preset) = preset {
            for v in &mut surface.vertices {
                v.water = preset.wave;
            }
        } else if named.is_none() {
            if let Some(shore) = sheet.shore {
                wanted.push(Wanted { surface: pack.surfaces.len(), shore, waves: sheet.look.waves[0] });
            }
            // The ramp's texels are read at their middles.
            let place = |v: f32| (v * (RAMP - 1) as f32 + 0.5) / RAMP as f32;
            for v in &mut surface.vertices {
                (v.water[6], v.water[7]) = (place(v.water[6]), place(v.water[7]));
            }
        } else {
            for v in &mut surface.vertices {
                (v.water[6], v.water[7]) = (0.5, 0.5);
            }
        }
        laid.push((pack.surfaces.len(), of));
        pack.surfaces.push(surface);
        done.added += 1;
    }
    if own {
        extra.extend(textures);
    }
    extra.extend(flat.into_values().filter(|preset| preset.used).flat_map(|preset| preset.textures));
    (wanted, laid)
}

/// Another game's water, for every sheet that has it.
struct Flat {
    look: Look,
    textures: Vec<Texture>,
    /// The water values of every corner.
    wave: [f32; 9],
    used: bool,
}

/// The first of [`KEYS`] keys in a row that none of `used` is.
fn free_keys(used: &HashSet<u64>) -> u64 {
    let mut first = u64::MAX - KEYS + 1;
    while (0..KEYS).any(|n| used.contains(&(first + n))) {
        first -= KEYS;
    }
    first
}

/// Puts the map's sky in the cube of a flat preset. All of a flat preset's
/// cube is sky: its alpha is whole.
fn wear_sky(look: &Look, textures: &mut [Texture], side: u32, mut levels: Vec<Vec<u8>>) {
    let environment = &look.maps[map::ENVIRONMENT];
    let Some(texture) = textures.iter_mut().find(|t| environment.layout != Layout::None && t.key == environment.key) else { return };
    for texel in levels.iter_mut().flat_map(|level| level.chunks_exact_mut(4)) {
        texel[3] = 255;
    }
    (texture.width, texture.height, texture.levels) = (side, side * 6, levels);
}

/// Another game's water with the numbers of a sheet it has a use for: how
/// strong its ripples are, Halo 1's tint, and the way it goes.
fn flat_look_of(base: &Look, sheet: &Sheet) -> Look {
    let mut look = base.clone();
    look.name = format!("sheet:{}", sheet.id);
    let p = &mut look.params;
    for at in [q::SLOPE_RANGE, q::SLOPE_RANGE + 1] {
        p[at] *= sheet.look.ripples / PRESET_RIPPLES;
    }
    if sheet.look.style.as_deref() == Some("halo1") {
        p[q::WATER_COLOR_PURE..q::WATER_COLOR_PURE + 3].copy_from_slice(&sheet.look.colour);
    }
    for a in 0..2 {
        p[q::SLOPE_SCROLL + a] -= sheet.drift[a] * authored::UV_PER_UNIT * base.params[q::SLOPE_XFORM + a];
    }
    look
}

/// How much of the waves along u (red the height, green the chop) and how
/// much foam along v (blue).
fn ramp() -> Vec<u8> {
    let byte = |k: u32| (k * 255 / (RAMP - 1)) as u8;
    (0..RAMP * RAMP).flat_map(|i| [byte(i % RAMP), byte(i % RAMP), byte(i / RAMP), 255]).collect()
}

/// Where direction `d` is in a cube of `side`, as [`styles::cube_direction`]
/// lays its faces out: the texel's place in them all.
fn texel_of(d: [f32; 3], side: u32) -> usize {
    let long = d.map(f32::abs);
    let (face, s, t) = if long[0] >= long[1] && long[0] >= long[2] {
        if d[0] > 0.0 { (0, -d[2] / long[0], -d[1] / long[0]) } else { (1, d[2] / long[0], -d[1] / long[0]) }
    } else if long[1] >= long[2] {
        if d[1] > 0.0 { (2, d[0] / long[1], d[2] / long[1]) } else { (3, d[0] / long[1], -d[2] / long[1]) }
    } else if d[2] > 0.0 {
        (4, d[0] / long[2], -d[1] / long[2])
    } else {
        (5, -d[0] / long[2], -d[1] / long[2])
    };
    let at = |v: f32| (((v + 1.0) * 0.5 * side as f32) as u32).min(side - 1) as usize;
    let side = side as usize;
    (face * side + at(t)) * side + at(s)
}

/// The sky under the horizon, where its model has none: a wave's far side
/// mirrors downwards, and what is there is the next wave with the sky in it,
/// so it takes the colour from as far over the horizon. What a sky without a
/// floor holds there is one flat colour, the one straight down, and a texel or
/// so of both where the two meet: left as it is, that draws a brown line round
/// every wave that leans away.
fn fill_below(side: u32, bytes: &mut [u8]) {
    let colour = |bytes: &[u8], at: usize| [bytes[at * 3], bytes[at * 3 + 1], bytes[at * 3 + 2]];
    let none = colour(bytes, texel_of([0.0, 0.0, -1.0], side));
    let direction = |face: usize, i: u32| styles::cube_direction(face, i % side, i / side, side);
    let floor = |i: u32| colour(bytes, 5 * (side * side) as usize + i as usize) == none;
    if !(0..side * side).all(floor) {
        return;
    }
    let was = bytes.to_vec();
    // Nothing of the sky's own: the flat colour, or that a texel and a half on.
    let is_floor = |at: usize, d: [f32; 3]| colour(&was, at) == none || colour(&was, texel_of([d[0], d[1], d[2] - 3.0 / side as f32], side)) == none;
    for face in 0..6usize {
        for i in 0..side * side {
            let at = face * (side * side) as usize + i as usize;
            let d = direction(face, i);
            if d[2] >= 0.0 || !is_floor(at, d) {
                continue;
            }
            let over = (0..side).map(|step| texel_of([d[0], d[1], -d[2] + step as f32 / side as f32], side)).find(|&over| colour(&was, over) != none);
            if let Some(over) = over {
                bytes[at * 3..at * 3 + 3].copy_from_slice(&colour(&was, over));
            }
        }
    }
}

/// The map's sky as the preset's cube is stored: every texel sky, the alpha
/// over [`q::SUNSPOT_CUT`] where the sun's glint is.
fn cube(sky: &Mirror) -> Result<Vec<Vec<u8>>, String> {
    let mut bytes = sky.bytes()?;
    fill_below(sky.side, &mut bytes);
    let texels = (sky.side * sky.side) as usize;
    let faces: Vec<Vec<u8>> = (0..6usize)
        .map(|face| {
            (0..texels)
                .flat_map(|i| {
                    let at = (face * texels + i) * 3;
                    let d = styles::cube_direction(face, i as u32 % sky.side, i as u32 / sky.side, sky.side);
                    let long = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let near = sky.sun.map_or(0.0, |s| (d[0] * s[0] + d[1] * s[1] + d[2] * s[2]) / long);
                    let t = ((near - 0.96) / 0.0395).clamp(0.0, 1.0);
                    let alpha = SKY_ALPHA + (1.0 - SKY_ALPHA) * t * t * (3.0 - 2.0 * t);
                    [bytes[at], bytes[at + 1], bytes[at + 2], (alpha * 255.0).round() as u8]
                })
                .collect()
        })
        .collect();
    Ok(stacked(sky.side, &faces))
}

/// Halo 3's water with a sheet's numbers, and the amplitude its vertices
/// take. With [`LAST_RESORT`]'s own numbers it is Last Resort's.
fn look_of(base: &Look, sheet: &Sheet) -> (Look, f32) {
    let numbers = &sheet.look;
    let [height, length, speed] = numbers.waves;
    let mut look = base.clone();
    look.name = format!("sheet:{}", sheet.id);
    look.options.global_shape = 1;
    look.options.foam = if numbers.crests > 0.0 { 3 } else { 2 };
    look.options.bank_alpha = 1;
    // A tile has two crests or so across it.
    let tile = 2.0 * length;
    let scale = 1.0 / (tile * authored::UV_PER_UNIT);
    let base_scale = (base.params[q::DISPLACEMENT_XFORM] * base.params[q::DISPLACEMENT_XFORM + 1]).sqrt();
    let longer = base_scale / scale;
    // The waves' slope goes with the root of their height, so steepness is
    // in the height and the size is made up for in the amplitude.
    let steep = if height > 0.0 { (height / length / STEEP).powi(2).clamp(0.04, 1.0) } else { 0.0 };
    let p = &mut look.params;
    p[q::WAVE_HEIGHT] *= steep;
    p[q::WAVE_HEIGHT_AUX] *= steep;
    let rises = p[q::DISPLACEMENT_RANGE + 2] * (p[q::WAVE_HEIGHT] + p[q::WAVE_HEIGHT_AUX]);
    let amplitude = if height > 0.0 { height * scale / rises } else { 0.0 };
    for at in [q::DISPLACEMENT_XFORM, q::SLOPE_XFORM] {
        p[at] /= longer;
        p[at + 1] /= longer;
    }
    let aux = [p[q::SLOPE_XFORM], p[q::SLOPE_XFORM + 1]];
    let own = [p[q::DISPLACEMENT_XFORM], p[q::DISPLACEMENT_XFORM + 1]];
    // They are seen as far off as they are long.
    p[q::WAVE_VISUAL_DAMPING_DISTANCE] *= longer;
    // Flat water's ripples still move, as slowly as waves that long do.
    let main = if height == 0.0 {
        (p[q::TIME_WARP_PERIOD] * longer.sqrt()).clamp(0.5, 120.0)
    } else if speed > 0.0 {
        (tile / speed).clamp(0.5, 120.0)
    } else {
        0.0
    };
    p[q::TIME_WARP_AUX_PERIOD] *= main / p[q::TIME_WARP_PERIOD];
    p[q::TIME_WARP_PERIOD] = main;
    p[q::DETAIL_SLOPE_STEEPNESS] *= numbers.ripples / PRESET_RIPPLES;
    p[q::LAYER..q::LAYER + q::LAYER_FLOATS].copy_from_slice(&[
        2.17,
        3.13,
        0.31,
        0.14,
        -0.024,
        0.017,
        0.8 * (numbers.ripples - PRESET_RIPPLES).max(0.0),
    ]);
    // What it does to what is under it.
    p[q::WATER_COLOR_PURE..q::WATER_COLOR_PURE + 3].copy_from_slice(&numbers.colour);
    p[q::WATERCOLOR_COEFFICIENT] = 1.0;
    p[q::WATER_DIFFUSE..q::WATER_DIFFUSE + 3].fill(0.0);
    p[q::WATER_MURKINESS] = -HARDLY.ln() / numbers.clarity;
    p[q::REFRACTION_DEPTH_DOMINANT_RATIO] = 0.81;
    p[q::REFRACTION_EXTINCT_DISTANCE] = 1_800.0;
    p[q::BANKALPHA_INFLUENCE_DEPTH] = SHORE;
    p[q::FRESNEL_COEFFICIENT] = numbers.shine;
    // The more of it, the lower on a wave it starts.
    // The shader holds ten times the rise against it.
    p[q::FOAM_HEIGHT] = (1.0 - 0.75 * numbers.crests) * 5.0 * height;
    // Its pattern goes with the water: what was upstream is sampled later.
    let drift = sheet.drift.map(|v| -v * authored::UV_PER_UNIT);
    for (at, by) in [
        (q::DISPLACEMENT_SCROLL, own),
        (q::SLOPE_SCROLL, aux),
        (q::FOAM_SCROLL, [p[q::FOAM_XFORM], p[q::FOAM_XFORM + 1]]),
        (q::FOAM_DETAIL_SCROLL, [p[q::FOAM_DETAIL_XFORM], p[q::FOAM_DETAIL_XFORM + 1]]),
        (q::LAYER + 4, [2.17, 3.13]),
    ] {
        for a in 0..2 {
            p[at + a] += drift[a] * by[a];
        }
    }
    (look, amplitude)
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use level_packs::water_sheets::SheetLook;

    fn sheet(id: &str, material: Option<&str>) -> Sheet {
        let corner = |x: f32, y: f32, waves: f32, foam: f32| [x, y, 2.0, 1.0, waves, foam, x * 0.5, y * 0.5];
        Sheet {
            id: id.into(),
            look: SheetLook {
                material: material.map(str::to_owned),
                style: None,
                colour: [0.02, 0.08, 0.1],
                clarity: 4.0,
                waves: [0.24, 8.0, 2.0],
                ripples: 0.5,
                crests: 0.5,
                shine: 0.04,
            },
            drift: [0.0; 2],
            shore: None,
            floats: true,
            under: None,
            corners: vec![
                corner(0.0, 0.0, 0.0, 1.0),
                corner(8.0, 0.0, 1.0, 0.0),
                corner(8.0, 8.0, 1.0, 0.0),
                corner(0.0, 8.0, 0.5, 0.5),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    fn pack() -> Pack {
        Pack { structure_checksum: 9, looks: vec![crate::h2::plain_look()], ..Pack::default() }
    }

    fn laid(doc: &authored::Doc) -> (Pack, Appended, Vec<Texture>) {
        let (mut pack, mut done, mut extra) = (pack(), Appended::default(), Vec::new());
        lay(&mut pack, doc, &mut done, &mut extra, &mut Pictures::none());
        (pack, done, extra)
    }

    #[test]
    fn a_document_without_sheets_changes_nothing() {
        let (after, done, extra) = laid(&authored::Doc::default());
        assert_eq!((after, done, extra), (pack(), Appended::default(), Vec::new()));
    }

    #[test]
    fn a_sheet_has_a_look_of_its_own_with_every_map_it_names() {
        let doc = authored::Doc { sheets: vec![sheet("sea", None), sheet("lake", None)], ..Default::default() };
        let (after, done, extra) = laid(&doc);
        assert_eq!((done.added, done.skipped.len()), (2, 0));
        assert_eq!((after.looks.len(), after.surfaces.len()), (3, 2));
        assert_eq!((after.surfaces[0].look, after.surfaces[1].look), (1, 2));
        for look in &after.looks[1..] {
            for m in look.maps.iter().filter(|m| m.layout != Layout::None) {
                assert!(extra.iter().any(|t| t.key == m.key), "{}: no texture {}", look.name, m.key);
            }
            assert!(look.params.iter().all(|v| v.is_finite()));
            assert!((-look.params[q::WATER_MURKINESS] * 4.0).exp() < 0.051, "clear to its clarity");
        }
        // It is one of the shapes a pack writes and reads back.
        assert_eq!(Pack::parse(&after.to_bytes().expect("bytes")).expect("a pack"), after);
        // A corner's shares are read at the ramp's texels.
        let ramp = &extra.iter().find(|t| t.key == after.looks[1].maps[map::SHAPE].key).expect("a ramp").levels[0];
        for (v, want) in after.surfaces[0].vertices.iter().zip([(0, 255), (255, 0), (255, 0)]) {
            let at = |t: f32| (t * RAMP as f32 - 0.5).round() as usize;
            let texel = (at(v.water[7]) * RAMP as usize + at(v.water[6])) * 4;
            assert_eq!((ramp[texel], ramp[texel + 2]), want);
        }
    }

    /// Last Resort's water in a sheet's numbers, as `water_edit::Look::presets`
    /// has it.
    fn last_resort() -> SheetLook {
        SheetLook {
            material: None,
            style: None,
            colour: LAST_RESORT.values.water_color_pure,
            clarity: 0.015,
            waves: [0.263, 0.94, 0.94],
            ripples: 0.5,
            crests: 0.928,
            shine: 0.1,
        }
    }

    #[test]
    fn last_resort_s_own_numbers_come_out_as_last_resort_s_water() {
        let (base, _, wave) = styles::make("halo3", 0).expect("the preset");
        let mut own = sheet("a", None);
        own.look = last_resort();
        let (look, amplitude) = look_of(&base, &own);
        assert!((amplitude / wave[0] - 1.0).abs() < 2e-3, "{amplitude} and {}", wave[0]);
        for at in 0..q::COUNT {
            // How far and how deep it is seen into is the sheet's to say, and
            // at this clarity nothing is.
            if [q::REFRACTION_DEPTH_DOMINANT_RATIO, q::REFRACTION_EXTINCT_DISTANCE, q::BANKALPHA_INFLUENCE_DEPTH].contains(&at) || (q::LAYER..q::LAYER + q::LAYER_FLOATS).contains(&at) {
                continue;
            }
            let (got, want) = (look.params[at], base.params[at]);
            assert!((got - want).abs() <= want.abs() * 5e-3, "{at}: {got} and {want}");
        }
        assert_eq!(look.params[q::LAYER + 6], 0.0, "and no layer it has not");
        // Waves twice as high on the same water rise twice as far.
        let mut high = own.clone();
        high.look.waves[0] *= 2.0;
        let rise = |(l, a): &(Look, f32)| a * l.params[q::WAVE_HEIGHT] / l.params[q::DISPLACEMENT_XFORM];
        let amplitude = look_of(&base, &own).1;
        let (one, two) = (rise(&(look, amplitude)), rise(&look_of(&base, &high)));
        assert!((two / one - 2.0).abs() < 1e-4, "{one} {two}");
        // Flat water has none, and its ripples go on.
        high.look.waves = [0.0, 4.0, 0.0];
        let (flat, still) = look_of(&base, &high);
        assert!(still == 0.0 && flat.params[q::WAVE_HEIGHT] == 0.0 && flat.params[q::TIME_WARP_PERIOD] > 0.0);
    }

    #[test]
    fn a_river_takes_its_pattern_with_it() {
        let (base, ..) = styles::make("halo3", 0).expect("the preset");
        let mut river = sheet("beck", None);
        river.drift = [0.0, -1.5];
        let (still, moving) = (look_of(&base, &sheet("beck", None)).0, look_of(&base, &river).0);
        for at in [q::DISPLACEMENT_SCROLL, q::SLOPE_SCROLL, q::FOAM_SCROLL, q::FOAM_DETAIL_SCROLL] {
            assert_eq!(still.params[at], moving.params[at]);
            assert!(moving.params[at + 1] > still.params[at + 1], "{at}");
        }
    }

    #[test]
    fn a_sheet_of_another_game_s_water_is_flat_and_has_that_game_s_maps() {
        let of = |id: &str, style: &str| {
            let mut sheet = sheet(id, None);
            sheet.look.style = Some(style.to_owned());
            sheet
        };
        let sky = Mirror::new(4, &[[1.0, 0.0, 0.0]; 96], None).expect("a mirror");
        let sheets = vec![of("a", "halo1"), of("b", "halo2"), of("c", "halo3"), of("d", "halo1")];
        let (after, done, extra) = laid(&authored::Doc { sheets, sky: Some(sky), ..Default::default() });
        assert_eq!((done.added, done.skipped.len(), after.surfaces.len()), (4, 0, 4));
        let look = |n: usize| &after.looks[usize::from(after.surfaces[n].look)];
        for (n, style) in [(0, "halo1"), (1, "halo2")] {
            let (base, _, wave) = styles::make(style, 0).expect("the preset");
            assert_eq!(look(n).options, base.options, "{style}");
            assert!(after.surfaces[n].vertices.iter().all(|v| v.water == wave), "{style} is flat");
            assert_eq!(look(n).params[q::SLOPE_RANGE], base.params[q::SLOPE_RANGE]);
            let key = look(n).maps[map::ENVIRONMENT].key;
            let cube = extra.iter().find(|t| t.key == key).expect("the cube");
            assert_eq!((cube.width, &cube.levels[0][..4]), (4, &[255, 0, 0, 255][..]), "{style} mirrors the map's sky");
        }
        assert_eq!(look(0).params[q::WATER_COLOR_PURE..q::WATER_COLOR_PURE + 3], [0.02, 0.08, 0.1]);
        assert!(after.surfaces[2].vertices[1].water[0] > 0.0, "and Halo 3's has waves");
        assert_eq!(look(0).maps, look(3).maps, "two of one game share its maps");
        let mut keys: Vec<u64> = extra.iter().map(|t| t.key).collect();
        keys.sort_unstable();
        assert!(keys.windows(2).all(|w| w[0] != w[1]), "no two textures have a key");
        for look in &after.looks[1..] {
            for m in look.maps.iter().filter(|m| m.layout != Layout::None) {
                assert!(keys.contains(&m.key), "{}: no texture {}", look.name, m.key);
            }
        }
        assert_eq!(Pack::parse(&after.to_bytes().expect("bytes")).expect("a pack"), after);
    }

    /// Each texel is found again by its own direction.
    #[test]
    fn a_direction_finds_its_texel() {
        let side = 8;
        for face in 0..6usize {
            for i in 0..side * side {
                let d = styles::cube_direction(face, i % side, i / side, side);
                assert_eq!(texel_of(d, side), (face as u32 * side * side + i) as usize, "{d:?}");
            }
        }
    }

    /// A sky with no floor is mirrored under its horizon: brown there drew
    /// patches on every steep wave. A sky with a floor keeps it.
    #[test]
    fn a_sky_without_a_floor_takes_the_colours_over_its_horizon() {
        let side = 8;
        let sky = |floor: [u8; 3]| -> Vec<u8> {
            let mut bytes: Vec<u8> = (0..6 * side * side)
                .flat_map(|at| {
                    let d = styles::cube_direction((at / (side * side)) as usize, at % (side * side) % side, at % (side * side) / side, side);
                    if d[2] > 0.0 { [10, 20, 200] } else { [98, 94, 89] }
                })
                .collect();
            let down = texel_of([0.3, 0.2, -1.0], side) * 3;
            bytes[down..down + 3].copy_from_slice(&floor);
            bytes
        };
        let mut open = sky([98, 94, 89]);
        fill_below(side, &mut open);
        assert!(open.chunks(3).all(|c| c == [10, 20, 200]));
        let mut whole = sky([1, 2, 3]);
        fill_below(side, &mut whole);
        assert_eq!(whole, sky([1, 2, 3]));
    }

    /// A picture of a sky has a row of both colours where it ends, which is
    /// no floor either.
    #[test]
    fn the_blended_row_under_the_horizon_is_mirrored_too() {
        let side = 32;
        let mut open: Vec<u8> = (0..6 * side * side)
            .flat_map(|at| {
                let d = styles::cube_direction((at / (side * side)) as usize, at % (side * side) % side, at % (side * side) / side, side);
                match d[2] {
                    z if z > 0.0 => [10, 20, 200],
                    z if z > -1.5 / side as f32 => [54, 57, 144],
                    _ => [98, 94, 89],
                }
            })
            .collect();
        fill_below(side, &mut open);
        assert!(open.chunks(3).all(|c| c == [10, 20, 200]));
    }

    #[test]
    fn a_level_s_own_material_is_used_by_name_and_the_sky_is_the_map_s() {
        let sky = Mirror::new(4, &[[1.0, 0.0, 0.0]; 96], Some([0.0, 0.0, 1.0])).expect("a mirror");
        let sheets = vec![sheet("tarn", Some(authored::PLAIN)), sheet("sea", Some("not there"))];
        let (after, done, extra) = laid(&authored::Doc { sheets, sky: Some(sky), ..Default::default() });
        assert_eq!(done.added, 2);
        assert_eq!((after.surfaces[0].look, after.surfaces[1].look), (0, 1));
        assert!(after.surfaces[0].vertices.iter().all(|v| v.water[0] == 0.0));
        let key = after.looks[1].maps[map::ENVIRONMENT].key;
        let cube = extra.iter().find(|t| t.key == key).expect("the cube");
        assert_eq!((cube.width, cube.height, cube.levels[0].len()), (4, 24, 4 * 24 * 4));
        assert_eq!(cube.levels[0][..3], [255, 0, 0]);
    }
}
