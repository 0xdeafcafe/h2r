//! What the values of an area come to: how high and how long a jump is,
//! what a fall does, how the shield fills again, and how the four
//! difficulties stand beside each other. All of it is worked out from the
//! values (`game_values::motion`), and none of it measured in a game.

use game_values::areas::{Body, FIRST, Home};
use game_values::difficulty::{self, FOUR};
use game_values::motion::{air_time, drop_of, jump_curve, jump_height};

use crate::app::App;
use crate::ui::kit::feedback;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::small_graph::{Bar, Bars, Graph, Line, head};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::screens::parts::words_in;
use crate::ui::screens::world::land::level as level_name;
use crate::ui::shell::Cx;

const TALL: f32 = 96.0;
const BARS: f32 = 132.0;

/// Whether the area in front has anything here.
pub(in crate::ui::screens::tag) fn has(app: &App) -> bool {
    let page = app.globals_area();
    page.id == FIRST || page.body == Body::Difficulty
}

pub(in crate::ui::screens::tag) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let page = cx.app.globals_area();
    Area::here(ui, cx.room).scroll(ui, "##globals-comes-to", |body| {
        body.inset(Pad::all(space::WORD), |body| {
            body.put(|width| {
                if page.body == Body::Difficulty {
                    four(cx, width);
                } else {
                    jump(cx, width);
                    fall(cx, width);
                    refill(cx, width);
                }
            });
        });
    });
}

fn jump(cx: &Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let Some(speed) = cx.app.globals_jump() else { return };
    let (high, long) = (jump_height(speed), air_time(speed));
    head(ui, width, "Jump", &format!("{high:.2} units high, {long:.1} s in the air"));
    let points = jump_curve(speed);
    let tip = Tip::new("Jump", "How high a player is, by the seconds since the jump. Worked out from the speed and the game's own pull");
    let lines = [Line { points: &points, ink: t::LINK, dashed: false, name: None }];
    Graph { id: "globals-jump", tip, lines: &lines, reach: [long * 1.06, high * 1.12], unit: "s" }.show(ui, [width, TALL]);
    ui.dummy([width, space::ICON]);
}

fn fall(cx: &Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let Some(falls) = cx.app.globals_falls() else { return };
    head(ui, width, "Fall", "damage by the drop, in units");
    let across = (drop_of(falls.now.kills.max(falls.disc.kills)) * 1.1).max(12.0);
    let all = cx.app.globals_refills().map(|[shield, health]| shield.whole + health.whole);
    let up = falls.now.damage[1].max(falls.disc.damage[1]).max(all.unwrap_or(0.0)) * 1.12;
    let (now, disc) = (falls.now.curve(across), falls.disc.curve(across));
    let mut lines = Vec::new();
    let whole = all.map(|all| (format!("All of the Chief: {all:.0}"), [[0.0, all], [across, all]], all));
    if let Some((words, points, all)) = &whole {
        lines.push(Line { points, ink: t::DIM, dashed: true, name: Some((words.as_str(), [0.0, *all])) });
    }
    if falls.now != falls.disc {
        // Named at its foot, where it leaves the line of what it is.
        lines.push(Line { points: &disc, ink: t::DIM, dashed: true, name: Some(("disc", [drop_of(falls.disc.hurts) * 0.6, up * 0.2])) });
    }
    lines.push(Line { points: &now, ink: t::GOLD, dashed: false, name: None });
    let tip = Tip::new("Fall", "The harm a landing does, by how far down it is. Worked out from the speeds and the game's own pull");
    Graph { id: "globals-fall", tip, lines: &lines, reach: [across, up], unit: "" }.show(ui, [width, TALL]);
    ui.dummy([width, space::ICON]);
}

fn refill(cx: &Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let Some([shield, health]) = cx.app.globals_refills() else { return };
    head(ui, width, "Shield and health", "filling again after the last hit");
    let across = shield.full().max(health.full()) + 2.0;
    let up = shield.whole.max(health.whole) * 1.12;
    let (s, h) = (shield.curve(across), health.curve(across));
    let tip = Tip::new("Shield and health", "How much there is of each, by the seconds since the last hit took all of it");
    let lines = [
        Line { points: &s, ink: t::LINK, dashed: false, name: Some(("Shield", [shield.full(), shield.whole * 0.8])) },
        Line { points: &h, ink: t::OK, dashed: false, name: Some(("Health", [health.waits, health.whole + up * 0.14])) },
    ];
    Graph { id: "globals-refill", tip, lines: &lines, reach: [across, up], unit: "s" }.show(ui, [width, TALL]);
}

/// The difficulty row picked, or the first.
fn four(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let picked = cx.app.globals.row;
    let Some(row) = difficulty::rows().find(|r| Some(r.field) == picked).or_else(|| difficulty::rows().next()) else { return };
    let Some(cells) = cx.app.globals_four(row) else {
        return feedback::quiet(ui, "This level has no table of the difficulties", [width, TALL]);
    };
    head(ui, width, row.name, row.of);
    let was: Vec<_> = (0..FOUR.len()).map(|n| cx.app.globals_was(Home::Globals, &row.path(n), None)).collect();
    let say = |v: f32| row.shown(v).trim_end_matches('\u{d7}').to_owned();
    let words: Vec<String> = cells.iter().map(|v| say(*v)).collect();
    let was_at: Vec<Option<(f32, String)>> = was
        .iter()
        .map(|w| {
            let w = w.as_ref()?;
            let v = w.value.as_f64()? as f32;
            Some((v, format!("{} {}", if w.disc { "disc" } else { "was" }, say(v))))
        })
        .collect();
    let bars: Vec<Bar<'_>> = (0..FOUR.len())
        .map(|n| Bar { name: FOUR[n].0, value: cells[n], words: &words[n], was: was_at[n].as_ref().map(|(v, w)| (*v, w.as_str())) })
        .collect();
    Bars { id: "globals-bars", tip: Tip::new(row.name, "The row picked in the table, for each of the four"), bars: &bars }.show(ui, [width, BARS]);
    ui.dummy([width, space::ICON]);
    // Whose the change is: one line for all of the row's.
    let changed: Vec<&(f32, String)> = was_at.iter().flatten().collect();
    if let [(_, one)] = changed.as_slice()
        && was.iter().flatten().any(|w| w.level)
    {
        let level = level_name(cx.app);
        let keeps = one.split_once(' ').map_or(one.as_str(), |(_, v)| v);
        let whose = if was.iter().flatten().all(|w| w.disc) { "the disc's " } else { "" };
        words_in(ui, &format!("Set for {level} only. Every other level keeps {whose}{keeps}."));
    } else if was.iter().flatten().any(|w| w.level) {
        words_in(ui, &format!("Set for {} only.", level_name(cx.app)));
    } else if !changed.is_empty() {
        words_in(ui, "Set for every level.");
    }
}
