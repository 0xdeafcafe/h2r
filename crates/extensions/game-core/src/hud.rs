//! Which HUD a game shows: the `hud` of the sandbox the loaded level's
//! image was built for (docs/games/h1/asset-store.md, "Settings"), Halo 2's
//! for a level served from its own file. No setting of the player's
//! decides it.
//!
//! This is the switch, the way `crate::health::set_mode` is the health
//! model's: each game start picks the style from the loaded map
//! ([`style_for_map`], the `hud` feature's game-start observer). The Halo 1
//! HUD itself is another lane's; it reads [`style`] and draws Halo 1's when
//! it says so. Until then nothing reads it, and Halo 2's HUD shows whatever
//! it says.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

use hooks::{BuildError, Builder, Manifest};

/// One local rider's weapon panel. An empty battery still has a panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PogoPanel {
    pub charge: u8,
    pub trick: Option<String>,
}

const SEATS: usize = crate::hud_kit::USERS as usize;
static POGO: Mutex<[Option<PogoPanel>; SEATS]> = Mutex::new([const { None }; SEATS]);

/// Publish a local user's battery and optional display name. Unequipping
/// the stick (`None`) returns the corner to the map's weapon widgets.
pub fn set_pogo(user: u8, charge: Option<u8>, trick: Option<&str>) {
    let mut panels = POGO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = panels.get_mut(usize::from(user)) {
        *slot = charge.map(|n| PogoPanel {
            charge: n.min(9),
            trick: trick.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
        });
    }
}

/// Discard the last roster when the mode or map ends.
pub fn clear_pogo() {
    POGO.lock().unwrap_or_else(|e| e.into_inner()).fill(None);
}

/// Snapshot once per HUD walk so replacement and suppression agree.
pub fn pogo_panel(user: u32) -> Option<PogoPanel> {
    POGO.lock().unwrap_or_else(|e| e.into_inner()).get(user as usize)?.clone()
}

/// A HUD style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudStyle {
    Halo1,
    Halo2,
    Halo3,
}

impl HudStyle {
    pub fn layout(self) -> hud_kit_core::layout::Profile {
        let name = match self {
            HudStyle::Halo1 => "halo1",
            HudStyle::Halo2 => "halo2",
            HudStyle::Halo3 => "halo3",
        };
        hud_kit_core::layout::Profile::named(name).expect("built-in HUD layout")
    }
    fn code(self) -> u8 {
        match self {
            HudStyle::Halo1 => 1,
            HudStyle::Halo2 => 2,
            HudStyle::Halo3 => 3,
        }
    }
    fn from_code(c: u8) -> Option<HudStyle> {
        match c {
            1 => Some(HudStyle::Halo1),
            2 => Some(HudStyle::Halo2),
            3 => Some(HudStyle::Halo3),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            HudStyle::Halo1 => "Halo 1",
            HudStyle::Halo2 => "Halo 2",
            HudStyle::Halo3 => "Halo 3",
        }
    }
}

/// Tests that move the switch hold this, so they don't race.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The style of the game started last; 0 before any.
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// The style the map `name` (the cache header's) shows: its image's
/// sandbox's `hud` ([`crate::sandbox::loaded`]); Halo 2's for a level
/// served from its own file.
pub fn style_for_map(name: &str) -> HudStyle {
    style_of(crate::sandbox::loaded(name).as_ref())
}

/// The style of a level built as `built` (`None`: its own file).
pub fn style_of(built: Option<&crate::sandbox::Built>) -> HudStyle {
    if built.is_some_and(|b| b.halo1_hud) {
        HudStyle::Halo1
    } else if built.is_some_and(|b| b.halo3_hud) {
        HudStyle::Halo3
    } else {
        HudStyle::Halo2
    }
}

/// A game is starting on map `name`: its style from now on.
pub fn start(name: &str) -> HudStyle {
    clear_pogo();
    let s = style_for_map(name);
    ACTIVE.store(s.code(), Ordering::SeqCst);
    s
}

/// The style of the game in progress (Halo 2's before any game).
pub fn style() -> HudStyle {
    HudStyle::from_code(ACTIVE.load(Ordering::SeqCst)).unwrap_or(HudStyle::Halo2)
}

/// The style in force, as a machine snapshot keeps it
/// (docs/runtime/snapshot/snapshots.md): one byte, 0 before any game. It is not
/// picked again from the loaded map at a load, because the choice counts
/// only from a game start and may have changed since the saved one.
pub fn save_state() -> Vec<u8> {
    vec![ACTIVE.load(Ordering::SeqCst)]
}

