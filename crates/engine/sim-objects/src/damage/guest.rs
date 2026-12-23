//! What the damage instance's callees `d9b60`, `dc230`, `db210`, `d9490`
//! and `d82e0` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance callees")
//! read and write: live guest memory by address, the object table and the
//! tag table. One trait, so one live host serves all five kernels.

use guest_layout::{Datum, Off};

/// `[0x45dbc0]`: the image's `1.0` float constant.
pub const IMAGE_ONE: u32 = 0x0045_dbc0;
/// `[0x45dbd8]`: the image's `0.0` float constant.
pub const IMAGE_ZERO: u32 = 0x0045_dbd8;
/// `[0x45dbdc]`: the image's `1e-4` float constant, the smallest sum (or
/// length) the kernels count as nonzero.
pub const IMAGE_EPSILON: u32 = 0x0045_dbdc;
/// The game-mode record's pointer; its byte `+0xc` is the mode and its
/// dword `+8` the game type.
pub const GAME_MODE_RECORD: u32 = 0x004e_6948;
/// [`IMAGE_ONE`] under its first name, for the kernels not yet renamed.
pub const ONE: u32 = IMAGE_ONE;
/// [`IMAGE_ZERO`] under its first name.
pub const ZERO: u32 = IMAGE_ZERO;
/// [`IMAGE_EPSILON`] under its first name.
pub const SMALL: u32 = IMAGE_EPSILON;
/// [`GAME_MODE_RECORD`] under its first name.
pub const MODE_RECORD: u32 = GAME_MODE_RECORD;
/// `[0x510c54]`: the tick rate's record.
pub const TICK_RECORD: u32 = 0x0051_0c54;
/// The tick rate record's word: ticks per second.
pub const TICKS_PER_SECOND: Off<i16> = Off::new(2);
/// The game mode in which the report's bit 0 is cleared and nothing is
/// deleted.
pub const MODE_SILENT: u8 = 4;

/// Guest memory, the tables and `d5b60`.
pub trait GuestMem {
    fn read_u8(&self, at: u32) -> u8;
    fn read_u16(&self, at: u32) -> u16;
    fn read_u32(&self, at: u32) -> u32;
    fn write_u8(&mut self, at: u32, v: u8);
    fn write_u16(&mut self, at: u32, v: u16);
    fn write_u32(&mut self, at: u32, v: u32);

    /// The object table's header of a handle: `[[0x4e0300] + 0x44] +
    /// slot * 12`; its `+3` is the object's type, its `+8` the body.
    fn header(&self, h: Datum) -> u32;
    /// A tag's definition: `[[0x4e3b44] + (tag & ffff) * 16 + 8]`.
    fn definition(&self, tag: u32) -> u32;
    /// `d5b60`: the object's damage information, 0 for none.
    fn info(&mut self, h: Datum) -> u32;
    /// A kernel entered a frame whose lowest address is `lowest`: the guest
    /// calls it makes must go below it.
    fn enter(&mut self, lowest: u32);
    /// The guest calls that follow are made at exactly `esp`: a kernel run
    /// inline at retail's depth, or its caller back at its own `ESP`
    /// after one. A host that keeps only a lowest frame takes it as
    /// [`GuestMem::enter`].
    fn place(&mut self, esp: u32) {
        self.enter(esp);
    }

    /// The body of the object a handle names.
    fn body(&self, h: Datum) -> u32 {
        self.read_u32(self.header(h).wrapping_add(8))
    }
    fn f32_at(&self, at: u32) -> f32 {
        f32::from_bits(self.read_u32(at))
    }
    fn put_f32(&mut self, at: u32, v: f32) {
        self.write_u32(at, v.to_bits());
    }
    /// The game mode byte, `[[0x4e6948] + 0xc]`.
    fn mode(&self) -> u8 {
        self.read_u8(self.read_u32(GAME_MODE_RECORD).wrapping_add(0x0c))
    }
}

/// Whether the object type byte `kind` is a biped or a vehicle (`shl`
/// takes the count mod 32; `test dl, 3`).
pub fn unit_kind(kind: u8) -> bool {
    (1u32 << (kind & 31)) & 3 != 0
}

/// A fake guest for the kernels' tests: bytes in a map, objects at slots,
/// definitions by tag.
#[cfg(test)]
pub mod fake {
    use std::collections::HashMap;

    use super::*;

