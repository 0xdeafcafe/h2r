//! The flock list and the selected flock's entry and exit points.

use ::content::creatures_doc::Flock;
use dear_imgui_rs::{Key, Ui};

use super::form::{rename_flock, thing_menu};
use super::species::called;
use super::{count, title};
use crate::app::creatures::Pick;
use crate::app::{Action, CreatureAction as Do};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::{bar, feedback, find, menu};
use crate::ui::shell::Cx;

const SEARCH_W: f32 = size::FACT_LABEL[1];

fn note(flock: &Flock) -> String {
    flock.count[1].to_string()
}

pub(super) fn show(cx: &mut Cx<'_, '_>, typed: &mut String, naming: &mut Option<Draft<(usize, String)>>) {
    let ui = cx.ui;
    let mut pane = Dock::new(ui, Area::here(ui, cx.room));
    let picked = cx.app.desk().creature_selected();
    let mut acts = Vec::new();
    pane.top(size::PANE_TOOLS, |bar| bar::pane_bar(ui, "creatures-tools", bar.width(), SEARCH_W, |end, _| match end {
        bar::End::Left => {
            let none = picked.is_none().then_some("Pick a flock first");
            let copy = Tool::new("flocks-copy", Icon::Duplicate, "Duplicate", "Puts one like it beside it, with an area of its own").off(none);
            if copy.show(ui) && let Some(pick) = picked {
                acts.push(Do::Copy(pick.flock()));
            }
            bar::next(ui);
            let go = Tool::new("flocks-go", Icon::Fit, "Go to it", "Brings the camera to what is picked").key(Bound::Own("F")).off(none);
            if go.show(ui) && let Some(pick) = picked {
                acts.push(Do::Frame(pick));
            }
            bar::next(ui);
            let delete = Tool::new("flocks-delete", Icon::Delete, "Delete", "Takes what is picked out").key(Bound::Own("Delete")).off(none);
            if delete.show(ui) && let Some(pick) = picked {
                acts.push(Do::Remove(pick));
            }
        }
        bar::End::Right => {
            field::search(ui, "flocks-find", Tip::new("Search flocks", "Finds a flock by its name or what it is of"), "Search", typed, SEARCH_W);
        }
    }));

    let flocks = cx.app.session.flocks().to_vec();
    let search = typed.trim().to_owned();
    let here = flocks.iter().enumerate().filter(|(_, flock)| super::visible(cx.app, flock));
    let found: Vec<usize> = here.clone()
        .filter(|(i, flock)| search.is_empty() || find::fits(&format!("{} {}", title(flock, *i), called(&flock.creature)), &search).is_some())
        .map(|(i, _)| i)
        .collect();
    let rows = pane.rest();
    if found.is_empty() {
        if here.count() > 0 && !search.is_empty() {
            let action = Some(("Clear search", "Shows all flocks in view"));
            if rows.draw(ui, |area| feedback::empty(ui, "flocks-none", Icon::Search, "Nothing matches", "Try a flock or creature name.", action, area.size())) == Some(true) {
                typed.clear();
            }
        }
    } else {
        rows.scroll(ui, "##flocks", |col| col.put(|_| {
            for f in found {
                let (flock, mine) = (&flocks[f], Pick::Flock(f));
                let on = picked.is_some_and(|p| p.flock() == f);
                if let Some(draft) = naming.as_mut().filter(|draft| draft.of.0 == f && draft.of.1 == flock.name) {
                    if draft.row_checked(ui, "flocks-row-name", size::ROW, |name| rename_flock(cx.app, f, name)).is_some() {
                        *naming = None;
                    }
                } else {
                    let (id, words, note) = (format!("flocks-{f}"), title(flock, f), note(flock));
                    let faults = cx.app.flock_faults(f);
                    let does = match faults.split_first() {
                        Some((first, [])) => (*first).to_owned(),
                        Some((first, rest)) => format!("{first}. And {} more", count(rest.len(), "thing")),
                        None => "A flock of the level".to_owned(),
                    };
                    let icon = if faults.is_empty() { Icon::Creature } else { Icon::Warning };
                    let row = Row::new(&id, &words).list().icon(icon).note(&note).does(&does).selected(on, cx.focused);
                    let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes it out").show(ui);
                    if hit.trail || hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
                        acts.push(Do::Remove(mine));
                    } else if hit.opened {
                        acts.extend([Do::Select(Some(mine)), Do::Frame(mine)]);
                    } else if hit.clicked {
                        acts.push(Do::Select(Some(mine)));
                    }
                    let mut rename = hit.rename;
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        rename |= MenuRow::new("flocks-row-rename", "Rename").does("Changes the name scripts call the flock").key(Bound::Own("F2")).show(ui);
                        thing_menu(cx, mine);
                    }
                    if rename {
                        *naming = Some(Draft::new((f, flock.name.clone()), &flock.name));
                        crate::perf::keep_drawing("flock rename");
                    }
                }
                if on {
                    for n in 0..flock.sources.len() {
                        place_row(ui, Pick::Source(f, n), picked, cx.focused, &mut acts);
                    }
                    for n in 0..flock.sinks.len() {
                        place_row(ui, Pick::Sink(f, n), picked, cx.focused, &mut acts);
                    }
                }
            }
        }));
    }
    cx.actions.extend(acts.into_iter().map(Action::Creature));
}

