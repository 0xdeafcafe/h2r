//! Play setup: the open map's sandbox and, on a multiplayer map, its
//! starting loadout (`crate::play::setup`), from the toolbar's **Played
//! as**. The popup stages its picks; only Apply hands them over, which
//! restarts the editor game.

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::setup::{self, Sandbox, Setup, loadout};
use crate::theme;
use crate::ui::kit::tips;

/// The loadout's fields: what `loadout::choices` calls each, and its label.
const FIELDS: [(&str, &str); 3] = [
    ("primary", "Primary"),
    ("secondary", "Secondary"),
    ("grenades", "Grenades"),
];
/// What an unset loadout field is called.
const MODE_DEFAULT: &str = "Game mode default";
/// A list longer than this has a search box.
const SEARCH_OVER: usize = 8;
/// The most choices listed at once; search narrows to the rest.
const ROWS: usize = 10;
/// The popup's width, less on a narrower screen.
const WIDTH: f32 = 320.0;

/// Stable id and display name of each choice, per field of [`FIELDS`].
type Choices = [Vec<(String, String)>; 3];

/// What the open popup holds. Read once as it opens.
struct Draft {
    /// The map it was read for; never applied to another.
    map: String,
    saved: Setup,
    staged: Setup,
    multiplayer: bool,
    /// The loadout field whose list is shown, instead of the form.
    picking: Option<usize>,
    query: String,
    error: Option<String>,
}

thread_local! {
    static DRAFT: RefCell<Option<Draft>> = const { RefCell::new(None) };
    /// The loadout's choices, read as the popup opens, never each frame.
    static CHOICES: RefCell<Option<Choices>> = const { RefCell::new(None) };
}

fn read_choices() -> Choices {
    FIELDS.map(|(field, _)| {
        loadout::choices(field)
            .into_iter()
            .filter(|(id, _)| !id.is_empty())
            .collect()
    })
}

fn value(setup: &Setup, field: usize) -> &Option<String> {
    match field {
        0 => &setup.loadout.primary,
        1 => &setup.loadout.secondary,
        _ => &setup.loadout.grenades,
    }
}

fn set_value(setup: &mut Setup, field: usize, id: Option<String>) {
    let slot = match field {
        0 => &mut setup.loadout.primary,
        1 => &mut setup.loadout.secondary,
        _ => &mut setup.loadout.grenades,
    };
    *slot = id;
}

/// A pick's display name; an id no choice has shows as itself.
fn name<'a>(choices: &'a [(String, String)], id: Option<&'a str>) -> &'a str {
    match id {
        None => MODE_DEFAULT,
        Some(id) => choices.iter().find(|c| c.0 == id).map_or(id, |c| c.1.as_str()),
    }
}

/// The choices whose name holds every word of `query`.
fn matching<'a>(choices: &'a [(String, String)], query: &str) -> Vec<&'a (String, String)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    choices
        .iter()
        .filter(|(_, label)| {
            let label = label.to_lowercase();
            words.iter().all(|w| label.contains(w.as_str()))
        })
        .collect()
}

/// Whether a draft read for `map` still belongs to the open map.
fn same_map(map: &str, open: Option<&str>) -> bool {
    open == Some(map)
}

/// The popup's id.
const LIST: &str = "##play-setup-list";

/// The popup under the part just drawn, for the toolbar's **Played as**: it
/// opens when `shell.dialog` or a row there asks.
pub(super) fn popup(ui: &Ui, app: &mut App) {
    let Some(map) = app.session.map_name().map(str::to_owned) else { return };
    // The request stands until the popup has lived through a frame: a pane
    // that appears takes the focus, which puts a popup away.
    if !ui.is_window_appearing() && app.dialogs.wanted("play-setup") == Some(true) {
        if ui.is_popup_open(LIST) {
            app.dialogs.take_want_if("play-setup", true);
        } else {
            crate::ui::kit::popup_anchor::open_popup_below(ui, LIST);
        }
    }
    if !ui.is_popup_open(LIST) {
        return put_away(app);
    }
    sized(ui);
    if let Some(_popup) = super::kit::menu::popup(ui, LIST) {
        body(ui, app, map);
    }
}

fn sized(ui: &Ui) {
    let screen = ui.io().display_size();
    let width = WIDTH.min(screen[0] - 16.0).max(200.0);
    crate::ui::kit::popup_anchor::next_popup_size([width, 0.0], [width, (screen[1] * 0.8).max(200.0)]);
}

