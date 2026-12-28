//! Retail's own code reading a map: is the file one the original takes?
//!
//! [`Loader::load`] puts a map file through the functions the original puts
//! one through, on memory with the original's addresses and the room it has:
//!
//! | Retail | What it is asked |
//! |---|---|
//! | `0x122870` | the header: its signatures, size, type, name and version |
//! | `0x12130` | the build string |
//! | `0x123110` | the sum of the file, which the copy to the cache checks |
//! | `0x1228f0` | the tags into the tag arena, and what it publishes of them |
//! | `0x122b40` | each structure BSP into its place |
//! | `0x122c10` | each tag by its datum and group, through the group table |
//!
//! The clock, the cache slot, the page protection and the read of the file
//! are answered here ([`Loader::answer`]). What runs after the load is not:
//! the game's own use of each tag, the drawing and the sound.

use ir::IrInsn;
use ir::interp::{Cpu, FlatMemory, MemFault, Memory};

use crate::code::{Assembled, Code, Original, run_until};
use crate::image::Image;

const HEADER_CHECK: u32 = 0x0012_2870;
const BUILD_CHECK: u32 = 0x0001_2130;
const SUM: u32 = 0x0012_3110;
const TAGS_LOAD: u32 = 0x0012_28f0;
const BSP_LOAD: u32 = 0x0012_2b40;
const TAG_GET: u32 = 0x0012_2c10;
/// What the search of the group table compares with. It is only ever handed
/// on as an address, so it is decoded here by itself.
const COMPARE: std::ops::Range<u32> = 0x0012_2cf0..0x0012_2cff;

/// The kernel's clock, whose answer the header check does not use.
const CLOCK: u32 = 0x0033_03f3;
/// The cache slot the map was copied to.
const SLOT: u32 = 0x0021_4a60;
const SLOT_RELEASE: u32 = 0x0021_3890;
const PROTECT: u32 = 0x002d_15da;
/// Bytes of the slot's file to memory.
const READ: u32 = 0x0012_2d60;

/// The first slot's copy of its map's header.
const SLOT_HEADER: u32 = 0x0055_7c94;
/// Which arena is in use, then the low and high ends and the two cursors.
const ARENA_STATE: [(u32, u32); 5] = [
    (0x004e_6420, 0),
    (0x004e_6424, ARENA_LOW),
    (0x004e_6428, ARENA_HIGH),
    (0x004e_642c, ARENA_LOW),
    (0x004e_6440, ARENA_HIGH),
];
/// The arena of tag memory in the console's own 64 MB
/// (docs/formats/map/map-format.md, "The tag arena").
const ARENA_LOW: u32 = 0x0006_1000;
const ARENA_HIGH: u32 = 0x0314_5000;
/// It is read and written where the console has all its memory again.
const WINDOW: u32 = 0x8000_0000;

/// What the loader publishes.
const INDEX: u32 = 0x0054_7f00;
const ENTRIES: u32 = 0x004e_3b44;
const SCENARIO: u32 = 0x004e_0350;
const GLOBALS: u32 = 0x004e_034c;

const HEADER_BYTES: usize = 0x800;
/// The size of all but the first of the original's copies of a map.
const CHUNK_BYTES: usize = 0x10_0000;
const CHUNK: u32 = 0x0100_0000;
const STACK_TOP: u32 = CHUNK + CHUNK_BYTES as u32 + 0x1_0000;
/// Where a call returns to: no code is there.
const DONE: u32 = 0xffff_fff0;
const STEPS: u64 = 20_000_000;

const EAX: usize = 0;
const ECX: usize = 1;
const EDX: usize = 2;
const EBX: usize = 3;
const ESP: usize = 4;
const ESI: usize = 6;

const NONE: u32 = u32::MAX;
const SBSP: u32 = u32::from_be_bytes(*b"sbsp");
const LTMP: u32 = u32::from_be_bytes(*b"ltmp");

/// The image and its stack, and the tag arena.
struct Ram {
    low: FlatMemory,
    arena: FlatMemory,
}

impl Ram {
    fn of(&mut self, addr: u32) -> &mut FlatMemory {
        if addr >= WINDOW { &mut self.arena } else { &mut self.low }
    }

