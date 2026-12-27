//! "New from this" in the page (docs/tools/workspace/tag-workspace.md, "New
//! from this and Bring into"), by the names of the native build's
//! (`app/patch_store/bring.rs`). The page has no tree to count a copy's
//! closure in: it makes the copy of the open map's tag, which has all it
//! names there, and files it in the package at once.

use ::tags::repo::TagKey;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::importer::clean_tag;
use map::TagId;

use crate::app::edit_target::TagsOf;
use crate::app::shell::Doc;
use crate::app::{App, into_package, tag_api};

/// A copy that can be made.
#[derive(Clone, Debug)]
pub struct Preview {
    like: TagId,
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

/// A copy the dialog is asking about.
#[derive(Clone, Debug)]
pub struct BringOpen {
    /// The tag it starts from, `<group>:<path>`.
    pub tag: String,
    /// Always "New from this": the page has no other level to bring from.
    pub copy: bool,
    /// The new path.
    pub text: String,
    pub preview: Option<Result<Preview, String>>,
}

impl BringOpen {
    pub fn new(tag: &str, copy: bool, text: String) -> Self {
        Self { tag: tag.to_owned(), copy, text, preview: None }
    }
}

impl App {
    /// Look at the open copy, into its `preview`.
    pub fn bring_count(&mut self) {
        let Some(open) = self.patch_state.bring.clone() else { return };
        let preview = self.new_tag_preview(&open);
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
        Ok(Preview { like, key, package, text })
    }

    /// Make the open copy, once it was looked at, and show it.
    pub fn bring_finish(&mut self) -> Result<(), String> {
        let Some(Ok(copy)) = self.patch_state.bring.as_ref().and_then(|b| b.preview.clone()) else {
            return Err("count the closure first".to_owned());
        };
        let mut made = None;
        self.tag_step(format!("new {}", copy.key.path), |app| {
            made = Some(app.copy_tag_to(copy.like, &copy.key.path)?);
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
