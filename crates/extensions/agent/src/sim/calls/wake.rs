//! [`Call::WakeNear`]: wake the objects near live collision hulls that
//! changed (docs/engine/sim-havok/havok-structure.md, "Waking").
//!
//! A sleeping Havok island skips collide, so a body resting on a hull that
//! went away floats and one resting under a hull that came ignores it. An
//! awake island asks the level's collection for its keys every step, so
//! waking is enough. Retail's own wake (`0x1ed340`) is `OBJECT_WAKE` on the
//! object plus the physics component's wake-all (`HAVOK_COMPONENT_WAKE`);
//! this makes both calls for each object whose bounding sphere, grown by
//! [`MARGIN`], touches a box.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::points::{HAVOK_COMPONENT_WAKE, OBJECTS, OBJECT_WAKE, PHYSICS_COMPONENTS};
use guest_layout::{GuestMemory, MemFault};
use serde_json::json;

use super::{Outcome, unavailable};

pub const GUEST_CALLS: &[u32] = &[OBJECT_WAKE.base, HAVOK_COMPONENT_WAKE.base];

/// An axis-aligned box: its smallest and largest corners.
pub type Aabb = ([f32; 3], [f32; 3]);

/// World units a sphere may sit outside a box and still be woken: a body
/// resting on a face is just outside it.
pub const MARGIN: f32 = 1.0;

const ELEMENT: u32 = 12;
/// Offsets in a datum array's header (`guest_layout::DatumArray`).
const HIGH_WATER: u32 = 0x38;
const DATA: u32 = 0x44;
const BITMAP: u32 = 0x48;
/// Offsets in an object body (`guest_layout::Object`).
const BOUND_RADIUS: u32 = 0x3c;
const POSITION: u32 = 0x64;
const PHYSICS: u32 = 0xb4;
/// A physics component's size (docs/engine/sim-havok/havok-runtime.md).
const COMPONENT_SIZE: u32 = 0xa0;

/// What one object needs: its salted handle and its physics component's
/// address, when it has a live one.
pub type Wake = (u32, Option<u32>);

fn touches(centre: [f32; 3], radius: f32, (lo, hi): &Aabb) -> bool {
    let reach = radius + MARGIN;
    let mut d2 = 0.0f32;
    for k in 0..3 {
        let d = (lo[k] - centre[k]).max(centre[k] - hi[k]).max(0.0);
        d2 += d * d;
    }
    d2 <= reach * reach
}

/// The component `index` names, when the components array holds it live.
fn component(m: &dyn GuestMemory, index: u32) -> Result<Option<u32>, MemFault> {
    if index == u32::MAX {
        return Ok(None);
    }
    let header = m.u32(PHYSICS_COMPONENTS.base)?;
    let slot = index & 0xffff;
    if header == 0 || slot as i32 >= m.i32(header.wrapping_add(HIGH_WATER))? {
        return Ok(None);
    }
    let bitmap = m.u32(header.wrapping_add(BITMAP))?;
    if m.u32(bitmap.wrapping_add((slot >> 5) * 4))? & (1 << (slot & 31)) == 0 {
        return Ok(None);
    }
    let data = m.u32(header.wrapping_add(DATA))?;
    Ok(Some(data.wrapping_add(slot.wrapping_mul(COMPONENT_SIZE))))
}

/// The live objects whose sphere touches any of `boxes`, in slot order.
pub fn select(m: &dyn GuestMemory, boxes: &[Aabb]) -> Result<Vec<Wake>, MemFault> {
    let header = m.u32(OBJECTS.base)?;
    if header == 0 || boxes.is_empty() {
        return Ok(Vec::new());
    }
    let high = m.i32(header.wrapping_add(HIGH_WATER))?.max(0) as u32;
    let (data, bitmap) = (m.u32(header.wrapping_add(DATA))?, m.u32(header.wrapping_add(BITMAP))?);
    let mut live = Vec::new();
    guest_layout::datum_array::each_slot::<_, { ELEMENT as usize }>(m, data, bitmap, high, |slot, salt, element| {
        if let Some(e) = element {
            let body = u32::from_le_bytes([e[8], e[9], e[10], e[11]]);
            if body != 0 {
                live.push(((u32::from(salt) << 16) | slot, body));
            }
        }
    })?;
    let mut out = Vec::new();
    for (handle, body) in live {
        let at = |o: u32| body.wrapping_add(o);
        let centre = [m.f32(at(POSITION))?, m.f32(at(POSITION + 4))?, m.f32(at(POSITION + 8))?];
        let radius = m.f32(at(BOUND_RADIUS))?;
        if !radius.is_finite() || centre.iter().any(|v| !v.is_finite()) {
            continue;
        }
        if boxes.iter().any(|b| touches(centre, radius, b)) {
            out.push((handle, component(m, m.u32(at(PHYSICS))?)?));
        }
    }
    Ok(out)
}

