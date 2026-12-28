//! The open level's own pictures in other colours
//! (docs/tools/workspace/level-colours.md, "In Studio"): why one cannot be
//! recoloured, the recipes the level's package keeps, and keeping others.
//!
//! What is kept is a recipe for each picture, in the package's colours
//! document for the level. The package build makes the pixels.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use ::content::package::{Kind, Maps};
use ::workspace::colours::{self, ColoursDoc};
use ::workspace::stored_colours;
use bitmap_edit::Recolour;
use map::TagId;
use tags::{DecodedTag, TagData};

use super::bitmap_preview::{Role, role_of};
use super::tag_browse::AnyMap;
use super::{App, package_doc};

/// What a picture's name has when its channels are a shader's and not one
/// colour.
const PARTS: [&str; 5] = ["mask", "multipurpose", "_cc", "change_colo", "color_change"];

/// The colours document of the open level, as last read.
#[derive(Default)]
struct Kept {
    /// The level, its opening and the packages it was read at.
    of: Option<(String, u64, u64)>,
    /// The package that has it, and what it says or why it does not read.
    doc: Option<(String, Result<ColoursDoc, String>)>,
    /// Its pictures in the level's tags, as they were at a count.
    rows: Vec<(TagId, Recolour)>,
    rows_of: Option<u64>,
}

/// What Studio knows of the open level's recoloured pictures.
#[derive(Default)]
pub struct Recolours {
    kept: RefCell<Kept>,
    /// Why each picture asked about cannot be recoloured, in the level that
    /// opened at this count.
    off: (u64, HashMap<TagId, Option<String>>),
}

/// "1 picture", "3 pictures".
fn words(n: usize) -> String {
    if n == 1 { "1 picture".to_owned() } else { format!("{n} pictures") }
}

/// Why a picture for `role`, at `path`, has no colours a person sees.
fn role_refusal(role: &Role, usage: Option<u16>, path: &str) -> Option<&'static str> {
    match (role, usage) {
        (Role::Bump(_), _) | (_, Some(5 | 8)) => return Some("it says which way a surface faces, not what colour it is"),
        (Role::Detail, _) => return Some("it is laid over other pictures as light and dark, so its colour would go on all of them"),
        (_, Some(4)) => return Some("it is the level's light. The sky and the lights are where its colour comes from"),
        _ => {}
    }
    let last = path.rsplit('\\').next().unwrap_or(path).to_ascii_lowercase();
    let parts = PARTS.iter().any(|p| last.contains(p));
    parts.then_some("each of its channels tells the shader something else, so it has no one colour")
}

