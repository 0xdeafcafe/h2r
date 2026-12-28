//! The game state the preview draws a HUD at: the screen mode, health and
//! shield, grenades, ammunition, zoom; the widgets' inputs it gives; and
//! the engine's per-widget state gate.

use std::collections::BTreeMap;

use crate::layout::Mode;

/// Grenade slots in the order used by the HUD.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Grenade {
    #[default]
    Frag,
    Plasma,
    Spike,
    Firebomb,
}

/// What the HUD is drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct HudState {
    pub mode: Mode,
    /// Shield levels, above 1 while an overshield is active.
    pub shield: f32,
    /// 0..1.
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
    /// Seconds left in a timed round, when supplied for the preview.
    pub clock_seconds: Option<u16>,
    /// Gate widgets by their state flags (off: every widget is drawn).
    pub gate: bool,
    /// The gate's four state words (A, B, C, D: the gate's arguments, E
    /// `0x13a58a`..`0x13a5a2`), before [`HudState::masks`] adds what the
    /// state above is known to set.
    pub words: [u16; 4],
    /// Input overrides, by input index. The converted inputs use the same map.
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
            clock_seconds: None,
            gate: false,
            words: [0; 4],
            inputs: BTreeMap::new(),
        }
    }
}

/// The weapon whose widgets this preview renders. Halo 2 uses word C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum WeaponPass {
    Primary = 1,
    OffHand = 2,
    Backpack = 4,
}

const SPIKE_COUNT: u8 = 0x28;
const FIREBOMB_COUNT: u8 = 0x29;
const CHARGE: u8 = 0x2a;
const SIGHT_STAGES: u16 = 0x80 | 0x100;
const WEAPON_PASSES: u16 = 1 | 2 | 4;
const CLOCK_AVAILABLE: u16 = 0x40;
const CLOCK_UNAVAILABLE: u16 = 0x80;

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

/// Includes the converted HUD inputs in addition to the retail preview inputs.
pub fn preview_input_name(n: u8) -> Option<&'static str> {
    match n {
        SPIKE_COUNT => Some("spike grenades"),
        FIREBOMB_COUNT => Some("firebomb grenades"),
        CHARGE => Some("weapon charge"),
        _ => input_name(n),
    }
}

/// What Halo's HUD says in words over the middle of the screen. The game
/// says one at a time, each in a state of its own ([`HudState::warns`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Reload,
    LowAmmo,
    NoAmmo,
    NoGrenades,
}

impl Said {
    pub const ALL: [Self; 4] = [Self::Reload, Self::LowAmmo, Self::NoAmmo, Self::NoGrenades];

    pub fn name(self) -> &'static str {
        match self {
            Self::Reload => "Reload",
            Self::LowAmmo => "Low ammo",
            Self::NoAmmo => "No ammo",
            Self::NoGrenades => "No grenades",
        }
    }

    /// The one a warning of type `kind` says; none for a type no state here
    /// gives, or that has no words of these.
    pub fn of(kind: u8) -> Option<Self> {
        Some(match kind {
            3 => Self::Reload,
            5 | 10 => Self::LowAmmo,
            8 => Self::NoAmmo,
            9 => Self::NoGrenades,
            _ => return None,
        })
    }
}

impl HudState {
    /// Which of [`Said`] this state is, when it is one alone.
    pub fn said(&self) -> Option<Said> {
        let ammo = match (self.rounds_loaded, self.rounds_reserve) {
            (0, 0) => Some(Said::NoAmmo),
            (0, _) => Some(Said::Reload),
            (_, 0) => Some(Said::LowAmmo),
            _ => None,
        };
        match (ammo, self.no_grenades()) {
            (None, true) => Some(Said::NoGrenades),
            (said, false) => said,
            (Some(_), true) => None,
        }
    }

