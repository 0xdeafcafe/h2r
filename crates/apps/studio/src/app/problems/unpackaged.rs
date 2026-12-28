//! The tags of the open level that are changed with no package holding the
//! change yet: each is a warning until it is saved. Its link saves that tag
//! alone, to the package edits go to (`App::put_tag`).
use super::{App, Problem, Severity};
use crate::app::edit_target::TagsOf;
use crate::app::tag_doc::TagEntry;
use crate::app::{Doc, tag_api};

pub(crate) const AREA: &str = "tags.unpackaged";

/// The tag, as a row names what it opens.
fn asset_of(tag: &TagEntry) -> String {
    format!("tag:{}:{}", ::tags::defs::fourcc_text(tag.group), tag.name)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(in crate::app) fn unpackaged_rows(&self) -> Vec<Problem> {
        if !self.edits.uses_target() {
            return Vec::new();
        }
        let changed = self.tags.tags().iter().filter(|tag| self.tags.is_changed(tag.id));
        changed
            .map(|tag| Problem {
                source: "check",
                area: AREA.to_owned(),
                code: AREA.to_owned(),
                severity: Severity::Warning,
                message: format!("{} is changed and not in a package", tag_api::display_name(&self.tags, tag.id)),
                target: self.doc_title(Doc::Tag(tag.id)),
                path: None,
                asset: Some(asset_of(tag)),
                tool: None,
                field: None,
                at: None,
            })
            .collect()
    }

    /// Reads the rows again after a save, once a check listed any.
    pub(in crate::app) fn unpackaged_saved(&mut self) {
        if self.problems.rows.iter().any(|p| p.area == AREA) {
            let rows = self.unpackaged_rows();
            self.problems.replace_rows(AREA, rows);
        }
    }

    /// **Add to** the package edits go to: this tag's changes and no other's.
    pub(super) fn package_changed_tag(&mut self, p: &Problem) {
        let tag = self.tags.tags().iter().find(|tag| p.asset.as_ref() == Some(&asset_of(tag))).map(|tag| tag.id);
        match tag.filter(|id| self.tags.is_changed(*id)) {
            Some(id) => self.put_tag(TagsOf::Open, id),
            None => self.info(format!("{} has no change left to add", p.target)),
        }
        self.unpackaged_saved();
    }
}
