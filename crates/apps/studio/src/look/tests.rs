//! The look rules on invented block-outs and synthetic paintings
//! (docs/apps/studio/concepts.md, "Slices and proof", Material look): each
//! painting is drawn from the passes themselves, by role colour shaded by
//! the clay, then shifted, drifted, flattened or textured. No picture is
//! read from the disc or a generator.

use std::collections::{BTreeMap, BTreeSet};

use blockout_build::{Built, Document, Starter};

use super::colour::{self, Histogram, Swatch, Swatches};
use super::patch::{self, Receipt};
use super::*;
use crate::concepts::adherence;
use crate::concepts::passes::{BACKGROUND, Eye, Passes, ROLES};

pub(crate) const FLOOR: [u8; 3] = [120, 100, 80];
pub(crate) const WALL: [u8; 3] = [220, 200, 170];
pub(crate) const SKY: [u8; 3] = [215, 235, 255];
/// The clay's size in these tests: under the comparison raster's width, so
/// it is compared pixel for pixel.
pub(crate) const W: u32 = 192;
pub(crate) const H: u32 = 128;

pub(crate) const PLATE: &str = "  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n";
pub(crate) const BLOCK: &str = "  - {id: block, shape: block, size: [128, 128, 128], at: [0, 0, 0]}\n";

pub(crate) fn doc(brushes: &str) -> Document {
    Document::parse(&format!("map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n{brushes}")).unwrap()
}

pub(crate) fn eye_from(from: [f32; 3], at: [f32; 3]) -> Eye {
    Eye::new(from, [at[0] - from[0], at[1] - from[1], at[2] - from[2]], 60.0, W, H).unwrap()
}

/// In front of the block, above it, looking down at it.
pub(crate) fn eye() -> Eye {
    eye_from([0.64, -3.0, 2.0], [0.64, 0.64, 0.4])
}

pub(crate) fn scene(d: &Document, e: &Eye) -> (Built, Passes) {
    let built = blockout_build::build(d, &Starter::builtin().unwrap()).unwrap();
    let p = passes::render(d, &built, e);
    (built, p)
}

pub(crate) fn role_colour(role: &str) -> [u8; 3] {
    match role {
        "floor" => FLOOR,
        "wall" => WALL,
        "ceiling" => [130, 130, 150],
        _ => [180, 90, 60],
    }
}

fn shaded(c: [u8; 3], clay: &[u8]) -> [u8; 3] {
    let f = 0.75 + 0.25 * (adherence::luma(clay) / 220.0).min(1.2);
    c.map(|v| (f32::from(v) * f).round().clamp(0.0, 255.0) as u8)
}

/// A painting that keeps the clay's composition exactly: each pixel its
/// role's colour shaded by the clay, the sky where there is no face.
pub(crate) fn painted(p: &Passes) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.clay.len());
    for (i, &id) in p.ids.iter().enumerate() {
        let rgb = if id == BACKGROUND {
            SKY
        } else {
            shaded(role_colour(ROLES[((id - 1) % 4) as usize]), &p.clay[i * 4..i * 4 + 3])
        };
        out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    out
}

/// The whole picture moved by `(dx, dy)`, `fill` where nothing moved in.
pub(crate) fn shifted(rgba: &[u8], w: u32, h: u32, dx: i32, dy: i32, fill: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (sx, sy) = (x - dx, y - dy);
            if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                let i = ((sy as u32 * w + sx as u32) * 4) as usize;
                out.extend_from_slice(&rgba[i..i + 4]);
            } else {
                out.extend_from_slice(&[fill[0], fill[1], fill[2], 255]);
            }
        }
    }
    out
}

/// The pixels of `ids` moved by `(dx, dy)`; where they were, `fill`.
fn drifted(rgba: &[u8], p: &Passes, ids: &[u32], dx: i32, dy: i32, fill: [u8; 3]) -> Vec<u8> {
    let (w, h) = (p.width as i32, p.height as i32);
    let mut out = rgba.to_vec();
    for (i, id) in p.ids.iter().enumerate() {
        if ids.contains(id) {
            out[i * 4..i * 4 + 3].copy_from_slice(&fill);
        }
    }
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let (tx, ty) = (x + dx, y + dy);
            if ids.contains(&p.ids[i]) && tx >= 0 && ty >= 0 && tx < w && ty < h {
                let j = (ty * w + tx) as usize;
                out[j * 4..j * 4 + 3].copy_from_slice(&rgba[i * 4..i * 4 + 3]);
            }
        }
    }
    out
}

