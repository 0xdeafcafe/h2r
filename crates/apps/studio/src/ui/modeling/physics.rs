use dear_imgui_rs::Ui;
use map::TagId;
use tags::collision::{PHMO, PhysicsModel, ShapeType, shape_edit::ShapeEdit};

use crate::App;
use crate::theme::{self, Paint, ValueBar};
use crate::app::{Action, TagAction};
use crate::ui::controls::{self, Thumb};

type Revision = (u64, u64);

fn matches_path(path: &str, query: &str) -> bool {
    let path = path.to_ascii_lowercase();
    query.split_whitespace().all(|part| path.contains(&part.to_ascii_lowercase()))
}

type Field = (TagId, ShapeType, usize, usize);

/// Only fields with a pending change occupy a slot. The original value
/// distinguishes an unrelated tag write from a change to this field.
#[derive(Default)]
struct Drafts(Vec<(Field, ShapeEdit, ShapeEdit)>);

impl Drafts {
    fn read(&mut self, key: Field, source: &ShapeEdit) -> (ShapeEdit, bool) {
        self.0.retain(|(k, _, value)| *k != key || value != source);
        match self.0.iter().find(|(k, _, _)| *k == key) {
            Some((_, original, value)) => (value.clone(), original != source),
            None => (source.clone(), false),
        }
    }

