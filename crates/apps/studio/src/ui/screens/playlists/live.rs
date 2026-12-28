//! The Changes dock. One row per change, with the two versions aligned.
//! Compare, Publish and Restore always operate on all sixteen slots.

use dear_imgui_rs::{TableColumnWidth, Ui};
use hopper_edit::model::MAX_WEIGHT;
use hopper_edit::map_variants::level_name;

use crate::app::Action;
use crate::app::live_account::PLAYLISTS_MOVED;
use crate::app::playlist_live::{Cell, Change, PlaylistLiveAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{self, Shown};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::{Table, TableRow};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::words;
use crate::ui::shell::Cx;
use crate::theme;

use super::entries;

const TURN: &str = "Players get the new rotation at their next sign-in.";

fn share(weight: u32, total: u64) -> f64 {
    f64::from(weight.clamp(1, MAX_WEIGHT)) / total as f64
}

fn value(cell: Option<&Cell>, absent: &str) -> String {
    match cell {
        None => absent.to_owned(),
        Some(Cell::Words(words)) if words.is_empty() => "Blank".to_owned(),
        Some(Cell::Words(words)) => words.replace(['\n', '\r'], " "),
        Some(Cell::Entry { weight, total }) => format!("{weight}   {}", entries::chance(share(*weight, *total))),
    }
}

fn line(ui: &Ui, area: Area, words: &str, right: bool, ink: [f32; 4]) {
    let area = if right {
        area.stick(Stick::Right, [ui.calc_text_size(words)[0].ceil(), area.height()])
    } else {
        area
    };
    let [x, y] = area.corners().0;
    text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, words);
}

fn columns(width: f32) -> [Len; 4] {
    let name = size::PLAYLIST_COMPARE_PICTURE[0] + space::EDGE + size::PLAYLIST_COMPARE_NAME;
    let (weight, chance) = (size::PLAYLIST_COMPARE_WEIGHT, size::PLAYLIST_COMPARE_CHANCE);
    if width >= name + weight + chance + 4.0 * space::EDGE {
        return [Len::Is(name), Len::REST, Len::Is(weight), Len::Is(chance)];
    }
    [
        Len::REST,
        Len::Is(0.0),
        Len::Part { share: 0.2, least: 0.0, most: weight },
        Len::Part { share: 0.25, least: 0.0, most: chance },
    ]
}

fn heading(ui: &Ui, area: Area, words: &str) {
    let cells = area.columns(&columns(area.width()), space::EDGE);
    line(ui, cells[0], words, false, t::TEXT);
    line(ui, cells[2], "Weight", true, t::DIM);
    line(ui, cells[3], "Chance", true, t::DIM);
}

fn entry(ui: &Ui, area: Area, name: &str, picture: Option<Shown>, weight: u32, total: u64, draft: bool) {
    let cells = area.columns(&columns(area.width()), space::EDGE);
    let picture_width = if cells[0].width() >= size::PLAYLIST_COMPARE_PICTURE[0] + size::ICON + space::EDGE {
        size::PLAYLIST_COMPARE_PICTURE[0]
    } else {
        0.0
    };
    let left = cells[0].columns(&[Len::Is(picture_width), Len::REST], if picture_width > 0.0 { space::EDGE } else { 0.0 });
    if let Some(picture) = picture.filter(|_| picture_width > 0.0) {
        let (min, max) = left[0].stick(Stick::Centre, size::PLAYLIST_COMPARE_PICTURE).corners();
        card::cover(ui, picture, min, max, [0.5; 2]);
    }
    line(ui, left[1], name, false, t::TEXT);
    let chance = share(weight, total);
    cells[1].stick(Stick::Centre, [cells[1].width(), space::EDGE]).draw(ui, |bar| {
        let ink = if draft { t::ACCENT } else { t::DIM };
        feedback::progress_labelled(ui, bar.size(), Some(chance as f32), ink, "");
    });
    line(ui, cells[2], &weight.to_string(), true, t::TEXT);
    line(ui, cells[3], &entries::chance(chance), true, t::TEXT);
}

