//! `sim.lights` (docs/extensions/agent/agent-api-checks.md, "sim.lights"):
//! the live dynamic lights, read now from the guest's lights array
//! (`[0x4e030c]`, `0x110` bytes an element) and from the sim's own light
//! table (`sim_objects::store::LIGHTS`, through `sim_bridge::world::lights`).
//!
//! Each guest light gives the fields the light walk and the frame's light
//! pass read: its flags, definition, creation tick, owner and marker
//! parent, world position, bounds, radius, intensity, weight and colours.
//! `in_store` says whether the sim's table holds the same handle: the two
//! copies agree at every tick boundary, so a light in one and not the
//! other is a seam that lost a write. The answer takes no parameters.

use agent_proto::{RpcError, code};
use engine::render::light::{self, LightRecord, RECORD_SIZE};
use guest_layout::datum::DatumArray;
use guest_layout::GuestMemory;
use serde_json::{Value, json};

/// The agent method.
pub const METHOD: &str = agent_proto::method::SIM_LIGHTS;

/// Offsets the sim's record update writes (`sim_objects::lights::record::at`).
const INTENSITY: usize = 0xc4;
const WEIGHT: usize = 0xd0;
const RADIUS: usize = 0xec;
/// The visible-light gather's inputs (`0x00132a30`, `0x000c3140`): the
/// pass stamp, the first cluster reference word.
const STAMP: usize = 0x0c;
const CLUSTER: usize = 0x48;
/// The sphere the frame's light fields measure the camera's distance to
/// (`0x000c12d0`): centre `+0x28`, radius `+0x34`, written by the link.
const VIEW_CENTRE: usize = 0x28;
const VIEW_RADIUS: usize = 0x34;
/// Flag bits (`sim_objects::lights::flag`).
const ACTIVE: u16 = 2;
const LINKED: u16 = 8;

fn f(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(b[off..off + 4].try_into().expect("four bytes"))
}

fn handle(v: u32) -> Value {
    if v == u32::MAX { Value::Null } else { json!(format!("{v:#010x}")) }
}

/// One guest light as JSON. `listed` says whether the light reference
/// list of its cluster (`+0x48`) names it, the list the visible-light
/// gather walks (`None`: no cluster, or the lists did not read).
fn light_json(h: u32, r: &LightRecord, listed: Option<bool>, in_store: Option<bool>) -> Value {
    let b = &r.raw[..];
    json!({
        "handle": format!("{h:#010x}"),
        "slot": h & 0xffff,
        "flags": r.flags,
        "active": r.flags & ACTIVE != 0,
        "linked": r.flags & LINKED != 0,
        "timed": r.flags & light::flags::TIMED != 0,
        "definition": handle(r.definition.0),
        "created_tick": r.created_tick,
        "owner": handle(r.driver_object.0),
        "parent": handle(r.parent_object.0),
        "marker": r.parent_marker,
        "position": r.position,
        "bounds_centre": r.bounds_centre,
        "bounds_radius": r.bounds_radius,
        "radius": f(b, RADIUS),
        "intensity": f(b, INTENSITY),
        "weight": f(b, WEIGHT),
        "colour_a": r.colour_a,
        "colour_b": r.colour_b,
        "shadow": r.shadow_scalar,
        "visible_weight": r.visible_weight,
        "stamp": u32::from_le_bytes(b[STAMP..STAMP + 4].try_into().expect("four bytes")),
        "cluster": u16::from_le_bytes(b[CLUSTER..CLUSTER + 2].try_into().expect("two bytes")),
        "listed": listed,
        "view_centre": [f(b, VIEW_CENTRE), f(b, VIEW_CENTRE + 4), f(b, VIEW_CENTRE + 8)],
        "view_radius": f(b, VIEW_RADIUS),
        "in_store": in_store,
    })
}

