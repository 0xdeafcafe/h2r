//! Detailed menu rows and tile menus. The caller supplies command values
//! and choices, while the menu owns their hit boxes, marks and popup.

use dear_imgui_rs::{Key, StyleVar, Ui};

use super::super::audit::{self, CHEVRON, Kind};
use super::super::icon::{self, Icon};
use super::super::popup_anchor::{self, AnchoredPopup, Rect};
use super::super::tips::{Bound, Tip};
use super::super::tokens::{self as t, rich_menu::*, space};
use super::super::touch::{Touch, fill_value, touch};
use crate::{theme::{self, Chevron, Face, Press, ink, motion, on_select, paint}, ui::kit::words::caption_text, ui::kit::words::caption_width, ui::kit::icon::chevron_on, ui::kit::words::fit, ui::kit::words::fit_caption, ui::kit::touch::paint_face, ui::kit::words::text_top};

/// A menu button and its named list. `text` is the visible label.
pub(crate) fn menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<AnchoredPopup<'ui>> {
    menu_key(ui, text, id, tip, Bound::None)
}

/// A menu whose tip also gives the caller's shortcut.
pub(crate) fn menu_key<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str, key: Bound) -> Option<AnchoredPopup<'ui>> {
    drop_menu(ui, text, id, tip, key, || false)
}

/// A menu that can also open when a drag crosses its button.
pub(crate) fn drop_menu<'ui>(
    ui: &'ui Ui, text: &str, id: &str, does: &str, key: Bound, drag_over: impl FnOnce() -> bool,
) -> Option<AnchoredPopup<'ui>> {
    let label = format!("{text}###{id}");
    let list = format!("##{id}-list");
    let open = ui.is_popup_open(&list);
    let name = if text.is_empty() { "Menu" } else { text };
    let tip = Tip::new(name, if does.is_empty() { "Opens its menu" } else { does }).key(key);
    let on = menu_button(ui, &label, &tip, open);
    let shown = if text.is_empty() { CHEVRON.to_owned() } else { format!("{text} {CHEVRON}") };
    audit::record_shown(Kind::Menu, &label, &shown);
    if !open && crate::ui::kit::touch::disabled::off_now().is_none() && (on.clicked || on.key(ui, Key::DownArrow) || drag_over()) {
        ui.open_popup(&list);
    }
    popup_anchor::place_next_popup_against(ui, &list, Rect { min: on.min, max: on.max });
    super::begin_popup_inset(ui, &list, crate::ui::kit::tokens::density::space().window_padding)
}

/// The width of a menu button, including the spacing that follows it.
pub(crate) fn menu_width(ui: &Ui, text: &str) -> f32 {
    menu_button_width(ui, text, false) + ui.clone_style().item_spacing()[0]
}

/// Menu geometry shared by drawing, alignment and overflow.
pub(crate) fn menu_button_width(ui: &Ui, text: &str, has_dot: bool) -> f32 {
    if text.is_empty() {
        return crate::ui::kit::tokens::density::control_h();
    }
    let dot = if has_dot { MENU_MARK } else { 0.0 };
    ui.calc_text_size(text)[0] + 2.0 * crate::ui::kit::tokens::density::space().bar_control_pad + dot + MENU_ARROW_ROOM
}

fn menu_button(ui: &Ui, label: &str, tip: &Tip<'_>, open: bool) -> Touch {
    let text = label.split("##").next().unwrap_or(label).trim_end();
    let w = menu_button_width(ui, text, false);
    let h = crate::ui::kit::tokens::density::control_h().max(ui.calc_text_size(text)[1]);
    let on = touch(ui, label, [w, h], tip);
    let dl = theme::paint();
    let held = on.held || open;
    crate::ui::kit::touch::paint_face(&dl, on.min, on.max, Face::Bare, Press { selected: false, hovered: on.hovered, held });
    let pad = crate::ui::kit::tokens::density::space().bar_control_pad;
    let [x, y] = on.min;
    let colour = theme::eased_ink(t::DIM, t::TEXT, on.hovered, held);
    let ty = y + ((h - ui.calc_text_size(text)[1]) * 0.5).round();
    dl.add_text([x + pad, ty], theme::ink(colour), text);
    let half = MENU_ARROW_SIZE * 0.5;
    let cx = if text.is_empty() { x + w * 0.5 } else { on.max[0] - pad - half };
    icon::draw_on(ui, &dl, Icon::Down, [cx - half, y + h * 0.5 - half], MENU_ARROW_SIZE, 1.0);
    on.ring(ui, &dl, false);
    on
}

