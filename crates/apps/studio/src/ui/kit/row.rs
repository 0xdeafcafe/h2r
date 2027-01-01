//! Rows: a tree's and a list's, and a table's head and rows.

pub(crate) mod facts;
mod grid;
pub(crate) mod links;
pub(crate) mod tree;
pub(super) use grid::RowGrid;
pub(crate) use grid::Rows;

use dear_imgui_rs::{
    Key, MouseButton, SelectableFlags, StyleColor, StyleVar, TableColumnFlags,
    TableColumnWidth, TableFlags, TableOptions, TableRowFlags, TableToken, TextureId, Ui,
};

use super::button::{Button, Tool};
use super::field::Change;
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::tips::{self, Bound, Tip};
use super::touch::{Touch, aside, cut_to, end_at, fill, label, line, mid, over, text, tight, touch};
use crate::theme;

const ROW_HOVER: [f32; 4] = t::ROW_HOVER;
pub(super) const CELL_LINE: [f32; 4] = t::CELL_LINE;
pub(super) const DISABLED_ICON: f32 = 0.45;

/// Whether the row uses the active selection colours.
pub(super) fn row_lit(on: &Touch, selected: bool, focused: bool) -> bool {
    on.held || (selected && focused)
}

pub(super) fn row_fill(on: &Touch, selected: bool, focused: bool) -> [f32; 4] {
    if row_lit(on, selected, focused) {
        return t::SELECTED;
    }
    let [rest, hover, pressed] = row_colours(selected, focused);
    on.at_once(rest, hover, pressed)
}

pub(super) fn row_colours(selected: bool, focused: bool) -> [[f32; 4]; 3] {
    match (selected, focused) {
        (true, true) => [t::SELECTED; 3],
        (true, false) => [t::SELECTED_IDLE, t::SELECTED_IDLE, t::SELECTED],
        (false, _) => [theme::FLAT_BUTTON, ROW_HOVER, t::SELECTED],
    }
}

/// A list or tree row's left inset.
pub(crate) fn row_inset() -> f32 {
    space::icon()
}

/// Reserve a row for a section label in a clipped list.
pub(crate) fn list_heading_space(ui: &Ui) {
    tight(ui, || ui.dummy([ui.content_region_avail()[0].max(1.0), crate::ui::kit::tokens::density::row_h()]));
}

/// When disabled while focused, the old keyboard ring and its actions go too.
fn row_touch(ui: &Ui, id: &str, width: f32, tip: &Tip<'_>, disabled: bool) -> Touch {
    row_target(ui, id, width, size::row(), tip, disabled)
}

fn row_target(ui: &Ui, id: &str, width: f32, height: f32, tip: &Tip<'_>, disabled: bool) -> Touch {
    let on = tight(ui, || touch(ui, id, [width, height], tip));
    if disabled {
        Touch { min: on.min, max: on.max, id: on.id, ..Touch::default() }
    } else {
        on
    }
}

/// The colours of a row's words and of its note.
fn inks(lit: bool, dim: bool, change: Change) -> [[f32; 4]; 2] {
    match (lit, dim, change) {
        (true, ..) => [t::ON_SELECTED, t::ON_SELECTED_NOTE],
        (_, true, _) => [t::DIM; 2],
        (_, _, Change::Level) => [t::GOLD; 2],
        _ => [t::TEXT, t::DIM],
    }
}

/// What was done to a [`Row`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowHit {
    pub clicked: bool,
    /// Double-clicked, or Enter: open it.
    pub opened: bool,
    /// Its arrow, or Left and Right: fold or open its rows to this.
    pub fold: Option<bool>,
    /// The square at its right was pressed (hide, lock).
    pub trail: bool,
    /// F2, or a click on the name of one already selected: rename it.
    pub rename: bool,
    pub at: Touch,
    pub extent: [[f32; 2]; 2],
    pub link: Option<Touch>,
}

/// A row of a tree or a list.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Row<'a> {
    id: &'a str,
    label: Option<&'a str>,
    words: &'a str,
    icon: Option<Icon>,
    picture: Option<TextureId>,
    picture_pixels: Option<[u32; 2]>,
    cutout: Option<(TextureId, [f32; 2])>,
    /// The picture of a weapon, and its place.
    mark: Option<(super::weapon_mark::Mark, [f32; 2])>,
    art_side: Option<f32>,
    enlarge: bool,
    picture_slot: bool,
    picture_size: Option<[f32; 2]>,
    tick: Option<bool>,
    swatch: Option<([f32; 4], [f32; 2])>,
    of: &'a str,
    note: &'a str,
    /// The colour of the note, where it is a state.
    note_ink: Option<[f32; 4]>,
    depth: usize,
    open: Option<bool>,
    list: bool,
    selected: bool,
    focused: bool,
    changed: bool,
    change: Change,
    dim: bool,
    link: bool,
    pitch: Option<f32>,
    subtitle: Option<&'a str>,
    /// The second line asks to be looked at.
    subtitle_warns: bool,
    /// A line under the second, and whether it asks to be looked at.
    third: Option<(&'a str, bool)>,
    strong: bool,
    /// An icon in the place of its note.
    sign: Option<Icon>,
    role_width: Option<f32>,
    picker: bool,
    landscape: bool,
    trail: Option<(Icon, &'a str, &'a str)>,
    trail_waits: bool,
    hidden_eye: bool,
    link_handle: bool,
    does: &'a str,
    /// It is not there to be pressed ([`Row::says`]).
    only_says: bool,
    off: Option<&'a str>,
}

impl<'a> Row<'a> {
    pub(crate) fn new(id: &'a str, words: &'a str) -> Self {
        Self { id, words, focused: true, list: true, ..Self::default() }
    }

