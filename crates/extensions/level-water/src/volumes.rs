//! The volumes of Halo 3's water that somebody laid
//! (docs/engine/native-render/water.md, "Volumes").
//!
//! A Halo 3 level says where its water is with convex volumes (`sddt`), each
//! with the way it runs, and what floats, what is carried and what is under
//! water is inside one. Water laid on another level has none, so it gets them
//! here, shaped as Halo 3's own are: Last Resort's sea is one box down past
//! its bed, and Valhalla's river is a box for each of its bends.
//!
//! ```text
//!  a level's own water, a rectangle ─> a box, its bottom from the ground ─┐
//!  the open sea ─────────────────────> boxes where water comes to ────────┤
//!  a sheet that stands ──────────────> a box, down to its deepest corner ─┼─> the pack's
//!  a sheet that runs ────────────────> a box for each bend, and its flow ─┘   underwater settings
//! ```
//!
//! The game's simulation and its picture both lay water through here, so what
//! floats and what one sees from below are one water's.

use level_packs::water_authored::UV_PER_UNIT;
use level_packs::water_pack::{Pack, Surface, Underwater, Volume};
use level_packs::water_sheets::{Sheet, SheetUnder};
use water_shore::sea::Sea;
use water_shore::{Ground, Triangle};

use crate::shore::HARDLY;
use crate::surfaces::has_waves;

/// How deep Last Resort's volume is, world units: `water_physics0` stands from
/// -6.71977 to -2.96168.
pub const DEEP: f32 = 3.758;
/// Last Resort's underwater setting: how murky, and the colour it fades to.
pub const MURKINESS: f32 = 1.0;
pub const FOG: [f32; 3] = [0.0353, 0.1333, 0.1294];
/// How far a volume goes past the deepest bed that was found, and past its
/// water at the sides.
const PAST: f32 = 0.1;
/// Beds are looked for at this many places a side of a surface's bounds.
const SIDE: usize = 24;
/// A bend ends where the water has turned this far, as a cosine (20 degrees to
/// begin with), or has come down this many world units. The next is used where
/// the one before makes more than [`BENDS`] of them.
const TURNS: [(f32, f32); 4] = [(0.94, 1.0), (0.82, 2.0), (0.5, 4.0), (-1.0, f32::INFINITY)];
/// Valhalla's river has twelve, a map's water is asked about at every point
/// that floats, and each is looked at.
const BENDS: usize = 32;

/// The most boxes the open sea has, for the same reason.
const REACHES: usize = 48;

/// Puts the volumes of the laid water in `pack`: of its surfaces `chosen`,
/// Halo 3's water on a level's own or a rectangle, under one setting, of
/// the open `sea` under another, and of `sheets` under one each.
pub(crate) fn lay<'a>(
    pack: &mut Pack,
    chosen: &[usize],
    sea: Option<&Sea>,
    sheets: impl Iterator<Item = (usize, &'a Sheet)>,
    ground: Option<&Ground>,
) {
    let mut settings = Vec::new();
    let of = |at: usize| pack.surfaces.get(at).filter(|s| has_waves(pack, s));
    let still: Vec<Volume> = chosen.iter().filter_map(|&at| over(of(at)?, ground)).collect();
    if !still.is_empty() {
        settings.push(setting("placed", None, still));
    }
    if let Some(sea) = sea {
        settings.push(setting("sea", None, sea.boxes(REACHES).iter().map(|r| reach(r, sea.height())).collect()));
    }
    for (at, sheet) in sheets {
        let Some(surface) = of(at) else { continue };
        // What nothing floats in has no volume, as in a level of Bungie's.
        let volumes = match sheet.floats {
            false => Vec::new(),
            true if sheet.drift == [0.0; 2] => standing(surface).into_iter().collect(),
            true => bends(surface, sheet.drift),
        };
        settings.push(setting(&format!("sheet:{}", sheet.id), sheet.under, volumes));
    }
    pack.underwater.extend(settings);
}

fn setting(name: &str, under: Option<SheetUnder>, volumes: Vec<Volume>) -> Underwater {
    let (murkiness, fog_color) = under.map_or((MURKINESS, FOG), |u| (-HARDLY.ln() / u.fog, u.colour));
    Underwater { name: name.to_owned(), murkiness, fog_color, volumes }
}

/// The box under `surface`: down past its lowest bed, and no less deep than
/// Last Resort's.
fn over(surface: &Surface, ground: Option<&Ground>) -> Option<Volume> {
    let (lo, _) = surface.bounds()?;
    let points = places(surface);
    let beds = ground.map(|ground| ground.beds(&points)).unwrap_or_default();
    let lowest = beds.into_iter().flatten().reduce(f32::min).map_or(f32::INFINITY, |bed| bed - PAST);
    boxed(triangles(surface), [1.0, 0.0], lowest.min(lo[2] - DEEP), [0.0; 3])
}

