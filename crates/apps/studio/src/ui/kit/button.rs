//! What is pressed: a button, a tool (an icon alone), a split button, a
//! checkbox, a radio, a switch and a list of flags.

pub(crate) mod inline;

use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::audit::{self, Kind};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, in_hand, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

const BORDER: f32 = 1.0;
const BUTTON_ICON: f32 = 14.0;
const LARGE_PAD: f32 = 12.0;
const TOOL_OFF_ALPHA: f32 = 0.35;

/// What a [`Button`] is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    #[default]
    Plain,
    /// The one thing a dialog or a pane is there to do.
    Primary,
    /// It destroys work, and Undo does not bring it back. What Undo takes
    /// back is [`Tone::Plain`], a Delete too.
    Danger,
    /// A word that is pressed: a link.
    Link,
    /// A toolbar verb with no fill at rest.
    Ghost,
}

/// An exact-label button's density and appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// A button with a word, and an icon before it if it has one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Button<'a> {
    id: &'a str,
    item_label: Option<&'a str>,
    words: &'a str,
    does: &'a str,
    icon: Option<Icon>,
    glyph: Option<(&'a str, [f32; 4])>,
    tone: Tone,
    kind: Option<ButtonKind>,
    switched: bool,
    width: Option<f32>,
    key: Bound,
    height: Option<f32>,
    big: bool,
    off: Option<&'a str>,
}

impl<'a> Button<'a> {
    /// `does` is what it does, in one sentence.
    pub(crate) fn new(id: &'a str, words: &'a str, does: &'a str) -> Self {
        Self { id, words, does, ..Self::default() }
    }

    /// A labelled command that keeps its exact ImGui hash, including names
    /// with either a `##` or `###` suffix.
    pub(crate) fn from_label(item_label: &'a str, kind: ButtonKind) -> Self {
        let words = item_label.split("##").next().unwrap_or(item_label);
        let tone = match kind {
            ButtonKind::Secondary => Tone::Plain,
            ButtonKind::Primary => Tone::Primary,
            ButtonKind::Ghost => Tone::Ghost,
            ButtonKind::Danger => Tone::Danger,
        };
        Self { item_label: Some(item_label), words, tone, kind: Some(kind), height: Some(theme::control_h()), ..Self::default() }
    }

    /// Explain what the command does when constructed from an exact label.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// As tall as the field it stands beside.
    pub(crate) fn beside_field(mut self) -> Self {
        self.height = Some(size::FIELD);
        self
    }

    /// The one thing a page is there to do: a taller target with more room around its label.
    pub(crate) fn big(mut self) -> Self {
        (self.big, self.height) = (true, Some(size::DIALOG_BUTTON[1]));
        self
    }

    /// A dialog's, at least as wide as they all are.
    pub(crate) fn dialog(mut self, ui: &Ui) -> Self {
        self = self.big();
        self.width = Some(self.natural(ui).max(size::DIALOG_BUTTON[0]));
        self
    }

    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// Why it cannot be pressed now.
    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    fn inset(&self) -> f32 {
        if let Some(kind) = self.kind {
            let space = theme::space();
            return if kind == ButtonKind::Secondary { space.raised_button_pad } else { space.bar_control_pad };
        }
        match self.tone {
            Tone::Link => 0.0,
            _ if self.big => BORDER + LARGE_PAD,
            _ => BORDER + space::WORD,
        }
    }

    fn content(&self, words: f32) -> f32 {
        words + self.icon.map_or(0.0, |_| BUTTON_ICON + space::ICON)
    }

    fn glyph_width(&self, ui: &Ui) -> f32 {
        self.glyph.map_or(0.0, |(glyph, _)| ui.calc_text_size(glyph)[0] + space::ICON)
    }

    fn width_for(&self, content: f32) -> f32 {
        let width = content + 2.0 * self.inset();
        if self.kind.is_some() {
            return width;
        }
        let min = if self.big && self.tone != Tone::Link { size::DIALOG_BUTTON[0] } else { 0.0 };
        width.ceil().max(min)
    }

    pub(crate) fn natural(&self, ui: &Ui) -> f32 {
        let _font = self.font(ui);
        self.width_for(self.content(ui.calc_text_size(self.words)[0]) + self.glyph_width(ui))
    }

