//! Edits go to the edit target (docs/apps/studio/studio-redesign.md, "Editing a
//! disc asset"). The edit target is a local package
//! (`<data>/packages/target.txt`, `package_doc::target`). Every change to
//! the open map's tags is written there as edit lines
//! (`edits/<map>.yaml`, an `edits` item for that map), by [`edit_lines`]
//! after each write, undo and redo. The file is the journal: an undo
//! that takes a field back to the file's bytes takes its line out, also
//! after the package was saved or the Studio restarted.
//!
//! The lines of tags this session has not changed stay as the file has
//! them; the lines of a tag it has changed are the document's, so undoing
//! to the file's bytes removes them.
//!
//! With no edit target the first edit asks for one: the window's change is
//! held, the picker offers the local packages and **New package...**, and
//! the choice sets the target and runs the held change. The agent API
//! answers `NO_TARGET` instead of asking.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ::workspace::{TagEdit, edits_text, parse_edits};

use super::edit_lines;
use super::package_doc;
use super::tag_doc::TagAction;
use super::Action;
use crate::App;

/// What an edit without a target says; the API's `NO_TARGET` message.
pub const NO_TARGET: &str = "there is no edit target: package.target {id} sets one (or the window's first edit asks)";

/// The answer to the first-edit picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditChoice {
    /// An existing local package.
    Existing(String),
    /// A new package of this display name.
    New(String),
    /// Drop the change that asked.
    Cancel,
}

/// The first-edit picker while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    /// The name typed for **New package...**.
    pub new_name: String,
}

/// Where edits go, and what is waiting for it.
#[derive(Default)]
pub struct EditState {
    /// Whether edits go to the target: the Studio sets it
    /// ([`App::edits_to_target`]); a document held in a test without a data
    /// root of its own does not touch the user's packages.
    armed: bool,
    /// The picker, open while a change waits for a target.
    pub picker: Option<Picker>,
    /// The change the picker was opened for.
    held: Option<TagAction>,
    pub(super) held_asset: Option<super::assets::CreateAsset>,
    held_save: Option<HeldSave>,
    /// The tags this session has changed, by `group:path`.
    touched: BTreeSet<String>,
    /// The map's tag document the touched set is for.
    rev: Option<u64>,
    /// Notices already shown, so each is said once.
    said: BTreeSet<String>,
    /// The project whose build is the open map (`doc.open {project}`):
    /// its edits go to the project's own edit file, not the package.
    pub(super) project: Option<ProjectEdits>,
}

/// A project's build open as the map (docs/tools/workspace/tag-workspace.md,
/// "Interfaces"). The build already holds the edit file's lines, so the
/// document's changes are said over them: a touched tag's lines are the
/// file's lines from when the build opened with the document's set lines
/// in place of those for the same field.
pub(super) struct ProjectEdits {
    /// The project's map name, which names its own edit file.
    pub(super) name: String,
    /// The map the build opened as.
    map: String,
    /// `<data>/workspace/edits/<name>.yaml`.
    pub(super) file: PathBuf,
    /// The file's entries when the build opened.
    baseline: Vec<TagEdit>,
}

enum HeldSave {
    Document(Action),
    Prompt,
}

impl EditState {
    pub(super) fn uses_target(&self) -> bool {
        self.armed
    }

    /// Open the first-edit picker with nothing held.
    pub fn open_picker(&mut self) {
        self.picker.get_or_insert_with(Picker::default);
    }
}

/// A package id from a display name: lowercase letters, digits and `-`.
pub fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "my-edits".to_owned()
    } else {
        slug.chars().take(40).collect::<String>().trim_end_matches('-').to_owned()
    }
}

fn changes_tag(action: &TagAction) -> bool {
    matches!(
        action,
        TagAction::Write(_)
            | TagAction::SetPhysicsShape { .. }
            | TagAction::Block { .. }
            | TagAction::SetString { .. }
            | TagAction::ResizeData { .. }
    )
}

impl App {
    /// Make edits go to the edit target: the Studio's setting.
    pub fn edits_to_target(&mut self) {
        self.edits.armed = true;
    }

    /// The edit target: a local package.
    pub fn edit_target(&self) -> Option<String> {
        package_doc::target(&self.data_root())
    }

