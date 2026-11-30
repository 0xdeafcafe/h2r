//! The guest call watch behind the agent's `guest.watch*` methods
//! (docs/extensions/agent/agent-api-checks.md, "Guest call watch").
//!
//! While armed, each guest entry the runner dispatches to a watched
//! address appends a [`Hit`] (the registers and the word at `esp`, plus
//! any sampled words) to a bounded ring, and counts it per address. A
//! call a generated function makes to a function in the same body, without
//! returning to the runner, is not an entry here.
//!
//! Unarmed, the runner pays one relaxed load of [`armed`] per dispatched
//! entry. Arming never changes what the watched function does: the hit
//! only reads the registers and guest memory.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::{CpuAbi, ExecCtx};

/// The most addresses watched at once.
pub const MAX_ADDRESSES: usize = 64;
/// The most sampled words per hit.
pub const MAX_WORDS: usize = 16;
/// The ring's default and largest size.
pub const DEFAULT_LIMIT: usize = 4096;
pub const MAX_LIMIT: usize = 1 << 20;

static ARMED: AtomicBool = AtomicBool::new(false);
static TICK: AtomicU64 = AtomicU64::new(0);
static PRESENT: AtomicU64 = AtomicU64::new(0);
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

/// One entry to a watched address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Counts every hit since arming, so a gap shows a dropped one.
    pub seq: u64,
    /// The agent's last game tick and present count when it happened.
    pub tick: u64,
    pub present: u64,
    pub pc: u32,
    /// eax, ecx, edx, ebx, esp, ebp, esi, edi.
    pub regs: [u32; 8],
    /// The word at `esp` (the return address at entry); `None` if unmapped.
    pub ret: Option<u32>,
    /// The sampled words, in the order asked for; `None` where unmapped.
    pub words: Vec<Option<u32>>,
}

struct Watch {
    addresses: Vec<u32>,
    words: Vec<u32>,
    limit: usize,
    ring: VecDeque<Hit>,
    seq: u64,
    counts: Vec<u64>,
    dropped: u64,
}

/// What [`status`] and [`read`] report besides the hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub addresses: Vec<u32>,
    pub words: Vec<u32>,
    pub limit: usize,
    /// Hits since arming, per address (same order as `addresses`).
    pub counts: Vec<u64>,
    pub total: u64,
    /// Hits lost to the ring being full (the oldest go first).
    pub dropped: u64,
    /// Hits the ring holds now.
    pub held: usize,
}

/// Whether a watch is armed. The runner's only unarmed cost.
#[inline(always)]
pub fn armed() -> bool {
    ARMED.load(Relaxed)
}

/// The clock stamped on hits; the agent sets it at each slice and tick.
pub fn set_clock(tick: u64, present: u64) {
    TICK.store(tick, Relaxed);
    PRESENT.store(present, Relaxed);
}

fn lock() -> std::sync::MutexGuard<'static, Option<Watch>> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Arm a watch; an error says why not (already armed, bad lists).
pub fn arm(addresses: Vec<u32>, words: Vec<u32>, limit: Option<usize>) -> Result<Status, String> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if addresses.is_empty() || addresses.len() > MAX_ADDRESSES {
        return Err(format!("addresses must name 1 to {MAX_ADDRESSES} addresses"));
    }
    if words.len() > MAX_WORDS {
        return Err(format!("words names at most {MAX_WORDS} addresses"));
    }
    if limit == 0 || limit > MAX_LIMIT {
        return Err(format!("limit must be 1 to {MAX_LIMIT}"));
    }
    let mut seen = Vec::with_capacity(addresses.len());
    for a in addresses {
        if !seen.contains(&a) {
            seen.push(a);
        }
    }
    let mut g = lock();
    if g.is_some() {
        return Err("a watch is already armed; guest.watch.stop first".into());
    }
    let w = Watch {
        counts: vec![0; seen.len()],
        addresses: seen,
        words,
        limit,
        ring: VecDeque::new(),
        seq: 0,
        dropped: 0,
    };
    let s = w.status();
    *g = Some(w);
    ARMED.store(true, Relaxed);
    Ok(s)
}

