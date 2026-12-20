//! Solve both lines and their shoulders in the same local coordinates used
//! by the driver and the geometry. At a boundary the profile is independent
//! of the model's proposal.

use super::{Approach, BED, Kind, Layout, MAX_INDEX, Opening, Patch, Point, Scale};
use crate::director::{
    templates,
    terrain::{CELLS, SAMPLES, Z_UNITS},
};
use forge_shapes::noise::{fbm, value};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V};

mod coast;
mod environment;
mod fork;
mod opening;
mod pass;
mod retail;
mod road;
pub(super) mod rubble;
mod sediment;
pub(super) use coast::{CAMP_DRY, CAMP_TRAIL, IslandFrame, island_extent, island_frame, island_sides, sea_stack};
pub(super) use coast::{causeway_sections, peninsula};
pub(super) use fork::CROSSING;

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// `a` to `b` by `t`, exactly `a` at 0 and exactly `b` at 1: a fully
/// blended surface lands on its target height, not an ulp past it.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1. - t) + b * t
}

fn window(x: f32, start: f32, rise: f32, fall: f32, end: f32) -> f32 {
    ease((x - start) / (rise - start)) * ease((end - x) / (end - fall))
}

// The yard and the fortress rooms are cut at road level. A level shelf
// above the cut may be just as flat, but belongs to the surrounding rock.
fn at_road_level(z: f32) -> f32 {
    1. - ease(((z - BED).abs() - 0.125) / 0.625)
}

// Each half-unit cell carries one set of weights. Both rendered triangles
// share the 00–11 diagonal. Use the steeper face so a flat corner cannot
// carry the floor material onto the adjoining drop.
fn cell_weights(values: &[[f32; 5]], k: usize) -> [u8; 4] {
    let [z, paving, rock, grain, ochre] = values[k];
    let x = values[k + 1][0];
    let y = values[k + SAMPLES][0];
    let xy = values[k + SAMPLES + 1][0];
    let slope = 2. * (x - z).hypot(xy - x).max((xy - y).hypot(y - z));
    // Keep the full cross-fork ramp (at most 4.4 rise in 19.5 run).
    // Fade back into the same stone that takes over on steeper ground.
    let paving = paving * (1. - ease((slope - 0.30) / 0.30));
    let cliff = ease((slope - 0.65) / 0.92).max(rock) * (1. - ochre);
    let stone = ease((grain + 0.25) * 2.).max(ease((slope - 0.27) / 0.32));
    let road = (paving * 255.).round() as u8;
    let cliff = (cliff * f32::from(255 - road)).round() as u8;
    let stone = (stone * f32::from(255 - road - cliff)).round() as u8;
    [255 - road - cliff - stone, stone, cliff, road]
}

/// `a` to `b` by `t`, cell weights that still sum to 255.
fn blend(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let mut out = [0u8; 4];
    for k in 1..4 {
        out[k] = mix(f32::from(a[k]), f32::from(b[k]), t).round() as u8;
    }
    let mut over = out[1..].iter().map(|&v| u16::from(v)).sum::<u16>().saturating_sub(255);
    for k in 1..4 {
        let cut = over.min(u16::from(out[k]));
        out[k] -= cut as u8;
        over -= cut;
    }
    out[0] = 255 - out[1..].iter().map(|&v| v as u16).sum::<u16>() as u8;
    out
}

// Delta Halo's ground is moss over granite: the grain's light stone on
// gentle ground goes back to grass (stone squared keeps only what is
// mostly stone), so rock reads as outcrops, not as the whole floor.
fn overgrow([grass, stone, cliff, road]: [u8; 4]) -> [u8; 4] {
    let kept = ((u32::from(stone) * u32::from(stone) + 127) / 255) as u8;
    [grass + (stone - kept), kept, cliff, road]
}

// Forerunner paving is laid or it is not. Its field ramps over several
// units (the yard window, the road-level fade, the 0.92 apron), and the
// terrain blends paint linearly, so a part weight showed the floor's
// glyphs through the grass as see-through strips and plates. Where the
// fourth layer is the floor (not sand, which feathers on purpose), keep
// only a narrow edge, which the terrain shader breaks up, and give the
// rest back to the other layers in their own proportions.
fn lay_floor([_, stone, cliff, road]: [u8; 4]) -> [u8; 4] {
    let laid = (ease((f32::from(road) / 255. - 0.42) / 0.16) * 255.).round() as u8;
    let (rest, left) = (u32::from(255 - road), u32::from(255 - laid));
    if rest == 0 {
        return [255 - laid, 0, 0, laid];
    }
    let share = |w: u8| ((u32::from(w) * left + rest / 2) / rest) as u8;
    let (stone, cliff) = (share(stone), share(cliff));
    let cliff = cliff.min(255 - laid - stone);
    [255 - laid - stone - cliff, stone, cliff, laid]
}

// Road stations on opposite sides of the crown, both on the waypoint grid.
pub(super) const HIGH_TURN: f32 = 68.;
pub(super) const LOW_TURN: f32 = 104.;

// Cut a level path through the stepped shelf. Each end turns out onto a
// different road and reaches its elevation before the wheel tracks.
fn crown_walk(u: f32, y: f32, floor: f32, high: f32, low: f32) -> f32 {
    let saddle = BED + 1.5;
    let path = window(
        u,
        HIGH_TURN - 8.,
        HIGH_TURN - 2.,
        LOW_TURN + 2.,
        LOW_TURN + 8.,
    ) * (1. - ease((y.abs() - 1.5) / 4.));
    let floor = floor + (saddle - floor) * path;
    let (turn, road, run) = if y > 0. {
        (HIGH_TURN, high, 15.)
    } else {
        (LOW_TURN, low, 19.)
    };
    let rise = (y.abs() - 1.5) / run;
    let ramp = saddle + (road - saddle) * rise.clamp(0., 1.);
    let blend =
        (1. - ease(((u - turn).abs() - 2.) / 4.)) * window(y.abs(), 0., 1.5, run + 6., run + 9.);
    floor + (ramp - floor) * blend
}

impl Layout {
    /// Local horizontal coordinates, world elevation. A footing built from
    /// this sample still needs a small sink for the quantised mesh.
    pub(super) fn ground_height(&self, u: f32, y: f32) -> f32 {
        self.sample(u, y)[0]
    }

    // The tunnel builder follows the same knots, eight units at a time.
    pub(super) fn bend(&self, u: f32) -> f32 {
        if self.index == MAX_INDEX {
            return 0.;
        }
        let t = (self.len - u) / 64.;
        // Leave the last four units square to the join. Both wheel tracks
        // then reach the seam on this place's checked ground.
        let bend = 14. * window(t, 0.0625, 0.5, 0.5, 1.);
        // Shift the first half of the bend toward the first roof break.
        // The second half, including the gate sightline, stays invariant.
        // The swept walls, road, and terrain all sample this same curve.
        let shift = self.design.section.map_or(0., |[_, position, _]| {
            let phase = (128. - f32::from(position)) / 128.;
            3. * phase * window(t, 0.5, 0.75, 0.75, 1.)
        });
        self.side() * (bend + shift)
    }