    /// Why an edit cannot be made: with the target on and none set. An open
    /// project build has its edit file for a target.
    pub fn edit_refusal(&self) -> Option<&'static str> {
        (self.edits.armed && self.edit_target().is_none() && self.edit_project().is_none())
            .then_some(NO_TARGET)
    }

    /// The open map is a project's build (`doc.open {project}`): its name
    /// and the edit file its edits go to.
    pub fn edit_project(&self) -> Option<(&str, &Path)> {
        let p = self.edits.project.as_ref()?;
        (self.session.map_name() == Some(p.map.as_str())).then(|| (p.name.as_str(), p.file.as_path()))
    }

    /// Send the open map's edits to project `name`'s own edit file
    /// (`<data>/workspace/edits/<name>.yaml`), the map being its build. The
    /// file's lines now are what the build holds.
    pub fn edit_into_project(&mut self, name: &str) -> Result<PathBuf, String> {
        let map = self
            .session
            .map_name()
            .ok_or("no map is open for the project's edits")?
            .to_owned();
        let file = ::workspace::edits::local_path(&self.project_roots().workspace(), name)?;
        let baseline = match std::fs::read_to_string(&file) {
            Ok(text) if text.trim().is_empty() => Vec::new(),
            Ok(text) => parse_edits(&text)
                .map_err(|e| format!("{} does not read: {}", file.display(), e.why))?
                .into_iter()
                .map(|(e, _)| e)
                .collect(),
            Err(_) => Vec::new(),
        };
        self.edits.touched.clear();
        self.edits.project = Some(ProjectEdits {
            name: name.to_owned(),
            map,
            file: file.clone(),
            baseline,
        });
        Ok(file)
    }

    /// The local packages the picker lists: `(id, name)`.
    pub fn local_packages(&self) -> Vec<(String, String)> {
        // Listed in menus each frame they are open: the cached set.
        self.package_set()
            .listed
            .iter()
            .filter(|l| l.dir.is_some())
            .map(|l| (l.id.clone(), l.name.clone()))
            .collect()
    }

    /// A change of the tag editor on its way in: held and the picker
    /// opened when there is no target, else handed back to run.
    pub(super) fn gate_tag_action(&mut self, action: TagAction) -> Option<TagAction> {
        if !changes_tag(&action) || self.edit_refusal().is_none() {
            return Some(action);
        }
        self.edits.held = Some(action);
        self.edits.picker.get_or_insert_with(Picker::default);
        self.error(NO_TARGET);
        None
    }

    pub(super) fn hold_target_save(&mut self, action: Action) {
        self.edits.held_save = Some(HeldSave::Document(action));
        self.edits.open_picker();
        self.error(NO_TARGET);
    }

    pub(super) fn hold_prompt_save(&mut self) {
        self.edits.held_save = Some(HeldSave::Prompt);
        self.edits.open_picker();
    }

    /// [`Action::ChooseEditTarget`].
    pub(super) fn choose_edit_target(&mut self, choice: EditChoice) {
        let data = self.data_root();
        let picked = match choice {
            EditChoice::Cancel => {
                self.edits.picker = None;
                self.edits.held = None;
                self.edits.held_asset = None;
                self.edits.held_save = None;
                return;
            }
            EditChoice::Existing(id) => Ok(id),
            EditChoice::New(name) => {
                let id = slug_of(&name);
                package_doc::new(&data, &id, name.trim()).map(|_| id)
            }
        };
        let set = picked.and_then(|id| package_doc::edit_target(&data, Some(id.as_str()), false).map(|_| id));
        match set {
            Ok(id) => {
                self.edits.picker = None;
                self.info(format!("edits go to {id}"));
                if let Some(save) = self.edits.held_save.take() {
                    match save {
                        HeldSave::Document(action) => self.run(action),
                        HeldSave::Prompt => self.resolve(super::Answer::Save),
                    }
                    return;
                }
                match self.edits.held.take() {
                    Some(action) => self.run_map_tag(action),
                    None => self.sync_edit_lines(),
                }
                if let Some(request) = self.edits.held_asset.take() {
                    self.create_in_target(request);
                }
            }
            Err(e) => {
                self.edits.open_picker();
                self.error(e.to_string());
            }
        }
    }

    /// Write the open map's changes to the edit target as edit lines. Does
    /// nothing with no target, or with edits not going to it.
    pub(super) fn sync_edit_lines(&mut self) {
        if !self.tags.is_open() {
            return;
        }
        if self.edit_project().is_some() {
            return self.sync_project_lines();
        }
        if !self.edits.armed {
            return;
        }
        let data = self.data_root();
        let (Some(id), Some(map)) = (
            package_doc::target(&data),
            self.session.map_name().map(str::to_owned),
        ) else {
            return;
        };
        let now = self.doc_lines();
        // The lines the file has for tags this session has not touched stay.
        let path = data
            .join(::workspace::PACKAGES_DIR)
            .join(&id)
            .join(package_doc::edits_file(&map));
        let mut edits: Vec<TagEdit> = match std::fs::read_to_string(&path) {
            Ok(text) => match parse_edits(&text) {
                Ok(list) => list
                    .into_iter()
                    .map(|(e, _)| e)
                    .filter(|e| !self.edits.touched.contains(&e.tag))
                    .collect(),
                Err(e) => {
                    return self.error(format!(
                        "{} does not read, so no edit line was written: {}",
                        path.display(),
                        e.why
                    ));
                }
            },
            Err(_) => Vec::new(),
        };
        edits.extend(now);
        edits.sort_by(|a, b| a.tag.cmp(&b.tag));
        let text = match edits_text(&edits) {
            Ok(t) => t,
            Err(e) => return self.error(format!("edit lines: {e}")),
        };
        if let Err(e) = package_doc::put_edits(&data, &id, &map, &text) {
            self.error(format!("writing the edit lines to {id}: {e}"));
        }
    }

    /// The document's changes and what to say of them: the touched tags
    /// grow, and each change a line cannot say is named once.
    fn doc_lines(&mut self) -> Vec<TagEdit> {
        if self.edits.rev != self.tags.for_rev {
            self.edits.rev = self.tags.for_rev;
            self.edits.touched.clear();
        }
        let now = edit_lines::of_doc(&self.tags);
        self.edits.touched.extend(now.changed.iter().cloned());
        for why in now.skipped {
            if self.edits.said.insert(why.clone()) {
                self.error(format!("not recorded as an edit line: {why}"));
            }
        }
        now.edits
    }

    /// [`Self::sync_edit_lines`] for a project's build: the file's lines of
    /// untouched tags stay as the file has them; a touched tag's are its
    /// lines from when the build opened ([`ProjectEdits`]) with the
    /// document's set lines for the same fields in their place. Undoing to
    /// the build's bytes leaves the lines the build was made with.
    fn sync_project_lines(&mut self) {
        let doc = self.doc_lines();
        let Some(p) = self.edits.project.as_ref() else {
            return;
        };
        let path = p.file.clone();
        let mut edits: Vec<TagEdit> = match std::fs::read_to_string(&path) {
            Ok(text) if text.trim().is_empty() => Vec::new(),
            Ok(text) => match parse_edits(&text) {
                Ok(list) => list
                    .into_iter()
                    .map(|(e, _)| e)
                    .filter(|e| !self.edits.touched.contains(&e.tag))
                    .collect(),
                Err(e) => {
                    return self.error(format!(
                        "{} does not read, so no edit line was written: {}",
                        path.display(),
                        e.why
                    ));
                }
            },
            Err(_) => Vec::new(),
        };
        edits.extend(over_baseline(&p.baseline, &self.edits.touched, doc));
        edits.sort_by(|a, b| a.tag.cmp(&b.tag));
        let written = if edits.is_empty() {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        } else {
            edits_text(&edits).and_then(|text| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, text).map_err(|e| e.to_string())
            })
        };
        if let Err(e) = written {
            self.error(format!("writing the edit lines to {}: {e}", path.display()));
        }
    }
}

