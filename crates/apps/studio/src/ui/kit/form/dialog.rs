//! The same two columns for modal forms and their docked equivalents.
use dear_imgui_rs::{Key, Ui};

use super::{Icon, Tip, field, size, space, t, theme};
use super::super::{card, words, touch::{end_at, fill, line, mid, text, touch}};

pub(crate) fn dialog_row<T>(ui: &Ui, label: &str, draw: impl FnOnce(f32) -> T) -> T {
    dialog_row_with_label(ui, label, size::dialog_label(), space::edge(), draw)
}

pub(in crate::ui::kit) fn dialog_row_with_label<T>(
    ui: &Ui, label: &str, label_width: f32, gap: f32, draw: impl FnOnce(f32) -> T,
) -> T {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0].max(1.0);
    let gap = gap.min(room);
    let col = label_width.min(((room - gap) * 0.4).floor());
    let right = x + col;
    let width = (room - col - gap).max(1.0);
    let h = size::dialog_control();
    let label_w = ui.calc_text_size(label)[0].ceil().min(col);
    {
        let _paint = crate::paint_probe::role("form-label");
        text(ui, &theme::paint(), right - label_w, y, h, label_w, t::LABEL, label);
    }
    ui.set_cursor_screen_pos([right + gap, y]);
    // A group also keeps a second line or a validation message in the
    // field column and measures all of the field, including its first item.
    let result = super::super::dialog::in_row(|| ui.group(|| draw(width)));
    let bottom = ui.item_rect_max()[1].max(y + h);
    super::audit_form_row(ui, label, [x, y, x + room, bottom], col);
    #[cfg(test)]
    super::super::audit::form_row(label, right, [right + gap, x + room], ui.item_rect_min(), ui.item_rect_max());
    end_at(ui, [x, bottom + space::edge()]);
    result
}

/// A choice that opens a separate searchable picker uses the combo face.
pub(crate) fn picker(ui: &Ui, id: &str, tip: Tip<'_>, shown: &str, width: f32, icon: Option<Icon>) -> bool {
    let mut field = field::Combo::new(id, tip, shown, width);
    if let Some(icon) = icon {
        field = field.icon(icon);
    }
    let hit = field.face_with(ui, "");
    hit.clicked || hit.key(ui, Key::DownArrow)
}

pub(in crate::ui::kit) fn source_height() -> f32 {
    size::STARTER_PICTURE[1]
}

/// A starter's source image and two facts share a single selectable face.
pub(crate) fn source_card(ui: &Ui, id: &str, width: f32, picture: Option<card::Shown>, name: &str, facts: [&str; 2]) -> bool {
    let h = source_height();
    let hint = format!("{}. {}. Choose another starter", facts[0], facts[1]);
    let on = touch(ui, &super::label(name, id), [width, h], &Tip::new(name, &hint));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::DIALOG_WELL, t::FIELD_HOVER, t::BUTTON_PRESS));
    let [x, y] = on.min;
    let image_w = size::STARTER_PICTURE[0].min(width * 0.42);
    if let Some(pic) = picture {
        card::cover(ui, pic, on.min, [x + image_w, y + h], [0.5; 2]);
    } else {
        let side = size::ICON;
        super::icon::draw(ui, Icon::Level, [mid(x, image_w, side), mid(y, h, side)]);
    }
    let left = x + image_w + space::edge();
    let room = on.max[0] - left - space::edge();
    let row = size::dialog_line_h();
    let top = mid(y, h, row * 3.0);
    {
        let _font = words::push_bold(ui);
        text(ui, &dl, left, top, row, room, t::TEXT, name);
    }
    for (i, fact) in facts.iter().enumerate() {
        text(ui, &dl, left, top + (i + 1) as f32 * row, row, room, t::DIALOG_LABEL, fact);
    }
    line(&dl, on.min, on.max, t::FIELD_LINE);
    on.ring(ui, &dl, false);
    on.clicked
}
