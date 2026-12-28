//! The clouds with depth taken hold of in the sky itself
//! (docs/apps/studio/clouds-editor.md, "In the sky"): the marks a picture
//! draws round the clouds that are looked at, and what a drag on one of them,
//! or on a cloud, makes of the layer. One drag is one step of Undo.
//!
//! ```text
//!            | top: how deep they are
//!            |
//!      . - ~ + ~ - .        edge: how large one is, with four squares
//!    [ ]     mid ---> wind   where they go, and how fast
//!      ' - _____ - '
//!   ( reach, further out )  how much of the sky is cloud
//! ```
//!
//! The marks lie flat on the clouds' base, round the place the picture looks
//! at, so they are as large to the eye as a cloud there. They are answered as
//! ways from the eye. A drag is worked out from the layer it began on, so it
//! never drifts.
//!
//! The renderer reads the weather at a place plus `offset` plus the wind's
//! drift, so the clouds go against both: a drag takes the way it went off
//! `offset`, and the arrow points against `wind`.
use sky_clouds::SkyClouds;

use super::App;
use super::clouds;
use super::clouds_home::{self, Home};

type Vec2 = [f32; 2];
type Vec3 = [f32; 3];

/// The marks' place is looked for no lower over the horizon than this, and a
/// drag goes no lower than this, in degrees.
const MARKS_UP: f32 = 12.0;
const DRAG_UP: f32 = 3.0;
/// The ring of the cover, in edges, with no cloud and with the sky full.
const REACH: [f32; 2] = [1.25, 3.0];
/// The arrow's length, in edges, with no wind and with the most.
const ARROW: [f32; 2] = [0.35, 2.6];
/// The most wind, world units a second. A mark can set no more.
pub const WIND_MAX: f32 = 20.0;
/// So little wind that nothing is seen to move. It keeps the way the clouds
/// are drawn out, which none does not.
const CALM: f32 = 0.01;
const DEEP: [f32; 2] = [20.0, 6_000.0];
/// How far the base can be over or under the eye.
const FAR: [f32; 2] = [100.0, 20_000.0];
/// The noises whose sizes together are how large the clouds are, and their
/// ends.
const SIZES: [(&str, [f32; 2]); 3] =
    [("shape_size", [100.0, 20_000.0]), ("detail_size", [10.0, 4_000.0]), ("weather_size", [1_000.0, 400_000.0])];
/// An eye further than this from the level's middle looks at it from outside.
const OUTSIDE: f32 = 4_000.0;
const POINTS: usize = 48;

/// Why the clouds do not go where they are dragged.
pub const PAINTED: &str = "The painted sky says where these clouds are. Give them a shape of their own first";

/// Why the painted clouds of a sky are not moved, and have no depth to drag.
pub const FLAT: &str = "These clouds are painted on the sky: change how much, how large and how they blow. A build gives them their depth";

/// What a drag has hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudGrip {
    /// A cloud: they all go with the pointer.
    Body,
    /// A square of the edge.
    Size,
    /// The handle on the outer ring.
    Cover,
    /// The end of the stem.
    Depth,
    /// The arrow's tip.
    Wind,
}

/// The marks, each a way from the eye, of length 1.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudMarks {
    pub mid: Vec3,
    /// Round one cloud.
    pub edge: Vec<Vec3>,
    /// On the edge: away from the eye, to the left, near it, to the right.
    pub size: [Vec3; 4],
    /// Further out, the more of the sky is cloud.
    pub reach: Vec<Vec3>,
    /// On the outer ring.
    pub cover: Vec3,
    /// Over the middle, at the clouds' top.
    pub top: Vec3,
    /// The arrow goes from the middle to here, the way the clouds go.
    pub wind: Vec3,
}

/// A drag that goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    grip: CloudGrip,
    /// The layer it began on, taken nearer or further by the wheel since.
    start: SkyClouds,
    eye: Vec3,
    round: Round,
    /// Where it took hold, on the clouds' base.
    from: Vec2,
    /// It has changed something, and so has its step of Undo.
    begun: bool,
}

/// Where the marks lie: the middle on the base, and how large the edge is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Round {
    mid: Vec2,
    radius: f32,
}

