//! Which pictures the open level wears, what each is of, and how much of
//! the level each covers: read off its map on a thread, once a level.
//!
//! A picture covers the faces of every material that has it, of the level's
//! own geometry and of each thing that stands in it, in square units. Two
//! pictures of one material (a wall's own and its fine grain) each cover all
//! of it, so the shares of a level come to more than one.
//!
//! After that it looks which other levels of the disc have each of them, by
//! the names of their tags alone.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bitmap_edit::mean_colour;
use content_kit::blockout::palette::collision_surfaces;
use level_read::palettes::decorator_shaders;
use map::TagId;
use scenario_edit::native_view::preview;
use scenario_edit::{geometry, scene};
use tags::object::Context;

use super::original::{Origin, original};
use crate::app::map_pack::Picture;
use crate::ui::kit::colour::many::Tones;

/// The sheet's pictures are no larger than this a side.
const SMALL: u32 = 96;
/// A pixel with less in the alpha is seen through.
const SOLID: u8 = 128;
/// A face is looked at from no nearer than this, in world units.
const LOOK: f32 = 1.5;
/// Folders of pictures every level has and none looks like.
const PLAIN: [&str; 3] = ["default_bitmaps", "rasterizer\\", "ui\\"];
/// Maps of the disc that are no level.
const NO_LEVEL: [&str; 3] = ["shared", "single_player_shared", "mainmenu"];

/// What a picture is of, as the sheet groups them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Ground,
    Rock,
    Built,
    Leaves,
    Bark,
    /// The fine grain laid over another picture.
    Detail,
    Prop,
}

impl Kind {
    pub(crate) const ALL: [Kind; 7] = [Kind::Ground, Kind::Rock, Kind::Built, Kind::Leaves, Kind::Bark, Kind::Detail, Kind::Prop];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Ground => "Ground",
            Kind::Rock => "Rock",
            Kind::Bark => "Bark",
            Kind::Leaves => "Leaves",
            Kind::Built => "Built",
            Kind::Detail => "Fine detail",
            Kind::Prop => "Things that stand in it",
        }
    }

    /// Its word in the agents' calls.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Kind::Ground => "ground",
            Kind::Rock => "rock",
            Kind::Bark => "bark",
            Kind::Leaves => "leaves",
            Kind::Built => "building",
            Kind::Detail => "detail",
            Kind::Prop => "prop",
        }
    }

    /// What a picture is of, by its path and the kind of surface the game
    /// has under the material: footsteps know a rock from a leaf. `stands`
    /// when it is on a thing that stands in the level.
    fn of(path: &str, surface: &str, stands: bool) -> Kind {
        /// Where the things are that nothing in nature is among.
        const MADE: [&str; 4] = ["objects\\weapons\\", "objects\\vehicles\\", "objects\\powerups\\", "objects\\characters\\"];
        const WORDS: [(Kind, &[&str]); 4] = [
            (Kind::Leaves, &["leaf", "leaves", "foliage", "frond", "fern", "bush", "plant", "vine", "ivy", "flower", "needle", "canopy", "shrub", "blade", "reed"]),
            (Kind::Bark, &["bark", "trunk", "wood", "branch", "stump", "tree"]),
            (Kind::Rock, &["rock", "cliff", "boulder", "stone"]),
            (Kind::Ground, &["ground", "grass", "dirt", "sand", "snow", "mud", "terrain", "soil", "gravel", "moss", "ice"]),
        ];
        let leaf = path.rsplit('\\').next().unwrap_or(path).to_ascii_lowercase();
        let surface = surface.to_ascii_lowercase();
        let has = |text: &str, words: &[&str]| text.split(['_', ' ']).any(|part| words.iter().any(|w| part.starts_with(w)));
        if has(&leaf, &["detail"]) {
            return Kind::Detail;
        }
        // A rocket is no rock and a sword's blade no leaf.
        let path = path.to_ascii_lowercase();
        if stands && MADE.iter().any(|made| path.starts_with(made)) {
            return Kind::Prop;
        }
        let named = |text: &str| WORDS.iter().find(|(_, words)| has(text, words)).map(|(kind, _)| *kind);
        // Its own name first: a wall of stone blocks is stone under foot.
        let kind = if stands { named(&leaf).filter(|kind| *kind != Kind::Ground) } else { named(&leaf).or_else(|| named(&surface)) };
        kind.unwrap_or(if stands { Kind::Prop } else { Kind::Built })
    }
}

