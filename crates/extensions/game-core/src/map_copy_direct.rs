//! A map's payload copied into its cache slot by the host, at disk speed
//! (docs/runtime/cache-slots-host-copy.md, "The payload, copied by the host").
//!
//! The copy machine `0x2141f0` copies a map's payload one chunk at a time
//! (the chunk size per map type at `0x448ff0`, 1 MiB):
//!
//! ```text
//! state 11 (0x214545)  buffer ready; asked = min(chunk, total - offset)
//!                      submit a copy job (0x1a1210): the guest's job
//!                      worker reads `asked` bytes of the source at `offset`
//!                      into the buffer and writes them to the slot file at
//!                      `offset`, piece by piece, one piece a worker slice
//! state 12 (0x2145c4)  ok = moved == asked; checksum ^= 0x123110(buffer, moved)
//!                      offset += moved; state 13 at the end, else 11
//! ```
//!
//! An 814 MB campaign map is about 800 of those chunks, each waiting on
//! the worker's slices and the frames between machine calls. Here the host
//! does the same chunks itself, before the machine's own call: for each
//! chunk but the last it reads the source and writes the slot through the
//! game's own file handles ([`kernel::Kernel::read_at`], `write_at`, the
//! VFS reads and writes `NtReadFile` and `NtWriteFile` make), folds the
//! chunk into the checksum as `0x123110` does, and leaves the machine's
//! globals as retail's state 12 leaves them after that chunk: the offset,
//! the checksum, the asked and moved counts, the buffer holding the chunk,
//! and the job serial `0x4e28f0` counted once per job. The last chunk is
//! the game's own (its job, its checksum, the check against the header's
//! and the end of the payload), so the copy ends exactly as retail's does.
//! A read or write that does not move a whole chunk stops here with
//! nothing recorded for it, and the game copies that chunk itself and
//! meets the same failure. `H2_FEATURES=-map-copy.direct` leaves every
//! chunk to the game.
use std::sync::{Arc, Mutex, Weak};

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::GuestMemory;
use timeline::host_clock::Instant;

/// The sub-feature: on by default; `-map-copy.direct` is its A/B arm.
pub const DIRECT: &str = "map-copy.direct";

/// The copy machine's globals (docs/runtime/cache-slots.md).
pub mod addr {
    /// The machine's state; 11 and 12 copy the payload.
    pub const STATE: u32 = 0x0055_bd04;
    /// The destination slot (0 to 5).
    pub const SLOT: u32 = 0x0055_bd10;
    /// The source file's handle.
    pub const SOURCE: u32 = 0x0055_bd14;
    /// The chunk buffer and its length (`0x213fe0` allocates it).
    pub const BUFFER: u32 = 0x0055_bd18;
    pub const BUFFER_LEN: u32 = 0x0055_bd1c;
    /// Set to cancel the copy (`0x21462d`).
    pub const CANCEL: u32 = 0x0055_bd20;
    /// The bytes the last job moved, and the bytes it was asked for.
    pub const MOVED: u32 = 0x0055_bcf0;
    pub const ASKED: u32 = 0x0055_bcf4;
    /// The payload's next offset and its end.
    pub const OFFSET: u32 = 0x0055_bcf8;
    pub const TOTAL: u32 = 0x0055_bcfc;
    /// The running checksum, compared at the end with the header's (`0x55b7c0`).
    pub const CHECKSUM: u32 = 0x0055_c02c;
    /// The copy's priority, which picks the chunk size: the request's
    /// (`0x213d20`'s stack argument), raised in place when a caller asks
    /// again for the map being copied (`0x213db6`).
    pub const TYPE: u32 = 0x0055_bf24;
    /// Chunk sizes by priority, [`TYPES`] of them: 256 KiB for 0, 1 MiB for
    /// 1 to 6.
    pub const CHUNKS: u32 = 0x0044_8ff0;
    /// The priorities `0x2141f0` indexes its tables with (`0x448fd4` and
    /// [`CHUNKS`], seven entries each).
    pub const TYPES: u32 = 7;
    /// The job serial, incremented by every job submitted (`0x1a1277`).
    pub const JOB_SERIAL: u32 = 0x004e_28f0;
    /// The slot records: the slot file's handle at `+0`.
    pub const RECORDS: u32 = 0x0055_7c90;
    pub const STRIDE: u32 = 0x804;
}

