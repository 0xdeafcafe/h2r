//! Which HUD a game shows: the HUD model the `hud` word of the sandbox the
//! loaded level's image was built for names (docs/games/h1/asset-store.md,
//! "Settings"; docs/dev/game-capabilities.md), the host's for a level served
//! from its own file. No setting of the player's decides it.
//!
//! A word is a registered game's key, and what its HUD model does (where
//! the sensor centres, which energy weapon HUDs it prefers) is the
//! `game_registry::Hud` that game registers; nothing here asks which game
//! it is. The game-start observer publishes the active style. The loaded
//! map's tag index supplies the matching weapon HUD for the Pogo Stick.

use std::sync::{Mutex, RwLock};

use hooks::{BuildError, Builder, Manifest};

const SEATS: usize = crate::hud_kit::USERS as usize;

/// The shared, empty kit definition identifies the stick even on maps
/// packaged before the game selected a native energy HUD.
#[derive(Default)]
struct PogoHud {
    definitions: Option<(u32, u32)>,
    battery: [Option<f32>; SEATS],
}

static POGO: Mutex<PogoHud> = Mutex::new(PogoHud {
    definitions: None,
    battery: [None; SEATS],
});

/// The stick's kit definition and the weapon HUD it draws through: the
/// style's energy weapon HUDs first, then the host's.
fn energy_hud(style: HudStyle, mut find: impl FnMut(&str) -> Option<u32>) -> Option<(u32, u32)> {
    let source = find(&format!(r"{}\pogo", pogo::FOLDER))?;
    let host = HudStyle::host().model.energy_huds;
    let native = style.model.energy_huds.iter().chain(host).find_map(|path| find(path))?;
    Some((source, native))
}

/// Resolve once when the loaded map's tag index changes, including a
/// snapshot restore. A missing kit or energy HUD leaves the record alone.
pub(crate) fn bind_pogo(style: HudStyle) {
    let definitions = energy_hud(style, |path| sim_bridge::tag_names::datum_of(path, *b"nhdt"));
    *POGO.lock().unwrap_or_else(|e| e.into_inner()) = PogoHud {
        definitions,
        ..Default::default()
    };
}

pub fn set_pogo(user: u8, remaining: Option<f32>) {
    let mut hud = POGO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = hud.battery.get_mut(user as usize) {
        *slot = remaining;
    }
}

pub fn clear_pogo() {
    POGO.lock().unwrap_or_else(|e| e.into_inner()).battery.fill(None);
}

/// The source and native definition and this user's battery fraction.
/// A stowed stick has an icon but carries no charge.
pub fn pogo_battery(user: u32) -> Option<(u32, u32, f32)> {
    let hud = POGO.lock().unwrap_or_else(|e| e.into_inner());
    let (source, native) = hud.definitions?;
    Some((source, native, hud.battery.get(user as usize)?.unwrap_or_default()))
}

/// The host's HUD model when no host is registered: its own sensor table
/// and no energy HUD.
const HOST_MODEL: game_registry::Hud = game_registry::Hud { sensor: game_registry::SensorCentre::Host, energy_huds: &[] };

/// The host's own sensor table (V: (41, -42), (31, -31)), the layout a style
/// whose word has none takes.
const HOST_LAYOUT: hud_kit_core::layout::Profile =
    hud_kit_core::layout::Profile { sensor: [41, -42], split_sensor: [31, -31], pogo_offset: [0, 0], score_offset: [0, 0] };

/// A HUD style: the word a sandbox names a HUD model by, its game's name and
/// the model that game registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudStyle {
    /// The model word (`halo3`); empty for the host's with no host
    /// registered.
    pub word: &'static str,
    /// The name of the game whose HUD it is.
    pub game: &'static str,
    pub model: game_registry::Hud,
}

impl HudStyle {
    /// The style the word `word` names: a registered game's HUD model
    /// (`game_registry::hud_model`).
    pub fn of(word: &str) -> Option<Self> {
        let (game, model) = game_registry::hud_model(word.trim())?;
        Some(Self { word: game.key(), game: game.name(), model })
    }

    /// The host's style: what a level served from its own file shows.
    pub fn host() -> Self {
        game_registry::host()
            .and_then(|g| Some(Self { word: g.key(), game: g.name(), model: g.hud()? }))
            .unwrap_or(Self { word: "", game: "the host", model: HOST_MODEL })
    }

