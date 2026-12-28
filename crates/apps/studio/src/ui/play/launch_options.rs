//! The game type, bots and difficulty for the next start.

use std::path::PathBuf;

use boot::editor_bots::{Difficulty, Request as Bots};
use dear_imgui_rs::{Key, Ui};

use crate::app::App;
use crate::play::{Play, mode::Mode};
use crate::ui::kit::field::{self, Combo, TextField};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::{form::Property, tokens::size, touch};
use crate::ui::native_menu::choice::{self, Choice, Does};

const TYPES_SHOWN: usize = 12;
/// The submenu of how good the bots are.
pub(in crate::ui) const SKILL: &str = "How well they play";

#[derive(Default)]
pub(in crate::ui) struct Picker {
    /// The words typed to find a game type.
    find: String,
    path: String,
    /// The variants saved on disk, read when the list opens.
    saved: Option<Vec<(String, PathBuf)>>,
}

impl Picker {
    pub(in crate::ui) fn show(&mut self, ui: &Ui, app: &mut App, play: &mut Play, shown: &str, width: f32, toolbar: bool, mission: bool) {
        let doc = app.session.map_name().map(str::to_owned);
        let off = match &doc {
            None => Some("Open a level first"),
            Some(_) if mission => Some("A mission plays as itself"),
            Some(_) => None,
        };
        let tip = Tip::new("Played as", "The game type, the bots and how well they play").note("From the next start");
        let mut open = false;
        let mut picker = |width| {
            let combo = Combo::new("bar-setup", tip, shown, width).off(off);
            let combo = if toolbar { combo.bar() } else { combo };
            combo.list(ui, || {
                open = true;
                if let Some(doc) = &doc {
                    rows(ui, app, play, self, doc);
                }
            });
        };
        if toolbar {
            picker(width);
        } else {
            Property { id: "game-next-start", tip, off, fixed: true, ..Default::default() }.show(ui, |w, _| picker(w));
        }
        if !open {
            *self = Self::default();
        }
    }
}

fn file_mode(path: &str) -> Option<Mode> {
    let path = path.trim();
    let extension = std::path::Path::new(path).extension()?.to_str()?;
    if extension.eq_ignore_ascii_case("rules") {
        Some(Mode::Script(path.to_owned()))
    } else if extension.eq_ignore_ascii_case("h2variant") {
        Some(Mode::Variant(path.into()))
    } else {
        None
    }
}

fn rows(ui: &Ui, app: &mut App, play: &mut Play, kept: &mut Picker, doc: &str) {
    let on = app.pairing.modes.launch_mode(doc);
    let mut picked = None;
    let opening = ui.is_window_appearing();
    let tip = Tip::new("Find a game type", "Shows only the game types with these words");
    field::search(ui, "bar-setup-find", tip, "Find a game type", &mut kept.find, size::LEFT.0);
    let typed = !kept.find.trim().is_empty();
    let enter = typed && ui.is_item_active() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
    let types = crate::ui::play::launch_entries(&kept.find);
    let tall = types.len().clamp(1, TYPES_SHOWN) as f32 * size::MENU_ROW;
    touch::scroll(ui, "##bar-setup-types", [size::LEFT.0, tall], || {
        if types.is_empty() {
            field::note(ui, "None by that name");
        }
        for (at, entry) in types.into_iter().enumerate() {
            let now = entry.mode == on;
            let hit = MenuRow::new(&entry.mode.id(), &entry.label).does("Plays the level as this").radio(now).show(ui);
            if opening && now {
                ui.set_scroll_here_y(0.5);
            }
            if hit || (enter && at == 0) {
                picked = Some(entry.mode);
            }
        }
    });
    if enter && picked.is_some() {
        ui.close_current_popup();
    }
    menu::rule(ui);
    let files = kept.saved.get_or_insert_with(|| app.variants_files_typed().into_iter().map(|(name, path, _)| (name, path)).collect());
    let none = files.is_empty().then_some("No variant is saved yet: save one in Game types");
    menu::sub(ui, "bar-variants", "Saved variants", "The variants in your game-variants folder", none, || {
        for (name, path) in files.iter() {
            let mode = Mode::Variant(path.clone());
            if MenuRow::new(&path.to_string_lossy(), name).does("Plays the level as this variant").radio(mode == on).show(ui) {
                picked = Some(mode);
            }
        }
    });
    menu::sub(ui, "bar-game-type-file", "Use a file…", "Plays a .h2variant or .rules file", None, || {
        let tip = Tip::new("Game type file", "The path to a .h2variant or .rules file");
        TextField::new("start-mode-file", tip, "Path to a game type file", size::LEFT.0).show(ui, &mut kept.path);
        let mode = file_mode(&kept.path);
        if MenuRow::new("start-mode-use-file", "Use file").off(mode.is_none().then_some("Enter a .h2variant or .rules path")).show(ui) {
            picked = mode;
        }
    });
    if let Some(mode) = picked {
        app.pairing.modes.set(doc, mode);
    }
    bot_rows(ui, play);
    menu::rule(ui);
    if MenuRow::new("bar-loadout", "Sandbox and loadout").does("The rules and weapons it plays with, and what each player starts with").show(ui) {
        let _ = app.dialog_set("play-setup", true, &serde_json::Value::Null, true);
    }
}

