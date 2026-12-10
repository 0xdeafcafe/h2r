//! `world.effect_systems` (docs/extensions/agent/agent-api-world.md): each live
//! effect with the particle systems its current event asks for, and what the
//! location walk (`0x178c80`, `sim_effects::particle::walk`) would do with
//! each: how many of the effect's locations in the system's slot the
//! entry's filter word (`+0x12`) accepts, and how many it refuses.
//!
//! Read from guest memory only: the effects array `[0x4ea93c]`, the
//! effect locations `[0x4ea938]`, the particle systems `[0x510c74]` and the
//! definitions through the tag table. Nothing is written.

use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};
use serde_json::{Value, json};
use sim_effects::event::{self, LOCATION, LOCATIONS, SYSTEM, SYSTEMS};
use sim_effects::particle::walk::{accepts, flagged};
use sim_effects::table::{ARRAY, Effect, NONE as NONE_HANDLE};

/// An effect is listed for at most this many locations in one chain, and
/// systems in its list: a corrupt chain ends the answer, not the game.
const CHAIN_LIMIT: usize = 64;

/// The locations of the chain at `head`: each location's node word.
fn chain(m: &dyn GuestMemory, head: u32) -> Result<Vec<u16>, MemFault> {
    let mut out = Vec::new();
    let mut at = head;
    let array = m.u32(LOCATIONS)?;
    if array == 0 {
        return Ok(out);
    }
    let data = m.u32(array.wrapping_add(0x44))?;
    while at != NONE_HANDLE && out.len() < CHAIN_LIMIT {
        let location = data.wrapping_add((at & 0xffff).wrapping_mul(LOCATION));
        out.push(m.u16(location.wrapping_add(2))?);
        at = m.u32(location.wrapping_add(4))?;
    }
    Ok(out)
}

/// The handles of the chain at `head`, in chain order (newest first).
fn handles(m: &dyn GuestMemory, head: u32) -> Result<Vec<u32>, MemFault> {
    let mut out = Vec::new();
    let mut at = head;
    let array = m.u32(LOCATIONS)?;
    if array == 0 {
        return Ok(out);
    }
    let data = m.u32(array.wrapping_add(0x44))?;
    while at != NONE_HANDLE && out.len() < CHAIN_LIMIT {
        out.push(at);
        at = m.u32(data.wrapping_add((at & 0xffff).wrapping_mul(LOCATION)).wrapping_add(4))?;
    }
    Ok(out)
}

/// The handles of a chain whose element no longer holds them: the element's
/// salt word (`+0`) is 0 (free) or differs from the handle's high half (the
/// index was freed and reused). A stale handle's `nodes` are another
/// location's data.
fn stale(m: &dyn GuestMemory, handles: &[u32]) -> Result<Vec<u32>, MemFault> {
    let array = m.u32(LOCATIONS)?;
    if array == 0 {
        return Ok(Vec::new());
    }
    let data = m.u32(array.wrapping_add(0x44))?;
    let mut out = Vec::new();
    for &h in handles {
        let salt = m.u16(data.wrapping_add((h & 0xffff).wrapping_mul(LOCATION)))?;
        if salt == 0 || u32::from(salt) != h >> 16 {
            out.push(h);
        }
    }
    Ok(out)
}

/// The effect's running systems: `(handle, owning event, flag byte)`.
fn systems(m: &dyn GuestMemory, head: u32) -> Result<Vec<(u32, i32, u8)>, MemFault> {
    let mut out = Vec::new();
    let mut at = head;
    let array = m.u32(SYSTEMS)?;
    if array == 0 {
        return Ok(out);
    }
    let data = m.u32(array.wrapping_add(0x44))?;
    while at != NONE_HANDLE && out.len() < CHAIN_LIMIT {
        let system = data.wrapping_add((at & 0xffff).wrapping_mul(SYSTEM));
        out.push((at, m.u32(system.wrapping_add(0x14))? as i32, m.u8(system.wrapping_add(0xc))?));
        at = m.u32(system.wrapping_add(0x38))?;
    }
    Ok(out)
}

