//! The page's list and note of a running game, with a button under them that
//! stays where it is whatever the game has.

use dear_imgui_rs::Ui;

use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::live;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;

const ROOM: [f32; 2] = [304.0, 164.0];
const ROWS: usize = 5;

pub(super) struct Game {
    rows: usize,
    said: Vec<(Level, String)>,
}

impl Default for Game {
    fn default() -> Self {
        Self { rows: 3, said: vec![(Level::Warning, "The game did not answer; asking again".into())] }
    }
}

impl Game {
    pub(super) fn draw(&mut self, ui: &Ui) {
        scroll(ui, "##kit-live", ROOM, || {
            live::note(ui, "kit-live-note", &self.said);
            live::list(ui, "##kit-live-rows", ROWS, self.rows, "Nothing moves in the level", || {
                for n in 0..self.rows {
                    Row::new(&format!("kit-live-{n}"), &format!("crate.{n:08x}")).list().icon(Icon::Crate).note("Asleep").does("A body of the running game").show(ui);
                }
            });
            ui.dummy([1.0, space::ICON]);
            if Button::new("kit-live-more", "One more", "The game has one more, and nothing moves").show(ui) {
                self.rows += 1;
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            if Button::new("kit-live-say", "Say it", "Says something, or nothing, in the note's own place").show(ui) {
                self.said = if self.said.is_empty() { Self::default().said } else { Vec::new() };
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::Step;
    use crate::ui::kit::page::{PARTS, SAMPLE, show_part};

    /// The rule of every part that follows the running game: what is under
    /// a list and a note is at one place with 0, 1 and 30 rows, and with
    /// something said and nothing.
    #[test]
    fn what_is_under_a_live_list_stays_put() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1500.0, 3000.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        show_part(PARTS.iter().position(|p| *p == "Rows and tabs").unwrap());
        let mut at = Vec::new();
        for rows in [0, 1, 30] {
            for said in [Vec::new(), Game::default().said] {
                let words = !said.is_empty();
                SAMPLE.with(|s| s.borrow_mut().game = Game { rows, said });
                h.step(&mut app, &Step::Wait(3)).unwrap();
                assert_eq!(h.scene.find("###kit-live-note").is_ok(), words, "{rows} rows");
                assert_eq!(h.scene.find("###kit-live-0").is_ok(), rows > 0, "{rows} rows");
                at.push(["###kit-live-more", "###kit-live-say"].map(|part| h.scene.find(part).unwrap().0));
            }
        }
        SAMPLE.with(|s| s.borrow_mut().game = Game::default());
        assert!(at.iter().all(|a| *a == at[0]), "{at:?}");
    }
}