    /// Puts the player in the state where the HUD says `said` and none of
    /// the others, or has nothing to say. What was empty for another of them
    /// is filled again; what was not stays as it is.
    pub fn set_said(&mut self, said: Option<Said>) {
        let magazine = self.magazine.max(1);
        if self.rounds_reserve == 0 || self.rounds_loaded == 0 {
            self.rounds_loaded = magazine;
        }
        if self.rounds_reserve == 0 {
            self.rounds_reserve = magazine.saturating_mul(3);
        }
        if self.no_grenades() {
            (self.frags, self.plasmas) = (2, 2);
        }
        match said {
            None => {}
            Some(Said::Reload) => self.rounds_loaded = 0,
            Some(Said::LowAmmo) => (self.rounds_loaded, self.rounds_reserve) = (1, 0),
            Some(Said::NoAmmo) => (self.rounds_loaded, self.rounds_reserve) = (0, 0),
            Some(Said::NoGrenades) => {
                (self.frags, self.plasmas) = (0, 0);
                self.set_spikes(0);
                self.set_firebombs(0);
            }
        }
        for set_by_hand in [20, 21, 0x30, 0x33, 0x36] {
            self.inputs.remove(&set_by_hand);
        }
    }

    /// Third grenade count (input `0x28`).
    pub fn spikes(&self) -> f32 {
        self.input(SPIKE_COUNT).0
    }

    pub fn set_spikes(&mut self, count: u8) {
        self.inputs.insert(SPIKE_COUNT, f32::from(count));
    }

    /// Fourth grenade count (input `0x29`).
    pub fn firebombs(&self) -> f32 {
        self.input(FIREBOMB_COUNT).0
    }

    pub fn set_firebombs(&mut self, count: u8) {
        self.inputs.insert(FIREBOMB_COUNT, f32::from(count));
    }

    /// Weapon charge (input `0x2a`), from 0 to 1.
    pub fn charge(&self) -> f32 {
        self.input(CHARGE).0
    }

    pub fn set_charge(&mut self, charge: f32) {
        self.inputs.insert(CHARGE, charge);
    }

    /// Additional full shield levels.
    pub fn extra_shield(&self) -> f32 {
        (self.shield - 1.0).max(0.0)
    }

    /// An overshield stands above a full normal shield. Zero clears it.
    pub fn set_extra_shield(&mut self, extra: f32) {
        self.shield = if extra > 0.0 { 1.0 + extra } else { self.shield.min(1.0) };
    }

    /// 0 is unzoomed, 1 and 2 are the two sight stages. A legacy zoomed
    /// state or a raw mask with several stages can leave this unspecified.
    pub fn sight_stage(&self) -> Option<u8> {
        match (self.zoomed, self.words[0] & SIGHT_STAGES) {
            (false, 0) => Some(0),
            (true, 0x80) => Some(1),
            (true, 0x100) => Some(2),
            _ => None,
        }
    }

    /// Sets the sight stage (0 to 2). Returns false for an invalid stage.
    pub fn set_sight_stage(&mut self, stage: u8) -> bool {
        let bit = match stage {
            0 => 0,
            1 => 0x80,
            2 => 0x100,
            _ => return false,
        };
        self.zoomed = stage != 0;
        self.words[0] = (self.words[0] & !SIGHT_STAGES) | bit;
        true
    }

    pub fn weapon_pass(&self) -> Option<WeaponPass> {
        match self.words[2] & WEAPON_PASSES {
            1 => Some(WeaponPass::Primary),
            2 => Some(WeaponPass::OffHand),
            4 => Some(WeaponPass::Backpack),
            _ => None,
        }
    }

    /// Changes only the weapon pass bits in word C.
    pub fn set_weapon_pass(&mut self, pass: Option<WeaponPass>) {
        self.words[2] = (self.words[2] & !WEAPON_PASSES) | pass.map_or(0, |p| p as u16);
    }

