//! Resolve enabled packages once, before the renderer and fonts cache art.
//! Input and prompt replacement share the same ordered list of devices.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, RwLock, RwLockReadGuard};

use content::controls::{ButtonSet, CursorSet, Headset, Sets, bake};

#[derive(Clone)]
pub struct HeadsetCursor {
    pub picture: bool,
    pub colour: [u8; 3],
    pub rest: Vec<u8>,
    pub pressed: Vec<u8>,
}

// A package can change just the panel or beam and keep the Quest's stock
// pictures. Send the same artwork that the headset bundles in that case.
const STOCK: [[&[u8]; 2]; 2] = [
    [
        include_bytes!("../../../../../content/ui/art/cursor-dot-human.png"),
        include_bytes!("../../../../../content/ui/art/cursor-dot-human-pressed.png"),
    ],
    [
        include_bytes!("../../../../../content/ui/art/cursor-dot-covenant.png"),
        include_bytes!("../../../../../content/ui/art/cursor-dot-covenant-pressed.png"),
    ],
];

struct Art {
    #[cfg(any(feature = "gpu", test))]
    desktop: [Vec<u8>; 2],
    headset: [Vec<u8>; 2],
}

impl Art {
    fn new(set: &CursorSet) -> Result<Self, String> {
        Ok(Self {
            #[cfg(any(feature = "gpu", test))]
            desktop: [bake::desktop_rgba(set, false)?, bake::desktop_rgba(set, true)?],
            headset: [bake::headset_png(set, false)?, bake::headset_png(set, true)?],
        })
    }
}

#[derive(Default)]
struct Active {
    art: [Option<Arc<Art>>; 2],
    buttons: Arc<Vec<ButtonSet>>,
    settings: Option<Headset>,
}

impl Active {
    fn collect(packages: Vec<Sets>) -> Self {
        let mut active = Self::default();
        let mut devices = HashSet::new();
        let mut buttons = Vec::new();
        // Work backwards: the highest priority assignment wins separately
        // for each species and device. An unused copy never shadows a set.
        for sets in packages.into_iter().rev() {
            active.settings = active.settings.or(sets.headset);
            for set in sets.buttons.into_iter().rev() {
                let name = set.device.trim();
                if !name.is_empty() && devices.insert(name.to_ascii_lowercase()) {
                    buttons.push(set);
                }
            }
            for set in sets.cursors.into_iter().rev() {
                let wanted = [set.spartan, set.elite];
                if !wanted.iter().zip(&active.art).any(|(&use_it, slot)| use_it && slot.is_none()) {
                    continue;
                }
                let art = match Art::new(&set) {
                    Ok(art) => Arc::new(art),
                    Err(why) => {
                        logging::gap!((), "Cannot use cursor {}. {why}", set.name);
                        continue;
                    }
                };
                for (assigned, slot) in wanted.into_iter().zip(&mut active.art) {
                    if assigned && slot.is_none() {
                        *slot = Some(art.clone());
                    }
                }
            }
        }
        buttons.reverse();
        active.buttons = Arc::new(buttons);
        active
    }

    fn headset(&self, covenant: bool) -> Option<HeadsetCursor> {
        let index = usize::from(covenant);
        let art = self.art[index].as_ref();
        if self.settings.is_none() && art.is_none() {
            return None;
        }
        let Headset { picture, colour, .. } = self.settings.unwrap_or_default();
        let [rest, pressed] = if !picture {
            [Vec::new(), Vec::new()]
        } else if let Some(art) = art {
            art.headset.clone()
        } else {
            STOCK[index].map(<[u8]>::to_vec)
        };
        Some(HeadsetCursor { picture, colour, rest, pressed })
    }
}

static ACTIVE: LazyLock<RwLock<Active>> = LazyLock::new(RwLock::default);
static REVISION: AtomicU64 = AtomicU64::new(0);

fn active() -> RwLockReadGuard<'static, Active> {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner())
}

