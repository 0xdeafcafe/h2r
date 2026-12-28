//! Each thing a level is made from moves its recipe, on invented discs and
//! folders.

use h1_map::disc::{Disc, HALO1_TITLE_ID};
use h1_map::testing::{campaign_disc, disc_image, tiny_map};

use super::*;

/// A folder to work in: Halo 1's and Halo 2's discs, a store holding one
/// Halo 2 tag both modes list, and a folder of Halo PC's resource maps.
struct Place {
    dir: tempfile::TempDir,
    card: h1_convert::ui::Card,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        for folder in ["store/maps", "store/tags", "pc"] {
            std::fs::create_dir_all(at(folder)).unwrap();
        }
        std::fs::write(at("halo1.iso"), campaign_disc()).unwrap();
        std::fs::write(at("halo2.iso"), disc_image(1, &[])).unwrap();
        std::fs::write(at("store/extract.toml"), "extractor = 1").unwrap();
        drop(TagRepo::create(at("store")).unwrap());
        for mode in ["shared", "single_player_shared"] {
            let mut list = tags::repo::store::Manifest { map: mode.into(), ..Default::default() };
            list.tags.push((tags::repo::TagKey::new(map::FourCC(*b"bitm"), "a"), None));
            std::fs::write(at(&format!("store/maps/{mode}.txt")), list.to_text()).unwrap();
        }
        std::fs::write(at("store/tags/a.bitm"), "one").unwrap();
        for name in ["bitmaps", "sounds", "ui"] {
            std::fs::write(at(&format!("pc/{name}.map")), "one").unwrap();
        }
        Self { dir, card: h1_convert::ui::Card { name: "A".into(), description: "B".into() } }
    }

    fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
        std::fs::write(self.dir.path().join(file), bytes).unwrap();
    }

    /// The recipe of a level of `kind` and `level`, read afresh.
    fn recipe(&self, kind: SourceKind, level: LevelKind) -> Result<Recipe> {
        let at = |p: &str| self.dir.path().join(p);
        let src = DiscRef::Path(at("halo1.iso"));
        let disc = Disc::open(&mut src.open()?)?;
        let index = DiscIndex { src, disc };
        let (root, dirs, halo2) = (at("store"), [at("pc")], DiscRef::Path(at("halo2.iso")));
        let store = Store::open(&root)?;
        let s = Source { kind, stem: "a10".into(), level, file: None };
        Ingredients::new(&root, Some(&index), &halo2, &dirs).recipe(&s, &[7; 32], Some(&self.card), &store)
    }

    /// The parts `change` moves in a disc campaign level, a disc multiplayer
    /// level and a Halo PC level.
    fn moved(change: impl Fn(&mut Place)) -> [Vec<String>; 3] {
        let mut place = Place::new();
        let levels = [
            (SourceKind::Disc, LevelKind::Campaign),
            (SourceKind::Disc, LevelKind::Multiplayer),
            (SourceKind::Pc, LevelKind::Multiplayer),
        ];
        let before = levels.map(|(k, l)| place.recipe(k, l).unwrap());
        assert_eq!(before, levels.map(|(k, l)| place.recipe(k, l).unwrap()), "the same place, the same recipe");
        change(&mut place);
        let mut n = 0;
        levels.map(|(k, l)| {
            n += 1;
            place.recipe(k, l).unwrap().changed(&before[n - 1])
        })
    }
}

/// Halo 1's disc with one map other than [`campaign_disc`]'s.
fn disc_with(other: &str) -> Vec<u8> {
    let names: Vec<String> = CAMPAIGN_LEVELS.iter().chain(&["ui", "bloodgulch"]).map(|n| format!("{n}.map")).collect();
    let maps: Vec<(&str, Vec<u8>)> = names
        .iter()
        .map(|n| {
            let mut map = tiny_map();
            if *n == format!("{other}.map") {
                *map.last_mut().unwrap() ^= 1;
            }
            (n.as_str(), map)
        })
        .collect();
    disc_image(HALO1_TITLE_ID, &maps)
}

#[test]
fn each_thing_a_level_is_made_from_moves_the_levels_that_read_it() {
    let one = |part: &str| vec![part.to_owned()];
    let none = Vec::<String>::new;

    let halo2_tags = || [one("Halo 2's tags"), one("Halo 2's tags"), one("Halo 2's tags")];
    assert_eq!(Place::moved(|p| p.write("store/extract.toml", "extractor = 2")), halo2_tags());
    assert_eq!(Place::moved(|p| p.write("store/tags/a.bitm", "three")), halo2_tags());
    assert_eq!(Place::moved(|p| std::fs::remove_file(p.dir.path().join("store/tags/a.bitm")).unwrap()), halo2_tags());

    let text = "its name and text in Halo 1's menu";
    assert_eq!(Place::moved(|p| p.card.description = "C".into()), [one(text), one(text), one(text)]);

    let program = "the Halo 2 disc's program";
    assert_eq!(Place::moved(|p| p.write("halo2.iso", disc_image(2, &[]))), [one(program), none(), none()]);

    let campaign = "the Halo 1 disc's campaign maps";
    assert_eq!(Place::moved(|p| p.write("halo1.iso", disc_with("c10"))), [none(), one(campaign), one(campaign)]);
    let menu = "the Halo 1 disc's menu map";
    assert_eq!(Place::moved(|p| p.write("halo1.iso", disc_with("ui"))), [none(), none(), one(menu)]);
    assert_eq!(Place::moved(|p| p.write("halo1.iso", disc_with("bloodgulch"))), [none(), none(), none()]);

    let beside = "the maps beside it";
    assert_eq!(Place::moved(|p| p.write("pc/bitmaps.map", "three")), [none(), none(), one(beside)]);
    assert_eq!(Place::moved(|p| p.write("pc/loc.map", "one")), [none(), none(), one(beside)]);
}

#[test]
fn a_part_that_does_not_read_gives_no_recipe() {
    let place = Place::new();
    std::fs::remove_file(place.dir.path().join("halo2.iso")).unwrap();
    assert!(place.recipe(SourceKind::Disc, LevelKind::Campaign).is_err());
    assert!(place.recipe(SourceKind::Disc, LevelKind::Multiplayer).is_ok(), "it reads nothing of that disc");
    std::fs::remove_file(place.dir.path().join("store/extract.toml")).unwrap();
    assert!(place.recipe(SourceKind::Disc, LevelKind::Multiplayer).is_err());
}
