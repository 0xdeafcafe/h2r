//! The maker's own skies, kept beside every level for any of them to take
//! (docs/apps/studio/design/skybox.md, "Opening one of the game's").

use std::collections::BTreeMap;
use std::path::PathBuf;

use sky_edit::Sky;

use super::files;
use crate::app::App;
use crate::app::kept::Kept;

/// The maker's own skies, under the data root: they are for any level.
const MINE: &str = "my-skies.json";
/// The longest name one has.
const LONGEST: usize = 64;

type Skies = BTreeMap<String, Sky>;

/// The maker's own skies, and which data root they were read from.
#[derive(Default)]
pub struct Mine(Option<(PathBuf, Kept<Skies>)>);

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn mine(&mut self) -> &mut Kept<Skies> {
        let root = self.data_root();
        let mine = &mut self.my_skies.0;
        if mine.as_ref().is_some_and(|(read, _)| *read != root) {
            *mine = None;
        }
        let read = || {
            let kept = Kept::at(&root, MINE);
            (root.clone(), kept)
        };
        &mut mine.get_or_insert_with(read).1
    }

    /// The maker's own skies by name, for any level to take.
    pub fn sky_mine(&mut self) -> Vec<(String, Sky)> {
        self.mine().now().iter().map(|(name, sky)| (name.clone(), sky.clone())).collect()
    }

    /// Reads them again: another window may have put one there.
    pub fn sky_mine_again(&mut self) {
        self.my_skies.0 = None;
    }

    pub(super) fn keep_mine(&mut self, name: &str, sky: Sky) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > LONGEST || name.chars().any(char::is_control) {
            return Err(format!("A sky is called something of 1 to {LONGEST} letters"));
        }
        let put = |all: &mut Skies| {
            let free = !all.contains_key(name);
            if free {
                all.insert(name.to_owned(), sky);
            }
            free
        };
        match self.mine().change(put) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("My skies has a {name:?} already")),
            Err(e) => Err(format!("My skies: {e}")),
        }
    }

    /// Puts the level's sky among the maker's own as `name`. Answers the
    /// files it names, which another level's package has to be given.
    pub fn sky_keep_mine(&mut self, name: &str) -> Result<Vec<String>, String> {
        let sky = self.own_sky()?;
        let named = files(&sky);
        self.keep_mine(name, sky)?;
        Ok(named)
    }

    /// Takes the sky `name` out of the maker's own.
    pub fn sky_drop_mine(&mut self, name: &str) -> Result<(), String> {
        match self.mine().change(|all| all.remove(name)) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(format!("My skies has no {name:?}")),
            Err(e) => Err(format!("My skies: {e}")),
        }
    }

    /// Gives the level the sky `name` of the maker's own, one step of Undo.
    pub fn sky_wear_mine(&mut self, name: &str) -> Result<(), String> {
        let sky = self.mine().now().get(name).cloned();
        self.level_sky_wear(sky.ok_or_else(|| format!("My skies has no {name:?}"))?)
    }
}
