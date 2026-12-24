//! The camera command a director submits for one seat (`0xac` bytes in the
//! director record at `+0x5c`) and the validator the submission runs first:
//! `0x172520` and its leaves `0x1724a0`, `0xa74c0`, `0xa7570`, `0xa0190`,
//! `0xa0200`, `0x172350`, `0x172420`, `0x1723e0`, `0x172460`, with the
//! reset `0x16f460`. A command that fails its checks is clamped field by
//! field, and replaced by the default command if it still fails.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::biped::seat_aim::axes;

type Result<T> = std::result::Result<T, MemFault>;

/// Entry of the validator, `eax` the command.
pub const VALIDATE: u32 = 0x0017_2520;
/// Size of a command, in bytes.
pub const BYTES: u32 = 0xac;

/// Bit 0 of the first word: the command carries data to check.
const ACTIVE: u8 = 1;
const FORWARD: u32 = 0x2c;
const UP: u32 = 0x38;
const POSITION: u32 = 0x4;
const TARGET: u32 = 0x10;
const FOCUS: u32 = 0x44;
const FIELD_OF_VIEW: u32 = 0x24;
const BLEND: u32 = 0x28;
const DURATION: u32 = 0x88;

const ONE: u32 = 0x0045_dbc0;
const ZERO: u32 = 0x0045_dbd8;
const TOLERANCE: u32 = 0x0045_dc70;
const COORD_MIN: u32 = 0x0044_49a4;
const COORD_MAX: u32 = 0x0044_49a8;
const DURATION_MAX: u32 = 0x0044_49b4;
const BLEND_MIN: u32 = 0x0054_e858;
const BLEND_MAX: u32 = 0x0054_e85c;
const DEFAULT_BLEND: u32 = 0x0054_e854;
const FIELD_MAX: u32 = 0x0054_e860;
/// Pointers to the default forward, up and focus vectors.
const DEFAULT_FORWARD: u32 = 0x0046_87a8;
const DEFAULT_UP: u32 = 0x0046_87b0;
const DEFAULT_FOCUS: u32 = 0x0046_87a4;

fn finite(v: f32) -> bool {
    v.to_bits() & 0x7f80_0000 != 0x7f80_0000
}

fn vec3(m: &(impl GuestMemory + ?Sized), at: u32) -> Result<[f32; 3]> {
    Ok([m.f32(at)?, m.f32(at + 4)?, m.f32(at + 8)?])
}

/// `0xa0200`: `a - b` within the tolerance, which is read only for a
/// finite difference.
fn near(m: &(impl GuestMemory + ?Sized), a: f32, b: f32) -> Result<bool> {
    axes::within(a, b, || m.f32(TOLERANCE))
}

/// `0xa0190`: a vector whose squared length is within tolerance of one.
/// Reads x, y, z, then one.
fn unit(m: &(impl GuestMemory + ?Sized), at: u32) -> Result<bool> {
    near(m, axes::length_squared(vec3(m, at)?), m.f32(ONE)?)
}

/// `0xa74c0`: two unit vectors whose dot product is within tolerance of zero.
fn orthonormal(m: &(impl GuestMemory + ?Sized), first: u32, second: u32) -> Result<bool> {
    if !unit(m, first)? || !unit(m, second)? {
        return Ok(false);
    }
    near(m, axes::dot(vec3(m, first)?, vec3(m, second)?), 0.0)
}

/// `0xa7570`: three finite components.
fn finite3(m: &(impl GuestMemory + ?Sized), at: u32) -> Result<bool> {
    Ok(vec3(m, at)?.into_iter().all(finite))
}

/// `0x172420`, `0x1723e0`, `0x172460`: finite and inside `[min, max]`.
fn within(m: &(impl GuestMemory + ?Sized), v: f32, min: u32, max: u32) -> Result<bool> {
    Ok(finite(v) && v >= m.f32(min)? && m.f32(max)? >= v)
}

