//! Guest write watch: per-consumer dirty bits over physical RAM pages.
//!
//! Rust stores reach [`Guest::write_bytes`]. Optional inline C stores hold
//! the shared memory gate and accumulate physical dirty-page bits; the next
//! Runtime memory guard publishes them through this same watch before HLE
//! can observe or change subscriptions. The optional flat alias instead
//! publishes the same physical pages from first-write protection faults.
//! The flat RAM window's cards ([`crate::window`]) are folded into the same
//! notes (`Guest::fold_cards`) before any subscription, mute or drain, and
//! before a mapping changes; [`Guest::has_dirty`] reads them unfolded.
//! Pages are physical, so every virtual alias of a page dirties the same bit;
//! ranges are reported in the contiguous view `0x80000000 | pa`.
use crate::Guest;
use crate::guest::{PAGE_SIZE, RAM_SIZE};

/// Base of the folded view: physical address `pa` is reported as
/// `CONTIGUOUS_BASE | pa`, the address D3D reads resource data at.
pub const CONTIGUOUS_BASE: u32 = crate::loader::CONTIGUOUS_ALIAS_BASE;
const PAGE_SHIFT: u32 = PAGE_SIZE.trailing_zeros();
const PAGES: usize = RAM_SIZE >> PAGE_SHIFT;
const WORDS: usize = PAGES / 64;
const _: () = assert!(PAGES.is_multiple_of(64) && 1 << PAGE_SHIFT == PAGE_SIZE);

/// One write-watch consumer; returned by [`Guest::subscribe_writes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WatchId(u32);

/// A run of dirty pages in the folded view: `addr` is `0x80000000 | pa` and
/// page-aligned, `len` a non-zero multiple of the page size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRange {
    pub addr: u32,
    pub len: u32,
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum WatchError {
    #[error("unknown write-watch subscription")]
    UnknownWatch,
    /// Zero length, or not wholly inside `[0x80000000, 0x80000000 + 64 MB)`.
    #[error("range is not inside the contiguous view of RAM")]
    InvalidRange,
}

type Bits = Box<[u64; WORDS]>;
fn bits() -> Bits {
    Box::new([0; WORDS])
}

struct Subscriber {
    id: WatchId,
    owner: &'static str,
    watched: Bits,
    dirty: Bits,
    any_dirty: bool,
    /// Words of `dirty` that may be non-zero: `dirty_words.0..dirty_words.1`.
    dirty_words: (usize, usize),
    /// Some bit of `watched` is set.
    watches_any: bool,
    muted: bool,
}

/// The watch state inside one [`Guest`].
pub(crate) struct WriteWatch {
    // A published physical page can stay writable until someone changes
    // subscriptions or consumes dirt. Compared only with this Guest's mirror.
    pub(crate) epoch: u64,
    subscribers: Vec<Subscriber>,
    /// Pages a write would change state for: the union, over unmuted
    /// subscribers, of `watched & !dirty`. Exact at every return of a
    /// method that changes watched, dirty or muted state; a page outside
    /// it is unwatched, watched only by muted subscribers, or already
    /// dirty for every unmuted watcher, so a store to it marks nothing.
    pending: Bits,
    /// Some page is watched by an unmuted subscriber. Writes test only this
    /// flag while nothing is watched.
    active: bool,
    next_id: u32,
}
impl Default for WriteWatch {
    fn default() -> Self {
        Self {
            epoch: 1,
            subscribers: Vec::new(),
            pending: bits(),
            active: false,
            next_id: 1,
        }
    }
}

fn find(subscribers: &mut [Subscriber], id: WatchId) -> Result<&mut Subscriber, WatchError> {
    subscribers
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or(WatchError::UnknownWatch)
}

/// Word `w` of `pending` from scratch.
fn pending_word(subscribers: &[Subscriber], w: usize) -> u64 {
    subscribers
        .iter()
        .filter(|s| !s.muted)
        .fold(0, |bits, s| bits | (s.watched[w] & !s.dirty[w]))
}

/// Word index and in-word mask for each word covering pages `[first, last]`.
fn words(first: usize, last: usize) -> impl Iterator<Item = (usize, u64)> {
    (first / 64..=last / 64).map(move |w| {
        let lo = if w == first / 64 { first % 64 } else { 0 };
        let hi = if w == last / 64 { last % 64 } else { 63 };
        (w, (u64::MAX >> (63 - hi)) & (u64::MAX << lo))
    })
}