    fn font<'ui>(&self, ui: &'ui Ui) -> Option<dear_imgui_rs::FontStackToken<'ui>> {
        if self.kind == Some(ButtonKind::Primary) { theme::push_medium(ui) } else { None }
    }

    /// Draw it at the cursor. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        let _font = self.font(ui);
        let words = ui.calc_text_size(self.words)[0];
        let glyph_width = self.glyph_width(ui);
        let content = self.content(words) + glyph_width;
        let w = self.width.unwrap_or_else(|| self.width_for(content));
        let h = self.height.unwrap_or(size::BUTTON);
        let item_label: Cow<'_, str> = self.item_label.map_or_else(|| Cow::Owned(label(self.words, self.id)), Cow::Borrowed);
        let name = if self.words.is_empty() { item_label.trim_start_matches('#') } else { self.words };
        let name = if name.is_empty() { "Button" } else { name };
        let (on, off) = {
            let _off = theme::off(ui, self.off);
            let off = self.off.is_some() || ui.clone_style().alpha() < 1.0;
            let on = touch(ui, &item_label, [w, h], &Tip::new(name, self.does).key(self.key));
            (on, off)
        };
        if on.id == 0 {
            return false;
        }
        let dl = theme::paint();
        let (top, bottom, edge, ink) = button_colours(self.tone, &on, off);
        let (top, bottom, edge, ink) = if self.switched && !off && !on.held {
            let face = if on.hovered { t::FIELD_HOVER } else { t::PANE };
            (face, face, t::LINK, t::TEXT)
        } else {
            (top, bottom, edge, ink)
        };
        if self.tone != Tone::Link {
            dl.add_rect_down(on.min, on.max, theme::ink(top), theme::ink(bottom));
            line(&dl, on.min, on.max, edge);
        }
        let pad = self.inset();
        let mut x = on.min[0] + ((w - content) * 0.5).round().max(pad);
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, mid(on.min[1], h, BUTTON_ICON)], BUTTON_ICON, if off { TOOL_OFF_ALPHA } else { 1.0 });
            x += BUTTON_ICON + space::ICON;
        }
        if let Some((glyph, colour)) = self.glyph {
            dl.add_text([x, theme::text_top(ui, on.min[1], h)], theme::ink(if off { t::DISABLED } else { colour }), glyph);
            x += glyph_width;
        }
        let room = on.max[0] - x - pad;
        text(ui, &dl, x, on.min[1], h, room, ink, self.words);
        if self.tone == Tone::Link && on.hovered && !on.held && !off {
            let foot = theme::text_top(ui, on.min[1], h) + ui.text_line_height();
            fill(&dl, [x, foot], [x + words.min(room), foot + 1.0], ink);
        }
        finish_button(ui, &dl, &on, off, matches!(self.tone, Tone::Primary | Tone::Danger));
        on.clicked
    }
}

fn button_colours(tone: Tone, on: &Touch, off: bool) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4]) {
    let flat = |face, edge, ink| (face, face, edge, ink);
    if off {
        return if matches!(tone, Tone::Ghost | Tone::Link) {
            flat(theme::FLAT_BUTTON, theme::FLAT_BUTTON, t::DISABLED)
        } else {
            flat(t::WINDOW, t::LINE, t::DISABLED)
        };
    }
    match (tone, on.held, on.hovered) {
        (Tone::Plain, true, _) => flat(t::ACCENT, t::ACCENT, t::TEXT),
        (Tone::Plain, _, true) => flat(t::BUTTON_HOVER, theme::CONTROL_BORDER_HOVER, t::TEXT),
        (Tone::Plain, _, _) => {
            let [top, bottom] = t::BUTTON_GRADIENT;
            (top, bottom, t::BUTTON_LINE, t::TEXT)
        }
        (Tone::Primary, true, _) => flat(t::ACCENT_PRESS, t::ACCENT_PRESS, t::ON_SELECTED),
        (Tone::Primary, _, true) => flat(t::ACCENT_HOVER, t::PRIMARY_LINE, t::ON_SELECTED),
        (Tone::Primary, _, _) => {
            let [top, bottom] = t::PRIMARY_GRADIENT;
            (top, bottom, t::PRIMARY_LINE, t::ON_SELECTED)
        }
        (Tone::Danger, _, _) => flat(theme::DANGER_FILL, t::DANGER_LINE, t::ON_SELECTED),
        (Tone::Ghost, true, _) => flat(t::ACCENT_PRESS, theme::FLAT_BUTTON, t::TEXT),
        (Tone::Ghost, _, true) => flat(t::FIELD_HOVER, theme::FLAT_BUTTON, t::TEXT),
        (Tone::Ghost, _, _) => flat(theme::FLAT_BUTTON, theme::FLAT_BUTTON, t::DIM),
        (Tone::Link, true, _) => flat(theme::FLAT_BUTTON, theme::FLAT_BUTTON, t::ON_SELECTED),
        (Tone::Link, _, _) => flat(theme::FLAT_BUTTON, theme::FLAT_BUTTON, t::LINK),
    }
}

/// Draw a command whose label already carries its stable item ID.
pub(crate) fn label_action(ui: &Ui, item_label: &str, off: Option<&str>) -> bool {
    command(ui, item_label, ButtonKind::Secondary, off)
}

