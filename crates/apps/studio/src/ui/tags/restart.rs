//! View state keyed by the map and tag address. Loading a record does not
//! install any input focus or a tag datum from a previous document.

use std::collections::{BTreeMap, BTreeSet};

use scenario_edit::geometry::Camera;
use serde::{Deserialize, Serialize};

use super::TagsUi;
use crate::App;
use crate::app::tag_doc::{TagDoc, TagEntry};
use crate::app::tag_view::{FindMode, FindScope, TagViews};
use crate::app::{model_view::Orbit, tag_api};
use crate::fields::{Compare, Selected, ViewSettings};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::ui) struct Kept {
    tags: BTreeMap<String, Record>,
    previews: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
}

#[derive(Default)]
pub(super) struct Restart {
    current: Option<(String, map::TagId)>,
    kept: Kept,
    preview_current: BTreeMap<&'static str, String>,
    pending: BTreeSet<String>,
    restore_selection: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Record {
    scroll: f32,
    found_width: Option<f32>,
    search: String,
    changed: bool,
    compare: String,
    tab: String,
    own_first: bool,
    outline_open: BTreeSet<String>,
    values: bool,
    references: bool,
    element_scope: bool,
    search_hidden: bool,
    folds: Vec<(Field, bool)>,
    selected: Option<Field>,
    model: Option<OrbitRecord>,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub(in crate::ui) struct OrbitRecord {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    on: Option<([f32; 3], [f32; 3])>,
    moved: [f32; 3],
    /// The view as it was moved by hand.
    #[serde(default)]
    held: Option<HeldRecord>,
    #[serde(default)]
    distance: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
struct HeldRecord {
    target: [f32; 3],
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_y: f32,
}

impl From<Camera> for HeldRecord {
    fn from(c: Camera) -> Self {
        Self { target: c.target, yaw: c.yaw, pitch: c.pitch, distance: c.distance, fov_y: c.fov_y }
    }
}

impl HeldRecord {
    fn camera(self) -> Option<Camera> {
        let whole = self.target.iter().all(|v| v.is_finite()) && self.yaw.is_finite() && self.pitch.is_finite();
        let far = self.distance.is_finite() && self.distance > 0.0 && self.fov_y > 0.0 && self.fov_y < std::f32::consts::PI;
        (whole && far).then(|| Camera {
            target: self.target,
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            fov_y: self.fov_y,
            ..Camera::default()
        })
    }
}

impl From<Orbit> for OrbitRecord {
    fn from(orbit: Orbit) -> Self {
        Self {
            yaw: orbit.yaw,
            pitch: orbit.pitch,
            zoom: orbit.zoom,
            on: orbit.on,
            moved: orbit.moved,
            held: orbit.held.map(Into::into),
            distance: None,
        }
    }
}

impl OrbitRecord {
    pub(in crate::ui) fn orbit(self) -> Option<Orbit> {
        (self.yaw.is_finite()
            && (-1.5..=1.5).contains(&self.pitch)
            && (0.05..=20.0).contains(&self.zoom)
            && self.moved.iter().all(|v| v.is_finite())
            && self.on.is_none_or(|(lo, hi)| {
                lo.into_iter()
                    .zip(hi)
                    .all(|(l, h)| l.is_finite() && h.is_finite() && l <= h)
            }))
        .then_some(Orbit {
            yaw: self.yaw,
            pitch: self.pitch,
            zoom: self.zoom,
            on: self.on,
            moved: self.moved,
            held: self.held.and_then(HeldRecord::camera),
        })
    }
}

/// A root field is a name in its schema. A nested field also needs the
/// loaded element's origin and its source fingerprint to distinguish two
/// elements at the same slot if the file changed on disk.
#[derive(Clone, Deserialize, Serialize)]
struct Field {
    path: String,
    element: Option<(u32, u64)>,
}

impl Field {
    fn fingerprint(doc: &TagDoc, tag: map::TagId, at: u32, len: u32) -> Option<u64> {
        let bytes = doc.read_origin(tag, at, 0, len).ok()??;
        Some(bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        }))
    }

    fn keep(doc: &TagDoc, tag: map::TagId, path: &str) -> Option<Self> {
        let element = if path.contains('[') {
            let (at, layout, _) = tag_api::resolve(doc, tag, path).ok()?;
            Some((
                doc.element_origin(tag, at).ok()?,
                Self::fingerprint(doc, tag, at, layout.size)?,
            ))
        } else {
            None
        };
        Some(Self {
            path: path.to_owned(),
            element,
        })
    }

    fn resolve(&self, doc: &TagDoc, tag: map::TagId) -> Option<Selected> {
        let origin = self.element.map(|(origin, _)| origin);
        let path = crate::fields::refound_path(doc, tag, &self.path, origin)?;
        let (at, layout, f) = tag_api::resolve(doc, tag, &path).ok()?;
        if let Some((_, fingerprint)) = self.element
            && Self::fingerprint(doc, tag, at, layout.size) != Some(fingerprint)
        {
            return None;
        }
        let prefix = path
            .rfind('.')
            .map_or_else(String::new, |dot| path[..=dot].to_owned());
        Some(Selected {
            tag,
            at,
            address: at.checked_add(f.offset)?,
            layout,
            prefix,
            path,
            shape: doc.shape_rev(),
            origin: doc.element_origin(tag, at).ok(),
        })
    }
}

fn key(app: &App, address: &str) -> String {
    #[cfg(feature = "native")]
    let source = app.source().map(|s| s.path());
    #[cfg(not(feature = "native"))]
    let source = None::<&std::path::Path>;
    serde_json::to_string(&(source, app.shown_map_name(), address)).unwrap_or_default()
}

impl TagsUi {
    pub(in crate::ui) fn restart_snapshot(&self, app: &App) -> Kept {
        let mut kept = self.restart.kept.clone();
        if let Some((key, view)) = self.current_restart(app) {
            kept.tags.insert(key, view);
        }
        kept
    }

