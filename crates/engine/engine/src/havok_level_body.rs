//! The level body `0x001c2910`, in Rust (docs/engine/engine/world-teardown.md,
//! "Physics rebuild `0x1c2690`" step 5 and lane T8). The physics rebuild
//! calls it once, at `[0x47f058]` = 1, to give the world its level: the
//! body that stands for the active BSP's collision, and the level's
//! bounding-volume shape.
//!
//! The entry is a stage machine over guest memory, in the shape of
//! [`crate::havok_bracket::Bracket`]: [`LevelBody::advance`] takes the `eax`
//! of the call it last asked for (0 for the first) and returns the next
//! call or [`LevelNext::Done`]. What it leaves outside its callouts is
//! retail's memory, byte for byte.
//!
//! In retail's order (`h2 disasm 0x1c2910 60`, `0x1c3b70 140`,
//! `0x1edc10 80`, `0x1e95d0 40`, `0x1e9650 40`):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | `0x1e95d0(0x4558f0)`: the open profile section ends (`0x1e9650`); the name is copied to `[0x4f561a]` (`0x3203e0`), the section opens, and the profiler's start hook runs | [`Stage::End`], [`Stage::Copied`], [`Callee::Strcpy`], [`Callee::Hook`] |
//! | 2 | `[0x47f05a]` clear: `0x1edc10` | [`Stage::Scan`] |
//! | 3 | `0x1c3b70` | [`Stage::Body`] to [`Stage::Free`] |
//! | 4 | `[[0x4e0348] + 0x204]` above 0: the level's shape `0x2df760` over a collection (`0x455598`) into `[0x4f55b0]` | [`Stage::BodyDone`] to [`Stage::ColShaped`] |
//! | 5 | `0x1e9650`: the section closes (the tail jump) | [`Stage::End`] with `begin` false |
//!
//! `0x1edc10` (not a collision builder: it indexes object records) clears
//! the 2000-word table `[[0x51e9cc]]` to -1, then walks the object pool
//! `[0x4e0300]`'s used entries. An entry whose word `+4` is not -1, whose
//! type byte `+3` is 6 (`1 << type` has bit 6) and whose flag byte `+2` has
//! bit 4 clear belongs to an object; the object's word `+0x1a` indexes the
//! records (`0x5c` bytes at `[[0x4e0350] + 0x54]`); a record that `0xd5910`
//! accepts and whose word `+0x58` is above 0 puts the entry's handle in the
//! table at that word less one. The table's end is not checked, as
//! retail's.
//!
//! `0x1c3b70` makes the body: a shape set (`0x1eed40`, into a `0x30` byte
//! block), the wrapper `0x1c3b20` (the shape `0x2df760` over `[bsp + 0x1e4]`,
//! vtable `0x456160`, `[0x51e9d4]` = it, marker `0xcabcabb0`), with a `0x10`
//! byte holder (`0x455540`) when `[0x47f06d]` is set, the construction
//! record (`0x311340` into the frame), the body (`0x311ba0`, `0xa0` bytes)
//! into `[0x47f048]`, `0x1cf2b0(-1)`, three reference drops and the free of
//! the record's array when its word `+0x14` is not negative.
//!
//! The shape constructors `0x1eed40`, `0x2df760`, the body constructor
//! `0x311ba0` with `0x311340` and `0x1cf2b0`, the profiler's string copy
//! and hooks, the allocator's virtuals and `0xd5910` are callouts
//! ([`Callee`]).
//!
//! `tests/sim_havok_differential.rs::havok_level_body_matches_lifted` runs
//! the lifted `0x1c2910` with those callouts stubbed and logged beside the
//! model.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::mem::{ALLOC_SLOT, FREE_SLOT};

/// The entry.
pub const ENTRY: u32 = 0x001c_2910;
/// The profile section's name.
const SECTION: u32 = 0x0045_58f0;