/// State 11: the next chunk's job is about to be submitted.
pub const PAYLOAD: u32 = 11;

/// `0x123110(buffer, len)`: the XOR of the buffer's whole qwords, started
/// from `0x8040201008040201` when their count is odd, folded to 32 bits.
/// The bytes after the last whole qword are not read.
pub fn checksum(bytes: &[u8]) -> u32 {
    let qwords = (bytes.len() as u32 >> 3) as usize;
    let mut acc = if qwords & 1 == 1 { 0x8040_2010_0804_0201u64 } else { 0 };
    for q in bytes[..qwords * 8].chunks_exact(8) {
        acc ^= u64::from_le_bytes(q.try_into().expect("eight bytes"));
    }
    acc as u32 ^ (acc >> 32) as u32
}

/// The game's files, read and written through its own handles.
pub trait PayloadFiles: Send + Sync {
    /// Up to `out.len()` bytes of the file behind guest handle `handle` at
    /// `offset`.
    fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String>;
    /// `data` into the file behind guest handle `handle` at `offset`.
    fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String>;
    /// The slot file behind `slot` is being filled from `source`
    /// (`vfs::Vfs::note_slot_source`, which a format of N: at the next boot
    /// reads to keep it).
    fn note_source(&self, slot: u32, source: u32) {
        let _ = (slot, source);
    }
}

impl PayloadFiles for Weak<kernel::Kernel> {
    fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String> {
        let k = self.upgrade().ok_or("the kernel has ended")?;
        k.read_at(handle, offset, out).map_err(|e| format!("{e:?}"))
    }
    fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String> {
        let k = self.upgrade().ok_or("the kernel has ended")?;
        k.write_at(handle, offset, data).map_err(|e| format!("{e:?}"))
    }
    fn note_source(&self, slot: u32, source: u32) {
        if let Some(k) = self.upgrade() {
            k.note_slot_source(slot, source);
        }
    }
}

/// The game's files, as boot installs them ([`install`]).
static FILES: Mutex<Option<Arc<dyn PayloadFiles>>> = Mutex::new(None);

/// The kernel's files for the host copy and the source records; boot
/// installs them once the kernel exists.
pub fn install(files: Arc<dyn PayloadFiles>) {
    *FILES.lock().unwrap_or_else(|e| e.into_inner()) = Some(files);
}

/// The files [`install`] set, if any.
pub fn installed() -> Option<Arc<dyn PayloadFiles>> {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The payload (source, slot file, end) the host stopped copying: the
/// game copies the rest of it.
static GAVE_UP: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);

fn gave_up() -> std::sync::MutexGuard<'static, Option<(u32, u32, u32)>> {
    GAVE_UP.lock().unwrap_or_else(|e| e.into_inner())
}

/// A payload at its start ([`payload_start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    /// The destination slot (0 to 5).
    pub slot: u32,
    /// The slot file's and the source's guest handles.
    pub slot_file: u32,
    pub source: u32,
    /// The payload's end (the map's length).
    pub total: u32,
}

/// The payload starting: at its first chunk (state 11, offset 0x800,
/// nothing moved yet). The slot's header is already zeroed on disk (state
/// 8), so a copy that does not finish leaves a slot the game will not use.
pub fn payload_start(m: &dyn GuestMemory) -> Option<Start> {
    let read = || -> Result<Option<Start>, guest_layout::memory::MemFault> {
        if m.u32(addr::STATE)? != PAYLOAD || m.u32(addr::OFFSET)? != 0x800 || m.u32(addr::MOVED)? != 0 {
            return Ok(None);
        }
        let slot = m.u32(addr::SLOT)?;
        if slot > 5 {
            return Ok(None);
        }
        Ok(Some(Start {
            slot,
            slot_file: m.u32(addr::RECORDS + slot * addr::STRIDE)?,
            source: m.u32(addr::SOURCE)?,
            total: m.u32(addr::TOTAL)?,
        }))
    };
    read().ok().flatten()
}

/// The payload the last [`note_start`] recorded, until the machine idles.
static NOTED: Mutex<Option<Start>> = Mutex::new(None);

/// A payload being copied, from its start to the machine's next idle call
/// or the next payload: what its log line reports ([`idle`]).
struct Running {
    start: Start,
    began: Instant,
    /// When a call first found the machine past the payload ([`observe`]):
    /// the line's time ends here, not at the idle call, which can come
    /// frames later (the launch's main menu copy is followed by the menu's
    /// load before the main loop's first call).
    ended: Option<Instant>,
    /// The payload bytes the host copied ([`advance`]).
    host: u64,
}