/// A rectangle inside the block's front wall (brush 1), moved by
/// `(dx, dy)` as a shifted painting shows it, in painting pixels.
pub(crate) fn wall_polygon(p: &Passes, dx: i32, dy: i32) -> Vec<[f32; 2]> {
    let wall = passes::id_of(1, "wall");
    let (mut x0, mut y0, mut x1, mut y1) = (p.width, p.height, 0, 0);
    for (i, &id) in p.ids.iter().enumerate() {
        if id == wall {
            let (x, y) = (i as u32 % p.width, i as u32 / p.width);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    let (ax, ay) = ((x0 as i32 + dx + 4) as f32, (y0 as i32 + dy + 4) as f32);
    let (bx, by) = ((x1 as i32 + dx - 3) as f32, (y1 as i32 + dy - 3) as f32);
    vec![[ax, ay], [bx, ay], [bx, by], [ax, by]]
}

fn uniform(rgb: [u8; 3]) -> Swatch {
    Swatch::of_rgba(&[rgb[0], rgb[1], rgb[2], 255].repeat(64), "test")
}

/// Swatches for the tests: forerunner floor is the painting's floor
/// pixels, human concrete its wall pixels; the rest are far colours.
pub(crate) fn swatches(p: &Passes, painting: &[u8]) -> Swatches {
    let of_role = |role: &str| -> Vec<u8> {
        p.ids
            .iter()
            .enumerate()
            .filter(|(_, id)| **id != BACKGROUND && ROLES[((**id - 1) % 4) as usize] == role)
            .flat_map(|(i, _)| painting[i * 4..i * 4 + 4].to_vec())
            .collect()
    };
    let mut s = Swatches::new();
    s.insert("starter/forerunner_floor".into(), Swatch::of_rgba(&of_role("floor"), "painted floor"));
    s.insert("starter/human_concrete".into(), Swatch::of_rgba(&of_role("wall"), "painted wall"));
    s.insert("starter/human_floor".into(), uniform([40, 90, 200]));
    s.insert("starter/covenant_floor".into(), uniform([150, 40, 170]));
    s.insert("starter/human_wall".into(), uniform([60, 80, 140]));
    s.insert("starter/covenant_wall".into(), uniform([140, 40, 160]));
    s.insert("starter/human_metal".into(), uniform([30, 30, 30]));
    s
}

fn measured(d: &Document, built: &Built, e: &Eye, p: &Passes, painting: &[u8], pw: u32, ph: u32, manual: &[ManualSpec]) -> Measured {
    measure(&Inputs { doc: d, built, eye: e, passes: p, painting, pw, ph }, manual)
}

fn region<'a>(m: &'a Measured, slot: &str) -> &'a RegionReport {
    m.region(slot).unwrap_or_else(|| {
        panic!("no region {slot}: {:?}", m.regions.iter().map(RegionReport::slot).collect::<Vec<_>>())
    })
}

fn why(r: &RegionReport) -> String {
    r.skip.clone().unwrap_or_default()
}

#[test]
fn oklab_is_white_at_one_and_round_trips_and_a_histogram_is_at_no_distance_from_itself() {
    let w = colour::oklab([255, 255, 255]);
    assert!((w[0] - 1.0).abs() < 1e-3 && w[1].abs() < 1e-3 && w[2].abs() < 1e-3, "{w:?}");
    assert_eq!(colour::oklab([0, 0, 0])[0], 0.0);
    for rgb in [[12, 200, 77], [255, 0, 0], [128, 128, 128], [3, 4, 250]] {
        let back = colour::srgb(colour::oklab(rgb));
        for k in 0..3 {
            assert!((i32::from(back[k]) - i32::from(rgb[k])).abs() <= 1, "{rgb:?} came back {back:?}");
        }
    }
    let a = Histogram::of([[10, 20, 30], [200, 100, 50], [200, 101, 50]]);
    let b = Histogram::of([[90, 90, 90]]);
    assert_eq!(colour::distance(&a, &a), Some(0.0));
    assert_eq!(colour::distance(&a, &b), colour::distance(&b, &a));
    assert!(colour::distance(&a, &b).unwrap() > 0.0);
    assert_eq!(colour::distance(&a, &Histogram::default()), None);
    let pooled = Histogram::pool([&a, &b]);
    assert_eq!(pooled.total, 4);
}

