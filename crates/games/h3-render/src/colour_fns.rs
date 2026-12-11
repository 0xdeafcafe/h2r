//! The self-illumination colours that move with time
//! (docs/games/h3/materials.md, "Colour functions").
//!
//! A material's `animated_parameters` of type colour are stored as
//! [`ColourFn`]s; each frame this module evaluates them at the camera
//! block's clock and writes the three colours' rgb into the material's
//! batch uniform (`standard.wgsl`'s `illum_color`, `glow_b`, `glow_c`).
//! A periodic function and a transition are the engine's own curve
//! evaluator (`tags::effects::function`, `Function::evaluate_with`) over
//! the engine's wave tables when a game has installed them
//! ([`Tables::engine`]), so the baked noise waves (wander, jitter) have
//! their values where the game runs; a multi-spline is [`ColourFn::piece_at`]
//! (over `fract(t / period)` for the clock, [`ColourFn::ramp_at`]).
//!
//! A function of an object function (`ColourFn::input`) reads that
//! function's value where it reads the clock: the object stage gives each
//! draw's ([`Live::with_inputs`]), a material of the world gives none (0).

use h3_tags::shader::{ColourFn, Halo3Shader};
use native_render::family::Write;
use tags::effects::function::{Function, FunctionType, Tables};

/// Where the three colours' rgb sit in the batch block, in floats:
/// `illum_color` (`SelfIllum::color`), `glow_b`, `glow_c`
/// (`SelfIllum::colors`).
pub const SLOTS: [usize; 3] = [64, super::world::GLOW, super::world::GLOW + 4];

/// The graph position (0 to 1) of `f` at `t`, the clock in seconds or, for
/// a function of an object function, that function's value: a
/// multi-spline's, the engine's transition curve between `from` and `to`,
/// or the engine's periodic curve of `frequency * t + phase` between
/// `from` and `to`, clamped as the engine clamps.
pub fn position(f: &ColourFn, t: f32, tables: &Tables) -> f32 {
    if f.piece_count > 0 {
        return if f.input == 0 { f.ramp_at(t) } else { f.piece_at(t) };
    }
    if f.transition {
        let mut payload = Vec::with_capacity(16);
        for w in [f.from, f.to, f.from, f.to] {
            payload.extend_from_slice(&w.to_le_bytes());
        }
        let curve = Function { kind: FunctionType::Transition, flags: 0, sub_types: [f.wave, f.wave], range: [0.0, 1.0], unknown_0c: [0; 8], payload };
        let y = curve.evaluate_with(t, 0.0, tables);
        return if y.is_nan() { f.from.clamp(0.0, 1.0) } else { y };
    }
    if !f.periodic {
        return f.ramp_at(t);
    }
    let mut payload = Vec::with_capacity(32);
    for w in [f.frequency, f.phase, f.from, f.to, f.frequency, f.phase, f.from, f.to] {
        payload.extend_from_slice(&w.to_le_bytes());
    }
    let curve = Function { kind: FunctionType::Periodic, flags: 0, sub_types: [f.wave, f.wave], range: [0.0, 1.0], unknown_0c: [0; 8], payload };
    let y = curve.evaluate_with(t, 0.0, tables);
    if y.is_nan() { f.from.clamp(0.0, 1.0) } else { y }
}

/// The colour of `f` at `t` seconds.
pub fn colour_at(f: &ColourFn, t: f32, tables: &Tables) -> [f32; 3] {
    f.graph(position(f, t, tables))
}

/// A batch uniform whose colours move: its buffer and their functions.
pub struct Live {
    buffer: wgpu::Buffer,
    fns: [Option<ColourFn>; 3],
    /// Each function's object function value, in `0..=steps`
    /// ([`Live::with_inputs`]); none reads 0.
    inputs: [Option<f32>; 3],
}

impl Live {
    /// The moving colours of `shader`, whose batch block is `buffer`;
    /// `None` for a material whose colours hold still.
    pub fn of(shader: &Halo3Shader, buffer: &wgpu::Buffer) -> Option<Self> {
        shader.self_illum.as_ref()?;
        shader.colour_fns.iter().any(Option::is_some).then(|| Self { buffer: buffer.clone(), fns: shader.colour_fns, inputs: [None; 3] })
    }