/// A picture the level wears.
#[derive(Clone, Debug)]
pub(crate) struct Worn {
    pub tag: TagId,
    pub path: String,
    pub kind: Kind,
    /// How much of what is seen of the level has it, 0 to 1. `None` for
    /// plants, which are laid and not counted.
    pub share: Option<f32>,
    /// The materials that have it, the largest first.
    pub on: Vec<String>,
    /// Across and down.
    pub size: [u32; 2],
    /// It, no larger than the sheet shows it.
    pub small: Arc<Picture>,
    /// The middle of the largest face of the level itself that has it, and
    /// how far round that to look.
    pub at: Option<([f32; 3], f32)>,
    /// How much of it is how light.
    pub tones: Arc<Tones>,
    /// The colour there is most light of.
    pub colour: [u8; 3],
}

impl Worn {
    /// `cliff_moss` of `scenarios\\bitmaps\\cliff_moss`, in words.
    pub(crate) fn name(&self) -> String {
        self.path.rsplit('\\').next().unwrap_or(&self.path).replace('_', " ")
    }
}

/// The names of the other levels that have a picture, by its tag.
pub(super) type Elsewhere = BTreeMap<u32, Vec<String>>;

/// How often each object stands in the level, each time by its size
/// squared.
pub(super) type Stands = BTreeMap<u32, f32>;

/// What wears a material.
#[derive(Default)]
struct Material {
    area: f64,
    /// Of `area`, on things that stand in the level.
    stands: f64,
    /// The largest face of the level itself, and its middle.
    largest: Option<(f64, [f32; 3])>,
    plant: bool,
    surface: String,
}

/// A picture as it is added up.
#[derive(Default)]
struct Sum {
    area: f64,
    plant: bool,
    largest: Option<(f64, [f32; 3])>,
    /// How much of each kind.
    kinds: BTreeMap<Kind, f64>,
    on: Vec<(f64, String)>,
}