    /// A named row with an existing Dear ImGui label, including its ID.
    pub(crate) fn from_label(label: &'a str) -> Self {
        let (words, id) = label.split_once("###").or_else(|| label.split_once("##")).unwrap_or((label, label));
        Self { label: Some(label), ..Self::new(id, words) }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Keep a link's usual ink until the row is selected or disabled.
    pub(crate) fn link(mut self) -> Self {
        self.link = true;
        self
    }

    /// A named slot, fact or file row. Trees and ordinary lists stay dense.
    pub(crate) fn pitch(mut self, pitch: f32) -> Self {
        self.pitch = Some(pitch);
        self
    }

    /// A second line under the name, independent of the trailing action.
    pub(crate) fn subtitle(mut self, words: &'a str) -> Self {
        self.subtitle = Some(words);
        self.pitch(size::TWO_LINE_ROW)
    }

    /// Its second line says what is not as it is here.
    pub(crate) fn warns(mut self) -> Self {
        self.subtitle_warns = true;
        self
    }

    /// A third line, for a tall row: how it stands. `warns` when that asks to
    /// be looked at.
    pub(crate) fn third(mut self, words: &'a str, warns: bool) -> Self {
        self.third = Some((words, warns));
        self
    }

    /// The head of what is under it: its name stands out.
    pub(crate) fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    /// How it stands, as an icon at its right that is not pressed. The
    /// tooltip says it in words.
    pub(crate) fn sign(mut self, icon: Icon, says: &'a str) -> Self {
        (self.sign, self.note) = (Some(icon), says);
        self
    }

    /// A trailing note that starts in the same column on every row.
    pub(crate) fn role(mut self, words: &'a str, width: f32) -> Self {
        self.role_width = Some(width);
        self.note(words)
    }

    /// A small picture of it in the place of its icon, when there is one.
    pub(crate) fn picture(mut self, picture: Option<TextureId>) -> Self {
        self.picture_slot = true;
        self.picture = picture;
        self.picture_pixels = None;
        self
    }

    /// A wider thumbnail in a row whose pitch is chosen separately.
    pub(crate) fn picture_in(mut self, picture: Option<TextureId>, size: [f32; 2]) -> Self {
        self.picture_size = Some(size);
        self.picture(picture)
    }

    /// The icon of a tag's class, or the game's own glyph of the item it is.
    pub(crate) fn tag(self, group: map::FourCC, path: &str) -> Self {
        let mark = super::weapon_mark::listed(&tags::defs::fourcc_text(group), path);
        self.icon(crate::ui::tags::class::icon(group)).mark_in(mark, super::weapon_mark::NARROW)
    }

    /// The picture of the weapon it names, in a wider place than its icon's.
    pub(crate) fn mark(self, mark: Option<super::weapon_mark::Mark>) -> Self {
        self.mark_in(mark, super::weapon_mark::SLOT)
    }

    /// As [`Row::mark`], in a place `slot` wide and high.
    pub(crate) fn mark_in(mut self, mark: Option<super::weapon_mark::Mark>, slot: [f32; 2]) -> Self {
        self.mark = mark.map(|mark| (mark, slot));
        self
    }

    /// Keep the source dimensions so the landscape well crops to fill.
    pub(crate) fn photo(self, picture: Option<super::card::Shown>) -> Self {
        let mut row = self.picture(picture.map(|p| p.0));
        row.picture_pixels = picture.map(|p| p.1);
        row
    }

    /// An object silhouette occupies one row square, without a frame or
    /// backing. Its kind's icon takes the same place until it is ready.
    pub(crate) fn cutout(mut self, picture: Option<(TextureId, [f32; 2])>) -> Self {
        self.picture_slot = true;
        self.cutout = picture;
        self
    }

    /// Artwork is the subject of this row. Give it a larger, unframed
    /// square and keep the selection outlined while another pane has focus.
    pub(crate) fn artwork(mut self, picture: Option<(TextureId, [f32; 2])>, side: f32) -> Self {
        self.art_side = Some(side);
        self.cutout(picture).pitch(size::ART_ROW)
    }

    /// Keep a thumbnail in the row and show the picture at reading size on hover.
    pub(crate) fn thumbnail(mut self, picture: Option<TextureId>) -> Self {
        self.enlarge = true;
        self.picture(picture)
    }

    /// A tick before all else: a press anywhere on the row, or Space, is a
    /// click, which is the caller's to flip it with.
    pub(crate) fn tick(mut self, on: bool) -> Self {
        self.tick = Some(on);
        self
    }

    /// A box of a colour, as the screen shows it, before its name.
    pub(crate) fn swatch(self, ink: [f32; 3]) -> Self {
        self.swatch_in(ink, [size::ICON; 2])
    }

    pub(crate) fn swatch_in(mut self, [r, g, b]: [f32; 3], picture: [f32; 2]) -> Self {
        self.swatch = Some(([r, g, b, 1.0], picture));
        self
    }

    /// Dim words after its name: whose it is, of several with that name.
    pub(crate) fn of(mut self, of: &'a str) -> Self {
        self.of = of;
        self
    }

    /// Words at its right: a count, a class.
    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// A state at its right, in the state's colour.
    pub(crate) fn state(mut self, word: &'a str, ink: [f32; 4]) -> Self {
        (self.note, self.note_ink) = (word, Some(ink));
        self
    }

    /// How deep it is in its tree, and whether its own rows are open
    /// (`None`: it has none).
    pub(crate) fn tree(mut self, depth: usize, open: Option<bool>) -> Self {
        (self.depth, self.open, self.list) = (depth, open, false);
        self
    }

    /// A list's row: no room is kept for an arrow.
    pub(crate) fn list(mut self) -> Self {
        self.list = true;
        self
    }

    /// Selected, and whether its pane has the keyboard.
    pub(crate) fn selected(mut self, selected: bool, focused: bool) -> Self {
        (self.selected, self.focused) = (selected, focused);
        self
    }

    pub(crate) fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    /// It is a value set for the open level alone: its words are gold, as
    /// the field's edge is ([`legend`]).
    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    /// Hidden in the picture, or not of this level: its words are dim.
    pub(crate) fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    /// What it is, for its tooltip.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    /// With `nothing` under it, a press on it has nothing to open.
    pub(crate) fn holds_nothing(mut self, nothing: bool) -> Self {
        self.only_says |= nothing;
        self
    }

    /// Shows a row that only says something: a press on it is nobody's.
    pub(crate) fn says(mut self, ui: &Ui) {
        self.only_says = true;
        self.show(ui);
    }

    /// An icon at its right that is pressed: its name and what it does.
    pub(crate) fn trail(mut self, icon: Icon, name: &'a str, does: &'a str) -> Self {
        self.trail = Some((icon, name, does));
        self
    }

    /// The same, seen only while the pointer or the keyboard is on the row.
    pub(crate) fn trail_on_hover(mut self, icon: Icon, name: &'a str, does: &'a str) -> Self {
        self.trail_waits = true;
        self.trail(icon, name, does)
    }

    /// An eye appears on hover or keyboard focus and stays struck out while off.
    pub(crate) fn eye(mut self, shown: bool, name: &'a str, does: &'a str) -> Self {
        self.hidden_eye = !shown;
        self.trail_waits = shown;
        self.trail(Icon::Show, name, does)
    }

    pub(crate) fn link_handle(mut self, on: bool) -> Self {
        self.link_handle = on;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Draw it across `ui`'s width.
    pub(crate) fn show(&self, ui: &Ui) -> RowHit {
        self.show_width(ui, ui.content_region_avail()[0])
    }

    /// Draw a row in the part of the window's width kept for its list.
    pub(crate) fn show_width(&self, ui: &Ui, width: f32) -> RowHit {
        let height = if self.list { self.pitch.unwrap_or_else(size::row) } else { size::TREE_ROW };
        self.show_sized(ui, width, height, None)
    }

    pub(super) fn pick(&self, ui: &Ui) -> RowHit {
        Self { picker: true, ..*self }.show_sized(ui, ui.content_region_avail()[0], size::dialog_row(), None)
    }

    pub(super) fn pick_kind(&self, ui: &Ui) -> RowHit {
        Self { picker: true, ..*self }.show_sized(ui, ui.content_region_avail()[0], size::DIALOG_KIND_ROW, None)
    }

    /// An Open choice whose owner also handles the row's context menu.
    pub(in crate::ui) fn pick_picture(&self, ui: &Ui) -> RowHit {
        Self { landscape: true, ..*self }.pick_kind(ui)
    }

    fn show_sized(&self, ui: &Ui, width: f32, height: f32, selection: Option<SelectableFlags>) -> RowHit {
        let _alpha = self.off.map(|_| ui.push_style_var(StyleVar::DisabledAlpha(1.0)));
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let disabled = self.off.is_some() || crate::ui::kit::touch::disabled::off_now().is_some() || (selection.is_none() && crate::ui::kit::field::state::read_only_now());
        let [x, y] = ui.cursor_screen_pos();
        let w = width.min(ui.content_region_avail()[0]).max(1.0);
        let picking = self.picker;
        let rows = Rows::here(ui).unwrap_or_else(|| {
            // A standalone editable row can gain an action on selection.
            if picking || selection.is_some() { Rows::default() } else { Rows::default().actions() }
        });
        // A tick can fill the icon square by itself. With artwork it
        // occupies the preceding square, including during texture upload.
        let leading_tick = self.tick.is_some() && (self.icon.is_some() || self.picture_slot || self.swatch.is_some());
        let level = rows.level(self.depth, self.list) + usize::from(leading_tick);
        let action = if self.trail.is_some() { size::row() } else { rows.action_width() };
        let gutter = if !self.list && rows.linked { links::GUTTER.min(w * 0.25) } else { 0.0 };
        let mut grid = if self.list { RowGrid::new(ui, x, w, level, action) } else { RowGrid::tree(ui, x, w - gutter, level, action) };
        if self.landscape || self.art_side.is_some() {
            grid.icon = x + space::EDGE;
        }
        let photo = self.landscape && grid.value - grid.icon >= size::OPEN_PICTURE[0] + space::WORD + size::ICON;
        let plain = self.list && Rows::here(ui).is_none() && self.icon.is_none() && !self.picture_slot
            && self.swatch.is_none() && self.tick.is_none() && self.open.is_none();
        if let Some(side) = self.art_side {
            grid.name = grid.icon + side + space::WORD;
        } else if self.landscape {
            let slot = if photo { size::OPEN_PICTURE[0] } else { size::ICON };
            grid.name = grid.icon + slot + space::WORD;
        } else if let Some([wide, _]) = self.swatch.map(|(_, picture)| picture).or(self.picture_size).or(self.mark.map(|(_, slot)| slot)) {
            grid.name += wide - size::ICON;
        } else if plain {
            grid.name = x + space::edge();
        } else if !self.list && self.icon.is_none() && !self.picture_slot && self.swatch.is_none() && self.tick.is_none() {
            // A branch with no picture: its name starts where one would.
            grid.name = grid.icon;
        }
        let trail = self.trail.is_some() && grid.end > grid.action;
        let item = self.label.map_or_else(|| std::borrow::Cow::Owned(label(self.words, self.id)), std::borrow::Cow::Borrowed);
        let tip = Tip::new(if self.words.is_empty() { "Choice" } else { self.words }, self.does).note(self.note).row().taken(self.selected);
        let tip = if self.only_says { tip.only_says() } else { tip };
        let tip = if self.enlarge { tip.picture(self.picture) } else { tip };
        let ink = ui.style_color(StyleColor::Text);
        let natural = selection.is_some() && width == 0.0;
        let on = if let Some(flags) = selection {
            let _text = ui.push_style_color(StyleColor::Text, theme::FLAT_BUTTON);
            let _disabled = ui.push_style_color(StyleColor::TextDisabled, theme::FLAT_BUTTON);
            let _rest = ui.push_style_color(StyleColor::Header, theme::FLAT_BUTTON);
            let _hover = ui.push_style_color(StyleColor::HeaderHovered, theme::FLAT_BUTTON);
            let _held = ui.push_style_color(StyleColor::HeaderActive, theme::FLAT_BUTTON);
            let _ring = ui.push_style_color(StyleColor::NavCursor, theme::FLAT_BUTTON);
            let width = if natural { 0.0 } else { w };
            tight(ui, || selectable(ui, &item, self.selected, [width, height], flags, &tip.key(Bound::Focused("Return"))))
        } else {
            let on = row_target(ui, &item, if trail { grid.action - x } else { w - gutter }, height, &tip, disabled);
            crate::ui::interact::copy_row(ui, &[self.words]);
            on
        };
        let a = [x, y];
        let b = [if natural { on.max[0] } else { x + w }, y + height];
        if natural {
            natural_room(x + ui.calc_text_size(self.words)[0] + 2.0 * space::word());
            grid = RowGrid::at(x, b[0], 0, 0.0);
            grid.name = x + space::word();
        }
        let dl = theme::paint();
        let _paint = crate::paint_probe::role("list-row");
        let face = Touch { hovered: on.hovered || (!disabled && trail && over(ui, [on.max[0], y], b)), ..on };
        let outlined = !disabled && self.art_side.is_some() && self.selected;
        let lit = !disabled && !outlined && row_lit(&on, self.selected, self.focused);
        if !self.list {
            let branch = RowGrid::tree(ui, x, w - gutter, rows.level(self.depth, false), action);
            tree::visit(self.depth, y, height, branch, self.open, self.selected);
        }
        if outlined {
            fill(&dl, a, b, t::VALUE);
            line(&dl, a, b, t::LINK);
        } else if !self.list && !picking {
            let rest = match (self.depth, self.open) {
                (1, Some(true)) => t::TREE_OPEN,
                (2, _) => t::TREE_DEPTH_TWO,
                (3.., _) => t::TREE_DEPTH_DEEP,
                _ => theme::FLAT_BUTTON,
            };
            let colour = if lit || self.selected { row_fill(&face, self.selected, self.focused) } else {
                face.at_once(rest, t::TREE_HOVER, t::SELECTED)
            };
            fill(&dl, a, b, colour);
        } else if !disabled {
            fill(&dl, a, b, if picking && lit && !self.landscape { t::DIALOG_PICK } else { row_fill(&face, self.selected, self.focused) });
        }
        if self.landscape {
            fill(&dl, [x, b[1] - size::DIALOG_BORDER], b, t::ROW_LINE);
        }
        let mut paint = || {
            let [label_ink, note_ink] = if selection.is_some() {
                [theme::on_select(lit, ink), theme::on_select(lit, t::DIM)]
            } else if disabled {
                [t::DISABLED; 2]
            } else if self.link && !lit {
                [t::LINK, t::DIM]
            } else {
                inks(lit, self.dim, self.change)
            };
            let note_ink = self.note_ink.filter(|_| !lit && !disabled).unwrap_or(note_ink);
            let icon_alpha = if disabled { DISABLED_ICON } else if self.dim && !lit { 0.5 } else { 1.0 };
            let mut hit = RowHit { clicked: on.clicked, at: on, extent: [[x, y], b], ..RowHit::default() };
            let requested = crate::paint_probe::pose::anchor(self.id, self.words, [y, b[1]], self.open);
            hit.fold = requested.filter(|open| Some(*open) != self.open);
            let icon_y = mid(y, height, size::ICON);
            let clip = (grid.name > grid.value).then(|| dl.clip(a, [grid.action, b[1]]));
            let on_arrow = self.open.is_some() && (grid.arrow..grid.icon).contains(&ui.io().mouse_pos()[0]);
            if let Some(open) = self.open {
                icon::on_face(ui, if open { Icon::Opened } else { Icon::Closed }, [grid.arrow, icon_y], size::ICON, icon_alpha, lit);
                if on.clicked && on_arrow && ui.is_mouse_released(MouseButton::Left) {
                    hit.fold = Some(!open);
                    hit.clicked = false;
                }
                if on.key(ui, Key::RightArrow) && !open {
                    hit.fold = Some(true);
                } else if on.key(ui, Key::LeftArrow) && open {
                    hit.fold = Some(false);
                }
            }
            if let Some(ticked) = self.tick {
                let _faint = disabled.then(|| ui.push_style_var(StyleVar::Alpha(theme::ink(t::TEXT)[3] * DISABLED_ICON)));
                let tick_ink = if on.held { t::ACCENT } else if face.hovered { t::TEXT } else { t::DIM };
                let tick_x = if leading_tick { grid.arrow } else { grid.icon };
                super::button::tick_face(&dl, [mid(tick_x, size::ICON, size::CHECK), mid(y, height, size::CHECK)], ticked, tick_ink);
            }
            let art = self.swatch.map_or_else(
                || if photo && self.picture.is_some() { size::OPEN_PICTURE } else { self.picture_size.filter(|_| self.picture.is_some()).unwrap_or([size::ICON; 2]) },
                |(_, picture)| picture,
            );
            let art = self.art_side.filter(|_| self.cutout.is_some()).map_or(art, |side| [side; 2]);
            let slot = self.art_side.unwrap_or_else(|| if photo { size::OPEN_PICTURE[0] } else { self.picture_size.map_or(art[0], |size| size[0]) });
            let a = [mid(grid.icon, slot, art[0]), mid(y, height, art[1])];
            let b_icon = [a[0] + art[0], a[1] + art[1]];
            if let Some((ink, _)) = self.swatch {
                super::touch::fill_value(&dl, a, b_icon, theme::faded(ink, icon_alpha));
                line(&dl, a, b_icon, t::LINE);
            } else if let Some((picture, pixels)) = self.cutout {
                super::card::picture::fitted(ui, picture, pixels, [a, art], f32::INFINITY,
                    theme::ink(theme::white(icon_alpha)));
            } else if let Some(picture) = self.picture {
                let faint = if !disabled && self.dim && !lit { 0.4 } else { icon_alpha };
                let uv = self.picture_pixels.map_or([[0.0; 2], [1.0; 2]], |pixels| {
                    let (from, to) = super::card::cover_uv(pixels, art, [0.5; 2]);
                    [from, to]
                });
                super::card::picture::part(ui, picture, [a, b_icon], uv, theme::value_ink(theme::white(faint)));
                line(&dl, a, b_icon, t::FIELD_LINE);
            } else if let (Some(icon), Some((mark, slot))) = (self.icon, self.mark) {
                super::weapon_mark::draw(ui, mark, icon, [grid.icon, mid(y, height, slot[1])], slot, icon_alpha, lit);
            } else if let Some(icon) = self.icon {
                icon::on_face(ui, icon, a, size::ICON, icon_alpha, lit);
            }
            drop(clip);
            let line = self.words.lines().next().unwrap_or_default();
            let shown = if self.changed { format!("{line} *") } else { line.to_owned() };
            if !natural {
                // A weapon's picture is wider than an icon, so its name starts
                // that much later than the names beside it.
                let wider = self.mark.map_or(0.0, |(_, slot)| slot[0] - size::ICON);
                let shared = RowGrid { name: grid.name - wider, ..grid };
                super::audit::row(ui, self.id, shared, y, height);
                super::audit::list_row(self.words, [x, y, b[0], b[1]], shared, self.open.is_some(),
                    self.icon.is_some() || self.picture_slot || self.swatch.is_some() || self.tick.is_some());
            }
            // Tree notes share one right edge. Tools take that slot while visible.
            let acts = trail && (!self.trail_waits || face.hovered || on.focused);
            if !natural && !acts {
                grid.value = grid.end;
            }
            let note = if (!self.list && acts) || self.sign.is_some() { "" } else { self.note };
            let bold = self.strong.then(|| super::words::push_bold(ui));
            let mut fit = grid.fit(ui, &shown, note);
            if let Some(sign) = self.sign {
                fit.room = (fit.room - size::ICON - space::WORD).max(0.0);
                icon::on_face(ui, sign, [grid.value - size::ICON, icon_y], size::ICON, icon_alpha, lit);
            }
            if let Some(width) = self.role_width {
                let room = (grid.value - grid.name).max(0.0);
                fit.width = width.min(room * 0.5);
                fit.x = grid.value - fit.width;
                fit.room = (room - fit.width - space::WORD).max(0.0);
                fit.value = note;
            }
            let at = grid.name;
            let room = fit.room;
            let name_w = if let Some(subtitle) = self.subtitle {
                let lines = super::layout::Area::new([at, y], [room, height]);
                let [title, caption, foot] = if self.third.is_some() {
                    lines.three_lines()
                } else {
                    let [title, caption] = lines.two_lines();
                    [title, caption, super::layout::Area::default()]
                };
                let width = text(ui, &dl, at, title.corners().0[1], title.height(), room, label_ink, &shown);
                drop(bold);
                let _small = super::words::push_caption(ui);
                text(ui, &dl, at, caption.corners().0[1], caption.height(), room, if self.subtitle_warns && !disabled { t::GOLD } else { note_ink }, subtitle);
                if let Some((third, warns)) = self.third {
                    text(ui, &dl, at, foot.corners().0[1], foot.height(), room, if warns && !lit && !disabled { t::GOLD } else { note_ink }, third);
                }
                width
            } else if selection.is_some() {
                // Callers that supply their own face still keep the exact row label.
                if room > 0.0 && !self.words.is_empty() && label_ink[3] > 0.0 && ui.is_item_visible() {
                    let name = crate::ui::kit::words::fit_key(ui, &shown, room);
                    dl.add_text([at, crate::ui::kit::words::text_top(ui, y, height)], theme::ink(label_ink), &name);
                    cut_to(self.words, &name);
                }
                0.0
            } else {
                cut_to(self.words, &crate::ui::kit::words::fit(ui, &shown, room));
                let width = text(ui, &dl, at, y, height, room, label_ink, &shown);
                drop(bold);
                width
            };
            let of_at = at + name_w + space::WORD;
            if !self.of.is_empty() && of_at < at + room {
                text(ui, &dl, of_at, y, height, at + room - of_at, note_ink, self.of);
            }
            text(ui, &dl, fit.x, y, height, fit.width, note_ink, fit.value);
            Touch { max: b, ..on }.ring(ui, &dl, lit);
            if selection.is_none() {
                hit.opened = (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && !on_arrow) || on.key(ui, Key::Enter);
                hit.rename = !disabled && super::rename::requested(ui, &on);
            }
            if let Some((icon, name, does)) = self.trail.filter(|_| trail) {
                let trail = grid.end - grid.action;
                ui.same_line_with_spacing(0.0, 0.0);
                let side = row_target(ui, &format!("##{}-trail", self.id), trail, height, &Tip::new(name, does).row(), disabled);
                if side.held {
                    fill(&dl, side.min, side.max, t::SELECTED);
                }
                if trail >= size::ICON && (!self.trail_waits || face.hovered || on.focused || side.focused) {
                    let at = [mid(grid.action, trail, size::ICON), icon_y];
                    icon::on_face(ui, icon, at, size::ICON, if self.hidden_eye { 1.0 } else { icon_alpha }, lit);
                    if self.hidden_eye {
                        facts::hidden_eye(at, lit);
                    }
                }
                side.ring(ui, &dl, lit || side.held);
                hit.trail = side.clicked;
            }
            if self.link_handle && gutter > 0.0 && !disabled {
                let slot = super::layout::Area::new([x + w - gutter, y], [gutter, height]);
                slot.overlay(ui, |area| {
                    let tip = Tip::new("Link", "Drag this dot onto another row to link them").row();
                    let dot = row_target(ui, &format!("##{}-link", self.id), area.width(), height, &tip, false);
                    dot.ring(ui, &dl, lit);
                    hit.link = Some(dot);
                });
            }
            hit
        };
        if self.list { paint() } else { tree::labels(paint) }
    }
}

/// A full-width choice whose last item remains the row. Its options
/// control how the same row participates in native list and popup navigation.
pub(crate) struct ListRow<'a> {
    row: Row<'a>,
    height: f32,
    flags: SelectableFlags,
}

impl<'a> ListRow<'a> {
    pub(crate) fn new(label: &'a str, selected: bool) -> Self {
        let mut row = Row::from_label(label).list().selected(selected, true);
        row.words = row.words.trim();
        let does = if selected { "It is picked" } else { "Picks it" };
        Self {
            row: row.does(does),
            height: crate::ui::kit::tokens::density::row_h(),
            flags: SelectableFlags::empty(),
        }
    }