#[test]
fn a_painting_that_keeps_the_clay_qualifies_its_regions_and_ranks_the_nearest_pick() {
    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    assert!(m.registered(), "{:?}", m.frame);
    let floor = region(&m, "floor/floor");
    assert!(floor.qualified(), "{}: {:?}", why(floor), floor.local.as_ref().map(region::Local::json));
    let wall = region(&m, "block/wall");
    assert!(wall.qualified(), "{}: {:?}", why(wall), wall.local.as_ref().map(region::Local::json));
    assert_eq!(wall.faces.len(), 1, "only the block's front wall faces the eye");
    let l = wall.local.as_ref().unwrap();
    assert!(l.score.unwrap() >= region::LOCAL_MIN, "{:?}", l.json());

    let starter = Starter::builtin().unwrap();
    let sw = swatches(&p, &img);
    let ev = pool(&m, &starter, &sw);
    let floor_ev = ev.iter().find(|e| e.role == "floor").expect("floor evidence");
    assert_eq!(floor_ev.ranked[0].material, "starter/forerunner_floor", "{:?}", floor_ev.ranked);
    let c = floor_ev.from.iter().find(|c| c.brush == "floor").expect("the plate contributes");
    assert!(c.pixels > 0 && !c.manual);
    // A pick with no swatch is listed, not ranked.
    assert!(floor_ev.missing.contains(&"starter/forerunner_metal".to_owned()), "{:?}", floor_ev.missing);
    let wall_ev = ev.iter().find(|e| e.role == "wall").expect("wall evidence");
    assert_eq!(wall_ev.ranked[0].material, "starter/human_concrete", "{:?}", wall_ev.ranked);
    // Glass is no floor or wall pick.
    assert!(ev.iter().all(|e| e.ranked.iter().all(|r| !r.material.contains("glass"))));

    let look = suggest(&ev, &[]);
    assert_eq!(look.defaults["floor"].material, "starter/forerunner_floor");
    assert_eq!(look.defaults["wall"].material, "starter/human_concrete");
    // Stable on repeated input: the same measure, the same draft.
    let again = measured(&d, &built, &e, &p, &img, W, H, &[]);
    assert_eq!(again.json(), m.json());
    assert_eq!(suggest(&pool(&again, &starter, &sw), &[]), look);
    assert!(check(&look, &m, &ev, &starter).iter().all(|r| r.ok));
}

#[test]
fn two_floors_of_one_material_side_by_side_both_qualify_and_pool_into_the_floor() {
    let d = doc(&format!(
        "  - {{id: west, shape: floor_plate, size: [400, 1000, 16], at: [-5, -5, -0.16]}}\n  - {{id: east, shape: floor_plate, size: [600, 1000, 16], at: [-1, -5, -0.16]}}\n{BLOCK}"
    ));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    let (west, east) = (region(&m, "west/floor"), region(&m, "east/floor"));
    assert!(west.qualified(), "{}: {:?}", why(west), west.local.as_ref().map(region::Local::json));
    assert!(east.qualified(), "{}: {:?}", why(east), east.local.as_ref().map(region::Local::json));
    // Their seam is outline but no contour: one shade on both sides.
    let l = west.local.as_ref().unwrap();
    assert!(l.outline > l.supported, "{:?}", l.json());
    let ev = pool(&m, &Starter::builtin().unwrap(), &swatches(&p, &img));
    let floor = ev.iter().find(|e| e.role == "floor").unwrap();
    let from: BTreeSet<&str> = floor.from.iter().map(|c| c.brush.as_str()).collect();
    assert!(from.contains("west") && from.contains("east"), "{from:?}");
    assert!(floor.from.iter().all(|c| c.pixels > 0));
}

