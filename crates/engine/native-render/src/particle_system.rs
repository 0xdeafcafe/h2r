//! A particle system's data as the GPU holds it (docs/engine/native-render/objects/native-particles.md,
//! "GPU particle systems"). Pure: the `#[repr(C)]` records here are the
//! WGSL structs of `particle_common.wgsl` byte for byte, and
//! [`crate::particle_compute`] owns the buffers they live in.
//!
//! The evaluation mirrors `0x00224550` (`engine::particle_emission`): a
//! property is a tag function of one input and a range input, mapped to
//! its bounds and modified by another input (`0x00246cd0`); colour is a
//! function into a gradient (`0x00246d80`); alpha is scaled by the
//! system's tint, colour by the tint and, with flag `0x180`, the
//! particle's own; the sprite frame comes from a sequence and a frame
//! property, blended with the next. The tag function arrives baked as two
//! curves of [`CURVE`] samples (the function at range 0 and range 1),
//! which the evaluator interpolates; flag values are the definition's own.
//!
//! Particles are visual state only: nothing here reads or writes the sim
//! arena or enters its hash.

/// Threads per workgroup in every particle kernel.
pub const WORKGROUP: u32 = 256;
/// The most particles one system holds: the block scan is one workgroup
/// of [`WORKGROUP`] block totals.
pub const MAX_CAPACITY: u32 = WORKGROUP * WORKGROUP;
/// Samples in a baked function curve.
pub const CURVE: usize = 16;
/// Stops in a colour gradient.
pub const GRADIENT: usize = 8;
/// Values a property can read ([`Input`]).
pub const INPUTS: u32 = 13;
/// The guest inputs a mirrored particle carries as it is
/// ([`Spawn::guest`], in this order): `0x00248df0`'s emitter inputs 4 to
/// 10 (the system's age and two phases, the location's emission, the game
/// clock, the effect's two scales) and the view inputs 12 and 13, which
/// the GPU does not compute. A definition holds up to [`HELD`] of them
/// ([`Held`]).
pub const HELD_INPUTS: [i16; 9] = [4, 5, 6, 7, 8, 9, 10, 12, 13];
/// [`Spawn::guest`]'s length: [`HELD_INPUTS`], padded.
pub const GUEST: usize = 12;
/// Held lanes a definition has ([`Input::Held0`] to [`Input::Held3`]).
pub const HELD: usize = 4;
/// A modifier input of this value (or any not below [`INPUTS`]) is none.
pub const NO_INPUT: u32 = u32::MAX;

/// Definition flags (the guest definition's `+0` bits).
pub mod flag {
    /// Flip u when the particle's word bit 0 is set.
    pub const FLIP_U: u32 = 0x2;
    /// Flip v when the particle's word bit 16 is set.
    pub const FLIP_V: u32 = 0x4;
    /// The last frame of a sequence is not reached (frames less one).
    pub const FRAMES_LESS_ONE: u32 = 0x8;
    /// The sequence is picked by the particle's word (high half).
    pub const RANDOM_SEQUENCE: u32 = 0x10;
    /// No blend into the next frame.
    pub const NO_BLEND: u32 = 0x20;
    /// Colour tinted by the particle's packed tint.
    pub const PARTICLE_TINT: u32 = 0x180;
    /// Rotation offset by the definition's spin.
    pub const SPIN: u32 = 0x2000;
    /// The definition's own window and corners, no bitmap frames.
    pub const FIXED_WINDOW: u32 = 0x1_0000;
}

/// What a property reads: index into the particle's input vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Input {
    /// Age over lifetime, 0 at birth.
    Life = 0,
    /// Age in seconds.
    Age = 1,
    /// The particle's four random lanes, fixed at birth.
    Random0 = 2,
    Random1 = 3,
    Random2 = 4,
    Random3 = 5,
    One = 6,
    Zero = 7,
    /// The particle's spin phase in turns ([`Particle::spin`]), wrapped to
    /// 0..1 as `0x002490f4` does: guest input 11.
    Spin = 8,
    /// The particle's held guest inputs ([`Particle::held`], [`Held`]),
    /// fixed at its birth.
    Held0 = 9,
    Held1 = 10,
    Held2 = 11,
    Held3 = 12,
}

