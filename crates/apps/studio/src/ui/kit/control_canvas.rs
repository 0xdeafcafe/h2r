//! A draggable pixel target on a transparent picture and a compact set row.
use super::card::{Shown, picture};
use super::menu::{self, MenuRow};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{self, fill, label, line, mid, text, touch};
use super::{focus, rename};
use crate::theme;
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

const SET_ROW: f32 = 22.0;

pub(crate) enum Edit {
    Place([u32; 2]),
    Replace,
    Make,
}

pub(crate) fn canvas(ui: &Ui, picture: Option<TextureId>, side: f32, hot: [u32; 2], off: Option<&str>) -> (bool, Option<Edit>) {
    let tip =
        Tip::new("Hot spot", off.unwrap_or("Drag the target to the point that clicks. Drop a picture here or right-click to replace it."))
            .key(Bound::Focused("Arrows to move, Return to replace"))
            .beside();
    let on = touch(ui, "##controls-picture", [side; 2], &tip);
    let [x, y] = on.min;
    let dl = theme::paint();
    let cell = space::word().max(4.0) * 1.5;
    let count = (side / cell).ceil() as usize;
    fill(&dl, on.min, on.max, t::PANE);
    for row in 0..count {
        for col in ((row % 2)..count).step_by(2) {
            let a = x + col as f32 * cell;
            let b = y + row as f32 * cell;
            fill(&dl, [a, b], [(a + cell).min(x + side), (b + cell).min(y + side)], t::ROW_LINE);
        }
    }
    if let Some(texture) = picture {
        ui.get_window_draw_list().add_image(texture, on.min, on.max, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
    }
    line(&dl, on.min, on.max, if on.hovered { t::LINK } else { t::FIELD_LINE });
    let [a, b] = [0, 1].map(|i| on.min[i] + (hot[i] as f32 + 0.5) * side / 128.0);
    let radius = (side * 0.035).clamp(5.0, size::CHECK * 0.7);
    for (ink, width) in [(t::PANE, 3.0), (t::GOLD, 1.5)] {
        let c = theme::ink(ink);
        dl.add_circle([a, b], radius, c).filled(false).thickness(width).build();
        for [dx, dy] in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let p = |d: f32| [a + dx * radius * d, b + dy * radius * d];
            dl.add_line(p(0.55), p(1.95), c).thickness(width).build();
        }
    }
    dl.add_circle([a, b], 1.75, theme::ink(t::GOLD)).filled(true).build();
    on.ring(ui, &dl, false);
    let mut edit = None;
    if off.is_none() {
        if on.held && ui.is_mouse_down(MouseButton::Left) {
            edit = Some(Edit::Place([0, 1].map(|i| ((ui.io().mouse_pos()[i] - on.min[i]) * 128.0 / side).clamp(0.0, 127.0) as u32)));
        }
        let mut keys = on;
        keys.focused |= focus::owns(ui, on.id);
        if keys.focused {
            for (key, axis, by) in [(Key::LeftArrow, 0, -1), (Key::RightArrow, 0, 1), (Key::UpArrow, 1, -1), (Key::DownArrow, 1, 1)] {
                if keys.key(ui, key) {
                    let mut to = hot;
                    to[axis] = hot[axis].saturating_add_signed(by).min(127);
                    edit = Some(Edit::Place(to));
                }
            }
            if ui.is_key_pressed_with_repeat(Key::Enter, false) {
                edit = Some(Edit::Replace);
            }
        }
    }
    if let Some(_popup) = menu::context_at(ui, "controls-picture-menu", on.rect(), on.asks_menu(ui)) {
        if MenuRow::new("controls-replace", "Replace…").does("Choose a picture for this state").off(off).show(ui) {
            edit = Some(Edit::Replace);
        }
        if MenuRow::new("controls-make", "Make with AI…")
            .does("Make a new picture for this state")
            .off(off.or(crate::control_input::MAKE_OFF))
            .show(ui)
        {
            edit = Some(Edit::Make);
        }
        if MenuRow::new("controls-reset", "Reset hot spot").does("Place the target 8 pixels across and down").off(off).show(ui) {
            edit = Some(Edit::Place([8; 2]));
        }
    }
    (on.hovered, edit)
}

#[derive(Clone, Copy)]
pub(crate) enum SetAction {
    Pick,
    Rename,
    Device,
    Delete,
}

pub(crate) fn row(
    ui: &Ui,
    id: &str,
    name: &str,
    note: &str,
    image: Option<Shown>,
    picked: bool,
    stock: bool,
    pad: bool,
) -> Option<SetAction> {
    let h = SET_ROW.max(size::field());
    let tip = Tip::new(
        name,
        if stock {
            "Choose New set to edit a copy"
        } else if pad {
            "Right-click to choose a device, rename or delete"
        } else {
            "Right-click to rename or delete"
        },
    )
    .note(note);
    let w = ui.content_region_avail()[0].max(1.0);
    let on = touch::tight(ui, || touch(ui, &label(name, id), [w, h], &tip));
    let [x, y] = on.min;
    let dl = theme::paint();
    if picked || on.hovered || on.held {
        fill(&dl, on.min, on.max, if picked || on.held { t::SELECTED } else { on.ease(t::PANE, t::ROW_HOVER, t::SELECTED) });
    }
    let inset = space::edge();
    if let Some((texture, pixels)) = image {
        picture::fitted(
            ui, texture, pixels.map(|n| n as f32), [[x + inset, mid(y, h, size::ICON)], [size::ICON; 2]], 1.0, theme::IMAGE,
        );
    }
    let left = x + inset + size::ICON + inset;
    let right = x + w - inset;
    let note_room = (w * 0.4).min((right - left - inset).max(0.0));
    let shown = super::words::fit(ui, note, note_room);
    let note_w = ui.calc_text_size(&shown)[0];
    let has_note = note_w > 0.0 && note_w <= note_room;
    let name_right = if has_note { right - note_w - inset } else { right };
    let lit = picked || on.held;
    let ink = if lit { t::ON_SELECTED } else { t::TEXT };
    text(ui, &dl, left, y, h, name_right - left, ink, name);
    if has_note {
        let ink = if lit { t::ON_SELECTED_NOTE } else { t::DIM };
        text(ui, &dl, right - note_w, y, h, note_w, ink, &shown);
    }
    on.ring(ui, &dl, lit);
    let asked = on.asks_menu(ui);
    let mut action = (on.clicked || asked || on.focused && !picked).then_some(SetAction::Pick);
    if rename::requested(ui, &on) {
        action = Some(SetAction::Rename);
    }
    if let Some(_popup) = menu::context_at(ui, id, on.rect(), asked) {
        let off = stock.then_some("Choose New set to make an editable copy first.");
        for (key, word, does, act) in [
            ("rename", "Rename", "Type a new name for this set", SetAction::Rename),
            ("device", "Device…", "Match the full name of the controller, or clear it to stop using this set", SetAction::Device),
            ("delete", "Delete set", "Remove this copy from the package", SetAction::Delete),
        ] {
            if !pad && key == "device" {
                continue;
            }
            if MenuRow::new(&format!("{id}-{key}"), word).does(does).off(off).show(ui) {
                action = Some(act);
            }
        }
    }
    action
}
