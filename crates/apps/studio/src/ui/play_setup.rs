//! Play setup: the open map's sandbox and, on a multiplayer map, its
//! starting loadout (`crate::play::setup`), from the toolbar's **Played
//! as**. The popup stages its picks; only Apply hands them over, which
//! restarts the editor game.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::setup::{self, Sandbox, Setup, loadout};
use crate::ui::kit::{self, button::{Button, Tone}, dialog::Dialog, field::Combo, form::dialog_row, icon::Icon,
    layout::{self, Area, Pad, Stick}, row::Row,
    tips::Tip, tokens::{size, space}, words};
use super::open_parts;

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
const WEAPONS: &str = "Choose a weapon###play-setup-weapons";

/// Stable id and display name of each choice, per field of [`FIELDS`].
type Choices = [Vec<(String, String)>; 3];

/// What the open popup holds. Read once as it opens.
struct Draft {
    /// The map it was read for; never applied to another.
    map: String,
    saved: Setup,
    staged: Setup,
    multiplayer: bool,
    /// The loadout field whose picker is open over the form.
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

/// The choices whose name or id holds every word of `query`.
fn matching<'a>(choices: &'a [(String, String)], query: &str) -> Vec<&'a (String, String)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    choices
        .iter()
        .filter(|(id, label)| {
            let label = label.to_lowercase();
            words.iter().all(|w| label.contains(w.as_str()) || id.contains(w.as_str()))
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
    if let Some(_popup) = super::kit::menu::form_popup(ui, LIST) {
        body(ui, app, map);
    }
}

fn sized(ui: &Ui) {
    let margin = space::dialog_margin();
    let room = Area::here(ui, ui.io().display_size()).pad(Pad { right: margin, bottom: margin, ..Pad::default() });
    let size = room.stick(Stick::TopLeft, [size::EMPTY_WIDTH, room.height()]).size().map(|side| side.max(1.0));
    kit::popup_anchor::next_popup_size([size[0], 0.0], size);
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
        let keep = form(ui, app, &mut draft, choices);
        if draft.multiplayer
            && draft.picking.is_none()
            && let Some((field, query)) = crate::paint_probe::pose::weapon()
            && choices[field].len() > SEARCH_OVER
        {
            draft.picking = Some(field);
            draft.query = query;
        }
        if keep && let Some(field) = draft.picking {
            pick(ui, &mut draft, field, &choices[field]);
        }
        keep
    });
    app.dialogs.show("play-setup", keep);
    if keep {
        DRAFT.with(|d| *d.borrow_mut() = Some(draft));
    } else {
        ui.close_current_popup();
    }
}

/// The staged setup. False closes the popup.
fn form(ui: &Ui, app: &mut App, draft: &mut Draft, choices: &Choices) -> bool {
    let labels = Sandbox::ALL.map(|s| s.label());
    let selected = Sandbox::ALL.iter().position(|s| s == &draft.staged.sandbox).unwrap_or(labels.len());
    dialog_row(ui, "Sandbox", |width| {
        let tip = Tip::new("Sandbox", "Chooses the rules and equipment for this level");
        if let Some(i) = Combo::new("play-setup-sandbox", tip, draft.staged.sandbox.label(), width).choose(ui, &labels, selected) {
            draft.staged.sandbox = Sandbox::ALL[i].clone();
            draft.error = None;
        }
    });
    dialog_row(ui, "Physics", |width| {
        let now = draft.staged.sandbox.physics();
        let on = setup::PHYSICS.iter().position(|(id, _)| *id == now).unwrap_or(setup::PHYSICS.len());
        let shown = setup::PHYSICS.get(on).map_or(now.as_str(), |p| p.1);
        let tip = Tip::new("Physics", setup::PHYSICS_DOES);
        if let Some(i) = Combo::new("play-setup-physics", tip, shown, width).choose(ui, &setup::PHYSICS.map(|p| p.1), on) {
            match draft.staged.sandbox.with_physics(setup::PHYSICS[i].0) {
                Ok(sandbox) => (draft.staged.sandbox, draft.error) = (sandbox, None),
                Err(why) => draft.error = Some(why),
            }
        }
    });
    let mix = dialog_row(ui, "", |_| {
        Button::new("sandbox-mix", "Mix sources…", "Chooses each part for multiplayer and campaign").tone(Tone::Link).show(ui)
    });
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
        words::section(ui, "Starting loadout");
        for (i, (field, label)) in FIELDS.iter().enumerate() {
            dialog_row(ui, label, |width| {
                let current = value(&draft.staged, i).as_deref();
                let full = name(&choices[i], current);
                let tip = Tip::new(label, "Chooses what the player starts with");
                let id = format!("play-setup-{field}");
                if choices[i].len() > SEARCH_OVER {
                    if kit::form::picker(ui, &id, tip, full, width, None) {
                        draft.picking = Some(i);
                        draft.query.clear();
                    }
                } else {
                    let labels: Vec<_> = std::iter::once(MODE_DEFAULT).chain(choices[i].iter().map(|c| c.1.as_str())).collect();
                    let at = choices[i].iter().position(|c| Some(c.0.as_str()) == current).map_or(0, |n| n + 1);
                    if let Some(n) = Combo::new(&id, tip, full, width).choose(ui, &labels, at) {
                        set_value(&mut draft.staged, i, n.checked_sub(1).map(|j| choices[i][j].0.clone()));
                        draft.error = None;
                    }
                }
            });
        }
        words::note(ui, "Scripted game modes can override the loadout.", None);
    }
    if draft.staged.sandbox != Sandbox::Native {
        words::note(ui, "This sandbox needs a clean level and its imported tags. It uses the level spawn and leaves live edits off.", None);
    }
    let unchanged = (draft.staged == draft.saved).then_some("No changes");
    if let Some(why) = &draft.error {
        words::note(ui, why, Some(kit::tokens::ERROR));
    } else if unchanged.is_none() {
        words::note(ui, "Apply ends this game. Live World starts it again.", None);
    }
    loadout_buttons(ui, app, draft, unchanged, ui.content_region_avail()[0])
}

