//! The named clip lookup `0x1dbc80(eax name; graph, result, mode, seat,
//! weapon, shown_mode, shown_class, shown_type)`, `ret 0x20`, and its twin
//! `0x1db170` (the same instructions, the action block of the weapon type
//! at `+4` where the overlay block is at `+0xc`). Read from `h2 disasm`:
//!
//! | Step | Does |
//! |---|---|
//! | the seat `-1` | answers the clip `-1` and nothing else |
//! | the path search [`Path::next`] (`0x2963f0`) | walks the mode, class and weapon type blocks of the graph (`+0x34`, a record's `+4`, a record's `+4`; strides `0x14`, `0x14`, `0x34`), trying the exact names and then `any` for each, in the order of a three-bit counter |
//! | the block search [`find_record`] (`0x1dd560`) | binary search of `{count, records}` by the record's first word |
//! | the overlay | [`find_record`] over the weapon type's block (`+0xc`, stride 8) for the name; the record's `+4` is the packed clip; a clip with no element goes on to the next path |
//! | the shown names | the names the last search tried are stored through the three out pointers that are not 0 |
//! | the preload | `1dd9d0(edx graph; clip)`, then [`dependencies`] for the requested names and for the shown ones |
//! | [`dependencies`] | [`walk`] over the graph, then over the parent graph of each of its slots (`+0x4c`, `+0x50`, `0x20` each, `+4` the tag) |
//! | [`walk`] | five name triples, `(m, c, t)`, `(m, c, any)`, `(m, any, t)`, `(m, any, any)`, `(any, any, any)`; each found weapon type record asks for the resources it lists (`+0x24` count, `+0x28` indices of the `0x14`-byte records at `[graph + 0xb0]`) whose byte `+0x10` is set: `0x1236f0(eax record; cl 1)` |
//!
//! The guest keeps the three shown names and the path's counter in its
//! frame; here they are the [`Path`]'s. The frame is `0x58` below the
//! entry (`sub esp, 2Ch`, two pushes, then `ebx` and `esi`): every guest
//! call is made at `below + 0x60`.

use std::cmp::Ordering::{Equal, Greater, Less};

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_tags::generated::layout::{
    Jmad, JmadDataResources as Resource, JmadModes as Mode, JmadModesClasses as Class,
    JmadModesClassesTypes as WeaponType, JmadModesClassesTypesActions as Action,
    JmadModesClassesTypesOverlays as Overlay, JmadModesClassesTypesPreloadedResourcesA as Preload,
};

use crate::graph_clips::{PRELOAD, inherited_graph};
use crate::players_phases::Host;

/// `1236f0(eax record; cl priority)`: the resource's request, a declared guest call.
pub const REQUEST_RESOURCE: u32 = 0x0012_36f0;
/// The name that matches every record.
const ANY: u32 = 0x0300_00d9;
const NONE: u32 = u32::MAX;

/// Which block of the weapon type holds the clips.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    /// `1db170`: `+4`.
    Action,
    /// `1dbc80`: `+0xc`.
    Overlay,
}

impl Block {
    /// A slot and animation index form one packed clip. Read both halves
    /// together, only when the name was present in the selected block.
    fn clip(self, m: &dyn GuestMemory, weapon: u32, name: u32) -> Result<u32, MemFault> {
        let (block, stride, index) = match self {
            Self::Action => (WeaponType::ACTIONS_COUNT, Action::SIZE, Action::GRAPH_INDEX),
            Self::Overlay => (WeaponType::OVERLAYS_COUNT, Overlay::SIZE, Overlay::GRAPH_INDEX),
        };
        let record = find_record(m, block.at(weapon), name, stride)?;
        if record == 0 { Ok(NONE) } else { m.u32(index.at(record)) }
    }
}

