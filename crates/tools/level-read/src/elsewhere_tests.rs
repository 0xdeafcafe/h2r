//! A level that was brought over, invented; no disc.
use std::sync::Arc;

use scenario_core::fixture;
use structure_pack::Style;

use super::*;

struct Invented;

fn invented() -> LevelRow {
    LevelRow {
        name: "other_level".into(),
        title: "Another Level".into(),
        style: Style::Human,
        ground: Vec::new(),
        built: Vec::new(),
        rock: Vec::new(),
    }
}

impl Elsewhere for Invented {
    fn levels(&self) -> Vec<LevelRow> {
        vec![invented()]
    }

    fn open(&self, _: &str) -> Result<Brought> {
        let source = scenario_core::MapSource {
            path: "other_level.map".into(),
            region: None,
            bytes: Some(Arc::from(fixture::fixture_with_textured_bsp_last())),
            store: None,
            shared: None,
        };
        Ok(Brought {
            source,
            paint: None,
        })
    }
}

/// Counts the faces, and says whether the first material's colour was asked
/// for without an error.
struct Faces;

impl Then<usize> for Faces {
    fn with<R: std::io::Read + std::io::Seek>(
        self,
        read: Structures,
        mut looks: Looks<R>,
    ) -> Result<usize> {
        let (level, shaders) = (&read.levels[0], &read.shaders[0]);
        looks.stand_in(Stood {
            bsp: 0,
            checksum: read.checksums[0],
        });
        assert_eq!(looks.colours(shaders).len(), level.structure.materials.len());
        Ok(level.structure.faces.len())
    }
}

#[test]
fn a_level_brought_over_is_read_as_one_of_the_discs_is() {
    let dir = tempfile::tempdir().unwrap();
    let disc = MapSource::Folder(dir.path().to_path_buf());
    let sources = Sources {
        disc: &disc,
        elsewhere: Some(&Invented),
    };
    // The folder has none of the disc's levels.
    let names: Vec<String> = sources.levels().unwrap().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["other_level"]);
    assert_eq!(sources.row("other_level").unwrap(), invented());
    assert_eq!(sources.row("lockout").unwrap().title, "Lockout");

    let faces = sources.read("other_level", Faces).unwrap();
    assert!(faces > 0);
    let read = sources.structures("other_level").unwrap();
    assert_eq!(read.levels[0].structure.faces.len(), faces);
    assert_eq!(read.checksums.len(), read.levels.len());
    assert_eq!(sources.parts("other_level").unwrap().len(), read.levels.len());
}

#[test]
fn a_level_that_is_not_here_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let disc = MapSource::Folder(dir.path().to_path_buf());
    let why = Sources::disc(&disc).row("other_level").unwrap_err().to_string();
    assert!(why.contains("other_level is not here"), "{why}");
    assert!(why.contains("imported from another game"), "{why}");
}
