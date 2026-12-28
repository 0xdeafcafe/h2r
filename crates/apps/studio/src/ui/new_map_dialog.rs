//! File > New. The level form and its build live on App, including while
//! another kind is in front. See docs/apps/studio/editor-scenario.md.
use std::cell::OnceCell;

use dear_imgui_rs::Ui;
use starter_map::{Kind, Mode, Template};

use super::kit::{self, button::{Button, Tone}, dialog::{Body, Dialog, Foot}, icon::Icon, row::Row, tips::Tip, words};
use super::map_list::MapListUi;
use crate::app::new_map::{self, NewMapForm};
use crate::app::{Action, App, rules_edit, working_package};
use crate::viewport::Gpu;

pub(super) const POPUP: &str = "New###new-map";
const SOURCE: &str = "Start from###new-map-source-list";
const REPLACES: bool = App::REPLACE_LEVEL;
pub(super) const ROUTES: [(&str, Icon, &str); 8] = [
    ("Level", Icon::Level, "Builds a level in its own package and opens it"),
    ("Tag", Icon::Layers, "Creates a tag in a package"),
    ("Picture", Icon::Picture, "Opens the picture editor to choose a source"),
    ("Sound", Icon::Sound, "Opens an empty sound mix"),
    ("Voice", Icon::Mic, "Opens a voice to make a new line"),
    ("Game type", Icon::Rules, "Opens a new game type in the rules editor"),
    ("Cinematic", Icon::Film, "Opens the shot editor for this level"),
    ("Package", Icon::Package, "Creates a local package and saves future changes there"),
];

const KINDS: [(Kind, &str, &str); 2] = [
    (Kind::Multiplayer, "Multiplayer", "Player starts, goals and equipment"),
    (Kind::Campaign, "Campaign", "The player's start, a squad and firing positions"),
];

thread_local! {
    static STARTERS: OnceCell<Vec<(&'static str, Template)>> = const { OnceCell::new() };
}

fn short(description: &str) -> &str {
    description.split_once(". ").map_or(description.trim_end_matches('.'), |(first, _)| first)
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Slayer => "Slayer",
        Mode::Ctf => "Capture the flag",
        Mode::Assault => "Assault",
        Mode::Oddball => "Oddball",
        Mode::King => "King of the hill",
        Mode::Juggernaut => "Juggernaut",
        Mode::Territories => "Territories",
    }
}

fn mode_reason(chosen: &Template, modes: &[Mode]) -> Option<String> {
    if modes.is_empty() {
        return Some("Choose at least one game type".into());
    }
    starter_map::Census::of_template(&chosen.multiplayer)
        .map_err(|why| why.to_string()).and_then(|c| c.covers(modes)).err()
}

