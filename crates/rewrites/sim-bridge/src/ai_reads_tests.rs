use std::sync::atomic::Ordering::Relaxed;

use super::*;
use guest_layout::FlatRam;
use runtime::guest::Permissions;
use sim_ai::guest::{POOLS_KEPT, POOLS_READ, at};

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0040_0000;

/// Every AI array laid out empty in a runtime guest, whose stores the watch sees.
fn guest() -> Guest {
    let ai = Ai::new();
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
