//! One row for drawer navigation and status. Every item owns a complete
//! hit box. No preceding ImGui line can change another item's baseline.
use super::{Drawer, Rect, Studio, controls, pinned};
use crate::ui::controls::drawer;
use crate::app::App;
use crate::app::activity::Task;
use crate::theme::{self, icon};
use dear_imgui_rs::{StyleColor, StyleVar, Ui, WindowFlags};

const PAD: f32 = 9.0;
const GAP: f32 = 6.0;
const BETWEEN: f32 = 3.0;
const ICON: f32 = 16.0;
const H: f32 = theme::CONTROL_H;

struct Tab {
    drawer: Drawer,
    mark: drawer::Mark,
}

impl Tab {
    /// Every tab with the mark its panel's head shows
    /// (`controls::drawer::mark`).
    fn all(app: &mut App) -> [Self; Drawer::ALL.len()] {
        Drawer::ALL.map(|d| Self { drawer: d, mark: drawer::mark(app, d) })
    }

    fn width(&self, ui: &Ui) -> f32 {
        let badge = drawer::count_pill_width(ui, &self.mark);
        let badge = if badge > 0.0 { GAP + badge } else { 0.0 };
        // Measured in the Medium face an open tab takes, so opening one
        // never moves its neighbours.
        let label = {
            let _medium = theme::push_medium(ui);
            ui.calc_text_size(self.drawer.label())[0]
        };
        2.0 * PAD + ICON + GAP + label + badge
    }

    fn draw(&self, ui: &Ui, cell: Cell, active: bool, compact: bool) -> bool {
        let label = self.drawer.label();
        let id = format!("{label}###drawer-{}", self.drawer.id());
        let (clicked, hover, held) = cell.hit(ui, &id);
        controls::record(controls::Kind::Tab, &id);
        let text = theme::tab_face(ui, active, hover, held);
        // The open tab's glyph takes the accent its panel's head shows.
        let colour = if active { theme::ACCENT } else { text };
        let dl = theme::paint();
        let glyph = self.mark.glyph;
        let glyph_x = if compact {
            cell.x + cell.w * 0.5
        } else {
            cell.x + PAD + ICON * 0.5
        };
        let y = cell.text_y(ui.text_line_height());
        dl.add_text([(glyph_x - ui.calc_text_size(glyph)[0] * 0.5).round(), y], colour, glyph);
        if compact {
            if !self.mark.count.is_empty() {
                dl.add_circle([cell.x + cell.w - 4.0, cell.cy - 7.0], 2.5, self.mark.tone).build();
            }
        } else {
            let x = cell.x + PAD + ICON + GAP;
            let w = {
                let _medium = active.then(|| theme::push_medium(ui)).flatten();
                dl.add_text([x, y], if active { theme::TEXT } else { colour }, label);
                ui.calc_text_size(label)[0]
            };
            drawer::count_pill(ui, [x + w + GAP, cell.cy], &self.mark);
        }
        theme::nav_ring(ui);
        if hover && compact {
            ui.set_item_tooltip(format!("{label} {}", self.mark.count));
        }
        clicked
    }
}

#[derive(Clone, Copy)]
struct Cell {
    x: f32,
    cy: f32,
    w: f32,
}

impl Cell {
    fn min(self) -> [f32; 2] {
        [self.x, self.cy - H * 0.5]
    }
    fn max(self) -> [f32; 2] {
        [self.x + self.w, self.cy + H * 0.5]
    }
    fn text_y(self, h: f32) -> f32 {
        (self.cy - h * 0.5).round()
    }
    fn hit(self, ui: &Ui, label: &str) -> (bool, bool, bool) {
        ui.set_cursor_screen_pos(self.min());
        theme::press_box(ui, label, [self.w, H])
    }
}

struct Layout<const N: usize> {
    tabs: [Cell; N],
    compact: bool,
    status: Cell,
}

/// `reserve`: the room the status slot asks before the tabs go compact
/// (0 with nothing to show).
fn layout<const N: usize>(row: Rect, widths: [f32; N], reserve: f32) -> Layout<N> {
    let has_status = reserve > 0.0;
    let cy = row.pos[1] + row.size[1] * 0.5;
    let mut x = row.pos[0] + theme::BAR_PAD_X;
    let right = row.pos[0] + row.size[0] - theme::BAR_PAD_X;
    let room = right - x;
    let gaps = BETWEEN * (widths.len() - 1) as f32;
    let compact = widths.iter().sum::<f32>() + gaps + reserve > room;
    let small = ((room - gaps - if has_status { 44.0 } else { 0.0 }) / widths.len() as f32)
        .floor()
        .clamp(1.0, 34.0);
    let tabs = widths.map(|width| {
        let w = if compact { small } else { width };
        let cell = Cell { x, cy, w };
        x += w + BETWEEN;
        cell
    });
    x += GAP;
    Layout {
        tabs,
        compact,
        status: Cell {
            x,
            cy,
            w: (right - x).max(0.0),
        },
    }
}