impl Input {
    /// Held lane `k` (below [`HELD`]).
    pub fn held(k: usize) -> Self {
        [Input::Held0, Input::Held1, Input::Held2, Input::Held3][k]
    }
}

/// Modifier operations (a property's `+4`).
pub mod modifier {
    pub const NONE: u32 = 0;
    pub const ADD: u32 = 1;
    pub const MULTIPLY: u32 = 2;
}

/// A scalar property (`0x00246cd0`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Property {
    pub input: u32,
    pub range: u32,
    pub modifier_input: u32,
    pub modifier: u32,
    /// The bounds the function's value maps to, when `map` is set.
    pub lo: f32,
    pub hi: f32,
    /// Non-zero: clamp the value to 0..1, then map it to `lo..hi`.
    pub map: u32,
    pub _pad: u32,
    /// The function at range 0 and range 1, sampled evenly over input 0..1.
    pub curve_lo: [[f32; 4]; CURVE / 4],
    pub curve_hi: [[f32; 4]; CURVE / 4],
}

impl Property {
    /// A property whose value is `v` everywhere.
    pub fn constant(v: f32) -> Self {
        Self::curve(Input::Zero, [v; CURVE])
    }

    /// A property reading `input` through `curve` at range 0 and 1 both.
    pub fn curve(input: Input, curve: [f32; CURVE]) -> Self {
        let c = pack(curve);
        Self {
            input: input as u32,
            range: Input::Zero as u32,
            modifier_input: NO_INPUT,
            modifier: modifier::NONE,
            lo: 0.0,
            hi: 1.0,
            map: 0,
            _pad: 0,
            curve_lo: c,
            curve_hi: c,
        }
    }
}

/// A colour property (`0x00246d80`): a function's value into a gradient.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ColourProperty {
    pub input: u32,
    pub range: u32,
    pub modifier_input: u32,
    pub modifier: u32,
    pub curve_lo: [[f32; 4]; CURVE / 4],
    pub curve_hi: [[f32; 4]; CURVE / 4],
    /// RGB stops (w unused) over the function's value 0..1.
    pub gradient: [[f32; 4]; GRADIENT],
}

/// One sprite of a bitmap sequence (the guest's 0x20-byte sprite).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sprite {
    /// `(u0, u1, v0, v1)`.
    pub window: [f32; 4],
    /// The registration point in the sheet's uv (the callback divides it by the window).
    pub registration: [f32; 2],
    pub _pad: [f32; 2],
}

/// A particle definition, the system's uniform.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Definition {
    pub flags: u32,
    /// The first sequence and how many the random pick spans.
    pub sequence_first: i32,
    pub sequence_pick: u32,
    /// Sprites per sequence in the sprite table; 0 means no bitmap.
    pub frames: u32,
    /// Sequences in the sprite table (`sprites.len() / frames`).
    pub sequences: u32,
    /// Rotation's scale (`0x0043f17c`), flag 0x2000's offset, size's scale.
    pub angle_scale: f32,
    pub spin: f32,
    pub size_scale: f32,
    /// `(alpha, r, g, b)`.
    pub tint: [f32; 4],
    /// World acceleration and linear drag per second.
    pub gravity: [f32; 3],
    pub drag: f32,
    /// Flag 0x10000's window `(u0, u1, v0, v1)` and corners.
    pub fixed_window: [f32; 4],
    pub fixed_corners: [f32; 4],
    pub rotation: Property,
    pub alpha: Property,
    pub size: Property,
    pub frame: Property,
    pub colour: ColourProperty,
    /// What the draw reads: the quad's orientation and the template's
    /// constants.
    pub look: Look,
    /// The guest inputs its properties read that the GPU does not compute.
    pub held: Held,
}