    pub(super) fn line(&self, u: f32, alternative: bool) -> Point {
        let x = self.x + u;
        let mut z = BED;
        let y = if self.index == 0 && u <= 152. {
            let fork = window(u, 20., 76., 100., 152.);
            let climb = if self.opening().is_some() {
                // Keep the entire threshold level under the first room.
                ease((u - 16.) / 40.)
            } else {
                ease((u - 8.) / 46.)
            };
            z = -0.06 + (BED + 0.06) * climb + fork * if alternative { -3. } else { 5. };
            fork * if alternative { -28. } else { 24. }
        } else if u <= 96. {
            if let Some(shape) = self.design.shape {
                return self.fork_line(u, alternative, shape);
            }
            let switchback = self.design.approach == Approach::Switchback;
            if alternative != switchback {
                -self.side() * self.depth() * 0.8 * window(u, 10., 44., 58., 96.)
            } else {
                self.side() * if switchback { 12. } else { 0. } * window(u, 14., 40., 46., 80.)
            }
        } else if let (Some(kind), Some(shape)) = (self.design.environment, self.design.shape)
            && (104. ..176.).contains(&u)
            && self.index != 0
        {
            -self.side() * environment::bypass(kind, shape, u)
        } else {
            self.bend(u)
        };
        [x, y, z]
    }

    // Height of the far skyline above the first bench. Cut the big
    // openings before weathering the rock. The distant side of the pier
    // stays low enough to see sky between the two headlands.
    fn skyline(&self, u: f32, y: f32, crag: f32) -> f32 {
        let v = self.side() * y;
        let along = u + 0.28 * (y.abs() - 76.) + crag * 6.;
        let shape = if self.index == 0 {
            if y > 0. {
                // The wall behind the lookout drops away on the return.
                12. + 25. * window(along, 9., 26., 44., 87.)
                    + 16. * window(along, 99., 120., 128., 154.)
            } else {
                9. + 32. * window(along, 52., 83., 98., 125.)
            }
        } else {
            match self.design.kind {
                Kind::Freight => {
                    // Offset the two rims so the driver sees one through
                    // the cut in the other from either end of the yard.
                    let cleft = along - if v > 0. { 73. } else { 128. };
                    37. - 26. * window(cleft, -34., -9., 5., 23.)
                }
                Kind::Shore if v < 0. => 3.,
                Kind::Shore => 15. + 32. * window(along, 60., 103., 119., 142.),
                Kind::Landing => {
                    // Broad clear air over the strip. Steps climb away
                    // from opposite ends like the edges of a tilted slab.
                    let run = if v > 0. { along } else { 192. - along };
                    6. + 12. * ease((run - 57.) / 24.) + 17. * ease((run - 118.) / 18.)
                }
            }
        };
        let shape = match self.design.shape {
            Some(bytes) if self.index != 0 => fork::skyline(bytes, v, along, shape),
            _ => shape,
        };
        // All proposals share a world-space profile at the ports.
        let interior = window(u, 0., 32., self.len - 62., self.len);
        22. + (shape - 22.) * interior
    }

    // Ick plan brief 9cb601589447, forerunner-terrain, valley-landmarks,
    // forerunner-architecture (articles only). Move the shelf as well as
    // the crest. A low notch above a full-height shelf still reads as a wall.
    // v is positive on the dispatch side. Keep the pier, forks and ports.
    pub(super) fn vista(&self, u: f32, v: f32) -> Option<(f32, f32)> {
        let shape = self.design.shape?;
        if self.index == 0 || v.abs() <= 52. {
            return None;
        }
        let weight = window(u, 16., 45., self.len - 108., self.len - 84.)
            * ease((v.abs() - 52.) / 12.);
        if weight == 0. {
            return None;
        }
        let unit = |i: usize| f32::from(shape[i]) / 255.;
        let cut = 53. + 81. * unit(5);
        let along = if v > 0. { u } else { 188. - u };
        let axis = along - cut + (unit(1) - 0.5) * (v.abs() - 64.);
        let far = ease((v.abs() - 66.) / 23.);
        let relief = unit(4);
        let target = match self.design.kind {
            // Stagger the slots so the return reveals the opposite buttress.
            Kind::Freight => {
                let cleft = window(axis, -30., -6., 4., 17. + 18. * unit(0));
                29. + 12. * relief + far * (35. + 17. * relief)
                    - cleft * (11. + 24. * far)
            }
            // A low spit across the pier, one steep headland above dispatch.
            Kind::Shore if v < 0. => 8. + 2. * far + 4. * ease((axis - 15.) / 36.),
            Kind::Shore => {
                let cape = window(axis, -46., -8., 7., 27. + 27. * unit(0));
                21. + far * 9. + cape * (15. + far * (17. + 26. * relief))
            }
            // The broad terrace falls away from the runway. Keep the far
            // step at opposite ends on approach and return.
            Kind::Landing => {
                let step = ease((axis + 8.) / (14. + 26. * unit(0)));
                let shelf = if v > 0. { 23. } else { 13. };
                shelf + 6. * far + step * (5. + far * (11. + 13. * relief))
            }
        };
        Some((weight, target))
    }

