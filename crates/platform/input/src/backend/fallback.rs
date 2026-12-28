//! Keyboard/mouse and the first physical controller share player one.
use std::collections::HashMap;

use crate::HostBackend;
use crate::backend::keyboard::KeyboardMouse;
use crate::gamepad::{Gamepad, Rumble};
use crate::host::{ConvertConfig, HostPad, HostPadId, HostPadState};
use crate::lightbar::Rgb;
use crate::report::DeviceInfo;

/// One persistent virtual pad plus the remaining physical controllers.
/// The virtual pad accepts feedback even with no motors attached. With the
/// keyboard disabled, attach physical backends directly for native hotplug.
pub struct KeyboardFallback {
    keyboard: KeyboardMouse,
    physical: Option<Box<dyn HostBackend>>,
    convert: ConvertConfig,
    primary: Option<HostPadId>,
    ids: HashMap<HostPadId, HostPadId>,
    next_id: u64,
    rumble: Rumble,
    lightbar: Option<Rgb>,
    previous_pad: Gamepad,
    keyboard_activity: u64,
}

impl KeyboardFallback {
    pub fn new(
        keyboard: KeyboardMouse,
        physical: Option<Box<dyn HostBackend>>,
        convert: ConvertConfig,
    ) -> Self {
        Self {
            keyboard,
            physical,
            convert,
            primary: None,
            ids: HashMap::new(),
            next_id: 1,
            rumble: Rumble::default(),
            lightbar: None,
            previous_pad: Gamepad::default(),
            keyboard_activity: 0,
        }
    }
}

/// `keyboard` over `pad`: buttons of either, the harder press of each
/// analog button, and each stick from whichever is pushed further
/// (`keyboard` on a tie). The agent's pad steps merge over a controller's
/// read the same way ([`crate::backend::remote`]).
pub fn merge(mut pad: Gamepad, keyboard: Gamepad) -> Gamepad {
    pad.buttons = pad.buttons | keyboard.buttons;
    for (pressure, key) in pad.analog.iter_mut().zip(keyboard.analog) {
        *pressure = (*pressure).max(key);
    }
    // Pick a whole stick by deflection; preserve its direction. Keyboard wins
    // a tie, so a full key press can override a pad held at its endpoint.
    let strength = |x: i16, y: i16| i64::from(x).pow(2) + i64::from(y).pow(2);
    if strength(keyboard.thumb_lx, keyboard.thumb_ly) >= strength(pad.thumb_lx, pad.thumb_ly) {
        (pad.thumb_lx, pad.thumb_ly) = (keyboard.thumb_lx, keyboard.thumb_ly);
    }
    if strength(keyboard.thumb_rx, keyboard.thumb_ry) >= strength(pad.thumb_rx, pad.thumb_ry) {
        (pad.thumb_rx, pad.thumb_ry) = (keyboard.thumb_rx, keyboard.thumb_ry);
    }
    pad
}

impl HostBackend for KeyboardFallback {
    fn name(&self) -> &str {
        "keyboard-fallback"
    }