impl Definition {
    /// A definition of all zeros: no property reads anything and every
    /// scale is zero. A starting point for a test to fill in.
    pub fn blank() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

/// The guest inputs a definition's properties read through
/// [`Input::Held0`] to [`Input::Held3`]: each lane is a [`Spawn::guest`]
/// slot, which the scatter copies into [`Particle::held`]. A mirrored
/// particle's are the guest's own values at the callback, so they are
/// exact for any input the guest computes
/// (docs/engine/native-render/objects/native-particles.md, "GPU particle systems").
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Held {
    /// The [`Spawn::guest`] slot of each lane, [`NO_INPUT`] for none.
    pub lanes: [u32; HELD],
    /// Bit `k`: lane `k` is the argument of a function that does not hold
    /// its value past 0..1, so the baked curve is the guest's only while
    /// the value is in 0..1 ([`crate::particle_mirror::beyond_the_curve`]).
    pub bounded: u32,
    pub _pad: [u32; 3],
}

impl Default for Held {
    fn default() -> Self {
        Self { lanes: [NO_INPUT; HELD], bounded: 0, _pad: [0; 3] }
    }
}

/// The quad's orientation: `0x0023ea80`'s program class (the `prt3`'s
/// `+4`), program `class + 7` of the `particle` `vrtx`.
pub mod orientation {
    /// Program 7: the quad on the view's right and up (`c[5]`, `c[4]`).
    pub const VIEW: u32 = 0;
    /// Program 8: along the axis, turned to face the eye: the axis and
    /// `normalize(cross(centre - eye, axis))`.
    pub const AXIS: u32 = 1;
    /// Program 9: across the axis: `normalize(cross(axis, r))` and
    /// `normalize(cross(axis, that))`, `r` the x axis when the axis is
    /// within `acos(sqrt(0.99))` of z (`c[168]` `(1, 0, 0.99, 42)`),
    /// else the z axis.
    pub const PLANE: u32 = 2;
    /// The classes with a draw.
    pub const COUNT: u32 = 3;
}

/// The draw's per-system values ([`Definition::look`]), from the tag and
/// its template's bindings (docs/engine/native-render/objects/native-particles.md,
/// "Orientations" and "Templates").
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Look {
    /// [`orientation`]: the `prt3`'s `+4`.
    pub orientation: u32,
    /// `v15.w`, the vertex default the transparent particle templates bind
    /// to the `prt3`'s vector 1 (`w` only): how much the axis classes fade
    /// as the eye lines up with (class 1) or across (class 2) the axis.
    /// Class 0's program reads it too, to no effect.
    pub edge_fade: f32,
    /// `particle_additive_tint`'s final-combiner `c0.a`: the `prt3`'s
    /// colour 0, its alpha byte over 255.
    pub tint_mix: f32,
    pub _pad: f32,
    /// The distortion pass's stage 1 bump matrix `[00, 01, 10, 11]`
    /// (`BUMPENVMAT*`, `particle_material::bump_matrix`): the frame is read
    /// at the pixel offset by it times the sprite's `rg` mapped to -1..1.
    /// Zero for every other template.
    pub bump: [f32; 4],
}

/// A particle as the GPU holds it: its state, then what the update
/// evaluated from it for the draw.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Particle {
    pub position: [f32; 3],
    pub age: f32,
    pub velocity: [f32; 3],
    pub lifetime: f32,
    pub random: [f32; 4],
    pub id: u32,
    /// Bit 0 flips u, bit 16 flips v; the high half picks the sequence.
    pub words: u32,
    /// Packed RGB tint, red in the low byte.
    pub tint: u32,
    /// Evaluated: packed RGBA, red in the low byte (`unpack4x8unorm`).
    pub colour: u32,
    pub size: f32,
    pub rotation: f32,
    /// The blend into the next frame's window.
    pub blend: f32,
    /// The spin phase in turns (the guest particle's `+0x38`): random
    /// 0..1 at birth, then `spin_rate` turns a second.
    pub spin: f32,
    /// `(u, v, width, height)`, flips applied.
    pub window: [f32; 4],
    pub next_window: [f32; 4],
    /// The quad's extents `(x0, y0, x1, y1)` in size units.
    pub corners: [f32; 4],
    /// Turns a second (the guest particle's `+0x34`).
    pub spin_rate: f32,
    /// The callback's `axis` (the guest particle's `+0x28`), which the
    /// axis orientations ([`orientation`]) lay the quad on; unused by
    /// class 0.
    pub axis: [f32; 3],
    /// The definition's held guest inputs ([`Held`]), from the birth's
    /// [`Spawn::guest`].
    pub held: [f32; HELD],
}

