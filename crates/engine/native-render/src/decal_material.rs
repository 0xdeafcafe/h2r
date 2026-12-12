//! The decal material in Rust: what the guest's state wrapper `0x00043a40`
//! sets for each of the seven modes (docs/engine/native-render/objects/native-decals.md,
//! "Effective render state"), as data. A render state is a call of
//! `0x000222d0` (`edi` the value, `esi` the index into the device's render
//! words, so `raw.render[index]` of a draw snapshot); the combiner is the
//! 60-word pixel shader definition the wrapper builds at `0x00484f68` and
//! hands to `0x0001ccf0`. Every scene decal takes its states and combiner
//! from here (`game-render/src/native_decals_glue.rs`, `mode_state`).
//!
//! Not here: the vertex program (engine vertex slot 3, `0x0001cc30`), read
//! from the map's `vrtx` tag, and the constants, which are the view's
//! (`program::frame_vertex`).

use crate::decal::Mode;

/// Render state indices the wrapper sets (`0x000222d0`'s `esi`).
pub mod state {
    pub const ZFUNC: u8 = 0x39;
    pub const ZWRITE: u8 = 0x40;
    pub const BLEND_ENABLE: u8 = 0x3b;
    pub const SRC_BLEND: u8 = 0x3e;
    pub const DEST_BLEND: u8 = 0x3f;
    pub const BLEND_OP: u8 = 0x4a;
    pub const SOLID_OFFSET: u8 = 0x51;
    pub const OFFSET_CONSTANT: u8 = 0x4e;
    pub const OFFSET_SLOPE: u8 = 0x4d;
}

/// The engine vertex shader slot the pass selects (`0x00043fe8`).
pub const VERTEX_SLOT: u32 = 3;
/// The float the wrapper loads as the polygon offset constant for modes 0
/// to 5 (`[0x0045e48c]`).
pub const OFFSET_CONSTANT_ADDRESS: u32 = 0x0045_e48c;
/// Words of the combiner definition.
pub const WORDS: usize = 60;

/// One mode's material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    pub mode: Mode,
    /// `(index, value)` in the order the wrapper sets them.
    pub states: Vec<(u8, u32)>,
    /// The combiner definition.
    pub combiner: [u32; WORDS],
}

/// A block built by the wrapper: words addressed as the guest does
/// (`0x00484f68 + 4 * n`).
struct Block([u32; WORDS]);

impl Block {
    fn set(&mut self, address: u32, value: u32) {
        self.0[((address - 0x0048_4f68) / 4) as usize] = value;
    }
}

const TEXTURE_MODES: u32 = 0x0048_5040;
const COMBINER_COUNT: u32 = 0x0048_503c;
const FINAL_CONSTANT0: u32 = 0x0048_5014;
const ALPHA_INPUT0: u32 = 0x0048_4f68;
const ALPHA_INPUT1: u32 = 0x0048_4f6c;
const FINAL_ABCD: u32 = 0x0048_4f88;
const FINAL_EFG: u32 = 0x0048_4f8c;
const CONSTANT0: u32 = 0x0048_4f90;
const ALPHA_OUTPUT0: u32 = 0x0048_4fd0;
const ALPHA_OUTPUT1: u32 = 0x0048_4fd4;
const RGB_INPUT0: u32 = 0x0048_4ff0;
const RGB_INPUT1: u32 = 0x0048_4ff4;
const RGB_OUTPUT0: u32 = 0x0048_501c;
const RGB_OUTPUT1: u32 = 0x0048_5020;