/// Puts [`save_state`]'s byte back.
pub fn load_state(bytes: &[u8]) -> Result<(), String> {
    match bytes {
        [0] => ACTIVE.store(0, Ordering::SeqCst),
        [c] if HudStyle::from_code(*c).is_some() => ACTIVE.store(*c, Ordering::SeqCst),
        _ => return Err(format!("hud: {} bytes, not a style", bytes.len())),
    }
    Ok(())
}

/// The game-start observer that picks the style.
pub struct Hud;

impl hooks::Feature for Hud {
    fn manifest(&self) -> Manifest {
        Manifest::new("hud", "Which HUD a game shows: Halo 1's or Halo 2's")
            .doc("docs/games/h1/multiplayer/multiplayer.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.game().on_start(
            "pick the HUD style",
            |o| match crate::health::loaded_map_name(&*o.guest()) {
                Ok(name) => {
                    let s = start(&name);
                    logging::info!(target: "hud", "{name}: {} HUD", s.name());
                }
                Err(e) => {
                    logging::warn!(target: "hud", "the map's name could not be read ({e:?}); style unchanged")
                }
            },
        );
        b.snapshot(hooks::SnapshotPolicy::section(save_state, |bytes, _| {
            load_state(bytes)
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(hud: bool) -> crate::sandbox::Built {
        crate::sandbox::Built {
            sandbox: if hud { "halo1" } else { "halo2" }.into(),
            halo1_health: hud,
            halo1_hud: hud,
            halo3_hud: false,
            movement: String::new(),
            formats: Default::default(),
        }
    }

    #[test]
    fn a_level_shows_its_images_sandboxs_hud_and_the_rest_halo2s() {
        crate::sandbox::record("hud_gulch", Some(built(true)));
        assert_eq!(style_for_map("HUD_Gulch "), HudStyle::Halo1);
        crate::sandbox::record("hud_gulch", Some(built(false)));
        assert_eq!(style_for_map("hud_gulch"), HudStyle::Halo2, "Halo 2's sandbox");
        crate::sandbox::record("hud_gulch", None);
        assert_eq!(style_for_map("hud_gulch"), HudStyle::Halo2, "its own file");
        assert_eq!(style_for_map("03a_oldmombasa"), HudStyle::Halo2);
    }

    #[test]
    fn a_halo3_sandbox_shows_halo3s_hud() {
        let b = crate::sandbox::Built {
            sandbox: "halo3".into(),
            halo1_health: false,
            halo1_hud: false,
            halo3_hud: true,
            movement: String::new(),
            formats: Default::default(),
        };
        crate::sandbox::record("hud_h3", Some(b));
        assert_eq!(style_for_map("hud_h3"), HudStyle::Halo3);
        assert_eq!(HudStyle::Halo3.name(), "Halo 3");
        crate::sandbox::record("hud_h3", None);
    }

    #[test]
    fn pogo_is_per_user_and_empty_is_distinct_from_unequipped() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_pogo();
        set_pogo(0, Some(0), None);
        set_pogo(1, Some(10), Some("Flair"));
        assert_eq!(pogo_panel(0), Some(PogoPanel { charge: 0, trick: None }));
        assert_eq!(pogo_panel(1), Some(PogoPanel { charge: 9, trick: Some("Flair".into()) }));
        set_pogo(0, None, Some("Flair"));
        assert_eq!(pogo_panel(0), None);
        assert!(pogo_panel(1).is_some());
        clear_pogo();
        assert_eq!(pogo_panel(1), None);
    }

    #[test]
    fn the_style_counts_from_the_next_start() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::record("hud_a30", Some(built(true)));
        assert_eq!(start("hud_a30"), HudStyle::Halo1);
        crate::sandbox::record("hud_a30", Some(built(false)));
        assert_eq!(style(), HudStyle::Halo1, "the game in progress keeps it");
        assert_eq!(start("hud_a30"), HudStyle::Halo2);
        assert_eq!(style(), HudStyle::Halo2);
    }

    #[test]
    fn a_snapshot_keeps_the_style_in_force() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::record("hud_snap", Some(built(true)));
        start("hud_snap");
        let bytes = save_state();
        assert_eq!(bytes, vec![1]);
        start("hud_lockout");
        load_state(&bytes).unwrap();
        assert_eq!(
            style(),
            HudStyle::Halo1,
            "the saved game's style"
        );
        assert!(load_state(&[4]).is_err());
        assert!(load_state(&[]).is_err());
        assert_eq!(style(), HudStyle::Halo1, "bad bytes change nothing");
        load_state(&[0]).unwrap();
        assert_eq!(save_state(), vec![0]);
    }
}
