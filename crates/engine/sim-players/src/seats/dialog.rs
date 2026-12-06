//! The dialog test `0x148fff(index)` the local action builder asks for its
//! user's controller: whether the dialog sources the index names (a
//! controller's own, then every controller's) hold the input blocked for
//! that index.
//!
//! Each source is a block `g`: it is live when the words at `g + 8` and
//! `g + 0xc` are not both zero (`0x1473b6`), and it answers with a bit of
//! the `i16` mask at `[g + 0x34] + 8`, a missing record meaning no bit
//! (`0x235276`). The index names a controller, `0` to `3`, any other being
//! the shared one, `4` (`0x1910b8`). For a controller the test walks that
//! controller's three arrays, one block each (`0x54d884`, `0x54d76c` at
//! stride `0x38` and `0x54d62c` at `0x40`); the first live block answers,
//! and a `false` answer retries as the shared controller. The shared
//! controller walks five blocks in order: `0x54d99c`, its array entries
//! `0x54d964`, `0x54dba8`, `0x54d84c`, `0x54d9e0` and `0x54d72c`.

/// The shared controller's number.
pub const SHARED: u32 = 4;

/// The controller a dialog index names (`0x1910b8`).
pub fn controller(index: u32) -> u32 {
    if index < SHARED { index } else { SHARED }
}

/// The blocks to test for `controller`, in the order `0x148fff` tests them.
pub fn sources(controller: u32) -> Vec<u32> {
    let mut sources = Vec::with_capacity(6);
    let shared = controller == SHARED;
    if shared {
        sources.push(0x0054_d99c);
    }
    sources.push(0x0054_d884 + controller * 0x38);
    if shared {
        sources.push(0x0054_dba8);
    }
    sources.push(0x0054_d76c + controller * 0x38);
    if shared {
        sources.push(0x0054_d9e0);
    }
    sources.push(0x0054_d62c + controller * 0x40);
    sources
}

/// The bit of an `i16` mask `0x235276` tests: `index` modulo 32, the mask
/// sign-extended.
pub fn mask_has(mask: i16, index: u32) -> bool {
    (i32::from(mask) as u32) & (1 << (index & 31)) != 0
}

/// `0x148fff(index)`. `live(g)` is `[g+8] | [g+0xc] != 0`; `blocks(g)` is
/// the block's mask test at `index`. Queries are lazy and in the original's
/// order.
pub fn dialog_blocked<E>(
    index: u32,
    mut live: impl FnMut(u32) -> Result<bool, E>,
    mut blocks: impl FnMut(u32) -> Result<bool, E>,
) -> Result<bool, E> {
    let mut controller = controller(index);
    loop {
        let mut blocked = false;
        for source in sources(controller) {
            if live(source)? {
                blocked = blocks(source)?;
                break;
            }
        }
        if controller == SHARED || blocked {
            return Ok(blocked);
        }
        controller = SHARED;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(index: u32, live: &[u32], blocks: &[u32]) -> (bool, Vec<u32>) {
        let mut asked = Vec::new();
        let r = dialog_blocked::<()>(
            index,
            |g| {
                asked.push(g);
                Ok(live.contains(&g))
            },
            |g| Ok(blocks.contains(&g)),
        )
        .unwrap();
        (r, asked)
    }

    #[test]
    fn an_index_names_a_controller_or_the_shared_one() {
        assert_eq!([0, 1, 2, 3, 4, 5, 99, u32::MAX].map(controller), [0, 1, 2, 3, 4, 4, 4, 4]);
    }

    #[test]
    fn the_sources_run_in_the_original_order() {
        assert_eq!(sources(1), [0x54d8bc, 0x54d7a4, 0x54d66c]);
        assert_eq!(
            sources(4),
            [0x54d99c, 0x54d964, 0x54dba8, 0x54d84c, 0x54d9e0, 0x54d72c]
        );
    }

    #[test]
    fn the_first_live_source_answers() {
        let (r, asked) = run(1, &[0x54d7a4, 0x54d66c], &[0x54d7a4]);
        assert!(r);
        assert_eq!(asked, [0x54d8bc, 0x54d7a4]);
    }

    #[test]
    fn a_controller_that_is_clear_retries_as_the_shared_one() {
        // Controller 1's live block does not block; the shared one's does.
        let (r, _) = run(1, &[0x54d7a4, 0x54d9e0], &[0x54d9e0]);
        assert!(r);
        let (r, asked) = run(1, &[], &[]);
        assert!(!r);
        // Three sources for controller 1, six for the shared one.
        assert_eq!(asked.len(), 9);
        // The shared controller does not retry.
        let (r, asked) = run(7, &[0x54d99c], &[]);
        assert!(!r);
        assert_eq!(asked, [0x54d99c]);
    }

    #[test]
    fn a_mask_is_sign_extended_and_the_shift_wraps() {
        assert!(mask_has(1, 0));
        assert!(!mask_has(1, 1));
        assert!(mask_has(-1, 31));
        assert!(mask_has(i16::MIN, 20));
        assert!(mask_has(1, 32));
        assert!(!mask_has(0, 3));
    }
}