#[test]
fn a_cuts_cap_is_the_cutters_region_and_the_patch_repaints_it_as_the_cutters() {
    let d = doc(&format!(
        "{PLATE}{BLOCK}  - {{id: notch, shape: block, size: [64, 64, 64], at: [0.32, -0.32, 0.96], form: cut}}\n"
    ));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let notch: Vec<&str> = p.legend.iter().filter(|l| l.brush == "notch").map(|l| l.role).collect();
    assert!(!notch.is_empty(), "the notch's caps are drawn as the cutter's: {:?}", p.legend);
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    assert!(m.regions.iter().any(|r| r.brush == "notch"));
    let visible: BTreeSet<usize> = p.faces.iter().filter(|&&f| f > 0).map(|&f| f as usize - 1).collect();
    let defaults: BTreeMap<String, String> = [("wall".to_owned(), "starter/human_concrete".to_owned()), ("floor".to_owned(), "starter/forerunner_floor".to_owned())].into();
    let plan = patch::plan(&d, &built, &visible, &defaults, None, &Starter::builtin().unwrap()).unwrap();
    let cut: Vec<&patch::Impact> = plan.impacts.iter().filter(|i| i.brush == "notch").collect();
    assert!(!cut.is_empty(), "{:?}", plan.impacts);
    for i in &cut {
        assert!(i.faces.iter().all(|&f| built.owners[f].brush == 2), "a cap belongs to the cutter");
    }
    assert!(cut.iter().any(|i| !i.visible.is_empty()));
}

#[test]
fn two_walls_of_one_brush_are_one_region_and_its_hidden_walls_are_impacted() {
    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye_from([-2.0, -2.5, 2.0], [0.64, 0.64, 0.5]);
    let (built, p) = scene(&d, &e);
    let walls: Vec<_> = p.legend.iter().filter(|l| l.brush == "block" && l.role == "wall").collect();
    assert_eq!(walls.len(), 1, "one ID for every wall of the block");
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    let wall = region(&m, "block/wall");
    assert_eq!(wall.faces.len(), 2, "the -x and -y walls: {:?}", wall.faces);
    assert!(wall.qualified(), "{}: {:?}", why(wall), wall.local.as_ref().map(region::Local::json));
    let visible: BTreeSet<usize> = p.faces.iter().filter(|&&f| f > 0).map(|&f| f as usize - 1).collect();
    let defaults: BTreeMap<String, String> = [("wall".to_owned(), "starter/human_concrete".to_owned())].into();
    let plan = patch::plan(&d, &built, &visible, &defaults, None, &Starter::builtin().unwrap()).unwrap();
    let block = plan.impacts.iter().find(|i| i.brush == "block" && i.role == "wall").unwrap();
    assert_eq!(block.faces.len(), 4, "the whole role is the address: {:?}", block);
    assert_eq!(block.visible.len(), 2);
    assert_eq!(block.json()["hidden"], serde_json::json!(2));
    assert_eq!(block.via.as_deref(), Some("materials.wall"));
}

