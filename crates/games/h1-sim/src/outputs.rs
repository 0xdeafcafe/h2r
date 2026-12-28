//! What the vehicle step leaves for the rest of the game to read
//! (docs/games/h1/physics.md, "Outputs"): per vehicle, the four function
//! inputs the export `0x35a70` wrote (object `+0xd4`), the suspension
//! bytes (`+0x44c`), the wheel and tread travel (`+0x438`) and the blur
//! bit. The seam publishes them after every vehicle tick; the function
//! and animation readers read them by handle. The table belongs to the
//! process and empties when the map epoch moves ([`sim_world::map_epoch`]).

use std::collections::BTreeMap;
use std::sync::Mutex;

/// One vehicle's outputs after its last tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outputs {
    /// The function inputs A to D (`0x35a70`).
    pub inputs: [f32; 4],
    /// The suspension animations' compression bytes (`0x369f0`).
    pub suspension: [u8; 8],
    /// The wheels' and the left and right treads' travel.
    pub travel: [f32; 3],
    /// The blur bit (vehicle flags bit 0).
    pub blur: bool,
}

/// The map epoch the table holds, and the outputs by handle.
static TABLE: Mutex<(u64, BTreeMap<u32, Outputs>)> = Mutex::new((0, BTreeMap::new()));

fn with<R>(f: impl FnOnce(&mut BTreeMap<u32, Outputs>) -> R) -> R {
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let epoch = sim_world::map_epoch();
    if t.0 != epoch {
        t.1.clear();
        t.0 = epoch;
    }
    f(&mut t.1)
}

/// Sets `handle`'s outputs.
pub fn publish(handle: u32, o: Outputs) {
    with(|t| t.insert(handle, o));
}

pub(crate) fn remove(handle: u32) {
    with(|t| t.remove(&handle));
}

/// `handle`'s outputs from its last tick this map, if it has run one.
pub fn read(handle: u32) -> Option<Outputs> {
    with(|t| t.get(&handle).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_published_vehicle_reads_back_and_another_reads_none() {
        let o = Outputs { inputs: [0.25, 1.0, 0.0, 0.5], suspension: [0, 1, 2, 3, 4, 5, 6, 255], travel: [0.5, 0.0, 1.0], blur: true };
        publish(0xe123_0042, o);
        assert_eq!(read(0xe123_0042), Some(o));
        assert_eq!(read(0xe123_0043), None);
        let p = Outputs { blur: false, ..o };
        publish(0xe123_0042, p);
        assert_eq!(read(0xe123_0042), Some(p), "a later tick replaces the last");
    }
}