    // Height, paving, exposed stone, gravel and earth-coloured beds.
    fn sample(&self, u: f32, y: f32) -> [f32; 5] {
        if self.design.environment == Some(super::Environment::Island)
            && let Some(shape) = self.design.shape
            && let ([west, east], far) = coast::island_extent(shape)
            && (west..=east).contains(&(u - ISLAND_U))
            && (ISLAND_V - ISLAND_HALF..=far).contains(&(y * self.side()))
        {
            return coast::island(shape, u, y * self.side());
        }
        let [x, a, za] = self.line(u, false);
        let [_, b, zb] = self.line(u, true);
        let coastal = self.design.environment.is_some_and(super::Environment::is_coast);
        let dist = (y - a).abs().min((y - b).abs());
        let lane = if a == b {
            za
        } else if self.index != 0 && self.design.shape.is_some() {
            let span = (a - b).abs();
            let track = (0.4 * span).min(4.5);
            let run = (y - b) * (a - b).signum();
            zb + (za - zb) * ease((run - track) / (span - 2. * track))
        } else {
            // Where a high and a low road converge, grade the strip between
            // them as well. A nearest-line step would cut a vertical seam.
            zb + (za - zb) * ease(((y - b) / (a - b) - 0.15) / 0.7)
        };
        let stone = fbm(379, [x / 20., y / 17., 0.], 3);
        let crag = fbm(13, [x / 41., y / 27., 0.], 4);
        let grit = value(83, [(x + y * 0.4) / 3.7, (y - x * 0.2) / 2.4, 0.]);
        let outward = y.abs() + crag * 7. + stone * 2.;
        let peak = value(81, [(x + 0.6 * y) / 27., y / 20., 0.]);
        let fault = x * 0.45 + y + crag * 13. + stone * 5.;
        let spur = window(fault.rem_euclid(55.), 0., 9., 17., 48.);
        let mut floor = BED + stone * 1.5 + crag * 2.;
        let mut splitter = 0.;
        if self.index == 0 {
            // A low stepped foot reveals the split spire and the two
            // shelves beside it from the launch apron.
            let shelf = window(u, 47., 66., 102., 126.);
            let talus = y.abs() + 3. * stone;
            let cut = (u + y * 0.55 + stone * 3.).min(146. - y.abs() * 2.);
            let step = ease((cut - 60.) / 2.5) + ease((cut - 72.) / 2.5);
            let plinth = shelf * (1. - ease((talus - 9.) / 6.));
            floor += (BED - 1.5 + 1.5 * step + 0.28 * stone - floor) * plinth;
            // A high shoulder opens out into a lookout. Across the fork,
            // two tongues of rock press in against the dry wash, separated
            // by a flatter cove for turning around.
            let bank = if y > 0. {
                35. + 8. * window(u, 48., 75., 110., 127.)
            } else {
                42. - 10. * window(u, 29., 45., 55., 71.) - 10. * window(u, 93., 108., 122., 140.)
            };
            let spur = window(u + y * 0.3 + crag * 8., 24., 33., 48., 63.);
            floor += ease((talus - bank + 6. * spur) / 6.) * (6. + stone * 3. + spur * 7.);
            // Short, steep outside banks on the wash, a long shoulder
            // beside the lookout. Keep the middle of the wash open.
            let cove = if y < 0. {
                window(u, 53., 72., 89., 108.)
            } else {
                0.
            };
            floor += ease((outward - 46. - 11. * cove) / 4.) * (13. + 4. * peak - 8. * cove);
            // A turnout below the lookout. Match the low road all the
            // way to the toe of the overhang, with two drivable ends.
            let turnout = window(u, 65., 76., 100., 111.) * window(-y, 24., 28., 39., 46.);
            floor += (zb - floor) * turnout;
            // Flatten the two earthen lips immediately around the pad.
            // These terraces carry the stone cover under the first arch.
            let apron = window(u, -14., -6., 23., 42.) * (1. - ease((y.abs() - 14.) / 9.));
            floor += (lane + stone * 0.3 - floor) * apron;
        } else {
            let v = y * self.side();
            let d = self.depth();
            let court = window(u, 40., 60., 154., 178.);
            // The cut follows the outside of the actual fork, including
            // on a switchback. Frame freight tightly on both sides. The
            // strand opens immediately and the airstrip has low banks.
            let bank = match self.design.kind {
                Kind::Freight => 12.,
                Kind::Shore if v > 0. => 16.,
                Kind::Shore => 0.,
                Kind::Landing => 3.,
            };
            let outside = (y - a.max(b)).max(a.min(b) - y);
            floor += bank * window(u, 16., 29., 39., 54.) * ease((outside - 8. + 1.5 * stone) / 5.);
            // The installation occupies a cut in the nearer shelf. The
            // second rim rises behind the roof, leaving a ledge between.
            let cut = v - d - 10. + stone * 2.;
            let shoulder = match self.design.kind {
                Kind::Freight => 16. + 7. * window(u, 80., 98., 123., 147.),
                Kind::Shore => 11. + 14. * window(u, 32., 56., 72., 103.),
                Kind::Landing => 5. + 8. * ease((u - 97.) / 39.),
            };
            floor += court
                * (ease(cut / 4.) * (shoulder + crag * 3.)
                    + ease((cut - 12. + crag * 5.) / 4.) * (10. + peak * 5. + stone * 3.));
            floor += match self.design.kind {
                Kind::Freight => {
                    let cut = -v - d - 7. + 3. * crag;
                    court
                        * (ease(cut / 5.) * (10. + stone * 3.)
                            + ease((cut - 13. + stone * 3.) / 4.) * (15. + peak * 6.))
                }
                Kind::Shore if coastal => 0.,
                Kind::Shore => {
                    let inlet = window(u, 18., 75., 137., 183.);
                    -inlet * ease((-v - 10. + 4. * crag) / 36.) * 6.
                }
                Kind::Landing => {
                    let slope = -v - d - 8. + crag * 5. - 0.12 * (u - 80.);
                    court * (ease(slope / 9.) * 4. + ease((slope - 16.) / 4.) * 8.)
                }
            };
            // Continuous ramp foundation, vehicle apron and squad positions.
            let flat = window(u, 34., 54., 146., 169.)
                * (1. - ease((v - d - 9.) / 5.))
                * (1. - ease((-v - d - 2.) / 7.));
            // On the station side a level recess opens onto the return
            // road opposite the sentinel, clear of the gallery doors.
            let recess = window(u, 143., 151., 169., 175.) * window(v, 0., 5., 14., 20.);
            floor += (BED - floor) * flat.max(recess);
            if self.design.kind == Kind::Shore {
                // Keep the pier above the strand, with its piles
                // embedded even at the deepest part of the inlet.
                let strand = window(u, 70., 114., 130., 158.) * window(-v, 9., 12., 48., 54.);
                floor += (floor.clamp(-3.8, BED) - floor) * strand;
            }
            // Cut a low sloping stone footing beneath the junction
            // landmark so the yard is visible either side of it.
            if self.design.shape.is_none() {
                let between = (y - (a + b) * 0.5).abs();
                splitter = window(u, 22., 36., 49., 62.) * (1. - ease((between - 3.) / 6.));
                floor += splitter * (2.7 + stone + ease((u + 2. * stone - 39.) / 2.));
            }
        }
        // Sink the shoulders into the land on a broken line. The wheel
        // envelope remains flat through the entire split.
        let width = if self.index == 0 {
            4.4 + 0.8 * stone + 0.25 * grit + 3. * (1. - ease((u - 8.) / 12.))
        } else {
            5.5
        };
        // A driver who runs wide of the beach lookout needs to be able
        // to steer back up from the hollow. Spread the downhill side
        // across the outside of the bend without moving either wheel line.
        let runout = if self.index == 0 && y > a && floor < lane
            && self.opening() == Some(Opening::Beach)
        {
            6. + 10. * window(u, 92., 108., 126., 142.)
        } else {
            6.
        };
        floor += (lane - floor) * (1. - ease((dist - width) / runout));
        let mut crossing = 0.;
        if self.index != 0
            && let Some(shape) = self.design.shape
            && u <= 88.
        {
            // Carve the outside of the high road. Keep the two wheel tracks,
            // median, walk, booth and both port profiles unchanged.
            let outside = -self.side() * y - (-self.side() * a).max(-self.side() * b);
            let peak_at = 36. + 16. * f32::from(shape[2]) / 255.;
            let reach = window(u, 16., peak_at, peak_at + 10., 86.);
            let bank = ease((outside - 7.) / 6.) * (1. - ease((outside - 23.) / 15.));
            let relief = f32::from(shape[4]) / 255.;
            let target = match self.design.scale {
                Scale::Compact => za.max(zb) + 10. + 8. * relief + 3. * stone + 2. * crag,
                Scale::Wide => BED + 1.5 * stone + 2. * crag,
            };
            let change = target - floor;
            floor += reach
                * bank
                * match self.design.scale {
                    Scale::Compact => change.max(0.),
                    Scale::Wide => change.min(0.),
                };
            (splitter, crossing) =
                fork::median(shape, u, y, [x, a, za], [x, b, zb], stone, &mut floor);
            if self.design.scale == Scale::Compact && u >= 52. {
                // Open a drop beyond the rim between gallery and headland.
                // The first five units outside the wheel line stay level.
                let ledge = window(u, 52., 57., 66., 76.) * window(outside, 5., 10., 19., 28.);
                floor = mix(floor, BED - 5. + stone, ledge);
                // Match the high road across the entrance, then descend
                // through the rock to the apron. Keep the wash untouched.
                let v = -self.side() * y;
                let cut = window(u, 60., 62., 66., 69.)
                    * ease((v - 4.) / 3.)
                    * (1. - ease((outside - 1.) / 3.));
                let aisle = window(u, 60., 62., 72., 75.) * window(v, 4., 7., 11., 14.);
                floor = mix(floor, za.max(zb), cut.max(aisle));
            }
            // Return the station bank to grade beneath the kiosk. Leave
            // the wash and the whole width of both wheel tracks alone.
            let booth = if self.design.approach == Approach::Switchback {
                15.
            } else {
                9.
            };
            let bank =
                window(u, 55., 58., 66., 68.) * window(self.side() * y - booth, -4.5, -2., 6., 8.);
            floor += (BED - floor) * bank;
        }
        if self.index == 0 {
            floor = crown_walk(u, y, floor, za, zb);
            // Backstop behind the pad, with no lip under the spawn.
            floor += ease((-u - 10.) / 16.) * (23. + stone * 6.);
            let lookout = window(u, 67., 78., 102., 115.) * window(y, 25., 29., 39., 46.);
            floor += (BED + 5. - floor) * lookout;
        }
        // Every port has the same deep notch, backed by solid lining. Rise
        // on both sides to hide the next place and screen the outer edges.
        let end = if self.index == MAX_INDEX {
            0.
        } else {
            ease((u - self.len + 84.) / 20.)
        };
        let start = if self.index == 0 {
            0.
        } else if self.design.shape.is_some() {
            // End the throat before the earliest diverging wheel tracks
            // reach its sides. Keep the port itself identical.
            1. - ease(u / 16.)
        } else {
            1. - ease(u / 26.)
        };
        let throat = start.max(end);
        // The notch rises beside the roads. A legacy destination's second
        // road leaves the line before its throat ends (past 8 wu on a wide
        // one), so its shoulder is measured from the nearer road, not
        // raised under that road's wheels. The port, where both meet, and
        // the canyon and shaped forks keep theirs.
        let off_road = if self.index != 0 && self.design.shape.is_none() {
            dist
        } else {
            (y - self.bend(u)).abs()
        };
        let shoulder = ease((off_road - 8.) / 10.);
        // Keep the passage cut below the skyline. Vary the height of
        // each exposed buttress along its face, not across the join.
        let bluff = ease((y.abs() + 7. * crag + 3. * stone - 25.) / 6.);
        let mouth = BED
            + shoulder
                * (11. + 7. * spur + stone * 4. + crag * 5. + peak * 7. + bluff * (2. + 8. * spur));
        // At a seam even a last-bit cancellation in the blend can round
        // the two boundary columns to different quantised heights.
        floor = if throat == 1. {
            mouth
        } else {
            floor + (mouth - floor) * throat
        };
        if self.index == MAX_INDEX {
            let pad = ease((u - 166.) / 20.) * (1. - ease((y.abs() - 24.) / 9.));
            floor += (BED - floor) * pad;
            let notch = window(y + crag * 6., -20., -8., 5., 14.);
            floor += ease((u - 222. + stone * 4.) / 12.) * (14. + crag * 5.);
            floor += ease((u - 239. + peak * 5.) / 7.) * (22. + stone * 6. - 19. * notch);
        } else {
            // Flat recesses for the two portico rooms. Preserve the
            // descending wheel tracks where the canyon lines converge.
            let recess =
                window(self.len - u, 66., 70., 80., 84.) * window(y.abs(), 4., 6., 14., 18.);
            floor += (BED - floor) * recess;
        }
        // A pair of worn tracks feather into grassy shoulders. Hard
        // paving picks out the apron, landmarks and interior of the pass.
        let wear = ease((4.1 - dist + grit * 0.5 + crag * 1.2) / 3.);
        let tyres = 1. - ease(((dist - 1.3).abs() + grit * 0.08) / 0.65);
        let ruts = (0.38 + tyres * 0.42 + stone * 0.27 + grit * 0.16).clamp(0., 1.);
        let apron = if self.index == 0 {
            0.
        } else {
            let start = if self.design.shape.is_some() && self.design.scale == Scale::Compact {
                75. + stone * 4. - y * self.side() * 0.3
            } else {
                50.
            };
            window(u, start, start + 12., 132., 148.)
                * window(
                    y * self.side(),
                    -14.,
                    -10.,
                    self.depth() + 2.,
                    self.depth() + 5.,
                )
        };
        // Carry the worn earth through the yard between the inset lane
        // markers. The foot crossing and loading bays retain hard paving.
        let paving = ease((y.abs() - 2.5) / 0.8).max(window(u, 90., 94., 98., 102.));
        // The shoulder rises over ten units starting at eight from the
        // road. Finish the paving on the flat lane before that rise.
        let lane_edge = 1. - ease((off_road - 6.) / 1.5);
        let mut road = (apron * paving * at_road_level(floor) * 0.92)
            .max(throat * lane_edge)
            .max(crossing);
        if self.index == 0 {
            if self.opening().is_some() {
                let sill = window(u, -10., -9., 16., 21.) * (1. - ease((y.abs() - 10.) / 5.));
                floor = mix(floor, lane, sill);
            }
            // The live plate clears the starter grid by four height
            // quanta, with a shallow transition at all four edges.
            let pad = u.abs().max(y.abs());
            floor = mix(floor, 4. / Z_UNITS, 1. - ease((pad - 6.5) / 2.));
            // Broad insets make the two branches legible from the launch
            // pad even where there is no room for another prop.
            let launch = pad <= 6.5 || ((6.5..=18.).contains(&u) && y.abs() < 6.);
            let crossing = ((19.5..=23.).contains(&u) && y.abs() <= 5.)
                || ((28.5..=30.5).contains(&u) && dist <= 3.5);
            let gallery = (77.5..=102.).contains(&u) && (26.5..=39.).contains(&y);
            let foundation = (74.5..=99.).contains(&u) && y.abs() < 10.;
            if launch || crossing || gallery || foundation {
                road = 1.;
            }
        }
        // Bias toward broad meadow banks. Zero is the grass/gravel
        // crossover, so noise centred on zero would look speckled.
        let gravel = stone * 0.4 + grit * 0.05 + crag * 0.2 - 0.26 + wear * (0.5 + ruts * 0.4);
        // Carry both strips of exposed earth over the crest even when
        // a grass patch crosses the fork. Let grass return in the median.
        let gravel = gravel.max(0.25 - ease((dist - 1.75) / 1.25));
        // A shelf of warm stone steps back to a pale, distant ridge.
        // Blend to absolute elevations so that the cliffs do not stack on
        // the port, the end wall or the station's own cut. The first rise
        // begins beyond |y|=50, clear of even the outermost pier piles.
        let edge = ease((outward - 60.) / 5.);
        let ridge = ease((outward + peak * 4. - 74.) / 7.);
        let inlet = if self.index != 0 && self.design.kind == Kind::Shore && y * self.side() < 0. {
            window(u, 32., 78., 135., 177.)
        } else {
            0.
        };
        let bench = 29. + 6. * peak + 3. * stone + 7. * spur;
        let bench = bench + inlet * (10. + 2. * peak - bench);
        let mut z = floor + (bench - floor).max(0.) * edge;
        if ridge > 0. {
            let rise = self.skyline(u, y, crag) * (1. + 0.32 * peak + 0.19 * stone);
            z += (bench + rise - z).max(0.) * ridge;
        }
        if let Some((weight, target)) = self.vista(u, y * self.side()) {
            let fracture = 0.10 * peak + 0.07 * stone + 0.05 * crag;
            z = mix(z, target * (1. + fracture), weight);
        }
        // The channel bends beneath the pier. Both ends taper into the
        // bank, inside the native water sheet at z=0. Keep a gravel rim
        // above the edge of the sheet even where the old inlet ran deep.
        let mut shingle = f32::NEG_INFINITY;
        let across = -y * self.side();
        if self.index != 0 && self.design.kind == Kind::Shore && !coastal
            && let Some(shape) = self.design.shape
            && (63. ..=171.).contains(&u) && (11. ..=67.).contains(&across)
        {
            let t = (u - 68.) / 98.;
            let phase = f32::from(shape[3]) / 255. * std::f32::consts::PI;
            let bend = (t * std::f32::consts::TAU + phase).sin();
            let axis = 37. + 6. * bend + 1.4 * crag;
            let width = 4. + 4. * f32::from(shape[6]) / 255.
                + window(u, 92., 114., 128., 151.) * 4.;
            let bank = (across - axis).abs() - width;
            let inside = window(u, 69., 83., 149., 165.) * window(across, 16., 21., 55., 61.);
            let fringe = window(u, 63., 68., 166., 171.) * window(across, 11., 15., 62., 67.);
            z = mix(z, z.max(0.65), fringe);
            let bed = -1.35 + 0.24 * stone + 0.12 * grit;
            // The compact return sweeps inland through the head of the
            // channel. Reserve the full shoulder, including the wheel on
            // the outside of each interpolated chord, before cutting it.
            let setback = if self.design.scale == Scale::Compact {
                ease((dist - 5.5) / 5.)
            } else {
                1.
            };
            shingle = inside * (1. - ease((bank + 2.) / 10.)) * setback;
            z = mix(z, bed, shingle);
        }
        // Keep scree on level ledges where a slope test alone grows grass.
        let raised = ease((z - lane - 0.65) / 2.);
        let exposed = edge.max(throat * shoulder).max(raised).max(splitter);
        // Put the colour change on the shelf, away from steep faces.
        // Height bands there turn into long teeth on the half-unit grid.
        let ochre = 1. - ease((outward + 2. * peak - 67.) / 4.);
        let gravel = gravel.max(exposed - 0.25).max(shingle);
        let mut surface = [z, road, exposed, gravel, ochre];
        if self.index != MAX_INDEX && (self.design.environment.is_some() || self.opening().is_some())
            && self.design.exit == super::Exit::Tunnel && u >= self.len - 64.
        {
            // Excavate the blind flank for both chambers. The return
            // cliff comes down behind their outer wall. On the far side
            // the bed drops away under the three load-bearing spans.
            let back = self.len - u;
            let v = (self.bend(u) - y) * self.side();
            let room = window(back, 20., 24., 56., 60.) * window(v, -9., -7., 16., 21.);
            let ravine = window(back, 3., 9., 16., 22.) * (1. - ease((v.abs() - 23. + 4. * crag) / 18.));
            let bottom = -7. + 1.6 * stone + crag;
            let bed = mix(mix(z, BED, room), bottom, ravine);
            surface = [
                bed,
                mix(road.max(room), 0., ravine) * at_road_level(bed),
                exposed.max(ravine), gravel.max(ravine - 0.3), ochre * (1. - ravine)
            ];
            if !coastal {
                return surface;
            }
        }
        if let (Some(opening), Some(shape)) = (self.opening(), self.design.shape) {
            if self.design.exit == super::Exit::Pass && u >= self.len - 80. {
                let kind = if opening == Opening::Beach { super::Environment::Island } else { super::Environment::Ridge };
                return pass::surface(kind, shape, [u + super::WIDTH - self.len, (y - a) * self.side()], [stone, crag, grit], surface);
            }
            return opening::surface(opening, shape, [u, y], [a, b, zb], [stone, crag, peak, grit], surface);
        }
        if self.index != 0
            && let (Some(kind), Some(shape)) = (self.design.environment, self.design.shape)
        {
            let surface = road::bank(kind, shape, [u, y * self.side()], -a * self.side(), [stone, crag, grit], surface);
            let pass = |surface| {
                if self.index != MAX_INDEX && self.design.exit == super::Exit::Pass {
                    pass::surface(kind, shape, [u, (y - a) * self.side()], [stone, crag, grit], surface)
                } else {
                    surface
                }
            };
            let station = |surface| {
                environment::surface(kind, shape, [u, y * self.side()], [stone, crag, peak], surface)
            };
            // The coast reaches past the first bend. Set the beach after
            // the pass so the shoulder cannot lift the edge over the shoal.
            if coastal {
                return station(pass(surface));
            }
            return pass(station(surface));
        }
        surface
    }

