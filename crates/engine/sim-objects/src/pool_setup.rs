//! Making a guest datum array at a `Limits` count where a lifted
//! initialiser has an immediate (docs/engine/sim-effects/effects-parts.md,
//! "Pool setup"). The light (`0xbffa0`), effect (`0x175b50`) and particle
//! (`0x173de0`) initialisers each do, for every array they own:
//!
//! ```text
//! a = [[0x510c2c]](bytes)        game-state allocator, vtable slot 0, thiscall
//! if a: 0x16b5f0(a, name, [0x510c2c]; ecx 0, edx size, ebx count)
//!       a+0x2a |= 4              the contiguous flag
//! [global] = a
//! ```
//!
//! [`make`] is that sequence over a [`PoolHost`], which answers the
//! allocator's slot ([`PoolHost::alloc`]: the game-state allocator `0x124700`
//! as `guest_layout::game_state::allocate`, any other slot a guest call);
//! `0x16b5f0` is [`DatumArray::initialize_contiguous`].
//!
//! The arena always gives the array retail's bytes, so the game-state
//! block's layout and its size checksum (`[0x4e608c]`) are retail's for any
//! limits. An array at or under retail's count is laid out in those bytes;
//! one over it is laid out in our own guest memory outside the block
//! ([`Place::outside`]), and its arena bytes, unused, are noted with it
//! (`pool_sizes::outside`), which carries it with the block. [`plan`] picks
//! which.

use std::future::Future;

use guest_layout::datum::{DatumArray, flags, layout};
use guest_layout::global;
use guest_layout::memory::{GuestMemory, MemFault};
use pool_sizes::Pool;
use pool_sizes::outside::{Entry, note};

/// The game-state allocator object; its vtable's first slot allocates
/// `(bytes)` from the game-state block (`0x124700` in retail, which is
/// `guest_layout::game_state::allocate`: the size rounded up to 4, the
/// cursor `[0x4e6084]` raised, the size fed to the block's checksum; never
/// 0, never bounds-checked).
pub const ALLOCATOR: u32 = global::GAME_STATE_ALLOCATOR.base;

/// The most elements an array may have: a handle's index is 16 bits, and
/// index `0xffff` under salt `0xffff` would be the handle `-1` ("none").
pub const MAX_COUNT: u32 = 0xffff;

/// Alignment of each array in the outside block.
pub const OUTSIDE_ALIGN: u32 = 0x10;

/// One guest array an initialiser makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Array {
    /// The pool's row in the table of sizes.
    pub pool: Pool,
    /// The global holding the array's address.
    pub global: u32,
    /// The name string's address (`0x16b650` copies it into the header).
    pub name: u32,
    /// Bytes per element.
    pub size: u32,
    /// Retail's count (the initialiser's `mov ebx, imm`).
    pub retail: u32,
}

impl Array {
    /// The bytes the arena gives the array: retail's, whatever the count.
    pub const fn arena_bytes(&self) -> u32 {
        bytes(self.retail, self.size)
    }
}

/// The bytes of a contiguous array of `count` elements of `size`: the
/// header, the elements and the bitmap (what each initialiser pushes).
pub const fn bytes(count: u32, size: u32) -> u32 {
    layout::HEADER_SIZE + count * size + count.div_ceil(32) * 4
}

/// Where one array is made, and at what count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub count: u32,
    /// Our own guest memory for an array over retail's count; `None`:
    /// the arena's bytes.
    pub outside: Option<u32>,
}

/// The outside bytes a set of arrays needs for `counts`: each array over
/// retail's count, aligned to [`OUTSIDE_ALIGN`]. 0: all fit the arena.
pub fn outside_bytes<const N: usize>(arrays: &[Array; N], counts: [u32; N]) -> u32 {
    let mut n = 0;
    for (a, c) in arrays.iter().zip(counts) {
        let c = c.min(MAX_COUNT);
        if c > a.retail {
            n = align(n) + bytes(c, a.size);
        }
    }
    align(n)
}

fn align(n: u32) -> u32 {
    n.div_ceil(OUTSIDE_ALIGN) * OUTSIDE_ALIGN
}

/// Each array's place for `counts` (held to [`MAX_COUNT`]): over retail's
/// count, a slice of `outside` (laid out as [`outside_bytes`] counts it);
/// with no outside block, retail's count in the arena.
pub fn plan<const N: usize>(arrays: &[Array; N], counts: [u32; N], outside: Option<u32>) -> [Place; N] {
    let mut at = 0u32;
    std::array::from_fn(|i| {
        let (a, c) = (&arrays[i], counts[i].min(MAX_COUNT));
        if c <= a.retail {
            return Place { count: c, outside: None };
        }
        match outside {
            Some(base) => {
                at = align(at);
                let p = Place { count: c, outside: Some(base + at) };
                at += bytes(c, a.size);
                p
            }
            None => Place { count: a.retail, outside: None },
        }
    })
}

