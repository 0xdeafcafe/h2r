//! A particle model's (`PRTM`) per-particle placement: what the callback
//! `0x00224fd0` computes before its draw (docs/engine/native-render/objects/native-particles.md,
//! "Particle models"), in the order and with the float operations it
//! issues, so the three rows it pushes are retail's bits.
//!
//! **Code** (`h2 disasm 0x224fd0`), for the model data `M`, the block `S`
//! (its inputs cached by the walk, [`crate::particle_walk`]) and the
//! callback's position, axis and size:
//!
//! 1. The angle is the property `M + 0x50` of `S` times `[0x0043f17c]`; its
//!    sine and cosine come through the x87 (`fsin`, `fcos`), stored as f32.
//! 2. The scales are the properties `M + 0x20`, `+0x30` and `+0x40` of `S`,
//!    each times the size.
//! 3. A rotation about an axis, by that angle, as nine floats: the axis is
//!    the vector `[0x004687ac]` points at for the orientation classes
//!    (`[M + 4]`) 0, 1 and 3 and `[0x004687b0]`'s for 2 and 4 (the jump
//!    table `0x002256d4`); its entries are the axis-angle matrix, the
//!    products `xy`, `xz`, `yz` in the order each case multiplies them
//!    ([`Axis`]). Its columns are scaled by the three scales.
//! 4. A basis by class (the jump table `0x002256e8`): class 0 the view's
//!    (`-forward`, `up x -forward`, `up`), classes 1 and 2 the particle's
//!    axis (normalised, `0x00030bf0`; a perpendicular, `0x0011d000`; their
//!    cross product), classes 3 and 4 the vertical about the view
//!    (`t x u`, `t`, `u` for `u = [0x004687b0]`'s vector and `t = u x
//!    forward`). A class past 4 reads past the table: refused.
//! 5. The basis times the scaled rotation (`0x00142eb0`, the basis the
//!    left operand): the particle's rows `v12`, `v13` and `v14` are its
//!    first, second and third entries of each column with the position in
//!    `w`. The tint goes to the model's tint register as (red, green, blue,
//!    alpha).
//!
//! Every float op is one SSE scalar on the game's MXCSR; the vector
//! lengths and the sine and cosine run on the x87 under the game's control
//! word.

use guest_layout::memory::GuestMemory;
use sim_effects::particle::place::mat3_mul;

use crate::function_eval::constant::ONE;
use crate::light_constants::{Error, Sse, X87};
use crate::particle_emission::{Model, constant};
use crate::particle_walk::Emitted;
use crate::render::object_lighting::blend;

/// `[0x0043f17c]`'s product with the angle property is the angle.
pub const ANGLE: u32 = constant::ANGLE;
/// The spin axis of classes 0, 1 and 3: a pointer to a vector.
pub const AXIS_A: u32 = 0x0046_87ac;
/// The spin axis of classes 2 and 4, and the vertical of classes 3 and 4:
/// a pointer to a vector.
pub const AXIS_B: u32 = 0x0046_87b0;
/// The view's forward and up vectors (inline, three floats each).
pub const FORWARD: u32 = constant::FORWARD;
pub const UP: u32 = constant::UP;
/// Where the model's properties are, from its data.
const SPIN: u32 = 0x50;
const SCALE: [u32; 3] = [0x20, 0x30, 0x40];
const CLASS: u32 = 4;

/// One particle's placement: the rows `v12..v14` (the matrix's rows and
/// the position) and the tint (red, green, blue, alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rows: [[f32; 4]; 3],
    pub tint: [f32; 4],
}

/// Which of the two spin cases builds the rotation: they differ in how
/// the `xy` product associates (`vy * (1 - c)` first, or `(1 - c) * vx`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// `0x002250bb`: classes 0, 1, 3.
    A,
    /// `0x002251bc`: classes 2, 4.
    B,
}

/// `ops` over f32.
struct Ops(Sse);

