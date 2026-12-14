//! The HUD's walks of its definitions in Rust (docs/engine/native-render/ui/native-hud-overlay.md,
//! "The definitions in Rust"): the work of `HUD_DEFINITIONS`
//! (`0x001394b9`), which the HUD draw in Rust does
//! (`native_hud::walk_definitions`): the definitions the HUD record names
//! are walked in the guest's order (`hud_kit_core::walk::definitions`),
//! each by Rust's own walk ([`super::walk`]). The guest's body never runs.
//!
//! A record that does not read panics, named.

use guest_layout::memory::GuestMemory;
use scene_extract::hud;
use scene_extract::hud::walk::DefinitionWalk;

/// The UI globals and the HUD record's place in them, which the body
/// writes before its first walk (`0x001394bf`).
pub const UI: u32 = 0x0051_0c4c;
pub const UI_RECORD: u32 = 0x1bc;

/// A weapon with a dedicated source definition can use a native energy
/// HUD. These are full tag datums, never indices or weapon object handles.
#[derive(Clone, Copy, Debug)]
pub struct WeaponHud {
    pub source: u32,
    pub definition: u32,
    pub remaining: f32,
}

impl WeaponHud {
    /// Slot 1 holds the weapon and slot 3 its backpack icon.
    pub(super) fn matches(self, datum: u32, slot: u32) -> bool {
        matches!(slot, 1 | 3) && datum == self.source && datum != u32::MAX
    }

    /// Apply only to this walk's private copy. Word D's low nibble
    /// selects the finite-energy variant of a weapon HUD. The standard
    /// multiplayer sword hides the meter because it has unlimited uses.
    pub(super) fn prepare(
        self,
        record: &mut [u8],
        slot: u32,
        session: &hud::walk::Session,
    ) -> Option<hud::walk::Words> {
        if slot == 1 {
            // walk::state_words: slot 1 begins at +0x88. Age drives
            // 0x32 (percent), 0x38 (fill) and the empty-state gate.
            let age = 1.0 - self.remaining.clamp(0.0, 1.0);
            record
                .get_mut(0x98..0x9c)?
                .copy_from_slice(&age.to_le_bytes());
        }
        let mut words = hud::walk::state_words(record, slot, session)?;
        if slot == 1 {
            words.d = (words.d & !0x0f) | 1;
        }
        Some(words)
    }
}

/// The walks the HUD record at `record` names, in the guest's order.
pub fn walks(mem: &dyn GuestMemory, record: u32) -> Vec<DefinitionWalk> {
    let Some(walks) = hud::record(mem, record).and_then(|r| hud::walk::definitions(&r)) else {
        unimplemented!("hud definitions: the record at {record:#x} did not read");
    };
    walks
}

/// The body's first write (`0x001394bf`): the HUD record into the UI
/// globals. `Err` names what did not read or take it.
pub fn bind(mem: &mut dyn GuestMemory, record: u32) -> Result<(), &'static str> {
    let ui = mem.u32(UI).ok().filter(|&ui| ui != 0).ok_or("the UI globals")?;
    let at = ui.checked_add(UI_RECORD).ok_or("the UI record's place")?;
    mem.write(at, &record.to_le_bytes()).map_err(|_| "the UI record's place")
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn weapon_hud_uses_native_energy_inputs_and_empty_gate_only_for_the_matching_weapon() {
        let multiplayer = hud::walk::Session {
            user_state: false,
            engine: 2,
            clock: (0, 0.0),
            player_value: 1.0,
            user_value: 1.0,
            zoom: 1.0,
        };
        let mut raw = [0u8; hud::walk::RECORD_SIZE];
        raw[0x131] = 2;
        let mut meter = [0u8; 20];
        // The stock battery meter shows for the right hand but hides
        // for the left hand, the backpack and multiplayer (D & 12).
        meter[4] = 1;
        meter[12] = 6;
        meter[14] = 12;
        let words = hud::walk::state_words(&raw, 1, &multiplayer).unwrap();
        assert!(!hud::walk::gate(&meter, &words, &raw));
        for remaining in [0.0, 1.0 / 9.0, 1.0] {
            let hud = WeaponHud {
                source: 42,
                definition: 77,
                remaining,
            };
            assert!(hud.matches(42, 1));
            assert!(hud.matches(42, 3));
            assert!(!hud.matches(0x1234_002a, 1));
            assert!(!hud.matches(42, 2));
            assert!(!hud.matches(42, 0));
            let mut data = raw;
            let backpack = hud.prepare(&mut data, 3, &multiplayer);
            assert_eq!(data, raw);
            assert_eq!(backpack, hud::walk::state_words(&raw, 3, &multiplayer));
            let words = hud.prepare(&mut data, 1, &multiplayer).unwrap();
            assert!(hud::walk::gate(&meter, &words, &data));
            let inputs = hud::walk::inputs(&[0x38, 0x32, 0, 0], &data, words.weapon, &multiplayer);
            assert!((inputs[0] - remaining).abs() < 0.00001);
            assert!((inputs[1] - 100.0 * remaining).abs() < 0.00001);
            assert_eq!(words.c & 0x80 != 0, remaining == 0.0);
        }
    }

    #[test]
    fn the_record_is_written_into_the_ui_globals() {
        let mut m = FakeGuest::new();
        assert_eq!(bind(&mut m, 0x7000), Err("the UI globals"));
        m.put_u32(UI, 0x8000);
        m.map(0x8000 + UI_RECORD, 4);
        assert_eq!(bind(&mut m, 0x7000), Ok(()));
        assert_eq!(m.u32(0x8000 + UI_RECORD).unwrap(), 0x7000);
    }
}
