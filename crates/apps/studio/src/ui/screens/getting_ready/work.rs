//! What is made of the disc in the background, a row a kind: how far it is,
//! what it is at, and the one line that says how fast it goes and why
//! (`app::ready_work`).

use dear_imgui_rs::Ui;
use paced_work::{Row, State};

use crate::app::App;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback;
use crate::ui::kit::layout::{Area, Column, Len, Stick};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;

/// What a press asks for.
enum Ask {
    Pause(bool),
    First(Option<String>),
}

/// What the row says beside its name.
pub(super) fn doing(row: &Row) -> String {
    match &row.state {
        State::Failed(why) => why.clone(),
        State::After(name) => format!("After {name}"),
        State::Done if row.lost > 0 => format!("Ready, but for {}: {}", row.lost, row.why),
        State::Done => "Ready".to_owned(),
        State::Running | State::Waiting => row.now.clone(),
    }
}

/// How much of it is done; None when that is not counted yet.
fn share(row: &Row) -> Option<f32> {
    match row.state {
        State::Done => Some(1.0),
        State::Running if row.of == 0 => None,
        _ if row.of == 0 => Some(0.0),
        _ => Some((row.done as f32 / row.of as f32).min(1.0)),
    }
}

fn count(row: &Row) -> String {
    if row.of == 0 { String::new() } else { format!("{} of {}", row.done, row.of) }
}

/// The room of [`show`] with `rows` of them.
pub(super) fn height(rows: usize) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    space::READY_LEVELS + size::BUTTON + size::BODY_LINE + space::READY_WORDS + 1.0 + rows as f32 * size::READY_WORK
}

fn line(area: Area) -> Area {
    area.stick(Stick::Left, [area.width(), size::BODY_LINE])
}

/// Each kind of work, in the order it goes. Nothing with none.
pub(super) fn show(ui: &Ui, app: &mut App, col: &mut Column<'_>) {
    let rows = app.ready_work.rows();
    if rows.is_empty() {
        return;
    }
    let mut ask = None;
    let paused = app.ready_work.is_paused();
    let done = (!app.ready_work.is_left()).then_some("Everything is ready");
    let (press, does) = if paused {
        ("Go on", "Goes on where it stopped, as fast as this Mac has room for")
    } else {
        ("Pause", "Nothing more is made until you press Go on. What is made is kept")
    };
    let turn = Button::new("ready-pause", press, does).off(done.filter(|_| !paused));
    col.space(space::READY_LEVELS);
    col.band(size::BUTTON, |band| {
        let parts = band.columns(&[Len::REST, Len::Is(turn.natural(ui))], space::LEVEL_CARD_GAP);
        line(parts[0]).draw(ui, |_| {
            let _bold = words::push_bold(ui);
            words::body(ui, "In the background");
        });
        if parts[1].draw(ui, |_| turn.show(ui)) == Some(true) {
            ask = Some(Ask::Pause(!paused));
        }
    });
    let pace = app.ready_work.line();
    col.band(size::BODY_LINE, |band| {
        band.draw(ui, |area| words::muted(ui, words::fit(ui, &pace, area.width())));
    });
    col.space(space::READY_WORDS);
    col.band(1.0, |rule| {
        rule.paint(t::LINE);
    });
    for row in &rows {
        col.band(size::READY_WORK, |band| {
            if one(ui, band, row) {
                ask = Some(Ask::First((!row.first).then(|| row.key.clone())));
            }
        });
    }
    match ask {
        Some(Ask::Pause(on)) => app.ready_work.pause(on),
        Some(Ask::First(key)) => {
            if let Err(why) = app.ready_work.put_first(key.as_deref()) {
                app.info(why);
            }
        }
        None => {}
    }
}

/// One kind's row. Whether its button was pressed.
fn one(ui: &Ui, band: Area, row: &Row) -> bool {
    let id = format!("ready-first-{}", row.key);
    let (press, does) = if row.first {
        ("Put back", "Goes in its own place again")
    } else {
        ("Do this first", "Goes before the rest, after what it needs itself")
    };
    let first = Button::new(&id, press, does).off((!row.is_left()).then_some("There is nothing left of it to do"));
    let button = Len::Is(first.natural(ui));
    let [name, bar, far] = size::READY_WORK_COLUMNS;
    let is_wide = band.width() >= size::READY_WORK_WIDE;
    let parts = if is_wide {
        band.columns(&[Len::Is(name), Len::REST, Len::Is(bar), Len::Is(far), button], space::LEVEL_CARD_GAP)
    } else {
        band.columns(&[Len::REST, Len::Is(far), button], space::LEVEL_CARD_GAP)
    };
    let cut = |text: &str, area: Area| words::fit(ui, text, area.width());
    line(parts[0]).draw(ui, |area| words::body(ui, cut(&row.name, area)));
    if is_wide {
        line(parts[1]).draw(ui, |area| words::muted(ui, cut(&doing(row), area)));
        parts[2].stick(Stick::Left, [bar, size::READY_BAR]).draw(ui, |area| {
            feedback::progress_labelled(ui, [area.width(), size::READY_BAR], share(row), t::ACCENT, "");
        });
    }
    line(parts[parts.len() - 2]).draw(ui, |area| words::muted(ui, cut(&count(row), area)));
    let last = parts[parts.len() - 1];
    last.stick(Stick::Left, [last.width(), size::BUTTON]).draw(ui, |_| first.show(ui)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(state: State) -> Row {
        Row {
            key: "plans".into(), name: "Plans of the levels".into(), done: 3, of: 12, now: "Lockout".into(),
            lost: 0, why: String::new(), state, first: false, wanted: false,
        }
    }

    #[test]
    fn a_row_says_what_it_is_at_or_what_it_waits_for() {
        assert_eq!(doing(&row(State::Running)), "Lockout");
        assert_eq!(doing(&row(State::After("Palettes".into()))), "After Palettes");
        assert_eq!(doing(&row(State::Done)), "Ready");
        assert_eq!(doing(&Row { lost: 2, why: "Turf: no picture".into(), ..row(State::Done) }), "Ready, but for 2: Turf: no picture");
        assert_eq!((count(&row(State::Running)).as_str(), share(&row(State::Running))), ("3 of 12", Some(0.25)));
    }

    /// Nothing is made up of work that is not counted.
    #[test]
    fn work_that_is_not_counted_has_no_number() {
        let unknown = |state| Row { done: 0, of: 0, ..row(state) };
        assert_eq!((count(&unknown(State::Running)).as_str(), share(&unknown(State::Running))), ("", None));
        assert_eq!(share(&unknown(State::Waiting)), Some(0.0));
        assert_eq!(share(&unknown(State::Done)), Some(1.0));
    }
}
