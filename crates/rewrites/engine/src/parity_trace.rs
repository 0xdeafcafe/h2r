//! The sim parity trace (docs/rewrites/sim-rewrite.md, "Verification
//! ladder", rung 2b): the whole machine's RAM at the entry and exit of
//! every Rust tick of a real run, as page deltas.
//!
//! `sim_bridge::parity` writes it from a running game
//! (`sim.parity.capture`); `tests/sim_parity.rs` reads it, runs the lifted
//! `GAME_TICK` from each entry state on the IR interpreter and compares
//! what it leaves with what the Rust tick left.
//!
//! What lies between one tick's exit and the next's entry (the input the
//! game read, the frame, sound, the tick rows outside the sim body) is the
//! entry record's delta, so the recorded input is in the trace as the
//! bytes it wrote.
//!
//! ```text
//! file    := "H2PT" | u32 VERSION | str map | str scenario | str name
//!          | u32 ram_len | u32 ticks_wanted | record*
//! str     := u32 len | bytes (UTF-8)
//! record  := u8 kind | body
//!   1 MAPS  := u32 n | n * (u32 virtual, u32 len, u32 physical, u8 perms)
//!   2 ENTRY := u32 tick | u32 frame_offset | 8 * u32 (eax ecx edx ebx esp ebp esi edi) | pages | section
//!   3 EXIT  := u32 tick | pages | section
//!   4 END   := u32 ticks
//! pages   := u32 n | n * (u32 page index | PAGE bytes)
//! section := u32 version | u32 len | len bytes
//! ```
//!
//! The section is the Rust-owned sound table's snapshot section (the bytes
//! of `Sounds::encode`, the world's sound store), whole at each entry and
//! exit: the trace's RAM does not hold the instance, loop and start pools
//! or the chooser's history, and the oracle's sound entries need them. A
//! length of 0 is no section.
//!
//! `frame_offset` is the sound frame clock's offset at the entry
//! (`sim_bridge::sim_sound::frame_clock::offset`): the ticks added to the
//! game's tick number for the sound tick (`entries::tick_of`). It is
//! wall-driven and in no RAM, so the oracle sets it before the tick.
//!
//! Integers are little-endian. An entry's pages are those that differ
//! from the last exit (from zero for the first); an exit's those that
//! differ from its entry. A `MAPS` record comes before the first entry and
//! again before any entry whose mappings changed.

use std::io::{self, Read, Write};
use std::sync::Arc;

pub const MAGIC: &[u8; 4] = b"H2PT";
pub const VERSION: u32 = 3;
/// Bytes per page.
pub const PAGE: usize = 4096;

const MAPS: u8 = 1;
const ENTRY: u8 = 2;
const EXIT: u8 = 3;
const END: u8 = 4;

/// What the trace is of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The map the game had loaded (`h2 agent`'s `at.map`).
    pub map: String,
    /// The scenario's name from the list (`scripts/sim-parity-scenarios.tsv`).
    pub scenario: String,
    /// The capture's file name, less `.h2pt`.
    pub name: String,
    /// Ticks the capture was asked for.
    pub ticks_wanted: u32,
}

/// One virtual range over physical RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mapping {
    pub virtual_start: u32,
    pub len: u32,
    pub physical_start: u32,
    /// Bit 0 read, bit 1 write, bit 2 execute (`runtime::guest::Permissions`).
    pub perms: u8,
}

impl Mapping {
    pub fn contains(&self, addr: u32) -> bool {
        addr.wrapping_sub(self.virtual_start) < self.len
    }
}

/// One page: its index into physical RAM and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub index: u32,
    pub bytes: Box<[u8]>,
}

/// The sound table's snapshot section: its version and bytes. No bytes is
/// no section (a trace of a run with no table).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundSection {
    pub version: u16,
    pub bytes: Vec<u8>,
}