    fn update(&mut self, key: Field, source: &ShapeEdit, value: ShapeEdit) {
        if &value == source {
            self.0.retain(|(k, _, _)| *k != key);
        } else if let Some((_, _, old)) = self.0.iter_mut().find(|(k, _, _)| *k == key) {
            *old = value;
        } else {
            self.0.push((key, source.clone(), value));
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Panel {
    query: String,
    world: Option<u64>,
    tag: Option<TagId>,
    shape: usize,
    field: usize,
    drafts: Drafts,
    loaded: Option<(Revision, TagId, Result<PhysicsModel, String>)>,
}

impl Panel {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if !theme::fold(ui, "Physics shapes", false) {
            return;
        }
        self.editor(ui, app, actions);
    }

    pub(in crate::ui) fn editor(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        app.sync_tags();
        let world = app.session.world_rev();
        if self.world != Some(world) {
            *self = Self { world: Some(world), ..Self::default() };
        }
        if app.browsing().is_some() {
            crate::ui::states::empty(ui, "Open the map for editing to see its physics models");
            return;
        }
        let tags = app
            .tags
            .tags()
            .iter()
            .filter(|t| t.group == PHMO && t.size != 0);
        let Some(tag) = tags
            .clone()
            .find(|t| Some(t.id) == self.tag)
            .or_else(|| tags.clone().next())
        else {
            crate::ui::states::empty(ui, "This scenario has no physics models of its own");
            return;
        };
        let mut picked = tag.id;
        let width = ui.content_region_avail()[0].max(50.);
        let label = controls::fit_text(ui,tag.name.rsplit('\\').next().unwrap_or(&tag.name), (width - 42.).max(35.));
        if controls::picker(ui, &label, "phmo-model") {
            self.query.clear();
            crate::ui::controls::open_popup_below(ui, "physics-models");
        }
        ui.text_wrapped(format!("phmo:{}",tag.name));
        if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "physics-models") {
            let width = (ui.io().display_size()[0] * 0.6).clamp(180., 520.);
            if ui.is_window_appearing() {
                ui.set_keyboard_focus_here();
            }
            theme::search(ui, "##phmo-query", "Find a physics model by path", &mut self.query, width);
            crate::theme::fixed_pane(ui, "physics-model-results", [width, 224.], || {
                let mut any = false;
                for t in tags {
                    if !matches_path(&t.name, &self.query) { continue; }
                    any = true;
                    let text = controls::fit_text(ui, &t.name, ui.content_region_avail()[0]);
                    if controls::list_row(ui, &format!("{text}###phmo-{}", t.id.0), t.id == picked) {
                        picked = t.id;
                        ui.close_current_popup();
                    }
                    ui.set_item_tooltip(format!("phmo:{}",t.name));
                }
                if !any { ui.text_disabled("No matching physics models"); }
            });
        }
        if self.tag != Some(picked) {
            self.tag = Some(picked);
            self.shape = 0;
            self.field = 0;
        }

        let revision = (app.session.world_rev(), app.tags.rev());
        if self
            .loaded
            .as_ref()
            .is_some_and(|(r, tag, _)| *r != revision || *tag != picked)
        {
            self.loaded = None;
        }
        let (_, _, loaded) = self
            .loaded
            .get_or_insert_with(|| (revision, picked, app.physics_model(picked)));
        let model = match loaded {
            Ok(model) => model,
            Err(why) => {
                ui.text_disabled(why.as_str());
                return;
            }
        };
        let shapes: Vec<_> = [
            (ShapeType::Sphere, model.spheres.len()),
            (ShapeType::Pill, model.pills.len()),
            (ShapeType::Box, model.boxes.len()),
            (ShapeType::Polyhedron, model.polyhedra.len()),
        ]
        .into_iter()
        .flat_map(|(kind, count)| (0..count).map(move |i| (kind, i)))
        .collect();
        if shapes.is_empty() {
            crate::ui::states::empty(ui, "This model has no shapes to edit");
            return;
        }
        self.shape = self.shape.min(shapes.len() - 1);
        theme::group_header(ui, "Shape selection");
        // The shapes are tiles that draw themselves.
        let tiles: Vec<Thumb> = shapes
            .iter()
            .enumerate()
            .map(|(i, (kind, index))| Thumb::new(format!("phmo-shape-{i}"), format!("{kind:?} {index}"), format!("{kind:?} {index}")))
            .collect();
        if let Some(i) = controls::thumbnail_grid(ui, &tiles, Some(self.shape), [56.0, 32.0], |dl, i, a, b| {
            shape_picture(dl, shapes[i].0, a, b);
        }) {
            self.shape = i;
            self.field = 0;
        }
        let (kind, index) = shapes[self.shape];
        ui.text(format!("{kind:?} {index}"));
        let fields: Vec<(String, ShapeEdit)> = match kind {
            ShapeType::Sphere => {
                let shape = model.spheres[index];
                vec![
                    ("Radius".into(), ShapeEdit::Radius(shape.radius)),
                    (
                        "Translation".into(),
                        ShapeEdit::Translation(shape.transform.translation),
                    ),
                    (
                        "Rotation".into(),
                        ShapeEdit::Rotation(shape.transform.rotation),
                    ),
                ]
            }
            ShapeType::Pill => {
                let shape = model.pills[index];
                vec![
                    ("Radius".into(), ShapeEdit::Radius(shape.radius)),
                    ("Bottom".into(), ShapeEdit::Bottom(shape.bottom)),
                    ("Top".into(), ShapeEdit::Top(shape.top)),
                ]
            }
            ShapeType::Box => {
                let shape = model.boxes[index];
                vec![
                    (
                        "Half extents".into(),
                        ShapeEdit::HalfExtents(shape.half_extents),
                    ),
                    ("Radius".into(), ShapeEdit::Radius(shape.radius)),
                    (
                        "Translation".into(),
                        ShapeEdit::Translation(shape.transform.translation),
                    ),
                    (
                        "Rotation".into(),
                        ShapeEdit::Rotation(shape.transform.rotation),
                    ),
                ]
            }
            ShapeType::Polyhedron => model.polyhedra[index]
                .vertices
                .iter()
                .enumerate()
                .map(|(index, &position)| {
                    (
                        format!("Vertex {index}"),
                        ShapeEdit::Vertex { index, position },
                    )
                })
                .collect(),
            _ => unreachable!("only editable shapes are listed"),
        };
        if fields.is_empty() {
            crate::ui::states::empty(ui, "This hull has no vertices");
            return;
        }
        self.field = self.field.min(fields.len() - 1);
        if fields.len() > 6 {
            // A hull's corners: one bar over their count.
            let mut v = self.field as u32;
            if controls::count_bar(ui, "phmo-field", "Vertex", &mut v, 0, (fields.len() - 1) as u32, 160.0) && v as usize != self.field {
                self.field = v as usize;
            }
        } else {
            let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
            if let Some(i) = controls::segmented(ui, &names, "phmo-field", self.field) {
                self.field = i;
            }
        }
        let source = &fields[self.field].1;
        let key = (picked, kind, index, self.field);
        let (mut value, stale) = self.drafts.read(key, source);
        let edit = &mut value;
        match edit {
            ShapeEdit::Radius(value) => {
                let bar = ValueBar { label: "Radius", lo: 0.0, hi: super::super::props::window(*value, 0.5), decimals: 3, unit: "wu" };
                controls::value_bar(ui, "phmo-value", value, 160.0, bar);
            }
            ShapeEdit::Rotation(rows) => {
                for (row, values) in rows.iter_mut().enumerate() {
                    row_bars(ui, &format!("phmo-r{row}"), &format!("Row {}", row + 1), values, Some(1.0));
                }
            }
            ShapeEdit::Translation(point)
            | ShapeEdit::HalfExtents(point)
            | ShapeEdit::Bottom(point)
            | ShapeEdit::Top(point)
            | ShapeEdit::Vertex {
                position: point, ..
            } => row_bars(ui, "phmo", "", point, None),
        }
        let changed = *edit != *source;
        let unchanged = (!changed).then_some("Nothing changed");
        let conflict = stale.then_some("This field changed elsewhere. Revert to load the current value.");
        if let Some(why) = conflict {
            controls::note(ui, why, Some(theme::WARN));
        }
        if controls::primary_action_off(ui, "Apply shape edit", "phmo-apply", conflict.or(unchanged)) {
            actions.push(Action::Tag(TagAction::SetPhysicsShape {
                tag: picked,
                kind,
                index,
                edit: edit.clone(),
            }));
        }
        controls::same_line_if_fits(ui, "Revert");
        if controls::action_off(ui, "Revert", "phmo-revert", unchanged) {
            value = source.clone();
        }
        self.drafts.update(key, source, value);
    }
}

/// A point as three short bars, X, Y and Z, under a caption ("" for none).
/// `half` is the span each side of zero; `None` takes one that holds the
/// largest value, in steps of a world unit.
fn row_bars(ui: &Ui, id: &str, caption: &str, point: &mut [f32; 3], half: Option<f32>) {
    if !caption.is_empty() {
        ui.text_colored(theme::DIM, caption);
    }
    let half = half.unwrap_or_else(|| point.iter().map(|v| super::super::props::window(*v, 1.0)).fold(0.0, f32::max));
    let width = ((ui.content_region_avail()[0] - 8.0) / 3.0).clamp(48.0, 96.0);
    for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 4.0);
        }
        let bar = ValueBar { label: axis, lo: -half, hi: half, decimals: 3, unit: "" };
        controls::value_bar(ui, &format!("{id}-{axis}"), &mut point[i], width, bar);
    }
}