/// A particle to be born at the next update, at `age` (0 for a new one;
/// a mirrored particle's own age).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Spawn {
    pub position: [f32; 3],
    pub lifetime: f32,
    pub velocity: [f32; 3],
    pub id: u32,
    pub random: [f32; 4],
    pub words: u32,
    pub tint: u32,
    pub age: f32,
    /// [`Particle::spin`] and [`Particle::spin_rate`].
    pub spin: f32,
    pub spin_rate: f32,
    /// [`Particle::axis`].
    pub axis: [f32; 3],
    /// The guest's [`HELD_INPUTS`] at the callback, in order; the rest
    /// zero.
    pub guest: [f32; GUEST],
}

/// The update's uniform.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Step {
    pub dt: f32,
    pub spawns: u32,
    pub capacity: u32,
    /// Non-zero: no particle survives; the system is the births alone
    /// ([`crate::particle_compute::GpuParticles::mirror`]).
    pub mirror: u32,
}

/// The draw's view uniform: clip from world, the billboard axes, and the
/// W-buffer depth a [`crate::particle_compute::ParticleDraw::w_buffered`]
/// draw stores.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct View {
    /// Column-major.
    pub clip_from_world: [[f32; 4]; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    /// The W-buffer value of a world position `p` is `w_row · (p, 1)`
    /// (the guest's `c[3]`, already in depth units).
    pub w_row: [f32; 4],
    /// `(full scale, clip min, clip max, flags)`: the stored depth is the
    /// W value held to the clip range, floored with [`depth::FLOOR`],
    /// over the full scale; out of range it is culled, or clamped with
    /// [`depth::CLAMP`]. Read only by the W-buffered draw.
    pub depth: [f32; 4],
    /// The eye's world position (`c[7]`), which the axis orientations
    /// face and fade by; `w` is the render scale, target texels to a guest
    /// pixel, which the distortion draw offsets its frame read by
    /// (`particle_set::view` leaves 1).
    pub eye: [f32; 4],
    /// The view's viewport in target texels, `(x, y, width, height)`:
    /// where a soft draw finds a particle centre's pixel in the
    /// surfaces' depth ([`depth::SURFACES`]; `particle_set::view` leaves 0).
    pub viewport: [f32; 4],
    /// The system's origin, where its effect or emitter was born, in
    /// `xyz`, with `w` 1 when it has one: the soft draw's side test reads
    /// the surfaces' depth there for all the system's particles, else at
    /// each particle's centre ([`depth::SURFACES`],
    /// docs/engine/native-render/objects/native-particles.md, "Surfaces in
    /// front"; `particle_set::view` leaves 0).
    pub origin: [f32; 4],
}

impl View {
    /// The uniform's bytes.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

impl View {
    /// Whether the W-buffer value is one value over a camera-facing
    /// quad: the quad lies on `right` and `up`, so `w_row` must have no
    /// component along either (to a millionth of their lengths, a real
    /// view's float noise being a hundred times less).
    pub fn w_is_flat_across_facing_quads(&self) -> bool {
        let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let w = &self.w_row[..3];
        let along = |axis: &[f32; 4]| {
            let d: f32 = w.iter().zip(axis).map(|(a, b)| a * b).sum();
            d.abs() <= 1e-6 * norm(w) * norm(&axis[..3])
        };
        norm(w) > 0.0 && along(&self.right) && along(&self.up)
    }

