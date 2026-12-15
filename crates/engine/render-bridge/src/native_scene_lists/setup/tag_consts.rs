//! The frame path's tag reads, kept across frames
//! (docs/engine/native-render/objects/native-objects.md, "Kept tag reads").
//!
//! The setup reads the same tag fields for every object it draws, every
//! frame: the tag index entries, the object definition's model, the
//! hlmt's LOD distances, variants and overlays, the render model's
//! regions, permutations, sections, nodes and blend groups, the inverse
//! rest matrices, the shaders' animated properties. [`super::frame_models`]
//! runs its walk inside [`keeping`], and each of those reads comes here:
//! the first read of an address and length goes to the walk's memory and
//! its bytes are kept, and later reads take the kept bytes. A read that
//! faults is not kept, so every later read of it goes to the memory and
//! faults the same way. The reads of an object's own state (its body,
//! its lighting record, its node matrices, a geometry block's residency)
//! never come here. Outside [`keeping`] (the guest's setup, the display
//! views, first person) every read goes to the memory.
//!
//! The kept bytes are one tag generation's: the map load and its BSP
//! (`native_map_work::generation`, `bsp_generation`) and the live writes
//! to tag memory (`native_edits::tag_writes`). [`keeping`] drops them all
//! when any of the three has moved since they were kept, so a write
//! between two frames is read at the second. Each thread keeps its own.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use super::*;

/// The longest read kept: a node's rest matrix (`0x34` bytes) and the
/// hlmt's pose-section mask (32 bytes) fit.
const LONGEST: usize = 64;
/// The kept bytes past which no read is kept; the next [`keeping`] starts
/// again. A map's setup reads keep a few hundred KiB at most.
const LIMIT: usize = 4 << 20;

/// What the kept bytes are valid for: the map generation, the BSP
/// generation and the count of live tag writes.
type Generation = (u64, u64, u64);

fn generation() -> Generation {
    (
        crate::native_map_work::generation(),
        crate::native_map_work::bsp_generation(),
        crate::native_edits::tag_writes(),
    )
}

/// A multiplicative hash of the read's key (an address and a length).
#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

#[derive(Default)]
struct Kept {
    generation: Option<Generation>,
    /// `address << 8 | length` to where its bytes start in `bytes`.
    reads: HashMap<u64, u32, BuildHasherDefault<Mix>>,
    bytes: Vec<u8>,
}

impl Kept {
    fn clear(&mut self, generation: Generation) {
        self.reads.clear();
        self.bytes.clear();
        self.generation = Some(generation);
    }
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
    /// Set inside [`keeping`].
    static ON: Cell<bool> = const { Cell::new(false) };
}

// Tests keep tag reads only inside `in_tests`: the fixtures write tag
// bytes between frames with no live edit, as no game does.
#[cfg(test)]
thread_local! {
    static IN_TESTS: Cell<bool> = const { Cell::new(false) };
    /// Reads answered from the kept bytes.
    static HITS: Cell<u32> = const { Cell::new(0) };
}

fn wanted() -> bool {
    #[cfg(test)]
    {
        IN_TESTS.with(Cell::get)
    }
    #[cfg(not(test))]
    {
        true
    }
}

/// Runs `f` with the tag reads kept: the kept bytes of an older
/// generation are dropped first.
pub(super) fn keeping<R>(f: impl FnOnce() -> R) -> R {
    if !wanted() || ON.with(Cell::get) {
        return f();
    }
    let now = generation();
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.generation != Some(now) || kept.bytes.len() >= LIMIT {
            kept.clear(now);
        }
    });
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            ON.with(|on| on.set(false));
        }
    }
    ON.with(|on| on.set(true));
    let _off = Off;
    f()
}

/// `m`'s bytes at `addr`, kept inside [`keeping`] when the read is whole.
pub(super) fn read(m: &dyn GuestMemory, addr: u32, buf: &mut [u8]) -> std::result::Result<(), MemFault> {
    if buf.is_empty() || buf.len() > LONGEST || !ON.with(Cell::get) {
        return m.read(addr, buf);
    }
    let key = u64::from(addr) << 8 | buf.len() as u64;
    let hit = KEPT.with(|kept| {
        let kept = kept.borrow();
        let Some(&at) = kept.reads.get(&key) else { return false };
        let at = at as usize;
        buf.copy_from_slice(&kept.bytes[at..at + buf.len()]);
        #[cfg(test)]
        HITS.with(|hits| hits.set(hits.get() + 1));
        true
    });
    if hit {
        return Ok(());
    }
    m.read(addr, buf)?;
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.bytes.len() < LIMIT {
            let at = kept.bytes.len() as u32;
            kept.bytes.extend_from_slice(buf);
            kept.reads.insert(key, at);
        }
    });
    Ok(())
}

pub(super) fn u8(m: &dyn GuestMemory, addr: u32) -> std::result::Result<u8, MemFault> {
    let mut b = [0; 1];
    read(m, addr, &mut b)?;
    Ok(b[0])
}

