//! Halo's overflow marks inside the Havok step
//! (docs/engine/sim-havok/sim-rewrite-havok.md §3.2; docs/engine/havok-world-design.md,
//! slice HV1). Retail brackets each island's collide (`0x00278e60`,
//! `0x00278e80`) and the pending operations (`0x00278eb0`, `0x00278ed0`):
//! the opening call records how many bytes the borrowed and overflow pools
//! hold (`0x00147090`), and the closing call flags its subject when that
//! changed. The step's wrapper acts on the flag after the step, so
//! whether a pool was used is behaviour.
use crate::layout as l;
use crate::mem::Journal;
use crate::overflow_pool_statistics::{DirectoryEntry, DirectoryScan, scan_directory};

/// `0x00147090`: the pools' use.
pub const USED: u32 = 0x0014_7090;
/// `[0x0055e4fc]`, a byte: a subject was flagged since the wrapper last
/// cleared it.
pub const FLAGGED_ANY: u32 = 0x0055_e4fc;
/// The byte a closing call sets in its subject (an island's `+0xae`).
pub const SUBJECT_FLAG: u32 = 0xae;

/// Which pair of calls: each keeps its own subject and use words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Around one island's collide.
    Island,
    /// Around the pending operations.
    Pending,
}

impl Scope {
    pub const ALL: [Scope; 2] = [Scope::Island, Scope::Pending];

    /// The opening call (one stack argument, caller pops).
    pub const fn open(self) -> u32 {
        match self {
            Scope::Island => 0x0027_8e60,
            Scope::Pending => 0x0027_8eb0,
        }
    }

    /// The closing call (one stack argument, caller pops).
    pub const fn close(self) -> u32 {
        match self {
            Scope::Island => 0x0027_8e80,
            Scope::Pending => 0x0027_8ed0,
        }
    }

    /// The word holding the open subject, 0 outside the bracket.
    pub const fn subject(self) -> u32 {
        match self {
            Scope::Island => 0x0055_e508,
            Scope::Pending => 0x0055_e50c,
        }
    }

    /// The word holding the use the opening call saw.
    pub const fn used(self) -> u32 {
        match self {
            Scope::Island => 0x0055_e504,
            Scope::Pending => 0x0055_e500,
        }
    }
}

/// The bytes one directory pool holds: the sum of its live entries' byte
/// counts, wrapping. A null pool and a count at or below zero (signed)
/// hold nothing, and their base and size are not read. Entry `i`'s byte
/// count is the word at `base + bytes - 4 - 8 * i`.
fn pool_used(j: &Journal, pool: u32) -> Option<u32> {
    if pool == 0 {
        return Some(0);
    }
    let count = j.get(pool.wrapping_add(l::DIR_COUNT))? as i32;
    if count <= 0 {
        return Some(0);
    }
    let bytes = j.get(pool.wrapping_add(l::DIR_BYTES))?;
    let base = j.get(pool.wrapping_add(l::DIR_BASE))?;
    let mut directory = JournalDirectory { j, end: bytes.wrapping_add(base), count, total: 0 };
    scan_directory(&mut directory, count).ok()?;
    Some(directory.total)
}

struct JournalDirectory<'journal, 'base> {
    j: &'journal Journal<'base>,
    end: u32,
    count: i32,
    total: u32,
}

impl DirectoryScan for JournalDirectory<'_, '_> {
    type Error = ();

    fn entry_bytes(&mut self, entry: DirectoryEntry) -> Result<u32, ()> {
        self.j.get(self.end.wrapping_sub(entry.size_offset_from_end())).ok_or(())
    }

    fn total(&mut self) -> Result<u32, ()> {
        Ok(self.total)
    }

    fn set_total(&mut self, _: u32, _: u32, total: u32) -> Result<(), ()> {
        self.total = total;
        Ok(())
    }

    fn count_after(&mut self, _: u32) -> Result<i32, ()> {
        Ok(self.count)
    }
}