    /// Use the same height as the clipper when a row contains a picture.
    pub(crate) fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub(crate) fn keep_open(mut self) -> Self {
        self.flags.insert(SelectableFlags::NO_AUTO_CLOSE_POPUPS);
        self
    }

    pub(crate) fn double_click(mut self) -> Self {
        self.flags.insert(SelectableFlags::ALLOW_DOUBLE_CLICK);
        self
    }

    pub(crate) fn draw(self, ui: &Ui) -> bool {
        self.draw_with_width(ui, ui.content_region_avail()[0].max(1.0))
    }

    /// A compact picture at the start of the row and its name beside it.
    /// The picture slot stays the same size while the texture uploads.
    pub(crate) fn draw_picture(mut self, ui: &Ui, picture: Option<TextureId>, _side: f32, ink: [f32; 4]) -> bool {
        let _text = ui.push_style_color(StyleColor::Text, theme::look_colour(ink));
        self.row.picture = picture;
        self.draw(ui)
    }

    fn draw_with_width(mut self, ui: &Ui, width: f32) -> bool {
        self.row.focused = ui.is_window_focused();
        self.row.show_sized(ui, width, self.height, Some(self.flags)).clicked
    }
}

pub(crate) fn list_row(ui: &Ui, label: &str, selected: bool) -> bool {
    ListRow::new(label, selected).draw(ui)
}

/// Keep the option's natural width so a popup can fit its full text.
pub(crate) fn option_row(ui: &Ui, label: impl AsRef<str>, selected: bool) -> bool {
    ListRow::new(label.as_ref(), selected).height(size::MENU_ROW).draw_with_width(ui, 0.0)
}

fn selectable(ui: &Ui, label: &str, selected: bool, size: [f32; 2], flags: SelectableFlags, tip: &Tip<'_>) -> Touch {
    let clicked = ui.selectable_config(label).size(size).selected(selected).flags(flags).build();
    #[cfg(feature = "native")]
    crate::probe::label_last_item(label);
    tips::drawn(label);
    tips::last(ui, tip);
    let pose = crate::ui::kit::touch::posed();
    Touch {
        clicked: clicked && pose.is_none(),
        hovered: pose.map_or_else(|| ui.is_item_hovered(), |p| matches!(p, crate::ui::kit::touch::Pose::Hovered | crate::ui::kit::touch::Pose::Pressed)),
        held: pose.map_or_else(|| ui.is_item_active(), |p| p == crate::ui::kit::touch::Pose::Pressed),
        focused: crate::ui::kit::focus::keyboard_focus(ui),
        min: ui.item_rect_min(),
        max: ui.item_rect_max(),
        // SAFETY: reads the last item in the UI thread's current frame.
        id: unsafe { dear_imgui_rs::sys::igGetItemID() },
        ..Touch::default()
    }
}

/// Let the popup size itself from the uncut text.
fn natural_room(right: f32) {
    // SAFETY: the current window on the UI thread inside a frame, or null.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            let max = &mut (*window).DC.CursorMaxPos;
            max.x = max.x.max(right);
        }
    }
}

