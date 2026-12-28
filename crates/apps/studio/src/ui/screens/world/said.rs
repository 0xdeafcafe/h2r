//! What the running game says is wrong, over the foot of the level's picture
//! (docs/apps/studio/game-text.md): the lines, the one under the pointer
//! joined to the thing it is about, and which of them the bar shows.

use dear_imgui_rs::Ui;
use game_errors::{Level as Bad, clock};

use super::playing;
use crate::app::App;
use crate::app::game_says::Show;
use crate::app::shortcuts::Command;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::said::{self, Hit, Line};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, key_strip};
use crate::ui::shell::Cx;

const WORD: &str = "Game text";
const KEY: Bound = Bound::Shell(Command::GameText);
const IDS: [&str; 3] = ["game-text-off", "game-text-errors", "game-text-everything"];

fn choices() -> [(&'static str, &'static str); 3] {
    Show::ALL.map(|show| (show.label(), show.does()))
}

/// How wide [`tools`] is: nothing while no game runs this level, or on a
/// bar with no room for it. Show has the same choice.
pub(super) fn width(ui: &Ui, app: &App, room: f32) -> f32 {
    if !app.game_says_live() {
        return 0.0;
    }
    let word = ui.calc_text_size(WORD)[0].ceil() + 2.0 * space::ICON;
    let w = word + tabs::switch_width(ui, &choices()) + bar::next_width() + key_strip::cap_width(ui, &KEY.chord()) + bar::gap_width();
    if w * 3.0 > room { 0.0 } else { w }
}

/// Which lines the picture has, at the bar's right end.
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    bar::word(ui, WORD);
    let on = at(cx.app);
    let hit = bar::centred(ui, size::field(), || tabs::named(ui, "game-text", &IDS, &choices(), on));
    if let Some(n) = hit {
        cx.app.set_game_text(Show::ALL[n]);
    }
    bar::next(ui);
    bar::key(ui, &KEY.chord());
    bar::gap(ui);
}

fn at(app: &App) -> usize {
    Show::ALL.iter().position(|show| *show == app.game_text()).unwrap_or(0)
}

/// The same choice in Show's menu.
pub(super) fn rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let on = at(cx.app);
    menu::sub(ui, "show-game-text", WORD, "What the running game says is wrong, over the picture", None, || {
        for (n, (words, does)) in choices().into_iter().enumerate() {
            if MenuRow::new(IDS[n], words).does(does).radio(n == on).show(ui) {
                cx.app.set_game_text(Show::ALL[n]);
            }
        }
    });
}

/// What one line shows, held while it is drawn.
struct Words {
    id: u64,
    key: String,
    who: String,
    does: String,
    note: String,
}

/// The lines over `area`, clear of the caption at its foot when there is
/// `one`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, area: Area, caption: bool) {
    let show = cx.app.game_text();
    if show == Show::Off || !cx.app.game_says_here() {
        cx.app.game_says.lit = None;
        return;
    }
    let ui = cx.ui;
    let inset = area.pad(Pad::all(space::WORD));
    let (min, max) = inset.corners();
    let foot = max[1] - if caption { said::CAPTION } else { 0.0 };
    let says = &cx.app.game_says;
    let shown = says.reports.lines(says.now(), show == Show::Everything, said::room_for(area.height()), says.lit);
    // The keys and the mouse are the game's while a player has them.
    let taken = playing(cx.app).is_some();
    let words: Vec<Words> = shown.iter().map(|(r, _)| {
        let known = says.known(r.id);
        let since = r.first.map(|s| format!("First seen {} into the level. ", clock(s))).unwrap_or_default();
        Words {
            id: r.id,
            key: r.id.to_string(),
            who: known.map(|k| k.name.clone()).unwrap_or_default(),
            does: known.filter(|_| !taken).map(|k| k.does()).unwrap_or_default(),
            note: format!("{since}The game says: {}", r.raw),
        }
    }).collect();
    let lines: Vec<Line<'_>> = shown.iter().zip(&words).map(|((r, strong), w)| Line {
        id: &w.key,
        level: match r.level {
            Bad::Error => Level::Error,
            Bad::Warning => Level::Warning,
        },
        who: &w.who,
        words: &r.said,
        times: r.times,
        strong: *strong,
        does: &w.does,
        open: says.known(r.id).filter(|_| !taken).map_or("", |k| k.opens()),
        note: &w.note,
    }).collect();
    let lit = says.lit.map(|id| id.to_string());
    let out = said::lines(ui, [min[0], foot], inset.width(), &lines, lit.as_deref());
    // The thing is where the frame that is shown has it, whoever's camera
    // that was drawn from.
    if let Some((n, from)) = out.over
        && let Some(to) = shown[n].0.position.and_then(|p| cx.studio.viewport.spot(p))
    {
        let (min, max) = area.corners();
        said::connector(from, to, min, max);
    }
    let over = out.over.map(|(n, _)| words[n].id);
    let hit = out.hit.map(|(n, hit)| (words[n].id, hit));
    cx.app.game_says.lit = over;
    if hit.is_some() {
        // The World's keys go on after a press here.
        ui.set_window_focus(None);
        crate::ui::interact::viewport(ui);
    }
    match hit {
        Some((id, Hit::Go)) => cx.app.go_to_game_says(id),
        Some((id, Hit::Open)) => cx.app.open_game_says(id),
        None => {}
    }
}

/// What the status bar says while the pointer is on a line.
pub(super) fn hint(app: &App) -> Option<String> {
    let known = app.game_says.known(app.game_says.lit?)?;
    let does = known.does();
    if does.is_empty() {
        return None;
    }
    let open = if known.opens().is_empty() { "" } else { ". Return opens its tag" };
    Some(format!("Click {}{open}.", lower(&does)))
}

fn lower(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |c| c.to_lowercase().collect::<String>() + letters.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_has_a_choice_for_each_and_its_ids_stay_with_them() {
        assert_eq!(choices().map(|c| c.0), ["Off", "Errors", "Everything"]);
        assert_eq!(IDS.len(), Show::ALL.len());
        assert_eq!(lower("Goes to warthog"), "goes to warthog");
    }
}