fn loadout_buttons(ui: &Ui, app: &mut App, draft: &mut Draft, unchanged: Option<&str>, width: f32) -> bool {
    let buttons = [
        Button::new("play-setup-apply", "Apply", "Keeps the set-up and restarts the game").tone(Tone::Primary).off(unchanged),
        Button::new("play-setup-cancel", "Cancel", "Closes without changing the set-up"),
        Button::new("play-setup-defaults", "Defaults", "Goes back to the game's own choices").tone(Tone::Ghost)
            .off((draft.staged == Setup::default()).then_some("These are the game's own choices")),
    ];
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    let mut keep = true;
    layout::flow(ui, width, [space::edge(); 2], &sizes, |index, area| {
        if !buttons[index].width(area.width()).show(ui) {
            return;
        }
        match index {
            0 => {
                if same_map(&draft.map, app.session.map_name()) {
                    match setup::set(app, draft.staged.clone()) {
                        Ok(()) => keep = false,
                        Err(why) => draft.error = Some(why),
                    }
                } else {
                    keep = false;
                }
            }
            2 => {
                draft.staged = Setup::default();
                draft.error = None;
            }
            _ => keep = false,
        }
    });
    keep
}

/// Keep the mode's own choice separate from explicit settings such as
/// Map Default. The cursor moves through choices only, skipping headings.
fn pick(ui: &Ui, draft: &mut Draft, field: usize, choices: &[(String, String)]) {
    let mut open = true;
    let title = format!("Choose a {} weapon", FIELDS[field].0);
    Dialog::new(WEAPONS).title(&title).preview().show(ui, &mut open, |list| {
        crate::paint_probe::pose::weapon_drawn();
        let mut picked = None;
        list.body(|| layout::column(ui, |column| {
            column.gap(space::edge());
            if column.put(|_| list.search("play-setup-search", "Find a tag", &mut draft.query)) {
                list.select(0);
            }
            let found = matching(choices, &draft.query);
            let default = draft.query.trim().is_empty();
            let count = found.len() + usize::from(default);
            let current = value(&draft.staged, field).as_deref();
            let start = found.iter().position(|c| Some(c.0.as_str()) == current).map_or(0, |i| i + usize::from(default));
            let at = Cell::new(list.cursor(count, start));
            let default_choice = default.then_some(("play-setup-default", MODE_DEFAULT));
            if let Some(index) = crate::paint_probe::pose::pick(true,
                default_choice.into_iter().chain(found.iter().map(|c| (c.0.as_str(), c.1.as_str()))))
            {
                at.set(index);
            }
            let is_weapon = |id: &str| !matches!(id, "none" | "random" | "map_default");
            let groups = usize::from(default || found.iter().any(|c| !is_weapon(&c.0))) +
                usize::from(found.iter().any(|c| is_weapon(&c.0)));
            list.note(crate::app::frame::plural(count, "choice", "choices"));
            if count == 0 {
                column.put(|_| words::muted(ui, "No weapons match"));
                return;
            }
            let rows = count + groups;
            column.put(|_| list.preview(list.list_height(rows).max(size::dialog_cap()), |_| list.list("##play-choices", rows, false, || {
                if default {
                    kit::row::group(ui, "Game settings");
                    if list.pick(Row::new("play-setup-default", MODE_DEFAULT).does("Keeps the game mode's own choice"), at.get() == 0) {
                        at.set(0);
                    }
                }
                let mut last = default.then_some(false);
                for (n, (id, label)) in found.iter().copied().enumerate() {
                    let weapon = is_weapon(id);
                    if last != Some(weapon) {
                        kit::row::group(ui, if weapon { "Weapons" } else { "Game settings" });
                        last = Some(weapon);
                    }
                    let i = n + usize::from(default);
                    let key = format!("play-setup-choice-{id}");
                    let row = Row::new(&key, label).does("Selects this starting choice")
                        .icon(if weapon { Icon::Weapon } else { Icon::Rules });
                    if list.pick(row, at.get() == i) { at.set(i); }
                }
            }), |width| {
                let choice = at.get().checked_sub(usize::from(default)).map(|n| found[n]);
                let label = choice.map_or(MODE_DEFAULT, |(_, label)| label);
                let weapon = choice.filter(|(id, _)| is_weapon(id));
                let shot = kit::card::Shot {
                    id: "play-setup-preview",
                    tip: Tip::new(label, "Shows this starting choice"),
                    note: "",
                    picture: None,
                    icon: if weapon.is_some() { Icon::Weapon } else { Icon::Rules },
                    off: None,
                };
                let path = weapon.and_then(|(id, _)| rules::weapons::LIST.iter().find(|w| w.name == id.as_str())).map(|stock| stock.path);
                let kind = if path.is_some() { "Stock tag" } else { "" };
                if open_parts::detail(ui, width, shot, kind, path).hovered {
                    list.accept_on_double_click();
                }
            }));
            list.select(at.get());
            picked = Some(at.get().checked_sub(usize::from(default)).map(|n| found[n].0.clone()));
        }));
        match list.action("play-setup-pick", "Use it", false, picked.is_none().then_some("Find a weapon first")) {
            Some(true) => {
                if let Some(id) = picked {
                    set_value(&mut draft.staged, field, id);
                    draft.error = None;
                }
                true
            }
            hit => hit.is_some(),
        }
    });
    if !open { draft.picking = None; }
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
    fn play_setup_fields_share_one_grid_in_both_themes() {
        use crate::{headless::{Headless, ONE_CONTEXT}, layout_check, theme};
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        for width in [1000.0, 1440.0] {
            for palette in [theme::Theme::Dark, theme::Theme::Light] {
                let _shot = theme::photograph(palette);
                let size = [width, 800.0];
                let Ok(mut h) = Headless::new(size, 1.0) else { return };
                let mut app = App::new();
                let mut draft = Draft {
                    map: "example".into(), saved: Setup::default(), staged: Setup::default(),
                    multiplayer: true, picking: None, query: String::new(), error: None,
                };
                let choices = read_choices();
                for _ in 0..3 {
                    h.draw(|ui| {
                        kit::begin_frame(ui);
                        ui.window("Setup harness").build(|| {
                            if !ui.is_popup_open(LIST) { ui.open_popup(LIST); }
                            sized(ui);
                            if let Some(_popup) = kit::menu::form_popup(ui, LIST) {
                                assert!(form(ui, &mut app, &mut draft, &choices));
                            }
                        });
                        kit::end_frame(ui);
                    }).unwrap();
                }
                let audit = kit::audit::forms();
                audit.assert_aligned();
                let fields: Vec<_> = audit.rows.iter().filter(|r| !r.1.is_empty()).collect();
                assert_eq!(fields.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["Sandbox", "Physics", "Primary", "Secondary", "Grenades"]);
                for (_, label, _, edges, actual) in fields {
                    assert!((actual[1] - edges[1]).abs() <= 1.0, "{label}: {actual:?} vs {edges:?}");
                }
                assert!(draft.error.is_none());
                let found: Vec<_> = layout_check::check(&h.scene.items, &h.scene.windows, size).into_iter()
                    .chain(layout_check::check_items(&h.scene.items, &h.scene.windows))
                    .filter(|f| f.window.starts_with("##Popup")).collect();
                assert!(found.is_empty(), "{palette:?} {width}: {found:#?}");
            }
        }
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
        assert_eq!(ids("br-h1 halo"), ["br-h1"]);
        assert!(ids("sniper").is_empty());
    }

    #[test]
    fn a_loadout_keeps_saved_values_visible_when_no_choice_matches() {
        let all = choices();
        assert_eq!(name(&all, None), MODE_DEFAULT);
        assert_eq!(name(&all, Some("br")), "Battle Rifle");
        assert_eq!(name(&all, Some("unknown")), "unknown");
    }

    #[test]
    fn a_draft_is_not_applied_to_another_map() {
        assert!(same_map("lockout", Some("lockout")));
        assert!(!same_map("lockout", Some("midship")));
        assert!(!same_map("lockout", None));
    }
}