/// Disarm; the final status and what the ring still held. `None` if
/// nothing was armed.
pub fn disarm() -> Option<(Status, Vec<Hit>)> {
    let mut g = lock();
    ARMED.store(false, Relaxed);
    let w = g.take()?;
    let s = w.status();
    Some((s, w.ring.into_iter().collect()))
}

/// The status, and the held hits in order, emptying the ring if `clear`.
/// `None` if nothing is armed.
pub fn read(clear: bool) -> Option<(Status, Vec<Hit>)> {
    let mut g = lock();
    let w = g.as_mut()?;
    let s = w.status();
    let hits = if clear {
        w.ring.drain(..).collect()
    } else {
        w.ring.iter().cloned().collect()
    };
    Some((s, hits))
}

impl Watch {
    fn status(&self) -> Status {
        Status {
            addresses: self.addresses.clone(),
            words: self.words.clone(),
            limit: self.limit,
            counts: self.counts.clone(),
            total: self.seq,
            dropped: self.dropped,
            held: self.ring.len(),
        }
    }
}

/// The runner's entry to `cpu.eip`; call only when [`armed`].
#[cold]
#[inline(never)]
pub(crate) fn hit(cpu: &CpuAbi, ctx: &mut ExecCtx) {
    let pc = cpu.eip;
    let mut g = lock();
    let Some(w) = g.as_mut() else { return };
    let Some(i) = w.addresses.iter().position(|a| *a == pc) else {
        return;
    };
    let m = ctx.memory();
    let ret = m.u32(cpu.esp).ok();
    let words = w.words.iter().map(|a| m.u32(*a).ok()).collect();
    drop(m);
    w.counts[i] += 1;
    let seq = w.seq;
    w.seq += 1;
    if w.ring.len() >= w.limit {
        w.ring.pop_front();
        w.dropped += 1;
    }
    w.ring.push_back(Hit {
        seq,
        tick: TICK.load(Relaxed),
        present: PRESENT.load(Relaxed),
        pc,
        regs: [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
        ret,
        words,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the watch is process-global.
    #[test]
    fn arming_validates_rings_and_disarms() {
        assert!(!armed() && read(false).is_none() && disarm().is_none());
        assert!(arm(vec![], vec![], None).is_err());
        assert!(arm(vec![1], vec![], Some(0)).is_err());
        assert!(arm(vec![1], vec![0; MAX_WORDS + 1], None).is_err());
        let s = arm(vec![0x234ebc, 0x2c52af, 0x234ebc], vec![0x4670cd], Some(2)).unwrap();
        assert_eq!(s.addresses, [0x234ebc, 0x2c52af]);
        assert_eq!((s.limit, s.total, s.held), (2, 0, 0));
        assert!(armed());
        assert!(arm(vec![1], vec![], None).unwrap_err().contains("already armed"));
        // Fill the ring past its limit by hand: the oldest go, and count.
        {
            let mut g = lock();
            let w = g.as_mut().unwrap();
            for n in 0..3u64 {
                w.counts[0] += 1;
                w.seq += 1;
                if w.ring.len() >= w.limit {
                    w.ring.pop_front();
                    w.dropped += 1;
                }
                w.ring.push_back(Hit {
                    seq: n,
                    tick: 0,
                    present: 0,
                    pc: 0x234ebc,
                    regs: [0; 8],
                    ret: None,
                    words: vec![None],
                });
            }
        }
        let (s, hits) = read(false).unwrap();
        assert_eq!((s.total, s.dropped, s.held, s.counts[0]), (3, 1, 2, 3));
        assert_eq!(hits.iter().map(|h| h.seq).collect::<Vec<_>>(), [1, 2]);
        let (_, hits) = read(true).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(read(true).unwrap().1.len(), 0);
        let (s, _) = disarm().unwrap();
        assert_eq!(s.total, 3);
        assert!(!armed());
    }
}