    fn poll(&mut self) -> Vec<HostPad> {
        let mut pads = self.physical.as_mut().map_or_else(Vec::new, |p| p.poll());
        // A posting headset is player one: whoever wears it plays, even
        // with a pad already connected (that one moves to port 1).
        let selected = pads
            .iter()
            .position(|p| p.name == super::HEADSET_PAD_NAME)
            .or_else(|| self.primary.and_then(|id| pads.iter().position(|p| p.id == id)))
            .or_else(|| (!pads.is_empty()).then_some(0));
        let primary = selected.map(|i| pads.remove(i));
        let new_id = primary.as_ref().map(|p| p.id);
        let primary_changed = self.primary != new_id;
        if primary_changed {
            if let Some(backend) = &mut self.physical {
                if let Some(old) = self.primary {
                    backend.set_rumble(old, Rumble::default());
                    if self.lightbar.is_some() {
                        backend.set_lightbar(old, None);
                    }
                }
                if let Some(pad) = &primary
                    && pad.supports_rumble
                {
                    backend.set_rumble(pad.id, self.rumble);
                }
                // A promoted pad may still have its previous port's colour.
                // Give it port zero's colour even if that port never changed.
                if let Some(pad) = &primary {
                    backend.set_lightbar(pad.id, self.lightbar);
                }
            }
            self.primary = new_id;
        }
        self.ids
            .retain(|id, _| pads.iter().any(|p| p.id == *id) || Some(*id) == self.primary);
        let keyboard = self
            .keyboard
            .poll()
            .pop()
            .map_or_else(Gamepad::default, |pad| {
                pad.state.to_gamepad(&self.convert, false)
            });
        let gamepad = primary.as_ref().map_or_else(Gamepad::default, |p| {
            p.state.to_gamepad(&self.convert, p.physical)
        });
        let active = self.keyboard.active_device();
        let activity = self.keyboard.activity_serial();
        let mut select = false;
        if activity != self.keyboard_activity {
            active.set(crate::active::DeviceKind::Keyboard);
        } else if primary_changed
            || active.get().is_none()
            || crate::active::new_activity(&self.previous_pad, &gamepad)
        {
            if let Some(pad) = &primary {
                active.set_pad(&pad.name);
                select = true;
            } else {
                active.set(crate::active::DeviceKind::Keyboard);
            }
        }
        self.keyboard_activity = activity;
        self.previous_pad = gamepad;
        // Detect activity on the physical sample, then remap just the pad.
        // Keys and mouse already name Xbox controls.
        let gamepad = primary.as_ref().map_or(gamepad, |p| {
            crate::control_sets::remap(&p.name, gamepad, select)
        });
        let mut state = HostPadState::from_gamepad(merge(gamepad, keyboard));
        // The merge goes through the guest's pad, which has no touchpad, so
        // carry the primary pad's across: the debug menu's gate opens on
        // its click and reads its swipes (docs/extensions/debug-menu/debug-menu.md).
        state.touchpad = primary.as_ref().and_then(|p| p.state.touchpad);
        let mut out = vec![HostPad {
            id: HostPadId(0),
            name: "Player one (pad + keyboard/mouse)".into(),
            state,
            physical: false,
            supports_rumble: true,
        }];
        for mut pad in pads {
            pad.id = *self.ids.entry(pad.id).or_insert_with(|| {
                let id = HostPadId(self.next_id);
                self.next_id += 1;
                id
            });
            out.push(pad);
        }
        out
    }

    fn state_read(&mut self, id: HostPadId) {
        if id == HostPadId(0) {
            self.keyboard.state_read(HostPadId(0));
            if let Some(backend) = &mut self.physical
                && let Some(primary) = self.primary
            {
                backend.state_read(primary);
            }
        } else if let Some(backend) = &mut self.physical
            && let Some((host, _)) = self.ids.iter().find(|(_, mapped)| **mapped == id)
        {
            backend.state_read(*host);
        }
    }

    /// Player one's turn is the keyboard pad's (the mouse); a physical
    /// pad's own turn, if its backend has one, follows it on the others.
    fn look_turn(&mut self, id: HostPadId) -> crate::look::Turn {
        if id == HostPadId(0) {
            self.keyboard.look_turn(HostPadId(0))
        } else if let Some(backend) = &mut self.physical
            && let Some((host, _)) = self.ids.iter().find(|(_, mapped)| **mapped == id)
        {
            backend.look_turn(*host)
        } else {
            [0.0; 2]
        }
    }

    fn set_rumble(&mut self, id: HostPadId, rumble: Rumble) {
        if id == HostPadId(0) {
            self.rumble = rumble;
            if let Some(backend) = &mut self.physical
                && let Some(primary) = self.primary
            {
                backend.set_rumble(primary, rumble);
            }
        } else if let Some(backend) = &mut self.physical
            && let Some((host, _)) = self.ids.iter().find(|(_, mapped)| **mapped == id)
        {
            backend.set_rumble(*host, rumble);
        }
    }

