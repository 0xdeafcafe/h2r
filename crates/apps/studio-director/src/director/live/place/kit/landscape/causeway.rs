//! Studio brief bfe84520e83a, articles forerunner-terrain and
//! valley-landmarks only. A peninsula keeps the island's landmass and
//! joins it to the mainland with a tombolo: a low spit of sand that bends
//! in an S, swells and narrows, and shelves gently into the sea on both
//! sides. Stone gathers in a few clusters along the waterline, with long
//! open stretches of sand between them.
use super::{Kit, Layout, Stream, loft, shard, site, templates};
use crate::director::live::place::ground::causeway_sections;
use agent_proto::hot::SEA_LEVEL;

/// The crown stands this far above the sea.
const CROWN: f32 = SEA_LEVEL + 0.35;
/// Units of run per unit of fall down each side of the spit.
const RUN: f32 = 4.;

pub(super) fn dress(layout: &Layout, kit: &mut Kit) -> Result<(), String> {
    let shape = layout.design.shape.ok_or("causeway needs a terrain shape")?;
    let side = layout.side();
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let sections: Vec<([f32; 2], f32)> = causeway_sections(shape)
        .into_iter()
        .map(|([u, v], half)| ([layout.x + u, side * v], half))
        .collect();
    let spit = site::causeway(&sections, CROWN, RUN)?;
    if spit.len() > site::MAX_HULLS {
        return Err("causeway has more slices than one batch holds".into());
    }
    kit.items.push(site::Instance { id: format!("{}.causeway:0", kit.prefix), hulls: spit });

    // The shelving side at lateral offset `o` past a crown of half width `half`.
    let flank = |o: f32, half: f32| CROWN - (o.abs() - half).max(0.) / RUN;
    let mut rng = Stream::new(u32::from_le_bytes([shape[0], shape[1], shape[2], shape[3]]));
    let mut stones = Vec::new();
    // Five clusters of three to six stones at the waterline, each on one
    // side, in the middle stretch clear of both joins.
    let last = sections.len() - 1;
    for cluster in 0..5 {
        let at = 0.12 + 0.76 * (cluster as f32 + rng.range(0.15, 0.85)) / 5.;
        let i = ((at * last as f32) as usize).min(last - 1);
        let f = at * last as f32 - i as f32;
        let ([a, b], [c, d]) = (sections[i].0, sections[i + 1].0);
        let centre = [a + f * (c - a), b + f * (d - b)];
        let half = sections[i].1 + f * (sections[i + 1].1 - sections[i].1);
        let length = (c - a).hypot(d - b);
        let t = [(c - a) / length, (d - b) / length];
        let n = [t[1], -t[0]];
        let lean = if rng.unit() < 0.5 { 1. } else { -1. };
        let count = 3 + (rng.unit() * 4.) as usize;
        for k in 0..count {
            let width = if k == 0 { rng.range(0.9, 1.6) } else { rng.range(0.35, 0.9) };
            let height = width * rng.range(0.9, 1.4);
            let reach = 1.31 * width;
            // Around the waterline, never onto the crown.
            let o = lean * (half + reach + 0.3 + rng.range(0., 1.8));
            let s = rng.range(-3., 3.);
            let at = [centre[0] + t[0] * s + n[0] * o, centre[1] + t[1] * s + n[1] * o, flank(o, half)];
            let mut rings = shard(&mut rng, width, height);
            // As bury_toe does on terrain: translate the whole base ring
            // below the lowest flank under the footprint.
            let floor = flank(o.abs() + reach, half) - at[2];
            let highest = rings[0].iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
            let drop = (highest - floor + 0.1).max(0.);
            for p in &mut rings[0] {
                p[2] -= drop;
            }
            let mat = if at[2] + 0.5 * height > SEA_LEVEL + 0.3 { &warm } else { &wet };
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