/// The guest's live lights, by slot: `(handle, record, listed)`. `None`
/// with no map (no array) or an array that is not the lights'.
pub fn guest_lights(m: &dyn GuestMemory) -> Option<Vec<(u32, LightRecord, Option<bool>)>> {
    let ptr = m.u32(light::ARRAY_POINTER).ok().filter(|&p| p != 0)?;
    let array = DatumArray::at(ptr);
    let header = array.header(m).ok()?;
    if header.element_size != RECORD_SIZE as i32 {
        return None;
    }
    let mut out = Vec::new();
    for index in 0..header.high_water.max(0) {
        let Ok(Some(h)) = array.handle_of(m, index) else { continue };
        let Ok(addr) = array.element_addr(m, index) else { continue };
        let mut bytes = [0u8; RECORD_SIZE];
        if m.read(addr, &mut bytes).is_err() {
            continue;
        }
        // A free slot keeps its bytes; its salt word is zero.
        if h.0 >> 16 == 0 {
            continue;
        }
        let record = LightRecord::parse(&bytes);
        let cluster = u16::from_le_bytes([bytes[CLUSTER], bytes[CLUSTER + 1]]);
        let listed = (cluster != u16::MAX)
            .then(|| scene_extract::lights::gather::read_world_why(m, &[cluster]).ok())
            .flatten()
            .and_then(|w| w.refs.get(&cluster).map(|refs| refs.contains(&h.0)));
        out.push((h.0, record, listed));
    }
    Some(out)
}

/// `sim.lights`' answer from the guest's lights and the handles the sim's
/// table holds (`None` when it was not read).
pub fn answer(params: &Value, guest: Option<Vec<(u32, LightRecord, Option<bool>)>>, store: Option<Vec<u32>>, tick: Option<u32>) -> Result<Value, RpcError> {
    if !params.is_null() && !params.as_object().is_some_and(|p| p.is_empty()) {
        return Err(RpcError::new(code::INVALID_PARAMS, format!("{METHOD} takes no parameters")));
    }
    let Some(guest) = guest else {
        return Err(RpcError::new(code::UNAVAILABLE, "no lights array (no map loaded)"));
    };
    let lights: Vec<Value> = guest
        .iter()
        .map(|(h, r, listed)| light_json(*h, r, *listed, store.as_ref().map(|s| s.contains(h))))
        .collect();
    let store_only: Option<Vec<String>> = store.as_ref().map(|s| {
        s.iter().filter(|h| !guest.iter().any(|(g, _, _)| g == *h)).map(|h| format!("{h:#010x}")).collect()
    });
    Ok(json!({
        "tick": tick,
        "count": lights.len(),
        "lights": lights,
        "store_count": store.as_ref().map(Vec::len),
        "store_only": store_only,
    }))
}

/// The handles the sim's light table holds now.
pub fn store_handles() -> Vec<u32> {
    let shared = sim_bridge::world::lights();
    let t = sim_bridge::world::lock_lights(&shared);
    t.iter().map(|(h, _)| h.raw()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::render::light::layout as at;

    fn record(flags: u16, x: f32) -> LightRecord {
        let mut b = [0u8; RECORD_SIZE];
        b[at::SALT..at::SALT + 2].copy_from_slice(&0xe97du16.to_le_bytes());
        b[at::FLAGS..at::FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
        b[at::DRIVER_OBJECT..at::DRIVER_OBJECT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        b[at::POSITION..at::POSITION + 4].copy_from_slice(&x.to_le_bytes());
        b[RADIUS..RADIUS + 4].copy_from_slice(&2.5f32.to_le_bytes());
        b[at::VISIBLE_WEIGHT..at::VISIBLE_WEIGHT + 4].copy_from_slice(&0.75f32.to_le_bytes());
        LightRecord::parse(&b)
    }

    #[test]
    fn a_light_reads_its_fields_and_whether_the_sims_table_holds_it() {
        let guest = vec![(0xe97d_0001, record(1 | ACTIVE | LINKED, 3.0), Some(true)), (0xe97e_0002, record(1, 4.0), None)];
        let v = answer(&Value::Null, Some(guest), Some(vec![0xe97d_0001, 0xe980_0005]), Some(9)).unwrap();
        assert_eq!(v["count"], 2);
        assert_eq!(v["lights"][0]["handle"], "0xe97d0001");
        assert_eq!(v["lights"][0]["active"], true);
        assert_eq!(v["lights"][0]["linked"], true);
        assert_eq!(v["lights"][0]["owner"], Value::Null);
        assert_eq!(v["lights"][0]["position"][0], 3.0);
        assert_eq!(v["lights"][0]["radius"], 2.5);
        assert_eq!(v["lights"][0]["in_store"], true);
        assert_eq!(v["lights"][0]["visible_weight"], 0.75);
        assert_eq!(v["lights"][0]["listed"], true);
        assert_eq!(v["lights"][1]["listed"], Value::Null);
        assert_eq!(v["lights"][1]["in_store"], false);
        assert_eq!(v["store_only"], json!(["0xe9800005"]));
        assert!(answer(&json!({"x": 1}), None, None, None).is_err());
        assert!(answer(&Value::Null, None, None, None).is_err());
    }
}