/// The box of part of the open sea: down past its lowest bed, no less deep than
/// Last Resort's, and not into a room under it.
fn reach(of: &water_shore::sea::Reach, top: f32) -> Volume {
    let bed = of.bed.map_or(f32::INFINITY, |bed| bed - PAST).min(top - DEEP);
    let bottom = of.roof.map_or(bed, |roof| bed.max(roof));
    let ([x0, y0], [x1, y1]) = (of.lo, of.hi);
    let planes = vec![
        [0.0, 0.0, 1.0, top],
        [0.0, 0.0, -1.0, -bottom],
        [1.0, 0.0, 0.0, x1 + PAST],
        [-1.0, 0.0, 0.0, PAST - x0],
        [0.0, 1.0, 0.0, y1 + PAST],
        [0.0, -1.0, 0.0, PAST - y0],
    ];
    Volume { planes, flow: [0.0; 3] }
}

/// Points spread over `surface`, on it.
fn places(surface: &Surface) -> Vec<[f32; 3]> {
    let Some((lo, hi)) = surface.bounds() else { return Vec::new() };
    let on = |i: usize, k: usize| lo[k] + (hi[k] - lo[k]) * (i as f32 + 0.5) / SIDE as f32;
    let mut out = Vec::new();
    for i in 0..SIDE * SIDE {
        let at = [on(i % SIDE, 0), on(i / SIDE, 1)];
        let z = triangles(surface).find_map(|t| water_shore::height(&t, at));
        out.extend(z.map(|z| [at[0], at[1], z]));
    }
    // A small one may lie between all of those.
    out.extend(triangles(surface).take(SIDE).map(|[a, b, c]| std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0)));
    out
}

/// The box under water that stands, down to its deepest corner.
fn standing(surface: &Surface) -> Option<Volume> {
    boxed(triangles(surface), [1.0, 0.0], bottom(surface, surface.triangles.iter()), [0.0; 3])
}

/// How far down the volume of some of a sheet's triangles goes. One with no
/// depth to its corners has no ground under it.
fn bottom<'a>(surface: &Surface, of: impl Iterator<Item = &'a [u32; 3]>) -> f32 {
    let corners = of.flatten().filter_map(|&i| surface.vertices.get(i as usize));
    let low = corners.map(|v| v.position[2] - v.water[1]).fold(f32::INFINITY, f32::min);
    let measured = surface.vertices.iter().any(|v| v.water[1] > 0.0);
    low - if measured { PAST } else { DEEP }
}

/// The boxes under water that runs: `drift` is how far its pattern goes a
/// second along its texture.
fn bends(surface: &Surface, drift: [f32; 2]) -> Vec<Volume> {
    let speed = (drift[0] * drift[0] + drift[1] * drift[1]).sqrt();
    // Each triangle, how far down the water it is, its height and its way.
    let mut along: Vec<(f32, f32, [f32; 2], &[u32; 3])> = surface
        .triangles
        .iter()
        .filter_map(|t| {
            let [a, b, c] = t.map(|i| surface.vertices.get(i as usize));
            let (a, b, c) = (a?, b?, c?);
            let run = [a, b, c].iter().map(|v| (v.uv[0] * drift[0] + v.uv[1] * drift[1]) / speed).sum::<f32>();
            let z = (a.position[2] + b.position[2] + c.position[2]) / 3.0;
            let way = way([a, b, c].map(|v| ([v.position[0], v.position[1]], v.uv)), drift)?;
            Some((run / (3.0 * UV_PER_UNIT), z, way, t))
        })
        .collect();
    along.sort_by(|a, b| a.0.total_cmp(&b.0));
    let stretches = |(turn, fall): (f32, f32)| {
        let mut out = Vec::new();
        let mut rest = &along[..];
        while let Some(&(_, top, first, _)) = rest.first() {
            let on = |t: &(f32, f32, [f32; 2], &[u32; 3])| {
                t.2[0] * first[0] + t.2[1] * first[1] >= turn && (top - t.1).abs() <= fall
            };
            let (bend, after) = rest.split_at(rest.iter().position(|t| !on(t)).unwrap_or(rest.len()).max(1));
            rest = after;
            out.push(bend);
        }
        out
    };
    let mut found = Vec::new();
    for limits in TURNS {
        found = stretches(limits);
        if found.len() <= BENDS {
            break;
        }
    }
    let volume = |bend: &[(f32, f32, [f32; 2], &[u32; 3])]| {
        let sum = bend.iter().fold([0.0; 2], |s: [f32; 2], t| [s[0] + t.2[0], s[1] + t.2[1]]);
        let way = unit(sum).or_else(|| Some(bend.first()?.2))?;
        let corners = bend.iter().filter_map(|t| triangle(surface, t.3));
        boxed(corners, way, bottom(surface, bend.iter().map(|t| t.3)), [way[0] * speed, way[1] * speed, 0.0])
    };
    found.into_iter().filter_map(volume).collect()
}

