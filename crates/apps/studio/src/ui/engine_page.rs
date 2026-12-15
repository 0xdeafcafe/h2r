//! What the Engine pages share (docs/apps/studio/frame-world.md, "Engine
//! pages"): the offline, waiting and failed states that fill a page, the
//! line with the read's age and its failed parts, a usage bar and a
//! name-and-value table. The reads are `app.pairing.engine_live`'s
//! (`play::engine::live`).
use std::time::Instant;

use dear_imgui_rs::{StyleColor, TableColumnFlags, TableColumnWidth, Ui};

use crate::app::App;
use crate::app::commands::catalogue;
use crate::app::panel_state::{Failure, Fix, Loading, State as PanelState};
use crate::play::engine::live::{EVERY, State, Which};
use crate::theme;
use crate::ui::{controls, states};

/// With no game paired, the page says so under its own glyph and name, in
/// a heading and one plain line, with the button that gets a game: Start
/// the game on an open level, else Pair a game (the bar's game link
/// menu). Answers true.
pub fn offline(ui: &Ui, app: &App, which: Which) -> bool {
    if app.pairing.engine_live.session_key().is_some() {
        return false;
    }
    let page = catalogue::get(match which {
        Which::Session => "engine-session",
        Which::Rendering => "engine-rendering",
        Which::Objects => "engine-objects",
    });
    let state = if app.session.is_open() {
        PanelState::empty_with(
            format!("{} needs a running game. Start one on this level, or pair one from the game link at the right of the bar", page.label),
            Fix::StartGame,
        )
    } else {
        PanelState::empty_with(
            format!("{} needs a running game. Pair one that is running here or over lab", page.label),
            Fix::PairGame,
        )
    };
    states::draw_page(ui, &state, page.icon);
    true
}

/// The page's state. Offline, waiting and failed fill the page and answer
/// false; ready draws the age line and what failed, and answers true.
pub fn frame(ui: &Ui, app: &App, which: Which, now: Instant) -> bool {
    if offline(ui, app, which) {
        return false;
    }
    let live = &app.pairing.engine_live;
    let gate = live.gate(which);
    match live.state(which) {
        State::Offline | State::Ready => {}
        State::Waiting => {
            states::draw(ui, &PanelState::Loading(Loading::step("Reading the game")), true);
            return false;
        }
        State::Failed => {
            let why = gate.failed.as_deref().unwrap_or("no answer");
            states::draw(ui, &PanelState::Error(Failure::new("The game did not answer", why)), true);
            controls::note(ui, "Asked again each second while this page is shown.", None);
            return false;
        }
    }
    age_line(ui, app, which, now);
    true
}

/// `Read 0.4 s ago`, stale in the warning colour, with the session it is
/// of; each part that failed on its own line.
pub fn age_line(ui: &Ui, app: &App, which: Which, now: Instant) {
    let live = &app.pairing.engine_live;
    let gate = live.gate(which);
    let mut line = match gate.answered.map(|t| now.saturating_duration_since(t)) {
        Some(age) => format!("Read {:.1} s ago", age.as_secs_f32()),
        None => "Not read yet".to_owned(),
    };
    if which == Which::Objects && live.hold {
        line.push_str(" · held");
    } else if gate.in_flight() {
        line.push_str(" · reading");
    }
    if let Some(s) = app.pairing.resolver.current() {
        line.push_str(&format!(" · {} game at {}", s.origin.name(), s.endpoint));
    }
    let stale = gate.answered.is_some_and(|t| now.saturating_duration_since(t) > EVERY * 3);
    controls::readout(ui, &line, Some(if stale { theme::WARN } else { theme::DIM }));
    for failure in &gate.failures {
        controls::note(ui, failure, Some(theme::WARN));
    }
    if !gate.absent.is_empty() {
        controls::note(ui, &format!("This game does not offer {}", gate.absent.join(", ")), None);
    }
}

/// A bar `fraction` full with `overlay` on it: the accent colour, the
/// warning one from 70 % and the error one from 90 %.
pub fn bar(ui: &Ui, fraction: f32, overlay: &str) {
    let colour = if fraction >= 0.9 {
        theme::ERROR
    } else if fraction >= 0.7 {
        theme::WARN
    } else {
        theme::ACCENT
    };
    let _c = ui.push_style_color(StyleColor::PlotHistogram, colour);
    let width = ui.content_region_avail()[0].max(60.0);
    ui.progress_bar(fraction.clamp(0.0, 1.0))
        .size([width, ui.text_line_height() + 4.0])
        .overlay_text(overlay)
        .build();
}

/// Names and values, two columns.
pub fn rows(ui: &Ui, id: &str, rows: &[(&str, String)]) {
    if let Some(_t) = ui.begin_table_with_flags(id, 2, theme::table_flags()) {
        ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Value", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
        for (name, value) in rows {
            ui.table_next_row();
            ui.table_next_column();
            ui.text_disabled(name);
            ui.table_next_column();
            ui.text(value);
        }
    }
}

/// `-` for a value the game did not give.
pub fn or_dash<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "-".to_owned(), |v| v.to_string())
}