/// The popup is not open: its picks go.
fn put_away(app: &mut App) {
    if DRAFT.with(|d| d.borrow_mut().take()).is_some() {
        app.dialogs.show("play-setup", false);
        app.dialogs.take_want_if("play-setup", false);
    }
}

/// What the open popup draws.
fn body(ui: &Ui, app: &mut App, map: String) {
    if app.dialogs.take_want_if("play-setup", false) {
        ui.close_current_popup();
        app.dialogs.show("play-setup", false);
        DRAFT.with(|d| *d.borrow_mut() = None);
        return;
    }
    app.dialogs.show("play-setup", true);
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    let held = DRAFT.with(|d| d.borrow_mut().take());
    let mut draft = match held {
        Some(d) if !ui.is_window_appearing() => {
            if !same_map(&d.map, Some(&map)) {
                app.dialogs.show("play-setup", false);
                ui.close_current_popup();
                return;
            }
            d
        }
        _ => {
            CHOICES.with(|c| *c.borrow_mut() = Some(read_choices()));
            let current = setup::current(app);
            let multiplayer = setup::multiplayer(app);
            Draft {
                map,
                saved: current.clone(),
                staged: current,
                multiplayer,
                picking: None,
                query: String::new(),
                error: None,
            }
        }
    };
    let keep = CHOICES.with(|c| {
        let mut c = c.borrow_mut();
        let choices = c.get_or_insert_with(read_choices);
        match draft.picking {
            Some(field) => {
                pick(ui, &mut draft, field, &choices[field]);
                true
            }
            None => form(ui, app, &mut draft, choices),
        }
    });
    app.dialogs.show("play-setup", keep);
    if keep {
        DRAFT.with(|d| *d.borrow_mut() = Some(draft));
    } else {
        ui.close_current_popup();
    }
}

/// A list row, 22 points high, that leaves the popup open.
fn row(ui: &Ui, label: &str, selected: bool) -> bool {
    crate::ui::kit::row::ListRow::new(label, selected).keep_open().draw(ui)
}

/// The staged setup. False closes the popup.
fn form(ui: &Ui, app: &mut App, draft: &mut Draft, choices: &Choices) -> bool {
    crate::ui::kit::words::section(ui, "Sandbox");
    for sandbox in Sandbox::ALL {
        if row(
            ui,
            &format!("{}###sandbox-{}", sandbox.label(), sandbox.label()),
            draft.staged.sandbox == sandbox,
        ) {
            draft.staged.sandbox = sandbox;
            draft.error = None;
        }
    }
    let mix = row(ui, "Mix sources…###sandbox-mix", matches!(draft.staged.sandbox, Sandbox::Custom(_)));
    tips::says(ui, "Choose the six parts for multiplayer and campaign");
    if mix {
        return match super::sandbox::open_mixer(app, draft.staged.sandbox.id()) {
            Ok(()) => false,
            Err(why) => {
                draft.error = Some(why);
                true
            }
        };
    }
    if draft.multiplayer {
        crate::ui::kit::words::section(ui, "Starting loadout");
        let column = crate::ui::kit::form::layout::field_column(ui, &FIELDS.map(|(_, label)| (label, "")));
        for (i, (field, label)) in FIELDS.iter().enumerate() {
            crate::ui::kit::form::layout::field_row(ui, label, "", column, |width| {
                let full = name(&choices[i], value(&draft.staged, i).as_deref());
                let shown = crate::ui::kit::overlay::fit_text(ui, full, (width - 36.0).max(40.0));
                let tip = (shown != full).then(|| full.to_owned());
                let clicked = crate::ui::kit::button::picker(ui, &shown, &format!("play-setup-{field}"));
                if let Some(tip) = tip {
                    tips::says(ui, tip);
                }
                if clicked {
                    draft.picking = Some(i);
                    draft.query.clear();
                }
            });
        }
        crate::ui::kit::words::note(ui, "Scripted game modes can override the loadout.", Some(theme::FAINT));
    }
    ui.separator();
    if draft.staged.sandbox != Sandbox::Native {
        crate::ui::kit::words::wrapped(ui,
            "A different sandbox needs a clean map and its imported tags. That build uses the level spawn and leaves live map edits off.",
        );
    }
    crate::ui::kit::words::wrapped(ui, "Apply ends this map’s editor game. Live World starts it again.");
    if let Some(why) = &draft.error {
        crate::ui::kit::words::note(ui, why, Some(theme::FAINT));
    }
    let unchanged = (draft.staged == draft.saved).then_some("Nothing changed");
    let mut keep = true;
    crate::ui::kit::bar::action_group(ui, |row| {
        if tips::told(row.ui(), row.primary_action_off("Apply", "play-setup-apply", unchanged), "Keeps the setup and starts the game again with it") {
            if same_map(&draft.map, app.session.map_name()) {
                match setup::set(app, draft.staged.clone()) {
                    Ok(()) => keep = false,
                    Err(why) => draft.error = Some(why),
                }
            } else {
                keep = false;
            }
        }
        if tips::told(row.ui(), row.action_off("Cancel", "play-setup-cancel", None), "Closes this and keeps the setup as it was") {
            keep = false;
        }
        if tips::told(row.ui(), row.action_off("Defaults", "play-setup-defaults", None), "Puts every choice back to the game's own") {
            draft.staged = Setup::default();
            draft.error = None;
        }
    });
    keep
}

