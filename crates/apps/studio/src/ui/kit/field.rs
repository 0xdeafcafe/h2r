//! Values: a combo, a text box, a number with its drag and unit, a
//! vector, a colour, a slider, a search box and a reference to a tag; and
//! what holds them: a property's row with its marker, a category's band
//! and a tag block's header.

use dear_imgui_rs::{Key, StyleColor, Ui};

use super::button::Tool;
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, label, line, text, touch};
use crate::theme::{self, Paint, Pose};
use crate::ui::controls;
use crate::ui::controls::popup_anchor::AnchoredPopup;

/// A field's fill and its edge: `changed` from what the game shipped
/// takes the accent's edge.
fn well(on: &Touch, changed: bool) -> ([f32; 4], [f32; 4]) {
    let edge = if changed { t::LINK } else { t::FIELD_LINE };
    (on.ease(t::FIELD, t::FIELD_HOVER, t::FIELD), if on.focused { t::LINK } else { edge })
}

/// A changed field's edge, over the field drawn last.
fn changed_edge(ui: &Ui, changed: bool) {
    if changed {
        line(&theme::paint(), ui.item_rect_min(), ui.item_rect_max(), t::LINK);
    }
}

/// A value picked from a list.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Combo<'a> {
    id: &'a str,
    shown: &'a str,
    icon: Option<Icon>,
    width: f32,
    height: f32,
    changed: bool,
    off: Option<&'a str>,
}

impl<'a> Combo<'a> {
    pub(crate) fn new(id: &'a str, shown: &'a str, width: f32) -> Self {
        Self { id, shown, width, height: size::FIELD, ..Self::default() }
    }

    /// A toolbar's combo is taller than a field's.
    pub(crate) fn bar(mut self) -> Self {
        self.height = size::COMBO;
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    fn face(&self, ui: &Ui) -> Touch {
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &label(self.shown, self.id), [self.width, self.height]);
        let dl = theme::paint();
        let (face, edge) = well(&on, self.changed);
        fill(&dl, on.min, on.max, face);
        line(&dl, on.min, on.max, edge);
        let mut x = on.min[0] + space::FIELD;
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, on.min[1] + (self.height - 14.0) * 0.5], 14.0, 1.0);
            x += 14.0 + space::ICON;
        }
        let arrow = on.max[0] - 16.0;
        text(ui, &dl, x, on.min[1], self.height, arrow - x, t::TEXT, self.shown);
        icon::draw_at(ui, Icon::Down, [arrow, on.min[1] + (self.height - 14.0) * 0.5], 14.0, 1.0);
        on
    }

    /// Its list while it is open, for a caller with rows of its own.
    pub(crate) fn open<'ui>(&self, ui: &'ui Ui) -> Option<AnchoredPopup<'ui>> {
        let on = self.face(ui);
        let list = format!("##{}-list", self.id);
        if on.clicked || on.key(ui, Key::DownArrow) {
            controls::open_popup_below(ui, &list);
        }
        super::menu::popup(ui, &list)
    }

    /// Pick one of `options`. Up and Down step it while it is focused.
    pub(crate) fn choose(&self, ui: &Ui, options: &[&str], on: usize) -> Option<usize> {
        let at = self.face(ui);
        let list = format!("##{}-list", self.id);
        if at.clicked {
            controls::open_popup_below(ui, &list);
        }
        let step = i32::from(at.key(ui, Key::DownArrow)) - i32::from(at.key(ui, Key::UpArrow));
        let stepped = on.saturating_add_signed(step as isize).min(options.len().saturating_sub(1));
        let mut picked = (step != 0 && stepped != on && self.off.is_none()).then_some(stepped);
        if let Some(_list) = super::menu::popup(ui, &list) {
            for (n, words) in options.iter().enumerate() {
                if super::menu::MenuRow::new(&format!("{}-{n}", self.id), words).radio(n == on).show(ui) {
                    picked = Some(n);
                }
            }
        }
        picked
    }
}

/// A line of text.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TextField<'a> {
    id: &'a str,
    hint: &'a str,
    width: f32,
    changed: bool,
    off: Option<&'a str>,
}