impl Ops {
    fn mul(&mut self, a: f32, b: f32) -> Result<f32, Error> {
        self.0.mul(a.to_bits(), b.to_bits()).map(f32::from_bits)
    }
    fn add(&mut self, a: f32, b: f32) -> Result<f32, Error> {
        self.0.add(a.to_bits(), b.to_bits()).map(f32::from_bits)
    }
    fn sub(&mut self, a: f32, b: f32) -> Result<f32, Error> {
        self.0.sub(a.to_bits(), b.to_bits()).map(f32::from_bits)
    }
    /// `a x b`'s component `(i, j)` as the code writes it: `a_i * b_j -
    /// a_k * b_l` with the products' operand order given.
    fn diff(&mut self, p: (f32, f32), q: (f32, f32)) -> Result<f32, Error> {
        let (l, r) = (self.mul(p.0, p.1)?, self.mul(q.0, q.1)?);
        self.sub(l, r)
    }

    /// The axis-angle rotation of `v` by the angle whose sine is `s` and
    /// cosine `c`: `[a, c', f, b, d, i, e, h, g]`, the columns of the
    /// matrix (`0x002250bb` to `0x002252a9`, `0x002251bc`).
    fn rotation(&mut self, axis: Axis, v: [f32; 3], s: f32, c: f32, one: f32) -> Result<[f32; 9], Error> {
        let [vx, vy, vz] = v;
        let zz = self.mul(vz, vz)?;
        let zs = self.mul(vz, s)?;
        let xx = self.mul(vx, vx)?;
        let ys = self.mul(vy, s)?;
        let xs = self.mul(s, vx)?;
        let a = {
            let t = self.sub(one, xx)?;
            let t = self.mul(t, c)?;
            self.add(t, xx)?
        };
        let omc = self.sub(one, c)?;
        let xy = match axis {
            Axis::A => {
                let t = self.mul(vy, omc)?;
                self.mul(t, vx)?
            }
            Axis::B => {
                let t = self.mul(omc, vx)?;
                self.mul(t, vy)?
            }
        };
        let vz_omc = self.mul(vz, omc)?;
        let b = self.sub(xy, zs)?;
        let c_ = self.add(zs, xy)?;
        let yy = self.mul(vy, vy)?;
        let xz = self.mul(vz_omc, vx)?;
        let d = {
            let t = self.sub(one, yy)?;
            let t = self.mul(t, c)?;
            self.add(t, yy)?
        };
        let e = self.add(ys, xz)?;
        let f = self.sub(xz, ys)?;
        let g = {
            let t = self.sub(one, zz)?;
            let t = self.mul(t, c)?;
            self.add(t, zz)?
        };
        let yz = self.mul(vy, vz_omc)?;
        let h = self.sub(yz, xs)?;
        let i = self.add(xs, yz)?;
        Ok([a, c_, f, b, d, i, e, h, g])
    }

    /// The rotation's columns each times its scale (`0x002252b7` on).
    fn scaled(&mut self, m: [f32; 9], scale: [f32; 3]) -> Result<[f32; 9], Error> {
        let mut out = m;
        for (k, v) in out.iter_mut().enumerate() {
            *v = self.mul(*v, scale[k / 3])?;
        }
        Ok(out)
    }
}

/// `0x0011d000`: a vector perpendicular to `v`, by its smallest component.
pub(crate) fn perpendicular(s: &mut Sse, v: [f32; 3]) -> Result<[f32; 3], Error> {
    let [x, y, z] = v;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let neg = |s: &mut Sse, v: f32| s.sub(0, v.to_bits()).map(f32::from_bits);
    // `jb` after each compare: below, or unordered.
    if ay >= ax && az >= ax {
        Ok([0.0, z, neg(s, y)?])
    } else if az >= ay {
        Ok([neg(s, z)?, 0.0, x])
    } else {
        Ok([y, neg(s, x)?, 0.0])
    }
}

fn f(m: &dyn GuestMemory, at: u32) -> Result<f32, Error> {
    Ok(f32::from_bits(m.u32(at)?))
}