fn length(v: Vec2) -> f32 {
    v[0].hypot(v[1])
}

fn off(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn way_to(eye: Vec3, at: Vec3) -> Vec3 {
    let v = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let long = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    v.map(|c| c / long)
}

/// Where a way from `eye` meets the clouds' base, looked for at least `least`
/// degrees from the level. `None` for an eye in the base itself.
fn on_base(layer: &SkyClouds, eye: Vec3, way: Vec3, least: f32) -> Option<Vec2> {
    let over = layer.altitude - eye[2];
    if over.abs() < 1.0 {
        return None;
    }
    let flat = length([way[0], way[1]]);
    let round = if flat > 1e-5 { [way[0] / flat, way[1] / flat] } else { [1.0, 0.0] };
    // From over the clouds they are looked down at.
    let up = (way[2] * over.signum()).atan2(flat).to_degrees().clamp(least, 90.0);
    let far = if up >= 89.99 { 0.0 } else { over.abs() / up.to_radians().tan() };
    Some([eye[0] + round[0] * far, eye[1] + round[1] * far])
}

fn round_at(layer: &SkyClouds, eye: Vec3, way: Vec3) -> Option<Round> {
    if length([eye[0], eye[1]]) > OUTSIDE {
        return None;
    }
    let mid = on_base(layer, eye, way, MARKS_UP)?;
    Some(Round { mid, radius: (layer.shape_size * 0.5).max(1.0) })
}

/// The way the clouds go, and how fast.
pub fn goes(wind: Vec2) -> (Vec2, f32) {
    let speed = length(wind);
    if speed > 0.0 { ([-wind[0] / speed, -wind[1] / speed], speed) } else { ([-1.0, 0.0], 0.0) }
}

/// The fields that make the clouds as large as `size`, with all the parts of
/// them as much larger.
pub fn sized(layer: &SkyClouds, size: f32) -> Vec<(&'static str, f32)> {
    let times = size / layer.shape_size.max(1e-3);
    SIZES.iter().filter_map(|(field, [lo, hi])| Some((*field, (layer.field(field)? * times).clamp(*lo, *hi)))).collect()
}

/// The way the clouds go in degrees (0 is +x, 90 is +y), and how fast.
pub fn blows(layer: &SkyClouds) -> (f32, f32) {
    let ([x, y], speed) = goes(layer.wind);
    (y.atan2(x).to_degrees().rem_euclid(360.0), if speed <= CALM * 1.01 { 0.0 } else { speed })
}

/// The wind of [`blows`]. With no speed it keeps its way, as the clouds are
/// drawn out along it.
pub fn blown(azimuth: f32, speed: f32) -> [(&'static str, f32); 2] {
    let ((sin, cos), speed) = (azimuth.to_radians().sin_cos(), speed.max(CALM));
    [("wind.x", -cos * speed), ("wind.y", -sin * speed)]
}

fn between([lo, hi]: [f32; 2], share: f32) -> f32 {
    lo + (hi - lo) * share.clamp(0.0, 1.0)
}

fn share([lo, hi]: [f32; 2], at: f32) -> f32 {
    ((at - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// The marks of `layer` round the place a picture from `eye` looks at with
/// `way`. `None` from outside the level, which has the sky as a small thing.
pub fn marks(layer: &SkyClouds, eye: Vec3, way: Vec3) -> Option<CloudMarks> {
    let Round { mid, radius } = round_at(layer, eye, way)?;
    let base = layer.altitude;
    let at = |by: Vec2, long: f32, z: f32| way_to(eye, [mid[0] + by[0] * long, mid[1] + by[1] * long, z]);
    let ring = |long: f32| -> Vec<Vec3> {
        (0..POINTS)
            .map(|n| {
                let (s, c) = (n as f32 / POINTS as f32 * std::f32::consts::TAU).sin_cos();
                at([c, s], long, base)
            })
            .collect()
    };
    let out = off(mid, [eye[0], eye[1]]);
    let far = length(out);
    let ahead = if far > 1.0 { [out[0] / far, out[1] / far] } else { [1.0, 0.0] };
    let left = [-ahead[1], ahead[0]];
    let back = |v: Vec2| v.map(|c| -c);
    let reach = radius * between(REACH, layer.coverage);
    // Near the eye and to its right, where nothing else of the marks is.
    let near = [(-ahead[0] - left[0]) * std::f32::consts::FRAC_1_SQRT_2, (-ahead[1] - left[1]) * std::f32::consts::FRAC_1_SQRT_2];
    let (goes, speed) = goes(layer.wind);
    Some(CloudMarks {
        mid: at([0.0; 2], 0.0, base),
        edge: ring(radius),
        size: [ahead, left, back(ahead), back(left)].map(|by| at(by, radius, base)),
        reach: ring(reach),
        cover: at(near, reach, base),
        top: at([0.0; 2], 0.0, base + layer.thickness),
        wind: at(goes, radius * between(ARROW, speed / WIND_MAX), base),
    })
}

/// The fields a drag sets with the pointer at `way`. `level`: the clouds go
/// round the eye and neither nearer nor further.
fn pulled(held: &Held, way: Vec3, level: bool) -> Vec<(&'static str, f32)> {
    let (s, Round { mid, radius }) = (&held.start, held.round);
    let Some(to) = on_base(s, held.eye, way, DRAG_UP) else { return Vec::new() };
    let eye = [held.eye[0], held.eye[1]];
    match held.grip {
        CloudGrip::Body => {
            let (was, now) = (off(held.from, eye), off(to, eye));
            let now = match length(now) {
                far if level && far > 1e-3 => now.map(|c| c * length(was) / far),
                _ => now,
            };
            vec![("offset.x", s.offset[0] + was[0] - now[0]), ("offset.y", s.offset[1] + was[1] - now[1])]
        }
        CloudGrip::Size => {
            let times = length(off(to, mid)) / length(off(held.from, mid)).max(1e-3);
            // All three grow alike, as far as each of them can.
            let times = SIZES.iter().fold(times, |times, (field, [lo, hi])| {
                let is = s.field(field).unwrap_or(1.0).max(1e-3);
                times.clamp((lo / is).min(1.0), (hi / is).max(1.0))
            });
            let mut out: Vec<_> = SIZES.iter().map(|(field, _)| (*field, s.field(field).unwrap_or(1.0) * times)).collect();
            // The cloud under the marks stays there.
            out.push(("offset.x", (mid[0] + s.offset[0]) * times - mid[0]));
            out.push(("offset.y", (mid[1] + s.offset[1]) * times - mid[1]));
            out
        }
        CloudGrip::Cover => vec![(clouds::COVERAGE, share(REACH, length(off(to, mid)) / radius))],
        CloudGrip::Depth => {
            let far = length(off(mid, eye));
            let flat = length([way[0], way[1]]).max(1e-4);
            let z = held.eye[2] + far * way[2] / flat;
            vec![("thickness", (z - s.altitude).clamp(DEEP[0], DEEP[1]))]
        }
        CloudGrip::Wind => {
            let v = off(to, mid);
            let long = length(v);
            if long < 1e-3 {
                return Vec::new();
            }
            let speed = (share(ARROW, long / radius) * WIND_MAX).max(CALM);
            vec![("wind.x", -v[0] / long * speed), ("wind.y", -v[1] / long * speed)]
        }
    }
}

/// `layer` so many times as far from `eye` and as many times as large: it
/// looks as large, in the same place, and is as thick to look through.
fn taken(layer: &SkyClouds, eye: Vec3, times: f32) -> SkyClouds {
    let over = layer.altitude - eye[2];
    let ends = [FAR[0] / over.abs().max(1e-3), FAR[1] / over.abs().max(1e-3)];
    let times = times.clamp(ends[0].min(1.0), ends[1].max(1.0));
    let mut out = *layer;
    out.altitude = eye[2] + over * times;
    out.thickness *= times;
    out.density /= times;
    for (field, _) in SIZES {
        out.set_field(field, layer.field(field).unwrap_or(1.0) * times);
    }
    out.offset = [0, 1].map(|n| layer.offset[n] * times + eye[n] * (times - 1.0));
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The clouds as they are changed, and the eye they are seen from: a sky
    /// that is painted is the same from everywhere in the level.
    fn clouds_seen(&mut self, eye: Vec3) -> Option<(Home, SkyClouds, Vec3)> {
        let home = clouds_home::home(self).ok()?;
        let layer = home.now(self)?;
        let eye = if home.is_flat() { [0.0; 3] } else { eye };
        Some((home, layer, eye))
    }

    /// The marks of the clouds for a picture from `eye` that looks `way`.
    /// `None` with no clouds, hidden ones, or an eye outside the level.
    pub fn cloud_marks(&mut self, eye: Vec3, way: Vec3) -> Option<CloudMarks> {
        if clouds::hidden(self) {
            return None;
        }
        let (_, layer, eye) = self.clouds_seen(eye)?;
        // They stand still while one of them is dragged.
        let held = self.pairing.environment.cloud_hold.filter(|h| h.grip != CloudGrip::Body);
        let way = held.map_or(way, |h| way_to(eye, [h.round.mid[0], h.round.mid[1], h.start.altitude]));
        marks(&layer, eye, way)
    }

    /// Why a drag on a cloud moves none of them.
    pub fn clouds_stay(&mut self) -> Option<&'static str> {
        let home = clouds_home::home(self).ok()?;
        let layer = home.now(self)?;
        match &home {
            Home::Tag(tag) => tag.stays().or(tag.painting_places(&layer).then_some(PAINTED)),
            _ => Some(FLAT),
        }
    }

    /// Why a drag on one of their marks does nothing.
    pub fn clouds_grip_off(&mut self, grip: CloudGrip) -> Option<&'static str> {
        let home = clouds_home::home(self).ok()?;
        let layer = home.now(self)?;
        let Home::Tag(tag) = &home else {
            return matches!(grip, CloudGrip::Body | CloudGrip::Depth).then_some(FLAT);
        };
        let placed = matches!(grip, CloudGrip::Body | CloudGrip::Size | CloudGrip::Cover) && tag.painting_places(&layer);
        tag.stays().or(placed.then_some(PAINTED))
    }

    /// Takes hold of `grip` of the clouds, with the pointer at `way` in a
    /// picture from `eye`. For a mark, `middle` is the way the picture looks:
    /// the one it asked [`App::cloud_marks`] with.
    pub fn clouds_hold(&mut self, grip: CloudGrip, eye: Vec3, way: Vec3, middle: Vec3) -> Result<(), String> {
        if let Some(why) = self.clouds_grip_off(grip) {
            return Err(why.to_owned());
        }
        let (_, start, eye) = self.clouds_seen(eye).ok_or("The level has no clouds to take hold of")?;
        const INSIDE: &str = "The clouds cannot be taken hold of from here";
        let round = round_at(&start, eye, middle).ok_or(INSIDE)?;
        let from = on_base(&start, eye, way, DRAG_UP).ok_or(INSIDE)?;
        self.pairing.environment.cloud_hold = Some(Held { grip, start, eye, round, from, begun: false });
        Ok(())
    }

    /// What of the clouds is held.
    pub fn clouds_held(&self) -> Option<CloudGrip> {
        self.pairing.environment.cloud_hold.map(|h| h.grip)
    }

    /// The pointer is at `way` now. `level`: a cloud goes round the eye, and
    /// neither nearer nor further.
    pub fn clouds_pull(&mut self, way: Vec3, level: bool) -> Result<(), String> {
        let Some(held) = self.pairing.environment.cloud_hold else { return Ok(()) };
        let fields = pulled(&held, way, level);
        if fields.is_empty() {
            return Ok(());
        }
        self.clouds_put(&fields, !held.begun)?;
        self.clouds_began();
        Ok(())
    }

    fn clouds_put(&mut self, fields: &[(&str, f32)], begin: bool) -> Result<(), String> {
        let home = clouds_home::home(self)?;
        // A painted layer has one size and no place of its own.
        let fields: Vec<(&str, Option<f32>)> = fields.iter().filter(|(field, _)| home.off(field).is_none()).map(|(field, v)| (*field, Some(*v))).collect();
        home.set(self, &fields, "clouds in the sky", begin)
    }

    fn clouds_began(&mut self) {
        if let Some(held) = &mut self.pairing.environment.cloud_hold {
            held.begun = true;
        }
    }

    /// Takes the clouds that are held so many times as far off. They look as
    /// large and stand where they stood.
    pub fn clouds_wheel(&mut self, times: f32) -> Result<(), String> {
        let Some(held) = self.pairing.environment.cloud_hold.filter(|h| h.grip == CloudGrip::Body) else { return Ok(()) };
        if !(times.is_finite() && times > 0.0) {
            return Ok(());
        }
        let start = taken(&held.start, held.eye, times);
        let by = (start.altitude - held.eye[2]) / (held.start.altitude - held.eye[2]);
        let from = [0, 1].map(|n| held.eye[n] + (held.from[n] - held.eye[n]) * by);
        let fields: Vec<(&str, f32)> = clouds::changed(&held.start, &start).into_iter().filter_map(|f| Some((f, start.field(f)?))).collect();
        if fields.is_empty() {
            return Ok(());
        }
        self.clouds_put(&fields, !held.begun)?;
        let radius = held.round.radius * by;
        self.pairing.environment.cloud_hold = Some(Held { start, from, round: Round { radius, ..held.round }, begun: true, ..held });
        Ok(())
    }

    /// The drag is over. `put_back`: all of it is as it was before.
    pub fn clouds_let_go(&mut self, put_back: bool) {
        let Some(held) = self.pairing.environment.cloud_hold.take() else { return };
        if !put_back || !held.begun {
            return;
        }
        let back = if self.clouds_flat() {
            let was: Vec<(&str, f32)> = sky_clouds::FIELDS.iter().filter_map(|(field, _)| Some((*field, held.start.field(field)?))).collect();
            self.clouds_put(&was, false)
        } else {
            clouds::take_back(self)
        };
        if let Err(why) = back {
            self.error(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: Vec3 = [10.0, -20.0, 5.0];

    fn layer() -> SkyClouds {
        SkyClouds { altitude: 1_505.0, thickness: 700.0, shape_size: 1_000.0, coverage: 0.4, wind: [3.0, -4.0], offset: [120.0, 40.0], ..SkyClouds::default() }
    }

    fn way(round: f32, up: f32) -> Vec3 {
        sky_edit::way(round, up)
    }

    fn held(grip: CloudGrip, start: SkyClouds, from: Vec3) -> Held {
        let round = round_at(&start, EYE, way(30.0, 40.0)).unwrap();
        Held { grip, start, eye: EYE, round, from: on_base(&start, EYE, from, DRAG_UP).unwrap(), begun: false }
    }

    fn after(held: &Held, to: Vec3) -> SkyClouds {
        let mut out = held.start;
        for (field, v) in pulled(held, to, false) {
            assert!(out.set_field(field, v), "{field}");
        }
        assert_eq!(out.check(), Ok(()));
        out
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-3 * b.abs().max(1.0)
    }

    /// Where the weather a way meets is read, in tiles.
    fn weather(layer: &SkyClouds, way: Vec3) -> Vec2 {
        let at = on_base(layer, EYE, way, DRAG_UP).unwrap();
        [0, 1].map(|n| (at[n] + layer.offset[n]) / layer.weather_size)
    }

    fn same(a: Vec2, b: Vec2) -> bool {
        length(off(a, b)) < 1e-4
    }

    #[test]
    fn a_wind_is_the_way_they_go_and_how_fast() {
        for (azimuth, speed) in [(0.0, 4.0), (90.0, 12.0), (250.0, 0.5), (130.0, 0.0)] {
            let mut layer = layer();
            for (field, v) in blown(azimuth, speed) {
                assert!(layer.set_field(field, v));
            }
            let (a, s) = blows(&layer);
            assert!((a - azimuth).abs() < 0.01 && (s - speed).abs() < 0.001, "{azimuth} {speed}: {a} {s}");
        }
    }

    #[test]
    fn a_size_is_that_of_all_their_parts() {
        let start = layer();
        let twice = sized(&start, start.shape_size * 2.0);
        assert_eq!(twice.len(), SIZES.len());
        assert!(twice.iter().all(|(f, v)| near(*v, start.field(f).unwrap() * 2.0)));
    }

    #[test]
    fn the_cloud_that_was_taken_goes_with_the_pointer() {
        let (from, to) = (way(20.0, 35.0), way(50.0, 22.0));
        let held = held(CloudGrip::Body, layer(), from);
        assert!(same(weather(&after(&held, to), to), weather(&held.start, from)));
        assert_eq!(after(&held, from).offset.map(f32::round), [120.0, 40.0], "with no way gone it stays");
    }

    #[test]
    fn held_level_a_cloud_goes_round_and_no_nearer() {
        let held = held(CloudGrip::Body, layer(), way(20.0, 35.0));
        let mut out = held.start;
        for (field, v) in pulled(&held, way(50.0, 22.0), true) {
            out.set_field(field, v);
        }
        assert!(same(weather(&out, way(50.0, 35.0)), weather(&held.start, way(20.0, 35.0))));
    }

    #[test]
    fn a_square_makes_them_larger_and_leaves_the_one_that_is_marked() {
        let start = layer();
        let marks = marks(&start, EYE, way(30.0, 40.0)).unwrap();
        let held = held(CloudGrip::Size, start, marks.size[1]);
        let larger = after(&held, marks.reach[0]);
        let times = larger.shape_size / start.shape_size;
        assert!(times > 1.5, "{times}");
        assert!(near(larger.weather_size / start.weather_size, times) && near(larger.detail_size / start.detail_size, times));
        assert!(same(weather(&larger, marks.mid), weather(&start, marks.mid)));
    }

    /// Each handle dragged from where it is drawn to where it is drawn for
    /// another value gives that value.
    #[test]
    fn a_handle_is_where_its_value_is() {
        let start = layer();
        let look = way(30.0, 40.0);
        let marks_of = |l: &SkyClouds| marks(l, EYE, look).unwrap();
        let other = SkyClouds { coverage: 0.8, thickness: 1_500.0, wind: [-6.0, 8.0], ..start };
        let (from, to) = (marks_of(&start), marks_of(&other));
        assert!(near(after(&held(CloudGrip::Cover, start, from.cover), to.cover).coverage, 0.8));
        assert!(near(after(&held(CloudGrip::Depth, start, from.top), to.top).thickness, 1_500.0));
        let wind = after(&held(CloudGrip::Wind, start, from.wind), to.wind).wind;
        assert!((wind[0] + 6.0).abs() < 0.05 && (wind[1] - 8.0).abs() < 0.05, "{wind:?}");
    }

    #[test]
    fn the_arrow_points_the_way_they_go() {
        let (goes, speed) = goes([3.0, -4.0]);
        assert_eq!((goes, speed), ([-0.6, 0.8], 5.0));
    }

    #[test]
    fn the_wheel_takes_them_off_and_they_look_the_same() {
        let start = layer();
        let further = taken(&start, EYE, 2.0);
        for w in [way(20.0, 35.0), way(-100.0, 60.0)] {
            assert!(same(weather(&further, w), weather(&start, w)));
        }
        assert!(near(further.altitude - EYE[2], 2.0 * (start.altitude - EYE[2])));
        assert!(near(further.thickness * further.density, start.thickness * start.density));
        assert!(taken(&start, EYE, 1e6).altitude <= FAR[1] + EYE[2] + 1.0);
    }

    #[test]
    fn the_marks_are_over_the_horizon_and_under_it_for_clouds_below() {
        let over = marks(&layer(), EYE, way(30.0, -10.0)).unwrap();
        assert!(over.mid[2] > 0.2 && over.edge.iter().chain(&over.reach).all(|w| w[2] > 0.0));
        let below = SkyClouds { altitude: -760.0, ..layer() };
        assert!(marks(&below, EYE, way(30.0, 10.0)).unwrap().mid[2] < -0.2);
        assert_eq!(marks(&layer(), [9_000.0, 0.0, 5.0], way(30.0, 40.0)), None, "seen from outside");
    }
}