/// Halo's allocator object `[0x480118]`: slot 4 (`+0x10`) allocates
/// (`size`, `tag`, callee pops), slot 5 (`+0x14`) frees (`ptr`, `size`, `tag`).
const ALLOCATOR: u32 = sim_havok::layout::MEMORY_SYSTEM;
/// The active BSP's collision header pointer: `+0x1e4` the wrapper's count,
/// `+0x204` and `+0x208` the level shape's.
const BSP: u32 = 0x004e_0348;
const BSP_WRAP_COUNT: u32 = 0x1e4;
const BSP_LEVEL_COUNT: u32 = 0x204;
const BSP_LEVEL_DATA: u32 = 0x208;
/// The object pool header pointer: `+0x24` entry size, `+0x38` capacity,
/// `+0x44` data, `+0x48` the used-entry bit array.
const OBJECTS: u32 = 0x004e_0300;
/// The object records header pointer: `+0x54` the records (`0x5c` bytes).
const RECORDS: u32 = 0x004e_0350;
/// The table of handles `0x1edc10` fills: a pointer to 2000 words.
const TABLE: u32 = 0x0051_e9cc;
const TABLE_WORDS: u32 = 2000;
/// `0x1edc10` runs only while this byte is clear.
const SKIP_SCAN: u32 = 0x0047_f05a;
/// Selects the holder around the wrapper.
const HOLDER_ON: u32 = 0x0047_f06d;
/// The wrapper's global `0x1c3b20` sets, the body's and the level shape's.
const WRAPPER: u32 = 0x0051_e9d4;
const BODY: u32 = 0x0047_f048;
const LEVEL_SHAPE: u32 = 0x004f_55b0;
/// The marker the wrapper and the holder carry at `+8`.
const MARKER: u32 = 0xcabc_abb0;

/// The profiler's globals (`0x1e95d0`, `0x1e9650`).
const P_DISABLED: u32 = 0x004f_5618;
const P_OPEN: u32 = 0x004f_5619;
const P_NAME: u32 = 0x004f_561a;
const P_NAME_BYTES: u32 = 0x100;
/// The two hook pairs: (start hook, end hook, the argument both are given).
const P_HOOK_A: (u32, u32, u32) = (0x004f_5608, 0x004f_5610, 0x004f_5614);
const P_HOOK_B: (u32, u32, u32) = (0x004f_55f8, 0x004f_5600, 0x004f_5604);
const P_BYTE: u32 = 0x004f_5719;
const P_WORD: u32 = 0x004f_571c;
const P_WORD2: u32 = 0x004f_5720;

/// The bytes of guest stack the machine's locals take: the shape set's
/// result at `+0`, the construction record at [`RECORD`].
pub const FRAME: u32 = 0xe0;
/// The construction record `0x311340` fills (`movaps` stores: `block` must
/// be 16-aligned): `+0` set to 1 here, `+4` the shape or the holder, `+0xb4`
/// a byte set to 7, `+0xc` an array's data and `+0x14` its capacity word
/// (the sign bit marks borrowed storage).
pub const RECORD: u32 = 0x10;
const R_FIRST: u32 = 0x0;
const R_SHAPE: u32 = 0x4;
const R_DATA: u32 = 0xc;
const R_CAPACITY: u32 = 0x14;
const R_BYTE: u32 = 0xb4;

/// Every guest function the machine calls, in [`CALLEES`]' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// The allocator's slot 4: `ecx` the allocator, `(size, tag)`, callee pops 8, `eax` the block.
    Alloc,
    /// The allocator's slot 5: `ecx` the allocator, `(ptr, size, tag)`, callee pops 12.
    Free,
    /// `0x3203e0`: cdecl `(dst, src, 0x100)`, the name copy.
    Strcpy,
    /// A profiler hook: stdcall `(name, its argument)`, callee pops 8.
    Hook,
    /// `0x279740`: cdecl `(object)`, `al` set for an object that is not freed.
    Release,
    /// An object's destructor `vt[0]`: `ecx` the object, `(1)`, callee pops 4.
    Dtor,
    /// `0x1eed40`: `eax` the block, no stack arguments, `eax` the shape set.
    ShapeSet,
    /// `0x2df760`: `ecx` the block, `(shape or collection, count)`, callee pops 8.
    ShapeCtor,
    /// `0x311340`: `ecx` the construction record, `eax` it back.
    RecordInit,
    /// `0x311ba0`: `ecx` the body block, `(record)`, callee pops 4, `eax` the body.
    BodyCtor,
    /// `0x1cf2b0`: `esi` the body, `(-1)`, callee pops 4.
    Motion,
    /// `0xd5910`: `eax` the record, `(1)`, callee pops 4, `al` accepted.
    Accept,
}

