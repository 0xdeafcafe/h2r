//! `H2_ANIM_GRAPH_TRACE=1`: where each animation manager's graph handle
//! (`mgr+0x68`) comes from, and a named stop when a handle that is not a
//! live `jmad` reaches the action lookup (`1cc2f0`, its `1dd560` call at
//! `1cc394` reads `[[0x4e3b44] + 16 * (graph & 0xffff) + 8] + 0x54`).
//!
//! Each bind (the `1cb0d0` port, and the first-person slot's
//! `Manager::initialize_weapon`) prints one line when a manager's graph
//! changes or the new graph is bad: the manager, the graph, the writer, the
//! object whose body holds the manager and the verdict. The stop names the
//! same and the manager's last recorded bind, or that it never had one, so
//! a wrong index, a later overwrite and memory never set up as a manager
//! tell apart. Off, both cost one load of a flag.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use guest_layout::datum::layout as datum;
use guest_layout::points;
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, entry_layout, index_layout};

/// `read(addr, width)`: a 2- or 4-byte guest read, `None` when it faults.
pub type Read<'a> = &'a dyn Fn(u32, u32) -> Option<u32>;

const NONE: u32 = u32::MAX;
const JMAD: u32 = u32::from_be_bytes(*b"jmad");
/// The body's animation manager offset (`i16`, -1 for none).
const MANAGER_OFFSET: u32 = 0x12a;
/// The object header's body pointer.
const HEADER_BODY: u32 = 8;
/// Slots the owner search looks at, at most.
const SCAN: i32 = 4096;

static ON: LazyLock<bool> = LazyLock::new(|| {
    std::env::var_os("H2_ANIM_GRAPH_TRACE").is_some_and(|v| !v.is_empty() && v != "0")
});

/// The last bind of each manager address: its graph and writer.
static BINDS: LazyLock<Mutex<HashMap<u32, (u32, String)>>> = LazyLock::new(Default::default);

pub fn enabled() -> bool {
    *ON
}

/// A reader over any [`crate::sim_native::Memory`].
pub fn reader<M: crate::sim_native::Memory>(m: &M) -> impl Fn(u32, u32) -> Option<u32> + '_ {
    move |a, w| match w {
        2 => m.u16(a).ok().map(u32::from),
        _ => m.u32(a).ok(),
    }
}