    fn set_lightbar(&mut self, id: HostPadId, rgb: Option<Rgb>) {
        let host = if id == HostPadId(0) {
            self.lightbar = rgb;
            self.primary
        } else {
            self.ids
                .iter()
                .find(|(host, mapped)| Some(**host) != self.primary && **mapped == id)
                .map(|(&host, _)| host)
        };
        if let (Some(backend), Some(host)) = (&mut self.physical, host) {
            backend.set_lightbar(host, rgb);
        }
    }

    fn devices(&self) -> Vec<DeviceInfo> {
        self.physical
            .as_ref()
            .map_or_else(Vec::new, |p| p.devices())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scripted::Timeline;
    use crate::bindings::Bindings;
    use crate::device::FeedbackRequest;
    use crate::{InputManager, PortIndex};

    #[test]
    fn keyboard_and_pad_share_port_zero_and_survive_hotplug() {
        let script = Timeline::from_toml("[[frame]]\nat_ticks=0\nbuttons=['b']\nleft_stick=[10000,0]\n[[frame]]\nat_ticks=10\nconnected=false\n[[frame]]\nat_ticks=20\nbuttons=['x']").unwrap().playback();
        let keyboard = KeyboardMouse::new(Bindings::default());
        let mut manager = InputManager::new(ConvertConfig::default()).unwrap();
        manager.add_backend(Box::new(KeyboardFallback::new(
            keyboard.clone(),
            Some(Box::new(script.clone())),
            ConvertConfig::default(),
        )));
        keyboard.key_down("Space");
        keyboard.key_down("W");
        manager.sync();
        let h = manager.open(PortIndex::new(0).unwrap()).unwrap();
        let pad = manager.get_state(h).unwrap().gamepad;
        assert_eq!(pad.analog[..2], [255, 255]);
        assert_eq!((pad.thumb_lx, pad.thumb_ly), (0, 32767));
        keyboard.release_all();
        manager.sync();
        assert_eq!(manager.get_state(h).unwrap().gamepad.thumb_lx, 10000);
        manager
            .set_state(
                h,
                FeedbackRequest {
                    addr: 1,
                    h_event: 0,
                    rumble: Rumble {
                        left_motor: 123,
                        right_motor: 456,
                    },
                },
            )
            .unwrap();
        manager.sync();
        assert_eq!(
            script.rumble(),
            Rumble {
                left_motor: 123,
                right_motor: 456
            }
        );
        assert_eq!(manager.take_completions()[0].status, 0);
        manager.device_changes();
        script.advance_to(10).unwrap();
        manager.sync();
        assert_eq!(manager.get_state(h).unwrap().gamepad, Gamepad::default());
        assert_eq!(manager.connected_mask(), 1);
        assert_eq!(
            manager.device_changes(),
            (0, 0),
            "keyboard pad stays connected"
        );
        script.advance_to(20).unwrap();
        manager.sync();
        assert_eq!(manager.get_state(h).unwrap().gamepad.analog[2], 255);
        assert_eq!(
            script.rumble().left_motor,
            123,
            "restore last output on attach"
        );
    }
    #[test]
    fn extra_ports_keep_identity_and_rumble_routes_to_their_physical_pad() {
        use std::sync::{Arc, Mutex};
        #[derive(Default)]
        struct Shared {
            pads: Vec<HostPad>,
            rumble: Vec<(HostPadId, Rumble)>,
        }
        struct Physical(Arc<Mutex<Shared>>);
        impl HostBackend for Physical {
            fn name(&self) -> &str {
                "test"
            }
            fn poll(&mut self) -> Vec<HostPad> {
                self.0.lock().unwrap().pads.clone()
            }
            fn set_rumble(&mut self, id: HostPadId, rumble: Rumble) {
                self.0.lock().unwrap().rumble.push((id, rumble));
            }
        }
        let shared = Arc::new(Mutex::new(Shared {
            pads: (0..5)
                .map(|i| HostPad {
                    id: HostPadId(i),
                    name: format!("pad{i}"),
                    state: HostPadState::from_gamepad(Gamepad {
                        thumb_lx: i as i16 * 1000,
                        ..Default::default()
                    }),
                    physical: true,
                    supports_rumble: true,
                })
                .collect(),
            ..Default::default()
        }));
        let keyboard = KeyboardMouse::new(Bindings::default());
        keyboard.set_enabled(false);
        let mut manager = InputManager::new(Default::default()).unwrap();
        manager.add_backend(Box::new(KeyboardFallback::new(
            keyboard,
            Some(Box::new(Physical(shared.clone()))),
            ConvertConfig::default(),
        )));
        manager.sync();
        assert_eq!(manager.connected_mask(), 15);
        let h0 = manager.open(PortIndex::new(0).unwrap()).unwrap();
        let h1 = manager.open(PortIndex::new(1).unwrap()).unwrap();
        let h2 = manager.open(PortIndex::new(2).unwrap()).unwrap();
        manager.device_changes();
        let rumble = Rumble {
            left_motor: 321,
            right_motor: 456,
        };
        manager
            .set_state(
                h2,
                FeedbackRequest {
                    addr: 1,
                    h_event: 0,
                    rumble,
                },
            )
            .unwrap();
        manager.sync();
        assert!(
            shared
                .lock()
                .unwrap()
                .rumble
                .contains(&(HostPadId(2), rumble))
        );
        shared.lock().unwrap().pads.remove(0);
        manager.sync();
        assert_eq!(
            manager.device_changes(),
            (2, 2),
            "waiting fifth pad fills the promoted pad's old port"
        );
        assert!(manager.get_state(h1).is_err());
        assert_eq!(manager.get_state(h0).unwrap().gamepad.thumb_lx, 1000);
        assert_eq!(manager.get_state(h2).unwrap().gamepad.thumb_lx, 2000);
        shared.lock().unwrap().pads.reverse();
        manager.sync();
        assert_eq!(
            manager.get_state(h0).unwrap().gamepad.thumb_lx,
            1000,
            "retain selected primary across enumeration reordering"
        );
    }
    #[test]
    fn a_posting_headset_takes_player_one_from_a_connected_pad() {
        use std::sync::{Arc, Mutex};
        struct Physical(Arc<Mutex<Vec<HostPad>>>);
        impl HostBackend for Physical {
            fn name(&self) -> &str {
                "test"
            }
            fn poll(&mut self) -> Vec<HostPad> {
                self.0.lock().unwrap().clone()
            }
        }
        let pad = |id: u64, name: &str, lx: i16| HostPad {
            id: HostPadId(id),
            name: name.into(),
            state: HostPadState::from_gamepad(Gamepad { thumb_lx: lx, ..Default::default() }),
            physical: true,
            supports_rumble: true,
        };
        let shared = Arc::new(Mutex::new(vec![pad(7, "DualSense", 1000)]));
        let keyboard = KeyboardMouse::new(Bindings::default());
        keyboard.set_enabled(false);
        let mut manager = InputManager::new(Default::default()).unwrap();
        manager.add_backend(Box::new(KeyboardFallback::new(
            keyboard,
            Some(Box::new(Physical(shared.clone()))),
            ConvertConfig::default(),
        )));
        manager.sync();
        let h0 = manager.open(PortIndex::new(0).unwrap()).unwrap();
        assert_eq!(manager.get_state(h0).unwrap().gamepad.thumb_lx, 1000, "the pad first");
        // The headset starts posting after the pad was already player one.
        shared.lock().unwrap().push(pad(1, crate::backend::HEADSET_PAD_NAME, 2000));
        manager.sync();
        assert_eq!(manager.get_state(h0).unwrap().gamepad.thumb_lx, 2000, "the headset is player one");
    }
    #[test]
    fn last_used_device_follows_keyboard_and_pad_activity() {
        use crate::active::DeviceKind;
        use std::sync::{Arc, Mutex};
        struct Physical(Arc<Mutex<(String, Gamepad)>>);
        impl HostBackend for Physical {
            fn name(&self) -> &str {
                "test"
            }
            fn poll(&mut self) -> Vec<HostPad> {
                let (name, pad) = self.0.lock().unwrap().clone();
                vec![HostPad {
                    id: HostPadId(7),
                    name,
                    state: HostPadState::from_gamepad(pad),
                    physical: false,
                    supports_rumble: false,
                }]
            }
            fn set_rumble(&mut self, _: HostPadId, _: Rumble) {}
        }
        let pad = Arc::new(Mutex::new((
            "DualSense Wireless Controller".to_owned(),
            Gamepad::default(),
        )));
        let keyboard = KeyboardMouse::new(Bindings::default());
        let active = keyboard.active_device();
        let mut both = KeyboardFallback::new(
            keyboard.clone(),
            Some(Box::new(Physical(Arc::clone(&pad)))),
            Default::default(),
        );
        // Before use, identify the attached pad.
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::PlayStation));
        // A key press claims the keyboard, and releasing it changes nothing.
        keyboard.key_down("Space");
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        keyboard.key_up("Space");
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        // A pad button claims the pad, by the pad's kind.
        pad.lock().unwrap().1.analog[0] = 255;
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::PlayStation));
        // A fresh key press wins even while the pad button is held.
        keyboard.key_down("Space");
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        // The pad goes idle while the key is still held: keyboard again.
        pad.lock().unwrap().1 = Gamepad::default();
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        // Another pad's name gives the Xbox kind.
        keyboard.key_up("Space");
        *pad.lock().unwrap() = (
            "Xbox Wireless Controller".to_owned(),
            Gamepad {
                thumb_lx: 30_000,
                ..Default::default()
            },
        );
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Xbox));
        // Slow mouse movement must switch too, despite being below a pad's
        // drift threshold. The still-held physical stick must not steal it.
        keyboard.mouse_motion(0.25, 0.0);
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Keyboard));
        // A fresh pad button works even with a key still held.
        keyboard.key_down("Space");
        both.poll();
        pad.lock().unwrap().1.analog[1] = 255;
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Xbox));
        // OS autorepeat of the same held key is not new activity.
        keyboard.key_down("Space");
        both.poll();
        assert_eq!(active.get(), Some(DeviceKind::Xbox));
    }

    /// Player one is rebuilt from the guest's pad, which has no touchpad;
    /// the primary pad's touchpad must survive it, or the debug menu never
    /// sees a DualShock 4's or DualSense's click.
    #[test]
    fn player_one_keeps_the_primary_pads_touchpad() {
        use crate::host::Touchpad;
        struct Physical(Vec<Option<Touchpad>>);
        impl HostBackend for Physical {
            fn name(&self) -> &str {
                "test"
            }
            fn poll(&mut self) -> Vec<HostPad> {
                (0..self.0.len())
                    .map(|i| HostPad {
                        id: HostPadId(i as u64 + 10),
                        name: format!("pad{i}"),
                        state: HostPadState {
                            touchpad: self.0[i],
                            ..Default::default()
                        },
                        physical: true,
                        supports_rumble: false,
                    })
                    .collect()
            }
        }
        let click = Touchpad {
            click: true,
            primary: Some((0.1, 0.2)),
            secondary: None,
        };
        let second = Touchpad {
            primary: Some((-0.5, 0.5)),
            ..Default::default()
        };
        let mut both = KeyboardFallback::new(
            KeyboardMouse::new(Bindings::default()),
            Some(Box::new(Physical(vec![Some(click), Some(second)]))),
            Default::default(),
        );
        let pads = both.poll();
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[0].id, HostPadId(0), "player one");
        assert_eq!(
            pads[0].state.touchpad,
            Some(click),
            "the primary's touchpad"
        );
        assert_eq!(
            pads[1].state.touchpad,
            Some(second),
            "the others keep theirs"
        );
        // A primary without one: none on player one either.
        let mut plain = KeyboardFallback::new(
            KeyboardMouse::new(Bindings::default()),
            Some(Box::new(Physical(vec![None]))),
            Default::default(),
        );
        assert_eq!(plain.poll()[0].state.touchpad, None);
        // No pad at all: the keyboard alone has none.
        let mut alone = KeyboardFallback::new(
            KeyboardMouse::new(Bindings::default()),
            None,
            Default::default(),
        );
        assert_eq!(alone.poll()[0].state.touchpad, None);
    }
}