fn comparison(cx: &mut Cx<'_, '_>, changes: &[Change]) {
    let ui = cx.ui;
    let Some(table) = Table::data(ui, "##playlist-changes", 2, [0.0, 0.0]) else { return };
    let heads = ["On Live", "After publishing"];
    for name in heads {
        table.column(name, Some(TableColumnWidth::Stretch(1.0)));
    }
    let band = TableRow::Standard.height();
    table.heading(band);
    for (n, name) in heads.into_iter().enumerate() {
        table.cell(n);
        heading(ui, Area::here(ui, [ui.content_region_avail()[0], size::BODY_LINE]), name);
    }
    for change in changes {
        let slot = change.playlist;
        let name = format!("{:02}   {}", slot + 1, change.title);
        let id = format!("{name}###playlist-change-{slot}");
        let tip = Tip::new(&name, "Show this playlist in the editor");
        table.row(band);
        table.cell(0);
        if table.pick(&id, &tip, slot == cx.app.hopper_selected, size::BODY_LINE) {
            cx.app.hopper_selected = slot;
        }
        for (n, diff) in change.rows.iter().enumerate() {
            let before = value(diff.before.as_ref(), "New");
            let after = value(diff.after.as_ref(), "Removed");
            let note = format!("On Live   {before}\nAfter publishing   {after}");
            let tip = Tip::new(&diff.label, "Show this playlist in the editor").note(&note);
            let picture = diff.map.and_then(|map| entries::shot(cx, map));
            let name = diff.map.map_or_else(|| diff.label.clone(), level_name);
            table.row(size::PLAYLIST_COMPARE_ROW);
            for (side, (cell, words)) in [(diff.before.as_ref(), &before), (diff.after.as_ref(), &after)].into_iter().enumerate() {
                table.cell(side);
                let area = Area::here(ui, [ui.content_region_avail()[0], size::PLAYLIST_COMPARE_PICTURE[1]]);
                if side == 0 && table.pick(&format!("###playlist-pair-{slot}-{n}"), &tip, false, size::PLAYLIST_COMPARE_PICTURE[1]) {
                    cx.app.hopper_selected = slot;
                }
                area.overlay(ui, |room| match cell {
                    Some(Cell::Entry { weight, total }) => entry(ui, room, &name, picture, *weight, *total, side == 1),
                    _ => {
                        let columns = room.columns(&[Len::REST; 2], space::EDGE);
                        line(ui, columns[0], &name, false, t::TEXT);
                        line(ui, columns[1], words, true, t::DIM);
                    }
                });
            }
        }
    }
}