/// The mark beside a command in a detailed menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuMark {
    #[default]
    None,
    /// The place or choice in effect (the level open, where edits go):
    /// the selected fill and the accent rule.
    Current,
    /// A toggle that is on: a check at the right.
    Checked,
    /// A setting: a switch at the right, on or off. Picking it flips the
    /// setting and keeps the list open.
    Switch(bool),
}

/// One command of a rich menu ([`rich_menu`]): an icon, a title, a
/// one-line explainer of what it does, its shortcut and its mark. `key`
/// is what a pick answers with; `id` is its stable ID (`title###id`, the
/// label the probe and headless scripts find it by).
#[derive(Clone, Debug)]
pub struct MenuItem<K> {
    pub key: K,
    pub id: String,
    pub icon: &'static str,
    pub title: String,
    pub explain: String,
    pub shortcut: String,
    pub mark: MenuMark,
    /// The icon's colour (a type glyph's); the dim ink when None.
    pub colour: Option<[f32; 4]>,
    /// An option's value at the right, with a chevron ("" for none): the
    /// row opens a list of choices and keeps its menu open.
    pub value: String,
    /// Picking it leaves the menu open (it opens a list of its own).
    pub keep_open: bool,
    /// Why it is unavailable: the row fades and says this in place of
    /// its explainer.
    pub off: Option<String>,
    /// It opens a list of its own: a chevron at its right, and picking it
    /// leaves the menu open.
    pub submenu: bool,
}

impl<K> MenuItem<K> {
    pub fn new(key: K, id: impl Into<String>, icon: &'static str, title: impl Into<String>, explain: impl Into<String>) -> Self {
        Self {
            key,
            id: id.into(),
            icon,
            title: title.into(),
            explain: explain.into(),
            shortcut: String::new(),
            mark: MenuMark::None,
            colour: None,
            value: String::new(),
            keep_open: false,
            off: None,
            submenu: false,
        }
    }

    /// The icon in `colour` (a type glyph's).
    pub fn colour(mut self, colour: [f32; 4]) -> Self {
        self.colour = Some(colour);
        self
    }

    /// A switch at the right showing `on`.
    pub fn switch(mut self, on: bool) -> Self {
        self.mark = MenuMark::Switch(on);
        self
    }

    /// An option showing `value` at the right; it opens a list of its own.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self.keep_open = true;
        self
    }

    /// A row that opens a list of its own: the chevron at its right.
    pub fn submenu(mut self) -> Self {
        self.submenu = true;
        self.keep_open = true;
        self
    }

    /// Picking it leaves the menu open.
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }

    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = keys.into();
        self
    }

    /// Marked as the one in effect when `on`.
    pub fn current(mut self, on: bool) -> Self {
        if on {
            self.mark = MenuMark::Current;
        }
        self
    }

    /// Checked when `on` (a toggle).
    pub fn checked(mut self, on: bool) -> Self {
        if on {
            self.mark = MenuMark::Checked;
        }
        self
    }

    /// Unavailable, for `why`, when it is given.
    pub fn off(mut self, why: Option<impl Into<String>>) -> Self {
        self.off = why.map(Into::into);
        self
    }

    /// What the row's second line says: the reason it is off, else its
    /// explainer.
    pub fn line(&self) -> &str {
        self.off.as_deref().unwrap_or(&self.explain)
    }

    /// This item as a row of its menu.
    pub fn row(self) -> MenuRow<K> {
        MenuRow::Item(self)
    }

    /// The label the row is drawn under.
    pub fn label(&self) -> String {
        format!("{}###{}", self.title, self.id)
    }
}