impl<'a> TextField<'a> {
    pub(crate) fn new(id: &'a str, hint: &'a str, width: f32) -> Self {
        Self { id, hint, width, ..Self::default() }
    }

    pub(crate) fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Whether the text changed.
    pub(crate) fn show(&self, ui: &Ui, value: &mut String) -> bool {
        let _off = theme::off(ui, self.off);
        input(ui, self.id, self.hint, value, self.width, size::FIELD, 0.0, self.changed)
    }
}

/// The text box every field that is typed in shares: `trail` is kept
/// clear at its right.
#[allow(clippy::too_many_arguments)]
fn input(ui: &Ui, id: &str, hint: &str, value: &mut String, width: f32, height: f32, trail: f32, changed: bool) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let max = [x + width, y + height];
    let hot = theme::posed() == Some(Pose::Hovered) || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], max));
    let dl = theme::paint();
    // The box is the kit's; Dear ImGui's own frame is clear over it.
    fill(&dl, [x, y], max, if hot { t::FIELD_HOVER } else { t::FIELD });
    let clear = theme::FLAT_BUTTON;
    for c in [StyleColor::FrameBg, StyleColor::FrameBgHovered, StyleColor::FrameBgActive, StyleColor::Border] {
        theme::push_colour(c, clear);
    }
    theme::push_colour(StyleColor::TextDisabled, t::DIM);
    let pad = ((height - theme::FONT_SIZE) * 0.5).max(0.0);
    theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [space::FIELD, pad]);
    ui.set_next_item_width((width - trail).max(1.0));
    let typed = ui.input_text(format!("##{id}"), value).hint(hint).build();
    theme::pop_vars(1);
    theme::pop_colours(5);
    let focused = match theme::posed() {
        Some(p) => p == Pose::Focused,
        None => ui.is_item_active() || theme::keyboard_focus(ui),
    };
    line(&dl, [x, y], max, if focused || changed { t::LINK } else { t::FIELD_LINE });
    typed
}

/// A search box: its glass at the right, a cross in its place once it
/// holds something. Escape clears it.
pub(crate) fn search(ui: &Ui, id: &str, hint: &str, value: &mut String, width: f32) -> bool {
    let at = ui.cursor_screen_pos();
    let mut changed = input(ui, id, hint, value, width, size::SEARCH, size::SEARCH, false);
    if ui.is_item_active() && ui.is_key_pressed(Key::Escape) && !value.is_empty() {
        value.clear();
        changed = true;
    }
    let button = [at[0] + width - size::SEARCH + 2.0, at[1] + 2.0];
    if value.is_empty() {
        icon::draw_at(ui, Icon::Search, [button[0] + 2.0, button[1] + 2.0], 14.0, 1.0);
    } else {
        ui.same_line_with_spacing(0.0, 2.0);
        ui.set_cursor_screen_pos(button);
        if Tool::new(&format!("{id}-clear"), Icon::Close, "Clear").side(size::FIELD).show(ui) {
            value.clear();
            changed = true;
        }
        ui.set_cursor_screen_pos(at);
        ui.dummy([width, size::SEARCH]);
    }
    changed
}

/// A number: a drag along it scrubs, a click types, Up and Down step
/// (Shift by ten).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Number<'a> {
    id: &'a str,
    width: f32,
    speed: f32,
    decimals: usize,
    unit: &'a str,
    changed: bool,
    off: Option<&'a str>,
}

impl<'a> Number<'a> {
    pub(crate) fn new(id: &'a str, width: f32) -> Self {
        Self { id, width, speed: 0.05, decimals: 2, unit: "", changed: false, off: None }
    }

    /// What a point of drag adds, and the places it shows.
    pub(crate) fn step(mut self, speed: f32, decimals: usize) -> Self {
        (self.speed, self.decimals) = (speed, decimals);
        self
    }

