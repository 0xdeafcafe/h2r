//! The fixed front flights in the Incursion starter. Each strip has its
//! own physical surface rows. No static leaf or MOPP points at these rows.
use crate::{corridor, generate};
use tags::{collision::Bsp, pathfinding::PathfindingData};

pub type Quad = [[f32; 3]; 4];
pub const OFFSETS: [i32; 4] = [23, -23, 34, -34];
const COUNT: usize = 4 * OFFSETS.len();

/// Keep the seam and control as navigation witnesses. Their connecting
/// eye line hits the ramp crest. The upper witness checks the landing
/// independently of the Marine's staging position at the seam.
pub fn posts(q: &[Quad; 5]) -> [[f32; 3]; 2] {
    let [x, _, z] = q[2][0];
    let [end, _, top] = q[2][1];
    let y = (q[2][0][1] + q[2][3][1]) * 0.5;
    [
        [x + 0.875 * (end - x), y, z + 0.875 * (top - z)],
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
pub const KIT_SLOTS: usize = 2 * (MAX_DEFENDERS + 1);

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
    Some(std::array::from_fn(|i| {
        let i = physical_post(i);
        if i < LANDING_GUARDS {
            [x - 3. * i as f32, y, z]
        } else if i < RAMP_START {
            // Move the stores leader between the doorways and the middle.
            let slot = (i - LANDING_GUARDS + usize::from(layout)) % STORES_OFFSETS.len();
            [x + 2. + STORES_OFFSETS[slot], y, 4.03]
        } else {
            let down = depths[i - RAMP_START];
            [x - 10. - down, y, z - down * (3.5 / 36.)]
        }
    }))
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

fn intersects(
    planes: &[[f32; 4]],
    from: [f32; 3],
    to: [f32; 3],
    lift: f32,
    height: f32,
    radius: f32,
) -> bool {
    let (mut enter, mut exit) = (0f32, 1f32);
    for &[a, b, c, d] in planes {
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
        if enter > exit {
            return false;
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
    if !(1..=4).contains(&index) || !OFFSETS.contains(&y) {
        return Err("expected Incursion destination 1..4 and y ±23 or ±34".into());
    }
    let x = 224. + 256. * f32::from(index - 1);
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
        strip(x + 62., x + 64., 4., 4.),
        strip(x + 64., x + 68., 4., 4.),
        strip(x + 68., x + 104., 4., 7.5),
        strip(x + 104., x + 117., 7.5, 7.5),
        strip(x + 110.5, x + 122., 4.03, 4.03),
    ])
}

/// Run only after compiling the pad's physical collision.
pub fn append(bsp: &mut Bsp) -> Result<(), String> {
    let mut rows = Vec::with_capacity(COUNT * 5);
    for index in 1..=4 {
        for y in OFFSETS {
            rows.extend(quads(index, y)?);
        }
    }
    corridor::append_quads(bsp, &rows, 0)?;
    Ok(())
}

/// Verify the pad alone is still a valid spatial tree, and the complete
/// suffix (including winding, planes and offsets) matches this layout.
pub fn tables(bsp: &Bsp, checksum: u32) -> Result<PathfindingData, String> {
    let mut pad = bsp.clone();
    let prefix = |n: usize, per: usize| {
        n.checked_sub(COUNT * per)
            .ok_or("missing Incursion surface records")
    };
    pad.planes.truncate(prefix(bsp.planes.len(), 5)?);
    pad.surfaces.truncate(prefix(bsp.surfaces.len(), 5)?);
    pad.edges.truncate(prefix(bsp.edges.len(), 17)?);
    pad.vertices.truncate(prefix(bsp.vertices.len(), 14)?);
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
        .checked_sub(COUNT * 5)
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
    fn every_formation_uses_separated_bound_posts_on_its_assigned_floor() {
        assert_eq!(MAX_DEFENDERS, 13);
        assert_eq!(KIT_SLOTS, 28);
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
                assert_eq!(crew, [crest - 4.5, y as f32, 7.0625]);
                assert_eq!(defender, [crest + 10., y as f32, 7.5]);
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
                    [0., 0., -1., -7.5],
                    [0., 0., 1., 8.],
                ];
                for pair in [[crew, defender], [defender, crew]] {
                    assert!(obscures_posts(&rib, pair));
                    let mut low = rib;
                    low[3][3] = 7.6;
                    assert!(!obscures_posts(&low, pair));
                }
            }
        }
    }
}
