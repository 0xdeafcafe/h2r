//! The game state the preview draws a HUD at: the screen mode, health and
//! shield, grenades, ammunition, zoom; the widgets' inputs it gives; and
//! the engine's per-widget state gate.

use std::collections::BTreeMap;

use crate::layout::Mode;

/// Halo 2's grenade types, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Grenade {
    #[default]
    Frag,
    Plasma,
}

/// What the HUD is drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct HudState {
    pub mode: Mode,
    /// 0..1 each.
    pub shield: f32,
    pub body: f32,
    pub grenade: Grenade,
    pub frags: u8,
    pub plasmas: u8,
    pub rounds_loaded: u16,
    pub magazine: u16,
    pub rounds_reserve: u16,
    /// 0..1.
    pub heat: f32,
    /// 0..1 left.
    pub battery: f32,
    pub zoomed: bool,
    /// Gate widgets by their state flags (off: every widget is drawn).
    pub gate: bool,
    /// The gate's four state words (A, B, C, D: the gate's arguments, E
    /// `0x13a58a`..`0x13a5a2`), before [`HudState::masks`] adds what the
    /// state above is known to set.
    pub words: [u16; 4],
    /// Input values set by hand, by input index (for inputs whose source
    /// is not known).
    pub inputs: BTreeMap<u8, f32>,
}

impl Default for HudState {
    fn default() -> Self {
        HudState {
            mode: Mode::Full,
            shield: 1.0,
            body: 1.0,
            grenade: Grenade::Frag,
            frags: 2,
            plasmas: 2,
            rounds_loaded: 36,
            magazine: 36,
            rounds_reserve: 108,
            heat: 0.0,
            battery: 1.0,
            zoomed: false,
            gate: false,
            words: [0; 4],
            inputs: BTreeMap::new(),
        }
    }
}

/// Where an input's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Read from the engine (`0x13ad48`'s case) and set by the state.
    Known(&'static str),
    /// Set by hand in the state panel.
    Manual,
    /// No dedicated control. A sample value may be overridden by hand.
    Unknown,
}

/// The inputs whose source is known (E `0x13ad48`, docs/games/h1-runtime/health.md
/// and docs/games/h1-runtime/hud.md).
pub fn input_name(n: u8) -> Option<&'static str> {
    Some(match n {
        0 => "zero",
        1 => "one",
        16 => "shield",
        17 => "body",
        20 => "frag grenades",
        21 => "plasma grenades",
        0x31 => "heat",
        0x36 => "rounds loaded / magazine",
        0x38 => "battery",
        _ => return None,
    })
}

impl HudState {
    /// Studio opens on a player with a shield and a working motion sensor.
    /// Word A bit 0 is always set by `walk::state_words`. Coagulation's
    /// player HUD tests 0x1000 for both shield layers, 0x0800 for the
    /// sensor and 0x0400 for binoculars. Keep these conditions editable.
    /// The ungated default remains available to layout and inventory tools.
    pub fn playing() -> Self {
        Self { gate: true, words: [0x1801, 0, 0, 0], ..Self::default() }
    }

    /// Input `n`'s value (E `0x13ad48`) and where it came from.
    pub fn input(&self, n: u8) -> (f32, Source) {
        if let Some(v) = self.inputs.get(&n) {
            return (*v, Source::Manual);
        }
        let v = match n {
            0 => 0.0,
            1 => 1.0,
            16 => self.shield,
            17 => self.body,
            20 => f32::from(self.frags),
            21 => f32::from(self.plasmas),
            0x31 => self.heat,
            0x36 => f32::from(self.rounds_loaded) / f32::from(self.magazine.max(1)),
            0x38 => self.battery,
            // A still at the start of the HUD clock. The pulse uses the
            // same clock while the shield is low (walk::inputs, 0x16).
            2 | 0x12 | 0x35 | 0x37 => return (0.0, Source::Unknown),
            0x16 => return (if self.shield < 0.2 { self.input(2).0 } else { 0.0 }, Source::Unknown),
            0x30 => return (f32::from(self.rounds_loaded), Source::Unknown),
            0x32 => return (self.battery * 100.0, Source::Unknown),
            0x33 => return (f32::from(self.rounds_reserve), Source::Unknown),
            _ => return (1.0, Source::Unknown),
        };
        (v, Source::Known(input_name(n).unwrap_or("")))
    }