    pub(in crate::ui) fn restore_restart(&mut self, kept: Kept) {
        let mut kept = kept;
        kept.tags = kept.tags.into_iter().take(TagViews::KEEP).collect();
        let pending = kept.tags.keys().cloned().collect();
        self.restart = Restart {
            kept,
            pending,
            restore_selection: true,
            ..Restart::default()
        };
    }

    pub(in crate::ui) fn cancel_restart_focus(&mut self) {
        self.restart.restore_selection = false;
    }

    pub(in crate::ui) fn restart_selection_allowed(&self) -> bool {
        self.restart.restore_selection
    }

    /// The last frame's state is recorded before its commands can open
    /// another map or tag. No GPU state or search results are copied.
    pub(in crate::ui) fn remember_restart(&mut self, app: &App) {
        if let Some((key, view)) = self.current_restart(app) {
            if self.restart.kept.tags.len() >= TagViews::KEEP
                && !self.restart.kept.tags.contains_key(&key)
                && let Some(gone) = self.restart.kept.tags.keys().next().cloned()
            {
                self.restart.kept.tags.remove(&gone);
                self.restart.pending.remove(&gone);
            }
            self.restart.kept.tags.insert(key, view);
        }
    }

    fn current_restart(&self, app: &App) -> Option<(String, Record)> {
        let view = &app.tag_views.live;
        let (key, tag) = self.restart.current.as_ref()?;
        let tag = *tag;
        if view.address.is_empty()
            || *key != self::key(app, &view.address)
            || self.restart.pending.contains(key)
        {
            return None;
        }
        let doc = app.shown_tags();
        let entry = doc.tag(tag)?;
        let actual =
            crate::app::graph::Address::tag(&::tags::repo::TagKey::new(entry.group, &entry.name));
        if actual.to_string() != view.address {
            return None;
        }
        let settings = &app.tag_fields;
        let selected = self.panel.selected.as_ref().filter(|s| s.tag == tag);
        let model = &app.model_view.state;
        let kept = Record {
            scroll: view.scroll.form,
            found_width: view.widths.found,
            search: settings.search.clone(),
            changed: settings.changed,
            compare: settings.compare.id().to_owned(),
            tab: settings.tab.clone(),
            own_first: view.own_first,
            outline_open: view.outline_open.clone(),
            values: view.find.mode == FindMode::Values,
            references: view.find.mode == FindMode::Refs,
            element_scope: view.find.scope == FindScope::Element,
            search_hidden: view.find.hidden,
            folds: settings
                .form
                .restart_folds(tag)
                .filter_map(|(path, open)| Some((Field::keep(doc, tag, path)?, open)))
                .collect(),
            selected: selected.and_then(|selected| Field::keep(doc, tag, &selected.path)),
            model: if model.tag == Some(tag) {
                Some(model.orbit.into())
            } else {
                self.restart
                    .kept
                    .tags
                    .get(key)
                    .and_then(|r| r.model.clone())
            },
        };
        Some((key.clone(), kept))
    }