/// One tick of the trace.
#[derive(Debug, Clone)]
pub struct Tick {
    /// The game-time record's tick count at entry.
    pub tick: u32,
    /// The sound frame clock's offset at entry, added to the game's tick
    /// number for the sound tick.
    pub frame_offset: u32,
    /// The registers the tick was entered with: eax ecx edx ebx esp ebp esi
    /// edi (`esp` at the return address).
    pub regs: [u32; 8],
    pub mappings: Arc<[Mapping]>,
    /// What changed since the last exit: the state the tick started from.
    pub entry: Vec<Page>,
    /// What the Rust tick changed.
    pub exit: Vec<Page>,
    /// The sound table at entry.
    pub sound_entry: SoundSection,
    /// The sound table the Rust tick left.
    pub sound_exit: SoundSection,
}

/// A whole trace, read.
#[derive(Debug, Clone)]
pub struct Trace {
    pub header: Header,
    pub ram_len: u32,
    pub ticks: Vec<Tick>,
    /// The file ended with its `END` record. A capture cut short (the game
    /// quit) keeps the ticks that have both an entry and an exit.
    pub complete: bool,
}

/// Why a trace does not read.
#[derive(Debug)]
pub enum TraceError {
    Io(io::Error),
    Magic,
    Version(u32),
    /// A record kind this version does not write, at this byte offset.
    Kind(u8, u64),
    /// An exit with no entry before it, or an entry with no mappings.
    Order(&'static str),
    /// A page index past the RAM.
    Page(u32),
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TraceError::Io(e) => write!(f, "{e}"),
            TraceError::Magic => f.write_str("not a sim parity trace (no H2PT magic)"),
            TraceError::Version(v) => write!(f, "trace version {v}, this build reads {VERSION}"),
            TraceError::Kind(k, at) => write!(f, "unknown record kind {k} at byte {at}"),
            TraceError::Order(why) => f.write_str(why),
            TraceError::Page(i) => write!(f, "page {i} is past the RAM"),
        }
    }
}

impl std::error::Error for TraceError {}

impl From<io::Error> for TraceError {
    fn from(e: io::Error) -> Self {
        TraceError::Io(e)
    }
}

fn put_u32(out: &mut impl Write, v: u32) -> io::Result<()> {
    out.write_all(&v.to_le_bytes())
}

fn put_section(out: &mut impl Write, s: &SoundSection) -> io::Result<()> {
    put_u32(out, u32::from(s.version))?;
    put_u32(out, s.bytes.len() as u32)?;
    out.write_all(&s.bytes)
}

fn put_str(out: &mut impl Write, s: &str) -> io::Result<()> {
    put_u32(out, s.len() as u32)?;
    out.write_all(s.as_bytes())
}

/// Writes a trace as the ticks run. The caller hands it the machine's
/// physical RAM and mappings at each tick's entry and exit.
pub struct Recorder<W: Write> {
    out: W,
    /// RAM as the trace has it so far.
    last: Vec<u8>,
    mappings: Option<Vec<Mapping>>,
    ticks: u32,
    open: bool,
    bytes: u64,
}

impl<W: Write> Recorder<W> {
    /// Writes the header. `ram_len` is the physical RAM's size, a multiple
    /// of [`PAGE`].
    pub fn new(mut out: W, header: &Header, ram_len: usize) -> io::Result<Self> {
        assert_eq!(ram_len % PAGE, 0, "RAM is whole pages");
        out.write_all(MAGIC)?;
        put_u32(&mut out, VERSION)?;
        put_str(&mut out, &header.map)?;
        put_str(&mut out, &header.scenario)?;
        put_str(&mut out, &header.name)?;
        put_u32(&mut out, ram_len as u32)?;
        put_u32(&mut out, header.ticks_wanted)?;
        Ok(Recorder { out, last: vec![0; ram_len], mappings: None, ticks: 0, open: false, bytes: 0 })
    }

