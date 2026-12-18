//! Ick plan brief bfe84520e83a, valley-landmarks, forerunner-architecture
//! and forerunner-terrain. Articles only. The signed station bank carries
//! the foot routes and the exact foundation of the selected native flight.

use super::{BED, ease, mix, value, window};
use crate::director::live::place::Environment;

// Keep the outbound and returning footpaths on the inside of the bend.
// The island pier needs a straight junction at 122. The other banks can
// turn sooner, just beyond their dismounts. All three settle back onto
// the common axis before the next portal, including on the last slot.
pub(super) fn bypass(kind: Environment, shape: [u8; 8], u: f32) -> f32 {
    let (start, width) = match kind {
        Environment::Gorge => (104., 8.),
        Environment::Island | Environment::Seafront => (124., 5.),
        Environment::Ridge => (112., 7.),
    };
    let apex = mix(start, 176., 0.44 + 0.12 * f32::from(shape[2]) / 255.);
    let reach = width + 3. * f32::from(shape[0]) / 255.;
    reach * window(u, start, apex, apex, 176.)
}

fn strip(x: f32, centre: f32, radius: f32, shoulder: f32) -> f32 {
    1. - ease(((x - centre).abs() - radius) / shoulder)
}

fn grade(v: f32, start: f32, end: f32, floor: f32) -> f32 {
    mix(BED, floor, ((v - start) / (end - start)).clamp(0., 1.))
}

// Station coordinates are mirrored once, before sampling. The other bank
// keeps its rim drive. Fade out at the gallery doors and under the pass.
pub(super) fn surface(
    kind: Environment,
    shape: [u8; 8],
    [u, v]: [f32; 2],
    noise: [f32; 3],
    mut original: [f32; 5],
) -> [f32; 5] {
    let profile = match kind {
        Environment::Gorge => gorge,
        Environment::Ridge => ridge,
        Environment::Island | Environment::Seafront => {
            return super::coast::surface(kind, shape, [u, v], noise, original);
        }
    };
    // Beyond the apron the drive bends away from the straight walking
    // route. Keep the final few steps from the return slopes on grade
    // until the station terrain takes over at v = 6.
    let footing = window(u, 140., 146., 162., 166.) * window(v, -3., -1., 6., 8.);
    original[0] = mix(original[0], BED, footing);
    if v <= 3. || !(56. ..196.).contains(&u) {
        return original;
    }
    let margin = 3. + 6. * (1. - ease((u - 65.) / 13.));
    let gallery = ease((u - 166.) / 9.) * (1. - ease((v - 16.) / 12.));
    let reach = window(u, 56., 68., 189., 196.) * ease((v - margin) / 3.) * (1. - gallery);
    if reach == 0. {
        return original;
    }
    let (_, floor, _) = pathfind::incursion::profile(kind.offset()).unwrap();
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let [stone, crag, peak] = noise;
    let [z, scree, gravel] = profile(u, v, floor, relief, cut, noise);

    // The cache doorstep opens onto the common road. Keep its entire
    // footprint, including the path around the east jamb, at road level.
    let cache = window(u, 131., 135., 146., 151.) * (1. - ease((v - 25.) / 8.));
    let z = mix(z, BED, cache);
    let scree = scree * (1. - cache);
    let paving = cache * window(v, 12., 16., 22., 25.);
    let grain = gravel + stone * 0.28 + crag * 0.18;
    let warm = 1. - ease((v + peak * 5. - 38.) / 22.);
    let target = [z, paving, scree, grain.max(scree - 0.25), warm];
    let mut surface = std::array::from_fn(|i| mix(original[i], target[i], reach));
    if kind == Environment::Gorge {
        let terrace = window(u, 130., 136., 160., 164.) * window(v, 38., 42., 53., 55.);
        surface[0] = mix(surface[0], floor, terrace);
        far_wall(&mut surface, u, v, relief, cut);
    } else if kind == Environment::Ridge {
        ridge_stone(&mut surface, u, v, relief, cut);
    }
    surface
}

// Break up the long mossy bands on the far face with the same warm rock
// as the cave. Work in the plane of the cliff: one horizontal grid cell
// can span several units of elevation. Keep the two layers continuous
// across patch edges, and leave the gully, crest outline and road alone.
fn ridge_stone(surface: &mut [f32; 5], u: f32, v: f32, relief: f32, cut: f32) {
    let z = surface[0];
    let face = window(u, 60., 74., 177., 192.) * ease((v - 74.) / 6.) * ease((z + 1.) / 7.);
    if face == 0. {
        return;
    }
    let shear = u + (0.25 + 0.32 * cut) * z;
    let seam = value(154, [shear / 16., z / 23., 3. * relief]);
    let flake = value(203, [(u - z * 0.33) / 5.5, z / 10., 4. * cut]);
    let weather = ease(0.55 + 0.97 * seam + 0.53 * flake);
    surface[4] = mix(surface[4], 0.14 + 0.83 * weather, face);
}

