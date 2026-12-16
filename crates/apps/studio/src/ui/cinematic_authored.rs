//! A package cinematic on the Cinematics page (docs/apps/studio/cinematics.md,
//! "Package cinematics"): the New cinematic form over the game view and the
//! button that opens it (in the outline, and on an empty timeline), and the
//! inspector's lists of the shown one's camera points, cutscene flags,
//! titles and shots. Each is added at the World view, picked (World's
//! gizmo then moves it), removed or edited; a JMA becomes a shot; Save
//! writes it to the edit target. Every change goes through the command
//! layer (`CinematicAction::Author`), one undo step each, as the agent
//! API's `cinematic.*` edits do.
use std::path::PathBuf;

use dear_imgui_rs::{ChildFlags, Ui, WindowFlags};
use ::workspace::cinematic::Shot;

use crate::ui::controls;
use crate::app::cinematics::CinematicAction;
use crate::app::cinematics::authored::{self, Edit, NewForm, Pick, Template};
use crate::app::{Action, App};
use crate::theme;

fn act(a: CinematicAction) -> Action {
    Action::Cinematic(a)
}

fn author(edit: Edit) -> Action {
    act(CinematicAction::Author { name: None, edit })
}

/// A shot's length when the page adds one, ticks (three seconds).
const SHOT_TICKS: u32 = 90;
/// What a shot's length nudge moves it by, ticks (half a second).
const NUDGE: u32 = 15;

/// The World view: where it stands and its yaw, pitch and roll.
fn view(app: &App) -> ([f32; 3], [f32; 3]) {
    let c = *app.session.camera();
    (c.eye(), authored::look_at([0.0; 3], c.forward()))
}

/// A camera point where the World view stands, looking its way.
pub fn point_at_view(app: &App) -> Edit {
    let (eye, look) = view(app);
    Edit::PointAdd { name: None, position: eye, orientation: look }
}

/// A cutscene flag where the World view stands, facing its way.
pub fn flag_at_view(app: &App) -> Edit {
    let (eye, look) = view(app);
    Edit::FlagAdd { name: None, position: eye, facing: [look[0], look[1]] }
}

/// The edit that removes `pick` (a shot is not removed here: undo it).
pub fn remove(pick: Pick) -> Option<Edit> {
    match pick {
        Pick::Point(i) => Some(Edit::PointRemove(i)),
        Pick::Flag(i) => Some(Edit::FlagRemove(i)),
        Pick::Title(i) => Some(Edit::TitleRemove(i)),
        Pick::Shot(_) => None,
    }
}

/// **New cinematic**: opens the form on the page.
pub fn new_button(ui: &Ui, app: &App, id: &str, actions: &mut Vec<Action>) {
    let off = (!app.session.is_open()).then_some("Open a map to make a cinematic for it");
    if controls::action_off(ui, "New cinematic", id, off) {
        actions.push(act(CinematicAction::NewForm(Some(NewForm::default()))));
    }
}

/// The New cinematic form over the game view at `rect`: a title, the
/// templates with what each starts with, Create and Cancel.
pub fn form(ui: &Ui, app: &App, rect: [f32; 4], actions: &mut Vec<Action>) {
    let Some(form) = app.cinematics.authored.form.clone() else {
        return;
    };
    let w = rect[2].min(460.0);
    let at = [rect[0] + (rect[2] - w) * 0.5, rect[1] + 12.0];
    let size = [w, (rect[3] - 24.0).max(0.0)];
    theme::placed_pane(ui, "##cine-new-form", at, size, WindowFlags::empty(), ChildFlags::ALWAYS_USE_WINDOW_PADDING, || {
        theme::section(ui, "New cinematic");
        let map = app.session.map_name().unwrap_or("the open map");
        let target = app.edit_target();
        ui.text_wrapped(match &target {
            Some(id) => format!("For {map}. Save writes it to {id} as package source."),
            None => format!("For {map}. Save needs an edit target: pick one in the global bar."),
        });
        let mut title = form.title.clone();
        ui.set_next_item_width(-1.0);
        if ui.input_text("##cine-new-title", &mut title).hint("Title").build() {
            actions.push(act(CinematicAction::NewForm(Some(NewForm { title: title.clone(), template: form.template }))));
        }
        theme::section(ui, "Start from");
        for t in Template::ALL {
            let on = form.template == t;
            if ui.selectable_config(format!("{}##cine-new-{}", t.label(), t.id())).selected(on).build() && !on {
                actions.push(act(CinematicAction::NewForm(Some(NewForm { title: title.clone(), template: t }))));
            }
            ui.indent();
            ui.text_disabled(t.about());
            ui.unindent();
        }
        ui.spacing();
        let off = title.trim().is_empty().then_some("Type a title");
        if controls::action_off(ui, "Create", "cine-new-create", off) {
            actions.push(act(CinematicAction::New { title: title.trim().to_owned(), template: form.template }));
        }
        ui.same_line();
        if controls::ghost(ui, "Cancel", "cine-new-cancel") {
            actions.push(act(CinematicAction::NewForm(None)));
        }
    });
}