    /// The unit after the box.
    pub(crate) fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    pub(crate) fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        let _off = theme::off(ui, self.off);
        let _size = theme::density(ui, theme::Density::Compact);
        let moved = theme::number_f32(ui, &format!("##{}", self.id), value, self.width, self.speed, self.decimals);
        changed_edge(ui, self.changed);
        self.held(ui);
        if !self.unit.is_empty() {
            unit(ui, self.unit);
        }
        moved
    }

    /// The state the kit's page holds it in: a number draws its own box.
    fn held(&self, ui: &Ui) {
        if matches!(theme::posed(), Some(Pose::Focused | Pose::Pressed)) {
            line(&theme::paint(), ui.item_rect_min(), ui.item_rect_max(), t::LINK);
        }
    }
}

/// A unit or a note after a field, dim.
pub(crate) fn unit(ui: &Ui, words: &str) {
    ui.same_line_with_spacing(0.0, 8.0);
    let [x, y] = ui.cursor_screen_pos();
    let w = text(ui, &theme::paint(), x, y, size::FIELD, f32::MAX, t::DIM, words);
    ui.dummy([w, size::FIELD]);
}

/// A vector: a number to an axis, each with its axis's colour at its left.
pub(crate) fn vector(ui: &Ui, id: &str, value: &mut [f32], width: f32, speed: f32, decimals: usize, changed: bool, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let _size = theme::density(ui, theme::Density::Compact);
    let from = ui.cursor_screen_pos();
    let moved = theme::number_row_f32(ui, &format!("##{id}"), value, width, speed, decimals, true);
    if changed || theme::posed() == Some(Pose::Focused) {
        line(&theme::paint(), from, ui.item_rect_max(), t::LINK);
    }
    moved
}

/// A colour: a swatch that opens the picker, and its hex to type.
pub(crate) fn colour(ui: &Ui, id: &str, value: &mut [f32; 3], width: f32, changed: bool, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let _size = theme::density(ui, theme::Density::Compact);
    let mut moved = controls::swatch(ui, &format!("{id}-swatch"), value, "");
    ui.same_line_with_spacing(0.0, 3.0);
    let bytes = value.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let mut hex = format!("#{:02X}{:02X}{:02X}", bytes[0], bytes[1], bytes[2]);
    let w = (width - size::FIELD - 3.0).max(1.0);
    if input(ui, &format!("{id}-hex"), "#RRGGBB", &mut hex, w, size::FIELD, 0.0, changed)
        && let Some(typed) = parse_hex(&hex)
    {
        *value = typed;
        moved = true;
    }
    moved
}

/// `#RRGGBB`, with or without its mark.
fn parse_hex(words: &str) -> Option<[f32; 3]> {
    let digits = words.trim().trim_start_matches('#');
    if digits.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some([16, 8, 0].map(|shift| ((n >> shift) & 0xff) as f32 / 255.0))
}

/// A value between two ends: a drag or Left and Right move it, a double
/// click types it.
pub(crate) fn slider(ui: &Ui, id: &str, value: &mut f32, width: f32, ends: [f32; 2], decimals: usize, changed: bool, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let _size = theme::density(ui, theme::Density::Compact);
    let bar = theme::ValueBar { label: "", lo: ends[0], hi: ends[1], decimals, unit: "" };
    let moved = theme::value_bar(ui, &format!("##{id}"), value, width, bar);
    if changed || theme::posed() == Some(Pose::Focused) {
        line(&theme::paint(), ui.item_rect_min(), ui.item_rect_max(), t::LINK);
    }
    moved
}

/// What was done to a [`TagField`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagHit {
    /// Its class's list was asked for.
    Class,
    /// Its path was pressed: pick another tag.
    Pick,
    Open,
}

/// A reference to a tag: its class, its path and Open.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TagField<'a> {
    pub id: &'a str,
    pub class: &'a str,
    pub icon: Icon,
    /// Its path; "" for none.
    pub path: &'a str,
    pub width: f32,
    pub changed: bool,
    pub off: Option<&'a str>,
}

