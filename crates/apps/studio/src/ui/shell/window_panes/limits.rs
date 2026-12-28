//! The Limits pane at the foot: everything the open level fills, beside
//! what an original Xbox keeps and what this game keeps
//! (docs/apps/studio/globals-editor.md, "Limits"). What it says is counted
//! by `app::limits`; pressing a row picks what uses it in the level.

use game_values::limits::{self as list, Near, PLAYING, near};

use crate::app::commands::catalogue;
use crate::app::limits::{Count, Measured};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, MeterCell, Rows};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

const FULL_W: f32 = 72.0;
const METER_W: f32 = 240.0;
const SORT_W: f32 = 148.0;
const SORTS: [&str; 2] = ["Original Xbox, fullest", "This game, fullest"];

/// The status bar's words for the row picked.
pub(super) fn status_hint(cx: &mut Cx<'_, '_>) -> Option<String> {
    let count = cx.app.picked_limit()?;
    Some(count.limit.told(count.now?))
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let counts = cx.app.limit_counts();
    if counts.is_empty() {
        return feedback::quiet(ui, "Open a level to see how full it is", cx.room);
    }
    let column = |title, width, right| Column { title, width, right };
    let columns = [column("What", 0.0, false), column("Full", FULL_W, true), column("Original Xbox", METER_W, false), column("This game", METER_W, false)];
    let mut pane = Dock::new(ui, Area::here(ui, cx.room));
    pane.top(size::PANE_TOOLS, |head| tools(cx, &counts, head.width()));
    pane.top(size::BAND, |_| Rows::default().within(ui, || row::table_labels(ui, &columns)));
    pane.fill(|room| {
        Rows::default().scroll(ui, "##limits", room.size(), || {
            for n in order(&counts, cx.app.limits.by_here) {
                show(cx, &counts[n], &columns);
            }
            playing(cx, &columns);
        });
    });
}

/// The rows in their order: the fullest first.
fn order(counts: &[Count], by_here: bool) -> Vec<usize> {
    let all: Vec<_> = counts
        .iter()
        .map(|c| {
            let mut limit = c.limit;
            if by_here {
                limit.xbox = limit.here;
            }
            (limit, c.now)
        })
        .collect();
    list::fullest(&all)
}

fn tools(cx: &mut Cx<'_, '_>, counts: &[Count], width: f32) {
    let ui = cx.ui;
    let over = counts.iter().filter(|c| c.near() == Near::Over).count();
    let here = counts.iter().filter(|c| c.over_here()).count();
    let right = ui.calc_text_size("Sorted by")[0].ceil() + 2.0 * space::icon() + SORT_W + bar::next_width() + size::TOOL;
    bar::pane_tools(ui, width, right, |end| match end {
        End::Left => {
            match over {
                0 => bar::stands(ui, Level::Done, "Fits an original Xbox"),
                n => bar::stands(ui, Level::Error, &format!("{n} over on an original Xbox")),
            }
            bar::gap(ui);
            match here {
                0 => bar::stands(ui, Level::Done, "Fits this game"),
                n => bar::stands(ui, Level::Error, &format!("{n} over in this game")),
            }
        }
        End::Right => {
            bar::word(ui, "Sorted by");
            let on = usize::from(cx.app.limits.by_here);
            let tip = Tip::new("Sorted by", "Which of the two the rows stand by, the fullest first");
            if let Some(n) = Combo::new("limits-sort", tip, SORTS[on], SORT_W).bar().choose(ui, &SORTS, on) {
                cx.app.limits.by_here = n == 1;
            }
            bar::next(ui);
            if Tool::new("limits-again", Icon::Refresh, "Count again", "Reads the level's file and its solid ground again").show(ui) {
                cx.app.count_limits_again();
            }
        }
    });
}

fn meter<'a>(now: &'a str, most: &'a str, count: u64, of: u64) -> MeterCell<'a> {
    let ink = match near(count, of) {
        Near::Over => t::LIMIT_FULL,
        Near::Close => t::LIMIT_WARN,
        Near::Room => t::VALUE,
    };
    MeterCell::Meter { now, most, along: count as f32 / of.max(1) as f32, ink }
}

fn sign(near: Near) -> Option<Icon> {
    match near {
        Near::Over => Some(Icon::Error),
        Near::Close => Some(Icon::Warning),
        Near::Room => None,
    }
}