    pub const HEADERS: u32 = 0x1000;
    pub const BODIES: u32 = 0x10000;
    pub const DEFS: u32 = 0x40000;
    pub const MODES: u32 = 0x7000;

    pub struct Mem {
        pub bytes: HashMap<u32, u8>,
        pub infos: HashMap<u32, u32>,
        pub lowest: u32,
    }

    impl Default for Mem {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Mem {
        pub fn new() -> Self {
            let mut m = Mem { bytes: HashMap::new(), infos: HashMap::new(), lowest: u32::MAX };
            m.put_f32(IMAGE_ONE, 1.0);
            m.put_f32(IMAGE_ZERO, 0.0);
            m.put_f32(IMAGE_EPSILON, f32::from_bits(0x38d1_b717));
            m.write_u32(GAME_MODE_RECORD, MODES);
            m
        }

        pub fn slot_body(slot: u32) -> u32 {
            BODIES + slot * 0x400
        }

        pub fn def_of(tag: u32) -> u32 {
            DEFS + (tag & 0xffff) * 0x400
        }

        /// An object at `slot` of `kind` whose body's tag is `tag`; its
        /// handle. Its links are none.
        pub fn object(&mut self, slot: u32, kind: u8, tag: u32) -> Datum {
            let h = Datum(0xe000_0000 | slot);
            let header = HEADERS + slot * 12;
            let body = Self::slot_body(slot);
            self.write_u8(header + 3, kind);
            self.write_u32(header + 8, body);
            self.write_u32(body, tag);
            self.write_u8(body + 0xaa, kind);
            for link in [0x0c, 0x10, 0x14] {
                self.write_u32(body + link, u32::MAX);
            }
            h
        }

        pub fn set_mode(&mut self, mode: u8, game_type: u32) {
            self.write_u8(MODES + 0x0c, mode);
            self.write_u32(MODES + 8, game_type);
        }
    }

    /// `impl GuestMem for $t` by forwarding to the [`Mem`] in its field `$f`.
    macro_rules! delegate_guest_mem {
        ($t:ty, $f:ident) => {
            impl $crate::damage::guest::GuestMem for $t {
                fn read_u8(&self, at: u32) -> u8 {
                    self.$f.read_u8(at)
                }
                fn read_u16(&self, at: u32) -> u16 {
                    self.$f.read_u16(at)
                }
                fn read_u32(&self, at: u32) -> u32 {
                    self.$f.read_u32(at)
                }
                fn write_u8(&mut self, at: u32, v: u8) {
                    self.$f.write_u8(at, v)
                }
                fn write_u16(&mut self, at: u32, v: u16) {
                    self.$f.write_u16(at, v)
                }
                fn write_u32(&mut self, at: u32, v: u32) {
                    self.$f.write_u32(at, v)
                }
                fn header(&self, h: guest_layout::Datum) -> u32 {
                    self.$f.header(h)
                }
                fn definition(&self, tag: u32) -> u32 {
                    self.$f.definition(tag)
                }
                fn info(&mut self, h: guest_layout::Datum) -> u32 {
                    self.$f.info(h)
                }
                fn enter(&mut self, lowest: u32) {
                    self.$f.enter(lowest)
                }
            }
        };
    }
    pub(crate) use delegate_guest_mem;

    impl GuestMem for Mem {
        fn read_u8(&self, at: u32) -> u8 {
            self.bytes.get(&at).copied().unwrap_or(0)
        }
        fn read_u16(&self, at: u32) -> u16 {
            u16::from_le_bytes([self.read_u8(at), self.read_u8(at + 1)])
        }
        fn read_u32(&self, at: u32) -> u32 {
            u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
        }
        fn write_u8(&mut self, at: u32, v: u8) {
            self.bytes.insert(at, v);
        }
        fn write_u16(&mut self, at: u32, v: u16) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn write_u32(&mut self, at: u32, v: u32) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn header(&self, h: Datum) -> u32 {
            HEADERS + (h.raw() & 0xffff) * 12
        }
        fn definition(&self, tag: u32) -> u32 {
            Self::def_of(tag)
        }
        fn info(&mut self, h: Datum) -> u32 {
            self.infos.get(&h.raw()).copied().unwrap_or(0)
        }
        fn enter(&mut self, lowest: u32) {
            self.lowest = self.lowest.min(lowest);
        }
    }
}
