//! Studio's modal. Only the body scrolls. A page chooses the contents and
//! returns true when its action succeeded, so a failed write keeps the
//! fields, selection and keyboard in place.

use std::cell::Cell;
use dear_imgui_rs::{ChildFlags, Key, PopupQueryFlags, StyleColor, StyleVar, Ui, WindowFlags, sys};

use super::button::{Button, Tone};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, line, mid, text, touch};
use super::{feedback, field, focus, popup_anchor, prose, row::Row, words};
use crate::theme;

/// The Open dialog's name, whose frame is its own.
pub(crate) const OPEN: &str = "Open###studio-open";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Foot {
    Does,
    Other,
    Leaves,
}

pub(crate) enum PreviewPane {
    Choices,
    Detail,
}

thread_local! {
    // A nested picker saves the enclosing form's request.
    static CHOICES: std::cell::RefCell<std::collections::HashMap<u32, usize>> = Default::default();
    static FIRST: Cell<Option<bool>> = const { Cell::new(None) };
    static REVIEWED: std::cell::RefCell<std::collections::HashSet<(u32, u32)>> = Default::default();
}

fn forget(id: u32) {
    CHOICES.with_borrow_mut(|c| c.remove(&id));
    REVIEWED.with_borrow_mut(|seen| seen.retain(|(owner, _)| *owner != id));
}

pub(super) fn first_field(ui: &Ui, enabled: bool) -> bool {
    if enabled && FIRST.get() == Some(true) {
        FIRST.set(Some(false));
        ui.set_keyboard_focus_here();
        true
    } else {
        false
    }
}

pub(super) fn field_height(normal: f32) -> f32 {
    if FIRST.get().is_some() { size::dialog_control() } else { normal }
}

pub(super) fn in_row<T>(draw: impl FnOnce() -> T) -> T {
    let docked = FIRST.get().is_none();
    if docked { FIRST.set(Some(false)); }
    let result = draw();
    if docked { FIRST.set(None); }
    result
}

#[derive(Debug, PartialEq)]
struct Layout {
    width: f32,
    head: f32,
    body_max: f32,
    foot: f32,
}

fn layout([w, h]: [f32; 2], frame: Frame) -> Layout {
    let margin = space::dialog_margin() * 2.0;
    let width = frame.width().min(w - margin).max(1.0);
    let head = frame.title_height();
    let foot = frame.footer_height();
    let height = if let Frame::Command(rows) = frame {
        let fit = super::find::height(rows) + frame.body_top() + body_bottom();
        (h - Frame::command_top() - space::dialog_margin()).min(fit).min(super::find::SIZE[1])
    } else {
        frame.fixed_height().map_or(h - margin, |height| height.min(h - margin))
    };
    Layout { width, head, body_max: (height - head - foot).max(1.0), foot }
}

fn list_height(rows: usize, editing: bool) -> f32 {
    let extra = if editing { space::edge() } else { 0.0 };
    (rows as f32 * size::dialog_row() + extra).min(size::dialog_cap()) + 4.0 * size::dialog_border()
}

/// The ID is the original ImGui label, including its stable ### suffix.
pub(crate) struct Dialog<'a> {
    id: &'a str,
    title: &'a str,
    lead: &'a str,
    frame: Frame,
    close_id: &'a str,
}

impl<'a> Dialog<'a> {
    pub(crate) fn new(id: &'a str) -> Self {
        let frame = if id == OPEN { Frame::Open } else { Frame::Standard };
        Self { id, title: id.split("##").next().unwrap_or(id), lead: "", frame, close_id: "dialog-close" }
    }

    pub(crate) fn close_id(mut self, id: &'a str) -> Self {
        self.close_id = id;
        self
    }

    pub(crate) fn title(mut self, title: &'a str) -> Self {
        self.title = title;
        self
    }

    /// Enclose names in stars, as in kit prose.
    pub(crate) fn lead(mut self, words: &'a str) -> Self {
        self.lead = words;
        self
    }

    pub(crate) fn preview(mut self) -> Self {
        if self.frame != Frame::Open { self.frame = Frame::Preview; }
        self
    }

    /// A gallery with a live detail pane and enough room for three pictures.
    pub(crate) fn sky_picker(mut self) -> Self {
        self.frame = Frame::SkyPicker;
        self
    }

    /// The command results open below the toolbar and shrink to a short list.
    pub(crate) fn command(mut self, rows: usize) -> Self {
        self.frame = Frame::Command(rows);
        self
    }

    /// One size for every kind in File > New.
    pub(crate) fn creation(mut self) -> Self {
        self.frame = Frame::New;
        self
    }

    /// A wide creation dialog with illustrated choices and its lead in the title band.
    pub(crate) fn card_creation(mut self) -> Self {
        self.frame = Frame::CardCreation;
        self
    }

    /// A summary with two columns of facts and a checklist.
    pub(crate) fn report(mut self) -> Self {
        self.frame = Frame::Report;
        self
    }