/// A table whose cells can grow to hold images, words or other kit parts.
/// The table lays the cells out and clips them. A cell can report its own
/// action, or the whole row can be picked before its other cells draw.
pub(crate) struct Table<'ui> {
    ui: &'ui Ui,
    _table: TableToken<'ui>,
}

impl<'ui> Table<'ui> {
    /// A table embedded in a page without data row fills or borders.
    pub(crate) fn plain(ui: &'ui Ui, id: impl AsRef<str>, columns: usize, room: [f32; 2]) -> Option<Self> {
        let options = if room[0] == 0.0 {
            TableOptions::new()
        } else {
            TableOptions::new().sizing_policy(dear_imgui_rs::TableSizingPolicy::StretchProp)
        };
        Self::begin(ui, id, columns, room, options)
    }

    /// A table of data. A bounded height gives the rows their own scroll.
    pub(crate) fn data(ui: &'ui Ui, id: &str, columns: usize, room: [f32; 2]) -> Option<Self> {
        let mut options = crate::ui::kit::row::table_flags();
        if room[1] > 0.0 {
            options.flags |= TableFlags::SCROLL_Y;
        }
        Self::begin(ui, id, columns, room, options)
    }

    fn begin(ui: &'ui Ui, id: impl AsRef<str>, columns: usize, room: [f32; 2], options: TableOptions) -> Option<Self> {
        let table = ui.begin_table_with_sizing(id, columns, options, room, 0.0)?;
        Some(Self { ui, _table: table })
    }

    /// Name and optionally give a width or share to each column, before
    /// drawing any rows.
    pub(crate) fn column(&self, name: impl AsRef<str>, width: Option<TableColumnWidth>) {
        self.ui.table_setup_column(name, TableColumnFlags::NONE, width);
    }

    pub(crate) fn freeze_head(&self) {
        self.ui.table_setup_scroll_freeze(0, 1);
    }

    /// The first of `names` a column `room` wide shows whole, the longest
    /// first: a heading is never cut while there is a shorter way to say it.
    pub(crate) fn heading_for<'a>(ui: &Ui, room: f32, names: &[&'a str]) -> &'a str {
        names.iter().find(|name| ui.calc_text_size(name)[0] <= room).or(names.last()).copied().unwrap_or_default()
    }

    /// A heading made of the columns' names.
    pub(crate) fn head(&self, right: &[usize]) {
        names_head(self.ui, right);
    }

    /// Start a heading whose cells hold their own controls.
    pub(crate) fn heading(&self, height: f32) {
        self.ui.table_next_row_with_flags(TableRowFlags::HEADERS, height);
    }

    pub(crate) fn row(&self, height: f32) {
        self.ui.table_next_row_with_flags(TableRowFlags::NONE, height);
    }

    pub(crate) fn next_cell(&self) {
        self.ui.table_next_column();
    }

    pub(crate) fn cell(&self, column: usize) {
        self.ui.table_set_column_index(column);
    }

    /// Words that head the rows under them, from this column across the empty
    /// cells after it, as far as `right`: a name longer than its column is
    /// read whole.
    pub(crate) fn across(&self, column: usize, right: f32, height: f32, words: &str) {
        self.cell(column);
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        // SAFETY: the table's own window, inside its frame (`ui` borrows it).
        let clip = unsafe { (*dear_imgui_rs::sys::igGetCurrentWindow()).ClipRect };
        ui.with_clip_rect([x, clip.Min.y], [right, clip.Max.y], false, || {
            text(ui, &theme::paint(), x, y, height, right - x, t::DIM, words);
        });
    }

    /// Passive text in this cell, on the same baseline as a field in the row.
    pub(crate) fn text_beside(&self, field: &Touch, ink: [f32; 4], words: &str) {
        let ui = self.ui;
        let x = ui.cursor_screen_pos()[0];
        let height = field.max[1] - field.min[1];
        text(ui, &theme::paint(), x, field.min[1], height, ui.content_region_avail()[0], ink, words);
    }

    /// Pick this row from any of its columns. Its other cells still draw
    /// their values and show their own tips.
    pub(crate) fn pick(&self, label: &str, tip: &Tip<'_>, selected: bool, height: f32) -> bool {
        let ui = self.ui;
        let posed = crate::ui::kit::touch::posed();
        let pressed = posed == Some(crate::ui::kit::touch::Pose::Pressed);
        let hovered = posed == Some(crate::ui::kit::touch::Pose::Hovered);
        let active = if theme::is_light() { t::PICKED } else { t::SELECTED };
        let fill = if pressed { active } else if hovered { t::ROW_LIT } else { t::SELECTED_IDLE };
        let _align = ui.push_style_var(StyleVar::SelectableTextAlign([0.0, 0.5]));
        let _header = ui.push_style_color(StyleColor::Header, theme::look_colour(fill));
        let _hover = ui.push_style_color(StyleColor::HeaderHovered, theme::look_colour(t::ROW_LIT));
        let _active = ui.push_style_color(StyleColor::HeaderActive, theme::look_colour(active));
        let flags = SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP;
        let on = selectable(ui, label, selected || hovered || pressed, [0.0, height], flags, &tip.key(Bound::Focused("Return")).taken(selected));
        ui.with_table_background_channel(|| on.ring(ui, &theme::paint(), false));
        on.clicked
    }
}

