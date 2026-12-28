//! The pools past the original's size, and how they travel with the
//! game-state block (docs/engine/pool-sizes/pool-sizes.md, "Outside the
//! block").
//!
//! The original keeps every pool in one block of `0x3fe000` bytes and saves,
//! reverts, joins and films by copying that block. A larger pool lives in
//! [`REGION`], guest memory of our own past the tag arena, and the block
//! keeps the original's bytes for it, unused: its idle span. [`note`] writes
//! each such pool down in guest memory, so a machine snapshot carries the
//! list with the pools.
//!
//! Before the block is copied, [`pack`] writes every outside pool into the
//! idle spans: the header, the bitmap and the elements in use, compressed.
//! After a block is put in place, [`unpack`] reads them back. So everything
//! that carries the block carries the pools. An image made at other sizes,
//! or none, is refused in words.
//!
//! The idle spans hold nothing the game reads, so a hash of the block takes
//! the pools themselves in their place ([`as_seen`]).

use std::collections::VecDeque;
use std::sync::Mutex;

use guest_layout::datum::layout;
use guest_layout::memory::{GuestMemory, MemFault};

use crate::Pool;

/// The larger pools' memory: guest addresses, page aligned.
pub const REGION: std::ops::Range<u32> = map::arena::ALIAS + map::arena::POOLS.start..map::arena::ALIAS + map::arena::POOLS.end;

/// The list of outside pools at the region's start.
const LIST: u32 = REGION.start;
const LIST_BYTES: u32 = 0x1000;
const LIST_MAGIC: u32 = 0x6f70_3268; // "h2po"
const ENTRY: u32 = 20;
const LIST_HEAD: u32 = 8;

/// The effect, particle and light pools' memory.
pub const EFFECTS: std::ops::Range<u32> = LIST + LIST_BYTES..LIST + LIST_BYTES + 0x66_0000;
/// The characters' pools' memory.
pub const CHARACTERS: std::ops::Range<u32> = EFFECTS.end..EFFECTS.end + 0x18_0000;
const _: () = assert!(CHARACTERS.end <= REGION.end);

/// One pool outside the block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub pool: Pool,
    /// The array: its header, elements and bitmap.
    pub at: u32,
    pub len: u32,
    /// The original's bytes for it in the block, unused.
    pub idle: u32,
    pub idle_len: u32,
}

/// Forgets every outside pool: the game-state block is being made again.
pub fn clear(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    m.set_u32(LIST, LIST_MAGIC)?;
    m.set_u32(LIST + 4, 0)
}

/// Writes `e` down, in place of an earlier entry for the pool.
pub fn note(m: &mut dyn GuestMemory, e: Entry) -> Result<(), MemFault> {
    if m.u32(LIST)? != LIST_MAGIC {
        clear(m)?;
    }
    let n = m.u32(LIST + 4)?;
    let mut i = 0;
    while i < n && m.u32(LIST + LIST_HEAD + i * ENTRY)? != e.pool as u32 {
        i += 1;
    }
    let at = LIST + LIST_HEAD + i * ENTRY;
    for (k, v) in [e.pool as u32, e.at, e.len, e.idle, e.idle_len].into_iter().enumerate() {
        m.set_u32(at + 4 * k as u32, v)?;
    }
    m.set_u32(LIST + 4, n.max(i + 1))
}

