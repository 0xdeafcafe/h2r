//! A list in a form has one title, even in table view. Only the open
//! combo owns a result cursor. Moving it never edits the form selection.
use super::*;
use crate::ui::kit::{field, keys, popup_anchor, touch, words};
use dear_imgui_rs::sys;
use timeline::host_clock::Instant;

const PAGE: usize = 9;
const SIDE: f32 = 24.0;

#[derive(Default)]
pub(crate) struct Title<'a> {
    /// Stable identifier of the displayed entry, alongside the combo's id.
    pub entry_id: &'a str,
    pub open_picker: bool,
    pub search: Option<String>,
    /// Additional page commands while a modified click has left the
    /// picker open and the search no longer owns text editing.
    pub row_command: Option<&'a dyn Fn() -> bool>,
    /// A one-press jump to the list's own editor.
    pub editor: Option<(Tool<'a>, &'a dyn Fn())>,
    pub open_menu: bool,
    pub nested: bool,
    pub table: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Matches {
    typed: String,
    query: String,
    source: (usize, u64),
    next: usize,
    rows: Vec<usize>,
    cursor: usize,
}

impl Matches {
    /// Keep a plain entry number first even if the scan has yet to reach
    /// it. With an empty query the result order is implicit.
    fn advance(&mut self, list: &BlockList<'_>, on: usize) -> bool {
        let typed = self.typed.trim();
        let changed = self.query != typed || self.source != (list.count, list.rev);
        if changed {
            self.source = (list.count, list.rev);
            self.query = typed.to_owned();
            self.next = 0;
            self.rows.clear();
            self.cursor = if typed.is_empty() { on } else { 0 };
            if let Ok(n) = typed.parse::<usize>() && n < list.count {
                self.rows.push(n);
            }
        }
        if typed.is_empty() || self.next == list.count {
            return changed;
        }
        let start = Instant::now();
        for n in self.next..list.count.min(self.next + 128) {
            self.next += 1;
            if self.rows.first() != Some(&n) {
                let entry = (list.entry)(n);
                let words = format!("{n} {} {}", entry.name, entry.facts);
                if crate::ui::kit::find::fits(&words, typed).is_some() {
                    self.rows.push(n);
                }
            }
            if start.elapsed().as_micros() >= 1_500 {
                break;
            }
        }
        if self.next < list.count {
            crate::perf::keep_drawing("entry search");
        }
        changed
    }
}

#[derive(Debug)]
struct Widths {
    title: f32,
    choice: f32,
    arrows: f32,
    count: f32,
}

fn widths(w: f32, title: f32, name: f32, count: f32, n: usize) -> Widths {
    let room = (w - if n == 0 { SIDE } else { 2.0 * SIDE }).max(0.0);
    let arrows = if n > 1 { SIDE.min(((room - 72.0) * 0.5).max(0.0)) } else { 0.0 };
    let room = room - 2.0 * arrows;
    let title = title.min((room * 0.45).max(24.0)).min(room);
    let room = room - title;
    let count = if n > 1 && room >= name + count { count } else { 0.0 };
    Widths { title, choice: (room - count).min(360.0), arrows, count }
}

/// Entry `n` of `count` in a list's title: its number and its name. The one
/// entry of a list, with no name, is said as how many there are.
fn named(count: usize, n: usize, name: &str) -> String {
    match count {
        0 => String::new(),
        1 if name.is_empty() => "1".to_owned(),
        _ => format!("{n}  {name}").trim_end().to_owned(),
    }
}