/// `(entry, name)` of [`Callee`], in its order; an entry of 0 is read from a table.
pub const CALLEES: [(u32, &str); 12] = [
    (0, "allocator_alloc"),
    (0, "allocator_free"),
    (0x0032_03e0, "string_copy"),
    (0, "profiler_hook"),
    (0x0027_9740, "object_is_static"),
    (0, "object_destructor"),
    (0x001e_ed40, "shape_set_build"),
    (0x002d_f760, "shape_construct"),
    (0x0031_1340, "body_record_init"),
    (0x0031_1ba0, "body_construct"),
    (0x001c_f2b0, "body_motion"),
    (0x000d_5910, "object_record_accept"),
];

impl Callee {
    /// The bytes the callee pops from the stack (cdecl callees pop none).
    pub fn pop(self) -> u32 {
        match self {
            Callee::Alloc | Callee::Hook | Callee::ShapeCtor => 8,
            Callee::Free => 12,
            Callee::Dtor | Callee::BodyCtor | Callee::Motion | Callee::Accept => 4,
            Callee::Strcpy | Callee::Release | Callee::ShapeSet | Callee::RecordInit => 0,
        }
    }
}

/// Every fixed function the machine calls, for the lift.
pub const GUEST_CALLS: &[u32] = &[0x0032_03e0, 0x0027_9740, 0x001e_ed40, 0x002d_f760, 0x0031_1340, 0x0031_1ba0, 0x001c_f2b0, 0x000d_5910];

/// One call the machine makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub callee: Callee,
    pub target: u32,
    pub eax: u32,
    pub ecx: u32,
    pub esi: u32,
    /// Stack arguments, first first (the first is at the stack's top).
    pub args: Vec<u32>,
}

impl Call {
    fn new(callee: Callee, target: u32, args: Vec<u32>) -> Self {
        Call { callee, target, eax: 0, ecx: 0, esi: 0, args }
    }

    fn fixed(callee: Callee, args: Vec<u32>) -> Self {
        Call::new(callee, CALLEES[callee as usize].0, args)
    }
}

/// What the machine does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelNext {
    Call(Call),
    Done,
}

/// What follows a reference drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    DropShape,
    DropHolder,
    Free,
    /// The level shape's collection is dropped: the entry ends.
    Finish,
}