/// One particle system entry of the event (`0x38` bytes): its fields and
/// what the walk's filter does with the locations of its slot.
fn entry(m: &dyn GuestMemory, at: u32, heads: &[u32], name: &dyn Fn(u32) -> Option<String>) -> Result<Value, MemFault> {
    let particle = m.u32(at.wrapping_add(4))?;
    let slot = m.u32(at.wrapping_add(8))? as i32;
    let (environment, not_for, view) = (m.u16(at.wrapping_add(0xe))?, m.u16(at.wrapping_add(0x10))?, m.u16(at.wrapping_add(0x12))? as i16);
    let nodes = match usize::try_from(slot).ok().and_then(|s| heads.get(s)) {
        Some(&head) => Some(chain(m, head)?),
        None => None,
    };
    let (taken, refused, flagged_n) = match &nodes {
        Some(nodes) => {
            let taken = nodes.iter().filter(|&&n| accepts(view, flagged(n))).count();
            (taken, nodes.len() - taken, nodes.iter().filter(|&&n| flagged(n)).count())
        }
        None => (0, 0, 0),
    };
    Ok(json!({
        "particle": format!("{particle:08x}"),
        "particle_name": name(particle),
        "location": slot,
        "environment": environment,
        "not_for_view": not_for,
        "view_filter": view,
        "locations": nodes.as_ref().map(Vec::len),
        "flagged_locations": flagged_n,
        "accepted_locations": taken,
        "refused_locations": refused,
        // The walk ticks nothing for this system when it is true.
        "never_ticks": taken == 0 || environment == 3,
    }))
}

/// The string IDs of the definition's location names.
fn location_names(m: &dyn GuestMemory, definition: u32) -> Result<Vec<u32>, MemFault> {
    if definition == 0 {
        return Ok(Vec::new());
    }
    let count = m.u32(definition.wrapping_add(0xc))?.min(64);
    let at = m.u32(definition.wrapping_add(0x10))?;
    (0..count).map(|i| m.u32(at.wrapping_add(4 * i))).collect()
}

/// `world.effect_systems`'s answer.
pub fn effect_systems(m: &dyn GuestMemory, name: &dyn Fn(u32) -> Option<String>) -> Result<Value, MemFault> {
    effect_systems_with(m, name, &[])
}