/// What a bar of `change`'s colour means, under a list of changes.
pub(crate) fn legend(ui: &Ui, change: Change, words: &str) {
    const BAR: [f32; 2] = [3.0, 12.0];
    let Some(colour) = change.colour() else { return };
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let bar = [x + space::edge(), mid(y, size::row(), BAR[1])];
    fill(&dl, bar, [bar[0] + BAR[0], bar[1] + BAR[1]], colour);
    let at = bar[0] + BAR[0] + space::word();
    text(ui, &dl, at, y, size::row(), x + ui.content_region_avail()[0] - at, t::DIM, words);
    end_at(ui, [x, y + size::row()]);
}

/// The name of a group over its rows.
pub(crate) fn group(ui: &Ui, words: &str) {
    group_height(ui, words, size::row());
}

pub(crate) fn group_height(ui: &Ui, words: &str, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let grid = RowGrid::new(ui, x, ui.content_region_avail()[0], 0, Rows::here(ui).unwrap_or_default().action_width());
    let left = if Rows::here(ui).is_some() { grid.name } else { x + space::edge() };
    text(ui, &theme::paint(), left, y, height, grid.value - left, t::DIM, words);
    end_at(ui, [x, y + height]);
}

/// The head of a list that a search made: how many it found (`9 fields
/// with`), what was asked for, strong, and a cross that puts the list
/// away. Whether it was pressed.
pub(crate) fn found(ui: &Ui, id: &str, count: &str, asked: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let dl = theme::paint();
    let end = x + w - size::TOOL;
    let at = x + space::edge();
    let count_w = text(ui, &dl, at, y, size::PANE_TOOLS, end - at, t::LABEL, count);
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        let at = at + count_w + space::FIELD;
        text(ui, &dl, at, y, size::PANE_TOOLS, (end - at).max(0.0), t::TEXT, asked);
    }
    ui.set_cursor_screen_pos([end, mid(y, size::PANE_TOOLS, size::TOOL)]);
    let close = Tool::new(id, Icon::Close, "Close", "Empties the search and puts its list away").key(Bound::Own("Esc")).show(ui);
    end_at(ui, [x, y + size::PANE_TOOLS]);
    close
}

/// A table's column: its title, its width (0 takes what is left) and
/// whether its cells sit at the right, as numbers do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Column<'a> {
    pub title: &'a str,
    pub width: f32,
    pub right: bool,
}

