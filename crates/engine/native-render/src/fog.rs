//! Planar fog on layer 16 (docs/engine/native-render/world/native-water-fog.md).
//! The game view checks [`layer_draws`] before drawing the visible BSP.
//! [`planar_gate`] and [`layer_implementation`] describe how the retail
//! geometry build picks a pass for each render record.

use scene_extract::GuestRead;

/// The planar fog layer.
pub const FOG_LAYER: usize = 16;
/// The layer draw's own gate (`0x00044582`): the fog mode (`0x0048574c`)
/// and the two fog bytes (`0x00485a75`, `0x00485a76`, the second the
/// player-chain's; the word at `0x00485a74`'s bytes 1 and 2, as
/// [`crate::skip::STENCIL_OFF_FLAGS`] reads it). Layer 16 draws when the
/// mode is 3 or either byte is set; the same test gates a native pass.
pub const FOG_MODE: u32 = scene_extract::layout::camera::VIEW_FOG;
pub const FOG_BYTES: u32 = crate::skip::STENCIL_OFF_FLAGS;
/// Layer 16's implementation chooser is the geometry build's own case
/// (`0x0004cbf0`, the jump table entry `0x0004cdc8`; layers 3, 16, 18 and
/// 19 have their own), not `0x00015d70`'s answer. Its inputs are the
/// render record's flag word `+0` and one byte, `[0x004ba004]`, which
/// with both fog bytes ([`FOG_BYTES`]) clear is the planar gate
/// ([`planar_gate`]).
pub const PLANAR_READY: u32 = 0x004b_a004;

/// Bit 7 of the record's `+0`: the record has a layer-16 entry at all.
pub const RECORD_FOG: u32 = 1 << 7;
/// Bit 8 of the record's `+0`: the record's entry exists only without the
/// planar gate (implementation 1); clear, it is implementation 2 with the
/// gate and 0 without.
pub const RECORD_FOG_UNGATED: u32 = 1 << 8;

/// The implementation layer 16's build stores in the entry's byte `+4`
/// for a record with flag word `record` (`0x0004cdc8`..`0x0004ce0c`), or
/// `None` for no entry (the layer draws nothing of the item):
///
/// - bit 7 clear: no entry;
/// - bit 8 clear: 2 with the planar gate, 0 without;
/// - bit 8 set: 1 without the planar gate, no entry with it.
pub fn layer_implementation(record: u32, planar: bool) -> Option<u8> {
    if record & RECORD_FOG == 0 {
        return None;
    }
    match (record & RECORD_FOG_UNGATED != 0, planar) {
        (false, true) => Some(2),
        (false, false) => Some(0),
        (true, false) => Some(1),
        (true, true) => None,
    }
}

/// The planar gate the build tests (`0x0004cdc8`..`0x0004cde7`): the byte
/// `[0x004ba004]` non-zero and both fog bytes clear. `None` when the words
/// do not read.
pub fn planar_gate<M: GuestRead + ?Sized>(mem: &M) -> Option<bool> {
    let ready = mem.read_u32(PLANAR_READY)? & 0xff != 0;
    let bytes = crate::skip::fog_bytes_set(mem.read_u32(FOG_BYTES)?);
    Some(ready && !bytes)
}

/// Whether the layer draw would draw layer 16 at all: its own gate
/// (`0x00044582`), as the native pass must apply it. `None` when the
/// gate's words do not read.
pub fn layer_draws(mem: &dyn GuestRead) -> Option<bool> {
    if mem.read_u32(FOG_MODE)? == 3 {
        return Some(true);
    }
    mem.read_u32(FOG_BYTES).map(crate::skip::fog_bytes_set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_extract::testing::Mem;

    #[test]
    fn the_gate_is_the_layer_draws_own() {
        let mut m = Mem::default();
        m.w(FOG_MODE, 0);
        m.w(FOG_BYTES, 0);
        assert_eq!(layer_draws(&m), Some(false));
        m.w(FOG_MODE, 3);
        assert_eq!(layer_draws(&m), Some(true));
        m.w(FOG_MODE, 1);
        assert_eq!(layer_draws(&m), Some(false), "mode 1 alone does not draw");
        for word in [0x0000_0100, 0x0001_0000] {
            m.w(FOG_BYTES, word);
            assert_eq!(layer_draws(&m), Some(true), "a fog byte ({word:#x}) draws");
        }
    }

    /// The chooser of `0x0004cdc8`, every row of its table.
    #[test]
    fn the_layer_16_build_picks_the_implementation_from_the_record_and_the_gate() {
        assert_eq!(layer_implementation(0, true), None, "bit 7 clear: no entry");
        assert_eq!(layer_implementation(RECORD_FOG_UNGATED, false), None, "bit 7 clear whatever bit 8 says");
        assert_eq!(layer_implementation(RECORD_FOG, true), Some(2));
        assert_eq!(layer_implementation(RECORD_FOG, false), Some(0));
        assert_eq!(layer_implementation(RECORD_FOG | RECORD_FOG_UNGATED, false), Some(1));
        assert_eq!(layer_implementation(RECORD_FOG | RECORD_FOG_UNGATED, true), None);
    }

    #[test]
    fn the_planar_gate_wants_the_ready_byte_and_both_fog_bytes_clear() {
        let mut m = Mem::default();
        m.w(PLANAR_READY, 1);
        m.w(FOG_BYTES, 0);
        assert_eq!(planar_gate(&m), Some(true));
        m.w(PLANAR_READY, 0x100); // a byte above the one the build reads
        assert_eq!(planar_gate(&m), Some(false));
        m.w(PLANAR_READY, 1);
        for word in [0x0000_0100, 0x0001_0000] {
            m.w(FOG_BYTES, word);
            assert_eq!(planar_gate(&m), Some(false), "a fog byte ({word:#x}) closes it");
        }
        m.w(FOG_BYTES, 0x0000_00ff); // the word's byte 0 is not one of the two
        assert_eq!(planar_gate(&m), Some(true));
        m.0.remove(&PLANAR_READY);
        assert_eq!(planar_gate(&m), None, "an unreadable gate is not a closed one");
    }
}