fn read_refusal(map: &mut AnyMap, id: TagId, path: &str) -> Option<String> {
    let bytes = match map.read_tag_bytes(id) {
        Ok(b) => b,
        Err(e) => return Some(format!("it did not read: {e}")),
    };
    let usage = bytes.get(4..6).map(|u| u16::from_le_bytes([u[0], u[1]]));
    if let Some(why) = role_refusal(&role_of(usage, path), usage, path) {
        return Some(why.to_owned());
    }
    match DecodedTag::read(map, id).map(|t| t.data) {
        Ok(TagData::Bitmap(b)) if b.images.is_empty() => Some("it has no images".to_owned()),
        Ok(TagData::Bitmap(b)) => b.images.iter().find_map(|i| stored_colours::refusal(i.format)).map(str::to_owned),
        Ok(_) => Some("it is not a picture".to_owned()),
        Err(e) => Some(format!("it did not read: {e}")),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why the open level's picture `tag` cannot be recoloured, if it
    /// cannot.
    pub fn recolour_off(&mut self, tag: TagId) -> Option<String> {
        self.recolours_off(&[tag]).pop().flatten()
    }

    /// [`Self::recolour_off`] of each of `tags`, reading the level once.
    pub fn recolours_off(&mut self, tags: &[TagId]) -> Vec<Option<String>> {
        if let Some(why) = self.recolour_refusal() {
            return vec![Some(why); tags.len()];
        }
        self.sync_tags();
        let world = self.session.world_rev();
        if self.recolours.off.0 != world {
            self.recolours.off = (world, HashMap::new());
        }
        let new: Vec<TagId> = tags.iter().filter(|t| !self.recolours.off.1.contains_key(t)).copied().collect();
        if !new.is_empty() {
            match self.open_shown_map() {
                Err(e) => return vec![Some(format!("the level did not read: {e}")); tags.len()],
                Ok(mut map) => {
                    for id in new {
                        let why = match self.tags.tag(id) {
                            Some(t) if t.group.0 == *b"bitm" => read_refusal(&mut map, id, &t.name),
                            _ => Some("it is not a picture of this level".to_owned()),
                        };
                        self.recolours.off.1.insert(id, why);
                    }
                }
            }
        }
        tags.iter().map(|t| self.recolours.off.1.get(t).cloned().flatten()).collect()
    }

    /// Why no picture of the level can be recoloured.
    fn recolour_refusal(&self) -> Option<String> {
        if self.session.map_name().is_none() {
            return Some("no level is open".into());
        }
        if let Some(map) = self.browsing() {
            return Some(format!("these are {map}'s tags. Go back to the open level's first"));
        }
        if !self.kept_in_package() {
            return Some("a level's colours are kept in a package, and this map is saved as a file of its own".into());
        }
        None
    }

    /// Reads the level's document again when the packages or the level
    /// changed.
    fn with_kept<T>(&self, of: impl FnOnce(&Kept) -> T) -> T {
        let now = self.session.map_name().map(|m| (m.to_owned(), self.session.world_rev(), self.package_sets.rev()));
        let mut kept = self.recolours.kept.borrow_mut();
        if kept.of != now {
            let docs = now.as_ref().map(|(map, ..)| self.level_items(map, Kind::Colours)).unwrap_or_default();
            // A level has one home, as its placements have.
            let doc = docs.into_iter().next().map(|(pkg, text)| (pkg, text.and_then(|t| ColoursDoc::parse(&t))));
            *kept = Kept { of: now, doc, ..Kept::default() };
        }
        let tags = Some(self.tags.rev());
        if let Some((_, Ok(doc))) = &kept.doc
            && kept.rows_of != tags
        {
            let ids: BTreeMap<String, TagId> = self
                .tags
                .tags()
                .iter()
                .filter(|t| t.group.0 == *b"bitm")
                .map(|t| (format!("bitm:{}", t.name), t.id))
                .collect();
            let rows = doc.pictures.iter().filter_map(|(tag, how)| Some((*ids.get(tag)?, how.clone()))).collect();
            (kept.rows, kept.rows_of) = (rows, tags);
        }
        of(&kept)
    }

    /// The recipe the open level's package has for its picture `tag`.
    pub fn recolour_kept(&self, tag: TagId) -> Option<Recolour> {
        self.with_kept(|k| k.rows.iter().find(|(t, _)| *t == tag).map(|(_, how)| how.clone()))
    }

    /// Every recipe the open level's package has.
    pub fn recolours_kept(&self) -> Vec<(TagId, Recolour)> {
        self.with_kept(|k| k.rows.clone())
    }

    /// Keeps `recipes` for the open level's pictures, all or none, in the
    /// package that has the level's colours, or the one saves go to. A
    /// recipe that changes nothing takes the picture's out. It is written
    /// at once and is no step of Undo. Answers what to say of it.
    pub fn recolour_keep(&mut self, recipes: &[(TagId, Recolour)]) -> Result<Vec<String>, String> {
        if let Some(why) = self.recolour_refusal() {
            return Err(why);
        }
        self.sync_tags();
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let ids: Vec<TagId> = recipes.iter().filter(|(_, how)| !how.is_nothing()).map(|(t, _)| *t).collect();
        let off = self.recolours_off(&ids);
        let name = |app: &App, id: TagId| app.tags.tag(id).map(|t| t.name.clone()).ok_or("a picture is not in this level");
        for (id, why) in ids.iter().zip(off) {
            if let Some(why) = why {
                return Err(format!("{}: {why}", name(self, *id)?));
            }
        }
        let (home, mut doc) = match self.with_kept(|k| k.doc.clone()) {
            Some((pkg, Ok(doc))) => (Some(pkg), doc),
            Some((pkg, Err(why))) => {
                return Err(format!("{pkg} has colours for {map} that did not open ({why}), and keeping these would replace them"));
            }
            None => (None, ColoursDoc { map: map.clone(), ..ColoursDoc::default() }),
        };
        let (mut kept, mut back) = (0, 0);
        for (id, how) in recipes {
            let tag = format!("bitm:{}", name(self, *id)?);
            if how.is_nothing() {
                back += usize::from(doc.pictures.remove(&tag).is_some());
                continue;
            }
            how.check().map_err(|why| format!("{tag}: {why}"))?;
            kept += usize::from(doc.pictures.insert(tag, how.clone()).as_ref() != Some(how));
        }
        if kept + back == 0 {
            return Ok(Vec::new());
        }
        let pkg = match home {
            Some(pkg) => pkg,
            None => self.save_package(None)?,
        };
        let data = self.data_root();
        let text = if doc.pictures.is_empty() { String::new() } else { doc.to_toml()? };
        let maps = Maps::Names(vec![map.clone()]);
        package_doc::put_item_file(&data, &pkg, Kind::Colours, &colours::file(&map), maps, &text).map_err(|e| e.to_string())?;
        self.packages_changed();
        let mut said = Vec::new();
        if kept > 0 {
            said.push(format!("{} of {map} recoloured in {pkg}", words(kept)));
        }
        if back > 0 {
            said.push(format!("{} of {map} as the disc has them again", words(back)));
        }
        Ok(said)
    }
}

#[cfg(test)]
#[path = "recolour_tests.rs"]
mod tests;
