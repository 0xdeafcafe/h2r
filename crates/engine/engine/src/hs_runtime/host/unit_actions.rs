//! The attachment touches of a unit's hidden bit (`set_hidden`:
//! `0x000b9c60`, with the attachment refresh `0x000bef30` and the presence
//! tests `0x000b9ce0`, `0x000b9d20`; docs/formats/hs/hs_vm.md, "Builtins in
//! Rust"). The light link `0x000c2d00` makes guest calls, so the refresh
//! answers the lights it would link and the driver links them
//! (`hs_runtime::light_link`).
//!
//! The unit action requests (`0x000e6900` and its handlers, the seat entry
//! `0xea830`, the exit `0xeab80`, the leave `0xeaea0`) are not here: the
//! builtins that make them (`vehicle_load_magic`, `vehicle_unload`) are
//! guest calls to the retail leaf (`sim_script::natives::guest_calls`).
//!
//! The bodies are the object pool's (`[0x004e0300]`, its data at `+0x44`,
//! twelve bytes a slot, the body pointer at `+8`) and the fields are the
//! retail offsets the disassembly reads.

use guest_layout::memory::{GuestMemory, MemFault};

use super::leaves::object_body;
use super::unit_lists::{object_lights, record_prediction, unlink_light};

/// The object array pointer (`[0x004e0300]`).
const OBJECTS: u32 = 0x004e_0300;

/// `0x000b9d20(unit)`: bit 6 of the slot flag byte (`+2`) of the root of
/// the unit's parent chain (body `+0x14`); the unit itself when it has no
/// parent.
fn root_present(m: &mut dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut root = u32::MAX;
    let mut handle = unit;
    for _ in 0..=u16::MAX as u32 {
        if handle == u32::MAX {
            break;
        }
        root = handle;
        let body = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
        handle = m.u32(body.wrapping_add(0x14))?;
    }
    let slot = data.wrapping_add((root & 0xffff).wrapping_mul(12));
    Ok(m.u8(slot.wrapping_add(2))? >> 6 & 1 != 0)
}

/// `0x000b9ce0(object: ecx)`: whether the object or any ancestor on its
/// parent chain (`+0x14`) is marked for deletion (slot flag byte `+2`,
/// bit 4) or hidden (body `+4`, bit 0).
fn marked(m: &mut dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut handle = object;
    for _ in 0..=u16::MAX as u32 {
        let slot = data.wrapping_add((handle & 0xffff).wrapping_mul(12));
        let body = m.u32(slot.wrapping_add(8))?;
        if m.u8(slot.wrapping_add(2))? & 0x10 != 0 || m.u8(body.wrapping_add(4))? & 1 != 0 {
            return Ok(true);
        }
        handle = m.u32(body.wrapping_add(0x14))?;
        if handle == u32::MAX {
            return Ok(false);
        }
    }
    Ok(false)
}

/// `0x000bef30(object, lights, light lists, recurse, ignore removal)`: the
/// attachment refresh. Unless it ignores removal, an object that
/// [`marked`] answers for ends it; with it, an object whose slot is marked
/// for deletion or whose body is hidden does. With body `+4` bit 4, each of
/// the attachment records (`+0x11e`, count `+0x11c >> 3`, 8 bytes: a type
/// byte, a light datum) of type 0 with a light unlinks it from the light
/// lists (`0xc3220`, with `lights`, ported in `unit_lists`) and links it
/// back (`0xc2d00`, with `links`: the light goes on it); bit 6 is the object
/// lights `0xc1720` (`unit_lists::object_lights`, its lights on `links`). Then the first child
/// (`+0x10`) recursively with `(lights, lists, 1, ignore)` and, with
/// `recurse`, the next sibling (`+0xc`) in the same call. A light link is
/// the only thing a pass with `lights` clear does, so the lights to link
/// keep the order the walk reaches them in.
pub(super) fn refresh_attachments(
    m: &mut dyn GuestMemory,
    object: u32,
    lights: bool,
    mut links: Option<&mut Vec<u32>>,
    recurse: bool,
    ignore: bool,
) -> Result<(), MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut object = object;
    for _ in 0..=u16::MAX as u32 {
        let slot = data.wrapping_add((object & 0xffff).wrapping_mul(12));
        let body = m.u32(slot.wrapping_add(8))?;
        if ignore {
            if m.u8(slot.wrapping_add(2))? & 0x10 != 0 || m.u8(body.wrapping_add(4))? & 1 != 0 {
                return Ok(());
            }
        } else if marked(m, object)? {
            return Ok(());
        }
        let flags = m.u32(body.wrapping_add(4))?;
        if flags >> 4 & 1 != 0 {
            let count = (i32::from(m.u16(body.wrapping_add(0x11c))? as i16) as u32) >> 3;
            let mut record = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x11e))? as i16) as u32);
            for _ in 0..(count as i32).max(0) {
                let light = m.u32(record.wrapping_add(4))?;
                if m.u8(record)? == 0 && light != u32::MAX {
                    if lights {
                        unlink_light(m, light)?;
                    }
                    if let Some(links) = links.as_deref_mut() {
                        links.push(light);
                    }
                }
                record = record.wrapping_add(8);
            }
        }
        if flags >> 6 & 1 != 0 {
            object_lights(m, object, lights, links.as_deref_mut())?;
        }
        let child = m.u32(body.wrapping_add(0x10))?;
        if child != u32::MAX {
            refresh_attachments(m, child, lights, links.as_deref_mut(), true, true)?;
        }
        if !recurse {
            return Ok(());
        }
        let next = m.u32(body.wrapping_add(0xc))?;
        if next == u32::MAX {
            return Ok(());
        }
        object = next;
    }
    Ok(())
}