impl TagField<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> Option<TagHit> {
        const CLASS_W: f32 = 58.0;
        let open = format!("{}-open", self.id);
        let nothing = self.path.is_empty().then_some("It refers to no tag");
        let button = super::button::Button::new(&open, "Open").tip("Open the tag in a tab", "").off(self.off.or(nothing));
        let gap = 8.0;
        let path_w = (self.width - CLASS_W - button.natural(ui) - 2.0 * gap).max(60.0);
        let mut hit = None;
        if Combo::new(&format!("{}-class", self.id), self.class, CLASS_W).off(self.off).face(ui).clicked {
            hit = Some(TagHit::Class);
        }
        ui.same_line_with_spacing(0.0, gap);
        let path_id = format!("{}-path", self.id);
        let shown = if self.path.is_empty() { "None" } else { self.path };
        let mut path = Combo::new(&path_id, shown, path_w).changed(self.changed).off(self.off);
        if !self.path.is_empty() {
            path = path.icon(self.icon);
        }
        if path.face(ui).clicked {
            hit = Some(TagHit::Pick);
        }
        ui.same_line_with_spacing(0.0, gap);
        // The button is two points taller than the row's fields.
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, y - 1.0]);
        if button.show(ui) {
            hit = Some(TagHit::Open);
        }
        hit
    }
}

/// A property: its label right-aligned, its field, and the marker that
/// says it was changed. `field` draws the field in the width it is given.
/// Whether the marker was pressed (its menu: reset).
pub(crate) fn property(ui: &Ui, id: &str, words: &str, changed: bool, off: Option<&str>, field: impl FnOnce(f32)) -> bool {
    property_in(ui, id, words, size::LABEL_W, true, changed, off, field)
}

/// A property as a tag's form lays it: the label at the left, `label_w`
/// wide, and no marker (a changed field's edge says it).
pub(crate) fn form_row(ui: &Ui, id: &str, words: &str, label_w: f32, field: impl FnOnce(f32)) {
    property_in(ui, id, words, label_w, false, false, None, field);
}

#[allow(clippy::too_many_arguments)]
fn property_in(ui: &Ui, id: &str, words: &str, label_w: f32, inspector: bool, changed: bool, off: Option<&str>, field: impl FnOnce(f32)) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0];
    let dl = theme::paint();
    let gap = space::TAB;
    let shown = theme::fit(ui, words, label_w - gap);
    let label_x = if inspector { x + label_w - gap - ui.calc_text_size(&shown)[0] } else { x };
    let ink = if off.is_some() { t::DISABLED } else { t::LABEL };
    text(ui, &dl, label_x.round(), y, size::PROPERTY, label_w, ink, &shown);
    let trail = if inspector { size::MARKER + 2.0 * space::FIELD } else { 0.0 };
    ui.set_cursor_screen_pos([x + label_w, y + ((size::PROPERTY - size::FIELD) * 0.5).floor()]);
    ui.group(|| field((room - label_w - trail).max(1.0)));
    let foot = (ui.item_rect_max()[1] + 3.0).max(y + size::PROPERTY);
    let mut hit = false;
    if inspector {
        let side = size::MARKER + 6.0;
        ui.set_cursor_screen_pos([x + room - side, y + ((size::PROPERTY - side) * 0.5).floor()]);
        let _off = theme::off(ui, off);
        let on = touch(ui, &format!("##{id}-marker"), [side, side]);
        let (a, b) = ([on.min[0] + 3.0, on.min[1] + 3.0], [on.max[0] - 3.0, on.max[1] - 3.0]);
        if changed {
            fill(&dl, a, b, t::TEXT);
        }
        line(&dl, a, b, if changed { t::TEXT } else { on.ease(t::DISABLED, t::TEXT, t::ACCENT) });
        on.ring(&dl, false);
        super::menu::tip(ui, if changed { "Changed: press to put it back" } else { "As it shipped" }, "");
        hit = on.clicked;
    }
    ui.set_cursor_screen_pos([x, foot]);
    ui.dummy([0.0, 0.0]);
    hit
}

