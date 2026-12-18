//! Studio plan brief bfe84520e83a, valley-landmarks, forerunner-architecture
//! and forerunner-terrain (articles only). Positive v points out to sea.
//! Both temple sites have the same continuous mainland. The distant
//! island occupies a separate four-patch square on the same height datum.
use super::{BED, ease, mix, window};
use crate::director::live::place::{BEACH_PATHS, COAST_LAUNCH, Environment};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL, SHOAL_Z};
use pathfind::incursion::{CAMP_HALF, CAMP_OFFSET, CAMP_Z};
use forge_shapes::noise::{fbm, value};

/// The beach tiles have no built floors. Keep all other material channels
/// consistent with their neighbours. Both sand masks end before the road.
pub(super) fn sand_tile(u: f32, v: f32) -> bool {
    let [west, _, east, _] = COAST_BOUNDS;
    v >= 32. && u >= west && u <= east
}

fn dune_crest(u: f32, cut: f32) -> f32 {
    57.5 + 2. * cut + 0.08 * (u - 85.5).powi(2)
}

// On the seafront the drive bends across a broad exposed dune. Fine
// stone shows through in the hollows between wind-blown tongues of sand.
// The crest stays pale. Lower down the hollows merge into damp sand,
// fading out before strand_paint takes over at the water's edge.
fn seafront_sand(base: [u8; 4], [u, v, z]: [f32; 3], cut: f32) -> [u8; 4] {
    let reach = window(u, 80., 85., 103., 109.)
        * window(v, 41., 47., 78., 87.)
        * ease((z - SEA_LEVEL - 0.2) / 0.4);
    if reach == 0. || base[3] == 0 {
        return base;
    }
    let crown =
        window(u, 81.5, 84.5, 86.5, 89.) * window(v - dune_crest(u, cut), -4., -0.65, 0.65, 4.);
    let bend = value(677, [u / 5.5, v / 7., 4. * cut]);
    let run = v + 0.29 * (u - 96.) + 1.25 * bend;
    let ripple = value(683, [u / 5., run / 2.1, 5. * cut]);
    let hollow = ease(0.37 + 0.68 * ripple + 0.28 * bend);
    let damp = ease((SEA_LEVEL + 1.56 - z + 0.26 * bend) / 0.96);
    let tint = mix(0.31 * hollow, 0.17 + 0.21 * hollow, damp);
    let [grass, grain, cliff, sand] = base;
    let loss = (f32::from(sand) * reach * (1. - crown) * tint).round() as u8;
    [grass, grain + loss, cliff, sand - loss]
}

// Studio material brief 6bdfd9ea182e, terrain article. Scuff the existing
// gravel through grass and dry sand. Work at cell centres on both banks.
pub(super) fn tyre_wear(
    base: [u8; 4],
    kind: Environment,
    shape: [u8; 8],
    [u, v, z]: [f32; 3],
) -> [u8; 4] {
    let cut = f32::from(shape[5]) / 255.;
    let base = if kind == Environment::Seafront {
        seafront_sand(base, [u, v, z], cut)
    } else {
        base
    };
    let (offset, reach, [x, y]) = match kind {
        Environment::Island if v >= ISLAND_V - ISLAND_HALF => {
            // Pick up the same axle width on dry sand. The tracks curve
            // between the two cover rocks and disperse at the turnaround.
            let (x, y) = (u - ISLAND_U, v - ISLAND_V);
            if x.abs() >= 2.5 || y >= -3. || z <= SEA_LEVEL + 0.1 {
                return base;
            }
            let bend = 0.38 * (0.22 * y + 3. * cut).sin();
            let scuff = value(623, [2. + cut, y * 0.29, f32::from(shape[4]) / 64.]);
            let dry = ease((z - SEA_LEVEL - 0.1) / 0.45);
            let reach = dry * ease((-y - 3.) / 6.) * ease(0.85 + 0.36 * scuff);
            // On turf the scuffed layer shows as pale stripes running up
            // the slope. The grassy island keeps them on the beach sand.
            let reach = if grassy_island(shape) { reach * ease((-y - 19.) / 4.) } else { reach };
            (x - bend, reach, [x, y])
        }
        Environment::Island if (93.5..98.5).contains(&u) && (13. ..91.).contains(&v) => {
            // Lead back to the road from the checked launch at u=96.
            // Ease across the sand, then let the tide erase both tracks.
            let bend = 0.62 * (0.097 * v + 3. * cut).sin() * window(v, 13., 33., 68., 88.);
            let scuff = value(623, [1. + cut, v * 0.23, f32::from(shape[4]) / 64.]);
            let reach = window(v, 13., 28., 81., 91.) * ease(0.72 + 0.58 * scuff);
            (u - 96. - bend, reach, [u, v])
        }
        Environment::Seafront if (83.5..104.5).contains(&u) && (9. ..84.).contains(&v) => {
            // Both wheels leave the lip together. Pick them up again beyond
            // the landing, with the lightest marks on the seaward bend.
            let mut reach = window(v, 9., 21., 80., 84.);
            if u < 94. {
                let crest = dune_crest(u, cut);
                reach *= 1. - window(v, crest - 2., crest, 65.5, 69.);
            }
            ((u - 94.).hypot((v - 73.5).max(0.)) - 8.5, reach, [u, v])
        }
        _ => return base,
    };
    if offset.abs() > 2. {
        return base;
    }
    let drift = value(613, [x * 0.12, y * 0.17, 3. * cut]);
    let grain = value(617, [x * 0.78, y * 0.51, 5. * cut]);
    let rut = ((offset + 0.32 * drift).abs() - 0.7).abs();
    let wear = reach * (1. - ease(rut / 0.77)) * ease(0.63 + 0.68 * grain);
    let [grass, rock, cliff, sand] = base;
    // The four cells that meet at a vertex share their weights. A narrow
    // rut must cut through the surface at its centre to survive that blend.
    let grass_loss = (0.84 * wear * f32::from(grass)).round() as u8;
    // Layer four is the road finish on the inland tile.
    let sand_loss = if sand_tile(u, v) {
        (0.86 * wear * f32::from(sand)).round() as u8
    } else {
        0
    };
    [
        grass - grass_loss,
        rock + grass_loss + sand_loss,
        cliff,
        sand - sand_loss,
    ]
}

// Break up the bright sand detail with the existing fine rock layer.
// Follow the local tide height through zero, then fade back to the pure
// sand of the submerged support before either wheel track crosses it.
fn strand_paint(
    z: f32,
    sand: f32,
    gravel: f32,
    lane: f32,
    [stone, ripple, eddy]: [f32; 3],
) -> (f32, f32) {
    let streak = ease(0.5 + 0.52 * ripple + 0.31 * stone + 0.17 * eddy);
    let dry = 0.04 + 0.11 * streak;
    let height = z - SEA_LEVEL + 0.075 * ripple;
    let wet = 1. - ease((height - 0.32) / 0.52);
    let shingle = window(height, -0.02, 0.1, 0.32, 0.72)
        * ease(0.68 + 0.55 * stone + 0.31 * ripple + 0.35 * eddy);
    let tint = mix(dry, 0.19 + 0.055 * streak, wet) + 0.39 * shingle * (1. - lane);
    let shore = ease((z - SHOAL_Z - 0.025) / 0.09);
    // On the strand the remaining weight belongs to stone. Allow grass
    // to reappear gradually at the inland edge of the sand.
    let grain = gravel.max(mix(-0.25, 0.25, ease((sand - 0.36) / 0.56)));
    (sand * (1. - tint * shore), grain)
}

/// The sea stack off the west point of an island leg's mainland, as `[u, v,
/// radius]`. The seafront before an island has the same shape, so the island
/// leg's shore differs by its environment alone (see `surface`).
pub(crate) fn sea_stack(shape: [u8; 8]) -> [f32; 3] {
    let cut = f32::from(shape[5]) / 255.;
    let relief = f32::from(shape[4]) / 255.;
    [57. + 6. * cut, 86.5 - 1.5 * relief, 2.6 + 0.8 * relief]
}