/// The room a quiet line or an error asks before the tabs go compact.
const QUIET_RESERVE: f32 = 100.0;
/// The room running work asks: its bar, its name and its share.
const WORK_RESERVE: f32 = 240.0;
/// The activity element's bar.
const BAR_W: f32 = 48.0;
const BAR_H: f32 = 4.0;
/// The widest the activity element grows; a longer line is cut.
const WORK_MAX: f32 = 440.0;
/// Narrower room than this draws no quiet line at all.
const QUIET_MIN: f32 = 60.0;
/// An error's dismiss mark, at its right end.
const DISMISS_W: f32 = 18.0;
/// The hover list's bars.
const TIP_W: f32 = 300.0;
const CANCEL_ID: &str = "world-load-cancel";

/// What the status slot holds this frame (docs/apps/studio/activity.md):
/// the running work at the right edge, then an error nobody has seen,
/// then a quiet line (a recent message or the pointer's hint) in what
/// room they leave. A quiet line never takes the work's or the error's
/// place.
struct Slot {
    work: Option<Work>,
    error: Option<String>,
    quiet: Option<Quiet>,
}

/// A recent Info line (a click opens the Console) or a hint (no click).
struct Quiet {
    text: String,
    info: bool,
}

/// The running work: the lead task, how many more run, and every task
/// for the hover list (`App::activity`, lead first).
struct Work {
    tasks: Vec<Task>,
}

impl Work {
    fn lead(&self) -> &Task {
        &self.tasks[0]
    }

    /// `and 2 more`, or "" when the lead runs alone.
    fn more(&self) -> String {
        match self.tasks.len() {
            0 | 1 => String::new(),
            n => format!("and {} more", n - 1),
        }
    }

    /// The lead is the level opening: its **Cancel** stands at the right.
    fn cancels(&self) -> bool {
        self.lead().key == "open"
    }
}

fn slot(tasks: Vec<Task>, error: Option<&str>, info: Option<&str>, hint: Option<&str>) -> Slot {
    let quiet = info
        .filter(|s| !s.is_empty())
        .map(|t| Quiet { text: t.to_owned(), info: true })
        .or_else(|| hint.filter(|s| !s.is_empty()).map(|t| Quiet { text: t.to_owned(), info: false }));
    Slot {
        work: (!tasks.is_empty()).then_some(Work { tasks }),
        error: error.filter(|s| !s.is_empty()).map(str::to_owned),
        quiet,
    }
}

impl Slot {
    fn reserve(&self) -> f32 {
        if self.work.is_some() {
            WORK_RESERVE
        } else if self.error.is_some() || self.quiet.is_some() {
            QUIET_RESERVE
        } else {
            0.0
        }
    }
}

impl Studio {
    pub(super) fn footer(&mut self, ui: &Ui, app: &mut App, row: Rect) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        pinned(ui.window("##drawer-row"), row, flags).build(|| {
            let _popups = theme::popup_padding(ui);
            // The Console in front shows the newest error: it is seen.
            if !app.frame.home && app.frame.drawer == Some(Drawer::Console) {
                app.error_seen();
            }
            let info = match app.status_bar() {
                Some(editor_core::Status::Info(s)) => Some(s.clone()),
                _ => None,
            };
            let slot = slot(app.activity(), app.unseen_error(), info.as_deref(), self.hint.as_deref());
            if app.frame.home {
                let cell = Cell {
                    x: row.pos[0] + theme::BAR_PAD_X,
                    cy: row.pos[1] + row.size[1] * 0.5,
                    w: row.size[0] - 2.0 * theme::BAR_PAD_X,
                };
                draw_slot(ui, app, cell, &slot);
                return;
            }
            let tabs = Tab::all(app);
            let bounds = layout(row, tabs.each_ref().map(|t| t.width(ui)), slot.reserve());
            for (tab, cell) in tabs.iter().zip(bounds.tabs) {
                let active = app.frame.drawer == Some(tab.drawer);
                if tab.draw(ui, cell, active, bounds.compact) {
                    app.frame.drawer = (!active).then_some(tab.drawer);
                }
            }
            draw_slot(ui, app, bounds.status, &slot);
        });
    }
}

