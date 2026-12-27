//! The shared state widgets (docs/apps/studio/studio-redesign.md, "States"):
//! what a panel or a dialog draws while it loads, while it has nothing to
//! show, when something failed, and when what it shows is stale or its
//! source is away. Every panel draws these, never text of its own, so the
//! four read the same everywhere.
//!
//! | State | Widget | Drawn as |
//! | --- | --- | --- |
//! | loading | [`loading`] | a spinner, or a bar when the share done is known, the step, **Cancel** when the work can stop |
//! | empty | [`empty`], [`empty_action`] | the title saying what goes here, centred, and the one button that fills it (`theme::empty_state`) |
//! | error | [`error`] | a banner: what failed, why in one plain line, and the button that fixes it |
//! | stale or offline | [`stale`] | a banner: what is out of date or away, and the button that brings it back |
//!
//! A docked panel's own state comes from [`App::panel_state`], which
//! `shell.state` answers too: [`panel`] draws it and says whether the
//! panel's content follows. A button that is a [`Fix`] is run by the
//! shell once the frame is built ([`end`]).
//!
//! Tooltips are one line ([`tip`]); help that needs more is behind a
//! **?** ([`help`]).

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::theme::ButtonKind;
use crate::ui::kit::tips::{self, Bound};

use crate::app::App;
use crate::app::panel_state::{Failure, Fix, Kind, Loading, Panel, Stale, State, line};
use crate::theme::{self, Fonts, icon};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;

/// A state a window drew this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The window's id: what follows `###` in its name.
    pub window: String,
    pub kind: Kind,
    pub text: String,
}

#[derive(Default)]
struct Frame {
    shown: Vec<Shown>,
    pressed: Vec<Fix>,
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::default();
}

/// Start a frame: the states drawn from here on are kept for [`end`].
/// The states draw in the theme's fonts, so `fonts` is not kept.
pub fn begin(fonts: Fonts) {
    let _ = fonts;
    FRAME.with(|f| {
        *f.borrow_mut() = Frame::default();
    });
}

/// The states the frame drew, in order, and the fixes pressed in it.
pub fn end() -> (Vec<Shown>, Vec<Fix>) {
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        (std::mem::take(&mut f.shown), std::mem::take(&mut f.pressed))
    })
}

/// A window's id from its Dear ImGui name: a child's is its top window's
/// (`Scene###outliner/##outliner-body_1A2B` is `outliner`).
pub fn window_id(name: &str) -> &str {
    let top = name.split('/').next().unwrap_or(name);
    top.rsplit_once("###").map_or(top, |(_, id)| id)
}

fn record(kind: Kind, text: &str) {
    let name = crate::probe::current_window();
    FRAME.with(|f| {
        f.borrow_mut().shown.push(Shown {
            window: window_id(&name).to_owned(),
            kind,
            text: text.to_owned(),
        });
    });
}

/// Run `fix` as a state's button would: for a command drawn outside a
/// state (a dialog's Open disc or map).
pub(crate) fn press_fix(fix: Fix) {
    press(fix);
}

fn press(fix: Fix) {
    FRAME.with(|f| f.borrow_mut().pressed.push(fix));
}

/// A tooltip's text: one line, no full stop, with the shortcut after it
/// in brackets (`Preview in game (Cmd+Enter)`).
#[cfg(test)]
pub fn tooltip(text: &str, shortcut: Option<&str>) -> String {
    let text = line(text);
    // Sentence case: a refusal from another crate starts lower case.
    let first = text.chars().next();
    let text = match first {
        Some(c) if c.is_lowercase() => format!("{}{}", c.to_uppercase(), &text[c.len_utf8()..]),
        _ => text,
    };
    match shortcut.map(str::trim).filter(|s| !s.is_empty()) {
        Some(keys) => format!("{text} ({keys})"),
        None => text,
    }
}

/// How wide a **?** popover's text runs before it wraps.
const HELP_WIDTH: f32 = 360.0;

/// A **?** beside the last item: the help too long for a tooltip, in a
/// popover that opens on a click.
pub fn help(ui: &Ui, id: &str, text: &str) {
    ui.same_line();
    let popup = format!("##help-{id}");
    if theme::button(ui, &format!("?##help-button-{id}"), ButtonKind::Ghost) {
        crate::ui::controls::open_popup_below(ui, &popup);
    }
    tips::says(ui, "More about this");
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, &popup) {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + HELP_WIDTH);
        ui.text(text);
    }
}

/// The spinner's dots.
const SPOKES: usize = 8;