    /// The HUD layout under the style's word (`content/modes/hud-layouts.yaml`);
    /// the host's own table for a word with none.
    pub fn layout(self) -> hud_kit_core::layout::Profile {
        hud_kit_core::layout::Profile::named(self.word).unwrap_or(HOST_LAYOUT)
    }

    /// How the log names it: `Halo 3`.
    pub fn name(self) -> &'static str {
        self.game
    }
}

/// Tests that move the switch hold this, so they don't race.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The style of the game started last; none before any.
static ACTIVE: RwLock<Option<HudStyle>> = RwLock::new(None);

fn active() -> Option<HudStyle> {
    *ACTIVE.read().unwrap_or_else(|e| e.into_inner())
}

fn set_active(s: Option<HudStyle>) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = s;
}

/// The style the map `name` (the cache header's) shows: the model its
/// image's sandbox's `hud` names ([`crate::sandbox::loaded`]); the host's
/// for a level served from its own file.
pub fn style_for_map(name: &str) -> HudStyle {
    style_of(crate::sandbox::loaded(name).as_ref())
}

/// The style of a level built as `built` (`None`: its own file). A word no
/// registered game has a HUD model for shows the host's, said.
pub fn style_of(built: Option<&crate::sandbox::Built>) -> HudStyle {
    let Some(b) = built else { return HudStyle::host() };
    HudStyle::of(&b.hud).unwrap_or_else(|| {
        let host = HudStyle::host();
        logging::warn!(
            target: "hud", "sandbox {}: hud {:?} names no registered HUD model; {}'s HUD shows",
            b.sandbox, b.hud, host.name()
        );
        host
    })
}

/// A game is starting on map `name`: its style from now on.
pub fn start(name: &str) -> HudStyle {
    clear_pogo();
    let s = style_for_map(name);
    set_active(Some(s));
    s
}

/// The style of the game in progress (the host's before any game).
pub fn style() -> HudStyle {
    active().unwrap_or_else(HudStyle::host)
}

/// The style in force, as a machine snapshot keeps it
/// (docs/runtime/snapshot/snapshots.md): its word, empty before any game. It
/// is not picked again from the loaded map at a load, because the choice
/// counts only from a game start and may have changed since the saved one.
pub fn save_state() -> Vec<u8> {
    active().map(|s| s.word.as_bytes().to_vec()).unwrap_or_default()
}

/// Puts [`save_state`]'s word back; a word no registered game has a HUD
/// model for changes nothing.
pub fn load_state(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        set_active(None);
        return Ok(());
    }
    let word = std::str::from_utf8(bytes).map_err(|_| format!("hud: {} bytes, not a model word", bytes.len()))?;
    let s = HudStyle::of(word).filter(|s| s.word == word).ok_or_else(|| format!("hud: {word:?} is not a registered HUD model"))?;
    set_active(Some(s));
    Ok(())
}

/// The game-start observer that picks the style.
pub struct Hud;

