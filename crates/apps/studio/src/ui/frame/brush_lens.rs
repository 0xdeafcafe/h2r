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
    Size(usize, u16),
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
        match body(ui, &s) {
            Some(Edit::Form(f)) => app.blockout_set_form(id, f),
            Some(Edit::Material(m)) => app.blockout_set_material(id, &m),
            Some(Edit::Size(axis, units)) => app.blockout_set_size(id, axis, units),
            None => {}
        }
    });
}

/// The rows, and the edit asked for.
fn body(ui: &Ui, s: &Settings) -> Option<Edit> {
    let mut edit = None;
    theme::section(ui, format!("BRUSH  {}  {}", s.id, s.kind));
    let on = usize::from(s.form == Form::Cut);
    if let Some(i) = controls::segmented(ui, &["Solid", "Cut"], "brush-form", on) {
        edit = Some(Edit::Form(if i == 1 { Form::Cut } else { Form::Structure }));
    }
    if let Some(_list) = controls::menu(
        ui,
        &format!("Material {}", s.material),
        "brush-material",
        "Every face of this brush takes it",
    ) {
        for m in blockout_bench::materials() {
            if ui.selectable_config(m.clone()).selected(m == s.material).build() {
                edit = Some(Edit::Material(m));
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