#[test]
fn a_mostly_occluded_region_abstains() {
    // A screen close to the eye hides most of the block's front.
    let d = doc(&format!("{PLATE}{BLOCK}  - {{id: screen, shape: block, size: [48, 16, 304], at: [0.4, -1.5, 0]}}\n"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    let wall = region(&m, "block/wall");
    assert!(wall.unoccluded > wall.pixels * 2, "{} of {}", wall.pixels, wall.unoccluded);
    assert!(why(wall).starts_with("occluded"), "{}", why(wall));
    assert!(region(&m, "floor/floor").qualified(), "{}", why(region(&m, "floor/floor")));
}

#[test]
fn another_aspect_is_not_registered_and_no_region_is_sampled() {
    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    // A letterboxed painting: the clay's width, two thirds of its height.
    let (pw, ph) = (W, H * 3 / 4);
    let img = painted(&p)[..(pw * ph * 4) as usize].to_vec();
    let m = measured(&d, &built, &e, &p, &img, pw, ph, &[]);
    assert!(!m.registered());
    assert!(m.compared.is_none());
    assert!(m.regions.iter().all(|r| !r.qualified() && r.local.is_none() && why(r).contains("not registered")), "{:?}", m.json());
    let ev = pool(&m, &Starter::builtin().unwrap(), &swatches(&p, &painted(&p)));
    assert!(ev.is_empty());
    assert!(suggest(&ev, &[]).defaults.is_empty());
}

#[test]
fn drift_in_one_region_of_a_good_frame_skips_that_region_only() {
    let d = doc(&format!("{PLATE}{BLOCK}  - {{id: crate, shape: block, size: [64, 64, 64], at: [-1, -0.6, 0]}}\n"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let good = painted(&p);
    let m0 = measured(&d, &built, &e, &p, &good, W, H, &[]);
    let crate_wall = region(&m0, "crate/wall");
    assert!(crate_wall.qualified(), "undrifted: {}: {:?}", why(crate_wall), crate_wall.local.as_ref().map(region::Local::json));

    let ids: Vec<u32> = p.legend.iter().filter(|l| l.brush == "crate").map(|l| l.id).collect();
    let plate = p.ids.iter().position(|&i| i == passes::id_of(0, "floor")).unwrap();
    let fill = [good[plate * 4], good[plate * 4 + 1], good[plate * 4 + 2]];
    let img = drifted(&good, &p, &ids, 5, 5, fill);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    assert!(why(region(&m, "crate/wall")).starts_with("shifted"), "{}", why(region(&m, "crate/wall")));
    assert!(region(&m, "floor/floor").qualified(), "{}", why(region(&m, "floor/floor")));
    assert!(region(&m, "block/wall").qualified(), "{}", why(region(&m, "block/wall")));
    // The frame as a whole still reads as a good painting (the 64-unit crate
    // is a large share of its edges, so the score drops, measured 0.97 to
    // 0.74), yet the frame score does not promote the drifted region.
    let (a, b) = (m0.frame.score.unwrap(), m.frame.score.unwrap());
    assert!(b < a && b > 0.5, "{a} {b}");
}

#[test]
fn a_flat_painting_is_insufficient_evidence_and_a_texture_heavy_one_is_no_evidence() {
    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let flat: Vec<u8> = [128, 128, 128, 255].repeat((W * H) as usize);
    let m = measured(&d, &built, &e, &p, &flat, W, H, &[]);
    assert!(m.frame.score.is_none(), "{:?}", m.frame);
    assert!(m.regions.iter().all(|r| !r.qualified()));
    for slot in ["floor/floor", "block/wall"] {
        assert!(why(region(&m, slot)).starts_with("insufficient evidence"), "{slot}: {}", why(region(&m, slot)));
    }

    // Blocks of two pixels, each lightened or darkened at random: about half
    // the samples sit on a painting contour (blocks of three measured 25 %,
    // the threshold itself).
    let mut textured = painted(&p);
    for y in 0..H {
        for x in 0..W {
            let (bx, by) = (x / 2, y / 2);
            let hash = (bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663)).wrapping_mul(2_654_435_761);
            let delta = (hash >> 24) as i32 % 221 - 110;
            let i = ((y * W + x) * 4) as usize;
            for k in 0..3 {
                textured[i + k] = (i32::from(textured[i + k]) + delta).clamp(0, 255) as u8;
            }
        }
    }
    let m = measured(&d, &built, &e, &p, &textured, W, H, &[]);
    assert!(m.regions.iter().all(|r| !r.qualified()), "{:?}", m.json());
    assert!(why(region(&m, "floor/floor")).starts_with("texture-heavy"), "{}", why(region(&m, "floor/floor")));
}

#[test]
fn a_manual_swatch_measures_a_shifted_painting_and_an_unseen_slot_is_unavailable() {
    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let good = painted(&p);
    let (dx, dy) = (8, 6);
    let img = shifted(&good, W, H, dx, dy, SKY);
    // The block's front, where the shifted painting shows it.
    let poly = wall_polygon(&p, dx, dy);
    let manual = vec![
        ManualSpec { brush: "block".into(), role: "wall".into(), polygon: poly.clone() },
        ManualSpec { brush: "block".into(), role: "ceiling".into(), polygon: poly[..3].to_vec() },
    ];
    let m = measured(&d, &built, &e, &p, &img, W, H, &manual);
    assert!(why(region(&m, "block/wall")).starts_with("shifted"), "{}", why(region(&m, "block/wall")));
    assert!(region(&m, "block/wall").manual, "the slot is marked as standing on a manual swatch");
    assert!(m.manual[0].error.is_none(), "{:?}", m.manual[0].error);
    assert!(m.manual[1].error.as_deref().unwrap().contains("unavailable"), "{:?}", m.manual[1].error);
    let starter = Starter::builtin().unwrap();
    let ev = pool(&m, &starter, &swatches(&p, &good));
    let wall_ev = ev.iter().find(|e| e.role == "wall").expect("the manual swatch is wall evidence");
    assert_eq!(wall_ev.from.len(), 1);
    assert!(wall_ev.from[0].manual);
    assert_eq!(wall_ev.ranked[0].material, "starter/human_concrete", "{:?}", wall_ev.ranked);
    let look = suggest(&ev, &manual[..1]);
    assert_eq!(look.defaults["wall"].material, "starter/human_concrete");
    let rows = check(&look, &m, &ev, &starter);
    assert!(rows.iter().any(|r| !r.ok && r.row == "swatches.block/ceiling"), "{rows:?}");
    // The file labels the correspondence manual and pins both pictures.
    let f = file_json(&look, &ev, "s", "eye/s1", "paint-sha", "clay-sha");
    assert_eq!(f["swatches"][0]["manual"], serde_json::json!(true));
    assert_eq!(f["swatches"][0]["painting_sha256"], serde_json::json!("paint-sha"));
    assert_eq!(f["swatches"][0]["clay_sha256"], serde_json::json!("clay-sha"));
    // Too few corners is refused.
    assert!(region::swatch_of(&img, W, H, &[[0.0, 0.0], [5.0, 5.0]]).is_err());
}

#[test]
fn a_staged_look_refuses_later_slices_and_uncited_picks_by_row() {
    let bad = LookDoc::parse(&serde_json::json!({
        "defaults": {"floor": "starter/forerunner_floor"},
        "overrides": [{"brush": "b14", "role": "wall", "material": "starter/human_concrete"}],
        "mood": {"sun": [1, 1, 1]},
        "suggestions": [{"brush": "b14", "note": "crates"}],
        "colour": 3,
    }))
    .unwrap_err();
    let row = |name: &str| bad.iter().find(|r| r.row == name).unwrap_or_else(|| panic!("{name}: {bad:?}")).why.clone().unwrap();
    assert!(row("overrides").contains("secondary views"));
    assert!(row("mood").contains("Lighting slice"));
    assert!(row("suggestions").contains("later slice"));
    assert!(row("colour").contains("no field"));
    // Empty later fields are no change and read back.
    assert!(LookDoc::parse(&serde_json::json!({"defaults": {}, "overrides": [], "suggestions": []})).is_ok());

    let d = doc(&format!("{PLATE}{BLOCK}"));
    let e = eye();
    let (built, p) = scene(&d, &e);
    let img = painted(&p);
    let m = measured(&d, &built, &e, &p, &img, W, H, &[]);
    let starter = Starter::builtin().unwrap();
    let ev = pool(&m, &starter, &swatches(&p, &img));
    let staged = |v: serde_json::Value| check(&LookDoc::parse(&v).unwrap(), &m, &ev, &starter);
    let rows = staged(serde_json::json!({"defaults": {
        "floor": "starter/covenant_rock",
        "ceiling": "starter/human_metal",
        "roof": "starter/human_metal",
        "wall": "shad:levels\\x",
    }}));
    let why_of = |rows: &[Row], name: &str| rows.iter().find(|r| r.row == name).and_then(|r| r.why.clone()).unwrap_or_default();
    assert!(why_of(&rows, "defaults.floor").contains("outside the floor shortlist"), "{rows:?}");
    assert!(why_of(&rows, "defaults.ceiling").contains("no qualified region"), "{rows:?}");
    assert!(why_of(&rows, "defaults.roof").contains("not a role"), "{rows:?}");
    assert!(why_of(&rows, "defaults.wall").contains("starter materials"), "{rows:?}");
    // With a reason and a qualified region of the key, it stands.
    let rows = staged(serde_json::json!({"defaults": {"floor": {"material": "starter/covenant_rock", "reason": "the painting's yard reads as broken rock", "region": "floor/floor"}}}));
    assert!(rows.iter().all(|r| r.ok), "{rows:?}");
}

#[test]
fn the_patch_keeps_authored_and_hand_edited_values_and_suppresses_a_default_that_would_repaint_one() {
    // A floating slab whose own wall is set: its underside (a ceiling)
    // follows that wall.
    let mut d = doc(&format!(
        "{PLATE}{BLOCK}  - {{id: slab, shape: block, size: [128, 128, 32], at: [3, 0, 2]}}\n"
    ));
    d.materials.insert("floor".into(), "starter/human_floor".into());
    d.brushes[2].faces.insert("wall".into(), "starter/covenant_wall".into());
    let starter = Starter::builtin().unwrap();
    let built = blockout_build::build(&d, &starter).unwrap();
    assert!(built.owners.iter().any(|o| o.brush == 2 && o.role == "ceiling"), "the slab's underside is drawn");
    let none = BTreeSet::new();
    let defaults: BTreeMap<String, String> = [
        ("floor".to_owned(), "starter/forerunner_floor".to_owned()),
        ("wall".to_owned(), "starter/human_concrete".to_owned()),
        ("ceiling".to_owned(), "starter/human_metal".to_owned()),
    ]
    .into();
    let plan = patch::plan(&d, &built, &none, &defaults, None, &starter).unwrap();
    let kind = |a: &str| plan.conflicts.iter().find(|c| c.address == a).map(|c| c.kind);
    assert_eq!(kind("materials.floor"), Some("authored"), "{:?}", plan.conflicts);
    assert_eq!(kind("materials.ceiling"), Some("suppressed"), "{:?}", plan.conflicts);
    assert!(plan.conflicts.iter().any(|c| c.why.contains("slab")));
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(plan.changes[0].address, "materials.wall");
    assert_eq!(plan.candidate.materials["floor"], "starter/human_floor", "kept");
    assert_eq!(plan.candidate.brushes, d.brushes, "brushes, faces and geometry untouched");
    assert!(plan.impacts.iter().all(|i| i.brush != "slab" || i.role != "wall"), "the slab's own wall stays");
    // The same input gives the same plan.
    assert_eq!(patch::plan(&d, &built, &none, &defaults, None, &starter).unwrap(), plan);

    // After a look: its own value is writable, a changed or deleted one is
    // a hand edit.
    let receipt: Receipt = patch::receipt_after(None, &plan);
    assert_eq!(receipt["materials.wall"].as_deref(), Some("starter/human_concrete"));
    let mut next = plan.candidate.clone();
    let again: BTreeMap<String, String> = [("wall".to_owned(), "starter/human_metal".to_owned())].into();
    let p2 = patch::plan(&next, &built, &none, &again, Some(&receipt), &starter).unwrap();
    assert_eq!(p2.changes.len(), 1, "{:?}", p2.conflicts);
    next.materials.insert("wall".into(), "starter/human_wall".into());
    let p3 = patch::plan(&next, &built, &none, &again, Some(&receipt), &starter).unwrap();
    assert_eq!(p3.conflicts[0].kind, "hand_edit");
    next.materials.remove("wall");
    let p4 = patch::plan(&next, &built, &none, &again, Some(&receipt), &starter).unwrap();
    assert_eq!(p4.conflicts[0].kind, "hand_edit", "a deleted value is kept deleted");
    assert!(p4.changes.is_empty());
}

#[test]
fn source_of_names_the_address_the_build_reads() {
    let mut d = doc(&format!("{PLATE}{BLOCK}  - {{id: slab, shape: block, size: [128, 128, 32], at: [3, 0, 2]}}\n"));
    d.materials.insert("wall".into(), "starter/human_wall".into());
    d.brushes[1].faces.insert("floor".into(), "starter/human_metal".into());
    d.brushes[2].faces.insert("wall".into(), "starter/covenant_wall".into());
    let built = blockout_build::build(&d, &Starter::builtin().unwrap()).unwrap();
    for o in &built.owners {
        let b = &d.brushes[o.brush];
        let value = match patch::source_of(&d, o.brush, o.role) {
            None => "dev".to_owned(),
            Some(a) if a.starts_with("materials.") => d.materials[a.strip_prefix("materials.").unwrap()].clone(),
            Some(a) => b.faces[a.rsplit('.').next().unwrap()].clone(),
        };
        assert_eq!(value, blockout_build::material_name(&d, b, o.role), "{} {}", b.id, o.role);
    }
}
