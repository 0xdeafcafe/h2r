//! The Changes dock. One row per change, with the two versions aligned.
//! Compare, Publish and Restore always operate on all sixteen slots.

use dear_imgui_rs::{TableColumnWidth, Ui};
use hopper_edit::model::MAX_WEIGHT;

use crate::app::Action;
use crate::app::live_account::PLAYLISTS_MOVED;
use crate::app::playlist_live::{Cell, Change, PlaylistLiveAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::{self, Table};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

use super::entries;

const COMPARISON_PICTURE: [f32; 2] = [size::VALUE_ROW_INLINE, size::PANE_TOOLS];

fn value(cell: Option<&Cell>, absent: &str) -> (String, Option<f64>) {
    match cell {
        None => (absent.to_owned(), None),
        Some(Cell::Words(words)) if words.is_empty() => ("Blank".to_owned(), None),
        Some(Cell::Words(words)) => (words.clone(), None),
        Some(Cell::Entry { weight, total }) => {
            let share = f64::from((*weight).clamp(1, MAX_WEIGHT)) / *total as f64;
            (format!("{weight}   {}", entries::chance(share)), Some(share))
        }
    }
}

/// Show the weight and chance on one line. The scale of both bars is
/// the same, from no chance to certainty.
fn cell(ui: &Ui, (words, share): &(String, Option<f64>)) {

    let width = ui.content_region_avail()[0];
    if let Some(share) = share {
        let readout = ui.calc_text_size("1000   100.0%")[0].ceil();
        if width >= readout + size::ROW + space::EDGE {
            layout::across(ui, [width, size::row()], &[Len::REST, Len::Is(readout)], space::EDGE, |n, cell| {
                if n == 0 {
                    cell.stick(Stick::Centre, [cell.width(), space::FIELD]).draw(ui, |bar| {
                        feedback::progress(ui, bar.width(), Some(*share as f32));
                    });
                } else {
                    row::cell_right(ui, words);
                }
            });
        } else {
            row::cell_right(ui, words);
        }
    } else {
        words::body(ui, words::fit(ui, &words.replace(['\n', '\r'], " "), width.max(1.0)));
    }
}

fn comparison(cx: &mut Cx<'_, '_>, changes: &[Change]) {
    let ui = cx.ui;
    let Some(table) = Table::data(ui, "##playlist-changes", 4, [0.0, 0.0]) else { return };
    let wide = ui.content_region_avail()[0] >= size::DIALOG_CREATION;
    let heads = if wide {
        ["Playlist and change", "On Live    ·    Weight and chance", "After publishing    ·    Weight and chance"]
    } else {
        ["Change", "On Live", "After publishing"]
    };
    table.column("", Some(TableColumnWidth::Fixed(COMPARISON_PICTURE[0])));
    for name in heads {
        table.column(name, None);
    }
    table.head(&[]);
    for change in changes {
        let slot = change.playlist;
        let name = format!("{:02}   {}", slot + 1, change.title);
        let id = format!("{name}###playlist-change-{slot}");
        let tip = Tip::new(&name, "Show this playlist in the editor");
        table.row(size::row());
        table.cell(1);
        if table.pick(&id, &tip, slot == cx.app.hopper_selected, size::row()) {
            cx.app.hopper_selected = slot;
        }
        for (n, diff) in change.rows.iter().enumerate() {
            let before = value(diff.before.as_ref(), "New");
            let after = value(diff.after.as_ref(), "Removed");
            let note = format!("On Live   {}\nAfter publishing   {}", before.0, after.0);
            let tip = Tip::new(&diff.label, "Show this playlist in the editor").note(&note);
            table.row(COMPARISON_PICTURE[1]);
            table.cell(0);
            if let Some(picture) = diff.map.and_then(|map| entries::shot(cx, map)) {
                Area::here(ui, [ui.content_region_avail()[0], COMPARISON_PICTURE[1]])
                    .stick(Stick::Centre, COMPARISON_PICTURE)
                    .draw(ui, |image| {
                        let (min, max) = image.corners();
                        card::cover(ui, picture, min, max, [0.5; 2]);
                    });
            }
            table.cell(1);
            let name = words::fit(ui, &diff.label, ui.content_region_avail()[0]);
            let id = format!("{name}###playlist-pair-{slot}-{n}");
            if table.pick(&id, &tip, false, COMPARISON_PICTURE[1]) {
                cx.app.hopper_selected = slot;
            }
            table.cell(2);
            cell(ui, &before);
            table.cell(3);
            cell(ui, &after);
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
    let [first, second, third] = sizes.map(|size| size[0]);
    let lines = if first + second + third + 2.0 * gap[0] <= width {
        1
    } else if (first + second).min(second + third) + gap[0] <= width {
        2
    } else {
        3
    };
    let foot = dock.cut(Edge::Bottom, Len::Is(lines as f32 * size::button() + (lines - 1) as f32 * gap[1] + 2.0 * space::ICON));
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
            words::muted(ui, "Players get the new rotation at their next sign-in.");
        }
    });
    let mut to = None;
    foot.pad(pad).draw(ui, |foot| {
        layout::flow(ui, foot.width(), gap, &sizes, |n, room| {
            if buttons[n].width(room.width()).show(ui) {
                to = Some(n);
            }
        });
    });
    let to = to.and_then(|n| actions.into_iter().nth(n));
    if let Some(action) = to {
        cx.actions.push(Action::PlaylistLive(action));
    }
}

#[cfg(test)]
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
