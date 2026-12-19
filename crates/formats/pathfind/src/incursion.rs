//! The fixed flights, road joins, beach patrols and island camps in the
//! Incursion starter.
//! Each strip has its own physical surface rows. No static leaf or MOPP
//! points at these rows.
use crate::{corridor, generate};
use tags::{collision::Bsp, pathfinding::PathfindingData};

mod beach;
mod camp;
pub mod environment;
pub use beach::{
    BEACHES, BEACH_OFFSETS, Beach, CROSSING_POST, beach, beach_index, beach_posts, beach_quads,
};
pub use camp::{CAMP_HALF, CAMP_OFFSET, CAMP_Z, CAMPS, camp, camp_index, camp_posts, camp_quads};

pub type Quad = [[f32; 3]; 4];

/// Packed in this order within each destination, both in the BSP and in
/// the campaign kit's zones and orders.
pub const OFFSETS: [i32; 10] = [23, -23, 34, -34, 48, -48, 56, -56, 62, -62];
pub const FLIGHTS: usize = 4 * OFFSETS.len();
pub const JOINS: u8 = 4;
/// Island zones after the mainland flights: every beach, then every camp.
pub const PATROLS: usize = BEACHES + CAMPS;
const PAIRS: usize = JOINS as usize + PATROLS;
pub const LIVE_SURFACES: usize = FLIGHTS * 5 + PAIRS * 2;

/// Local x of the approach turn, foundation elevation and ramp rise.
/// The first patch seam is always two units beyond the turn.
pub fn profile(y: i32) -> Option<(f32, f32, f32)> {
    match y.unsigned_abs() {
        23 | 34 => Some((62., 4., 3.5)),
        48 => Some((94., -4., 3.5)),
        56 => Some((126., 4., 7.)),
        62 => Some((94., 6., 5.)),
        _ => None,
    }
}

/// Keep the seam and control as navigation witnesses. Their connecting
/// eye line hits the ramp crest. The upper witness checks the landing
/// independently of the Marine's staging position at the seam.
pub fn posts(q: &[Quad; 5]) -> [[f32; 3]; 2] {
    let [x, _, z] = q[2][0];
    let [end, _, top] = q[2][1];
    let y = (q[2][0][1] + q[2][3][1]) * 0.5;
    // Keep the eye above the crest even on the steep island flight.
    // This is 4.5 units back on the original 3.5-unit rise.
    let setback = 0.4375 * (end - x) / (top - z);
    [
        [end - setback, y, top - 0.4375],
        [q[3][1][0] - 3., y, top],
    ]
}

pub const LANDING_GUARDS: usize = 4;
pub const STORES_OFFSETS: [f32; 3] = [-4.5, 5., 0.];
pub const RAMP_START: usize = LANDING_GUARDS + STORES_OFFSETS.len();
// Depth below the crest. Each row orders the first three sentries and
// the additional posts for larger garrisons. Keep the same physical
// squad bank and surface for each ordinal, including after a retry.
const RAMP_DEPTHS: [[f32; 6]; 4] = [
    [12., 21., 30., 15., 24., 33.],
    [27., 33., 21., 30., 18., 24.],
    [9., 15., 21., 12., 18., 27.],
    [18., 30., 9., 27., 12., 21.],
];
pub const FORMATIONS: u8 = RAMP_DEPTHS.len() as u8;
pub const MAX_DEFENDERS: usize = RAMP_START + RAMP_DEPTHS[0].len();
/// Reserve the opening Marine after both rotating encounter banks. The
/// opening vehicle can outlive a site even when both banks run at capacity.
pub const OPENING_SLOT: usize = 2 * (MAX_DEFENDERS + 1);
pub const KIT_SLOTS: usize = OPENING_SLOT + 1;