fn source(ui: &Ui, app: &App, form: &mut NewMapForm, starters: &[(&'static str, Template)],
          pictures: &mut MapListUi, gpu: &mut Gpu<'_>, open: &mut bool) {
    Dialog::new(SOURCE).show(ui, open, |list| {
        let mut picked = None;
        list.body(|| {
            if list.search("new-map-search", "Find a starter or source level", &mut form.query) {
                list.select(0);
            }
            let query = form.query.to_lowercase();
            let matches: Vec<_> = starters.iter().filter(|(_, t)| {
                let text = format!("{} {} {}", t.title, t.common(form.kind).base, t.description).to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            }).collect();
            let initial = matches.iter().position(|s| s.0 == form.template).unwrap_or_default();
            let mut at = list.cursor(matches.len(), initial);
            list.list("##starters", matches.len(), false, || {
                for (i, (name, t)) in matches.iter().copied().enumerate() {
                    let base = t.common(form.kind).base;
                    let image = app.starter_picture(base).and_then(|p| pictures.picture(gpu, &format!("new-base-{base}"), &p));
                    let id = format!("new-map-starter-{name}");
                    let row = Row::new(&id, &t.title).picture(image).icon(Icon::Level).note(base).does(short(&t.description));
                    if list.pick(row, at == i) { at = i; }
                }
            });
            list.select(at);
            picked = matches.get(at).map(|s| s.0);
            if picked.is_none() { list.note("No starters match"); }
        });
        match list.action("starter", "Choose", false, picked.is_none().then_some("Choose a starter")) {
            Some(true) => {
                if let Some(name) = picked.filter(|name| *name != form.template) {
                    form.template = name;
                    form.modes = None;
                }
                true
            }
            hit => hit.is_some(),
        }
    });
}

fn level(ui: &Ui, d: &Body<'_>, app: &App, form: &mut NewMapForm, pictures: &mut MapListUi,
         gpu: &mut Gpu<'_>) -> (Option<String>, bool) {
    d.input("Name", "new-map-name", Tip::new("Name", "The level name in the game's menus"), "Hill", &mut form.title, None);
    let name = starter_map::template::map_name(&form.title);
    let there = form.look_up(&app.data_root(), name.as_deref().unwrap_or_default()).cloned();
    if let Some(there) = there.as_ref().filter(|_| REPLACES) {
        d.ask(&format!("{} already exists.", there.title),
            &format!("Replacing it removes {}. File > Bring back the replaced map swaps the two.", there.holds));
        kit::tips::told(ui, kit::button::flip_setting(ui, &format!("Replace {}", there.title), "new-map-replace", &mut form.replace),
            "Keeps the old level aside and builds the new one in its place");
    }
    let replaces = REPLACES && there.is_some() && form.replace;
    let taken = there.as_ref().filter(|_| !replaces).map(|t| t.title.as_str());
    let mut reason = build_reason(&form.title, name.is_ok(), taken, None)
        .or_else(|| name.as_deref().ok().filter(|_| replaces).and_then(|n| app.replace_refusal(n)));
    d.form("Kind", |_| {
        let at = KINDS.iter().position(|k| k.0 == form.kind).unwrap_or_default();
        if let Some(i) = kit::tabs::segmented_tips(ui, &KINDS.map(|k| k.1), &KINDS.map(|k| k.2), "new-map-kind", at) {
            form.kind = KINDS[i].0;
        }
    });
    STARTERS.with(|cell| {
        let starters = cell.get_or_init(|| starter_map::TEMPLATES.iter()
            .filter_map(|(name, _)| Template::named(name).ok().map(|t| (*name, t))).collect());
        let Some((_, chosen)) = starters.iter().find(|(name, _)| *name == form.template) else {
            reason = Some("The starter could not be read".into());
            return;
        };
        let base = chosen.common(form.kind).base;
        let mut pick = d.form("Start from", |_| {
            let hit = kit::button::picker(ui, &chosen.title, "new-map-source");
            kit::tips::says(ui, "Choose a starter and the level it takes its tags from");
            hit
        });
        d.form("", |width| {
            if let Some(pic) = app.starter_picture(base)
                && let Some(id) = pictures.picture(gpu, &format!("new-base-{base}"), &pic) {
                let w = width.min(144.0);
                pick |= kit::card::Shot {
                    id: "new-base", tip: Tip::new(base, short(&chosen.description)), note: "",
                    picture: Some((id, [pic.width, pic.height])), icon: Icon::Level, off: None,
                }.alone(ui, [w, w * 0.5625]).clicked;
            }
            words::body(ui, format!("Source level · {base}"));
            words::note(ui, short(&chosen.description), None);
        });
        if form.kind == Kind::Multiplayer {
            let modes = form.modes.get_or_insert_with(|| chosen.multiplayer.modes.clone());
            d.form("Made for", |width| {
                let labels = modes.iter().copied().map(mode_name).collect::<Vec<_>>().join(", ");
                let preview = if labels.is_empty() { "Choose game types" } else { &labels };
                if let Some(_popup) = kit::field::combo(ui, "new-modes", preview, width) {
                    for &mode in &chosen.multiplayer.modes {
                        let mut on = modes.contains(&mode);
                        let tip = Tip::new(mode_name(mode), "Includes this game type in the level");
                        if kit::button::check(ui, &format!("new-mode-{}", mode.name()), &tip, &mut on, false, None) {
                            if on { modes.push(mode); } else { modes.retain(|m| *m != mode); }
                        }
                    }
                }
            });
            reason = reason.take().or_else(|| mode_reason(chosen, modes));
            d.form("Includes", |_| words::body(ui, format!("{} starts, {} goals and {} equipment spawners",
                chosen.multiplayer.spawns.len(), chosen.multiplayer.flags.len(), chosen.multiplayer.items.len())));
        } else {
            d.note(new_map::holds_line(chosen, form.kind));
        }
        reason = reason.take().or_else(|| app.new_map_refusal_for(chosen, form.kind));
        if pick { form.query.clear(); }
        let mut open = pick || ui.is_popup_open(SOURCE);
        source(ui, app, form, starters, pictures, gpu, &mut open);
    });
    if let Ok(n) = name {
        d.form("Saves to", |_| words::body(ui, format!("maps/{n}/")));
    }
    if let Some(e) = app.new_map_error() {
        super::states::failed(ui, "The level was not built", e);
    }
    (reason, replaces)
}

/// The same first step appears under the starters and on the disabled button.
/// `taken` is the map that has the name, while it is not to be replaced.
fn build_reason(title: &str, valid: bool, taken: Option<&str>, refusal: Option<&str>) -> Option<String> {
    if title.trim().is_empty() {
        Some("Enter a level name".into())
    } else if !valid {
        Some("Start with a letter and use up to 31 letters, digits, spaces, underscores or hyphens".into())
    } else if let Some(map) = taken {
        Some(if REPLACES {
            format!("Give it another name, or replace {map}")
        } else {
            format!("Give it another name, or delete {map} on Home first")
        })
    } else {
        refusal.map(|why| crate::ui::kit::tips::tooltip(why.trim_end_matches('.')))
    }
}

/// Rules and voices already have named starters. Keep their choices when
/// visiting another kind, independently of the level source search.
fn choices(d: &Body<'_>, route: usize, rows: &[(String, String)], picked: &mut Option<String>) {
    let (_, icon, does) = ROUTES[route];
    let initial = rows.iter().position(|(id, _)| Some(id) == picked.as_ref()).unwrap_or_default();
    let mut at = d.cursor(rows.len(), initial);
    d.list("##new-options", rows.len(), false, || {
        for (i, (_, title)) in rows.iter().enumerate() {
            if d.pick(Row::new(&format!("new-option-{i}"), title).icon(icon).does(does), i == at) {
                at = i;
            }
        }
    });
    d.select(at);
    *picked = rows.get(at).map(|p| p.0.clone()).filter(|s| !s.is_empty());
}

fn other(ui: &Ui, d: &Body<'_>, app: &App, form: &mut NewMapForm) -> Option<String> {
    match form.route {
        1 => words::wrapped(ui, "Make a camera track here. For other tag types use the desktop editor."),
        2 => words::wrapped(ui, "Choose a picture to paint, bring in or make in the picture editor."),
        3 => words::wrapped(ui, "Start an empty mix and add sounds in the sound editor."),
        4 => {
            let voices = app.new_voices();
            if voices.is_empty() {
                return Some("Open a voice on the desktop to make a line".into());
            }
            words::wrapped(ui, "Choose a voice for the new line");
            choices(d, 4, &voices, &mut form.voice);
        }
        5 => {
            let mut rows = vec![(String::new(), "Blank script".to_owned())];
            rows.extend(rules_edit::starters().into_iter().map(|(name, _)| (name.clone(), name)));
            words::wrapped(ui, "Start from");
            choices(d, 5, &rows, &mut form.rules);
        }
        6 => match app.loaded_map() {
            Some(name) => words::wrapped(ui, format!("Set up shots on {name}")),
            None => return Some("Open a level to set up its shots".into()),
        },
        7 => {
            d.input("Name", "new-package-name", Tip::new("Name", "The name of the local package"), "Canyon night", &mut form.package, None);
            words::wrapped(ui, "New changes will go to this package.");
            return working_package::new_package(&form.package, &app.known_packages()).refusal();
        }
        _ => unreachable!(),
    }
    None
}

fn start(app: &mut App, form: &NewMapForm, actions: &mut Vec<Action>) {
    match form.route {
        1 => app.new_tag_from_form(form.clone()),
        2 => actions.push(Action::Go(crate::app::shell::Dest::Key(crate::app::shell::LinkPage::NewPicture.key().into()))),
        3 => actions.push(Action::Mix(crate::app::mixes::MixAction::New)),
        4 => if let Some(id) = &form.voice { app.new_voice_edit(id); },
        5 => {
            use rules_edit::Replacement;
            let next = form.rules.clone().map_or(Replacement::Blank, Replacement::Starter);
            match app.rules_replace(next) {
                Ok(true) => actions.push(Action::Go(crate::app::shell::Dest::Key("rules".into()))),
                Ok(false) => {}
                Err(why) => app.error(why),
            }
        }
        6 => app.new_shots(),
        7 => actions.push(Action::ChooseEditTarget(working_package::EditChoice::New(form.package.clone()))),
        _ => unreachable!(),
    }
}

pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let Some(mut form) = app.dialogs.new_map.take() else { return };
    let mut shown = true;
    if let Some(r) = app.new_map_running() {
        let lead = format!("{} for *{}*.", r.step(), r.title);
        let fraction = r.progress();
        let elapsed = r.started.elapsed().as_secs_f32();
        let stop = r.stop_action();
        Dialog::new(POPUP).lead(&lead).show(ui, &mut shown, |d| {
            d.body(|| d.working(fraction, elapsed, "You can carry on working."));
            let button = stop.map(|_| Button::new("new-map-stop", "Stop", "Ends the build without keeping the map"));
            match d.background(button) {
                Some(Foot::Other) => {
                    if let Some(cancel) = stop { cancel(app); }
                    form.built = false;
                    false
                }
                picked => picked.is_some(),
            }
        });
        app.dialogs.new_map = shown.then_some(form);
        return;
    }
    if form.built && app.new_map_error().is_none() {
        app.forget_new_drafts();
        kit::dialog::close_popup_unshown(POPUP);
        return;
    }
    let mut transfer = false;
    Dialog::new(POPUP).preview().show(ui, &mut shown, |d| {
        let mut reason = None;
        let mut replaces = false;
        d.body_named("##new-map-starters", || {
            d.categories("new", &ROUTES, form.route, |route| {
                form.route = route;
                if route == 0 {
                    (reason, replaces) = level(ui, d, app, &mut form, pictures, gpu);
                } else if route == 1 && App::TAG_FORM {
                    transfer = true;
                } else {
                    reason = other(ui, d, app, &mut form);
                }
                if let Some(why) = &reason { d.error(why); }
            });
        });
        if transfer { return true; }
        let (label, tone) = if replaces {
            ("Replace and build", Tone::Danger)
        } else if matches!(form.route, 1 | 2 | 4 | 6) {
            ("Continue", Tone::Primary)
        } else {
            ("Make", Tone::Primary)
        };
        let build = Button::new("new-map-build", label, ROUTES[form.route].2).tone(tone).off(reason.as_deref());
        let cancel = Button::new("new-map-cancel", "Cancel", "Closes without creating anything");
        match d.buttons(&[(Foot::Does, build), (Foot::Leaves, cancel)]) {
            Some(Foot::Does) if form.route == 0 => {
                actions.push(Action::NewMap {
                    title: form.title.clone(),
                    kind: form.kind,
                    template: form.template,
                    replace: replaces,
                    modes: if form.kind == Kind::Multiplayer { form.modes.clone() } else { None },
                });
                form.built = true;
                false
            }
            Some(Foot::Does) => {
                start(app, &form, actions);
                true
            }
            picked => picked.is_some(),
        }
    });
    if transfer {
        app.new_tag_from_form(form);
    } else if shown {
        app.dialogs.new_map = Some(form);
    } else {
        app.forget_new_drafts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_name_explains_the_required_field_before_the_missing_base() {
        let missing = Some("Open the source first.");
        for title in ["", "  "] {
            assert_eq!(build_reason(title, false, None, missing).as_deref(), Some("Enter a level name"));
        }
        assert!(build_reason("123", false, None, None).unwrap().starts_with("Start with a letter"));
        assert_eq!(build_reason("Hill", true, None, missing).as_deref(), Some("Open the source first"));
        assert_eq!(
            build_reason("Hill", true, Some("Hill"), None).as_deref(),
            Some("Give it another name, or replace Hill")
        );
        assert_eq!(build_reason("Hill", true, None, None), None);
    }

    #[test]
    fn changing_kind_keeps_the_level_name_and_shows_the_other_form() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button as Mouse, Step};
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
        let mut app = App::new();
        app.dialog_set("new-map", true, &serde_json::json!({"name":"Quarry"}), true).ok().unwrap();
        h.capture(&mut app, 3).unwrap();
        for (i, field) in [(7, "##new-package-name"), (0, "##new-map-name")] {
            h.step(&mut app, &Step::Click(format!("###new-kind-{i}"), Mouse::Left)).unwrap();
            h.capture(&mut app, 2).unwrap();
            let form = app.dialogs.new_map.as_ref().unwrap();
            assert_eq!(form.route, i);
            assert_eq!(form.title, "Quarry");
            assert!(h.scene.find(field).is_ok(), "{field}");
        }
    }

    #[test]
    fn a_level_needs_a_playable_game_type() {
        let starter = Template::named("courtyard").unwrap();
        assert_eq!(mode_reason(&starter, &[]).as_deref(), Some("Choose at least one game type"));
        assert!(mode_reason(&starter, &starter.multiplayer.modes).is_none());
    }
}