pub(super) fn surface(
    kind: Environment,
    shape: [u8; 8],
    [u, v]: [f32; 2],
    [stone, crag, peak]: [f32; 3],
    original: [f32; 5],
) -> [f32; 5] {
    let [west, near, east, far] = COAST_BOUNDS;
    if v <= 3. {
        return original;
    }

    // Leave the fork, kiosk and fortress doors on their existing grade.
    // The full outer edge between 64 and 192 meets the ocean bed exactly.
    let apron = 15. * (1. - ease((u - 68.) / 14.)) + 15. * ease((u - 158.) / 16.);
    // At the water, cut farther into the high backing ridge. The talus
    // below fills the wider cut without disturbing either port or road.
    let fan = ease((v - 46.) / 26.);
    let reach = mix(
        window(u, west, 64., 192., east),
        window(u, 9., 47., 209., 247.),
        fan,
    ) * ease((v - 3. - apron) / 5.);
    if reach == 0. {
        return original;
    }
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    // An island always follows a seafront, often with the same shape. Its
    // mainland looks out at the island, so give it a shore of its own: the
    // beach swings in the other phase, the tall west point is a low
    // terrace with a sea stack off its nose, and the east ridge stands
    // taller and farther out. Routes, lane and launch keep their grade.
    let alt = if kind == Environment::Island { 1. } else { 0. };
    // Draw the west bluff back just enough for a second line over the
    // dune. Its runout meets the launch inland of the first tidal rocks.
    let runout = 4. * window(v, 9., 14., 68., 76.);
    let lane = window(u, 79., COAST_LAUNCH[0] - runout, COAST_LAUNCH[1], 112.);
    let fracture = (stone * 4. + peak * 2. + crag * 3.).clamp(-5., 5.);
    // The mooring, lower aisle and temple share one continuous shelf.
    // Along the launch lane the same grade runs under all four wheels.
    let shelf = window(u, 105., 112., 192., 208.);
    let toe = mix(near + 5. + fracture, 64. + 0.45 * fracture, shelf);
    let toe = mix(toe, near, lane);
    // A hook of sand divides the two scallops below the temple. Follow
    // the same contour down the beach so small bars cannot trap water.
    let bight = window(u, 107., 120. + 6. * cut, 131., 156.);
    let point_bar = window(u, 53., 66., 72. + 5. * cut, 88.);
    let hook = window(u, 121., 132. + 4. * cut, 137., 148.);
    let scoop = window(u, 137., 148., 151. + 4. * relief, 165.);
    // The launch lane's wash and elbow keep the common eddy; the free
    // shore takes the island leg's own.
    let tidal = value(583, [u / 5.5, 1. + 2. * cut, relief]);
    let eddy = if alt > 0. { value(589, [u / 5.5, 1. + 2. * cut, relief]) } else { tidal };
    let shore = 5. + 8. * bight + 6. * point_bar - 6. * hook
        + 7. * scoop
        + 2.5 * eddy
        + 3.5 * ((u - 119.) * 0.099 + 4. * cut + std::f32::consts::PI * alt).sin()
        + 0.28 * fracture;
    let bottom = far - (1. - lane) * shore.clamp(1., 16.);
    // Let the tide cut farther up the shoulders of the launch, leaving
    // the central wheel tracks and submerged seam on their original grade.
    // The wash recedes by at most 5.6 over 9 units of smoothstep, so the
    // beach still descends all the way to the bed (5.6 * 1.5 / 9 < 1).
    let shoulder = ease(((u - 96.).abs() - 1.5) / 11.);
    // One tongue of water cuts back behind the western bar. Keep
    // both wheel tracks (94.5..97.5) on the unbroken centre grade.
    let tongue = 1.5 * window(u, 90., 92., 92., 94.5);
    let wash =
        (lane * shoulder * (4.8 + 0.8 * tidal) + tongue).min(5.6) * window(v, 72., 86., 87., far);
    let t = ((v + wash - toe) / (bottom - toe)).clamp(0., 1.);
    let tide = mix(ease(t), t, 0.6 * lane);
    let mut z = mix(BED, SHOAL_Z, tide);

    // An angled sandstone point flanks the long approach on the west.
    // Opposite it a lower spur shelters the temple from the exit bend.
    let point = window(
        u + 0.24 * (v - 46.) + fracture,
        41.,
        53.,
        65. + 5. * cut,
        87.,
    );
    let point = point * window(v, 21., 38., 52. + 9. * cut, 90.) * (1. - lane);
    let ridge = window(u, 192., 201., 209., 216.)
        * mix(window(v + fracture, 25., 42., 56., 85.), window(v + fracture, 30., 48., 70., 90.), alt);
    let [sx, sy, radius] = sea_stack(shape);
    let stack = alt * (1. - ease(((u - sx).hypot(1.3 * (v - sy)) - radius) / 2.2));
    z += point * mix(9. + 15. * relief + 3. * peak, 3.2 + 3. * relief + peak, alt)
        + ridge * mix(6. + 8. * cut + 2. * stone, 10. + 6. * cut + 3. * stone, alt)
        + stack * (7. + 5. * relief + 1.5 * stone);
    // The feet of the headlands project into the sand in two different
    // directions. Break their edges into ledges with a shallower apron.
    // Leave the full launch grade and the temple return landing alone.
    let ripple = value(241, [u / 6.8, (v + u * 0.18) / 3.2, cut]);
    let west_spur =
        window(u + 0.45 * (68. - v) + fracture, 52., 62., 70., 84.) * window(v, 42., 55., 67., 81.);
    let east_spur = window(u + 0.63 * (v - 75.) + fracture, 163., 184., 201., 216.)
        * window(v, 69., 74., 78., 89.);
    let bed = (west_spur.max(east_spur) * (1. - lane)).clamp(0., 1.);
    let ledge = ease((bed + 0.10 * ripple - 0.25) / 0.58);
    z += bed * (2. + 0.55 * stone) + ledge * (1.7 + 1.4 * relief + 0.4 * crag);

    // An apron of loose stone runs out below each bluff. The upper
    // break follows the fracture, the low lobes spread along the tide.
    // Pin their tips to the underwater seam at both ends of the shoal.
    let inset = (64. - u).max(u - 192.).max(0.);
    let foot = inset + ease(inset / 8.) * (0.65 * fracture + 1.7 * ripple);
    let rubble = ease(foot / 17.);
    let bench = ease((foot + 2. * crag - 11.) / 16.);
    z += fan * (rubble * (5. + 1.7 * stone) + bench * (7. + 3. * relief + 2. * peak));
    let rock = point
        .max(ridge)
        .max(stack)
        .max(0.82 * ledge)
        .max(fan * (0.45 * rubble + 0.55 * bench));

    // Wind-blown sand gathers just below the shelf in long, low drifts.
    // Fade their relief out above the tide so the strand stays connected.
    let drift = window(u, 107., 120., 153., 180.)
        * window(v, 69., 72. + 0.35 * fracture, 75. + 0.35 * fracture, 82.)
        * ease((z - SEA_LEVEL - 0.35) / 1.7)
        * ease(0.44 + 0.54 * stone + 0.24 * ripple);
    z += drift * (0.65 + 0.5 * cut);

    // A long windward face followed by a shorter slip face. The crown
    // curves away at each end but stays broad under both wheels. Keep the
    // entire dune outside the straight 17-unit drive, including its toe.
    let crest = dune_crest(u, cut);
    let dune = window(u, 81.5, 84.5, 86.5, COAST_LAUNCH[0])
        * window(v, crest - 4., crest, crest, crest + 3.25);
    z += dune * (0.78 + 0.08 * relief);

    // The dry streaks carry on across the drive as grain alone. On the
    // two shoulders they lift a few centimetres before the wash takes
    // them away. Leave the wheel tracks and the waterline undisturbed.
    let drive = window(u, 81., 84., 103., 105.);
    let blown = drive * window(v, 38., 53., 78., 84.);
    let wind = blown * (0.53 * v + 0.28 * (u - 96.) + 0.68 * tidal + 4. * cut).sin();
    let flanks = window(u, 88., 90., 103., 105.) * ease(((u - 96.).abs() - 1.5) / 3.5);
    z += 0.02 * wind * flanks * ease((v - 72.) / 4.);

    // The low return turns inland at u=108. Without a bank here a
    // standing player can enter under its seaward end and get wedged
    // where the sand rises. Seat the whole elbow up to the first pile.
    // Catch the raked wall in the first half-cell beyond the slab,
    // then fan the sand out as soon as the metal is safely buried.
    let cheek = mix(106., 105.69, window(v, 65., 68.5, 68.5, 73.));
    let elbow = window(u, COAST_LAUNCH[1], cheek, 110., 115.) * ease((v - 34.) / 12.);
    // Sweep the crest out towards the natural shelf. A parabolic shoulder
    // meets the 1:4 runout tangentially, with no crease at the slab edge.
    // The drift starts its turn under the last half-cell of the slab
    // and sweeps back towards the terrace across the next two units.
    let turn = window(u, 105.5, 106., 106., 108. + 0.5 * cut);
    let run = (v - 68. + 0.5 * turn).max(0.);
    let shoulder = 0.7 + (3.4 + 0.6 * tidal) * window(u, 105.5, 108. + cut, 109., 113.);
    let curve = run.min(shoulder);
    let bank = BED - 0.5 - 0.25 * (run - curve + 0.5 * curve * curve / shoulder);
    // At the stones the 1:4 slope meets almost level wet sand. Round
    // that intersection with a quadratic tangent to both grades. Limit
    // the fill to 0.1 above the higher surface, clear of the wall and
    // the drive. The tide still reaches the unmodified shoal.
    let fill = bank - z;
    let width = 0.4;
    let blend = (1. - fill.abs() / width).max(0.);
    let toe = 0.25 * width * blend * blend * ease((v - 76.5) / 2.5);
    z += elbow * (fill.max(0.) + toe);

    let cache = window(u, 131., 135., 146., 151.) * window(v, 12., 16., 22., 25.);
    let sand = ease((v - 33. + 0.2 * fracture) / 14.)
        * window(u, 32., 48., 208., 224.)
        * (1. - ease((z - SEA_LEVEL - 2.15 + 0.13 * fracture + 0.32 * ripple) / 1.85))
        * (1. - rock);
    let gravel =
        (-0.32 + 0.18 * stone + 0.07 * peak + 0.18 * lane).max(0.56 * bed.max(rubble * fan) - 0.24);
    // Studio material brief 6bdfd9ea182e. Sand still caps the raised
    // crest, with fine stone showing through along the wind streaks.
    let sand = sand.max(blown * (1. - rock));
    // Break the straight inland edge of the windblown sand into broad
    // tongues over the turf. Bias only the mixed cells, retaining the
    // slope mask and fading out before the road palette and dune crest.
    let fringe = drive * window(v, 32., 36., 49., 54.);
    let gust = (1.45 * tidal + 0.37 * ripple + 0.48 * stone).clamp(-1., 1.);
    let sand = sand + fringe * gust * sand * (1. - sand);
    let (sand, gravel) = strand_paint(z, sand, gravel, lane, [stone + wind, ripple, tidal]);
    // At the wash the tidal gravel already takes its share of the sand.
    // Add wind-scoured seams only above that band.
    let dry = ease((z - SEA_LEVEL - 0.8) / 0.42);
    let sand = sand * (1. - 0.065 * wind.max(0.) * dry);
    let target = [z, cache.max(sand), rock, gravel.max(rock - 0.25), 1. - rock];
    std::array::from_fn(|i| mix(original[i], target[i], reach))
}

