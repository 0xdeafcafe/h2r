//! The light cluster lists' removal `1cae40` over guest memory (docs/rewrites/sim-collision/collision-queries.md,
//! "Light cluster lists"). The list record (`LIGHT_LISTS`) holds three
//! pointers: the cluster head table (`+0`, one handle per cluster), the
//! element array (`+4`, datum array of `{ _, light, next }` cells) and the
//! cell array (`+8`, datum array of `{ _, cluster word, _, next }` cells, one
//! per cluster a light was added under). A light's own chain of cells starts
//! at the word in its element (`+10`).
//!
//! The lists are not a store: the link `c2d00` (a guest function) adds to
//! them and this removes from them, both in guest memory. The register-level
//! port `sim_collision::clusters::abi::light_lists::remove` is the same body
//! for the guest's other callers; `tests/lights_lists_differential.rs` runs
//! this against the lifted original.

use guest_layout::datum::DatumArray;
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};

const NONE: u32 = u32::MAX;

/// `[4e0310]`: the lists' record.
pub const LIGHT_LISTS: u32 = 0x004e_0310;

/// `1cae40 (edi lists; stack: light, first cell)`: frees the light's cells,
/// and from each cell's cluster the first element that names the light,
/// relinking the chain around it. `first` is the word at the light's list
/// cell (`+10`), none for a light in no cluster; the caller sets the cell to
/// none after.
pub fn remove(m: &mut dyn GuestMemory, lists: u32, light: u32, first: u32) -> Result<(), MemFault> {
    let clusters = m.u32(lists)?;
    let elements = DatumArray::at(m.u32(lists.wrapping_add(4))?);
    let cells = DatumArray::at(m.u32(lists.wrapping_add(8))?);
    let mut cell = first;
    while cell != NONE {
        let at = cells.element_addr(m, (cell & 0xffff) as i32)?;
        // `mov si, [cell+4]`, then `movsx edx, si`: the cluster is a signed word.
        let cluster = i32::from(m.u16(at.wrapping_add(4))? as i16);
        let next = m.u32(at.wrapping_add(8))?;
        cells.delete(m, DatumHandle(cell))?;
        let mut slot = clusters.wrapping_add((cluster as u32).wrapping_mul(4));
        if m.u32(slot)? != NONE {
            loop {
                let handle = m.u32(slot)?;
                let element = elements.element_addr(m, (handle & 0xffff) as i32)?;
                if m.u32(element.wrapping_add(4))? == light {
                    let after = m.u32(element.wrapping_add(8))?;
                    elements.delete(m, DatumHandle(handle))?;
                    m.set_u32(slot, after)?;
                    break;
                }
                slot = element.wrapping_add(8);
                if m.u32(slot)? == NONE {
                    break;
                }
            }
        }
        cell = next;
    }
    Ok(())
}