/// A row of a rich menu.
#[derive(Clone, Debug)]
pub enum MenuRow<K> {
    /// A small caps label over the items after it.
    Group(String),
    /// A rule between groups.
    Rule,
    Item(MenuItem<K>),
}

impl<K> MenuRow<K> {
    pub fn group(label: impl Into<String>) -> Self {
        Self::Group(label.into())
    }
}

impl<K> From<MenuItem<K>> for MenuRow<K> {
    fn from(item: MenuItem<K>) -> Self {
        Self::Item(item)
    }
}

/// A [`menu`] whose list is rich rows (docs/apps/studio/design-standards.md,
/// "Menus"): each command with its icon, title, explainer, shortcut and
/// mark. `rows` runs only while the list is open. The key of the row
/// picked this frame; a pick closes the list.
pub fn rich_menu<K: Clone>(ui: &Ui, text: &str, id: &str, tip: &str, rows: impl FnOnce() -> Vec<MenuRow<K>>) -> Option<K> {
    let _popup = menu(ui, text, id, tip)?;
    rich_rows(ui, &rows(), false)
}

/// The width a rich list of `rows` takes, popup padding left out: as wide
/// as its widest title and explainer, at most [`MENU_MAX_W`] with
/// the padding.
pub fn rich_width<K>(ui: &Ui, rows: &[MenuRow<K>]) -> f32 {
    let mut text = 0.0f32;
    for row in rows {
        let MenuRow::Item(item) = row else { continue };
        let trail = if item.value.is_empty() {
            menu_row_trail(ui, &item.shortcut, item.mark == MenuMark::Checked, switch_of(item).is_some())
        } else {
            ui.calc_text_size(&item.value)[0] + MENU_ARROW_ROOM + MENU_GAP
        };
        text = text
            .max(ui.calc_text_size(&item.title)[0] + trail)
            .max(caption_width(ui, item.line()));
    }
    let natural = text + MENU_ICON_COL + 2.0 * MENU_PAD_X;
    let cap = MENU_MAX_W - 2.0 * crate::ui::kit::tokens::density::space().window_padding[0];
    natural.max(MENU_MIN_ROW_W).min(cap).ceil()
}

/// Draw `rows` in the open popup. With `fill`, rows take the popup's whole
/// width (a list given a fixed width); else the list is [`rich_width`].
/// The key of the row picked this frame; a pick closes the popup.
pub fn rich_rows<K: Clone>(ui: &Ui, rows: &[MenuRow<K>], fill: bool) -> Option<K> {
    let mut width = rich_width(ui, rows);
    if fill {
        width = width.max(ui.content_region_avail()[0]);
    }
    let spacing = ui.clone_style().item_spacing()[0];
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([spacing, 0.0]));
    let mut picked = None;
    let mut close = false;
    for row in rows {
        match row {
            MenuRow::Group(label) => menu_group(ui, label, width),
            MenuRow::Rule => menu_rule(ui, width),
            MenuRow::Item(item) => {
                if rich_row(ui, item, width) && picked.is_none() {
                    picked = Some(item.key.clone());
                    close = !item.keep_open && switch_of(item).is_none();
                }
            }
        }
    }
    if close {
        ui.close_current_popup();
    }
    picked
}

/// One rich row `width` wide at the cursor, for a list drawn row by row
/// (a row with a drop target or a control after it). Whether it was
/// picked; it closes nothing.
pub fn rich_row<K>(ui: &Ui, item: &MenuItem<K>, width: f32) -> bool {
    let look = MenuRowLook {
        icon: item.icon,
        title: &item.title,
        explain: item.line(),
        shortcut: &item.shortcut,
        current: item.mark == MenuMark::Current,
        checked: item.mark == MenuMark::Checked,
        colour: item.colour,
        switch: switch_of(item),
        value: &item.value,
        danger: false,
        submenu: item.submenu,
    };
    let _off = crate::ui::kit::touch::disabled::off(ui, item.off.as_deref());
    let keys = host_shell::words::keys(&item.shortcut);
    let tip = row_tip(&item.title, &item.explain, &keys);
    draw_row(ui, &item.label(), width, &look, &tip).0
}

