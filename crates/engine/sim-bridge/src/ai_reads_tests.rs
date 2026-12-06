use std::sync::atomic::Ordering::Relaxed;

use super::*;
use guest_layout::FlatRam;
use runtime::guest::Permissions;
use sim_ai::guest::{POOLS_KEPT, POOLS_READ, at};

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0040_0000;

/// Every AI array laid out empty in a runtime guest, whose stores the watch sees.
fn guest() -> Guest {
    let mut ai = Ai::new();
    let mut ram = FlatRam::new(BASE, LEN as usize);
    let mut heap = 0x0060_0000;
    ai.lay_out(&mut ram, &mut heap).expect("lay out");
    ai.mark_all_dirty();
    ai.scatter(&mut ram).expect("scatter");
    let mut g = Guest::new();
    g.map(BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
    GuestMemory::write(&mut g, BASE, ram.bytes()).unwrap();
    g
}

fn word(g: &Guest, at: u32) -> u32 {
    let mut b = [0u8; 4];
    GuestMemory::read(g, at, &mut b).unwrap();
    u32::from_le_bytes(b)
}

/// Entry after entry with no guest write between: every pool kept. A
/// guest store on one array's header reads that array again, not the
/// others; a store from a reader that did not stamp the store reads all.
#[test]
fn the_pools_the_guest_left_alone_are_kept() {
    let mut g = guest();
    let mut r = AiReads::new("test ai");
    let mut ai = Ai::new();
    r.refresh(&mut g, &mut ai).unwrap();
    let (kept, read) = (POOLS_KEPT.load(Relaxed), POOLS_READ.load(Relaxed));
    for _ in 0..3 {
        r.refresh(&mut g, &mut ai).unwrap();
    }
    assert_eq!(r.vouched(), 3);
    assert_eq!(POOLS_KEPT.load(Relaxed) - kept, 3 * 15);
    assert_eq!(POOLS_READ.load(Relaxed), read);
    // The guest stores the clumps' valid byte (the same value): that array's page is read again.
    let header = word(&g, at::CLUMPS);
    let mut valid = [0u8];
    GuestMemory::read(&g, header + 0x29, &mut valid).unwrap();
    GuestMemory::write(&mut g, header + 0x29, &valid).unwrap();
    let (kept, read) = (POOLS_KEPT.load(Relaxed), POOLS_READ.load(Relaxed));
    r.refresh(&mut g, &mut ai).unwrap();
    let reread = POOLS_READ.load(Relaxed) - read;
    assert!((1..15).contains(&reread), "{reread} pools read again");
    assert_eq!(POOLS_KEPT.load(Relaxed) - kept + reread, 15);
    // A store the watch did not read at its last drain is read whole.
    let mut fresh = Ai::new();
    fresh.refresh(&g as &dyn GuestMemory).unwrap();
    let read = POOLS_READ.load(Relaxed);
    r.refresh(&mut g, &mut fresh).unwrap();
    assert_eq!(POOLS_READ.load(Relaxed) - read, 15);
    // The agent's counters (`profile.stores`) saw every crossing: four vouched, each pool once a crossing.
    let c = engine::store_stats::seam("test ai", "watched", "pools").counts();
    assert_eq!((c.calls, c.vouched, c.read + c.kept), (6, 4, 6 * 15));
}

/// Two readers over one store (the callout seam's and an entry's nested in
/// a callout): a store either read is trusted by the other while the other
/// has not drained since, since that read agreed with the guest after the
/// other's last drain. A store read before the other's last drain is read
/// whole, and a guest store between reads is never missed.
#[test]
fn a_store_another_reader_read_since_is_trusted() {
    let mut g = guest();
    let (mut outer, mut inner) = (AiReads::new("test outer"), AiReads::new("test inner"));
    let mut ai = Ai::new();
    outer.refresh(&mut g, &mut ai).unwrap();
    inner.refresh(&mut g, &mut ai).unwrap();
    // The inner read came after the outer's drain: the outer trusts it.
    let read = POOLS_READ.load(Relaxed);
    outer.refresh(&mut g, &mut ai).unwrap();
    assert_eq!((POOLS_READ.load(Relaxed) - read, outer.vouched()), (0, 1));
    // And the inner trusts the outer's, a guest store between included.
    let header = word(&g, at::CLUMPS);
    let mut valid = [0u8];
    GuestMemory::read(&g, header + 0x29, &mut valid).unwrap();
    GuestMemory::write(&mut g, header + 0x29, &valid).unwrap();
    let read = POOLS_READ.load(Relaxed);
    inner.refresh(&mut g, &mut ai).unwrap();
    let reread = POOLS_READ.load(Relaxed) - read;
    assert!((1..15).contains(&reread), "{reread} pools read again");
    assert_eq!(inner.vouched(), 1);
    // A store read before the other's last drain: read whole.
    let mut stale = Ai::new();
    outer.refresh(&mut g, &mut stale).unwrap();
    inner.refresh(&mut g, &mut ai).unwrap();
    outer.refresh(&mut g, &mut ai).unwrap();
    let read = POOLS_READ.load(Relaxed);
    inner.refresh(&mut g, &mut stale).unwrap();
    assert_eq!(POOLS_READ.load(Relaxed) - read, 15, "stale was read before inner's last drain");
}

/// The guest's memory from `BASE`, for comparing two runs byte for byte.
fn bytes(g: &Guest) -> Vec<u8> {
    let mut b = vec![0u8; LEN as usize];
    GuestMemory::read(g, BASE, &mut b).unwrap();
    b
}

/// A seeded run of ticks, each a row of entries with the guest's own stores to the blocks between
/// them and the entry's own changes to them: one guest read over the watch (blocks kept as held,
/// a scatter that compares against the bytes it holds), the other read whole at every entry. After
/// every entry the two stores encode alike and the two guests hold the same bytes.
#[test]
fn blocks_over_the_watch_leave_what_whole_reads_leave() {
    use sim_ai::guest::{BLOCKS_COMPARED, BLOCKS_KEPT, BLOCKS_READ, BLOCKS_SKIPPED};
    use guest_layout::RecordImage;
    use sim_ai::records::AiGlobals;
    let (mut a, mut b) = (guest(), guest());
    let mut r = AiReads::new("test blocks");
    let mut held = Ai::new();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let blocks = [at::GLOBALS, at::PLAYER_SLOTS, at::DIALOGUE, at::PATH_REFS, at::SWARM_GLOBALS, at::FLOCK_GLOBALS, at::SCRIPT_GLOBALS];
    let (kept0, read0) = (BLOCKS_KEPT.load(Relaxed), BLOCKS_READ.load(Relaxed));
    let (skipped0, compared0) = (BLOCKS_SKIPPED.load(Relaxed), BLOCKS_COMPARED.load(Relaxed));
    for tick in 0..30 {
        for _ in 0..(1 + next(6)) {
            // The guest stores a byte of one block, one entry in three.
            if next(3) == 0 {
                let block = word(&a, blocks[next(blocks.len() as u64) as usize]);
                let (at, v) = (block + next(0x30) as u32, [next(256) as u8]);
                GuestMemory::write(&mut a, at, &v).unwrap();
                GuestMemory::write(&mut b, at, &v).unwrap();
            }
            r.refresh(&mut a, &mut held).unwrap();
            let mut whole = Ai::new();
            whole.refresh(&b as &dyn GuestMemory).unwrap();
            assert_eq!(held.encode(), whole.encode(), "tick {tick}: the held store is the guest's");
            // The entry changes the globals, one in three, and scatters both.
            if next(3) == 0 {
                let mut image = held.globals.to_retail();
                image[next(0x30) as usize] = next(256) as u8;
                held.globals = AiGlobals::from_retail(&image);
                whole.globals = AiGlobals::from_retail(&image);
            }
            held.scatter(&mut a as &mut dyn GuestMemory).unwrap();
            whole.scatter(&mut b as &mut dyn GuestMemory).unwrap();
            assert_eq!(bytes(&a), bytes(&b), "tick {tick}: the guests hold the same bytes");
        }
    }
    assert!(BLOCKS_KEPT.load(Relaxed) > kept0, "blocks no store reached were kept");
    assert!(BLOCKS_READ.load(Relaxed) > read0, "blocks a store reached were read");
    assert!(BLOCKS_SKIPPED.load(Relaxed) > skipped0, "a scatter of an unchanged block read nothing");
    assert!(BLOCKS_COMPARED.load(Relaxed) > compared0, "a scatter of a changed block compared it");
}
