//! HUD inputs held by Studio (`hud.inputs.set`; docs/apps/studio/benches.md,
//! "1. HUD", slice H3): values a HUD bench's state strip sets in the game
//! it started, so the capture shows the HUD at that state.
//!
//! A held input replaces the value a widget's input byte would read
//! (`hud_kit_core::walk::inputs`, E `0x0013ad48`) in the Rust walk's draw
//! and nowhere else: the simulation never reads this table, so a held
//! shield changes the picture and not the player. The table is keyed by the
//! input byte (16 the shield, 17 the body, 20 and 21 the grenade counts,
//! 0x31 the heat, 0x36 the loaded rounds as a share of the magazine, 0x38
//! the battery: `hud_edit::state::input_name`).

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

static HELD: Mutex<BTreeMap<u8, f32>> = Mutex::new(BTreeMap::new());

fn held() -> MutexGuard<'static, BTreeMap<u8, f32>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The input bytes a name stands for.
pub fn named(name: &str) -> Option<u8> {
    Some(match name {
        "shield" => 16,
        "body" | "health" => 17,
        "frags" => 20,
        "plasmas" => 21,
        "heat" => 0x31,
        "rounds" | "rounds_loaded" => 0x36,
        "battery" => 0x38,
        _ => return None,
    })
}

/// Holds `value` for input byte `input`; `None` lets it go.
pub fn set(input: u8, value: Option<f32>) {
    let mut all = held();
    match value {
        Some(v) => {
            all.insert(input, v);
        }
        None => {
            all.remove(&input);
        }
    }
}

/// Lets every held input go.
pub fn clear() {
    held().clear();
}

/// The inputs held now, by input byte.
pub fn table() -> BTreeMap<u8, f32> {
    held().clone()
}

/// A widget's four input values with the held ones in place, for the widget
/// whose four input bytes are `bytes`.
pub fn apply(bytes: &[u8], inputs: &mut [f32; 4]) {
    let all = held();
    if all.is_empty() {
        return;
    }
    for (value, byte) in inputs.iter_mut().zip(bytes) {
        if let Some(v) = all.get(byte) {
            *value = *v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table is the process's, so one test holds it from start to end.
    #[test]
    fn a_held_input_replaces_the_value_its_byte_reads_and_letting_go_restores_it() {
        clear();
        let mut v = [0.25, 1.0, 0.5, 0.0];
        apply(&[16, 1, 0x38, 0], &mut v);
        assert_eq!(v, [0.25, 1.0, 0.5, 0.0], "nothing held: the walk's own values");

        set(named("shield").unwrap(), Some(0.6));
        set(0x38, Some(0.1));
        apply(&[16, 1, 0x38, 0], &mut v);
        assert_eq!(v, [0.6, 1.0, 0.1, 0.0]);
        assert_eq!(table().len(), 2);

        set(16, None);
        let mut v = [0.25, 1.0, 0.5, 0.0];
        apply(&[16, 1, 0x38, 0], &mut v);
        assert_eq!(v, [0.25, 1.0, 0.1, 0.0]);
        clear();
        assert!(table().is_empty());
        assert_eq!(named("nope"), None);
    }
}