    /// An inert instance for the component sheet. It shares the live
    /// head, body and footer without taking focus or opening a popup.
    pub(super) fn specimen(self, ui: &Ui, at: [f32; 2], height: f32, draw: impl FnOnce(&Body<'_>)) {
        let bounds = layout([self.frame.width() + 2.0 * space::dialog_margin(), height + 2.0 * space::dialog_margin()], self.frame);
        let end = [at[0] + bounds.width, at[1] + height];
        let dl = theme::paint();
        fill(&dl, at, end, t::WINDOW);
        ui.set_cursor_screen_pos(at);
        let padding = theme::Around::default().pair(sys::ImGuiStyleVar_WindowPadding, [0.0; 2]);
        super::touch::still(ui, self.id, [bounds.width, height], || {
            drop(padding);
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
            self.head(ui, &bounds);
            let d = Body {
                ui, id: ui.get_id(self.id).raw(), bounds, frame: self.frame, lead: self.body_lead(), under: true, close: false, appearing: false,
                escaped: Cell::new(false), foot: Cell::new(false), accept: Cell::new(false), return_taken: Cell::new(false), note: Default::default(), inline_error: Default::default(),
            };
            draw(&d);
        });
        line(&dl, at, end, self.frame.border());
    }

    pub(crate) fn show(self, ui: &Ui, want: &mut bool, draw: impl FnOnce(&Body<'_>) -> bool) {
        let up = ui.is_popup_open(self.id);
        let id = ui.get_id(self.id).raw();
        if !up || !*want {
            forget(id);
        }
        if !*want {
            if up {
                close_popup_unshown(self.id);
            }
            return;
        }
        if !up {
            ui.open_popup(self.id);
        }
        focus::before_modal(ui, self.id);
        let viewport = ui.main_viewport();
        let [x, y] = viewport.work_pos();
        let [w, h] = viewport.work_size();
        let bounds = layout([w, h], self.frame);
        let width = bounds.width;
        let height = bounds.head + bounds.body_max + bounds.foot;
        let (top, pivot, min_height) = if matches!(self.frame, Frame::Command(_)) {
            (Frame::command_top(), 0.0, height)
        } else {
            (h * 0.5, 0.5, self.frame.fixed_height().map_or(0.0, |_| height))
        };
        popup_anchor::next_window_bounds([width, min_height], [width, height]);
        // SAFETY: next-window request on the current UI thread.
        unsafe {
            sys::igSetNextWindowPos(
                sys::ImVec2_c { x: x + w * 0.5, y: y + top },
                sys::ImGuiCond_Always, sys::ImVec2_c { x: 0.5, y: pivot },
            );
        }
        let popup = {
            let _look = theme::Around::default()
                .colour(StyleColor::PopupBg, t::WINDOW)
                .colour(StyleColor::WindowBg, t::WINDOW)
                .one(sys::ImGuiStyleVar_WindowRounding, 0.0)
                .one(sys::ImGuiStyleVar_WindowBorderSize, 0.0)
                .pair(sys::ImGuiStyleVar_WindowPadding, [0.0; 2]);
            let flags = WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
            ui.begin_modal_popup_config(self.id).flags(flags).begin()
        };
        let Some(_modal) = popup else {
            *want = false;
            return;
        };
        let _density = t::density::density(ui, t::density::Density::Comfortable);
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        let under = covered(ui);
        let has_foot = bounds.foot > 0.0;
        let close = bounds.head > 0.0 && self.head(ui, &bounds);
        let d = Body {
            ui, id, bounds, frame: self.frame, lead: self.body_lead(), under, close, appearing: ui.is_window_appearing(),
            escaped: Cell::new(false), foot: Cell::new(false), accept: Cell::new(false), return_taken: Cell::new(false), note: Default::default(), inline_error: Default::default(),
        };
        let done = draw(&d);
        let cancel = if has_foot && !d.foot.get() { d.dismiss() } else { d.cancelled() };
        if done || cancel {
            forget(id);
            ui.close_current_popup();
            *want = false;
        }
    }

    fn body_lead(&self) -> &'a str {
        if self.frame == Frame::CardCreation { "" } else { self.lead }
    }

    fn head(&self, ui: &Ui, bounds: &Layout) -> bool {
        let lead = if self.frame == Frame::CardCreation { self.lead } else { "" };
        head(ui, self.title, lead, self.close_id, bounds, self.frame)
    }
}

fn covered(ui: &Ui) -> bool {
    ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID)
}