    /// This with each function's object function value (`step` of `steps`:
    /// the object stage's quantised draw values).
    pub fn with_inputs(mut self, steps: [Option<u8>; 3], of: u8) -> Self {
        self.inputs = steps.map(|s| s.map(|s| f32::from(s) / f32::from(of.max(1))));
        self
    }

    /// The writes that put each moving colour at `t` seconds (twelve bytes
    /// each: the colour's rgb, its alpha kept).
    pub fn writes(&self, t: f32) -> Vec<Write> {
        let tables = Tables::engine();
        self.fns
            .iter()
            .zip(self.inputs)
            .zip(SLOTS)
            .filter_map(|((f, input), at)| {
                let f = f.as_ref()?;
                // A function of an object function reads its value (0 where
                // the renderer has none) where the clock would go.
                let c = colour_at(f, if f.input == 0 { t } else { input.unwrap_or(0.0) }, tables);
                Some((self.buffer.clone(), (at * 4) as u64, c.iter().flat_map(|x| x.to_le_bytes()).collect()))
            })
            .collect()
    }

    /// Writes them to the queue.
    pub fn write(&self, queue: &wgpu::Queue, t: f32) {
        for (buffer, at, bytes) in self.writes(t) {
            queue.write_buffer(&buffer, at, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fun(periodic: bool, wave: u8) -> ColourFn {
        ColourFn {
            periodic,
            wave,
            count: 2,
            period: 4.0,
            frequency: 0.5,
            phase: 0.0,
            from: 0.0,
            to: 1.0,
            colours: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
            pieces: [[f32::MAX, 1.0, 0.0], [0.0; 3], [0.0; 3]],
            piece_count: u8::from(!periodic),
            ..Default::default()
        }
    }

    /// A ramp runs its graph over its period and loops; the cosine wave
    /// starts at the top of its graph (the engine's cosine is
    /// `0.5 + 0.5 cos`), reaches the bottom half a cycle on, and returns.
    #[test]
    fn ramps_and_waves_walk_the_colour_graph() {
        let tables = Tables::procedural();
        let ramp = fun(false, 0);
        assert_eq!(colour_at(&ramp, 0.0, tables), [1.0, 0.0, 0.0]);
        assert_eq!(colour_at(&ramp, 2.0, tables), [0.5, 0.0, 0.5]);
        assert_eq!(colour_at(&ramp, 4.0, tables), [1.0, 0.0, 0.0], "it loops");
        let cosine = fun(true, 2);
        // frequency 0.5: a cycle is 2 s.
        assert!((position(&cosine, 0.0, tables) - 1.0).abs() < 0.01);
        assert!(position(&cosine, 1.0, tables) < 0.01);
        assert!((position(&cosine, 2.0, tables) - 1.0).abs() < 0.01);
        assert!((position(&cosine, 0.5, tables) - 0.5).abs() < 0.02);
        // A zero wave sits at the graph's start, a one wave at its end.
        assert_eq!(position(&fun(true, 1), 0.7, tables), 0.0);
        assert_eq!(position(&fun(true, 0), 0.7, tables), 1.0);
        // A transition runs from to to over its input, linearly for shape 0.
        let transition = ColourFn { transition: true, periodic: false, piece_count: 0, wave: 0, input: 4, ..fun(false, 0) };
        assert!((position(&transition, 0.25, tables) - 0.25).abs() < 1e-6);
        assert_eq!(colour_at(&transition, 1.0, tables), [0.0, 0.0, 1.0]);
        // A multi-spline of an object function reads its pieces at the value.
        let boost = ColourFn { input: 4, pieces: [[0.5, 0.0, 0.0], [f32::MAX, 2.0, -1.0], [0.0; 3]], piece_count: 2, ..fun(false, 0) };
        assert_eq!((position(&boost, 0.25, tables), position(&boost, 1.0, tables)), (0.0, 1.0));
        // The wave maps between from and to.
        let narrow = ColourFn { from: 0.25, to: 0.75, ..fun(true, 2) };
        assert!((position(&narrow, 0.0, tables) - 0.75).abs() < 0.01);
        assert!((position(&narrow, 1.0, tables) - 0.25).abs() < 0.01);
    }
}