    pub(super) fn ground(&self) -> Result<Vec<Patch>, String> {
        self.ground_and_retail().map(|(patches, _)| patches)
    }

    /// The patches, and the retail regions laid under them when the
    /// destination took retail ground (`retail::Overlay::report`).
    pub(super) fn ground_and_retail(&self) -> Result<(Vec<Patch>, Option<serde_json::Value>), String> {
        let roles = templates::roles_for("incursion");
        let [grass, rock, cliff] = match self.design.biome {
            Some(super::Biome::Delta) => ["role:delta.grass", "role:delta.rock", "role:delta.cliff"],
            None => ["role:ground.grass", "role:ground.rock", "role:cliff.rock"],
        };
        let mats = vec![
            roles.resolve(grass)?,
            roles.resolve(rock)?,
            roles.resolve(cliff)?,
            // The threshold straddles a port. Keep the same material
            // there regardless of which destination the Director chose.
            roles.resolve("starter/forerunner_floor")?,
        ];
        let mut patches = Vec::new();
        let first = if self.index == 0 {
            -1
        } else {
            (self.x / 32.) as i32
        };
        let last = ((self.x + self.len) / 32.) as i32;
        let mut columns: Vec<_> = (first..last).map(|cx| (cx, -3..3)).collect();
        if self.design.environment == Some(super::Environment::Island)
            && let Some(shape) = self.design.shape
        {
            // The island grows outward from the fixed near edge.
            let ([west, east], far) = coast::island_extent(shape);
            let x = self.x + ISLAND_U;
            let near = ISLAND_V - ISLAND_HALF;
            let [a, b] = [near, far].map(|v| self.side() * v);
            let cell = |w: f32| (w / 32.).round() as i32;
            let rows = cell(a.min(b))..cell(a.max(b));
            columns.extend((cell(x + west)..cell(x + east)).map(|cx| (cx, rows.clone())));
        }
        let gorge = self.design.environment == Some(super::Environment::Gorge);
        let lush = self.design.biome == Some(super::Biome::Delta);
        let beach = self.opening() == Some(Opening::Beach);
        let coast = self.design.environment.is_some_and(super::Environment::is_coast);
        let sand = (beach || coast || gorge)
            .then(|| roles.resolve("role:ground.sand"))
            .transpose()?;
        let retail = self.retail();
        for (cx, rows) in columns {
            for cy in rows {
                let mut materials = mats.clone();
                let u0 = (cx * 32) as f32 - self.x;
                let v0 = (cy * 32) as f32;
                let centre = [u0 + 16., self.side() * (v0 + 16.)];
                let river = gorge && sediment::tile(centre);
                let tracks = self.design.environment.zip(self.design.shape).filter(|(kind, _)| {
                    let mainland = kind.is_coast()
                        && (64. ..128.).contains(&centre[0])
                        && (0. ..COAST_BOUNDS[3]).contains(&centre[1]);
                    // The landing straddles the join at ISLAND_U.
                    let landing = *kind == super::Environment::Island
                        && (centre[0] - ISLAND_U).abs() < ISLAND_HALF
                        && (ISLAND_V - ISLAND_HALF..ISLAND_V).contains(&centre[1]);
                    self.index != 0 && (mainland || landing)
                });
                // The opening always faces south, regardless of the pass.
                // Keep the pad, the common port and their paving palette.
                let cove = beach && ((-1..=3).contains(&cx) && cy <= -2 || [cx, cy] == [1, -1]);
                let apron = beach && [cx, cy] == [0, -1];
                if let Some(sand) = &sand
                    && (cove || apron || river || (coast && coast::sand_tile(centre[0], centre[1])))
                {
                    materials[if apron { 2 } else { 3 }] = sand.clone();
                }
                let mut values = Vec::with_capacity(SAMPLES * SAMPLES);
                // What the paint reads: where retail ground leads, its slope
                // over a shape (`retail::SHADE`), and no procedural stone.
                let mut shade = Vec::with_capacity(SAMPLES * SAMPLES);
                let mut lead = Vec::with_capacity(SAMPLES * SAMPLES);
                for r in 0..SAMPLES {
                    for c in 0..SAMPLES {
                        let u = (cx * 32) as f32 - self.x + c as f32 * 0.5;
                        let y = (cy * 32) as f32 + r as f32 * 0.5;
                        let mut value = self.sample(u, y);
                        let mut painted = value;
                        let mut w = 0.;
                        if let Some(overlay) = &retail
                            && let Some([z, smooth, weight]) = overlay.at(u, y)
                        {
                            value[0] = z;
                            if overlay.paint && !(overlay.keep_sand && materials[3] != mats[3]) {
                                w = weight;
                                painted = [smooth, value[1], value[2] * (1. - w), mix(value[3], -1., w), value[4]];
                            } else {
                                // A sand tile keeps its own paint, read
                                // over the shapes' slope.
                                painted[0] = smooth;
                            }
                        }
                        values.push(value);
                        shade.push(painted);
                        lead.push(w);
                    }
                }
                let floor = materials[3] == mats[3];
                let mut weights = Vec::with_capacity(CELLS * CELLS * 4);
                for r in 0..CELLS {
                    for c in 0..CELLS {
                        let k = r * SAMPLES + c;
                        let u = u0 + c as f32 * 0.5 + 0.25;
                        let v = (v0 + r as f32 * 0.5 + 0.25) * self.side();
                        let paint = if river {
                            sediment::paint(&values, k, u, v)
                        } else if apron {
                            // The launch plate occupies layer four here. South of
                            // the plate this surface carries sand in its place.
                            let [grass, rock, cliff, finish] = cell_weights(&values, k);
                            if v0 + r as f32 * 0.5 < -6.5 {
                                [grass, rock + cliff, finish, 0]
                            } else {
                                [grass, rock + cliff, 0, finish]
                            }
                        } else if let Some((kind, shape)) = tracks {
                            let z = 0.5 * (values[k][0] + values[k + SAMPLES + 1][0]);
                            coast::tyre_wear(cell_weights(&values, k), kind, shape, [u, v, z])
                        } else if lead[k] > 0. {
                            let w = lead[k].min(lead[k + SAMPLES + 1]);
                            let wx = self.x + u;
                            blend(cell_weights(&shade, k), retail::paint(&shade, k, [wx, v * self.side()]), w)
                        } else {
                            cell_weights(&shade, k)
                        };
                        let paint = if lush { overgrow(paint) } else { paint };
                        weights.extend(if floor { lay_floor(paint) } else { paint });
                    }
                }
                let z0 = -12 * 512;
                let heights = values
                    .into_iter()
                    .map(|[z, ..]| {
                        if !z.is_finite() {
                            return Err("non-finite Incursion surface".to_string());
                        }
                        u16::try_from((z * Z_UNITS).round() as i32 - z0).map_err(|_| {
                            format!("Incursion surface out of range at cell {cx},{cy}")
                        })
                    })
                    .collect::<Result<_, _>>()?;
                patches.push(Patch {
                    id: format!("live.{}.ground.{cx}.{cy}", self.index),
                    at: [cx, cy],
                    z0,
                    heights,
                    holes: vec![0; 512],
                    materials,
                    weights,
                });
            }
        }
        Ok((patches, retail.map(|o| o.report)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{CANYON, DECK, Design, Exit, Scale, Side, WIDTH};

    #[test]
    fn delta_ground_gives_light_stone_back_to_grass() {
        for paint in [[0, 255, 0, 0], [55, 100, 100, 0], [255, 0, 0, 0], [10, 200, 30, 15]] {
            let out = overgrow(paint);
            assert_eq!(out.map(u16::from).iter().sum::<u16>(), 255, "{paint:?}");
            assert_eq!([out[2], out[3]], [paint[2], paint[3]], "cliff and paving stay");
        }
        assert_eq!(overgrow([0, 255, 0, 0]), [0, 255, 0, 0], "all stone stays stone");
        assert_eq!(overgrow([155, 100, 0, 0])[1], 39, "light stone mostly goes");
    }

    #[test]
    fn paving_checks_both_triangles_and_keeps_gentle_ramps() {
        let paint = |z10, z01, z11| {
            let mut cell = [[0., 1., 0., 0., 1.]; SAMPLES + 2];
            cell[1][0] = z10;
            cell[SAMPLES][0] = z01;
            cell[SAMPLES + 1][0] = z11;
            let weights = cell_weights(&cell, 0);
            assert_eq!(weights.map(u16::from).iter().sum::<u16>(), 255);
            weights[3]
        };
        assert_eq!(paint(0., 0., 0.), 255);
        assert_eq!(paint(0., 0.115, 0.115), 255);
        assert!((1..255).contains(&paint(0., 0.225, 0.225)));
        // Laid, the floor keeps only a narrow edge of part weights and
        // returns the rest to the other layers in proportion.
        assert_eq!(lay_floor([20, 10, 0, 225]), [0, 0, 0, 255]);
        assert_eq!(lay_floor([150, 50, 0, 55]), [191, 64, 0, 0]);
        assert!((100..160).contains(&lay_floor([100, 27, 0, 128])[3]));
        for road in 0..=255u8 {
            let w = lay_floor([255 - road, 0, 0, road]);
            assert_eq!(w.map(u16::from).iter().sum::<u16>(), 255);
            assert!(w[3] == 0 || w[3] == 255 || (95..=150).contains(&road), "{road}: {w:?}");
        }
        assert_eq!(paint(0., 0., 1.), 0);
        assert_eq!(paint(1., 0., 0.), 0);
        assert_eq!(paint(0., 1., 0.), 0);
    }

    // Seed 7's ridge and gorge legs on 2026-12-18 (look-7 tour): five
    // grass cells carried part of the floor for every one fully paved, so
    // its glyphs showed through the grass.
    #[test]
    fn forerunner_paving_is_laid_whole_not_see_through() {
        use crate::director::live::place::Environment;
        let legs = [
            (1, Kind::Landing, Environment::Ridge, Exit::Pass, [97, 191, 218, 119, 97, 144, 191, 75]),
            (2, Kind::Freight, Environment::Gorge, Exit::Tunnel, [156, 176, 96, 206, 157, 74, 148, 238]),
            (4, Kind::Landing, Environment::Ridge, Exit::Pass, [96, 198, 72, 212, 82, 104, 55, 71]),
        ];
        for (index, kind, environment, exit, shape) in legs {
            let design = Design {
                kind,
                environment: Some(environment),
                exit,
                approach: Approach::Switchback,
                shape: Some(shape),
                ..Design::default()
            };
            let place = crate::director::live::place::build(index, &design).unwrap();
            let (mut whole, mut part) = (0, 0);
            for patch in place.patches.iter().filter(|p| p.materials[3] == "starter/forerunner_floor") {
                for w in patch.weights.chunks(4) {
                    match w[3] {
                        230.. => whole += 1,
                        26..=229 => part += 1,
                        _ => {}
                    }
                }
            }
            assert!(whole > 1000, "{environment:?}: {whole} paved cells");
            assert!(part * 5 < whole, "{environment:?}: {part} part-paved for {whole} paved");
        }
    }

    #[test]
    fn paving_stays_on_the_lane_and_inside_the_fortress() {
        let paint = |layout: &Layout, u: f32, y: f32| {
            let mut cell = [[0.; 5]; SAMPLES + 2];
            for (i, dx, dy) in [(0, 0., 0.), (1, 0.5, 0.), (SAMPLES, 0., 0.5), (SAMPLES + 1, 0.5, 0.5)] {
                cell[i] = layout.sample(u + dx, y + dy);
            }
            cell_weights(&cell, 0)[3]
        };
        for side in [Side::North, Side::South] {
            let design = Design { side, shape: Some([255; 8]), ..Design::default() };
            let start = Layout::start(design);
            let next = Layout::destination(1, design);
            for (place, u) in [(&start, CANYON - 0.5), (&next, 0.)] {
                assert_eq!(paint(place, u, 0.), 255);
                for y in [-12., -9., 9., 12.] {
                    assert_eq!(paint(place, u, y), 0);
                }
            }
            assert_eq!(paint(&start, 0., 0.), 255);
            let room = CANYON - 40.;
            assert_eq!(paint(&start, room, start.bend(room) - 11. * start.side()), 255);
            let drop = CANYON - 12.;
            assert_eq!(paint(&start, drop, start.bend(drop)), 0);
            assert_eq!(paint(&next, CROSSING, -10. * next.side()), 255);
        }
    }

    #[test]
    fn beach_lookout_runout_allows_a_driver_to_climb_back_to_the_road() {
        let layout = Layout::start(Design {
            exit: Exit::Pass,
            scale: Scale::Wide,
            shape: Some([159, 183, 137, 141, 79, 140, 164, 199]),
            ..Design::default()
        });
        for u in [112., 114., 116., 117.5, 118., 120.] {
            let [_, y, z] = layout.line(u, false);
            for d in [-1.5, 0., 1.5] {
                assert!((layout.ground_height(u, y + d) - z).abs() < 0.02);
            }
            // From the outside of the observed wheel envelope back to
            // the crest, including the half-cells beside the old pinch.
            let mut last = layout.ground_height(u, 29.);
            for row in ((2. * y).ceil() as i32..58).rev() {
                let v = row as f32 * 0.5;
                let next = layout.ground_height(u, v);
                assert!((next - last).abs() < 0.25, "steep shoulder at {u},{v}: {next} vs {last}");
                last = next;
            }
        }
    }

    #[test]
    fn openings_share_the_sill_and_exit_but_have_distinct_flanks() {
        let start = |exit, scale, shape| {
            Layout::start(Design {
                exit,
                scale,
                shape: Some(shape),
                ..Design::default()
            })
        };
        let legacy = Layout::start(Design::default());
        let facility = start(Exit::Tunnel, Scale::Compact, [128; 8]);
        let terrace = start(Exit::Tunnel, Scale::Wide, [128; 8]);
        let beach = start(Exit::Pass, Scale::Wide, [128; 8]);
        let alpine = start(Exit::Pass, Scale::Compact, [128; 8]);
        for layout in [&facility, &terrace, &beach, &alpine] {
            assert_eq!(layout.ground_height(0., 0.), 4. / Z_UNITS);
            for u in [-9., 0., 16.] {
                for y in [-10., 10.] {
                    assert!((layout.ground_height(u, y) + 0.06).abs() < 0.001);
                }
            }
            for y in -192..=192 {
                let y = y as f32 * 0.5;
                assert_eq!(layout.sample(CANYON, y), legacy.sample(CANYON, y));
            }
        }
        assert!(facility.ground_height(0., -22.) > 10.);
        assert!(terrace.ground_height(0., -22.) < -6.);
        assert!(beach.ground_height(0., -22.).abs() < 3.);
        assert!(alpine.ground_height(35., -96.) > beach.ground_height(35., -96.) + 10.);
        let high = start(Exit::Tunnel, Scale::Compact, [255; 8]);
        assert!(high.ground_height(0., 22.) > facility.ground_height(0., 22.) + 5.);
    }

    #[test]
    fn channel_passes_under_the_pier_with_dry_sheet_edges() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let shore = Layout::destination(1, Design {
                    kind: Kind::Shore, side, shape: Some([byte; 8]), ..Design::default()
                });
                let height = |u, v| shore.ground_height(u, -shore.side() * v);
                for u in 136..=332 {
                    let u = u as f32 * 0.5;
                    assert!(height(u, 15.) > 0. && height(u, 62.) > 0.);
                }
                for v in 30..=124 {
                    let v = v as f32 * 0.5;
                    assert!(height(68., v) > 0. && height(166., v) > 0.);
                }
                assert!((22..48).any(|v| height(122., v as f32) < -0.5));
            }
        }
    }