    /// The gate's four words: [`HudState::words`] with the bits the state
    /// sets. Word A: `0x04` the frag grenade selected, `0x08` the plasma
    /// grenade (V: retail `ui\hud\masterchief`'s grenade widgets and
    /// counts show on exactly these). With the gate on, use the empty
    /// slot and first zoom level of `hud_kit_core::walk::state_words`
    /// unless the second zoom level is selected in Conditions.
    pub fn masks(&self) -> [u16; 4] {
        let mut w = self.words;
        w[0] &= !(0x04 | 0x08 | 0x40);
        if self.gate && (self.frags == 0 && self.plasmas == 0 || w[0] & 2 != 0) {
            w[0] |= 2;
        } else {
            w[0] |= match self.grenade {
                Grenade::Frag => 0x04,
                Grenade::Plasma => 0x08,
            };
        }
        if !self.zoomed {
            w[0] |= 0x40;
        } else if self.gate && w[0] & 0x100 == 0 {
            w[0] |= 0x80;
        }
        w
    }

    /// The selected weapon's slot and thresholds apply only to the
    /// weapon definition, never to the player HUD drawn with it.
    pub(crate) fn visible(&self, state: &[u8], mut words: [u16; 4], weapon: bool) -> bool {
        if !self.gate {
            return true;
        }
        let record = weapon.then(|| {
            if words[2] & 7 == 0 {
                words[2] |= 1;
            }
            if self.battery <= 0.0 || (self.magazine != 0 && self.rounds_loaded == 0 && self.rounds_reserve == 0) {
                words[2] |= 0x80;
            }
            GateRecord {
                at_10: 1.0 - self.battery,
                at_06: self.rounds_loaded as i16,
                at_08: self.rounds_reserve as i16,
            }
        });
        shown_as_engine(state, words, record)
    }
}

/// The engine's widget gate (E `0x13ac87`, on the 20 state bytes at widget
/// `+0x08`): shown when one of the four show words meets its state word
/// and none of the four hide words does. (Bytes `+0x10..+0x12` of the
/// state are thresholds the engine turns into word C's bits `0x08`,
/// `0x10`, `0x20` from the weapon's state, `0x13ac8f`..`0x13acd3`; the
/// preview takes word C as given.)
pub fn shown(state: &[u8], words: [u16; 4]) -> bool {
    use hud_kit_core::walk;
    let [a, b, c, d] = words;
    walk::gate(state, &walk::Words { a, b, c, d, weapon: None }, &[])
}

/// The record the engine hands its gate in ECX (`0x13a050` writes it for
/// the HUD drawn; the gate point names it `weapon`): the three fields the
/// gate compares a widget's threshold bytes with, by their offsets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateRecord {
    /// `+0x10`, a float: word C bit `0x08` is set while the widget's byte
    /// `+0x10` (as a float) is above it.
    pub at_10: f32,
    /// `+0x06`, a signed word: bit `0x10` while it is below the widget's
    /// byte `+0x11`.
    pub at_06: i16,
    /// `+0x08`, a signed word: bit `0x20` while it is below the byte
    /// `+0x12`.
    pub at_08: i16,
}

/// Word C as the gate tests it for one widget (E `0x13ac8a`..`0x13acd3`):
/// with a record, bits `0x08`, `0x10` and `0x20` set or cleared by the
/// widget's threshold bytes (state `+0x10`..`+0x12`) against it; without
/// one (ECX 0), as given.
pub fn gate_word_c(state: &[u8], word_c: u16, record: Option<GateRecord>) -> u16 {
    let Some(r) = record else { return word_c };
    let mut c = word_c;
    let mut set = |bit: u16, on: bool| {
        if on {
            c |= bit;
        } else {
            c &= !bit;
        }
    };
    // `comiss`, then `jbe` clears: an unordered compare clears too.
    set(0x08, f32::from(state[0x10]) > r.at_10);
    set(0x10, r.at_06 < i16::from(state[0x11]));
    set(0x20, r.at_08 < i16::from(state[0x12]));
    c
}

