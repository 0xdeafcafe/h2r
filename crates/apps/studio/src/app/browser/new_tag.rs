//! "New from this" and "Bring into" in the page
//! (docs/tools/workspace/tag-workspace.md, "New from this and Bring into"),
//! by the names of the native build's (`app/patch_store/bring.rs`). The page
//! has no tree to count a closure in. A copy is made of the open map's tag,
//! which has all it names there, and is filed in the package at once. A tag of
//! another level is counted by the lists of every map's tags
//! (`every_map`), and what the lists don't say, that a tag can't be
//! carried over, stops the build of the package, which reads it off the disc
//! (`::workspace::disc_assets`).
//!
//! The same dialog asks where a new camera track goes
//! (docs/apps/studio/camera-tracks.md, "In the browser"). That one is a file
//! of the package from the start, as the native build's New tag makes it.

use std::collections::BTreeSet;

use ::tags::repo::TagKey;
use ::workspace::added_tag;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::importer::clean_tag;
use ::workspace::patches::{Patch, next_id};
use content::package::{Maps, short_path};
use map::TagId;

use crate::app::assets::camera_track::{self, TRAK};
use crate::app::edit_target::TagsOf;
use crate::app::every_map::held_by;
use crate::app::graph::Address;
use crate::app::into_package::CopyRefusal;
use crate::app::shell::Doc;
use crate::app::{App, into_package, tag_api};

/// Where a new camera track goes, until another path is typed.
const NEW_TRACK: &str = "camera\\my_track";

#[derive(Clone, Debug)]
enum Of {
    /// The open map's tag that is copied.
    Copy(TagId),
    /// A camera track, which starts as this one.
    Track(String),
    /// The level the tag is taken from, and the open one it goes to.
    Level { from: String, to: String },
}

/// A tag that can be written.
#[derive(Clone, Debug)]
pub struct Preview {
    of: Of,
    /// Where it goes.
    key: TagKey,
    package: String,
    text: String,
}

impl Preview {
    pub(crate) fn destination(&self) -> &str {
        &self.package
    }

    /// The first and last lines are the tag and package shown in the form.
    pub(crate) fn details(&self) -> Vec<String> {
        let mut lines = self.text.lines();
        lines.next();
        lines.next_back();
        lines.map(str::to_owned).collect()
    }

    /// What stops the write: what does is said in place of a preview.
    pub fn problems(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn ok(&self) -> bool {
        true
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }
}

/// A tag the dialog is asking about.
#[derive(Clone, Debug)]
pub struct BringOpen {
    /// The tag it starts from, `<group>:<path>`.
    pub tag: String,
    /// "New from this" (the text is the new path); else "Bring into" (the
    /// text is the level it is taken from).
    pub copy: bool,
    /// It is a camera track of the package's own that is made.
    pub track: bool,
    /// What was typed.
    pub text: String,
    pub(crate) package: Option<String>,
    pub(crate) destination: crate::app::new_asset::PackageDraft,
    pub preview: Option<Result<Preview, String>>,
}

impl BringOpen {
    pub fn new(tag: &str, copy: bool, text: String) -> Self {
        Self { tag: tag.to_owned(), copy, track: false, text, package: None, destination: Default::default(), preview: None }
    }

    /// A camera track like `tag`.
    fn track(tag: String) -> Self {
        Self { track: true, ..Self::new(&tag, true, NEW_TRACK.to_owned()) }
    }
}

impl App {
    /// Look at what is asked for, into its `preview`.
    pub fn bring_count(&mut self) {
        let Some(open) = self.patch_state.bring.clone() else { return };
        let preview = match open.copy {
            true if open.track => self.new_track_preview(&open),
            true => self.new_tag_preview(&open),
            false => self.take_preview(&open),
        };
        if let Some(open) = &mut self.patch_state.bring {
            open.preview = Some(preview);
        }
    }

    /// Asks where a new camera track goes. It starts as the one in front, or
    /// as the one every unit without its own has.
    pub(crate) fn ask_camera_track(&mut self) {
        let front = self.front_tag_doc().and_then(|id| self.tags.tag(id)).filter(|t| t.group == TRAK);
        let like = front.map_or(camera_track::DEFAULT_TRACK, |t| t.name.as_str());
        self.patch_state.bring = Some(BringOpen::track(format!("trak:{like}")));
    }

    /// Where a new tag of the package `package` goes, or why it can't.
    pub(crate) fn new_tag_check(&mut self, package: Option<&str>, group: map::FourCC, path: &str) -> Result<TagKey, CopyRefusal> {
        let mut path = clean_tag(path).map_err(into_package::refusal)?;
        if package.is_some() {
            path = self.own_path(package, &path).map_err(CopyRefusal::Refused)?;
        }
        let key = TagKey::new(group, path);
        let named = key_text(&key);
        if tag_api::find_key(&self.tags, &key).is_some() {
            return Err(CopyRefusal::Refused(format!("The level has a {named} already")));
        }
        let set = self.package_set();
        let mut on = set.on.iter().filter(|e| package.is_none_or(|p| e.loaded.package.name() == p));
        if let Some(entry) = on.find(|e| e.loaded.package.manifest.items.iter().any(|item| added_tag(item).as_ref() == Some(&key))) {
            let name = self.package_name(entry.loaded.package.name());
            return Err(CopyRefusal::Refused(format!("{name} has a {named} already")));
        }
        Ok(key)
    }