/// The width of a progress bar beside its step.
const BAR_WIDTH: f32 = 140.0;

/// A spinner a text line high, in the line's flow.
pub(crate) fn spinner(ui: &Ui) {
    let size = ui.text_line_height();
    let at = ui.cursor_screen_pos();
    ui.dummy([size, size]);
    spinner_at(ui, at, theme::ACCENT);
}

/// The spinner a text line high at `[x, y]`, in `colour`, taking no room.
pub(crate) fn spinner_at(ui: &Ui, [x, y]: [f32; 2], colour: [f32; 4]) {
    let size = ui.text_line_height();
    let radius = size * 0.36;
    // Eight steps a second.
    let turn = (ui.time() * 8.0) as usize;
    let draw = theme::paint();
    for i in 0..SPOKES {
        let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
        let age = (turn + SPOKES - i) % SPOKES;
        let alpha = 1.0 - age as f32 / SPOKES as f32;
        let at = [
            x + size * 0.5 + angle.cos() * radius,
            y + size * 0.5 + angle.sin() * radius,
        ];
        draw.add_circle(at, size * 0.08, theme::faded(colour, alpha))
            .filled(true)
            .build();
    }
}

/// Work in progress: a bar when the share done is known, else a spinner,
/// then the step. Whether **Cancel** was pressed (drawn only for work
/// that can stop). A [quiet](Loading::quiet) state draws nothing.
pub fn loading(ui: &Ui, state: &Loading) -> bool {
    record(Kind::Loading, &state.step);
    if state.quiet {
        return false;
    }
    // A load shorter than `LOADING_SHOW` never flashes its spinner: the
    // line is held empty until then (docs/apps/studio/design-standards.md,
    // "Motion"). One key per ID scope, so a step whose words change as it
    // goes keeps its wait.
    let shown = theme::motion::fade_ui(ui, ui.get_id("##loading").raw(), true, LOADING_SHOW, 0.0);
    if shown < 1.0 {
        ui.dummy([BAR_WIDTH, ui.text_line_height()]);
        return false;
    }
    match state.fraction {
        Some(fraction) => ui
            .progress_bar(fraction)
            .size([BAR_WIDTH, ui.text_line_height()])
            .build(),
        None => spinner(ui),
    }
    ui.same_line();
    ui.text(format!("{}...", state.step));
    if !state.cancel {
        return false;
    }
    ui.same_line();
    tips::told(ui, theme::button(ui, &format!("Cancel##state-cancel-{}", state.step), ButtonKind::Ghost), format!("Stops {}", state.step.to_lowercase()))
}

/// How long a load runs before its spinner shows (seconds).
pub const LOADING_SHOW: f32 = 0.15;

/// [`loading`] for a step with no bar and no cancel.
pub fn loading_step(ui: &Ui, step: &str) {
    loading(ui, &Loading::step(step));
}

/// A region taller than this centres its empty state down as well as
/// across.
const EMPTY_CENTRE_MIN_H: f32 = 160.0;

/// `what` as the empty state's title and its dim hint: split at the first
/// `. ` or `: `. The hint stands on its own line, so it starts with a
/// capital (`No mission yet: pick a level` hints `Pick a level`).
pub(super) fn split_what(what: &str) -> (&str, String) {
    let cut = [". ", ": "].iter().filter_map(|s| what.find(s).map(|i| (i, s.len()))).min();
    let (title, hint) = match cut {
        Some((i, n)) => (what[..i].trim_end(), what[i + n..].trim()),
        None => (what, ""),
    };
    let mut chars = hint.chars();
    let hint = match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    (title, hint)
}

/// The glyph of the panel the cursor's window is.
fn panel_glyph(window: &str) -> &'static str {
    let id = window_id(window);
    match Panel::ALL.iter().find(|p| p.id() == id) {
        Some(Panel::Problems) => icon::ALERT,
        Some(Panel::Log) => icon::LOG,
        Some(Panel::Browser | Panel::Levels | Panel::ScreenList | Panel::HudList) => icon::SEARCH,
        Some(Panel::Scene) => icon::TREE,
        // The Scripts tool's own mark (`type_glyph::level_tab`), so its
        // empty list matches its tab.
        Some(Panel::Scripts | Panel::GameScript) => icon::SCROLL,
        Some(Panel::Viewport | Panel::ScreenPreview | Panel::HudPreview) => icon::EYE,
        Some(Panel::Inspector | Panel::PlaylistInspector | Panel::ScreenInspector | Panel::HudInspector) => icon::SLIDERS,
        Some(Panel::Game | Panel::Playtest | Panel::Cinematics) => icon::PLAY,
        Some(Panel::Package) => icon::PACKAGE,
        Some(_) => icon::INFO,
        None => icon::INFO,
    }
}