/// [`effect_systems`] with the lookups [`lookups`] keeps: each effect carries
/// `creation_lookups`, the object rows made while its element's locations
/// were built (`0x178360`'s `ebp` is the element's address).
pub fn effect_systems_with(
    m: &dyn GuestMemory,
    name: &dyn Fn(u32) -> Option<String>,
    seen: &[engine::sim_anim::markers::seen::Seen],
) -> Result<Value, MemFault> {
    let pool = m.u32(ARRAY)?;
    if pool == 0 {
        return Ok(json!({"effects": []}));
    }
    let array = DatumArray::at(pool);
    let mut effects = Vec::new();
    let mut previous = None;
    while let Some(handle) = array.next_datum(m, previous)? {
        previous = Some(handle);
        let Some(at) = array.try_get(m, handle)? else { continue };
        let raw = |o: u32| m.u32(at.wrapping_add(o));
        let (tag, flags) = (raw(4)?, m.u16(at.wrapping_add(2))?);
        let (event_index, view_model, object) = (m.u16(at.wrapping_add(0x5c))? as i16, raw(0x58)?, raw(0x48)?);
        let heads: Vec<u32> = (0..Effect::LOCATION_SLOTS as u32).map(|s| raw(Effect::LOCATION_HEADS as u32 + 4 * s)).collect::<Result<_, _>>()?;
        let definition = event::definition(m, tag)?;
        // The definition's location names (`def +0xc` count, `+0x10` the
        // string IDs): `0x178360` looks each up on the object by this ID.
        let names = location_names(m, definition)?;
        let locations: Vec<Value> = heads
            .iter()
            .enumerate()
            .filter(|(_, h)| **h != NONE_HANDLE)
            .map(|(slot, &h)| {
                chain(m, h).and_then(|nodes| {
                    let handles = handles(m, h)?;
                    let stale = stale(m, &handles)?;
                    Ok(json!({
                        "stale_handles": stale.iter().map(|&x| format!("{x:08x}")).collect::<Vec<_>>(),
                        "slot": slot,
                        "handles": handles.iter().map(|&x| format!("{x:08x}")).collect::<Vec<_>>(),
                        "name_id": names.get(slot).map(|n| format!("{n:08x}")),
                        "nodes": nodes.iter().map(|n| format!("{n:04x}")).collect::<Vec<_>>(),
                    }))
                })
            })
            .collect::<Result<_, _>>()?;
        let live = systems(m, raw(0xfc)?)?;
        // The current event's entries (`event +0x30`/`+0x34`).
        let events = if definition == 0 { 0 } else { m.u32(definition.wrapping_add(0x14))? as i32 };
        let entries = if (0..events).contains(&i32::from(event_index)) {
            let ev = m.u32(definition.wrapping_add(0x18))?.wrapping_add((i32::from(event_index) as u32).wrapping_mul(event::EVENT));
            let count = m.u32(ev.wrapping_add(0x30))?.min(256);
            let first = m.u32(ev.wrapping_add(0x34))?;
            (0..count).map(|i| entry(m, first.wrapping_add(i * 0x38), &heads, name)).collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        effects.push(json!({
            "effect": format!("{:08x}", handle.raw()),
            "tag": format!("{tag:08x}"),
            "tag_name": name(tag),
            "flags": flags,
            "event": event_index,
            "object": format!("{object:08x}"),
            "view_model": format!("{view_model:08x}"),
            "locations": locations,
            "live_systems": live.iter().map(|&(h, owner, f)| json!({"system": format!("{h:08x}"), "event": owner, "flags": f})).collect::<Vec<_>>(),
            "entries": entries,
            "creation_lookups": lookups(&seen.iter().filter(|r| r.effect == at).cloned().collect::<Vec<_>>()),
        }));
    }
    Ok(json!({"effects": effects}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::datum::{SIGNATURE, layout};
    use guest_layout::testing::FakeGuest;

    const POOL: u32 = 0x10000;
    const DATA: u32 = 0x11000;
    const BITMAP: u32 = 0x12000;
    const LOC_POOL: u32 = 0x20000;
    const LOC_DATA: u32 = 0x21000;
    const SYS_POOL: u32 = 0x30000;
    const SYS_DATA: u32 = 0x31000;
    const TAG_TABLE: u32 = 0x40000;
    const DEF: u32 = 0x41000;
    const EVENTS: u32 = 0x42000;
    const ENTRIES: u32 = 0x43000;
    const TAG: u32 = 0xe100_0001;

    /// One effect (slot 0) of tag index 1, event 0, with location chain 0
    /// holding `nodes`, and one particle system entry at location 0 with
    /// the filter word `view`.
    fn world(nodes: &[u16], view: u16, environment: u16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(ARRAY, POOL).put_u32(POOL + layout::SIGNATURE, SIGNATURE);
        g.put_u32(POOL + layout::HIGH_WATER, 1).put_u32(POOL + layout::ELEMENT_SIZE, 0x190);
        g.put_u32(POOL + layout::DATA, DATA).put_u32(POOL + layout::BITMAP, BITMAP).put_u32(BITMAP, 1);
        g.put_u16(DATA, 0x8001).put_u16(DATA + 2, 0x20).put_u32(DATA + 4, TAG).put_u32(DATA + 0x48, 0xffff_ffff);
        g.put_u32(DATA + 0x58, 0xffff_ffff).put_u16(DATA + 0x5c, 0);
        for s in 0..32 {
            g.put_u32(DATA + 0x7c + 4 * s, 0xffff_ffff);
        }
        g.put_u32(DATA + 0xfc, 0xffff_ffff);
        g.put_u32(DATA + 0x7c, 0);
        g.put_u32(LOCATIONS, LOC_POOL).put_u32(LOC_POOL + 0x44, LOC_DATA);
        for (i, n) in nodes.iter().enumerate() {
            let at = LOC_DATA + i as u32 * LOCATION;
            let next = if i + 1 < nodes.len() { i as u32 + 1 } else { 0xffff_ffff };
            g.put_u16(at + 2, *n).put_u32(at + 4, next);
        }
        g.put_u32(SYSTEMS, SYS_POOL).put_u32(SYS_POOL + 0x44, SYS_DATA);
        g.put_u32(event::TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEF);
        g.put_u32(DEF + 0xc, 1).put_u32(DEF + 0x10, DEF + 0x800).put_u32(DEF + 0x800, 0x0f00_2720);
        g.put_u32(DEF + 0x14, 1).put_u32(DEF + 0x18, EVENTS);
        g.put_u32(EVENTS + 0x30, 1).put_u32(EVENTS + 0x34, ENTRIES);
        g.put_u32(ENTRIES + 4, 0xe200_0002).put_u32(ENTRIES + 8, 0);
        g.put_u16(ENTRIES + 0xe, environment).put_u16(ENTRIES + 0x10, 0).put_u16(ENTRIES + 0x12, view);
        g
    }

    fn names(d: u32) -> Option<String> {
        (d == 0xe200_0002).then(|| "fx\\flash".into())
    }

    /// The Halo 1 conversion's filter word 0 takes the unflagged locations
    /// only: with every location flagged (a view-model's), none is taken.
    #[test]
    fn a_system_whose_filter_takes_no_location_never_ticks() {
        let v = effect_systems(&world(&[0x8003, 0x8004], 0, 0), &names).unwrap();
        let e = &v["effects"][0]["entries"][0];
        assert_eq!((e["locations"].as_i64(), e["flagged_locations"].as_i64()), (Some(2), Some(2)));
        assert_eq!((e["accepted_locations"].as_i64(), e["refused_locations"].as_i64()), (Some(0), Some(2)));
        assert_eq!(e["never_ticks"], true);
        assert_eq!(e["particle_name"], "fx\\flash");
    }

    #[test]
    fn the_flagged_filter_takes_the_flagged_and_mode_three_takes_all() {
        let nodes = [0x8003, 0x0004, 0xffff];
        let one = |view| effect_systems(&world(&nodes, view, 0), &names).unwrap()["effects"][0]["entries"][0]["accepted_locations"].as_i64();
        assert_eq!(one(1), Some(1));
        assert_eq!(one(3), Some(3));
        assert_eq!(one(0), Some(2));
        assert_eq!(one(2), Some(2));
    }

    #[test]
    fn environment_three_never_ticks_and_the_effect_is_named() {
        let v = effect_systems(&world(&[0x0004], 0, 3), &names).unwrap();
        assert_eq!(v["effects"][0]["entries"][0]["never_ticks"], true);
        assert_eq!(v["effects"][0]["locations"][0]["nodes"][0], "0004");
        assert_eq!(v["effects"][0]["locations"][0]["name_id"], "0f002720");
        assert_eq!(v["effects"][0]["event"], 0);
    }

    #[test]
    fn a_handle_whose_element_was_freed_or_reused_is_stale() {
        // The head is handle 0 (salt 0): the element's salt word is 0 (free).
        let mut g = world(&[0x0004], 0, 0);
        let v = effect_systems(&g, &names).unwrap();
        assert_eq!(v["effects"][0]["locations"][0]["stale_handles"][0], "00000000");
        // Salted 0x7001 with a handle of salt 0x7001: live.
        g.put_u32(DATA + 0x7c, 0x7001_0000).put_u16(LOC_DATA, 0x7001);
        let v = effect_systems(&g, &names).unwrap();
        assert!(v["effects"][0]["locations"][0]["stale_handles"].as_array().unwrap().is_empty());
        // The element reused under a newer salt: the old handle is stale.
        g.put_u16(LOC_DATA, 0x7003);
        let v = effect_systems(&g, &names).unwrap();
        assert_eq!(v["effects"][0]["locations"][0]["stale_handles"][0], "70010000");
    }

    #[test]
    fn no_effects_array_is_an_empty_answer() {
        let mut g = FakeGuest::new();
        // The effects array's pointer is XBE static data, always mapped; zero means no array.
        g.map(0x4ea93c, 4);
        assert_eq!(effect_systems(&g, &names).unwrap(), json!({"effects": []}));
    }
}

/// `world.effect_systems`' `marker_lookups`: the lookups effect creation made
/// (`engine::sim_anim::markers::seen`), oldest first. An `object` row is
/// `b8d30` on `object`; a `first_person` row is the first-person lookup's call
/// of the wrapper `1d90b0` with its node remap table (`object` is the render
/// model's tag handle there). `node` is the first record's node word as
/// written; `raw_node` and `remap_entry` show what the remap turned it into.
pub fn lookups(rows: &[engine::sim_anim::markers::seen::Seen]) -> Value {
    use engine::sim_anim::markers::seen::Kind;
    let hex = |v: u32| format!("{v:08x}");
    Value::Array(
        rows.iter()
            .map(|r| {
                let mut row = json!({
                    "kind": match r.kind { Kind::Object => "object", Kind::FirstPerson => "first_person" },
                    "caller": hex(r.caller),
                    "effect_element": hex(r.effect),
                    "object": hex(r.object),
                    "name_id": hex(r.name),
                    "capacity": r.capacity,
                    "count": r.count,
                    "node": r.node.map(|n| format!("{n:04x}")),
                });
                if r.kind == Kind::FirstPerson {
                    row["raw_node"] = json!(r.raw_node);
                    row["remap"] = json!(hex(r.remap));
                    row["remap_entry"] = json!(r.remap_entry.map(hex));
                    row["remap_head"] = json!(r.remap_head.iter().map(|&w| hex(w)).collect::<Vec<_>>());
                }
                row
            })
            .collect(),
    )
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
    use engine::sim_anim::markers::seen::{Kind, Seen};

    #[test]
    fn a_first_person_row_shows_the_remap_a_node_went_through() {
        let rows = [
            Seen { kind: Kind::Object, caller: 0x1784c6, effect: 0xe000, object: 0xe28a001b, name: 0x0f00_2720, capacity: 16, count: 0, node: None, raw_node: None, remap: 0, remap_entry: None, remap_head: vec![] },
            Seen { kind: Kind::FirstPerson, caller: 0x166390, effect: 0, object: 0xe200_0123, name: 0x0f00_2720, capacity: 15, count: 1, node: Some(0xffff), raw_node: Some(0), remap: 0x5000, remap_entry: Some(0xffff_ffff), remap_head: vec![0xffff_ffff, 1] },
        ];
        let v = lookups(&rows);
        assert_eq!(v[0]["kind"], "object");
        assert_eq!(v[0]["count"], 0);
        assert!(v[0]["node"].is_null());
        assert!(v[0].get("remap").is_none());
        assert_eq!(v[1]["node"], "ffff");
        assert_eq!(v[1]["raw_node"], 0);
        assert_eq!(v[1]["remap_entry"], "ffffffff");
        assert_eq!(v[1]["remap_head"][1], "00000001");
    }
}

/// `world.effect_systems`' `location_changes`: the effect locations
/// `0x1785c0` made (the record's node word before it, the flag argument,
/// the effect element, the slot, the handle returned) and the ones `0x16ba40`
/// freed (the handle and the caller), oldest first
/// (`engine::sim_anim::markers::seen::changes`).
pub fn location_changes(rows: &[engine::sim_anim::markers::seen::Change]) -> Value {
    use engine::sim_anim::markers::seen::Change;
    let hex = |v: u32| format!("{v:08x}");
    Value::Array(
        rows.iter()
            .map(|c| match *c {
                Change::Made { record_node, flag, effect, slot, handle } => json!({
                    "change": "made",
                    "record_node": format!("{record_node:04x}"),
                    "flag": flag,
                    "effect_element": hex(effect),
                    "slot": slot,
                    "handle": hex(handle),
                }),
                Change::Freed { handle, caller } => json!({
                    "change": "freed",
                    "handle": hex(handle),
                    "caller": hex(caller),
                }),
                Change::Ended { effect, unlink, caller } => json!({
                    "change": if unlink { "unlink" } else { "delete" },
                    "effect": hex(effect),
                    "caller": hex(caller),
                }),
                Change::Start { effect, ref heads } => json!({
                    "change": "start",
                    "effect": hex(effect),
                    "heads": heads.iter().map(|&h| hex(h)).collect::<Vec<_>>(),
                }),
            })
            .collect(),
    )
}

#[cfg(test)]
mod change_tests {
    use super::*;
    use engine::sim_anim::markers::seen::Change;

    #[test]
    fn made_and_freed_locations_read_back_as_hex() {
        let v = location_changes(&[
            Change::Made { record_node: 7, flag: true, effect: 0xe000, slot: 1, handle: 0xe6ac_0001 },
            Change::Freed { handle: 0xe6ab_0000, caller: 0x0017_7800 },
            Change::Start { effect: 0xe6a6_0001, heads: vec![0, 0xffff_ffff] },
        ]);
        assert_eq!(v[2]["change"], "start");
        assert_eq!(v[2]["heads"][1], "ffffffff");
        assert_eq!(v[0]["change"], "made");
        assert_eq!(v[0]["record_node"], "0007");
        assert_eq!(v[0]["flag"], true);
        assert_eq!(v[0]["handle"], "e6ac0001");
        assert_eq!(v[1]["change"], "freed");
        assert_eq!(v[1]["caller"], "00177800");
    }
}