/// A verb on a raised button, with its disabled reason if it has one.
pub(crate) fn action_off(ui: &Ui, words: &str, id: &str, off: Option<&str>) -> bool {
    label_action(ui, &label(words, id), off)
}

pub(crate) fn action(ui: &Ui, words: &str, id: &str) -> bool {
    action_off(ui, words, id, None)
}

/// A primary verb, with its disabled reason if it has one.
pub(crate) fn primary_action_off(ui: &Ui, words: &str, id: &str, off: Option<&str>) -> bool {
    command(ui, &label(words, id), ButtonKind::Primary, off)
}

/// A toolbar verb with a bare face at rest.
pub(crate) fn ghost(ui: &Ui, words: &str, id: &str) -> bool {
    command(ui, &label(words, id), ButtonKind::Ghost, None)
}

/// A button that opens a picker. Its label ends with the picker mark.
pub(crate) fn picker(ui: &Ui, words: &str, id: &str) -> bool {
    ghost(ui, &format!("{words}{}", theme::ELLIPSIS), id)
}

fn command(ui: &Ui, item_label: &str, kind: ButtonKind, off: Option<&str>) -> bool {
    let button = Button::from_label(item_label, kind).off(off);
    let clicked = button.show(ui);
    let kind = if button.words.trim_end().ends_with(theme::ELLIPSIS) { Kind::Picker } else { Kind::Action };
    audit::record(kind, item_label);
    clicked
}

/// The width of a toolbar command or picker, including the following gap.
pub(crate) fn button_width(ui: &Ui, words: &str) -> f32 {
    Button::from_label(words, ButtonKind::Ghost).natural(ui) + ui.clone_style().item_spacing()[0]
}

/// A named tool, with its label inside the face and an edge when on.
pub(crate) fn named_tool(ui: &Ui, words: &str, id: &str, on: bool) -> bool {
    let item_label = label(words, id);
    let button = Button { switched: on, ..Button::from_label(&item_label, ButtonKind::Ghost) };
    let clicked = button.show(ui);
    audit::record(Kind::Tool, &item_label);
    clicked
}

fn filter_button<'a>(words: &'a str, id: &'a str, glyph: Option<(&'a str, [f32; 4])>, on: bool) -> Button<'a> {
    Button { glyph, switched: on, ..Button::new(id, words, "Shows the items matching this filter").tone(Tone::Ghost) }
}

pub(crate) fn filter_chip_width(ui: &Ui, glyph: Option<&str>, words: &str) -> f32 {
    filter_button(words, "", glyph.map(|g| (g, t::TEXT)), false).natural(ui)
}

/// A button that includes or excludes matching items.
pub(crate) fn filter_chip(ui: &Ui, glyph: Option<(&str, [f32; 4])>, words: &str, id: &str, on: bool) -> bool {
    let clicked = filter_button(words, id, glyph, on).show(ui);
    audit::record(Kind::Toggle, &label(words, id));
    clicked
}

/// A point on either side of the control's edge, as in the state sheet.
fn focus_outline(dl: &Paint, on: &Touch) {
    line(dl, on.min, on.max, t::LINK);
    line(dl, on.min.map(|v| v - BORDER), on.max.map(|v| v + BORDER), t::LINK);
}

fn finish_button(ui: &Ui, dl: &Paint, on: &Touch, off: bool, on_accent: bool) {
    if on.focused && !off {
        focus_outline(dl, on);
    }
    finish(ui, dl, on.min, on.max, false, on_accent);
}

/// A link that opens a page of the web, in the browser the window's
/// platform has for it. Its tooltip is the address.
pub(crate) fn web_link(ui: &Ui, id: &str, words: &str, url: &str) {
    if Button::new(id, words, url).tone(Tone::Link).show(ui) {
        open_web(ui, url);
    }
}

/// Open `url` in the browser the window's platform has for it.
pub(crate) fn open_web(ui: &Ui, url: &str) {
    let Ok(url) = std::ffi::CString::new(url) else { return };
    // SAFETY: the handler the window's own context holds, called on its
    // thread with a string that outlives the call.
    ui.with_bound_context(|| unsafe {
        let ctx = dear_imgui_rs::sys::igGetCurrentContext();
        if let Some(open) = dear_imgui_rs::sys::igGetPlatformIO_Nil().as_ref().and_then(|io| io.Platform_OpenInShellFn) {
            open(ctx, url.as_ptr());
        }
    });
}

/// What was done to a [`Tool`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolHit {
    Run,
    /// Held, right-clicked, or Down: open the others of its kind with
    /// [`fly_out`].
    More,
}