/// `0x00043a40`'s material for `mode`; `offset` is the bits of
/// `[0x0045e48c]`.
///
/// Modes 0 to 5 test the depth `LESSEQUAL` and do not write it
/// (`0x00043b83..0x00043bad`: methods `0x40354` = `0x203` and `0x4035c` = 0,
/// the device's `ZFUNC` and `ZWRITEENABLE` slots `0x0040757c` and
/// `0x00407598`). A decal lies on the surface it marks, so a decal that
/// wrote its offset depth would hide the next one over the same ground:
/// two decals at one depth fight pixel by pixel.
pub fn material(mode: Mode, offset: u32) -> Material {
    use state::*;
    let mut b = Block([0; WORDS]);
    let mut states = Vec::new();
    if mode != Mode::Opaque {
        states.extend([(ZFUNC, 0x203), (ZWRITE, 0)]);
    }
    match mode {
        Mode::Opaque => {
            states.extend([(ZFUNC, 0x207), (ZWRITE, 1)]);
            b.set(TEXTURE_MODES, 0);
            b.set(COMBINER_COUNT, 0x11001);
            b.set(FINAL_CONSTANT0, 0x00ff_0000);
            b.set(FINAL_ABCD, 1);
            b.set(FINAL_EFG, 0);
            states.extend([(BLEND_ENABLE, 0), (SOLID_OFFSET, 0)]);
            return Material { mode, states, combiner: b.0 };
        }
        Mode::Alpha0 | Mode::Alpha1 => {
            one_stage(&mut b);
            b.set(FINAL_ABCD, 0x0f15_0000);
            b.set(FINAL_EFG, 0x0c1c_1c00);
            states.extend([(BLEND_ENABLE, 1), (SRC_BLEND, 1), (DEST_BLEND, 0x303), (BLEND_OP, 0x8006)]);
        }
        Mode::Multiply | Mode::Darken => {
            let multiply = mode == Mode::Multiply;
            let rgb = (if multiply { 0x80 } else { 0 } + 0x20) << 8 | 0x081c_003c;
            b.set(RGB_INPUT1, rgb);
            b.set(TEXTURE_MODES, 1);
            b.set(COMBINER_COUNT, 0x11002);
            b.set(ALPHA_INPUT0, 0x1814_0000);
            b.set(ALPHA_OUTPUT0, 0xc0);
            b.set(RGB_OUTPUT1, 0xc00);
            b.set(FINAL_ABCD, 0xc);
            states.extend([
                (BLEND_ENABLE, 1),
                (SRC_BLEND, 0x306),
                (DEST_BLEND, if multiply { 0x300 } else { 0 }),
                (BLEND_OP, 0x8006),
            ]);
        }
        Mode::Maximum => {
            one_stage(&mut b);
            b.set(FINAL_ABCD, 0x0c1c_0000);
            states.extend([(BLEND_ENABLE, 1), (SRC_BLEND, 1), (DEST_BLEND, 1), (BLEND_OP, 0x8008)]);
        }
        Mode::Additive => {
            // Maximum's combiner (texture times diffuse) with the add op.
            one_stage(&mut b);
            b.set(FINAL_ABCD, 0x0c1c_0000);
            states.extend([(BLEND_ENABLE, 1), (SRC_BLEND, 1), (DEST_BLEND, 1), (BLEND_OP, 0x8006)]);
        }
        Mode::Alpha5 => {
            b.set(TEXTURE_MODES, 1);
            b.set(COMBINER_COUNT, 0x11002);
            b.set(CONSTANT0, 0xff);
            b.set(RGB_INPUT0, 0x0804_0501);
            b.set(RGB_OUTPUT0, 0xcd);
            b.set(ALPHA_INPUT0, 0x3814_0000);
            b.set(ALPHA_OUTPUT0, 0xc0);
            b.set(RGB_INPUT1, 0x182b_200b);
            b.set(RGB_OUTPUT1, 0xd00);
            b.set(ALPHA_INPUT1, 0x1c0d_0000);
            b.set(ALPHA_OUTPUT1, 0xc0);
            b.set(FINAL_ABCD, 0x0f14_0000);
            b.set(FINAL_EFG, 0x0c0d_1c00);
            states.extend([(BLEND_ENABLE, 1), (SRC_BLEND, 1), (DEST_BLEND, 0x303), (BLEND_OP, 0x8006)]);
        }
    }
    states.extend([(SOLID_OFFSET, 1), (OFFSET_CONSTANT, offset), (OFFSET_SLOPE, 0)]);
    Material { mode, states, combiner: b.0 }
}

/// The one combiner stage of modes 0, 1 and 4: texture times diffuse.
fn one_stage(b: &mut Block) {
    b.set(TEXTURE_MODES, 1);
    b.set(COMBINER_COUNT, 0x11001);
    b.set(RGB_INPUT0, 0x0804_0000);
    b.set(RGB_OUTPUT0, 0xc0);
    b.set(ALPHA_INPUT0, 0x1814_0000);
    b.set(ALPHA_OUTPUT0, 0xc0);
}

/// The rasterizer data (`[0x00485a80]`), whose `+0x5c` is the table of
/// engine vertex shaders (8-byte elements, the `vrtx` datum at `+4`).
pub const RASTERIZER: u32 = 0x0048_5a80;
/// The tag instance table pointer (16-byte slots: group, datum, data).
pub const TAG_TABLE: u32 = 0x004e_3b44;

/// A tag's data: `[[TAG_TABLE] + 16 * index + 8]`.
pub(crate) fn tag_data(word: &dyn Fn(u32) -> Option<u32>, datum: u32) -> Option<u32> {
    word(word(TAG_TABLE)?.checked_add((datum & 0xffff) * 16 + 8)?)
}

