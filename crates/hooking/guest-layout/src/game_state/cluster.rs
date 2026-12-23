//! `0x1cabc0 (out, name, element)`: `cluster_partition_new`, the cluster
//! table both the objects' initialiser (`0xb67c0`, twice) and the lights'
//! (`0xbffa0`, once) make (docs/hooking/guest-layout/game-state.md).
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | the heads: `0x800` bytes inline from the block, their size in `[e1-0x104]`, fed to the checksum | `ebx = 0x800`, `0x163ba0` | [`take_heads`] (`game_state::allocate_record`), then `[out]` = heads |
//! | list 1: `"cluster %s"` formatted into `[e1-0x100]` (`0x100` bytes), then `data_new_named(name, 0x800, element)` | `0x11c9c0`, `0x296270` | [`make_list`] with [`List::Cluster`], `[out+4]` |
//! | list 2: `"%s cluster"` the same way, element 0 | the same two calls | [`make_list`] with [`List::Reference`], `[out+8]` |
//!
//! It answers the last `data_new_named`'s array (`eax`). `e1` is the
//! function's own entry `ESP` ([`Frame::at`]): a caller names the frame
//! once, and the steps keep retail's offsets below it, so the stack bytes
//! retail leaves are the ones left.
//!
//! The steps are synchronous over guest memory and answer `Ok(None)`
//! before any write when the guest has to run (an allocator that is not
//! the game-state one, a format [`string_format`] does not model):
//! [`partition_new`] then makes that callee's guest call with the registers
//! retail loads and goes on. A host that cannot await (the objects'
//! differential cases) calls the steps itself.

use std::future::Future;

use super::{NAME_CAPACITY, allocate_record, data_new_named, string_format};
use crate::entry::GuestCall;
use crate::memory::{GuestMemory, MemFault};
use crate::points;

type R<T> = Result<T, MemFault>;

/// The heads: one word per structure cluster, `0x800` bytes.
pub const HEADS_BYTES: u32 = 0x800;
/// The count of both lists' elements, `ebx` for `0x296270`.
pub const LIST_COUNT: u32 = 0x800;
/// The first list's element, `0x14`; the second list's is 0.
pub const CLUSTER_ELEMENT: u32 = 0x14;
/// `"cluster %s"`, the first list's name.
pub const CLUSTER_FORMAT: u32 = 0x0045_592c;
/// `"%s cluster"`, the second list's name.
pub const REFERENCE_FORMAT: u32 = 0x0045_5920;

/// `0x11c9c0` and `0x296270`: the guest callees a different allocator or an
/// unmodelled format leaves to the guest.
pub const STRING_FORMAT: u32 = points::STRING_FORMAT.base;
pub const DATA_NEW_NAMED: u32 = points::DATA_NEW_NAMED.base;
/// The guest functions [`partition_new`] may call.
pub const GUEST_CALLS: [u32; 2] = [STRING_FORMAT, DATA_NEW_NAMED];

/// Where `1cabc0` keeps its locals, below its own entry `ESP`: `sub esp,
/// 0x104`, then `ebx`, `ebp`, `esi`, `edi`, with the calls made at
/// `e1 - 0x114`.
const HEADS_SIZE_BELOW: u32 = 0x104;
const NAME_BUFFER_BELOW: u32 = 0x100;
/// The calls' `ESP` and `0x296270`'s buffer: the call has one argument,
/// so its entry `ESP` is `calls - 8`, and its `sub esp, 0x100` leaves the
/// name buffer at the base of that area.
const CALLS_BELOW: u32 = 0x114;
const NAMED_SCRATCH_BELOW: u32 = CALLS_BELOW + 8 + NAME_CAPACITY;

/// `1cabc0`'s arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    /// The record: `[out]` the heads, `[out+4]`, `[out+8]` the two lists.
    pub out: u32,
    /// The table's name, `"light"` for the lights.
    pub name: u32,
    /// The first list's element argument ([`CLUSTER_ELEMENT`] for the
    /// objects, 0 for the lights).
    pub element: u32,
    /// Both lists' count ([`LIST_COUNT`] in retail).
    pub count: u32,
}

/// `1cabc0`'s frame, as addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The function's entry `ESP`: its return address is there, its three
    /// arguments above.
    pub entry: u32,
}

impl Frame {
    /// The frame of a `1cabc0` entered at `entry`.
    pub const fn at(entry: u32) -> Self {
        Self { entry }
    }
    /// `[e1-0x104]`: the word the heads' size is left in for `0x163ba0`.
    pub const fn heads_size(self) -> u32 {
        self.entry.wrapping_sub(HEADS_SIZE_BELOW)
    }
    /// `[e1-0x100]`: the buffer `0x11c9c0` fills.
    pub const fn name_buffer(self) -> u32 {
        self.entry.wrapping_sub(NAME_BUFFER_BELOW)
    }
    /// `e1-0x114`: where its calls are made.
    pub const fn calls(self) -> u32 {
        self.entry.wrapping_sub(CALLS_BELOW)
    }
    /// `0x296270`'s `0x100`-byte name buffer on its own frame.
    pub const fn named_scratch(self) -> u32 {
        self.entry.wrapping_sub(NAMED_SCRATCH_BELOW)
    }