// Studio material brief 6bdfd9ea182e, article guidance only. The existing
// fine rock shows through the sand where boots turn around the two beds.
// Soften the edges with the same ripples as the strand, then lose the
// tread in the grass before the lower flight.
fn beach_wear(x: f32, y: f32, ripple: f32, stone: f32) -> f32 {
    if !(-11.5..9.).contains(&x) || !(-17.5..-2.5).contains(&y) {
        return 0.;
    }
    let distance = |[a, b]: [f32; 2], [u, v]: [f32; 2]| {
        let (dx, dy) = (u - a, v - b);
        let t = (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        (x - a - t * dx).hypot(y - b - t * dy)
    };
    let mut edge = 2.;
    for [foot, bend] in BEACH_PATHS {
        let d = distance(foot, bend).min(distance(bend, [4.25, -1.2]));
        edge = d.min(edge);
    }
    let fade = window(y, -17.5, -15., -9., -2.5);
    let width = 0.74 + 0.22 * ripple + 0.16 * stone + 0.18 * fade;
    fade * (1. - ease(edge / width))
}

mod headland;
mod landing;

/// Island patches per side: 2, 3 or 4 (64, 96 or 128 wu), from shape
/// byte 3. The near edge and the landing frame stay put; the island grows
/// wider and farther out to sea.
pub(in crate::director::live::place) fn island_sides(shape: [u8; 8]) -> u8 {
    2 + (u16::from(shape[3]) * 3 / 256) as u8
}

/// The island's west and east bounds in local x about ISLAND_U, and its
/// far edge in v. Both bounds lie on the 32 wu patch grid, so an odd size
/// cannot centre on ISLAND_U: a 3-patch island reaches half a patch
/// farther east than west.
pub(in crate::director::live::place) fn island_extent(shape: [u8; 8]) -> ([f32; 2], f32) {
    let sides = island_sides(shape);
    let east = 16. * f32::from(sides % 2);
    let half = 16. * f32::from(sides);
    ([east - half, east + half], ISLAND_V - ISLAND_HALF + 2. * half)
}

/// The larger island's layout in local (x, y) about (ISLAND_U, ISLAND_V).
pub(in crate::director::live::place) struct IslandFrame {
    /// Centre and half width of the span in x, and the far edge in y.
    pub mid: f32,
    pub wide: f32,
    pub top: f32,
    /// How far each side grew past the 64 wu island: 0, 16 or 32.
    pub grow: f32,
    /// The ridge rib's centre and half axes, before the noise bends it.
    pub ridge: [f32; 4],
    /// The massif's centre and radius.
    pub massif: [f32; 3],
}

pub(in crate::director::live::place) fn island_frame(shape: [u8; 8]) -> IslandFrame {
    let cut = f32::from(shape[5]) / 255.;
    let grow = 16. * f32::from(island_sides(shape) - 2);
    let ([west, east], far) = island_extent(shape);
    let (mid, top) = (0.5 * (west + east), far - ISLAND_V);
    let (cy, radius) = (12. + 0.94 * grow, 18. + grow);
    IslandFrame {
        mid,
        wide: 0.5 * (east - west),
        top,
        grow,
        ridge: [mid + 0.5 * grow * (cut - 0.5), 0.7 * top + 1.6, 0.55 * radius, 0.38 * radius],
        massif: [mid, cy, radius],
    }
}

/// The camp pad and the trail's full graded width stand at least this
/// high above the sea, so no walk to the camp floods.
pub(in crate::director::live::place) const CAMP_DRY: f32 = 1.5;

/// The graded trail from the dry passage behind the beach saddle to the
/// camp on a larger island: local (x, y) and the height it is cut or
/// built to. It crosses the neck west of the lookout's cove, passes north
/// of the stair's footing on a low bank and runs nearly level to the
/// camp's margin.
pub(in crate::director::live::place) const CAMP_TRAIL: [[f32; 3]; 8] = [
    [-2., 12., 2.5],
    [-3., 18., 2.45],
    [-7., 23., 2.4],
    [-9., 27.5, 2.4],
    [-1., 30.2, 2.4],
    [12., 31.8, 2.4],
    [18., 32.2, 2.45],
    [23., 35.5, 2.5],
];

// The trail's weight at (x, y): full within 1.5 units of the centre line,
// gone 3.5 units further out. With it, the height along the line.
fn camp_trail(x: f32, y: f32) -> (f32, f32) {
    let (mut near, mut z) = (f32::INFINITY, 0.);
    for pair in CAMP_TRAIL.windows(2) {
        let ([a, b, za], [c, d, zc]) = (pair[0], pair[1]);
        let [dx, dy] = [c - a, d - b];
        let t = (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        let distance = (x - a - t * dx).hypot(y - b - t * dy);
        if distance < near {
            (near, z) = (distance, za + t * (zc - za));
        }
    }
    (1. - ease((near - 1.5) / 3.5), z)
}

/// Half the island draws turn the high ground to turf (shape byte 1).
pub(super) fn grassy_island(shape: [u8; 8]) -> bool {
    shape[1] >= 128
}

/// The next quarter of byte 1 (bit 6) joins the island to the mainland
/// with a causeway: a peninsula on the same landmass, at no patch cost.
pub(in crate::director::live::place) fn peninsula(shape: [u8; 8]) -> bool {
    shape[1] & 64 != 0
}

/// The causeway's centre line and crown half width, in local (u, v), from
/// before the mainland join (96, near) to past the landing (ISLAND_U, far).
/// Bytes 0 and 2 bend it into an S of 6 to 12 units either way; byte 5
/// sets where the crown swells between half widths of 4 and 7.5. Both
/// ends run straight onto the beaches.
pub(in crate::director::live::place) fn causeway_sections(shape: [u8; 8]) -> Vec<([f32; 2], f32)> {
    use std::f32::consts::{PI, TAU};
    const OVER: f32 = 4.;
    const SECTIONS: usize = 14;
    let a = [96., COAST_BOUNDS[3]];
    let b = [ISLAND_U, ISLAND_V - ISLAND_HALF];
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    let t = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    let n = [t[1], -t[0]];
    let sign = if shape[2] >= 128 { 1. } else { -1. };
    let bend = sign * (6. + 6. * f32::from(shape[0]) / 255.);
    let phase = TAU * f32::from(shape[5]) / 255.;
    (0..=SECTIONS)
        .map(|k| {
            let s = -OVER + (length + 2. * OVER) * k as f32 / SECTIONS as f32;
            let f = (s / length).clamp(0., 1.);
            let off = bend * (TAU * f).sin();
            let half = 4. + 3.5 * (0.5 + 0.5 * (3. * PI * f + phase).sin());
            ([a[0] + t[0] * s + n[0] * off, a[1] + t[1] * s + n[1] * off], half)
        })
        .collect()
}

/// The larger island's ridge at (x, y): its height as a share of the full
/// rise, the cliff rock weight and the rubble weight. Studio briefs
/// bfe84520e83a / 6bdfd9ea182e, valley-landmarks and forerunner-terrain.
/// A lower cliff band, a sloping bench and an upper band rise from a talus
/// apron. Towards the camp the bench is broad; on the weather side the
/// two bands close into one face. Slumps pull both bands back in places
/// and spread their debris down the apron, so the rim never reads as a
/// drum. `q` runs from 1 at the axis to 0 at the old rib's rim.
fn ridge_profile(
    [x, y]: [f32; 2],
    [cx, cy, w, d]: [f32; 4],
    bend: f32,
    cut: f32,
    relief: f32,
) -> (f32, f32, f32) {
    let a = (x - cx + 0.37 * (y - cy) + 0.52 * bend) / w;
    let b = (y - cy - 0.3 * bend) / d;
    let q = 1. - a.hypot(b);
    if q < -0.32 {
        return (0., 0., 0.);
    }
    let angle = b.atan2(a);
    let (sin, cos) = angle.sin_cos();
    // 1 on the camp side (south), 0 on the weather side.
    let lee = 0.5 - 0.5 * (angle - 0.6 * (cut - 0.5)).sin();
    let slump = ease((value(613, [1.6 * cos, 1.6 * sin, 3. * relief]) - 0.05) / 0.45);
    let jag = 0.025 * fbm(617, [3.1 * cos, 3.1 * sin, cut], 2);
    let e1 = 0.02 + 0.11 * slump + jag;
    let w1 = 0.05 + 0.07 * lee;
    let b1 = e1 + w1;
    let e2 = b1 + 0.03 + 0.17 * lee + 0.06 * slump;
    let w2 = 0.05 + 0.05 * lee;
    let b2 = e2 + w2;
    let apron = (0.09 + 0.08 * slump) * ease((q + 0.3 - 0.06 * slump) / (0.3 + e1));
    let lower = 0.36 * ease((q - e1) / w1);
    let bench = 0.06 * ease((q - b1) / (e2 - b1));
    let upper = 0.4 * ease((q - e2) / w2);
    let crown = (0.07 + 0.05 * a) * ease((q - b2) / 0.3)
        + 0.04 * fbm(619, [2.2 * a, 2.2 * b, cut], 2) * ease((q - b2) / 0.1);
    let height = (apron + lower + bench + upper + crown).max(0.);
    let rock = window(q, e1 - 0.03, e1 + 0.005, b1 - 0.005, b1 + 0.03)
        .max(window(q, e2 - 0.03, e2 + 0.005, b2 - 0.005, b2 + 0.03));
    let talus = window(q, -0.3, -0.18, e1 - 0.02, e1 + 0.01)
        .max(0.6 * window(q, b1, b1 + 0.02, e2 - 0.03, e2));
    (height, rock, talus)
}

/// A split ridge runs down to a hook of sand on the east. Only the approach
/// and the two neighbouring equipment pads have a prescribed grade.
pub(super) fn island(shape: [u8; 8], u: f32, v: f32) -> [f32; 5] {
    let x = u - ISLAND_U;
    let y = v - ISLAND_V;
    let h = ISLAND_HALF;
    let cut = f32::from(shape[5]) / 255.;
    let relief = f32::from(shape[4]) / 255.;
    let stone = fbm(379, [x / 13., y / 12., cut], 3);
    let crag = value(81, [x / 8., y / 9., relief]);
    let bend = (3.4 * stone + 1.9 * crag).clamp(-4., 4.);
    // Measure inland from three overlapping capes. A submerged margin
    // around their union hides the straight edges of the four patches.
    let west = 18.5 - (x + 11.).hypot((y - 8.) * 0.88);
    let east = 17. - (x - 11.).hypot((y - 7.) * 1.08);
    let hook = 8.5 - (x - 20. - 0.18 * y).hypot((y + 8. + 4. * cut) * 0.6);
    // A larger island keeps the landing frame and grows outward: wider,
    // and away from the mainland. Its massif is one broad cape beyond the
    // landing, so beaches run right round it.
    let IslandFrame { mid, wide, top, grow, ridge: [rx, ry, rw, rd], massif: [_, cy, radius] } =
        island_frame(shape);
    // It rises only beyond the lookout, so the landing frame, its kit and
    // the gallery stairs keep the ground they were placed on.
    let massif = if grow > 0. {
        (radius - (0.96 * (x - mid)).hypot((y - cy) * 1.04)).min(1.5 * (y - 26.))
    } else {
        f32::NEG_INFINITY
    };
    let inland = west.max(east).max(hook).max(massif) + bend;
    let outside = ((x - mid).abs() - wide).max(y - top).max(-h - y);
    // Behind the lookout the gallery stairs still run down to water: keep
    // the old frame's shore there as a cove below the massif. It closes
    // just past the stair's footing, so the plain beyond stays whole and
    // no flooded cut runs into it beside the camp.
    let bay = (1. - ease((x.abs() - 12.) / 6.)) * window(y, 18., 24., 29., 32.);
    let frame = ease((h - x.abs().max(y.abs())) / 5.);
    let edge = ease(-outside / 5.);
    let edge = mix(edge, edge.min(frame), bay);
    let shore = edge * ease((inland + 1.) / 9.);
    // Break the straight west apron into a low bar and a shallow inlet
    // before it meets the reef. Only shift the shoulder blend. Both
    // wheel tracks, the shelf and the dry dismount beds keep their grade.
    let along = y + 0.8 * (cut - 0.5);
    let bar = window(along, -26., -23., -22., -19.) * (0.9 + 0.15 * cut);
    let inlet = window(along, -21., -18.5, -18., -15.5) * (0.65 + 0.15 * relief);
    let wash = (bar - inlet) * window(-x, 8., 11.5, 13., 15.);
    let drive = 1. - ease((x.abs() - 6. - wash) / 9.);
    let apron = ease((y + h) / (h - 8.));
    let court = (1. - ease((x.abs() - 14.) / 5.)) * window(y, -15., -6., 0., 5.);
    // Narrow the turnout into a dry passage below the projecting lookout.
    let gap = (1. - ease((x.abs() - 2.) / 3.)) * window(y, 0., 3., 11., 16.);
    let lane = (drive * (1. - ease((y - 3.) / 8.))).max(gap);
    // The second encounter area: a level camp on the east plain of a
    // larger island, at the beach saddle's height, with a margin round
    // its two navigation quads before it blends into the plain.
    let off_camp = if grow > 0. {
        let ([cx, cy], [w, d]) = (CAMP_OFFSET, CAMP_HALF);
        ((x - cx).abs() - w).max((y - cy).abs() - d) - 1.5
    } else {
        f32::INFINITY
    };
    let camp = 1. - ease(off_camp / 5.);
    let strand = mix(mix(shore, 1., court.max(camp)), apron, lane);

    // Two oblique ribs dip towards the saddle. The gap between their
    // summits shifts independently of the height of the principal scarp.
    let rib = |cx: f32, cy: f32, w: f32, d: f32| {
        let a = (x - cx + 0.37 * (y - cy) + 0.52 * bend) / w;
        let b = (y - cy - 0.3 * bend) / d;
        (1. - a.hypot(b)).max(0.)
    };
    let crown = rib(-16., 12. + 2. * cut, 12., 15.);
    let tooth = rib(-9. + 2. * cut, 7., 6., 10.);
    let spur = rib(20., -8. - 4. * cut, 6., 11.);
    let hill = rib(13., 14., 14., 12.);
    // Beyond the landing a long ridge stands on cliffs above the massif's
    // beaches, as on Death Island: two cliff bands round a bench, merged
    // into one face on the weather side, slumped in places, standing on a
    // talus apron (see `ridge_profile`).
    let (ridge, ridge_rock, talus) = if grow > 0. {
        ridge_profile([x, y], [rx, ry, rw, rd], bend, cut, relief)
    } else {
        (0., 0., 0.)
    };
    let rise = ((9. + 6. * relief) * crown).max((6. + 3. * cut) * tooth)
        + hill * (3. + 2. * cut)
        + spur * (2. + relief)
        + (grow / 16.) * (6. + 6. * relief) * ridge;
    // Low rises break the larger island's plain: hummocks up to a unit
    // and a half, beyond the landing frame. The camp's margin is reserved
    // below and its trail graded over them. The glade west of the ridge,
    // where studio plants a grove, stays level.
    let rise = rise
        + if grow > 0. {
            let swell = value(631, [x / 9.5, y / 8., cut]);
            let knoll = value(637, [x / 4.5 + 3., y / 4., relief]);
            let glade = window(x, -16., -12., 0., 4.) * window(y, 32., 36., 52., 56.);
            (1.15 * ease((swell - 0.05) / 0.6) + 0.35 * knoll.max(0.)) * ease((y - 28.) / 6.) * (1. - glade)
        } else {
            0.
        };
    let reserve = court.max(lane).max(camp);
    let (offset, scree) = headland::weather(x, y, cut, relief);
    let relief_z = (rise + 0.42 * stone + 0.23 * crag + offset) * (1. - reserve);
    // Hide the three outer seams under the sloping seabed. Across the
    // near edge the wheels transfer from one floor to the next at SHOAL_Z.
    let rim = ease(-((x - mid).abs() - wide).max(y - top) / 1.5);
    let bed = agent_proto::hot::island_bed(v) - 0.04 * ease((y + h) / 1.5);
    // Let open water follow the seabed right up to the irregular strand.
    // A flat shelf across the whole patch prints a square through the sea.
    let apron_z = mix(bed, SHOAL_Z, lane);
    let z = mix(bed, mix(apron_z, 2.5 + relief_z, strand), rim);
    let rock = ease(crown.max(tooth).max(spur * 0.7) * 1.65).max(ridge_rock) * (1. - reserve);
    let rock = rock * (1. - scree);
    // Grade the camp trail into the ground on a larger island.
    let (path, graded) = if grow > 0. { camp_trail(x, y) } else { (0., 0.) };
    let z = mix(z, graded, path);
    // The trail ends two units short of the camp's level margin.
    let z = mix(z, CAMP_Z, 1. - ease(off_camp / 2.));
    let rock = rock * (1. - path);
    // A grassy island keeps only a narrow rim of sand, then a band of
    // shingle below the turf. The sandy island carries sand far uphill.
    let grassy = grassy_island(shape);
    let sand = if grassy {
        1. - ease((z - SEA_LEVEL - 0.3 + 0.12 * bend) / 0.55)
    } else {
        1. - ease((z - SEA_LEVEL - 1.1 + 0.16 * bend) / 1.15)
    };
    let gravel = -0.38 + 0.32 * crag + 0.19 * stone;
    // Rubble lies on the ridge's talus apron and its benches.
    let gravel = gravel.max(-0.25 + 0.85 * talus * (1. - reserve) * (1. - path));
    let gravel = if grassy {
        let rim = window(z - SEA_LEVEL + 0.1 * bend, 0.15, 0.45, 0.85, 1.3);
        gravel.max(-0.25 + 0.62 * rim * ease(0.55 + 0.5 * stone + 0.4 * crag))
    } else {
        gravel
    };
    let ripple = value(241, [x / 6.8, (y + x * 0.18) / 3.2, cut]);
    // At standing height the convex landing hides most of the wet sand.
    // Carry a dry drift over the lip and up the west side of the drive.
    let drift = -y - 1.5 - 0.27 * x + 3. * ripple + 2. * stone;
    // On the grassy island the wheel lane keeps its sand only where it
    // meets the beach, with ragged edges; turf covers the climb. A lane of
    // sand up the slope, rutted down its middle, reads from offshore as
    // two pale streaks, like a waterfall.
    let carry = if grassy {
        let lane = 1. - ease((x.abs() - 2.5 - 0.8 * ripple - 0.5 * stone) / 2.);
        lane * ease((-y - 20. + 2. * stone) / 4.)
    } else {
        drive
    };
    let sand = sand.max(carry * ease(drift / 10.));
    // Let tongues of shingle reach inland between the reef and the
    // wheel tracks. On higher ground the grass shows through between
    // them. Use the same stone and ripples as the surrounding strand.
    let edge = x.abs() + 2.6 * ripple + 1.7 * stone + crag;
    let shoulder = window(y, -28., -23., -13., -7.5)
        * window(x.abs(), 2.25, 4., 8., 11.)
        * ease((z - SEA_LEVEL - 0.18) / 0.7)
        * ease((edge - 2.7) / 3.3);
    let sand = sand * (1. - 0.73 * shoulder);
    let gravel = gravel.max(-0.25 + shoulder * (0.36 - 0.2 * crag));
    let (sand, gravel) = strand_paint(z, sand, gravel, lane, [stone, ripple, crag]);
    let (sand, gravel) = landing::sediment([x, y, z], cut, sand, gravel);
    let (sand, gravel) = landing::ebb_lines([x, y, z], cut, sand, gravel);
    let wear = beach_wear(x, y, ripple, stone) * ease((z - SEA_LEVEL - 0.85) / 0.55);
    let sand = sand * (1. - 0.38 * wear);
    let gravel = gravel.max(0.27 * wear - 0.25);
    // Hand part of the dry beach's sand to the warm cliff layer. Size its
    // share of the remainder so the stone and grass weights stay as they
    // were, and lift the ochre that would otherwise hold the cliff back.
    let tan = landing::dry_beach([x, y, z], cut) * sand;
    let share = if tan > 0. { tan / (1. - sand + tan) } else { 0. };
    let ochre = 0.65 * (1. - rock) * (1. - ease(tan / 0.02));
    [z, sand - tan, rock.max(share), gravel.max(rock - 0.25), ochre]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};
    use agent_proto::hot::BEACH_SAND;

    fn sites(kind: Environment) -> impl Iterator<Item = Layout> {
        [
            (
                1,
                Side::North,
                Exit::Tunnel,
                Scale::Compact,
                Approach::Split,
                0,
            ),
            (
                2,
                Side::South,
                Exit::Pass,
                Scale::Wide,
                Approach::Switchback,
                255,
            ),
            (
                4,
                Side::South,
                Exit::Tunnel,
                Scale::Wide,
                Approach::Split,
                128,
            ),
        ]
        .into_iter()
        .map(move |(index, side, exit, scale, approach, byte)| {
            Layout::destination(
                index,
                Design {
                    kind: Kind::Shore,
                    environment: Some(kind),
                    side,
                    exit,
                    scale,
                    approach,
                    shape: Some([byte; 8]),
                    ..Design::default()
                },
            )
        })
    }

    fn half_steps(a: f32, b: f32) -> impl Iterator<Item = f32> {
        ((2. * a) as i32..=(2. * b) as i32).map(|i| i as f32 * 0.5)
    }

    // Sample the four corners that the real patch painter reads, in
    // world row order even on the mirrored bank. The 00–11 diagonal
    // gives the height at the cell centre before mesh quantisation.
    fn cell(site: &Layout, u: f32, y: f32) -> ([u8; 4], f32) {
        use super::super::{SAMPLES, cell_weights};
        let mut cell = [[0.; 5]; SAMPLES + 2];
        cell[0] = site.sample(u, y);
        cell[1] = site.sample(u + 0.5, y);
        cell[SAMPLES] = site.sample(u, y + 0.5);
        cell[SAMPLES + 1] = site.sample(u + 0.5, y + 0.5);
        (
            cell_weights(&cell, 0),
            0.5 * (cell[0][0] + cell[SAMPLES + 1][0]),
        )
    }

    fn bare_cell(site: &Layout, u: f32, y: f32) -> [u8; 4] {
        cell(site, u, y).0
    }

    #[test]
    fn mainland_grass_edge_varies_across_the_drive_and_feathers_down_both_banks() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let site = Layout::destination(
                    3,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(Environment::Seafront),
                        side,
                        shape: Some([byte; 8]),
                        ..Design::default()
                    },
                );
                // Between the dune and return tracks, before tyre wear.
                // Follow the half-sand contour instead of a fixed row.
                let mut first = 54_f32;
                let mut last = 32_f32;
                for u in half_steps(88., 101.) {
                    let sand = |v| bare_cell(&site, u, v * site.side())[3];
                    let mut prev = sand(32.);
                    assert_eq!(prev, 0, "sand crossed the road tile");
                    let mut edge = None;
                    for v in half_steps(32.5, 54.) {
                        let amount = sand(v);
                        assert!(prev.abs_diff(amount) <= 32, "hard edge at {u},{v}");
                        if amount >= 128 && edge.is_none() {
                            edge = Some(v);
                        }
                        prev = amount;
                    }
                    assert!(prev >= 191, "grass reached the dune at {u}");
                    let edge = edge.unwrap();
                    first = first.min(edge);
                    last = last.max(edge);
                }
                assert!(last - first >= 2., "{side:?} {byte}: {first}..{last}");
            }
        }
    }

    #[test]
    fn strand_paint_varies_across_dry_sand_darkens_at_the_tide_and_meets_the_seabed() {
        for side in [Side::North, Side::South] {
            for byte in [0, 64, 128, 192, 255] {
                let site = Layout::destination(
                    2,
                    Design {
                        kind: Kind::Shore,
                        side,
                        environment: Some(Environment::Island),
                        shape: Some([byte; 8]),
                        ..Design::default()
                    },
                );
                let paint = |u, v| bare_cell(&site, u, site.side() * v);
                let band = |start, end| {
                    let mut low = 255;
                    let mut high = 0;
                    let mut total = 0.;
                    let mut count = 0.;
                    for u in half_steps(88., 104.5) {
                        for v in half_steps(start, end) {
                            let [grass, grain, cliff, sand] = paint(u, v);
                            assert_eq!((grass, cliff), (0, 0), "{side:?} {byte}: {u},{v}");
                            assert!(sand >= 191 && grain > 0);
                            low = low.min(grain);
                            high = high.max(grain);
                            total += f32::from(grain);
                            count += 1.;
                        }
                    }
                    (low, high, total / (255. * count))
                };
                let (low, high, dry) = band(64., 71.5);
                let (_, _, wet) = band(85., 92.);
                // Wind streaks span more of the rock layer than the
                // underlying dry tint alone (0.11 * 255).
                assert!(high - low >= 30, "uniform sand: {side:?} {byte}");
                assert!(
                    (0.04..=0.16).contains(&dry) && wet > dry + 0.05,
                    "{dry} {wet}"
                );
                for u in half_steps(88., 104.5) {
                    assert_eq!(paint(u, 95.5), [0, 0, 0, 255]);
                }
                for u in half_steps(ISLAND_U - 5., ISLAND_U + 5.) {
                    assert_eq!(paint(u, ISLAND_V - ISLAND_HALF + 0.5), [0, 0, 0, 255]);
                }
            }
        }
    }

    #[test]
    fn island_launch_tracks_wander_across_the_join_and_wash_out_before_the_tide() {
        let base = [0, 35, 0, 220];
        for byte in [0, 64, 128, 192, 255] {
            let paint = |u, v| tyre_wear(base, Environment::Island, [byte; 8], [u, v, 2.5]);
            let mut rows = [0; 2];
            for v in half_steps(32., 80.5).map(|v| v + 0.25) {
                let mut total = 0.;
                let mut moment = 0.;
                for u in half_steps(93.5, 98.).map(|u| u + 0.25) {
                    let wear = f32::from(base[3] - paint(u, v)[3]);
                    total += wear;
                    moment += wear * (u - 96.);
                }
                // Strong rows of tracks should swing to either side of
                // the join between tiles, without pointing off the launch.
                if total >= 100. && moment.abs() > 0.2 * total {
                    rows[usize::from(moment > 0.)] += 1;
                }
            }
            assert!(rows.iter().all(|n| *n >= 8), "{byte}: {rows:?}");
            for v in [10., 91., 92., 95.75, ISLAND_V] {
                for u in half_steps(93.5, 98.).map(|u| u + 0.25) {
                    assert_eq!(paint(u, v), base);
                }
            }
        }
    }

    #[test]
    fn seafront_scours_the_dune_shoulders_but_leaves_the_crest_and_surf_clear() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let shape = [byte; 8];
                let site = Layout::destination(
                    3,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(Environment::Seafront),
                        side,
                        shape: Some(shape),
                        ..Design::default()
                    },
                );
                let sample = |u, v| {
                    let (base, z) = cell(&site, u - 0.25, site.side() * v - 0.25);
                    let paint = tyre_wear(base, Environment::Seafront, shape, [u, v, z]);
                    (base, paint)
                };
                // The broad apron visible between the two wheel paths.
                let mut pale = 0;
                let mut scoured = 0;
                for u in half_steps(88., 99.5) {
                    for v in half_steps(47., 64.5) {
                        let (base, paint) = sample(u + 0.25, v + 0.25);
                        assert_eq!((paint[0], paint[2]), (base[0], base[2]));
                        let loss = base[3] - paint[3];
                        assert_eq!(paint[1] - base[1], loss);
                        pale += usize::from(loss <= 5);
                        scoured += usize::from(loss > 45);
                    }
                }
                assert!(
                    pale > 20 && scoured > 100,
                    "{side:?} {byte}: {pale} {scoured}"
                );
                let crest = dune_crest(85.25, f32::from(byte) / 255.);
                let (base, paint) = sample(85.25, (crest * 2.).floor() * 0.5 + 0.25);
                assert_eq!(paint, base);
                // At a fixed wind exposure, darken towards the tide and
                // give the wet strip back to the existing shingle layer.
                let tint = |z| seafront_sand(base, [96., 74., z], f32::from(byte) / 255.);
                assert!(tint(0.65)[1] > tint(2.)[1]);
                assert_eq!(tint(SEA_LEVEL + 0.2), base);
                for u in half_steps(80., 108.5) {
                    for v in half_steps(87., 95.5) {
                        let (base, paint) = sample(u + 0.25, v + 0.25);
                        assert_eq!(paint, base);
                    }
                }
            }
        }
    }

    #[test]
    fn seafront_tracks_break_over_the_jump_and_turn_inland_on_both_banks() {
        use super::super::CELLS;
        // The island departure shares the launch's heights (its free shore
        // is its own). Measure each set of tracks against the sand the
        // vehicle actually drives on.
        for side in [Side::North, Side::South] {
            let site = |kind| {
                Layout::destination(
                    3,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(kind),
                        side,
                        shape: Some([128; 8]),
                        ..Design::default()
                    },
                )
            };
            let coast = site(Environment::Seafront);
            let island = site(Environment::Island).ground().unwrap();
            let mut seen = [false; 5];
            let mut launch_tiles = 0;
            for patch in coast.ground().unwrap() {
                let launch = island.iter().find(|p| p.at == patch.at).unwrap();
                assert_eq!(patch.materials, launch.materials);
                let [x, y] = patch.at.map(|c| (c * 32) as f32);
                let lane = |c: usize| (COAST_LAUNCH[0]..=COAST_LAUNCH[1]).contains(&(x - coast.x + c as f32 * 0.5));
                // The swept tracks run from 83.5; a cell's paint reads its
                // neighbours' slope, so stop half a unit short of the lane's end.
                let inner = |c: usize| (83. ..COAST_LAUNCH[1] - 0.5).contains(&(x - coast.x + c as f32 * 0.5));
                for r in 0..=CELLS {
                    for c in (0..=CELLS).filter(|&c| lane(c)) {
                        assert_eq!(patch.z(c, r), launch.z(c, r), "launch height at {:?} {c},{r}", patch.at);
                    }
                }
                let mut marked = false;
                let cells = patch
                    .weights
                    .chunks_exact(4)
                    .zip(launch.weights.chunks_exact(4));
                for (i, (paint, trail)) in cells.enumerate().filter(|(i, (a, b))| a != b && inner(i % CELLS)) {
                    let u = x - coast.x + (i % CELLS) as f32 * 0.5 + 0.25;
                    let v = coast.side() * (y + (i / CELLS) as f32 * 0.5 + 0.25);
                    let (base, z) = cell(&coast, u - 0.25, coast.side() * v - 0.25);
                    // West of the launch the island leg's point is its own ground.
                    if u >= COAST_LAUNCH[0] && trail != base.as_slice() {
                        assert!((93.5..98.5).contains(&u) && (13. ..91.).contains(&v), "trail at {u},{v}: {trail:?} {base:?}");
                        assert_eq!(trail.iter().copied().map(u16::from).sum::<u16>(), 255);
                        assert!(trail[1] > base[1] && trail[2] == base[2]);
                        if v < 32. {
                            assert_eq!(trail[3], base[3]);
                        }
                        marked = true;
                    }
                    let base = seafront_sand(base, [u, v, z], 128. / 255.);
                    if paint == base.as_slice() {
                        continue;
                    }
                    assert!((83.5..104.5).contains(&u) && (9. ..84.).contains(&v));
                    assert_eq!(paint.iter().copied().map(u16::from).sum::<u16>(), 255);
                    assert!(paint[1] > base[1] && paint[2] == base[2]);
                    assert!(paint[3] >= base[3] / 8);
                    if v < 32. {
                        assert_eq!(paint[3], base[3]);
                    }
                    if u < 88. {
                        assert!(!(60. ..65.5).contains(&v), "airborne at {u},{v}");
                        seen[0] |= u < 85.5 && v < 32.;
                        seen[1] |= u > 85.5 && v < 32.;
                        seen[2] |= v > 66. && base[3] - paint[3] > 100;
                    }
                    seen[3] |= v > 79. && base[3] - paint[3] > 75;
                    seen[4] |= u > 100. && v < 48.;
                }
                launch_tiles += usize::from(marked);
            }
            assert_eq!(launch_tiles, 6);
            assert!(seen.into_iter().all(|hit| hit), "{side:?}: {seen:?}");
        }
    }

    #[test]
    fn western_dune_has_a_clear_runout_and_leaves_the_wheel_tracks_on_grade() {
        use super::super::Z_UNITS;
        let snap = |z: f32| (z * Z_UNITS).round() / Z_UNITS;
        let [_, near, _, far] = COAST_BOUNDS;
        for kind in [Environment::Island, Environment::Seafront] {
            for side in [Side::North, Side::South] {
                for (cut, relief) in [(0, 255), (128, 128), (255, 0)] {
                    let mut shape = [128; 8];
                    shape[4] = relief;
                    shape[5] = cut;
                    let site = Layout::destination(
                        2,
                        Design {
                            kind: Kind::Shore,
                            side,
                            environment: Some(kind),
                            shape: Some(shape),
                            ..Design::default()
                        },
                    );
                    let z = |u, v| snap(site.ground_height(u, site.side() * v));
                    for v in half_steps(near, far) {
                        let t = (v - near) / (far - near);
                        let grade = snap(mix(BED, SHOAL_Z, mix(ease(t), t, 0.6)));
                        for u in half_steps(94.5, 97.5) {
                            assert_eq!(z(u, v), grade, "{kind:?} {side:?} at {u},{v}");
                        }
                    }
                    // Measure both tyre lines and the crown between
                    // them on the same half-unit grid as collision.
                    for u in half_steps(84.5, 86.5) {
                        let mut height = 0_f32;
                        let mut rise = 0_f32;
                        for v in half_steps(32., 68.) {
                            let h = z(u, v);
                            let step = h - z(u, v - 0.5);
                            assert!((-0.23..=0.135).contains(&step), "lip at {u},{v}");
                            assert!((h - z(85.5, v)).abs() <= 0.04, "cant at {u},{v}");
                            let delta = h - z(96., v);
                            if !(53. ..63.).contains(&v) {
                                assert_eq!(delta, 0., "runout at {u},{v}");
                            }
                            height = height.max(delta);
                            rise = rise.max(step);
                        }
                        assert!((0.75..=0.87).contains(&height) && rise >= 0.1);
                    }
                }
            }
        }
    }

    #[test]
    fn rocky_points_frame_an_open_strand_on_both_coasts() {
        for byte in [0, 128, 255] {
            let strand = |kind, u, v| surface(kind, [byte; 8], [u, v], [0.; 3], [BED; 5]);
            for (u, v) in [(68., 67.), (188., 77.)] {
                let [z, sand, rock, _, _] = strand(Environment::Seafront, u, v);
                assert!(z > SEA_LEVEL + 3. && rock >= 0.8 && sand < 0.2);
            }
            // The island leg's shore is its own, but the launch lane is the
            // same on both and neither strand dips under the shoal.
            for u in half_steps(64., 192.) {
                for v in half_steps(68., 96.) {
                    let sample = strand(Environment::Seafront, u, v);
                    let island = strand(Environment::Island, u, v);
                    if (COAST_LAUNCH[0]..=COAST_LAUNCH[1]).contains(&u) {
                        assert_eq!(sample, island, "{u},{v}");
                    }
                    assert!(sample[0] >= SHOAL_Z && island[0] >= SHOAL_Z);
                }
            }
            // Sand remains dominant across the entire approach, even
            // where the thin band of shingle washes over the launch.
            for u in half_steps(88., 105.) {
                for v in half_steps(62., 96.) {
                    let [_, sand, rock, _, _] = strand(Environment::Seafront, u, v);
                    assert!(sand >= 0.75 && rock == 0.);
                }
            }
        }
    }

    #[test]
    fn both_bluffs_step_down_from_the_high_ridge_to_the_shoal() {
        let ridge = [80., 0., 1., 0.2, 0.];
        for byte in [0, 128, 255] {
            let sample =
                |u, v| surface(Environment::Seafront, [byte; 8], [u, v], [0.; 3], ridge)[0];
            for (rim, step) in [(40., 12.), (216., -12.)] {
                assert_eq!(sample(rim, 46.), ridge[0]);
                let upper = sample(rim, 96.);
                let lower = sample(rim + step, 96.);
                assert!((10. ..26.).contains(&upper));
                assert!((1. ..7.).contains(&lower));
                assert_eq!(sample(rim + 2. * step, 96.), SHOAL_Z);
            }
        }
    }

    #[test]
    fn return_elbow_meets_the_sand_without_a_crawl_space_beside_the_launch() {
        use super::super::Z_UNITS;
        // The three return plates meet over this rectangle. Their tops
        // stand 0.03 above road grade and the slabs are 0.6 thick.
        let underside = BED + 0.03 - 0.6;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                let z = |u, v| (site.ground_height(u, site.side() * v) * Z_UNITS).round() / Z_UNITS;
                for u in half_steps(106., 110.) {
                    for v in half_steps(46., 68.) {
                        let h = z(u, v);
                        assert!(h > underside && h <= BED, "{kind:?} at {u},{v}: {h}");
                    }
                    // The exposed apron falls towards the sea without a
                    // second step at the end of the fill.
                    let mut last = z(u, 68.);
                    for v in half_steps(68.5, 82.) {
                        let h = z(u, v);
                        assert!(
                            h <= last && last - h <= 0.13,
                            "{kind:?} at {u},{v}: {last} to {h}"
                        );
                        last = h;
                    }
                }
                for v in half_steps(34., 72.) {
                    assert_eq!(z(COAST_LAUNCH[1], v), z(96., v));
                }
            }
        }
    }

    #[test]
    fn return_drift_buries_the_raked_tip_and_rolls_into_the_beach() {
        use super::super::Z_UNITS;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                let z = |u, v| (site.ground_height(u, site.side() * v) * Z_UNITS).round() / Z_UNITS;
                // At a lattice row the actual triangle edge interpolates
                // the two columns beside the drive. The outer arris of
                // return_abutment must be buried before it becomes a fin.
                for v in half_steps(68.5, 73.) {
                    let h = mix(-0.46, -4.05, (v - 67.8) / (76.5 - 67.8));
                    let x = -0.435 + 0.09 * h;
                    let cap = BED + h + 0.8 * x;
                    let sand = mix(z(105., v), z(105.5, v), 2. * (1. + x));
                    assert!(sand > cap + 0.1, "{kind:?} at {v}: {sand} vs {cap}");
                }
                // Past the blade the first two faces share the fall
                // towards the lane, without a near-vertical first step.
                for v in half_steps(73., 79.) {
                    let low = z(105., v);
                    let mid = z(105.5, v);
                    let high = z(106., v);
                    assert!((low..=high).contains(&mid));
                    assert!((mid - 0.5 * (low + high)).abs() <= 0.07);
                    assert!(mid - low < 0.75);
                }
                assert!(z(108., 68.) - z(108., 68.5) < 0.02);
                assert!(z(108., 72.) > z(106., 72.) + 0.20);
            }
        }
    }

    #[test]
    fn return_bank_eases_onto_wet_sand_at_the_stone_footings() {
        use super::super::Z_UNITS;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                for u in half_steps(106., 110.) {
                    let z =
                        |v| (site.ground_height(u, site.side() * v) * Z_UNITS).round() / Z_UNITS;
                    // Bound the change of grade at every half-unit edge
                    // between the last stone and the submerged apron.
                    let mut drop = z(79.) - z(79.5);
                    for v in half_steps(80., 88.) {
                        let next = z(v - 0.5) - z(v);
                        assert!(
                            (0. ..=0.13).contains(&next) && (next - drop).abs() <= 12. / Z_UNITS,
                            "{kind:?} at {u},{v}: {drop} to {next}"
                        );
                        drop = next;
                    }
                    assert_eq!(z(COAST_BOUNDS[3]), SHOAL_Z);
                }
            }
        }
    }

    #[test]
    fn tide_rounds_both_launch_shoulders_without_a_lip_or_a_shorter_crossing() {
        use super::super::Z_UNITS;
        let [left, right] = COAST_LAUNCH;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                let z = |u, v| (site.ground_height(u, site.side() * v) * Z_UNITS).round() / Z_UNITS;
                let waterline = |u| {
                    half_steps(72., COAST_BOUNDS[3])
                        .find(|&v| z(u, v) <= SEA_LEVEL)
                        .unwrap()
                };
                // Preserve the measured wet span on the actual half-unit lattice.
                let center = waterline(96.);
                assert_eq!(center, 92.5);
                let tongue = waterline(92.);
                assert!(tongue < waterline(90.) && tongue + 0.5 <= waterline(100.));
                for u in half_steps(94.5, 97.5) {
                    for v in half_steps(72., COAST_BOUNDS[3]) {
                        assert_eq!(z(u, v), z(96., v), "wheel track at {u},{v}");
                    }
                }
                for edge in [left, right] {
                    assert!(waterline(edge) <= center - 2.);
                }
                for u in half_steps(left, right) {
                    let mut drop = z(u, 71.5) - z(u, 72.);
                    for v in half_steps(72.5, COAST_BOUNDS[3]) {
                        let h = z(u, v);
                        let next = z(u, v - 0.5) - h;
                        assert!(
                            next >= 0. && (next - drop).abs() <= 4. / Z_UNITS,
                            "lip at {u},{v}"
                        );
                        drop = next;
                        if u > left {
                            assert!((h - z(u - 0.5, v)).abs() <= 0.03, "cant at {u},{v}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn both_mainland_beaches_open_at_the_shoal_and_keep_the_temple_dry() {
        let [west, near, east, far] = COAST_BOUNDS;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                let z = |u, v| site.ground_height(u, site.side() * v);
                for u in half_steps(west, east) {
                    assert!(z(u, near) > SEA_LEVEL, "{kind:?} wet edge {u},{near}");
                    if (64. ..=192.).contains(&u) {
                        assert_eq!(z(u, far), SHOAL_Z, "{kind:?} open edge {u},{far}");
                    } else {
                        assert!(z(u, far) >= SHOAL_Z);
                    }
                }
                for v in half_steps(near, far) {
                    for u in [west, east] {
                        assert!(z(u, v) > SEA_LEVEL, "{kind:?} wet edge {u},{v}");
                    }
                }
                // Reach the outer edge across a broad, gently graded lane.
                for u in half_steps(88., 105.) {
                    let mut last = BED;
                    for v in half_steps(0., far) {
                        let h = z(u, v);
                        assert!((h - last).abs() <= 0.055, "steep beach at {u},{v}");
                        if v <= 72. || (u - 96.).abs() <= 1.5 {
                            assert!((h - z(96., v)).abs() < 0.001, "cross slope at {u},{v}");
                        }
                        last = h;
                    }
                    assert!(z(u, far - 3.) < SEA_LEVEL);
                }
                for u in half_steps(112., 192.) {
                    for v in [14., 18., 24., 29., 30., 31., 38., 48., 56., 61.] {
                        assert!(z(u, v) > SEA_LEVEL, "channel at {u},{v}");
                    }
                }
                for v in half_steps(0., 48.) {
                    assert_eq!(z(122., v), BED, "pier grade at {v}");
                }
                let waterline = |u| {
                    half_steps(near, far)
                        .find(|&v| z(u, v) <= SEA_LEVEL)
                        .unwrap()
                };
                let line: Vec<_> = half_steps(88., 192.).map(waterline).collect();
                let low = line.iter().copied().fold(f32::INFINITY, f32::min);
                let high = line.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                assert!(high - low >= 5., "straight shoreline {low}..{high}");
            }
        }
    }

    #[test]
    fn west_apron_folds_around_a_shallow_inlet_outside_the_drive() {
        use super::super::Z_UNITS;
        for cut in [0, 64, 128, 192, 255] {
            for relief in [0, 128, 255] {
                let mut shape = [128; 8];
                shape[4] = relief;
                shape[5] = cut;
                let z = |x, y| {
                    let h = island(shape, ISLAND_U + x, ISLAND_V + y)[0];
                    (h * Z_UNITS).round() / Z_UNITS
                };
                // Follow one line across the bar, inlet and dry bank.
                assert!(z(-12.5, -22.) > SEA_LEVEL);
                assert!(z(-12.5, -18.5) < SEA_LEVEL);
                assert!(z(-12.5, -15.) > SEA_LEVEL);
                for y in half_steps(-26.5, -15.) {
                    let centre = z(0., y);
                    for x in [-6., -1.5, 1.5, 6.] {
                        assert_eq!(z(x, y), centre);
                    }
                    for x in half_steps(-15., -8.) {
                        let h = z(x, y);
                        if (h - SEA_LEVEL).abs() <= 0.16 {
                            let rise = (h - z(x - 0.5, y)).hypot(h - z(x, y - 0.5));
                            assert!(rise <= 0.2, "abrupt tide at {x},{y}: {rise}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn island_sand_crosses_the_visible_lip_and_fades_before_the_climb() {
        use super::super::{SAMPLES, cell_weights};

        for byte in [0, 64, 128, 192, 255] {
            for side in [-1., 1.] {
                let sample = |x, y| island([byte; 8], ISLAND_U + x, ISLAND_V + y);
                let paint = |x, y| {
                    let mut cell = [[0.; 5]; SAMPLES + 2];
                    cell[0] = sample(x, y);
                    cell[1] = sample(x + 0.5, y);
                    cell[SAMPLES] = sample(x, y + side * 0.5);
                    cell[SAMPLES + 1] = sample(x + 0.5, y + side * 0.5);
                    cell_weights(&cell, 0)
                };
                // Looking back towards the mainland from the dismount,
                // dry sand must be visible before the grade rolls away. The
                // grassy island turfs the climb, so its sand stops lower.
                // The grassy island turfs the climb, so its lane's sand shows
                // only where it meets the beach.
                let lip = if grassy_island([byte; 8]) { [-27., -22.] } else { [-11., -11.] };
                assert!(half_steps(lip[0], lip[1]).any(|y| paint(0., y)[3] > 170));
                let west = paint(-4., -7.)[3];
                let east = paint(4., -7.)[3];
                // The sandy island carries a drift up the west side; the
                // grassy one keeps turf beside the lane on both sides.
                if grassy_island([byte; 8]) {
                    assert!(west < 128 && east < 128, "{byte}: {west}, {east}");
                } else {
                    assert!(west > 128 && east < 128, "{byte}: {west}, {east}");
                }
                assert!(paint(4., -2.)[0] > 200);
                assert_eq!(paint(0., -31.5), [0, 0, 0, 255]);
                // Fine gravel breaks through the sand at the first
                // step off each shoulder. Boot wear misses the drive.
                for (u, v) in [(4., -15.), (-6.5, -13.)] {
                    assert!(paint(u, v)[1] > 48, "{byte} at {u},{v}");
                }
                assert_eq!(beach_wear(0., -11., 1., 1.), 0.);
            }
        }
    }

    #[test]
    fn larger_islands_keep_the_landing_and_raise_a_ridge_ringed_by_beaches() {
        use super::super::{SAMPLES, cell_weights};

        for byte in [0, 96, 255] {
            let with = |b3: u8| {
                let mut shape = [byte; 8];
                shape[3] = b3;
                shape
            };
            let sides: Vec<u8> = [0, 128, 255].map(|b| island_sides(with(b))).into();
            assert_eq!(sides, [2, 3, 4]);
            let small = with(0);
            for b3 in [128, 255] {
                let shape = with(b3);
                let ([west, east], far) = island_extent(shape);
                let z = |x: f32, y: f32| island(shape, ISLAND_U + x, ISLAND_V + y)[0];
                // The landing frame is the same ground on every size.
                for row in -64..=-6 {
                    for col in -32..=32 {
                        let (x, y) = (col as f32 * 0.5, row as f32 * 0.5);
                        let base = island(small, ISLAND_U + x, ISLAND_V + y)[0];
                        assert_eq!(z(x, y), base, "{byte}/{b3} landing at {x},{y}");
                    }
                }
                // Beaches all round: the outer margin lies under the sea.
                let top = far - ISLAND_V;
                let mut step = west;
                while step <= east {
                    assert!(z(step, top - 1.) < SEA_LEVEL, "{byte}/{b3} far shore {step}");
                    let y = -ISLAND_HALF + (step - west) / (east - west) * (top + ISLAND_HALF);
                    for x in [west + 1., east - 1.] {
                        assert!(z(x, y) < SEA_LEVEL, "{byte}/{b3} side shore {x},{y}");
                    }
                    step += 2.;
                }
                // A ridge beyond the lookout, with cliffs on its flanks.
                let (mut peak, mut cliff) = (f32::MIN, 0);
                for row in 2 * 34..(2. * top) as i32 {
                    for col in (2. * west) as i32..(2. * east) as i32 {
                        let (x, y) = (col as f32 * 0.5, row as f32 * 0.5);
                        peak = peak.max(z(x, y));
                        let sample = |x, y| island(shape, ISLAND_U + x, ISLAND_V + y);
                        let mut cell = [[0.; 5]; SAMPLES + 2];
                        cell[0] = sample(x, y);
                        cell[1] = sample(x + 0.5, y);
                        cell[SAMPLES] = sample(x, y + 0.5);
                        cell[SAMPLES + 1] = sample(x + 0.5, y + 0.5);
                        cliff += usize::from(cell_weights(&cell, 0)[2] > 200);
                    }
                }
                let lift = if b3 == 255 { 10. } else { 5. };
                assert!(peak > 2.5 + lift, "{byte}/{b3} ridge {peak}");
                assert!(cliff > 40, "{byte}/{b3} cliff cells {cliff}");
            }
        }
    }

    #[test]
    fn larger_islands_level_the_camp_and_grade_its_trail_on_the_patch_grid() {
        use pathfind::incursion::{CAMP_Z, camp_quads};
        for byte in [0, 77, 160, 255] {
            for b3 in [0, 128, 255] {
                let mut shape = [byte; 8];
                shape[3] = b3;
                let ([west, east], far) = island_extent(shape);
                // Both bounds and the far edge lie on the 32 wu grid.
                for edge in [west + ISLAND_U, east + ISLAND_U, far] {
                    assert_eq!(edge % 32., 0., "{byte}/{b3} edge {edge}");
                }
                let sides = island_sides(shape);
                assert_eq!(east - west, 32. * f32::from(sides));
                let z = |x: f32, y: f32| island(shape, ISLAND_U + x, ISLAND_V + y)[0];
                let [cx, cy] = CAMP_OFFSET;
                if sides == 2 {
                    // The 64 wu island has no ground at the camp.
                    assert!(cy - CAMP_HALF[1] > far - ISLAND_V);
                    continue;
                }
                // The two quads and a 1.5 unit margin lie exactly level.
                let [w, d] = CAMP_HALF;
                for i in -2 * (w + 1.5) as i32..=2 * (w + 1.5) as i32 {
                    for j in -2 * (d + 1.5) as i32..=2 * (d + 1.5) as i32 {
                        let (x, y) = (cx + 0.5 * i as f32, cy + 0.5 * j as f32);
                        assert_eq!(z(x, y), CAMP_Z, "{byte}/{b3} camp at {x},{y}");
                    }
                }
                let quads = camp_quads(1, 56).unwrap();
                let local = quads[0][0][0] - 224. - ISLAND_U;
                assert!(local > west && quads[1][1][0] - 224. - ISLAND_U < east);
                // The trail's centre line follows its graded heights.
                for pair in CAMP_TRAIL.windows(2) {
                    let ([a, b, za], [c, e, zc]) = (pair[0], pair[1]);
                    for n in 0..=8 {
                        let t = n as f32 / 8.;
                        let (x, y) = (a + t * (c - a), b + t * (e - b));
                        let want = za + t * (zc - za);
                        assert!((z(x, y) - want).abs() < 1e-4, "{byte}/{b3} trail at {x},{y}");
                        // Its full graded width stays clear of the sea.
                        let across = [e - b, a - c];
                        let norm = across[0].hypot(across[1]);
                        for w in [-1.5, 1.5] {
                            let (p, q) = (x + w * across[0] / norm, y + w * across[1] / norm);
                            let wet = format!("{byte}/{b3} wet trail at {p},{q}");
                            assert!(z(p, q) >= SEA_LEVEL + CAMP_DRY, "{wet}");
                        }
                    }
                }
                assert!(CAMP_Z >= SEA_LEVEL + CAMP_DRY);
            }
        }
    }

    #[test]
    fn grassy_island_turfs_the_high_ground_inside_a_shingle_rim() {
        use super::super::{SAMPLES, cell_weights};

        for byte in [0, 96, 160, 255] {
            let [sandy, grassy] = [0, 255].map(|b| {
                let mut shape = [byte; 8];
                shape[1] = b;
                shape
            });
            assert!(!grassy_island(sandy) && grassy_island(grassy));
            let paint = |shape, x: f32, y: f32| {
                let sample = |x, y| island(shape, ISLAND_U + x, ISLAND_V + y);
                let mut cell = [[0.; 5]; SAMPLES + 2];
                cell[0] = sample(x, y);
                cell[1] = sample(x + 0.5, y);
                cell[SAMPLES] = sample(x, y + 0.5);
                cell[SAMPLES + 1] = sample(x + 0.5, y + 0.5);
                (cell[0][0], cell_weights(&cell, 0))
            };
            let mut turf = [0u32; 2];
            let mut rim = [0u32; 2];
            let mut outcrop = [0u32; 2];
            for row in -60..60 {
                for col in -60..60 {
                    let (x, y) = (col as f32 * 0.5, row as f32 * 0.5);
                    let (z, a) = paint(sandy, x, y);
                    let (zg, b) = paint(grassy, x, y);
                    // Paint only: every height, lane and crossing stays put.
                    assert_eq!(z, zg, "{byte} at {x},{y}");
                    let height = z - SEA_LEVEL;
                    for (i, w) in [a, b].into_iter().enumerate() {
                        if (0.9..2.4).contains(&height) && x.abs() > 4. {
                            turf[i] += u32::from(w[0]);
                        }
                        if (0.45..0.85).contains(&height) {
                            rim[i] += u32::from(w[1]);
                        }
                        outcrop[i] += u32::from(w[2]);
                    }
                    // Turf up the climb: no streak of sand up the slope.
                    if x.abs() <= 3. && (-20. ..=-2.).contains(&y) {
                        assert!(b[3] < 40, "{byte}: sand streak at {x},{y}: {b:?}");
                    }
                }
            }
            assert!(10 * turf[1] > 12 * turf[0], "{byte}: turf {turf:?}");
            assert!(rim[1] > rim[0], "{byte}: rim {rim:?}");
            assert!(outcrop[1] > 0 && outcrop[1] * 10 > outcrop[0] * 9, "{byte}: {outcrop:?}");
            // No scuffed stripes up the turf: the grassy island's tyre wear
            // stays on the beach sand below the climb.
            let turf = [255, 0, 0, 0];
            let scuffed = |shape, y: f32| {
                (-16..=16).any(|i| {
                    let at = [ISLAND_U + i as f32 * 0.125, ISLAND_V + y, 2.];
                    tyre_wear(turf, Environment::Island, shape, at) != turf
                })
            };
            for y in [-14., -8., -4.] {
                assert!(!scuffed(grassy, y), "{byte}: stripe at {y}");
                assert!(scuffed(sandy, y), "{byte}: sandy wear at {y}");
            }
        }
    }

    #[test]
    fn island_shoulders_mix_shingle_and_grass_beside_the_sandy_drive() {
        for byte in [0, 64, 128, 192, 255] {
            let site = Layout::destination(
                2,
                Design {
                    kind: Kind::Shore,
                    environment: Some(Environment::Island),
                    shape: Some([byte; 8]),
                    ..Design::default()
                },
            );
            for x in [-5., 5.] {
                let mut low = 255;
                let mut high = 0;
                let mut grass = 0;
                // The grassy island has turf here; its shingle varies instead.
                let layer = if grassy_island([byte; 8]) { 1 } else { 3 };
                for y in half_steps(-22., -12.5) {
                    let paint = |u| bare_cell(&site, ISLAND_U + u, site.side() * (ISLAND_V + y));
                    let cell = paint(x);
                    let tuft = cell[0];
                    low = low.min(cell[layer]);
                    high = high.max(cell[layer]);
                    grass = grass.max(tuft);
                    if !grassy_island([byte; 8]) {
                        assert!(paint(0.)[3] > 170);
                    }
                }
                assert!(high - low > 45 && grass > 24, "flat shoulder {byte} at {x}: {low}..{high} grass {grass}");
            }
        }
    }

    #[test]
    fn both_beach_returns_face_a_clear_step_out_of_cover() {
        use pathfind::incursion::{beach_posts, blocks_walk, obscures_posts};

        for site in sites(Environment::Island) {
            let ground = site.ground().unwrap();
            let (items, _) = site.structures(&ground).unwrap();
            let hulls = || items.iter().flat_map(|i| &i.hulls);
            let side = site.side();
            let bank = Environment::Island.offset() * side as i32;
            let guards = beach_posts(site.index as u8, bank).unwrap();
            let foot = |[u, v]: [f32; 2]| {
                let x = site.x + ISLAND_U + u;
                let y = side * (ISLAND_V + v);
                let at = [(x / 32.).floor() as i32, (y / 32.).floor() as i32];
                let patch = ground.iter().find(|p| p.at == at).unwrap();
                let a = 2. * x.rem_euclid(32.);
                let b = 2. * y.rem_euclid(32.);
                let (i, j) = (a as usize, b as usize);
                // The four points lie on grid edges, so a single
                // interpolation gives the published triangle height.
                assert!(a.fract() == 0. || b.fract() == 0.);
                let z = mix(patch.z(i, j), patch.z(i + 1, j), a.fract());
                let z = mix(z, patch.z(i, j + 1), b.fract());
                assert!(z > SEA_LEVEL);
                [x, y, z]
            };
            for [start, end] in BEACH_PATHS {
                let mut spawn = foot(start);
                spawn[2] += 0.08;
                let peek = foot(end);
                assert!(hulls().all(|h| !blocks_walk(&h.planes, spawn, peek)));
                for guard in guards {
                    assert!(hulls().any(|h| obscures_posts(&h.planes, [guard, spawn])));
                    assert!(hulls().all(|h| !obscures_posts(&h.planes, [guard, peek])));
                }
            }
        }
    }

    #[test]
    fn the_four_remote_tiles_share_the_shoal_and_keep_their_landing_clear() {
        for site in sites(Environment::Island).take(2) {
            let patches = site.ground().unwrap();
            let shape = site.design.shape.unwrap();
            let sides = usize::from(island_sides(shape));
            let ([west, east], far) = island_extent(shape);
            assert_eq!(patches.len(), 48 + sides * sides);
            let mut corners = std::collections::BTreeMap::new();
            let mut tracks = [0; 2];
            for p in &patches {
                let [cx, cy] = p.at;
                if (-3..3).contains(&cy) {
                    if (cx * 32) as f32 == site.x + 96. {
                        let row = if site.side() > 0. { 2 } else { -3 };
                        if cy == row {
                            assert_eq!(p.materials[3], BEACH_SAND);
                            let r = if site.side() > 0. { 63 } else { 0 };
                            assert_eq!(p.weights[(r * 64 + 1) * 4 + 3], 255);
                        }
                        if cy == 0 {
                            assert_eq!(p.materials[3], "starter/forerunner_floor");
                        }
                    }
                    continue;
                }
                assert_eq!(p.materials[3], BEACH_SAND);
                // Check the published cells, including both sides of the
                // centre seam. A painter restricted to the mainland would
                // leave these identical to the bare four-corner samples.
                for (i, paint) in p.weights.chunks_exact(4).enumerate() {
                    let u = (cx * 32) as f32 - site.x + (i % 64) as f32 * 0.5;
                    let y = (cy * 32) as f32 + (i / 64) as f32 * 0.5;
                    let x = u + 0.25 - ISLAND_U;
                    let v = (y + 0.25) * site.side() - ISLAND_V;
                    if x.abs() >= 3. || v > 0. {
                        continue;
                    }
                    let base = bare_cell(&site, u, y);
                    if paint == base.as_slice() {
                        continue;
                    }
                    assert!(x.abs() < 2.5 && (-28. ..-3.).contains(&v));
                    assert_eq!(paint.iter().copied().map(u16::from).sum::<u16>(), 255);
                    assert!(paint[1] > base[1] && paint[2] == base[2]);
                    // The grassy island wears its tracks only on the narrow
                    // beach, through what sand and turf it has there.
                    let worn = if grassy_island(shape) {
                        (-28. ..-19.).contains(&v) && paint[1] - base[1] >= 40
                    } else {
                        (-22. ..-13.).contains(&v) && base[3] - paint[3] >= 55
                    };
                    if worn {
                        tracks[usize::from(x > 0.)] += 1;
                    }
                }
                for j in 0..=64 {
                    for i in 0..=64 {
                        let x = cx * 64 + i as i32 - (site.x * 2.) as i32;
                        let y = (cy * 64 + j as i32) * site.side() as i32;
                        let z = p.z(i, j);
                        if let Some(other) = corners.insert((x, y), z) {
                            assert_eq!(z, other, "remote seam at {x},{y}");
                        }
                        let v = y as f32 * 0.5;
                        if v == ISLAND_V - ISLAND_HALF {
                            assert_eq!(z, SHOAL_Z, "landing seam at {x},{y}");
                        } else if [west, east].contains(&(x as f32 * 0.5 - ISLAND_U)) || v == far {
                            assert!(
                                z < agent_proto::hot::island_bed(v),
                                "exposed rim at {x},{y}"
                            );
                        }
                    }
                }
            }
            assert!(tracks.iter().all(|n| *n >= 10), "missing wheel wear: {tracks:?}");
            assert_eq!(corners.len(), (64 * sides + 1).pow(2));
            let centre_v = ISLAND_V as i32;
            let height = |u: i32, v: i32| corners[&(2 * u, 2 * v)];
            for u in 122..=134 {
                let mut last = SHOAL_Z;
                for v in (2 * (centre_v - ISLAND_HALF as i32))..=(2 * (centre_v + 3)) {
                    let h = corners[&(2 * u, v)];
                    assert!(
                        (last..=last + 0.085).contains(&h),
                        "landing at {u},{}",
                        v as f32 / 2.
                    );
                    assert_eq!(h, corners[&(256, v)]);
                    last = h;
                }
                assert_eq!(last, 2.5);
            }
            for u in 126..=130 {
                for v in centre_v + 3..=centre_v + 11 {
                    assert_eq!(height(u, v), 2.5, "saddle below lookout at {u},{v}");
                }
            }
            for centre in [116, 140] {
                for u in centre - 2..=centre + 2 {
                    for v in centre_v - 6..=centre_v - 2 {
                        assert_eq!(height(u, v), 2.5, "prop footing {u},{v}");
                    }
                }
            }
            assert!(height(112, centre_v + 13) > height(142, centre_v + 13) + 2.);
            assert!(height(142, centre_v + 13) > 3.5);
            // The western shore is recessed beside the landing, while
            // the pointed eastern bar reaches back out into the water.
            assert!(height(111, centre_v - 17) < SEA_LEVEL);
            assert!(height(145, centre_v - 17) > SEA_LEVEL);
        }
        let mainland = sites(Environment::Seafront).next().unwrap();
        assert_eq!(mainland.ground().unwrap().len(), 48);
    }
}