/// An icon that is pressed: a toolbar's button, a tool of the strip.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tool<'a> {
    id: &'a str,
    icon: Icon,
    name: &'a str,
    does: &'a str,
    key: Bound,
    on: bool,
    lit: bool,
    more: bool,
    side: f32,
    accent: bool,
    off: Option<&'a str>,
}

thread_local! {
    /// A tool held since when, until its others open.
    static HELD: Cell<Option<(u32, f64)>> = const { Cell::new(None) };
}

impl<'a> Tool<'a> {
    pub(crate) fn new(id: &'a str, icon: Icon, name: &'a str, does: &'a str) -> Self {
        Self { id, icon, name, does, key: Bound::None, on: false, lit: false, more: false, side: size::TOOL, accent: false, off: None }
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// The tool in hand: the accent's face.
    pub(crate) fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// A switch, and whether it is on: a dark face with a blue edge, so it
    /// never reads as the tool in hand.
    pub(crate) fn switch(mut self, on: bool) -> Self {
        self.lit = on;
        self
    }

    /// It has others of its kind behind it: a corner mark.
    pub(crate) fn more(mut self) -> Self {
        self.more = true;
        self
    }

    /// Its square, when not [`size::TOOL`] (a tab's pin and cross).
    pub(crate) fn side(mut self, side: f32) -> Self {
        self.side = side;
        self
    }

    /// It sits on the accent (a focused title, the tab in front).
    pub(crate) fn over_accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Whether it was run.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        self.answer(ui) == Some(ToolHit::Run)
    }

    pub(crate) fn answer(&self, ui: &Ui) -> Option<ToolHit> {
        self.answer_with(ui, &format!("##{}", self.id), |dl, at, size, off| {
            icon::draw_tool_at(ui, dl, self.icon, at, size, off);
        })
    }

    /// A tool whose icon has a custom drawing, keeping its exact item label.
    pub(in crate::ui::kit) fn answer_with(
        &self,
        ui: &Ui,
        item_label: &str,
        paint_icon: impl FnOnce(&Paint, [f32; 2], f32, bool),
    ) -> Option<ToolHit> {
        let tip = Tip::new(self.name, self.does).key(self.key);
        let (on, off) = {
            let _off = theme::off(ui, self.off);
            let off = self.off.is_some() || ui.clone_style().alpha() < 1.0;
            (touch(ui, item_label, [self.side; 2], &tip), off)
        };
        if on.id == 0 {
            // Its bar has no room for it.
            if self.on {
                in_hand();
            }
            return None;
        }
        let dl = theme::paint();
        let face = tool_face(&on, self.on, self.lit, self.accent, off);
        fill(&dl, on.min, on.max, face);
        if self.lit && !off {
            line(&dl, on.min, on.max, t::LINK);
        }
        let icon = if self.side < size::TOOL { BUTTON_ICON } else { size::ICON };
        let side = icon.min((self.side - 2.0 * BORDER).max(0.0));
        let at = on.min.map(|v| mid(v, self.side, side));
        paint_icon(&dl, at, side, off);
        if self.more {
            corner(&dl, on.max);
        }
        finish_button(ui, &dl, &on, off, self.on || self.accent);
        if self.more && !off && self.opens(ui, &on) {
            return Some(ToolHit::More);
        }
        on.clicked.then_some(ToolHit::Run)
    }

    fn opens(&self, ui: &Ui, on: &Touch) -> bool {
        if ui.is_item_clicked_with_button(MouseButton::Right) || on.key(ui, Key::DownArrow) {
            return true;
        }
        let now = ui.time();
        let held = HELD.get().filter(|(id, _)| *id == on.id);
        if on.pressed {
            HELD.set(Some((on.id, now)));
        } else if !on.held && held.is_some() {
            HELD.set(None);
        } else if let Some((_, since)) = held {
            crate::perf::keep_drawing("tool held");
            if now - since >= 0.3 {
                HELD.set(None);
                return true;
            }
        }
        false
    }
}

/// A strip tool using the icon font, with an optional menu mark.
/// The font glyph is part of the stable item label.
pub(crate) fn tool(ui: &Ui, glyph: &str, id: &str, on: bool, opens: bool) -> bool {
    let item_label = format!("{glyph}##{id}");
    let button = Tool::new(id, Icon::Label, id, "").side(theme::control_h()).switch(on);
    let hit = glyph_tool(ui, &item_label, glyph, &button, opens);
    if opens {
        audit::record_shown(Kind::Menu, &item_label, &format!("{glyph} {}", audit::CHEVRON));
    } else {
        audit::record(Kind::Tool, &item_label);
    }
    hit == Some(ToolHit::Run)
}