    /// The scoreboard timer text for a round with a supplied countdown.
    pub fn clock_text(&self) -> Option<String> {
        self.clock_seconds.map(|s| {
            let mins = s / 60;
            let secs = s % 60;
            if mins == 0 {
                format!(" :{secs:02}")
            } else {
                format!("{mins}:{secs:02}")
            }
        })
    }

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
            SPIKE_COUNT | FIREBOMB_COUNT | CHARGE => 0.0,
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
        (v, Source::Known(preview_input_name(n).unwrap_or("")))
    }

    /// The four values a widget draws from, by its four input bytes. A
    /// converted weapon widget may start with one of `tags::weapon_hud`'s
    /// inputs, which takes the other three bytes as its own numbers
    /// (docs/games/h1-runtime/hud-weapons.md).
    pub fn values(&self, inputs: [u8; 4]) -> [f32; 4] {
        use tags::weapon_hud as weapon;
        const LAST_METER: u8 = weapon::METER + 5;
        let [kind, a, b, c] = inputs;
        if self.inputs.contains_key(&kind) {
            return inputs.map(|n| self.input(n).0);
        }
        let value = match kind {
            weapon::WARNING => 0.0,
            weapon::MAGAZINES => (self.number(a) / f32::from(self.magazine.max(1))).trunc(),
            weapon::METER..=LAST_METER => {
                let source = [0x33, 0x30, weapon::HEAT_BYTE, 0x32, weapon::SECOND_RESERVE, weapon::SECOND_LOADED];
                weapon::meter_fill(self.number(source[usize::from(kind - weapon::METER)]) as i16, [a, b, c])
            }
            weapon::RANGE | weapon::ELEVATION | weapon::SECOND_RESERVE | weapon::SECOND_LOADED | weapon::HEAT_BYTE => self.number(kind),
            _ => return inputs.map(|n| self.input(n).0),
        };
        [value, 0.0, 0.0, 0.0]
    }

    /// A weapon number by its selector. The state has one magazine and no
    /// target, so a second magazine is empty and a range is not a number.
    fn number(&self, selector: u8) -> f32 {
        use tags::weapon_hud as weapon;
        match selector {
            weapon::SECOND_RESERVE | weapon::SECOND_LOADED => 0.0,
            weapon::HEAT_BYTE => (self.heat * 255.0).trunc(),
            weapon::RANGE | weapon::ELEVATION => f32::NAN,
            0x32 => (self.battery * 100.0).trunc(),
            other => self.input(other).0,
        }
    }

    /// Whether a converted Halo 1 warning of type `kind` is on, given its
    /// weapon's low thresholds: reserve, loaded, heat, battery
    /// (`h1_runtime::h1_hud_text::weapon`, `Weapon::warning`). The game
    /// flashes 8, 9 and 18 as the player pulls the trigger or throws. A
    /// still has neither, so they show while there is nothing to fire or
    /// throw. Types 11 to 15 and 17 read a second magazine.
    pub fn warns(&self, kind: u8, low: [i16; 4]) -> bool {
        let (loaded, reserve) = (i32::from(self.rounds_loaded), i32::from(self.rounds_reserve));
        let [low_reserve, low_loaded, low_heat, low_battery] = low.map(i32::from);
        match kind {
            3 => reserve != 0 && loaded <= low_loaded,
            4 => self.heat * 100.0 >= low_heat as f32,
            5 => reserve <= low_reserve,
            6 => self.battery > 0.0 && self.battery * 100.0 <= low_battery as f32,
            8 => loaded == 0 && reserve == 0,
            9 => self.no_grenades(),
            10 => reserve == 0 && loaded != 0 && loaded <= low_loaded,
            16 => true,
            18 => self.battery <= 0.0,
            _ => false,
        }
    }

    fn no_grenades(&self) -> bool {
        self.frags == 0 && self.plasmas == 0 && self.spikes() <= 0.0 && self.firebombs() <= 0.0
    }

    /// Keep the gate's empty slot and first zoom defaults across all
    /// four grenade slots. A converted highlight needs a positive count.
    pub fn masks(&self) -> [u16; 4] {
        let mut w = self.words;
        w[0] &= !(0x04 | 0x08 | 0x40);
        let empty = self.no_grenades();
        if self.gate && (empty || w[0] & 2 != 0) {
            w[0] |= 2;
        } else {
            w[0] |= match self.grenade {
                Grenade::Frag => 0x04,
                Grenade::Plasma => 0x08,
                Grenade::Spike if self.spikes() > 0.0 => 0x4000,
                Grenade::Firebomb if self.firebombs() > 0.0 => 0x8000,
                Grenade::Spike | Grenade::Firebomb => 0,
            };
        }
        if !self.zoomed {
            w[0] |= 0x40;
        } else if self.gate && w[0] & 0x100 == 0 {
            w[0] |= 0x80;
        }
        // The retail shield widget uses the same show bit for every layer.
        if self.input(16).0 > 1.0 {
            w[0] |= 0x1000;
        }
        if self.clock_seconds.is_some() {
            w[3] = (w[3] & !CLOCK_UNAVAILABLE) | CLOCK_AVAILABLE;
        }
        w
    }

    /// The selected weapon's slot and thresholds apply only to the
    /// weapon definition, never to the player HUD drawn with it.
    pub(crate) fn visible(&self, state: &[u8], mut words: [u16; 4], weapon: bool) -> bool {
        if !self.gate {
            return true;
        }
        // The screens a converted weapon widget is for, on its last state
        // byte: any, the whole screen, or a split one.
        let split = self.mode != Mode::Full;
        match state.get(0x13).map(|b| b.wrapping_sub(tags::weapon_hud::SCREEN)) {
            Some(1) if split => return false,
            Some(2) if !split => return false,
            _ => {}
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
    fn converted_grenade_highlights_follow_the_selection_and_count() {
        let mut s = HudState::default();
        let gate = |bit: u16| {
            let mut state = [0; 20];
            state[..2].copy_from_slice(&bit.to_le_bytes());
            state
        };
        let spike = gate(0x4000);
        let firebomb = gate(0x8000);
        s.grenade = Grenade::Spike;
        assert!(!shown(&spike, s.masks()));
        assert!(!shown(&gate(0x04), s.masks()));
        s.set_spikes(3);
        s.set_firebombs(2);
        assert_eq!(s.input(0x28).0, 3.0);
        assert_eq!(s.input(0x29).0, 2.0);
        assert!(shown(&spike, s.masks()));
        assert!(!shown(&firebomb, s.masks()));
        s.grenade = Grenade::Firebomb;
        assert!(!shown(&spike, s.masks()));
        assert!(shown(&firebomb, s.masks()));
    }

    #[test]
    fn playing_keeps_converted_slots_visible_when_the_first_two_are_empty() {
        let mut st = HudState { frags: 0, plasmas: 0, grenade: Grenade::Spike, ..HudState::playing() };
        assert_eq!(st.masks()[0] & 0x4002, 2);
        st.set_spikes(1);
        assert_eq!(st.masks()[0] & 0x4002, 0x4000);
        st.zoomed = true;
        assert_eq!(st.masks()[0] & 0x1c0, 0x80);
    }

    #[test]
    fn sight_pass_shield_and_clock_keep_unrelated_gate_bits() {
        let mut s = HudState { words: [0x10, 0x20, 0x38, 0x90], ..HudState::default() };
        for (stage, bit) in [(0, 0x40), (1, 0x80), (2, 0x100)] {
            assert!(s.set_sight_stage(stage));
            assert_eq!(s.sight_stage(), Some(stage));
            assert_eq!(s.masks()[0], bit | 0x14);
        }
        assert!(!s.set_sight_stage(3));
        assert_eq!(s.sight_stage(), Some(2));
        for (pass, bit) in [(WeaponPass::Primary, 1), (WeaponPass::OffHand, 2), (WeaponPass::Backpack, 4)] {
            s.set_weapon_pass(Some(pass));
            assert_eq!(s.weapon_pass(), Some(pass));
            assert_eq!(s.masks()[2], 0x38 | bit);
        }
        s.set_weapon_pass(None);
        s.set_charge(0.625);
        s.set_extra_shield(0.5);
        assert_eq!(s.input(0x2a).0, 0.625);
        assert_eq!(s.input(16).0, 1.5);
        s.clock_seconds = Some(125);
        assert_eq!(s.clock_text().as_deref(), Some("2:05"));
        assert_eq!(s.masks(), [0x1114, 0x20, 0x38, 0x50]);
        s.clock_seconds = Some(9);
        assert_eq!(s.clock_text().as_deref(), Some(" :09"));
        s.clock_seconds = None;
        s.set_extra_shield(0.0);
        assert_eq!(s.masks(), [0x114, 0x20, 0x38, 0x90]);
    }

    /// A converted meter takes the byte its source did: rounds loaded, 0
    /// at least, 4 a round, 1 more (`tags::weapon_hud::meter_fill`).
    #[test]
    fn converted_weapon_inputs_take_the_whole_tuple() {
        use tags::weapon_hud as weapon;
        let mut s = HudState { rounds_loaded: 30, rounds_reserve: 90, ..HudState::playing() };
        assert_eq!(s.values([weapon::METER + 1, 0, 4, 1]), [121.0 / 255.0, 0.0, 0.0, 0.0]);
        assert_eq!(s.values([weapon::MAGAZINES, 0x33, 0, 0])[0], 2.0, "two whole magazines of 36 in 90");
        assert!(s.values([weapon::RANGE, 0, 0, 0])[0].is_nan(), "no target");
        assert_eq!(s.values([16, 17, 0, 1]), [1.0, 1.0, 0.0, 1.0], "a retail widget reads each byte");
        let low = [0, 8, 0, 10];
        assert!(![3, 8, 9, 10].iter().any(|&k| s.warns(k, low)));
        s.rounds_loaded = 8;
        assert!(s.warns(3, low) && !s.warns(10, low));
        s.rounds_reserve = 0;
        assert!(!s.warns(3, low) && s.warns(10, low));
        s.rounds_loaded = 0;
        assert!(s.warns(8, low) && !s.warns(10, low));
    }

    /// Reload, No ammo and No grenades lie over one another on the screen:
    /// each has a state of its own, where the others are not said.
    #[test]
    fn each_thing_the_hud_says_has_a_state_where_it_alone_is_said() {
        let low = [0, 8, 0, 10];
        let mut s = HudState { rounds_loaded: 24, rounds_reserve: 90, ..HudState::playing() };
        assert_eq!(s.said(), None);
        let said = |s: &HudState| [3u8, 10, 8, 9].into_iter().filter(|&k| s.warns(k, low)).filter_map(Said::of).collect::<Vec<_>>();
        assert!(said(&s).is_empty());
        for one in Said::ALL.into_iter().chain(Said::ALL.into_iter().rev()) {
            s.set_said(Some(one));
            assert_eq!(said(&s), [one]);
            assert_eq!(s.said(), Some(one));
        }
        s.set_said(None);
        assert!(said(&s).is_empty() && s.said().is_none());
        // What is not empty is left as it was set.
        let mut s = HudState { rounds_loaded: 24, frags: 1, ..HudState::playing() };
        s.set_said(Some(Said::NoGrenades));
        assert_eq!(s.rounds_loaded, 24);
        // A battery weapon has no magazine.
        let mut s = HudState { magazine: 0, rounds_loaded: 0, rounds_reserve: 0, ..HudState::playing() };
        s.set_said(Some(Said::Reload));
        assert_eq!(said(&s), [Said::Reload]);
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