    /// Ticks with both an entry and an exit.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Page bytes written so far.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    fn pages(&mut self, ram: &[u8]) -> io::Result<()> {
        if ram.len() != self.last.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the RAM changed size"));
        }
        let changed: Vec<usize> = (0..ram.len() / PAGE)
            .filter(|&i| ram[i * PAGE..(i + 1) * PAGE] != self.last[i * PAGE..(i + 1) * PAGE])
            .collect();
        put_u32(&mut self.out, changed.len() as u32)?;
        for i in changed {
            let page = &ram[i * PAGE..(i + 1) * PAGE];
            put_u32(&mut self.out, i as u32)?;
            self.out.write_all(page)?;
            self.last[i * PAGE..(i + 1) * PAGE].copy_from_slice(page);
            self.bytes += PAGE as u64;
        }
        Ok(())
    }

    /// A tick starts: `tick` is the game-time count, `frame_offset` the sound
    /// frame clock's, `regs` the entry's.
    pub fn entry(&mut self, ram: &[u8], mappings: &[Mapping], tick: u32, frame_offset: u32, regs: [u32; 8], sound: &SoundSection) -> io::Result<()> {
        if self.open {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a tick entry with the last tick still open"));
        }
        if self.mappings.as_deref() != Some(mappings) {
            self.out.write_all(&[MAPS])?;
            put_u32(&mut self.out, mappings.len() as u32)?;
            for m in mappings {
                for v in [m.virtual_start, m.len, m.physical_start] {
                    put_u32(&mut self.out, v)?;
                }
                self.out.write_all(&[m.perms])?;
            }
            self.mappings = Some(mappings.to_vec());
        }
        self.out.write_all(&[ENTRY])?;
        put_u32(&mut self.out, tick)?;
        put_u32(&mut self.out, frame_offset)?;
        for r in regs {
            put_u32(&mut self.out, r)?;
        }
        self.pages(ram)?;
        put_section(&mut self.out, sound)?;
        self.open = true;
        Ok(())
    }

    /// The tick that [`Self::entry`] opened ends.
    pub fn exit(&mut self, ram: &[u8], tick: u32, sound: &SoundSection) -> io::Result<()> {
        if !self.open {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a tick exit with no entry"));
        }
        self.out.write_all(&[EXIT])?;
        put_u32(&mut self.out, tick)?;
        self.pages(ram)?;
        put_section(&mut self.out, sound)?;
        self.open = false;
        self.ticks += 1;
        Ok(())
    }

    /// Writes `END` and hands the writer back.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[END])?;
        put_u32(&mut self.out, self.ticks)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

struct Input<R> {
    r: R,
    at: u64,
}

impl<R: Read> Input<R> {
    fn bytes(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut b = vec![0; n];
        self.r.read_exact(&mut b)?;
        self.at += n as u64;
        Ok(b)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn u32(&mut self) -> io::Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn str(&mut self) -> io::Result<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(&self.bytes(n)?).into_owned())
    }
    fn section(&mut self) -> io::Result<SoundSection> {
        let version = self.u32()?;
        let len = self.u32()? as usize;
        let version = u16::try_from(version).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a section version past 16 bits"))?;
        Ok(SoundSection { version, bytes: self.bytes(len)? })
    }
    fn pages(&mut self, ram_len: u32) -> Result<Vec<Page>, TraceError> {
        let n = self.u32()?;
        let mut pages = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let index = self.u32()?;
            if (index as u64 + 1) * PAGE as u64 > ram_len as u64 {
                return Err(TraceError::Page(index));
            }
            pages.push(Page { index, bytes: self.bytes(PAGE)?.into_boxed_slice() });
        }
        Ok(pages)
    }
}

