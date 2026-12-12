//! Halo 3's area screen effects (`sefc`), as the screen effect stage plays
//! them (docs/games/h3/effects.md, "Area screen effects"): while an
//! effect part that names one lives, the frame is graded by what the tag
//! says (exposure, hue, saturation, contrast, gamma, a colour filter and a
//! floor), faded by the viewer's distance from the part, the effect's age
//! and how directly the view faces it.
//!
//! This module is the model, with no GPU object and no guest memory: the
//! falloff weight ([`Effect::weight`]), the grade it scales ([`Grade`]), the
//! live effects ([`Live`], fed by the sim's `PartKind::Screen` events) and the
//! per-pixel grade ([`Grade::apply`]) the post pass's shader is checked
//! against. The numbers' meanings are the tag's field tooltips (Halo 3's
//! tag editor): exposure boost is stops; hue left and right shift the hue
//! one way and the other, as a share of the hue circle; saturation raises
//! and desaturation lowers it; contrast turns about mid grey; gamma enhance
//! brightens the mid tones and gamma reduce darkens them; the colour filter
//! multiplies and the colour floor is subtracted. Each is scaled by the
//! effect's weight, so weight 0 is no change.

/// `flags` bit 0: the effect is off.
pub const DEBUG_DISABLE: u32 = 1;
/// `flags` bit 1: the effect reaches past its maximum distance (its falloff
/// function still fades it).
pub const OUTSIDE_RADIUS: u32 = 2;
/// `flags` bit 2: only the first-person view is graded.
pub const FIRST_PERSON_ONLY: u32 = 4;
/// `flags` bit 3: only a third-person view is graded.
pub const THIRD_PERSON_ONLY: u32 = 8;

/// At most this many effects live at once; a new one past it replaces the
/// oldest.
pub const MAX_LIVE: usize = 32;

/// A falloff function sampled over 0 to 1 (the loader samples the tag's
/// mapping function; none is one everywhere).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Falloff {
    samples: Vec<f32>,
}

impl Falloff {
    /// The sampled function; fewer than two samples is one everywhere.
    pub fn from_samples(samples: Vec<f32>) -> Self {
        Falloff { samples: if samples.len() < 2 { Vec::new() } else { samples } }
    }

    /// The function at `x` (clamped to 0 to 1), interpolated between its samples.
    pub fn at(&self, x: f32) -> f32 {
        if self.samples.is_empty() {
            return 1.0;
        }
        let f = x.clamp(0.0, 1.0) * (self.samples.len() - 1) as f32;
        let i = (f as usize).min(self.samples.len() - 2);
        let t = f - i as f32;
        self.samples[i] + (self.samples[i + 1] - self.samples[i]) * t
    }
}

/// The grade one effect asks at full weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub exposure_boost: f32,
    pub hue_left: f32,
    pub hue_right: f32,
    pub saturation: f32,
    pub desaturation: f32,
    pub contrast_enhance: f32,
    pub gamma_enhance: f32,
    pub gamma_reduce: f32,
    pub color_filter: [f32; 3],
    pub color_floor: [f32; 3],
}