/// Retail's places for a set of arrays.
pub fn retail<const N: usize>(arrays: &[Array; N]) -> [Place; N] {
    std::array::from_fn(|i| Place { count: arrays[i].retail, outside: None })
}

/// What an initialiser needs from the running game.
pub trait PoolHost {
    type Error: From<MemFault>;
    /// Guest memory for one closure.
    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<R, MemFault>) -> Result<R, Self::Error>;
    /// `[[allocator]](bytes)`: the allocator's first vtable slot, `ecx` the
    /// allocator, `bytes` on the stack; `eax`. A host checks the slot: the
    /// game-state allocator `0x124700` may run in Rust
    /// (`guest_layout::game_state::allocate`), any other is a guest call.
    fn alloc(&mut self, allocator: u32, bytes: u32) -> impl Future<Output = Result<u32, Self::Error>> + Send;
}

/// One array, as the initialiser makes it: the arena's bytes from the
/// allocator, the array laid out at `place` (in those bytes or outside),
/// its contiguous flag set and its global stored. The array's address (0
/// when the allocator answered 0 and there is no outside block, as retail
/// leaves it).
pub async fn make<H: PoolHost + Send>(h: &mut H, array: &Array, place: Place) -> Result<u32, H::Error> {
    let allocator = h.mem(|m| m.u32(ALLOCATOR))?;
    let arena = h.alloc(allocator, array.arena_bytes()).await?;
    let at = place.outside.unwrap_or(arena);
    h.mem(|m| {
        if at != 0 {
            let a = DatumArray::at(at);
            a.initialize_contiguous(m, array.name, place.count as i32, array.size as i32, 0, allocator)?;
            let f = m.u8(at.wrapping_add(layout::FLAGS))?;
            m.set_u8(at.wrapping_add(layout::FLAGS), f | flags::CONTIGUOUS)?;
            if place.outside.is_some() && arena != 0 {
                let len = bytes(place.count, array.size);
                note(m, Entry { pool: array.pool, at, len, idle: arena, idle_len: array.arena_bytes() })?;
            }
        }
        m.set_u32(array.global, at)
    })?;
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Array = Array { pool: Pool::Particles, global: 0x100, name: 0x200, size: 0x40, retail: 0x400 };
    const B: Array = Array { pool: Pool::ParticleSystems, global: 0x104, name: 0x210, size: 0x54, retail: 0x80 };

    #[test]
    fn bytes_are_what_retail_pushes() {
        // `push 1906Ch` (0x175b5b), `push 788Ch`, `push 17458h` (0xbffac),
        // `push 2A5Ch`, `push 100CCh`, `push 4C6Ch`, `push 346Ch` (0x173de0).
        assert_eq!(bytes(0x100, 0x190), 0x1906c);
        assert_eq!(bytes(0x200, 0x3c), 0x788c);
        assert_eq!(bytes(0x15e, 0x110), 0x17458);
        assert_eq!(bytes(0x80, 0x54), 0x2a5c);
        assert_eq!(bytes(0x400, 0x40), 0x100cc);
        assert_eq!(bytes(0x100, 0x4c), 0x4c6c);
        assert_eq!(bytes(0x100, 0x34), 0x346c);
        assert_eq!(guest_layout::datum::bitmap_bytes(0x15e), 0x2c);
    }

    #[test]
    fn retail_counts_stay_in_the_arena() {
        let arrays = [A, B];
        assert_eq!(outside_bytes(&arrays, [0x400, 0x80]), 0);
        assert_eq!(plan(&arrays, [0x400, 0x80], Some(0x9000)), retail(&arrays));
        assert_eq!(plan(&arrays, [0x10, 0x80], None)[0], Place { count: 0x10, outside: None });
    }

    #[test]
    fn a_larger_count_goes_outside_aligned_or_stays_retail_with_no_block() {
        let arrays = [A, B];
        let counts = [0x401, 0x100];
        let n = outside_bytes(&arrays, counts);
        let first = bytes(0x401, 0x40);
        assert_eq!(n, (first.div_ceil(16) * 16) + bytes(0x100, 0x54).div_ceil(16) * 16);
        let p = plan(&arrays, counts, Some(0xa0c8_1000));
        assert_eq!(p[0], Place { count: 0x401, outside: Some(0xa0c8_1000) });
        assert_eq!(p[1], Place { count: 0x100, outside: Some(0xa0c8_1000 + first.div_ceil(16) * 16) });
        assert!(p[1].outside.unwrap() + bytes(0x100, 0x54) <= 0xa0c8_1000 + n);
        assert_eq!(plan(&arrays, counts, None), retail(&arrays));
        // Past a 16-bit index: held to MAX_COUNT.
        assert_eq!(plan(&[A], [0x2_0000], Some(0))[0].count, MAX_COUNT);
    }
}
