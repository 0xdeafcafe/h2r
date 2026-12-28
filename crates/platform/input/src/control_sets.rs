//! Package controller sets. Indices follow the font's BUTTON_UNITS, not
//! HostButton: A B X Y Black White LT RT, D-pad up/down/left/right, Start
//! Back, left/right sticks, left/right stick clicks. The mapping is read
//! simultaneously: mapping[A] = B means physical B feeds Xbox A.
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::host::{ANALOG_PRESSED, ConvertConfig};
use crate::{Buttons, Gamepad, HostPad};

type Mapping = [u8; 18];

#[derive(Default)]
struct Registry {
    sets: Vec<(String, Mapping)>,
    primary: String,
}

impl Registry {
    fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        self.sets.iter().rposition(|(device, _)| device.trim().eq_ignore_ascii_case(name))
    }

    fn route(&mut self, name: &str, select: bool) -> Option<usize> {
        if select && self.primary != name {
            name.clone_into(&mut self.primary);
        }
        self.find(name)
    }
}

static SETS: Mutex<Registry> = Mutex::new(Registry { sets: Vec::new(), primary: String::new() });
// Prompt substitution can run for every character. Keep the read lock-free.
static ACTIVE: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Replace all package bindings. The last full name match wins, ignoring
/// surrounding whitespace and ASCII case. Empty device names do not match.
pub fn install(sets: Vec<(String, [u8; 18])>) {
    let mut registry = SETS.lock().unwrap();
    registry.sets = sets;
    ACTIVE.store(registry.find(&registry.primary).unwrap_or(usize::MAX), Ordering::Release);
}

/// Index in the installed list for the last-used player-one pad. Keyboard,
/// mouse, touch and unrecognised devices use the game's usual icon choice.
pub fn active() -> Option<usize> {
    let index = ACTIVE.load(Ordering::Acquire);
    (index != usize::MAX).then_some(index)
}

pub(crate) fn clear_active() {
    let mut registry = SETS.lock().unwrap();
    registry.primary.clear();
    ACTIVE.store(usize::MAX, Ordering::Release);
}

pub(crate) fn remap(name: &str, pad: Gamepad, select: bool) -> Gamepad {
    let mapping = {
        let mut registry = SETS.lock().unwrap();
        let index = registry.route(name, select);
        if select {
            ACTIVE.store(index.unwrap_or(usize::MAX), Ordering::Release);
        }
        index.map(|i| registry.sets[i].1)
    };
    mapping.map_or(pad, |mapping| apply(pad, mapping))
}

fn digital(index: u8) -> Option<Buttons> {
    match index {
        8 => Some(Buttons::DPAD_UP),
        9 => Some(Buttons::DPAD_DOWN),
        10 => Some(Buttons::DPAD_LEFT),
        11 => Some(Buttons::DPAD_RIGHT),
        12 => Some(Buttons::START),
        13 => Some(Buttons::BACK),
        16 => Some(Buttons::LEFT_THUMB),
        17 => Some(Buttons::RIGHT_THUMB),
        _ => None,
    }
}

fn pressure(pad: Gamepad, index: u8) -> u8 {
    if let Some(bit) = digital(index) {
        if pad.buttons.contains(bit) { 255 } else { 0 }
    } else {
        pad.analog.get(usize::from(index)).copied().unwrap_or(0)
    }
}

