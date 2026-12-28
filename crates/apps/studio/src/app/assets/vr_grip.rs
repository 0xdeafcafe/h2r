//! Offline source documents for the package's first-person VR poses.
use vr_grip::VrGripDoc;

use super::{App, Doc, Item, Loaded, SourceAsset, SourceView};
use crate::app::package_doc;

pub(crate) struct GripSource {
    source: String,
    text: String,
    index: usize,
    local: bool,
    saved: VrGripDoc,
    pub draft: VrGripDoc,
    undo: Vec<VrGripDoc>,
    redo: Vec<VrGripDoc>,
    editing: bool,
}

impl GripSource {
    pub fn source_name(&self) -> &str {
        let leaf = self.source.rsplit('/').next().unwrap_or(&self.source);
        leaf.strip_suffix(".grip.yaml").unwrap_or(leaf)
    }

    pub(in crate::app) fn source_path(&self) -> &str {
        &self.source
    }

    pub fn local(&self) -> bool {
        self.local
    }

    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// How many steps there are to undo (`undo`), or to redo.
    pub fn steps(&self, undo: bool) -> usize {
        if undo { self.undo.len() } else { self.redo.len() }
    }

    pub fn edit(&mut self, draft: VrGripDoc, active: bool) {
        if self.draft != draft {
            let previous = std::mem::replace(&mut self.draft, draft);
            if !self.editing {
                self.undo.push(previous);
            }
            self.redo.clear();
            self.editing = active;
        } else if !active {
            self.editing = false;
        }
    }

    pub fn undo_redo(&mut self, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(previous) = from.pop() {
            to.push(std::mem::replace(&mut self.draft, previous));
            self.editing = false;
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn vr_grip(&self, doc: Doc) -> Option<&GripSource> {
        match &self.source_asset(doc)?.view {
            SourceView::VrGrip(grip) => Some(grip),
            _ => None,
        }
    }

    /// The draft of the open grip `id` names (a tab id), or of the first open
    /// grip: what `bench.stage`'s Draft draws, edits not yet saved included.
    pub(crate) fn grip_draft_doc(&self, id: Option<&str>) -> Result<(String, VrGripDoc), String> {
        let grip = match id {
            Some(id) => {
                let doc = self.find_doc(id).ok_or_else(|| format!("no open tab {id:?}"))?;
                self.vr_grip(doc).ok_or_else(|| format!("{id:?} is not a VR grip"))?
            }
            None => self
                .source_assets
                .iter()
                .flatten()
                .find_map(|a| match &a.view {
                    SourceView::VrGrip(grip) => Some(&**grip),
                    _ => None,
                })
                .ok_or("no VR grip is open (open a vr-grip item)")?,
        };
        Ok((grip.source_name().to_owned(), grip.draft.clone()))
    }

    pub(crate) fn vr_grip_mut(&mut self, doc: Doc) -> Option<&mut GripSource> {
        let Doc::SourceAsset(index) = doc else {
            return None;
        };
        match &mut self.source_assets.get_mut(index)?.as_mut()?.view {
            SourceView::VrGrip(grip) => Some(grip),
            _ => None,
        }
    }

    pub(super) fn open_vr_grip(
        &mut self,
        id: &str,
        package: &str,
        index: usize,
        item: &Item,
        loaded: &Loaded,
        local: bool,
    ) {
        if let Some(doc) = self.find_doc(id) {
            self.open_doc(doc);
            return;
        }
        let Some(source) = item.source.as_ref() else {
            return self.error(format!("{id}: the VR pose has no source file"));
        };
        let Some(bytes) = loaded.files.get(source) else {
            return self.error(format!("{id}: {source} is missing from the package"));
        };
        let parsed = std::str::from_utf8(bytes)
            .map_err(|why| why.to_string())
            .and_then(|text| ::workspace::vr_grip::parse(text).map(|draft| (text, draft)));
        let (text, draft) = match parsed {
            Ok(parsed) => parsed,
            Err(why) => return self.error(format!("{source}: {why}")),
        };
        let slot = self.source_assets.len();
        self.source_assets.push(Some(SourceAsset {
            id: id.into(),
            package: package.into(),
            key: None,
            view: SourceView::VrGrip(Box::new(GripSource {
                source: source.clone(),
                text: text.into(),
                index,
                local,
                saved: draft.clone(),
                draft,
                undo: Vec::new(),
                redo: Vec::new(),
                editing: false,
            })),
        }));
        self.open_doc(Doc::SourceAsset(slot));
    }

    pub(in crate::app) fn save_vr_grip(&mut self, doc: Doc) {
        let Doc::SourceAsset(slot) = doc else { return };
        let Some(source) = self.source_asset(doc) else {
            return;
        };
        let SourceView::VrGrip(grip) = &source.view else {
            return;
        };
        if !grip.dirty() {
            return;
        }
        let target = if grip.local {
            source.package.clone()
        } else {
            match self.save_package(None) {
                Ok(target) => target,
                Err(why) => return self.error(why),
            }
        };
        let bytes = match ::workspace::vr_grip::render(&grip.draft, &grip.text) {
            Ok(bytes) => bytes,
            Err(why) => return self.error(why),
        };
        let original = grip
            .local
            .then_some((grip.index, grip.source.as_str(), grip.text.as_str()));
        let suggested = format!(
            "grips/{}.grip.yaml",
            super::super::edit_target::slug_of(grip.source_name())
        );
        let (path, index) = match package_doc::put_grip(
            &self.data_root(),
            &target,
            original,
            &suggested,
            bytes.as_bytes(),
        ) {
            Ok(saved) => saved,
            Err(why) => return self.error(why.to_string()),
        };
        let source = self.source_assets[slot].as_mut().expect("open source");
        let SourceView::VrGrip(grip) = &mut source.view else {
            unreachable!("open grip")
        };
        if !grip.local {
            let leaf = path.file_name().expect("saved grip file").to_string_lossy();
            grip.source = format!("grips/{leaf}");
        }
        source.id = format!("item:{target}:{index}");
        source.package = target;
        grip.index = index;
        grip.local = true;
        grip.saved = grip.draft.clone();
        grip.text = bytes;
        grip.editing = false;
        self.refresh_package_document();
        self.info(format!("Saved {}", path.display()));
    }
}