fn empty_drawn(ui: &Ui, what: &str, action: Option<&str>) -> bool {
    let (title, hint) = split_what(what);
    let hint = hint.as_str();
    let glyph = panel_glyph(&crate::probe::current_window());
    let tall = ui.content_region_avail()[1] > EMPTY_CENTRE_MIN_H;
    match (tall, action) {
        (true, Some(a)) => theme::empty_state_action(ui, glyph, title, hint, a),
        (true, None) => {
            theme::empty_state(ui, glyph, title, hint);
            false
        }
        (false, a) => theme::empty_inline(ui, glyph, title, hint, a),
    }
}

/// Nothing to show: what goes here, split at its first `. ` or `: ` into a
/// bold title and a dim hint, under the panel's glyph, centred across
/// where the cursor is (and down when the region is over 160 pt tall).
pub fn empty(ui: &Ui, what: &str) {
    let what = line(what);
    record(Kind::Empty, &what);
    empty_drawn(ui, &what, None);
}

/// Nothing to show, and the one button that fills it. Whether it was
/// pressed.
pub fn empty_action(ui: &Ui, what: &str, action: &str) -> bool {
    let shown = line(what);
    record(Kind::Empty, &shown);
    empty_drawn(ui, &shown, Some(&format!("{action}##state-{what}")))
}

/// The width of a banner's rule, and where its text starts after it.
const BANNER_RULE: f32 = 3.0;
const BANNER_INDENT: f32 = 10.0;

/// A banner: a rule in the state's colour down its left, the mark and
/// what happened, then why, dimmed, then the button.
fn banner(
    ui: &Ui,
    colour: [f32; 4],
    glyph: &str,
    what: &str,
    why: Option<&str>,
    action: Option<(&str, &str)>,
) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    ui.indent_by(BANNER_INDENT);
    let mut pressed = false;
    ui.group(|| {
        ui.text_colored(colour, glyph);
        ui.same_line();
        {
            let room = ui.content_region_avail()[0].min(crate::ui::message::MAX_WIDTH);
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + room);
            ui.text(what);
        }
        if let Some(why) = why {
            crate::ui::message::line(ui, what, why, theme::DIM);
        }
        if let Some((action, does)) = action {
            let (does, command) = crate::app::panel_state::action_does(action, does);
            pressed = theme::button(ui, &format!("{action}##state-{what}"), ButtonKind::Secondary);
            tips::says_key(ui, does, command.map_or(tips::Bound::None, tips::Bound::Shell));
        }
    });
    ui.unindent_by(BANNER_INDENT);
    let bottom = ui.item_rect_max()[1];
    theme::paint()
        .add_rect([x, y], [x + BANNER_RULE, bottom], colour)
        .rounding(theme::pill_r(BANNER_RULE))
        .filled(true)
        .build();
    pressed
}

/// Something failed: what, why, and the button that fixes it. Whether a
/// [`Fix`] was pressed is the shell's to run; this answers nothing.
pub fn error(ui: &Ui, failure: &Failure) {
    record(Kind::Error, &failure.what);
    let action = failure.fix.map(|f| (f.label(), f.does()));
    if banner(ui, theme::ERROR, icon::ALERT, &failure.what, Some(&failure.why), action)
        && let Some(fix) = failure.fix
    {
        press(fix);
    }
}

/// [`error`] for a failure with a button of the panel's own. Whether it
/// was pressed.
pub fn error_action(ui: &Ui, failure: &Failure, action: &str, does: &str) -> bool {
    record(Kind::Error, &failure.what);
    banner(ui, theme::ERROR, icon::ALERT, &failure.what, Some(&failure.why), Some((action, does)))
}

/// [`error`] from an error's own text: `what` failed, for the reason in
/// `raw` ([`crate::app::panel_state::plain`] makes one line of it).
pub fn failed(ui: &Ui, what: &str, raw: impl AsRef<str>) {
    error(ui, &Failure::new(what, raw));
}

/// Out of date, or its source is away: what, and the button that brings
/// it back.
pub fn stale(ui: &Ui, state: &Stale) {
    record(Kind::Stale, &state.what);
    let action = state.fix.map(|f| (f.label(), f.does()));
    if banner(ui, theme::WARN, icon::INFO, &state.what, None, action)
        && let Some(fix) = state.fix
    {
        press(fix);
    }
}

