//! Halo 1's vehicle physics (docs/games/h1/physics.md, "Vehicle step",
//! stage 3): the physics entry `0x84d40`, the staged routines it calls when
//! the `phys` radius is not positive and the single routine `0x824b0` it
//! calls when it is, ported by hand from Halo 1's Xbox executable.
//!
//! | Module | Halo 1 routines |
//! |---|---|
//! | [`matrix`] | `0xb5ea0` (transform a point), `0xb5b40` (compose), `0xb5f60` (quaternion to matrix) |
//! | [`frame`] | `0x81900`, the body frame |
//! | [`record`] | the `0x130`-byte mass point record `0x83970` fills |
//! | [`forces`] | `0x83970` and its helpers `0x80f80`, `0xb1050`, `0x12360` |
//! | [`ground`] | `0x82380`, the ground probe |
//! | [`integrate`] | `0x81b90`, integrate and sweep, with `0x81070`, `0xb64a0`, `0xb5780`, `0xb5aa0`, `0xb5710`, `0xb6090`, `0xb5e40` |
//! | [`single`] | `0x824b0`, the single-routine solver of a positive radius, with `0xb68b0` (its frame) and `0xb11a0` (turn a vector about an axis) |
//! | [`entry`] | `0x84d40`, the physics entry: inputs, then `0x824b0`, or frame, forces, queued force, integrate, `0x84c00` with no other object |
//!
//! # Arithmetic
//!
//! The executable runs its x87 chains at 53-bit precision (control word
//! `0x027f`, docs/games/h1/physics.md, "Oracle"): between a load and a
//! store a value is a double. `fsin` and `fcos` round from 64 bits whatever
//! the precision, so `0x81070` runs them on `sim-core`'s x87 model. The port keeps every chain in `f64` locals in
//! the executable's operation order and rounds to `f32` exactly where the
//! executable stores a dword ([`st`]). Inside the x87 exponent range this is
//! the same arithmetic bit for bit. `0xb5b40` is packed SSE: one `f32`
//! rounding per operation, as written there.

pub mod entry;
pub mod forces;
pub mod frame;
pub mod ground;
pub mod integrate;
pub mod matrix;
pub mod record;
pub mod single;

#[cfg(test)]
mod tests;

/// Halo 1's gravity, world units per tick per tick: the cell `0x1fb648`
/// (**E**, read by `0x83970`, `0x81160` and the biped routines).
pub const GRAVITY: f32 = f32::from_bits(0x3b69_a5c8);

/// A dword loaded onto the x87 stack (`fld dword`).
#[inline]
pub(crate) fn ld(x: f32) -> f64 {
    f64::from(x)
}

/// A register stored to a dword (`fst`/`fstp dword`): round to nearest.
#[inline]
pub(crate) fn st(x: f64) -> f32 {
    x as f32
}

/// The object words the staged path reads and writes (object `+0x0c` to
/// `+0x44`, **E**): position (the centre of mass), velocity, forward, up
/// and angular velocity, per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub angular: [f32; 3],
}

/// One powered mass point's input (`0x60` bytes), written by the type
/// control routine before the physics entry: the seven scales `0x83970`
/// reads by the powered point's flags, the orientation quaternion and the
/// matrix `0x84d40` builds from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Powered {
    /// `+0x00` ground friction, `+0x04` water friction, `+0x08` air
    /// friction, `+0x0c` water lift, `+0x10` air lift, `+0x14` thrust,
    /// `+0x18` antigravity (the powered point flag bits 0 to 6).
    pub scales: [f32; 7],
    /// `+0x1c`: x, y, z, w.
    pub orientation: [f32; 4],
    /// `+0x2c`: what `0x84d40` makes of [`Powered::orientation`].
    pub matrix: matrix::Matrix,
}

impl Powered {
    /// A point with no input.
    pub const NONE: Powered =
        Powered { scales: [0.0; 7], orientation: [0.0; 4], matrix: matrix::Matrix::ZERO };

    /// The head of `0x84d40` (`0x84dd7` to `0x84e15`, **E**): the matrix
    /// from the quaternion (`0xb5f60`), then its rotation transposed in
    /// place.
    pub fn orient(&mut self) {
        let mut m = matrix::Matrix::from_quaternion(self.orientation);
        let r = m.rotation;
        m.rotation = [r[0], r[3], r[6], r[1], r[4], r[7], r[2], r[5], r[8]];
        self.matrix = m;
    }

    /// The input's `0x60` bytes, as the executable holds them.
    pub fn to_bytes(&self) -> [u8; 0x60] {
        let mut b = [0u8; 0x60];
        let m = self.matrix.words();
        let words = self.scales.iter().chain(&self.orientation).map(|f| f.to_bits()).chain(m);
        for (i, w) in words.enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// Bits of a float comparison as the executable tests them, for the
/// branches the port keeps (`fcomp`, `fnstsw`, `test ah`): an unordered
/// operand takes the branch the executable's flags give it.
pub(crate) mod cmp {
    /// `test ah,41h; jne` not taken: `a > b`, ordered.
    #[inline]
    pub fn gt(a: f64, b: f64) -> bool {
        a > b
    }
    /// `test ah,5; jp` not taken: `a < b`, ordered.
    #[inline]
    pub fn lt(a: f64, b: f64) -> bool {
        a < b
    }
    /// `test ah,44h; jnp` not taken: not equal, or unordered.
    #[inline]
    pub fn ne(a: f64, b: f64) -> bool {
        a != b
    }
    /// `test ah,41h; jp` not taken: `a <= b`, ordered.
    #[inline]
    pub fn le(a: f64, b: f64) -> bool {
        a <= b
    }
}
