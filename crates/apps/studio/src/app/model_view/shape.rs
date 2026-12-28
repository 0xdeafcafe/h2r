//! A part's shape while it is worked on (docs/apps/studio/design/model.md,
//! "Shape"): the copies of it that are drawn from further and further away,
//! one of them shown up close, and the Model screen kept with the mesh that
//! is in edit mode (`App::sync_shape`).

use geometry_edit::mesh_edit::Mesh;
use geometry_edit::{Target as MeshTarget, TargetKind};
use map::TagId;
use scenario_edit::native_view::preview::SectionEdit;

use crate::app::disc::DiscAction;
use crate::app::{Action, App, Doc, tag_api};

/// The sections a version is drawn from, by the tag's fields, nearest first.
const BY_DISTANCE: [&str; 6] = ["lod5_section", "lod4_section", "lod3_section", "lod2_section", "lod1_section", "lod0_section"];

/// One version of a part, and the sections that draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Copies {
    pub part: String,
    pub version: String,
    /// Nearest first, each once. None for a version that draws nothing.
    pub sections: Vec<usize>,
}

/// A mesh of a render model that was edited, for the list of changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShapeChange {
    pub mode: TagId,
    pub section: usize,
    /// The part and the version of it that the mesh draws.
    pub part: String,
    /// What was done, in order; the same thing again is said once.
    pub did: Vec<&'static str>,
}

/// What the Model screen has of the mesh in edit mode.
#[derive(Debug, Default)]
pub(crate) struct Shaping {
    /// The mesh it works on, and whether it said so since the last frame.
    on: Option<MeshTarget>,
    drawn: bool,
    /// The plain keys are its own.
    keys: bool,
    /// The mesh edit mode was on last frame.
    seen: Option<MeshTarget>,
    /// The mesh edit mode was put on from somewhere else, for the screen to
    /// go to.
    asked: Option<MeshTarget>,
}

/// `mesh` drawn in place of section `near`: a copy that is seen from further
/// away, up close. The model is at rest then, so all of it can follow one
/// bone and stay where it is.
pub(super) fn laid(near: usize, mesh: &Mesh) -> SectionEdit {
    let e = mesh.export();
    SectionEdit {
        section: near,
        uvs: e.corners.iter().map(|c| c.uv).collect(),
        normals: e.corners.iter().map(|c| c.normal).collect(),
        skins: vec![Some(([0; 4], [255, 0, 0, 0])); e.positions.len()],
        node_map: None,
        positions: e.positions,
        // Its parts are its own, not the near one's.
        groups: vec![u16::MAX; e.triangles.len()],
        triangles: e.triangles,
        materials: e.materials,
    }
}

/// The copies in `mode`, a render model as `tag_api::read_tag` gives it.
fn copies_of(mode: &serde_json::Value) -> Vec<Copies> {
    let none = Vec::new();
    let rows = |v: &serde_json::Value| v.as_array().unwrap_or(&none).clone();
    let name = |v: &serde_json::Value, kind: &str, i: usize| match v["name"].as_str() {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => format!("{kind} {i}"),
    };
    let mut out = Vec::new();
    for (r, region) in rows(&mode["fields"]["regions"]).iter().enumerate() {
        for (p, version) in rows(&region["permutations"]).iter().enumerate() {
            let mut sections = Vec::new();
            for field in BY_DISTANCE {
                if let Some(s) = version[field].as_i64().and_then(|s| usize::try_from(s).ok())
                    && !sections.contains(&s)
                {
                    sections.push(s);
                }
            }
            out.push(Copies { part: name(region, "region", r), version: name(version, "permutation", p), sections });
        }
    }
    out
}

