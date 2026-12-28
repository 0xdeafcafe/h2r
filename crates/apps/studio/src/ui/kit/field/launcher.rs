//! A value whose picker is supplied by its caller.

use dear_imgui_rs::Ui;

use crate::{theme::{self, Face, Press}, ui::kit::tokens::density::Density};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::touch;

/// The mark at the end of a field whose value opens a list or picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trail {
    None,
    Chevron,
    Ellipsis,
}

/// A press on a value opens its picker. Only the value remains visible
/// when the surrounding tag data is read-only.
pub fn field_button(ui: &Ui, id: &str, words: &str, trail: Trail, width: f32) -> bool {
    let h = crate::ui::kit::tokens::density::control_h();
    let w = if width > 0.0 { width } else { ui.content_region_avail()[0] }.max(h);
    let label = format!("{words}###{}", id.trim_start_matches('#'));
    let name = if words.is_empty() { "Value" } else { words };
    let on = touch(ui, &label, [w, h], &Tip::new(name, "Opens the choices for this field"));
    if on.id == 0 {
        return false;
    }

    let dl = theme::paint();
    let [x, y] = on.min;
    let pad = space::WORD;
    let room = if trail == Trail::None { 2.0 * pad } else { space::FIELD_LAUNCHER_TRAIL };
    let shown = crate::ui::kit::words::fit(ui, words, (w - room).max(0.0));
    let locked = crate::ui::kit::field::state::read_only_now();
    let form = crate::ui::kit::tokens::density::current_density() == Density::Form;
    let press = Press { selected: false, hovered: on.hovered, held: on.held };
    if form {
        let (fill, _) = crate::ui::kit::field::state::form_well(on.hovered || on.held);
        dl.add_rect(on.min, on.max, theme::ink(fill)).filled(true).build();
        #[cfg(feature = "native")]
        if shown != words {
            crate::probe::shown_last_item(&shown);
        }
    } else if !locked {
        crate::ui::kit::touch::paint_face(&dl, on.min, on.max, Face::Field, press);
    }

    let ty = crate::ui::kit::words::text_top(ui, y, h);
    let ink = if locked && !form { crate::ui::kit::field::state::unset_ink() } else { t::TEXT };
    dl.add_text([x + pad, ty], theme::ink(ink), &shown);
    match if locked { Trail::None } else { trail } {
        Trail::None => {}
        Trail::Chevron => {
            let at = [x + w - space::FIELD_LAUNCHER_ARROW, y + (h - size::CHECK) * 0.5];
            icon::draw_on(ui, &dl, Icon::Down, at, size::CHECK, 1.0);
        }
        Trail::Ellipsis => {
            let ellipsis = theme::ELLIPSIS;
            let ew = ui.calc_text_size(ellipsis)[0];
            dl.add_text([x + w - pad - ew, ty], theme::ink(t::DIM), ellipsis);
        }
    }
    on.ring(ui, &dl, false);
    on.clicked
}