    /// The W-buffer value the W-buffered draw stores for the world position
    /// `p` (`particle_draw.wgsl` `w_depth`): `None` where it is culled.
    pub fn stored_depth(&self, p: [f32; 3]) -> Option<f32> {
        let mut w: f32 = self.w_row[..3].iter().zip(p).map(|(a, b)| a * b).sum::<f32>() + self.w_row[3];
        let [full, min, max, flags] = self.depth;
        let flags = flags as u32;
        if w < min || w > max {
            if flags & depth::CLAMP == 0 {
                return None;
            }
            w = w.clamp(min, max);
        }
        if flags & depth::FLOOR != 0 {
            w = w.floor();
        }
        Some((w / full).clamp(0.0, 1.0))
    }
}

/// Whether a system's draw may take its depth from the vertex stage
/// (`particle_draw.wgsl` `vs_early`, so no `frag_depth` and an early depth
/// test): a blend that writes no depth ([`crate::particle_compute::DrawPlan::depth_write`]),
/// the quad on the view's right and up ([`orientation::VIEW`]) and a view
/// whose W-buffer row is flat across it
/// ([`View::w_is_flat_across_facing_quads`]). The axis orientations tilt
/// the quad, so its W varies over its pixels; they keep the fragment's.
#[cfg(feature = "gpu")]
pub fn early_depth(blend: crate::particle_compute::Blend, orientation: u32, view: &View) -> bool {
    !blend.plan().depth_write && orientation == orientation::VIEW && view.w_is_flat_across_facing_quads()
}

/// [`View::depth`]'s flags.
pub mod depth {
    /// The integer depth format's floor.
    pub const FLOOR: u32 = 1;
    /// Out-of-range W is clamped to the clip range, not culled.
    pub const CLAMP: u32 = 2;
    /// The soft draw reads the transparent surfaces' depth
    /// (`crate::surface_depth`): set where the view drew one.
    pub const SURFACES: u32 = 4;
    /// World units the side test moves the tested point (the origin, or
    /// the centre) towards the eye: an effect born on the glass (a grenade
    /// lying on it, an impact on it) is on the camera's side, not on one
    /// side one frame and the other the next. `particle_draw.wgsl`
    /// `SURFACE_BIAS` holds the same.
    pub const SURFACE_BIAS: f32 = 0.05;
}

/// The system's counters on the GPU (`State` in WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Counts {
    /// Particles in the current buffer.
    pub count: u32,
    /// The count the last update started from.
    pub old: u32,
    /// Survivors and births of the last update.
    pub alive: u32,
    pub spawned: u32,
}

/// Byte offsets in the indirect-arguments buffer.
pub mod args {
    /// The next update's dispatch `(x, 1, 1)`.
    pub const UPDATE: u64 = 0;
    /// This update's scatter dispatch.
    pub const SCATTER: u64 = 16;
    /// `draw_indirect`: 6 vertices, one instance per particle.
    pub const DRAW: u64 = 32;
    pub const BYTES: u64 = 48;
}

/// Corners of the quad in draw order, the D3D diagonal (0,1,2), (0,2,3).
pub const QUAD: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]];