/// `0x00147090`: the bytes the borrowed pool (`[0x0047989c]`) and the
/// overflow pool (`[0x004798a0]`) hold. `None` when a word it reads is
/// not mapped or not aligned.
pub fn used(j: &Journal) -> Option<u32> {
    let borrowed = pool_used(j, j.get(l::BORROWED_POOL)?)?;
    let overflow = pool_used(j, j.get(l::OVERFLOW_POOL)?)?;
    Some(overflow.wrapping_add(borrowed))
}

/// The opening call: store the subject, then the use. Returns the use,
/// which is `eax` at retail's return.
pub fn open(j: &mut Journal, scope: Scope, subject: u32) -> Option<u32> {
    j.put(scope.subject(), subject)?;
    let used = used(j)?;
    j.put(scope.used(), used)?;
    Some(used)
}

/// What a closing call found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed {
    /// The pools' use differs from the opening call's.
    pub changed: bool,
    /// `eax` at retail's return: 0 when unchanged, else the difference
    /// with its low byte 1.
    pub eax: u32,
}

/// The closing call: clear the subject word and, when the use changed
/// since the opening call, set the subject's flag byte and
/// [`FLAGGED_ANY`].
pub fn close(j: &mut Journal, scope: Scope, subject: u32) -> Option<Closed> {
    j.put(scope.subject(), 0)?;
    let difference = used(j)?.wrapping_sub(j.get(scope.used())?);
    if difference == 0 {
        return Some(Closed {
            changed: false,
            eax: 0,
        });
    }
    j.put_byte(subject.wrapping_add(SUBJECT_FLAG), 1)?;
    j.put_byte(FLAGGED_ANY, 1)?;
    Some(Closed {
        changed: true,
        eax: (difference & !0xff) | 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Space;

    const BORROWED: u32 = 0x0010_0000;
    const OVERFLOW: u32 = 0x0010_0100;
    const BLOCK_A: u32 = 0x0020_0000;
    const BLOCK_B: u32 = 0x0030_0000;
    const BLOCK_BYTES: u32 = 0x100;
    const ISLAND: u32 = 0x0040_0000;

    /// Two directory pools over their blocks, the globals and an island.
    fn space() -> Space {
        let mut s = Space::new();
        s.map("pools", BORROWED, vec![0; 0x200]).unwrap();
        s.map("block a", BLOCK_A, vec![0; BLOCK_BYTES as usize])
            .unwrap();
        s.map("block b", BLOCK_B, vec![0; BLOCK_BYTES as usize])
            .unwrap();
        s.map("island", ISLAND, vec![0xcc; 0xb0]).unwrap();
        s.map("memory", l::POOL_MODE & !0xfff, vec![0; 0x1000])
            .unwrap();
        s.map("halo", FLAGGED_ANY & !0xfff, vec![0; 0x1000])
            .unwrap();
        for (pool, block) in [(BORROWED, BLOCK_A), (OVERFLOW, BLOCK_B)] {
            s.put_u32(pool + l::DIR_BASE, block).unwrap();
            s.put_u32(pool + l::DIR_BYTES, BLOCK_BYTES).unwrap();
        }
        s.put_u32(l::BORROWED_POOL, BORROWED).unwrap();
        s.put_u32(l::OVERFLOW_POOL, OVERFLOW).unwrap();
        s
    }

    /// Give `pool` these live entries, first entry first.
    fn entries(s: &mut Space, pool: u32, block: u32, sizes: &[u32]) {
        s.put_u32(pool + l::DIR_COUNT, sizes.len() as u32).unwrap();
        for (i, size) in sizes.iter().enumerate() {
            let slot = block + BLOCK_BYTES - 8 * (i as u32 + 1);
            s.put_u32(slot, 0x10 * i as u32).unwrap();
            s.put_u32(slot + 4, *size).unwrap();
        }
    }

    fn run<T>(s: &mut Space, f: impl FnOnce(&mut Journal) -> Option<T>) -> Option<T> {
        let (out, writes) = {
            let mut j = Journal::new(&*s);
            let out = f(&mut j)?;
            (out, j.finish())
        };
        s.apply(writes).unwrap();
        Some(out)
    }

    #[test]
    fn the_use_is_both_pools_entry_bytes_and_skips_null_and_empty_pools() {
        let mut s = space();
        assert_eq!(used(&Journal::new(&s)), Some(0));
        entries(&mut s, BORROWED, BLOCK_A, &[0x20, 0x300]);
        entries(&mut s, OVERFLOW, BLOCK_B, &[0x1000]);
        assert_eq!(used(&Journal::new(&s)), Some(0x1320));
        // A negative count holds nothing; a null pool is not read.
        s.put_u32(BORROWED + l::DIR_COUNT, 0x8000_0000).unwrap();
        assert_eq!(used(&Journal::new(&s)), Some(0x1000));
        s.put_u32(l::OVERFLOW_POOL, 0).unwrap();
        assert_eq!(used(&Journal::new(&s)), Some(0));
        // A pool whose words are not there declines.
        s.put_u32(l::OVERFLOW_POOL, 0x0070_0000).unwrap();
        assert_eq!(used(&Journal::new(&s)), None);
    }

    #[test]
    fn an_unchanged_use_clears_the_subject_and_flags_nothing() {
        for scope in Scope::ALL {
            let mut s = space();
            entries(&mut s, BORROWED, BLOCK_A, &[0x40]);
            assert_eq!(run(&mut s, |j| open(j, scope, ISLAND)), Some(0x40));
            assert_eq!(
                (s.get_word(scope.subject()), s.get_word(scope.used())),
                (ISLAND, 0x40)
            );
            let closed = run(&mut s, |j| close(j, scope, ISLAND)).unwrap();
            assert_eq!(
                closed,
                Closed {
                    changed: false,
                    eax: 0
                }
            );
            assert_eq!(s.get_word(scope.subject()), 0);
            assert_eq!(s.bytes(ISLAND + SUBJECT_FLAG, 1), Some(&[0xcc][..]));
            assert_eq!(s.bytes(FLAGGED_ANY, 4), Some(&[0, 0, 0, 0][..]));
        }
    }

    #[test]
    fn a_changed_use_flags_the_subject_and_the_global_byte_only() {
        for scope in Scope::ALL {
            let mut s = space();
            entries(&mut s, OVERFLOW, BLOCK_B, &[0x40]);
            run(&mut s, |j| open(j, scope, ISLAND)).unwrap();
            // A block freed and a larger one taken: the use fell by 0x40
            // and rose by 0x1240.
            entries(&mut s, OVERFLOW, BLOCK_B, &[0x1240]);
            let closed = run(&mut s, |j| close(j, scope, ISLAND)).unwrap();
            assert_eq!(
                closed,
                Closed {
                    changed: true,
                    eax: 0x1201
                }
            );
            assert_eq!(
                s.bytes(ISLAND + SUBJECT_FLAG - 2, 4),
                Some(&[0xcc, 0xcc, 1, 0xcc][..])
            );
            assert_eq!(s.bytes(FLAGGED_ANY, 4), Some(&[1, 0, 0, 0][..]));
            assert_eq!(s.get_word(scope.used()), 0x40, "the opening use stays");
            let other = if scope == Scope::Island {
                Scope::Pending
            } else {
                Scope::Island
            };
            assert_eq!(
                (s.get_word(other.subject()), s.get_word(other.used())),
                (0, 0)
            );
        }
    }

    trait GetWord {
        fn get_word(&self, addr: u32) -> u32;
    }

    impl GetWord for Space {
        fn get_word(&self, addr: u32) -> u32 {
            use crate::mem::Words;
            self.get(addr)
                .unwrap_or_else(|| panic!("{addr:#x} is outside the space"))
        }
    }
}