/// `0x000b9c60(unit: eax, on)`: set or clear bit 0 of the body's `+0x4`
/// flags — the attached-to-parent bit. Setting it on a unit that has it,
/// or clearing it on one without, answers nothing; the touches the change
/// makes are [`refresh_attachments`] (`0xbef30`), gated on the root of the
/// unit's chain being present ([`root_present`]), and [`record_prediction`]
/// (`0xb8b70`). Clearing the bit with lights to link answers them without
/// the prediction record: the driver links them in order, then records it
/// (`hs_runtime::light_link`).
pub(super) fn set_attached(m: &mut dyn GuestMemory, unit: u32, on: bool) -> Result<Option<Vec<u32>>, MemFault> {
    let body = object_body(m, unit)?;
    let flags = m.u32(body.wrapping_add(4))?;
    if on {
        if flags & 1 != 0 {
            return Ok(None);
        }
        if root_present(m, unit)? {
            refresh_attachments(m, unit, true, None, false, false)?;
        }
        m.set_u32(body.wrapping_add(4), flags | 1)?;
    } else {
        if flags & 1 == 0 {
            return Ok(None);
        }
        m.set_u32(body.wrapping_add(4), flags & !1)?;
        if root_present(m, unit)? {
            let mut links = Vec::new();
            refresh_attachments(m, unit, false, Some(&mut links), false, false)?;
            if !links.is_empty() {
                return Ok(Some(links));
            }
        }
    }
    record_prediction(m, unit)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// The object pool and one body.
    const ARRAY: u32 = 0x0062_0000;
    const SLOTS: u32 = 0x0062_1000;
    const BODY: u32 = 0x0063_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x004e_0000, 0x1_0000);
        g.put_u32(OBJECTS, ARRAY).put_u32(ARRAY + 0x44, SLOTS);
        g.map(SLOTS, 0x1000).map(BODY, 0x1000);
        g.put_u32(SLOTS + 8, BODY);
        g
    }

    #[test]
    fn the_root_of_the_parent_chain_answers_the_presence_bit() {
        let mut g = guest();
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x14, 1);
        g.put_u32(BODY + 0x400 + 0x14, u32::MAX);
        g.put_u8(SLOTS + 12 + 2, 0x40);
        assert!(root_present(&mut g, 0).unwrap());
        g.put_u8(SLOTS + 12 + 2, 0x00);
        assert!(!root_present(&mut g, 0).unwrap());
    }

    /// The unit (slot 0, `BODY`) with one child (slot 1, `BODY + 0x400`)
    /// whose attachment records lie in unmapped memory, so a refresh that
    /// reaches them faults: the way to see how far the refresh went.
    fn parent_with_a_child_that_faults(g: &mut FakeGuest) {
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x14, u32::MAX).put_u32(BODY + 0x10, 1).put_u32(BODY + 0xc, u32::MAX);
        g.put_u32(BODY + 0x400 + 0x14, u32::MAX).put_u32(BODY + 0x400 + 0x10, u32::MAX);
        g.put_u32(BODY + 0x400 + 0xc, u32::MAX).put_u32(BODY + 0x400 + 4, 0x10);
        g.put_u16(BODY + 0x400 + 0x11c, 8).put_u16(BODY + 0x400 + 0x11e, 0x7fff);
    }

    #[test]
    fn the_attachment_refresh_reaches_the_children_unless_the_object_is_hidden_or_deleted() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        assert!(refresh_attachments(&mut g, 0, true, None, false, false).is_err(), "the child's records are read");
        g.put_u8(BODY + 4, 1);
        assert!(refresh_attachments(&mut g, 0, true, None, false, false).is_ok(), "a hidden object ends it");
        assert!(refresh_attachments(&mut g, 0, true, None, false, true).is_ok(), "also when removal is ignored");
        g.put_u8(BODY + 4, 0).put_u8(SLOTS + 2, 0x10);
        assert!(refresh_attachments(&mut g, 0, true, None, false, true).is_ok(), "a deleted slot ends it");
        assert!(refresh_attachments(&mut g, 0, true, None, false, false).is_ok());
    }

    #[test]
    fn the_attachment_refresh_asks_the_whole_parent_chain_unless_removal_is_ignored() {
        let mut g = guest();
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x400 + 0x14, 0).put_u32(BODY + 0x14, u32::MAX);
        g.put_u32(BODY + 0x400 + 0x10, u32::MAX).put_u32(BODY + 0x400 + 0xc, u32::MAX);
        g.put_u32(BODY + 0x400 + 4, 0x10).put_u16(BODY + 0x400 + 0x11c, 8).put_u16(BODY + 0x400 + 0x11e, 0x7fff);
        assert!(refresh_attachments(&mut g, 1, true, None, false, true).is_err(), "ignoring removal reads the records");
        assert!(refresh_attachments(&mut g, 1, true, None, false, false).is_err());
        g.put_u8(BODY + 4, 1);
        assert!(refresh_attachments(&mut g, 1, true, None, false, false).is_ok(), "a hidden parent ends it");
        assert!(refresh_attachments(&mut g, 1, true, None, false, true).is_err(), "unless removal is ignored");
    }

    #[test]
    fn the_attachment_refresh_walks_the_siblings_only_when_asked() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        // Slot 1 is the unit's sibling instead of its child.
        g.put_u32(BODY + 0x10, u32::MAX).put_u32(BODY + 0xc, 1);
        assert!(refresh_attachments(&mut g, 0, true, None, false, false).is_ok());
        assert!(refresh_attachments(&mut g, 0, true, None, true, false).is_err());
    }

    #[test]
    fn hiding_a_unit_touches_the_attachments_when_the_root_is_present_and_sets_the_bit() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        assert!(set_attached(&mut g, 0, true).is_ok(), "no root, no touch");
        assert_eq!(g.u8(BODY + 4).unwrap() & 1, 1);
        g.put_u8(BODY + 4, 0).put_u8(SLOTS + 2, 0x40);
        assert!(set_attached(&mut g, 0, true).is_err(), "the touch reaches the child");
        g.put_u8(BODY + 4, 1).put_u8(SLOTS + 2, 0x40);
        assert!(set_attached(&mut g, 0, false).is_err(), "the unhide touches the child too");
        assert_eq!(g.u8(BODY + 4).unwrap() & 1, 0, "the bit is cleared before the touch");
    }

    #[test]
    fn unhiding_a_unit_with_attachment_lights_answers_them_to_link_and_holds_the_record() {
        let mut g = guest();
        g.put_u8(SLOTS + 2, 0x40);
        g.put_u32(BODY + 4, 0x11).put_u32(BODY + 0x14, u32::MAX).put_u32(BODY + 0x10, u32::MAX);
        g.put_u32(BODY + 0xc, u32::MAX);
        g.put_u16(BODY + 0x11c, 16).put_u16(BODY + 0x11e, 0x200);
        // Two records: a light, a record of another type, and the light's datum.
        g.put_u8(BODY + 0x200, 0).put_u32(BODY + 0x204, 0x0005_0003);
        g.put_u8(BODY + 0x208, 1).put_u32(BODY + 0x20c, 0x0005_0004);
        assert_eq!(set_attached(&mut g, 0, false).unwrap(), Some(vec![0x0005_0003]));
        assert_eq!(g.u8(BODY + 4).unwrap() & 1, 0, "the bit is cleared before the walk");
    }
}
