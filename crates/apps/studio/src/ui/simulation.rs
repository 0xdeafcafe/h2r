//! The Simulations section of the Playtests and Simulations panel
//! (docs/apps/studio/playtest.md, "The superbounce simulation"): which
//! spots, batch controls, measured replay and results. The game calls and
//! the run state live in `app::simulation`.
use std::fmt::Write;

use agent_proto::superbounce::VERIFY_MAX_CHAIN;
use dear_imgui_rs::{MouseButton, TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use scenario_edit::Session;

use crate::app::simulation::{Kind, MAX_SEATS, Mark, Phase, Row, Scope, Sim, Trail};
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
        Mark::Trying => theme::INFO,
        Mark::Inconclusive => theme::WARN,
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

/// Keep the current selection readable in a narrow dock.
fn choice(ui: &Ui, id: &str, names: &[&str], index: &mut usize) -> bool {
    let room = ui.content_region_avail()[0];
    let width = names
        .iter()
        .map(|s| theme::tab_width(ui, s, None))
        .sum::<f32>()
        + theme::SEGMENT_GAP * (names.len() - 1) as f32;
    if width <= room {
        return theme::segmented(ui, id, names, index);
    }
    let before = *index;
    if let Some(_combo) = theme::combo(ui, id, names[before], room) {
        for (i, name) in names.iter().enumerate() {
            if crate::ui::controls::option_row(ui, name, i == before) {
                *index = i;
            }
        }
    }
    *index != before
}

fn pace(ui: &Ui, id: &str, speed: &mut u8) {
    const RATES: [u8; 3] = [1, 2, 4];
    let mut index = RATES.iter().position(|v| *v == *speed).unwrap_or(0);
    if choice(ui, id, &["1x", "2x", "4x"], &mut index) {
        *speed = RATES[index];
    }
}

fn field(ui: &Ui, label: &str) {
    ui.align_text_to_frame_padding();
    ui.text_disabled(label);
    ui.same_line();
}

fn settings(ui: &Ui, sim: &mut Sim) {
    field(ui, "Test");
    let mut kind = Kind::ALL.iter().position(|k| *k == sim.kind).unwrap_or(0);
    if choice(ui, "sim-kind", &Kind::ALL.map(Kind::label), &mut kind) {
        sim.kind = Kind::ALL[kind];
        sim.refresh_spots();
    }
    field(ui, "Spots");
    let mut scope = Scope::ALL.iter().position(|s| *s == sim.scope).unwrap_or(0);
    if choice(ui, "sim-scope", &Scope::ALL.map(Scope::label), &mut scope) {
        sim.scope = Scope::ALL[scope];
        sim.refresh_spots();
    }
    let wide = ui.content_region_avail()[0] >= 340.0;
    field(ui, "Spartans");
    let mut seats = i64::from(sim.seats);
    if theme::number_i64(
        ui,
        "##sim-seats",
        &mut seats,
        56.0,
        0.1,
        1,
        i64::from(MAX_SEATS),
    ) {
        sim.seats = seats.clamp(1, i64::from(MAX_SEATS)) as u32;
    }
    ui.set_item_tooltip("Each Spartan tests a different spot in parallel");
    if sim.kind == Kind::Chain {
        if wide {
            ui.same_line();
        }
        field(ui, "Chain length");
        let mut chain = i64::from(sim.chain);
        let max = i64::from(VERIFY_MAX_CHAIN);
        if theme::number_i64(ui, "##sim-chain", &mut chain, 56.0, 0.1, 2, max) {
            sim.chain = chain.clamp(2, max) as u32;
        }
    } else if wide {
        ui.same_line();
    }
    field(ui, "Launch pace");
    pace(ui, "sim-pace", &mut sim.speed);
    ui.set_item_tooltip(
        "Set launch speed · Physics runs at 30 steps per simulated second",
    );
}

/// The overflow counts every spot after page one, including the current page.
fn page_count(extra: usize, capacity: usize) -> usize {
    1 + extra.div_ceil(capacity)
}

fn batch(ui: &Ui, sim: &mut Sim, session: &Session) -> usize {
    if sim.scope != Scope::Selected {
        field(ui, "Spots per page");
        let mut size = sim.capacity() as i64;
        if theme::number_i64(
            ui,
            "##sim-count",
            &mut size,
            66.0,
            1.0,
            1,
            sim.kind.most() as i64,
        ) {
            sim.page_size = Some(size as usize);
            sim.refresh_spots();
        }
        ui.same_line();
        if theme::button(ui, "Max##sim-all", ButtonKind::Secondary) {
            sim.page_size = None;
            sim.refresh_spots();
        }
        ui.set_item_tooltip("Fit as many spots as possible within 32,768 trials");
    }
    // Live verdicts change the unproven set. Keep the running page intact.
    let (mut n, extra) = if sim.phase.active() {
        (sim.targets.len(), sim.left_out)
    } else if let Some(nav) = session.bot_nav() {
        let selected = match session.selected_nav() {
            Some(scenario_edit::nav_view::NavPick::Spot(i)) => Some(i),
            _ => None,
        };
        let total = sim.candidates(nav, selected).len();
        let capacity = sim.capacity();
        sim.page = sim.page.min(total.saturating_sub(1) / capacity);
        (
            (total - sim.page * capacity).min(capacity),
            total.saturating_sub(capacity),
        )
    } else {
        ui.text_disabled("Loading spots...");
        return 0;
    };
    if n == 0 {
        sim.page = 0;
        ui.text_disabled(match sim.scope {
            Scope::Selected => "Select a matching spot in the World.",
            Scope::Unproven => "No unproven spots for this test.",
            Scope::All => "No spots for this test.",
        });
        return 0;
    }
    let capacity = sim.capacity();
    let pages = page_count(extra, capacity);
    sim.page = sim.page.min(pages - 1);
    if pages > 1 {
        let label = format!("Page {} of {pages}", sim.page + 1);
        let room = ui.content_region_avail()[0];
        if let Some(_menu) = theme::combo(ui, "##sim-page", &label, room.min(164.0)) {
            for i in 0..pages {
                let start = i * capacity;
                let end = (start + capacity).min(capacity + extra);
                let name = format!("Page {}  ·  {}–{end}", i + 1, start + 1);
                if crate::ui::controls::option_row(ui, name, i == sim.page) {
                    sim.page = i;
                    n = end - start;
                }
                if i == sim.page {
                    ui.set_item_default_focus();
                }
            }
        }
        if sim.scope == Scope::Unproven {
            if room >= 326.0 {
                ui.same_line();
            }
            if theme::button(ui, "Refresh spots##sim-refresh", ButtonKind::Secondary) {
                sim.refresh_spots();
                n = session
                    .bot_nav()
                    .map_or(0, |nav| sim.candidates(nav, None).len().min(capacity));
            }
            ui.set_item_tooltip("Try only spots that have yet to be proven");
        } else if room >= 360.0 {
            ui.same_line();
        }
    }
    let spots = if n == 1 { "spot" } else { "spots" };
    ui.align_text_to_frame_padding();
    ui.text_disabled(format!(
        "{n} {spots}  ·  {} trials  ·  30 Hz",
        n * sim.kind.per_spot()
    ));
    n
}

pub fn section(ui: &Ui, sim: &mut Sim, session: &Session, clicks: &mut Vec<SimClick>) {
    theme::group_header(ui, "Superbounce simulation");
    let busy = sim.busy();
    let count = {
        let _off = theme::off_if(ui, busy, "Wait for the run to finish");
        settings(ui, sim);
        batch(ui, sim, session)
    };
    if sim.phase.active() {
        if theme::button(ui, "Stop##sim-stop", ButtonKind::Danger) {
            clicks.push(SimClick::Stop);
        }
        ui.set_item_tooltip("Stop and release the Spartans without saving");
    } else {
        let _off = theme::off(
            ui,
            if busy {
                Some("Wait for the run to finish")
            } else if count == 0 {
                Some("No spots on this page to run")
            } else {
                None
            },
        );
        if theme::button(ui, "Run##sim-run", ButtonKind::Primary) {
            clicks.push(SimClick::Run);
        }
        ui.set_item_tooltip(
            "Run Superbounce on this page and replace the displayed results",
        );
    }
    if sim.phase == Phase::Done {
        ui.same_line();
        let _off = theme::off(
            ui,
            if busy {
                Some("Wait for the run to finish")
            } else if !sim.can_save() {
                Some("Nothing to save: no run has finished with results")
            } else {
                None
            },
        );
        let label = if sim.saved.is_some() {
            "Saved"
        } else if busy {
            "Saving..."
        } else {
            "Save"
        };
        if theme::button(ui, &format!("{label}##sim-save"), ButtonKind::Secondary) {
            clicks.push(SimClick::Save);
        }
        ui.set_item_tooltip("Save this run's proven and failed spots to the bots' data");
    }
    if sim.phase != Phase::Idle {
        let colour = match sim.phase {
            Phase::Failed => theme::ERROR,
            Phase::Done if sim.saved.is_some() => theme::OK,
            _ => theme::TEXT,
        };
        status_line(ui, colour, sim.phase == Phase::Failed, &sim.status);
        if sim.phase == Phase::Failed {
            failure_section(ui, sim.run_kind, &sim.trail);
        }
    }
    if sim.phase.active() && sim.total > 0 {
        ui.progress_bar((sim.done as f32 / sim.total as f32).min(1.0))
            .size([ui.content_region_avail()[0].max(1.0), 5.0])
            .overlay_text("")
            .build();
    }
    if !sim.spartans.is_empty()
        && theme::fold_count(ui, "Spartans##sim-spartans", sim.spartans.len(), false)
    {
        for s in &sim.spartans {
            let at = s.spot.map_or(String::new(), |i| format!(" on spot {i}"));
            let phase = s.phase.as_deref().unwrap_or("waiting");
            ui.text_disabled(format!("{}  ·  {phase}{at}  ·  {} done", s.name, s.done));
        }
    }
    replay(ui, sim);
    if !sim.rows.is_empty() {
        table(ui, sim, clicks);
    }
}

/// What is known of where a failed live run was, as labelled rows
/// (docs/apps/studio/playtest.md, "Where a run died"): the kind, the game's
/// job, and the last trial, phase and tick seen, with how far the run got.
/// Trial and phase come from one seat (`Trail::position`). A field the trail
/// does not know is left out.
pub fn failure_details(kind: Kind, trail: &Trail) -> Vec<(&'static str, String)> {
    let mut rows = vec![("Kind", kind.label().to_owned())];
    if let Some(job) = trail.job {
        rows.push(("Job", job.to_string()));
    }
    if let Some(trial) = trail.trial {
        rows.push(("Trial", trial.to_string()));
    }
    if let Some(phase) = trail.phase.as_deref().filter(|p| !p.is_empty()) {
        rows.push(("Phase", phase.to_owned()));
    }
    if let Some(tick) = trail.tick {
        rows.push(("Tick", tick.to_string()));
    }
    if trail.total > 0 {
        rows.push(("Trials", format!("{} of {} done", trail.done, trail.total)));
    }
    if let Some(seen) = trail.seen_s {
        rows.push(("Seen", format!("{seen:.1} s into the run")));
    }
    rows
}

/// A **Failure details** disclosure under a failed run's message.
fn failure_section(ui: &Ui, kind: Kind, trail: &Trail) {
    if theme::fold(ui, "Failure details##sim-failure-details", false) {
        for (label, value) in failure_details(kind, trail) {
            ui.text_disabled(format!("{label}  ·  {value}"));
        }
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
    let _wrap =
        ui.push_text_wrap_pos(ui.cursor_pos()[0] + status_width(ui.content_region_avail()[0]));
    ui.text_colored(colour, text);
}

const HZ: f32 = 30.0;

/// Accumulate fractional ticks even when several frames show the same sample.
fn advance(cursor: &mut f32, playing: &mut bool, speed: u8, dt: f32, last: f32) {
    if *playing {
        *cursor += dt.max(0.0) * HZ * f32::from(speed);
    }
    *cursor = (*cursor).clamp(0.0, last);
    *playing &= *cursor < last;
}

fn scrub(fraction: f32, last: f32) -> f32 {
    (fraction.clamp(0.0, 1.0) * last).round()
}

fn altitude_range(points: &[[f32; 3]]) -> Option<(f32, f32)> {
    let z = points.first()?[2];
    let (low, high) = points
        .iter()
        .fold((z, z), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
    if high == low {
        Some((low - 0.5, high + 0.5))
    } else {
        Some((low, high))
    }
}

/// The same tick indexes both the measured path and its confirmed launches.
fn replay(ui: &Ui, sim: &mut Sim) {
    let Some(flight) = &sim.highlight else {
        return;
    };
    let (cursor, playing, speed) = (&mut sim.cursor, &mut sim.playing, &mut sim.replay_speed);
    let path = &flight.positions;
    let Some((low, high)) = altitude_range(path) else {
        *playing = false;
        *cursor = 0.0;
        return;
    };
    let last = (path.len() - 1) as f32;
    advance(cursor, playing, *speed, ui.io().delta_time(), last);
    // The report uses batch indices. Results can be sorted or missing rows.
    let spot = sim.rows.iter().find(|r| r.stats.spot == flight.spot);
    let source = spot.map_or_else(
        || format!("Trial {}", flight.trial),
        |r| format!("#{}", r.spot),
    );
    ui.text(format!("Altitude  ·  {source}"));
    ui.set_item_tooltip(format!(
        "Trial {} · {} samples at 30 Hz · {}",
        flight.trial,
        path.len(),
        flight.stop.replace('_', " ")
    ));
    if !flight.launches.is_empty() {
        ui.same_line();
        ui.text_colored(theme::OK, "Launch");
        if flight.launches.iter().any(|l| l.monster) {
            ui.same_line();
            ui.text_colored(theme::WARN, "Monster");
        }
    }

    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0].max(1.0);
    let height = 5.0 * ui.text_line_height();
    let labels = [format!("{high:.1}"), format!("{low:.1}")];
    let gutter = labels
        .iter()
        .map(|s| ui.calc_text_size(s)[0])
        .fold(0.0, f32::max)
        + 12.0;
    let left = x + gutter.min(width * 0.4);
    let span = (x + width - left - 7.0).max(1.0);
    let top = y + 8.0;
    let bottom = y + height - 8.0;
    let point = |i: usize| {
        let u = i as f32 / last.max(1.0);
        let v = (path[i][2] - low) / (high - low);
        [left + span * u, bottom - v * (bottom - top)]
    };
    ui.invisible_button("##sim-altitude", [width, height]);
    let under = scrub((ui.io().mouse_pos()[0] - left) / span, last);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        *playing = false;
        *cursor = under;
    }
    let tick = cursor.floor() as usize;
    if ui.is_item_visible() {
        let dl = ui.get_window_draw_list();
        let end = [x + width, y + height];
        let _clip = dl.push_clip_rect([x, y], end, true);
        dl.add_rect([x, y], end, theme::INPUT).filled(true).build();
        for (label, at) in labels.iter().zip([top, bottom]) {
            dl.add_text(
                [x + 4.0, at - ui.text_line_height() * 0.5],
                theme::DIM,
                label,
            );
            dl.add_line([left, at], [left + span, at], theme::RULE)
                .build();
        }
        for i in 1..path.len() {
            let colour = if i <= tick { theme::ACCENT } else { theme::DIM };
            dl.add_line(point(i - 1), point(i), colour)
                .thickness(1.6)
                .build();
        }
        for launch in &flight.launches {
            let i = launch.tick as usize;
            if i >= path.len() {
                continue;
            }
            let c = if launch.monster {
                theme::WARN
            } else {
                theme::OK
            };
            let at = point(i);
            dl.add_line([at[0], top], [at[0], bottom], theme::faded(c, 0.55))
                .build();
            dl.add_circle(at, 4.0, c).filled(true).build();
        }
        let now = point(tick);
        dl.add_line([now[0], top], [now[0], bottom], theme::TEXT)
            .build();
        dl.add_circle(now, 5.0, theme::TEXT).thickness(1.5).build();
    }
    if ui.is_item_hovered() {
        let mut tip = format!(
            "Tick {}  ·  {:.2} s  ·  Z {:.2}",
            under as usize,
            under / HZ,
            path[under as usize][2]
        );
        for launch in &flight.launches {
            if launch.tick == under as u32 {
                let kind = if launch.monster { "Monster" } else { "Launch" };
                let _ = write!(tip, "\n{kind}  ·  {:.2} units/s", launch.speed);
            }
        }
        tip.push_str("\nDrag to scrub");
        ui.tooltip_text(tip);
    }
    let room = ui.content_region_avail()[0];
    {
        let _off = theme::off_if(ui, last == 0.0, "Nothing recorded to replay");
        let label = if *playing {
            "Pause"
        } else if *cursor >= last || *cursor == 0.0 {
            "Replay"
        } else {
            "Resume"
        };
        if theme::button(ui, &format!("{label}###sim-play"), ButtonKind::Secondary) {
            if *cursor >= last {
                *cursor = 0.0;
            }
            *playing = !*playing;
        }
    }
    ui.same_line();
    pace(ui, "sim-replay-speed", speed);
    if room > 390.0 {
        ui.same_line();
    }
    ui.align_text_to_frame_padding();
    ui.text_disabled(format!(
        "{:.2} / {:.2} s  ·  Z {:.2}",
        tick as f32 / HZ,
        last / HZ,
        path[tick][2]
    ));
}

fn row_tip(r: &Row) -> String {
    let mut tip = format!("Spot {}  ·  {}\n{}", r.spot, spot_label(r), r.mark.label());
    if !r.best.is_empty() {
        let _ = write!(tip, "  ·  {}", r.best);
    }
    for (heading, counts) in [("Misses", &r.stats.why), ("Stops", &r.stats.stops)] {
        if !counts.is_empty() {
            let _ = write!(tip, "\n{heading}");
            for (reason, n) in counts {
                let _ = write!(tip, "\n  {n}  {}", reason.replace('_', " "));
            }
        }
    }
    tip.push_str("\nClick to frame in the World");
    tip
}

fn table(ui: &Ui, sim: &Sim, clicks: &mut Vec<SimClick>) {
    let crouch = sim.run_kind == Kind::Crouch;
    let title = match sim.run_kind {
        Kind::Chain => format!("Chain  ·  Goal {} launches", sim.goal),
        kind => kind.label().to_owned(),
    };
    let count = sim.rows.len();
    let noun = if count == 1 { "spot" } else { "spots" };
    ui.text(format!("{title}  ·  {count} {noun}"));
    if !crouch {
        super::states::help(ui, "simulation-results", "Proven means at least one start succeeded. Chains count trials with two or more launches.\nLongest is the most launches in one trial. Peak is launch speed in units/s.");
    }

    if !crouch {
        let stats = || sim.rows.iter().map(|r| &r.stats);
        let starts: u32 = stats().map(|s| s.ok).sum();
        let monsters: usize = stats().map(|s| s.monsters).sum();
        let mut summary = format!("{starts} starts");
        if sim.run_kind == Kind::Chain {
            let complete: u32 = stats().filter_map(|s| s.stops.get("complete")).sum();
            let _ = write!(summary, "  ·  {complete} reached x{}", sim.goal);
        }
        let _ = write!(summary, "  ·  {monsters} Monsters");
        if let Some(peak) = stats().filter_map(|s| s.peak).max_by(f32::total_cmp) {
            let _ = write!(summary, "  ·  {peak:.1} units/s peak");
        }
        ui.text_wrapped(summary);
    }

    // Freeze spot IDs and headers so a narrow dock can scroll both axes.
    let mut flags = theme::table_flags();
    flags.flags |= TableFlags::SCROLL_X | TableFlags::SCROLL_Y;
    let common = [
        ("Spot", "#00000"),
        ("Result", "waiting"),
        ("Tries", "00 of 00"),
        ("Starts", "00"),
    ];
    let drops = [
        ("Chains", "00"),
        ("Longest", "00"),
        ("Monsters", "000"),
        ("Peak", "000.0"),
    ];
    let extra: &[(&str, &str)] = if crouch {
        &[("Best", "primed 000.0 out")]
    } else {
        &drops
    };
    let columns = common.iter().chain(extra).map(|&(name, sample)| {
        (
            name,
            ui.calc_text_size(name)[0].max(ui.calc_text_size(sample)[0]),
        )
    });
    let style = ui.clone_style();
    let min_width = columns
        .clone()
        .map(|(_, w)| w + 2.0 * style.cell_padding()[0])
        .sum::<f32>();
    let width = ui.content_region_avail()[0];
    let mut height = super::outliner::table_height(ui, sim.rows.len().min(8));
    if width < min_width + style.scrollbar_size() {
        height += style.scrollbar_size();
    }
    let id = if crouch {
        "##sim-crouch"
    } else {
        "##sim-results"
    };
    let Some(_table) = ui.begin_table_with_sizing(
        id,
        common.len() + extra.len(),
        flags,
        [0.0, height],
        min_width.max(width - style.scrollbar_size()),
    ) else {
        return;
    };
    for (name, w) in columns {
        ui.table_setup_column(
            name,
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(w)),
        );
    }
    ui.table_setup_scroll_freeze(1, 1);
    theme::table_head(ui, if crouch { &[2, 3] } else { &[2, 3, 4, 5, 6, 7] });
    for r in &sim.rows {
        ui.table_next_row();
        ui.table_next_column();
        if ui
            .selectable_config(format!("#{}##sim-row-{}", r.spot, r.spot))
            .span_all_columns(true)
            .build()
        {
            clicks.push(SimClick::Frame(r.spot));
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(row_tip(r));
        }
        ui.table_next_column();
        ui.text_colored(mark_colour(r.mark), r.mark.label());
        ui.table_next_column();
        theme::cell_right(ui, &tries_text(r));
        ui.table_next_column();
        theme::cell_right(ui, &r.stats.ok.to_string());
        if crouch {
            ui.table_next_column();
            ui.text_disabled(&r.best);
        } else {
            let s = &r.stats;
            let reached = sim.run_kind == Kind::Chain && s.best_chain >= sim.goal as usize;
            for (n, hit) in [
                (s.chains, false),
                (s.best_chain, reached),
                (s.monsters, s.monsters > 0),
            ] {
                ui.table_next_column();
                theme::cell_right_coloured(
                    ui,
                    &n.to_string(),
                    if hit { theme::OK } else { theme::TEXT },
                );
            }
            ui.table_next_column();
            theme::cell_right(
                ui,
                &r.stats
                    .peak
                    .map_or_else(|| "—".into(), |v| format!("{v:.1}")),
            );
        }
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
            stats: Default::default(),
        }
    }

    /// The table names a spot by its place and its tries as done of planned.
    #[test]
    fn a_row_reads_its_place_and_its_tries() {
        assert_eq!(spot_label(&row()), "(1.0, -2.3, 0.5)");
        assert_eq!(tries_text(&row()), "4 of 15");
    }

    /// A failed live run names its kind, job, trial, phase and tick, how
    /// many trials were done and when it was last seen.
    #[test]
    fn a_failed_live_run_shows_its_whole_trail() {
        let trail = Trail {
            job: Some(7),
            trial: Some(9),
            tick: Some(210),
            phase: Some("fall".into()),
            done: 30,
            total: 60,
            outcome: "failed: the game was lost".into(),
            seen_s: Some(42.26),
        };
        assert_eq!(
            failure_details(Kind::Chain, &trail),
            [
                ("Kind", "Chains".to_owned()),
                ("Job", "7".to_owned()),
                ("Trial", "9".to_owned()),
                ("Phase", "fall".to_owned()),
                ("Tick", "210".to_owned()),
                ("Trials", "30 of 60 done".to_owned()),
                ("Seen", "42.3 s into the run".to_owned()),
            ]
        );
    }

    /// A trail that never heard from the game shows only what is known.
    #[test]
    fn unknown_trail_fields_are_omitted() {
        let trail = Trail {
            trial: Some(0),
            phase: Some(String::new()),
            outcome: "failed: no reply".into(),
            ..Trail::default()
        };
        assert_eq!(
            failure_details(Kind::Crouch, &trail),
            [("Kind", "Crouch".to_owned()), ("Trial", "0".to_owned())]
        );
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
        let all = [
            Mark::Waiting,
            Mark::Trying,
            Mark::Proven,
            Mark::Failed,
            Mark::Inconclusive,
        ]
        .map(mark_colour);
        for (i, a) in all.iter().enumerate() {
            assert!(all.iter().skip(i + 1).all(|b| a != b));
        }
    }

    #[test]
    fn overflow_counts_every_spot_beyond_the_first_page() {
        for kind in Kind::ALL {
            let cap = kind.most();
            assert_eq!(page_count(0, cap), 1);
            assert_eq!(page_count(1, cap), 2);
            assert_eq!(page_count(cap, cap), 2);
            assert_eq!(page_count(cap + 1, cap), 3);
        }
    }

    #[test]
    fn replay_keeps_fractional_ticks_and_stops_at_the_last_sample() {
        let (mut cursor, mut playing) = (0.0, true);
        for (rate, expected) in [(1, 0.5), (2, 1.5), (4, 3.5)] {
            advance(&mut cursor, &mut playing, rate, 1.0 / 60.0, 30.0);
            assert_eq!(cursor, expected);
        }
        playing = false;
        advance(&mut cursor, &mut playing, 4, 1.0, 30.0);
        assert_eq!(cursor, 3.5);
        playing = true;
        advance(&mut cursor, &mut playing, 1, 1.0, 30.0);
        assert_eq!(cursor, 30.0);
        assert!(!playing);
        advance(&mut cursor, &mut playing, 1, 0.0, 0.0);
        assert_eq!(cursor, 0.0);
    }

    #[test]
    fn scrubbing_snaps_to_real_samples_even_outside_the_plot() {
        assert_eq!(scrub(-0.2, 9.0), 0.0);
        assert_eq!(scrub(0.5, 9.0), 5.0);
        assert_eq!(scrub(1.2, 9.0), 9.0);
        assert_eq!(scrub(0.7, 0.0), 0.0);
    }

    #[test]
    fn altitude_uses_measured_z_and_centres_a_flat_flight() {
        assert_eq!(altitude_range(&[]), None);
        assert_eq!(altitude_range(&[[12.0, 0.0, 3.0]]), Some((2.5, 3.5)));
        let path = [[0.0, 12.0, 4.0], [13.0, 0.0, -2.0], [8.0, 0.0, 1.0]];
        assert_eq!(altitude_range(&path), Some((-2.0, 4.0)));
    }

    #[test]
    fn tooltip_separates_misses_from_chain_stops() {
        let mut r = row();
        r.stats.why.insert("no_bounce".into(), 2);
        r.stats.stops.insert("grounded".into(), 1);
        let tip = row_tip(&r);
        assert!(tip.contains("Misses\n  2  no bounce"));
        assert!(tip.contains("Stops\n  1  grounded"));
    }
}
