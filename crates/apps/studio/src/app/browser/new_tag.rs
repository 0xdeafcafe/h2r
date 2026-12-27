//! "New from this" and "Bring into" in the page
//! (docs/tools/workspace/tag-workspace.md, "New from this and Bring into"),
//! by the names of the native build's (`app/patch_store/bring.rs`). The page
//! has no tree to count a closure in. A copy is made of the open map's tag,
//! which has all it names there, and is filed in the package at once. A tag of
//! another level is counted by the lists of every map's tags
//! (`every_map`), and what the lists don't say, that a tag can't be
//! carried over, stops the build of the package, which reads it off the disc
//! (`::workspace::disc_assets`).

use std::collections::BTreeSet;

use ::tags::repo::TagKey;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::importer::clean_tag;
use ::workspace::patches::{Patch, next_id};
use content::package::Maps;
use map::TagId;

use crate::app::edit_target::TagsOf;
use crate::app::every_map::held_by;
use crate::app::graph::Address;
use crate::app::shell::Doc;
use crate::app::{App, into_package, tag_api};

#[derive(Clone, Debug)]
enum Of {
    /// The open map's tag that is copied.
    Copy(TagId),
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
    /// What was typed.
    pub text: String,
    pub preview: Option<Result<Preview, String>>,
}

impl BringOpen {
    pub fn new(tag: &str, copy: bool, text: String) -> Self {
        Self { tag: tag.to_owned(), copy, text, preview: None }
    }
}

impl App {
    /// Look at what is asked for, into its `preview`.
    pub fn bring_count(&mut self) {
        let Some(open) = self.patch_state.bring.clone() else { return };
        let preview = if open.copy { self.new_tag_preview(&open) } else { self.take_preview(&open) };
        if let Some(open) = &mut self.patch_state.bring {
            open.preview = Some(preview);
        }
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
        let key = TagKey::new(from.group, path);
        if tag_api::find_key(&self.tags, &key).is_some() {
            return Err(format!("The level has a {} already", key_text(&key)));
        }
        let package = self.patch_package(None);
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
        let package = self.patch_package(None);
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
        let mut made = None;
        self.tag_step(format!("new {}", copy.key.path), |app| {
            made = Some(app.copy_tag_to(like, &copy.key.path)?);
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