    #[test]
    fn shaped_vistas_change_the_shelf_and_keep_the_drive_and_ports() {
        for side in [Side::North, Side::South] {
            let place = |kind, cut| {
                let mut shape = [128; 8];
                shape[5] = cut;
                Layout::destination(1, Design { kind, side, shape: Some(shape), ..Design::default() })
            };
            let freight = place(Kind::Freight, 128);
            let shore = place(Kind::Shore, 128);
            let landing = place(Kind::Landing, 128);
            let across = -96. * shore.side();
            let low = shore.ground_height(94., across);
            let shelf = landing.ground_height(94., across);
            assert!(shelf > low + 8.);
            assert!(freight.ground_height(94., across) > shelf + 12.);
            assert!(shore.ground_height(94., -across) > low + 30.);
            let offset = place(Kind::Freight, 0);
            assert!(offset.ground_height(94., across) > freight.ground_height(94., across) + 25.);
            for u in [0., 16., 45., 94., 148., 172., WIDTH] {
                for v in [-52., -34., 0., 34., 52.] {
                    assert!(freight.vista(u, v).is_none());
                }
            }
            for u in [0., 16., WIDTH - 84., WIDTH] {
                for v in [-96., -64., 64., 96.] {
                    assert!(freight.vista(u, v).is_none());
                }
            }
        }
    }