/// `1dd560(block, key, stride)`, `ret 0xc`: the record of the block whose first word is `key`
/// (compared as signed), 0 for none. The search stops after the pass in which the bounds meet.
pub fn find_record(m: &dyn GuestMemory, block: u32, key: u32, stride: u32) -> Result<u32, MemFault> {
    let count = m.u32(block)?;
    let (mut lo, mut hi) = (0i32, (count as i32).wrapping_sub(1));
    let mut found = 0u32;
    let mut last = false;
    while !last && lo <= hi {
        last = lo == hi;
        let records = m.u32(block.wrapping_add(4))?;
        let mid = hi.wrapping_add(lo) >> 1;
        let record = records.wrapping_add((mid as u32).wrapping_mul(stride));
        let name = m.u32(record)? as i32;
        match name.cmp(&(key as i32)) {
            Equal => found = record,
            Greater => hi = mid.wrapping_sub(1),
            Less => lo = mid.wrapping_add(1),
        }
        if found != 0 {
            break;
        }
    }
    Ok(found)
}

/// The path search's state: the graph, the three names asked for, the
/// counter (bit 2 for the mode, bit 1 for the class, bit 0 for the type: set
/// means `any`) and the records the counter's high bits hold, and the names
/// each level last tried.
struct Path {
    graph: u32,
    names: [u32; 3],
    combination: u32,
    mode: u32,
    class: u32,
    shown: [u32; 3],
}

impl Path {
    fn new(graph: u32, names: [u32; 3]) -> Self {
        Path { graph, names, combination: 0, mode: 0, class: 0, shown: [NONE; 3] }
    }

    /// The name level `level` tries for the counter, none when it would
    /// repeat `any`.
    fn name(&self, level: usize) -> Option<u32> {
        let bit = [4u32, 2, 1][level];
        let original = self.names[level];
        if self.combination & bit == 0 {
            Some(original)
        } else if original == ANY {
            None
        } else {
            Some(ANY)
        }
    }

    /// `2963f0`: the next weapon type record, 0 when the counter is spent.
    fn next(&mut self, m: &dyn GuestMemory) -> Result<u32, MemFault> {
        loop {
            if self.combination >= 8 {
                return Ok(0);
            }
            if self.mode == 0 {
                if let Some(name) = self.name(0) {
                    self.shown[0] = name;
                    self.mode = find_record(m, Jmad::MODES_COUNT.at(self.graph), name, Mode::SIZE)?;
                    self.class = 0;
                }
            }
            if self.mode == 0 {
                self.combination = self.combination.wrapping_add(4) & !3;
                self.class = 0;
                continue;
            }
            if self.class == 0 {
                if let Some(name) = self.name(1) {
                    self.shown[1] = name;
                    self.class = find_record(m, Mode::CLASSES_COUNT.at(self.mode), name, Class::SIZE)?;
                }
            }
            if self.class == 0 {
                self.combination = self.combination.wrapping_add(2) & !1;
                if self.combination & 2 == 0 {
                    self.mode = 0;
                }
                continue;
            }
            let mut found = 0;
            if let Some(name) = self.name(2) {
                self.shown[2] = name;
                found = find_record(m, Class::TYPES_COUNT.at(self.class), name, WeaponType::SIZE)?;
            }
            self.combination = self.combination.wrapping_add(1);
            if self.combination & 1 == 0 {
                self.class = 0;
                if self.combination & 2 == 0 {
                    self.mode = 0;
                }
            }
            if found != 0 {
                return Ok(found);
            }
        }
    }
}

/// The arguments of `1dbc80` and `1db170` besides the name.
#[derive(Clone, Copy)]
pub struct Lookup {
    /// The graph's tag data (`0x1dbc80`'s first stack word).
    pub graph: u32,
    /// Where the packed clip is stored.
    pub result: u32,
    pub mode: u32,
    pub seat: u32,
    pub weapon: u32,
    /// Where the mode, class and type names the search ended on are stored, 0 for none.
    pub shown: [u32; 3],
}

