//! Every hull stands on something and none cuts into its neighbour.
//!
//! A hull's base is the band of its lowest vertices. Each base vertex
//! must lie at or below the terrain under it, within `SEAT`, or inside
//! another hull that carries it. Hulls of different instances may touch
//! but not interpenetrate by more than `CUT`; the hulls of one instance
//! (a cluster of beds, a building) are built to overlap. Overlays (portal
//! webs, glass, lights, gates and the side room's shutter) sit on or in
//! other geometry by design and are left out of the cut test.
use super::World;
use crate::director::site::Hull;
use crate::director::live::place::{Place, Point};

/// How far above the terrain or a support a base vertex may stand.
pub const SEAT: f32 = 0.35;
/// How deep one instance's hull may reach into another's.
pub const CUT: f32 = 0.3;

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub instance: String,
    pub hull: usize,
    pub kind: &'static str,
    pub at: Point,
    pub by: f32,
    pub other: Option<String>,
}

pub fn points(h: &Hull) -> impl Iterator<Item = Point> + '_ {
    h.faces.iter().flat_map(|f| f.ring.iter().copied())
}

// Positive inside the convex hull: the smallest distance to a face plane.
pub fn depth(h: &Hull, [x, y, z]: Point) -> f32 {
    h.planes
        .iter()
        .map(|&[a, b, c, d]| d - (a * x + b * y + c * z))
        .fold(f32::INFINITY, f32::min)
}

pub fn bounds(h: &Hull) -> [Point; 2] {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in points(h) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    [lo, hi]
}

/// An instance that rests on or inside others by design.
pub fn overlay(place: &Place, id: &str) -> bool {
    place.webs.iter().any(|w| w == id)
        || place.gate.iter().any(|g| g == id)
        || place.side_room.as_ref().is_some_and(|r| r.shutter == id)
        || overlay_word(id)
}

/// Ids that name an overlay wherever it stands.
pub fn overlay_word(id: &str) -> bool {
    ["glass", "light", "web", "lamp", "signal", "decal", "beam", "shutter"].iter().any(|word| id.contains(word))
}

/// Natural stone: every face uses a terrain rock shader. Architecture
/// is joined, spanned and hung by its own kit and checked there.
pub fn rock(h: &Hull) -> bool {
    !h.faces.is_empty() && h.faces.iter().all(|f| f.material.contains("coagulation\\"))
}

// Rock built to hang or to hold a mechanism: overhangs, caves and natural
// arches span by design, and the buried arc sits in its cliff.
pub fn span(id: &str) -> bool {
    ["overhang", "undercroft", ".arch", "buried_arc"].iter().any(|word| id.contains(word))
}

// Beach slabs are ground, not solids standing on it.
pub fn ground(id: &str) -> bool {
    ["shoal", "strand"].iter().any(|word| id.contains(word))
}

/// Most kits split one structure into batches of `MAX_HULLS`: `name:0`,
/// `name:1`, whose hulls are built to overlap. The landscape's cliff ribs
/// (`wall:7`) overlap along each bank to form one continuous cliff, so
/// they too are one structure. Its outcrops (`stone:3`) stand alone.
pub fn structure(id: &str) -> &str {
    match id.rsplit_once(':') {
        Some((name, _)) if !name.ends_with(".stone") => name,
        _ => id,
    }
}

pub(super) fn findings(place: &Place, world: &World) -> Vec<Finding> {
    let hulls: Vec<(&str, usize, &Hull, [Point; 2])> = place
        .instances
        .iter()
        .flat_map(|i| i.hulls.iter().enumerate().map(move |(n, h)| (i.id.as_str(), n, h, bounds(h))))
        .collect();
    let mut out = Vec::new();
    for &(id, n, h, [lo, hi]) in &hulls {
        if !rock(h) || span(id) {
            continue;
        }
        // The base band: the lowest tenth of the hull, at least a quarter unit.
        let band = lo[2] + (0.1 * (hi[2] - lo[2])).max(0.25);
        let mut worst: Option<(f32, Point)> = None;
        for p in points(h).filter(|p| p[2] <= band) {
            let Ok(ground) = world.z(p[0], p[1]) else {
                continue;
            };
            let gap = p[2] - ground;
            if gap <= SEAT {
                continue;
            }
            // Carried by another hull: the vertex lies in or on it.
            let carried = hulls.iter().any(|&(_, _, other, [olo, ohi])| {
                !std::ptr::eq(other, h)
                    && (0..3).all(|k| p[k] >= olo[k] - SEAT && p[k] <= ohi[k] + SEAT)
                    && depth(other, p) >= -SEAT
            });
            if !carried && worst.is_none_or(|(g, _)| gap > g) {
                worst = Some((gap, p));
            }
        }
        if let Some((gap, at)) = worst {
            out.push(Finding { instance: id.into(), hull: n, kind: "floating", at, by: gap, other: None });
        }
    }
    let solid = |id: &str| !overlay(place, id) && !span(id) && !ground(id);
    for (i, &(a, an, ah, [alo, ahi])) in hulls.iter().enumerate() {
        if !solid(a) {
            continue;
        }
        for &(b, bn, bh, [blo, bhi]) in &hulls[i + 1..] {
            if structure(a) == structure(b) || !solid(b) || !(rock(ah) || rock(bh)) {
                continue;
            }
            if (0..3).any(|k| alo[k] > bhi[k] - CUT || blo[k] > ahi[k] - CUT) {
                continue;
            }
            let by = overlap(ah, bh);
            if by > CUT {
                // Report at the vertex deepest inside the other hull.
                let at = points(ah)
                    .map(|p| (depth(bh, p), p))
                    .chain(points(bh).map(|p| (depth(ah, p), p)))
                    .fold((f32::NEG_INFINITY, [0.; 3]), |m, d| if d.0 > m.0 { d } else { m })
                    .1;
                out.push(Finding {
                    instance: a.into(),
                    hull: an,
                    kind: "cut",
                    at,
                    by,
                    other: Some(format!("{b}#{bn}")),
                });
            }
        }
    }
    out
}

