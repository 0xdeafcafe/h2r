//! The Clip screen's menus: a bone's, in the picture, the tree and the
//! timeline, and those of what is on the timeline.

use anim_edit::Interp;
use anim_edit::graph::{CHANGE_POINTS, EVENTS, EventList};
use dear_imgui_rs::Ui;

use super::{act, duplicate, go};
use crate::app::App;
use crate::app::anim::bench::{Act, Showing, Starts};
use crate::app::anim::find::event_words;
use crate::app::anim::sheet::{Of, bar_of};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::Item;
use crate::ui::kit::tips::Bound;

const NOTHING_COPIED: &str = "Copy some keys first";

/// How a key goes to the next, in words.
pub(super) const BETWEEN: [(Interp, &str, &str); 3] = [
    (Interp::Smooth, "Smooth", "Eases out of the key and into the next"),
    (Interp::Linear, "Evenly", "Goes to the next at one speed"),
    (Interp::Step, "Jump", "Stays as it is, then jumps to the next"),
];

pub(super) fn fit(ui: &Ui) -> bool {
    let does = "Moves until the bone picked, or all of him, fills the picture";
    MenuRow::new("clip-menu-fit", "Fit him").does(does).icon(Icon::Fit).key(Bound::Panel("Show what is picked, or all of it")).show(ui)
}

fn copied(ui: &Ui, app: &mut App, off: Option<&str>) {
    if MenuRow::new("clip-menu-copy", "Copy the keys").does("The keys picked, or those of the bones picked here").icon(Icon::Copy).key(Bound::Panel("Copy the keys picked, or those here")).off(off).show(ui) {
        act(app, &Act::Copy {});
    }
    let none = off.or((!app.anim.bench.has_copied()).then_some(NOTHING_COPIED));
    for (id, words, does, key, across) in [
        ("clip-menu-paste", "Put them here", "The keys that were copied, from the playhead on", "Put the copied keys here", false),
        ("clip-menu-across", "Put them on the other side", "The keys that were copied, on the bones of the other side", "Put the copied keys on the other side", true),
    ] {
        if MenuRow::new(id, words).does(does).icon(Icon::Paste).key(Bound::Panel(key)).off(none).show(ui) {
            act(app, &Act::Paste { across });
        }
    }
}

/// About the bones that are picked.
pub(super) fn bone(ui: &Ui, app: &mut App, s: &Showing) {
    let off = s.why.as_deref();
    let bones = off.or(app.anim.bench.bones.is_empty().then_some("Pick a bone first"));
    if MenuRow::new("clip-menu-key", "Key it here").does("Holds the bones picked as they stand, or the whole body with none").icon(Icon::Key).key(Bound::Panel("Key what is picked here, or the whole body")).off(off).show(ui) {
        act(app, &Act::Key {});
    }
    if MenuRow::new("clip-menu-mirror", "Mirror it").does("Gives the other side the same here").icon(Icon::Mirror).key(Bound::Panel("Mirror what is picked, or the whole clip")).off(off).show(ui) {
        act(app, &Act::Mirror {});
    }
    menu::rule(ui);
    copied(ui, app, off);
    menu::rule(ui);
    if MenuRow::new("clip-menu-thin", "Only every other key").does("Takes away every other key of the bones picked").off(bones).show(ui) {
        act(app, &Act::Thin {});
    }
    if MenuRow::new("clip-menu-clear", "Clear").does("Takes away every key of the bones picked").danger().off(bones).show(ui) {
        act(app, &Act::Clear {});
    }
}

/// What the game does at `frame`: which.
fn moments(ui: &Ui, app: &mut App, s: &Showing, frame: usize) {
    menu::group(ui, &format!("At frame {frame}"));
    let off = s.retail().is_none().then_some("A new clip gets its moments once it is saved and built into the graph");
    for event in (0..EVENTS.len() as i16).chain(CHANGE_POINTS) {
        let words = event_words(event);
        let id = format!("clip-moment-{event}");
        let does = if CHANGE_POINTS.contains(&event) { "A way to another state can wait for this" } else { "The game does this when the clip gets here" };
        if MenuRow::new(&id, &words).does(does).icon(Icon::Flag).off(off).show(ui) {
            act(app, &Act::Moment { starts: Starts::Event(event), frame: Some(frame) });
        }
    }
}

/// The menu of `item` on the timeline, asked for at `frame`.
pub(super) fn on_timeline(ui: &Ui, app: &mut App, s: &Showing, item: Option<Item>, frame: usize) {
    let off = s.why.as_deref();
    match item {
        Some(Item::Track(id)) => match Of::from_id(id) {
            Some(Of::Moments) => moments(ui, app, s, frame),
            Some(Of::Sounds) => {
                let why = Some("Drag a sound or an effect here from the Library");
                MenuRow::new("clip-menu-sound", "Add a sound").does("Starts it with the clip").icon(Icon::Sound).off(why).show(ui);
            }
            Some(Of::Bone(_) | Of::Channel(..)) => bone(ui, app, s),
            Some(Of::Moves) | None => {
                let why = Some("How a clip moves him is made with it, and nothing here changes it yet");
                MenuRow::new("clip-menu-moves", "Change how it moves him").does("How far the clip takes him").off(why).show(ui);
            }
        },
        Some(Item::Clip(id)) => bar(ui, app, s, id, frame),
        Some(Item::Key(_)) => {
            menu::sub(ui, "clip-menu-between", "Between keys", "How it goes from the keys picked to the next", off, || {
                for (shape, words, does) in BETWEEN {
                    if MenuRow::new(words, words).does(does).show(ui) {
                        act(app, &Act::Between { shape });
                    }
                }
            });
            menu::rule(ui);
            copied(ui, app, off);
            if MenuRow::new("clip-menu-again", "Once more here").does("Puts the keys picked at the playhead as well").icon(Icon::Duplicate).key(Bound::Panel("Duplicate what is picked")).off(off).show(ui) {
                duplicate(app);
            }
            menu::rule(ui);
            if MenuRow::new("clip-menu-unkey", "Take them away").does("The keys picked").icon(Icon::Delete).key(Bound::Panel("Delete what is picked")).danger().off(off).show(ui) {
                act(app, &Act::Unkey {});
            }
        }
        None => {
            copied(ui, app, off);
            menu::rule(ui);
            moments(ui, app, s, frame);
        }
    }
}

/// About a moment, a sound or an effect.
fn bar(ui: &Ui, app: &mut App, s: &Showing, id: u32, frame: usize) {
    let Some((list, index)) = bar_of(id) else { return };
    if MenuRow::new("clip-menu-go", "Go to it").does("Puts the playhead where it starts").show(ui) {
        let at = app.clip_graph_read().and_then(|g| {
            let clip = g.clips.get(s.retail()?)?;
            clip.events.iter().find(|e| e.what.list() == list && e.index == index).map(|e| e.frame)
        });
        go(app, s, at.and_then(|f| usize::try_from(f).ok()).unwrap_or(frame));
    }
    if MenuRow::new("clip-menu-here", "Bring it here").does("It starts at the playhead").show(ui) {
        let frame = app.anim.bench.frame();
        act(app, &Act::MoveMoment { list, index, frame });
    }
    menu::rule(ui);
    let words = if list == EventList::Frame { "The game does nothing there any more" } else { "It starts no more with the clip" };
    if MenuRow::new("clip-menu-gone", "Take it away").does(words).icon(Icon::Delete).key(Bound::Panel("Delete what is picked")).danger().show(ui) {
        act(app, &Act::RemoveMoment { list, index });
    }
}