/// Each column's left and width across `room`.
pub(super) fn columns_at(columns: &[Column<'_>], room: f32) -> Vec<(f32, f32)> {
    let fixed: f32 = columns.iter().map(|c| c.width).sum();
    let open = columns.iter().filter(|c| c.width == 0.0).count();
    let extra = (room - fixed).max(0.0) / open.max(1) as f32;
    let mut x = 0.0;
    columns
        .iter()
        .enumerate()
        .map(|(n, c)| {
            let w = if c.width == 0.0 || (open == 0 && n + 1 == columns.len()) {
                c.width + extra
            } else {
                c.width
            };
            let w = w.min((room - x).max(0.0));
            let at = (x, w);
            x += w;
            at
        })
        .collect()
}

/// Drop complete detail columns if a list's fixed columns would leave
/// no room for a name. Keep the final value as long as it fits. Blank
/// cells retain their indices for sorting, copying and tooltips.
fn table_cells(columns: &[Column<'_>], room: f32, lead: f32) -> Vec<(f32, f32)> {
    let places = columns_at(columns, room);
    let minimum = lead + 2.0 * size::ICON;
    if columns.first().is_none_or(|c| c.width > 0.0) || places[0].1 >= minimum {
        return places;
    }
    let mut fitted = columns.to_vec();
    let mut slots = places;
    while slots[0].1 < minimum && fitted.len() > 1 {
        fitted.remove(1);
        slots = columns_at(&fitted, room);
    }
    slots.splice(1..1, std::iter::repeat_n((0.0, 0.0), columns.len() - fitted.len()));
    slots
}

/// A table's head: a column pressed is answered, to sort by. `sorted` is
/// the column it is sorted by, and whether from the top down.
pub(crate) fn table_head(ui: &Ui, id: &str, columns: &[Column<'_>], sorted: Option<(usize, bool)>) -> Option<usize> {
    table_head_with(ui, Some(id), columns, sorted, None)
}

/// The headings of a table whose rows follow the order of its document.
pub(crate) fn table_labels(ui: &Ui, columns: &[Column<'_>]) {
    table_head_with(ui, None, columns, None, None);
}

/// A binding table uses quiet headings and rules between rows only.
pub(crate) fn binding_head(ui: &Ui, id: &str, columns: &[Column<'_>], sorted: Option<(usize, bool)>, width: f32) -> Option<usize> {
    table_head_with(ui, Some(id), columns, sorted, Some(width))
}

/// How wide a table's head and rows are at `x`. In a list they end where its
/// other rows' values do. On its own a table has the whole width.
fn table_width(ui: &Ui, rows: Option<Rows>, grid: RowGrid, x: f32) -> f32 {
    if rows.is_some() { grid.action + space::icon() - x } else { ui.content_region_avail()[0] }
}

fn table_head_with(ui: &Ui, id: Option<&str>, columns: &[Column<'_>], sorted: Option<(usize, bool)>, binding_width: Option<f32>) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let rows = Rows::here(ui);
    let grid = rows.unwrap_or_default().table_grid(ui);
    let w = binding_width.unwrap_or_else(|| table_width(ui, rows, grid, x));
    let dl = theme::paint();
    let mut hit = None;
    fill(&dl, [x, y], [x + w, y + size::BAND], t::WINDOW);
    let places = if rows.is_some() { table_cells(columns, w, grid.name - x) } else { columns_at(columns, w) };
    for (n, (c, (cx, cw))) in columns.iter().zip(places).enumerate().filter(|(_, (_, (_, cw)))| *cw > 0.0) {
        let at = [x + cx, y];
        let on = id.map(|id| {
            ui.set_cursor_screen_pos(at);
            tight(ui, || touch(ui, &label(c.title, &format!("{id}-{n}")), [cw, size::BAND], &Tip::new(c.title, "Sorts by this column")))
        });
        if let Some(on) = &on {
            fill(&dl, on.min, on.max, row_fill(on, false, false));
        }
        let sort = sorted.filter(|(by, _)| *by == n && cw >= 2.0 * space::edge() + size::ICON);
        let label_ink = if binding_width.is_some() { t::DIM } else { t::LABEL };
        let ink = if on.as_ref().is_some_and(|on| on.held) { t::ON_SELECTED } else { label_ink };
        let space_for_sort = if sort.is_some() { size::ICON } else { 0.0 };
        if n == 0 && rows.is_some() && !c.right {
            text(ui, &dl, grid.name, y, size::BAND, x + cw - space_for_sort - grid.name, ink, c.title);
        } else {
            cell(ui, c, at, cw - space_for_sort, size::BAND, ink, c.title);
        }
        if let Some((_, down)) = sort {
            let mark = if down { Icon::Down } else { Icon::Opened };
            icon::draw_at(ui, mark, [at[0] + cw - space::edge() - 12.0, mid(y, size::BAND, 12.0)], 12.0, 1.0);
        }
        if binding_width.is_none() && n + 1 < columns.len() && cx + cw < w {
            table_rule(&dl, at, cw, size::BAND, t::LINE);
        }
        if let Some(on) = on {
            on.ring(ui, &dl, false);
            if on.clicked {
                hit = Some(n);
            }
        }
    }
    fill(&dl, [x, y + size::BAND - 1.0], [x + w, y + size::BAND], t::LINE);
    end_at(ui, [x, y + size::BAND]);
    hit
}

/// A band naming a scope in a binding table.
pub(crate) fn binding_group(ui: &Ui, area: super::layout::Area, words: &str) {
    let (a, b) = area.corners();
    let dl = theme::paint();
    super::touch::band(&dl, a, b, t::BAND);
    let left = a[0] + space::icon();
    icon::draw_at(ui, Icon::Opened, [left, mid(a[1], area.height(), size::ICON)], size::ICON, 1.0);
    let name = left + size::ICON + space::icon();
    let _bold = super::words::push_bold(ui);
    text(ui, &dl, name, a[1], area.height(), b[0] - space::edge() - name, t::TEXT, words);
}

/// The pending chord is a display field. Recording stays with the page.
pub(crate) fn binding_candidate(ui: &Ui, area: super::layout::Area, chord: &str, clash: bool) {
    use super::layout::{Pad, Stick};
    let well = area.pad(Pad::sides(space::edge(), 0.0)).stick(Stick::Left, [area.width(), size::field()]);
    if well.is_empty() {
        return;
    }
    let (a, b) = well.corners();
    let dl = theme::paint();
    fill(&dl, a, b, t::FIELD);
    line(&dl, a, b, if clash { t::ERROR } else { t::LINK });
    let inset = space::FIELD + 1.0;
    text(ui, &dl, a[0] + inset, a[1], well.height(), well.width() - 2.0 * inset, t::TEXT, chord);
}

/// Column `by` of a head was pressed: from the top down, then from the
/// foot up, then the page's own order again.
pub(crate) fn sort_by(sorted: &mut Option<(usize, bool)>, by: usize) {
    *sorted = match *sorted {
        Some((was, true)) if was == by => Some((by, false)),
        Some((was, false)) if was == by => None,
        _ => Some((by, true)),
    };
}

/// A two-sided comparison uses a fixed centre and one scale for the table.
/// An absent result leaves a blank cell. A measured zero still has a rule.
pub(crate) fn difference(at: [f32; 2], width: f32, delta: Option<f64>, maximum: f64, ink: [f32; 4]) {
    let Some(value) = delta.filter(|v| v.is_finite()) else { return };
    let dl = theme::paint();
    let x = at[0] + width * 0.5;
    let y = at[1] + size::row() * 0.5;
    let span = (width * 0.5 - space::icon()).max(0.0);
    let extent = if maximum > 0.0 { (value / maximum).clamp(-1.0, 1.0) as f32 * span } else { 0.0 };
    if extent != 0.0 {
        let colour = if ink == t::ON_SELECTED { ink } else if extent > 0.0 { t::GOLD } else { t::OK };
        fill(&dl, [x + extent.min(0.0), y - 4.0], [x + extent.max(0.0), y + 4.0], colour);
    }
    fill(&dl, [x, y - 7.0], [x + 1.0, y + 7.0], ink);
}

pub(crate) fn cell(ui: &Ui, c: &Column<'_>, [x, y]: [f32; 2], w: f32, h: f32, ink: [f32; 4], words: &str) {
    let room = w - 2.0 * space::edge();
    let ink = if c.right && ink == t::TEXT { t::DIM } else { ink };
    let shown = crate::ui::kit::words::fit(ui, words, room);
    let at = if c.right { x + w - space::edge() - ui.calc_text_size(&shown)[0] } else { x + space::edge() };
    text(ui, &theme::paint(), at.round(), y, h, room + 1.0, ink, &shown);
}

pub(super) fn table_rule(dl: &theme::Paint, [x, y]: [f32; 2], w: f32, h: f32, ink: [f32; 4]) {
    fill(dl, [x + (w - 1.0).max(0.0), y], [x + w, y + h], ink);
}

/// A table's row: a cell for each of `columns`.
pub(crate) fn table_row(ui: &Ui, id: &str, columns: &[Column<'_>], cells: &[&str], selected: bool, focused: bool, off: Option<&str>) -> Touch {
    table_row_with(ui, id, None, columns, cells, selected, focused, off)
}

/// The same with an icon before its first cell's words.
#[allow(clippy::too_many_arguments)]
pub(crate) fn table_row_with(
    ui: &Ui,
    id: &str,
    icon: Option<Icon>,
    columns: &[Column<'_>],
    cells: &[&str],
    selected: bool,
    focused: bool,
    off: Option<&str>,
) -> Touch {
    TableRow::Dense.show_with(ui, id, icon, columns, cells, selected, focused, off)
}

/// A table's row whose cells the page draws, for one that holds more than
/// words. `draw` has the column, its top left, its width and the colour of
/// its words. `tip` names the row.
pub(crate) fn drawn_row(
    ui: &Ui,
    id: &str,
    tip: &Tip<'_>,
    columns: &[Column<'_>],
    selected: bool,
    focused: bool,
    draw: impl FnMut(usize, [f32; 2], f32, [f32; 4]),
) -> Touch {
    TableRow::Dense.drawn(ui, id, tip, columns, selected, focused, draw)
}

/// A dense row whose cells may each have an ink of their own, as a state
/// does. A row that is lit or off keeps the row's ink in every cell.
#[allow(clippy::too_many_arguments)]
pub(crate) fn inked_row(
    ui: &Ui, id: &str, icon: Icon, tip: &Tip<'_>, columns: &[Column<'_>], cells: &[(&str, Option<[f32; 4]>)],
    selected: bool, focused: bool,
) -> Touch {
    inked_beside(ui, id, icon, tip, columns, cells, selected, focused, 0.0)
}

#[allow(clippy::too_many_arguments)]
fn inked_beside(
    ui: &Ui, id: &str, icon: Icon, tip: &Tip<'_>, columns: &[Column<'_>], cells: &[(&str, Option<[f32; 4]>)],
    selected: bool, focused: bool, beside: f32,
) -> Touch {
    let grid = Rows::here(ui).unwrap_or_default().table_grid(ui);
    let height = TableRow::Dense.height();
    let hit = TableRow::Dense.drawn_beside(ui, id, tip, columns, selected, focused, beside, |n, [x, y], w, ink| {
        let (words, own) = cells.get(n).copied().unwrap_or_default();
        let own = own.filter(|_| ink == t::TEXT).unwrap_or(ink);
        if n > 0 {
            cell(ui, &columns[n], [x, y], w, height, own, words);
            return;
        }
        if grid.icon + size::ICON <= x + w {
            let alpha = if ink == t::DISABLED { DISABLED_ICON } else { 1.0 };
            icon::on_face(ui, icon, [grid.icon, mid(y, height, size::ICON)], size::ICON, alpha, ink == t::ON_SELECTED);
        }
        text(ui, &theme::paint(), grid.name, y, height, x + w - space::icon() - grid.name, own, words);
    });
    let words: Vec<&str> = cells.iter().map(|(words, _)| *words).collect();
    crate::ui::interact::copy_row(ui, &words);
    hit
}

/// A button at the end of an [`acting_row`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Act<'a> {
    pub words: &'a str,
    pub does: &'a str,
    /// Why it can't be pressed now.
    pub off: Option<&'a str>,
}

/// The last column of a table whose rows have buttons called `words`.
pub(crate) fn acts_column(ui: &Ui, words: &[&str]) -> Column<'static> {
    let wide: f32 = words.iter().map(|words| Button::new("", words, "").in_row().natural(ui) + 2.0 * space::edge()).sum();
    Column { title: "", width: wide.ceil(), right: false }
}

/// An [`inked_row`] with a button for each of `acts` in its last column,
/// which is [`acts_column`]'s. Which of them was pressed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn acting_row(
    ui: &Ui, id: &str, icon: Icon, tip: &Tip<'_>, columns: &[Column<'_>], cells: &[(&str, Option<[f32; 4]>)], acts: &[Act<'_>], focused: bool,
) -> (Touch, Option<usize>) {
    let beside = columns.last().map_or(0.0, |column| column.width);
    let hit = inked_beside(ui, id, icon, tip, columns, cells, false, focused, beside);
    let after = ui.cursor_screen_pos();
    let mut x = hit.max[0] - beside + space::edge();
    let mut pressed = None;
    for (n, act) in acts.iter().enumerate() {
        ui.set_cursor_screen_pos([x, hit.min[1]]);
        let id = format!("{id}-act-{n}");
        let button = Button::new(&id, act.words, act.does).in_row().off(act.off);
        if tight(ui, || button.show(ui)) {
            pressed = Some(n);
        }
        x += button.natural(ui) + 2.0 * space::edge();
    }
    end_at(ui, after);
    (hit, pressed)
}

/// One cell of a [`metered_row`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum MeterCell<'a> {
    Words(&'a str),
    /// A count over its bar and the most at its right, in a field's frame:
    /// how full it is, and the bar's colour.
    Meter { now: &'a str, most: &'a str, along: f32, ink: [f32; 4] },
}

impl<'a> MeterCell<'a> {
    fn words(&self) -> &'a str {
        match self {
            Self::Words(words) | Self::Meter { now: words, .. } => words,
        }
    }
}

/// A dense table's row with counts drawn on their bars. The first cell is
/// words, with `icon` in the list's gutter.
pub(crate) fn metered_row(
    ui: &Ui, id: &str, icon: Option<Icon>, tip: &Tip<'_>, columns: &[Column<'_>], cells: &[MeterCell<'_>], selected: bool, focused: bool,
) -> Touch {
    let grid = Rows::here(ui).unwrap_or_default().table_grid(ui);
    let height = TableRow::Dense.height();
    let hit = TableRow::Dense.drawn(ui, id, tip, columns, selected, focused, |n, [x, y], w, ink| match cells.get(n) {
        Some(MeterCell::Words(words)) if n == 0 => {
            if let Some(icon) = icon.filter(|_| grid.icon + size::ICON <= x + w) {
                icon::on_face(ui, icon, [grid.icon, mid(y, height, size::ICON)], size::ICON, 1.0, ink == t::ON_SELECTED);
            }
            text(ui, &theme::paint(), grid.name, y, height, x + w - space::icon() - grid.name, ink, words);
        }
        Some(MeterCell::Words(words)) => cell(ui, &columns[n], [x, y], w, height, ink, words),
        Some(MeterCell::Meter { now, most, along, ink: bar }) => {
            let dl = theme::paint();
            let tall = size::field();
            let (left, top) = (x + space::edge(), mid(y, height, tall));
            let wide = (w - 2.0 * space::edge()).max(0.0);
            let end = [left + wide, top + tall];
            fill(&dl, [left, top], end, t::FIELD);
            fill(&dl, [left, top], [left + (wide * along.clamp(0.0, 1.0)).round(), end[1]], *bar);
            line(&dl, [left, top], end, t::FIELD_LINE);
            let most_w = ui.calc_text_size(most)[0].ceil();
            text(ui, &dl, left + space::FIELD, top, tall, wide - most_w - 3.0 * space::FIELD, t::TEXT, now);
            text(ui, &dl, end[0] - most_w - space::FIELD, top, tall, most_w + 1.0, t::DIM, most);
        }
        None => {}
    });
    let words: Vec<&str> = cells.iter().map(MeterCell::words).collect();
    crate::ui::interact::copy_row(ui, &words);
    hit
}

/// Dense data shares the list pitch. File and binding tables have taller
/// cells. A binding's second column holds the current shortcut. In a
/// four-column binding table, the third column is the default shortcut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableRow {
    Dense,
    Standard,
    Binding,
    Trace,
}

impl TableRow {
    pub(crate) fn height(self) -> f32 {
        match self {
            Self::Dense => size::row(),
            Self::Standard | Self::Binding | Self::Trace => size::TABLE_ROW,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        self, ui: &Ui, id: &str, columns: &[Column<'_>], cells: &[&str], selected: bool, focused: bool, off: Option<&str>,
    ) -> Touch {
        self.show_with(ui, id, None, columns, cells, selected, focused, off)
    }

    /// A step in a job's trace. The time and result keep their own ink and
    /// the row's rule runs below them.
    pub(crate) fn step(ui: &Ui, id: &str, name: &str, elapsed: &str, icon: Icon, detail: &str) -> Touch {
        let detail_width = ui.calc_text_size(detail)[0].ceil() + 2.0 * space::edge();
        let columns = [
            Column { title: "Time", width: size::OUTPUT_STEP_TIME + space::edge(), right: false },
            Column { title: "", width: size::CHECK + space::edge(), right: false },
            Column { title: "Step", width: 0.0, right: false },
            Column { title: "Result", width: detail_width, right: true },
        ];
        let tip = Tip::new(name, "Opens this step in the log");
        let hit = Self::Trace.drawn(ui, id, &tip, &columns, false, false, |n, at, w, ink| {
            let h = Self::Trace.height();
            match n {
                0 => cell(ui, &columns[n], at, w, h, t::DIM, elapsed),
                1 if w >= size::CHECK + space::edge() => {
                    icon::on_face(ui, icon, [at[0] + space::edge(), mid(at[1], h, size::CHECK)], size::CHECK, 1.0, false);
                }
                2 => cell(ui, &columns[n], at, w, h, ink, name),
                3 => cell(ui, &columns[n], at, w, h, t::DIM, detail),
                _ => {}
            }
        });
        crate::ui::interact::copy_row(ui, &[elapsed, name]);
        hit
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_with(
        self, ui: &Ui, id: &str, icon: Option<Icon>, columns: &[Column<'_>], cells: &[&str],
        selected: bool, focused: bool, off: Option<&str>,
    ) -> Touch {
        self.show_with_icons(ui, id, [icon, None], columns, cells, selected, focused, off)
    }

    /// The first icon sits in the list gutter. The last sits beside the status.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_with_icons(
        self, ui: &Ui, id: &str, [icon, status]: [Option<Icon>; 2], columns: &[Column<'_>], cells: &[&str],
        selected: bool, focused: bool, off: Option<&str>,
    ) -> Touch {
        let _alpha = off.map(|_| ui.push_style_var(StyleVar::DisabledAlpha(1.0)));
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        let words = cells.first().copied().unwrap_or("");
        let values = cells.get(1..).unwrap_or_default().join(" · ");
        let tip = Tip::new(words, &values);
        let grid = Rows::here(ui).unwrap_or_default().table_grid(ui);
        let height = self.height();
        let hit = self.drawn(ui, id, &tip, columns, selected, focused, |n, [x, y], w, ink| {
            let words = cells.get(n).copied().unwrap_or("");
            if let Some(icon) = icon.filter(|_| n == 0) {
                let alpha = if ink == t::DISABLED { DISABLED_ICON } else { 1.0 };
                if grid.icon + size::ICON <= x + w {
                    icon::on_face(ui, icon, [grid.icon, mid(y, height, size::ICON)], size::ICON, alpha, ink == t::ON_SELECTED);
                }
                text(ui, &theme::paint(), grid.name, y, height, x + w - space::icon() - grid.name, ink, words);
            } else if let Some(status) = status.filter(|_| n + 1 == columns.len() && w >= 2.0 * size::ICON + 2.0 * space::edge() + space::icon()) {
                let dl = theme::paint();
                let left = x + space::edge();
                let after = size::ICON + space::icon();
                let alpha = if ink == t::DISABLED { DISABLED_ICON } else { 1.0 };
                icon::draw_on(ui, &dl, status, [left, mid(y, height, size::ICON)], size::ICON, alpha);
                cell(ui, &columns[n], [x + after, y], w - after, height, ink, words);
            } else if self == Self::Binding && n == 1 && !words.is_empty() {
                use super::keys::cap;
                let left = x + space::edge();
                let top = mid(y, height, cap::COMPACT_HEIGHT);
                let width = cap::width(ui, words).max(32.0).min((w - 2.0 * space::edge()).max(0.0));
                cap::draw(ui, &theme::paint(), [[left, top], [left + width, top + cap::COMPACT_HEIGHT]], words);
            } else {
                let ink = if self == Self::Binding && n == 2 && columns.len() == 4 && ink == t::TEXT {
                    t::DIM
                } else if self == Self::Binding && n == 2 && columns.len() == 4 && ink == t::ON_SELECTED {
                    t::ON_SELECTED_NOTE
                } else {
                    ink
                };
                cell(ui, &columns[n], [x, y], w, height, ink, words);
            }
        });
        crate::ui::interact::copy_row(ui, cells);
        hit
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drawn(
        self, ui: &Ui, id: &str, tip: &Tip<'_>, columns: &[Column<'_>], selected: bool, focused: bool,
        draw: impl FnMut(usize, [f32; 2], f32, [f32; 4]),
    ) -> Touch {
        self.drawn_beside(ui, id, tip, columns, selected, focused, 0.0, draw)
    }

    /// [`Self::drawn`] whose last `beside` is not pressed with the row: it
    /// has buttons of its own.
    #[allow(clippy::too_many_arguments)]
    fn drawn_beside(
        self, ui: &Ui, id: &str, tip: &Tip<'_>, columns: &[Column<'_>], selected: bool, focused: bool, beside: f32,
        mut draw: impl FnMut(usize, [f32; 2], f32, [f32; 4]),
    ) -> Touch {
        let height = self.height();
        let rows = Rows::here(ui).unwrap_or_default();
        let [x, y] = ui.cursor_screen_pos();
        let grid = rows.table_grid(ui);
        let w = table_width(ui, Rows::here(ui), grid, x);
        super::audit::row(ui, id, grid, y, height);
        let disabled = crate::ui::kit::touch::disabled::off_now().is_some() || crate::ui::kit::field::state::read_only_now();
        let mut on = row_target(ui, &label(tip.name, id), (w - beside).max(1.0), height, &tip.key(Bound::Focused("Return")).row(), disabled);
        on.max[0] += beside;
        super::focus::row(ui);
        let dl = theme::paint();
        let lit = !disabled && row_lit(&on, selected, focused);
        let _paint = crate::paint_probe::role("list-row");
        super::audit::list_row(tip.name, [x, y, on.max[0], on.max[1]], grid, false, false);
        if !disabled {
            fill(&dl, on.min, on.max, row_fill(&on, selected, focused));
        }
        let ink = if disabled { t::DISABLED } else if lit { t::ON_SELECTED } else { t::TEXT };
        let places = if Rows::here(ui).is_some() { table_cells(columns, w, grid.name - x) } else { columns_at(columns, w) };
        for (n, (cx, cw)) in places.into_iter().enumerate().filter(|(_, (_, cw))| *cw > 0.0) {
            let at = [on.min[0] + cx, on.min[1]];
            draw(n, at, cw, ink);
            if !matches!(self, Self::Trace | Self::Binding) && n + 1 < columns.len() && cx + cw < w {
                table_rule(&dl, at, cw, height, CELL_LINE);
            }
        }
        if matches!(self, Self::Trace | Self::Binding) {
            fill(&dl, [on.min[0], on.max[1] - 1.0], on.max, CELL_LINE);
        }
        on.ring(ui, &dl, lit);
        on
    }
}

/// A table's row with a choice in one of its cells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChoiceRow<'a> {
    pub icon: Icon,
    pub columns: &'a [Column<'a>],
    /// Its cells' words. The choice says its own.
    pub cells: &'a [&'a str],
    /// The column of the choice, never the first.
    pub at: usize,
    /// Nothing is chosen, and something should be: gold.
    pub asks: bool,
    pub selected: bool,
    pub focused: bool,
}

impl ChoiceRow<'_> {
    /// Draw it across `ui`'s width. `choice` draws the combo, so wide and in
    /// that colour ([`super::field::Combo::cell`]). What is answered is of
    /// the rest of the row.
    pub(crate) fn show(&self, ui: &Ui, id: &str, choice: impl FnOnce(f32, [f32; 4])) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(1.0);
        let places = columns_at(self.columns, w);
        let (from, wide) = places[self.at];
        let words = self.cells.first().copied().unwrap_or("");
        let disabled = crate::ui::kit::touch::disabled::off_now().is_some() || crate::ui::kit::field::state::read_only_now();
        let part = |id: &str, a: f32, b: f32| {
            ui.set_cursor_screen_pos([x + a, y]);
            let hit = row_touch(ui, &label(words, id), b - a, &Tip::new(words, "").key(Bound::Focused("Return")).row(), disabled);
            crate::ui::interact::copy_row(ui, self.cells);
            hit
        };
        let mut on = if from > 0.0 {
            part(id, 0.0, from)
        } else if from + wide < w {
            part(id, from + wide, w)
        } else {
            Touch::default()
        };
        if from > 0.0 && from + wide < w {
            let end = aside(ui, || part(&format!("{id}-end"), from + wide, w));
            on.clicked |= end.clicked;
            on.pressed |= end.pressed;
            on.hovered |= end.hovered;
            on.held |= end.held;
        }
        let face = Touch {
            hovered: on.hovered || (!disabled && wide > 0.0 && over(ui, [x + from, y], [x + from + wide, y + size::row()])),
            ..on
        };
        on.min = [x, y];
        on.max = [x + w, y + size::row()];
        let dl = theme::paint();
        let lit = !disabled && row_lit(&on, self.selected, self.focused);
        if !disabled {
            fill(&dl, on.min, on.max, row_fill(&face, self.selected, self.focused));
        }
        let asks = if lit { t::ON_SELECTED } else { t::GOLD };
        for (n, (c, (cx, cw))) in self.columns.iter().zip(places).enumerate().filter(|(n, (_, (_, cw)))| *n != self.at && *cw > 0.0) {
            let ink = if disabled { t::DISABLED } else if lit { t::ON_SELECTED } else if n != 0 && self.asks { asks } else { t::TEXT };
            let mut lead = 0.0;
            if n == 0 && cw >= space::edge() + size::ICON {
                let alpha = if disabled { DISABLED_ICON } else { 1.0 };
                icon::on_face(ui, self.icon, [x + space::edge(), mid(y, size::row(), size::ICON)], size::ICON, alpha, lit);
                lead = size::ICON + space::icon();
            }
            cell(ui, c, [x + cx + lead, y], cw - lead, size::row(), ink, self.cells.get(n).copied().unwrap_or(""));
            if n + 1 < self.columns.len() && cx + cw < w {
                table_rule(&dl, [x + cx, y], cw, size::row(), CELL_LINE);
            }
        }
        on.ring(ui, &dl, lit);
        if wide > 0.0 {
            ui.set_cursor_screen_pos([x + from, y]);
            let ink = if disabled { t::DISABLED } else if self.asks { asks } else if lit { t::ON_SELECTED } else { t::TEXT };
            tight(ui, || choice(wide, ink));
        }
        end_at(ui, [x, y + size::row()]);
        on
    }
}