fn notice(ui: &Ui, level: Level, words: &str, detail: &str) {
    feedback::message(ui, level, words, ui.content_region_avail()[0]);
    tips::last(ui, &Tip::new(words, detail));
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let read = cx.app.playlist_live.read();
    let changes = cx.app.playlist_changes().to_vec();
    let errors = cx.app.hoppers.errors();
    let kept = cx.app.playlists_kept();
    let moved = matches!(&cx.app.playlist_live.last, Some(Err(why)) if why == PLAYLISTS_MOVED);
    let busy = cx.app.live_account.busy().then_some("Another Live request is in progress");
    let off = busy.or((!read || moved).then_some("Compare with Live first"))
        .or((!errors.is_empty()).then_some("Fix the marked playlists first"))
        .or(changes.is_empty().then_some("There are no changes to publish"));
    let compare = Button::new("playlist-compare", if read { "Compare again" } else { "Compare with Live" }, "Read all playlists on Live without changing them");
    let publish = Button::new("playlist-publish", "Publish", "Publish the full set. Players get it at their next sign-in");
    let restore = Button::new("playlist-put-back", "Restore previous playlists", "Replace all playlists on Live with the set saved before the last publish");
    let buttons = [
        restore.icon(Icon::Undo).key(Bound::Focused("Return")).off(busy.or((!kept).then_some("No previous set was saved here"))),
        compare.icon(Icon::Refresh).key(Bound::Focused("Return")).tone(if read { Tone::Plain } else { Tone::Primary }).off(busy),
        publish.icon(Icon::Upload).key(Bound::Focused("Return")).tone(if off.is_none() { Tone::Primary } else { Tone::Plain }).off(off),
    ];
    let actions = [PlaylistLiveAction::PutBack, PlaylistLiveAction::Compare, PlaylistLiveAction::Publish];
    let area = Area::here(ui, cx.room);
    let pad = Pad::sides(space::EDGE, space::ICON);
    let mut dock = Dock::new(ui, area);
    let width = area.pad(pad).width();
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    let gap = [space::WORD, space::ICON];
    let commands = sizes.iter().map(|size| size[0]).sum::<f32>() + (sizes.len() - 1) as f32 * gap[0];
    let commands = commands.min(width);
    let turn = read && !changes.is_empty();
    let inline = turn && width >= commands + ui.calc_text_size(TURN)[0].ceil() + gap[0];
    let foot_height = layout::flow_height(commands, gap, &sizes) + 2.0 * space::ICON;
    let foot = dock.cut(Edge::Bottom, Len::Is(foot_height));
    dock.rest().scroll(ui, "##playlist-live", |_| {
        match &cx.app.playlist_live.last {
            Some(Err(why)) => {
                let message = if moved { "Live changed. Compare again before publishing." } else { "Live could not finish that request." };
                notice(ui, Level::Error, message, why);
            }
            Some(Ok(said)) if said.contains("refused") || said.contains("could not be kept") => {
                let message = if said.contains("refused") {
                    "Live accepted the playlists without their Forge maps. Publish again to retry."
                } else {
                    "The playlists changed, but the previous set could not be saved."
                };
                notice(ui, Level::Warning, message, said);
            }
            _ => {}
        }
        for why in &errors {
            notice(ui, Level::Warning, &crate::plain::shown(why), why);
        }
        if !read {
            words::muted(ui, "Compare all playlists with Live to see what would change.");
        } else if changes.is_empty() {
            if !moved { words::muted(ui, "These playlists match the last comparison with Live."); }
        } else {
            comparison(cx, &changes);
            if turn && !inline {
                words::muted(ui, TURN);
            }
        }
    });
    let mut to = None;
    foot.pad(pad).draw(ui, |foot| {
        let parts = foot.columns(&[Len::REST, Len::Is(commands)], gap[0]);
        if inline {
            line(ui, parts[0], TURN, false, t::DIM);
        }
        let commands = foot.stick(Stick::Right, [commands, foot.height()]);
        commands.draw(ui, |commands| {
            layout::flow(ui, commands.width(), gap, &sizes, |n, room| {
                if buttons[n].width(room.width()).show(ui) {
                    to = Some(n);
                }
            });
        });
    });
    let to = to.and_then(|n| actions.into_iter().nth(n));
    if let Some(action) = to {
        cx.actions.push(Action::PlaylistLive(action));
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::PlaylistEdit;
    use crate::app::live_account::tests::serving;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn compare_lists_other_slots_and_a_press_opens_their_editor() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = crate::app::App::new();
        let dir = tempfile::tempdir().unwrap();
        app.set_data_root(dir.path().join("data"));
        let (live, fake) = serving();
        app.live_account = live;
        let served = fake.playlists.lock().unwrap().clone();
        app.dispatch(Action::NewDefaultHopper);
        app.dispatch(Action::Go(crate::app::shell::Dest::Key("playlists".into())));
        app.dispatch(Action::EditPlaylist(PlaylistEdit::Title { playlist: 1, text: "Evening".into() }));
        app.hopper_selected = 0;
        h.frames(&mut app, 4).unwrap();
        for what in ["playlist-compare", "playlist-pair-1-0"] {
            h.step(&mut app, &Step::Click(format!("pane-playlists-live>###{what}"), Mouse::Left)).unwrap();
            h.frames(&mut app, 3).unwrap();
        }
        assert_eq!(app.hopper_selected, 1);
        assert_eq!(app.playlist_changes()[0].rows[0].after, Some(Cell::Words("Evening".into())));
        assert!(h.scene.find("pane-playlists-live>###playlist-change-1").is_ok());
        assert_eq!(*fake.playlists.lock().unwrap(), served);
    }
}
