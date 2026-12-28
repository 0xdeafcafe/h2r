//! The Superbounce view: the spots of the open level tried one by one in a
//! game of their own, each by a Spartan that was told where to stand. What
//! each spot came to, the best flight against time, and Save, which writes
//! what was proven where the bots read it (docs/apps/studio/playtest.md,
//! "The superbounce simulation").

use agent_proto::superbounce::{VERIFY_MAX_CHAIN, VerifyFlight};
use dear_imgui_rs::{Key, Ui};
use scenario_edit::nav_view::NavPick;

use super::setup::{choice, whole};
use crate::app::App;
use crate::app::frame::plural;
use crate::app::simulation::{HZ, Kind, MAX_SEATS, Phase, Row as Spot, Scope, Sim, failure_details, reasons, spot_label, tries_text};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, column_wide};
use crate::ui::kit::plot::{Plot, Point};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::bar;
use crate::ui::screens::model::free;
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

const RATES: [(u8, &str); 3] = [(1, "1x"), (2, "2x"), (4, "4x")];

fn rate(speed: u8) -> usize {
    RATES.iter().position(|(r, _)| *r == speed).unwrap_or(0)
}

/// Runs what is set up. Why not, when it cannot.
pub(super) fn run(app: &mut App) -> Option<String> {
    let offer = app.sim.offer(&app.session);
    if let Some(why) = app.sim.run_off(&offer) {
        return Some(why.to_owned());
    }
    app.sim_run().err()
}

fn stop_off(sim: &Sim) -> Option<&'static str> {
    (!sim.phase.active()).then_some("No spot is being tried")
}

pub(super) fn stop(app: &mut App) -> Option<String> {
    let off = stop_off(&app.sim);
    if off.is_none() {
        app.sim_cancel();
    }
    off.map(str::to_owned)
}

pub(super) fn save(app: &mut App) -> Option<String> {
    let off = app.sim.save_off();
    if off.is_none() {
        app.sim_save();
    }
    off.map(str::to_owned)
}

/// The view's tools.
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let offer = cx.app.sim.offer(&cx.app.session);
    let sim = &cx.app.sim;
    let does = "Starts a game, or takes the one Studio started, and has its Spartans try the spots";
    let go = Tool::new("sim-run", Icon::Play, "Run", does).key(Bound::Own("P")).off(sim.run_off(&offer)).show(ui);
    bar::next(ui);
    let end = Tool::new("sim-stop", Icon::Stop, "Stop", "Lets the Spartans go. Nothing is saved").key(Bound::Own("X")).off(stop_off(sim)).show(ui);
    bar::gap(ui);
    let does = "Writes the spots proven and failed where the bots read them";
    let keep = Tool::new("sim-save", Icon::Save, "Save", does).key(Bound::Own("K")).off(sim.save_off()).show(ui);
    let refused = if go {
        run(cx.app)
    } else if end {
        stop(cx.app)
    } else if keep {
        save(cx.app)
    } else {
        None
    };
    if let Some(why) = refused {
        cx.app.error(why);
    }
}

