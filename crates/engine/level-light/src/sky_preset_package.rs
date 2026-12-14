//! The `content/sky` package's `sky-preset` items: the 3D sky's presets
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets").
//!
//! Each item is a `tags/<name>.skyp.yaml` ([`sky_light::preset::SkyPreset`])
//! whose `maps` are the maps its sky is: the map's own preset
//! ([`default_for`], the last item that takes it). A map's environment file
//! picks one by name (`"sky": {"preset": "delta_halo"}`, [`named`]). A map
//! load resolves the pick, else the map's own, into the 3D sky's bodies
//! ([`pick_for`]); nothing here is read by the simulation.
//!
//! What a preset holds besides bodies goes to the renderer's existing
//! inputs through [`hand`] and [`apply`]: the atmosphere dials as the sky
//! light look, the eye, the cloud layer (`sky_clouds`) and the cards of the
//! backdrop, stars and horizon layers ([`handed`], flat ones marked).
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps, SkyRoute};
use sky_clouds::SkyClouds;
use sky_light::preset::{self, Art, SkyPreset};

use crate::sky_light_package::{bare, takes};

/// One preset of the package.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The source's name: `delta_halo` for `tags/delta_halo.skyp.yaml`.
    pub name: String,
    pub source: PathBuf,
    /// The maps whose own sky it is.
    pub maps: Maps,
    pub preset: SkyPreset,
}

/// What one read of the package gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presets {
    /// The items in manifest order.
    pub items: Vec<Listed>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// Reads every `sky-preset` item of the package in `dir`.
pub fn load_dir(dir: &Path) -> Presets {
    let mut out = Presets::default();
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
    let manifest = match manifest {
        Ok(m) => m,
        Err(e) => {
            out.problems.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    let mut seen_bad: Vec<String> = Vec::new();
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyPreset) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-preset item has no source".into());
            continue;
        };
        let Some(name) = preset::name_of(source) else {
            out.problems.push(format!("{source}: a sky-preset's source is a `*{}` document", preset::SUFFIX));
            continue;
        };
        // The name is the preset's one canonical id: the picker, a pick, the
        // saved file and the pair all say it, and the environment file's
        // name rule is the one it keeps.
        if !sky_light::environment::valid_preset_name(&name) {
            out.problems.push(format!("{source}: a preset's file name is lower case letters, digits and _, not {name:?}"));
            continue;
        }
        if out.items.iter().any(|l| l.name == name) || seen_bad.contains(&name) {
            out.problems.push(format!("{source}: another item is already {name:?}: a preset's name is unique"));
            continue;
        }
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| SkyPreset::parse(&t));
        if read.is_err() {
            seen_bad.push(name.clone());
        }
        match read {
            Ok(preset) => out.items.push(Listed { name, source: path, maps: item.maps.clone(), preset }),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// Where a map load stands, for routing a preset: the level's game and the
/// scenario sky the camera draws. Either is `None` while it is not known
/// (Studio names a level by its stem; the game knows its sky only once the
/// camera has selected one), and an unknown does not refuse a route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At<'a> {
    /// `h1`, `h2` or `h3` (`content::package::SKY_GAMES`).
    pub game: Option<&'a str>,
    /// The scenario's sky index (an element of its `skies` block).
    pub slot: Option<u32>,
}

impl Listed {
    /// How well this preset is the sky of `map` at `at`, `None` when it is
    /// not. A scope word takes by the map's kind (rank 0). A route naming
    /// the very slot beats one naming the whole map; with the slot unknown
    /// the whole map is the default and, failing it, the lowest slot a
    /// route names (a level's first sky).
    fn rank(&self, map: &str, at: At<'_>) -> Option<(u8, u32)> {
        let names = match &self.maps {
            Maps::Names(names) => names,
            other => return takes(other, map).then_some((0, 0)),
        };
        names
            .iter()
            .filter_map(|n| SkyRoute::parse(n))
            .filter(|r| r.takes(at.game, map, at.slot))
            .map(|r| {
                // A host that does not know the game names a level by its
                // stem, which is Halo 2's: another game's route is the last
                // choice then.
                if at.game.is_none() && r.game.as_deref().is_some_and(|g| g != "h2") {
                    return (1, 0);
                }
                match (at.slot, r.slots.iter().min()) {
                    (Some(_), Some(_)) => (4, 0),
                    (Some(_), None) => (3, 0),
                    (None, None) => (4, 0),
                    (None, Some(&lowest)) => (3, u32::MAX - lowest),
                }
            })
            .max()
    }