fn area(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f64 {
    let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let twice = n.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    if twice.is_finite() { twice * 0.5 } else { 0.0 }
}

/// `most` is `other` when that face is larger.
fn larger(most: &mut Option<(f64, [f32; 3])>, other: Option<(f64, [f32; 3])>) {
    if let Some(other) = other.filter(|o| o.0 > most.map_or(0.0, |m| m.0)) {
        *most = Some(other);
    }
}

/// Whether a picture's colours are seen: not a bump map or a mask, and not
/// one of those the game has for a material without its own.
fn is_seen(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let leaf = path.rsplit('\\').next().unwrap_or(&path);
    let hidden = |part: &str| ["bump", "bumps", "normal", "normals", "height", "mask", "vectors"].contains(&part);
    !PLAIN.iter().any(|p| path.contains(p)) && !leaf.split('_').any(hidden)
}

/// Every picture of the level at `from`, the one that covers most first.
/// `stop` ends it early, with nothing.
pub(super) fn read(from: &Origin, stands: &Stands, stop: &AtomicBool) -> Result<Vec<Worn>, String> {
    let go_on = || if stop.load(Ordering::Relaxed) { Err("another level was opened".to_owned()) } else { Ok(()) };
    let source = &from.open;
    let mut map = source.open().map_err(|e| format!("the level did not open: {e}"))?;
    let mut raw = geometry::RawFiles::open(source).map_err(|e| format!("the level's files did not open: {e}"))?;
    let mut files = scene::resource_files(source);
    let mut materials: BTreeMap<u32, Material> = BTreeMap::new();

    // A level with no collision to read has no kinds of surface.
    for (shader, surface) in collision_surfaces(&mut map).unwrap_or_default().into_iter().flatten() {
        materials.entry(shader.0).or_default().surface = surface;
    }
    let (parts, _) = geometry::world_parts(&mut map, &mut raw).map_err(|e| format!("the level's geometry did not read: {e}"))?;
    for part in &parts {
        let on = |i: u32| part.positions.get(i as usize).copied();
        let material = materials.entry(part.shader.0).or_default();
        for t in &part.tris {
            let (Some(a), Some(b), Some(c)) = (on(t[0]), on(t[1]), on(t[2])) else { continue };
            let face = area(a, b, c);
            material.area += face;
            larger(&mut material.largest, Some((face, [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0))));
        }
    }
    drop(parts);

    let ctx = Context::read(&mut map).map_err(|e| format!("the level's tags did not read: {e}"))?;
    for (object, often) in stands {
        go_on()?;
        // One with nothing to see, as a spawn point's, has no pictures.
        let Ok(piece) = preview::object(&mut map, &ctx, &mut files, TagId(*object), None) else { continue };
        let Ok(shaders) = tags::model::material_shaders(&mut map, piece.mode, Some(&ctx.meta)) else { continue };
        let model = &piece.model.model;
        for draw in model.draws.iter().chain(&model.transparents) {
            let from = draw.first_index as usize;
            let (Some(corners), Some(shader)) = (model.indices.get(from..from + draw.index_count as usize), shaders.get(usize::from(draw.material))) else {
                continue;
            };
            let on = |i: u32| model.vertices.get(i as usize).map(|v| v.position);
            let all = corners.as_chunks::<3>().0.iter().filter_map(|t| Some(area(on(t[0])?, on(t[1])?, on(t[2])?)));
            let all = all.sum::<f64>() * f64::from(*often);
            let material = materials.entry(shader.0).or_default();
            material.area += all;
            material.stands += all;
        }
    }
    let plants: Vec<TagId> = map.tags().iter().filter(|t| t.group.0 == *b"DECR").map(|t| t.id).collect();
    for set in plants {
        for shader in decorator_shaders(&ctx, set).unwrap_or_default() {
            materials.entry(shader.0).or_default().plant = true;
        }
    }

    let seen: f64 = materials.values().map(|m| m.area).sum();
    let mut sums: BTreeMap<u32, Sum> = BTreeMap::new();
    for (shader, material) in materials.into_iter().filter(|(_, m)| m.area > 0.0 || m.plant) {
        let shader = TagId(shader);
        let Some(name) = map.tag(shader).ok().and_then(|t| t.name.clone()) else { continue };
        let Ok((_, mut bitmaps)) = scene::shader_bitmaps(&mut map, shader) else { continue };
        bitmaps.sort_unstable_by_key(|id| id.0);
        bitmaps.dedup();
        for id in bitmaps {
            let Some(path) = map.tag(id).ok().and_then(|t| t.name.clone()).filter(|p| is_seen(p)) else { continue };
            let sum = sums.entry(id.0).or_default();
            sum.area += material.area;
            sum.plant |= material.plant;
            larger(&mut sum.largest, material.largest);
            let stands = material.stands * 2.0 > material.area;
            let kind = if material.plant && material.area == 0.0 { Kind::Leaves } else { Kind::of(&path, &material.surface, stands) };
            *sum.kinds.entry(kind).or_default() += material.area.max(f64::MIN_POSITIVE);
            sum.on.push((material.area, name.clone()));
        }
    }

    let mut disc = from.disc();
    let mut out = Vec::with_capacity(sums.len());
    for (id, mut sum) in sums {
        go_on()?;
        let tag = TagId(id);
        let Some(path) = map.tag(tag).ok().and_then(|t| t.name.clone()) else { continue };
        // One that does not decode cannot be recoloured either.
        let Ok(picture) = original(&mut map, &mut files, disc.as_mut(), tag) else { continue };
        let Some(colour) = mean_colour(&picture.rgba) else { continue };
        sum.on.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let kind = sum.kinds.iter().max_by(|a, b| a.1.total_cmp(b.1)).map_or(Kind::Built, |(kind, _)| *kind);
        let share = (sum.area > 0.0 && seen > 0.0).then(|| (sum.area / seen) as f32);
        let on = sum.on.into_iter().map(|(_, name)| name).collect();
        let size = [picture.width, picture.height];
        let small = small(picture);
        let tones = Arc::new(tones(&small));
        let at = sum.largest.map(|(face, middle)| (middle, (face.sqrt() as f32).max(LOOK)));
        out.push(Worn { tag, path, kind, share, on, size, small: Arc::new(small), at, tones, colour });
    }
    out.sort_by(|a, b| b.share.unwrap_or(0.0).total_cmp(&a.share.unwrap_or(0.0)).then_with(|| a.path.cmp(&b.path)));
    Ok(out)
}

/// By picture of `all`, the other levels of the disc that have one of the
/// same name. Those in none are left out. `stop` ends it early.
pub(super) fn elsewhere(from: &Origin, all: &[Worn], stop: &AtomicBool) -> Elsewhere {
    let mut out = Elsewhere::new();
    let Some(disc) = &from.whole else { return out };
    let ours: BTreeMap<String, u32> = all.iter().map(|w| (w.path.to_ascii_lowercase(), w.tag.0)).collect();
    for name in disc.map_names() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if name.eq_ignore_ascii_case(&from.name) || NO_LEVEL.iter().any(|n| name.eq_ignore_ascii_case(n)) {
            continue;
        }
        let Ok(map) = disc.open_map(&name) else { continue };
        for tag in map.tags().iter().filter(|t| t.group == tags::shader::BITM) {
            let Some(path) = tag.name.as_deref() else { continue };
            if let Some(ours) = ours.get(&path.to_ascii_lowercase()) {
                out.entry(*ours).or_default().push(name.clone());
            }
        }
    }
    out
}