/// `1dbc80` (`Block::Overlay`) and `1db170` (`Block::Action`): the packed
/// clip named `name` in the graph, stored at `q.result` and returned. `below`
/// is the reserve of the guest call it replaces.
pub async fn lookup_graph_clip(
    cx: &impl Host,
    below: u32,
    block: Block,
    name: u32,
    q: Lookup,
) -> Result<u32, EntryError> {
    let reserve = below.wrapping_add(0x60);
    if q.seat == NONE {
        cx.write(|m| m.set_u32(q.result, NONE))?;
        return Ok(NONE);
    }
    let mut path = Path::new(q.graph, [q.mode, q.seat, q.weapon]);
    // The frame's clip cell: `-1`, then the last clip a type record had.
    let mut cell = NONE;
    loop {
        let found = cx.read(|m| path.next(m))?;
        if found == 0 {
            break;
        }
        let clip = cx.read(|m| block.clip(m, found, name))?;
        cell = clip;
        if (clip >> 16) as u16 != u16::MAX {
            break;
        }
    }
    let shown = path.shown;
    cx.write(|m| -> Result<(), MemFault> {
        for (at, name) in q.shown.into_iter().zip(shown) {
            if at != 0 {
                m.set_u32(at, name)?;
            }
        }
        Ok(())
    })?;
    if (cell >> 16) as u16 != u16::MAX {
        cx.call(GuestCall::new(PRELOAD).reserve(reserve).edx(q.graph).args([cell])).await?;
        dependencies(cx, reserve, q.graph, [q.mode, q.seat, q.weapon]).await?;
        dependencies(cx, reserve, q.graph, shown).await?;
    }
    cx.write(|m| m.set_u32(q.result, cell))?;
    Ok(cell)
}

/// The preloads of the resources the names reach in `graph` and in the
/// parent graph of each of its slots. The slot count is read again after
/// each, as the guest does.
async fn dependencies(cx: &impl Host, reserve: u32, graph: u32, names: [u32; 3]) -> Result<(), EntryError> {
    walk(cx, reserve, graph, names).await?;
    let graph = Jmad::at(graph);
    let mut index = 0;
    loop {
        let count = cx.read(|m| m.i32(graph.addr_of(Jmad::INHERITANCE_COUNT)))?;
        if index >= count {
            return Ok(());
        }
        let parent = cx.read(|m| inherited_graph(|a| m.u32(a), graph, index, count))?;
        walk(cx, reserve, parent, names).await?;
        index += 1;
    }
}

/// The five name triples over one graph.
async fn walk(cx: &impl Host, reserve: u32, graph: u32, names: [u32; 3]) -> Result<(), EntryError> {
    let [mode, class, kind] = names;
    for (m_key, c_key, t_key) in [
        (mode, class, kind),
        (mode, class, ANY),
        (mode, ANY, kind),
        (mode, ANY, ANY),
        (ANY, ANY, ANY),
    ] {
        let found = cx.read(|m| -> Result<u32, MemFault> {
            let record = find_record(m, Jmad::MODES_COUNT.at(graph), m_key, Mode::SIZE)?;
            if record == 0 {
                return Ok(0);
            }
            let record = find_record(m, Mode::CLASSES_COUNT.at(record), c_key, Class::SIZE)?;
            if record == 0 {
                return Ok(0);
            }
            find_record(m, Class::TYPES_COUNT.at(record), t_key, WeaponType::SIZE)
        })?;
        if found == 0 {
            continue;
        }
        let weapon = WeaponType::at(found);
        let mut i = 0u32;
        while (i as i32) < cx.read(|m| m.i32(weapon.addr_of(WeaponType::PRELOADED_RESOURCES_A_COUNT)))? {
            let (record, queued) = cx.read(|m| -> Result<(u32, bool), MemFault> {
                let list = m.u32(weapon.addr_of(WeaponType::PRELOADED_RESOURCES_A))?;
                let entry = list.wrapping_add(i.wrapping_mul(Preload::SIZE));
                let index = m.u32(Preload::RESOURCE.at(entry))?;
                let records = m.u32(Jmad::DATA_RESOURCES.at(graph))?;
                let record = records.wrapping_add(index.wrapping_mul(Resource::SIZE));
                Ok((record, m.u8(Resource::LOAD_FLAG.at(record))? != 0))
            })?;
            if queued {
                cx.call(GuestCall::new(REQUEST_RESOURCE).reserve(reserve).eax(record).ecx(1)).await?;
            }
            i += 1;
        }
    }
    Ok(())
}