/// The outside pools, in the order they were made. None when the region is
/// not there (a memory without the larger pools).
pub fn entries(m: &dyn GuestMemory) -> Vec<Entry> {
    let read = || -> Result<Vec<Entry>, MemFault> {
        if m.u32(LIST)? != LIST_MAGIC {
            return Ok(Vec::new());
        }
        let n = m.u32(LIST + 4)?.min((LIST_BYTES - LIST_HEAD) / ENTRY);
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let at = LIST + LIST_HEAD + i * ENTRY;
            let Some(pool) = Pool::from_id(m.u32(at)?) else { continue };
            out.push(Entry { pool, at: m.u32(at + 4)?, len: m.u32(at + 8)?, idle: m.u32(at + 12)?, idle_len: m.u32(at + 16)? });
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// Bytes a pool's array was made at, by its header.
struct Head {
    bytes: [u8; layout::HEADER_SIZE as usize],
}

impl Head {
    fn read(m: &dyn GuestMemory, at: u32) -> Result<Self, MemFault> {
        let mut bytes = [0; layout::HEADER_SIZE as usize];
        m.read(at, &mut bytes)?;
        Ok(Self { bytes })
    }
    fn word(&self, at: u32) -> u32 {
        let at = at as usize;
        u32::from_le_bytes([self.bytes[at], self.bytes[at + 1], self.bytes[at + 2], self.bytes[at + 3]])
    }
    fn count(&self) -> u32 {
        self.word(layout::MAXIMUM_COUNT)
    }
    fn size(&self) -> u32 {
        self.word(layout::ELEMENT_SIZE)
    }
    fn high(&self) -> u32 {
        self.word(layout::HIGH_WATER).min(self.count())
    }
    fn data(&self) -> u32 {
        self.word(layout::DATA)
    }
    /// Whether the header is an array inside `e`: its elements, then its
    /// bitmap.
    fn fits(&self, e: &Entry) -> bool {
        let (data, bits, end) = (u64::from(self.data()), u64::from(self.word(layout::BITMAP)), u64::from(e.at) + u64::from(e.len));
        let elements = u64::from(self.count()) * u64::from(self.size());
        self.word(layout::SIGNATURE) == guest_layout::datum::SIGNATURE
            && (2..=0x1_0000).contains(&self.size())
            && data >= u64::from(e.at + layout::HEADER_SIZE)
            && data + elements <= bits
            && bits + u64::from(self.count().div_ceil(32)) * 4 <= end
    }
}

/// The pool's state as bytes: its number, its header, and each element in
/// use with its slot. The free elements hold nothing the game reads.
fn put_pool(m: &dyn GuestMemory, e: &Entry, out: &mut Vec<u8>) -> Result<(), MemFault> {
    let head = Head::read(m, e.at)?;
    out.extend_from_slice(&(e.pool as u32).to_le_bytes());
    out.extend_from_slice(&head.bytes);
    if !head.fits(e) {
        // Not made yet: the header alone.
        out.extend_from_slice(&0u32.to_le_bytes());
        return Ok(());
    }
    let size = head.size() as usize;
    let used = m.bytes(head.data(), head.high() as usize * size)?;
    let live = |element: &&[u8]| element[0] != 0 || element[1] != 0;
    out.extend_from_slice(&(used.chunks_exact(size).filter(live).count() as u32).to_le_bytes());
    for (slot, element) in used.chunks_exact(size).enumerate().filter(|(_, x)| live(x)) {
        out.extend_from_slice(&(slot as u32).to_le_bytes());
        out.extend_from_slice(element);
    }
    Ok(())
}

/// A hash of `bytes`, eight at a time: the pools are hashed every tick a
/// run is compared.
fn hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325 ^ bytes.len() as u64;
    let (words, rest) = bytes.as_chunks::<8>();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    for w in words.iter().chain([&last]) {
        h = (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    h ^ (h >> 32)
}

/// Makes `block`, a copy of the game-state block at `base`, hash as the game
/// it holds: each idle span becomes the outside pool's header, where the
/// original keeps it, then a digest of the elements in use, then zeros. What
/// an earlier [`pack`] left there is no state of the game's, and a hash cut
/// by array (`lockstep::pools`) finds every array under its name.
/// `drawn` false leaves out the digest of the pools only the picture depends
/// on.
pub fn as_seen(m: &dyn GuestMemory, base: u32, block: &mut [u8], drawn: bool) {
    let mut held = Vec::new();
    for e in entries(m) {
        let Some(from) = e.idle.checked_sub(base).map(|n| n as usize) else { continue };
        let Some(span) = block.get_mut(from..from.saturating_add(e.idle_len as usize)) else { continue };
        span.fill(0);
        const HEAD: usize = layout::HEADER_SIZE as usize;
        let Ok(head) = Head::read(m, e.at) else { continue };
        if span.len() < HEAD + 8 {
            continue;
        }
        span[..HEAD].copy_from_slice(&head.bytes);
        if drawn || !e.pool.row().drawn {
            held.clear();
            // A pool that cannot be read hashes as its header alone.
            if put_pool(m, &e, &mut held).is_ok() {
                span[HEAD..HEAD + 8].copy_from_slice(&hash(&held).to_le_bytes());
            }
        }
    }
}

/// Sets each outside pool's salt counter to what the original's
/// `data_delete_all` seeds it with: its name's first two bytes with bit 15
/// set. Returns how many.
pub fn seed_salts(m: &mut dyn GuestMemory) -> Result<usize, MemFault> {
    let list = entries(m);
    for e in &list {
        let name = [m.u8(e.at + layout::NAME)?, m.u8(e.at + layout::NAME + 1)?];
        let second = if name[0] == 0 { 0 } else { name[1] };
        m.set_u16(e.at + layout::NEXT_SALT, u16::from_le_bytes([name[0], second]) | 0x8000)?;
    }
    Ok(list.len())
}

/// Hands out `span` in pieces, each on 16 bytes; `None` once it is full.
pub fn room(span: std::ops::Range<u32>) -> impl FnMut(u32) -> Option<u32> {
    let mut next = span.start;
    move |len| {
        let end = next.checked_add(len).filter(|e| *e <= span.end)?;
        Some(std::mem::replace(&mut next, end.next_multiple_of(0x10)))
    }
}

const IMAGE_MAGIC: u32 = 0x6970_3268; // "h2pi"
const IMAGE_HEAD: usize = 24;
/// The head's mark for an image kept in this process: it did not fit.
const KEPT: u32 = u32::MAX;

/// Images too big for the idle spans, for a revert in this process: one for
/// each of the guest's two checkpoint slots.
static OVER: Mutex<VecDeque<(u64, Vec<u8>)>> = Mutex::new(VecDeque::new());

/// What [`pack`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    /// No pool is outside the block.
    Nothing,
    /// The pools are in the block.
    In { bytes: u32, room: u32 },
    /// They did not fit: the copy is good in this process alone, so a save
    /// file or another machine cannot use this block.
    KeptHere { bytes: u32, room: u32 },
}

/// What the last [`pack`] or [`pack_copy`] did.
static LAST: Mutex<Option<Packed>> = Mutex::new(None);

/// What the last [`pack`] or [`pack_copy`] of this process did, for the
/// agent API.
pub fn last_pack() -> Option<Packed> {
    *LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// The outside pools as an image for the idle spans of `entries`.
fn image(m: &dyn GuestMemory, entries: &[Entry], keep: bool) -> Result<(Vec<u8>, Packed), String> {
    let mut raw = Vec::new();
    for e in entries {
        put_pool(m, e, &mut raw).map_err(|f| format!("reading the {} at {:#x}: {f:?}", e.pool.row().what, f.addr))?;
    }
    let packed = zstd::bulk::compress(&raw, 1).map_err(|e| format!("compressing the larger pools: {e}"))?;
    let sum = hash(&packed);
    let room: u32 = entries.iter().map(|e| e.idle_len).sum();
    let bytes = (IMAGE_HEAD + packed.len()) as u32;
    let fits = bytes <= room;
    if !fits && !keep {
        return Err(format!("the game's larger pools are too full to save: {bytes:#x} bytes packed, {room:#x} in the block"));
    }
    let mut out = Vec::with_capacity(IMAGE_HEAD + packed.len());
    for v in [IMAGE_MAGIC, crate::fingerprint(), raw.len() as u32, if fits { packed.len() as u32 } else { KEPT }] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&sum.to_le_bytes());
    if fits {
        out.extend_from_slice(&packed);
        return Ok((out, Packed::In { bytes, room }));
    }
    let mut over = OVER.lock().unwrap_or_else(|e| e.into_inner());
    over.retain(|(s, _)| *s != sum);
    over.push_back((sum, packed));
    while over.len() > 2 {
        over.pop_front();
    }
    Ok((out, Packed::KeptHere { bytes, room }))
}

/// Writes the outside pools into the block's idle spans.
pub fn pack(m: &mut dyn GuestMemory) -> Result<Packed, String> {
    let entries = entries(m);
    if entries.is_empty() {
        return Ok(Packed::Nothing);
    }
    let (image, done) = image(m, &entries, true)?;
    let mut rest = &image[..];
    for e in &entries {
        let (now, after) = rest.split_at(rest.len().min(e.idle_len as usize));
        m.write(e.idle, now).map_err(|f| format!("writing the block at {:#x}: {f:?}", f.addr))?;
        rest = after;
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    Ok(done)
}

/// [`pack`] into `block`, a copy of the game-state block at `base`, leaving
/// the game's own block alone. The copy may outlive this process, so pools
/// too full for it are an error.
pub fn pack_copy(m: &dyn GuestMemory, base: u32, block: &mut [u8]) -> Result<Packed, String> {
    let entries = entries(m);
    if entries.is_empty() {
        return Ok(Packed::Nothing);
    }
    let (image, done) = image(m, &entries, false)?;
    let mut rest = &image[..];
    for e in &entries {
        let (now, after) = rest.split_at(rest.len().min(e.idle_len as usize));
        let from = e.idle.wrapping_sub(base) as usize;
        block.get_mut(from..from.saturating_add(now.len())).ok_or("a pool's place is outside the copied block")?.copy_from_slice(now);
        rest = after;
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    Ok(done)
}

/// Reads the outside pools back from the block's idle spans, as [`pack`]
/// wrote them. Every byte is checked before a pool is written: an error is
/// the reason in words, and nothing has changed.
pub fn unpack(m: &mut dyn GuestMemory) -> Result<(), String> {
    let entries = entries(m);
    let raw = raw(&entries, |e| m.bytes(e.idle, e.idle_len as usize).ok())?;
    for p in read(&raw, &entries)? {
        p.write(m).map_err(|f| format!("writing a pool at {:#x}: {f:?}", f.addr))?;
    }
    Ok(())
}

/// Whether [`unpack`] would take `block`, a copy of the game-state block at
/// `base`, once it is in place. Changes nothing.
pub fn check(m: &dyn GuestMemory, base: u32, block: &[u8]) -> Result<(), String> {
    let entries = entries(m);
    let raw = raw(&entries, |e| {
        let from = e.idle.checked_sub(base)? as usize;
        Some(block.get(from..from.checked_add(e.idle_len as usize)?)?.to_vec())
    })?;
    read(&raw, &entries).map(drop)
}

/// The unpacked image the idle spans hold, read through `span`; empty when
/// no pool is outside the block.
fn raw(entries: &[Entry], span: impl Fn(&Entry) -> Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let mut held = Vec::new();
    for e in entries {
        // The image is short: stop at the span its length ends in.
        if held.len() >= IMAGE_HEAD {
            let len = word(&held, 12);
            if len == KEPT || held.len() >= IMAGE_HEAD + len as usize {
                break;
            }
        }
        held.extend(span(e).ok_or("the block is unreadable where its larger pools are")?);
    }
    if held.len() < IMAGE_HEAD || word(&held, 0) != IMAGE_MAGIC {
        return Err("it holds none of this build's larger pools: it was made by the original, by an older build, or with H2_POOLS=original".into());
    }
    if word(&held, 4) != crate::fingerprint() {
        return Err("it was made by a build whose pools are other sizes".into());
    }
    let (raw_len, len) = (word(&held, 8) as usize, word(&held, 12));
    let sum = u64::from(word(&held, 16)) | u64::from(word(&held, 20)) << 32;
    let packed = if len == KEPT {
        let over = OVER.lock().unwrap_or_else(|e| e.into_inner());
        over.iter().find(|(s, _)| *s == sum).map(|(_, b)| b.clone()).ok_or("its pools were too full to go in it, and the game that made it has ended")?
    } else {
        held.get(IMAGE_HEAD..IMAGE_HEAD.saturating_add(len as usize)).ok_or("its pools are cut short")?.to_vec()
    };
    let most: usize = entries.iter().map(|e| e.len as usize * 2 + 0x100).sum();
    if hash(&packed) != sum || raw_len > most {
        return Err("its pools are damaged".into());
    }
    zstd::bulk::decompress(&packed, raw_len).map_err(|e| format!("its pools are damaged: {e}"))
}

fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// One pool of an image, checked.
struct Plan<'a> {
    entry: Entry,
    head: Head,
    size: usize,
    /// The elements in use, each a slot word and its bytes.
    live: &'a [u8],
}

fn read<'a>(raw: &'a [u8], entries: &[Entry]) -> Result<Vec<Plan<'a>>, String> {
    let mut at = 0usize;
    let mut plans = Vec::with_capacity(entries.len());
    let mut take = |n: usize| -> Result<&'a [u8], String> {
        let part = raw.get(at..at.saturating_add(n)).ok_or("its pools are cut short")?;
        at += n;
        Ok(part)
    };
    for e in entries {
        let what = e.pool.row().what;
        if word(take(4)?, 0) != e.pool as u32 {
            return Err(format!("it has another pool where this game has \"{what}\""));
        }
        let mut head = Head { bytes: [0; layout::HEADER_SIZE as usize] };
        head.bytes.copy_from_slice(take(layout::HEADER_SIZE as usize)?);
        let n = word(take(4)?, 0);
        if n != 0 && !head.fits(e) {
            return Err(format!("its \"{what}\" pool is another size or in another place"));
        }
        let size = head.size() as usize;
        if n > head.high() {
            return Err(format!("its \"{what}\" pool is damaged"));
        }
        let live = take(n as usize * (4 + size))?;
        let slots = || live.chunks_exact(4 + size).map(|x| word(x, 0));
        if n != 0 && (slots().any(|s| s >= head.high()) || !slots().is_sorted_by(|a, b| a < b)) {
            return Err(format!("its \"{what}\" pool is damaged"));
        }
        plans.push(Plan { entry: *e, head, size, live });
    }
    if at != raw.len() {
        return Err("its pools have bytes left over".into());
    }
    Ok(plans)
}