impl hooks::Feature for Hud {
    fn manifest(&self) -> Manifest {
        Manifest::new("hud", "Which HUD a game shows: the HUD model of the loaded level's sandbox")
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

/// The style a word names, the games registered (tests).
#[cfg(test)]
pub(crate) fn test_style(word: &str) -> HudStyle {
    crate::register_games();
    HudStyle::of(word).unwrap_or_else(|| panic!("{word} names no HUD model"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(hud: &str) -> crate::sandbox::Built {
        crate::sandbox::Built {
            image: String::new(),
            sandbox: hud.into(),
            health: if hud == "halo1" { "halo1" } else { "halo2" }.into(),
            hud: hud.into(),
            rules: String::new(),
            movement: String::new(),
            game: "halo1".into(),
            formats: Default::default(),
        }
    }

    #[test]
    fn a_level_shows_its_images_sandboxs_hud_and_the_rest_the_hosts() {
        crate::register_games();
        crate::sandbox::record("hud_gulch", Some(built("halo1")));
        assert_eq!(style_for_map("HUD_Gulch "), test_style("halo1"));
        crate::sandbox::record("hud_gulch", Some(built("halo2")));
        assert_eq!(style_for_map("hud_gulch"), test_style("halo2"), "Halo 2's sandbox");
        crate::sandbox::record("hud_gulch", None);
        assert_eq!(style_for_map("hud_gulch"), test_style("halo2"), "its own file");
        assert_eq!(style_for_map("03a_oldmombasa"), HudStyle::host());
        assert_eq!(HudStyle::host(), test_style("halo2"));
    }

    #[test]
    fn a_halo3_sandbox_shows_halo3s_hud() {
        crate::register_games();
        crate::sandbox::record("hud_h3", Some(built("halo3")));
        let s = style_for_map("hud_h3");
        assert_eq!(s, test_style("halo3"));
        assert_eq!(s.name(), "Halo 3");
        assert_eq!(s.model.sensor, game_registry::SensorCentre::Layout);
        crate::sandbox::record("hud_h3", None);
    }

    /// Each HUD word's model, as today's sandboxes have them: Halo 1's
    /// sensor at the map's centre, Halo 2's its own table, Halo 3's its
    /// layout's; each word's layout is its own.
    #[test]
    fn each_hud_word_names_its_games_model() {
        crate::register_games();
        use game_registry::SensorCentre::*;
        for (word, sensor) in [("halo1", Map), ("halo2", Host), ("halo3", Layout)] {
            let s = test_style(word);
            assert_eq!((s.word, s.model.sensor), (word, sensor));
            assert_eq!(Some(s.layout()), hud_kit_core::layout::Profile::named(word), "{word}");
        }
        assert_eq!(test_style("halo3").layout().sensor, [33, -35]);
        assert!(HudStyle::of("campaign-evolved").is_none(), "no HUD of its own");
    }

    #[test]
    fn pogo_uses_only_the_loaded_maps_energy_hud_and_each_users_charge() {
        crate::register_games();
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let find = |name: &str| match name {
            r"objects\weapons\multiplayer\pogo\pogo" => Some(11),
            r"ui\hud\plasma_sword" => Some(12),
            r"halo3\ui\chud\sword_h3_hud" => Some(13),
            r"halo1\weapons\plasma rifle\plasma rifle_h1_weapon_hud" => Some(14),
            _ => None,
        };
        assert_eq!(energy_hud(test_style("halo3"), find), Some((11, 13)));
        assert_eq!(energy_hud(test_style("halo1"), find), Some((11, 14)));
        assert_eq!(energy_hud(test_style("halo2"), find), Some((11, 12)));
        assert_eq!(energy_hud(test_style("halo2"), |_| None), None);
        POGO.lock().unwrap().definitions = energy_hud(test_style("halo2"), find);
        set_pogo(0, Some(0.0));
        set_pogo(1, Some(1.0));
        assert_eq!(pogo_battery(0), Some((11, 12, 0.0)));
        assert_eq!(pogo_battery(1), Some((11, 12, 1.0)));
        set_pogo(1, None);
        assert_eq!(pogo_battery(1), Some((11, 12, 0.0)));
        assert_eq!(pogo_battery(u32::MAX), None);
        *POGO.lock().unwrap() = PogoHud::default();
        assert_eq!(pogo_battery(0), None);
    }

    #[test]
    fn the_style_counts_from_the_next_start() {
        crate::register_games();
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::record("hud_a30", Some(built("halo1")));
        assert_eq!(start("hud_a30"), test_style("halo1"));
        crate::sandbox::record("hud_a30", Some(built("halo2")));
        assert_eq!(style(), test_style("halo1"), "the game in progress keeps it");
        assert_eq!(start("hud_a30"), test_style("halo2"));
        assert_eq!(style(), test_style("halo2"));
    }

    #[test]
    fn a_snapshot_keeps_the_style_in_force() {
        crate::register_games();
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::record("hud_snap", Some(built("halo1")));
        start("hud_snap");
        let bytes = save_state();
        assert_eq!(bytes, b"halo1");
        start("hud_lockout");
        load_state(&bytes).unwrap();
        assert_eq!(style(), test_style("halo1"), "the saved game's style");
        assert!(load_state(b"halo4").is_err());
        assert!(load_state(&[0xff]).is_err());
        assert_eq!(style(), test_style("halo1"), "bad bytes change nothing");
        load_state(&[]).unwrap();
        assert_eq!(save_state(), Vec::<u8>::new());
    }
}