impl BlockList<'_> {
    pub(crate) fn show(&self, ui: &Ui, picked: &mut Picked, open: &mut bool, body: impl FnOnce()) -> Option<ListHit> {
        self.title(ui, picked, open, Title::default(), body)
    }

    pub(crate) fn title(&self, ui: &Ui, picked: &mut Picked, open: &mut bool, mut title: Title<'_>, body: impl FnOnce()) -> Option<ListHit> {
        picked.fit(self.count);
        let n = picked.on;
        let entry = if self.count > 0 { (self.entry)(n) } else { Entry::default() };
        let current = named(self.count, n, &entry.name);
        let shown = if self.count == 0 {
            "None".to_owned()
        } else if picked.all.len() > 1 {
            format!("{} picked", words::thousands(picked.all.len()))
        } else {
            current.clone()
        };
        let count = format!("{} of {}", words::thousands(n + 1), words::thousands(self.count));
        let w = ui.content_region_avail()[0].max(1.0);
        let [x, y] = ui.cursor_screen_pos();
        let bar = popup_anchor::Rect { min: [x, y], max: [x + w, y + size::BLOCK] };
        let name_w = {
            let _bold = words::push_bold(ui);
            ui.calc_text_size(self.words)[0] + if self.count == 0 { 20.0 } else { 40.0 }
        };
        let editor = title.editor.filter(|_| w >= 4.0 * SIDE);
        let editor_w = if editor.is_some() { SIDE } else { 0.0 };
        let name_w = name_w + if editor.is_some() { ui.calc_text_size(self.note)[0] } else { 0.0 };
        let widths = widths(w - editor_w, name_w, (ui.calc_text_size(&shown)[0] + 36.0).min(360.0), ui.calc_text_size(&count)[0] + 8.0, self.count);
        let side = picked.side.choose(*open, self.count, w, title.nested || title.table);
        if side && let Some(search) = title.search.take() {
            picked.find = search;
            picked.full |= !picked.find.trim().is_empty();
            picked.side.shown = None;
        }
        let head = Head {
            id: self.id, words: self.words, note: self.note, here: self.here[0] || self.here[1],
            tools_w: w - widths.title, ..Head::default()
        };
        let over = touch::over(ui, bar.min, bar.max);
        // A press on a tool that is off is no press on the list either.
        let ends = if self.count == 0 { SIDE } else { 2.0 * SIDE };
        let arrows = x + widths.title + widths.choice;
        let off_tool = [
            (self.why(ADD, None).is_some(), bar.max[0] - ends, SIDE),
            (n == 0, arrows, widths.arrows),
            (n + 1 >= self.count, arrows + widths.arrows + widths.count, widths.arrows),
        ]
        .into_iter()
        .any(|(off, left, wide)| off && wide > 0.0 && touch::over(ui, [left, bar.min[1]], [left + wide, bar.max[1]]));
        let on_list = over && !(off_tool && ui.is_mouse_clicked(MouseButton::Left));
        let context = title.open_menu || (over && ui.is_mouse_clicked(MouseButton::Right));
        let state = RefCell::new((picked, None));
        let header = std::cell::Cell::new(Touch::default());
        let mut fold = false;
        head.list(ui, &current, open, |on| {
            header.set(*on);
            if let Some(head) = self.head {
                head(&Touch { max: bar.max, hovered: on_list, ..*on });
            }
        }, || {
            let (picked, result) = &mut *state.borrow_mut();
            let mut hit = None;
            let [left, top] = ui.cursor_screen_pos();
            let id = format!("{}-pick", self.id);
            let popup = format!("##{id}-list");
            let label = if title.entry_id.is_empty() { label(&shown, &id) } else {
                // Both the element and the picker are addressable. ImGui
                // hashes from the final ###, so changing entries keeps focus.
                format!("{shown}###{}###{id}", title.entry_id)
            };
            let tip = Tip::new(&current, "Finds an entry by name, fact or number").note(&entry.facts).key(Bound::Focused("Return"));
            let on = if side {
                let count = if picked.all.len() > 1 { shown.clone() } else { words::thousands(self.count) };
                let tip = Tip::new(&current, "Folds and opens the list").note(&entry.facts);
                let width = (ui.calc_text_size(&count)[0] + 8.0).min(widths.choice);
                let on = touch(ui, &label, [width, size::field()], &tip);
                touch::cut_to(&shown, &count);
                text(ui, &theme::paint(), left, top, size::field(), width, t::DIM, &count);
                on
            } else if self.count > 1 {
                let fact = if picked.all.len() > 1 { "" } else { &entry.facts };
                field::Combo::new(&id, tip, &shown, widths.choice).item_label(&label).face_with(ui, fact)
            } else {
                let tip = Tip::new(&shown, if self.count == 0 { "The list is empty" } else { "Folds and opens this entry" }).note(&entry.facts);
                let on = touch(ui, &label, [widths.choice, size::field()], &tip);
                touch::name_of(ui, &theme::paint(), &on, [left, top], size::field(), widths.choice, t::DIM, &shown);
                on
            };
            fold = (side || self.count == 1) && on.clicked;
            let keys_here = (self.form_keys && !self.keyed) || (!self.form_keys && (on.focused || header.get().focused || self.here[0]));
            let down = ui.io().key_alt() && !ui.io().key_shift() && !ui.io().key_ctrl() && !ui.io().key_super()
                && ui.is_key_pressed_with_repeat(Key::DownArrow, false);
            if side && (title.open_picker || (keys_here && down)) {
                picked.side.focus_find = true;
            }
            if !side && self.count > 1 && (title.search.is_some() || title.open_picker || on.pressed || (on.clicked && on.focused) || (keys_here && down))
                && !ui.is_popup_open(&popup)
            {
                picked.search = Matches { typed: title.search.unwrap_or_default(), ..Matches::default() };
                picked.sweep = None;
                popup_anchor::open_popup_from(ui, &popup, popup_anchor::Rect { min: on.min, max: [on.max[0], bar.max[1]] });
            }
            let in_picker = ui.is_popup_open(&popup);
            if in_picker && (side || self.count < 2) {
                // A window resize can replace an open combo with a side.
                if let Some(_popup) = menu::popup(ui, &popup) {
                    ui.close_current_popup();
                }
            } else if in_picker {
                hit = self.popup(ui, &popup, widths.choice, picked, title.row_command);
            } else if keys_here && !ui.io().want_text_input() && !ui.is_any_item_active()
                && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) && !drag::carrying()
            {
                let rows = if side { SIDE_ROWS } else { PAGE };
                let found = side.then(|| self.found(picked)).flatten();
                hit = self.keyed(ui, picked, found.as_deref(), rows as f32 * self.pitch);
                if side && found.is_none() && hit.is_none() && keys::letter(ui).is_some() {
                    let names: Vec<_> = (0..self.count).map(|i| (self.entry)(i).name).collect();
                    if let Some(to) = keys::jump(ui, names.iter().map(String::as_str), Some(n)) {
                        picked.go_to(to);
                        hit = Some(ListHit::Picked);
                    }
                }
            }
            let side_y = mid(y, size::BLOCK, SIDE);
            if !side && widths.arrows >= 12.0 {
                let start = left + widths.choice;
                for (offset, suffix, icon, name, key, to) in [
                    (0.0, "prev", Icon::Back, "Previous entry", "Up", n.checked_sub(1)),
                    (widths.arrows + widths.count, "next", Icon::Forward, "Next entry", "Down", (n + 1 < self.count).then_some(n + 1)),
                ] {
                    ui.set_cursor_screen_pos([start + offset, mid(y, size::BLOCK, widths.arrows)]);
                    let tool_id = format!("{}-{suffix}", self.id);
                    let tool = Tool::new(&tool_id, icon, name, "Shows its fields").side(widths.arrows).key(Bound::Focused(key));
                    if tool.off(to.is_none().then_some("There is no entry in that direction")).show(ui)
                        && let Some(to) = to
                    {
                        picked.press(to, false, false, None);
                        hit = Some(ListHit::Picked);
                    }
                }
                if widths.count > 0.0 {
                    text(ui, &theme::paint(), start + widths.arrows + 4.0, top, size::field(), widths.count - 4.0, t::DIM, &count);
                }
            }
            let end = bar.max[0];
            let add_x = end - if self.count == 0 { SIDE } else { 2.0 * SIDE };
            if let Some((tool, open_editor)) = editor {
                ui.set_cursor_screen_pos([add_x - editor_w, side_y]);
                if tool.side(editor_w).show(ui) {
                    open_editor();
                }
            }
            ui.set_cursor_screen_pos([add_x, side_y]);
            let add = format!("{}-tool-0", self.id);
            if Tool::new(&add, Icon::Add, "Add", "Adds an entry at the end").key(Bound::Focused("+")).off(self.why(ADD, None)).show(ui) {
                hit = Some(ListHit::Add);
            }
            let more = if self.count > 0 {
                ui.set_cursor_screen_pos([end - SIDE, side_y]);
                Tool::new(&format!("{}-more", self.id), Icon::More, "More", "Opens the list menu").key(Bound::Focused("Alt+Enter")).show(ui)
            } else { false };
            let anchor = popup_anchor::Rect { min: [end - SIDE, y], max: bar.max };
            // The picker normally blocks the window behind it. Let a
            // single press on More switch directly to the picked rows' menu.
            let more = more || (self.count > 0 && in_picker && ui.is_mouse_clicked(MouseButton::Left)
                && ui.is_mouse_hovering_rect(anchor.min, anchor.max));
            if let Some(_menu) = menu::context_at(ui, self.id, anchor, context || more || on.menu_key(ui) || header.get().menu_key(ui)) {
                let found = side.then(|| self.found(picked)).flatten();
                hit = self.menu_at(ui, picked, found.as_deref(), n, n).or(hit);
            }
            *result = hit;
        }, || {
            if side {
                let (picked, hit) = &mut *state.borrow_mut();
                *hit = self.beside(ui, picked, body).or(*hit);
            } else {
                body();
            }
        });
        let (picked, hit) = state.into_inner();
        if fold {
            *open = !*open;
        }
        if !*open {
            picked.side.short = None;
            picked.side.shown = None;
        }
        if hit == Some(ListHit::Picked) && self.count > 0 {
            *open = true;
        }
        hit
    }

    fn beside(&self, ui: &Ui, picked: &mut Picked, body: impl FnOnce()) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        let max = (ui.content_region_avail()[0] - 400.0).clamp(size::LIST_SIDE_MIN, 360.0);
        let w = picked.side.width.unwrap_or(226.0).clamp(size::LIST_SIDE_MIN, max);
        let found = self.found(picked);
        let total = found.as_ref().map_or(self.count, Vec::len);
        let at = position(found.as_deref(), picked.on);
        if picked.go.is_some() && at.is_some_and(|n| n >= SIDE_FEW) {
            picked.full = true;
        }
        let shown = if picked.full { total } else { total.min(SIDE_FEW) };
        let room = ((ui.window_size()[1] - size::BLOCK - FOOT_H) / self.pitch).floor().max(1.0) as usize;
        let rows = shown.min(SIDE_ROWS).min(room).max(1);
        let h = rows as f32 * self.pitch;
        let pane_h = h + FOOT_H;
        let inset = w + size::PANE_GAP;
        ui.indent_by(inset);
        body();
        ui.unindent_by(inset);
        let bottom = ui.cursor_screen_pos()[1].max(y + pane_h);
        let top = (ui.window_pos()[1] + size::BLOCK).max(y).min(bottom - pane_h);
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, bottom], t::LIST);
        fill(&dl, [x + w, y], [x + w + 1.0, bottom], t::FIELD_LINE);
        ui.set_cursor_screen_pos([x + w, y]);
        let id = format!("{}-width", self.id);
        let edge = Splitter { id: &id, upright: true, length: bottom - y, after: false, usual: &[226.0], ends: [size::LIST_SIDE_MIN, max] };
        let mut width = w;
        if edge.show(ui, &mut width) {
            picked.side.width = Some(width);
        }
        ui.set_cursor_screen_pos([x, top]);
        let mut hit = None;
        let mut page = 0.0;
        let changed = picked.side.shown != Some(picked.on) || picked.go.is_some();
        let row_top = at.unwrap_or(0) as f32 * self.pitch;
        let last = picked.side.last_scroll;
        if picked.side.shown.is_none() || (changed && (row_top < last || row_top + self.pitch > last + h)) {
            reveal(shown, at.unwrap_or(0).min(shown.saturating_sub(1)), rows, self.pitch);
        }
        scroll(ui, &format!("##{}-rows", self.id), [w, h], || {
            picked.side.shown = Some(picked.on);
            picked.go = None;
            page = picked.side.wheel(ui);
            if shown == 0 {
                field::note(ui, "No matches");
            } else {
                hit = self.in_sight(ui, picked, found.as_deref(), shown, h, false);
            }
        });
        if page != 0.0 {
            ui.set_scroll_y((ui.scroll_y() - page).clamp(0.0, ui.scroll_max_y()));
        }
        ui.set_cursor_screen_pos([x, top + h]);
        let before = (picked.full, picked.find.clone());
        let focus = std::mem::take(&mut picked.side.focus_find);
        hit = self.foot(ui, picked, w, self.count > SIDE_FEW, focus).or(hit);
        if before != (picked.full, picked.find.clone()) {
            picked.side.shown = None;
        }
        end_at(ui, [x, bottom]);
        hit
    }

    fn popup(
        &self, ui: &Ui, popup: &str, width: f32, picked: &mut Picked, row_command: Option<&dyn Fn() -> bool>,
    ) -> Option<ListHit> {
        let w = width.max(440.0).min((ui.io().display_size()[0] - 32.0).max(1.0));
        popup_anchor::next_popup_size([w, 0.0], ui.io().display_size());
        let tip = Tip::new("Find in list", "Type a name, fact or entry number").key(Bound::Focused("Return"));
        let _popup = field::search_popup(ui, popup, self.id, tip, &mut picked.search.typed, w)?;
        popup_anchor::accent_edge();
        keys::own(false, true);
        let active = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
            && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID);
        let opening = ui.is_window_appearing();
        if active && !opening && ui.is_key_pressed_with_repeat(Key::Escape, false) {
            ui.close_current_popup();
            return None;
        }
        let mut search = std::mem::take(&mut picked.search);
        let reset = search.advance(self, picked.on);
        let found = (!search.query.is_empty()).then_some(search.rows.as_slice());
        let total = found.map_or(self.count, <[usize]>::len);
        let h = total.clamp(1, PAGE) as f32 * self.pitch;
        let step = if !active || opening || total == 0 {
            None
        } else if ui.is_key_pressed(Key::Home) {
            Some(0)
        } else if ui.is_key_pressed(Key::End) {
            Some(total - 1)
        } else {
            crate::ui::interact::result_step(ui, Some(search.cursor), total, PAGE)
        };
        if let Some(to) = step {
            search.cursor = to;
        }
        let at = search.cursor;
        let preview = (at < total).then(|| found.map_or(at, |rows| rows[at]));
        let enter = active && !opening && (ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false));
        let mut hit = None;
        let mut close = false;
        // A modified click gives the rows the keyboard. Leave editing
        // shortcuts with the search while somebody is typing in it.
        if step.is_none() && active && !opening && !ui.is_item_active() && !ui.io().want_text_input() {
            let commands = BlockList { form_keys: false, ..*self };
            if !ui.io().key_alt() {
                hit = commands.keyed(ui, picked, found, h);
            }
            if hit.is_none() && row_command.is_some_and(|run| run()) {
                close = true;
            }
        }
        if enter && let Some(n) = preview {
            picked.press(n, false, false, found);
            hit = Some(ListHit::Picked);
            close = true;
        }
        // Set the content extent and scroll together before BeginChild.
        // Even its first measuring frame reads the right slice of entries.
        if reset || opening || step.is_some() {
            reveal(total, at, PAGE, self.pitch);
        }
        picked.go = None;
        picked.preview = preview;
        scroll(ui, &format!("##{}-rows", self.id), [w, h], || {
            if total == 0 {
                field::note(ui, if search.next < self.count { "Searching" } else { "No matches" });
            } else {
                hit = self.in_sight(ui, picked, found, total, h, true).or(hit);
            }
        });
        picked.preview = None;
        if hit == Some(ListHit::Picked) {
            search.cursor = position(found, picked.on).unwrap_or(at);
            let io = ui.io();
            close |= ui.is_mouse_released(MouseButton::Left) && !io.key_shift() && !io.key_super() && !io.key_ctrl() && picked.all.len() == 1;
        }
        if found.is_some() {
            menu::rule(ui);
            field::note(ui, &format!("{} of {}", words::thousands(total), words::thousands(self.count)));
        }
        if close || matches!(hit, Some(h) if h != ListHit::Picked) {
            ui.close_current_popup();
        }
        picked.search = search;
        hit
    }
}

