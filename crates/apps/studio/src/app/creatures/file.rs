//! The open level's flocks in its package: the creatures document
//! (docs/tools/scenario-edit/creatures-document.md), saved and opened beside
//! the level's own, and put into a play copy.

use ::content::creatures_doc::{self, CREATURE, CreaturesDoc, Flock};
use ::content::package::{Kind, Maps};
use ::tags::repo::TagKey;
use ::workspace::edits::key_text;

use super::super::{App, package_doc, patch_store};

/// Where the open level's flocks are kept, as
/// [`super::super::level_file::LevelFile`] has it for its placements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreaturesFile {
    pub package: Option<String>,
    /// Why that document is not what is shown. Save leaves it alone.
    pub unread: Option<String>,
    /// That document, as it was read or last written.
    pub text: Option<String>,
}

/// `n` flocks, in words.
fn words(n: usize) -> String {
    format!("{n} flock{}", if n == 1 { "" } else { "s" })
}

/// Whether one of `flocks` is of the creature `key` names.
pub(in crate::app) fn uses(flocks: &[Flock], key: &TagKey) -> bool {
    key.group.0 == *b"crea" && {
        let id = key_text(key);
        flocks.iter().any(|f| f.creature.eq_ignore_ascii_case(&id))
    }
}

#[cfg(feature = "native")]
impl super::CreaturesTool {
    /// The level opened: no play copy is of it yet.
    pub(in crate::app) fn forget_copy(&mut self) {
        self.copied = None;
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Give the map just opened the flocks the enabled packages have for it.
    pub(in crate::app) fn open_creatures_item(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return };
        let mut docs = self.level_items(&map, Kind::Creatures).into_iter();
        let Some((pkg, text)) = docs.next() else { return };
        let shown = patch_store::package_label(&pkg);
        let read = text
            .clone()
            .and_then(|t| CreaturesDoc::parse(&t))
            .and_then(|d| self.session.open_creatures(&d).map_err(|e| e.to_string()));
        match &read {
            Ok(()) => self.info(format!("{map}: {} saved in {shown}", words(self.session.flocks().len()))),
            Err(why) => self.notice(format!(
                "{map}: the creatures saved in {shown} are not shown ({why}). Save leaves them as they are"
            )),
        }
        for (other, _) in docs {
            let other = patch_store::package_label(&other);
            self.notice(format!("{map}: {other} also has creatures for it. A map takes one document, so {shown}'s is used"));
        }
        self.level_file.creatures = CreaturesFile { package: Some(pkg), unread: read.err(), text: text.ok() };
    }

    /// Save the open level's flocks: in the package that has them, else in
    /// `target`. Answers what to say of it; none when there was nothing to
    /// write.
    pub(in crate::app) fn save_creatures(&mut self, target: &str) -> Result<Option<String>, String> {
        if self.level_file.creatures.unread.is_some() {
            // None could be changed over a document that did not open.
            return Ok(None);
        }
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let doc = self.session.creatures_doc().map_err(|e| format!("the creatures ({e})"))?;
        let home = self.level_file.creatures.package.clone();
        if home.is_none() {
            if doc.is_none() {
                return Ok(None);
            }
            if let Some((other, _)) = self.level_items(&map, Kind::Creatures).first() {
                let other = patch_store::package_label(other);
                return Err(format!(
                    "the creatures: {other} already has some for {map}, which are not the ones shown. Open {map} again to change them"
                ));
            }
        }
        let pkg = home.unwrap_or_else(|| target.to_owned());
        let n = doc.as_ref().map(|d| d.flocks.len());
        let text = doc.map(|d| d.to_toml()).transpose()?.unwrap_or_default();
        let data = self.data_root();
        if pkg == patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let maps = Maps::Names(vec![map.clone()]);
        let changed = package_doc::put_item_file(&data, &pkg, Kind::Creatures, &creatures_doc::file(&map), maps, &text)
            .map_err(|e| format!("the creatures ({e})"))?;
        self.level_file.creatures.package = n.is_some().then(|| pkg.clone());
        self.level_file.creatures.text = n.is_some().then_some(text);
        if !changed {
            return Ok(None);
        }
        self.packages_changed();
        let shown = patch_store::package_label(&pkg);
        Ok(Some(match n {
            Some(n) => format!("saved {map}'s {} in {shown}", words(n)),
            None => format!("{map}'s flocks are its own again, so {shown} has none"),
        }))
    }
}

/// The flocks and the game's copy of the level.
#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A play copy was made with the flocks as they are.
    pub(in crate::app) fn creatures_copied(&mut self) {
        self.creatures.copied = Some(self.session.flocks().to_vec());
    }

    /// Whether a flock changed since the game's copy was made. The game
    /// reads them as the level loads.
    pub fn play_creatures_changed(&self) -> bool {
        self.creatures.copied.as_deref().is_some_and(|was| was != self.session.flocks())
    }

    /// The creatures the flocks name that the open map has not got.
    pub fn creatures_missing(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .session
            .flocks()
            .iter()
            .filter(|f| f.creature.len() > CREATURE.len() && self.placing_tag(&f.creature).is_err())
            .map(|f| f.creature.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}