/// A table's options: row fills, inner rules across only, columns
/// stretched by their weights, the outer cells padded. The header row
/// takes the chrome surface from the style.
pub fn table_flags() -> TableOptions {
    TableOptions::new()
        .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X)
        .sizing_policy(dear_imgui_rs::TableSizingPolicy::StretchProp)
}

/// A table's header row: each column's name as a `t::DIM` caption on the
/// chrome surface, one row tall, level with the first row's text. The
/// columns in `right` (the numbers) align at the right edge, as their
/// cells do ([`cell_right`]). The columns are set up by the caller.
fn names_head(ui: &Ui, right: &[usize]) {
    ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::HEADERS, size::BAND);
    for column in 0..ui.table_get_column_count() {
        ui.table_set_column_index(column);
        let name = ui.table_get_column_name(column);
        let name = name.split("##").next().unwrap_or(&name);
        ui.align_text_to_frame_padding();
        if right.contains(&column) {
            cell_right_coloured(ui, name, t::DIM);
        } else {
            super::words::coloured(ui, t::DIM, name);
        }
    }
}

/// `text` against the right edge of the table cell it is in: a number.
pub fn cell_right(ui: &Ui, text: &str) {
    cell_right_coloured(ui, text, t::TEXT);
}

pub(crate) fn cell_right_coloured(ui: &Ui, text: &str, colour: [f32; 4]) {
    let room = ui.content_region_avail()[0];
    let width = ui.calc_text_size(text)[0];
    if room > width {
        ui.set_cursor_pos_x(ui.cursor_pos()[0] + room - width);
    }
    super::words::coloured(ui, colour, text);
}