fn head(ui: &Ui, title: &str, lead: &str, close_id: &str, bounds: &Layout, frame: Frame) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let (w, h) = (bounds.width, bounds.head);
    let inset = size::dialog_inset();
    let side = size::dialog_close();
    let dl = theme::paint();
    crate::paint_probe::structure("band", title, [x, y, x + w, y + h], &[]);
    {
        let _paint = crate::paint_probe::role("band");
        let [top, bottom] = frame.title_fill();
        dl.add_rect_down([x, y], [x + w, y + h], theme::ink(top), theme::ink(bottom));
        let room = w - inset - side - space::edge();
        let title_width = {
            let _font = words::push_bold(ui);
            text(ui, &dl, x + inset, y, h, room, if frame == Frame::SkyPicker { t::ON_SELECTED } else { t::TEXT }, title)
        };
        let after = title_width + size::dialog_column();
        text(ui, &dl, x + inset + after, y, h, room - after, t::DIM, lead);
    }
    let top = mid(y, h, side);
    ui.set_cursor_screen_pos([x + w - side - frame.close_inset(), top]);
    let tip = Tip::new("Close", "Dismisses this dialog").key(Bound::Own("Escape"));
    let label = super::touch::label("", close_id);
    let on = touch(ui, &label, [side; 2], &tip);
    if on.hovered || on.held {
        fill(&dl, on.min, on.max, t::BUTTON);
    }
    let glyph = frame.close_glyph();
    icon::draw_at(ui, Icon::Close, [mid(on.min[0], side, glyph), mid(top, side, glyph)], glyph, 1.0);
    on.ring(ui, &dl, false);
    end_at(ui, [x, y + h]);
    on.clicked && !return_pressed(ui)
}

fn return_pressed(ui: &Ui) -> bool {
    let io = ui.io();
    !io.key_super() && !io.key_ctrl() && !io.key_alt()
        && [Key::Enter, Key::KeypadEnter].into_iter().any(|k| ui.is_key_pressed_with_repeat(k, false))
}

pub(crate) struct Body<'a> {
    ui: &'a Ui,
    id: u32,
    bounds: Layout,
    frame: Frame,
    lead: &'a str,
    under: bool,
    close: bool,
    appearing: bool,
    escaped: Cell<bool>,
    foot: Cell<bool>,
    accept: Cell<bool>,
    return_taken: Cell<bool>,
    note: std::cell::RefCell<String>,
    inline_error: std::cell::RefCell<String>,
}