fn vec3(m: &dyn GuestMemory, at: u32) -> Result<[f32; 3], Error> {
    Ok([f(m, at)?, f(m, at.wrapping_add(4))?, f(m, at.wrapping_add(8))?])
}

/// The vector a global points at.
fn pointed(m: &dyn GuestMemory, global: u32) -> Result<[f32; 3], Error> {
    vec3(m, m.u32(global)?)
}

/// The basis of `class` (`0x0022533c`, `0x002253df`, `0x00225475`): three
/// vectors, nine floats. `axis` is the particle's axis (classes 1, 2).
fn basis(
    o: &mut Ops, m: &dyn GuestMemory, class: u32, axis: [f32; 3], control: u16,
) -> Result<[f32; 9], Error> {
    match class {
        0 => {
            let (fwd, up) = (vec3(m, FORWARD)?, vec3(m, UP)?);
            let mut n = [0.0; 3];
            for (k, c) in n.iter_mut().enumerate() {
                *c = o.sub(0.0, fwd[k])?;
            }
            // `nz * wy - wz * ny`, `wz * nx - nz * wx`, `ny * wx - wy * nx`.
            let v1 = [
                o.diff((n[2], up[1]), (up[2], n[1]))?,
                o.diff((up[2], n[0]), (n[2], up[0]))?,
                o.diff((n[1], up[0]), (up[1], n[0]))?,
            ];
            Ok([n[0], n[1], n[2], v1[0], v1[1], v1[2], up[0], up[1], up[2]])
        }
        1 | 2 => {
            let a = blend::normalise(m, &mut o.0, control, axis.map(f32::to_bits))?.map(f32::from_bits);
            let p = perpendicular(&mut o.0, a)?;
            // `a x p`: `pz * ay - az * py`, `az * px - pz * ax`, `py * ax - ay * px`.
            let v1 = [
                o.diff((p[2], a[1]), (a[2], p[1]))?,
                o.diff((a[2], p[0]), (p[2], a[0]))?,
                o.diff((p[1], a[0]), (a[1], p[0]))?,
            ];
            Ok([p[0], p[1], p[2], v1[0], v1[1], v1[2], a[0], a[1], a[2]])
        }
        3 | 4 => {
            let (u, k) = (pointed(m, AXIS_B)?, vec3(m, FORWARD)?);
            // `t = u x k`: `uy * kz - uz * ky`, `uz * kx - ux * kz`, `ux * ky - uy * kx`.
            let t = [
                o.diff((u[1], k[2]), (u[2], k[1]))?,
                o.diff((u[2], k[0]), (u[0], k[2]))?,
                o.diff((u[0], k[1]), (u[1], k[0]))?,
            ];
            // `t x u`: `ty * uz - tz * uy`, `tz * ux - uz * tx`, `uy * tx - ty * ux`.
            let v0 = [
                o.diff((t[1], u[2]), (t[2], u[1]))?,
                o.diff((t[2], u[0]), (u[2], t[0]))?,
                o.diff((u[1], t[0]), (t[1], u[0]))?,
            ];
            Ok([v0[0], v0[1], v0[2], t[0], t[1], t[2], u[0], u[1], u[2]])
        }
        _ => Err(Error::Data),
    }
}

/// The input block the particle model's draw `0x00224db0` hands the walk,
/// before its first particle: the records (the system `+0x48`, the
/// location `+0x4c`, no particle `+0x50`) and the inputs `[model + 0xd8] &
/// 0x107f0` cached by `0x00173ba0`, its mask `+0x44` taking them. The
/// bytes of the block at `state`, nothing written to the guest; `Err` names
/// why not (`particle_emission::refusal`).
pub fn start(
    m: &dyn GuestMemory, mxcsr: u32, fcw: u16, state: u32, system: u32, location: u32, model: u32,
) -> Result<std::collections::BTreeMap<u32, u8>, &'static str> {
    let run = || -> Result<_, Error> {
        let mut x = Model::new(m, mxcsr, fcw)?;
        for (at, v) in [(0x44, 0), (0x48, system), (0x4c, location), (0x50, 0)] {
            x.m.set_u32(state.wrapping_add(at), v)?;
        }
        let wanted = x.u32(model.wrapping_add(0xd8))? & crate::particle_walk::EMITTER_INPUTS;
        x.cache(state, wanted)?;
        Ok(x.m.writes.into_map())
    };
    run().map_err(crate::particle_emission::refusal)
}