/// The engine's gate for one widget from the words and record the engine
/// passed it (E `0x13ac87`): what the game decides, not the preview's
/// [`HudState::masks`].
pub fn shown_as_engine(state: &[u8], words: [u16; 4], record: Option<GateRecord>) -> bool {
    let [a, b, c, d] = words;
    shown(state, [a, b, gate_word_c(state, c, record), d])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_selects_one_grenade_and_tracker_and_keeps_binoculars_separate_from_zoom() {
        // Word A pairs in Coagulation's ui\hud\masterchief, in bitmap order.
        let visible = |st: &HudState| {
            let pairs: [(u16, u16); 8] = [
                (4, 0x062a), (8, 0x0626), (2, 0x062c),
                (0x1000, 0x0580), (0x1000, 0x0580), (0x0800, 0x0580),
                (0x0400, 0), (1, 0x0d80),
            ];
            let mut active = Vec::new();
            for (i, (show, hide)) in pairs.into_iter().enumerate() {
                let mut state = [0; 20];
                state[..2].copy_from_slice(&show.to_le_bytes());
                state[8..10].copy_from_slice(&hide.to_le_bytes());
                if st.visible(&state, st.masks(), false) {
                    active.push(i);
                }
            }
            active
        };
        let mut st = HudState::playing();
        assert_eq!(visible(&st), [0, 3, 4, 5]);
        st.grenade = Grenade::Plasma;
        assert_eq!(visible(&st), [1, 3, 4, 5]);
        st.frags = 0;
        st.plasmas = 0;
        assert_eq!(visible(&st), [2, 3, 4, 5]);
        st.words[0] &= !0x0800;
        assert_eq!(visible(&st), [2, 3, 4, 7]);
        st.zoomed = true;
        assert_eq!(visible(&st), [2]);
        st.words[0] |= 0x0400;
        assert_eq!(visible(&st), [6]);
        st.gate = false;
        assert_eq!(visible(&st).len(), 8);
    }

    #[test]
    fn each_weapons_gate_uses_its_own_ammo_threshold() {
        let mut state = [0; 20];
        state[4] = 0x10;
        state[0x11] = 5;
        let mut st = HudState::playing();
        st.rounds_loaded = 5;
        assert!(!st.visible(&state, st.masks(), true));
        st.rounds_loaded = 4;
        assert!(st.visible(&state, st.masks(), true));
        assert!(!st.visible(&state, st.masks(), false));
    }

    /// Word C's threshold bits follow the widget's bytes against the
    /// record (E `0x13ac8f`..`0x13acd3`); without a record it is as given.
    #[test]
    fn the_engine_gate_sets_word_c_from_the_widgets_thresholds() {
        let mut state = [0u8; 20];
        state[0x10] = 3;
        state[0x11] = 5;
        state[0x12] = 1;
        let r = GateRecord { at_10: 2.5, at_06: 4, at_08: 1 };
        assert_eq!(gate_word_c(&state, 0, Some(r)), 0x08 | 0x10);
        assert_eq!(gate_word_c(&state, 0xffff, Some(r)), 0xffff & !0x20);
        assert_eq!(gate_word_c(&state, 0x20, None), 0x20);
        let nan = GateRecord { at_10: f32::NAN, ..r };
        assert_eq!(gate_word_c(&state, 0x08, Some(nan)) & 0x08, 0, "unordered clears");
        // A widget shown on word C 0x10 alone: the threshold decides it.
        let mut shows_on_c = state;
        shows_on_c[4] = 0x10;
        assert!(shown_as_engine(&shows_on_c, [0; 4], Some(r)));
        assert!(!shown_as_engine(&shows_on_c, [0; 4], Some(GateRecord { at_06: 5, ..r })));
        assert!(!shown_as_engine(&shows_on_c, [0; 4], None));
        assert!(shown_as_engine(&shows_on_c, [0, 0, 0x10, 0], None));
    }

    /// The state flags the Halo 1 converter copies from retail widgets
    /// (`h1_objects::h1hud`, V): the frag grenade widgets show with word A
    /// `0x04` and not with `0x08`; the scope masks only zoomed.
    #[test]
    fn the_gate_reads_show_then_hide_words() {
        let frag: [u8; 20] = [0x04, 0, 0, 0, 0, 0, 0, 0, 0x2a, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let plasma: [u8; 20] = [0x08, 0, 0, 0, 0, 0, 0, 0, 0x26, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let scope: [u8; 20] = [
            0x90, 0x01, 0, 0, 0x01, 0, 0, 0, 0x40, 0, 0, 0, 0x04, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut s = HudState::default();
        assert!(shown(&frag, s.masks()));
        assert!(!shown(&plasma, s.masks()));
        s.grenade = Grenade::Plasma;
        assert!(!shown(&frag, s.masks()));
        assert!(shown(&plasma, s.masks()));
        // The scope: shows on word A 0x0190 or C 0x0001, hides on A 0x40.
        s.words = [0x0100, 0, 0, 0];
        assert!(!shown(&scope, s.masks()), "unzoomed");
        s.zoomed = true;
        assert!(shown(&scope, s.masks()), "zoomed");
        // Nothing to show on: hidden.
        assert!(!shown(&[0; 20], s.masks()));
    }

    #[test]
    fn inputs_come_from_the_state() {
        let mut s = HudState {
            shield: 0.25,
            body: 0.5,
            rounds_loaded: 9,
            magazine: 36,
            ..HudState::default()
        };
        assert_eq!(s.input(16), (0.25, Source::Known("shield")));
        assert_eq!(s.input(17).0, 0.5);
        assert_eq!(s.input(0x36).0, 0.25);
        assert_eq!(s.input(20).0, 2.0);
        assert_eq!(s.input(99), (1.0, Source::Unknown));
        s.inputs.insert(99, 0.3);
        assert_eq!(s.input(99), (0.3, Source::Manual));
    }
}