/// A text field over `value` that gives the typed text once, on Enter or
/// when it loses focus, when it differs. While not typed in it follows
/// `value` (an undo, another pick).
fn field(ui: &Ui, app: &mut App, key: &str, value: &str, hint: &str) -> Option<String> {
    let typed = app.cinematics.authored.typed.entry(key.to_owned()).or_insert_with(|| value.to_owned());
    ui.set_next_item_width(-1.0);
    let entered = ui.input_text(format!("##{key}"), typed).hint(hint).enter_returns_true(true).build();
    let left = ui.is_item_deactivated_after_edit();
    let active = ui.is_item_active();
    let text = typed.clone();
    if entered || left {
        app.cinematics.authored.typed.remove(key);
        return (text != value).then_some(text);
    }
    if !active && text != value {
        app.cinematics.authored.typed.insert(key.to_owned(), value.to_owned());
    }
    None
}

/// One row of a list: its label, picked or not; whether it was clicked.
fn row(ui: &Ui, label: &str, id: &str, on: bool) -> bool {
    ui.selectable_config(format!("{label}##{id}")).selected(on).build()
}

/// The shown package cinematic's lists and verbs, at the inspector's top.
/// Nothing for a map script.
pub fn inspector(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(i) = app.cinematic_shown_authored() else {
        return;
    };
    let doc = app.cinematics.authored.docs[i].clone();
    let picked = app.cinematics.authored.picked;
    let unsaved = app.cinematics.authored.unsaved(&doc);
    theme::section(ui, format!("{} · package cinematic", doc.title));
    let target = app.edit_target();
    let off = match (&target, unsaved) {
        (None, _) => Some("No edit target: pick one in the global bar"),
        (Some(_), false) => Some("Saved"),
        (Some(_), true) => None,
    };
    if controls::action_off(ui, "Save", "cine-auth-save", off) {
        actions.push(act(CinematicAction::Save(None)));
    }
    ui.same_line();
    ui.text_disabled(if unsaved { "unsaved" } else { "saved" });
    if let Some(why) = &app.cinematics.authored.issue {
        ui.text_colored(theme::WARN, why);
    }
    let pick = |p: Pick| act(CinematicAction::AuthorPick(Some(p)));
    let remove_picked = |ui: &Ui, id: &str, actions: &mut Vec<Action>, p: Option<Pick>| {
        if let Some(edit) = p.and_then(remove) {
            ui.same_line();
            if controls::ghost(ui, "Remove", id) {
                actions.push(author(edit));
            }
        }
    };

    if theme::fold(ui, format!("Camera points ({})", doc.points.len()), true) {
        for (k, p) in doc.points.iter().enumerate() {
            if row(ui, &p.name, &format!("cine-auth-pt-{k}"), picked == Some(Pick::Point(k))) {
                actions.push(pick(Pick::Point(k)));
            }
        }
        if controls::ghost(ui, "+ Point at view", "cine-auth-pt-add") {
            actions.push(author(point_at_view(app)));
        }
        remove_picked(ui, "cine-auth-pt-rm", actions, picked.filter(|p| matches!(p, Pick::Point(_))));
    }

    if theme::fold(ui, format!("Cutscene flags ({})", doc.flags.len()), false) {
        for (k, f) in doc.flags.iter().enumerate() {
            if row(ui, &f.name, &format!("cine-auth-flag-{k}"), picked == Some(Pick::Flag(k))) {
                actions.push(pick(Pick::Flag(k)));
            }
        }
        if controls::ghost(ui, "+ Flag at view", "cine-auth-flag-add") {
            actions.push(author(flag_at_view(app)));
        }
        remove_picked(ui, "cine-auth-flag-rm", actions, picked.filter(|p| matches!(p, Pick::Flag(_))));
    }

    if theme::fold(ui, format!("Titles ({})", doc.titles.len()), false) {
        for (k, t) in doc.titles.iter().enumerate() {
            let label = format!("{}  {}", super::clock(t.tick), if t.text.is_empty() { &t.name } else { &t.text });
            if row(ui, &label, &format!("cine-auth-title-{k}"), picked == Some(Pick::Title(k))) {
                actions.push(pick(Pick::Title(k)));
            }
        }
        if controls::ghost(ui, "+ Title at playhead", "cine-auth-title-add") {
            let tick = Some(app.cinematics.playhead.min(doc.ticks()));
            actions.push(author(Edit::TitleSet { index: None, name: None, text: Some(String::new()), tick, seconds: None }));
        }
        if let Some(Pick::Title(k)) = picked
            && let Some(t) = doc.titles.get(k)
        {
            remove_picked(ui, "cine-auth-title-rm", actions, picked);
            if let Some(text) = field(ui, app, &format!("cine-auth-title-text-{k}"), &t.text, "What the title says") {
                actions.push(author(Edit::TitleSet { index: Some(k), name: None, text: Some(text), tick: None, seconds: None }));
            }
            if controls::ghost(ui, "Move to playhead", "cine-auth-title-tick") {
                let tick = Some(app.cinematics.playhead.min(doc.ticks()));
                actions.push(author(Edit::TitleSet { index: Some(k), name: None, text: None, tick, seconds: None }));
            }
        }
    }

    if theme::fold(ui, format!("Shots ({})", doc.shots.len()), true) {
        for (k, s) in doc.shots.iter().enumerate() {
            let label = match s {
                Shot::Cut { point, ticks, travel: 0 } => format!("{k}  cut to {point}  {}", super::clock(*ticks)),
                Shot::Cut { point, ticks, travel } => {
                    format!("{k}  travel to {point}  {} ({travel} travel)", super::clock(*ticks))
                }
                Shot::Animation { source, keys, .. } => format!("{k}  {source}  {}", super::clock(keys.len() as u32)),
            };
            if row(ui, &label, &format!("cine-auth-shot-{k}"), picked == Some(Pick::Shot(k))) {
                actions.push(pick(Pick::Shot(k)));
            }
        }
        // A cut to the picked point, else the last one, after the picked shot.
        let point = match picked {
            Some(Pick::Point(k)) => doc.points.get(k),
            _ => doc.points.last(),
        };
        let after = match picked {
            Some(Pick::Shot(k)) => Some(k),
            _ => None,
        };
        let off = point.is_none().then_some("Add a camera point first");
        if controls::action_off(ui, "+ Cut", "cine-auth-shot-add", off)
            && let Some(p) = point
        {
            let shot = Shot::Cut { point: p.name.clone(), ticks: SHOT_TICKS, travel: 0 };
            actions.push(author(Edit::ShotAdd { after, shot }));
        }
        if let Some(Pick::Shot(k)) = picked
            && let Some(Shot::Cut { ticks, .. }) = doc.shots.get(k)
        {
            for (label, id, to) in [
                ("-0.5s", "cine-auth-shot-less", ticks.saturating_sub(NUDGE).max(1)),
                ("+0.5s", "cine-auth-shot-more", ticks.saturating_add(NUDGE)),
            ] {
                ui.same_line();
                if controls::ghost(ui, label, id) && to != *ticks {
                    actions.push(author(Edit::ShotSet { index: k, ticks: Some(to), travel: None }));
                }
            }
        }
        // A JMA's camera as a shot, in the picked flag's frame when one is.
        let anchor = match picked {
            Some(Pick::Flag(k)) => doc.flags.get(k).map(|f| f.name.clone()),
            _ => None,
        };
        let path = app.cinematics.authored.typed.get("cine-auth-jma").cloned().unwrap_or_default();
        let mut typed = path.clone();
        ui.set_next_item_width(-1.0);
        if ui.input_text("##cine-auth-jma", &mut typed).hint("Path to a .jma").build() {
            app.cinematics.authored.typed.insert("cine-auth-jma".into(), typed.clone());
        }
        let off = typed.trim().is_empty().then_some("Type the path to a .jma");
        let label = match &anchor {
            Some(flag) => format!("Import JMA at {flag}"),
            None => "Import JMA".to_owned(),
        };
        if controls::action_off(ui, &label, "cine-auth-jma-import", off) {
            actions.push(act(CinematicAction::ImportShot { file: PathBuf::from(typed.trim()), anchor }));
        }
    }
}

/// The right-click menu of a package cinematic's handle in World `id`:
/// remove the picked point or flag, or add one at the view.
pub fn world_menu(ui: &Ui, app: &mut App, id: &str) {
    let Some(_menu) = crate::ui::controls::begin_popup_below(ui, id) else {
        return;
    };
    let picked = app.cinematics.authored.picked;
    let mut actions = Vec::new();
    if let Some(edit) = picked.filter(|p| matches!(p, Pick::Point(_) | Pick::Flag(_))).and_then(remove)
        && ui.selectable_config("Remove").build()
    {
        actions.push(author(edit));
    }
    if ui.selectable_config("Add a camera point at the view").build() {
        actions.push(author(point_at_view(app)));
    }
    if ui.selectable_config("Add a cutscene flag at the view").build() {
        actions.push(author(flag_at_view(app)));
    }
    for a in actions {
        app.dispatch(a);
    }
}