/// The next item takes no text baseline. A table cell starts on the row's
/// baseline, which a button in an earlier cell raised, and Dear ImGui
/// lowers a selectable by it. Keep the hit box level with the wells so
/// the row pitch stays at the control height plus both cell insets.
pub(crate) fn level_with_cell(ui: &Ui) {
    // SAFETY: the current window on the UI thread inside a frame (`ui`
    // borrows it); null outside a window.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            (*window).DC.CurrLineTextBaseOffset = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "native")]
    #[test]
    fn a_heading_takes_the_longest_words_its_column_shows_whole() {
        use crate::headless::{Headless, ONE_CONTEXT};
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        h.draw(|ui| {
            let names = ["What is wrong, and what changed", "What is wrong"];
            let whole = ui.calc_text_size(names[0])[0];
            assert_eq!(Table::heading_for(ui, whole, &names), names[0]);
            assert_eq!(Table::heading_for(ui, whole - 1.0, &names), names[1]);
        }).unwrap();
    }

    #[test]
    fn a_value_of_one_level_is_gold_until_its_row_is_selected() {
        assert_eq!(inks(false, false, Change::Level), [t::GOLD; 2]);
        assert_eq!(inks(false, false, Change::Everywhere), [t::TEXT, t::DIM]);
        assert_eq!(inks(false, true, Change::Level), [t::DIM; 2]);
        assert_eq!(inks(true, false, Change::Level)[0], t::ON_SELECTED);
    }

    #[test]
    fn a_column_with_no_width_takes_what_is_left() {
        let c = |width| Column { title: "", width, right: false };
        assert_eq!(columns_at(&[c(50.0), c(0.0), c(30.0)], 200.0), [(0.0, 50.0), (50.0, 120.0), (170.0, 30.0)]);
    }

    #[test]
    fn row_grid_keeps_the_last_value_before_optional_table_columns() {
        let c = |width| Column { title: "", width, right: false };
        let columns = [c(0.0), c(110.0), c(120.0)];
        assert_eq!(table_cells(&columns, 250.0, 52.0), [(0.0, 130.0), (0.0, 0.0), (130.0, 120.0)]);
        assert_eq!(table_cells(&columns, 180.0, 52.0), [(0.0, 180.0), (0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(table_cells(&columns, 400.0, 52.0), columns_at(&columns, 400.0));
    }

    #[test]
    fn table_columns_cover_the_width_and_stop_at_its_edge() {
        let c = |width| Column { title: "", width, right: false };
        assert_eq!(columns_at(&[c(20.0), c(30.0)], 60.0), [(0.0, 20.0), (20.0, 40.0)]);
        assert_eq!(columns_at(&[c(20.0), c(0.0), c(0.0)], 61.0), [(0.0, 20.0), (20.0, 20.5), (40.5, 20.5)]);
        assert_eq!(columns_at(&[c(20.0), c(30.0), c(0.0)], 32.0), [(0.0, 20.0), (20.0, 12.0), (32.0, 0.0)]);
    }

    #[test]
    fn row_selection_and_press_use_the_drawn_colours() {
        let rest = Touch::default();
        let held = Touch { held: true, ..rest };
        assert_eq!(row_fill(&rest, true, true), t::SELECTED);
        assert_eq!(row_fill(&rest, true, false), t::SELECTED_IDLE);
        assert_eq!(row_fill(&held, false, false), t::SELECTED);
    }
}

#[cfg(all(test, feature = "native"))]
mod list_tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit::tokens::density::Density;

    #[test]
    fn panel_columns_and_bodies_inset_controls_even_in_a_flush_host() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        let mut checked = 0;
        h.draw(|ui| {
            for (i, density) in [Density::Comfortable, Density::Compact].into_iter().enumerate() {
                let _density = crate::ui::kit::tokens::density::density(ui, density);
                let _flush = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
                ui.window(format!("Host###insets-{i}"))
                    .position([10.0, 10.0 + 300.0 * i as f32], dear_imgui_rs::Condition::Always)
                    .size([640.0, 280.0], dear_imgui_rs::Condition::Always)
                    .build(|| {
                        let mut check = || {
                            let [x, y] = ui.window_pos();
                            let [w, h] = ui.window_size();
                            let [px, py] = theme::WINDOW_PADDING;
                            assert_eq!(ui.cursor_screen_pos(), [x + px, y + py]);
                            assert_eq!(ui.content_region_avail(), [w - 2.0 * px, h - 2.0 * py]);
                            list_row(ui, "Select", false);
                            assert_eq!(ui.item_rect_min(), [x + px, y + py]);
                            assert_eq!(ui.item_rect_max()[0], x + w - px);
                            checked += 1;
                        };
                        crate::ui::kit::pane::window::beside(ui, "##column", 290.0, dear_imgui_rs::WindowFlags::empty(), &mut check);
                        ui.same_line();
                        crate::ui::kit::pane::window::body(ui, "##body", &mut check);
                    });
            }
        })
        .unwrap();
        assert_eq!(checked, 4);
    }

    #[test]
    fn inset_panes_keep_headers_and_targets_on_one_pitch_in_both_densities() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            ui.window("Rows###rows-test")
                .size([450.0, 520.0], dear_imgui_rs::Condition::Always)
                .build(|| {
                    for density in [Density::Compact, Density::Comfortable] {
                        let _density = crate::ui::kit::tokens::density::density(ui, density);
                        let start = ui.cursor_screen_pos();
                        let [px, py] = theme::WINDOW_PADDING;
                        let pitch = density.space().row_h;
                        let gap = ui.clone_style().item_spacing();
                        crate::ui::kit::pane::window::inset(ui, &format!("rows-{density:?}"), [360., 180.], || {
                            let [x, y] = ui.cursor_screen_pos();
                            assert_eq!([x, y], [start[0] + px, start[1] + py]);
                            list_heading_space(ui);
                            for (i, label) in ["First", "Second"].iter().enumerate() {
                                list_row(ui, label, i == 1);
                                let top = y + (i + 1) as f32 * pitch;
                                assert_eq!(ui.item_rect_min(), [x, top]);
                                assert_eq!(ui.item_rect_max(), [start[0] + 360. - px, top + pitch]);
                                assert_eq!(ui.cursor_screen_pos(), [x, top + pitch]);
                                assert_eq!(ui.clone_style().item_spacing(), gap);
                            }
                        });
                    }
                });
        })
        .unwrap();
    }
}
