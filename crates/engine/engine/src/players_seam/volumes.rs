//! Decode scenario switch volumes and attach them to the world's objects.

use guest_layout::memory::{GuestMemory, MemFault};
use map::scenario_layout::cluster_switch;
use sim_collision::layout::BSP_INDEX;
use sim_objects::{ObjectCore, ObjectRecord};
use sim_players::system::{NONE, Stores, volumes};
use std::ops::Range;

const SCENARIO: u32 = 0x004e_0350;
const OBJECT_NAMES: u32 = 0x004d_e2d0;
const TAGS: u32 = 0x004e_3b44;
const ONE: u32 = 0x0045_dbc0;
/// Set by `0x12b850` until the queued switch is serviced.
const BSP_PENDING: u32 = 0x0054_7f73;

fn words(m: &dyn GuestMemory, addr: u32) -> Result<[u32; 3], MemFault> {
    Ok([m.u32(addr)?, m.u32(addr.wrapping_add(4))?, m.u32(addr.wrapping_add(8))?])
}

fn node_pose(object: &ObjectRecord, node: i16) -> [u32; 13] {
    let first = i32::from(object.field(ObjectCore::NODES_OFFSET)) + i32::from(node) * 0x34;
    let first = usize::try_from(first).expect("trigger volume node precedes the object body");
    let data = &object.body[first..first + 0x34];
    std::array::from_fn(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()))
}

/// Only the first controlled player requests a switch. Wait until the
/// entire team occupies the destination's fully resident cluster range.
/// A passenger uses the vehicle's location. Reject stale links, cycles
/// and locations still being rebuilt after a switch or revert.
fn team_inside(st: &Stores<'_>, unit: u32, active: u16, clusters: Range<u16>) -> bool {
    let mut units = st.players.iter().map(|(_, p)| p.unit()).filter(|&u| u != NONE);
    if active == u16::MAX || units.next() != Some(unit) {
        return false;
    }
    std::iter::once(unit).chain(units).all(|mut raw| {
        for _ in 0..st.objects.capacity() {
            let Some(object) = st.objects.by_raw(raw) else {
                return false;
            };
            if let Some(parent) = object.field(ObjectCore::PARENT).get() {
                raw = parent;
                continue;
            }
            let [_, _, _, _, lo, hi, a, b] = object.field(ObjectCore::LOCATION);
            return u16::from_le_bytes([a, b]) == active
                && clusters.contains(&u16::from_le_bytes([lo, hi]));
        }
        false
    })
}

/// Test the player's unit against a scenario BSP switch volume.
pub fn inside(m: &dyn GuestMemory, st: &Stores<'_>, id: u32, unit: u32) -> Result<bool, MemFault> {
    let scenario = m.u32(SCENARIO)?;
    let record = m.u32(scenario.wrapping_add(0x10c))?.wrapping_add(id.wrapping_mul(0x44));
    let name = m.u16(record.wrapping_add(4))? as i16;
    let attachment = if name == -1 {
        if cluster_switch::tagged(m.u16(record.wrapping_add(cluster_switch::FIRST as u32))?) {
            let mut row = [0; cluster_switch::SIZE];
            m.read(record, &mut row)?;
            let Some(clusters) = cluster_switch::range(&row) else {
                return Ok(false);
            };
            return Ok(m.u8(BSP_PENDING)? == 0 && team_inside(st, unit, m.u16(BSP_INDEX)?, clusters));
        }
        None
    } else {
        if !(0..0x280).contains(&name) {
            return Ok(false);
        }
        let handle = m.u32(m.u32(OBJECT_NAMES)?.wrapping_add(u32::from(name as u16) * 4))?;
        if handle == NONE {
            return Ok(false);
        }
        let object = st.object(handle).expect("trigger volume attachment requires a live object");
        let index = object.field(ObjectCore::DEFINITION).raw() & 0xffff;
        let definition = m.u32(m.u32(TAGS)?.wrapping_add(index * 0x10 + 8))?;
        let marker = crate::hs_runtime::volume_marker(
            m,
            m.u32(definition.wrapping_add(0x38))?,
            m.u32(record.wrapping_add(8))?,
        )?;
        if marker == -1 {
            return Ok(false);
        }
        Some((object, marker as i16))
    };
    let one = m.u32(ONE)?;
    let axes = volumes::axes(
        words(m, record.wrapping_add(0x18))?,
        words(m, record.wrapping_add(0xc))?,
        words(m, record.wrapping_add(0x24))?,
        one,
    );
    let matrix = if let Some((object, node)) = attachment {
        crate::fog_layers::compose(&node_pose(object, node), &axes)
    } else {
        axes
    };
    if f32::from_bits(matrix[0]) == 0.0 {
        return Ok(false);
    }
    let center = st.object(unit).expect("trigger volume test requires a live unit").field(ObjectCore::BOUND_CENTER);
    let extents = words(m, record.wrapping_add(0x30))?.map(f32::from_bits);
    Ok(volumes::contains(matrix, extents, center, f32::from_bits(one)))
}

#[cfg(test)]
mod tests;
