//! The clips a page keeps in the visitor's packages. The game's build puts
//! them in their graphs, and a page builds nothing: the clips its packages
//! have of a graph are opened as its documents the first time the graph is
//! shown, and Save writes back what is changed of them.

use std::collections::{HashMap, HashSet};

use anim_edit::{ClipKind, Operation, Source};
use content::package::{Kind, MapScope, Maps};
use map::TagId;

use super::rig::SavedMark;
use super::{AnimSummary, AnimationDocument, App, GraphKey};
use crate::app::anim::DraftPlacement;
use crate::app::into_package::CopyRefusal;
use crate::app::package_set::read_set;

/// What is read of the packages, and when each new clip in them plays.
#[derive(Default)]
pub(crate) struct Kept {
    read: HashSet<GraphKey>,
    plays: HashMap<u64, DraftPlacement>,
}

fn kind_name(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::Base => "base",
        ClipKind::Overlay => "overlay",
        ClipKind::Replacement => "replacement",
    }
}

impl App {
    /// Open the clips the packages have of graph `tag`, once. The graph is
    /// the one loaded.
    pub(crate) fn clips_come_back(&mut self, tag: TagId) {
        let place = self.anim_graph_place(tag);
        let named = self.tags.tag(tag).map(|t| t.name.clone()).zip(self.shown_map_name().map(str::to_owned));
        let Some((graph, map)) = named else { return };
        if !self.anim.kept.read.insert(place) {
            return;
        }
        let class = self.map_class(&map);
        let here = |maps: &Maps| match maps {
            Maps::Scope(MapScope::All) => true,
            Maps::Scope(scope) => class.is_none_or(|c| c == *scope),
            Maps::Names(names) => names.iter().any(|n| n.eq_ignore_ascii_case(&map)),
        };
        for entry in &read_set(&self.data_root()).on {
            let package = entry.loaded.package.name();
            let ours = |item: &&content::package::Item| {
                item.kind == Kind::Animation && item.tag.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(&graph)) && here(&item.maps)
            };
            for source in entry.loaded.package.manifest.items.iter().filter(ours).filter_map(|item| item.source.as_deref()) {
                let read = entry.loaded.files.get(source).ok_or("its file is gone".to_owned()).and_then(|bytes| Source::parse(bytes));
                if let Err(why) = read.and_then(|read| self.clip_comes_back(tag, package, source, &read)) {
                    self.error(format!("{source} in {}: {why}", self.package_name(package)));
                }
            }
        }
    }

    fn clip_comes_back(&mut self, tag: TagId, package: &str, source: &str, read: &Source) -> Result<(), String> {
        let clip = read.doc()?;
        let graph = self.anim_graph_place(tag);
        let loaded = self.anim.loaded.as_ref().filter(|l| l.key.clone().place() == graph).ok_or("its graph is not read")?;
        if clip.nodes() != loaded.skeleton() {
            return Err("the bones of its graph are others by now".to_owned());
        }
        let summary = |index, name: &str, kind| AnimSummary {
            index,
            name: name.to_owned(),
            kind,
            frames: clip.frames(),
            codecs: [None, None],
            aim_grid: false,
            error: None,
        };
        let (retail, summary, plays) = match &read.operation {
            Operation::Replace { animation } => {
                let index = loaded.animation_names.iter().position(|n| n == animation).ok_or_else(|| format!("the graph has no clip {animation}"))?;
                if self.anim.retail_doc(&graph, index).is_some() {
                    return Ok(());
                }
                (Some(index), summary(index, animation, loaded.summary(index).kind), None)
            }
            Operation::Add { mode, class, weapon_type, action, kind } => {
                let plays = DraftPlacement { mode: mode.clone(), class: class.clone(), weapon_type: weapon_type.clone(), action: action.clone() };
                (None, summary(0, clip.name(), kind_name(*kind)), Some(plays))
            }
        };
        let revision = clip.revision();
        let doc = self.anim_add(AnimationDocument { graph, summary, retail_index: retail, clip });
        self.anim.saved.insert(doc, SavedMark { package: package.to_owned(), source: source.to_owned(), revision });
        if let Some(plays) = plays {
            self.clip_plays(doc, plays);
            self.clip_plays_kept(doc);
        }
        Ok(())
    }

    /// When the new clip `doc` plays is in its package.
    pub(super) fn clip_plays_kept(&mut self, doc: u64) {
        if self.anim_doc_clip(doc).is_ok_and(|clip| clip.is_none()) {
            self.anim.kept.plays.insert(doc, self.clip_placement(doc));
        }
    }

    /// The clips with changes no package has, with their graphs.
    pub(crate) fn clips_unsaved(&self) -> Vec<(u64, TagId)> {
        let here = |doc: u64| Some((doc, self.anim_doc_tag(doc).ok()?));
        let mut docs: Vec<u64> = self.unsaved_animation_docs().into_iter().map(|(doc, ..)| doc).collect();
        // When a new clip plays is no key of it.
        docs.extend(self.anim.kept.plays.iter().filter(|(doc, was)| self.clip_placement(**doc) != **was).map(|(doc, _)| *doc));
        docs.sort_unstable();
        docs.dedup();
        docs.into_iter().filter_map(here).collect()
    }

    /// Save them into `package`: what did not save, with why.
    pub(crate) fn save_clips(&mut self, package: &str) -> Vec<String> {
        let mut left = Vec::new();
        for (doc, _) in self.clips_unsaved() {
            let name = self.anim_doc_info(doc).map(|info| info.name.clone()).unwrap_or_default();
            let plays = self.anim_doc_clip(doc).is_ok_and(|clip| clip.is_none()).then(|| self.clip_placement(doc));
            let placement = plays.as_ref().map(DraftPlacement::as_placement).unwrap_or_default();
            if plays.as_ref().is_some_and(|p| p.action.trim().is_empty()) {
                left.push(format!("The clip {name} is not saved: say when it plays first"));
                continue;
            }
            match self.anim_save(doc, package, placement) {
                Ok(_) => self.info(format!("Saved the clip {name} in {}", self.package_name(package))),
                Err(CopyRefusal::Params(why) | CopyRefusal::Refused(why) | CopyRefusal::Failed(why)) => {
                    left.push(format!("The clip {name} is not saved: {why}"));
                }
            }
        }
        left
    }
}