fn apply(pad: Gamepad, mapping: Mapping) -> Gamepad {
    let mut out = pad;
    for (target, source) in (0u8..18).zip(mapping) {
        // A stick is a pair of axes. A malformed map keeps the original
        // sample intact, including every button and both axes of each stick.
        if source >= 18 || matches!(source, 14 | 15) != matches!(target, 14 | 15) {
            return pad;
        }
        match target {
            14 if source == 15 => (out.thumb_lx, out.thumb_ly) = (pad.thumb_rx, pad.thumb_ry),
            15 if source == 14 => (out.thumb_rx, out.thumb_ry) = (pad.thumb_lx, pad.thumb_ly),
            14 | 15 => {}
            0..=7 => out.analog[usize::from(target)] = pressure(pad, source),
            _ => {
                if let Some(bit) = digital(target) {
                    out.buttons.set(bit, pressure(pad, source) >= ANALOG_PRESSED);
                }
            }
        }
    }
    for pair in [
        Buttons::DPAD_UP | Buttons::DPAD_DOWN,
        Buttons::DPAD_LEFT | Buttons::DPAD_RIGHT,
    ] {
        if out.buttons.contains(pair) {
            out.buttons.set(pair, false);
        }
    }
    out
}

// Studio supplies its own backend's raw samples. Do not open a second HID
// reader or capture the combined keyboard/gamepad input seen by the guest.
#[derive(Default)]
struct Capture {
    armed: bool,
    neutral: bool,
    release: bool,
    press: Option<(String, u8)>,
}

impl Capture {
    fn observe(&mut self, pads: &[HostPad]) -> bool {
        if !self.armed && !self.release {
            return false;
        }
        let down = pads.iter().find_map(|p| {
            let pad = p.state.to_gamepad(&ConvertConfig::default(), false);
            let stick = |x: i16, y: i16| x.unsigned_abs().max(y.unsigned_abs()) >= 16384;
            // A click can push the stick sideways. Prefer the actual button.
            let index = (0..18).find(|&i| pressure(pad, i) >= 128)
                .or_else(|| stick(pad.thumb_lx, pad.thumb_ly).then_some(14))
                .or_else(|| stick(pad.thumb_rx, pad.thumb_ry).then_some(15))?;
            Some((&p.name, index))
        });
        if let Some((name, index)) = down {
            if self.armed && self.neutral {
                self.press = Some((name.clone(), index));
                self.armed = false;
                self.release = true;
            }
        } else {
            self.neutral = true;
            self.release = false;
        }
        true
    }
}

static CAPTURE: Mutex<Capture> = Mutex::new(Capture {
    armed: false,
    neutral: false,
    release: false,
    press: None,
});

/// Arm for one fresh press after neutral, or cancel and discard any result.
pub fn listen(enabled: bool) {
    let mut capture = CAPTURE.lock().unwrap();
    capture.armed = enabled;
    capture.neutral = false;
    capture.press = None;
}

/// Keep polling while armed and until the captured button comes back up.
pub fn listening() -> bool {
    let capture = CAPTURE.lock().unwrap();
    capture.armed || capture.release
}

/// Supply all pads before merging. When true, give the UI neutral input.
pub fn observe(pads: &[HostPad]) -> bool {
    CAPTURE.lock().unwrap().observe(pads)
}