impl Default for Grade {
    fn default() -> Self {
        Grade {
            exposure_boost: 0.0,
            hue_left: 0.0,
            hue_right: 0.0,
            saturation: 0.0,
            desaturation: 0.0,
            contrast_enhance: 0.0,
            gamma_enhance: 0.0,
            gamma_reduce: 0.0,
            color_filter: [1.0; 3],
            color_floor: [0.0; 3],
        }
    }
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Grade {
    /// `rgb` (linear, 0 to 1 and above) graded at `weight` (0 to 1): the
    /// exposure, then hue, saturation, contrast, gamma, the filter and the
    /// floor. Weight 0 returns `rgb`.
    pub fn apply(&self, rgb: [f32; 3], weight: f32) -> [f32; 3] {
        let w = weight.clamp(0.0, 1.0);
        if w == 0.0 {
            return rgb;
        }
        let gain = (self.exposure_boost * w).exp2();
        let mut c = rgb.map(|x| x * gain);
        // Hue: a turn about the grey axis by the net shift of the circle.
        let turn = (self.hue_left - self.hue_right) * w * std::f32::consts::TAU;
        if turn != 0.0 {
            let (s, k) = turn.sin_cos();
            let a = 1.0 / 3.0;
            let r = 3.0f32.sqrt() / 3.0;
            let m = [
                [k + (1.0 - k) * a, a * (1.0 - k) - r * s, a * (1.0 - k) + r * s],
                [a * (1.0 - k) + r * s, k + a * (1.0 - k), a * (1.0 - k) - r * s],
                [a * (1.0 - k) - r * s, a * (1.0 - k) + r * s, k + a * (1.0 - k)],
            ];
            c = [0, 1, 2].map(|i| m[i][0] * c[0] + m[i][1] * c[1] + m[i][2] * c[2]);
        }
        // Saturation about the pixel's own luminance.
        let sat = ((1.0 + self.saturation * w) * (1.0 - self.desaturation * w).max(0.0)).max(0.0);
        let l = luma(c);
        c = c.map(|x| l + (x - l) * sat);
        // Contrast about mid grey.
        let contrast = 1.0 + self.contrast_enhance * w;
        c = c.map(|x| 0.5 + (x - 0.5) * contrast);
        // Gamma: enhance brightens the mid tones, reduce darkens them.
        let exponent = 1.0 / (1.0 + (self.gamma_enhance - self.gamma_reduce) * w).max(0.05);
        c = c.map(|x| x.max(0.0).powf(exponent));
        // The filter multiplies and the floor is subtracted, each by weight.
        [0, 1, 2].map(|i| (c[i] * (1.0 + (self.color_filter[i] - 1.0) * w) - self.color_floor[i] * w).max(0.0))
    }
}

/// One element of a `sefc`: its reach, life and falloffs, and its grade.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub flags: u32,
    /// World units; 0 reaches nowhere (unless [`OUTSIDE_RADIUS`]).
    pub maximum_distance: f32,
    /// Seconds; 0 never ends.
    pub lifetime: f32,
    /// Over distance / maximum distance.
    pub distance_falloff: Falloff,
    /// Over age / lifetime.
    pub time_falloff: Falloff,
    /// Over how directly the view faces the part (0 away or beside, 1 straight at it).
    pub angle_falloff: Falloff,
    pub grade: Grade,
}

/// The viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub position: [f32; 3],
    /// A unit vector.
    pub forward: [f32; 3],
    pub first_person: bool,
}

impl Effect {
    /// The effect's weight, 0 to 1, for a viewer `view` of an effect placed at
    /// `origin` and `age` seconds old: 0 when it is off, for the other
    /// camera, past its life, or past its reach (unless [`OUTSIDE_RADIUS`]).
    pub fn weight(&self, origin: [f32; 3], age: f32, view: &View) -> f32 {
        if self.flags & DEBUG_DISABLE != 0
            || (self.flags & FIRST_PERSON_ONLY != 0 && !view.first_person)
            || (self.flags & THIRD_PERSON_ONLY != 0 && view.first_person)
            || (self.lifetime > 0.0 && age >= self.lifetime)
        {
            return 0.0;
        }
        let d = [origin[0] - view.position[0], origin[1] - view.position[1], origin[2] - view.position[2]];
        let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let reach = self.maximum_distance.max(0.0);
        if distance > reach && self.flags & OUTSIDE_RADIUS == 0 {
            return 0.0;
        }
        let over = if reach > 0.0 { distance / reach } else { 0.0 };
        let facing = if distance > 1e-6 {
            ((d[0] * view.forward[0] + d[1] * view.forward[1] + d[2] * view.forward[2]) / distance).max(0.0)
        } else {
            1.0
        };
        let life = if self.lifetime > 0.0 { age / self.lifetime } else { 0.0 };
        (self.distance_falloff.at(over) * self.time_falloff.at(life) * self.angle_falloff.at(facing)).clamp(0.0, 1.0)
    }
}

/// The effects playing: each with where and when it began.
#[derive(Clone, Debug, Default)]
pub struct Live {
    live: Vec<(Effect, [f32; 3], f32)>,
}

