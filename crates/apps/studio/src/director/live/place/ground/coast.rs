//! Studio plan brief bfe84520e83a, valley-landmarks, forerunner-architecture
//! and forerunner-terrain (articles only). Positive v points out to sea.
//! The pier spans a cut. The land beyond it either stands alone or joins
//! a long beach rising into a headland behind the temple.
use super::{BED, ease, mix, window};
use crate::director::live::place::Environment;
use agent_proto::hot::{COAST_BOUNDS, SEA_LEVEL};

pub(super) fn surface(
    kind: Environment,
    shape: [u8; 8],
    [u, v]: [f32; 2],
    [stone, crag, peak]: [f32; 3],
    original: [f32; 5],
) -> [f32; 5] {
    let [west, near, east, far] = COAST_BOUNDS;
    if v <= 3. || u <= west || u >= east + 8. {
        return original;
    }
    // Leave the fork, kiosk, and both doors on the connecting bend seated.
    // The sea reaches round the back of the last abutment, clear of the road.
    let apron = 15. * (1. - ease((u - 68.) / 14.)) + 15. * ease((u - 158.) / 16.);
    let reach = window(u, west, west + 24., east - 5., east + 8.) * ease((v - 3. - apron) / 5.);
    if reach == 0. {
        return original;
    }

    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let island = kind == Environment::Island;
    // The exposed west point has a broken, tall face above a deeper inlet.
    // Across the bay the sky drops into a notch behind the return bridge.
    let point = window(u + 6. * crag, west, west + 13., 77. + cut * 9., 111.);
    let point_foot = window(u, west, west + 4., west + 13., 90.) * point;
    let cove = window(u, 75., 91., 101. + 5. * cut, 116.);
    let break_line = (stone * 4. + peak * 2. + crag * 3.).clamp(-5., 5.);
    let strand = near + 1. + cove * (2. + crag) + 10. * ease((u - 158.) / 16.);
    let strand = strand + (3. + break_line * 0.6) * window(u, 76., 84., 88., 98.);
    // Two projecting tongues pinch the mouth of the cove. Keep the
    // small-scale irregularities off the deck and the navigable channel.
    let west_spit = window(v + break_line, 24., 37., 42., 56.);
    let east_spit = window(v + break_line, 57., 69., 75., 93.);
    let w = west + 5. + 13. * west_spit + break_line;
    let e = if island {
        // Keep the channel open past the end of the temple footing.
        east - 5. + (break_line - 2. * east_spit).clamp(-2., 2.)
    } else {
        east - 8. - 10. * east_spit + break_line
    };
    let wet = window(u, w, w + 19., e, east) * ease((v - strand) / (4. + 0.7 * stone));
    let depth = SEA_LEVEL - 3.5 + 0.5 * stone + 0.4 * peak - 2. * cove;
    let mut z = mix(BED, depth, wet);
    let far_bank = ease(1. - (far - v) / (12. - break_line));
    let spur = window(u + 4. * peak, 115., 134., 146. + 9. * cut, 181.);
    let bluff = far_bank * (point + if island { 0.68 * spur } else { 0. });
    z = mix(z, 2. + 1.2 * stone + 2. * far_bank, far_bank);
    z += (bluff + point_foot) * (12. + 20. * relief + 4. * peak);

    // A fractured ridge runs out from the western bluff on the island
    // side. The mainland has a low shingle bar instead. Both taper away
    // before the route round the tower and leave deep water in the cove.
    let tooth = |x: f32, y: f32, a: f32, b: f32| {
        let t = (v - y) / b;
        let s = (u - x + 0.48 * (v - y) + 0.55 * break_line) / a;
        ease((1. - s.hypot(t) + 0.12 * stone) * 1.22)
    };
    let reef = tooth(85., 47., 11., 16.).max(0.75 * tooth(81., 62., 7., 8.));
    if island {
        z += reef * (15. + 7. * relief + 3. * stone);
    } else {
        let bar = tooth(85., 29., 12., 22.).max(tooth(85., 44., 9., 15.));
        z = mix(z, 1.2 + 0.8 * stone, bar);
    }

    // From the sea-facing return, the mainland beach sweeps away from
    // the pier. The raised cape is beyond both the temple and its ramp.
    let mut cape = 0.;
    let mut beach = 0.;
    if !island {
        let shore = 131. + 0.32 * (v - 25.) + 4. * cut + break_line;
        let inland = ease((u - shore.max(131.)) / 16.);
        beach = inland * ease((v - near) / 10.);
        let sand = 0.85 + 2.2 * inland + 0.9 * stone + 0.6 * crag;
        z = mix(z, sand, beach);
        let edge = u + (v - 70.) * (0.25 + 0.3 * cut) + 4. * crag;
        cape = window(edge, 143., 165., 179. + 9. * cut, 208.) * ease((v - 70.) / 10.);
        z += cape * (11. + 15. * relief + 4. * peak);
    }

    // Only the real drive slab crosses the water at v=18..24. Behind
    // that channel three different footprints carry the arrivals, the
    // dismount, and the walk from the end of the pier onto the island.
    let posts = window(u, 110., 112., 132., 133.5) * window(v, 24., 29., 31., 35.);
    let quay = window(u, 113., 117., 127., 131.) * window(v, 27., 33., 43., 47.);
    let neck = window(u, 116., 119., 125., 128.) * window(v, 27., 31., 51., 56.);
    // The inner strand runs level from the intel aisle at v=48 through
    // both storeys. The east tip falls away before the far abutment.
    let inner = 40. + break_line + 2. * cut;
    let outer = (66. + break_line + 2. * cut).clamp(63., 71.);
    let shelf =
        window(u, 106. + break_line, 119., 192., 196.) * window(v, inner.min(45.), 47., 61., outer);
    let land = posts.max(quay).max(neck).max(shelf);
    let cache = window(u, 133.5, 135., 146., 151.) * (1. - ease((v - 25.) / 8.));
    z = mix(z, BED, land.max(cache));

    // Gravel at the wash line, weathered stone on exposed faces and
    // grass on the dry shoulders. Avoid a uniform band around the bay.
    let skerry = if island { reef } else { 0. };
    let rock = point_foot.max(bluff).max(cape).max(skerry).clamp(0., 1.);
    let paving = cache * window(v, 12., 16., 22., 25.);
    let dry = ease((z - SEA_LEVEL - 0.6 + 0.45 * stone) / 2.7);
    let gravel = 0.34 + 0.27 * stone + 0.11 * peak - dry * (0.53 + 0.17 * land + 0.07 * beach);
    let warm = (1. - rock) * (1. - ease((v - far + 12.) / 10.));
    let target = [z, paving, rock, gravel.max(rock - 0.25), warm];
    std::array::from_fn(|i| mix(original[i], target[i], reach))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};

    fn coasts(kind: Environment) -> impl Iterator<Item = Layout> {
        [Side::North, Side::South]
            .into_iter()
            .flat_map(move |side| {
                [
                    (1, Exit::Tunnel, Scale::Compact, Approach::Split, 0),
                    (2, Exit::Pass, Scale::Wide, Approach::Switchback, 255),
                    (4, Exit::Tunnel, Scale::Wide, Approach::Switchback, 128),
                ]
                .map(|(index, exit, scale, approach, byte)| {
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
            })
    }

    fn half_steps(a: f32, b: f32) -> impl Iterator<Item = f32> {
        ((2. * a) as i32..=(2. * b) as i32).map(|i| i as f32 * 0.5)
    }

    #[test]
    fn both_coasts_end_on_land_and_the_pier_spans_the_cut() {
        let [west, near, east, far] = COAST_BOUNDS;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in coasts(kind) {
                let z = |u, v| site.ground_height(u, site.side() * v);
                for u in half_steps(west, east) {
                    for v in [near, far] {
                        assert!(z(u, v) > SEA_LEVEL, "{kind:?} wet edge {u},{v}");
                    }
                }
                for v in half_steps(near, far) {
                    for u in [west, east] {
                        assert!(z(u, v) > SEA_LEVEL, "{kind:?} wet edge {u},{v}");
                    }
                }
                assert!(z(92., 73.) < SEA_LEVEL - 1.);
                assert!(z(92., -73.) > SEA_LEVEL);
                for u in half_steps(116., 128.) {
                    for v in half_steps(18., 24.) {
                        assert!(z(u, v) < SEA_LEVEL, "{kind:?} land under the pier {u},{v}");
                    }
                }
                for u in half_steps(112., 132.) {
                    for v in half_steps(29., 31.) {
                        assert_eq!(z(u, v), BED, "{kind:?} arrival {u},{v}");
                    }
                }
                for u in half_steps(168., 192.) {
                    for v in half_steps(48., 61.) {
                        assert_eq!(z(u, v), BED, "{kind:?} temple {u},{v}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_island_has_a_closed_water_channel_around_the_temple() {
        // Follow a closed chain of half-unit grid edges. A path on the
        // heightfield alone cannot reach land across this channel.
        let ring = [
            (98., 22.),
            // The landing extends through 132. Trace the trench between
            // it and the supply pad, which starts at 135.
            (133.5, 22.),
            (133.5, 36.),
            (197., 36.),
            (197., 72.),
            (98., 72.),
            (98., 22.),
        ];
        for site in coasts(Environment::Island) {
            for pair in ring.windows(2) {
                let [(x, y), (a, b)] = [pair[0], pair[1]];
                for u in half_steps(f32::min(x, a), f32::max(x, a)) {
                    for v in half_steps(f32::min(y, b), f32::max(y, b)) {
                        assert!(
                            site.ground_height(u, site.side() * v) < SEA_LEVEL,
                            "land bridge at {u},{v}"
                        );
                    }
                }
            }
        }
        for site in coasts(Environment::Seafront) {
            for u in half_steps(168., 172.) {
                for v in half_steps(12., 56.) {
                    assert!(
                        site.ground_height(u, site.side() * v) > SEA_LEVEL,
                        "broken beach at {u},{v}"
                    );
                }
            }
            assert!(site.ground_height(170., site.side() * 81.) > BED + 4.);
        }
    }
}
