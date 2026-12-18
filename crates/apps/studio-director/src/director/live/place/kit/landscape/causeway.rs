//! Studio brief bfe84520e83a, articles forerunner-terrain and
//! valley-landmarks only. A peninsula keeps the island's landmass and
//! joins it to the mainland with a low spit of sand along the crossing.
//! Wet stone armours both flanks in clumps, back from the sand crown.
use super::{Kit, Layout, Stream, loft, shard, site, templates};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL};

/// The crown stands this far above the sea.
pub(in crate::director::live::place) const CROWN: f32 = SEA_LEVEL + 0.35;
/// Half the level crown. A Warthog's sweep needs 1.5 either side.
pub(in crate::director::live::place) const HALF: f32 = 4.;
const FLANK: f32 = 1.5;
/// The crown runs on past both joins, over the wet sand at each end.
const OVER: f32 = 4.;

pub(super) fn dress(layout: &Layout, kit: &mut Kit) -> Result<(), String> {
    let shape = layout.design.shape.ok_or("causeway needs a terrain shape")?;
    let side = layout.side();
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let mut spit = site::causeway(layout.x, side, CROWN, HALF, OVER)?;
    // Sand on the crown and the end ramps, wet stone down both flanks.
    for face in &mut spit.faces {
        let [p, q, r] = [face.ring[0], face.ring[1], face.ring[2]];
        let a: [f32; 3] = std::array::from_fn(|i| q[i] - p[i]);
        let b: [f32; 3] = std::array::from_fn(|i| r[i] - p[i]);
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        if n[2] < 0.9 * n[0].hypot(n[1]).hypot(n[2]) {
            face.material = wet.clone();
        }
    }
    kit.items.push(site::Instance { id: format!("{}.causeway:0", kit.prefix), hulls: vec![spit] });

    let a = [layout.x + 96., side * COAST_BOUNDS[3]];
    let b = [layout.x + ISLAND_U, side * (ISLAND_V - ISLAND_HALF)];
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    let t = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    let n = [t[1], -t[0]];
    // The flank under lateral offset `o` from the centre line.
    let flank = |o: f32| CROWN - (o.abs() - HALF).max(0.) / FLANK;
    let mut rng = Stream::new(u32::from_le_bytes([shape[0], shape[1], shape[2], shape[3]]));
    let mut stones = Vec::new();
    // Sixteen clumps of two, alternating flanks, clear of both joins.
    for i in 0..16 {
        let lean = if i % 2 == 0 { 1. } else { -1. };
        let s = 12. + (length - 24.) * (i as f32 + 0.5) / 16. + rng.range(-4., 4.);
        let mut step = 0.;
        for big in [true, false] {
            let width = if big { rng.range(0.9, 1.5) } else { rng.range(0.5, 0.85) };
            let height = width * rng.range(1.1, 1.6);
            let reach = 1.31 * width;
            let o = lean * (HALF + 0.4 + 0.5 * width + rng.range(0., 0.6));
            let along = s + step;
            step = lean * rng.range(1.2, 2.) * if rng.unit() < 0.5 { 1. } else { -1. };
            let at = [a[0] + t[0] * along + n[0] * o, a[1] + t[1] * along + n[1] * o, flank(o)];
            let mut rings = shard(&mut rng, width, height);
            // As bury_toe does on terrain: translate the whole base ring
            // below the lowest flank under the footprint.
            let floor = flank(o.abs() + reach) - at[2];
            let highest = rings[0].iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
            let drop = (highest - floor + 0.1).max(0.);
            for p in &mut rings[0] {
                p[2] -= drop;
            }
            let mat = if at[2] + 0.5 * height > SEA_LEVEL + 0.4 { &warm } else { &wet };
            stones.push(loft(at, rings, mat));
        }
    }
    for (k, chunk) in stones.chunks(site::MAX_HULLS).enumerate() {
        kit.items.push(site::Instance {
            id: format!("{}.causeway_stones:{k}", kit.prefix),
            hulls: chunk.to_vec(),
        });
    }
    Ok(())
}
