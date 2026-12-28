//! **All levels** of the Library in the browser
//! (docs/apps/studio-web/web-editor.md, "Every map's tags at once"): the tags
//! of every map of the disc once they are read, and until then how far that
//! is. A tag the open map lacks opens with a level that has it.

use dear_imgui_rs::Ui;

use super::{LibraryUi, Tag};
use crate::app::App;
use crate::app::every_map::{Stage, held_by};
use crate::app::graph::{Address, Index};
use crate::app::kinds;
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::touch::text;

/// The room the line under the list takes.

/// Every tag of `index`, by path.
pub(super) fn listed(index: &Index) -> Vec<Tag> {
    let mut all: Vec<Tag> = index
        .tags()
        .iter()
        .map(|key| {
            let group = ::tags::defs::fourcc_text(key.group);
            Tag { address: format!("tag:{group}:{}", key.path), group: kinds::normalise_group(&group), path: key.path.clone() }
        })
        .collect();
    all.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.group.cmp(&b.group)));
    all
}

/// In place of the list: how far the reading is, and what starts and stops
/// it.
pub(super) fn waiting(ui: &Ui, app: &mut App) {
    let room = ui.content_region_avail();
    let read = |words: &'static str| Some((words, "Reads the tags of every level of the disc, one level after another"));
    match app.every_map.stage.clone() {
        Stage::NoDisc => {
            feedback::empty(ui, "library-every-none", Icon::Folder, "No disc is open", "Home opens a disc or a game folder", None, room);
        }
        Stage::Unread { missing, of } => {
            let some = format!("{} of {of} levels are read", of.saturating_sub(missing));
            let (words, act) = if missing < of { (&some[..], "Read the rest") } else { ("Not read yet", "Read every level") };
            if feedback::empty(ui, "library-every-unread", Icon::Folder, words, "Each is read once and kept here", read(act), room) {
                app.read_every_map();
            }
        }
        Stage::Failed(why) => {
            if feedback::empty(ui, "library-every-failed", Icon::Folder, "No level could be read", &why, read("Try again"), room) {
                app.read_every_map();
            }
        }
        stage @ (Stage::Looking | Stage::Reading { .. } | Stage::Read) => {
            let (words, done) = match &stage {
                Stage::Reading { map, done, of } => (format!("Reading {map}, {done} of {of}"), Some(*done as f32 / (*of).max(1) as f32)),
                _ => ("Looking for what is kept".to_owned(), None),
            };
            let body = Area::here(ui, room).pad(Pad::sides(space::icon(), 0.0));
            let mut dock = Dock::new(ui, body);
            dock.top(size::ROW, |line| feedback::message(ui, Level::Info, &words, line.width()));
            dock.top(space::WORD, |line| feedback::progress(ui, line.width(), done));
            dock.fill(|_| {
                if Button::new("library-every-stop", "Stop", "The levels that are read stay read").off(done.is_none().then_some("Nothing is being read yet")).show(ui) {
                    app.stop_every_map();
                }
            });
            crate::perf::keep_drawing("every level's tags");
        }
    }
}

/// The levels that hold the tag that is picked, where the open map has it
/// not.
pub(super) fn away(app: &App, st: &LibraryUi) -> Option<Vec<String>> {
    let picked = st.selected.as_ref().filter(|address| !st.level_tags.contains_key(*address))?;
    Some(app.levels_with(&Address::parse(picked).ok()?)).filter(|levels| !levels.is_empty())
}

/// The line under the list, for a tag of `levels`: which they are, and the way
/// to it.
pub(super) fn foot(ui: &Ui, app: &mut App, st: &LibraryUi, levels: &[String]) {
    let foot = Area::here(ui, [ui.content_region_avail()[0], size::form_row()]);
    let words = format!("Open {}", levels[0]);
    let button = Button::new("library-every-open", &words, "Opens that level, then the tag").tone(Tone::Link).off(app.start.reading.is_some().then_some("Something is being read")).beside_field();
    let pressed = foot.draw(ui, |area| {
        let mut dock = Dock::new(ui, area.pad(Pad::sides(space::icon(), 0.0)));
        let pressed = dock.gap(space::icon()).right(Len::Is(button.natural(ui)), |link| {
            link.stick(Stick::Centre, [link.width(), size::field()]).draw(ui, |_| button.show(ui)).unwrap_or_default()
        });
        dock.fill(|area| {
            let ([x, y], _) = area.corners();
            text(ui, &theme::paint(), x, y, area.height(), area.width(), t::DIM, &held_by(levels));
        });
        pressed.unwrap_or_default()
    }).unwrap_or_default();
    if let Some(address) = st.selected.as_ref().filter(|_| pressed) {
        open(app, address);
    }
}

/// Open a level that has the tag at `address`, then the tag.
pub(super) fn open(app: &mut App, address: &str) {
    let Ok(address) = Address::parse(address) else { return };
    let went = match app.levels_with(&address).first() {
        Some(map) => app.open_in(map, Some(&address)),
        None => Err(format!("No level that is read has {address}")),
    };
    if let Err(why) = went {
        app.error(why);
    }
}