/// Draw a tool using a font glyph, in a square of the caller's size.
pub(crate) fn icon_button_sized(ui: &Ui, glyph: &str, id: &str, tip: &str, on: bool, side: f32) -> bool {
    let item_label = format!("{glyph}##{id}");
    let button = Tool::new(id, Icon::Label, id, tip).side(side).switch(on);
    let hit = glyph_tool(ui, &item_label, glyph, &button, false);
    if !tip.is_empty() {
        super::tips::says(ui, tip);
    }
    hit == Some(ToolHit::Run)
}

fn glyph_tool(ui: &Ui, item_label: &str, glyph: &str, button: &Tool<'_>, marked: bool) -> Option<ToolHit> {
    button.answer_with(ui, item_label, |dl, at, size, off| {
        let _font = theme::icon_size(ui, size);
        let [w, _] = ui.calc_text_size(glyph);
        let hot = button.lit || ui.is_item_hovered() || ui.is_item_active();
        let ink = if off { t::DISABLED } else if hot { t::TEXT } else { t::DIM };
        let y = at[1] - (button.side - size) * 0.5;
        dl.add_text([at[0] + (size - w) * 0.5, theme::text_top(ui, y, button.side)], theme::ink(ink), glyph);
        if marked {
            corner(dl, ui.item_rect_max());
        }
    })
}

fn tool_face(on: &Touch, selected: bool, switched: bool, over_accent: bool, off: bool) -> [f32; 4] {
    if off {
        theme::FLAT_BUTTON
    } else if on.held {
        t::ACCENT_PRESS
    } else if selected {
        t::ACCENT
    } else if on.hovered {
        if over_accent { t::ON_ACCENT_HOVER } else { t::FIELD_HOVER }
    } else if switched {
        t::PANE
    } else {
        theme::FLAT_BUTTON
    }
}

/// The five point triangle, a point inside the tool's transparent border.
fn corner(dl: &Paint, b: [f32; 2]) {
    let [x, y] = b.map(|v| v - BORDER);
    dl.add_poly(&[[x - 5.0, y], [x, y], [x, y - 5.0]], theme::ink(t::DIM));
}

/// The others of a tool, under it, from the frame `open` is true:
/// `rows` draws them as [`super::menu::MenuRow`]s, and letting go of the
/// press that opened it over one picks it.
pub(crate) fn fly_out(ui: &Ui, id: &str, open: bool, rows: impl FnOnce()) {
    let list = format!("##{id}-more");
    if open {
        super::menu::open_below(ui, &list, ui.is_mouse_down(MouseButton::Left));
    }
    if let Some(_list) = super::menu::popup(ui, &list) {
        rows();
    }
}

/// What was pressed of a [`split`] button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Split {
    Main,
    Menu,
}

/// A command with a menu of its kind at its right: Play here. `lit` while
/// what it starts is running.
pub(crate) fn split(ui: &Ui, id: &str, icon: Icon, tip: &Tip<'_>, lit: bool, off: Option<&str>) -> Option<Split> {
    let words = tip.name;
    let h = size::TOOL;
    let pad = space::FIELD;
    let w = size::ICON + space::ICON + ui.calc_text_size(words)[0] + pad + space::ICON;
    let (main, more) = {
        let _off = theme::off(ui, off);
        let main = touch(ui, &label(words, id), [w.ceil(), h], tip);
        ui.same_line_with_spacing(0.0, 0.0);
        let more = touch(ui, &format!("##{id}-more"), [BUTTON_ICON + pad, h], &Tip::new("More", "Shows the other ways to do it"));
        (main, more)
    };
    let dl = theme::paint();
    let disabled = off.is_some();
    let opacity = if disabled { TOOL_OFF_ALPHA } else { 1.0 };
    let face = |on: &Touch| {
        let hot = tool_face(on, false, false, false, disabled);
        if lit && hot == theme::FLAT_BUTTON { t::PLAY_ON } else { hot }
    };
    if main.id != 0 {
        fill(&dl, main.min, main.max, face(&main));
        icon::draw_tool(ui, &dl, icon, [main.min[0] + pad, mid(main.min[1], h, size::ICON)], disabled);
        let x = main.min[0] + pad + size::ICON + space::ICON;
        text(ui, &dl, x, main.min[1], h, main.max[0] - x, if disabled { t::DISABLED } else { t::TEXT }, words);
    }
    if more.id != 0 {
        fill(&dl, more.min, more.max, face(&more));
        icon::draw_at(ui, Icon::Down, [more.min[0], mid(more.min[1], h, BUTTON_ICON)], BUTTON_ICON, opacity);
    }
    if main.id != 0 {
        finish_button(ui, &dl, &main, disabled, false);
    }
    if more.id != 0 {
        finish_button(ui, &dl, &more, disabled, false);
    }
    if !disabled && (more.pressed || more.clicked && more.focused || main.key(ui, Key::DownArrow)) {
        Some(Split::Menu)
    } else {
        main.clicked.then_some(Split::Main)
    }
}