// Trade two Grunt posts in the same hunt order. The first six defenders
// then cover all three floors, even when the Director grants relief.
fn physical_post(i: usize) -> usize {
    const LAST_GUARD: usize = LANDING_GUARDS - 1;
    const THIRD_SENTRY: usize = RAMP_START + 2;
    match i {
        LAST_GUARD => THIRD_SENTRY,
        THIRD_SENTRY => LAST_GUARD,
        _ => i,
    }
}

pub fn defenders([x, y, z]: [f32; 3]) -> [[f32; 3]; MAX_DEFENDERS] {
    formation([x, y, z], 0).unwrap()
}

pub fn formation([x, y, z]: [f32; 3], layout: u8) -> Option<[[f32; 3]; MAX_DEFENDERS]> {
    let depths = RAMP_DEPTHS.get(usize::from(layout))?;
    let (_, floor, rise) = profile(y as i32).filter(|_| y == y as i32 as f32)?;
    Some(std::array::from_fn(|i| {
        let i = physical_post(i);
        if i < LANDING_GUARDS {
            [x - 3. * i as f32, y, z]
        } else if i < RAMP_START {
            // Move the stores leader between the doorways and the middle.
            let slot = (i - LANDING_GUARDS + usize::from(layout)) % STORES_OFFSETS.len();
            [x + 2. + STORES_OFFSETS[slot], y, floor + 0.03]
        } else {
            let down = depths[i - RAMP_START];
            [x - 10. - down, y, z - down * (rise / 36.)]
        }
    }))
}

/// A point on the ramp's centre line `down` units below the crest, the
/// line every ramp post stands on ([`formation`]); `None` off the bound
/// profile or outside the posts' depths, where no floor was checked.
pub fn ramp_point([x, y, z]: [f32; 3], down: f32) -> Option<[f32; 3]> {
    let (_, _, rise) = profile(y as i32).filter(|_| y == y as i32 as f32)?;
    let (lo, hi) = RAMP_DEPTHS.iter().flatten().fold((f32::MAX, f32::MIN), |(a, b), &d| (a.min(d), b.max(d)));
    (lo..=hi).contains(&down).then(|| [x - 10. - down, y, z - down * (rise / 36.)])
}

/// Check every selectable post when binding the walk, before the Director
/// activates a crew. Repeated sites only need one live floor cast.
pub fn checked_posts(landing: [f32; 3]) -> impl Iterator<Item = (usize, [f32; 3])> {
    let mut sites = Vec::new();
    for layout in 0..FORMATIONS {
        for (i, p) in formation(landing, layout).unwrap().into_iter().enumerate() {
            if !sites.iter().any(|&(_, site)| site == p) {
                sites.push((i, p));
            }
        }
    }
    sites.into_iter()
}

pub fn defender_surface(i: usize) -> usize {
    let i = physical_post(i);
    if i < LANDING_GUARDS { 3 } else if i < RAMP_START { 4 } else { 2 }
}

pub const EYE_HEIGHT: f32 = 0.6;

/// Clip the sightline between standing eye proxies against a convex solid.
/// The flight foundation is separately verified flat below both posts.
pub fn obscures_posts(planes: &[[f32; 4]], [from, to]: [[f32; 3]; 2]) -> bool {
    intersects(planes, from, to, EYE_HEIGHT, 0., 0.)
}

/// Both proposal and live binding sweep the same upright body. The toe
/// clearance allows the shallow plates laid over the supporting surfaces.
pub fn blocks_walk(planes: &[[f32; 4]], from: [f32; 3], to: [f32; 3]) -> bool {
    intersects(planes, from, to, 0.12, 1.6, 0.55)
}

