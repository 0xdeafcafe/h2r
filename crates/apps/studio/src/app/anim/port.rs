//! Animation porting (docs/apps/studio/model-tab.md, "Porting").
//!
//! [`App::anim_port`] runs the existing transfer path for each
//! clip: the source clip opened as a document (`anim.duplicate`),
//! retargeted onto the target graph's skeleton with its rest pose
//! (`anim.retarget`, [`anim_edit::retarget`]), then saved as an animation
//! item of a package (`anim.save`), replacing the target's clip of the
//! same name or adding one at the mode, class, weapon type and action its
//! name spells.

use anim_edit::NodeMapping;
use map::TagId;

use super::{AnimError, App, DraftPlacement, RetargetOptions};
use crate::app::into_package::CopyRefusal;

/// `anim.port`'s request (docs/apps/studio/model-tab.md, "Porting").
pub struct PortRequest<'a> {
    /// The source and target graphs (jmad tags of the shown map).
    pub from: TagId,
    pub to: TagId,
    /// The source animations, by name.
    pub animations: &'a [String],
    /// Node pairs that win over names (`anim.retarget`'s `map`).
    pub mapping: &'a [NodeMapping],
    /// Renames: a source name to the name the port gets on the target.
    pub labels: &'a [(String, String)],
    pub from_model: Option<&'a str>,
    pub to_model: Option<&'a str>,
    /// Report the node table only: no document, nothing written.
    pub preview: bool,
    /// The package the clips are saved to; `None` keeps them as session
    /// documents (played on the Model screen, not built).
    pub package: Option<&'a str>,
}

/// One clip a port made.
#[derive(Clone, Debug, PartialEq)]
pub struct Ported {
    pub source: String,
    pub name: String,
    pub doc: Option<u64>,
    /// The target already had a clip of the name: the save replaces it.
    pub replaces: bool,
    /// The saved item's source path in the package, when saved.
    pub saved: Option<String>,
    pub item: Option<usize>,
}

pub struct Port {
    /// The node table of the first clip (every clip of one source graph
    /// maps alike).
    pub transfer: super::Transfer,
    pub clips: Vec<Ported>,
    pub notes: Vec<String>,
}

/// The placement an added clip takes from its name:
/// `mode:class:weapon_type:action`, `mode:class:action` (type `any`),
/// `mode:action` (class and type `any`), or `action` alone (all `any`).
pub fn placement_of(name: &str) -> (String, String, String, String) {
    let parts: Vec<&str> = name.split(':').collect();
    let s = |x: &str| x.to_owned();
    match parts.as_slice() {
        [mode, class, kind, action] => (s(mode), s(class), s(kind), s(action)),
        [mode, class, action] => (s(mode), s(class), s("any"), s(action)),
        [mode, action] => (s(mode), s("any"), s("any"), s(action)),
        _ => (s("any"), s("any"), s("any"), s(name)),
    }
}