/// One loadout field's list, in place of the form.
fn pick(ui: &Ui, draft: &mut Draft, field: usize, choices: &[(String, String)]) {
    let back = tips::told(ui, crate::ui::kit::button::ghost(ui, "Back", "play-setup-back"), "Goes back to the setup without choosing");
    crate::ui::kit::words::section(ui, FIELDS[field].1);
    if choices.len() > SEARCH_OVER {
        crate::ui::kit::field::TextField::new("play-setup-search", crate::ui::kit::tips::Tip::new("Search", "Shows only the choices with these letters in their name"), "Search", ui.content_region_avail()[0]).show(ui, &mut draft.query);
    }
    let current = value(&draft.staged, field).clone();
    let mut picked: Option<Option<String>> = None;
    if draft.query.trim().is_empty() && row(ui, &format!("{MODE_DEFAULT}###play-setup-default"), current.is_none()) {
        picked = Some(None);
    }
    let found = matching(choices, &draft.query);
    if found.is_empty() {
        crate::ui::kit::words::readout(ui, "Nothing matches", Some(theme::FAINT));
    } else {
        let line = crate::ui::kit::tokens::density::row_h();
        let list = format!("##play-choices-{field}");
        crate::ui::kit::pane::window::bounded(ui, &list, ui.content_region_avail()[0], line, found.len(), ROWS, || {
            for (id, label) in found {
                let active = current.as_ref() == Some(id);
                if row(ui, &format!("{label}###play-setup-choice-{id}"), active) {
                    picked = Some(Some(id.clone()));
                }
                if active && ui.is_window_appearing() {
                    ui.set_scroll_here_y(0.5);
                }
            }
        });
    }
    if let Some(id) = picked {
        set_value(&mut draft.staged, field, id);
        draft.error = None;
        draft.picking = None;
    } else if back {
        draft.picking = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Vec<(String, String)> {
        [("br", "Battle Rifle"), ("smg", "SMG"), ("br-h1", "Halo 1 Rifle")]
            .map(|(id, label)| (id.to_owned(), label.to_owned()))
            .to_vec()
    }

    #[test]
    fn each_field_is_staged_on_its_own() {
        let mut setup = Setup::default();
        for (i, (field, _)) in FIELDS.iter().enumerate() {
            set_value(&mut setup, i, Some((*field).to_owned()));
        }
        assert_eq!(setup.loadout.primary.as_deref(), Some("primary"));
        assert_eq!(setup.loadout.secondary.as_deref(), Some("secondary"));
        assert_eq!(setup.loadout.grenades.as_deref(), Some("grenades"));
        set_value(&mut setup, 1, None);
        assert_eq!(value(&setup, 1), &None);
        assert_eq!(value(&setup, 0).as_deref(), Some("primary"));
    }

    #[test]
    fn search_takes_every_word_in_any_case() {
        let all = choices();
        let ids = |query| matching(&all, query).iter().map(|c| c.0.as_str()).collect::<Vec<_>>();
        assert_eq!(ids(""), ["br", "smg", "br-h1"]);
        assert_eq!(ids("RIFLE halo"), ["br-h1"]);
        assert!(ids("sniper").is_empty());
    }

    #[test]
    fn a_draft_is_not_applied_to_another_map() {
        assert!(same_map("lockout", Some("lockout")));
        assert!(!same_map("lockout", Some("midship")));
        assert!(!same_map("lockout", None));
    }
}