    fn new_track_preview(&mut self, open: &BringOpen) -> Result<Preview, String> {
        let package = self.patch_package(open.package.as_deref());
        let key = self.new_tag_check(Some(&package), TRAK, &open.text).map_err(into_package::words)?;
        let (track, seed) = self.camera_track_seed(Some(&open.tag)).map_err(into_package::words)?;
        let turned = if seed["flipped"] == true { ", turned over so its pitch rises" } else { "" };
        let text = format!(
            "{}\nStarts with the {} points of {}{turned}\nGoes into {}",
            key_text(&key),
            track.points.len(),
            open.tag,
            self.package_name(&package)
        );
        Ok(Preview { of: Of::Track(open.tag.clone()), key, package, text })
    }

    fn new_tag_preview(&self, open: &BringOpen) -> Result<Preview, String> {
        let from = parse_key(&open.tag)?;
        let like = tag_api::find_key(&self.tags, &from).ok_or("Open a level that has it first")?;
        match &from.group.0 {
            b"scnr" | b"sbsp" | b"ltmp" => return Err("It is a part of the level, which has one".into()),
            b"snd!" => return Err("A sound can't be copied. File > Open a sound brings one in from a file".into()),
            _ => {}
        }
        let path = clean_tag(&open.text).map_err(|e| into_package::words(into_package::refusal(e)))?;
        let path = self.own_path_shown(open.package.as_deref(), &path)?;
        let key = TagKey::new(from.group, path);
        if tag_api::find_key(&self.tags, &key).is_some() {
            return Err(format!("The level has a {} already", key_text(&key)));
        }
        let package = self.patch_package(open.package.as_deref());
        let tag = key_text(&key);
        if self.patches_read(&package)?.iter().any(|p| p.tag.eq_ignore_ascii_case(&tag)) {
            return Err(format!("{} has a {tag} already", self.package_name(&package)));
        }
        let text = format!("{tag}\nStarts as {} is, changes and all\nGoes into {}", open.tag, self.package_name(&package));
        Ok(Preview { of: Of::Copy(like), key, package, text })
    }

    /// The tag `open` names, out of another level of the disc and into the
    /// open one.
    fn take_preview(&self, open: &BringOpen) -> Result<Preview, String> {
        let key = parse_key(&open.tag)?;
        let tag = key_text(&key);
        if matches!(&key.group.0, b"scnr" | b"sbsp" | b"ltmp") {
            return Err("It is a part of the level, which has one".into());
        }
        let to = self.loaded_map().ok_or("Open the level it goes to first")?.to_owned();
        if self.start.others.maps().iter().any(|m| m.name == to) {
            return Err(format!("{to} is converted from another game, and packages are built on Halo 2's own levels"));
        }
        let index = self.every_map.index().ok_or("Read every level first: All levels in the Library does")?;
        if !index.maps.contains_key(&to) {
            return Err(format!("{to} is not a level of this disc, and only those are built with a package"));
        }
        let levels = self.levels_with(&Address::tag(&key));
        if levels.contains(&to) || tag_api::find_key(&self.tags, &key).is_some() {
            return Err(format!("{to} has a {tag} already"));
        }
        let typed = open.text.trim();
        let from = levels.iter().find(|m| typed.is_empty() || m.eq_ignore_ascii_case(typed)).cloned();
        let from = from.ok_or_else(|| if levels.is_empty() { format!("No level of the disc has {tag}") } else { format!("{typed} does not have it. {}", held_by(&levels)) })?;
        let package = self.patch_package(open.package.as_deref());
        let name = self.package_name(&package);
        if self.patches_read(&package)?.iter().any(|p| p.tag.eq_ignore_ascii_case(&tag) && (p.take.is_some() || p.new.is_some())) {
            return Err(format!("{name} brings it in already"));
        }
        let here: BTreeSet<TagKey> = self.tags.tags().iter().map(|t| TagKey::new(t.group, t.name.clone())).collect();
        let more = match index.comes_with(&key, &from, &|k| here.contains(k)).len() {
            0 => format!("{to} has all it names"),
            1 => format!("1 tag it names comes with it, which {to} lacks"),
            n => format!("{n} tags it names come with it, which {to} lacks"),
        };
        let text = format!("{tag}\nFrom {from} into {to}\n{more}\nGoes into {name}, whose Sharing builds {to} with it");
        Ok(Preview { of: Of::Level { from, to }, key, package, text })
    }

    /// Write what was asked for, once it was looked at. A copy is shown.
    pub fn bring_finish(&mut self) -> Result<(), String> {
        let Some(Ok(copy)) = self.patch_state.bring.as_ref().and_then(|b| b.preview.clone()) else {
            return Err("count the closure first".to_owned());
        };
        let like = match copy.of {
            Of::Copy(like) => like,
            Of::Track(like) => {
                self.camera_track_new(&copy.key.path, Some(&copy.package), Some(&like)).map_err(into_package::words)?;
                self.patch_state.bring = None;
                return Ok(());
            }
            Of::Level { from, to } => {
                let package = self.save_package(Some(&copy.package))?;
                self.patches_edit(&package, |list| {
                    let id = next_id(list);
                    list.push(Patch::take(&id, &key_text(&copy.key), &from, None, Maps::Names(vec![to]))?);
                    Ok(())
                })?;
                self.patch_state.bring = None;
                return Ok(());
            }
        };
        let path = self.own_path(Some(&copy.package), &copy.key.path)?;
        let mut made = None;
        self.tag_step(format!("new {}", short_path(&path)), |app| {
            made = Some(app.copy_tag_to(like, &path)?);
            Ok(())
        })?;
        let id = made.ok_or("nothing was made")?;
        let package = self.save_package(Some(&copy.package))?;
        let receipt = self.save_tags(TagsOf::Open, &package, Some(id), None)?;
        self.patch_state.bring = None;
        self.open_doc(Doc::Tag(id));
        // The copy stays unsaved then, and Save files it.
        if receipt.clean() { Ok(()) } else { Err(receipt.line_to(&self.package_name(&package))) }
    }
}