/// The bots of the next start: how many, and how well they play.
fn bot_rows(ui: &Ui, play: &mut Play) {
    menu::sub(ui, "bar-bots", "Bots", "How many bots play, hosted on this Mac only", None, || bot_counts(ui, play));
    bot_skill(ui, play);
}

/// How many bots there are and how good they are: none, at their usual,
/// before anyone says.
fn bots(play: &Play) -> (u8, Difficulty) {
    play.bots.map_or((0, Difficulty::default()), |b| (b.count, b.difficulty))
}

/// Why how well they play cannot be said, if it cannot.
fn skill_off(play: &Play) -> Option<&'static str> {
    (bots(play).0 == 0).then_some("Add a bot first")
}

/// The rows of Bots, in ick's menus and in the system's: how many, then how
/// well they play.
pub(in crate::ui) fn bot_choices(play: &Play) -> [Vec<Choice>; 2] {
    let (count, skill) = bots(play);
    let counts = (0..=15u8).map(|n| {
        let words = if n == 0 { "None".to_owned() } else { n.to_string() };
        Choice::new(format!("bots-{n}"), words, Does::Bots(n)).says("Bots in the game from its next start").radio(n == count)
    });
    let skills = Difficulty::ALL.into_iter().map(|d| {
        let row = Choice::new(d.label(), d.label(), Does::Skill(d)).says("Mixed is Normal, Heroic and Easy in turn");
        row.radio(d == skill).off(skill_off(play))
    });
    [counts.collect(), skills.collect()]
}

/// Does what a row of [`bot_choices`] says.
pub(in crate::ui) fn run_bots(play: &mut Play, does: &Does) {
    let (count, skill) = bots(play);
    match does {
        Does::Bots(n) => play.bots = Bots::new(*n, skill).ok(),
        Does::Skill(d) => play.bots = Bots::new(count, *d).ok(),
        _ => {}
    }
}

pub(in crate::ui) fn bot_counts(ui: &Ui, play: &mut Play) {
    let [counts, _] = bot_choices(play);
    if let Some(does) = choice::rows(ui, &counts) {
        run_bots(play, &does);
    }
}

pub(in crate::ui) fn bot_skill(ui: &Ui, play: &mut Play) {
    let [_, skills] = bot_choices(play);
    menu::sub(ui, "bar-skill", SKILL, "The bots' skill", skill_off(play), || {
        if let Some(does) = choice::rows(ui, &skills) {
            run_bots(play, &does);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_of_bots_sets_the_next_start_and_is_then_the_one_marked() {
        let mut play = crate::ui::play::PlayUi::default().play;
        let on = |play: &Play, at: usize| bot_choices(play)[at].iter().filter(|c| c.on == Some(true)).map(|c| c.words.clone()).collect::<Vec<_>>();
        assert_eq!(on(&play, 0), ["None"]);
        assert!(bot_choices(&play)[1].iter().all(|c| c.off.is_some()), "no bots to be good at it");
        run_bots(&mut play, &Does::Bots(4));
        run_bots(&mut play, &Does::Skill(Difficulty::ALL[1]));
        assert_eq!((on(&play, 0), on(&play, 1)), (vec!["4".to_owned()], vec![Difficulty::ALL[1].label().to_owned()]));
        run_bots(&mut play, &Does::Join);
        assert_eq!(on(&play, 0), ["4"], "not theirs");
    }

    #[test]
    fn next_start_accepts_rules_and_variants_from_a_file() {
        assert_eq!(file_mode(" /tmp/Team Slayer.RULES "), Some(Mode::Script("/tmp/Team Slayer.RULES".into())));
        assert_eq!(file_mode("custom.h2variant"), Some(Mode::Variant("custom.h2variant".into())));
        assert_eq!(file_mode("custom.map"), None);
        assert_eq!(file_mode(" "), None);
    }
}
