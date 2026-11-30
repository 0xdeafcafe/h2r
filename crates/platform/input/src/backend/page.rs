//! Pads a web page fills (docs/runtime/web-runtime/web-runtime.md, "Input"): the
//! browser's Gamepad API and keyboard, which the page maps to an Xbox
//! report once per animation frame and hands over with [`PagePads::set`].
//! The four slots are the guest's four controller ports; a slot with a
//! report is a connected pad on that port, an empty one is unplugged.
//!
//! No clock and no thread: it builds and runs on wasm32-unknown-unknown,
//! and the reports are already in Xbox units, so no deadzone is cut
//! ([`HostPadState::from_gamepad`]).

use std::sync::{Arc, Mutex, MutexGuard};

use crate::HostBackend;
use crate::gamepad::Gamepad;
use crate::host::{HostPad, HostPadId, HostPadState};

/// Controller ports the page can fill.
pub const PORTS: usize = 4;

/// Cloneable handle to the page's four pads: one clone goes into the
/// [`InputManager`](crate::InputManager) as a backend, the page's side
/// keeps another and sets each port's report every frame, and each pad's
/// name (the browser's `Gamepad.id`) when it changes: the name is what
/// [`crate::active::pad_kind`] reads to pick the button icons.
#[derive(Clone, Default)]
pub struct PagePads(Arc<Mutex<Slots>>);

#[derive(Default)]
struct Slots {
    pads: [Option<Gamepad>; PORTS],
    names: [Option<String>; PORTS],
}

impl PagePads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Port `port`'s report for this frame; `None` unplugs the pad. A port
    /// past [`PORTS`] is ignored.
    pub fn set(&self, port: usize, pad: Option<Gamepad>) {
        if let Some(slot) = self.lock().pads.get_mut(port) {
            *slot = pad;
        }
    }

    /// Port `port`'s pad's name (the browser's `Gamepad.id`); `None` is
    /// `page pad N`. A port past [`PORTS`] is ignored.
    pub fn set_name(&self, port: usize, name: Option<String>) {
        if let Some(slot) = self.lock().names.get_mut(port) {
            *slot = name;
        }
    }

    /// Port `port`'s report as last set.
    pub fn get(&self, port: usize) -> Option<Gamepad> {
        self.lock().pads.get(port).copied().flatten()
    }

    fn lock(&self) -> MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl HostBackend for PagePads {
    fn name(&self) -> &str {
        "page"
    }

    fn poll(&mut self) -> Vec<HostPad> {
        let slots = self.lock();
        slots
            .pads
            .iter()
            .zip(&slots.names)
            .enumerate()
            .filter_map(|(port, (pad, name))| {
                pad.map(|g| HostPad {
                    id: HostPadId(port as u64),
                    name: name.clone().unwrap_or_else(|| format!("page pad {}", port + 1)),
                    state: HostPadState::from_gamepad(g),
                    physical: false,
                    supports_rumble: false,
                })
            })
            .collect()
    }

    /// Each slot is its own port.
    fn preferred_port(&self, id: HostPadId) -> Option<usize> {
        usize::try_from(id.0).ok().filter(|&p| p < PORTS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{AnalogButton, Buttons};
    use crate::host::ConvertConfig;
    use crate::{InputManager, PortIndex};

    fn pad() -> Gamepad {
        let mut g = Gamepad {
            buttons: Buttons::START,
            thumb_lx: 1000,
            thumb_ly: -2000,
            ..Gamepad::default()
        };
        g.analog[AnalogButton::A.index()] = 255;
        g
    }

    #[test]
    fn a_set_port_is_a_pad_on_that_port() {
        let pads = PagePads::new();
        let mut m = InputManager::new(ConvertConfig::default()).unwrap();
        m.add_backend(Box::new(pads.clone()));
        pads.set(2, Some(pad()));
        m.sync();
        assert_eq!(m.connected_mask(), 1 << 2);
        let h = m.open(PortIndex::new(2).unwrap()).unwrap();
        m.poll(h).unwrap();
        let g = m.peek_state(h).unwrap().gamepad;
        assert!(g.buttons.contains(Buttons::START));
        assert_eq!(g.analog[AnalogButton::A.index()], 255);
        assert_eq!((g.thumb_lx, g.thumb_ly), (1000, -2000));
        pads.set(2, None);
        m.sync();
        assert_eq!(m.connected_mask(), 0);
    }

    /// The browser's name for the pad is the pad's, so its kind (and the
    /// button icons) follow it.
    #[test]
    fn a_named_port_reports_its_name() {
        let mut pads = PagePads::new();
        pads.set(0, Some(pad()));
        pads.set(1, Some(pad()));
        pads.set_name(0, Some("DualSense Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)".into()));
        let polled = pads.poll();
        assert_eq!(crate::active::pad_kind(&polled[0].name), crate::active::DeviceKind::PlayStation);
        assert_eq!(polled[1].name, "page pad 2");
        pads.set_name(0, None);
        assert_eq!(pads.poll()[0].name, "page pad 1");
    }

    #[test]
    fn ports_past_four_are_ignored() {
        let pads = PagePads::new();
        pads.set(PORTS, Some(pad()));
        assert!((0..=PORTS).all(|p| pads.get(p).is_none()));
        pads.set(0, Some(pad()));
        assert_eq!(pads.get(0), Some(pad()));
    }
}