    /// Called once the tag's page has a document to draw.
    pub(super) fn restore_tag(&mut self, app: &mut App, tag: &TagEntry, address: &str) {
        let key = key(app, address);
        if self
            .restart
            .current
            .as_ref()
            .is_some_and(|(current, _)| *current == key)
        {
            return;
        }
        self.restart.current = Some((key.clone(), tag.id));
        let Some(record) = self.restart.kept.tags.get(&key).cloned() else {
            return;
        };
        let orbit = record.model.clone().and_then(OrbitRecord::orbit);
        if let Some(orbit) = orbit {
            app.model_view.state_for(tag.id).orbit = orbit;
        }
        if !self.restart.pending.remove(&key) {
            return;
        }

        let mut settings = ViewSettings {
            search: record.search,
            changed: record.changed,
            compare: Compare::of_id(&record.compare).unwrap_or_default(),
            tab: record.tab,
            ..ViewSettings::default()
        };
        let doc = app.shown_tags();
        let mut lost = 0;
        for (field, open) in record.folds {
            if let Some(at) = field.resolve(doc, tag.id) {
                settings.form.set_open(tag.id, &at.path, open);
            } else {
                lost += 1;
            }
        }
        if self.restart.restore_selection
            && let Some(field) = record.selected
        {
            if let Some(selected) = field.resolve(doc, tag.id) {
                self.panel.bytes = Some(crate::fields::Element {
                    tag: tag.id,
                    at: selected.at,
                    layout: selected.layout.clone(),
                });
                self.panel.selected = Some(selected);
            } else {
                lost += 1;
            }
        }
        let view = &mut app.tag_views.live;
        view.scroll.form = if record.scroll.is_finite() {
            record.scroll.max(0.0)
        } else {
            0.0
        };
        view.widths.found = record.found_width.filter(|w| w.is_finite() && *w > 0.0);
        view.outline_open = record.outline_open;
        view.own_first = record.own_first;
        view.find.mode = match (record.values, record.references) {
            (_, true) => FindMode::Refs,
            (true, _) => FindMode::Values,
            _ => FindMode::Names,
        };
        view.find.scope = if record.element_scope {
            FindScope::Element
        } else {
            FindScope::Tag
        };
        view.find.hidden = record.search_hidden;
        view.find.last_query.clone_from(&settings.search);
        app.tag_fields.put_view(settings);
        self.panel.reread_settings(app);
        self.restore = super::RESTORE_FRAMES;
        if lost > 0 {
            app.info(format!(
                "Restart: {address} dropped {lost} fields or folds that no longer fit."
            ));
        }
        if record.model.is_some() && orbit.is_none() {
            app.info(format!(
                "Restart: {address} dropped an invalid model camera."
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_model_orbit_round_trips() {
        let orbit = Orbit {
            yaw: 2.0,
            pitch: -0.75,
            zoom: 2.5,
            on: Some(([-4.0, -2.0, -1.0], [4.0, 6.0, 1.0])),
            moved: [0.8, 1.4, -0.3],
            held: Some(Camera { target: [1.0, 2.0, 3.0], distance: 7.5, ..Camera::default() }),
        };
        let record = Record {
            model: Some(orbit.into()),
            ..Record::default()
        };
        let restored: Record =
            serde_json::from_slice(&serde_json::to_vec(&record).unwrap()).unwrap();
        assert_eq!(restored.model.unwrap().orbit(), Some(orbit));
    }
}

impl TagsUi {
    /// A preview has its own typed record and looks it up only when it
    /// opens that document. It never routes through the shell's front page.
    pub(in crate::ui) fn open_preview<T: serde::de::DeserializeOwned>(
        &mut self,
        app: &mut App,
        kind: &'static str,
        identity: &str,
    ) -> Option<T> {
        let key = key(app, identity);
        if self.restart.preview_current.get(kind) == Some(&key) {
            return None;
        }
        self.restart.preview_current.insert(kind, key.clone());
        let value = self.restart.kept.previews.get(kind)?.get(&key)?.clone();
        match serde_json::from_value(value) {
            Ok(restored) => Some(restored),
            Err(why) => {
                self.restart.kept.previews.get_mut(kind)?.remove(&key);
                app.info(format!(
                    "Restart: {kind} preview for {identity} was dropped ({why})."
                ));
                None
            }
        }
    }

    pub(in crate::ui) fn keep_preview(&mut self, kind: &'static str, view: &impl Serialize) {
        let Some(key) = self.restart.preview_current.get(kind) else {
            return;
        };
        let Ok(value) = serde_json::to_value(view) else {
            return;
        };
        let previews = self
            .restart
            .kept
            .previews
            .entry(kind.to_owned())
            .or_default();
        if previews.len() >= TagViews::KEEP
            && !previews.contains_key(key)
            && let Some(gone) = previews.keys().next().cloned()
        {
            previews.remove(&gone);
        }
        previews.insert(key.clone(), value);
    }
}

impl From<crate::app::pose::View> for OrbitRecord {
    fn from(view: crate::app::pose::View) -> Self {
        Self {
            yaw: view.yaw,
            pitch: view.pitch,
            zoom: view.zoom,
            on: view.bounds,
            moved: view.pan,
            held: None,
            distance: view.distance,
        }
    }
}

impl OrbitRecord {
    pub(in crate::ui) fn pose(self) -> Option<crate::app::pose::View> {
        let distance = self.distance.filter(|d| d.is_finite() && *d > 0.0);
        let o = self.orbit()?;
        Some(crate::app::pose::View {
            yaw: o.yaw,
            pitch: o.pitch,
            zoom: o.zoom,
            bounds: o.on,
            pan: o.moved,
            distance,
        })
    }
}