/// A tile menu (docs/apps/studio/design-standards.md, "Menus"): `items` as icon
/// tiles, `columns` to a line, each its glyph in its ink over its title;
/// its explainer, or why it is off, is its tooltip. The key of the tile
/// picked this frame; a pick closes the popup.
pub fn rich_tiles<K: Clone>(ui: &Ui, items: &[MenuItem<K>], columns: usize) -> Option<K> {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([MENU_TILE_GAP, MENU_TILE_GAP]));
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        if i % columns.max(1) != 0 {
            ui.same_line();
        }
        let colour = item.colour.unwrap_or(t::DIM);
        let _off = crate::ui::kit::touch::disabled::off(ui, item.off.as_deref());
        let tip = row_tip(&item.title, &item.explain, "");
        let (clicked, _) = draw_tile(ui, &item.label(), (item.icon, colour), &item.title, item.mark == MenuMark::Current, &tip);
        if clicked && picked.is_none() {
            picked = Some(item.key.clone());
        }
    }
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}

/// A row's switch, when it is a setting.
fn switch_of<K>(item: &MenuItem<K>) -> Option<bool> {
    match item.mark {
        MenuMark::Switch(on) => Some(on),
        _ => None,
    }
}

/// One row of a menu (docs/apps/studio/design-standards.md, "Menus"): the
/// shared look of every menu item, a context menu's, a ⋯ menu's and the
/// shell's alike. An icon slot, the title, the key chord right-aligned and
/// dim, a check, a submenu chevron, the danger ink for a destructive
/// command, and the off state with its reason as the tooltip
/// ([`off`]). Built with [`MenuEntry::new`], drawn with [`MenuEntry::show`].
#[derive(Clone, Copy, Default)]
pub struct MenuEntry<'a> {
    /// The title, with a `##id` after it when two rows share one.
    pub label: &'a str,
    pub icon: &'a str,
    /// The chord as the shortcut table writes it (`app::shortcuts::text`),
    /// "" for none; drawn in the Mac's key glyphs.
    pub key: &'a str,
    pub why: Option<&'a str>,
    pub checked: bool,
    pub danger: bool,
}

impl<'a> MenuEntry<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, ..Self::default() }
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = icon;
        self
    }

    pub fn key(mut self, key: &'a str) -> Self {
        self.key = key;
        self
    }

    pub fn why(mut self, why: Option<&'a str>) -> Self {
        self.why = why;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// The title it shows and its icon: a label written `"{icon} Title"`
    /// gives its glyph to the icon slot.
    fn parts(&self) -> (&'a str, &'a str) {
        let title = self.label.split("##").next().unwrap_or(self.label);
        let mut chars = title.chars();
        match chars.next() {
            Some(c) if (0xe000..=0xf8ff).contains(&u32::from(c)) && self.icon.is_empty() => {
                let glyph = &title[..c.len_utf8()];
                (title[c.len_utf8()..].trim_start(), glyph)
            }
            _ => (title, self.icon),
        }
    }

    /// The row at the cursor, as wide as the menu: whether it was picked
    /// (never while off). A pick closes the menu.
    pub fn show(&self, ui: &Ui) -> bool {
        let (title, glyph) = self.parts();
        let natural = 2.0 * MENU_PAD_X
            + MENU_ICON_COL
            + ui.calc_text_size(title)[0]
            + menu_row_trail(ui, self.key, self.checked, false);
        let width = natural.max(ui.content_region_avail()[0]).max(MENU_MIN_ROW_W).ceil();
        let look = MenuRowLook {
            icon: glyph,
            title,
            explain: "",
            shortcut: self.key,
            current: false,
            checked: self.checked,
            colour: None,
            switch: None,
            value: "",
            danger: self.danger,
            submenu: false,
        };
        let id = format!("{}###menu-{}", title, self.label);
        let picked = {
            let _off = crate::ui::kit::touch::disabled::off(ui, self.why);
            menu_row(ui, &id, width, &look).0
        };
        if picked {
            ui.close_current_popup();
        }
        picked
    }
}

