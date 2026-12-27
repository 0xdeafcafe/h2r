//! The level's recordings, along the foot: the movements a script plays
//! back on a character, each with its length, and what the one picked
//! holds. They are only read here.

use dear_imgui_rs::{ListClipper, Ui};
use hs::recording::{Named, Typed, Value};

use crate::app::recordings::Row as Recording;
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{Column, Row, table_head, table_row};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

/// How wide the list is, and how much of a narrow pane it takes.
const LIST_W: f32 = 260.0;
const LIST_PART: f32 = 0.4;

const EVENTS: [Column<'static>; 3] = [
    Column { title: "Tick", width: 64.0, right: true },
    Column { title: "What happens", width: 200.0, right: false },
    Column { title: "Values", width: 0.0, right: false },
];

#[derive(Default)]
pub(super) struct Recordings {
    picked: usize,
}

fn ticks(n: i16) -> String {
    if n == 1 { "1 tick".to_owned() } else { format!("{n} ticks") }
}

/// `x 0.500, flags 0x2`.
fn values(fields: &[Named]) -> String {
    let word = |v: &Value| match v {
        Value::Unsigned(n) => format!("{n:#x}"),
        Value::Signed(n) => n.to_string(),
        Value::Reals(r) => r.iter().map(|f| format!("{f:.3}")).collect::<Vec<_>>().join(" "),
    };
    fields.iter().map(|(name, v)| format!("{name} {}", word(v))).collect::<Vec<_>>().join(", ")
}

/// Which scripts play recording `at` of `rows`, in words.
fn players(app: &App, rows: &[Recording], at: usize) -> String {
    let Ok(l) = app.scripts_loaded() else { return "The scripts that play it could not be read".to_owned() };
    let users: Vec<&str> = l.recording_uses(rows, at).into_iter().map(|(_, name, _)| name).collect();
    if users.is_empty() { "No script plays it".to_owned() } else { format!("Played by {}", users.join(", ")) }
}

fn event(ui: &Ui, n: usize, e: &Typed) {
    table_row(ui, &format!("recording-event-{n}"), &EVENTS, &[&e.tick.to_string(), e.name, &values(&e.fields)], false, false, None);
}

/// The one picked: its name and its button in a bar, then its events.
fn details(cx: &mut Cx<'_, '_>, rows: &[Recording], at: usize, room: [f32; 2]) -> Option<ScriptAction> {
    let (ui, app) = (cx.ui, &*cx.app);
    let r = &rows[at];
    let off = if !cfg!(feature = "native") {
        Some("Not in the browser: it plays in a running game, and a page can't reach one")
    } else if !app.game_paired() {
        Some("Play the level first: it plays in the running game")
    } else if r.decoded.is_err() {
        Some("It could not be read")
    } else {
        None
    };
    let play =
        Button::new("recording-play", "Play it", "Moves the first player as it was recorded, and draws the path in the level").icon(Icon::Play).beside_field().off(off);
    let [x, y] = ui.cursor_screen_pos();
    let mut pressed = false;
    bar::pane_tools(ui, room[0], play.natural(ui), |end| match end {
        bar::End::Left => bar::word(ui, &format!("{}, {}", players(app, rows, at), ticks(r.recorded.ticks))),
        bar::End::Right => {
            pressed = bar::centred(ui, size::FIELD, || play.show(ui));
        }
    });
    let top = y + size::PANE_TOOLS;
    end_at(ui, [x, top]);
    let h = (room[1] - size::PANE_TOOLS).max(1.0);
    match &r.decoded {
        Err(why) => {
            ui.set_cursor_screen_pos([x + space::EDGE, top + space::EDGE]);
            feedback::explain(ui, Level::Error, &format!("It could not be read: {why}"), room[0] - 2.0 * space::EDGE);
        }
        Ok(d) => {
            table_head(ui, "recording-events-head", &EVENTS, None);
            let rest = (h - (ui.cursor_screen_pos()[1] - top)).max(1.0);
            scroll(ui, "##recording-events", [room[0], rest], || {
                table_row(ui, "recording-start", &EVENTS, &["0", "Starts from", &values(&d.initial.fields)], false, false, None);
                let seen = ListClipper::new(d.events.len()).items_height(size::ROW).begin(ui);
                for n in seen.iter() {
                    if let Some(e) = d.events.get(n) {
                        event(ui, n, e);
                    }
                }
                if d.trailing > 0 {
                    feedback::message(ui, Level::Info, &format!("{} bytes follow its last event", d.trailing), room[0]);
                }
            });
        }
    }
    #[cfg(feature = "native")]
    let act = pressed.then(|| ScriptAction::PlayRecording { name: r.recorded.name.clone(), player: 0 });
    #[cfg(not(feature = "native"))]
    let act = None.filter(|_| pressed);
    act
}

impl Recordings {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let Ok(rows) = cx.app.recordings_loaded().map(<[Recording]>::to_vec) else { return };
        if rows.is_empty() {
            return;
        }
        self.picked = self.picked.min(rows.len() - 1);
        let wide = LIST_W.min(room[0] * LIST_PART).floor();
        let [x, y] = ui.cursor_screen_pos();
        scroll(ui, "##recordings", [wide, room[1]], || {
            for (n, r) in rows.iter().enumerate() {
                let id = format!("recording-{n}");
                let (icon, does) = match &r.decoded {
                    Ok(_) => (Icon::Record, "Shows what it holds"),
                    Err(_) => (Icon::Warning, "It could not be read"),
                };
                let note = ticks(r.recorded.ticks);
                if Row::new(&id, &r.recorded.name).list().icon(icon).note(&note).selected(n == self.picked, focused).does(does).show(ui).clicked {
                    self.picked = n;
                }
            }
        });
        ui.set_cursor_screen_pos([x + wide, y]);
        let act = details(cx, &rows, self.picked, [room[0] - wide, room[1]]);
        cx.actions.extend(act.map(Action::Script));
        end_at(ui, [x, y + room[1]]);
    }
}