/// A shape's silhouette on its tile.
fn shape_picture(dl: &Paint, kind: ShapeType, a: [f32; 2], b: [f32; 2]) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let c = [a[0] + w * 0.5, a[1] + h * 0.5];
    dl.add_rect(a, b, theme::INPUT).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
    let body = theme::PHYSICS_BODY;
    let lit = theme::PHYSICS_LIT;
    match kind {
        ShapeType::Sphere => {
            let r = h * 0.34;
            dl.add_circle(c, r, body).build();
            dl.add_circle([c[0] - r * 0.3, c[1] - r * 0.3], r * 0.4, lit).build();
        }
        ShapeType::Pill => {
            dl.add_rect([c[0] - w * 0.3, c[1] - h * 0.22], [c[0] + w * 0.3, c[1] + h * 0.22], body)
                .rounding(h * 0.22)
                .filled(true)
                .build();
        }
        ShapeType::Box => {
            dl.add_rect([c[0] - w * 0.2, c[1] - h * 0.3], [c[0] + w * 0.2, c[1] + h * 0.3], body).filled(true).build();
            dl.add_rect([c[0] - w * 0.2, c[1] - h * 0.3], [c[0] + w * 0.2, c[1] - h * 0.18], lit).filled(true).build();
        }
        _ => {
            let r = h * 0.36;
            let hull: Vec<[f32; 2]> = (0..=6)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / 6.0;
                    [c[0] + t.cos() * r, c[1] + t.sin() * r]
                })
                .collect();
            dl.add_polyline(hull, body).thickness(2.0).build();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_drafts_survive_selection_and_detect_conflicting_writes() {
        let mut drafts = Drafts::default();
        let key = (TagId(3), ShapeType::Sphere, 0, 0);
        let old = ShapeEdit::Radius(1.);
        let new = ShapeEdit::Radius(2.);
        drafts.update(key, &old, new.clone());
        for other in [(TagId(4), key.1, 0, 0), (key.0, key.1, 1, 0), (key.0, key.1, 0, 1)] {
            assert_eq!(drafts.read(other, &old), (old.clone(), false));
        }
        assert_eq!(drafts.read(key, &old), (new.clone(), false));
        assert_eq!(drafts.read(key, &ShapeEdit::Radius(3.)), (new.clone(), true));
        assert_eq!(drafts.read(key, &new), (new, false));
        assert!(drafts.0.is_empty());
    }

    #[test]
    fn physics_model_search_matches_all_path_terms_case_insensitively() {
        let path = r"objects\vehicles\warthog\warthog";
        assert!(matches_path(path, "WARTHOG vehicles"));
        assert!(matches_path(path, "  "));
        assert!(!matches_path(path, "warthog weapons"));
    }
}