/// What a box is ticked with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Tick,
    Dot,
    Switch,
}

/// A box's face at `a`. `hot` is its row's.
pub(super) fn box_face(dl: &Paint, a: [f32; 2], mark: Mark, on: bool, changed: bool, edge: [f32; 4]) {
    let side = size::CHECK;
    let edge = if changed { t::LINK } else { edge };
    match mark {
        Mark::Dot => {
            let c = [a[0] + side * 0.5, a[1] + side * 0.5];
            dl.add_circle(c, side * 0.5, theme::ink(t::DOCUMENT)).build();
            dl.add_circle(c, side * 0.5 - 0.5, theme::ink(if on { t::LINK } else { edge })).filled(false).build();
            if on {
                dl.add_circle(c, 3.5, theme::ink(t::LINK)).build();
            }
        }
        Mark::Tick => {
            use super::field::{Tick, tick_face};
            tick_face(dl, a, if on { Tick::On } else { Tick::Off }, edge != t::DIM, theme::off_now().is_some());
        }
        Mark::Switch => {
            let b = [a[0] + 2.0 * side, a[1] + side];
            let off = theme::off_now().is_some();
            fill(dl, a, b, if on && !off { t::ACCENT } else { t::DOCUMENT });
            line(dl, a, b, if on && !off { t::LINK } else { edge });
            let x = if on { b[0] - side } else { a[0] };
            fill(dl, [x + 3.0, a[1] + 3.0], [x + side - 3.0, b[1] - 3.0], if off { t::DISABLED } else { t::TEXT });
        }
    }
}

/// The face of a tick at `a`, for a row that is ticked by a press anywhere on
/// it.
pub(super) fn tick_face(dl: &Paint, a: [f32; 2], on: bool, edge: [f32; 4]) {
    box_face(dl, a, Mark::Tick, on, false, edge);
}

fn boxed(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, changed: bool, off: Option<&str>, mark: Mark) -> bool {
    let (box_w, w) = if mark == Mark::Switch {
        (2.0 * size::CHECK, switch_width(ui, tip.name))
    } else {
        (size::CHECK, (size::CHECK + space::TAB + ui.calc_text_size(tip.name)[0]).ceil())
    };
    let _off = theme::off(ui, off);
    let label = label(tip.name, id);
    let tip = if tip.name.is_empty() { Tip { name: id, ..*tip } } else { *tip };
    let at = touch(ui, &label, [w, size::BUTTON], &tip);
    if at.id == 0 {
        return false;
    }
    let dl = theme::paint();
    let a = [at.min[0], mid(at.min[1], size::BUTTON, size::CHECK)];
    let disabled = theme::off_now().is_some();
    let edge = if disabled { t::DISABLED } else { at.ease(t::DIM, t::TEXT, t::ACCENT) };
    box_face(&dl, a, mark, on, changed, edge);
    let words = label.split("##").next().unwrap_or(&label);
    text(ui, &dl, a[0] + box_w + space::TAB, at.min[1], size::BUTTON, f32::MAX, if disabled { t::DISABLED } else { t::TEXT }, words);
    at.ring(ui, &dl, false);
    at.clicked
}

/// A checkbox and its words. Whether it was flipped.
pub(crate) fn check(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, tip, *on, changed, off, Mark::Tick);
    *on ^= hit;
    hit
}

/// A checkbox alone, whose words stand elsewhere: they are its tooltip's.
/// Whether it was flipped.
pub(crate) fn tick(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let at = touch(ui, &label(tip.name, id), [size::CHECK, size::BUTTON], tip);
    let dl = theme::paint();
    box_face(&dl, [at.min[0], mid(at.min[1], size::BUTTON, size::CHECK)], Mark::Tick, *on, false, at.ease(t::DIM, t::TEXT, t::ACCENT));
    at.ring(ui, &dl, false);
    *on ^= at.clicked;
    at.clicked
}

/// What a thing has, in a list of what it could have: its name with a tick,
/// or dim with none. There is no box round the tick, for no press flips it.
pub(crate) fn has(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, w: f32) {
    let at = touch(ui, &label(tip.name, id), [w, size::ROW], tip);
    let dl = theme::paint();
    let y = mid(at.min[1], size::ROW, size::CHECK);
    if on {
        let p = |x: f32, down: f32| [at.min[0] + 1.0 + x, y + 1.0 + down];
        dl.add_polyline(vec![p(2.0, 5.5), p(4.5, 8.0), p(9.0, 3.0)], theme::ink(t::LINK)).thickness(1.8).build();
    }
    let x = at.min[0] + size::CHECK + space::ICON;
    text(ui, &dl, x, at.min[1], size::ROW, at.max[0] - x, if on { t::TEXT } else { t::DISABLED }, tip.name);
    at.ring(ui, &dl, false);
}