/// The version section `section` is of, and which copy of it that is. A
/// section two versions share is the first one's.
pub(crate) fn copy_of(copies: &[Copies], section: usize) -> Option<(&Copies, usize)> {
    copies.iter().find_map(|c| Some((c, c.sections.iter().position(|s| *s == section)?)))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The versions of render model `mode`'s parts and what draws them.
    pub(crate) fn model_copies(&self, mode: TagId) -> Result<Vec<Copies>, String> {
        Ok(copies_of(&tag_api::read_tag(self.shown_tags(), mode)?))
    }

    /// The Model screen works on `t` this frame; `keys` while the pointer is
    /// over its picture, when the plain keys are its own.
    pub(crate) fn shape_in_hand(&mut self, t: MeshTarget, keys: bool) {
        let s = &mut self.model_view.shaping;
        (s.on, s.drawn, s.keys) = (Some(t), true, keys);
    }

    /// Mesh `t` is opened: the screen comes to it when it was not the screen
    /// that opened it, though it was open before.
    pub(crate) fn shape_opened(&mut self, t: MeshTarget) {
        let s = &mut self.model_view.shaping;
        if s.on != Some(t) {
            s.seen = None;
        }
    }

    /// The plain keys are the Model screen's.
    pub(crate) fn shape_has_keys(&self) -> bool {
        self.model_view.shaping.keys
    }

    /// The mesh of render model `mode` that edit mode was put on from
    /// somewhere else, once.
    pub(crate) fn shape_asked(&mut self, mode: TagId) -> Option<MeshTarget> {
        self.model_view.shaping.asked.take_if(|t| t.tag == mode)
    }

    /// What brings tag `id` to the front: its own tab, or, while another map
    /// of the disc is looked at, its place in that. (`NavAction::Go` alone
    /// moves within the tag in front.)
    pub(crate) fn brings(&self, id: TagId) -> Action {
        match self.browsing() {
            Some(map) => Action::Disc(DiscAction::Open { map: map.to_owned(), tag: id, field: None }),
            None => Action::OpenDoc(Doc::Tag(id)),
        }
    }

    /// The shape of what `tag` draws was edited since the level was opened: a
    /// render model, a model or a thing that has it.
    #[cfg(feature = "native")]
    pub(crate) fn shape_edited(&self, tag: TagId) -> bool {
        !self.shape_changes(Some(tag)).is_empty()
    }

    /// What was done to each mesh since the level was opened: of what `tag`
    /// draws, or of every one. Its bytes are made at the save, so no field of
    /// the tag says it.
    pub(crate) fn shape_changes(&self, tag: Option<TagId>) -> Vec<ShapeChange> {
        let session = &self.modeling.session;
        let mut out = Vec::new();
        for t in session.open_targets().iter().filter(|t| t.kind == TargetKind::ModeSection) {
            let mut did: Vec<&'static str> = session.ops(*t).iter().filter(|op| !op.only_selects()).map(|op| op.does()).collect();
            did.dedup();
            if !did.is_empty() {
                out.push(ShapeChange { mode: t.tag, section: t.index as usize, part: String::new(), did });
            }
        }
        if let Some(tag) = tag.filter(|tag| out.iter().any(|c| c.mode != *tag)) {
            let doc = self.shown_tags();
            let drawn = self.model_of(tag).and_then(|hlmt| super::blank::reference(doc, hlmt, "render_model")).flatten();
            out.retain(|c| c.mode == tag || Some(c.mode) == drawn);
        }
        for c in &mut out {
            let copies = self.model_copies(c.mode).unwrap_or_default();
            c.part = match copy_of(&copies, c.section) {
                Some((of, 0)) => format!("{}, {}", of.part, of.version),
                Some((of, n)) => format!("{}, {}, from further away {n}", of.part, of.version),
                None => format!("Mesh {}", c.section),
            };
        }
        out
    }

    /// Keeps the Model screen with edit mode, before each frame: a mesh it
    /// did not put there itself brings the model forward on Shape, and edit
    /// mode ends when the screen no longer shows its mesh. The edits stay.
    pub(crate) fn sync_shape(&mut self) -> Option<Action> {
        let active = self.modeling.session.active.filter(|t| t.kind == TargetKind::ModeSection);
        let s = &mut self.model_view.shaping;
        if !std::mem::take(&mut s.drawn) {
            s.keys = false;
            if let Some(t) = s.on.take()
                && active == Some(t)
            {
                s.seen = None;
                self.modeling.session.close(t);
                return None;
            }
        }
        if s.seen == active {
            return None;
        }
        s.seen = active;
        let t = active.filter(|t| s.on != Some(*t))?;
        s.asked = Some(t);
        // The thing in front, or the one last looked at, when it is drawn by
        // this one.
        let front = self.front_tag_doc().filter(|&tag| self.model_setup(tag).is_ok_and(|m| m.target.mode == t.tag));
        // An object opens on its form, so one that has to be opened is its
        // model.
        let last = self.model_view.source.as_ref().filter(|m| m.target.mode == t.tag);
        let here = front.or_else(|| last.map(|m| m.target.hlmt.unwrap_or(m.target.tag)));
        let tag = here.unwrap_or(t.tag);
        self.model_view.state_for(tag).shape = true;
        if front.is_some() {
            self.show_model_tab(tag);
        }
        Some(self.brings(tag))
    }

    /// Turns the tab of `tag`, which is in front, to its Model page: an
    /// object opens on its form.
    #[cfg(feature = "native")]
    pub(crate) fn show_model_tab(&mut self, tag: TagId) {
        let kind = self.tag_address(tag).as_ref().and_then(crate::app::frame::kind_tab_of);
        if let Some(kind) = kind.filter(|k| k.rich == Some(crate::fields::model_view::ID))
            && let Err(why) = self.show_tag_tab(tag, kind.id, None)
        {
            self.error(why);
        }
    }

    /// The browser shows a model on the page of its tag.
    #[cfg(not(feature = "native"))]
    pub(crate) fn show_model_tab(&mut self, _tag: TagId) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::fixtures;
    use serde_json::json;

    fn mode() -> serde_json::Value {
        let near_and_far = json!({ "name": "base", "lod5_section": 4, "lod4_section": 4, "lod3_section": 2, "lod2_section": 2, "lod1_section": 7, "lod0_section": -1 });
        let gone = json!({ "name": "", "lod5_section": -1, "lod4_section": -1, "lod3_section": -1, "lod2_section": -1, "lod1_section": -1, "lod0_section": -1 });
        json!({ "fields": { "regions": [{ "name": "hull", "permutations": [near_and_far, gone] }] } })
    }

    #[test]
    fn a_versions_copies_go_from_near_to_far_each_once() {
        let copies = copies_of(&mode());
        assert_eq!(copies.len(), 2);
        assert_eq!((copies[0].part.as_str(), copies[0].version.as_str()), ("hull", "base"));
        assert_eq!(copies[0].sections, [4, 2, 7]);
        assert_eq!(copies[1].version, "permutation 1");
        assert!(copies[1].sections.is_empty(), "it draws nothing");
        assert_eq!(copy_of(&copies, 2).map(|(c, n)| (c.version.as_str(), n)), Some(("base", 1)));
        assert_eq!(copy_of(&copies, 3), None);
    }

    #[test]
    fn a_far_copy_is_laid_where_the_near_one_is() {
        let mesh = fixtures::cube(1.0);
        let edit = laid(4, &mesh);
        assert_eq!(edit.section, 4);
        assert_eq!(edit.triangles.len(), 12);
        assert_eq!(edit.groups.len(), edit.triangles.len());
        assert!(edit.skins.len() == edit.positions.len() && edit.skins.iter().all(Option::is_some));
    }
}