    #[test]
    fn shore_opens_across_the_pier_and_landing_steps_up_later_than_freight() {
        for index in 1..=MAX_INDEX {
            for side in [Side::North, Side::South] {
                let place = |kind| {
                    Layout::destination(
                        index,
                        Design {
                            kind,
                            side,
                            ..Design::default()
                        },
                    )
                };
                let shore = place(Kind::Shore);
                let freight = place(Kind::Freight);
                let landing = place(Kind::Landing);
                let y = 96. * shore.side();
                for u in 80..=130 {
                    let u = u as f32;
                    let low = shore.ground_height(u, -y);
                    assert!(low > DECK && low < 17.);
                    assert!(freight.ground_height(u, -y) > low + 8.);
                    assert!(landing.ground_height(u, -y) > low + 5.);
                }
                assert!(freight.ground_height(40., y) > landing.ground_height(40., y) + 6.);
            }
        }
    }

    #[test]
    fn turnout_and_return_recess_are_level_with_the_drive() {
        let canyon = Layout {
            index: 0,
            x: 0.,
            len: CANYON,
            design: Design::default(),
        };
        for u in 76..=100 {
            for y in 28..=39 {
                let z = canyon.ground_height(u as f32, -(y as f32));
                assert!((z - (BED - 3.)).abs() < 0.001);
            }
        }
        for kind in [Kind::Freight, Kind::Shore, Kind::Landing] {
            for side in [Side::North, Side::South] {
                let place = Layout::destination(
                    1,
                    Design {
                        kind,
                        side,
                        ..Design::default()
                    },
                );
                for u in 151..=169 {
                    for y in 0..=14 {
                        let z = place.ground_height(u as f32, y as f32 * place.side());
                        assert!((z - BED).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn upper_cliffs_show_both_beds_without_grass_islands() {
        let canyon = Layout {
            index: 0,
            x: 0.,
            len: CANYON,
            design: Design::default(),
        };
        let mut visible = [0usize; 2];
        for patch in canyon.ground().unwrap() {
            for (k, cell) in patch.weights.chunks_exact(4).enumerate() {
                if patch.z(k % CELLS, k / CELLS) > BED + 10. {
                    assert_eq!(cell[0], 0);
                    visible[usize::from(cell[2] > cell[1])] += 1;
                }
            }
        }
        assert!(visible.iter().all(|&cells| cells > 1000));
    }

    #[test]
    fn crown_saddle_stays_below_the_lookout() {
        let canyon = Layout {
            index: 0,
            x: 0.,
            len: CANYON,
            design: Design::default(),
        };
        // The old centre mound hid the plinth. Keep the central saddle
        // below the lookout, including its shoulders at either side.
        for u in 54..=100 {
            for y in -4..=4 {
                assert!(canyon.ground_height(u as f32, y as f32) < BED + 4.);
            }
        }
    }

    #[test]
    fn lookout_galleries_and_pier_retain_their_footings() {
        let canyon = Layout {
            index: 0,
            x: 0.,
            len: CANYON,
            design: Design::default(),
        };
        for u in 78..=102 {
            for y in 29..=39 {
                assert!((canyon.ground_height(u as f32, y as f32) - 9.).abs() < 0.001);
            }
        }
        let check_galleries = |layout: &Layout| {
            for back in 70..=80 {
                for y in 6..=14 {
                    for side in [-1., 1.] {
                        let height =
                            layout.ground_height(layout.len - back as f32, y as f32 * side);
                        assert!((height - BED).abs() < 0.001);
                    }
                }
            }
        };
        check_galleries(&canyon);
        for side in [Side::North, Side::South] {
            for scale in [Scale::Compact, Scale::Wide] {
                let shore = Layout {
                    index: 1,
                    x: CANYON,
                    len: WIDTH,
                    design: Design {
                        kind: Kind::Shore,
                        side,
                        scale,
                        ..Design::default()
                    },
                };
                check_galleries(&shore);
                for u in 116..=128 {
                    for y in 12..=48 {
                        let z = shore.ground_height(u as f32, -shore.side() * y as f32);
                        assert!((-3.9..=BED + 0.001).contains(&z), "pier at {u}, {y}: {z}");
                    }
                }
            }
        }
    }
}