const SIDE_ROWS: usize = 12;
const SIDE_FEW: usize = 4;

/// The size decision lasts for one opening. Available space and nesting
/// are always live, including while a splitter is dragged.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Side {
    short: Option<bool>,
    pub(super) visible: bool,
    width: Option<f32>,
    shown: Option<usize>,
    last_wheel: Option<f64>,
    last_scroll: f32,
    to_page: bool,
    focus_find: bool,
}

impl Side {
    fn choose(&mut self, open: bool, n: usize, width: f32, nested: bool) -> bool {
        if !open || n < 2 {
            self.short = None;
        }
        let short = *self.short.get_or_insert(n <= 40);
        self.visible = short && n >= 2 && width >= 720.0 && !nested;
        if !self.visible {
            self.shown = None;
        }
        self.visible
    }

    /// ImGui scrolls the child before this frame is drawn. Only pass a
    /// gesture to the page if it *started* at the corresponding end.
    fn wheel(&mut self, ui: &Ui) -> f32 {
        let delta = ui.io().mouse_wheel();
        let max = ui.scroll_max_y();
        if delta != 0.0 && max > 0.0 && ui.is_window_hovered() && self.forward(ui.time(), delta, max) {
            ui.set_scroll_y(self.last_scroll);
            return delta * ui.text_line_height() * 5.0;
        }
        self.last_scroll = ui.scroll_y();
        0.0
    }