/// What the next run tries, and how.
pub(super) fn setup(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let app = &mut *cx.app;
    let sim = &mut app.sim;
    let session = &app.session;
    Area::here(ui, cx.room).scroll(ui, "##sim-setup", |column| column.put(|width| {
        let wide = width >= size::RIGHT.1[1];
        let at = |kind: Kind| Kind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let tip = Tip::new("Test", "Drops lands once, Chains again and again, Monster aims for the medal, Crouch walks in");
        if let Some(n) = choice(ui, wide, "sim-kind", tip, &Kind::ALL.map(Kind::label), at(sim.kind), 0, "") {
            sim.kind = Kind::ALL[n];
            sim.refresh_spots();
        }
        let at = |scope: Scope| Scope::ALL.iter().position(|s| *s == scope).unwrap_or(0);
        let tip = Tip::new("Spots", "Which of the spots the bots know. The selected one is picked in the World");
        if let Some(n) = choice(ui, wide, "sim-scope", tip, &Scope::ALL.map(Scope::label), at(sim.scope), 0, "") {
            sim.scope = Scope::ALL[n];
            sim.refresh_spots();
        }
        if sim.kind == Kind::Chain {
            let tip = Tip::new("Chain length", "How many launches in a row make a whole chain, from 2");
            whole(ui, wide, "sim-chain", tip, &mut sim.chain, 3, VERIFY_MAX_CHAIN);
            sim.chain = sim.chain.max(2);
        }
        let tip = Tip::new("Spartans", "How many try at once, each at a spot of its own");
        whole(ui, wide, "sim-seats", tip, &mut sim.seats, MAX_SEATS, MAX_SEATS);
        let tip = Tip::new("Launch pace", "How fast the game goes. Its physics keeps 30 steps to a second of its own time");
        if let Some(n) = choice(ui, wide, "sim-pace", tip, &RATES.map(|(_, w)| w), rate(sim.speed), 0, "") {
            sim.speed = RATES[n].0;
        }
        if sim.scope != Scope::Selected {
            let most = sim.kind.most() as u32;
            let mut page = sim.capacity() as u32;
            let tip = Tip::new("Spots at a time", "How many one run tries. The rest wait on the next pages");
            whole(ui, wide, "sim-count", tip, &mut page, most, most);
            if page as usize != sim.capacity() {
                sim.page_size = (page != most).then_some(page as usize);
                sim.refresh_spots();
            }
        }
        let offer = sim.offer(session);
        if offer.pages > 1 && !sim.phase.active() {
            let mut page = sim.page as u32 + 1;
            whole(ui, wide, "sim-page", Tip::new("Page", "Which of the spots this run tries"), &mut page, 1, offer.pages as u32);
            sim.page = page as usize - 1;
        }
        let words = match offer.none {
            Some(why) => format!("{why}."),
            None => format!(
                "{} of {}, {}.",
                offer.spots,
                plural(offer.total, "spot", "spots"),
                plural(offer.spots * sim.kind.per_spot(), "try", "tries")
            ),
        };
        words_in(ui, &words);
        // The pages keep their order while earlier ones are proven.
        if sim.scope == Scope::Unproven && offer.pages > 1 && !sim.phase.active() {
            let refresh = column_wide(ui, width, |column| {
                column.inset(Pad::sides(space::EDGE, space::GROUP), |inset| inset.put(|width| {
                    let does = "Counts the spots again, without those proven since";
                    let button = Button::new("sim-refresh", "Leave out those now proven", does).icon(Icon::Repeat);
                    button.width(button.natural(ui).min(width)).show(ui)
                }))
            });
            if refresh {
                sim.refresh_spots();
            }
        }
    }));
}

/// The Spartans of the run and what each is at.
pub(super) fn spartans(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let sim = &cx.app.sim;
    if sim.spartans.is_empty() {
        feedback::empty(ui, "sim-no-spartans", Icon::Players, "No Spartan is trying a spot", "They are listed here while a run goes on", None, cx.room);
        return;
    }
    Area::here(ui, cx.room).scroll(ui, "##sim-spartans", |column| {
        for (n, s) in sim.spartans.iter().enumerate() {
            let at = s.spot.map_or_else(String::new, |i| format!("spot {i}"));
            let phase = s.phase.as_deref().unwrap_or("waiting").replace('_', " ");
            column.put(|_| Row::new(&format!("sim-spartan-{n}"), &s.name).list().icon(Icon::Bot).of(&at).note(&format!("{phase}, {} done", s.done)).show(ui));
        }
    });
}

fn level(sim: &Sim) -> Level {
    match sim.phase {
        Phase::Failed => Level::Error,
        Phase::Done => Level::Done,
        _ => Level::Info,
    }
}