/// `0x172350`: three finite components inside the coordinate range.
fn coords(m: &(impl GuestMemory + ?Sized), at: u32) -> Result<bool> {
    for v in vec3(m, at)? {
        if !within(m, v, COORD_MIN, COORD_MAX)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `0x1724a0`. A command without bit 0 has nothing to check.
fn valid(m: &(impl GuestMemory + ?Sized), at: u32) -> Result<bool> {
    if at == 0 {
        return Ok(false);
    }
    if m.u8(at)? & ACTIVE == 0 {
        return Ok(true);
    }
    Ok(orthonormal(m, at + FORWARD, at + UP)?
        && coords(m, at + POSITION)?
        && coords(m, at + TARGET)?
        && finite3(m, at + FOCUS)?
        && within(m, m.f32(at + FIELD_OF_VIEW)?, ZERO, FIELD_MAX)?
        && within(m, m.f32(at + BLEND)?, BLEND_MIN, BLEND_MAX)?
        && within(m, m.f32(at + DURATION)?, ZERO, DURATION_MAX)?)
}

/// Clamp the single at `at` to `[lo, hi]`. A NaN passes through, and a value
/// inside the range keeps its own bits.
fn clamp(m: &mut (impl GuestMemory + ?Sized), at: u32, lo: f32, hi: f32) -> Result<()> {
    let v = m.f32(at)?;
    let out = if lo > v {
        lo
    } else if v > hi {
        hi
    } else {
        v
    };
    m.set_u32(at, out.to_bits())
}

fn copy_through(m: &mut (impl GuestMemory + ?Sized), pointer: u32, to: u32) -> Result<()> {
    let from = m.u32(pointer)?;
    let words = [m.u32(from)?, m.u32(from + 4)?, m.u32(from + 8)?];
    for (i, w) in words.into_iter().enumerate() {
        m.set_u32(to + 4 * i as u32, w)?;
    }
    Ok(())
}

/// `0x16f460`: the default command.
fn reset(m: &mut (impl GuestMemory + ?Sized), at: u32) -> Result<()> {
    let blend = m.u32(DEFAULT_BLEND)?;
    m.write(at, &[0; BYTES as usize])?;
    copy_through(m, DEFAULT_FORWARD, at + FORWARD)?;
    copy_through(m, DEFAULT_UP, at + UP)?;
    m.set_u32(at + BLEND, blend)
}

/// `0x172520(eax = at)`: make the command at `at` valid.
pub fn validate(m: &mut (impl GuestMemory + ?Sized), at: u32) -> Result<()> {
    if valid(m, at)? {
        return Ok(());
    }
    if !orthonormal(m, at + FORWARD, at + UP)? {
        copy_through(m, DEFAULT_FORWARD, at + FORWARD)?;
        copy_through(m, DEFAULT_UP, at + UP)?;
    }
    let (lo, hi) = (m.f32(COORD_MIN)?, m.f32(COORD_MAX)?);
    for offset in [0x4, 0x8, 0xc, 0x10, 0x14, 0x18] {
        clamp(m, at + offset, lo, hi)?;
    }
    if !finite3(m, at + FOCUS)? {
        copy_through(m, DEFAULT_FOCUS, at + FOCUS)?;
    }
    let (lo, hi) = (m.f32(BLEND_MIN)?, m.f32(BLEND_MAX)?);
    clamp(m, at + BLEND, lo, hi)?;
    let hi = m.f32(FIELD_MAX)?;
    clamp(m, at + FIELD_OF_VIEW, 0.0, hi)?;
    if valid(m, at)? {
        return Ok(());
    }
    reset(m, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const COMMAND: u32 = 0x1000;

    fn memory() -> FlatMemory {
        let mut m = FlatMemory::new(0, 0x60_0000);
        let f = |m: &mut FlatMemory, at: u32, v: f32| m.set_u32(at, v.to_bits()).unwrap();
        f(&mut m, ONE, 1.0);
        f(&mut m, TOLERANCE, 1.0e-3);
        f(&mut m, COORD_MIN, -100.0);
        f(&mut m, COORD_MAX, 100.0);
        f(&mut m, DURATION_MAX, 10.0);
        f(&mut m, BLEND_MIN, 0.0);
        f(&mut m, BLEND_MAX, 5.0);
        f(&mut m, DEFAULT_BLEND, 0.5);
        f(&mut m, FIELD_MAX, 3.0);
        // Default vectors: forward +x, up +z, focus the origin.
        m.set_u32(DEFAULT_FORWARD, 0x2000).unwrap();
        m.set_u32(DEFAULT_UP, 0x2010).unwrap();
        m.set_u32(DEFAULT_FOCUS, 0x2020).unwrap();
        f(&mut m, 0x2000, 1.0);
        f(&mut m, 0x2018, 1.0);
        m
    }

    fn good(m: &mut FlatMemory) {
        m.set_u32(COMMAND, 1).unwrap();
        m.set_u32(COMMAND + FORWARD, 1.0f32.to_bits()).unwrap();
        m.set_u32(COMMAND + UP + 8, 1.0f32.to_bits()).unwrap();
        m.set_u32(COMMAND + FIELD_OF_VIEW, 1.0f32.to_bits()).unwrap();
        m.set_u32(COMMAND + BLEND, 1.0f32.to_bits()).unwrap();
    }

    #[test]
    fn a_valid_command_is_untouched() {
        let mut m = memory();
        good(&mut m);
        let before = m.bytes.clone();
        validate(&mut m, COMMAND).unwrap();
        assert_eq!(m.bytes, before);
    }

    #[test]
    fn a_command_without_the_bit_is_untouched() {
        let mut m = memory();
        m.write(COMMAND, &[0xfe; 0xac]).unwrap();
        let before = m.bytes.clone();
        validate(&mut m, COMMAND).unwrap();
        assert_eq!(m.bytes, before);
    }

    #[test]
    fn out_of_range_fields_clamp() {
        let mut m = memory();
        good(&mut m);
        m.set_u32(COMMAND + 4, 1.0e9f32.to_bits()).unwrap();
        m.set_u32(COMMAND + 0x14, (-1.0e9f32).to_bits()).unwrap();
        m.set_u32(COMMAND + BLEND, 50.0f32.to_bits()).unwrap();
        m.set_u32(COMMAND + FIELD_OF_VIEW, (-2.0f32).to_bits()).unwrap();
        validate(&mut m, COMMAND).unwrap();
        assert_eq!(m.f32(COMMAND + 4).unwrap(), 100.0);
        assert_eq!(m.f32(COMMAND + 0x14).unwrap(), -100.0);
        assert_eq!(m.f32(COMMAND + BLEND).unwrap(), 5.0);
        assert_eq!(m.f32(COMMAND + FIELD_OF_VIEW).unwrap(), 0.0);
        assert_eq!(m.u32(COMMAND).unwrap(), 1);
    }

    #[test]
    fn a_bad_basis_takes_the_defaults() {
        let mut m = memory();
        good(&mut m);
        m.set_u32(COMMAND + FORWARD, 7.0f32.to_bits()).unwrap();
        validate(&mut m, COMMAND).unwrap();
        assert_eq!(m.f32(COMMAND + FORWARD).unwrap(), 1.0);
        assert_eq!(m.f32(COMMAND + UP + 8).unwrap(), 1.0);
    }

    #[test]
    fn an_unrepairable_duration_resets_the_command() {
        let mut m = memory();
        good(&mut m);
        m.set_u32(COMMAND + 0x30, 0xdead_beef).unwrap();
        m.set_u32(COMMAND + DURATION, f32::NAN.to_bits()).unwrap();
        validate(&mut m, COMMAND).unwrap();
        assert_eq!(m.u32(COMMAND).unwrap(), 0);
        assert_eq!(m.u32(COMMAND + 0x30).unwrap(), 0);
        assert_eq!(m.u32(COMMAND + DURATION).unwrap(), 0);
        assert_eq!(m.f32(COMMAND + BLEND).unwrap(), 0.5);
        assert_eq!(m.f32(COMMAND + FORWARD).unwrap(), 1.0);
    }
}