    fn word(&mut self, addr: u32) -> Result<u32, String> {
        self.of(addr).read_u32(addr).ok_or_else(|| format!("nothing is at {addr:#010x}"))
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) -> Result<(), String> {
        let fits = self.of(addr).load(addr, bytes);
        fits.then_some(()).ok_or_else(|| format!("{} bytes do not fit at {addr:#010x}", bytes.len()))
    }

    fn bytes(&mut self, from: u32, to: u32) -> Result<&[u8], String> {
        let base = self.of(from).base;
        let at = |a: u32| a.checked_sub(base).map(|a| a as usize);
        let range = at(from).zip(at(to)).map(|(a, b)| a..b);
        range
            .and_then(|r| self.of(from).bytes.get(r))
            .ok_or_else(|| format!("{from:#010x}..{to:#010x} is not in memory"))
    }
}

impl Memory for Ram {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.of(addr).read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        self.of(addr).write(addr, data)
    }
}

struct Retail {
    original: Original,
    compare: Assembled,
}

impl Code for Retail {
    fn insn(&mut self, pc: u32) -> Option<&IrInsn> {
        if COMPARE.contains(&pc) { self.compare.insn(pc) } else { self.original.insn(pc) }
    }
}

/// A map the original's loader took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// The tags it finds by datum and group.
    pub tags: u32,
    /// The slots of the index with no tag.
    pub empty: u32,
    /// The datums of the tags with no metadata in the file.
    pub without_data: Vec<u32>,
    pub groups: u32,
    pub bsps: u32,
    /// The arena the map took, and all there is.
    pub memory: u32,
    pub room: u32,
}

/// The maps whose identities a level's header may name, in the header's
/// order.
pub const LEANS_ON: [&str; 3] = ["mainmenu", "shared", "single_player_shared"];

/// Whether `file` names the [`LEANS_ON`] maps whose headers are `others`, as
/// the original asks when it copies a level to its cache. That is a stretch
/// of the copy (`0x21438b` to `0x2143d1`) and no function, so it is read here
/// and not run.
pub fn names_its_maps(file: &[u8], others: [&[u8]; 3]) -> Result<(), String> {
    for (n, (name, other)) in LEANS_ON.into_iter().zip(others).enumerate() {
        let (named, own) = (file.get(0x180 + n * 8..0x188 + n * 8), other.get(0x178..0x180));
        if file.get(0x174 + n).is_some_and(|b| *b != 0) && (named.is_none() || named != own) {
            return Err(format!("it was made for another {name}: {named:02x?}, and that is {own:02x?}"));
        }
    }
    Ok(())
}

pub struct Loader {
    image: &'static Image,
    code: Retail,
    ram: Ram,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn name(group: u32) -> String {
    group.to_be_bytes().iter().map(|b| if b.is_ascii_graphic() { char::from(*b) } else { '_' }).collect()
}

impl Loader {
    pub fn new(image: &'static Image) -> Loader {
        let bytes = &image.ram.bytes[COMPARE.start as usize..COMPARE.end as usize];
        Loader {
            image,
            code: Retail { original: image.original(), compare: Assembled::new(COMPARE.start, bytes) },
            ram: Self::memory(image),
        }
    }

    /// Where the last map taken lies in the console's memory, and all that is
    /// there: its tags, and the last structure whose data is in its file.
    pub fn level(&self) -> (u32, &[u8]) {
        (self.ram.arena.base, &self.ram.arena.bytes)
    }

    /// The memory of a console with no map in it.
    fn memory(image: &Image) -> Ram {
        Ram {
            low: image.fixture_ram(CHUNK..STACK_TOP),
            arena: FlatMemory::new(WINDOW | ARENA_LOW, (ARENA_HIGH - ARENA_LOW) as usize),
        }
    }

    /// Loads `file`, all the bytes of a map. An error says which of the
    /// original's checks refused it, or what it went wrong at.
    pub fn load(&mut self, file: &[u8]) -> Result<Loaded, String> {
        self.ram = Self::memory(self.image);
        for (at, value) in ARENA_STATE {
            self.ram.put(at, &value.to_le_bytes())?;
        }
        let header = file.get(..HEADER_BYTES).ok_or("the file is shorter than a map's header")?;
        self.ram.put(SLOT_HEADER, header)?;
        if !self.says_yes(HEADER_CHECK, &[(ESI, SLOT_HEADER)], &[], file)? {
            return Err(format!("the header check ({HEADER_CHECK:#x}) refuses it"));
        }
        if !self.says_yes(BUILD_CHECK, &[], &[SLOT_HEADER + 0x120], file)? {
            return Err(format!("the build string ({BUILD_CHECK:#x}) is not one it knows"));
        }
        self.sum(file)?;
        if !self.says_yes(TAGS_LOAD, &[], &[], file)? {
            return Err(format!("the tag loader ({TAGS_LOAD:#x}) refuses it"));
        }
        self.published(header, file)
    }