/// How far two convex hulls interpenetrate: the least overlap of their
/// projections over every face normal of either. Edge-edge axes are
/// left out, so a near miss across two edges can read as a shallow cut.
pub fn overlap(a: &Hull, b: &Hull) -> f32 {
    let span = |h: &Hull, n: [f32; 3]| {
        points(h).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            let s = n[0] * p[0] + n[1] * p[1] + n[2] * p[2];
            (lo.min(s), hi.max(s))
        })
    };
    a.planes
        .iter()
        .chain(&b.planes)
        .map(|&[x, y, z, _]| {
            let (alo, ahi) = span(a, [x, y, z]);
            let (blo, bhi) = span(b, [x, y, z]);
            ahi.min(bhi) - alo.max(blo)
        })
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::creative;
    use crate::director::site::{Face, Instance};

    const ROCK: &str = r"shad:scenarios\shaders\multi\halo\coagulation\coag_rocks";

    // An axis-aligned box, its faces wound outwards.
    fn block([x0, y0, z0]: Point, [x1, y1, z1]: Point, material: &str) -> Hull {
        let face = |ring: [Point; 4]| Face { ring: ring.into(), material: material.into() };
        Hull {
            faces: vec![
                face([[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]]),
                face([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]),
                face([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]),
                face([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]),
                face([[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]]),
                face([[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]]),
            ],
            planes: vec![
                [0., 0., -1., -z0],
                [0., 0., 1., z1],
                [0., -1., 0., -y0],
                [1., 0., 0., x1],
                [0., 1., 0., y1],
                [-1., 0., 0., -x0],
            ],
        }
    }

    #[test]
    fn a_rock_in_the_air_or_through_a_neighbour_is_found_and_batches_are_not() {
        let mut place = crate::director::live::place::canyon().unwrap();
        assert_eq!(super::super::footing_findings(&place), [], "the canyon stands as built");
        let world = World { cells: place.patches.iter().map(|p| (p.at, p)).collect(), solids: Vec::new(), gate: Vec::new() };
        let ground = world.z(40., 0.).unwrap();
        // A boulder two units off the ground, and one seated through a
        // metal hull of another structure.
        place.instances.push(Instance {
            id: "live.0.stone:90".into(),
            hulls: vec![block([39., -1., ground + 2.], [41., 1., ground + 4.], ROCK)],
        });
        // The middle of a convex hull's corners lies inside it.
        let (metal, mid) = place
            .instances
            .iter()
            .flat_map(|i| i.hulls.iter().map(move |h| (i.id.clone(), h)))
            .find(|(id, h)| {
                let [lo, hi] = bounds(h);
                !rock(h) && !overlay(&place, id) && (0..3).all(|k| hi[k] - lo[k] > 1.5)
            })
            .map(|(id, h)| {
                let n = points(h).count() as f32;
                (id, points(h).fold([0.; 3], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]))
            })
            .unwrap();
        place.instances.push(Instance {
            id: "live.0.stone:91".into(),
            hulls: vec![block([mid[0] - 1., mid[1] - 1., mid[2] - 1.], [mid[0] + 1., mid[1] + 1., mid[2] + 1.], ROCK)],
        });
        // A second batch of one structure overlaps the first by design.
        place.instances.push(Instance {
            id: format!("{}", metal.replace(":0", ":7")),
            hulls: vec![block([mid[0] - 1., mid[1] - 1., mid[2] - 0.5], [mid[0] + 1., mid[1] + 1., mid[2] + 0.5], "starter/forerunner_metal")],
        });
        let found = super::super::footing_findings(&place);
        let kinds: Vec<_> = found.iter().map(|f| (f.kind, f.instance.as_str())).collect();
        assert!(kinds.contains(&("floating", "live.0.stone:90")), "{found:?}");
        assert!(found.iter().any(|f| f.kind == "cut" && (f.instance == "live.0.stone:91" || f.other.as_deref().is_some_and(|o| o.starts_with("live.0.stone:91")))), "{found:?}");
        assert!(!found.iter().any(|f| f.instance.contains(":7") || f.other.as_deref().is_some_and(|o| o.contains(":7#"))), "{found:?}");
    }

    #[test]
    fn crossing_slabs_read_as_a_cut_with_no_vertex_inside_the_other() {
        let a = block([0., -5., 0.], [1., 5., 1.], ROCK);
        let b = block([-5., 0., 0.], [5., 1., 1.], ROCK);
        assert!(overlap(&a, &b) > CUT);
        assert!(overlap(&a, &block([2., -5., 0.], [3., 5., 1.], ROCK)) <= 0.);
    }

    // Every composed route builds with no rock in the air and none cut
    // into another structure, and no proposal is lost to the footing
    // check. Five hundred seeds take about forty minutes across ten cores
    // in a debug build, in shards of five that stay inside the five-minute
    // test limit, so the sweep runs on request:
    // `cargo xtask test -p studio-director -E 'test(/footing::tests::seeds_/)' --run-ignored only`.
    fn sweep(seeds: std::ops::Range<u32>) {
        let mut failures = Vec::new();
        for seed in seeds {
            let request = serde_json::json!({"seed":seed,"signals":[
                [0.5,0.6,0.4,0.5,0.7,0.3],[0.6,0.5,0.5,0.4,0.6,0.5],
                [0.3,0.7,0.6,0.5,0.4,0.6],[0.7,0.4,0.5,0.6,0.5,0.4]]});
            match creative::compose(&request) {
                Ok(route) => {
                    let text = route.to_string();
                    for word in ["floating rock", "cut rock"] {
                        if let Some(at) = text.find(word) {
                            failures.push(format!("seed {seed}: {}", &text[at..(at + 160).min(text.len())]));
                        }
                    }
                }
                Err(e) => failures.push(format!("seed {seed}: {}", &e[..e.len().min(300)])),
            }
        }
        assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    }

    macro_rules! shard {
        ($($name:ident $from:literal),*) => {$(
            #[test]
            #[ignore = "500-seed sweep: about forty minutes on ten cores"]
            fn $name() { sweep($from..$from + 5) }
        )*};
    }
    shard!(seeds_000 0, seeds_001 5, seeds_002 10, seeds_003 15, seeds_004 20, seeds_005 25, seeds_006 30, seeds_007 35, seeds_008 40, seeds_009 45, seeds_010 50, seeds_011 55, seeds_012 60, seeds_013 65, seeds_014 70, seeds_015 75, seeds_016 80, seeds_017 85, seeds_018 90, seeds_019 95, seeds_020 100, seeds_021 105, seeds_022 110, seeds_023 115, seeds_024 120, seeds_025 125, seeds_026 130, seeds_027 135, seeds_028 140, seeds_029 145, seeds_030 150, seeds_031 155, seeds_032 160, seeds_033 165, seeds_034 170, seeds_035 175, seeds_036 180, seeds_037 185, seeds_038 190, seeds_039 195, seeds_040 200, seeds_041 205, seeds_042 210, seeds_043 215, seeds_044 220, seeds_045 225, seeds_046 230, seeds_047 235, seeds_048 240, seeds_049 245, seeds_050 250, seeds_051 255, seeds_052 260, seeds_053 265, seeds_054 270, seeds_055 275, seeds_056 280, seeds_057 285, seeds_058 290, seeds_059 295, seeds_060 300, seeds_061 305, seeds_062 310, seeds_063 315, seeds_064 320, seeds_065 325, seeds_066 330, seeds_067 335, seeds_068 340, seeds_069 345, seeds_070 350, seeds_071 355, seeds_072 360, seeds_073 365, seeds_074 370, seeds_075 375, seeds_076 380, seeds_077 385, seeds_078 390, seeds_079 395, seeds_080 400, seeds_081 405, seeds_082 410, seeds_083 415, seeds_084 420, seeds_085 425, seeds_086 430, seeds_087 435, seeds_088 440, seeds_089 445, seeds_090 450, seeds_091 455, seeds_092 460, seeds_093 465, seeds_094 470, seeds_095 475, seeds_096 480, seeds_097 485, seeds_098 490, seeds_099 495);
}
