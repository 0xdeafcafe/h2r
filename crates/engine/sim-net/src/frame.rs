//! The field frame every entity codec's encoder shares (`0xb56e0` begins a
//! field, `0xb5760` ends it): each field is a presence bit and then a
//! body, the body written only if the update's mask asks for it and the
//! packet still has room for the presence bits of the fields after it.
//! The masks are 64 bits wide here; retail's are 32 (the frame never
//! shifts past the field count, which the codec states).

use crate::stream::Stream;

pub(crate) struct Frame<'a> {
    pub w: &'a mut Stream,
    pub requested: u64,
    pub written: u64,
    pub dropped: u64,
    /// Fields the codec has told the frame not to send (ctx `+0x18`): taken
    /// back at their close without counting as dropped.
    pub skipped: u64,
    /// Bits the fields after this one still need for their presence bits,
    /// plus the caller's extra; falls by one per field.
    pub reserve: i32,
    pub field: u32,
}

impl<'a> Frame<'a> {
    /// `reserve` is the caller's extra plus the codec's field count.
    pub fn new(w: &'a mut Stream, requested: u64, reserve: i32) -> Self {
        Self { w, requested, written: 0, dropped: 0, skipped: 0, reserve, field: 0 }
    }

    /// `0xb56e0`: opens field `field`; true if it is requested (the
    /// presence bit is then written, as 1).
    pub fn begin(&mut self, field: u32) -> bool {
        assert!(field < 64, "sim-net: field {field} past the frame's 64-bit mask");
        self.field = field;
        self.w.push_marker();
        let bit = 1u64 << field;
        if self.requested & bit == 0 {
            return false;
        }
        self.w.write_bit(true);
        self.written |= bit;
        true
    }

    /// The codec's own call (an `or` into ctx `+0x18`, e.g. `0x9e1c3`): the
    /// open field is not to be sent, whatever room there is.
    pub fn skip(&mut self) {
        self.skipped |= 1u64 << self.field;
    }

    /// `0xb5760`: closes the field. It stays if the packet still has room
    /// for the presence bits to come; else it is taken back out, leaving a
    /// zero presence bit.
    pub fn end(&mut self) {
        let bit = 1u64 << self.field;
        if self.written & bit != 0 {
            if self.skipped & bit == 0 && self.w.remaining() >= self.reserve {
                self.w.pop_marker();
            } else {
                // A skipped field (`[ctx + 0x18]`, `0xb5772`) is taken back
                // without the dropped mark (`0xb578d`).
                if self.skipped & bit == 0 {
                    self.dropped |= bit;
                }
                self.written &= !bit;
                self.w.rollback();
            }
        } else {
            self.w.pop_marker();
        }
        if self.written & bit == 0 {
            self.w.pos += 1;
        }
        self.reserve -= 1;
    }
}
