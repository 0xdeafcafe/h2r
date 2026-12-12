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

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps};
use sky_clouds::SkyClouds;
use sky_light::SkyLight;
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyPreset) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-preset item has no source".into());
            continue;
        };
        let Some(name) = preset::name_of(source) else {
            out.problems.push(format!("{source}: a sky-preset's source is a `*{}` document", preset::SUFFIX));
            continue;
        };
        let path = dir.join(source);
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| SkyPreset::parse(&t)) {
            Ok(preset) => out.items.push(Listed { name, source: path, maps: item.maps.clone(), preset }),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

impl Presets {
    /// The preset named `name`.
    pub fn named(&self, name: &str) -> Option<&Listed> {
        self.items.iter().find(|l| l.name == name)
    }

    /// The preset that is `map`'s own sky's (a bare or a path name): the
    /// last item whose `maps` take it.
    pub fn default_for(&self, map: &str) -> Option<&Listed> {
        let map = bare(map);
        self.items.iter().rev().find(|l| takes(&l.maps, &map))
    }
}

/// The preset a map load draws the 3D sky from, and whether the map's sky
/// is that preset's own (`SkyPreset::resolve`'s `own`): the picked one, else
/// the map's own. `Err` names a pick the package does not have.
pub fn pick_for<'a>(presets: &'a Presets, map: &str, pick: Option<&str>) -> Result<Option<(&'a Listed, bool)>, String> {
    let map = bare(map);
    match pick {
        Some(name) => {
            let l = presets.named(name).ok_or_else(|| {
                let names: Vec<&str> = presets.items.iter().map(|l| l.name.as_str()).collect();
                format!("no sky preset {name:?} in the package ({})", names.join(", "))
            })?;
            Ok(Some((l, takes(&l.maps, &map))))
        }
        None => Ok(presets.default_for(&map).map(|l| (l, true))),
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

/// What a preset hands the renderer besides its bodies (`sky_paint`): the
/// layers and the air. Made by [`hand`], put in force by [`apply`] and read
/// back by [`handed`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hand {
    /// The look the preset's atmosphere dials give over the map's own
    /// `sky-light` item; `None` when it sets no dial.
    pub look: Option<SkyLight>,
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

/// The layers and the air of `preset`, read from the package in `dir`;
/// `base` is the map's own `sky-light` item (or the defaults).
pub fn hand(preset: &SkyPreset, dir: &Path, base: SkyLight) -> Hand {
    let a = &preset.atmosphere;
    let sets_dial = [a.rayleigh, a.mie, a.albedo, a.scale].iter().any(Option::is_some);
    let l = &preset.layers;
    let mut cards = Vec::new();
    cards.extend(l.backdrop.iter().map(|art| Card { role: Role::Backdrop, art: art.clone() }));
    cards.extend(l.stars.iter().map(|art| Card { role: Role::Stars, art: art.clone() }));
    cards.extend(l.horizon.iter().map(|art| Card { role: Role::Horizon, art: art.clone() }));
    let mut out = Hand {
        look: sets_dial.then(|| preset.look_over(base)),
        eye_above: a.eye == preset::Eye::Above,
        cloud: None,
        cards,
        flat: preset.is_flat(),
        problems: Vec::new(),
    };
    if let Some(name) = &l.cloud {
        let path = dir.join("tags").join(format!("{name}.clds.yaml"));
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| SkyClouds::parse(&t)) {
            Ok(layer) => out.cloud = Some(layer),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

static HANDED: Mutex<Option<Hand>> = Mutex::new(None);

/// What the last map load handed on ([`apply`]): the renderer's sky pass
/// reads the cards and whether they are flat from here.
pub fn handed() -> Option<Hand> {
    HANDED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Puts a map load's hand in force (`None`: no preset, so the ground eye and
/// the map's own look and clouds): the atmosphere dials as the renderer's
/// look (`atmosphere::set_look`), the eye (`atmosphere::set_eye_above`), and
/// the cloud layer when the map is not the preset's own (`own` false; a
/// map the preset names has its `clds` tag in force already).
pub fn apply(hand: Option<(Hand, bool)>) {
    #[cfg(feature = "gpu")]
    {
        let (above, look) = hand.as_ref().map_or((false, None), |(h, _)| (h.eye_above, h.look));
        native_render::atmosphere::set_eye_above(above);
        if let Some(look) = look {
            native_render::atmosphere::set_look(Some(crate::sky_light_package::look_of(&look)));
        }
    }
    if let Some((Hand { cloud: Some(layer), .. }, false)) = &hand {
        sky_clouds::set(Some(layer.clone()));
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
        std::fs::write(d.join("tags/delta_halo.skyp.yaml"), "format: 1\nlabel: Delta Halo\nbodies: [{kind: ring}]\n").unwrap();
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\nlabel: Earth coast\nbodies: [{kind: moon}]\n").unwrap();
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
        let mut names: Vec<String> = p.items.iter().map(|l| l.name.clone()).collect();
        files.sort();
        names.sort();
        assert_eq!(names, files, "every preset source is an item, once");
        assert!(names.len() >= 50, "{} presets", names.len());
        for l in &p.items {
            // A preset resolves against no sky: its fixed bodies, none placed by a missing part.
            let (bodies, said) = l.preset.resolve(&[], true);
            assert!(bodies.len() <= l.preset.bodies.len(), "{}: {said:?}", l.name);
            if !l.preset.needs_survey() {
                assert_eq!(bodies.len(), l.preset.bodies.len(), "{}: {said:?}", l.name);
            }
        }
        for (map, want) in [("coagulation", "delta_halo"), ("05a_deltaapproach", "delta_halo"), ("zanzibar", "earth_coast")] {
            assert_eq!(p.default_for(map).map(|l| l.name.as_str()), Some(want), "{map}");
        }
    }

    /// A map is the default of one preset only, and the one preset that
    /// names a body's art names it by a part's tag path (a leaf alone for
    /// Halo 1, whose paths the converter writes).
    #[test]
    fn no_map_is_the_default_of_two_presets() {
        let p = load_dir(&shipped());
        let mut seen: std::collections::BTreeMap<String, String> = Default::default();
        for l in &p.items {
            let Maps::Names(names) = &l.maps else { panic!("{}: a preset names maps, not a scope", l.name) };
            for n in names {
                let n = bare(n);
                if let Some(first) = seen.insert(n.clone(), l.name.clone()) {
                    panic!("{n} is the default of {first} and {}", l.name);
                }
            }
        }
        assert!(seen.len() >= 70, "{} maps claimed", seen.len());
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
                let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {}: {e}", l.name, f.display()));
                sky_light::world::SkyWorld::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", l.name));
            }
            let h = hand(&l.preset, &dir, SkyLight::default());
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
        let base = SkyLight { rayleigh: 1.0, mie: 1.0, ..SkyLight::default() };
        let swamp = hand(&listed(&p, "delta_halo_swamp").preset, &dir, base);
        let look = swamp.look.expect("the swamp sets dials");
        assert_eq!((look.rayleigh, look.mie, look.albedo), (1.2, 2.0, base.albedo), "its dials over the map's, the rest the map's");
        assert!(!swamp.eye_above && swamp.cloud.is_some());
        assert_eq!(swamp.cards.first().map(|c| c.role), Some(Role::Stars));
        assert_eq!(swamp.cards.iter().filter(|c| c.role == Role::Horizon).count(), 4);
        // A preset that sets no dial leaves the map's look alone.
        assert_eq!(hand(&listed(&p, "delta_halo").preset, &dir, base).look, None);
        // The orbit's eye is above the air, and a body-only preset is not flat.
        for orbit in ["earth_orbit", "midship_africa", "deep_space", "threshold_orbit"] {
            assert!(hand(&listed(&p, orbit).preset, &dir, base).eye_above, "{orbit}");
        }
        assert!(!hand(&listed(&p, "alpha_halo").preset, &dir, base).eye_above);
        // The hand is kept for the sky pass, and a map that is not the preset's own takes its cloud layer.
        let valhalla = hand(&listed(&p, "h3_valhalla").preset, &dir, base);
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
            let h = hand(&l.preset, &dir, SkyLight::default());
            assert_eq!(h.flat, flat.contains(&l.name.as_str()), "{}", l.name);
        }
        // A city preset's horizon cards are all flat.
        for name in ["earth_city_suburbs", "earth_city_downtown", "headlong_dusk"] {
            assert!(listed(&p, name).preset.layers.horizon.iter().all(|a| a.flat), "{name}");
        }
    }
}