impl Plan<'_> {
    /// Writes the header, the elements and the bitmap over the pool as it
    /// is: the slots either has used, and no more.
    fn write(&self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        if !self.head.fits(&self.entry) {
            return m.write(self.entry.at, &self.head.bytes);
        }
        let old = Head::read(m, self.entry.at)?;
        let high = if old.fits(&self.entry) { old.high().max(self.head.high()) } else { self.head.count() };
        let high = high.min(self.head.count());
        let mut elements = vec![0; high as usize * self.size];
        let mut bits = vec![0; high.div_ceil(32) as usize * 4];
        for x in self.live.chunks_exact(4 + self.size) {
            let slot = word(x, 0) as usize;
            elements[slot * self.size..(slot + 1) * self.size].copy_from_slice(&x[4..]);
            bits[slot / 32 * 4 + slot % 32 / 8] |= 1 << (slot % 8);
        }
        m.write(self.entry.at, &self.head.bytes)?;
        m.write(self.head.data(), &elements)?;
        m.write(self.head.word(layout::BITMAP), &bits)
    }
}

/// The copies [`Packed::KeptHere`] left in this process, for a machine
/// snapshot.
pub fn save_kept() -> Vec<u8> {
    let mut out = Vec::new();
    for (sum, packed) in OVER.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        out.extend_from_slice(&sum.to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(packed);
    }
    out
}

/// Puts [`save_kept`]'s copies back.
pub fn load_kept(mut bytes: &[u8]) -> Result<(), String> {
    let mut kept = VecDeque::new();
    while !bytes.is_empty() {
        let sum = u64::from(word(bytes, 0)) | u64::from(word(bytes, 4)) << 32;
        let end = 12usize.saturating_add(word(bytes, 8) as usize);
        let packed = bytes.get(12..end).ok_or("the larger pools' copies are cut short")?;
        kept.push_back((sum, packed.to_vec()));
        bytes = &bytes[end..];
    }
    *OVER.lock().unwrap_or_else(|e| e.into_inner()) = kept;
    Ok(())
}

#[cfg(test)]
mod tests;
