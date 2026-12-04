//! The block-out strip over the World's top-left corner while the mode is on
//! (docs/apps/studio/blockout.md, "The block-out tools"): the package, the
//! grid, the Cut toggle and the picked brush's verdict rows. Every control
//! is one of the shared kinds (`ui::controls`, docs/apps/studio/frame.md,
//! "Controls"); the picture itself (grid, gauges, preview, handles) is
//! `viewport/blockout.rs`.

use blockout_build::Form;
use dear_imgui_rs::{Condition, Ui, WindowFlags};
use forge_shapes::units::GRIDS;

use super::controls;
use crate::app::App;

/// The strip, at the top-left of the picture `rect` (x, y, width, height).
pub(super) fn strip(ui: &Ui, app: &mut App, rect: Option<[f32; 4]>) {
    let Some([x, y, _, _]) = rect else { return };
    let b = &app.blockout;
    if !b.on {
        return;
    }
    let Some(doc) = b.doc() else { return };
    let grid = doc.grid;
    let map = b.map().unwrap_or_default().to_owned();
    let picked = b.selected.as_deref().and_then(|id| doc.brush(id)).cloned();
    let verdicts = picked.as_ref().map(|br| b.verdicts(br.shape, br.size)).unwrap_or_default();
    let mut cut = picked.as_ref().map_or(b.new_cut, |br| br.form == Form::Cut);

    let mut grid_pick = None;
    let mut cut_flip = false;
    ui.window("Block-out###blockout-strip")
        .position([x + 8.0, y + 8.0], Condition::Always)
        .flags(
            WindowFlags::NO_TITLE_BAR
                | WindowFlags::NO_RESIZE
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_SCROLLBAR
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::ALWAYS_AUTO_RESIZE,
        )
        .build(|| {
            controls::readout(ui, &format!("BLOCK-OUT {map}"), None);
            if let Some(_list) = controls::menu(
                ui,
                &format!("Grid {grid} u"),
                "blockout-grid",
                "Every tool rounds positions and sizes to the grid",
            ) {
                for g in GRIDS {
                    if ui.selectable_config(format!("{g} u")).selected(g == grid).build() {
                        grid_pick = Some(g);
                    }
                }
            }
            ui.same_line();
            cut_flip = controls::toggle(ui, "Cut", "blockout-cut", &mut cut);
            if let Some(br) = &picked {
                controls::readout(ui, &format!("{} {} {}x{}x{} u", br.id, br.shape, br.size[0], br.size[1], br.size[2]), None);
                for v in &verdicts {
                    let colour = match v.ok {
                        Some(true) => Some(crate::theme::OK),
                        Some(false) => Some(crate::theme::ERROR),
                        None => None,
                    };
                    controls::readout(ui, &v.row, colour);
                }
            }
        });

    if let Some(g) = grid_pick.filter(|g| *g != grid) {
        app.blockout_set_grid(g);
    }
    if cut_flip {
        match picked {
            Some(br) => app.blockout_set_form(&br.id, if cut { Form::Cut } else { Form::Structure }),
            None => app.blockout.new_cut = cut,
        }
    }
}
