//! What a published particle system's particles hold this frame, read on
//! the CPU for `render.particles` (docs/extensions/agent/agent-api-render-checks.md,
//! "render.particles"). It evaluates a particle's size, alpha and colour
//! as the update's `evaluate` does (`particle_compute.wgsl`, from
//! `0x00224550`), so the numbers are the draw's own inputs, not a second
//! model. The set is read, never changed.

use crate::particle_set::System;
use crate::particle_system::{ColourProperty, Definition, GUEST, HELD, Property, Spawn, flag};

/// A value's smallest and largest over the particles; infinite and
/// negative-infinite when none contributed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    fn empty() -> Self {
        Self { min: f32::INFINITY, max: f32::NEG_INFINITY }
    }

    fn add(&mut self, v: f32) {
        // A NaN leaves the range alone: it would poison both ends.
        if v.is_finite() {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
    }

    /// Whether any value was added.
    pub fn is_set(&self) -> bool {
        self.min <= self.max
    }
}

/// A system's particles at the last published frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranges {
    /// `particle size * size_scale`, world units.
    pub size: Range,
    /// The alpha before the pack clamps it (`property * tint alpha`).
    pub alpha: Range,
    /// The packed colour's lanes as drawn: red, green, blue, 0 to 1.
    pub colour: [Range; 3],
    /// Seconds.
    pub age: Range,
    /// Age over lifetime, for particles with a lifetime.
    pub life: Range,
    /// The corners of the box around the particles' positions.
    pub bbox: [[f32; 3]; 2],
    /// The nearest particle to `eye`, when there is one.
    pub nearest: Option<f32>,
    /// Particles whose size or alpha is not above zero (they draw as
    /// nothing).
    pub invisible: usize,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn sample(curve: &[[f32; 4]; 4], x: f32) -> f32 {
    let at = |i: usize| curve[i / 4][i % 4];
    let t = x.clamp(0.0, 1.0) * 15.0;
    let i = (t as usize).min(14);
    lerp(at(i), at(i + 1), t - i as f32)
}

fn input(values: &[f32; 13], i: u32) -> f32 {
    values.get(i as usize).copied().unwrap_or(0.0)
}

fn modify(values: &[f32; 13], op: u32, i: u32, v: f32) -> f32 {
    if i >= 13 {
        return v;
    }
    let m = input(values, i);
    match op {
        1 => m + v,
        2 => m * v,
        _ => v,
    }
}

fn property(p: &Property, values: &[f32; 13]) -> f32 {
    let x = input(values, p.input);
    let r = input(values, p.range);
    let mut v = lerp(sample(&p.curve_lo, x), sample(&p.curve_hi, x), r);
    if p.map != 0 {
        v = p.lo + (p.hi - p.lo) * v.clamp(0.0, 1.0);
    }
    modify(values, p.modifier, p.modifier_input, v)
}

fn colour_of(p: &ColourProperty, values: &[f32; 13]) -> [f32; 3] {
    let x = input(values, p.input);
    let r = input(values, p.range);
    let v = modify(values, p.modifier, p.modifier_input, lerp(sample(&p.curve_lo, x), sample(&p.curve_hi, x), r));
    let t = v.clamp(0.0, 1.0) * 7.0;
    let i = (t as usize).min(6);
    let f = t - i as f32;
    let (a, b) = (p.gradient[i], p.gradient[i + 1]);
    [lerp(a[0], b[0], f), lerp(a[1], b[1], f), lerp(a[2], b[2], f)]
}

/// The unpacked tint, red in the low byte.
fn unpack(tint: u32) -> [f32; 3] {
    [0, 8, 16].map(|s| ((tint >> s) & 0xff) as f32 / 255.0)
}

/// A turn's fraction as `0x002490f4` wraps it.
fn wrap(v: f32) -> f32 {
    let f = v - v.trunc();
    if f < 0.0 { f + 1.0 } else { f }
}

/// One birth's size, alpha and colour lanes.
pub fn evaluate(d: &Definition, s: &Spawn) -> (f32, f32, [f32; 3]) {
    let life = if s.lifetime > 0.0 { s.age / s.lifetime } else { 0.0 };
    let mut h = [0.0; HELD];
    for (k, v) in h.iter_mut().enumerate() {
        let lane = d.held.lanes[k] as usize;
        if lane < GUEST {
            *v = s.guest[lane];
        }
    }
    let r = s.random;
    let values = [life, s.age, r[0], r[1], r[2], r[3], 1.0, 0.0, wrap(s.spin), h[0], h[1], h[2], h[3]];
    let mut rgb = colour_of(&d.colour, &values);
    let alpha = property(&d.alpha, &values) * d.tint[0];
    if d.flags & flag::PARTICLE_TINT != 0 {
        let t = unpack(s.tint);
        rgb = [rgb[0] * t[0], rgb[1] * t[1], rgb[2] * t[2]];
    }
    let lanes = [0, 1, 2].map(|i| (d.tint[i + 1] * rgb[i]).clamp(0.0, 1.0));
    (property(&d.size, &values) * d.size_scale, alpha, lanes)
}