/// The document: how the run stands, the flight and the spots.
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if cx.app.sim.phase == Phase::Idle && cx.app.sim.rows.is_empty() {
        let hint = "Pick the test and the spots in Setup, then Run. It starts a game of its own";
        feedback::empty(ui, "sim-none", Icon::Target, "No spot has been tried", hint, None, cx.room);
        return;
    }
    let area = Area::here(ui, cx.room);
    let pane = area.rows(&[Len::Part { share: 0.4, least: size::SCREEN_THUMB[1], most: size::EMPTY_WIDTH }], 0.0)[0];
    let nav = cx.app.session.selected_nav();
    let focused = cx.focused;
    let sim = &mut cx.app.sim;
    let mut page = Dock::new(ui, area);
    let inset = Pad::sides(space::EDGE, space::GROUP);
    let status_width = area.pad(inset).pad(Pad { left: size::ICON + space::ICON, ..Pad::default() }).width();
    let status = crate::plain::shown(&sim.status);
    let status_height = size::row().max(ui.calc_text_size_with_opts(&status, false, status_width.max(1.0))[1]);
    page.top(status_height + 2.0 * space::GROUP, |area| {
        area.pad(inset).draw(ui, |area| feedback::explain(ui, level(sim), &sim.status, area.width()));
    });
    if sim.phase.active() && sim.total > 0 {
        page.gap(space::GROUP).top(space::GROUP, |area| feedback::progress(ui, area.width(), Some(sim.done as f32 / sim.total as f32)));
        page.gap(0.0);
    }
    if sim.phase == Phase::Failed {
        for (what, value) in failure_details(sim.run_kind, &sim.trail) {
            page.top(size::row(), |area| Row::new(&format!("sim-failed-{what}"), what).list().note(&value).show_width(ui, area.width()));
        }
    }
    if sim.highlight.as_ref().is_some_and(|flight| !flight.positions.is_empty()) {
        page.top(size::PANE_TOOLS + pane.height(), |area| flight(ui, sim, area, focused));
    }
    if sim.rows.is_empty() {
        return;
    }
    let picked = match nav {
        Some(NavPick::Spot(i)) => sim.rows.iter().find(|r| r.spot == i),
        _ => None,
    };
    let words = spot_summary(sim, picked);
    page.top(size::row() + 2.0 * space::GROUP, |area| {
        area.pad(inset).draw(ui, |line| feedback::message(ui, Level::Info, &words, line.width()));
    });
    if let Some(spot) = page.fill(|area| table(ui, sim, picked.map(|r| r.spot), focused, area)).flatten() {
        cx.app.sim_frame(spot);
    }
}

fn spot_summary(sim: &Sim, picked: Option<&Spot>) -> String {
    match picked {
        Some(spot) => {
            let mut words = format!("Spot {} at {}", spot.spot, spot_label(spot));
            for (what, why) in reasons(spot) {
                words += &format!(". {what}: {why}");
            }
            words
        }
        None => sim.totals(),
    }
}

/// What the point `n` of a flight says.
fn point_words(flight: &VerifyFlight, n: usize) -> String {
    let Some(p) = flight.positions.get(n) else { return String::new() };
    let mut said = format!("{:.2} s, height {:.2}", n as f32 / HZ, p[2]);
    for l in flight.launches.iter().filter(|l| l.tick as usize == n) {
        said += &format!(", {} at {:.1} units a second", if l.monster { "a Monster" } else { "launched" }, l.speed);
    }
    said
}

