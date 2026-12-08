//! The Simulations section of the Playtests and Simulations panel
//! (docs/apps/studio/playtest.md, "The superbounce simulation"): which
//! spots, how many Spartans, Run, and the results table. The state and the
//! calls to the game are `app::simulation`; this draws them and says what
//! was clicked.
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use scenario_edit::Session;

use crate::app::simulation::{Kind, Mark, Phase, Row, Scope, Sim, choose};
use crate::theme::{self, ButtonKind};

/// What a click in the section asks for, run once the body is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimClick {
    Run,
    Stop,
    Save,
    /// Frame this spot of the bots' data in the World.
    Frame(usize),
}

/// A row's mark colour.
fn mark_colour(m: Mark) -> [f32; 4] {
    match m {
        Mark::Waiting => theme::DIM,
        Mark::Trying => theme::WARN,
        Mark::Proven => theme::OK,
        Mark::Failed => theme::ERROR,
    }
}

/// A spot in the table: its place on the map.
pub fn spot_label(r: &Row) -> String {
    format!("({:.1}, {:.1}, {:.1})", r.stand[0], r.stand[1], r.stand[2])
}

/// How a row's tries read: done of planned.
pub fn tries_text(r: &Row) -> String {
    format!("{} of {}", r.tries, r.planned)
}

/// The section: choices, Run, the Spartans, the table and Save.
pub fn section(ui: &Ui, sim: &mut Sim, session: &Session, clicks: &mut Vec<SimClick>) {
    theme::group_header(ui, "Superbounce simulation");
    ui.text_disabled("Spartans drop onto each spot and try to launch; watch them in the game");
    let busy = sim.phase.active();
    {
        let _off = ui.begin_disabled_with_cond(busy);
        ui.align_text_to_frame_padding();
        ui.text_disabled("Kind");
        ui.same_line();
        let mut kind = Kind::ALL.iter().position(|k| *k == sim.kind).unwrap_or(0);
        let names = Kind::ALL.map(Kind::label);
        if theme::segmented(ui, "sim-kind", &names, &mut kind) {
            sim.kind = Kind::ALL[kind];
        }
        ui.set_item_tooltip("What to try: strips the Spartans fall onto, or crouch spots they walk into");
        ui.align_text_to_frame_padding();
        ui.text_disabled("Try");
        ui.same_line();
        let mut scope = Scope::ALL.iter().position(|s| *s == sim.scope).unwrap_or(0);
        let names = Scope::ALL.map(Scope::label);
        if theme::segmented(ui, "sim-scope", &names, &mut scope) {
            sim.scope = Scope::ALL[scope];
        }
        ui.set_item_tooltip("Which spots: the ones not proven yet, every known one, or the one picked in the World");
        ui.align_text_to_frame_padding();
        ui.text("Spartans");
        ui.same_line();
        let mut seats = i64::from(sim.seats);
        if theme::number_i64(ui, "##sim-seats", &mut seats, 64.0, 0.1, 1, i64::from(crate::app::simulation::MAX_SEATS)) {
            sim.seats = seats.clamp(1, i64::from(crate::app::simulation::MAX_SEATS)) as u32;
        }
        ui.set_item_tooltip("A game seats 15 bots; spots beyond that wait for a free Spartan");
    }
    let selected = match session.selected_nav() {
        Some(scenario_edit::nav_view::NavPick::Spot(i)) => Some(i),
        _ => None,
    };
    if let Some(nav) = session.bot_nav() {
        let (picked, left) = choose(nav, sim.kind, sim.scope, selected);
        ui.align_text_to_frame_padding();
        ui.text_disabled(format!("{} spots to try", picked.len()));
        if left > 0 {
            ui.set_item_tooltip(format!("{left} more than one run holds wait for another run"));
        }
    } else {
        ui.align_text_to_frame_padding();
        ui.text_disabled("The bots' data of this level is loading");
    }
    ui.same_line();
    if busy {
        if theme::button(ui, "Stop##sim-stop", ButtonKind::Danger) {
            clicks.push(SimClick::Stop);
        }
        ui.set_item_tooltip("Stop the run and let the Spartans go; nothing is written");
    } else {
        let _off = ui.begin_disabled_with_cond(session.bot_nav().is_none());
        if theme::button(ui, "Run##sim-run", ButtonKind::Primary) {
            clicks.push(SimClick::Run);
        }
        ui.set_item_tooltip("Turns Superbounce on in the game if needed, scans the map, then tries each spot");
    }
    if sim.phase != Phase::Idle {
        let colour = match sim.phase {
            Phase::Failed => theme::ERROR,
            Phase::Done => theme::OK,
            _ => theme::TEXT,
        };
        status_line(ui, colour, sim.phase == Phase::Failed, &sim.status);
        if sim.left_out > 0 {
            ui.text_disabled(format!("{} more spots wait for another run", sim.left_out));
        }
    }
    if !sim.spartans.is_empty() && theme::fold_count(ui, "Spartans##sim-spartans", sim.spartans.len(), false) {
        for s in &sim.spartans {
            let at = s.spot.map_or(String::new(), |i| format!(" on spot {i}"));
            let phase = s.phase.as_deref().unwrap_or("waiting");
            ui.text_disabled(format!("{}: {phase}{at}, {} done", s.name, s.done));
        }
    }
    if !sim.rows.is_empty() {
        table(ui, sim, clicks);
    }
    if sim.phase == Phase::Done {
        let _off = ui.begin_disabled_with_cond(!sim.can_save());
        if theme::button(ui, "Save##sim-save", ButtonKind::Secondary) {
            clicks.push(SimClick::Save);
        }
        ui.set_item_tooltip("Write the proven and failed spots to the files the bots read");
    }
}