    /// Whether this preset is the sky of `map` at `at`.
    pub fn takes_at(&self, map: &str, at: At<'_>) -> bool {
        self.rank(&bare(map), at).is_some()
    }
}

impl Presets {
    /// The preset named `name`.
    pub fn named(&self, name: &str) -> Option<&Listed> {
        self.items.iter().find(|l| l.name == name)
    }

    /// The preset that is `map`'s own sky's (a bare or a path name): the
    /// last item whose `maps` take it.
    pub fn default_for(&self, map: &str) -> Option<&Listed> {
        self.default_at(map, At::default())
    }

    /// The preset that is the sky of `map` at `at` (its game and sky slot):
    /// the best-ranked item that takes it (`Listed::rank`), the later of
    /// equals. A game that names no item takes none: a user-made Halo PC
    /// Custom Edition level stays on the original sky.
    pub fn default_at(&self, map: &str, at: At<'_>) -> Option<&Listed> {
        let map = bare(map);
        self.items.iter().filter_map(|l| Some((l.rank(&map, at)?, l))).max_by_key(|(rank, _)| *rank).map(|(_, l)| l)
    }
}

/// The preset a map load draws the 3D sky from, and whether the map's sky
/// is that preset's own (`SkyPreset::resolve`'s `own`): the picked one, else
/// the map's own. `Err` names a pick the package does not have.
pub fn pick_for<'a>(presets: &'a Presets, map: &str, pick: Option<&str>) -> Result<Option<(&'a Listed, bool)>, String> {
    pick_at(presets, map, At::default(), pick)
}

/// [`pick_for`] for a level at `at` (its game and sky slot).
pub fn pick_at<'a>(presets: &'a Presets, map: &str, at: At<'_>, pick: Option<&str>) -> Result<Option<(&'a Listed, bool)>, String> {
    let map = bare(map);
    match pick {
        Some(name) => {
            let l = presets.named(name).ok_or_else(|| {
                let names: Vec<&str> = presets.items.iter().map(|l| l.name.as_str()).collect();
                format!("no sky preset {name:?} in the package ({})", names.join(", "))
            })?;
            Ok(Some((l, l.takes_at(&map, at))))
        }
        None => Ok(presets.default_at(&map, at).map(|l| (l, true))),
    }
}

/// Which layer a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Backdrop,
    Stars,
    Horizon,
}

/// One art of a preset's layers, in draw order (backdrop, stars, then the
/// horizon cards), and whether it is retail's flat card (`Art::flat`).
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub role: Role,
    pub art: Art,
}

/// The sky-light dials a preset sets over the map's own item; a dial left
/// `None` is the map's. One removable overlay ([`apply`]), never a change of
/// the map's item.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dials {
    pub rayleigh: Option<f32>,
    pub mie: Option<f32>,
    pub albedo: Option<f32>,
    pub scale: Option<f32>,
}

impl Dials {
    /// Whether it sets no dial.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What a preset hands the renderer besides its bodies (`sky_paint`): the
/// layers and the air. Made by [`hand`], put in force by [`apply`] and read
/// back by [`handed`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hand {
    /// The dials the preset's atmosphere sets over the map's own `sky-light`
    /// item.
    pub dials: Dials,
    /// `atmosphere.eye: above` (`native_render::atmosphere::set_eye_above`).
    pub eye_above: bool,
    /// The cloud layer `layers.cloud` names (`tags/<name>.clds.yaml`).
    pub cloud: Option<SkyClouds>,
    /// The backdrop, the stars and the horizon cards, for the renderer's
    /// sky pass ([`handed`]).
    pub cards: Vec<Card>,
    /// Whether any card is flat (`SkyPreset::is_flat`).
    pub flat: bool,
    /// What did not read: a cloud layer the package lacks.
    pub problems: Vec<String>,
}