/// One choice of a few that are all in view. Whether it was picked.
pub(crate) fn radio(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, changed: bool, off: Option<&str>) -> bool {
    boxed(ui, id, tip, on, changed, off, Mark::Dot) && !on
}

/// A setting that acts at once. Whether it was flipped.
pub(crate) fn toggle(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, tip, *on, changed, off, Mark::Switch);
    *on ^= hit;
    hit
}

/// The width of a switch and its label, including the trailing space.
pub(crate) fn switch_width(ui: &Ui, words: &str) -> f32 {
    let label = if words.is_empty() { 0.0 } else { space::TAB + ui.calc_text_size(words)[0] + space::WORD };
    (2.0 * size::CHECK + label).ceil()
}

/// A setting switch whose caller applies the change.
pub(crate) fn switch(ui: &Ui, words: &str, id: &str, on: bool) -> bool {
    let clicked = boxed(ui, id, &Tip::new(words, "Turns this setting on or off"), on, false, None, Mark::Switch);
    audit::record(Kind::Toggle, &label(words, id));
    clicked
}

/// A setting switch that applies its change to `on`.
pub(crate) fn flip_setting(ui: &Ui, words: &str, id: &str, on: &mut bool) -> bool {
    let clicked = switch(ui, words, id, *on);
    *on ^= clicked;
    clicked
}

/// One flag of a [`flags`] list: its bit, its name ("" for a bit with
/// none) and what it does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flag<'a> {
    pub bit: u32,
    pub name: &'a str,
    pub does: &'a str,
}

thread_local! {
    /// A press going down a flag list: the list, and what each row it
    /// passes is set to.
    static PAINT: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
    /// The lists whose unnamed bits are open.
    static UNNAMED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// How many flags a line of a list `width` wide holds: two when the longest
/// name of `list` fits half of it.
pub(crate) fn flags_across(ui: &Ui, list: &[Flag<'_>], width: f32) -> usize {
    let widest = list.iter().map(|f| ui.calc_text_size(f.name)[0]).fold(0.0, f32::max);
    1 + usize::from(widest + 6.0 + size::CHECK + 2.0 * space::TAB <= (width - 2.0) * 0.5)
}

/// Whether the bits with no name show in the list `id`, and open them.
pub(crate) fn unnamed_open(id: &str) -> bool {
    UNNAMED.with(|u| u.borrow().iter().any(|l| l == id))
}

pub(crate) fn open_unnamed(id: &str) {
    if !unnamed_open(id) {
        UNNAMED.with(|u| u.borrow_mut().push(id.to_owned()));
    }
}

/// Flags as a bordered list `width` wide, two to a line when their names
/// fit. The whole row takes
/// the press, and a press dragged down the list sets each row it passes to
/// the same. Bits with no name stay folded at its end. Whether `value`
/// changed; `was` is what the game shipped. `here` is the bit a page's own
/// row cursor is on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flags(ui: &Ui, id: &str, value: &mut u32, was: Option<u32>, list: &[Flag<'_>], width: f32, here: Option<u32>, off: Option<&str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let open = unnamed_open(id);
    let named = list.iter().filter(|f| !f.name.is_empty());
    let unnamed: Vec<&Flag<'_>> = list.iter().filter(|f| f.name.is_empty()).collect();
    let fold = usize::from(!unnamed.is_empty());
    let shown: Vec<&Flag<'_>> = named.chain(unnamed.iter().copied().filter(|_| open)).collect();
    let across = flags_across(ui, list, width);
    let cell = ((width - 2.0) / across as f32).floor();
    let height = (shown.len().div_ceil(across) + fold) as f32 * size::FLAG + 2.0;
    let b = [x + width, y + height];
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::LIST);
    line(&dl, [x, y], b, t::FIELD_LINE);
    let before = *value;
    let _off = theme::off(ui, off);
    let mut top = y + 1.0;
    for (n, flag) in shown.iter().enumerate() {
        let left = x + 1.0 + (n % across) as f32 * cell;
        let mask = 1u32.checked_shl(flag.bit).unwrap_or(0);
        let on = *value & mask != 0;
        let bit = format!("Bit {}", flag.bit);
        let name = if flag.name.is_empty() { &bit } else { flag.name };
        let tip = Tip::new(name, flag.does).note(if flag.name.is_empty() { "It has no name" } else { &bit }).key(Bound::Focused("Space"));
        ui.set_cursor_screen_pos([left, top]);
        let at = tight(ui, || touch(ui, &label(name, &format!("{id}-{}", flag.bit)), [cell, size::FLAG], &tip));
        fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
        let changed = was.is_some_and(|w| (w ^ *value) & mask != 0);
        box_face(&dl, [left + 5.0, mid(top, size::FLAG, size::CHECK)], Mark::Tick, on, changed, at.ease(t::DIM, t::TEXT, t::ACCENT));
        text(ui, &dl, left + 5.0 + size::CHECK + space::TAB, top, size::FLAG, cell - 30.0, t::TEXT, name);
        finish(ui, &dl, at.min, at.max, at.focused || here == Some(flag.bit), false);
        if painted(ui, id, &at, on, off.is_some()) {
            *value ^= mask;
        }
        if n % across + 1 == across || n + 1 == shown.len() {
            top += size::FLAG;
        }
    }
    if fold > 0 {
        ui.set_cursor_screen_pos([x + 1.0, top]);
        let words = format!("{} with no name", unnamed.len());
        let tip = Tip::new(&words, "Shows or hides the bits nobody has named");
        let at = tight(ui, || touch(ui, &label(&words, &format!("{id}-unnamed")), [width - 2.0, size::FLAG], &tip));
        fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
        icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [x + 4.0, mid(top, size::FLAG, size::ICON)]);
        text(ui, &dl, x + 6.0 + size::CHECK + space::TAB, top, size::FLAG, width - 32.0, t::DIM, &words);
        at.ring(ui, &dl, false);
        if at.clicked {
            if open {
                UNNAMED.with(|u| u.borrow_mut().retain(|l| l != id));
            } else {
                open_unnamed(id);
            }
        }
    }
    end_at(ui, [x, b[1]]);
    *value != before
}