    /// The sum of what follows the header, a copy at a time, against the
    /// header's own.
    fn sum(&mut self, file: &[u8]) -> Result<(), String> {
        let mut sum = 0;
        for chunk in file[HEADER_BYTES..].chunks(CHUNK_BYTES) {
            self.ram.put(CHUNK, chunk)?;
            sum ^= self.call(SUM, &[], &[CHUNK, chunk.len() as u32], file)?;
        }
        let said = word(file, 0x2d0);
        if sum != said {
            return Err(format!("the sum ({SUM:#x}) is {sum:#010x}, and the header says {said:#010x}"));
        }
        Ok(())
    }

    fn published(&mut self, header: &[u8], file: &[u8]) -> Result<Loaded, String> {
        let (index, entries) = (self.ram.word(INDEX)?, self.ram.word(ENTRIES)?);
        let (metadata, memory) = (word(header, 0x18), word(header, 0x1c));
        let base = WINDOW | ARENA_LOW;
        let end = base + memory;
        let within = |what: &str, at: u32| {
            let holds = (base..end).contains(&at);
            holds
                .then_some(at)
                .ok_or_else(|| format!("{what} is at {at:#010x}, outside the map's {base:#010x}..{end:#010x}"))
        };
        within("the tag index", index)?;
        let scenario = self.ram.word(SCENARIO)?;
        within("the scenario", scenario)?;
        let globals = self.ram.word(GLOBALS)?;
        within("the globals", globals)?;

        let mut loaded = Loaded {
            tags: 0,
            empty: 0,
            without_data: Vec::new(),
            groups: self.ram.word(index + 4)?,
            bsps: 0,
            memory,
            room: ARENA_HIGH - ARENA_LOW,
        };
        let count = self.ram.word(index + 0x18)?;
        for slot in 0..count {
            let at = entries + slot * 16;
            let [group, datum, address] = [self.ram.word(at)?, self.ram.word(at + 4)?, self.ram.word(at + 8)?];
            if datum == NONE {
                loaded.empty += 1;
                continue;
            }
            let who = format!("{}:{datum:08x}", name(group));
            // The original has them once a structure is loaded, below.
            if [SBSP, LTMP].contains(&group) {
                continue;
            }
            let got = self.call(TAG_GET, &[(ECX, datum), (EBX, group)], &[], file)?;
            if got != address {
                return Err(format!(
                    "{who}: the lookup ({TAG_GET:#x}) answers {got:#010x}, and its entry says {address:#010x}"
                ));
            }
            loaded.tags += 1;
            if address == 0 {
                loaded.without_data.push(datum);
            } else {
                within(&who, address)?;
            }
        }

        let tags = self.ram.bytes(end - metadata, end)?.to_vec();
        let (structures, table) = (self.ram.word(scenario + 0x210)?, self.ram.word(scenario + 0x214)?);
        for n in 0..structures {
            let at = table + n * 0x44;
            // One whose structure is in another file.
            if self.ram.word(at)? == 0 {
                continue;
            }
            if !self.says_yes(BSP_LOAD, &[(EAX, at)], &[], file)? {
                return Err(format!("structure {n}: its loader ({BSP_LOAD:#x}) refuses it"));
            }
            if self.ram.bytes(end - metadata, end)? != tags {
                return Err(format!("structure {n} is read over the map's tags"));
            }
            for (group, datum) in [(SBSP, self.ram.word(at + 0x14)?), (LTMP, self.ram.word(at + 0x1c)?)] {
                if datum == NONE {
                    continue;
                }
                let who = format!("structure {n}'s {}:{datum:08x}", name(group));
                let got = self.call(TAG_GET, &[(ECX, datum), (EBX, group)], &[], file)?;
                within(&who, got)?;
                loaded.tags += 1;
            }
            loaded.bsps += 1;
        }
        Ok(loaded)
    }