/// The way over the ground that `drift` along the texture goes on a triangle
/// of corners (place, texture); none where its texture is one point.
fn way(t: [([f32; 2], [f32; 2]); 3], drift: [f32; 2]) -> Option<[f32; 2]> {
    let sub = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let [(a, at), (b, bt), (c, ct)] = t;
    let (p, q, s, r) = (sub(b, a), sub(c, a), sub(bt, at), sub(ct, at));
    let area = s[0] * r[1] - s[1] * r[0];
    // How much of each edge makes up the drift.
    let (m, n) = (drift[0] * r[1] - drift[1] * r[0], s[0] * drift[1] - s[1] * drift[0]);
    unit([(p[0] * m + q[0] * n) * area.signum(), (p[1] * m + q[1] * n) * area.signum()])
}

fn unit(v: [f32; 2]) -> Option<[f32; 2]> {
    let long = (v[0] * v[0] + v[1] * v[1]).sqrt();
    (long.is_finite() && long > 1e-9).then(|| [v[0] / long, v[1] / long])
}

/// The box round `water`, its sides along and across `way`: from `bottom` to
/// the top of the water.
fn boxed(water: impl Iterator<Item = Triangle>, way: [f32; 2], bottom: f32, flow: [f32; 3]) -> Option<Volume> {
    let sides = [[way[0], way[1]], [-way[0], -way[1]], [-way[1], way[0]], [way[1], -way[0]]];
    let mut far = [f32::NEG_INFINITY; 4];
    let mut top = f32::NEG_INFINITY;
    for p in water.flatten() {
        for (far, side) in far.iter_mut().zip(sides) {
            *far = far.max(side[0] * p[0] + side[1] * p[1]);
        }
        top = top.max(p[2]);
    }
    if !top.is_finite() || !bottom.is_finite() {
        return None;
    }
    let mut planes = vec![[0.0, 0.0, 1.0, top], [0.0, 0.0, -1.0, -bottom]];
    planes.extend(sides.iter().zip(far).map(|(side, far)| [side[0], side[1], 0.0, far + PAST]));
    Some(Volume { planes, flow })
}

fn triangles(surface: &Surface) -> impl Iterator<Item = Triangle> + '_ {
    surface.triangles.iter().filter_map(|t| triangle(surface, t))
}