/// Whether a flag's row flips this frame: pressed, or passed by a press
/// that is going down the list.
fn painted(ui: &Ui, id: &str, at: &Touch, on: bool, off: bool) -> bool {
    if off || theme::posed().is_some() {
        return false;
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        PAINT.with(|p| *p.borrow_mut() = None);
        return at.clicked && at.focused;
    }
    if at.pressed {
        PAINT.with(|p| *p.borrow_mut() = Some((id.to_owned(), !on)));
        return true;
    }
    let to = PAINT.with(|p| p.borrow().as_ref().filter(|(l, _)| l == id).map(|(_, to)| *to));
    to.is_some_and(|to| to != on && ui.is_mouse_hovering_rect(at.min, at.max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_width_includes_its_border_padding_and_icon_gap() {
        let button = Button::default();
        assert_eq!(size::BUTTON, 20.0);
        assert_eq!(button.width_for(button.content(40.0)), 58.0);
        let icon = button.icon(Icon::Open);
        assert_eq!(icon.width_for(icon.content(40.0)), 76.0);
        let big = icon.big();
        assert_eq!(big.height, Some(24.0));
        assert_eq!(big.width_for(big.content(20.0)), 80.0);
        assert_eq!(big.width_for(big.content(60.0)), 104.0);
    }

    #[test]
    fn button_gradients_end_when_held_or_disabled() {
        let hover = Touch { hovered: true, ..Touch::default() };
        let held = Touch { hovered: true, held: true, ..Touch::default() };
        let (top, bottom, edge, _) = button_colours(Tone::Plain, &Touch::default(), false);
        assert_eq!((top, bottom, edge), (theme::illustration_ink(0x46464d), theme::illustration_ink(0x3d3d44), theme::illustration_ink(0x555558)));
        assert_eq!(button_colours(Tone::Plain, &hover, false).2, theme::illustration_ink(0x6a6a70));
        assert_eq!(button_colours(Tone::Plain, &held, false).2, theme::illustration_ink(0x007acc));
        assert_eq!(button_colours(Tone::Primary, &held, false).0, theme::illustration_ink(0x0061a3));
        assert_eq!(button_colours(Tone::Primary, &held, true), (t::WINDOW, t::WINDOW, t::LINE, t::DISABLED));
    }

    #[test]
    fn a_tool_in_hand_and_a_switch_have_distinct_faces() {
        let rest = Touch::default();
        let held = Touch { hovered: true, held: true, ..Touch::default() };
        assert_eq!(size::TOOL, 24.0);
        assert_eq!(size::ICON, 16.0);
        assert_eq!(tool_face(&rest, true, false, false, false), theme::illustration_ink(0x007acc));
        assert_eq!(tool_face(&rest, false, true, false, false), theme::illustration_ink(0x252526));
        assert_eq!(tool_face(&held, false, true, false, false), theme::illustration_ink(0x0061a3));
        assert_eq!(tool_face(&held, true, false, false, true), theme::FLAT_BUTTON);
    }
}