/// The states a payload is copied in: 11 submits a chunk's job, 12 takes it.
fn in_payload(state: u32) -> bool {
    matches!(state, PAYLOAD | 12)
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records the slot's source once a payload ([`payload_start`],
/// [`PayloadFiles::note_source`]), whichever caller steps the machine, so
/// every copy the game makes is recorded, and starts its log line. Call
/// with guest memory not held.
pub fn note_start(start: Start, files: &dyn PayloadFiles) {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    if *noted == Some(start) {
        return;
    }
    *noted = Some(start);
    drop(noted);
    let previous = running().replace(Running {
        start,
        began: Instant::now(),
        ended: None,
        host: 0,
    });
    if let Some(p) = previous {
        report(&p);
    }
    files.note_source(start.slot_file, start.source);
}

/// The machine's state as a call to it begins: once it is out of the
/// payload's states, the payload [`note_start`] began has ended.
pub fn observe(state: u32) {
    if in_payload(state) {
        return;
    }
    if let Some(r) = running().as_mut() {
        r.ended.get_or_insert_with(Instant::now);
    }
}

/// The machine is idle (state 0): the payload copied since [`note_start`]
/// has ended, and its line is logged.
pub fn idle() {
    let ended = running().take();
    if let Some(r) = ended {
        report(&r);
        *NOTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}

/// One line a slot copy: `direct` when the host copied its payload's
/// chunks, `in-frame` when the game's own jobs copied all of it. The time
/// is the payload's, from its first chunk to the first call past it.
fn report(r: &Running) {
    logging::debug!(target: "map_copy", "{}", line(r, Instant::now()));
}

fn line(r: &Running, now: Instant) -> String {
    let payload = u64::from(r.start.total.saturating_sub(0x800));
    let mode = if r.host > 0 { "direct" } else { "in-frame" };
    let ended = r.ended.unwrap_or(now);
    format!(
        "slot {}: {mode}, {:.1} MB in {} ms ({:.1} MB by the host, {:.1} MB in the game's frames)",
        r.start.slot,
        mb(payload),
        ended.saturating_duration_since(r.began).as_millis(),
        mb(r.host),
        mb(payload.saturating_sub(r.host)),
    )
}

static CENSUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Once, at the machine's first call (after the boot's slot pass
/// `0x213970`, which loads each valid slot's header into its record): one
/// line a slot, `kept` with the map the boot found in it (no copy), or
/// empty.
pub fn census(m: &dyn GuestMemory) {
    if CENSUS.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    use crate::map_slots::{HEADER, PATH, PATH_LEN};
    for slot in 0..6u32 {
        let header = addr::RECORDS + slot * addr::STRIDE + HEADER;
        let path = m.cstr(header + PATH, PATH_LEN - 1).unwrap_or_default();
        if path.is_empty() {
            logging::debug!(target: "map_copy", "slot {slot}: empty at boot");
            continue;
        }
        // The map's length is the header's word at +8.
        let len = m.u32(header + 8).unwrap_or(0);
        logging::info!(
            target: "map_copy",
            "slot {slot}: kept, {} ({:.1} MB) ready at boot, no copy",
            String::from_utf8_lossy(&path),
            mb(u64::from(len)),
        );
    }
}

/// The payload as the machine holds it at state 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Payload {
    source: u32,
    slot_file: u32,
    buffer: u32,
    chunk: u32,
    offset: u32,
    total: u32,
    checksum: u32,
    serial: u32,
}

/// The payload, when the machine is at state 11 with its buffer allocated
/// at the chunk size (so `0x213fe0` would keep it) and nothing cancels it.
fn payload(m: &dyn GuestMemory) -> Result<Option<Payload>, EntryError> {
    if m.u32(addr::STATE)? != PAYLOAD || m.u8(addr::CANCEL)? != 0 {
        return Ok(None);
    }
    let slot = m.u32(addr::SLOT)?;
    if slot > 5 {
        return Ok(None);
    }
    let kind = m.u32(addr::TYPE)?;
    if kind >= addr::TYPES {
        return Ok(None);
    }
    let chunk = m.u32(addr::BUFFER_LEN)?;
    let buffer = m.u32(addr::BUFFER)?;
    if buffer == 0 || chunk == 0 || chunk != m.u32(addr::CHUNKS + 4 * kind)? {
        return Ok(None);
    }
    Ok(Some(Payload {
        source: m.u32(addr::SOURCE)?,
        slot_file: m.u32(addr::RECORDS + slot * addr::STRIDE)?,
        buffer,
        chunk,
        offset: m.u32(addr::OFFSET)?,
        total: m.u32(addr::TOTAL)?,
        checksum: m.u32(addr::CHECKSUM)?,
        serial: m.u32(addr::JOB_SERIAL)?,
    }))
}

/// Copies the payload's chunks but the last, as retail's states 11 and 12
/// would, until `until` (at least one chunk). Returns the chunks copied.
/// Guest memory is not held while the files are read or written.
pub fn advance(cx: &Cx, files: &dyn PayloadFiles, until: Option<Instant>) -> Result<u32, EntryError> {
    let Some(mut p) = cx.read(payload)? else {
        return Ok(0);
    };
    // A payload that began inside a boosted call reaches its first chunk
    // here before any hooked call of the machine sees it: record it now.
    if let Some(start) = cx.read(|m| Ok::<_, EntryError>(payload_start(m)))? {
        note_start(start, files);
    }
    let key = (p.source, p.slot_file, p.total);
    if *gave_up() == Some(key) {
        return Ok(0);
    }
    let mut buf = vec![0u8; p.chunk as usize];
    let mut chunks = 0;
    while p.total.saturating_sub(p.offset) > p.chunk {
        if chunks > 0 && until.is_some_and(|t| Instant::now() >= t) {
            break;
        }
        let at = u64::from(p.offset);
        let moved = files
            .read_at(p.source, at, &mut buf)
            .and_then(|n| if n == buf.len() { files.write_at(p.slot_file, at, &buf) } else { Ok(n) });
        match moved {
            Ok(n) if n == buf.len() => {}
            Ok(n) => {
                stopped(key, at, &format!("{n} of {} bytes moved", buf.len()));
                break;
            }
            Err(why) => {
                stopped(key, at, &why);
                break;
            }
        }
        p.checksum ^= checksum(&buf);
        p.offset += p.chunk;
        p.serial = p.serial.wrapping_add(1);
        chunks += 1;
    }
    if chunks > 0 {
        cx.write(|m| -> Result<(), EntryError> {
            m.set_u32(addr::OFFSET, p.offset)?;
            m.set_u32(addr::CHECKSUM, p.checksum)?;
            m.set_u32(addr::ASKED, p.chunk)?;
            m.set_u32(addr::MOVED, p.chunk)?;
            m.set_u32(addr::JOB_SERIAL, p.serial)?;
            m.write(p.buffer, &buf)?;
            Ok(())
        })?;
        if let Some(r) = running().as_mut() {
            if (r.start.source, r.start.slot_file, r.start.total) == key {
                r.host += u64::from(chunks) * u64::from(p.chunk);
            }
        }
    }
    Ok(chunks)
}

/// Why the host's copy last stopped, as [`stopped`] worded it: the named
/// error a copy that then fails in the game's own jobs (the map never
/// loads, the game returns to its menu) is reported with.
static LAST_STOP: Mutex<Option<String>> = Mutex::new(None);

/// The last stop of the host's copy (`None` when it never stopped): the
/// payload offset and the file's own error, `FileCorrupt` and the like, as
/// the VFS gave it.
pub fn last_stop() -> Option<String> {
    LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A chunk the host could not copy: the game copies it, and says how it
/// fares. The stop is kept for [`last_stop`] and logged as a warning, since
/// the game meets the same failure at that chunk and its copy fails with no
/// word of why.
fn stopped(key: (u32, u32, u32), at: u64, why: &str) {
    *gave_up() = Some(key);
    let what = format!("the host copy of {:#x} bytes stopped at payload offset {at:#x} ({why})", key.2);
    logging::warn!(target: "map_copy", "{what}; the game copies the rest, and fails at the same chunk if the source's read does (the source's own line names the file)");
    *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checksum_is_retails_xor_of_whole_qwords() {
        assert_eq!(checksum(&[]), 0);
        // One qword: the odd-count seed, then the qword.
        let one = 0x1122_3344_5566_7788u64;
        let seeded = one ^ 0x8040_2010_0804_0201;
        assert_eq!(checksum(&one.to_le_bytes()), seeded as u32 ^ (seeded >> 32) as u32);
        // Two qwords: no seed. The trailing bytes are not read.
        let mut two = [0u8; 19];
        two[..8].copy_from_slice(&1u64.to_le_bytes());
        two[8..16].copy_from_slice(&(3u64 << 32).to_le_bytes());
        two[16..].copy_from_slice(&[0xff; 3]);
        assert_eq!(checksum(&two), 1 ^ 3);
        // A chunk's checksum XORs with the next one's as the machine folds them.
        let a: Vec<u8> = (0..64u32).map(|i| (i * 7) as u8).collect();
        let b: Vec<u8> = (0..64u32).map(|i| (i * 13 + 1) as u8).collect();
        let both: Vec<u8> = a.iter().zip(&b).map(|(x, y)| x ^ y).collect();
        assert_eq!(checksum(&a) ^ checksum(&b), checksum(&both));
    }

    use crate::map_copy::{JOB_DONE, STEPS, SWITCH_TO_THREAD, YIELDS, steps_within};
    use guest_layout::entry::{EntryFuture, GuestCall, Regs, Ret, testing};
    use guest_layout::testing::FakeGuest;

    const MIB: u32 = 1 << 20;
    const SOURCE: u32 = 0x10;
    const SLOT_FILE: u32 = 0x20;
    const SLOT: u32 = 4;
    const KIND: u32 = 0;
    const BUFFER: u32 = 0x0100_0000;
    const HEADER_CHECKSUM: u32 = 0x0055_b7c0;

    /// The disc file and the slot file, by guest handle.
    #[derive(Default)]
    struct Disk {
        source: Vec<u8>,
        slot: Vec<u8>,
        /// Host reads from here on come up short (a failing source).
        short_from: Option<u64>,
        host_reads: u32,
    }

    #[derive(Clone, Default)]
    struct Files(Arc<Mutex<Disk>>);

    impl PayloadFiles for Files {
        fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String> {
            let mut d = self.0.lock().unwrap();
            assert_eq!(handle, SOURCE, "the host reads the source");
            d.host_reads += 1;
            if d.short_from.is_some_and(|at| offset >= at) {
                return Ok(out.len() / 2);
            }
            let end = (offset as usize + out.len()).min(d.source.len());
            let n = end - offset as usize;
            out[..n].copy_from_slice(&d.source[offset as usize..end]);
            Ok(n)
        }
        fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String> {
            let mut d = self.0.lock().unwrap();
            assert_eq!(handle, SLOT_FILE, "the host writes the slot");
            let end = offset as usize + data.len();
            if d.slot.len() < end {
                d.slot.resize(end, 0);
            }
            d.slot[offset as usize..end].copy_from_slice(data);
            Ok(data.len())
        }
    }

    /// Retail's states 11 and 12 over synthetic files: state 11 submits a
    /// job for the next chunk (the serial counts it), the worker's next
    /// slice (a yield) reads the source into the buffer and writes the
    /// slot, state 12 checks the count and folds the buffer into the
    /// checksum, written out here dword by dword as `0x123110` reads it.
    struct Machine {
        disk: Files,
        pending: Option<(u32, u32)>,
        /// The state of each step, in order.
        trace: Vec<u32>,
        /// The checksum compare at the end of the payload.
        result: Option<bool>,
    }

    fn reference_checksum(b: &[u8]) -> u32 {
        let n = b.len() / 8;
        let (mut lo, mut hi) = if n % 2 == 1 { (0x0804_0201u32, 0x8040_2010u32) } else { (0, 0) };
        for q in 0..n {
            lo ^= u32::from_le_bytes(b[q * 8..q * 8 + 4].try_into().unwrap());
            hi ^= u32::from_le_bytes(b[q * 8 + 4..q * 8 + 8].try_into().unwrap());
        }
        lo ^ hi
    }

    impl Machine {
        fn new(len: usize) -> (Self, FakeGuest) {
            let source: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
            let header = reference_checksum(&source[0x800..]);
            let disk = Files::default();
            disk.0.lock().unwrap().source = source;
            let mut g = FakeGuest::new();
            g.map(0x0055_7000, 0x6000).map(0x0044_8000, 0x2000).map(0x004e_2000, 0x1000).map(BUFFER, MIB);
            g.put_u32(addr::STATE, PAYLOAD)
                .put_u32(addr::SLOT, SLOT)
                .put_u32(addr::SOURCE, SOURCE)
                .put_u32(addr::RECORDS + SLOT * addr::STRIDE, SLOT_FILE)
                .put_u32(addr::BUFFER, BUFFER)
                .put_u32(addr::BUFFER_LEN, MIB)
                .put_u32(addr::TYPE, KIND)
                .put_u32(addr::CHUNKS + 4 * KIND, MIB)
                .put_u32(addr::OFFSET, 0x800)
                .put_u32(addr::TOTAL, len as u32)
                .put_u32(addr::MOVED, 0)
                .put_u32(addr::CHECKSUM, 0)
                .put_u32(addr::JOB_SERIAL, 77)
                .put_u32(HEADER_CHECKSUM, header)
                .put_u8(JOB_DONE, 1);
            (Machine { disk, pending: None, trace: Vec::new(), result: None }, g)
        }
        fn step(&mut self, m: &mut dyn GuestMemory) -> u32 {
            assert_eq!(m.u8(JOB_DONE).unwrap(), 1, "stepped with a job running");
            let state = m.u32(addr::STATE).unwrap();
            self.trace.push(state);
            let offset = m.u32(addr::OFFSET).unwrap();
            match state {
                11 => {
                    let asked = MIB.min(m.u32(addr::TOTAL).unwrap() - offset);
                    m.set_u32(addr::ASKED, asked).unwrap();
                    let serial = m.u32(addr::JOB_SERIAL).unwrap();
                    m.set_u32(addr::JOB_SERIAL, serial + 1).unwrap();
                    m.set_u8(JOB_DONE, 0).unwrap();
                    self.pending = Some((offset, asked));
                    m.set_u32(addr::STATE, 12).unwrap();
                }
                12 => {
                    let moved = m.u32(addr::MOVED).unwrap();
                    assert_eq!(moved, m.u32(addr::ASKED).unwrap());
                    let bytes = m.bytes(BUFFER, moved as usize).unwrap();
                    let sum = m.u32(addr::CHECKSUM).unwrap() ^ reference_checksum(&bytes);
                    m.set_u32(addr::CHECKSUM, sum).unwrap();
                    let offset = offset + moved;
                    m.set_u32(addr::OFFSET, offset).unwrap();
                    if offset >= m.u32(addr::TOTAL).unwrap() {
                        self.result = Some(sum == m.u32(HEADER_CHECKSUM).unwrap());
                        m.set_u32(addr::STATE, 13).unwrap();
                    } else {
                        m.set_u32(addr::STATE, 11).unwrap();
                    }
                }
                // The end of the payload: the steps after it are not modelled.
                13 => {
                    self.trace.pop();
                }
                s => panic!("stepped in state {s}"),
            }
            1
        }
        /// The job worker's slice: the whole job.
        fn yield_(&mut self, m: &mut dyn GuestMemory) {
            if let Some((offset, asked)) = self.pending.take() {
                let at = offset as usize;
                let mut d = self.disk.0.lock().unwrap();
                let buf = d.source[at..at + asked as usize].to_vec();
                if d.slot.len() < at + buf.len() {
                    d.slot.resize(at + buf.len(), 0);
                }
                d.slot[at..at + buf.len()].copy_from_slice(&buf);
                m.write(BUFFER, &buf).unwrap();
                m.set_u32(addr::MOVED, asked).unwrap();
                m.set_u8(JOB_DONE, 1).unwrap();
            }
        }
        fn callee(&mut self, c: &GuestCall, m: &mut dyn GuestMemory) -> Regs {
            let eax = match c.target {
                t if t == guest_layout::points::CACHE_COPY_STEP.base => self.step(m),
                SWITCH_TO_THREAD => {
                    self.yield_(m);
                    1
                }
                t => panic!("unexpected call to {t:#x}"),
            };
            Regs { eax, ..Default::default() }
        }
    }

    /// The machine's globals and buffer as the copy leaves them.
    fn globals(g: &FakeGuest) -> Vec<u32> {
        let mut out: Vec<u32> =
            [addr::STATE, addr::OFFSET, addr::TOTAL, addr::CHECKSUM, addr::ASKED, addr::MOVED, addr::JOB_SERIAL]
                .iter()
                .map(|&a| g.u32(a).unwrap())
                .collect();
        out.push(reference_checksum(&g.bytes(BUFFER, MIB as usize).unwrap()));
        out
    }

    /// Loading frames until the payload ends: each steps the machine through
    /// the boosted body (the host copying when `direct`), then yields.
    fn load(len: usize, direct: bool, short_from: Option<u64>) -> (Machine, FakeGuest, u32) {
        frames_of(len, direct, short_from, STEPS, None)
    }

    /// [`load`] with the body's steps and time limit: a game's paced main
    /// loop is one step a frame (`map_copy::paced_direct`).
    fn frames_of(
        len: usize,
        direct: bool,
        short_from: Option<u64>,
        steps: u32,
        limit: Option<std::time::Duration>,
    ) -> (Machine, FakeGuest, u32) {
        let (mut m, mut g) = Machine::new(len);
        m.disk.0.lock().unwrap().short_from = short_from;
        let files: Option<Arc<dyn PayloadFiles>> = direct.then(|| Arc::new(m.disk.clone()) as Arc<dyn PayloadFiles>);
        let mut frames = 0;
        while g.u32(addr::STATE).unwrap() != 13 {
            frames += 1;
            assert!(frames < 10_000, "the copy never finished");
            if g.u8(JOB_DONE).unwrap() != 0 {
                let files = files.clone();
                let body = move |cx| -> EntryFuture { Box::pin(steps_within(cx, steps, YIELDS, limit, files.clone())) };
                let run = testing::run(&body, g, Regs::default(), |c, mem| m.callee(c, mem));
                assert_eq!(run.result, Ok(Ret::new(1, 0)));
                g = run.guest;
            }
            m.yield_(&mut g);
        }
        (m, g, frames)
    }

    /// An 05a-sized copy in miniature: 40 whole chunks and a partial one.
    /// The host copies all but the last chunk; the slot's bytes, the
    /// checksum and its compare, the job serial and every global the
    /// machine leaves are retail's, and the game takes the last chunk.
    #[test]
    fn the_host_copy_leaves_the_slot_and_the_machine_as_retail_does() {
        let len = 40 * MIB as usize + 0x800 + 12_345;
        let (plain, plain_g, plain_frames) = load(len, false, None);
        let (direct, direct_g, direct_frames) = load(len, true, None);
        let (p, d) = (plain.disk.0.lock().unwrap(), direct.disk.0.lock().unwrap());
        assert_eq!(p.slot[0x800..], p.source[0x800..]);
        assert_eq!(d.slot, p.slot, "the same slot bytes");
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!((direct.result, plain.result), (Some(true), Some(true)));
        // Retail: 41 chunks, two steps each. Direct: the host's 40, then the
        // game's last chunk in two steps, in one frame.
        assert_eq!(plain.trace.len(), 82);
        assert_eq!(direct.trace, [11, 12]);
        assert_eq!(d.host_reads, 40);
        assert_eq!(direct_frames, 1, "{direct_frames} vs {plain_frames}");
    }

    /// The next level's copy behind a game (05b's slot 5 during 05a, lab
    /// job 0075: 213.9 MB in 54.7 s, all in the game's frames): the main
    /// loop keeps its one step a frame, and the host copies chunks before
    /// it within `GAME_FRAME_LIMIT`. Same slot bytes, globals and compare as
    /// the game's own copy, in fewer frames.
    #[test]
    fn a_games_paced_copy_gets_the_host_chunks_and_ends_as_retail() {
        use crate::map_copy::GAME_FRAME_LIMIT;
        let len = 20 * MIB as usize + 0x800 + 999;
        let (plain, plain_g, plain_frames) = frames_of(len, false, None, 1, Some(GAME_FRAME_LIMIT));
        let (direct, direct_g, direct_frames) = frames_of(len, true, None, 1, Some(GAME_FRAME_LIMIT));
        assert_eq!(direct.disk.0.lock().unwrap().slot, plain.disk.0.lock().unwrap().slot);
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!((direct.result, plain.result), (Some(true), Some(true)));
        // Retail: 21 chunks, a step a frame. The game still takes the last
        // chunk itself, in its own two steps.
        assert_eq!(plain_frames, 42);
        assert!(direct.trace.ends_with(&[11, 12]), "{:?}", direct.trace);
        assert!(direct_frames < plain_frames, "{direct_frames} vs {plain_frames}");
    }

    /// The log line's time is the payload's: from its first chunk to the
    /// first call that finds the machine past it, not the idle call after
    /// (lab job 0075's main menu copy read 1858 ms, its idle call coming
    /// after the menu's 1.3 s load).
    #[test]
    fn a_copys_time_ends_at_the_first_call_past_its_payload() {
        use std::time::Duration;
        let began = Instant::now();
        let start = Start { slot: 2, slot_file: SLOT_FILE, source: SOURCE, total: 0x800 + 3_000_000 };
        let mut r = Running { start, began, ended: Some(began + Duration::from_millis(130)), host: 2_000_000 };
        let idle = began + Duration::from_millis(1858);
        assert_eq!(
            line(&r, idle),
            "slot 2: direct, 3.0 MB in 130 ms (2.0 MB by the host, 1.0 MB in the game's frames)"
        );
        // Not yet seen past it: up to now.
        r.ended = None;
        r.host = 0;
        assert_eq!(
            line(&r, idle),
            "slot 2: in-frame, 3.0 MB in 1858 ms (0.0 MB by the host, 3.0 MB in the game's frames)"
        );
        assert!(in_payload(11) && in_payload(12));
        for state in [0, 8, 10, 13] {
            assert!(!in_payload(state), "{state}");
        }
    }

    /// A source read that comes up short stops the host at that chunk with
    /// nothing recorded for it; the game copies the rest itself, to the
    /// same end.
    #[test]
    fn a_short_host_read_leaves_the_rest_to_the_game() {
        let len = 10 * MIB as usize + 0x800 + 3;
        let (plain, plain_g, _) = load(len, false, None);
        let (direct, direct_g, _) = load(len, true, Some(0x800 + 4 * u64::from(MIB)));
        assert_eq!(direct.disk.0.lock().unwrap().slot, plain.disk.0.lock().unwrap().slot);
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!(direct.result, Some(true));
        // Four host chunks, then the game's own seven: 14 steps, with one
        // host read tried and refused.
        assert_eq!(direct.trace.len(), 14);
        assert_eq!(direct.disk.0.lock().unwrap().host_reads, 5);
        // The stop is named for whoever reports the load.
        let stop = last_stop().expect("the host stopped");
        assert!(stop.contains("0x400800") && stop.contains("bytes moved"), "{stop}");
    }

    /// Every priority the machine's tables hold (0 to 6) gets the host
    /// copy; one past them does not. Lab job 0073's main menu and shared
    /// map copies, which the host left to the game, ran above 4.
    #[test]
    fn the_host_copies_at_every_priority() {
        for kind in 0..=addr::TYPES {
            let (m, mut g) = Machine::new(3 * MIB as usize + 0x800 + 5);
            g.put_u32(addr::TYPE, kind).put_u32(addr::CHUNKS + 4 * kind, MIB);
            let files = m.disk.clone();
            let body = move |cx: Cx| -> EntryFuture {
                let files = files.clone();
                Box::pin(async move { advance(&cx, &files, None).map(|n| Ret::new(n, 0)) })
            };
            let run = testing::run(&body, g, Regs::default(), |_, _| panic!("no guest call"));
            let want = if kind < addr::TYPES { 3 } else { 0 };
            assert_eq!(run.result, Ok(Ret::new(want, 0)), "priority {kind}");
        }
    }

    /// Outside the payload, cancelled, or with the buffer not yet at the
    /// chunk size, the host copies nothing.
    #[test]
    fn the_host_copies_only_a_payload_at_state_11() {
        for (at, v) in [(addr::STATE, 12), (addr::CANCEL, 1), (addr::BUFFER, 0), (addr::BUFFER_LEN, MIB / 2)] {
            let (m, mut g) = Machine::new(3 * MIB as usize);
            g.put_u32(at, v);
            let before = globals(&g);
            let files = m.disk.clone();
            let body = move |cx: Cx| -> EntryFuture {
                let files = files.clone();
                Box::pin(async move { advance(&cx, &files, None).map(|n| Ret::new(n, 0)) })
            };
            let run = testing::run(&body, g, Regs::default(), |_, _| panic!("no guest call"));
            assert_eq!(run.result, Ok(Ret::new(0, 0)), "{at:#x} = {v}");
            assert_eq!(globals(&run.guest), before);
            assert_eq!(m.disk.0.lock().unwrap().host_reads, 0);
        }
    }
}