/// A menu item that may be off ([`MenuEntry`]): `shortcut` the chord as
/// the shortcut table writes it, `selected` its check, `why` the reason it
/// is off. Whether it was picked. Every menu item goes through here or
/// [`MenuEntry`] (`every_disabled_site_says_why`).
pub fn menu_item(ui: &Ui, label: impl AsRef<str>, shortcut: Option<&str>, selected: bool, why: Option<&str>) -> bool {
    MenuEntry::new(label.as_ref()).key(shortcut.unwrap_or("")).checked(selected).why(why).show(ui)
}

/// What one rich menu row shows (`rich_rows`).
pub(crate) struct MenuRowLook<'a> {
    pub icon: &'a str,
    pub title: &'a str,
    /// One muted line under the title ("" for none).
    pub explain: &'a str,
    /// The key chord at the right ("" for none).
    pub shortcut: &'a str,
    /// The place or choice in effect: the selected fill and the accent rule.
    pub current: bool,
    /// A toggle that is on: the check at the right.
    pub checked: bool,
    /// The icon's ink (a type glyph's colour); dim at rest when None.
    pub colour: Option<[f32; 4]>,
    /// A setting's switch at the right, on or off.
    pub switch: Option<bool>,
    /// An option's value at the right, before a chevron ("" for none).
    pub value: &'a str,
    /// A destructive command (Delete, Close without saving): its title and
    /// icon in the error ink.
    pub danger: bool,
    /// A row that opens a submenu: the chevron at its right.
    pub submenu: bool,
}

/// The room a rich row's right side takes: its shortcut and its check,
/// with the gap before them.
fn menu_row_trail(ui: &Ui, shortcut: &str, checked: bool, switch: bool) -> f32 {
    let mut w = 0.0;
    if !shortcut.is_empty() {
        w += ui.calc_text_size(host_shell::words::keys(shortcut))[0];
    }
    if switch {
        w += MENU_SWITCH_W + if shortcut.is_empty() { 0.0 } else { space::WORD };
    }
    if checked {
        w += ui.calc_text_size(theme::icon::CHECK)[0] + if shortcut.is_empty() { 0.0 } else { space::WORD };
    }
    if w > 0.0 { w + MENU_GAP } else { 0.0 }
}

/// A rich menu row `width` wide at the cursor: the icon, the title, the
/// explainer under it, the shortcut and check at the right, the hover and
/// selected fills. `label` is its ID (and what the probe reads). A
/// disabled block fades all of it. Whether it was clicked, and whether
/// the title or explainer was cut to fit.
pub(crate) fn menu_row(ui: &Ui, label: &str, width: f32, row: &MenuRowLook<'_>) -> (bool, bool) {
    let keys = host_shell::words::keys(row.shortcut);
    let tip = row_tip(row.title, row.explain, &keys);
    draw_row(ui, label, width, row, &tip)
}

fn row_tip<'a>(title: &'a str, does: &'a str, keys: &'a str) -> Tip<'a> {
    Tip::new(if title.is_empty() { "Menu item" } else { title }, does).note(keys)
}

fn caption_line(ui: &Ui) -> f32 {
    let _font = crate::ui::kit::words::push_caption(ui);
    ui.text_line_height()
}