    fn says_yes(&mut self, entry: u32, regs: &[(usize, u32)], args: &[u32], file: &[u8]) -> Result<bool, String> {
        Ok(self.call(entry, regs, args, file)? as u8 != 0)
    }

    /// Runs the function at `entry` to its return: EAX.
    fn call(&mut self, entry: u32, regs: &[(usize, u32)], args: &[u32], file: &[u8]) -> Result<u32, String> {
        let mut cpu = Cpu { eip: entry, ..Cpu::default() };
        for (reg, value) in regs {
            cpu.gpr[*reg] = *value;
        }
        let mut sp = STACK_TOP;
        for value in args.iter().rev().chain([&DONE]) {
            sp -= 4;
            self.ram.put(sp, &value.to_le_bytes())?;
        }
        cpu.gpr[ESP] = sp;
        let ours = [DONE, CLOCK, SLOT, SLOT_RELEASE, PROTECT, READ];
        loop {
            run_until(&mut self.code, &mut cpu, &mut self.ram, STEPS, |c| ours.contains(&c.eip))
                .map_err(|e| format!("{entry:#010x}: {e}"))?;
            if cpu.eip == DONE {
                return Ok(cpu.gpr[EAX]);
            }
            self.answer(&mut cpu, file)?;
        }
    }