// On the outer wall, stack the lower bluff and the rim along separate
// fracture lines. Warp only the interior of this cut so its foot, skyline
// and both ends still meet the surrounding terrain at the same elevations.
fn far_wall(surface: &mut [f32; 5], u: f32, v: f32, relief: f32, cut: f32) {
    let face = window(u, 70., 79., 167., 179.) * window(v, 72., 75., 85., 92.)
        * ease((surface[0] + 2.) / 5.);
    if face == 0. {
        return;
    }
    let z = surface[0];
    let along = u + 0.22 * z;
    let joint = value(57, [along / 10., 2. * cut, relief]);
    let breakage = value(89, [(u - 0.13 * z) / 3.8, z / 8., cut]);
    let slip = 2.8 * joint + 0.85 * breakage;
    // Steep risers with different lengths of run separate patches of
    // gentler scree. Follow the same two contacts with the rock paint.
    let lower = z - (4. + slip + 0.085 * (u - 105.));
    let upper = z - (15. + relief * 5. - slip - 0.14 * (u - 128.));
    let bench = window(lower, -5., -2., -1., 2.)
        .max(window(upper, -6., -3., -1., 2.));
    let rib = window(lower, -2., 1., 2., 6.) + window(upper, -2., 1., 3., 9.);
    surface[0] += face * (slip + 1.65 * rib - 1.1 * bench);
    surface[3] = surface[3].max(0.25 * face);
    surface[4] = mix(surface[4], (0.22 + 0.6 * bench + 0.26 * breakage).clamp(0., 1.), face);
}

// Two cuts through the bluff lead to the same river terrace. The steeper
// descent at the east is under the separate raised return ramp.
fn gorge(u: f32, v: f32, floor: f32, relief: f32, cut: f32, noise: [f32; 3]) -> [f32; 3] {
    let [stone, crag, peak] = noise;
    let fault = u + 0.4 * v + crag * 6.;
    let bluff = window(v, 7., 16., 24. + 6. * stone, 40.);
    let spur = window(fault, 94., 108., 118. + 10. * cut, 140.);
    let mut z = grade(v, 6., 40., floor)
        + bluff * (4. + 3. * stone + spur * (9. + 11. * relief + 4. * peak));
    let west = strip(u, 88., 2.5, 6.);
    let east = strip(u, 128., 2.5, 5.);
    let exit = strip(u, 160., 3., 6.);
    z = mix(z, grade(v, 6., 44., floor), west);
    z = mix(z, grade(v, 6., 42., floor), east);
    z = mix(z, grade(v, 12., 44., floor), exit);

    // Keep both ends and both banks above the sheet at -5.5. Vary the
    // meander and pool width independently of the long walk on the lip.
    let bend = ((u - 70.) * 0.065 + cut * 3.).sin();
    // At the gravel bar the current swings towards the opposite wall.
    // Keep a pool beyond the wading shelf even on the narrowest bend.
    let bar = window(u, 74., 85., 107., 118.);
    let axis = mix(64. + 4. * bend + crag, 66.6 + 0.8 * bend + 0.3 * crag, bar);
    let width = 2. + 1.8 * relief + 1.5 * window(u, 93., 111., 120., 151.);
    let channel =
        window(u, 70., 82., 160., 172.) * window(v, 53., 57., 71., 75.) * strip(v, axis, width, 4.);
    // A longer, sloping bank below the high ramp opens onto a deep pool.
    // Start beyond the terrace so neither end of the ramp loses support.
    let inlet = window(v, 53., 63. + bend, (axis + width).clamp(65., 70.), 75.);
    let channel = mix(channel, inlet, window(u, 115., 125., 133., 146.));
    z = mix(z, -7.5 + 0.35 * stone, channel);

    // Ease down from the dry lip outside the flight. Curl the shoulders
    // downstream while leaving the centre at u=95 on a repeatable grade.
    // At v=60.5 the wheel line is ankle deep. The wading shelf continues
    // through v=64 before the bed falls into the main current.
    let curl = 0.65 * window(u, 80., 86., 87. + cut, 95.)
        + 0.5 * window(u, 95., 102. + relief, 104., 113.);
    let fall = ease((v - 51.5 - curl) / 11.);
    let shelf = bar * window(v, 49., 51.5, 64., 67.5);
    z = mix(z, mix(floor, -5.765625, fall), shelf);
    let far = ease((v - 71. + 3. * crag) / 9.);
    let notch = window(fault, 114., 123. + 12. * cut, 146., 161.);
    z += far * (20. + 12. * peak + 6. * stone)
        + ease((v - 79. + stone * 4.) / 10.) * (1. - notch) * (31. + 19. * relief);
    let cliff = (bluff * (1. - west.max(east).max(exit))).max(far);
    let gravel = channel.max(shelf * fall);
    [z, cliff, (gravel * 1.4 - 0.23).max(0.18 * bluff)]
}