/// The entries of the `touched` tags: each tag's `baseline` entries with
/// the set lines `doc` has a line for taken out, then the document's set
/// lines joined to its last entry (or an entry of their own). An entry
/// left with no line goes.
fn over_baseline(
    baseline: &[TagEdit],
    touched: &BTreeSet<String>,
    doc: Vec<TagEdit>,
) -> Vec<TagEdit> {
    let mut out: Vec<TagEdit> = baseline
        .iter()
        .filter(|e| touched.contains(&e.tag))
        .cloned()
        .collect();
    for d in doc {
        for e in out.iter_mut().filter(|e| e.tag == d.tag) {
            e.set.retain(|s| !d.set.iter().any(|n| n.path == s.path));
        }
        match out.iter().rposition(|e| e.tag == d.tag) {
            Some(i) => out[i].set.extend(d.set),
            None => out.push(d),
        }
    }
    out.retain(|e| !e.set.is_empty() || !e.block.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, TagEdit, over_baseline, slug_of};
    use ::workspace::SetLine;

    fn entry(tag: &str, sets: &[(&str, i64)]) -> TagEdit {
        TagEdit {
            tag: tag.into(),
            was: None,
            block: Vec::new(),
            set: sets
                .iter()
                .map(|(p, v)| SetLine {
                    path: (*p).into(),
                    from: None,
                    value: (*v).into(),
                })
                .collect(),
        }
    }

    fn sets(e: &TagEdit) -> Vec<(String, Option<i64>)> {
        e.set.iter().map(|s| (s.path.clone(), s.value.as_i64())).collect()
    }

    #[test]
    fn a_project_build_s_lines_stay_under_the_document_s() {
        let baseline = vec![entry("a:x", &[("one", 1), ("two", 2)]), entry("b:y", &[("one", 5)])];
        let touched: BTreeSet<String> = ["a:x".to_owned(), "c:z".to_owned()].into();
        let out = over_baseline(&baseline, &touched, vec![entry("a:x", &[("two", 9)]), entry("c:z", &[("one", 3)])]);
        // An untouched tag's baseline is not this function's: the file keeps it.
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(sets(&out[0]), [("one".to_owned(), Some(1)), ("two".to_owned(), Some(9))]);
        assert_eq!(sets(&out[1]), [("one".to_owned(), Some(3))]);
        // Undone to the build's bytes: the baseline's lines.
        let out = over_baseline(&baseline, &touched, Vec::new());
        assert_eq!(out.len(), 1);
        assert_eq!(sets(&out[0]), [("one".to_owned(), Some(1)), ("two".to_owned(), Some(2))]);
    }

    #[test]
    fn a_name_becomes_a_package_id() {
        assert_eq!(slug_of("My Edits!"), "my-edits");
        assert_eq!(slug_of("  "), "my-edits");
        assert_eq!(slug_of("Pogo 2"), "pogo-2");
        assert!(content::package::valid_slug(&slug_of("A very long name ".repeat(10).as_str())));
    }
}