impl WriteWatch {
    #[inline(always)]
    pub(crate) fn active(&self) -> bool {
        self.active
    }
    /// Record a change to physical `[start, start + len)`. `len` is non-zero
    /// and the range lies in RAM.
    #[inline]
    pub(crate) fn note(&mut self, start: usize, len: usize) {
        let first = start >> PAGE_SHIFT;
        let last = (start + len - 1) >> PAGE_SHIFT;
        // The usual store is in one page that is unwatched or already dirty
        // for every unmuted watcher: one bit test.
        if first == last && self.pending[first / 64] & (1 << (first % 64)) == 0 {
            return;
        }
        self.mark(first, last);
    }
    #[inline(never)]
    fn mark(&mut self, first: usize, last: usize) {
        for (w, mask) in words(first, last) {
            let hit = self.pending[w] & mask;
            if hit == 0 {
                continue;
            }
            // Every unmuted watcher of these pages has them dirty below.
            self.pending[w] &= !hit;
            for s in &mut self.subscribers {
                if s.muted {
                    continue;
                }
                let mine = hit & s.watched[w];
                if mine != 0 {
                    s.dirty[w] |= mine;
                    s.any_dirty = true;
                    s.dirty_words = (s.dirty_words.0.min(w), s.dirty_words.1.max(w + 1));
                }
            }
        }
    }
    /// Forget every subscriber's dirty pages (a copy-on-write view starting
    /// over, `Guest::cow_refresh`).
    pub(crate) fn clear_dirty(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        for s in &mut self.subscribers {
            s.dirty.fill(0);
            s.any_dirty = false;
            s.dirty_words = (WORDS, 0);
        }
        self.rebuild_pending();
    }
    /// Recompute `pending` from every subscriber. O(subscribers * 256).
    fn rebuild_pending(&mut self) {
        self.pending.fill(0);
        for s in self.subscribers.iter().filter(|s| !s.muted) {
            for (p, (w, d)) in self
                .pending
                .iter_mut()
                .zip(s.watched.iter().zip(s.dirty.iter()))
            {
                *p |= w & !d;
            }
        }
    }
    /// Recompute `pending` and `active` after a watched set shrank or a
    /// subscriber came or went. O(subscribers * 256).
    fn refresh(&mut self) {
        for s in &mut self.subscribers {
            s.watches_any = s.watched.iter().any(|&w| w != 0);
        }
        self.rebuild_pending();
        self.refresh_active();
    }
    /// Mute or unmute `id`, keeping `pending` exact; the previous state.
    /// Muting recomputes only the words where `id` had pages pending.
    fn set_muted(&mut self, id: WatchId, muted: bool) -> Result<bool, WatchError> {
        let i = self
            .subscribers
            .iter()
            .position(|s| s.id == id)
            .ok_or(WatchError::UnknownWatch)?;
        let previous = std::mem::replace(&mut self.subscribers[i].muted, muted);
        if previous != muted {
            for w in 0..WORDS {
                let s = &self.subscribers[i];
                let mine = s.watched[w] & !s.dirty[w];
                if mine == 0 {
                    continue;
                }
                if muted {
                    self.pending[w] = pending_word(&self.subscribers, w);
                } else {
                    self.pending[w] |= mine;
                }
            }
        }
        self.refresh_active();
        Ok(previous)
    }
    /// Recompute `active` after muting changed. O(subscribers).
    fn refresh_active(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.active = self.subscribers.iter().any(|s| s.watches_any && !s.muted);
    }
    #[cfg(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
    pub(crate) fn awaiting_writes(&self, word: usize) -> u64 {
        self.pending[word]
    }
    fn get(&mut self, id: WatchId) -> Result<&mut Subscriber, WatchError> {
        find(&mut self.subscribers, id)
    }
    /// Number later subscriptions from `first` on, so ids adopted from
    /// another Guest ([`Guest::adopt_watch`]) never collide with this
    /// Guest's own.
    pub(crate) fn number_from(&mut self, first: u32) {
        self.next_id = self.next_id.max(first);
    }
}

/// Folded `[addr, addr + len)` to an inclusive physical page range.
fn pages(addr: u32, len: u32) -> Result<(usize, usize), WatchError> {
    let start = (addr as u64)
        .checked_sub(CONTIGUOUS_BASE as u64)
        .ok_or(WatchError::InvalidRange)?;
    let end = start + len as u64;
    if len == 0 || end > RAM_SIZE as u64 {
        return Err(WatchError::InvalidRange);
    }
    Ok((
        (start >> PAGE_SHIFT) as usize,
        ((end - 1) >> PAGE_SHIFT) as usize,
    ))
}

