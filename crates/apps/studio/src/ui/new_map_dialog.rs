//! File > New. The level form and its build live on App, including while
//! another kind is in front. See docs/apps/studio/editor-scenario.md.
use std::cell::OnceCell;

use dear_imgui_rs::Ui;
use starter_map::{Kind, Mode, Template};

use super::kit::{self, button::{Button, Tone}, dialog::{Body, Choice, Dialog, Foot}, field::{Combo, TextField}, icon::Icon, layout, row::Row, tips::Tip, tokens::space};
use super::kit::pane::window::RightRoom;
use super::kit::tokens::size;
use super::map_list::MapListUi;
use crate::app::new_map::{self, NewMapForm};
use crate::app::{Action, App, rules_edit};
use crate::viewport::Gpu;

pub(super) const POPUP: &str = "New###new-map";
const SOURCE: &str = "Start from###new-map-source-list";
const REPLACES: bool = App::REPLACE_LEVEL;
pub(super) const ROUTES: &[(&str, Icon, &str)] = &[
    ("Level", Icon::Level, "Builds a level in its own package and opens it"),
    ("Tag", Icon::Layers, "Creates a tag in a package"),
    ("Picture", Icon::Picture, "Opens the picture editor to choose a source"),
    ("Sound", Icon::Sound, "Opens an empty sound mix"),
    ("Voice", Icon::Mic, "Opens a voice to make a new line"),
    ("Game type", Icon::Rules, "Opens a new game type in the rules editor"),
    ("Cinematic", Icon::Film, "Opens the shot editor for this level"),
    ("Package", Icon::Package, "Creates a local package and saves future changes there"),
    ("Short film", Icon::Film, "Starts a film from where it is, who is in it and what happens"),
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
        let picked = list.body(|| layout::column(ui, |column| {
            column.gap(space::edge());
            if column.put(|_| list.search("new-map-search", "Find a starter or source level", &mut form.query)) {
                list.select(0);
            }
            let query = form.query.to_lowercase();
            let mut matches: Vec<_> = starters.iter().filter(|(_, t)| {
                let text = format!("{} {} {}", t.title, t.common(form.kind).base, t.description).to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            }).collect();
            matches.sort_by(|a, b| a.1.common(form.kind).base.cmp(b.1.common(form.kind).base));
            let initial = matches.iter().position(|s| s.0 == form.template).unwrap_or_default();
            let mut at = list.cursor(matches.len(), initial);
            let mut last = None;
            let groups = matches.chunk_by(|a, b| a.1.common(form.kind).base == b.1.common(form.kind).base).count();
            column.put(|_| list.list("##starters", matches.len() + groups, false, || {
                for (i, (name, t)) in matches.iter().copied().enumerate() {
                    let base = t.common(form.kind).base;
                    if last != Some(base) {
                        kit::row::group(ui, &app.name_of_map(base));
                        last = Some(base);
                    }
                    let image = app.starter_picture(base).and_then(|p| pictures.picture(gpu, &format!("new-base-{base}"), &p));
                    let id = format!("new-map-starter-{name}");
                    let row = Row::new(&id, &t.title).picture(image).icon(Icon::Level).does(short(&t.description));
                    if list.pick(row, at == i) { at = i; }
                }
            }));
            list.select(at);
            let picked = matches.get(at).map(|s| s.0);
            if picked.is_none() { list.note("No starters match"); }
            picked
        }));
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

fn level(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewMapForm, pictures: &mut MapListUi,
         gpu: &mut Gpu<'_>) -> (Option<String>, bool) {
    layout::column(ui, |column| level_fields(ui, d, app, form, pictures, gpu, column))
}

fn level_fields(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewMapForm, pictures: &mut MapListUi,
                gpu: &mut Gpu<'_>, column: &mut layout::Column<'_>) -> (Option<String>, bool) {
    if std::mem::take(&mut form.suggest_title) && form.title.is_empty() {
        let data = app.data_root();
        for n in 1.. {
            let title = if n == 1 { "Quarry".to_owned() } else { format!("Quarry {n}") };
            let Ok(key) = starter_map::template::map_name(&title) else { break };
            if form.look_up(&data, &key).is_none() {
                form.title = title;
                break;
            }
        }
    }
    let (reviewed, there, replaces, mut reason) = column.put(|_| d.form("Name", |width| {
        let tip = Tip::new("Name", "The level name in the game's menus");
        let changed = TextField::new("new-map-name", tip, "Level name", width).select_all().show(ui, &mut form.title);
        let reviewed = d.reviewed("new-map-name", changed);
        let name = starter_map::template::map_name(&form.title);
        let there = form.look_up(&app.data_root(), name.as_deref().unwrap_or_default()).cloned();
        let replaces = REPLACES && there.is_some() && form.replace;
        let taken = there.as_ref().filter(|_| !replaces).map(|t| t.title.as_str());
        let reason = build_reason(&form.title, name.is_ok(), taken, None)
            .or_else(|| name.as_deref().ok().filter(|_| replaces).and_then(|n| app.replace_refusal(n)));
        if reviewed && !(REPLACES && there.is_some()) && let Some(why) = &reason {
            d.error(why);
        }
        (reviewed, there, replaces, reason)
    }));
    column.put(|_| d.form("Kind", |width| {
        let at = KINDS.iter().position(|k| k.0 == form.kind).unwrap_or_default();
        let tip = Tip::new("Kind", KINDS[at].2);
        if let Some(i) = Combo::new("new-map-kind", tip, KINDS[at].1, width).choose(ui, &KINDS.map(|k| k.1), at) {
            form.kind = KINDS[i].0;
        }
    }));
    column.put(|_| STARTERS.with(|cell| {
        let starters = cell.get_or_init(|| starter_map::TEMPLATES.iter()
            .filter_map(|(name, _)| Template::named(name).ok().map(|t| (*name, t))).collect());
        let Some((_, chosen)) = starters.iter().find(|(name, _)| *name == form.template) else {
            reason = Some("The starter could not be read".into());
            return;
        };
        let base = chosen.common(form.kind).base;
        let mut pick = d.form("Start from", |width| {
            let tip = Tip::new("Start from", "Choose a starter and the level it takes its tags from");
            kit::form::picker(ui, "new-map-source", tip, &chosen.title, width, Some(Icon::Level))
        });
        let picture = app.starter_picture(base).and_then(|pic| {
            pictures.picture(gpu, &format!("new-base-{base}"), &pic).map(|id| (id, [pic.width, pic.height]))
        });
        // A starter that is not a level is named as itself. Its tags and the
        // picture are the level's it stands on.
        let mut facts = new_map::starter_facts(chosen, form.kind);
        let level = app.name_of_map(base);
        if level != chosen.title {
            facts[1] = format!("Things and sky from {level}");
        }
        pick |= d.form("", |width| {
            kit::form::source_card(ui, "new-base", width, picture, &chosen.title, [&facts[0], &facts[1]])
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
        }
        reason = reason.take().or_else(|| app.new_map_refusal_for(chosen, form.kind));
        if pick { form.query.clear(); }
        let mut open = pick || ui.is_popup_open(SOURCE);
        source(ui, app, form, starters, pictures, gpu, &mut open);
    }));
    column.put(|_| {
        d.destination_slot();
        form.destination.draw_for_edits(ui, app, d, &mut form.saves_to);
    });
    column.put(|_| d.form("", |_| bring(ui, d, app, form)));
    reason = reason.or_else(|| form.destination.blocked(&form.saves_to).map(str::to_owned));
    if let Some(there) = there.as_ref().filter(|_| REPLACES && (reviewed || form.replace)) {
        column.put(|_| d.form("", |_| {
            let tip = Tip::new("Replace the existing level", App::REPLACE_TIP);
            kit::button::check(ui, "new-map-replace", &tip, &mut form.replace, false, None);
        }));
        column.put(|_| d.form("", |_| d.ask(&format!("Replace {}?", there.title), &format!("This replaces {}.", there.holds))));
    }
    if form.built && let Some(e) = app.new_map_error() {
        column.put(|_| d.form("", |_| super::states::failed(ui, "The level was not built", e)));
    }
    (reason, replaces)
}

/// Whether the source level's bases and weapons come along. While they do, the
/// dialog's line says what does not.
fn bring(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewMapForm) {
    let of = STARTERS.with(|cell| {
        let (_, chosen) = cell.get()?.iter().find(|(name, _)| *name == form.template)?;
        Some((app.bases_refusal(chosen, form.kind), app.name_of_map(chosen.common(form.kind).base)))
    });
    let Some((off, level)) = of else { return };
    let does = format!("Puts {level}'s bases, starts, goals, weapons and vehicles in the new level, each in its own place");
    let tip = Tip::new("Bring the bases and weapons too", &does);
    let mut on = form.bring && off.is_none();
    if kit::button::check(ui, "new-map-bring", &tip, &mut on, false, off.as_deref()) {
        form.bring = on;
    }
    if on {
        d.note(starter_map::bring::told(&level));
    } else if let Some(why) = &off {
        d.note(why);
    }
}

/// Give the first step beside the disabled button.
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
fn choices(d: &Body<'_>, route: usize, rows: &[(String, String)], picked: &mut Option<String>, query: &mut String) {
    let (_, icon, tip) = ROUTES[route];
    let initial = rows.iter().position(|(id, _)| Some(id) == picked.as_ref()).unwrap_or_default();
    let options: Vec<_> = rows.iter().map(|(id, title)| {
        let group = if id.is_empty() { "" } else if route == 4 { "Voices" } else { "Game types" };
        (group, title.as_str())
    }).collect();
    let choice = Choice { id: "new-option", label: "Start from", tip, icon };
    let at = choice.show(d, &options, initial, query).unwrap_or(initial);
    *picked = rows.get(at).map(|p| p.0.clone()).filter(|s| !s.is_empty());
}

fn other(ui: &Ui, d: &Body<'_>, app: &App, form: &mut NewMapForm) -> Option<String> {
    if matches!(form.route, 2..=5) {
        d.starter_slot();
    }
    let fact = |label: &str, value: &str| d.form(label, |w| {
        kit::field::Shown::new("new-start", Tip::new(label, value), value, w).show(ui);
    });
    match form.route {
        1 => fact("Tag type", "Camera track"),
        2 => fact("Start from", "Choose a source in the picture editor"),
        3 => fact("Start from", "An empty mix in the sound editor"),
        4 => {
            let voices = app.new_voices();
            if voices.is_empty() {
                fact("Start from", "No voices available");
                return Some("Open a voice on the desktop to make a line".into());
            }
            choices(d, 4, &voices, &mut form.voice, &mut form.query);
        }
        5 => {
            let mut rows = vec![(String::new(), "Blank script".to_owned())];
            rows.extend(rules_edit::starters().into_iter().map(|(name, _)| (name.clone(), name)));
            choices(d, 5, &rows, &mut form.rules, &mut form.query);
        }
        6 => match app.loaded_map() {
            Some(name) => fact("Level", &app.name_of_map(name)),
            None => {
                fact("Level", "No level open");
                return Some("Open a level to set up its shots".into());
            }
        },
        7 => {
            let known = app.known_packages();
            if std::mem::take(&mut form.suggest_package) && form.package.is_empty() {
                form.package = super::package_dialogs::suggested_name(&known);
            }
            let issue = super::package_dialogs::package_name_issue(&form.package, &known);
            let tip = Tip::new("Name", "New changes go to this local package");
            let field = TextField::new("new-package-name", tip, "Package name", d.width()).select_all();
            d.input_field("Name", field, &mut form.package, issue.as_deref());
            return super::package_dialogs::package_name_issue(&form.package, &known);
        }
        8 => fact("Start from", "An empty film, set up on its own page"),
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
        7 => actions.push(Action::ChooseEditTarget(crate::app::EditChoice::New(form.package.clone()))),
        #[cfg(feature = "native")]
        8 => actions.push(Action::NewShortFilm),
        // The browser build has no command of that name.
        #[cfg(not(feature = "native"))]
        8 => app.film_new(),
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
    Dialog::new(POPUP).creation().show(ui, &mut shown, |d| {
        let mut reason = None;
        let mut replaces = false;
        d.body_named("##new-map-starters", || {
            d.categories("new", ROUTES, form.route, |route| {
                let _inset = RightRoom::new(ui, size::dialog_inset());
                form.route = route;
                if route == 0 {
                    (reason, replaces) = level(ui, d, app, &mut form, pictures, gpu);
                } else if route == 1 && App::TAG_FORM {
                    transfer = true;
                } else {
                    reason = other(ui, d, app, &mut form);
                }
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
                let target = app.edit_target();
                let current = target.as_deref().unwrap_or(crate::app::patch_store::SCRATCH);
                actions.push(Action::NewMap {
                    title: form.title.clone(),
                    saves_to: (form.saves_to != current).then(|| form.saves_to.clone()),
                    kind: form.kind,
                    template: form.template,
                    replace: replaces,
                    bring: form.bring && Template::named(form.template).is_ok_and(|t| app.bases_refusal(&t, form.kind).is_none()),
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
    fn new_dialog_layout_audit() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button as Mouse, Step};
        use crate::theme::{self, Theme};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = crate::app::map_cards_tests::Temp::new("new-dialog-layout");
        for palette in [Theme::Dark, Theme::Light] {
            let _shot = theme::photograph(palette);
            for width in [1000.0, 1440.0] {
                let size = [width, 800.0];
                let Ok(mut h) = Headless::new(size, 1.0) else { return };
                let mut app = App::new();
                app.set_data_root(temp.0.join("data"));
                app.dialog_set("new-map", true, &serde_json::Value::Null, true).ok().unwrap();
                h.frames(&mut app, 4).unwrap();
                let frame = h.scene.find("win:###new-map").unwrap().0;
                let saves = h.scene.find("###destination-package").unwrap().0;
                assert!((frame[0] + frame[2] - width).abs() <= 2.0, "{frame:?}");
                assert!((frame[1] + frame[3] - size[1]).abs() <= 2.0, "{frame:?}");
                assert_eq!(frame[2] - frame[0], size::dialog_creation());
                let pitch = size::dialog_control();
                let first = h.scene.find("###new-kind-0").unwrap().0;
                for route in 0..ROUTES.len() {
                    let row = h.scene.find(&format!("###new-kind-{route}")).unwrap().0;
                    assert_eq!(row[3] - row[1], size::DIALOG_KIND_ROW);
                    assert_eq!(row[1], first[1] + route as f32 * size::DIALOG_KIND_ROW);
                }
                for name in ["##new-map-name", "###new-map-kind", "###new-map-source", "##new-modes", "###destination-package"] {
                    let rect = h.scene.find(name).unwrap().0;
                    assert_eq!(rect[3] - rect[1], pitch, "{name}");
                    assert!((rect[2] - (frame[2] - 2.0 * size::dialog_inset())).abs() <= 1.0, "{name}: {rect:?}");
                }
                assert!(!app.dialogs.new_map.as_ref().unwrap().title.is_empty());
                let mut grid = None;
                for route in [0, 1, 2, 3, 4, 5, 6, 7, 8, 0] {
                    if grid.is_some() {
                        h.step(&mut app, &Step::Click(format!("###new-kind-{route}"), Mouse::Left)).unwrap();
                        h.frames(&mut app, 4).unwrap();
                    }
                    let id = if route == 1 { "###create-tag" } else { "###new-map" };
                    assert_eq!(h.scene.find(&format!("win:{id}")).unwrap().0, frame, "kind {route}");
                    if route == 1 {
                        assert!(!app.edits.new_tag.as_ref().unwrap().path.is_empty());
                    } else {
                        assert_eq!(app.dialogs.new_map.as_ref().unwrap().route, route);
                    }
                    if route <= 1 {
                        assert_eq!(h.scene.find("###destination-package").unwrap().0, saves);
                    }
                    let audit = kit::audit::forms();
                    audit.assert_aligned();
                    let mut count = 0;
                    for (_, label, right, edges, actual) in audit.rows.iter().filter(|row| row.0.contains(id)) {
                        assert_eq!(*grid.get_or_insert((*right, *edges)), (*right, *edges), "{label}");
                        // The tick for the bases, last, is as wide as its words.
                        let ends = if route == 0 && count == 6 { actual[1] < edges[1] } else { (actual[1] - edges[1]).abs() <= 1.0 };
                        assert!(ends, "{label}: {audit:?}");
                        count += 1;
                    }
                    assert_eq!(count, match route { 0 => 7, 1 => 4, _ => 1 }, "kind {route}: {audit:?}");
                    let issues: Vec<_> = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                        .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                        .filter(|f| f.window.contains(id)).collect();
                    assert!(issues.is_empty(), "{palette:?} {width} {route}: {issues:?}");
                }
            }
        }
    }

    #[test]
    fn a_blank_level_explains_make_before_showing_an_error_on_return() {
        use crate::headless::{Headless, ONE_CONTEXT};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1000.0, 800.0], 1.0) else { return };
        let mut app = App::new();
        let blank = serde_json::json!({"name": ""});
        app.dialog_set("new-map", true, &blank, true).ok().unwrap();
        h.frames(&mut app, 4).unwrap();
        assert!(kit::audit::forms().errors.is_empty());
        assert!(crate::probe::says("###new-map", "Enter a level name"));
        h.step(&mut app, &crate::script::Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(kit::audit::forms().errors, ["Enter a level name"]);
    }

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
