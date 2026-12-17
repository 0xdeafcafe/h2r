//! Ick plan brief 9cb6015894474f0dd1626d55ba12549ba500487e5fa7d88f97f4d1b1ccbf5a80.
//! forerunner-terrain, valley-landmarks, forerunner-architecture. No approved cards.
//! Each silhouette starts on the outside of the actual wheel tracks. The same
//! samples feed collision, surface weights, outcrop anchors and the drive.

use super::{Opening, ease, window};

pub(super) fn surface(
    opening: Opening,
    shape: [u8; 8],
    [u, y]: [f32; 2],
    [high, low]: [f32; 2],
    [stone, crag, peak]: [f32; 3],
    [mut z, mut road, mut rock, mut gravel, mut ochre]: [f32; 5],
) -> [f32; 5] {
    // Restore both portico rooms before the common throat. Behind the
    // player the original backstop still closes the western boundary.
    let reach = window(u, -28., -9., 108., 136.);
    if reach == 0. {
        return [z, road, rock, gravel, ochre];
    }
    let [span, bend, timing, elevation, relief, cut, ..] = shape.map(|n| f32::from(n) / 255.);
    let north = y > 0.;
    let outside = if north { y - high } else { low - y };
    // Match the sill along both sides of the launch, then widen to leave
    // the lookout ledge and wash turnout intact beyond the fork.
    let edge = 10. + 6. * ease((u - 30.) / 30.);
    let bank = reach * ease((outside - edge) / 6.);
    // Offset the far crests across the valley, so the two approaches see
    // different faces and a low saddle between peaks.
    let along = u + (bend - 0.5) * y + 9. * crag - 28. * timing;
    let crest = if north { along } else { 86. - along };
    let flank = outside + 6. * crag + 3. * stone;
    let ridge = ease((flank - 38. - 12. * span) / 25.);
    let summit = window(crest, -36., 10., 19., 63.) + window(crest, 51., 88., 92., 136.);
    let relief = 14. + 14. * relief + 5. * peak + 4. * stone;
    let blend = |base: f32, target: f32| base + (target - base) * bank;

    match opening {
        Opening::Terrace if !north => {
            // A steep scarp to a lower valley, with the far ridge visible
            // through the gap under the overhang.
            let valley = -8. - 2. * elevation + 1.6 * crag;
            z = blend(z, valley + ridge * (9. + 21. * summit + 3. * stone));
            rock = blend(rock, ridge);
            gravel = blend(gravel, -0.42 + 0.28 * stone);
            ochre = blend(ochre, 0.1);
        }
        Opening::Facility | Opening::Terrace => {
            // The rock wrapping the chamber breaks away on the approach
            // to the fork. The terrace retains only the uphill wall.
            let notch = ease((u - 13. - 13. * cut) / 20.);
            let cliff = (1. - notch) * (18. + elevation * 11.)
                + ease((flank - 18.) / 12.) * relief
                + ridge * (8. + summit * 27.);
            z = blend(z, cliff + 4. * crag + 2. * stone);
            rock = blend(rock, 1.);
            ochre = blend(ochre, 0.12 + 0.2 * notch);
        }
        Opening::Beach => {
            // A curving strand of warm shingle. A broken low spit on the
            // sea side leaves the horizon open opposite the headland.
            let cove = window(along, -35., 7., 35., 90.);
            let spit = ease((flank - 27. - 16. * cove) / 16.);
            let shore = 0.6 + 0.55 * stone + 0.8 * crag;
            let headland = if north {
                spit * (5. + relief * summit) + ridge * (7. + 11. * elevation)
            } else {
                -3. * spit + ridge * (5. + 3. * peak + 6. * (1. - cove))
            };
            z = blend(z, shore + headland);
            rock = blend(rock, if north { spit } else { ridge });
            gravel = gravel.max(reach * (0.75 + 0.18 * stone) - 0.37);
            ochre = blend(ochre, 1. - ridge * 0.72);
        }
        Opening::Alpine => {
            // Keep the near meadow low. A long scree fan ends in a broken
            // ridge with two unequal, pale horns above the saddle.
            let fan = ease((flank - 12. - 9. * cut) / 29.);
            let horn = summit * (32. + 17. * elevation);
            z = blend(
                z,
                2. + crag * 3. + fan * relief + ridge * (14. + horn + 7. * stone),
            );
            rock = blend(rock, fan);
            gravel = blend(gravel, fan - 0.5 + 0.22 * stone);
            ochre = blend(ochre, 1. - fan);
        }
    }
    if matches!(opening, Opening::Beach | Opening::Alpine) && u.abs().max(y.abs()) > 6.5 {
        road *= 1. - reach;
    }
    [z, road, rock, gravel, ochre]
}