impl Body<'_> {
    /// All scrolling content lives here. The child shares the modal's Tab
    /// order and takes only the height of its contents, up to the work area.
    pub(crate) fn body<T: Default>(&self, draw: impl FnOnce() -> T) -> T {
        self.body_named("##dialog-body", draw)
    }

    /// A command search has its own single line of keys or errors.
    pub(crate) fn command_results<T: Default>(&self, draw: impl FnOnce([f32; 2]) -> T) -> T {
        self.body(|| {
            let [w, h] = self.ui.content_region_avail();
            draw([w.max(1.0), (h - body_bottom()).max(1.0)])
        })
    }

    /// Retain the identity of an existing scroll region.
    pub(crate) fn body_named<T: Default>(&self, id: &str, draw: impl FnOnce() -> T) -> T {
        let ui = self.ui;
        let w = self.bounds.width;
        let pad = self.frame.body_inset();
        let mut result = T::default();
        let mut flags = ChildFlags::NAV_FLATTENED | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
        let height = if matches!(self.frame, Frame::Command(_)) {
            self.bounds.body_max
        } else {
            popup_anchor::next_window_bounds([w, 0.0], [w, self.bounds.body_max]);
            flags |= ChildFlags::AUTO_RESIZE_Y | ChildFlags::ALWAYS_AUTO_RESIZE;
            0.0
        };
        let look = theme::Around::default().pair(sys::ImGuiStyleVar_WindowPadding, [pad, 0.0]);
        super::pane::window::scroll(ui, id, [w, height], WindowFlags::HORIZONTAL_SCROLLBAR, flags, "the middle of a dialog", || {
            drop(look);
            let old = FIRST.replace(Some(self.appearing && !self.under));
            let _space = ui.push_style_var(StyleVar::ItemSpacing([space::edge(); 2]));
            let [x, y] = ui.cursor_screen_pos();
            let top = if self.lead.is_empty() { self.frame.body_top() } else { space::icon() };
            end_at(ui, [x, y + top]);
            if !self.lead.is_empty() {
                prose::lead(ui, self.lead, self.width());
                self.space(size::dialog_column());
            }
            result = draw();
            let bottom = ui.cursor_screen_pos()[1];
            end_at(ui, [x, bottom + body_bottom()]);
            FIRST.set(old);
        });
        result
    }

    /// A compact list of kinds beside a scrolling form. The body and its
    /// footer keep the same owners for Return, Escape and first-field focus.
    pub(crate) fn categories(
        &self, id: &str, choices: &[(&str, Icon, &str)], current: usize,
        draw: impl FnOnce(usize),
    ) -> usize {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = self.width();
        let left = NEW_KIND_RAIL.min(width * 0.4);
        let gap = size::dialog_column().min(width - left);
        let p = size::dialog_border();
        let room = self.bounds.body_max - self.frame.body_top() - size::dialog_inset();
        let height = (choices.len() as f32 * size::DIALOG_KIND_ROW + 2.0 * p).min(room).max(1.0);
        let mut selected = current.min(choices.len().saturating_sub(1));
        let mut in_list = !ui.is_any_item_active() && !ui.is_any_item_focused();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + left, y + height], t::DOCUMENT);
        line(&dl, [x, y], [x + left, y + height], t::LINE);
        ui.set_cursor_screen_pos([x + p, y + p]);
        let rail = [(left - 2.0 * p).max(1.0), (height - 2.0 * p).max(1.0)];
        super::touch::scroll(ui, &format!("##{id}-choices"), rail, || {
            super::touch::tight(ui, || {
                for (i, &(name, icon, does)) in choices.iter().enumerate() {
                    let hit = Row::new(&format!("{id}-kind-{i}"), name).icon(icon).list()
                        .selected(i == current, true).does(does).pick_kind(ui);
                    in_list |= hit.at.focused;
                    if hit.clicked || hit.opened { selected = i; }
                }
            });
        });
        if in_list { selected = self.step(selected, choices.len()); }
        ui.set_cursor_screen_pos([x + left + gap, y]);
        super::touch::scroll(ui, &format!("##{id}-form-{selected}"), [(width - left - gap).max(1.0), height], || draw(selected));
        end_at(ui, [x, y + height + space::edge()]);
        selected
    }

    /// A page with its own tools and scrolling views needs a definite
    /// height before it can divide the space between them.
    pub(crate) fn panel(&self, id: &str, draw: impl FnOnce([f32; 2])) {
        self.body(|| {
            let ui = self.ui;
            let used = ui.cursor_pos()[1] + size::dialog_inset();
            let height = (self.bounds.body_max - used).clamp(size::dialog_cap(), 2.0 * size::dialog_cap());
            super::touch::scroll(ui, id, [self.width(), height], || draw(ui.content_region_avail()));
        });
    }

    pub(crate) fn width(&self) -> f32 {
        self.ui.content_region_avail()[0].max(1.0)
    }

    fn space(&self, n: f32) {
        let [x, y] = self.ui.cursor_screen_pos();
        end_at(self.ui, [x, y + n]);
    }

    pub(crate) fn note(&self, words: impl Into<String>) {
        self.note.replace(words.into());
    }

    /// A choice in the body used Return for itself.
    pub(crate) fn keep_open_on_return(&self) {
        self.return_taken.set(true);
    }

    pub(crate) fn ask(&self, question: &str, detail: &str) {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let icon = size::dialog_close();
        let left = icon + size::dialog_column();
        let w = (self.width() - left).max(1.0);
        icon::draw_at(ui, Icon::Warning, [x, y + WARNING_GLYPH_TOP], icon, 1.0);
        ui.set_cursor_screen_pos([x + left, y]);
        {
            let _font = words::push_bold(ui);
            words::paragraph(ui, question, t::TEXT, w);
        }
        if !detail.is_empty() {
            let top = ui.item_rect_max()[1].max(y + size::dialog_line_h());
            ui.set_cursor_screen_pos([x + left, top]);
            words::paragraph(ui, detail, t::DIALOG_LABEL, w);
        }
        end_at(ui, [x, ui.item_rect_max()[1].max(y + WARNING_GLYPH_TOP + icon) + space::edge()]);
    }

    pub(crate) fn progress(&self, fraction: Option<f32>, remaining: &str) {
        feedback::progress(self.ui, self.width(), fraction);
        self.space(space::edge());
        words::paragraph(self.ui, remaining, t::DIM, self.width());
    }

    /// Estimate from completed units only. A job without a total can
    /// report elapsed time, but has no reliable finish time.
    pub(crate) fn working(&self, fraction: Option<f32>, elapsed: f32, note: &str) {
        let when = match fraction {
            Some(f) if f > 0.0 && f < 1.0 && elapsed >= 1.0 => {
                let left = (elapsed * (1.0 - f) / f).ceil() as u64;
                format!("About {left} s left.")
            }
            _ => format!("{} s so far.", elapsed as u64),
        };
        self.progress(fraction, &format!("{when} {note}"));
    }

    pub(crate) fn form<T>(&self, label: &str, draw: impl FnOnce(f32) -> T) -> T {
        if self.frame == Frame::CardCreation {
            super::form::dialog_row_with_label(self.ui, label, size::CARD_CREATION_LABEL, size::dialog_column(), draw)
        } else {
            super::form::dialog_row(self.ui, label, draw)
        }
    }

    pub(crate) fn starter_slot(&self) {
        let top = 2.0 * (size::dialog_control() + space::edge());
        self.space((top - self.ui.cursor_pos()[1]).max(0.0));
    }

    /// Keep the destination below the space for three fields, a starter
    /// preview and its options, even for kinds without a picture.
    pub(crate) fn destination_slot(&self) {
        let rows = 4.0 * (size::dialog_control() + space::edge());
        let top = rows + super::form::source_height() + space::edge();
        self.space((top - self.ui.cursor_pos()[1]).max(0.0));
    }

    pub(crate) fn error(&self, why: &str) {
        self.error_in(why, self.width());
    }

    fn error_in(&self, why: &str, width: f32) {
        #[cfg(test)]
        super::audit::form_error(why);
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let left = ERROR_GLYPH + ERROR_GAP;
        let w = (width - left).max(1.0);
        let top = mid(y, ui.text_line_height(), ERROR_GLYPH);
        icon::draw_at(ui, Icon::Error, [x, top], ERROR_GLYPH, 1.0);
        ui.set_cursor_screen_pos([x + left, y]);
        words::paragraph(ui, why, t::DIALOG_ERROR, w);
        if ui.is_item_visible() {
            self.inline_error.replace(why.to_owned());
        }
    }

    pub(crate) fn input(&self, label: &str, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, error: Option<&str>) -> bool {
        self.input_field(label, field::TextField::new(id, tip, hint, self.width()), value, error)
    }

    pub(crate) fn input_field(&self, label: &str, field: field::TextField<'_>, value: &mut String, error: Option<&str>) -> bool {
        self.form(label, |w| {
            let w = self.frame.field_width(w);
            let ui = self.ui;
            let at = ui.cursor_screen_pos();
            let changed = field.with_width(w).show(ui, value);
            let reviewed = self.reviewed(field.id(), changed);
            if let Some(why) = error.filter(|_| reviewed) {
                line(&theme::paint(), at, [at[0] + w, at[1] + size::dialog_control()], t::DIALOG_DANGER);
                ui.set_cursor_screen_pos([at[0], at[1] + size::dialog_control() + space::icon()]);
                self.error_in(why, w);
            }
            changed
        })
    }

    /// Ask just after the input. Editing clears an old diagnosis until
    /// the person leaves the field or tries to submit the new value.
    pub(crate) fn reviewed(&self, field: &str, changed: bool) -> bool {
        let key = (self.id, self.ui.get_id(field).raw());
        REVIEWED.with_borrow_mut(|seen| {
            if changed { seen.remove(&key); }
            if !self.blocked() && (self.ui.is_item_deactivated() || return_pressed(self.ui)) {
                seen.insert(key);
            }
            seen.contains(&key)
        })
    }

    pub(crate) fn search(&self, id: &str, hint: &str, value: &mut String) -> bool {
        self.search_with_initial_focus(id, hint, value, true)
    }

    /// Leave the initial keyboard focus to a field below this search
    /// when the dialog opens directly on an editable row.
    pub(crate) fn search_with_initial_focus(&self, id: &str, hint: &str, value: &mut String, initial: bool) -> bool {
        let search = field::Search::new(id, hint, self.width());
        if initial || FIRST.get() != Some(true) {
            return search.show(self.ui, value, &mut false).0;
        }
        FIRST.set(Some(false));
        let changed = search.show(self.ui, value, &mut false).0;
        FIRST.set(Some(true));
        changed
    }

    /// Keep a list's selection between frames, including a selection
    /// changed by an arrow while the search still owns the caret.
    pub(crate) fn cursor(&self, count: usize, initial: usize) -> usize {
        let start = CHOICES.with_borrow(|c| c.get(&self.id).copied().unwrap_or(initial));
        let at = self.step(start, count);
        self.select(at);
        at
    }

    /// A short-lived cursor for lists that have no persistent selection.
    pub(crate) fn selection(&self, count: usize) -> usize {
        self.cursor(count, 0)
    }

    pub(crate) fn select(&self, at: usize) {
        CHOICES.with_borrow_mut(|c| c.insert(self.id, at));
    }

    /// Move the selection without taking the caret out of the search.
    pub(crate) fn step(&self, at: usize, count: usize) -> usize {
        let (down, up) = self.arrows();
        moved(at, count, down, up)
    }

    /// Lists with an optional cursor can start at either end.
    pub(crate) fn arrows(&self) -> (bool, bool) {
        let ui = self.ui;
        if self.blocked() { return (false, false); }
        super::keys::own(false, true);
        let down = ui.is_key_pressed(Key::DownArrow);
        let up = ui.is_key_pressed(Key::UpArrow);
        if down || up {
            // SAFETY: stop this same arrow moving ImGui's navigation cursor.
            unsafe { sys::igNavMoveRequestCancel() };
        }
        (down, up)
    }

    /// Framed scroll area for custom rows (checklists, tiles, previews).
    pub(crate) fn well(&self, id: &str, height: f32, draw: impl FnOnce()) {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = self.width();
        let p = size::dialog_border() * 2.0;
        let h = height.min(size::dialog_cap()).max(1.0) + 2.0 * p;
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + h], t::DIALOG_WELL);
        line(&dl, [x, y], [x + w, y + h], t::FIELD_LINE);
        ui.set_cursor_screen_pos([x + p, y + p]);
        super::touch::scroll(ui, id, [(w - 2.0 * p).max(1.0), h - 2.0 * p], || {
            super::touch::tight(ui, draw);
        });
        end_at(ui, [x, y + h + space::edge()]);
    }

    pub(crate) fn list(&self, id: &str, rows: usize, editing: bool, draw: impl FnOnce()) {
        if rows > 0 {
            self.well(id, list_height(rows, editing) - 4.0 * size::dialog_border(), draw);
        }
    }

    /// A click moves the cursor. A double click also runs the main action.
    pub(crate) fn pick(&self, row: Row<'_>, selected: bool) -> bool {
        let row = row.list().selected(selected, true);
        let hit = if self.frame == Frame::Open { row.pick_picture(self.ui) } else { row.pick(self.ui) };
        if hit.opened {
            self.accept.set(true);
        }
        if selected && (self.appearing || self.ui.is_key_pressed(Key::DownArrow) || self.ui.is_key_pressed(Key::UpArrow)) {
            self.ui.set_scroll_here_y(0.5);
        }
        hit.clicked || hit.opened
    }

    pub(crate) fn accept_on_double_click(&self) {
        if self.ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
            self.accept.set(true);
        }
    }

    /// Keep a rejected name and its explanation together inside the first row.
    pub(crate) fn editable_list(&self, id: &str, rows: usize, issue: Option<&str>, draw: impl FnOnce()) {
        let extra = issue.map_or(0.0, |why| {
            let frame = 4.0 * size::dialog_border();
            let insets = 3.0 * space::edge() + size::ICON + ERROR_GLYPH + ERROR_GAP;
            let room = (self.width() - frame - insets).max(1.0);
            self.ui.calc_text_size_with_opts(&crate::plain::shown(why), false, room)[1] + space::edge()
        });
        self.well(id, list_height(rows, true) - 4.0 * size::dialog_border() + extra, draw);
    }

    pub(crate) fn new_row(&self, icon: Icon, id: &str, hint: &str, value: &mut String, focus: &mut bool, issue: Option<&str>) -> (bool, bool) {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = self.width();
        let h = size::dialog_row() + space::edge();
        let left = space::edge() * 2.0 + size::ICON;
        fill(&theme::paint(), [x, y], [x + w, y + h], t::DIALOG_PICK);
        icon::on_face(ui, icon, [x + space::edge(), mid(y, h, size::ICON)], size::ICON, 1.0, true);
        ui.set_cursor_screen_pos([x + left, mid(y, h, size::dialog_control())]);
        let at = ui.cursor_screen_pos();
        let width = (w - left - space::edge()).max(1.0);
        let field = field::TextField::new(id, Tip::new("Name", hint), hint, width).select_all();
        let take_focus = *focus && !self.under;
        let changed = if take_focus {
            // Take the initial focus here, inside the list's child window.
            if FIRST.get() == Some(true) {
                FIRST.set(Some(false));
            }
            let input = format!("##{id}");
            let changed = focus::activate_text(ui.get_id(&input).raw(), || field.show(ui, value));
            // A list in a dialog that is still finding its size is left out
            // for a frame, and Dear ImGui then lets go of a field that is
            // not drawn: ask until it has kept the keyboard from one frame
            // to the next.
            *focus = !ui.is_item_active() || ui.is_item_activated();
            changed
        } else {
            field.show(ui, value)
        };
        let left_or_submitted = ui.is_item_deactivated() || return_pressed(ui);
        if take_focus {
            ui.set_scroll_here_y(0.0);
        }
        let bottom = if let Some(why) = issue.filter(|_| !changed) {
            line(&theme::paint(), at, [at[0] + width, at[1] + size::dialog_control()], t::DIALOG_DANGER);
            ui.set_cursor_screen_pos([x + left, y + h]);
            self.error_in(why, width);
            ui.item_rect_max()[1] + space::edge()
        } else {
            y + h
        };
        end_at(ui, [x, bottom]);
        (changed, left_or_submitted)
    }

    pub(crate) fn list_height(&self, rows: usize) -> f32 {
        list_height(rows, false)
    }

    pub(crate) fn preview_height(&self) -> f32 {
        (self.bounds.body_max - size::dialog_inset() * 2.0).clamp(size::dialog_row(), size::dialog_cap() * 2.0)
    }

    pub(crate) fn preview(&self, height: f32, list: impl FnOnce(f32), preview: impl FnOnce(f32)) {
        self.preview_named("##dialog-preview", height, list, preview);
    }

    pub(crate) fn preview_named(&self, id: &str, height: f32, list: impl FnOnce(f32), preview: impl FnOnce(f32)) {
        let ui = self.ui;
        let w = self.width();
        let gap = size::dialog_column();
        let right = size::dialog_preview().min((w - gap) * 0.42).max(1.0);
        let left = (w - gap - right).max(1.0);
        let [x, y] = ui.cursor_screen_pos();
        let h = height.max(size::dialog_row());
        super::touch::still(ui, "##dialog-choices", [left, h], || list(left));
        let side = x + left + gap;
        let p = space::edge().min(right * 0.25);
        let dl = theme::paint();
        fill(&dl, [side, y], [side + right, y + h], t::DIALOG_WELL);
        line(&dl, [side, y], [side + right, y + h], t::FIELD_LINE);
        ui.set_cursor_screen_pos([side + p, y + p]);
        let inner = (right - 2.0 * p).max(1.0);
        super::touch::scroll(ui, id, [inner, (h - 2.0 * p).max(1.0)], || preview(inner));
        end_at(ui, [x, y + h + space::edge()]);
    }

    /// For an interactive preview whose divider the user can drag. The
    /// same owner can update the selection and then draw its detail.
    pub(crate) fn split_preview(
        &self,
        ids: [&str; 3],
        side: &mut Option<f32>,
        mut draw: impl FnMut(PreviewPane, [f32; 2]),
    ) {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let open = self.frame == Frame::Open;
        let border = size::dialog_border();
        let sky = self.frame == Frame::SkyPicker;
        let (gap, preferred, max_height, inset) = if sky {
            let height = self.bounds.body_max - ui.cursor_pos()[1] - space::edge();
            (size::PANE_GAP, size::SKY_PICKER_DETAIL, height.max(1.0), border)
        } else if open {
            (size::dialog_column(), OPEN_PREVIEW, size::DIALOG_KIND_ROW * OPEN_VISIBLE_ROWS + 2.0 * border, border)
        } else {
            (size::PANE_GAP, size::dialog_preview(), size::dialog_row() * 12.0, 2.0 * border)
        };
        let height = if sky { max_height } else { self.preview_height().min(max_height) };
        let w = (self.width() - gap).max(2.0);
        let usual = preferred.min(w * 0.5);
        let ends = [usual.min(w * 0.35), (w - usual).max(usual)];
        let mut right = side.unwrap_or(usual).clamp(ends[0], ends[1]);
        let left = w - right;
        let pane = |id: &str, x: f32, width: f32, part, draw: &mut dyn FnMut(PreviewPane, [f32; 2])| {
            let at = [x, y];
            let end = [x + width, y + height];
            let size = [(width - 2.0 * inset).max(1.0), (height - 2.0 * inset).max(1.0)];
            let dl = theme::paint();
            let [well, edge] = if open { [t::DOCUMENT, t::LINE] } else { [t::DIALOG_WELL, t::FIELD_LINE] };
            fill(&dl, at, end, well);
            line(&dl, at, end, edge);
            ui.set_cursor_screen_pos([x + inset, y + inset]);
            super::touch::scroll(ui, id, size, || draw(part, size));
        };
        pane(ids[0], x, left, PreviewPane::Choices, &mut draw);
        let divider = mid(x + left, gap, size::PANE_GAP);
        ui.set_cursor_screen_pos([divider, y]);
        let splitter = super::pane::Splitter { id: ids[1], upright: true, length: height, after: true, usual: &[usual], ends };
        if splitter.show(ui, &mut right) {
            *side = Some(right);
        }
        pane(ids[2], x + left + gap, w - left, PreviewPane::Detail, &mut draw);
        end_at(ui, [x, y + height + space::edge()]);
    }

    fn blocked(&self) -> bool {
        self.under || covered(self.ui) || self.appearing || super::touch::posed().is_some()
    }

    /// A nested page can take Escape to leave just that page.
    pub(crate) fn take_escape(&self) -> bool {
        !self.close && !self.blocked() && self.ui.is_key_pressed_with_repeat(Key::Escape, false) && !self.escaped.replace(true)
    }

    fn cancelled(&self) -> bool {
        self.close || (!self.escaped.get() && !self.blocked() && self.ui.is_key_pressed_with_repeat(Key::Escape, false))
    }

    pub(crate) fn background(&self, stop: Option<Button<'_>>) -> Option<Foot> {
        let keep = Button::new("dialog-background", "Carry on behind", "Closes the dialog and lets the work continue").tone(Tone::Primary);
        let mut buttons = vec![(Foot::Does, keep)];
        buttons.extend(stop.map(|b| (Foot::Other, b)));
        self.buttons(&buttons)
    }

    pub(crate) fn dismiss(&self) -> bool {
        let cancel = Button::new("dialog-cancel", "Cancel", "Closes this dialog without making a choice");
        self.buttons(&[(Foot::Leaves, cancel)]).is_some()
    }

    pub(crate) fn action(&self, id: &str, label: &str, danger: bool, off: Option<&str>) -> Option<bool> {
        self.actions(id, label, danger, off, None).map(|a| a == Foot::Does)
    }

    pub(crate) fn actions(&self, id: &str, label: &str, danger: bool, off: Option<&str>, other: Option<Button<'_>>) -> Option<Foot> {
        let (ok, cancel) = (format!("{id}-ok"), format!("{id}-cancel"));
        let go = Button::new(&ok, label, label).tone(if danger { Tone::Danger } else { Tone::Primary }).off(off);
        let leave = Button::new(&cancel, "Cancel", "Closes it and changes nothing");
        let mut choices = vec![(Foot::Does, go)];
        choices.extend(other.map(|b| (Foot::Other, b)));
        choices.push((Foot::Leaves, leave));
        self.buttons(&choices)
    }

    pub(crate) fn buttons(&self, buttons: &[(Foot, Button<'_>)]) -> Option<Foot> {
        self.button_index(buttons).map(|i| buttons[i].0).or_else(|| self.cancelled().then_some(Foot::Leaves))
    }

    /// Separate a navigation action from the actions that finish the dialog.
    /// The caller orders the buttons as they should be reached with Tab.
    pub(crate) fn split_buttons(&self, buttons: &[(Foot, Button<'_>)]) -> Option<Foot> {
        self.draw_buttons(buttons, true).map(|i| buttons[i].0).or_else(|| self.cancelled().then_some(Foot::Leaves))
    }

    /// Keep multiple secondary actions distinct.
    pub(crate) fn button_index(&self, buttons: &[(Foot, Button<'_>)]) -> Option<usize> {
        self.draw_buttons(buttons, false)
    }

    fn draw_buttons(&self, buttons: &[(Foot, Button<'_>)], split: bool) -> Option<usize> {
        let ui = self.ui;
        self.foot.set(true);
        let [x, y] = ui.cursor_screen_pos();
        let (w, h) = (self.bounds.width, self.bounds.foot);
        let dl = theme::paint();
        let control_height = size::dialog_control();
        let [background, rule] = self.frame.footer_fill();
        let rule_height = size::dialog_border();
        fill(&dl, [x, y], [x + w, y + h], background);
        fill(&dl, [x, y], [x + w, y + rule_height], rule);
        let inset = size::dialog_inset();
        let gap = space::edge();
        let room = (w - inset * 2.0).max(1.0);
        let measured = buttons.iter().map(|(what, b)| {
            let b = b.foot();
            (*what, b, b.natural(ui).max(size::dialog_min_button()))
        });
        let gaps = buttons.len().saturating_sub(1) as f32 * gap;
        let wanted = measured.clone().map(|(_, _, w)| w).sum::<f32>();
        let scale = ((room - gaps) / wanted.max(1.0)).clamp(0.0, 1.0);
        let mut at = x + w - inset - gaps - wanted * scale;
        // A disabled action explains itself without a hover, even when a
        // navigation button sits on the other side of the footer.
        let reason = buttons.iter().find(|(role, _)| *role == Foot::Does).and_then(|(_, b)| b.reason())
            .or_else(|| split.then(|| buttons.iter().find_map(|(_, b)| b.reason())).flatten());
        let note = self.note.borrow();
        let inline = self.inline_error.borrow();
        let reason = reason.filter(|why| *why != inline.as_str());
        let message = reason.unwrap_or(if split { "" } else { note.as_str() });
        let offset = if split { measured.clone().next().map_or(0.0, |(_, _, width)| width * scale + gap) } else { 0.0 };
        let start = x + inset + offset;
        let available = (at + offset - start - gap).max(0.0);
        if !message.is_empty() && available > 0.0 {
            let lines = ui.calc_text_size_with_opts(message, false, available)[1];
            if lines <= h && lines > ui.text_line_height() {
                ui.set_cursor_screen_pos([start, mid(y, h, lines)]);
                words::paragraph(ui, message, t::DIM, available);
            } else {
                text(ui, &dl, start, y, h, available, t::DIM, message);
            }
        }
        let mut chosen = None;
        let mut main = false;
        for (i, (answer, mut button, width)) in measured.enumerate() {
            if answer == Foot::Does {
                main = button.enabled();
                button = button.key(Bound::Own("Return"));
            } else if answer == Foot::Leaves {
                button = button.key(Bound::Own("Escape"));
            }
            let left = if split && i == 0 { x + inset } else { at };
            let top = mid(y + rule_height, h - rule_height, control_height);
            ui.set_cursor_screen_pos([left, top]);
            let width = (width * scale).max(1.0);
            if button.width(width).show(ui) && button.enabled() {
                chosen = Some(i);
            }
            at += width + gap;
        }
        end_at(ui, [x, y + h]);
        let enter = !self.return_taken.get() && return_pressed(ui);
        let hit = chosen.filter(|_| split || !enter).map(|i| buttons[i].0);
        let role = answer(self.cancelled(), hit, main, self.accept.get() || enter, self.blocked())?;
        chosen.filter(|&i| buttons[i].0 == role).or_else(|| buttons.iter().position(|(r, _)| *r == role))
    }
}

fn body_bottom() -> f32 {
    (size::dialog_inset() - space::edge()).max(0.0)
}

fn moved(at: usize, count: usize, down: bool, up: bool) -> usize {
    let at = if down { at.saturating_add(1) } else if up { at.saturating_sub(1) } else { at };
    at.min(count.saturating_sub(1))
}

fn answer(cancel: bool, clicked: Option<Foot>, enabled: bool, submit: bool, blocked: bool) -> Option<Foot> {
    if cancel { Some(Foot::Leaves) } else { clicked.or((submit && enabled && !blocked).then_some(Foot::Does)) }
}

/// Close the popup in the current window without beginning it, along with
/// any opened over it.
pub(crate) fn close_popup_unshown(id: &str) {
    let Ok(name) = std::ffi::CString::new(id) else { return };
    // SAFETY: reads and edits the UI thread's own context; the stack is
    // only walked up to its size.
    unsafe {
        let popup = sys::igGetID_Str(name.as_ptr());
        let stack = &(*sys::igGetCurrentContext()).OpenPopupStack;
        let level = (0..stack.Size).find(|&n| (*stack.Data.add(n as usize)).PopupId == popup);
        if let Some(level) = level {
            sys::igClosePopupToLevel(level, true);
        }
    }
}


#[cfg(test)]
mod tests;

mod choice;
mod frame;
pub(crate) use choice::Choice;
use frame::Frame;

const WARNING_GLYPH_TOP: f32 = 1.0;
const ERROR_GLYPH: f32 = 14.0;
const ERROR_GAP: f32 = 6.0;
const NEW_KIND_RAIL: f32 = 156.0;
const OPEN_PREVIEW: f32 = 312.0;
const OPEN_VISIBLE_ROWS: f32 = 7.0;