/// The layers and the air of `preset`, read from the package in `dir`.
pub fn hand(preset: &SkyPreset, dir: &Path) -> Hand {
    let a = &preset.atmosphere;
    let l = &preset.layers;
    let mut cards = Vec::new();
    cards.extend(l.backdrop.iter().map(|art| Card { role: Role::Backdrop, art: art.clone() }));
    cards.extend(l.stars.iter().map(|art| Card { role: Role::Stars, art: art.clone() }));
    cards.extend(l.horizon.iter().map(|art| Card { role: Role::Horizon, art: art.clone() }));
    let mut out = Hand {
        dials: Dials { rayleigh: a.rayleigh, mie: a.mie, albedo: a.albedo, scale: a.scale },
        eye_above: a.eye == preset::Eye::Above,
        cloud: None,
        cards,
        flat: preset.is_flat(),
        problems: Vec::new(),
    };
    if let Some(name) = &l.cloud {
        // A name is a file stem (`SkyPreset::check` holds it to one), so the
        // path stays inside the package's tags.
        let path = dir.join("tags").join(format!("{name}.clds.yaml"));
        // A `clds` tag source: its `fields` are the layer (`sky_clouds::tag::read_source`).
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| sky_clouds::tag::read_source(&t).map(|(layer, _)| layer)) {
            Ok(layer) => out.cloud = Some(layer),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

static HANDED: Mutex<Option<Hand>> = Mutex::new(None);
/// The map's own cloud layer, kept while a preset's is over it.
static CLOUD_BASE: Mutex<Option<Option<SkyClouds>>> = Mutex::new(None);

/// What the last map load or pick handed on ([`apply`]): the renderer's sky
/// pass reads the cards and whether they are flat from here.
pub fn handed() -> Option<Hand> {
    HANDED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Puts a preset's hand in force, or takes it off (`None`: no preset, the
/// original sky, or a map's own default, whose frame stays as it was): the
/// atmosphere dials as the renderer's one overlay over the map's look
/// (`atmosphere::set_overlay`, so the base look comes back exactly with no
/// reload), the eye (`atmosphere::set_eye_above`), and the cloud layer when
/// the map is not the preset's own (`own` false; a map the preset names has
/// its `clds` tag in force already), the map's own layer kept to come back.
pub fn apply(hand: Option<(Hand, bool)>) {
    #[cfg(feature = "gpu")]
    {
        let overlay = hand.as_ref().map(|(h, _)| native_render::atmosphere::Overlay {
            rayleigh: h.dials.rayleigh,
            mie: h.dials.mie,
            albedo: h.dials.albedo,
            scale: h.dials.scale,
        });
        native_render::atmosphere::set_overlay(overlay);
        native_render::atmosphere::set_eye_above(hand.as_ref().is_some_and(|(h, _)| h.eye_above));
    }
    let cloud = match &hand {
        Some((Hand { cloud: Some(layer), .. }, false)) => Some(*layer),
        _ => None,
    };
    {
        let mut base = CLOUD_BASE.lock().unwrap_or_else(|e| e.into_inner());
        match cloud {
            Some(layer) => {
                if base.is_none() {
                    *base = Some(sky_clouds::get());
                }
                sky_clouds::set(Some(layer));
            }
            None => {
                if let Some(own) = base.take() {
                    sky_clouds::set(own);
                }
            }
        }
    }
    *HANDED.lock().unwrap_or_else(|e| e.into_inner()) = hand.map(|(h, _)| h);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n\
        [[item]]\nkind = \"sky-preset\"\nsource = \"tags/delta_halo.skyp.yaml\"\nmaps = [\"coagulation\", \"05a_deltaapproach\"]\n\n\
        [[item]]\nkind = \"sky-preset\"\nsource = \"tags/earth_coast.skyp.yaml\"\nmaps = [\"zanzibar\"]\n";

    fn package(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tags")).unwrap();
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("tags/delta_halo.skyp.yaml"), "format: 1\nlabel: Delta Halo\nbodies: [{kind: ring, art: {shader: 'a\\b\\ring'}}]\n").unwrap();
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\nlabel: Earth coast\nbodies: [{kind: moon, art: {shader: 'a\\b\\moon'}}]\n").unwrap();
        d
    }

    #[test]
    fn a_map_takes_its_own_preset_and_a_pick_names_another() {
        let d = package("sky-preset-package");
        let p = load_dir(&d);
        assert_eq!(p.problems, Vec::<String>::new());
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.default_for("maps/Coagulation.map").map(|l| l.name.as_str()), Some("delta_halo"));
        assert_eq!(p.default_for("zanzibar").map(|l| l.name.as_str()), Some("earth_coast"));
        assert_eq!(p.default_for("ascension"), None);
        let own = pick_for(&p, "coagulation", None).unwrap().unwrap();
        assert_eq!((own.0.name.as_str(), own.1), ("delta_halo", true));
        let other = pick_for(&p, "zanzibar", Some("delta_halo")).unwrap().unwrap();
        assert_eq!((other.0.name.as_str(), other.1), ("delta_halo", false), "a preset put on another map");
        assert!(pick_for(&p, "zanzibar", Some("nope")).unwrap_err().contains("delta_halo"));
        assert_eq!(pick_for(&p, "ascension", None), Ok(None));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_item_is_named_and_the_others_still_read() {
        let d = package("sky-preset-bad");
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\n").unwrap();
        let p = load_dir(&d);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.problems.len(), 1, "{:?}", p.problems);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The shipped `content/sky` package.
    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky")
    }

    fn listed(p: &Presets, name: &str) -> Listed {
        p.named(name).unwrap_or_else(|| panic!("no preset {name}")).clone()
    }

    /// Every `*.skyp.yaml` of the package is an item and every item reads
    /// and resolves (no preset left out of the manifest, none that does not
    /// parse), and the three test maps keep their presets.
    #[test]
    fn every_shipped_preset_parses_and_resolves() {
        let dir = shipped();
        let p = load_dir(&dir);
        assert_eq!(p.problems, Vec::<String>::new());
        let mut files: Vec<String> = std::fs::read_dir(dir.join("tags"))
            .unwrap()
            .filter_map(|e| preset::name_of(&e.unwrap().file_name().to_string_lossy()))
            .collect();
        // A far structure's draw is not built, so `earth_city` waits unlisted
        // (its header says so); nothing else may.
        const UNLISTED: [&str; 1] = ["earth_city"];
        files.retain(|f| !UNLISTED.contains(&f.as_str()));
        let mut names: Vec<String> = p.items.iter().map(|l| l.name.clone()).collect();
        files.sort();
        names.sort();
        assert_eq!(names, files, "every preset source is an item, once");
        assert!(names.len() >= 50, "{} presets", names.len());
        for l in &p.items {
            // A preset resolves against no sky: its fixed bodies stand, and
            // every body that needs a part fails and says which.
            let r = l.preset.resolve_all(&[], true);
            assert!(r.bodies.len() <= l.preset.bodies.len(), "{}: {:?}", l.name, r.said());
            if !l.preset.needs_survey() {
                assert!(r.complete(), "{}: {:?}", l.name, r.said());
                assert_eq!(r.bodies.len(), l.preset.bodies.len(), "{}: {:?}", l.name, r.said());
            } else {
                assert_eq!(r.failures.len() + r.bodies.len(), l.preset.bodies.len(), "{}: every body places or fails", l.name);
            }
        }
        for (map, want) in [("coagulation", "delta_halo"), ("05a_deltaapproach", "temple_storm"), ("zanzibar", "earth_coast")] {
            assert_eq!(p.default_for(map).map(|l| l.name.as_str()), Some(want), "{map}");
        }
    }

    /// A map is the default of one preset only, and the one preset that
    /// names a body's art names it by a part's tag path (a leaf alone for
    /// Halo 1, whose paths the converter writes).
    #[test]
    fn no_map_is_the_default_of_two_presets() {
        let p = load_dir(&shipped());
        let mut seen: std::collections::BTreeMap<(Option<String>, String, Vec<u32>), String> = Default::default();
        for l in &p.items {
            let Maps::Names(names) = &l.maps else { panic!("{}: a preset names maps, not a scope", l.name) };
            for n in names {
                let r = SkyRoute::parse(n).unwrap_or_else(|| panic!("{}: {n} is no route", l.name));
                let key = (r.game, r.map, r.slots);
                if let Some(first) = seen.insert(key.clone(), l.name.clone()) {
                    panic!("{key:?} is the default of {first} and {}", l.name);
                }
            }
        }
        assert!(seen.len() >= 70, "{} maps claimed", seen.len());
    }

    /// A preset routes by game, level and sky slot, not the bare name:
    /// Halo 2's Beaver Creek is Delta Halo and Halo 1's is the Alpha coast;
    /// Zanzibar is Earth's coast in Halo 2 and Last Resort in Halo 3; 00a's and
    /// 07a's orbit and stars are their slot 10 and the city the rest; a game no
    /// entry names (a user-made Halo PC Custom Edition level) has none.
    #[test]
    fn a_map_routes_by_game_level_and_sky_slot() {
        let p = load_dir(&shipped());
        let name = |map: &str, game: Option<&str>, slot: Option<u32>| p.default_at(map, At { game, slot }).map(|l| l.name.as_str());
        assert_eq!(name("beavercreek", Some("h2"), None), Some("delta_halo"));
        assert_eq!(name("beavercreek", Some("h1"), None), Some("alpha_halo_coast"));
        assert_eq!(name("h1_beavercreek", Some("h1"), None), Some("alpha_halo_coast"));
        assert_eq!(name("beavercreek", None, None), Some("delta_halo"), "a host that does not know the game names Halo 2's");
        assert_eq!(name("zanzibar", Some("h2"), None), Some("earth_coast"));
        assert_eq!(name("zanzibar", Some("h3"), None), Some("h3_last_resort"));
        assert_eq!(name("halo3_zanzibar", Some("h3"), None), Some("h3_last_resort"));
        for map in ["070_waste", "halo3_070_waste"] {
            assert_eq!(name(map, Some("h3"), Some(0)), Some("h3_ark"));
            let plan = crate::sky_selection::plan(&p, map, Some("h3_ark"), &[]).unwrap().unwrap();
            assert!(plan.own && plan.preset.bodies.is_empty());
        }
        assert_eq!(name("zanzibar", None, None), Some("earth_coast"));
        // A level cut between skies: the slot named wins, the map's own default is the rest.
        assert_eq!(name("07a_highcharity", Some("h2"), None), Some("high_charity"));
        assert_eq!(name("07a_highcharity", Some("h2"), Some(15)), Some("high_charity"));
        assert_eq!(name("07a_highcharity", Some("h2"), Some(10)), Some("earth_orbit"));
        assert_eq!(name("00a_introduction", Some("h2"), Some(10)), Some("deep_space"));
        assert_eq!(name("00a_introduction", Some("h2"), Some(15)), Some("high_charity"));
        // A map no entry takes, or a game none names, stays on the original sky.
        assert_eq!(name("my_custom_level", Some("h1"), None), None);
        assert_eq!(name("coagulation", Some("h1"), None), Some("delta_halo"), "a bare name is every game; the game's levels are named by game");
        // The pick's `own` follows the route.
        let (listed, own) = pick_at(&p, "zanzibar", At { game: Some("h3"), slot: None }, Some("earth_coast")).unwrap().unwrap();
        assert_eq!((listed.name.as_str(), own), ("earth_coast", false), "Halo 3's Zanzibar is not Earth coast's own");
    }

    /// The names a preset points at exist in the package: the `world` as a
    /// `wrld` source, the `layers.cloud` as a `clds` source that reads.
    #[test]
    fn a_presets_world_and_cloud_are_package_sources() {
        let dir = shipped();
        let p = load_dir(&dir);
        for l in &p.items {
            if let Some(w) = &l.preset.world {
                let f = dir.join("tags").join(format!("{w}.wrld.yaml"));
                // A `wrld` tag source: the tag's `fields`, of which `kind`
                // is the one a world always has.
                let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {}: {e}", l.name, f.display()));
                assert!(text.lines().any(|l| l.trim_end() == "fields:") && text.lines().any(|l| l.trim_start().starts_with("kind:")), "{}: {} is no wrld tag source", l.name, f.display());
            }
            let h = hand(&l.preset, &dir);
            assert_eq!(h.problems, Vec::<String>::new(), "{}", l.name);
            assert_eq!(h.cloud.is_some(), l.preset.layers.cloud.is_some(), "{}", l.name);
        }
    }

    /// The layers and the air reach the hand the renderer takes: the
    /// atmosphere dials over the map's own look, the eye, the cloud layer
    /// and the cards in draw order.
    #[test]
    fn the_layers_and_the_air_reach_their_consumers() {
        let dir = shipped();
        let p = load_dir(&dir);
        let swamp = hand(&listed(&p, "delta_halo_swamp").preset, &dir);
        let look = swamp.dials;
        assert_eq!((look.rayleigh, look.mie, look.albedo), (Some(1.2), Some(2.0), None), "its dials, the rest the map's");
        assert!(!swamp.eye_above && swamp.cloud.is_some());
        assert_eq!(swamp.cards.first().map(|c| c.role), Some(Role::Stars));
        assert_eq!(swamp.cards.iter().filter(|c| c.role == Role::Horizon).count(), 2);
        // A preset that sets no dial leaves the map's look alone.
        assert!(hand(&listed(&p, "delta_halo").preset, &dir).dials.is_empty());
        // The orbit's eye is above the air, and a body-only preset is not flat.
        for orbit in ["earth_orbit", "midship_africa", "deep_space", "threshold_orbit"] {
            assert!(hand(&listed(&p, orbit).preset, &dir).eye_above, "{orbit}");
        }
        assert!(!hand(&listed(&p, "alpha_halo").preset, &dir).eye_above);
        // The hand is kept for the sky pass, and a map that is not the preset's own takes its cloud layer.
        let valhalla = hand(&listed(&p, "h3_valhalla").preset, &dir);
        let layer = valhalla.cloud.clone().expect("valhalla's cloud layer");
        apply(Some((valhalla.clone(), false)));
        assert_eq!(handed(), Some(valhalla));
        assert_eq!(sky_clouds::get().map(|c| c.to_yaml()), Some(layer.to_yaml()));
        apply(None);
        assert_eq!(handed(), None);
    }

    /// City, High Charity and orbit skies ship retail's flat cards marked
    /// `flat` (owner 2026-12-11, N4a); no other preset claims flat art.
    #[test]
    fn the_flat_presets_are_the_city_the_orbit_and_high_charity() {
        let dir = shipped();
        let p = load_dir(&dir);
        let flat: Vec<&str> = p.items.iter().filter(|l| l.preset.is_flat()).map(|l| l.name.as_str()).collect();
        let mut want = vec![
            "earth_city_suburbs", "earth_city_downtown", "headlong_dusk", "turf_bridge", "terminal_thunderhead", "tombstone_ruins",
            "earth_orbit", "midship_africa", "high_charity", "forerunner_ship", "high_charity_gallery",
        ];
        want.sort_unstable();
        let mut got = flat.clone();
        got.sort_unstable();
        assert_eq!(got, want);
        for l in &p.items {
            let h = hand(&l.preset, &dir);
            assert_eq!(h.flat, flat.contains(&l.name.as_str()), "{}", l.name);
        }
        // A city preset's horizon cards are all flat.
        for name in ["earth_city_suburbs", "earth_city_downtown", "headlong_dusk"] {
            assert!(listed(&p, name).preset.layers.horizon.iter().all(|a| a.flat), "{name}");
        }
    }
}
