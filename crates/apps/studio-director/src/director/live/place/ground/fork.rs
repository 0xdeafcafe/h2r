//! A high rim outside the yard and a wash on the dispatch side. Both are
//! cut into one heightfield. All design coordinates are local to the slot.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! (valley-landmarks, forerunner-buried-works,
//! human-expeditions, encounters-in-section), no approved cards.

use super::{Approach, BED, Layout, Point, Scale, ease, window};

pub(in crate::director::live::place) const CROSSING: f32 = 52.;

fn unit(byte: u8) -> f32 {
    f32::from(byte) / 255.
}

impl Layout {
    pub(super) fn fork_line(&self, u: f32, alternative: bool, shape: [u8; 8]) -> Point {
        let [span, bend, timing, elevation, ..] = shape;
        let switchback = self.design.approach == Approach::Switchback;
        let late = unit(timing);
        let start = 10. + 6. * late;
        let bend = unit(bend);
        // Two overlapping turns into the saddle. Late departures carry
        // farther around the far bank on the way back into the yard.
        let (v, dz) = if alternative != switchback {
            let radius = 23.5 + 8.5 * unit(span);
            let first = window(u, start, 32., CROSSING, 76.);
            let second = window(u, start + 5., 40., 55. + 5. * late, 88.);
            let rise = 1.6 + 1.2 * unit(elevation);
            // Hold the rim outside the compact rock shoulder until the
            // dismount. Only the return changes, never the crossing at 52.
            let arc = if self.design.scale == Scale::Compact && u > CROSSING {
                1. - ease((u - 68.) / 24.)
            } else {
                0.4 * first + 0.6 * second
            };
            (-radius * arc, rise * window(u, 22., 40., CROSSING, 72.))
        } else {
            // Recover from the low cut before the lane inlays. The near
            // elbow turns short of the weigh booth and its awning.
            let elbow = window(u, start, 27. + 6. * late, CROSSING, 62.);
            let sweep = window(u, 21. + 3. * late, 40., CROSSING, 78.);
            let offset = if switchback { 5. } else { 1. };
            let depth = 0.65 + 0.95 * unit(elevation);
            (
                (1. + 4. * bend) * elbow + offset * sweep,
                -depth * window(u, 22., 40., CROSSING, 65.),
            )
        };
        [self.x + u, self.side() * v, BED + dz]
    }
}

// Stagger the skyline breaks on opposite banks. The caller fades both the
// displacement and the relief to the common profile before either seam.
pub(super) fn skyline(shape: [u8; 8], v: f32, along: f32, height: f32) -> f32 {
    let cut = 53. + 81. * unit(shape[5]);
    let axis = if v > 0. { cut } else { 188. - cut };
    let notch = window(along - axis, -31., -7., 4., 23.);
    let fin = window(along - axis, 5., 26., 39., 68.);
    let relief = unit(shape[4]);
    (height * (0.62 + 0.43 * relief) + fin * (5. + 13. * relief)).min(43.) * (1. - 0.73 * notch)
}

/// Lift a spine between the two roadbeds, then open a walk through its
/// flank. A linear ramp leaves three units level at each landing. For
/// every byte combination the shortest run is 25.5 - 6, the most rise 4.4.
pub(super) fn median(
    shape: [u8; 8],
    u: f32,
    y: f32,
    a: Point,
    b: Point,
    stone: f32,
    floor: &mut f32,
) -> (f32, f32) {
    let [_, left, za] = a;
    let [_, right, zb] = b;
    let span = (right - left).abs();
    if span < 8. || y < left.min(right) || y > left.max(right) {
        return (0., 0.);
    }
    let run = (y - left).abs();
    let dist = run.min(span - run);
    // Keep the high bank behind the gallery lining through the bend.
    // Either waypoint line can be the rim. Restore the normal shoulder
    // before the crossing blend begins, leaving the wash unchanged.
    let setback = if shape[7] >= 170 {
        3. * window(u, 28., 32., 42., CROSSING - 4.)
    } else {
        0.
    };
    let rim = if za > zb { run } else { span - run };
    let spine = window(u, 26., 40., 55., 64.) * ease((dist.min(rim - setback) - 4.5) / 4.);
    let crown = BED + 5. + 4. * unit(shape[4]) + 0.85 * stone;
    *floor += (crown - *floor) * spine;
    let mut crossing = 0.;
    if shape[6] >= 128 && (u - CROSSING).abs() < 4. {
        let half = 1. + f32::from(shape[6] - 128) / 127.;
        crossing = 1. - ease(((u - CROSSING).abs() - half) / (4. - half));
        let ramp = za + (zb - za) * ((run - 3.) / (span - 6.)).clamp(0., 1.);
        *floor += (ramp - *floor) * crossing;
    }
    (spine * (1. - crossing), crossing * ease(dist / 2.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_gallery_sets_back_only_the_high_bank_before_the_crossing() {
        for side in [-1., 1.] {
            let rim = [0., side * 24., BED + 2.];
            let wash = [0., -side * 6., BED - 1.];
            for (a, b) in [(rim, wash), (wash, rim)] {
                let sample = |vault, u, distance| {
                    let shape = [63, 96, 151, 57, 134, 99, 184, vault];
                    let y = rim[1] - side * distance;
                    let mut floor = rim[2];
                    let weights = median(shape, u, y, a, b, 0., &mut floor);
                    (floor, weights)
                };
                // The old shoulder climbed over the foot at the rim bend.
                assert!(sample(169, 38., 6.).0 > rim[2] + 1.);
                for vault in [170, 231, 255] {
                    assert_eq!(sample(vault, 38., 6.), (rim[2], (0., 0.)));
                    assert!(sample(vault, 38., 9.).0 > rim[2]);
                    for distance in [0., 1.25, 3., 24., 28.75, 30.] {
                        assert_eq!(sample(vault, 38., distance), sample(169, 38., distance));
                    }
                    for u in [48., 50., CROSSING, 54.] {
                        for i in 0..=60 {
                            let d = i as f32 * 0.5;
                            assert_eq!(sample(vault, u, d), sample(169, u, d));
                        }
                    }
                }
            }
        }
    }
}