fn triangle(surface: &Surface, t: &[u32; 3]) -> Option<Triangle> {
    let [a, b, c] = t.map(|i| surface.vertices.get(i as usize).map(|v| v.position));
    Some([a?, b?, c?])
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::h2::plain_look;
    use crate::surfaces;
    use level_packs::water_authored::{Doc, surface_of};
    use level_packs::water_sheets::SheetLook;
    use sim_core::water::within;

    fn sheet(id: &str, drift: [f32; 2], corners: Vec<[f32; 8]>, triangles: Vec<[u32; 3]>) -> Sheet {
        let look = SheetLook {
            material: None,
            style: None,
            colour: [0.02, 0.08, 0.1],
            clarity: 4.0,
            waves: [0.24, 8.0, 2.0],
            ripples: 0.5,
            crests: 0.5,
            shine: 0.04,
        };
        Sheet { id: id.into(), look, drift, shore: None, floats: true, under: None, corners, triangles }
    }

    fn laid(doc: &Doc, mut pack: Pack, ground: Option<&Ground>) -> Pack {
        let (done, ..) = surfaces::apply(&mut pack, doc, &plain_look, ground);
        assert!(done.skipped.is_empty(), "{:?}", done.skipped);
        pack
    }

    fn inside(setting: &Underwater, p: [f32; 3]) -> Option<[f32; 3]> {
        setting.volumes.iter().find(|v| within(&v.planes, p)).map(|v| v.flow)
    }

    /// A Halo 2 level's sea picked as Halo 3's.
    #[test]
    fn a_level_s_own_sea_gets_a_box_down_to_its_bed() {
        let (rect, _) = Doc::default().add(None, [0.0, 0.0, 40.0, 40.0], 2.0, "plain").unwrap();
        let sea = Pack { structure_checksum: 0xaf, looks: vec![plain_look()], surfaces: vec![surface_of(&rect.surfaces[0], 0)], ..Pack::default() };
        let mut doc = Doc::default();
        assert!(laid(&doc, sea.clone(), None).underwater.is_empty(), "Halo 2's has none");
        doc.styles.insert("bsp:000000af:0".into(), "halo3".into());
        let bare = laid(&doc, sea.clone(), None);
        let [setting] = &bare.underwater[..] else { panic!("{:?}", bare.underwater) };
        assert_eq!((setting.murkiness, setting.fog_color), (MURKINESS, FOG));
        assert_eq!(inside(setting, [20.0, 20.0, 2.0 - DEEP + 0.1]), Some([0.0; 3]), "as deep as Last Resort's, and still");
        assert_eq!(inside(setting, [20.0, 20.0, 2.0 - DEEP - 0.1]), None);
        assert_eq!(inside(setting, [41.0, 20.0, 1.0]), None);
        let mut ground = Ground::default();
        let bed = |x: f32, y: f32| [x, y, -8.0];
        ground.face([bed(-9.0, -9.0), bed(99.0, -9.0), bed(-9.0, 99.0)], [0.0, 0.0, 1.0]);
        let deep = laid(&doc, sea, Some(&ground));
        assert_eq!(inside(&deep.underwater[0], [20.0, 20.0, -7.9]), Some([0.0; 3]));
        assert_eq!(inside(&deep.underwater[0], [20.0, 20.0, -8.2]), None);
        assert_eq!(Pack::parse(&deep.to_bytes().expect("bytes")).expect("a pack"), deep);
    }

    /// A river that runs east and then north.
    fn beck() -> Sheet {
        let (mut corners, mut triangles) = (Vec::new(), Vec::new());
        let mut run = 0.0;
        for k in 0..=20u32 {
            let far = k as f32 * 2.0;
            let (at, side) = if k <= 10 { ([far, 0.0], [0.0, 1.5]) } else { ([20.0, far - 20.0], [-1.5, 0.0]) };
            if k > 0 {
                run += 2.0;
                let n = corners.len() as u32;
                triangles.extend([[n - 2, n, n - 1], [n - 1, n, n + 1]]);
            }
            let v = -run * UV_PER_UNIT;
            corners.push([at[0] - side[0], at[1] - side[1], 1.0, 1.2, 1.0, 0.0, 1.5 * UV_PER_UNIT, v]);
            corners.push([at[0] + side[0], at[1] + side[1], 1.0, 1.2, 1.0, 0.0, -1.5 * UV_PER_UNIT, v]);
        }
        sheet("beck", [0.0, -0.8], corners, triangles)
    }

    #[test]
    fn a_river_has_a_box_for_each_bend_and_runs_along_it() {
        let doc = Doc { sheets: vec![beck()], ..Doc::default() };
        let pack = laid(&doc, Pack::default(), None);
        let river = &pack.underwater[0];
        assert!((2..=BENDS).contains(&river.volumes.len()), "{}", river.volumes.len());
        let east = inside(river, [6.0, 0.0, 0.5]).expect("in the first reach");
        let north = inside(river, [20.0, 14.0, 0.5]).expect("in the second");
        assert!((east[0] - 0.8).abs() < 1e-3 && east[1].abs() < 1e-3, "{east:?}");
        assert!((north[1] - 0.8).abs() < 1e-3 && north[0].abs() < 1e-3, "{north:?}");
        assert_eq!(inside(river, [6.0, 0.0, -0.5]), None, "its bed is 1.2 down");
        assert_eq!(inside(river, [6.0, 9.0, 0.5]), None, "and its bank is dry");
    }

    #[test]
    fn water_nothing_floats_in_has_no_volume_and_a_sheet_its_own_fog() {
        let mut still = beck();
        still.floats = false;
        let mut lake = beck();
        (lake.id, lake.drift) = ("lake".into(), [0.0; 2]);
        lake.under = Some(SheetUnder { fog: 6.0, colour: [0.1, 0.2, 0.3] });
        let pack = laid(&Doc { sheets: vec![still, lake], ..Doc::default() }, Pack::default(), None);
        assert!(pack.underwater[0].volumes.is_empty());
        let lake = &pack.underwater[1];
        assert_eq!((lake.volumes.len(), lake.fog_color), (1, [0.1, 0.2, 0.3]));
        assert!(((-lake.murkiness * 6.0).exp() - HARDLY).abs() < 1e-4);
        assert_eq!(inside(lake, [6.0, 0.0, 0.5]), Some([0.0; 3]));
    }
}