fn draw_row(ui: &Ui, label: &str, width: f32, row: &MenuRowLook<'_>, tip: &Tip<'_>) -> (bool, bool) {
    let _paint = crate::paint_probe::role("menu-item");
    let h = if row.explain.is_empty() { MENU_ROW_H_BARE } else { MENU_ROW_H };
    let (hit, body) = super::reaching(ui, [width, h], |size| touch(ui, label, size, &Tip { row: true, ..*tip }));
    let Touch { hovered, held, .. } = hit;
    let [x, y] = body.min;
    let dl = paint();
    let off = crate::ui::kit::touch::disabled::off_now().is_some();
    let sel = row.current;
    // The faces of a menu row, at once: see `MenuRow::show_row`.
    let face = match (sel, held && !off, hovered && !off) {
        (true, ..) => Some(t::SELECTED),
        (_, true, _) => Some(theme::RULE),
        (_, _, true) => Some(t::MENU_HOVER),
        _ => None,
    };
    if let Some(face) = face {
        fill_value(&dl, hit.min, hit.max, theme::look_colour(face));
    }
    let lift = |rest, over| if hovered || held { over } else { rest };
    {
        let _icon = crate::ui::kit::icon::font_size(ui, MENU_ICON_SIZE);
        let top = y + ((h - MENU_ICON_SIZE) * 0.5).round();
        let colour = if row.danger {
            t::ERROR
        } else {
            row.colour.unwrap_or(if row.current { t::TEXT } else { lift(t::DIM, t::TEXT) })
        };
        dl.add_text([x + MENU_PAD_X, top], ink(on_select(sel, colour)), row.icon);
    }
    let left = x + MENU_PAD_X + MENU_ICON_COL;
    let trail = if row.submenu {
        MENU_GAP + MENU_SUBMENU_ROOM
    } else if row.value.is_empty() {
        menu_row_trail(ui, row.shortcut, row.checked, row.switch.is_some())
    } else {
        ui.calc_text_size(row.value)[0] + MENU_ARROW_ROOM + MENU_GAP
    };
    let room = (x + width - MENU_PAD_X - left).max(0.0);
    let line = ui.text_line_height();
    let title_y = if row.explain.is_empty() {
        text_top(ui, y, h)
    } else {
        y + ((h - line - space::ICON - caption_line(ui)) * 0.5).round()
    };
    let title = fit(ui, row.title, (room - trail).max(0.0));
    dl.add_text([left, title_y], ink(on_select(sel, if row.danger { t::ERROR } else { t::TEXT })), &title);
    let mut cut = title != row.title;
    if !row.explain.is_empty() {
        let explain = fit_caption(ui, row.explain, room);
        cut |= explain != row.explain;
        // A row that is off says why in place of its explainer: the fade
        // stays on the command, the reason keeps readable ink.
        let why = if off { theme::look_colour(on_select(sel, theme::FAINT)) } else { ink(on_select(sel, t::DIM)) };
        caption_text(ui, &dl, [left, title_y + line + space::ICON], why, &explain);
    }
    let mut right = x + width - MENU_PAD_X;
    if row.checked {
        let w = ui.calc_text_size(theme::icon::CHECK)[0];
        right -= w;
        dl.add_text([right, title_y], ink(on_select(sel, t::ACCENT)), theme::icon::CHECK);
        right -= space::WORD;
    }
    if let Some(on) = row.switch {
        right -= MENU_SWITCH_W;
        let top = y + ((h - MENU_SWITCH_H) * 0.5).round();
        let (a, b) = ([right, top], [right + MENU_SWITCH_W, top + MENU_SWITCH_H]);
        // The knob slides across as the track fills.
        let along = motion::slide_ui(ui, motion::salted(ui.item_id().raw(), 3), if on { 1.0 } else { 0.0 }, theme::ANIM_SWITCH);
        dl.add_rect(a, b, ink(motion::blend(t::FIELD, if sel { theme::SELECT_PRESS } else { t::SELECTED }, along))).filled(true).build();
        let edge = motion::blend(lift(theme::BOX_HOVER, t::DIM), t::ON_SELECTED, if sel { 1.0 } else { 0.0 });
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], ink(edge)).build();
        let knob = a[0] + SWITCH_INSET + (MENU_SWITCH_W - MENU_SWITCH_H) * along;
        let size = MENU_SWITCH_H - 2.0 * SWITCH_INSET;
        dl.add_rect([knob, a[1] + SWITCH_INSET], [knob + size, a[1] + SWITCH_INSET + size], ink(motion::blend(t::DIM, t::ON_SELECTED, along))).filled(true).build();
        right -= space::WORD;
    }
    if row.submenu {
        chevron_on(&dl, [right - 4.0, title_y + line * 0.5], Chevron::Right, space::WORD, on_select(sel, t::DIM));
    } else if !row.value.is_empty() {
        let w = ui.calc_text_size(row.value)[0];
        chevron_on(&dl, [right - 5.0, text_top(ui, y, h) + line * 0.5], Chevron::Down, space::WORD, on_select(sel, t::DIM));
        dl.add_text([right - MENU_ARROW_ROOM - w, text_top(ui, y, h)], ink(on_select(sel, t::TEXT)), row.value);
    } else if !row.shortcut.is_empty() {
        // The chord in the text size and dim ink, as the bar's ⌘K reads:
        // the key glyphs are too small to read in the caption font.
        let keys = host_shell::words::keys(row.shortcut);
        let w = ui.calc_text_size(&keys)[0];
        dl.add_text([right - w, title_y], ink(on_select(sel, lift(t::DIM, t::LABEL))), &keys);
    }
    hit.ring(ui, &dl, sel);
    (hit.clicked && !off, cut)
}