/// [`stale`] for a line with no button.
pub fn stale_line(ui: &Ui, what: &str) {
    stale(ui, &Stale { what: line(what), fix: None });
}

/// Draw `state`; an empty state centred in the room left when `card` is
/// set (`theme::empty_state`), under the panel's glyph. Nothing for
/// [`State::Ready`].
pub fn draw(ui: &Ui, state: &State, card: bool) {
    let glyph = card.then(|| panel_glyph(&crate::probe::current_window()));
    draw_in(ui, state, glyph);
}

/// [`draw`] for a page that names itself: its empty state is centred in
/// the room left under `glyph`, so pages that wait on the same thing stay
/// told apart.
pub fn draw_page(ui: &Ui, state: &State, glyph: &str) {
    draw_in(ui, state, Some(glyph));
}

fn draw_in(ui: &Ui, state: &State, card: Option<&str>) {
    match state {
        State::Ready => {}
        State::Loading(l) => {
            loading(ui, l);
        }
        // A panel beside it asks for the same thing.
        State::Empty(e) if e.quiet => record(Kind::Empty, &e.what),
        State::Empty(e) => {
            let label = e.fix.map(Fix::label);
            let pressed = match card {
                // The bold title and the dim hint, split as `empty` does.
                Some(glyph) => {
                    record(Kind::Empty, &e.what);
                    let (title, hint) = split_what(&e.what);
                    let hint = hint.as_str();
                    match label {
                        Some(label) => {
                            theme::empty_state_action(ui, glyph, title, hint, &format!("{label}##state-{}", e.what))
                        }
                        None => {
                            theme::empty_state(ui, glyph, title, hint);
                            false
                        }
                    }
                }
                None => match label {
                    Some(label) => empty_action(ui, &e.what, label),
                    None => {
                        empty(ui, &e.what);
                        false
                    }
                },
            };
            if pressed && let Some(fix) = e.fix {
                press(fix);
            }
        }
        State::Error(f) => error(ui, f),
        State::Stale(s) => stale(ui, s),
    }
}

/// [`draw`] for an empty state with a second command beside its own: a
/// disc or map, and a folder of maps (`Fix::OpenFolder`).
pub fn draw_with_also(ui: &Ui, state: &State, also: Fix) {
    let State::Empty(e) = state else {
        return draw(ui, state, false);
    };
    let Some(fix) = e.fix.filter(|_| !e.quiet) else {
        return draw(ui, state, false);
    };
    record(Kind::Empty, &e.what);
    let (title, hint) = split_what(&e.what);
    let glyph = panel_glyph(&crate::probe::current_window());
    let avail = ui.content_region_avail()[1];
    let centre = (avail > EMPTY_CENTRE_MIN_H).then_some(avail);
    let first = format!("{}##state-{}", fix.label(), e.what);
    let second = format!("{}##state-also-{}", also.label(), e.what);
    match theme::empty_state_actions(ui, glyph, title, &hint, &[&first, &second], centre) {
        Some(0) => press(fix),
        Some(_) => press(also),
        None => {}
    }
}

/// `state` as a pane of the window shows it, over `room`. Whether the
/// pane's content follows it: a state beside the content is one line over
/// it.
pub(crate) fn pane(ui: &Ui, state: &State, id: &str, icon: Icon, room: [f32; 2]) -> bool {
    let act = state.fix().map(|fix| (fix.label(), fix.does(), fix.command().map_or(Bound::None, Bound::Shell)));
    let line = |level, words: &str| {
        feedback::message(ui, level, words, room[0]);
        true
    };
    if state.kind() != Kind::Ready {
        record(state.kind(), state.text());
    }
    let pressed = match state {
        State::Ready => return true,
        State::Loading(l) => return line(Level::Info, &l.step),
        State::Stale(s) => return line(Level::Warning, &s.what),
        State::Empty(e) if e.quiet => return false,
        State::Empty(e) => {
            let (title, hint) = split_what(&e.what);
            feedback::empty_keyed(ui, id, icon, title, &hint, act, room)
        }
        State::Error(f) => feedback::empty_keyed(ui, id, Icon::Error, &f.what, &f.why, act, room),
    };
    if pressed && let Some(fix) = state.fix() {
        press(fix);
    }
    false
}

