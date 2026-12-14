//! Resident map identities and copier state at a single game boundary.
//! See docs/runtime/cache-slots.md and the map header in map::reader.
use agent_proto::{RpcError, code};
use engine::map_status::{SLOT_PATH_BYTES, SLOT_PATHS, SLOT_STRIDE, SLOTS};
use guest_layout::{GuestMemory, MemFault};
use serde_json::{Value, json};

const CURRENT: u32 = 0x0055_aca8;
const STATE: u32 = 0x0055_bd04;
const DESTINATION: u32 = 0x0055_bd10;
const PATH_OFFSET: u32 = 0x20;
const CHECKSUM_OFFSET: u32 = 0x2d0;

fn snapshot(m: &dyn GuestMemory) -> Result<Value, MemFault> {
    let current = m.u32(CURRENT)?;
    let state = m.u32(STATE)?;
    let destination = if state == 0 {
        None
    } else {
        Some(m.u32(DESTINATION)?).filter(|&n| n < SLOTS)
    };
    let mut slots = Vec::new();
    for index in 0..SLOTS {
        let path = SLOT_PATHS + index * SLOT_STRIDE;
        let key = m.cstr(path, SLOT_PATH_BYTES - 1)?;
        // A key can be retired while its bytes are still in use. Preserve
        // the checksum so the active slot can still be compared to edit.map.
        let checksum = m.u32(path - PATH_OFFSET + CHECKSUM_OFFSET)?;
        slots.push(json!({
            "slot": index, "path": String::from_utf8_lossy(&key), "checksum": checksum,
        }));
    }
    Ok(json!({
        "current": (current < SLOTS).then_some(current),
        "state": state, "destination": destination, "slots": slots,
    }))
}

pub(super) fn read(m: &dyn GuestMemory) -> Result<Value, RpcError> {
    snapshot(m).map_err(|e| {
        RpcError::new(
            code::UNAVAILABLE,
            format!("cannot read map cache at {:#x}", e.addr),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn map_cache_distinguishes_a_retired_current_key_from_a_copy_in_flight() {
        let mut m = FakeGuest::new();
        m.map(SLOT_PATHS, STATE + 16 - SLOT_PATHS);
        m.set_u32(CURRENT, 4).unwrap();
        m.set_u32(STATE, 11).unwrap();
        m.set_u32(DESTINATION, 5).unwrap();
        let key = SLOT_PATHS + 4 * SLOT_STRIDE;
        m.put(key, b"d:\\maps\\test.map\0");
        m.set_u32(key - PATH_OFFSET + CHECKSUM_OFFSET, 0xee11_2233)
            .unwrap();
        let busy = read(&m).unwrap();
        assert_eq!(busy["slots"].as_array().unwrap().len(), 6);
        assert_eq!(busy["current"], 4);
        assert_eq!(busy["state"], 11);
        assert_eq!(busy["destination"], 5);
        assert_eq!(busy["slots"][4]["path"], r"d:\maps\test.map");
        m.put(key, &[0]);
        m.set_u32(STATE, 0).unwrap();
        let idle = read(&m).unwrap();
        assert!(idle["destination"].is_null());
        assert_eq!(idle["slots"][4]["path"], "");
        assert_eq!(idle["slots"][4]["checksum"], 0xee11_2233u32);
        m.set_u32(CURRENT, u32::MAX).unwrap();
        assert!(read(&m).unwrap()["current"].is_null());
    }

    #[test]
    fn map_cache_refuses_unreadable_memory() {
        assert_eq!(read(&FakeGuest::new()).unwrap_err().code, code::UNAVAILABLE);
    }
}