impl Guest {
    /// Start a write-watch consumer with no watched pages. Each subscriber
    /// has its own watched and dirty sets; draining one never affects another.
    pub fn subscribe_writes(&mut self, owner: &'static str) -> WatchId {
        self.fold_cards();
        let w = &mut self.watch;
        let id = WatchId(w.next_id);
        w.next_id += 1;
        w.subscribers.push(Subscriber {
            id,
            owner,
            watched: bits(),
            dirty: bits(),
            any_dirty: false,
            dirty_words: (WORDS, 0),
            watches_any: false,
            muted: false,
        });
        id
    }
    /// Drop a subscriber and its undrained dirty pages. False if unknown.
    pub fn unsubscribe_writes(&mut self, id: WatchId) -> bool {
        self.fold_cards();
        let before = self.watch.subscribers.len();
        self.watch.subscribers.retain(|s| s.id != id);
        self.watch.refresh();
        self.watch.subscribers.len() != before
    }
    /// Owner names of the live subscribers, in subscription order.
    pub fn write_watch_owners(&self) -> Vec<(WatchId, &'static str)> {
        self.watch
            .subscribers
            .iter()
            .map(|s| (s.id, s.owner))
            .collect()
    }
    /// Watch every page touching folded `[addr, addr + len)` (rounded out to
    /// pages). Watching an already watched page is a no-op. Only writes made
    /// after this call are reported; it does not mark anything dirty.
    pub fn watch_writes(&mut self, id: WatchId, addr: u32, len: u32) -> Result<(), WatchError> {
        let (first, last) = pages(addr, len)?;
        self.fold_cards();
        let WriteWatch {
            subscribers,
            pending,
            active,
            epoch,
            ..
        } = &mut self.watch;
        let s = find(subscribers, id)?;
        let mut changed = false;
        for (w, mask) in words(first, last) {
            let added = mask & !s.watched[w];
            if added == 0 {
                continue;
            }
            changed = true;
            s.watched[w] |= added;
            // Additions only add to `pending`; only removals need the
            // whole rebuild. A muted watch still owns its pages but adds
            // none until it is unmuted (`set_muted`).
            if !s.muted {
                pending[w] |= added & !s.dirty[w];
            }
        }
        if changed {
            s.watches_any = true;
            *active |= !s.muted;
            *epoch = epoch.wrapping_add(1);
        }
        Ok(())
    }
    /// Stop watching every page touching folded `[addr, addr + len)` and
    /// discard their undrained dirty bits.
    pub fn unwatch_writes(&mut self, id: WatchId, addr: u32, len: u32) -> Result<(), WatchError> {
        let (first, last) = pages(addr, len)?;
        self.fold_cards();
        let s = self.watch.get(id)?;
        for (w, mask) in words(first, last) {
            s.watched[w] &= !mask;
            s.dirty[w] &= !mask;
        }
        s.any_dirty = s.dirty.iter().any(|&w| w != 0);
        self.watch.refresh();
        Ok(())
    }
    /// True if a watched page changed since the last drain: O(1), or a
    /// walk of the written flat RAM cards when there are some (they are
    /// folded at the next drain, `Guest::fold_cards`).
    pub fn has_dirty(&self, id: WatchId) -> bool {
        self.watch.subscribers.iter().any(|s| {
            s.id == id
                && (s.any_dirty
                    || (!s.muted
                        && self.cards_reach(|page| s.watched[page / 64] & (1 << (page % 64)) != 0)))
        })
    }
    /// Return and clear the dirty pages, coalesced into ascending, disjoint,
    /// non-adjacent runs in the folded view. Empty when nothing changed.
    pub fn take_dirty(&mut self, id: WatchId) -> Result<Vec<DirtyRange>, WatchError> {
        let mut out = Vec::new();
        self.take_dirty_into(id, &mut out)?;
        Ok(out)
    }
    /// [`take_dirty`](Self::take_dirty) into `out`, which is cleared first, so
    /// a caller draining on every guest call reuses one buffer.
    pub fn take_dirty_into(
        &mut self,
        id: WatchId,
        out: &mut Vec<DirtyRange>,
    ) -> Result<(), WatchError> {
        out.clear();
        self.fold_cards();
        let WriteWatch {
            subscribers,
            pending,
            ..
        } = &mut self.watch;
        let s = find(subscribers, id)?;
        let range = |(a, b): (usize, usize)| DirtyRange {
            addr: CONTIGUOUS_BASE | ((a as u32) << PAGE_SHIFT),
            len: ((b - a) as u32) << PAGE_SHIFT,
        };
        if !s.any_dirty {
            return Ok(());
        }
        s.any_dirty = false;
        let (lo, hi) = std::mem::replace(&mut s.dirty_words, (WORDS, 0));
        // Room for every run up front: a run starts at a set bit whose
        // lower neighbour is clear, so their count bounds the runs. The
        // D3D write barrier drains at every entry, and growing the vector
        // a run at a time reallocated it several times per drain.
        let starts: usize = (lo..hi.min(WORDS))
            .map(|w| {
                let word = s.dirty[w];
                let below = if w == 0 { 0 } else { s.dirty[w - 1] >> 63 };
                (word & !(word << 1 | below)).count_ones() as usize
            })
            .sum();
        out.reserve(starts);
        let mut run: Option<(usize, usize)> = None;
        for w in lo..hi {
            let mut word = std::mem::take(&mut s.dirty[w]);
            // Its watched pages here are clean again, so pending for it.
            if !s.muted {
                pending[w] |= s.watched[w];
            }
            // A run of set bits at a time, not a bit at a time.
            while word != 0 {
                let low = word.trailing_zeros() as usize;
                let ones = (word >> low).trailing_ones() as usize;
                let (page, next) = (w * 64 + low, w * 64 + low + ones);
                word &= if low + ones == 64 {
                    0
                } else {
                    u64::MAX << (low + ones)
                };
                run = match run {
                    Some((start, end)) if end == page => Some((start, next)),
                    Some(done) => {
                        out.push(range(done));
                        Some((page, next))
                    }
                    None => Some((page, next)),
                };
            }
        }
        out.extend(run.map(range));
        self.watch.epoch = self.watch.epoch.wrapping_add(1);
        Ok(())
    }
    /// Run `f` with `id` muted: its writes, and any other write made through
    /// this guard meanwhile, do not dirty `id`'s pages. Other subscribers still
    /// see them. This is how a consumer excludes its own stores. Muting is
    /// restored even if `f` panics.
    pub fn writes_unreported<R>(
        &mut self,
        id: WatchId,
        f: impl FnOnce(&mut Guest) -> R,
    ) -> Result<R, WatchError> {
        self.watch.get(id)?;
        // Stores before the mute are reported to `id`, those inside it not.
        self.fold_cards();
        let previous = self.watch.set_muted(id, true)?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        self.fold_cards();
        // `f` may have unsubscribed `id`: then there is nothing to restore.
        if self.watch.set_muted(id, previous).is_err() {
            self.watch.refresh_active();
        }
        match result {
            Ok(r) => Ok(r),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
    /// Take over `source`'s subscriptions named `owner` for a copy-on-write
    /// view of it (docs/runtime/second-executor.md):
    /// each gets a subscriber here with the same [`WatchId`], owner and
    /// watched pages (made the first time, its watched set refreshed after),
    /// and `source`'s undrained dirty pages move here (cleared there). A
    /// consumer that drains its id through whichever Guest it runs against
    /// then sees, on the view, the source's writes it had not yet drained
    /// and the view's own. Returns how many subscriptions matched. An id
    /// this Guest already uses for another owner is left alone.
    pub fn adopt_watch(&mut self, source: &mut Guest, owner: &str) -> usize {
        self.fold_cards();
        source.fold_cards();
        let mut n = 0;
        for s in source
            .watch
            .subscribers
            .iter_mut()
            .filter(|s| s.owner == owner)
        {
            n += 1;
            let mine = match self.watch.subscribers.iter_mut().position(|m| m.id == s.id) {
                Some(i) if self.watch.subscribers[i].owner != s.owner => continue,
                Some(i) => &mut self.watch.subscribers[i],
                None => {
                    self.watch.subscribers.push(Subscriber {
                        id: s.id,
                        owner: s.owner,
                        watched: bits(),
                        dirty: bits(),
                        any_dirty: false,
                        dirty_words: (WORDS, 0),
                        watches_any: false,
                        muted: false,
                    });
                    self.watch.next_id = self.watch.next_id.max(s.id.0 + 1);
                    self.watch.subscribers.last_mut().expect("just pushed")
                }
            };
            mine.watched.copy_from_slice(&s.watched[..]);
            if s.any_dirty {
                let (lo, hi) = s.dirty_words;
                for w in lo..hi.min(WORDS) {
                    mine.dirty[w] |= std::mem::take(&mut s.dirty[w]);
                }
                mine.any_dirty = true;
                mine.dirty_words = (mine.dirty_words.0.min(lo), mine.dirty_words.1.max(hi));
                s.any_dirty = false;
                s.dirty_words = (WORDS, 0);
            }
        }
        self.watch.refresh();
        // The moved dirty pages are clean there again: pending, and a new
        // epoch, on `source` too.
        source.watch.refresh();
        n
    }
    /// The folded address (`0x80000000 | pa`) of mapped virtual `va`, or None
    /// if `va` is unmapped. Translation uses the current mappings; it is how a
    /// consumer that knows only a virtual address finds the page to watch.
    pub fn fold_address(&self, va: u32) -> Option<u32> {
        let m = &self.mappings()[self.mapping_index(va as u64)?];
        Some(CONTIGUOUS_BASE | (m.physical_start + (va - m.virtual_start)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adding_overlapping_watches_matches_a_full_rebuild() {
        let mut g = Guest::new();
        let a = g.subscribe_writes("a");
        let b = g.subscribe_writes("b");
        let start = CONTIGUOUS_BASE + (62 << PAGE_SHIFT);
        g.writes_unreported(a, |g| {
            g.watch_writes(a, start, 4 << PAGE_SHIFT).unwrap();
            assert!(!g.watch.active);
            let epoch = g.watch.epoch;
            g.watch_writes(a, start, 1).unwrap();
            assert_eq!(g.watch.epoch, epoch);
            g.watch_writes(b, start, 1).unwrap();
            assert_eq!(g.watch.epoch, epoch.wrapping_add(1));
            assert!(g.watch.active);
            g.watch.mark(62, 65);
            assert!(!g.has_dirty(a));
            assert!(g.has_dirty(b));
        })
        .unwrap();
        let pending = g.watch.pending.clone();
        g.watch.refresh();
        assert_eq!(g.watch.pending, pending);
        assert!(g.unsubscribe_writes(b));
        assert!(g.watch.active);
        g.watch.mark(65, 65);
        assert!(g.has_dirty(a));
        g.unwatch_writes(a, start, 4 << PAGE_SHIFT).unwrap();
        assert!(!g.watch.active);
    }

    #[test]
    fn word_masks_cover_exactly_the_page_span() {
        assert_eq!(words(3, 3).collect::<Vec<_>>(), vec![(0, 1 << 3)]);
        assert_eq!(
            words(62, 65).collect::<Vec<_>>(),
            vec![(0, 0b11 << 62), (1, 0b11)]
        );
        assert_eq!(
            words(0, 191).collect::<Vec<_>>(),
            vec![(0, u64::MAX), (1, u64::MAX), (2, u64::MAX)]
        );
    }
    #[test]
    fn folded_ranges_are_bounded_to_ram() {
        assert_eq!(pages(0x8000_0000, 1), Ok((0, 0)));
        assert_eq!(pages(0x8000_0fff, 2), Ok((0, 1)));
        let last = 0x8000_0000 + RAM_SIZE as u32 - PAGE_SIZE;
        assert_eq!(pages(last, 0x1000), Ok((PAGES - 1, PAGES - 1)));
        assert_eq!(pages(last, 0x1001), Err(WatchError::InvalidRange));
        assert_eq!(pages(0x7fff_f000, 0x1000), Err(WatchError::InvalidRange));
        assert_eq!(pages(0x8000_0000, 0), Err(WatchError::InvalidRange));
    }

    /// Pages the model touches: five words, so ranges cross word edges.
    const SPAN: usize = 320;

    struct Sub {
        id: WatchId,
        watched: Vec<bool>,
        dirty: Vec<bool>,
        muted: bool,
    }

    /// The watch the straightforward way: a write loops every subscriber.
    #[derive(Default)]
    struct Model {
        subs: Vec<Sub>,
    }
    impl Model {
        fn sub(&mut self, id: WatchId) -> Option<&mut Sub> {
            self.subs.iter_mut().find(|s| s.id == id)
        }
        fn write(&mut self, first: usize, last: usize) {
            for s in self.subs.iter_mut().filter(|s| !s.muted) {
                for p in first..=last {
                    if s.watched[p] {
                        s.dirty[p] = true;
                    }
                }
            }
        }
    }

    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    fn word_of(bits: &[bool], w: usize) -> u64 {
        (0..64)
            .filter(|b| bits.get(w * 64 + b).copied().unwrap_or(false))
            .fold(0, |word, b| word | 1 << b)
    }

    fn check(g: &Guest, m: &Model) {
        let watch = &g.watch;
        assert_eq!(watch.subscribers.len(), m.subs.len());
        for (s, t) in watch.subscribers.iter().zip(&m.subs) {
            assert_eq!((s.id, s.muted), (t.id, t.muted));
            for w in 0..WORDS {
                let (watched, dirty) = if w < SPAN.div_ceil(64) {
                    (word_of(&t.watched, w), word_of(&t.dirty, w))
                } else {
                    (0, 0)
                };
                assert_eq!(s.watched[w], watched, "watched word {w}");
                assert_eq!(s.dirty[w], dirty, "dirty word {w}");
                if s.dirty[w] != 0 {
                    assert!(s.dirty_words.0 <= w && w < s.dirty_words.1);
                }
            }
            assert_eq!(g.has_dirty(t.id), t.dirty.iter().any(|&d| d));
        }
        for w in 0..WORDS {
            assert_eq!(
                watch.pending[w],
                pending_word(&watch.subscribers, w),
                "pending word {w}"
            );
        }
        let active = m
            .subs
            .iter()
            .any(|s| !s.muted && s.watched.iter().any(|&p| p));
        assert_eq!(watch.active, active);
    }

    /// Pages `first..first + count` as a folded range, its end ragged.
    fn span(r: &mut Rng) -> (usize, usize, u32, u32) {
        let first = r.below(SPAN);
        let count = 1 + r.below(70.min(SPAN - first));
        let len = ((count - 1) << PAGE_SHIFT) + 1 + r.below(PAGE_SIZE as usize);
        let addr = CONTIGUOUS_BASE + ((first as u32) << PAGE_SHIFT);
        (first, first + count - 1, addr, len as u32)
    }

    fn pick(m: &Model, r: &mut Rng) -> Option<WatchId> {
        (!m.subs.is_empty()).then(|| m.subs[r.below(m.subs.len())].id)
    }

    fn step(g: &mut Guest, m: &mut Model, r: &mut Rng, depth: u32) {
        match r.below(41) {
            0..=2 if m.subs.len() < 4 => {
                let id = g.subscribe_writes("model");
                m.subs.push(Sub {
                    id,
                    watched: vec![false; SPAN],
                    dirty: vec![false; SPAN],
                    muted: false,
                });
            }
            3 => {
                if let Some(id) = pick(m, r) {
                    assert!(g.unsubscribe_writes(id));
                    m.subs.retain(|s| s.id != id);
                }
            }
            4..=9 => {
                if let Some(id) = pick(m, r) {
                    let (first, last, addr, len) = span(r);
                    g.watch_writes(id, addr, len).unwrap();
                    m.sub(id).unwrap().watched[first..=last].fill(true);
                }
            }
            10..=12 => {
                if let Some(id) = pick(m, r) {
                    let (first, last, addr, len) = span(r);
                    g.unwatch_writes(id, addr, len).unwrap();
                    let s = m.sub(id).unwrap();
                    s.watched[first..=last].fill(false);
                    s.dirty[first..=last].fill(false);
                }
            }
            13..=29 => {
                // Mostly one page, sometimes up to three; repeats are common.
                let first = r.below(SPAN - 3);
                let start = (first << PAGE_SHIFT) + r.below(PAGE_SIZE as usize);
                let len = 1 + if r.below(4) == 0 {
                    r.below(2 * PAGE_SIZE as usize)
                } else {
                    0
                };
                if g.watch.active() {
                    g.watch.note(start, len);
                }
                m.write(start >> PAGE_SHIFT, (start + len - 1) >> PAGE_SHIFT);
            }
            30..=34 => {
                if let Some(id) = pick(m, r) {
                    let got: Vec<usize> = g
                        .take_dirty(id)
                        .unwrap()
                        .iter()
                        .flat_map(|d| {
                            let a = ((d.addr - CONTIGUOUS_BASE) >> PAGE_SHIFT) as usize;
                            a..a + (d.len >> PAGE_SHIFT) as usize
                        })
                        .collect();
                    let s = m.sub(id).unwrap();
                    let want: Vec<usize> = (0..SPAN).filter(|&p| s.dirty[p]).collect();
                    assert_eq!(got, want);
                    s.dirty.fill(false);
                }
            }
            35..=39 if depth < 2 => {
                if let Some(id) = pick(m, r) {
                    let s = m.sub(id).unwrap();
                    let previous = std::mem::replace(&mut s.muted, true);
                    let n = r.below(8);
                    g.writes_unreported(id, |g| {
                        check(g, m);
                        for _ in 0..n {
                            step(g, m, r, depth + 1);
                        }
                    })
                    .unwrap();
                    if let Some(s) = m.sub(id) {
                        s.muted = previous;
                    }
                }
            }
            40 => {
                g.watch.clear_dirty();
                for s in &mut m.subs {
                    s.dirty.fill(false);
                }
            }
            _ => {}
        }
        check(g, m);
    }

    #[test]
    fn pending_marks_exactly_what_the_subscriber_loop_marks() {
        for seed in [1u64, 0x9e37_79b9_7f4a_7c15, 0xdead_beef, 42] {
            let mut g = Guest::new();
            let (mut m, mut r) = (Model::default(), Rng(seed));
            for _ in 0..3000 {
                step(&mut g, &mut m, &mut r, 0);
            }
        }
    }

    #[test]
    fn a_repeat_write_to_a_dirty_page_leaves_pending_clear() {
        let mut g = Guest::new();
        let a = g.subscribe_writes("a");
        let b = g.subscribe_writes("b");
        g.watch_writes(a, CONTIGUOUS_BASE, 2 << PAGE_SHIFT).unwrap();
        g.watch_writes(b, CONTIGUOUS_BASE + PAGE_SIZE, PAGE_SIZE)
            .unwrap();
        assert_eq!(g.watch.pending[0], 0b11);
        g.watch.note(PAGE_SIZE as usize, 4);
        assert_eq!(g.watch.pending[0], 0b01);
        g.watch.note(PAGE_SIZE as usize + 8, 4);
        assert_eq!(
            g.take_dirty(b).unwrap(),
            vec![DirtyRange {
                addr: CONTIGUOUS_BASE + PAGE_SIZE,
                len: PAGE_SIZE
            }]
        );
        assert_eq!(g.watch.pending[0], 0b11);
        g.writes_unreported(b, |g| {
            // Page 1 is dirty for `a`, the only unmuted watcher of it.
            assert_eq!(g.watch.pending[0], 0b01);
            g.watch.note(PAGE_SIZE as usize, 4);
            assert_eq!(g.watch.pending[0], 0b01);
        })
        .unwrap();
        // `b` missed the muted write and has the page pending again.
        assert_eq!(g.watch.pending[0], 0b11);
        assert!(!g.has_dirty(b));
    }

    #[test]
    fn adopting_a_watch_keeps_pending_exact_on_both_guests() {
        let mut source = Guest::new();
        let mut view = Guest::new();
        let a = source.subscribe_writes("view");
        let other = source.subscribe_writes("other");
        source
            .watch_writes(a, CONTIGUOUS_BASE, 4 << PAGE_SHIFT)
            .unwrap();
        source
            .watch_writes(other, CONTIGUOUS_BASE, PAGE_SIZE)
            .unwrap();
        source.watch.note(0, 2 << PAGE_SHIFT);
        assert_eq!(source.watch.pending[0], 0b1100);
        assert_eq!(view.adopt_watch(&mut source, "view"), 1);
        // `a`'s dirt moved to the view, so all its pages are clean on the
        // source; `other` keeps page 0 dirty.
        assert_eq!(source.watch.pending[0], 0b1111);
        assert!(source.has_dirty(other));
        assert_eq!(view.watch.pending[0], 0b1100);
        for g in [&source, &view] {
            for w in 0..WORDS {
                assert_eq!(g.watch.pending[w], pending_word(&g.watch.subscribers, w));
            }
        }
        assert_eq!(
            view.take_dirty(a).unwrap(),
            vec![DirtyRange {
                addr: CONTIGUOUS_BASE,
                len: 2 * PAGE_SIZE
            }]
        );
        assert_eq!(view.watch.pending[0], 0b1111);
    }
}