/// The slot from its right edge leftwards: the opening's **Cancel**, the
/// work, the error, then the quiet line in what is left.
fn draw_slot(ui: &Ui, app: &mut App, cell: Cell, slot: &Slot) {
    let left = cell.x;
    let mut right = cell.x + cell.w;
    let room = |right: f32| Cell { x: left, cy: cell.cy, w: (right - left).max(0.0) };
    if let Some(work) = &slot.work {
        if work.cancels() {
            right -= cancel(ui, app, room(right), work) + GAP;
        }
        if right - left >= BAR_W + 2.0 * PAD {
            right -= activity(ui, app, room(right), work) + GAP;
        }
    }
    if let Some(error) = &slot.error
        && right - left >= 2.0 * PAD + ICON + DISMISS_W
    {
        right -= alert(ui, app, room(right), error) + GAP;
    }
    if let Some(q) = &slot.quiet
        && right - left >= QUIET_MIN
    {
        quiet(ui, app, room(right), q);
    }
}

fn text_w(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() { 0.0 } else { ui.calc_text_size(text)[0] }
}

/// The opening level's **Cancel** at the room's right edge, a close tool
/// where the room is short; the width it took.
fn cancel(ui: &Ui, app: &mut App, room: Cell, work: &Work) -> f32 {
    let h = theme::control_h();
    let ghost = theme::action_width(ui, "Cancel", theme::ButtonKind::Ghost);
    let top = (room.cy - h * 0.5).round();
    let right = room.x + room.w;
    let narrow = room.w < ghost + GAP + BAR_W + 2.0 * PAD;
    let w = if narrow { h } else { ghost };
    ui.set_cursor_screen_pos([right - w, top]);
    let clicked = if narrow {
        let clicked = controls::tool(ui, icon::CLOSE, CANCEL_ID, false, false);
        ui.set_item_tooltip(format!("Cancel: {}", work.lead().line()));
        clicked
    } else {
        controls::ghost(ui, "Cancel", CANCEL_ID)
    };
    if clicked {
        app.cancel_load();
    }
    w
}

/// The running work at the room's right edge, in the select fill so it
/// reads apart from a hint: its bar (determinate, or a sweep with no
/// fraction), `name · step`, the share or count in the accent, and
/// `and n more`. A click opens Jobs at the lead task; hover lists every
/// task with its own bar. The parts that do not fit go: the line first
/// (to its cut), then the count of more, then the share; the bar stays.
fn activity(ui: &Ui, app: &mut App, room: Cell, work: &Work) -> f32 {
    let lead = work.lead();
    let mut amount = lead.amount.text();
    let mut more = work.more();
    let fixed = 2.0 * PAD + BAR_W;
    let part = |ui: &Ui, s: &str| if s.is_empty() { 0.0 } else { GAP + text_w(ui, s) };
    let max = room.w.min(WORK_MAX);
    if fixed + part(ui, &amount) + part(ui, &more) > max {
        more.clear();
    }
    if fixed + part(ui, &amount) > max {
        amount.clear();
    }
    let text_room = max - fixed - part(ui, &amount) - part(ui, &more) - GAP;
    let line = if text_room >= 30.0 { theme::fit(ui, &lead.line(), text_room) } else { String::new() };
    let width = fixed + part(ui, &line) + part(ui, &amount) + part(ui, &more);
    let cell = Cell { x: room.x + room.w - width, cy: room.cy, w: width };
    let (clicked, hover, held) = cell.hit(ui, "##footer-work");
    let dl = theme::paint();
    let fill = if held {
        theme::SELECT_PRESS
    } else if hover {
        theme::SELECT_HOVER
    } else {
        theme::SELECT
    };
    dl.add_rect(cell.min(), cell.max(), fill).rounding(theme::CONTROL_R).filled(true).build();
    let mut x = cell.x + PAD;
    drawer::bar(ui, [x, cell.cy - BAR_H * 0.5], [x + BAR_W, cell.cy + BAR_H * 0.5], lead.amount.share());
    x += BAR_W;
    let y = cell.text_y(ui.text_line_height());
    for (text, ink) in [(&line, theme::TEXT), (&amount, theme::ACCENT), (&more, theme::FAINT)] {
        if !text.is_empty() {
            x += GAP;
            dl.add_text([x, y], ink, text.as_str());
            x += text_w(ui, text);
        }
    }
    theme::nav_ring(ui);
    let imports = app.imports_task(lead);
    if hover {
        work_tip(ui, work, imports);
    }
    if clicked && imports {
        app.imports_show(true, None);
    } else if clicked && lead.key == "extract" {
        app.extract_show();
    } else if clicked {
        app.frame.drawer = Some(Drawer::Jobs);
        app.jobs.focus = Some(lead.key.clone());
    }
    width
}