// A fault separates the two tall faces. The low passage crosses their
// shoulder and doubles back onto an exposed shelf above the divide.
fn ridge(u: f32, v: f32, floor: f32, relief: f32, cut: f32, noise: [f32; 3]) -> [f32; 3] {
    let [stone, crag, peak] = noise;
    let fault = u + (v - 36.) * (cut - 0.5) + 2.5 * crag;
    let west = window(fault, 85., 97., 105., 118.) * window(v, 24., 34., 39., 47.);
    let east = window(fault, 121., 132., 142., 154.) * window(v, 27., 35., 39., 47.);
    let spur = west.max(east * 0.8);
    let wall = spur * (15. + relief * 15. + peak * 5. + stone * 4.);
    let mut z = grade(v, 22., 48., floor) + wall;
    z = mix(z, grade(v, 22., 42., floor), strip(u, 82., 3., 6.));
    z = mix(z, grade(v, 22., 48., floor), strip(u, 120., 3., 5.));
    z = mix(z, grade(v, 12., 28., floor), strip(u, 156., 3., 6.));

    let gulf = window(v, 67., 74., 77., 89.);
    let ledge = ease((v - 77. - 3. * stone) / 10.);
    let saddle = window(fault, 96., 109., 121. + 15. * cut, 152.);
    z += gulf * (-12. + 2. * stone)
        + ledge * (16. + 8. * peak + (1. - saddle) * (18. + relief * 25.));
    // Grass gives way to loose earth under the overhanging beds.
    // Follow the path through the opening, leaving its grade alone.
    let shade = window(u + stone, 81., 89., 105., 114.)
        * window(v + crag, 8., 14., 28., 34.);
    let tread = strip(v + 0.46 * stone, 22., 1.1, 2.4);
    let gravel = -0.3 + gulf * 0.7 + shade * (0.63 + 0.4 * tread + 0.18 * crag);
    [z, spur.max(ledge), gravel]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Layout, Side};
    use pathfind::incursion;

    fn layouts(kind: Environment) -> impl Iterator<Item = Layout> {
        [Side::North, Side::South]
            .into_iter()
            .flat_map(move |side| {
                [0, 255].map(|byte| {
                    Layout::destination(
                        1,
                        Design {
                            environment: Some(kind),
                            side,
                            shape: Some([byte; 8]),
                            ..Design::default()
                        },
                    )
                })
            })
    }

    #[test]
    fn ridge_stone_changes_only_the_exposed_material_above_the_gully() {
        for shape in [0., 0.5, 1.] {
            let mut beds = [0; 2];
            for u in 76..172 {
                for z in [8., 14., 22., 31., 42.] {
                    let mut sample = [z, 0., 1., 0.63, 0.];
                    let before = sample;
                    ridge_stone(&mut sample, u as f32, 72., shape, shape);
                    assert_eq!(sample, before);
                    ridge_stone(&mut sample, u as f32, 86., shape, shape);
                    assert_eq!(&sample[..4], &before[..4]);
                    assert!((0. ..=1.).contains(&sample[4]));
                    beds[0] += usize::from(sample[4] < 0.35);
                    beds[1] += usize::from(sample[4] > 0.75);
                }
            }
            assert!(beds.iter().all(|n| *n > 20), "{shape}: {beds:?}");
        }
    }

    #[test]
    fn ground_meets_footpaths_and_stays_below_the_decks() {
        for kind in [Environment::Gorge, Environment::Island, Environment::Seafront, Environment::Ridge] {
            for site in layouts(kind) {
                let offset = kind.offset() * site.side() as i32;
                let (turn, floor, _) = incursion::profile(offset).unwrap();
                let route = incursion::environment::route(1, offset).unwrap();
                let check = |line: &[[f32; 3]], elevated: bool| {
                    for pair in line.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) * 2.).ceil() as usize;
                        for k in 0..=steps {
                            let t = k as f32 / steps as f32;
                            let [x, y, z] = std::array::from_fn(|i| mix(a[i], b[i], t));
                            let h = site.ground_height(x - site.x, y);
                            assert!(
                                h <= z + 0.06 && (elevated || h >= z - 0.06),
                                "{kind:?} at {x},{y} height {h} under {z}"
                            );
                        }
                    }
                };
                let toe = route.outbound.len() - 3;
                check(&route.outbound[..=toe], false);
                check(&route.outbound[toe..], true);
                check(&route.back, true);
                check(&route.intel, false);
                // The pier spans the channel. The site validator checks
                // both tracks against its actual hull above the sea bed.
                check(&route.drive, kind.is_coast());

                // Every vertex touched by the strip, including its seams.
                for i in 0..=120 {
                    for j in -2..=2 {
                        assert_eq!(
                            site.ground_height(
                                turn + i as f32 * 0.5,
                                offset as f32 + j as f32 * 0.5
                            ),
                            floor
                        );
                    }
                }
                let [x, y, _] = route.outbound[0];
                for i in -5..=5 {
                    for j in -5..=5 {
                        let h = site.ground_height(x - site.x + i as f32, y + j as f32);
                        assert!((h - BED).abs() < 0.001);
                    }
                }
                for v in 0..=25 {
                    for u in 140..=145 {
                        let h = site.ground_height(u as f32, site.side() * v as f32);
                        assert!((h - BED).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn gorge_rock_beds_leave_water_and_section_boundaries_in_place() {
        for cut in [0., 0.5, 1.] {
            let mut beds = [0; 2];
            for u in [70., 95., 116., 132., 156., 179.] {
                for v in [63., 72., 80., 92.] {
                    for z in -8..=32 {
                        let before = [z as f32, 0., 1., 0.8, 0.];
                        let mut sample = before;
                        far_wall(&mut sample, u, v, 1. - cut, cut);
                        if z <= -2 || u == 70. || u == 179. || v != 80. {
                            assert_eq!(sample, before);
                        } else {
                            assert!(sample[0] > -5.5);
                            assert_eq!(sample[1..4], before[1..4]);
                            assert!((0. ..=1.).contains(&sample[4]));
                            beds[usize::from(sample[4] >= 0.5)] += 1;
                        }
                    }
                }
            }
            assert!(beds.iter().all(|&count| count > 10));
        }
    }

    #[test]
    fn gorge_gravel_bar_keeps_the_wheels_and_waders_above_the_deep_current() {
        use super::super::Z_UNITS;
        use crate::director::live::place::Exit;

        for side in [Side::North, Side::South] {
            for (relief, cut) in [(0, 0), (0, 255), (255, 0), (255, 255), (128, 128)] {
                let mut shape = [relief; 8];
                shape[5] = cut;
                let site = Layout::destination(
                    2,
                    Design {
                        environment: Some(Environment::Gorge),
                        side,
                        shape: Some(shape),
                        exit: Exit::Pass,
                        ..Design::default()
                    },
                );
                let z = |u, v| (site.ground_height(u, site.side() * v) * Z_UNITS).round() / Z_UNITS;
                // Include the shoulders of both tracks. Bound the slope
                // on either diagonal of the quantised half-unit cells.
                for i in 170..214 {
                    let u = i as f32 * 0.5;
                    assert_eq!(z(u, 51.5), -4.);
                    assert!((-5.65..-5.5).contains(&z(u, 60.5)));
                    assert!((-5.8..-5.74).contains(&z(u, 62.5)));
                    for j in 103..128 {
                        let v = j as f32 * 0.5;
                        let (a, b) = (z(u, v), z(u + 0.5, v));
                        let (c, d) = (z(u, v + 0.5), z(u + 0.5, v + 0.5));
                        let along = (b - a).abs().max((d - c).abs());
                        let down = (c - a).abs().max((d - b).abs());
                        assert!(
                            c <= a && d <= b && 2. * along.hypot(down) < 15f32.to_radians().tan(),
                            "bar grade at {u},{v} on {side:?} {relief}/{cut}"
                        );
                    }
                }
                assert!(z(95., 58.5) > -5.3);
                assert_eq!(z(95., 60.5), -5.611328125);
                assert!(z(87., 60.) > -5.5 && z(95., 60.) < -5.5);
                assert!(z(95., 67.5) < -7.);
                // Below the high ramp a second, longer bank still dips
                // into a pool rather than repeating the shallow shelf.
                assert_eq!(z(128., 53.), -4.);
                assert!(z(128., 64.) < -7.);
                for j in 106..128 {
                    let v = j as f32 * 0.5;
                    assert!((z(128., v) - z(128., v + 0.5)).abs() < 0.38);
                }
            }
        }
    }

    #[test]
    fn water_fills_the_cut_and_all_four_edges_end_on_dry_land() {
        let (left, right, near, far, level) = (70, 172, 53, 75, -5.5);
        for site in layouts(Environment::Gorge) {
            let height = |u, v| site.ground_height(u, site.side() * v);
            for i in 2 * left..=2 * right {
                let u = i as f32 * 0.5;
                assert!(height(u, near as f32) > level && height(u, far as f32) > level);
            }
            for i in 2 * near..=2 * far {
                let v = i as f32 * 0.5;
                assert!(height(left as f32, v) > level && height(right as f32, v) > level);
            }
            assert!((near..far).any(|v| height(100., v as f32) < level - 1.));
        }
    }
}