/// The widest a status line runs, points: the card's room, never past the
/// message area's maximum.
pub fn status_width(avail: f32) -> f32 {
    avail.clamp(1.0, crate::ui::message::MAX_WIDTH)
}

/// The run's step or failure. A failure is a message area (one line with an
/// ellipsis, the whole text as its tooltip, a click copies it); a step wraps
/// inside the card.
fn status_line(ui: &Ui, colour: [f32; 4], failed: bool, text: &str) {
    if failed {
        crate::ui::message::line(ui, "sim-status", text, colour);
        return;
    }
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + status_width(ui.content_region_avail()[0]));
    ui.text_colored(colour, text);
}

fn table(ui: &Ui, sim: &Sim, clicks: &mut Vec<SimClick>) {
    let flags = theme::table_flags();
    let Some(_t) = ui.begin_table_with_flags("##sim-results", 4, flags) else {
        return;
    };
    ui.table_setup_column("Spot", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
    ui.table_setup_column("Tries", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    ui.table_setup_column("Result", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    ui.table_setup_column("Best", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
    theme::table_head(ui, &[1]);
    for (i, r) in sim.rows.iter().enumerate() {
        ui.table_next_row();
        ui.table_next_column();
        let label = format!("{}##sim-row-{i}", spot_label(r));
        if ui.selectable_config(label).span_all_columns(true).build() {
            clicks.push(SimClick::Frame(r.spot));
        }
        ui.set_item_tooltip("Show the spot in the World");
        ui.table_next_column();
        theme::cell_right(ui, &tries_text(r));
        ui.table_next_column();
        ui.text_colored(mark_colour(r.mark), r.mark.label());
        ui.table_next_column();
        ui.text_disabled(&r.best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> Row {
        Row {
            spot: 3,
            stand: [1.0, -2.26, 0.5],
            tries: 4,
            planned: 15,
            mark: Mark::Trying,
            best: String::new(),
        }
    }

    /// The table names a spot by its place and its tries as done of planned.
    #[test]
    fn a_row_reads_its_place_and_its_tries() {
        assert_eq!(spot_label(&row()), "(1.0, -2.3, 0.5)");
        assert_eq!(tries_text(&row()), "4 of 15");
    }

    /// The status never runs past the card or the message area's maximum.
    #[test]
    fn the_status_stays_inside_the_card() {
        assert_eq!(status_width(300.0), 300.0);
        assert_eq!(status_width(2000.0), crate::ui::message::MAX_WIDTH);
        assert_eq!(status_width(0.0), 1.0);
    }

    /// Each mark has its own colour.
    #[test]
    fn each_mark_has_its_own_colour() {
        let all = [Mark::Waiting, Mark::Trying, Mark::Proven, Mark::Failed].map(mark_colour);
        for (i, a) in all.iter().enumerate() {
            assert!(all.iter().skip(i + 1).all(|b| a != b));
        }
    }
}