/// Use the same stored indices as the picture's arrow and ring picks.
fn place_row(ui: &Ui, mine: Pick, picked: Option<Pick>, focused: bool, acts: &mut Vec<Do>) {
    let (f, n, kind, words, icon, does) = match mine {
        Pick::Source(f, n) => (f, n, "entry", "Entry", Icon::Forward, "Where the flock enters"),
        Pick::Sink(f, n) => (f, n, "exit", "Exit", Icon::Target, "Where the flock leaves"),
        Pick::Flock(_) => return,
    };
    let id = format!("flocks-{f}-{kind}-{n}");
    let name = format!("{words} {}", n + 1);
    let tip = format!("{does}. Double-click or press Return to frame it");
    let hit = Row::new(&id, &name)
        .list()
        .tree(1, None)
        .icon(icon)
        .does(&tip)
        .selected(picked == Some(mine), focused)
        .show(ui);
    if hit.opened {
        acts.extend([Do::Select(Some(mine)), Do::Frame(mine)]);
    } else if hit.clicked {
        acts.push(Do::Select(Some(mine)));
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use ::content::creatures_doc::{Sink, Source};
    use scenario_edit::{fixture, volumes::Frame};

    use crate::app::App;
    use crate::app::shell_tests::Temp;
    use crate::app::world_tool::WorldTool;
    use crate::headless::ONE_CONTEXT;
    use crate::script::{Button, Step};
    use crate::ui::screens::world::tests::window;

    #[test]
    fn flock_child_rows_select_and_frame_the_picture_picks() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("flock-child-rows");
        let map = t.0.join("arena.map");
        std::fs::write(&map, fixture::fixture_with_spare(*b"crea")).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.edits_to_target();
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        app.sync_tags();
        let mut h = window(&mut app, WorldTool::Creature);
        let area = Frame { origin: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [12.0, 10.0, 4.0] };
        for name in ["lake", "reeds"] {
            app.creature_apply(Do::Add { name: Some(name.into()), area }).unwrap();
        }
        let entry = [-4.0, 2.0, 1.0];
        let exit = [5.0, 1.0, 2.0];
        app.session.edit_flocks("Set test flight points", None, |flocks| {
            flocks[0].sources = vec![Source::default(), Source { at: entry, ..Source::default() }];
            flocks[0].sinks = vec![Sink { at: exit, radius: 1.0 }];
            Ok(())
        }).unwrap();
        app.creature_apply(Do::Select(None)).unwrap();
        let screen = app.frame.panes.key();
        app.frame.panes.edit(screen).show("flocks", crate::app::panes::Place::Left);
        h.frames(&mut app, 3).unwrap();
        let entry_row = "Entry 2###flocks-0-entry-1";
        let exit_row = "Exit 1###flocks-0-exit-0";
        assert!(h.scene.find(entry_row).is_err());
        assert!(h.scene.find(exit_row).is_err());

        h.step(&mut app, &Step::Click("###flocks-0".into(), Button::Left)).unwrap();
        assert_eq!(app.desk().creature_selected(), Some(Pick::Flock(0)));
        let (first, _) = h.scene.find("Entry 1###flocks-0-entry-0").unwrap();
        let (second, _) = h.scene.find(entry_row).unwrap();
        let (last, _) = h.scene.find(exit_row).unwrap();
        assert!(first[1] < second[1] && second[1] < last[1]);
        assert!(h.scene.find("###flocks-1-entry-0").is_err());

        let target = app.session.camera().target;
        h.step(&mut app, &Step::Click(entry_row.into(), Button::Left)).unwrap();
        assert_eq!(app.desk().creature_selected(), Some(Pick::Source(0, 1)));
        assert_eq!(app.session.camera().target, target);
        assert!(h.scene.find(exit_row).is_ok(), "the selected flock stays open");

        h.step(&mut app, &Step::Click(exit_row.into(), Button::Double)).unwrap();
        assert_eq!(app.desk().creature_selected(), Some(Pick::Sink(0, 0)));
        assert_eq!(app.session.camera().target, exit);
        assert!(h.scene.find(entry_row).is_ok());

        h.step(&mut app, &Step::Click("###flocks-1".into(), Button::Left)).unwrap();
        assert_eq!(app.desk().creature_selected(), Some(Pick::Flock(1)));
        assert!(h.scene.find("###flocks-1-entry-0").is_ok());
        assert!(h.scene.find(entry_row).is_err());
        assert!(h.scene.find(exit_row).is_err());
    }
}