/// Every running task with its own bar, and where a click goes.
fn work_tip(ui: &Ui, work: &Work, imports: bool) {
    ui.tooltip(|| {
        for task in &work.tasks {
            ui.text(&task.name);
            if !task.step.is_empty() {
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + TIP_W);
                ui.text_colored(theme::DIM, &task.step);
            }
            let [x, y] = ui.cursor_screen_pos();
            let amount = task.amount.text();
            let aw = text_w(ui, &amount);
            let bar_right = x + TIP_W - if aw > 0.0 { aw + GAP } else { 0.0 };
            let cy = y + ui.text_line_height() * 0.5;
            drawer::bar(ui, [x, cy - BAR_H * 0.5], [bar_right, cy + BAR_H * 0.5], task.amount.share());
            if aw > 0.0 {
                theme::paint().add_text([x + TIP_W - aw, y], theme::ACCENT, &amount);
            }
            ui.dummy([TIP_W, ui.text_line_height() + 4.0]);
        }
        let opens = if imports {
            "Click to open Imports"
        } else if work.lead().key == "extract" {
            "Click to open Extract"
        } else {
            "Click to open Jobs"
        };
        ui.text_colored(theme::FAINT, opens);
    });
}

/// The error glyph: a ring with its mark, in `ink`, centred on `at`.
fn error_glyph(at: [f32; 2], ink: [f32; 4]) {
    let dl = theme::paint();
    let [x, y] = at;
    // The circle and its mark share the row centre even when font metrics change.
    dl.add_circle([x, y], 6.0, ink).filled(false).build();
    dl.add_line([x, y - 3.0], [x, y + 0.5], ink).thickness(1.5).build();
    dl.add_circle([x, y + 3.0], 0.85, ink).build();
}

/// An error nobody has seen, at the room's right edge, in the error
/// fill with the error glyph, until a click opens it in the Console or
/// its × dismisses it (`App::error_seen`); the width it took.
fn alert(ui: &Ui, app: &mut App, room: Cell, full: &str) -> f32 {
    let short = crate::ui::console::short_paths(full).replace(['\n', '\r', '\t'], " ");
    let text_room = room.w.min(WORK_MAX) - 2.0 * PAD - ICON - GAP - DISMISS_W;
    // A sentence is cut at its end, never in its middle: the paths in it
    // are already short, and the whole line is the tooltip.
    let label = if text_room >= 30.0 { theme::fit(ui, &short, text_room) } else { String::new() };
    let body = PAD + ICON + (if label.is_empty() { 0.0 } else { GAP + text_w(ui, &label) }) + GAP;
    let width = body + DISMISS_W + PAD * 0.5;
    let start = room.x + room.w - width;
    let whole = Cell { x: start, cy: room.cy, w: width };
    theme::paint().add_rect(whole.min(), whole.max(), theme::ERROR_SOFT).rounding(theme::CONTROL_R).filled(true).build();
    let main = Cell { x: start, cy: room.cy, w: body };
    let (clicked, hover, held) = main.hit(ui, "##footer-status");
    if hover || held {
        let fill = if held { theme::PRESS } else { theme::HOVER };
        theme::paint().add_rect(main.min(), main.max(), fill).rounding(theme::CONTROL_R).filled(true).build();
    }
    error_glyph([start + PAD + ICON * 0.5, room.cy], theme::ERROR);
    theme::paint().add_text([start + PAD + ICON + GAP, main.text_y(ui.text_line_height())], theme::TEXT, &label);
    theme::nav_ring(ui);
    if hover {
        ui.set_item_tooltip(format!("{full} \u{b7} Open Console \u{b7} Right-click to copy"));
    }
    let mut seen = false;
    if clicked {
        app.frame.drawer = Some(Drawer::Console);
        seen = true;
    }
    if let Some(_menu) = controls::context_menu(ui, "footer-error") {
        if theme::MenuEntry::new("Copy message").icon(icon::COPY).show(ui) {
            crate::ui::console::copy_text(ui, full);
        }
        if theme::MenuEntry::new("Dismiss").icon(icon::CLOSE).show(ui) {
            seen = true;
        }
    }
    let x = Cell { x: start + body, cy: room.cy, w: DISMISS_W };
    let (dismiss, x_hover, _) = x.hit(ui, "##footer-error-dismiss");
    let glyph = icon::CLOSE;
    let gw = text_w(ui, glyph);
    let ink = if x_hover { theme::TEXT } else { theme::DIM };
    theme::paint().add_text([(x.x + (x.w - gw) * 0.5).round(), x.text_y(ui.text_line_height())], ink, glyph);
    if x_hover {
        ui.set_item_tooltip("Dismiss: the Console keeps it");
    }
    if seen || dismiss {
        app.error_seen();
    }
    width
}