/// A rich menu's group label: small caps in the caption font, faint, with
/// room above it unless it opens the menu.
pub(crate) fn menu_group(ui: &Ui, label: &str, width: f32) {
    let first = ui.cursor_pos()[1] <= ui.clone_style().window_padding()[1] + 1.0;
    let above = if first { space::ICON } else { space::WORD };
    let cap = caption_line(ui);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, above + cap + space::ICON]);
    caption_text(ui, &paint(), [x + MENU_PAD_X, y + above], ink(theme::FAINT), &label.to_uppercase());
}

/// A rich menu's separator: a 1 pt rule with room on each side.
pub(crate) fn menu_rule(ui: &Ui, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, MENU_RULE_H]);
    let mid = y + MENU_RULE_H * 0.5;
    paint().add_line([x + MENU_PAD_X, mid], [x + width - MENU_PAD_X, mid], ink(t::LINE)).build();
}

/// An icon tile at the cursor: a large glyph in its ink over the title,
/// the selected fill when `current`. `label` is its
/// ID. Whether it was clicked, and whether the title was cut to fit.
pub(crate) fn menu_tile(ui: &Ui, label: &str, glyph: (&str, [f32; 4]), title: &str, current: bool) -> (bool, bool) {
    let tip = row_tip(title, "Selects this option", "");
    draw_tile(ui, label, glyph, title, current, &tip)
}

fn draw_tile(ui: &Ui, label: &str, glyph: (&str, [f32; 4]), title: &str, current: bool, tip: &Tip<'_>) -> (bool, bool) {
    let (w, h) = (MENU_TILE_W, MENU_TILE_H);
    let hit = touch(ui, label, [w, h], tip);
    let [x, y] = hit.min;
    let dl = paint();
    paint_face(&dl, hit.min, hit.max, Face::Well, Press { selected: current, hovered: hit.hovered, held: hit.held });
    {
        let _icon = crate::ui::kit::icon::font_size(ui, MENU_TILE_ICON);
        let size = ui.calc_text_size(glyph.0);
        dl.add_text([(x + (w - size[0]) * 0.5).round(), y + MENU_TILE_INSET], ink(on_select(current, glyph.1)), glyph.0);
    }
    let shown = fit(ui, title, w - MENU_TILE_INSET);
    let tw = ui.calc_text_size(&shown)[0];
    dl.add_text([(x + (w - tw) * 0.5).round(), y + h - MENU_TILE_INSET - ui.text_line_height()], ink(t::TEXT), &shown);
    hit.ring(ui, &dl, current);
    (hit.clicked && crate::ui::kit::touch::disabled::off_now().is_none(), shown != title)
}