    /// The caller's call, as retail leaves it: the return address at the
    /// entry `ESP` and the arguments above it.
    pub fn enter(self, m: &mut dyn GuestMemory, ret: u32, table: &Table) -> R<()> {
        m.set_u32(self.entry, ret)?;
        for (k, v) in [table.out, table.name, table.element].into_iter().enumerate() {
            m.set_u32(self.entry.wrapping_add(4 + 4 * k as u32), v)?;
        }
        Ok(())
    }
}

/// The two lists a table makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// `"cluster %s"`, `[out+4]`, the table's element.
    Cluster,
    /// `"%s cluster"`, `[out+8]`, element 0.
    Reference,
}

impl List {
    pub const BOTH: [Self; 2] = [Self::Cluster, Self::Reference];
    pub const fn format(self) -> u32 {
        match self {
            Self::Cluster => CLUSTER_FORMAT,
            Self::Reference => REFERENCE_FORMAT,
        }
    }
    /// The word of the record the list is stored in.
    pub const fn slot(self) -> u32 {
        match self {
            Self::Cluster => 4,
            Self::Reference => 8,
        }
    }
    pub const fn element(self, table: &Table) -> u32 {
        match self {
            Self::Cluster => table.element,
            Self::Reference => 0,
        }
    }
}

/// The heads: [`HEADS_BYTES`] taken from the block, their size stored in
/// the frame and fed to the checksum, `[out]` set to them. Answers the
/// heads.
pub fn take_heads(m: &mut dyn GuestMemory, frame: Frame, table: &Table) -> R<u32> {
    let heads = allocate_record(m, HEADS_BYTES, frame.heads_size())?;
    m.set_u32(table.out, heads)?;
    Ok(heads)
}

/// `0x11c9c0(buffer, 0x100, list's format, name, element)`: the list's
/// name formatted into the frame's buffer. `None`, with nothing written,
/// when the guest formats it.
pub fn format_name(m: &mut dyn GuestMemory, frame: Frame, table: &Table, list: List) -> R<Option<u32>> {
    string_format(m, frame.name_buffer(), NAME_CAPACITY as i32, list.format(), &[table.name])
}

/// `0x296270(named, count; element)` and its store to `[out + slot]`. `None`,
/// with nothing written, when the guest makes the array.
pub fn make_list(m: &mut dyn GuestMemory, frame: Frame, table: &Table, list: List, named: u32) -> R<Option<u32>> {
    let element = list.element(table);
    let Some(array) = data_new_named(m, frame.named_scratch(), named, table.count as i32, element as i32)? else {
        return Ok(None);
    };
    m.set_u32(table.out.wrapping_add(list.slot()), array)?;
    Ok(Some(array))
}

/// What [`partition_new`] needs from the running game.
pub trait ClusterHost {
    type Error: From<MemFault>;
    /// Guest memory for one closure.
    fn mem<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> Result<T, Self::Error>;
    /// A guest call `what` names, made with `ESP` at `esp` ([`Frame::calls`]):
    /// the host sets `call.reserve` to the bytes between its own entry `ESP`
    /// and that. Answers `eax`.
    fn call(&mut self, what: &'static str, call: GuestCall, esp: u32) -> impl Future<Output = Result<u32, Self::Error>> + Send;
}

/// `0x1cabc0 (out, name, element)`: the heads, then both lists. Answers
/// `eax`, the last array. The caller's [`Frame::enter`] is its own.
pub async fn partition_new<H: ClusterHost + Send>(h: &mut H, frame: Frame, table: Table) -> Result<u32, H::Error> {
    h.mem(|m| take_heads(m, frame, &table))?;
    let mut eax = 0;
    for list in List::BOTH {
        let element = list.element(&table);
        let named = match h.mem(|m| format_name(m, frame, &table, list))? {
            Some(named) => named,
            None => {
                // `11c9c0`'s arguments are `296270`'s own, pushed first.
                let c = GuestCall::new(STRING_FORMAT)
                    .esi(frame.name_buffer())
                    .edi(NAME_CAPACITY)
                    .args([list.format(), table.name, element]);
                h.call("cluster partition: 11c9c0", c, frame.calls()).await?
            }
        };
        eax = match h.mem(|m| make_list(m, frame, &table, list, named))? {
            Some(array) => array,
            None => {
                let c = GuestCall::new(DATA_NEW_NAMED).eax(named).ebx(table.count).args([element]);
                let array = h.call("cluster partition: 296270", c, frame.calls()).await?;
                h.mem(|m| m.set_u32(table.out.wrapping_add(list.slot()), array))?;
                array
            }
        };
    }
    Ok(eax)
}

#[cfg(test)]
mod tests;
