//! Typed 32-bit ids and the boundary functions that pack them into the
//! guest's narrower fields (docs/engine/wide-geometry.md, "Ids at the guest
//! boundary"). Inside Rust an id is its newtype; a value that does not fit
//! its guest field is a [`Narrow`] refusal, never a truncation.

use std::fmt;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub struct $name(u32);

        impl $name {
            /// No element (the guest's `-1`).
            pub const NONE: Self = Self(u32::MAX);

            pub const fn new(index: u32) -> Self {
                Self(index)
            }

            pub const fn get(self) -> u32 {
                self.0
            }

            pub const fn is_none(self) -> bool {
                self.0 == u32::MAX
            }
        }
    )*};
}

ids! {
    /// A collision surface.
    SurfaceId,
    /// A collision plane.
    PlaneId,
    /// A collision edge.
    EdgeId,
    /// A collision vertex.
    VertexId,
    /// A BSP leaf.
    LeafId,
    /// A structure cluster.
    ClusterId,
    /// A render section.
    SectionId,
    /// An instanced geometry placement.
    PlacementId,
}

/// A value too large for the guest field it is packed into: the named gap
/// `geo: <record>: <field> <value>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Narrow {
    pub record: &'static str,
    pub field: &'static str,
    pub value: u64,
}

impl fmt::Display for Narrow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "geo: {}: {} {}", self.record, self.field, self.value)
    }
}

impl std::error::Error for Narrow {}

/// Largest index a plain `u16` field holds; `0xffff` is none.
pub const MAX_U16: u32 = 0xfffe;
/// Largest index a flagged `u16` field holds (bit 15 is the flag).
pub const MAX_FLAGGED15: u32 = 0x7fff;

/// Check that `value` is at most `max`, as a [`Narrow`] refusal if not.
pub fn check(
    record: &'static str,
    field: &'static str,
    value: u64,
    max: u64,
) -> Result<(), Narrow> {
    if value > max {
        return Err(Narrow {
            record,
            field,
            value,
        });
    }
    Ok(())
}

/// A 32-bit index as a `u16` field: [`u32::MAX`] (none) is `0xffff`, any
/// other value must be at most [`MAX_U16`].
pub fn narrow_u16(record: &'static str, field: &'static str, value: u32) -> Result<u16, Narrow> {
    if value == u32::MAX {
        return Ok(u16::MAX);
    }
    check(record, field, value.into(), MAX_U16.into())?;
    Ok(value as u16)
}

/// The inverse of [`narrow_u16`]: `0xffff` is [`u32::MAX`] (none).
pub fn widen_u16(value: u16) -> u32 {
    if value == u16::MAX {
        u32::MAX
    } else {
        u32::from(value)
    }
}

/// A 32-bit index and a flag as a `u16` field: the index in bits 0..15
/// (at most [`MAX_FLAGGED15`]), the flag in bit 15.
pub fn narrow_flagged15(
    record: &'static str,
    field: &'static str,
    value: u32,
    flag: bool,
) -> Result<u16, Narrow> {
    check(record, field, value.into(), MAX_FLAGGED15.into())?;
    Ok(value as u16 | if flag { 0x8000 } else { 0 })
}

/// The inverse of [`narrow_flagged15`]: the index and the flag.
pub fn widen_flagged15(value: u16) -> (u32, bool) {
    (u32::from(value & 0x7fff), value & 0x8000 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_hold_their_value() {
        assert_eq!(SurfaceId::new(70_000).get(), 70_000);
        assert!(PlaneId::NONE.is_none());
        assert!(!EdgeId::new(0).is_none());
        assert!(VertexId::new(1) < VertexId::new(2));
    }

    #[test]
    fn u16_round_trips() {
        for v in [0, 1, 0x7fff, 0x8000, MAX_U16, u32::MAX] {
            let n = narrow_u16("edge", "start vertex", v).unwrap();
            assert_eq!(widen_u16(n), v);
        }
        for raw in [0u16, 0x1234, 0xfffe, 0xffff] {
            assert_eq!(narrow_u16("edge", "start vertex", widen_u16(raw)), Ok(raw));
        }
    }

    #[test]
    fn u16_refuses_what_does_not_fit() {
        for v in [0xffff, 0x1_0000, u32::MAX - 1] {
            let e = narrow_u16("edge", "start vertex", v).unwrap_err();
            assert_eq!(
                e,
                Narrow {
                    record: "edge",
                    field: "start vertex",
                    value: v.into(),
                }
            );
        }
        let e = narrow_u16("edge", "start vertex", 70_000).unwrap_err();
        assert_eq!(e.to_string(), "geo: edge: start vertex 70000");
    }

    #[test]
    fn flagged15_round_trips() {
        for v in [0, 1, 0x1234, MAX_FLAGGED15] {
            for flag in [false, true] {
                let n = narrow_flagged15("surface", "plane", v, flag).unwrap();
                assert_eq!(widen_flagged15(n), (v, flag));
            }
        }
        for raw in [0u16, 0x7fff, 0x8000, 0xffff] {
            let (v, flag) = widen_flagged15(raw);
            assert_eq!(narrow_flagged15("surface", "plane", v, flag), Ok(raw));
        }
    }

    #[test]
    fn flagged15_refuses_what_does_not_fit() {
        for v in [0x8000, 0xffff, u32::MAX] {
            let e = narrow_flagged15("surface", "plane", v, false).unwrap_err();
            assert_eq!(e.value, u64::from(v));
        }
        let e = narrow_flagged15("surface", "plane", 0x8000, true).unwrap_err();
        assert_eq!(e.to_string(), "geo: surface: plane 32768");
    }
}
