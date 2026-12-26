//! Divider rectangles on the alternate view's shared UI canvas.

use guest_layout::memory::{GuestMemory, MemFault};

const SPLIT_LAYOUT: u32 = 0x004b_a048;
const VIEW_COUNT: u32 = 0x004b_a04c;
const BLACK: u32 = 0xff00_0000;

// Canvas rectangles in top, left, bottom, right order.
const HORIZONTAL: [i16; 4] = [239, 0, 241, 640];
const VERTICAL: [i16; 4] = [0, 319, 480, 321];

pub(super) fn draw(
    mem: &mut dyn GuestMemory,
    mut fill: impl FnMut(&mut dyn GuestMemory, [i16; 4], u32),
) -> Result<(), MemFault> {
    if mem.i32(VIEW_COUNT)? <= 1 {
        return Ok(());
    }

    let horizontal_first = mem.i32(SPLIT_LAYOUT)? == 1;
    let (first, mut second) = if horizontal_first {
        (HORIZONTAL, VERTICAL)
    } else {
        (VERTICAL, HORIZONTAL)
    };
    fill(mem, first, BLACK);

    // Re-read the count after the first draw. At three views the second
    // divider spans only the half of the canvas with two views.
    match mem.i32(VIEW_COUNT)? {
        count if count <= 2 => return Ok(()),
        3 if horizontal_first => second[0] = 240,
        3 => second[1] = 320,
        _ => {}
    }
    fill(mem, second, BLACK);
    Ok(())
}

#[cfg(test)]
mod tests;