    fn forward(&mut self, now: f64, delta: f32, max: f32) -> bool {
        // ImGui supplies wheel deltas without trackpad gesture phases.
        if self.last_wheel.is_none_or(|last| now - last > 0.20) {
            self.to_page = if delta > 0.0 { self.last_scroll <= 0.0 } else { self.last_scroll >= max };
        }
        self.last_wheel = Some(now);
        self.to_page
    }
}

fn reveal(total: usize, at: usize, page: usize, pitch: f32) {
    let first = at.saturating_sub(page / 2).min(total.saturating_sub(page));
    // SAFETY: this is the UI thread, immediately before BeginChild.
    unsafe {
        sys::igSetNextWindowContentSize(sys::ImVec2_c { x: 0.0, y: total as f32 * pitch });
        sys::igSetNextWindowScroll(sys::ImVec2_c { x: -1.0, y: first as f32 * pitch });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_needs_two_to_forty_entries_room_and_no_parent_entry() {
        for (n, width, nested, expected) in [
            (0, 900.0, false, false), (1, 900.0, false, false),
            (2, 720.0, false, true), (40, 720.0, false, true),
            (41, 900.0, false, false), (2, 719.0, false, false),
            (2, 900.0, true, false),
        ] {
            assert_eq!(Side::default().choose(true, n, width, nested), expected, "{n}, {width}, {nested}");
        }
    }

    #[test]
    fn crossing_forty_waits_for_the_next_opening_in_both_directions() {
        let mut side = Side::default();
        assert!(side.choose(true, 40, 720.0, false));
        assert!(side.choose(true, 41, 720.0, false));
        side.choose(false, 41, 720.0, false);
        assert!(!side.choose(true, 41, 720.0, false));
        assert!(!side.choose(true, 40, 720.0, false));
        side.choose(false, 40, 720.0, false);
        assert!(side.choose(true, 40, 720.0, false));
    }

    #[test]
    fn only_a_new_wheel_gesture_at_an_end_scrolls_the_page() {
        let mut side = Side { last_scroll: 80.0, ..Side::default() };
        assert!(!side.forward(1.0, -1.0, 100.0));
        side.last_scroll = 100.0;
        assert!(!side.forward(1.04, -1.0, 100.0));
        assert!(side.forward(1.4, -1.0, 100.0));
        assert!(!side.forward(1.8, 1.0, 100.0));
        side.last_scroll = 0.0;
        assert!(!side.forward(1.84, 1.0, 100.0));
        assert!(side.forward(2.4, 1.0, 100.0));
    }

    /// Entry number 0 alone would read as a list with nothing in it.
    #[test]
    fn a_list_of_one_nameless_entry_says_one() {
        assert_eq!([named(0, 0, ""), named(1, 0, ""), named(1, 0, "Seat"), named(3, 0, "")], ["", "1", "0  Seat", "0"]);
    }

    #[test]
    fn a_number_finds_the_entry_before_the_search_reaches_it() {
        let entry = |n: usize| Entry { name: format!("Seat {n}"), facts: "Driver".into() };
        let list = BlockList::new("big", "Seats", 5000, &entry);
        let mut search = Matches { typed: "4999".into(), ..Matches::default() };
        search.advance(&list, 0);
        assert_eq!(search.rows.first(), Some(&4999));
        assert!(search.next <= 128);
        search.typed = "driver".into();
        search.advance(&list, 0);
        assert_eq!(search.rows.first(), Some(&0));
    }
}