/// The best flight, its height against time. The picture stands where the
/// line across it does.
fn flight(ui: &Ui, sim: &mut Sim, area: Area, focused: bool) {
    let Some(flight) = &sim.highlight else { return };
    let Some(last) = flight.positions.len().checked_sub(1) else { return };
    let spot = sim.rows.iter().find(|r| r.stats.spot == flight.spot).map(|r| format!("Spot {}, ", r.spot)).unwrap_or_default();
    let title = format!("{spot}try {}: {}", flight.trial, flight.stop.replace('_', " "));
    let clock = format!("{:.2} of {:.2} s", sim.cursor / HZ, last as f32 / HZ);
    let mut play = focused && free(ui) && ui.is_key_pressed_with_repeat(Key::Space, false);
    let mut dock = Dock::new(ui, area);
    let speed = size::VALUE_ROW_INLINE;
    dock.top(size::PANE_TOOLS, |area| bar::pane_tools(ui, area.width(), ui.calc_text_size(&clock)[0].ceil() + speed + space::EDGE, |end| match end {
        bar::End::Left => {
            let (icon, name, does) = if sim.playing { (Icon::Pause, "Pause", "Holds the flight where it is") } else { (Icon::Play, "Play the flight", "Flies it again, here and in the World") };
            play |= Tool::new("sim-play", icon, name, does).key(Bound::Own("Space")).off((last == 0).then_some("Nothing was recorded")).show(ui);
            bar::gap(ui);
            bar::said(ui, &title);
        }
        bar::End::Right => {
            let on = rate(sim.replay_speed);
            let tip = Tip::new("Speed", "How fast the flight goes by");
            if let Some(n) = Combo::new("sim-replay-speed", tip, RATES[on].1, speed).bar().choose(ui, &RATES.map(|(_, w)| w), on) {
                sim.replay_speed = RATES[n].0;
            }
            bar::next(ui);
            bar::said(ui, &clock);
        }
    }));
    let launched = |n: usize| flight.launches.iter().any(|l| l.tick as usize == n);
    let points: Vec<Point> = flight.positions.iter().enumerate().map(|(n, p)| Point { x: n as f32, y: p[2], within: None, marked: launched(n) }).collect();
    let ends = ["0 s".to_owned(), format!("{:.1} s", last as f32 / HZ)];
    let plot = Plot {
        id: "sim-flight",
        name: "Height",
        does: "How high it was as it flew. A dot is where the floor launched it",
        points: &points,
        others: &[],
        level: None,
        ends: None,
        value: &|v| format!("{v:.1}"),
        said: &|n| point_words(flight, n),
        feet: [&ends[0], &ends[1]],
    };
    let to = dock.fill(|area| plot.show(ui, area.size(), Some((sim.cursor as usize).min(last))).picked).flatten();
    if let Some(n) = to {
        (sim.playing, sim.cursor) = (false, n as f32);
    } else if play && last > 0 {
        if sim.cursor >= last as f32 {
            sim.cursor = 0.0;
        }
        sim.playing = !sim.playing;
    }
}

fn cells(sim: &Sim, r: &Spot) -> Vec<String> {
    let s = &r.stats;
    let mut cells = vec![format!("#{}", r.spot), r.mark.label().to_owned(), tries_text(r), s.ok.to_string()];
    if sim.run_kind == Kind::Crouch {
        cells.push(r.best.clone());
    } else {
        cells.extend([s.chains.to_string(), s.best_chain.to_string(), s.monsters.to_string(), s.peak.map_or_else(String::new, |v| format!("{v:.1}"))]);
    }
    cells
}

/// The spots tried. The one pressed, to look at.
fn table(ui: &Ui, sim: &Sim, picked: Option<usize>, focused: bool, area: Area) -> Option<usize> {
    let of = |title, width| row::Column { title, width, right: width > 0.0 && title != "Spot" && title != "Result" };
    let count = size::VALUE_ROW_NUMBER;
    let mut columns = vec![of("Spot", count), of("Result", size::COMBO_MIN), of("Tries", size::FACT_LABEL[0]), of("Landed", count)];
    if sim.run_kind == Kind::Crouch {
        columns.push(of("Best", 0.0));
    } else {
        columns.extend([of("Chains", count), of("Longest", count), of("Monsters", size::FACT_LABEL[0]), row::Column { title: "Fastest", width: 0.0, right: true }]);
    }
    let mut table = Dock::new(ui, area);
    table.top(size::BAND, |_| row::table_head(ui, "sim-spots", &columns, None));
    let mut to = None;
    table.rest().scroll(ui, "##sim-spots", |column| column.put(|_| {
        for r in &sim.rows {
            let words = cells(sim, r);
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            if row::table_row(ui, &format!("sim-spot-{}", r.spot), &columns, &words, picked == Some(r.spot), focused, None).clicked {
                to = Some(r.spot);
            }
        }
    }));
    to
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::superbounce::VerifyLaunch;

    #[test]
    fn a_point_of_a_flight_says_when_how_high_and_what_launched_it() {
        let flight = VerifyFlight {
            trial: 4,
            spot: 0,
            positions: vec![[0.0, 0.0, 1.0], [0.0, 0.0, 2.5]],
            launches: vec![VerifyLaunch { tick: 1, at: [0.0; 3], speed: 12.34, monster: true }],
            stop: "complete".into(),
        };
        assert_eq!(point_words(&flight, 0), "0.00 s, height 1.00");
        assert_eq!(point_words(&flight, 1), "0.03 s, height 2.50, a Monster at 12.3 units a second");
        assert_eq!(point_words(&flight, 9), "");
    }
}