/// Take the device name and physical control index once, before remapping.
pub fn physical_press() -> Option<(String, u8)> {
    CAPTURE.lock().unwrap().press.take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::fallback::KeyboardFallback;
    use crate::backend::keyboard::KeyboardMouse;
    use crate::bindings::Bindings;
    use crate::{HostBackend, HostPadId, HostPadState, InputManager, PortIndex};

    const IDENTITY: Mapping = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];

    #[test]
    fn device_match_is_the_whole_name_and_later_packages_win() {
        let mut registry = Registry {
            sets: vec![
                ("Pad".into(), IDENTITY),
                ("".into(), IDENTITY),
                ("  PAD  ".into(), IDENTITY),
            ],
            ..Default::default()
        };
        assert_eq!(registry.route(" pad", true), Some(2));
        assert_eq!(registry.route("Pad Pro", false), None);
        assert_eq!(registry.find(&registry.primary), Some(2), "second port stays separate");
        assert_eq!(registry.route("Pad Pro", true), None);
        assert_eq!(registry.find(&registry.primary), None);
        registry.primary.clear();
        assert_eq!(registry.route("pad", false), Some(2));
        assert_eq!(registry.find(&registry.primary), None, "held pad after typing");
    }

    #[test]
    fn mapping_preserves_pressure_and_stick_pairs_and_separates_clicks() {
        let mut mapping = IDENTITY;
        mapping.swap(0, 6);
        mapping.swap(8, 7);
        mapping.swap(14, 15);
        mapping.swap(16, 17);
        let sample = Gamepad {
            buttons: Buttons::DPAD_UP | Buttons::LEFT_THUMB,
            analog: [5, 0, 0, 0, 0, 0, 193, ANALOG_PRESSED - 1],
            thumb_lx: i16::MIN,
            thumb_ly: 155,
            thumb_rx: 10,
            thumb_ry: -4,
        };
        let mapped = apply(sample, mapping);
        assert_eq!(mapped.analog, [193, 0, 0, 0, 0, 0, 5, 255]);
        assert_eq!(mapped.buttons, Buttons::RIGHT_THUMB);
        assert_eq!((mapped.thumb_lx, mapped.thumb_ly), (10, -4));
        assert_eq!((mapped.thumb_rx, mapped.thumb_ry), (i16::MIN, 155));
        mapping[14] = 0;
        assert_eq!(apply(sample, mapping), sample);
        mapping[14] = 255;
        assert_eq!(apply(sample, mapping), sample);
    }

    fn host(sample: Gamepad) -> HostPad {
        HostPad {
            id: HostPadId(7),
            name: "Set routing test pad".into(),
            state: HostPadState::from_gamepad(sample),
            physical: true,
            supports_rumble: false,
        }
    }

    #[test]
    fn mapping_reaches_the_guest_once_and_keeps_keyboard_bindings() {
        struct Pad;
        impl HostBackend for Pad {
            fn name(&self) -> &str {
                "control-sets-test"
            }
            fn poll(&mut self) -> Vec<HostPad> {
                let mut sample = Gamepad::default();
                sample.analog[0] = 255;
                vec![host(sample)]
            }
        }

        // Other input tests run concurrently. Only our unique name has a
        // mapping, and we read the state of this manager's own controller.
        let mut mapping = IDENTITY;
        mapping.swap(0, 1);
        install(vec![("SET ROUTING TEST PAD".into(), mapping)]);
        let cfg = ConvertConfig::default();
        for merged in [true, false] {
            let keyboard = KeyboardMouse::new(Bindings::default());
            let mut input = InputManager::new(cfg).unwrap();
            if merged {
                input.add_backend(Box::new(KeyboardFallback::new(
                    keyboard.clone(),
                    Some(Box::new(Pad)),
                    cfg,
                )));
            } else {
                input.add_backend(Box::new(Pad));
            }
            input.sync();
            let handle = input.open(PortIndex::new(0).unwrap()).unwrap();
            assert_eq!(input.get_state(handle).unwrap().gamepad.analog[..2], [0, 255]);
            if merged {
                keyboard.key_down("Space");
                input.sync();
                assert_eq!(input.get_state(handle).unwrap().gamepad.analog[..2], [255, 255]);
                assert_eq!(keyboard.active_device().get(), Some(crate::active::DeviceKind::Keyboard));
            }
        }
        install(Vec::new());
    }

    #[test]
    fn capture_requires_neutral_and_consumes_only_one_raw_press() {
        let pad = host(Gamepad {
            buttons: Buttons::RIGHT_THUMB,
            thumb_rx: 23000,
            ..Default::default()
        });
        let down = std::slice::from_ref(&pad);
        let idle = [host(Gamepad::default())];
        listen(true);
        assert!(observe(down));
        assert_eq!(physical_press(), None);
        assert!(observe(&idle));
        assert!(observe(down));
        assert_eq!(physical_press(), Some((pad.name.clone(), 17)));
        assert!(observe(down));
        assert_eq!(physical_press(), None);
        assert!(observe(&idle));
        assert!(!listening());
        listen(true);
        observe(&idle);
        listen(false);
        assert!(!observe(down));
        assert_eq!(physical_press(), None);
    }
}
