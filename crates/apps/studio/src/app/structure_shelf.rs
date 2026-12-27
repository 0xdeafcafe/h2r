//! The player's pack of structures as the Library lists it
//! (docs/apps/studio/structure-pack.md, "In Studio's Library"): its list and
//! its pictures, kept until `h2 structures pack` writes it again, and
//! standing one in the open map by hand.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::SystemTime;

use starter_map::placed::{Add, Change, Pack};

use super::App;
use super::map_cards;
use super::map_pack::Picture;

/// A picture is this many times smaller each way in the Library.
const SMALLER: u32 = 6;
/// A structure let go of faces whoever put it there, to this many degrees.
const STEP: f32 = 15.0;

/// What is kept of the pack between frames.
#[derive(Default)]
pub(crate) struct StructureShelf {
    /// When the list was written, its size, and what it said.
    read: Option<((SystemTime, u64), Result<Arc<Pack>, String>)>,
    /// By key. None for one that did not open.
    pictures: BTreeMap<String, Option<Arc<Picture>>>,
}

impl StructureShelf {
    /// The picture of `key`, once [`App::read_structure_picture`] has read it.
    pub(crate) fn picture(&self, key: &str) -> Option<&Option<Arc<Picture>>> {
        self.pictures.get(key)
    }
}

impl App {
    /// The pack. None when the player has built none.
    pub(crate) fn structure_shelf(&mut self) -> Result<Option<Arc<Pack>>, String> {
        let data = self.data_root();
        let Some(stamp) = Pack::written(&data) else {
            self.structure_shelf = StructureShelf::default();
            return Ok(None);
        };
        if !matches!(&self.structure_shelf.read, Some((was, _)) if *was == stamp) {
            let pack = Pack::open(&data).map(Arc::new).map_err(|e| e.to_string());
            self.structure_shelf = StructureShelf { read: Some((stamp, pack)), ..Default::default() };
        }
        match &self.structure_shelf.read {
            Some((_, pack)) => pack.clone().map(Some),
            None => Ok(None),
        }
    }

    /// Reads what someone standing before structure `key` of `pack` sees.
    pub(crate) fn read_structure_picture(&mut self, pack: &Pack, key: &str) {
        let large = map_cards::file_picture(&pack.picture_at(key));
        let small = large.and_then(|p| {
            let (rgba, w, h) = super::lipsync_face::downsample(&p.rgba, [p.width, p.height], SMALLER);
            map_cards::picture(w, h, rgba)
        });
        self.structure_shelf.pictures.insert(key.to_owned(), small);
    }

    /// Stands structure `key` in the open map with its middle at `at`, its
    /// front to the camera. The map is built again with it and opens anew.
    pub(crate) fn stand_structure(&mut self, key: &str, at: [f32; 3]) -> Result<(), String> {
        if let Some(why) = self.replace_structure_off() {
            return Err(why.to_owned());
        }
        let name = self.structure_package().ok_or("Open a map made by New map first")?;
        let turn = facing(at, self.session.camera().eye());
        let change = Change { add: vec![Add { key: key.to_owned(), at, turn }], ..Change::default() };
        self.place_structures(&name, &change).map(drop).map_err(|e| e.to_string())
    }
}

/// The way from `at` to `eye`, in degrees from +x towards +y.
fn facing(at: [f32; 3], eye: [f32; 3]) -> f32 {
    let turn = (eye[1] - at[1]).atan2(eye[0] - at[0]).to_degrees();
    // Adding nothing turns -0 to 0.
    ((turn / STEP).round() * STEP).rem_euclid(360.0) + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structure_faces_whoever_puts_it_there() {
        let at = [10.0, 5.0, 0.0];
        assert_eq!(facing(at, [20.0, 5.0, 3.0]), 0.0);
        assert_eq!(facing(at, [10.0, 9.0, 3.0]), 90.0);
        assert_eq!(facing(at, [0.0, 5.2, 3.0]), 180.0);
        assert_eq!(facing(at, [10.4, -5.0, 3.0]), 270.0);
        assert_eq!(facing(at, at), 0.0);
    }

    #[test]
    fn with_no_pack_there_is_nothing_and_a_broken_one_says_why() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        assert!(matches!(app.structure_shelf(), Ok(None)));
        let list = data.path().join("packages/disc-structures/structures.h2s");
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(&list, b"no list").unwrap();
        assert!(app.structure_shelf().is_err());
        std::fs::remove_file(&list).unwrap();
        assert!(matches!(app.structure_shelf(), Ok(None)));
    }

    #[test]
    fn a_structure_stands_only_in_a_map_new_map_made() {
        let mut app = App::new();
        let why = app.stand_structure("tower", [0.0; 3]).unwrap_err();
        assert_eq!(why, "Open your Halo 2 disc first");
    }
}