/// A reader over a [`guest_layout::GuestMemory`].
pub fn guest_reader(m: &dyn guest_layout::GuestMemory) -> impl Fn(u32, u32) -> Option<u32> + '_ {
    move |a, w| match w {
        2 => m.u16(a).ok().map(u32::from),
        _ => m.u32(a).ok(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A live `jmad` entry whose datum is the handle.
    Jmad,
    /// Not one, and why.
    Bad(String),
    /// The tag table does not read (a test's partial guest).
    Unknown,
}

fn group(v: u32) -> String {
    let b = v.to_be_bytes();
    if b.iter().all(|c| c.is_ascii_graphic()) {
        String::from_utf8_lossy(&b).into_owned()
    } else {
        format!("{v:#010x}")
    }
}

/// Whether `graph` names a live `jmad` in the loaded map's tag table.
pub fn verdict(read: Read<'_>, graph: u32) -> Verdict {
    if graph == NONE {
        return Verdict::Bad("the handle is none".into());
    }
    let Some(index) = read(TAG_INDEX_GLOBAL, 4).filter(|&i| i != 0) else {
        return Verdict::Unknown;
    };
    let Some(count) = read(index.wrapping_add(index_layout::TAG_COUNT), 4) else {
        return Verdict::Unknown;
    };
    let slot = graph & 0xffff;
    if slot as i32 >= count as i32 {
        return Verdict::Bad(format!("slot {slot:#x} is past the map's {count:#x} tags"));
    }
    let Some(entries) = read(TAG_ENTRIES_GLOBAL, 4) else {
        return Verdict::Unknown;
    };
    let entry = entries.wrapping_add(slot << 4);
    let (Some(g), Some(d), Some(a)) = (
        read(entry.wrapping_add(entry_layout::GROUP), 4),
        read(entry.wrapping_add(entry_layout::DATUM), 4),
        read(entry.wrapping_add(entry_layout::ADDRESS), 4),
    ) else {
        return Verdict::Unknown;
    };
    if d != graph {
        return Verdict::Bad(format!(
            "slot {slot:#x} holds {d:#010x} ({}), not this datum: a stale or foreign handle",
            group(g)
        ));
    }
    if g != JMAD {
        return Verdict::Bad(format!("it names a {} tag, not a jmad", group(g)));
    }
    if a == 0 {
        return Verdict::Bad("its entry has no data".into());
    }
    Verdict::Jmad
}

/// The object whose body holds the manager at `mgr`, as a phrase.
pub fn owner(read: Read<'_>, mgr: u32) -> String {
    let found = (|| {
        let objects = read(points::OBJECTS.base, 4).filter(|&o| o != 0)?;
        let high = read(objects.wrapping_add(datum::HIGH_WATER), 4)? as i32;
        let size = read(objects.wrapping_add(datum::ELEMENT_SIZE), 4)?;
        let data = read(objects.wrapping_add(datum::DATA), 4)?;
        for i in 0..high.clamp(0, SCAN) as u32 {
            let e = data.wrapping_add(i.wrapping_mul(size));
            let salt = read(e, 2)?;
            let body = read(e.wrapping_add(HEADER_BODY), 4)?;
            if salt == 0 || body == 0 {
                continue;
            }
            let off = read(body.wrapping_add(MANAGER_OFFSET), 2)? as u16 as i16;
            if off >= 0 && body.wrapping_add(off as u32) == mgr {
                let def = read(body, 4)?;
                let handle = salt << 16 | i;
                return Some(format!(
                    "object {handle:#010x} definition {def:#010x} body {body:#x}"
                ));
            }
        }
        None
    })();
    found.unwrap_or_else(|| "no object's body (a first-person slot or a stack record)".into())
}

/// A manager's graph was set to `graph` by `from`.
pub fn bind(read: Read<'_>, mgr: u32, graph: u32, from: &str) {
    if !enabled() {
        return;
    }
    let verdict = verdict(read, graph);
    let changed = {
        let mut binds = BINDS.lock().unwrap_or_else(|e| e.into_inner());
        let changed = binds.get(&mgr).is_none_or(|(g, _)| *g != graph);
        binds.insert(mgr, (graph, from.to_owned()));
        changed
    };
    if changed || matches!(verdict, Verdict::Bad(_)) {
        eprintln!(
            "anim graph bind: manager {mgr:#x} graph {graph:#010x} by {from}, {}: {verdict:?}",
            owner(read, mgr)
        );
    }
}

/// The action lookup at `site` is about to use `mgr`'s graph `graph`: a
/// bad one stops with everything known about it.
pub fn check(read: Read<'_>, mgr: u32, graph: u32, site: u32) {
    if !enabled() {
        return;
    }
    let Verdict::Bad(why) = verdict(read, graph) else {
        return;
    };
    let last = BINDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&mgr)
        .map(|(g, from)| format!("last bound to {g:#010x} by {from}"))
        .unwrap_or_else(|| "never bound by 1cb0d0 or a first-person slot since boot".into());
    panic!(
        "anim graph: manager {mgr:#x} ({}) holds graph {graph:#010x} at {site:#x}: {why}; {last}",
        owner(read, mgr)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest of `(address, value)` words; everything else faults.
    fn guest(words: &[(u32, u32)]) -> impl Fn(u32, u32) -> Option<u32> + '_ {
        move |a, w| {
            words
                .iter()
                .find(|(at, _)| *at == a)
                .map(|(_, v)| if w == 2 { v & 0xffff } else { *v })
        }
    }

    const INDEX: u32 = 0x1000;
    const ENTRIES: u32 = 0x2000;

    fn table(extra: &[(u32, u32)]) -> Vec<(u32, u32)> {
        let mut w = vec![
            (TAG_INDEX_GLOBAL, INDEX),
            (INDEX + index_layout::TAG_COUNT, 3),
            (TAG_ENTRIES_GLOBAL, ENTRIES),
            // Slot 1: a jmad. Slot 2: a hlmt.
            (ENTRIES + 0x10, JMAD),
            (ENTRIES + 0x14, 0xe001_0001),
            (ENTRIES + 0x18, 0x8000_0000),
            (ENTRIES + 0x20, u32::from_be_bytes(*b"hlmt")),
            (ENTRIES + 0x24, 0xe002_0002),
            (ENTRIES + 0x28, 0x8000_1000),
        ];
        w.extend_from_slice(extra);
        w
    }

    #[test]
    fn a_live_jmad_passes_and_each_wrong_handle_is_named() {
        let w = table(&[]);
        let r = guest(&w);
        assert_eq!(verdict(&r, 0xe001_0001), Verdict::Jmad);
        // The two Forge crashes' shape: an index past the table.
        let Verdict::Bad(why) = verdict(&r, 0xe0ff_1234) else {
            panic!()
        };
        assert!(why.contains("past the map's 0x3 tags"), "{why}");
        let Verdict::Bad(why) = verdict(&r, 0xd001_0001) else {
            panic!()
        };
        assert!(why.contains("stale or foreign"), "{why}");
        let Verdict::Bad(why) = verdict(&r, 0xe002_0002) else {
            panic!()
        };
        assert!(why.contains("hlmt"), "{why}");
        assert!(matches!(verdict(&r, NONE), Verdict::Bad(_)));
    }

    #[test]
    fn a_guest_with_no_tag_table_is_unknown() {
        assert_eq!(verdict(&guest(&[]), 0xe001_0001), Verdict::Unknown);
    }

    #[test]
    fn the_owner_is_the_object_whose_body_holds_the_manager() {
        const OBJECTS: u32 = 0x4000;
        const DATA: u32 = 0x5000;
        const BODY: u32 = 0x6000;
        let w = [
            (points::OBJECTS.base, OBJECTS),
            (OBJECTS + datum::HIGH_WATER, 2),
            (OBJECTS + datum::ELEMENT_SIZE, 12),
            (OBJECTS + datum::DATA, DATA),
            // Slot 0 free, slot 1 live.
            (DATA, 0),
            (DATA + 8, 0),
            (DATA + 12, 0xe7a1),
            (DATA + 12 + 8, BODY),
            (BODY, 0xe123_0456),
            (BODY + MANAGER_OFFSET, 0x200),
        ];
        let r = guest(&w);
        let found = owner(&r, BODY + 0x200);
        assert!(
            found.contains("object 0xe7a10001") && found.contains("0xe1230456"),
            "{found}"
        );
        assert!(owner(&r, BODY + 0x300).starts_with("no object's body"));
    }
}