fn show(cx: &mut Cx<'_, '_>, count: &Count, columns: &[Column<'_>]) {
    let ui = cx.ui;
    let limit = &count.limit;
    let id = format!("limit-{}", limit.id);
    let picked = cx.app.limits.picked == Some(limit.id);
    let tip = Tip::new(limit.name, limit.counted).note(limit.change);
    let hit = if let Some(now) = count.now {
        let (words, full) = (limit.unit.number(now), list::full(now, limit.xbox));
        let (xbox, here) = (limit.unit.most(limit.xbox), limit.unit.most(limit.here));
        let cells = [MeterCell::Words(limit.name), MeterCell::Words(&full), meter(&words, &xbox, now, limit.xbox), meter(&words, &here, now, limit.here)];
        row::metered_row(ui, &id, sign(count.near()), &tip, columns, &cells, picked, cx.focused)
    } else {
        let cells = [limit.name, "", "Not read", "Not read"].map(MeterCell::Words);
        row::metered_row(ui, &id, None, &tip, columns, &cells, picked, cx.focused)
    };
    let mut pick = hit.clicked;
    if let Some(_menu) = menu::context(ui, &id, &hit) {
        pick |= MenuRow::new("limit-pick", "Pick what uses it").does("Selects them in the level").show(ui);
    }
    if pick {
        match cx.app.pick_limit(Some(limit.id)) {
            Ok(()) => cx.show_pane("limit-uses"),
            Err(why) => cx.app.error(why),
        }
    }
}

/// What a running game fills: nothing until it is asked for.
fn playing(cx: &mut Cx<'_, '_>, columns: &[Column<'_>]) {
    let ui = cx.ui;
    let measured = cx.app.limits.measured();
    let runs = cx.app.measure_off().is_none();
    let off = if runs { None } else { catalogue::off(cx.app, catalogue::get("play")) };
    let busy = matches!(measured, Measured::Reading).then(|| "The game is being read".to_owned());
    let off = busy.or(off);
    let what = "objects, effects, particles, lights, characters, sounds.";
    let note = match &measured {
        Measured::Never => format!("{what} Not measured yet."),
        Measured::Waiting => format!("{what} Waiting for the game to load the level."),
        Measured::Reading => format!("{what} Being read."),
        Measured::Read(_) => format!("{what} The most the game had at once."),
        Measured::Failed(why) => format!("Not measured. {why}"),
    };
    let (words, does) = if runs {
        ("Measure", "Reads what the running game has now, and the most it had at once")
    } else {
        ("Play and measure", "Starts the game on this level, and reads what it fills once it is there")
    };
    let link = Button::new("limits-measure", words, does).tone(Tone::Link).beside_field().off(off.as_deref());
    let mut open = cx.app.limits.playing;
    let mut hit = false;
    form::band_with(ui, "limits-playing", "While it plays", &note, &mut open, link.natural(ui), || hit = link.show(ui));
    cx.app.limits.playing = open;
    if hit {
        cx.app.limits.playing = true;
        if cx.app.measure() {
            cx.studio.run_command(ui, cx.app, "play", cx.actions);
        }
    }
    if !open {
        return;
    }
    for p in PLAYING {
        // One the game has not been given more of says so.
        let mut tip = Tip::new(p.name, p.counted);
        if !p.raised() {
            tip = tip.note("This game keeps no more than an original Xbox");
        }
        let seen = match &measured {
            Measured::Read(all) => all.iter().find(|(id, _)| *id == p.id).map(|(_, seen)| *seen),
            _ => None,
        };
        let id = format!("limit-playing-{}", p.id);
        if let Some(seen) = seen {
            let (most, full) = (p.unit.number(seen.most), list::full(seen.most, p.xbox));
            let (xbox, here) = (p.unit.most(p.xbox), p.unit.most(seen.here));
            let cells = [MeterCell::Words(p.name), MeterCell::Words(&full), meter(&most, &xbox, seen.most, p.xbox), meter(&most, &here, seen.most, seen.here)];
            row::metered_row(ui, &id, sign(near(seen.most, p.xbox)), &tip, columns, &cells, false, cx.focused);
        } else {
            // How full it gets is only known from a game that runs.
            let (xbox, here) = (format!("Keeps {}", p.unit.whole(p.xbox)), format!("Keeps {}", p.kept()));
            let cells = [p.name, "", &xbox, &here].map(MeterCell::Words);
            row::metered_row(ui, &id, None, &tip, columns, &cells, false, cx.focused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};

    #[test]
    fn the_rows_stand_by_the_column_asked_for() {
        let t = Temp::new("limits-order");
        let mut app = level_app(&t.0);
        let mut counts = app.limit_counts();
        for c in &mut counts {
            c.now = Some(0);
        }
        let at = |id: &str| counts.iter().position(|c| c.limit.id == id).unwrap();
        let (back, rooms) = (at("come-back"), at("rooms"));
        (counts[back].now, counts[rooms].now) = (Some(100), Some(400));
        assert_eq!(order(&counts, false)[..2], [back, rooms]);
        assert_eq!(order(&counts, true)[..2], [rooms, back], "100 of 255 is less full than 400 of 512");
    }
}