/// Reads a trace. A file cut short ends at the last whole tick.
pub fn read(r: impl Read) -> Result<Trace, TraceError> {
    let mut i = Input { r, at: 0 };
    if i.bytes(4)? != MAGIC {
        return Err(TraceError::Magic);
    }
    let version = i.u32()?;
    if version != VERSION {
        return Err(TraceError::Version(version));
    }
    let header = Header { map: i.str()?, scenario: i.str()?, name: i.str()?, ticks_wanted: 0 };
    let ram_len = i.u32()?;
    let header = Header { ticks_wanted: i.u32()?, ..header };
    let mut ticks = Vec::new();
    let mut mappings: Option<Arc<[Mapping]>> = None;
    let mut open: Option<(u32, u32, [u32; 8], Vec<Page>, SoundSection)> = None;
    let cut = |e: &TraceError| matches!(e, TraceError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof);
    loop {
        let at = i.at;
        let kind = match i.u8() {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        let record = (|| -> Result<bool, TraceError> {
            match kind {
                MAPS => {
                    let n = i.u32()?;
                    let mut m = Vec::with_capacity(n as usize);
                    for _ in 0..n {
                        let (virtual_start, len, physical_start) = (i.u32()?, i.u32()?, i.u32()?);
                        m.push(Mapping { virtual_start, len, physical_start, perms: i.u8()? });
                    }
                    m.sort_by_key(|m| m.virtual_start);
                    mappings = Some(m.into());
                }
                ENTRY => {
                    if open.is_some() {
                        return Err(TraceError::Order("an entry with the last tick still open"));
                    }
                    let tick = i.u32()?;
                    let frame_offset = i.u32()?;
                    let mut regs = [0; 8];
                    for r in &mut regs {
                        *r = i.u32()?;
                    }
                    let pages = i.pages(ram_len)?;
                    open = Some((tick, frame_offset, regs, pages, i.section()?));
                }
                EXIT => {
                    let _tick = i.u32()?;
                    let exit = i.pages(ram_len)?;
                    let sound_exit = i.section()?;
                    let (tick, frame_offset, regs, entry, sound_entry) = open.take().ok_or(TraceError::Order("an exit with no entry"))?;
                    let mappings = mappings.clone().ok_or(TraceError::Order("a tick before any mappings"))?;
                    ticks.push(Tick { tick, frame_offset, regs, mappings, entry, exit, sound_entry, sound_exit });
                }
                END => {
                    let _ = i.u32()?;
                    return Ok(true);
                }
                k => return Err(TraceError::Kind(k, at)),
            }
            Ok(false)
        })();
        match record {
            Ok(true) => return Ok(Trace { header, ram_len, ticks, complete: true }),
            Ok(false) => {}
            Err(e) if cut(&e) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(Trace { header, ram_len, ticks, complete: false })
}

impl Trace {
    /// Walks the ticks in order: `f` gets each tick, the RAM it started
    /// from, and returns whether to go on. The RAM then takes the tick's
    /// exit pages.
    pub fn replay(&self, mut f: impl FnMut(usize, &Tick, &[u8]) -> bool) {
        let mut ram = vec![0u8; self.ram_len as usize];
        let apply = |ram: &mut [u8], pages: &[Page]| {
            for p in pages {
                let at = p.index as usize * PAGE;
                ram[at..at + PAGE].copy_from_slice(&p.bytes);
            }
        };
        for (n, t) in self.ticks.iter().enumerate() {
            apply(&mut ram, &t.entry);
            if !f(n, t, &ram) {
                return;
            }
            apply(&mut ram, &t.exit);
        }
    }
}

impl Tick {
    /// The page the Rust tick left at `index`, if it changed it.
    pub fn exit_page(&self, index: u32) -> Option<&Page> {
        self.exit.binary_search_by_key(&index, |p| p.index).ok().map(|i| &self.exit[i])
    }

    /// The physical address `addr` maps to, with its mapping.
    pub fn translate(&self, addr: u32) -> Option<(u32, Mapping)> {
        translate(&self.mappings, addr)
    }
}

/// `addr` through `mappings` (sorted by virtual start).
pub fn translate(mappings: &[Mapping], addr: u32) -> Option<(u32, Mapping)> {
    let i = mappings.partition_point(|m| m.virtual_start <= addr).checked_sub(1)?;
    let m = mappings[i];
    m.contains(addr).then(|| (m.physical_start + (addr - m.virtual_start), m))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM: usize = 4 * PAGE;

    fn section(version: u16, bytes: &[u8]) -> SoundSection {
        SoundSection { version, bytes: bytes.to_vec() }
    }

    fn maps() -> Vec<Mapping> {
        vec![Mapping { virtual_start: 0x1_0000, len: RAM as u32, physical_start: 0, perms: 3 }]
    }

    #[test]
    fn a_trace_reads_back_as_entry_and_exit_deltas() {
        let header = Header { map: "lockout".into(), scenario: "walk".into(), name: "walk-1".into(), ticks_wanted: 2 };
        let mut r = Recorder::new(Vec::new(), &header, RAM).unwrap();
        let mut ram = vec![0u8; RAM];
        ram[5] = 1;
        r.entry(&ram, &maps(), 10, 154, [1, 2, 3, 4, 0x1_0ffc, 6, 7, 8], &section(1, b"in")).unwrap();
        ram[PAGE * 2 + 9] = 7;
        r.exit(&ram, 11, &section(1, b"out")).unwrap();
        // Between ticks only page 3 changes; the tick changes page 0.
        ram[PAGE * 3] = 4;
        r.entry(&ram, &maps(), 11, 0, [0; 8], &SoundSection::default()).unwrap();
        ram[0] = 9;
        r.exit(&ram, 12, &SoundSection::default()).unwrap();
        assert_eq!(r.ticks(), 2);
        let bytes = r.finish().unwrap();
        let t = read(&bytes[..]).unwrap();
        assert!(t.complete);
        assert_eq!(t.header, header);
        assert_eq!(t.ticks.len(), 2);
        let pages = |p: &[Page]| p.iter().map(|p| p.index).collect::<Vec<_>>();
        assert_eq!((pages(&t.ticks[0].entry), pages(&t.ticks[0].exit)), (vec![0], vec![2]));
        assert_eq!((pages(&t.ticks[1].entry), pages(&t.ticks[1].exit)), (vec![3], vec![0]));
        assert_eq!(t.ticks[0].regs[4], 0x1_0ffc);
        assert_eq!((t.ticks[0].frame_offset, t.ticks[1].frame_offset), (154, 0));
        assert_eq!((t.ticks[0].sound_entry.clone(), t.ticks[0].sound_exit.clone()), (section(1, b"in"), section(1, b"out")));
        assert_eq!(t.ticks[1].sound_entry, SoundSection::default());
        let mut seen = Vec::new();
        t.replay(|n, tick, ram| {
            seen.push((n, tick.tick, ram[5], ram[PAGE * 2 + 9], ram[PAGE * 3], ram[0]));
            true
        });
        assert_eq!(seen, [(0, 10, 1, 0, 0, 0), (1, 11, 1, 7, 4, 0)]);
        assert_eq!(t.ticks[1].exit_page(0).map(|p| p.bytes[0]), Some(9));
    }

    #[test]
    fn a_trace_cut_short_keeps_its_whole_ticks_and_a_bad_one_is_named() {
        let header = Header::default();
        let mut r = Recorder::new(Vec::new(), &header, RAM).unwrap();
        let ram = vec![1u8; RAM];
        r.entry(&ram, &maps(), 1, 0, [0; 8], &SoundSection::default()).unwrap();
        r.exit(&ram, 2, &SoundSection::default()).unwrap();
        r.entry(&ram, &maps(), 2, 0, [0; 8], &SoundSection::default()).unwrap();
        let bytes = r.out.clone();
        let t = read(&bytes[..]).unwrap();
        assert!(!t.complete);
        assert_eq!(t.ticks.len(), 1);
        assert!(matches!(read(&b"H2PX"[..]), Err(TraceError::Magic)));
        let mut v = bytes.clone();
        v[4] = 9;
        assert!(matches!(read(&v[..]), Err(TraceError::Version(9))));
    }

    #[test]
    fn addresses_translate_through_the_mappings() {
        let m = vec![
            Mapping { virtual_start: 0x1000, len: 0x2000, physical_start: 0x8000, perms: 3 },
            Mapping { virtual_start: 0x8000_0000, len: 0x1000, physical_start: 0, perms: 1 },
        ];
        assert_eq!(translate(&m, 0x1004).map(|t| t.0), Some(0x8004));
        assert_eq!(translate(&m, 0x3000), None);
        assert_eq!(translate(&m, 0x8000_0010).map(|t| t.0), Some(0x10));
        assert_eq!(translate(&m, 0x10), None);
    }
}