/// Sixteen samples as the uniform's four vectors.
pub fn pack(curve: [f32; CURVE]) -> [[f32; 4]; CURVE / 4] {
    std::array::from_fn(|i| std::array::from_fn(|j| curve[4 * i + j]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The WGSL structs' sizes (`particle_common.wgsl`); a mismatch reads
    /// every later field wrong on the GPU.
    #[test]
    fn records_have_the_wgsl_sizes() {
        assert_eq!(size_of::<Property>(), 160);
        assert_eq!(size_of::<ColourProperty>(), 272);
        assert_eq!(size_of::<Look>(), 32);
        assert_eq!(size_of::<Held>(), 32);
        assert_eq!(size_of::<Definition>(), 96 + 4 * 160 + 272 + 32 + 32);
        assert_eq!(std::mem::offset_of!(Definition, look) % 16, 0, "a WGSL struct member");
        assert_eq!(std::mem::offset_of!(Definition, held) % 16, 0, "a WGSL struct member");
        assert_eq!(size_of::<Particle>(), 160);
        assert_eq!(std::mem::offset_of!(Particle, held), 144, "a vec4 after the three axis scalars");
        assert_eq!(size_of::<Spawn>(), 128);
        assert_eq!(std::mem::offset_of!(Spawn, guest), 80);
        assert!(HELD_INPUTS.len() <= GUEST);
        assert_eq!(Input::held(3) as u32, INPUTS - 1, "the held lanes are the last inputs");
        assert_eq!(size_of::<Sprite>(), 32);
        assert_eq!(size_of::<View>(), 176);
        assert_eq!(MAX_CAPACITY, 65_536);
    }

    use crate::particle_compute::Blend;

    fn camera(forward: [f32; 3], up: [f32; 3]) -> frame_scene::RenderCamera {
        frame_scene::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward,
            up,
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    /// The depth-test decision of one pixel against a stored depth, as
    /// the pipeline's LESS_EQUAL makes it.
    fn passes(depth: Option<f32>, stored: f32) -> bool {
        depth.is_some_and(|d| d <= stored)
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_early_depth_decides_as_the_fragments_per_pixel_depth_does() {
        let step = 1.0 / crate::particle_set::view(&camera([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])).depth[0];
        // Looking down x, down y, tilted, and a head turn: the VR eyes' poses.
        let poses = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.6, 0.0, 0.8], [-0.8, 0.0, 0.6]),
            ([0.3, 0.9, -0.2], [0.1, 0.2, 0.95]),
        ];
        let mut tested = 0;
        for (forward, up) in poses {
            let view = crate::particle_set::view(&camera(forward, up));
            assert!(view.w_is_flat_across_facing_quads(), "{forward:?}: a camera's W row is its view depth");
            for blend in Blend::ALL.into_iter().filter(|b| !b.plan().depth_write) {
                assert!(early_depth(blend, orientation::VIEW, &view), "{blend:?}");
            }
            for k in 0..40 {
                let t = k as f32;
                let centre = [4.0 + t * 7.3 % 90.0, (t * 1.7 % 20.0) - 8.0, (t * 2.9 % 12.0) - 3.0];
                let (size, rotation) = (0.05 + t * 0.07 % 2.0, t * 0.9);
                let mut flat = None;
                for corner in [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                    let (sin, cos) = rotation.sin_cos();
                    let (x, y) = (size * (corner[0] * cos - corner[1] * sin), size * (corner[0] * sin + corner[1] * cos));
                    let at: [f32; 3] = std::array::from_fn(|i| centre[i] + view.right[i] * x + view.up[i] * y);
                    // The fragment path: the depth at the pixel's own position.
                    let per_pixel = view.stored_depth(at);
                    // The vertex path: the depth at the centre, for every pixel.
                    let early = *flat.get_or_insert_with(|| view.stored_depth(centre));
                    assert_eq!(per_pixel.is_some(), early.is_some(), "{forward:?} {centre:?}: the same quads are culled");
                    if let (Some(a), Some(b)) = (per_pixel, early) {
                        assert!((a - b).abs() <= step, "{forward:?} {centre:?}: {a} against {b}");
                        // Against a buffer two steps either side of the particle,
                        // and the extremes: the same decision. At the depth itself
                        // the two differ only by float noise, one step.
                        for stored in [a - 2.0 * step, a + 2.0 * step, 0.0, 1.0] {
                            assert_eq!(passes(per_pixel, stored), passes(early, stored), "{stored}");
                            tested += 1;
                        }
                    }
                }
            }
        }
        assert!(tested > 500, "{tested} decisions compared");
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn only_a_depth_free_camera_facing_system_takes_the_early_depth() {
        let view = crate::particle_set::view(&camera([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        for blend in Blend::ALL {
            assert_eq!(
                early_depth(blend, orientation::VIEW, &view),
                !blend.plan().depth_write,
                "{blend:?}: a written depth is the fragment's"
            );
            assert!(!early_depth(blend, orientation::AXIS, &view), "{blend:?}: a tilted quad's W varies");
            assert!(!early_depth(blend, orientation::PLANE, &view), "{blend:?}");
        }
        // A quad plane with a share along the W row: W varies across it.
        let mut skewed = view;
        skewed.up = [view.w_row[0], view.w_row[1], view.w_row[2], 0.0];
        assert!(!early_depth(Blend::Additive, orientation::VIEW, &skewed));
    }
}