/// A category of properties: a band that folds what is under it. `note`
/// is a count at its right. Left and Right fold and open it.
pub(crate) fn band(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool) -> bool {
    let w = ui.content_region_avail()[0];
    let on = touch(ui, &label(words, id), [w, size::BAND]);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::BAND, t::BUTTON_HOVER, t::BUTTON_PRESS));
    fill(&dl, on.min, [on.max[0], on.min[1] + 1.0], t::BAND_EDGE);
    fold_head(ui, &dl, &on, size::BAND, words, *open);
    let nw = ui.calc_text_size(note)[0];
    text(ui, &dl, on.max[0] - nw - space::EDGE, on.min[1], size::BAND, nw + 1.0, t::DIM, note);
    on.ring(&dl, false);
    folded(ui, &on, open)
}

fn fold_head(ui: &Ui, dl: &Paint, on: &Touch, h: f32, words: &str, open: bool) {
    let arrow = if open { Icon::Opened } else { Icon::Closed };
    icon::draw(ui, arrow, [on.min[0] + 3.0, on.min[1] + ((h - size::ICON) * 0.5).floor()]);
    let x = on.min[0] + 3.0 + size::ICON + 3.0;
    text(ui, dl, x, on.min[1], h, on.max[0] - x, t::TEXT, words);
}

fn folded(ui: &Ui, on: &Touch, open: &mut bool) -> bool {
    let was = *open;
    if on.clicked {
        *open = !*open;
    } else if on.key(ui, Key::RightArrow) {
        *open = true;
    } else if on.key(ui, Key::LeftArrow) {
        *open = false;
    }
    *open != was
}

/// What was done to a [`block`]'s header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockHit {
    Fold,
    /// The element's list was asked for.
    Pick,
    Add,
    Remove,
}

/// A tag block, or a struct (`element` `None`): its name, and for a block
/// the element shown, Add and Remove.
pub(crate) fn block(ui: &Ui, id: &str, words: &str, element: Option<&str>, open: &mut bool, off: Option<&str>) -> Option<BlockHit> {
    const PICK_W: f32 = 150.0;
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let tools = if element.is_some() { PICK_W + 2.0 * size::BUTTON + 3.0 * space::ICON + 3.0 } else { 0.0 };
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + size::BLOCK], t::WINDOW);
    let on = touch(ui, &label(words, id), [(w - tools).max(1.0), size::BLOCK]);
    fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::BAND, t::WINDOW));
    line(&dl, [x, y], [x + w, y + size::BLOCK], t::LINE);
    fold_head(ui, &dl, &on, size::BLOCK, words, *open);
    on.ring(&dl, false);
    let mut hit = folded(ui, &on, open).then_some(BlockHit::Fold);
    if let Some(element) = element {
        let word = ui.calc_text_size("block")[0];
        text(ui, &dl, on.max[0] - word - space::ICON, y, size::BLOCK, word + 1.0, t::DIM, "block");
        ui.set_cursor_screen_pos([x + w - tools, y + 2.0]);
        let shown = if element.is_empty() { "Empty" } else { element };
        let none = element.is_empty().then_some("The block has no elements");
        if Combo::new(&format!("{id}-element"), shown, PICK_W).off(none).face(ui).clicked {
            hit = Some(BlockHit::Pick);
        }
        for (icon, word, tip, does, why) in [
            (Icon::Add, "add", "Add an element", BlockHit::Add, off),
            (Icon::Close, "remove", "Remove this element", BlockHit::Remove, off.or(none)),
        ] {
            ui.same_line_with_spacing(0.0, space::ICON);
            if Tool::new(&format!("{id}-{word}"), icon, tip).side(size::FIELD).off(why).show(ui) {
                hit = Some(does);
            }
        }
        ui.set_cursor_screen_pos([x, y + size::BLOCK]);
        ui.dummy([0.0, 0.0]);
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::parse_hex;

    #[test]
    fn a_colour_is_typed_as_hex() {
        assert_eq!(parse_hex("#FF0000"), Some([1.0, 0.0, 0.0]));
        assert_eq!(parse_hex(" 00ff00 "), Some([0.0, 1.0, 0.0]));
        assert_eq!(parse_hex("#FFF"), None);
        assert_eq!(parse_hex("#GG0000"), None);
    }
}