impl Resume {
    fn stage(self) -> Stage {
        match self {
            Resume::DropShape => Stage::DropShape,
            Resume::DropHolder => Stage::DropHolder,
            Resume::Free => Stage::Free,
            Resume::Finish => Stage::End { begin: false },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// `0x1e9650` (the open section closes); `begin` then opens a new one, else the entry returns.
    End { begin: bool },
    /// The end hook returned.
    EndHooked { begin: bool },
    /// The name was copied: the section opens.
    Copied,
    /// The start hook returned (or none ran): the scan.
    Scan,
    /// The scan continues after entry `index` (`ebx`).
    ScanNext { index: i32 },
    /// `0xd5910` returned for the entry `handle` at `record`.
    Accepted { index: i32, handle: u32, record: u32 },
    Body,
    BodyShape,
    BodyShaped,
    WrapAlloc,
    WrapCtor,
    HolderAlloc,
    /// The record's init returned.
    Infoed,
    BodyAlloc,
    BodyBuilt,
    DropWrapper,
    DropShape,
    DropHolder,
    Free,
    BodyDone,
    ColAlloc,
    ColShapeAlloc,
    ColShaped,
    /// A reference drop's `0x279740` returned for `object`.
    Dropped { object: u32, then: Resume },
    Finished,
}

/// The entry as a sequence of guest calls over guest memory.
#[derive(Clone, Debug)]
pub struct LevelBody {
    block: u32,
    stage: Stage,
    /// The shape set (retail's `edi`, then its local), the wrapper (`ebx`),
    /// the holder (`edi` after), the level shape's collection.
    shape: u32,
    wrapper: u32,
    holder: u32,
    collection: u32,
}

impl LevelBody {
    /// A body builder whose locals ([`FRAME`] bytes, 16-aligned) are at `block`.
    pub fn new(block: u32) -> Self {
        LevelBody { block, stage: Stage::Start, shape: 0, wrapper: 0, holder: 0, collection: 0 }
    }

    /// The construction record's address.
    pub fn record(&self) -> u32 {
        self.block.wrapping_add(RECORD)
    }

    fn alloc(&self, m: &mut dyn GuestMemory, size: u32, tag: u32) -> Result<Call, MemFault> {
        let ecx = m.u32(ALLOCATOR)?;
        let table = m.u32(ecx)?;
        let target = m.u32(table.wrapping_add(ALLOC_SLOT))?;
        let mut call = Call::new(Callee::Alloc, target, vec![size, tag]);
        call.ecx = ecx;
        Ok(call)
    }

    /// A profiler hook `target` with the section name and the word at `arg`.
    fn hook(&self, m: &mut dyn GuestMemory, target: u32, arg: u32) -> Result<Call, MemFault> {
        let value = m.u32(arg)?;
        Ok(Call::new(Callee::Hook, target, vec![P_NAME, value]))
    }

    fn record_init(&self) -> Call {
        let mut call = Call::fixed(Callee::RecordInit, Vec::new());
        call.ecx = self.record();
        call
    }

    /// `dec word [object + 6]`; at 0 `0x279740` is asked about the object
    /// ([`Stage::Dropped`]), else `then` follows at once.
    fn drop_ref(&mut self, m: &mut dyn GuestMemory, object: u32, then: Resume) -> Result<Option<Call>, MemFault> {
        let count = m.u16(object.wrapping_add(6))?.wrapping_sub(1);
        m.set_u16(object.wrapping_add(6), count)?;
        if count != 0 {
            self.stage = then.stage();
            return Ok(None);
        }
        self.stage = Stage::Dropped { object, then };
        Ok(Some(Call::fixed(Callee::Release, vec![object])))
    }

    /// `0x1e95d0` after the section closed: the open flag set and the name copied.
    fn begin_copy(&mut self, m: &mut dyn GuestMemory) -> Result<LevelNext, MemFault> {
        m.set_u8(P_OPEN, 1)?;
        self.stage = Stage::Copied;
        Ok(LevelNext::Call(Call::fixed(Callee::Strcpy, vec![P_NAME, SECTION, P_NAME_BYTES])))
    }

    /// `0x1edc10` from entry `index` on: the next that is a qualifying
    /// object, as the `0xd5910` call, or the end of the pool.
    fn scan(&mut self, m: &mut dyn GuestMemory, mut index: i32) -> Result<Option<Call>, MemFault> {
        let pool = m.u32(OBJECTS)?;
        'entries: loop {
            let mut at = index.wrapping_add(1);
            let capacity = m.u32(pool.wrapping_add(0x38))? as i32;
            if at < 0 || at >= capacity {
                return Ok(None);
            }
            let bits = m.u32(pool.wrapping_add(0x48))?;
            loop {
                let word = m.u32(bits.wrapping_add(((at >> 5) as u32).wrapping_mul(4)))?;
                if word & (1u32 << (at & 31)) != 0 {
                    break;
                }
                at += 1;
                if at >= capacity {
                    return Ok(None);
                }
            }
            index = at;
            let size = m.u32(pool.wrapping_add(0x24))?;
            let data = m.u32(pool.wrapping_add(0x44))?;
            let entry = data.wrapping_add(size.wrapping_mul(at as u32));
            let handle = (u32::from(m.u16(entry)?) << 16) | at as u32;
            if m.u16(entry.wrapping_add(4))? == 0xffff {
                continue 'entries;
            }
            let class = m.u8(entry.wrapping_add(3))?;
            if (1u32.wrapping_shl(u32::from(class)) & 0x40) == 0 {
                continue 'entries;
            }
            if m.u8(entry.wrapping_add(2))? & 0x10 != 0 {
                continue 'entries;
            }
            let data = m.u32(pool.wrapping_add(0x44))?;
            let object = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
            let slot = m.u16(object.wrapping_add(0x1a))?;
            if slot == 0xffff {
                continue 'entries;
            }
            let records = m.u32(RECORDS)?;
            let first = m.u32(records.wrapping_add(0x54))?;
            let record = (i32::from(slot as i16).wrapping_mul(0x5c) as u32).wrapping_add(first);
            self.stage = Stage::Accepted { index, handle, record };
            let mut call = Call::fixed(Callee::Accept, vec![1]);
            call.eax = record;
            return Ok(Some(call));
        }
    }

    /// The next call, or [`LevelNext::Done`]. `eax` is the last call's
    /// return value. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<LevelNext, MemFault> {
        loop {
            match self.stage {
                Stage::Start => self.stage = Stage::End { begin: true },
                Stage::End { begin } => {
                    // `0x1e9650`.
                    if m.u8(P_OPEN)? != 0 {
                        if m.u8(P_DISABLED)? == 0 {
                            for (_, end, arg) in [P_HOOK_A, P_HOOK_B] {
                                let hook = m.u32(end)?;
                                if hook != 0 {
                                    self.stage = Stage::EndHooked { begin };
                                    return Ok(LevelNext::Call(self.hook(m, hook, arg)?));
                                }
                            }
                        }
                        m.set_u8(P_OPEN, 0)?;
                    }
                    if begin {
                        return self.begin_copy(m);
                    }
                    self.stage = Stage::Finished;
                }
                Stage::EndHooked { begin } => {
                    m.set_u8(P_OPEN, 0)?;
                    if begin {
                        return self.begin_copy(m);
                    }
                    self.stage = Stage::Finished;
                }
                Stage::Copied => {
                    // `0x1e95d0` after the copy.
                    let disabled = m.u8(P_DISABLED)?;
                    m.set_u8(P_BYTE, 0)?;
                    m.set_u32(P_WORD, u32::MAX)?;
                    m.set_u32(P_WORD2, 0)?;
                    self.stage = Stage::Scan;
                    if disabled == 0 {
                        for (start, _, arg) in [P_HOOK_A, P_HOOK_B] {
                            let hook = m.u32(start)?;
                            if hook != 0 {
                                return Ok(LevelNext::Call(self.hook(m, hook, arg)?));
                            }
                        }
                    }
                }
                Stage::Scan => {
                    if m.u8(SKIP_SCAN)? == 0 {
                        // `0x1edc10`: the table clears, the walk starts after -1.
                        let table = m.u32(TABLE)?;
                        m.fill(table, TABLE_WORDS * 4, 0xff)?;
                        self.stage = Stage::ScanNext { index: -1 };
                    } else {
                        self.stage = Stage::Body;
                    }
                }
                Stage::ScanNext { index } => match self.scan(m, index)? {
                    Some(call) => return Ok(LevelNext::Call(call)),
                    None => self.stage = Stage::Body,
                },
                Stage::Accepted { index, handle, record } => {
                    if eax & 0xff != 0 {
                        let slot = i32::from(m.u16(record.wrapping_add(0x58))? as i16).wrapping_sub(1);
                        if slot != -1 {
                            let table = m.u32(TABLE)?;
                            m.set_u32(table.wrapping_add((slot as u32).wrapping_mul(4)), handle)?;
                        }
                    }
                    self.stage = Stage::ScanNext { index };
                }
                // `0x1c3b70`.
                Stage::Body => {
                    self.stage = Stage::BodyShape;
                    return Ok(LevelNext::Call(self.alloc(m, 0x30, 0x22)?));
                }
                Stage::BodyShape => {
                    m.set_u16(eax.wrapping_add(4), 0x30)?;
                    self.stage = Stage::BodyShaped;
                    let mut call = Call::fixed(Callee::ShapeSet, Vec::new());
                    call.eax = eax;
                    return Ok(LevelNext::Call(call));
                }
                Stage::BodyShaped => {
                    self.shape = eax;
                    m.set_u32(self.block, eax)?;
                    // `0x1c3b20`.
                    self.stage = Stage::WrapAlloc;
                    return Ok(LevelNext::Call(self.alloc(m, 0x18, 0x22)?));
                }
                Stage::WrapAlloc => {
                    m.set_u16(eax.wrapping_add(4), 0x18)?;
                    let bsp = m.u32(BSP)?;
                    let count = m.u32(bsp.wrapping_add(BSP_WRAP_COUNT))?;
                    self.wrapper = eax;
                    self.stage = Stage::WrapCtor;
                    let mut call = Call::fixed(Callee::ShapeCtor, vec![self.shape, count]);
                    call.ecx = eax;
                    return Ok(LevelNext::Call(call));
                }
                Stage::WrapCtor => {
                    let (wrapper, shape) = (self.wrapper, self.shape);
                    m.set_u32(wrapper, 0x0045_6160)?;
                    m.set_u32(wrapper.wrapping_add(0x14), shape)?;
                    let count = m.u16(shape.wrapping_add(6))?.wrapping_add(1);
                    m.set_u16(shape.wrapping_add(6), count)?;
                    m.set_u32(WRAPPER, wrapper)?;
                    // Back in `0x1c3b70`.
                    m.set_u32(wrapper.wrapping_add(8), MARKER)?;
                    self.holder = 0;
                    if m.u8(HOLDER_ON)? != 0 {
                        self.stage = Stage::HolderAlloc;
                        return Ok(LevelNext::Call(self.alloc(m, 0x10, 0x22)?));
                    }
                    self.stage = Stage::Infoed;
                    return Ok(LevelNext::Call(self.record_init()));
                }
                Stage::HolderAlloc => {
                    let (holder, wrapper) = (eax, self.wrapper);
                    m.set_u32(holder.wrapping_add(8), 0)?;
                    m.set_u16(holder.wrapping_add(4), 0x10)?;
                    m.set_u16(holder.wrapping_add(6), 1)?;
                    m.set_u32(holder, 0x0045_5540)?;
                    m.set_u32(holder.wrapping_add(0xc), wrapper)?;
                    let count = m.u16(wrapper.wrapping_add(6))?.wrapping_add(1);
                    m.set_u16(wrapper.wrapping_add(6), count)?;
                    m.set_u32(holder.wrapping_add(8), MARKER)?;
                    self.holder = holder;
                    self.stage = Stage::Infoed;
                    return Ok(LevelNext::Call(self.record_init()));
                }
                Stage::Infoed => {
                    // The record's shape is the holder when it is on, else the wrapper.
                    let record = self.record();
                    let pick = if m.u8(HOLDER_ON)? != 0 { self.holder } else { self.wrapper };
                    m.set_u32(record.wrapping_add(R_SHAPE), pick)?;
                    m.set_u32(record.wrapping_add(R_FIRST), 1)?;
                    m.set_u8(record.wrapping_add(R_BYTE), 7)?;
                    self.stage = Stage::BodyAlloc;
                    return Ok(LevelNext::Call(self.alloc(m, 0xa0, 0x28)?));
                }
                Stage::BodyAlloc => {
                    m.set_u16(eax.wrapping_add(4), 0xa0)?;
                    self.stage = Stage::BodyBuilt;
                    let mut call = Call::fixed(Callee::BodyCtor, vec![self.record()]);
                    call.ecx = eax;
                    return Ok(LevelNext::Call(call));
                }
                Stage::BodyBuilt => {
                    m.set_u32(BODY, eax)?;
                    self.stage = Stage::DropWrapper;
                    let mut call = Call::fixed(Callee::Motion, vec![u32::MAX]);
                    call.esi = eax;
                    return Ok(LevelNext::Call(call));
                }
                Stage::DropWrapper => {
                    if let Some(call) = self.drop_ref(m, self.wrapper, Resume::DropShape)? {
                        return Ok(LevelNext::Call(call));
                    }
                }
                Stage::DropShape => {
                    if let Some(call) = self.drop_ref(m, self.shape, Resume::DropHolder)? {
                        return Ok(LevelNext::Call(call));
                    }
                }
                Stage::DropHolder => {
                    if m.u8(HOLDER_ON)? != 0 {
                        if let Some(call) = self.drop_ref(m, self.holder, Resume::Free)? {
                            return Ok(LevelNext::Call(call));
                        }
                    } else {
                        self.stage = Stage::Free;
                    }
                }
                Stage::Free => {
                    // The record's array: freed unless its storage is borrowed (sign bit).
                    self.stage = Stage::BodyDone;
                    let record = self.record();
                    let capacity = m.u32(record.wrapping_add(R_CAPACITY))?;
                    if (capacity as i32) >= 0 {
                        let ecx = m.u32(ALLOCATOR)?;
                        let table = m.u32(ecx)?;
                        let target = m.u32(table.wrapping_add(FREE_SLOT))?;
                        let data = m.u32(record.wrapping_add(R_DATA))?;
                        let mut call = Call::new(Callee::Free, target, vec![data, (capacity & 0x7fff_ffff) << 3, 0x12]);
                        call.ecx = ecx;
                        return Ok(LevelNext::Call(call));
                    }
                }
                Stage::BodyDone => {
                    // Back in `0x1c2910`: the level shape.
                    let bsp = m.u32(BSP)?;
                    if (m.u32(bsp.wrapping_add(BSP_LEVEL_COUNT))? as i32) <= 0 {
                        self.stage = Stage::End { begin: false };
                    } else {
                        self.stage = Stage::ColAlloc;
                        return Ok(LevelNext::Call(self.alloc(m, 0xc, 0x22)?));
                    }
                }
                Stage::ColAlloc => {
                    let collection = eax;
                    m.set_u16(collection.wrapping_add(4), 0xc)?;
                    m.set_u16(collection.wrapping_add(6), 1)?;
                    m.set_u32(collection.wrapping_add(8), 0)?;
                    m.set_u32(collection, 0x0045_5598)?;
                    self.collection = collection;
                    self.stage = Stage::ColShapeAlloc;
                    return Ok(LevelNext::Call(self.alloc(m, 0x14, 0x22)?));
                }
                Stage::ColShapeAlloc => {
                    m.set_u16(eax.wrapping_add(4), 0x14)?;
                    let bsp = m.u32(BSP)?;
                    let data = m.u32(bsp.wrapping_add(BSP_LEVEL_DATA))?;
                    self.stage = Stage::ColShaped;
                    let mut call = Call::fixed(Callee::ShapeCtor, vec![self.collection, data]);
                    call.ecx = eax;
                    return Ok(LevelNext::Call(call));
                }
                Stage::ColShaped => {
                    m.set_u32(LEVEL_SHAPE, eax)?;
                    if let Some(call) = self.drop_ref(m, self.collection, Resume::Finish)? {
                        return Ok(LevelNext::Call(call));
                    }
                }
                Stage::Dropped { object, then } => {
                    self.stage = then.stage();
                    if eax & 0xff != 0 {
                        m.set_u16(object.wrapping_add(6), 1)?;
                    } else {
                        // `vt[0](1)`.
                        let table = m.u32(object)?;
                        let target = m.u32(table)?;
                        let mut call = Call::new(Callee::Dtor, target, vec![1]);
                        call.ecx = object;
                        return Ok(LevelNext::Call(call));
                    }
                }
                Stage::Finished => return Ok(LevelNext::Done),
            }
        }
    }
}