/// Replace all active sets, in package load order (low priority first).
/// Installing an empty list restores the game's standard choices.
pub fn install(sets: Vec<Sets>) {
    let selected = Active::collect(sets);
    let mappings = selected.buttons.iter().map(|b| (b.device.clone(), b.mapping)).collect();
    let mut slot = ACTIVE.write().unwrap_or_else(|e| e.into_inner());
    input::control_sets::install(mappings);
    *slot = selected;
    REVISION.fetch_add(1, Ordering::Release);
}

/// The Quest sender only needs a new PNG pair when this or the species changes.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub fn buttons() -> Arc<Vec<ButtonSet>> {
    active().buttons.clone()
}

pub fn headset_settings() -> Option<Headset> {
    active().settings
}

pub fn headset(covenant: bool) -> Option<HeadsetCursor> {
    active().headset(covenant)
}

#[cfg(feature = "gpu")]
pub(super) fn desktop(covenant: bool, pressed: bool) -> Option<Vec<u8>> {
    Some(active().art[usize::from(covenant)].as_ref()?.desktop[usize::from(pressed)].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(i: usize) -> CursorSet {
        CursorSet {
            name: format!("Set {i}"),
            rest: STOCK[i][0].to_vec(),
            pressed: STOCK[i][1].to_vec(),
            size: 32,
            hot: [[8, 8]; 2],
            same: true,
            spartan: true,
            elite: i == 0,
        }
    }

    fn buttons_for(device: &str) -> ButtonSet {
        ButtonSet {
            name: device.into(),
            device: device.into(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(),
            copied: Default::default(),
        }
    }

    #[test]
    fn package_priority_is_per_character_and_per_device() {
        let first = Sets {
            cursors: vec![cursor(0)],
            buttons: vec![buttons_for("PAD"), buttons_for("Arcade"), buttons_for("")],
            headset: Some(Headset { colour: [1, 2, 3], ..Headset::default() }),
        };
        let mut pad = buttons_for("Pad");
        pad.mapping.swap(0, 1);
        let last = Sets {
            cursors: vec![cursor(1)],
            buttons: vec![pad.clone()],
            headset: None,
        };
        let active = Active::collect(vec![first, last]);
        assert_eq!(*active.buttons, [buttons_for("Arcade"), pad]);
        for (covenant, set) in [(false, cursor(1)), (true, cursor(0))] {
            let art = active.art[usize::from(covenant)].as_ref().unwrap();
            let quest = active.headset(covenant).unwrap();
            assert!(quest.picture);
            assert_eq!(quest.colour, [1, 2, 3]);
            assert_eq!(quest.rest, bake::headset_png(&set, false).unwrap());
            assert_eq!(quest.pressed, bake::headset_png(&set, true).unwrap());
            for pressed in [false, true] {
                assert_eq!(art.desktop[usize::from(pressed)], bake::desktop_rgba(&set, pressed).unwrap());
            }
        }
    }

    #[test]
    fn headset_settings_without_a_set_keep_both_stock_pictures() {
        let active = Active::collect(vec![Sets { headset: Some(Headset::default()), ..Sets::default() }]);
        let art = active.headset(true).unwrap();
        assert_eq!(art.rest, STOCK[1][0]);
        assert_eq!(art.pressed, STOCK[1][1]);
        assert!(art.picture);
        assert!(active.art[1].is_none());
        assert!(Active::collect(vec![]).headset(false).is_none());
    }

    #[test]
    fn dot_mode_keeps_the_beam_colour_and_skips_the_picture_payload() {
        let first = Sets { headset: Some(Headset::default()), ..Sets::default() };
        let last = Sets {
            headset: Some(Headset { picture: false, colour: [40, 50, 60], ..Headset::default() }),
            cursors: vec![cursor(0)],
            ..Sets::default()
        };
        let art = Active::collect(vec![first, last]).headset(false).unwrap();
        assert_eq!(art.colour, [40, 50, 60]);
        assert!(!art.picture);
        assert!(art.rest.is_empty() && art.pressed.is_empty());
    }
}
