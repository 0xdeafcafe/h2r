//! Two clankers against each other, on the maps and in the game type of
//! Setup, every round from both sides.

use dear_imgui_rs::Ui;

use super::{paid, percent, players, two_play, values};
use crate::app::frame::plural;
use crate::app::training::{State, TrainingAction, VERSUS_ROUNDS, Versus, act};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{row, words_in};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Pair {
    /// The words of the two picked; the newest clanker and the game's own
    /// Heroic bot until they are.
    picked: [Option<String>; 2],
}

/// How it went, in a line.
fn said(v: &Versus) -> (Level, String) {
    let rounds = format!("{} of {}", v.done, plural(v.total, "round", "rounds"));
    match (&v.state, &v.scored) {
        (State::Playing, _) => (Level::Info, format!("{rounds} played")),
        (State::Held(why), _) => (Level::Warning, format!("Waiting. {why}")),
        (State::Failed(why), _) => (Level::Error, why.clone()),
        (_, Some(s)) => {
            let sure = s.within.is_some_and(|w| s.reward.abs() > w);
            let words = match (sure, s.reward > 0.0) {
                (false, _) => format!("No telling: {} won {}, reward {}", v.a.name, percent(s.win), paid(s.reward)),
                (_, true) => format!("{} is better: won {}, reward {}", v.a.name, percent(s.win), paid(s.reward)),
                _ => format!("{} is better: {} won {}, reward {}", v.b.name, v.a.name, percent(s.win), paid(s.reward)),
            };
            (if sure { Level::Done } else { Level::Info }, words)
        }
        _ => (Level::Info, format!("Stopped after {rounds}")),
    }
}

impl Pair {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, _] = cx.room;
        let all = players(&cx.app.training);
        let newest = cx.app.training.models().first().map_or("legendary", |m| m.id.as_str()).to_owned();
        let start = [newest, "heroic".to_owned()];
        let words: [String; 2] = std::array::from_fn(|n| self.picked[n].clone().filter(|p| all.iter().any(|(id, _)| id == p)).unwrap_or_else(|| start[n].clone()));
        let names: Vec<&str> = all.iter().map(|(_, name)| name.as_str()).collect();
        scroll(ui, "##training-compare", cx.room, || {
            for (n, (id, name)) in [("training-first-player", "This one"), ("training-second-player", "Against")].into_iter().enumerate() {
                let on = all.iter().position(|(id, _)| *id == words[n]).unwrap_or(0);
                let tip = Tip::new(name, "A bot of the game's own, or a clanker that was kept");
                row(ui, false, &Property { id, tip, value: names[on], ..Property::default() }, |w| {
                    if let Some(to) = Combo::new(&format!("{id}-value"), tip, names[on], w).choose(ui, &names, on) {
                        self.picked[n] = Some(all[to].0.clone());
                    }
                });
            }
            self.press(ui, cx, &words);
            let Some(v) = &cx.app.training.versus else {
                let more = format!("Each plays the other {VERSUS_ROUNDS} rounds a map from both sides, on the maps picked in Setup");
                words_in(ui, &more);
                return;
            };
            let [x, y] = ui.cursor_screen_pos();
            let (level, words) = said(v);
            ui.set_cursor_screen_pos([x + space::EDGE, y]);
            feedback::explain(ui, level, &words, w - 2.0 * space::EDGE);
            let y = (ui.item_rect_max()[1] + space::ICON).max(y + size::ROW);
            ui.set_cursor_screen_pos([x, y]);
            if v.state.active() {
                feedback::progress(ui, w, Some(v.done as f32 / v.total.max(1) as f32));
            }
            end_at(ui, [x, y + space::WORD]);
            if let Some(s) = &v.scored {
                values::did(ui, "training-versus", s, [&v.a.name, &v.b.name], cx.focused);
            }
        });
    }

    /// Play them, or stop.
    fn press(&self, ui: &Ui, cx: &mut Cx<'_, '_>, words: &[String; 2]) {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        if two_play(&cx.app.training) {
            if Button::new("training-versus-stop", "Stop", "Stops their rounds and drops them").icon(Icon::Stop).show(ui) {
                cx.actions.push(act(TrainingAction::StopVersus));
            }
        } else {
            let training = &cx.app.training;
            let off = if training.state.active() {
                Some("Pause what is training first")
            } else if words[0] == words[1] {
                Some("Pick two that differ")
            } else {
                training.form.maps.is_empty().then_some("Pick a map in Setup first")
            };
            if Button::new("training-versus-play", "Play them", "Plays the two against each other from both sides").icon(Icon::Play).off(off).show(ui) {
                match (cx.app.training_player(&words[0]), cx.app.training_player(&words[1])) {
                    (Ok(a), Ok(b)) => cx.actions.push(act(TrainingAction::Versus { a: Box::new(a), b: Box::new(b) })),
                    (Err(why), _) | (_, Err(why)) => cx.app.error(why),
                }
            }
        }
        end_at(ui, [x, y + space::ICON + size::BUTTON + space::WORD]);
    }
}
