//! The brush's bench (docs/apps/studio/blockout.md, "The block-out tools"):
//! the settings of the brush picked in block-out mode, `brush:<map>/<id>`.
//! What they are and how an edit is made is `app::blockout_bench`; this
//! draws them with the shared controls (`ui/controls.rs`) only: the form as
//! a segmented control, the material and each size as a menu, the gauges'
//! verdicts as read-outs. Each change is one step of the window's Undo.

use blockout_build::Form;
use dear_imgui_rs::{Ui, WindowFlags};

use super::{Rect, pinned};
use crate::app::App;
use crate::app::blockout_bench::{self, Settings};
use crate::theme;
use crate::ui::controls;

const AXES: [&str; 3] = ["Length", "Width", "Height"];

/// What a click in the bench asks for.
#[derive(Debug, PartialEq)]
enum Edit {
    Form(Form),
    Material(String),
    /// One face role (`floor`, `wall`, `ceiling`, `trim`) takes a material of its own.
    FaceMaterial(String, String),
    Size(usize, u16),
    /// The brush joins a group (named) or leaves its group (`None`).
    Group(Option<String>),
    /// The brush starts a group of its own.
    NewGroup,
    FaceSnap(bool),
    GaugeSnap(bool),
    /// The player to the World camera's ground point in the paired game.
    PlayHere,
}

/// The bench of brush `rest` (`<map>/<id>`) in `r`.
pub(super) fn window(ui: &Ui, app: &mut App, r: Rect, rest: &str) {
    let window = pinned(ui.window("Brush###bench-brush"), r, WindowFlags::empty());
    window.build(|| {
        let Some((package, id)) = blockout_bench::parse(rest) else {
            controls::readout(ui, &format!("{rest}: not a brush address"), None);
            return;
        };
        let Some(s) = app.blockout.settings(id).filter(|_| app.blockout.map() == Some(package)) else {
            theme::section(ui, format!("BRUSH  {id}"));
            controls::readout(ui, &format!("{id} is not in {package}'s block-out"), Some(theme::WARN));
            return;
        };
        let play_off = blockout_bench::play_here_off(app);
        let live = app.blockout.live.line();
        match body(ui, &s, play_off, live.as_deref()) {
            Some(Edit::Form(f)) => app.blockout_set_form(id, f),
            Some(Edit::Material(m)) => app.blockout_set_material(id, &m),
            Some(Edit::FaceMaterial(role, m)) => app.blockout_set_face_material(id, &role, &m),
            Some(Edit::Size(axis, units)) => app.blockout_set_size(id, axis, units),
            Some(Edit::Group(g)) => app.blockout_set_group(id, g.as_deref()),
            Some(Edit::NewGroup) => app.blockout_new_group(id),
            Some(Edit::FaceSnap(on)) => app.blockout.snaps.face = on,
            Some(Edit::GaugeSnap(on)) => app.blockout.snaps.gauge = on,
            Some(Edit::PlayHere) => {
                if let Err(why) = app.blockout_play_here() {
                    app.error(why);
                }
            }
            None => {}
        }
    });
}

/// The section's title: the brush's id once, with its kind after it only
/// when the kind says something the id does not.
fn section_title(id: &str, kind: &str) -> String {
    if kind.is_empty() || kind.eq_ignore_ascii_case(id) {
        format!("BRUSH  {id}")
    } else {
        format!("BRUSH  {id}  {kind}")
    }
}

/// `floor` as `Floor`.
fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The material picker's rows: the measured grid, then the three sets
/// (Human, Covenant, Forerunner) under their names. The one clicked.
fn material_rows(ui: &Ui, current: &str) -> Option<String> {
    let mut picked = None;
    for (set, rows) in blockout_bench::material_sets() {
        ui.separator_with_text(set);
        for (value, name, role) in rows {
            let clicked = ui.selectable_config(name).selected(value == current).build();
            if ui.is_item_hovered() && !role.is_empty() {
                ui.tooltip_text(role);
            }
            if clicked {
                picked = Some(value);
            }
        }
    }
    picked
}

/// The rows, and the edit asked for.
fn body(ui: &Ui, s: &Settings, play_off: Option<&str>, live: Option<&str>) -> Option<Edit> {
    let mut edit = None;
    theme::section(ui, section_title(&s.id, &s.kind));
    let on = usize::from(s.form == Form::Cut);
    if let Some(i) = controls::segmented(ui, &["Solid", "Cut"], "brush-form", on) {
        edit = Some(Edit::Form(if i == 1 { Form::Cut } else { Form::Structure }));
    }
    if let Some(_list) = controls::menu(
        ui,
        &format!("Material {}", blockout_bench::material_name(&s.material)),
        "brush-material",
        "Every face of this brush takes it",
    ) {
        if let Some(m) = material_rows(ui, &s.material) {
            edit = Some(Edit::Material(m));
        }
    }
    // A face of its own: one role takes a material the others do not.
    for (role, current) in &s.faces {
        if let Some(_list) = controls::menu(
            ui,
            &format!("{} {}", capital(role), blockout_bench::material_name(current)),
            &format!("brush-face-{role}"),
            "Only this face of the brush takes it",
        ) {
            if let Some(m) = material_rows(ui, current) {
                edit = Some(Edit::FaceMaterial(role.clone(), m));
            }
        }
    }
    theme::section(ui, format!("SIZE  grid {} u", s.grid));
    for (axis, name) in AXES.iter().enumerate() {
        if axis > 0 {
            ui.same_line();
        }
        let now = s.size[axis];
        if let Some(_list) = controls::menu(ui, &format!("{name} {now} u"), &format!("brush-size-{axis}"), "In steps of the grid") {
            for v in blockout_bench::size_options(s.grid, now) {
                if ui.selectable_config(format!("{v} u")).selected(v == now).build() {
                    edit = Some(Edit::Size(axis, v));
                }
            }
        }
    }
    theme::section(ui, "GROUP");
    let group_name = s.group.as_deref().unwrap_or("none");
    if let Some(_list) = controls::menu(
        ui,
        &format!("Group {group_name}"),
        "brush-group",
        "Grouped brushes are picked and moved as one",
    ) {
        if ui.selectable_config("none").selected(s.group.is_none()).build() {
            edit = Some(Edit::Group(None));
        }
        for g in &s.groups {
            if ui.selectable_config(g.clone()).selected(s.group.as_ref() == Some(g)).build() {
                edit = Some(Edit::Group(Some(g.clone())));
            }
        }
        if ui.selectable_config("new group").build() {
            edit = Some(Edit::NewGroup);
        }
    }
    theme::section(ui, "SNAP");
    let (mut face, mut gauge) = (s.snaps.face, s.snaps.gauge);
    if controls::toggle(ui, "Face snap", "brush-snap-face", &mut face) {
        edit = Some(Edit::FaceSnap(face));
    }
    if controls::toggle(ui, "Gauge snap", "brush-snap-gauge", &mut gauge) {
        edit = Some(Edit::GaugeSnap(gauge));
    }
    theme::section(ui, "PLAY");
    if controls::action_off(ui, "Play here", "brush-play-here", play_off) {
        edit = Some(Edit::PlayHere);
    }
    if let Some(line) = live {
        controls::readout(ui, line, Some(theme::WARN));
    }
    if !s.verdicts.is_empty() {
        theme::section(ui, "THIS BRUSH");
        for v in &s.verdicts {
            let colour = match v.ok {
                Some(true) => Some(theme::OK),
                Some(false) => Some(theme::ERROR),
                None => None,
            };
            controls::readout(ui, &v.row, colour);
        }
    }
    edit
}