impl Live {
    /// Starts `effect` at `origin`, at time `now` seconds.
    pub fn start(&mut self, effect: Effect, origin: [f32; 3], now: f32) {
        if self.live.len() == MAX_LIVE {
            self.live.remove(0);
        }
        self.live.push((effect, origin, now));
    }

    /// Drops what has ended by `now`.
    pub fn prune(&mut self, now: f32) {
        self.live.retain(|(e, _, start)| e.lifetime <= 0.0 || now - start < e.lifetime);
    }

    /// How many are playing.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// The grades to apply this frame, oldest first: each effect's grade and
    /// its weight for `view` at `now`; an effect of weight 0 is left out.
    pub fn grades(&self, view: &View, now: f32) -> Vec<(Grade, f32)> {
        self.live
            .iter()
            .filter_map(|(e, origin, start)| {
                let w = e.weight(*origin, now - start, view);
                (w > 0.0).then_some((e.grade, w))
            })
            .collect()
    }

    /// `rgb` through every grade `grades` returns, in order.
    pub fn apply(&self, rgb: [f32; 3], view: &View, now: f32) -> [f32; 3] {
        self.grades(view, now).into_iter().fold(rgb, |c, (g, w)| g.apply(c, w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { position: [0.0; 3], forward: [1.0, 0.0, 0.0], first_person: true }
    }

    fn effect() -> Effect {
        Effect {
            flags: 0,
            maximum_distance: 10.0,
            lifetime: 2.0,
            distance_falloff: Falloff::from_samples(vec![1.0, 0.0]),
            time_falloff: Falloff::default(),
            angle_falloff: Falloff::default(),
            grade: Grade::default(),
        }
    }

    #[test]
    fn a_falloff_interpolates_and_none_is_one() {
        let f = Falloff::from_samples(vec![0.0, 1.0, 0.0]);
        assert_eq!((f.at(0.0), f.at(0.25), f.at(0.5), f.at(1.0), f.at(7.0)), (0.0, 0.5, 1.0, 0.0, 0.0));
        assert_eq!(Falloff::default().at(0.3), 1.0);
        assert_eq!(Falloff::from_samples(vec![0.4]).at(0.3), 1.0, "one sample is no function");
    }

    #[test]
    fn the_weight_fades_with_distance_and_ends_with_the_life() {
        let e = effect();
        assert_eq!(e.weight([0.0; 3], 0.0, &view()), 1.0);
        assert!((e.weight([5.0, 0.0, 0.0], 0.0, &view()) - 0.5).abs() < 1e-6);
        assert_eq!(e.weight([11.0, 0.0, 0.0], 0.0, &view()), 0.0, "past its reach");
        assert_eq!(e.weight([0.0; 3], 2.0, &view()), 0.0, "past its life");
        let forever = Effect { lifetime: 0.0, ..effect() };
        assert_eq!(forever.weight([0.0; 3], 1e6, &view()), 1.0);
        let outside = Effect { flags: OUTSIDE_RADIUS, distance_falloff: Falloff::default(), ..effect() };
        assert_eq!(outside.weight([30.0, 0.0, 0.0], 0.0, &view()), 1.0, "allowed outside the radius");
    }

    #[test]
    fn the_camera_and_the_off_flag_gate_it() {
        let third = View { first_person: false, ..view() };
        let first_only = Effect { flags: FIRST_PERSON_ONLY, ..effect() };
        assert_eq!((first_only.weight([0.0; 3], 0.0, &view()), first_only.weight([0.0; 3], 0.0, &third)), (1.0, 0.0));
        let third_only = Effect { flags: THIRD_PERSON_ONLY, ..effect() };
        assert_eq!((third_only.weight([0.0; 3], 0.0, &view()), third_only.weight([0.0; 3], 0.0, &third)), (0.0, 1.0));
        assert_eq!(Effect { flags: DEBUG_DISABLE, ..effect() }.weight([0.0; 3], 0.0, &view()), 0.0);
    }

    #[test]
    fn the_angle_falloff_reads_how_directly_the_view_faces_the_part() {
        let e = Effect { angle_falloff: Falloff::from_samples(vec![0.0, 1.0]), distance_falloff: Falloff::default(), ..effect() };
        assert!((e.weight([5.0, 0.0, 0.0], 0.0, &view()) - 1.0).abs() < 1e-6, "straight at it");
        assert!(e.weight([0.0, 5.0, 0.0], 0.0, &view()).abs() < 1e-6, "beside it");
        assert_eq!(e.weight([-5.0, 0.0, 0.0], 0.0, &view()), 0.0, "behind the view");
    }

    #[test]
    fn a_grade_at_weight_zero_changes_nothing_and_each_number_does_its_part() {
        let rgb = [0.2, 0.4, 0.6];
        let none = Grade::default();
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(close(none.apply(rgb, 1.0), rgb), "a neutral grade is a no-op to rounding");
        assert_eq!(Grade { exposure_boost: 5.0, ..none }.apply(rgb, 0.0), rgb);
        // One stop doubles.
        let up = Grade { exposure_boost: 1.0, ..none }.apply(rgb, 1.0);
        assert!(up.iter().zip(rgb).all(|(a, b)| (a - 2.0 * b).abs() < 1e-6), "{up:?}");
        // Full desaturation is grey: the luminance in every channel.
        let grey = Grade { desaturation: 1.0, ..none }.apply(rgb, 1.0);
        assert!(grey.iter().all(|&x| (x - luma(rgb)).abs() < 1e-6), "{grey:?}");
        // A filter of zero red, half weight, halves the red; a floor subtracts.
        let filtered = Grade { color_filter: [0.0, 1.0, 1.0], ..none }.apply(rgb, 0.5);
        assert!(close(filtered, [0.1, 0.4, 0.6]), "{filtered:?}");
        let floored = Grade { color_floor: [0.5, 0.0, 0.0], ..none }.apply(rgb, 1.0);
        assert!(close(floored, [0.0, 0.4, 0.6]), "the floor stops at zero: {floored:?}");
        // A full turn of the hue circle is the same colour; a third turn rotates the channels.
        let full = Grade { hue_left: 1.0, ..none }.apply(rgb, 1.0);
        assert!(full.iter().zip(rgb).all(|(a, b)| (a - b).abs() < 1e-5), "{full:?}");
        let third = Grade { hue_left: 1.0 / 3.0, ..none }.apply(rgb, 1.0);
        assert!((third[0] - 0.6).abs() < 1e-5 && (third[1] - 0.2).abs() < 1e-5 && (third[2] - 0.4).abs() < 1e-5, "{third:?}");
        // Contrast stretches about mid grey; gamma enhance brightens the mid tones.
        let hard = Grade { contrast_enhance: 1.0, ..none }.apply([0.25, 0.5, 0.75], 1.0);
        assert!((hard[0] - 0.0).abs() < 1e-6 && (hard[1] - 0.5).abs() < 1e-6 && (hard[2] - 1.0).abs() < 1e-6, "{hard:?}");
        assert!(Grade { gamma_enhance: 1.0, ..none }.apply([0.25; 3], 1.0)[0] > 0.25);
        assert!(Grade { gamma_reduce: 1.0, ..none }.apply([0.25; 3], 1.0)[0] < 0.25);
    }

    #[test]
    fn live_effects_start_end_and_apply_in_order() {
        let mut live = Live::default();
        let tint = Grade { color_floor: [0.1, 0.1, 0.1], ..Grade::default() };
        let e = Effect { grade: tint, distance_falloff: Falloff::default(), ..effect() };
        live.start(e.clone(), [0.0; 3], 1.0);
        live.start(Effect { lifetime: 0.0, ..e }, [100.0, 0.0, 0.0], 1.0);
        assert_eq!(live.len(), 2);
        // The second is past its reach; the first grades.
        let out = live.apply([0.5; 3], &view(), 1.5);
        assert!(out.iter().all(|&x| (x - 0.4).abs() < 1e-6), "{out:?}");
        live.prune(3.5);
        assert_eq!(live.len(), 1, "the first ended at its life");
        for k in 0..(MAX_LIVE + 5) {
            live.start(effect(), [0.0; 3], k as f32);
        }
        assert_eq!(live.len(), MAX_LIVE);
    }
}