/// `system`'s particles' ranges; `eye` is the camera's position.
pub fn ranges(system: &System, eye: Option<[f32; 3]>) -> Ranges {
    let mut out = Ranges {
        size: Range::empty(),
        alpha: Range::empty(),
        colour: [Range::empty(); 3],
        age: Range::empty(),
        life: Range::empty(),
        bbox: [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]],
        nearest: None,
        invisible: 0,
    };
    for s in &system.births {
        let (size, alpha, rgb) = evaluate(&system.definition, s);
        out.size.add(size);
        out.alpha.add(alpha);
        for (r, v) in out.colour.iter_mut().zip(rgb) {
            r.add(v);
        }
        out.age.add(s.age);
        if s.lifetime > 0.0 {
            out.life.add(s.age / s.lifetime);
        }
        for i in 0..3 {
            if s.position[i].is_finite() {
                out.bbox[0][i] = out.bbox[0][i].min(s.position[i]);
                out.bbox[1][i] = out.bbox[1][i].max(s.position[i]);
            }
        }
        if let Some(e) = eye {
            let d = (0..3).map(|i| (s.position[i] - e[i]).powi(2)).sum::<f32>().sqrt();
            if d.is_finite() {
                out.nearest = Some(out.nearest.map_or(d, |n| n.min(d)));
            }
        }
        if !(size > 0.0) || !(alpha > 0.0) {
            out.invisible += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle_compute::Blend;
    use crate::particle_set::{Origin, SpriteBitmap};
    use crate::particle_system::{CURVE, Input};
    use std::sync::Arc;

    fn system(size: Property, births: Vec<Spawn>) -> System {
        let mut d: Definition = bytemuck::Zeroable::zeroed();
        d.size = size;
        d.size_scale = 2.0;
        d.alpha = Property::constant(0.5);
        d.tint = [1.0, 1.0, 0.5, 0.25];
        d.colour = ColourProperty {
            input: Input::Zero as u32,
            range: Input::Zero as u32,
            modifier_input: u32::MAX,
            modifier: 0,
            curve_lo: [[0.0; 4]; 4],
            curve_hi: [[0.0; 4]; 4],
            gradient: [[1.0, 1.0, 1.0, 0.0]; 8],
        };
        d.held = Default::default();
        System {
            bitmap: Arc::new(SpriteBitmap { tag: 1, image: crate::gpu::Image::solid([255; 4]) }),
            definition: d,
            sprites: vec![],
            blend: Blend::Additive,
            births,
            origin: Origin::default(),
            first_person: None,
            born: None,
        }
    }

    #[test]
    fn ranges_follow_the_walks_size_alpha_colour_and_the_births_places() {
        // Size grows from 1 to 3 over life; the tint scales green and blue.
        let size = Property::curve(Input::Life, std::array::from_fn::<f32, CURVE, _>(|i| 1.0 + 2.0 * i as f32 / 15.0));
        let birth = |at: [f32; 3], age: f32| Spawn { position: at, age, lifetime: 2.0, ..Default::default() };
        let s = system(size, vec![birth([1.0, 2.0, 3.0], 0.0), birth([5.0, -2.0, 3.0], 2.0)]);
        let r = ranges(&s, Some([1.0, 2.0, 0.0]));
        assert_eq!((r.size.min, r.size.max), (2.0, 6.0), "size scale 2 over 1 to 3");
        assert_eq!((r.alpha.min, r.alpha.max), (0.5, 0.5));
        assert_eq!((r.colour[0].min, r.colour[1].max, r.colour[2].max), (1.0, 0.5, 0.25));
        assert_eq!((r.age.min, r.age.max, r.life.min, r.life.max), (0.0, 2.0, 0.0, 1.0));
        assert_eq!(r.bbox, [[1.0, -2.0, 3.0], [5.0, 2.0, 3.0]]);
        assert_eq!(r.nearest, Some(3.0));
        assert_eq!(r.invisible, 0);
        let zero = system(Property::constant(0.0), vec![birth([0.0; 3], 0.0)]);
        assert_eq!(ranges(&zero, None).invisible, 1, "size zero draws as nothing");
        assert_eq!(ranges(&zero, None).nearest, None);
    }
}