    /// What stands for the console round the loader: each returns as its
    /// function does.
    fn answer(&mut self, cpu: &mut Cpu, file: &[u8]) -> Result<(), String> {
        let sp = cpu.gpr[ESP];
        let args = match cpu.eip {
            CLOCK => 4,
            PROTECT => 12,
            READ => {
                let from = self.ram.word(sp + 8)? as usize;
                let bytes = from.checked_add(cpu.gpr[ESI] as usize).and_then(|end| file.get(from..end));
                if let Some(bytes) = bytes {
                    let to = cpu.gpr[EDX];
                    self.ram.put(to, bytes).map_err(|e| format!("reading the file from {from:#x}: {e}"))?;
                }
                // A short read is a failed one.
                cpu.gpr[EAX] = bytes.is_some().into();
                8
            }
            // The first slot, and nothing for its release.
            _ => {
                cpu.gpr[EAX] = 0;
                0
            }
        };
        cpu.eip = self.ram.word(sp)?;
        cpu.gpr[ESP] = sp + 4 + args;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = WINDOW | ARENA_LOW;
    /// Where the invented map's parts are in the file; its tags end it.
    const INDEX_AT: usize = 0x800;
    const BSP_AT: usize = 0xa00;
    const TAGS_AT: usize = 0xc00;
    const TAGS: u32 = BASE + 0x400;
    const STRUCTURE: usize = TAGS_AT + 0x10 + 0x220;

    fn put(file: &mut [u8], at: usize, value: u32) {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn summed(mut file: Vec<u8>) -> Vec<u8> {
        let sum = file[HEADER_BYTES..].chunks_exact(4).fold(0, |s, w| s ^ word(w, 0));
        put(&mut file, 0x2d0, sum);
        file
    }

    /// Globals, a scenario and its one structure, with no sum.
    fn invented(image: &Image) -> Vec<u8> {
        let mut file = vec![0; 0x1000];
        put(&mut file, 0, u32::from_be_bytes(*b"head"));
        put(&mut file, 0x7fc, u32::from_be_bytes(*b"foot"));
        for (at, value) in [(4, 8), (8, 0x1000), (0x10, INDEX_AT as u32), (0x14, 0x200), (0x18, 0x400), (0x1c, 0x800)] {
            put(&mut file, at, value);
        }
        // The first build string of the image's own table.
        let build = image.ram.read_u32(0x0043_e86c).unwrap() as usize;
        let length = image.ram.bytes[build..].iter().position(|b| *b == 0).unwrap();
        file[0x120..0x120 + length].copy_from_slice(&image.ram.bytes[build..build + length]);
        file[0x140] = 1;
        file[0x198..0x198 + 8].copy_from_slice(b"invented");

        let index = [BASE + 0x20, 3, BASE + 0x44, 0xe175_0001, 0xe174_0000, 0, 4, u32::from_be_bytes(*b"tags")];
        for (n, value) in index.into_iter().enumerate() {
            put(&mut file, INDEX_AT + n * 4, value);
        }
        for (n, group) in [*b"matg", *b"sbsp", *b"scnr"].into_iter().enumerate() {
            let at = INDEX_AT + 0x20 + n * 12;
            for (k, value) in [u32::from_be_bytes(group), NONE, NONE].into_iter().enumerate() {
                put(&mut file, at + k * 4, value);
            }
        }
        let entries = [
            [u32::from_be_bytes(*b"matg"), 0xe174_0000, TAGS, 0x10],
            [u32::from_be_bytes(*b"scnr"), 0xe175_0001, TAGS + 0x10, 0x264],
            [NONE, NONE, 0, 0],
            [SBSP, 0xe177_0003, 0, 0],
        ];
        for (n, value) in entries.into_iter().flatten().enumerate() {
            put(&mut file, INDEX_AT + 0x44 + n * 4, value);
        }
        for (at, value) in [(0, 0x200), (4, BASE + 0x210), (0xc, SBSP)] {
            put(&mut file, BSP_AT + at, value);
        }
        file[TAGS_AT..TAGS_AT + 0x10].fill(1);
        put(&mut file, TAGS_AT + 0x10 + 0x210, 1);
        put(&mut file, TAGS_AT + 0x10 + 0x214, TAGS + 0x10 + 0x220);
        for (at, value) in [(0, BSP_AT as u32), (4, 0x200), (8, BASE + 0x200), (0x14, 0xe177_0003), (0x1c, NONE)] {
            put(&mut file, STRUCTURE + at, value);
        }
        file
    }

    #[test]
    fn retails_loader_takes_an_invented_map() {
        let Some(image) = Image::get() else { return };
        let mut loader = Loader::new(image);
        let loaded = loader.load(&summed(invented(image))).unwrap();
        let want =
            Loaded { tags: 3, empty: 1, without_data: Vec::new(), groups: 3, bsps: 1, memory: 0x800, room: 0x30e_4000 };
        assert_eq!(loaded, want);
        assert_eq!(loader.load(&summed(invented(image))), Ok(want), "a second map starts afresh");
    }

    #[test]
    fn a_level_names_the_maps_it_leans_on() {
        let other = |id: u8| {
            let mut header = vec![0; HEADER_BYTES];
            header[0x178..0x180].fill(id);
            header
        };
        let [menu, shared, campaign] = [1, 2, 3].map(other);
        let others = [&menu[..], &shared, &campaign];
        let mut level = vec![0; HEADER_BYTES];
        level[0x188..0x190].fill(9);
        assert_eq!(names_its_maps(&level, others), Ok(()), "it says it names none");
        level[0x175] = 1;
        assert!(names_its_maps(&level, others).unwrap_err().contains("another shared"));
        level[0x188..0x190].fill(2);
        assert_eq!(names_its_maps(&level, others), Ok(()));
    }

    #[test]
    fn it_says_which_check_refuses_a_map() {
        let Some(image) = Image::get() else { return };
        let mut loader = Loader::new(image);
        let mut refused = |change: &dyn Fn(&mut Vec<u8>), part: &str| {
            let mut file = invented(image);
            change(&mut file);
            let why = loader.load(&summed(file)).unwrap_err();
            assert!(why.contains(part), "{part}: {why}");
        };
        refused(&|f| put(f, 4, 9), "header check");
        refused(&|f| put(f, 8, 0x0500_0001), "header check");
        refused(&|f| f[0x120] = b'x', "build string");
        refused(&|f| put(f, 0x1c, 0x30e_5000), "tag loader");
        refused(&|f| put(f, INDEX_AT + 0x1c, 0), "tag loader");
        refused(&|f| f.truncate(0xe00), "tag loader");
        // A group the table lacks, and a structure in the tags' place.
        refused(&|f| put(f, INDEX_AT + 0x44, u32::from_be_bytes(*b"zzzz")), "zzzz:e1740000");
        refused(&|f| put(f, STRUCTURE + 8, BASE + 0x300), "read over the map's tags");

        let mut file = summed(invented(image));
        file[TAGS_AT] ^= 1;
        assert!(loader.load(&file).unwrap_err().contains("the sum"));
    }
}