fn refusal(e: CopyRefusal) -> AnimError {
    match e {
        CopyRefusal::Params(m) | CopyRefusal::Refused(m) => AnimError::Refused(m),
        CopyRefusal::Failed(m) => AnimError::Failed(m),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Ports `req.animations` from one graph onto another
    /// (`anim.port`; the Model screen's Bring clips). Every clip goes through
    /// [`App::anim_duplicate`], [`App::anim_retarget`] and, with a
    /// package, [`App::anim_save`]. A clip that fails stops the port with
    /// its name; the clips before it stay made.
    pub fn anim_port(&mut self, req: PortRequest<'_>) -> Result<Port, AnimError> {
        if req.animations.is_empty() {
            return Err(AnimError::Refused("name at least one animation to port".to_owned()));
        }
        let source = self.anim_info(req.from)?;
        // The source clips' own documents (the Clip screen's, with any
        // session edits) are what is retargeted; opening them adds no row to
        // the source graph's documents. They are opened while their graph is
        // the one loaded, so a page that waits for bytes of either graph
        // makes nothing before both are here.
        let mut opened = Vec::new();
        for want in req.animations.iter().take(if req.preview { 1 } else { usize::MAX }) {
            let index = source
                .animations
                .iter()
                .position(|a| &a.name == want)
                .ok_or_else(|| AnimError::Refused(format!("the source graph has no animation {want:?}")))?;
            opened.push(self.anim_open(req.from, index)?);
        }
        let target = self.anim_info(req.to)?;
        let pick = |users: &[super::ModelUser], named: Option<&str>| -> Option<String> {
            named.map(str::to_owned).or_else(|| users.first().map(|u| u.name.clone()))
        };
        let from_model = pick(&source.users, req.from_model);
        let to_model = pick(&target.users, req.to_model);
        let mut notes = Vec::new();
        if source.users.len() > 1 && req.from_model.is_none() {
            notes.push(format!("{} models use the source graph: its rest pose is {}'s", source.users.len(), from_model.as_deref().unwrap_or("?")));
        }
        if target.users.len() > 1 && req.to_model.is_none() {
            notes.push(format!("{} models use the target graph: its rest pose is {}'s", target.users.len(), to_model.as_deref().unwrap_or("?")));
        }
        if req.package.is_some() && !req.preview {
            let graph = self.anim.loaded.as_ref().map(|l| &l.graph);
            if graph.is_some_and(|g| g.parent.id != TagId::NULL || !g.inheritance.is_empty()) {
                return Err(AnimError::Refused(
                    "the target graph inherits from a parent graph: the package builder writes no clip into it".to_owned(),
                ));
            }
        }
        let mut first: Option<super::Transfer> = None;
        let mut clips = Vec::new();
        for (want, source_doc) in req.animations.iter().zip(opened) {
            let name = req
                .labels
                .iter()
                .find(|(from, _)| from == want)
                .map_or_else(|| want.clone(), |(_, to)| to.clone());
            if name.trim().is_empty() {
                return Err(AnimError::Refused(format!("{want}: the new name is empty")));
            }
            let options = RetargetOptions {
                mapping: req.mapping,
                name: Some(&name),
                from_model: from_model.as_deref(),
                to_model: to_model.as_deref(),
                preview: req.preview,
            };
            let transfer = self.anim_retarget(source_doc, req.to, options)?;
            if req.preview {
                first.get_or_insert(transfer);
                clips.push(Ported {
                    source: want.clone(),
                    replaces: target.animations.iter().any(|a| a.name == name),
                    name,
                    doc: None,
                    saved: None,
                    item: None,
                });
                break;
            }
            let doc = transfer.doc.expect("a retarget that is not a preview opens a document");
            let replaced = target.animations.iter().position(|a| a.name == name);
            if replaced.is_none() {
                let (mode, class, weapon_type, action) = placement_of(&name);
                self.clip_plays(doc, DraftPlacement { mode, class, weapon_type, action });
            }
            let (saved, item) = match req.package {
                None => {
                    if replaced.is_some() {
                        notes.push(format!(
                            "the target has {name:?}: a port saved to a package replaces it"
                        ));
                    }
                    (None, None)
                }
                Some(package) => {
                    // Only a saved port stands for the target's clip: an
                    // unsaved one stays a document the player lists.
                    if let Some(at) = replaced {
                        self.anim_doc_replaces(doc, at)?;
                    }
                    let plays = replaced.is_none().then(|| self.clip_placement(doc));
                    let placement = plays.as_ref().map(DraftPlacement::as_placement).unwrap_or_default();
                    let saved = self.anim_save(doc, package, placement).map_err(refusal)?;
                    (Some(saved.source), Some(saved.item))
                }
            };
            notes.extend(transfer.notes.iter().cloned());
            first.get_or_insert(transfer);
            clips.push(Ported {
                source: want.clone(),
                name,
                doc: Some(doc),
                replaces: replaced.is_some(),
                saved,
                item,
            });
        }
        let transfer = first.expect("at least one animation");
        if req.preview && req.animations.len() > 1 {
            notes.push(format!(
                "the node table is the first clip's; {} more would map alike",
                req.animations.len() - 1
            ));
        }
        notes.dedup();
        Ok(Port {
            transfer,
            clips,
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::placement_of;

    #[test]
    fn a_name_spells_its_placement() {
        let s = |a: &str, b: &str, c: &str, d: &str| (a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned());
        assert_eq!(placement_of("combat:rifle:any:idle"), s("combat", "rifle", "any", "idle"));
        assert_eq!(placement_of("turret_g:any:acc_front_back"), s("turret_g", "any", "any", "acc_front_back"));
        assert_eq!(placement_of("combat:idle"), s("combat", "any", "any", "idle"));
        assert_eq!(placement_of("wave"), s("any", "any", "any", "wave"));
    }
}