/// A recent message or the pointer's hint, right-aligned in the faint
/// ink with no glyph or fill: quieter than the work and the error, and
/// drawn only in the room they leave. A message's click opens the
/// Console.
fn quiet(ui: &Ui, app: &mut App, room: Cell, q: &Quiet) {
    let short = crate::ui::console::short_paths(&q.text).replace(['\n', '\r', '\t'], " ");
    let label = theme::fit(ui, &short, room.w - PAD);
    let width = text_w(ui, &label) + PAD;
    let cell = Cell { x: room.x + room.w - width, cy: room.cy, w: width };
    let (clicked, hover, _) = cell.hit(ui, "##footer-quiet");
    let ink = if hover && q.info { theme::DIM } else { theme::FAINT };
    theme::paint().add_text([cell.x + PAD * 0.5, cell.text_y(ui.text_line_height())], ink, &label);
    if hover && label != short {
        ui.set_item_tooltip(&q.text);
    }
    if clicked && q.info {
        app.frame.drawer = Some(Drawer::Console);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::activity::Amount;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;

    fn task(key: &str, name: &str, amount: Amount) -> Task {
        Task { key: key.into(), name: name.into(), step: String::new(), amount, job: None }
    }

    /// Draw `slot` in the status cell of a footer `width` wide, twice
    /// (the second frame has the first's hover state); the headless run.
    fn drawn(width: f32, slot: &Slot) -> Option<(Headless, Cell)> {
        let mut h = Headless::new([1900.0, 480.0], 1.0).ok()?;
        let mut app = App::new();
        let row = Rect::new(0.0, 400.0, width, theme::DRAWER_ROW);
        let bounds = layout(row, [100.0; 5], slot.reserve());
        for _ in 0..2 {
            h.draw(|ui| {
                crate::ui::controls::anchored_window(ui, "##drawer-row", crate::ui::controls::Host { pos: row.pos, size: row.size }, crate::ui::controls::Anchor::TopLeft, [0.0, 0.0], WindowFlags::NO_DECORATION)
                    .size(row.size, Condition::Always)
                    .build(|| draw_slot(ui, &mut app, bounds.status, slot));
            })
            .unwrap();
        }
        Some((h, bounds.status))
    }

    #[test]
    fn the_opening_keeps_its_cancel_in_the_slot_even_on_a_narrow_window() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let open = task("open", "Opening Guardian", Amount::Steps { done: 3, of: 9 });
        let slot = slot(vec![open], None, None, None);
        for width in [940.0, 240.0] {
            let Some((h, status)) = drawn(width, &slot) else { return };
            let id = if width > 240.0 {
                "Cancel###world-load-cancel".to_owned()
            } else {
                format!("{}##world-load-cancel", icon::CLOSE)
            };
            let ([x0, y0, x1, y1], _) = h.scene.find(&id).unwrap();
            assert!(x0 >= status.x && x1 <= width);
            assert!(y0 >= 400.0 && y1 <= 400.0 + theme::DRAWER_ROW);
            if width > 240.0 {
                let ([_, _, w1, _], _) = h.scene.find("##footer-work").unwrap();
                assert!(w1 <= x0, "the work sits left of its Cancel");
            }
        }
    }

    #[test]
    fn running_work_shows_over_a_hint_and_the_hint_takes_only_the_room_left() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let hint = "Click to select \u{b7} Cmd/Ctrl toggles \u{b7} Shift selects a range";
        let disc = task("disc", "Reading the disc", Amount::Count { done: 3, of: 41, unit: "maps" });
        let s = slot(vec![disc], None, None, Some(hint));
        assert!(s.work.is_some() && s.quiet.as_ref().is_some_and(|q| !q.info));
        assert_eq!(s.reserve(), WORK_RESERVE);
        // Wide: both, the hint wholly left of the work. Its context goes
        // before the narrow one is made (one Dear ImGui context at a time).
        {
            let Some((h, _)) = drawn(1800.0, &s) else { return };
            let ([work_x, ..], _) = h.scene.find("##footer-work").unwrap();
            let ([_, _, hint_right, _], _) = h.scene.find("##footer-quiet").unwrap();
            assert!(hint_right <= work_x);
        }
        // Narrow: the work keeps its place, the hint is not drawn.
        let Some((h, _)) = drawn(400.0, &s) else { return };
        assert!(h.scene.find("##footer-work").is_ok());
        assert!(h.scene.find("##footer-quiet").is_err());
        // Nothing running: the hint is the slot.
        let idle = slot(vec![], None, None, Some(hint));
        assert!(idle.work.is_none());
        assert_eq!(idle.reserve(), QUIET_RESERVE);
    }

    #[test]
    fn several_tasks_lead_with_the_first_and_count_the_rest() {
        let tasks = vec![
            task("open", "Opening Guardian", Amount::Steps { done: 1, of: 9 }),
            task("index", "Building the tag library", Amount::Count { done: 3, of: 41, unit: "maps read" }),
            task("job:4", "Bake lightmaps", Amount::Share(0.5)),
        ];
        let s = slot(tasks, None, None, None);
        let work = s.work.as_ref().unwrap();
        assert_eq!(work.lead().name, "Opening Guardian");
        assert_eq!(work.more(), "and 2 more");
        assert!(work.cancels());
        let one = slot(vec![task("disc", "Reading the disc", Amount::Unknown)], None, None, None);
        assert_eq!(one.work.as_ref().unwrap().more(), "");
    }

    #[test]
    fn a_task_with_no_fraction_gets_an_indeterminate_bar() {
        let unknown = task("capture", "Capturing the window", Amount::Unknown);
        assert_eq!(unknown.amount.share(), None, "None sweeps (`drawer::bar`)");
        assert_eq!(unknown.amount.text(), "");
        let uncounted = Amount::Count { done: 0, of: 0, unit: "maps" };
        assert_eq!(uncounted.share(), None);
        assert_eq!(Amount::Share(0.25).share(), Some(0.25));
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Some((h, _)) = drawn(1200.0, &slot(vec![unknown], None, None, None)) else { return };
        assert!(h.scene.find("##footer-work").is_ok());
    }

    #[test]
    fn an_error_stays_beside_the_work_until_seen_or_dismissed() {
        let mut app = App::new();
        app.error("package did not open");
        app.info("Map Pack opened");
        assert_eq!(app.unseen_error(), Some("package did not open"), "a later line does not hide it");
        app.error_seen();
        assert_eq!(app.unseen_error(), None);
        app.error("package did not open");
        assert_eq!(app.unseen_error(), Some("package did not open"), "met again, shown again");
        let work = task("disc", "Reading the disc", Amount::Unknown);
        let s = slot(vec![work], app.unseen_error(), Some("Map Pack opened"), None);
        assert!(s.work.is_some() && s.error.is_some());
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Some((h, _)) = drawn(1800.0, &s) else { return };
        let ([work_x, ..], _) = h.scene.find("##footer-work").unwrap();
        let ([_, _, x_right, _], _) = h.scene.find("##footer-error-dismiss").unwrap();
        assert!(x_right <= work_x);
        assert!(h.scene.find("##footer-status").is_ok());
    }

    #[test]
    fn footer_buttons_and_status_share_one_center_without_overlaps() {
        for width in [240.0, 360.0, 600.0, 960.0, 1840.0] {
            let row = Rect::new(17.0, 301.0, width, theme::DRAWER_ROW);
            let bounds = layout(row, [110.0, 165.0, 83.0, 175.0, 145.0], QUIET_RESERVE);
            let mut edge = row.pos[0];
            for cell in bounds.tabs.into_iter().chain([bounds.status]) {
                assert!(cell.min()[0] >= edge);
                assert!(cell.min()[1] >= row.pos[1] + 4.0);
                assert!(cell.max()[1] <= row.pos[1] + row.size[1] - 4.0);
                for font in [11.0, 13.0, 16.0] {
                    assert!((cell.text_y(font) + font * 0.5 - bounds.status.cy).abs() <= 0.5);
                }
                edge = cell.max()[0];
            }
            assert!(edge <= row.pos[0] + width - theme::BAR_PAD_X);
            assert_eq!(bounds.compact, width < 700.0);
        }
    }
}