/// The sine and cosine of `angle` through the x87, stored as f32.
fn sin_cos(angle: f32, control: u16) -> Result<(f32, f32), Error> {
    let mut x = X87::new(control);
    x.fld(angle.to_bits())?;
    x.fsin()?;
    let s = x.fstp_m32()?;
    x.fld(angle.to_bits())?;
    x.fcos()?;
    let c = x.fstp_m32()?;
    Ok((f32::from_bits(s), f32::from_bits(c)))
}

/// The placement the callback `0x00224fd0` gives particle `e` of the model
/// at `model`, its inputs (cached by the walk) as the block at `state`
/// held them. `Err` names why not: the model's class is past the jump
/// table's (`orientation_other`), or a read, an SSE or x87 step did not
/// model (`particle_emission::refusal`).
pub fn place(
    m: &dyn GuestMemory, mxcsr: u32, fcw: u16, model: u32, state: u32, e: &Emitted,
) -> Result<Placement, &'static str> {
    place_with(m, mxcsr, fcw, model, state, e).map_err(|err| match err {
        Error::Data => "orientation_other",
        other => crate::particle_emission::refusal(other),
    })
}

fn place_with(
    m: &dyn GuestMemory, mxcsr: u32, fcw: u16, model: u32, state: u32, e: &Emitted,
) -> Result<Placement, Error> {
    let mut x = Model::new(m, mxcsr, fcw)?;
    for (i, v) in e.inputs.iter().enumerate() {
        x.m.set_u32(state.wrapping_add(4 * i as u32), *v)?;
    }
    let class = x.u32(model.wrapping_add(CLASS))?;
    if class > 4 {
        return Err(Error::Data);
    }
    let mut o = Ops(Sse { mxcsr });
    let one = f32::from_bits(x.u32(ONE)?);
    let angle = x.property(state, model.wrapping_add(SPIN))?;
    let angle = o.mul(f32::from_bits(angle), f32::from_bits(x.u32(ANGLE)?))?;
    let (s, c) = sin_cos(angle, fcw)?;
    let size = f32::from_bits(e.size);
    let mut scale = [0.0; 3];
    for (k, at) in SCALE.into_iter().enumerate() {
        let v = x.property(state, model.wrapping_add(at))?;
        scale[k] = o.mul(f32::from_bits(v), size)?;
    }
    let (axis, form) = match class {
        0 | 1 | 3 => (pointed(m, AXIS_A)?, Axis::A),
        _ => (pointed(m, AXIS_B)?, Axis::B),
    };
    let rotation = o.rotation(form, axis, s, c, one)?;
    let scaled = o.scaled(rotation, scale)?;
    let basis = basis(&mut o, m, class, e.axis.map(f32::from_bits), fcw)?;
    let out = mat3_mul(&basis, &scaled);
    let p = e.position.map(f32::from_bits);
    Ok(Placement {
        rows: [
            [out[0], out[3], out[6], p[0]],
            [out[1], out[4], out[7], p[1]],
            [out[2], out[5], out[8], p[2]],
        ],
        // The tint is (alpha, red, green, blue); the model's register takes
        // (red, green, blue, alpha) (`0x002256a3`: `[1]`, `[2]`, `[3]`, `[0]`).
        tint: [e.tint[1], e.tint[2], e.tint[3], e.tint[0]].map(f32::from_bits),
    })
}

#[cfg(test)]
mod tests;