/// [`Call::WakeNear`]: select, then wake each object and its component.
pub(super) async fn run(cx: &Cx, boxes: &[Aabb]) -> Result<Outcome, EntryError> {
    let woken = match cx.read(|m| select(m, boxes)) {
        Ok(w) => w,
        Err(e) => return Ok(Err(unavailable(format!("cannot read the object table at {:#x}", e.addr)))),
    };
    let mut components = 0;
    for &(handle, component) in &woken {
        cx.call(GuestCall::new(OBJECT_WAKE.base).eax(handle)).await?;
        if let Some(component) = component {
            cx.call(GuestCall::new(HAVOK_COMPONENT_WAKE.base).esi(component)).await?;
            components += 1;
        }
    }
    Ok(Ok(json!({ "objects": woken.len(), "components": components })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const OBJ_HDR: u32 = 0x1_0000;
    const SLOTS: u32 = 0x1_1000;
    const BITS: u32 = 0x1_2000;
    const BODIES: u32 = 0x2_0000;
    const COMP_HDR: u32 = 0x3_0000;
    const COMP_DATA: u32 = 0x3_1000;
    const COMP_BITS: u32 = 0x3_2000;

    fn body(slot: u32) -> u32 {
        BODIES + slot * 0x1000
    }

    /// Slots: 0 inside the box with component 1, 1 outside, 2 inside with
    /// no component, 3 free, 4 just inside the margin.
    fn world() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(OBJECTS.base, OBJ_HDR).put_u32(OBJ_HDR + HIGH_WATER, 5);
        g.put_u32(OBJ_HDR + DATA, SLOTS).put_u32(OBJ_HDR + BITMAP, BITS);
        g.put_u32(BITS, 0b10111);
        for (slot, salt, pos, comp) in [
            (0u32, 0x11u16, [5.0f32, 5.0, 5.0], 1u32),
            (1, 0x12, [50.0, 5.0, 5.0], 1),
            (2, 0x13, [6.0, 6.0, 6.0], u32::MAX),
            (3, 0, [5.0, 5.0, 5.0], 1),
            (4, 0x15, [11.5, 5.0, 5.0], 0xab00_0000),
        ] {
            let e = SLOTS + slot * ELEMENT;
            g.put_u16(e, salt).put_u32(e + 8, if salt == 0 { 0 } else { body(slot) });
            for (k, v) in pos.iter().enumerate() {
                g.put_f32(body(slot) + POSITION + 4 * k as u32, *v);
            }
            g.put_f32(body(slot) + BOUND_RADIUS, 0.5).put_u32(body(slot) + PHYSICS, comp);
        }
        g.put_u32(PHYSICS_COMPONENTS.base, COMP_HDR);
        g.put_u32(COMP_HDR + HIGH_WATER, 2).put_u32(COMP_HDR + DATA, COMP_DATA).put_u32(COMP_HDR + BITMAP, COMP_BITS);
        g.put_u32(COMP_BITS, 0b10);
        g
    }

    const BOX: Aabb = ([0.0; 3], [10.0; 3]);

    #[test]
    fn objects_in_reach_wake_with_their_components() {
        let woken = select(&world(), &[BOX]).unwrap();
        assert_eq!(
            woken,
            [
                (0x11 << 16, Some(COMP_DATA + COMPONENT_SIZE)),
                (0x13 << 16 | 2, None),
                // 1.0 outside the box, radius 0.5, margin 1.0: touches; the
                // component slot is free, so none.
                (0x15 << 16 | 4, None),
            ]
        );
    }

    #[test]
    fn an_object_beyond_the_margin_and_a_free_slot_stay_asleep() {
        let woken = select(&world(), &[BOX]).unwrap();
        assert!(woken.iter().all(|&(h, _)| h != 0x12 << 16 | 1 && h & 0xffff != 3));
    }

    #[test]
    fn no_boxes_select_nothing() {
        assert!(select(&world(), &[]).unwrap().is_empty());
    }
}