/// How much of `picture` is how light: of what is not seen through, unless
/// that is all of it.
fn tones(picture: &Picture) -> Tones {
    let pixels = || picture.rgba.as_chunks::<4>().0.iter();
    let solid = pixels().any(|p| p[3] >= SOLID);
    Tones::of(pixels().filter(|p| !solid || p[3] >= SOLID).map(|p| [p[0], p[1], p[2]]))
}

/// `picture`, no larger than the sheet shows it.
fn small(picture: Picture) -> Picture {
    let long = picture.width.max(picture.height);
    if long <= SMALL {
        return picture;
    }
    let to = |side: u32| (side * SMALL / long).max(1);
    let (width, height) = (to(picture.width), to(picture.height));
    let Some(whole) = image::RgbaImage::from_raw(picture.width, picture.height, picture.rgba) else {
        return Picture { width: 0, height: 0, rgba: Vec::new() };
    };
    Picture { width, height, rgba: image::imageops::thumbnail(&whole, width, height).into_raw() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_picture_is_of_is_its_name_and_else_what_is_under_foot() {
        for (path, surface, stands, want) in [
            ("scenarios\\bitmaps\\cliff_moss", "hard_terrain_stone", false, Kind::Rock),
            ("scenarios\\bitmaps\\path_a", "soft_terrain_dirt", false, Kind::Ground),
            ("scenarios\\bitmaps\\panel_a", "hard_metal_thin", false, Kind::Built),
            ("scenarios\\objects\\pine\\pine_branch", "", true, Kind::Bark),
            ("scenarios\\objects\\pine\\pine_needles", "", true, Kind::Leaves),
            ("objects\\crate\\crate_a", "hard_metal_thick", true, Kind::Prop),
            ("objects\\sandbag\\sandbag_a", "", true, Kind::Prop),
            ("objects\\weapons\\support_high\\rocket_launcher\\bitmaps\\rocket_launcher", "", true, Kind::Prop),
            ("objects\\powerups\\rocket_launcher_ammo\\bitmaps\\rocket_launcher_ammo", "", true, Kind::Prop),
            // A part of a word is no word: `price` has no ice in it.
            ("scenarios\\bitmaps\\price", "", false, Kind::Built),
            ("scenarios\\bitmaps\\detail_rock_a", "hard_terrain_stone", false, Kind::Detail),
        ] {
            assert_eq!(Kind::of(path, surface, stands), want, "{path}");
        }
    }

    #[test]
    fn a_bump_map_is_no_picture_to_colour() {
        for hidden in ["a\\cliff_bump", "a\\wall_normal", "shaders\\default_bitmaps\\bitmaps\\gray_50_percent", "a\\grass_mask"] {
            assert!(!is_seen(hidden), "{hidden}");
        }
        assert!(is_seen("a\\cliff_moss") && is_seen("a\\bumpy_road"));
    }

    #[test]
    fn a_face_has_its_area_and_a_broken_one_none() {
        assert_eq!(area([0.0; 3], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]), 3.0);
        assert_eq!(area([0.0; 3], [f32::NAN, 0.0, 0.0], [0.0, 3.0, 0.0]), 0.0);
        let mut most = None;
        for face in [Some((0.0, [9.0; 3])), Some((2.0, [1.0; 3])), None, Some((1.0, [2.0; 3]))] {
            larger(&mut most, face);
        }
        assert_eq!(most, Some((2.0, [1.0; 3])), "one with no size is never looked at");
    }

    #[test]
    fn what_is_seen_through_is_no_part_of_a_picture_s_tones() {
        let of = |rgba: Vec<u8>| tones(&Picture { width: 2, height: 1, rgba });
        let leaf = of(vec![20, 90, 30, 255, 0, 0, 0, 0]);
        assert_eq!(leaf, Tones::of([[20, 90, 30]].into_iter()));
        // One whose alpha is something else has all of its own.
        assert_eq!(of(vec![20, 90, 30, 0, 200, 0, 0, 0]), Tones::of([[20, 90, 30], [200, 0, 0]].into_iter()));
    }

    #[test]
    fn the_sheet_s_picture_keeps_its_shape() {
        let whole = Picture { width: 384, height: 192, rgba: [10, 20, 30, 255].repeat(384 * 192) };
        let small = small(whole);
        assert_eq!((small.width, small.height, small.rgba.len()), (96, 48, 96 * 48 * 4));
        assert_eq!(small.rgba[..4], [10, 20, 30, 255]);
    }
}