/// A docked panel's own state ([`App::panel_state`]), drawn. Whether the
/// panel's content follows: not under an empty state, nor while what the
/// content reads is still loading ([`Panel::blocked_by`]).
pub fn panel(ui: &Ui, app: &App, panel: Panel) -> bool {
    let state = app.panel_state(panel);
    draw(ui, &state, panel.roomy());
    !panel.blocked_by(state.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tooltip_is_one_line_with_its_shortcut_after_it() {
        assert_eq!(tooltip("Preview in game.", Some("Cmd+Enter")), "Preview in game (Cmd+Enter)");
        assert_eq!(tooltip("Lay the script out\nthe standard way.", None), "Lay the script out");
        assert_eq!(tooltip("Rotate", Some("  ")), "Rotate");
        assert_eq!(tooltip("Rotate", Some("E")), "Rotate (E)");
        assert_eq!(tooltip("select a placement", None), "Select a placement");
    }

    #[test]
    fn a_window_id_is_its_top_windows_stable_id() {
        assert_eq!(window_id("\u{e408} Scene###outliner"), "outliner");
        assert_eq!(window_id("\u{e408} Scene###outliner/##outliner-body_1A2B3C4D"), "outliner");
        assert_eq!(window_id("##status-bar"), "##status-bar");
        assert_eq!(window_id(""), "");
    }

    /// Outside a frame nothing is kept, and a frame's states and presses
    /// are handed over once.
    #[test]
    fn a_frame_hands_its_states_and_presses_over_once() {
        // Whatever a test before this one left on the thread.
        let _ = end();
        record(Kind::Empty, "Nothing logged yet");
        record(Kind::Stale, "No game paired");
        press(Fix::StartGame);
        let (shown, pressed) = end();
        let kinds: Vec<Kind> = shown.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [Kind::Empty, Kind::Stale]);
        assert_eq!(shown[1].text, "No game paired");
        assert_eq!(pressed, [Fix::StartGame]);
        assert_eq!(end(), (Vec::new(), Vec::new()));
    }

    /// Each widget draws in a real frame and records its kind under the
    /// window it is in. Skipped without a wgpu adapter.
    #[test]
    fn the_widgets_draw_and_record_their_kind() {
        let turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([640.0, 480.0], 1.0) else {
            return;
        };
        let shown = h
            .draw(|ui| {
                let window = ui
                    .window("States###states-test")
                    .size([600.0, 440.0], dear_imgui_rs::Condition::Always);
                window.build(|| {
                    loading(ui, &Loading::step("Reading the disc").fraction(0.5).cancellable());
                    loading_step(ui, "Connecting to the game");
                    empty(ui, "No pending edits.");
                    empty_action(ui, "No playlist file open", "New playlist file");
                    error(ui, &Failure::new("The disc did not open", "Error: not an Xbox image").fix(Fix::ShowLog));
                    stale_line(ui, "No game paired");
                    help(ui, "states-test", "Long help lives here, not in a tooltip.");
                    draw(ui, &State::empty_with("Open a scenario to get started", Fix::OpenSource), true);
                });
            })
            .unwrap();
        drop(turn);
        let kinds: Vec<Kind> = shown.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Loading, Kind::Loading, Kind::Empty, Kind::Empty, Kind::Error, Kind::Stale, Kind::Empty]
        );
        assert!(shown.iter().all(|s| s.window == "states-test"), "{shown:?}");
        assert_eq!(shown[2].text, "No pending edits");
        for label in ["Cancel", "New playlist file", "Show the log", "?", "Open disc or map..."] {
            assert!(
                h.scene.items.iter().any(|i| i.label.split("##").next() == Some(label)),
                "no {label} button in {:?}",
                h.scene.items
            );
        }
    }

    /// A disc or map and a folder of maps are offered side by side, named
    /// as File > Open names them.
    #[test]
    fn an_empty_state_offers_a_disc_or_map_and_a_maps_folder_side_by_side() {
        let turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([640.0, 480.0], 1.0) else {
            return;
        };
        let shown = h
            .draw(|ui| {
                let window = ui
                    .window("States###states-also")
                    .size([600.0, 440.0], dear_imgui_rs::Condition::Always);
                window.build(|| {
                    let state = State::empty_with("No campaign level is installed: open a disc", Fix::OpenSource);
                    draw_with_also(ui, &state, Fix::OpenFolder);
                });
            })
            .unwrap();
        drop(turn);
        assert_eq!(shown.iter().map(|s| s.kind).collect::<Vec<_>>(), [Kind::Empty]);
        let button = |label: &str| {
            h.scene
                .items
                .iter()
                .find(|i| i.label.split("##").next() == Some(label))
                .unwrap_or_else(|| panic!("no {label} button in {:?}", h.scene.items))
        };
        let (disc, folder) = (button("Open disc or map..."), button("Open maps folder..."));
        assert_eq!(disc.rect[1], folder.rect[1], "on one row");
    }
}
