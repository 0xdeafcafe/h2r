//! Build the host's staged Firefight packages with the same map builder
//! and default settings as the desktop player's kits.

use std::path::Path;

use firefight_kit::{Config, EliteRows, Mode};
use host_data::KitBuilder;

struct Kits(EliteRows);

pub(super) fn prepare(tree: &Path) -> Result<Box<dyn KitBuilder>, String> {
    Ok(Box::new(Kits(EliteRows::from_tree(tree)?)))
}

impl KitBuilder for Kits {
    fn version(&self) -> u32 {
        firefight_kit::KIT_VERSION
    }

    fn build(&self, map: &str, base: &[u8], out: &Path) -> Result<String, String> {
        firefight_kit::build_package(
            base,
            map,
            Mode::Kit,
            &Config::default(),
            &self.0,
            out,
            &host_data::kit_dir(map),
            false,
        )
        .map(|package| package.id.to_string())
        .map_err(|error| format!("{error:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use host_data::{
        ARCHIVE_NAME, Error, FirefightKits, bundled_kits, install_firefight_kit, provision,
    };
    use std::fs;

    #[test]
    fn a_tag_tree_without_the_campaign_elite_refuses_every_kit_by_name() {
        let tmp = tempfile::tempdir().unwrap();
        let tmp = tmp.path();
        let disc = super::super::tests::write_disc(tmp, &["lockout", "zanzibar"]);
        fs::write(disc.join("maps/court.map"), firefight_kit::testkit::court()).unwrap();
        let tree = tmp.join("no-tags");
        let built = host_data::build(&host_data::BundleSpec {
            disc,
            out: tmp.join("bundle"),
            stripped: None,
            sim_stores: None,
            bots: None,
            image: None,
            firefight: Some(FirefightKits {
                tags: tree,
                prepare,
            }),
            force: false,
            zstd_level: 1,
        })
        .unwrap();
        assert_eq!(built.kits, 0);
        assert_eq!(built.kits_refused.len(), 3);
        assert!(
            !built
                .manifest
                .files
                .iter()
                .any(|f| f.path.starts_with("firefight/"))
        );
        let court = built
            .kits_refused
            .iter()
            .find(|(map, _)| map == "court")
            .expect("court is refused");
        assert!(court.1.contains("no-tags"), "{court:?}");
    }

    #[test]
    fn the_bundle_carries_each_maps_firefight_kit_and_the_host_places_it() {
        let tmp = tempfile::tempdir().unwrap();
        let tmp = tmp.path();
        let disc = super::super::tests::write_disc(tmp, &["lockout", "zanzibar"]);
        let court = firefight_kit::testkit::court();
        fs::write(disc.join("maps/court.map"), &court).unwrap();
        // A stripped copy of court: same header and length, a blanked tail.
        let stripped = tmp.join("stripped");
        fs::create_dir_all(&stripped).unwrap();
        let mut copy = court.clone();
        let end = copy.len();
        copy[end - 16..].fill(0);
        fs::write(stripped.join("court.map"), &copy).unwrap();
        let out = tmp.join("bundle");
        // The Elite's behaviour rows are the campaign Elite's tag in the tag
        // tree (here an invented one).
        let tree = tmp.join("tags");
        firefight_kit::testkit::write_elite_tree(&tree);
        let built = host_data::build(&host_data::BundleSpec {
            disc: disc.clone(),
            out: out.clone(),
            stripped: Some(stripped),
            sim_stores: None,
            bots: None,
            image: None,
            firefight: Some(FirefightKits {
                tags: tree,
                prepare,
            }),
            force: false,
            zstd_level: 1,
        })
        .unwrap();
        assert_eq!(built.kits, 1);
        // The kit's patch is bound to the disc map, so court comes from the disc.
        assert_eq!((built.kit_bases_unstripped, built.stripped_used), (1, 0));
        // The synthetic maps are no caches the kit can read: named, left out.
        let mut refused: Vec<_> = built
            .kits_refused
            .iter()
            .map(|(map, _)| map.as_str())
            .collect();
        refused.sort_unstable();
        assert_eq!(refused, ["lockout", "zanzibar"]);

        let dir = provision(
            &format!("file://{}", out.join(ARCHIVE_NAME).display()),
            &built.manifest.sha256,
            &tmp.join("cache"),
        )
        .unwrap();
        assert_eq!(fs::read(dir.join("maps/court.map")).unwrap(), court);
        let index = bundled_kits(&dir).unwrap().unwrap();
        assert_eq!(index.kit, firefight_kit::KIT_VERSION);
        assert_eq!(index.maps.keys().collect::<Vec<_>>(), ["court"]);
        let id = index.maps["court"].clone();
        // The package on the host must match the one built on a player's disc.
        let player = tmp.join("player");
        let elite = EliteRows::from_tree(&tmp.join("tags")).unwrap();
        let expected = firefight_kit::build_package(
            &court,
            "court",
            Mode::Kit,
            &Config::default(),
            &elite,
            &player,
            "firefight-court",
            false,
        )
        .unwrap();
        assert_eq!(id, expected.id.to_string());
        let expected = player.join("firefight-court");
        let actual = dir.join("firefight/firefight-court");
        assert_eq!(
            fs::read_dir(&actual).unwrap().count(),
            fs::read_dir(&expected).unwrap().count()
        );
        for entry in fs::read_dir(&expected).unwrap() {
            let entry = entry.unwrap();
            assert_eq!(
                fs::read(actual.join(entry.file_name())).unwrap(),
                fs::read(entry.path()).unwrap()
            );
        }

        // Another version, a map without a kit, another package: named
        // refusals, and nothing placed.
        let data = tmp.join("host-root");
        let maps = content::store::maps_dir(&data);
        for (map, kit, map_id) in [
            ("court", index.kit + 1, None),
            ("lockout", index.kit, None),
            ("court", index.kit, Some("0".repeat(64))),
        ] {
            let placed = install_firefight_kit(&dir, &data, map, kit, map_id.as_deref());
            assert!(
                matches!(placed, Err(Error::Kit(_))),
                "{map} v{kit}: {placed:?}"
            );
        }
        assert!(!maps.join("firefight-court").exists());

        // Placed where the game's library finds it, over an older copy.
        fs::create_dir_all(maps.join("firefight-court")).unwrap();
        fs::write(maps.join("firefight-court/stale"), b"old").unwrap();
        assert_eq!(
            install_firefight_kit(&dir, &data, "Court", index.kit, Some(&id)).unwrap(),
            id
        );
        assert!(!maps.join("firefight-court/stale").exists());
        for entry in fs::read_dir(&maps).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            assert!(!name.ends_with(".new") && !name.ends_with(".old"), "{name}");
        }
        let library = content::Library::open(&maps);
        let package = library
            .packages()
            .iter()
            .find(|p| p.id.to_string() == id)
            .expect("the library loads the placed kit");
        // It resolves over the bundled base into the kit map the players load.
        let kit = library
            .resolve_package(package, &mut &court[..])
            .unwrap()
            .read_all(&mut &court[..])
            .unwrap();
        let mut kit_map = map::Map::from_reader(std::io::Cursor::new(&kit[..])).unwrap();
        kit_map.validate_checksum().unwrap();
        assert!(
            kit_map
                .groups()
                .iter()
                .any(|g| g.class == map::FourCC(*b"char"))
        );
    }
}