pub(super) fn u16(m: &dyn GuestMemory, addr: u32) -> std::result::Result<u16, MemFault> {
    let mut b = [0; 2];
    read(m, addr, &mut b)?;
    Ok(u16::from_le_bytes(b))
}

pub(super) fn u32(m: &dyn GuestMemory, addr: u32) -> std::result::Result<u32, MemFault> {
    let mut b = [0; 4];
    read(m, addr, &mut b)?;
    Ok(u32::from_le_bytes(b))
}

pub(super) fn i32(m: &dyn GuestMemory, addr: u32) -> std::result::Result<i32, MemFault> {
    u32(m, addr).map(|v| v as i32)
}

pub(super) fn f32(m: &dyn GuestMemory, addr: u32) -> std::result::Result<f32, MemFault> {
    u32(m, addr).map(f32::from_bits)
}

/// `native_scene_lists::ptr` of a tag field.
pub(super) fn ptr(m: &dyn GuestMemory, addr: u32) -> Result<u32> {
    match u32(m, addr)? {
        0 | NONE => Err(Refusal::Layout),
        value => Ok(value),
    }
}

/// `native_scene_lists::tag`: the tag index entry's reads kept.
pub(super) fn tag(m: &dyn GuestMemory, table: u32, datum: u32) -> Result<u32> {
    if datum == NONE {
        return Err(Refusal::Layout);
    }
    let entry = at(table, (datum & 0xffff) * 16)?;
    if u32(m, at(entry, 4)?)? != datum {
        return Err(Refusal::Layout);
    }
    ptr(m, at(entry, 8)?)
}

/// Runs `f` with the tag reads kept, as the game keeps them (tests). The
/// kept bytes start empty.
#[cfg(test)]
pub(super) fn in_tests<R>(f: impl FnOnce() -> R) -> R {
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            IN_TESTS.with(|on| on.set(false));
        }
    }
    forget();
    IN_TESTS.with(|on| on.set(true));
    let _off = Off;
    f()
}

/// Drops every kept read (tests).
#[cfg(test)]
pub(super) fn forget() {
    KEPT.with(|kept| *kept.borrow_mut() = Kept::default());
    HITS.with(|hits| hits.set(0));
}

/// Reads answered from the kept bytes since the last [`forget`] (tests).
#[cfg(test)]
pub(super) fn hits() -> u32 {
    HITS.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// Inside `keeping` a read is kept: the memory's later bytes are not
    /// seen until a live edit moves the generation. A read that faulted is
    /// not kept, and is read again once the bytes are there.
    #[test]
    fn a_kept_read_holds_until_a_tag_write_and_a_fault_is_never_kept() {
        const AT: u32 = 0x1000;
        let mut mem = FakeGuest::new();
        mem.map(AT, 0x100).put_u32(AT, 7);
        in_tests(|| {
            // Another test can move the shared map or BSP generation between
            // the two frames, which only reads the memory again.
            let before = generation();
            keeping(|| assert_eq!(u32(&mem, AT).unwrap(), 7));
            assert_eq!(hits(), 0);
            mem.put_u32(AT, 8);
            let kept = keeping(|| u32(&mem, AT).unwrap());
            if generation() == before {
                assert_eq!((kept, hits()), (7, 1), "kept");
            }
            assert_eq!(u32(&mem, AT).unwrap(), 8, "outside keeping, the memory");
            crate::native_edits::push(crate::native_edits::Edit::Tag { group: u32::from_be_bytes(*b"hlmt"), tag: 0x4141_0002 });
            keeping(|| assert_eq!(u32(&mem, AT).unwrap(), 8, "a tag write drops what was kept"));

            keeping(|| assert!(u32(&mem, 0x2000).is_err()));
            mem.map(0x2000, 0x10).put_u32(0x2000, 9);
            keeping(|| assert_eq!(u32(&mem, 0x2000).unwrap(), 9, "the fault was not kept"));
            // A different length of the same address is its own read.
            keeping(|| assert_eq!(u16(&mem, 0x2000).unwrap(), 9));
        });
    }

    /// The tag index lookup refuses as `native_scene_lists::tag` does.
    #[test]
    fn the_kept_tag_lookup_answers_as_the_plain_one() {
        const TABLE: u32 = 0x1000;
        let mut mem = FakeGuest::new();
        mem.map(TABLE, 0x100).put_u32(TABLE + 0x10 + 4, 0x4141_0001).put_u32(TABLE + 0x10 + 8, 0x5000);
        mem.put_u32(TABLE + 0x20 + 4, 0x4141_0002).put_u32(TABLE + 0x20 + 8, 0);
        in_tests(|| {
            for _ in 0..2 {
                keeping(|| {
                    for datum in [0x4141_0001, 0x4141_0002, 0x4242_0001, NONE, 0x4141_00ff] {
                        assert_eq!(
                            format!("{:?}", tag(&mem, TABLE, datum)),
                            format!("{:?}", super::super::tag(&mem, TABLE, datum)),
                            "{datum:#x}"
                        );
                    }
                });
            }
            assert!(hits() > 0);
        });
    }
}
