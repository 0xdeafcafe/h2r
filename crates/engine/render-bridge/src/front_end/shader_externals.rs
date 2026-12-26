//! Scope masks for the shader external definitions.

use guest_layout::memory::{GuestMemory, MemFault};

const DEFINITIONS: u32 = 0x0043_e909;
const DEFINITION_SIZE: u32 = 12;
const DEFINITION_COUNT: u32 = 94;
const EXTERNAL_MASKS: u32 = 0x0048_5058;
const MASK_BYTES: u32 = 27 * 4;
const VECTOR_COLORS: u32 = 0x0048_5094;

// For each external type, the start of the mask for shader, object, light,
// object lighting and view. Value and color masks have two words per scope.
// Switch masks have one word per scope.
const SCOPE_MASKS: [[u32; 5]; 3] = [[5, 13, 11, 9, 7], [17, 25, 23, 21, 19], [1, 4, 3, 2, 0]];

pub(super) fn initialize(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.fill(EXTERNAL_MASKS, MASK_BYTES, 0)?;
    for index in 0..DEFINITION_COUNT {
        let definition = DEFINITIONS + index * DEFINITION_SIZE;
        let scopes = mem.u8(definition + 7)? & 0x1f;
        if scopes != 0 {
            let external = mem.u8(definition + 1)?;
            // Each active definition in the read-only table is a value (1),
            // color (2) or switch (3).
            let kind = usize::from(mem.u8(definition)? - 1);
            for (scope, word) in SCOPE_MASKS[kind].into_iter().enumerate() {
                if scopes & (1 << scope) != 0 {
                    set_external(mem, EXTERNAL_MASKS + 4 * word, external)?;
                }
            }
        }
        if mem.u8(definition + 8)? != 0 && mem.u8(definition)? == 2 {
            let external = mem.u8(definition + 1)?;
            set_external(mem, VECTOR_COLORS, external)?;
        }
    }
    Ok(())
}

fn set_external(mem: &mut dyn GuestMemory, mask: u32, external: u8) -> Result<(), MemFault> {
    let external = i32::from(external as i8);
    let at = mask.wrapping_add((external.div_euclid(32) as u32).wrapping_mul(4));
    let word = mem.u32(at)?;
    mem.set_u32(at, word | (1 << external.rem_euclid(32)))
}