/// Clip an upright cylinder moving along a segment. A stationary cylinder
/// uses the same point twice so Studio and live placement agree at joins.
pub fn intersects(
    planes: &[[f32; 4]],
    from: [f32; 3],
    to: [f32; 3],
    lift: f32,
    height: f32,
    radius: f32,
) -> bool {
    let (mut enter, mut exit) = (0f32, 1f32);
    let mut clip = |[a, b, c, d]: [f32; 4]| {
        let distance = |[x, y, z]: [f32; 3]| {
            a * x + b * y + c * (z + lift) + c.min(0.) * height - d - radius * a.hypot(b)
        };
        let (u, v) = (distance(from), distance(to));
        if u > 0. && v > 0. {
            return false;
        }
        if u > 0. {
            enter = enter.max(u / (u - v));
        } else if v > 0. {
            exit = exit.min(u / (u - v));
        }
        enter <= exit
    };
    if !planes.iter().copied().all(&mut clip) {
        return false;
    }
    // At a crest, offsetting the end and slope independently extends the
    // slope past its end by a radius, then raises it by another radius
    // times the grade. Clip against the crest too. A positive combination
    // of the two planes still contains the entire solid, and cancelling
    // the uphill component gives the actual height limit at the edge.
    if radius > 0. {
        for &[a, b, c, d] in planes {
            if c <= 0. || (a == 0. && b == 0.) {
                continue;
            }
            for &[x, y, z, w] in planes {
                let dot = a * x + b * y;
                if z == 0. && dot < 0. {
                    let t = -dot / (x * x + y * y);
                    if !clip([a + t * x, b + t * y, c, d + t * w]) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub quads: [Quad; 5],
    pub surfaces: [u16; 5],
    pub sectors: [u16; 5],
}

/// The last quad is the disconnected stores aisle below dispatch.
pub fn quads(index: u8, y: i32) -> Result<[Quad; 5], String> {
    if !(1..=4).contains(&index) {
        return Err("expected Incursion destination 1..4".into());
    }
    let (turn, floor, rise) = profile(y).ok_or("unknown Incursion flight offset")?;
    let x = 224. + 256. * f32::from(index - 1) + turn;
    let deck = floor + rise;
    let y = y as f32;
    let strip = |a, b, low, high| {
        [
            [a, y - 0.6, low],
            [b, y - 0.6, high],
            [b, y + 0.6, high],
            [a, y + 0.6, low],
        ]
    };
    Ok([
        strip(x, x + 2., floor, floor),
        strip(x + 2., x + 6., floor, floor),
        strip(x + 6., x + 42., floor, deck),
        strip(x + 42., x + 55., deck, deck),
        strip(x + 48.5, x + 60., floor + 0.03, floor + 0.03),
    ])
}

/// A pair of adjacent road sectors at the common entrance to a section.
/// The west sector spans the last bridge deck or the flat pass. Both
/// road forks leave the east sector at the same elevation.
#[derive(Clone, Copy, Debug)]
pub struct Join {
    pub quads: [Quad; 2],
    pub surfaces: [u16; 2],
    pub sectors: [u16; 2],
}

pub fn join_quads(index: u8) -> Result<[Quad; 2], String> {
    if !(1..=JOINS).contains(&index) {
        return Err("unknown Incursion road join".into());
    }
    let x = 224. + 256. * f32::from(index - 1);
    Ok([x - 8., x].map(|a| {
        [[a, -1., 4.], [a + 8., -1., 4.], [a + 8., 1., 4.], [a, 1., 4.]]
    }))
}

/// Resolve the two real surface refs. Neither a shared position nor two
/// separately valid sector rings establish a usable portal.
pub fn join(pf: &PathfindingData, index: u8) -> Result<Join, String> {
    pair(pf, join_quads(index)?, usize::from(index - 1))
}

// Each road join and beach strip has a single portal.
// Check the actual corners too, so another valid pair cannot stand in for
// the requested one (e.g. on a starter missing the beach suffix).
fn pair(pf: &PathfindingData, quads: [Quad; 2], ordinal: usize) -> Result<Join, String> {
    let west = pf
        .refs
        .len()
        .checked_sub(PAIRS * 2)
        .ok_or("missing portal refs")?
        + 2 * ordinal;
    let east = west + 1;
    if east >= 0x7fff {
        return Err("portal surface overflow".into());
    }
    let sectors = corridor::walk(pf, &[west, east], 1.1)?;
    corridor::walk(pf, &[east, west], 1.1)?;
    if sectors[0] == sectors[1]
        || sectors
            .iter()
            .any(|&s| s >= 0xffff || pf.sectors[s].flags & 1 == 0)
    {
        return Err("invalid Incursion portal sectors".into());
    }
    for (i, &sector) in sectors.iter().enumerate() {
        let ring = pf.sector_ring(sector).ok_or("broken portal ring")?;
        if ring.len() != 4
            || ring.iter().enumerate().any(|(j, &link)| {
                let l = pf.links[link];
                let (vertex, other) = if usize::from(l.left_sector) == sector {
                    (l.vertex1, l.right_sector)
                } else {
                    (l.vertex2, l.left_sector)
                };
                pf.vertices.get(usize::from(vertex)) != Some(&quads[i][j])
                    || (other != u16::MAX && usize::from(other) != sectors[1 - i])
            })
        {
            return Err("unexpected Incursion portal footprint".into());
        }
    }
    Ok(Join {
        quads,
        surfaces: [west as u16, east as u16],
        sectors: [sectors[0] as u16, sectors[1] as u16],
    })
}

/// Run only after compiling the pad's physical collision.
pub fn append(bsp: &mut Bsp) -> Result<(), String> {
    let mut rows = Vec::with_capacity(LIVE_SURFACES);
    for index in 1..=4 {
        for y in OFFSETS {
            rows.extend(quads(index, y)?);
        }
    }
    // Appending after the flights preserves the existing squad sector IDs.
    for index in 1..=JOINS {
        rows.extend(join_quads(index)?);
    }
    // The mainland rows are already referenced by the live navigation
    // owner. Keep the optional detour entirely after those rows.
    for index in 1..=4 {
        for y in BEACH_OFFSETS {
            rows.extend(beach_quads(index, y)?);
        }
    }
    // The camps follow every beach, so the beach rows keep their places.
    for index in 1..=4 {
        for y in BEACH_OFFSETS {
            rows.extend(camp_quads(index, y)?);
        }
    }
    corridor::append_quads(bsp, &rows, 0)?;
    Ok(())
}

/// Verify the pad alone is still a valid spatial tree, and the complete
/// suffix (including winding, planes and offsets) matches this layout.
pub fn tables(bsp: &Bsp, checksum: u32) -> Result<PathfindingData, String> {
    let mut pad = bsp.clone();
    let prefix = |n: usize, flight: usize, pair: usize| {
        n.checked_sub(FLIGHTS * flight + PAIRS * pair)
            .ok_or("missing Incursion surface records")
    };
    pad.planes.truncate(prefix(bsp.planes.len(), 5, 2)?);
    pad.surfaces.truncate(prefix(bsp.surfaces.len(), 5, 2)?);
    pad.edges.truncate(prefix(bsp.edges.len(), 17, 7)?);
    pad.vertices.truncate(prefix(bsp.vertices.len(), 14, 6)?);
    let errors = pad.validate(1);
    if pad.surfaces.is_empty() || !errors.is_empty() {
        return Err(format!("invalid Incursion pad: {}", errors.join(", ")));
    }
    append(&mut pad)?;
    if &pad != bsp {
        return Err("Incursion surface rows differ from the checked layout".into());
    }
    let pf = generate::generate(bsp, 0, checksum, &generate::Options::default())
        .map_err(|e| e.to_string())?;
    let errors = pf.validate(Some(bsp.surfaces.len()));
    if !errors.is_empty() {
        return Err(errors.join(", "));
    }
    for index in 1..=4 {
        join(&pf, index)?;
        for y in BEACH_OFFSETS {
            beach(&pf, index, y)?;
            camp(&pf, index, y)?;
        }
        for y in OFFSETS {
            flight(&pf, index, y)?;
        }
    }
    Ok(pf)
}

/// Resolve actual global refs from a verified table and follow both rings.
pub fn flight(pf: &PathfindingData, index: u8, y: i32) -> Result<Flight, String> {
    let quads = quads(index, y)?;
    let offset = OFFSETS.iter().position(|&v| v == y).ok_or("bad flight")?;
    let first = pf
        .refs
        .len()
        .checked_sub(LIVE_SURFACES)
        .ok_or("missing flight refs")?
        + 5 * (usize::from(index - 1) * OFFSETS.len() + offset);
    if first + 5 > 0x7fff {
        return Err("flight surface overflow".into());
    }
    let surfaces = std::array::from_fn(|i| (first + i) as u16);
    let [a, b, c, d, e] = surfaces.map(usize::from);
    let mut route = corridor::walk(pf, &[a, b, c, d], 1.1)?;
    corridor::walk(pf, &[d, c, b, a], 1.1)?;
    route.extend(corridor::walk(pf, &[e], 1.1)?);
    for (i, &k) in route.iter().enumerate() {
        if k >= 0xffff || pf.sectors[k].flags & 1 == 0 || route[..i].contains(&k) {
            return Err("invalid Incursion floor sector".into());
        }
        let ring = pf.sector_ring(k).ok_or("broken flight ring")?;
        if ring.len() != 4
            || ring.iter().any(|&link| {
                let l = pf.links[link];
                let other = if l.left_sector as usize == k {
                    l.right_sector
                } else {
                    l.left_sector
                };
                other != u16::MAX && (i == 4 || !route[..4].contains(&usize::from(other)))
            })
        {
            return Err("unexpected flight neighbour".into());
        }
    }
    Ok(Flight {
        quads,
        surfaces,
        sectors: std::array::from_fn(|i| route[i] as u16),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_clears_the_steep_crest_but_hits_a_raised_edge() {
        // The island ramp ends at x=36, with the landing at z=7.
        let ramp = [
            [-1., 0., 0., 0.],
            [1., 0., 0., 36.],
            [0., -1., 0., 2.],
            [0., 1., 0., 2.],
            [0., 0., -1., 1.],
            [-7. / 36., 0., 1., 0.],
        ];
        let edge = [36., 0., 7.];
        let step = [36.5, 0., 7.];
        let landing = [40., 0., 7.];
        let mut raised = ramp;
        raised[5][3] = 0.2;
        for (from, to) in [(edge, landing), (landing, edge), (step, step)] {
            assert!(!blocks_walk(&ramp, from, to));
            assert!(blocks_walk(&raised, from, to));
        }
    }

    #[test]
    fn profile_chooses_a_packed_strip_and_crosses_exactly_one_approach_seam() {
        for (offset, x, bed, rise) in [
            (23, 62., 4., 3.5),
            (34, 62., 4., 3.5),
            (48, 94., -4., 3.5),
            (56, 126., 4., 7.),
            (62, 94., 6., 5.),
        ] {
            for y in [offset, -offset] {
                assert!(OFFSETS.contains(&y));
                assert_eq!(profile(y), Some((x, bed, rise)));
                let q = quads(1, y).unwrap();
                assert_eq!(q[0][0][0], 224. + x);
                assert_eq!(q[0][1][0] % 32., 0.);
                assert_eq!(q[2][0][2], bed);
                assert_eq!(q[3][0][2], bed + rise);
                assert_eq!(q[4][0][2], bed + 0.03);
            }
        }
        for y in [0, 64, -64, i32::MIN] {
            assert!(profile(y).is_none());
            assert!(quads(1, y).is_err());
        }
    }

    #[test]
    fn the_ramp_line_runs_through_every_ramp_post() {
        let landing = [400., 34., 7.];
        for layout in 0..FORMATIONS {
            let posts = formation(landing, layout).unwrap();
            for (i, depth) in RAMP_DEPTHS[usize::from(layout)].iter().enumerate() {
                let post = posts.iter().find(|p| p[0] == landing[0] - 10. - depth).unwrap();
                assert_eq!(ramp_point(landing, *depth), Some(*post), "layout {layout} post {i}");
            }
        }
        assert_eq!(ramp_point(landing, 8.), None, "above the checked depths");
        assert_eq!(ramp_point(landing, 34.), None, "below them");
        assert_eq!(ramp_point([400., 35., 7.], 12.), None, "off the bound profiles");
    }

    #[test]
    fn every_formation_uses_separated_bound_posts_on_its_assigned_floor() {
        assert_eq!(MAX_DEFENDERS, 13);
        assert_eq!(OPENING_SLOT, 28);
        assert_eq!(KIT_SLOTS, 29);
        for index in 1..=4 {
            for y in OFFSETS {
                let q = quads(index, y).unwrap();
                let [_, anchor] = posts(&q);
                let verified: Vec<_> = checked_posts(anchor).collect();
                assert!(formation(anchor, FORMATIONS).is_none());
                for layout in 0..FORMATIONS {
                    let row = formation(anchor, layout).unwrap();
                    assert_eq!((0..6).map(defender_surface).collect::<Vec<_>>(), [3, 3, 3, 2, 4, 4]);
                    assert_eq!(row[0], anchor);
                    for other in 0..layout {
                        let previous = formation(anchor, other).unwrap();
                        assert_ne!(row[RAMP_START], previous[RAMP_START]);
                    }
                    for (i, p) in row.iter().enumerate() {
                        let face = defender_surface(i);
                        assert!(verified.iter().any(|(j, site)| {
                            defender_surface(*j) == face && site == p
                        }));
                        let [[a, _, lo], [b, _, hi], ..] = q[face];
                        assert!(a < p[0] && p[0] < b && p[1] == y as f32);
                        assert!((p[2] - lo - (p[0] - a) * (hi - lo) / (b - a)).abs() < 0.001);
                        for prior in &row[..i] {
                            assert!((p[0] - prior[0]).hypot(p[2] - prior[2]) >= 3.);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn posts_straddle_the_crest_and_detect_a_thin_obstruction_in_both_directions() {
        for index in 1..=4 {
            for y in OFFSETS {
                let q = quads(index, y).unwrap();
                let [crew, defender] = posts(&q);
                let crest = q[3][0][0];
                let top = q[3][0][2];
                assert!(crew[0] < crest && crew[2] + EYE_HEIGHT > top);
                assert_eq!(defender, [crest + 10., y as f32, top]);
                let control = q[3][1][0] - 1.;
                let posts = defenders(defender);
                assert_eq!(posts.map(|p| control - p[0]), [2., 5., 8., 42., 4.5, -5., 0., 24., 33., 11., 27., 36., 45.]);
                for (i, [x, py, z]) in posts.into_iter().enumerate() {
                    let face = q[defender_surface(i)];
                    let [[a, _, lo], [b, _, hi], ..] = face;
                    assert!(x > a && x < b && py == crew[1]);
                    assert!((z - (lo + (hi - lo) * (x - a) / (b - a))).abs() < 0.001);
                    assert!((x - crew[0]).abs() > 3.);
                    for &[px, _, pz] in &posts[..i] {
                        assert!((x - px).hypot(z - pz) >= 3.);
                    }
                }
                let rib = [
                    [-1., 0., 0., -crest - 0.1],
                    [1., 0., 0., crest + 0.11],
                    [0., 0., -1., -top],
                    [0., 0., 1., top + 0.6],
                ];
                for pair in [[crew, defender], [defender, crew]] {
                    assert!(obscures_posts(&rib, pair));
                    let mut low = rib;
                    low[3][3] = top + 0.1;
                    assert!(!obscures_posts(&low, pair));
                }
            }
        }
    }
}
