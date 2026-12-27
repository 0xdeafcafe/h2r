//! What Firefight and Siege ask of a level (docs/apps/studio/game-setup.md):
//! their places, waves, phases and gates. The World has it beside the
//! picture, and a game type's page has it as Map setup.

mod firefight;
mod siege;

use super::land;
use crate::app::Action;
use crate::app::game_setup::{Check, MapMode, Saved, SetupAction};
use crate::app::shortcuts::Command;
#[cfg(feature = "native")]
use crate::ui::content_rows::Row as Go;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// What both keep between frames.
pub(in crate::ui::screens) struct Setup {
    ready: bool,
    firefight: firefight::Firefight,
    siege: siege::Siege,
}

impl Default for Setup {
    fn default() -> Self {
        Self { ready: true, firefight: Default::default(), siege: Default::default() }
    }
}

/// The head of a mode's pane.
struct Head {
    mode: MapMode,
    what: Saved,
    /// Why it cannot be saved or tried as it is.
    refusal: Option<String>,
    dirty: bool,
    /// The package and the file it was read from or saved to.
    source: Option<(String, String)>,
    checks: Vec<Check>,
    marks: bool,
}

/// What the test of a mode does.
fn tries(mode: MapMode) -> &'static str {
    match mode {
        MapMode::Firefight => "Plays the level with these waves, saved or not. Test waves in Forge's Waves screen starts them",
        MapMode::Siege => "Plays the phases through on paper, saved or not: their order, starts, gates and the win",
    }
}

/// The key that opens a level.
pub(in crate::ui::screens) fn levels_key() -> Bound {
    Bound::Shell(if cfg!(feature = "native") { Command::Row("maps") } else { Command::Home })
}

/// Goes to where a level is opened: the list of them, or in the browser Home.
pub(in crate::ui::screens) fn to_levels(cx: &mut Cx<'_, '_>) {
    #[cfg(feature = "native")]
    cx.actions.push(Action::Row(Go::Maps));
    #[cfg(not(feature = "native"))]
    cx.app.open_tool_page(crate::app::shell::LinkPage::Home);
}

/// Why a mode's test cannot run here whatever is set: Firefight's boots the
/// game.
#[cfg(feature = "native")]
fn no_test(_app: &crate::app::App, _mode: MapMode) -> Option<String> {
    None
}

#[cfg(not(feature = "native"))]
fn no_test(app: &crate::app::App, mode: MapMode) -> Option<String> {
    app.in_game_off(crate::app::Doc::Rules).filter(|_| mode == MapMode::Firefight)
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// `n` of `one`, in words.
fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Where it is saved, and whether it is as it is there.
fn place(dirty: bool, source: Option<&(String, String)>) -> (Level, String) {
    match (dirty, source) {
        (true, Some((package, path))) => (Level::Warning, format!("Changed since it was saved as {path} in {package}")),
        (true, None) => (Level::Warning, "Not saved yet".to_owned()),
        (false, Some((package, path))) => (Level::Info, format!("Saved as {path} in {package}")),
        (false, None) => (Level::Info, "Nothing to save yet".to_owned()),
    }
}

/// A check in words, and how bad it is that it is not done.
fn check(c: &Check) -> (Level, String) {
    let level = match (c.done, c.blocks) {
        (true, _) => Level::Done,
        (false, true) => Level::Error,
        (false, false) => Level::Warning,
    };
    (level, format!("{}: {}", c.label, c.note))
}

/// Save, the test and the marks. The other way the marks were set.
fn head(cx: &mut Cx<'_, '_>, open: &mut bool, h: &Head) -> Option<bool> {
    let ui = cx.ui;
    let word = h.mode.word();
    let off = h.refusal.as_deref().map(capital);
    let no_test = no_test(cx.app, h.mode);
    land::acts(ui, |w| {
        let half = land::half(w);
        let id = format!("{word}-save");
        let to = if cx.app.edit_target().is_none() { "Saves it to Unsorted" } else { "Saves it to the package you are working in" };
        if Button::new(&id, "Save", to).tone(Tone::Primary).width(half).off(off.as_deref()).show(ui) {
            send(cx.actions, SetupAction::Save(h.what));
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let id = format!("{word}-playtest");
        if Button::new(&id, h.mode.playtest_label(), tries(h.mode)).width(half).off(no_test.as_deref().or(off.as_deref())).show(ui) {
            send(cx.actions, SetupAction::Playtest(h.mode));
        }
    });
    if let Some(why) = &off {
        land::say(ui, Level::Error, why);
    }
    let (level, words) = place(h.dirty, h.source.as_ref());
    land::say(ui, level, &words);
    let mut marks = h.marks;
    let does = "Draws its places and where they lead in the picture";
    let flipped = land::tick(ui, &format!("{word}-overlay"), "Show", "Marks in the picture", does, &mut marks);
    let done = h.checks.iter().filter(|c| c.done).count();
    form::band(ui, &format!("{word}-ready"), "What it needs", &format!("{done} of {}", h.checks.len()), open);
    if *open {
        for c in &h.checks {
            let (level, words) = check(c);
            land::say(ui, level, &words);
        }
    }
    flipped.then_some(marks)
}

fn send(actions: &mut Vec<Action>, asked: SetupAction) {
    actions.push(Action::GameSetup(asked));
}

impl Setup {
    /// `mode`'s pane, in all the room there is.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, mode: MapMode) {
        let (ui, room) = (cx.ui, cx.room);
        if let Some(why) = cx.app.map_mode_blocker() {
            let words = format!("{} has no level to be set up on", mode.label());
            let act = ("Open a level", "Lists the levels there are", levels_key());
            if feedback::empty_keyed(ui, &format!("{}-off", mode.word()), Icon::Flag, &words, why, Some(act), room) {
                to_levels(cx);
            }
            return;
        }
        scroll(ui, "##mode-pane", room, || match mode {
            MapMode::Firefight => self.firefight.draw(cx, &mut self.ready),
            MapMode::Siege => self.siege.draw(cx, &mut self.ready),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_that_stops_the_save_is_an_error_and_another_a_warning() {
        let of = |done, blocks| Check { label: "Wave drop", done, note: "Place one".into(), blocks };
        assert_eq!(check(&of(true, true)).0, Level::Done);
        assert_eq!(check(&of(false, true)), (Level::Error, "Wave drop: Place one".to_owned()));
        assert_eq!(check(&of(false, false)).0, Level::Warning);
    }

    #[test]
    fn where_it_is_saved_is_said_whether_or_not_it_changed() {
        let source = ("modes".to_owned(), "yard.yaml".to_owned());
        assert_eq!(place(false, None).0, Level::Info);
        assert_eq!(place(true, None), (Level::Warning, "Not saved yet".to_owned()));
        assert_eq!(place(false, Some(&source)).1, "Saved as yard.yaml in modes");
        assert_eq!(place(true, Some(&source)).0, Level::Warning);
    }
}
