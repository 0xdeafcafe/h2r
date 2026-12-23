//! Named fields for the kernels that read and write guest memory where the
//! game keeps it (docs/engine/sim-objects/kernel-style.md).
//!
//! A kernel names every field through a typed offset ([`Off`]) from a
//! layout: a body part (`VehiclePart`, `BipedPart`, `UnitPart`,
//! `ObjectCore`), a tag (`sim_tags::generated::layout`), or the kernel's
//! own stack frame. [`Fields::field`] and [`Fields::set_field`] read and
//! write one through any [`GuestMem`], with the same accesses the raw
//! `read_*`/`write_*` calls make, so a kernel's guest traffic is unchanged.
//!
//! ```ignore
//! let ticks = h.field(vehicle, VehiclePart::TRICK_TICKS);
//! h.set_field(frame, Frame::SLIP, 0.0);
//! ```

use guest_layout::{Datum, Off};

use crate::damage::guest::GuestMem;

/// Where every kind part starts in an object's body: `UnitPart`,
/// `VehiclePart`, `BipedPart` and the projectile part count their offsets
/// from here, `ObjectCore` from the body's start.
pub const KIND_PART: u32 = 0x12c;

/// The address of `body`'s kind part, the base its part fields are read
/// from.
pub const fn kind_part(body: u32) -> u32 {
    body.wrapping_add(KIND_PART)
}

/// A value a field holds, read and written with the guest accesses its
/// width needs (one `read_u32` for an `f32`, three for a `[f32; 3]`).
pub trait GuestField: Copy {
    /// Bytes the value takes.
    const SIZE: u32;
    fn load<G: GuestMem + ?Sized>(g: &G, at: u32) -> Self;
    fn store<G: GuestMem + ?Sized>(self, g: &mut G, at: u32);
}

macro_rules! scalar {
    ($($t:ty => $read:ident, $write:ident, $raw:ty);* $(;)?) => {$(
        impl GuestField for $t {
            const SIZE: u32 = std::mem::size_of::<$t>() as u32;
            #[inline]
            fn load<G: GuestMem + ?Sized>(g: &G, at: u32) -> Self {
                g.$read(at) as $t
            }
            #[inline]
            fn store<G: GuestMem + ?Sized>(self, g: &mut G, at: u32) {
                g.$write(at, self as $raw)
            }
        }
    )*};
}
scalar! {
    u8 => read_u8, write_u8, u8;
    i8 => read_u8, write_u8, u8;
    u16 => read_u16, write_u16, u16;
    i16 => read_u16, write_u16, u16;
    u32 => read_u32, write_u32, u32;
    i32 => read_u32, write_u32, u32;
}

impl GuestField for f32 {
    const SIZE: u32 = 4;
    #[inline]
    fn load<G: GuestMem + ?Sized>(g: &G, at: u32) -> Self {
        g.f32_at(at)
    }
    #[inline]
    fn store<G: GuestMem + ?Sized>(self, g: &mut G, at: u32) {
        g.put_f32(at, self)
    }
}

impl GuestField for Datum {
    const SIZE: u32 = 4;
    #[inline]
    fn load<G: GuestMem + ?Sized>(g: &G, at: u32) -> Self {
        Datum(g.read_u32(at))
    }
    #[inline]
    fn store<G: GuestMem + ?Sized>(self, g: &mut G, at: u32) {
        g.write_u32(at, self.0)
    }
}

/// An array, element by element in ascending order.
impl<T: GuestField, const N: usize> GuestField for [T; N] {
    const SIZE: u32 = T::SIZE * N as u32;
    #[inline]
    fn load<G: GuestMem + ?Sized>(g: &G, at: u32) -> Self {
        std::array::from_fn(|k| T::load(g, at.wrapping_add(T::SIZE * k as u32)))
    }
    #[inline]
    fn store<G: GuestMem + ?Sized>(self, g: &mut G, at: u32) {
        for (k, v) in self.into_iter().enumerate() {
            v.store(g, at.wrapping_add(T::SIZE * k as u32));
        }
    }
}

/// Named field access over guest memory; every [`GuestMem`] has it.
pub trait Fields: GuestMem {
    /// The field `f` of the structure at `base`.
    #[inline]
    fn field<T: GuestField>(&self, base: u32, f: Off<T>) -> T {
        T::load(self, f.at(base))
    }
    /// Stores `v` in the field `f` of the structure at `base`.
    #[inline]
    fn set_field<T: GuestField>(&mut self, base: u32, f: Off<T>, v: T) {
        v.store(self, f.at(base))
    }
    /// Element `k` of an array of `T` that starts at the field `f` of the
    /// structure at `base` (a per-index byte table in a body).
    #[inline]
    fn element<T: GuestField, const N: usize>(&self, base: u32, f: Off<[T; N]>, k: u32) -> T {
        T::load(self, f.at(base).wrapping_add(T::SIZE.wrapping_mul(k)))
    }
    /// Stores `v` in element `k` of the array field `f` at `base`.
    #[inline]
    fn set_element<T: GuestField, const N: usize>(&mut self, base: u32, f: Off<[T; N]>, k: u32, v: T) {
        v.store(self, f.at(base).wrapping_add(T::SIZE.wrapping_mul(k)))
    }
}

impl<G: GuestMem + ?Sized> Fields for G {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;

    guest_layout::layout! {
        struct Thing: 0x20 {
            BYTE byte @ 0x1: u8,
            WORD word @ 0x2: i16,
            SPEED speed @ 0x4: f32,
            OWNER owner @ 0x8: Datum,
            AXIS axis @ 0xc: [f32; 3],
            LEVELS levels @ 0x18: [u8; 4],
        }
    }

    #[test]
    fn fields_round_trip_through_the_raw_accesses() {
        let mut m = Mem::new();
        let base = 0x9000;
        m.set_field(base, Thing::BYTE, 0xab);
        m.set_field(base, Thing::WORD, -2);
        m.set_field(base, Thing::SPEED, 1.5);
        m.set_field(base, Thing::OWNER, Datum(0xe000_0001));
        m.set_field(base, Thing::AXIS, [1.0, 2.0, 3.0]);
        m.set_element(base, Thing::LEVELS, 2, 7);
        assert_eq!(m.read_u8(base + 1), 0xab);
        assert_eq!(m.read_u16(base + 2), 0xfffe);
        assert_eq!(m.f32_at(base + 4), 1.5);
        assert_eq!(m.read_u32(base + 8), 0xe000_0001);
        assert_eq!(m.f32_at(base + 0x14), 3.0);
        assert_eq!(m.read_u8(base + 0x1a), 7);
        assert_eq!(m.field(base, Thing::WORD), -2);
        assert_eq!(m.field(base, Thing::AXIS), [1.0, 2.0, 3.0]);
        assert_eq!(m.element(base, Thing::LEVELS, 2), 7);
    }
}