/// The image `0x00137550` gives for image `index` of `bitmap`: 0 for a
/// tag that is not there or an index outside the tag's images.
pub(crate) fn image_at(word: &dyn Fn(u32) -> Option<u32>, bitmap: u32, index: i32) -> Option<u32> {
    let tag = tag_data(word, bitmap)?;
    let index = index as i16;
    if tag == 0 || index < 0 {
        return Some(0);
    }
    if i32::from(index) >= word(tag.checked_add(0x44)?)? as i32 {
        return Some(0);
    }
    Some(word(tag.checked_add(0x48)?)?.wrapping_add(index as u32 * 0x74))
}

/// The vertex default `v10` the callback sets from a record's tint
/// (`+0x24`, a `D3DCOLOR`): `D3DDevice_SetVertexData4ub(10, r, g, b, a)`
/// at `0x00044132`, each byte over 255 as the device takes it.
pub fn tint(colour: u32) -> [f32; 4] {
    let [b, g, r, a] = colour.to_le_bytes();
    [r, g, b, a].map(|v| f32::from(v) / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_sets_the_wrappers_states_in_order() {
        let get = |m| material(Mode::from_guest(m).unwrap(), 0x3f80_0000).states;
        assert_eq!(get(6), [(0x39, 0x207), (0x40, 1), (0x3b, 0), (0x51, 0)]);
        // Modes 0 to 5: depth LESSEQUAL, not written, before the blend.
        let depth = [(0x39, 0x203), (0x40, 0)];
        let tail = [(0x51, 1), (0x4e, 0x3f80_0000), (0x4d, 0)];
        for m in 0..6 {
            assert_eq!(get(m)[..2], depth, "mode {m}");
        }
        assert_eq!(get(0)[2..6], [(0x3b, 1), (0x3e, 1), (0x3f, 0x303), (0x4a, 0x8006)]);
        assert_eq!(get(0)[6..], tail);
        assert_eq!(get(1), get(0));
        assert_eq!(get(5), get(0));
        assert_eq!(get(2)[2..6], [(0x3b, 1), (0x3e, 0x306), (0x3f, 0x300), (0x4a, 0x8006)]);
        assert_eq!(get(3)[4], (0x3f, 0));
        assert_eq!(get(4)[2..6], [(0x3b, 1), (0x3e, 1), (0x3f, 1), (0x4a, 0x8008)]);
        assert_eq!(get(4)[6..], tail);
    }

    #[test]
    fn additive_is_maximums_material_with_the_add_op() {
        let max = material(Mode::Maximum, 0x3f80_0000);
        let add = material(Mode::Additive, 0x3f80_0000);
        assert_eq!(add.combiner, max.combiner);
        assert_eq!(add.states[2..6], [(0x3b, 1), (0x3e, 1), (0x3f, 1), (0x4a, 0x8006)]);
        assert_eq!(add.states[..2], max.states[..2]);
        assert_eq!(add.states[6..], max.states[6..]);
    }

    #[test]
    fn each_mode_builds_the_wrappers_combiner() {
        let c = |m| material(Mode::from_guest(m).unwrap(), 0).combiner;
        // Words by definition index: 0 alpha input, 8 final abcd, 34 rgb
        // input, 53 count, 54 texture modes.
        assert_eq!((c(6)[53], c(6)[54], c(6)[43], c(6)[8]), (0x11001, 0, 0x00ff_0000, 1));
        assert_eq!((c(0)[0], c(0)[8], c(0)[9], c(0)[34], c(0)[45], c(0)[26]), (0x1814_0000, 0x0f15_0000, 0x0c1c_1c00, 0x0804_0000, 0xc0, 0xc0));
        assert_eq!(c(0), c(1));
        assert_eq!((c(2)[35], c(3)[35]), (0x081c_a03c, 0x081c_203c));
        assert_eq!((c(2)[53], c(2)[46], c(2)[8]), (0x11002, 0xc00, 0xc));
        assert_eq!((c(4)[8], c(4)[53]), (0x0c1c_0000, 0x11001));
        assert_eq!((c(5)[10], c(5)[34], c(5)[35], c(5)[45], c(5)[27], c(5)[1], c(5)[0]), (0xff, 0x0804_0501, 0x182b_200b, 0xcd, 0xc0, 0x1c0d_0000, 0x3814_0000));
    }

    #[test]
    fn the_tint_is_set_as_red_green_blue_alpha_over_255() {
        assert_eq!(tint(0x80ff_0033), [1.0, 0.0, 51.0 / 255.0, 128.0 / 255.0]);
    }
}
