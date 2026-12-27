//! Play setup: the open map's sandbox and, on a multiplayer map, its
//! starting loadout (`crate::play::setup`). Playtest has a button for it
//! and the toolbar's **Played as** a row. The popup stages its picks; only
//! Apply hands them over, which restarts the editor game.
//!
//! A caller that draws it twice in one window wraps each in `Ui::push_id`.

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use super::controls;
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
    /// The button it opened from, so two callers do not share picks.
    owner: dear_imgui_rs::Id,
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
    /// The loadout's choices, read as the popup opens (and once for a
    /// tooltip shown before that), never each frame.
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

/// The button's words.
fn summary(setup: &Setup) -> String {
    let custom = if setup.loadout == loadout::Loadout::default() {
        ""
    } else {
        " + loadout"
    };
    format!("Setup: {}{custom}", setup.sandbox.label())
}

/// Every choice in effect, one a line.
fn describe(setup: &Setup, choices: &Choices) -> String {
    let mut out = format!("Sandbox: {}", setup.sandbox.label());
    if setup.loadout != loadout::Loadout::default() {
        for (i, (_, label)) in FIELDS.iter().enumerate() {
            out.push_str(&format!("\n{label}: {}", name(&choices[i], value(setup, i).as_deref())));
        }
    }
    out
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

/// The popup's list, as `controls::menu` names it.
const LIST: &str = "##play-setup-list";

/// The popup by itself, under the part just drawn, for the toolbar's
/// **Played as**: it opens when `shell.dialog` or a row there asks.
pub(super) fn popup(ui: &Ui, app: &mut App) {
    let Some(map) = app.session.map_name().map(str::to_owned) else { return };
    let owner = ui.get_id("play-setup");
    // The request stands until the popup has lived through a frame: a pane
    // that appears takes the focus, which puts a popup away.
    if !ui.is_window_appearing() && app.dialogs.wanted("play-setup") == Some(true) {
        if ui.is_popup_open(LIST) {
            app.dialogs.take_want_if("play-setup", true);
        } else {
            controls::open_popup_below(ui, LIST);
        }
    }
    if !ui.is_popup_open(LIST) {
        return put_away(app, owner);
    }
    sized(ui);
    if let Some(_popup) = super::kit::menu::popup(ui, LIST) {
        body(ui, app, map, owner);
    }
}

fn sized(ui: &Ui) {
    let screen = ui.io().display_size();
    let width = WIDTH.min(screen[0] - 16.0).max(200.0);
    controls::next_popup_size([width, 0.0], [width, (screen[1] * 0.8).max(200.0)]);
}

/// The popup of `owner` is not open: its picks go.
fn put_away(app: &mut App, owner: dear_imgui_rs::Id) {
    if DRAFT.with(|d| d.borrow().as_ref().is_some_and(|draft| draft.owner == owner)) {
        DRAFT.with(|d| *d.borrow_mut() = None);
        app.dialogs.show("play-setup", false);
        app.dialogs.take_want_if("play-setup", false);
    }
}

/// The Play setup button and its popup.
pub(super) fn button(ui: &Ui, app: &mut App) {
    let Some(map) = app.session.map_name().map(str::to_owned) else {
        tips::told(ui, controls::action_off(ui, "Setup", "play-setup", Some("Open a map first")), "Chooses the sandbox and the weapons a player starts with");
        return;
    };
    let owner = ui.get_id("play-setup");
    // New dock windows take focus as they appear, which can dismiss a
    // popup opened earlier in the same frame. Keep the request queued
    // until its host is settled, including in a fresh shell.capture.
    if !ui.is_window_appearing() && app.dialogs.take_want_if("play-setup", true) {
        ui.open_popup(LIST);
    }
    let current = setup::current(app);
    // The menu adds its chevron and padding to the words.
    let room = (ui.content_region_avail()[0] - 32.0).clamp(48.0, 220.0);
    let text = if ui.content_region_avail()[0] < 500.0 {
        "Setup".to_owned()
    } else {
        controls::fit_text(ui, &summary(&current), room)
    };
    sized(ui);
    let Some(_popup) = controls::menu(ui, &text, "play-setup", "") else {
        put_away(app, owner);
        // No popup was begun, so the button is still the last item.
        if ui.is_item_hovered() {
            let tip = CHOICES.with(|c| describe(&current, c.borrow_mut().get_or_insert_with(read_choices)));
            tips::says(ui, tip);
        }
        return;
    };
    body(ui, app, map, owner);
}

/// What the open popup draws.
fn body(ui: &Ui, app: &mut App, map: String, owner: dear_imgui_rs::Id) {
    if app.dialogs.take_want_if("play-setup", false) {
        ui.close_current_popup();
        app.dialogs.show("play-setup", false);
        DRAFT.with(|d| *d.borrow_mut() = None);
        return;
    }
    app.dialogs.show("play-setup", true);
    let _dense = theme::density(ui, theme::Density::Compact);
    let held = DRAFT.with(|d| d.borrow_mut().take()).filter(|d| d.owner == owner);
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
                owner,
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
    controls::ListRow::new(label, selected).keep_open().draw(ui)
}

/// The staged setup. False closes the popup.
fn form(ui: &Ui, app: &mut App, draft: &mut Draft, choices: &Choices) -> bool {
    theme::section(ui, "Sandbox");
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
    if draft.multiplayer {
        theme::section(ui, "Starting loadout");
        let column = controls::field_column(ui, &FIELDS.map(|(_, label)| (label, "")));
        for (i, (field, label)) in FIELDS.iter().enumerate() {
            controls::field_row(ui, label, "", column, |width| {
                let full = name(&choices[i], value(&draft.staged, i).as_deref());
                let shown = controls::fit_text(ui, full, (width - 36.0).max(40.0));
                let tip = (shown != full).then(|| full.to_owned());
                let clicked = controls::picker(ui, &shown, &format!("play-setup-{field}"));
                if let Some(tip) = tip {
                    tips::says(ui, tip);
                }
                if clicked {
                    draft.picking = Some(i);
                    draft.query.clear();
                }
            });
        }
        controls::note(ui, "Scripted game modes can override the loadout.", Some(theme::FAINT));
    }
    ui.separator();
    if draft.staged.sandbox != Sandbox::Native {
        ui.text_wrapped(
            "A different sandbox needs a clean map and its imported tags. That build uses the level spawn and leaves live map edits off.",
        );
    }
    ui.text_wrapped("Apply ends this map’s editor game. Live World starts it again.");
    if let Some(why) = &draft.error {
        controls::note(ui, why, Some(theme::FAINT));
    }
    let unchanged = (draft.staged == draft.saved).then_some("Nothing changed");
    let mut keep = true;
    controls::action_group(ui, |row| {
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
    let back = tips::told(ui, controls::ghost(ui, "Back", "play-setup-back"), "Goes back to the setup without choosing");
    theme::section(ui, FIELDS[field].1);
    if choices.len() > SEARCH_OVER {
        ui.set_next_item_width(ui.content_region_avail()[0]);
        tips::told(ui, ui.input_text("##play-setup-search", &mut draft.query).hint("Search").build(), "Search: shows only the choices with these letters in their name");
    }
    let current = value(&draft.staged, field).clone();
    let mut picked: Option<Option<String>> = None;
    if draft.query.trim().is_empty() && row(ui, &format!("{MODE_DEFAULT}###play-setup-default"), current.is_none()) {
        picked = Some(None);
    }
    let found = matching(choices, &draft.query);
    if found.is_empty() {
        controls::readout(ui, "Nothing matches", Some(theme::FAINT));
    } else {
        let line = theme::row_h();
        let list = format!("##play-choices-{field}");
        theme::bounded_list(ui, &list, ui.content_region_avail()[0], line, found.len(), ROWS, || {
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
    fn the_summary_says_when_a_loadout_is_set() {
        let mut setup = Setup {
            sandbox: Sandbox::Halo3,
            ..Setup::default()
        };
        assert_eq!(summary(&setup), format!("Setup: {}", Sandbox::Halo3.label()));
        set_value(&mut setup, 2, Some("frag".to_owned()));
        assert_eq!(summary(&setup), format!("Setup: {} + loadout", Sandbox::Halo3.label()));
    }

    #[test]
    fn the_tooltip_lists_every_choice_of_a_set_loadout() {
        let all = [choices(), choices(), Vec::new()];
        let mut setup = Setup::default();
        assert_eq!(describe(&setup, &all), format!("Sandbox: {}", setup.sandbox.label()));
        set_value(&mut setup, 0, Some("br".to_owned()));
        set_value(&mut setup, 2, Some("unknown".to_owned()));
        let tip = describe(&setup, &all);
        assert!(
            tip.ends_with("\nPrimary: Battle Rifle\nSecondary: Game mode default\nGrenades: unknown"),
            "{tip}"
        );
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
