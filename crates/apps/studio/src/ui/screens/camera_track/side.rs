//! The panes beside the picture: the values of the point that is picked,
//! and the track's own: where it is, where it shows in the level, and the
//! game it is followed on.

use dear_imgui_rs::Ui;

use super::{CameraTrack, Now};
use crate::app::App;
use crate::app::assets::camera_track::{self as track, PointEdit};
use crate::app::patch_store::package_label;
use crate::ui::kit::button::{Button, toggle};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Boxed, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::layout::Area;
use crate::ui::screens::parts::{Held, button, fact, opens, says, words_in};
use crate::ui::shell::Cx;

pub(super) const RIDES: &str = "Draws it round the unit or the vehicle picked in the level, with a handle on each point";
pub(super) const LIVE: &str = "Every change goes to the running game's own track as it is made";
/// Why it can't be followed on a game, if it can't.
pub(super) const NO_GAME: Option<&str> =
    if cfg!(feature = "native") { None } else { Some("The browser starts no game. h2studio follows a track on one") };
/// Each value of a point's place, and what it says.
const AXES: [(&str, &str, &str); 3] = [
    ("forward", "Forward", "How far in front of the camera marker the camera stands. Behind it is less than 0"),
    ("left", "Left", "How far to the left of the camera marker"),
    ("up", "Up", "How far over the camera marker"),
];

#[derive(Debug, Default)]
pub(super) struct Side {
    /// The bands that are folded: the camera, the level, the game.
    shut: [bool; 3],
    /// The game's track, while it is typed.
    typed: Held,
    /// Why what was typed is no track.
    wrong: Option<String>,
}

/// Why it can't be shown in the level now, if it can't.
pub(super) fn no_ride(app: &App) -> Option<&'static str> {
    app.camera_track_anchor_from_selection().is_none().then_some("Pick a unit or a vehicle in the level first")
}

/// Shows the track round what is picked in the level, or hides it.
pub(super) fn ride(app: &App, on: bool) {
    let anchor = app.camera_track_anchor_from_selection().filter(|_| on);
    track::with(|e| e.anchor = anchor);
}

/// Follows the track on the game's track of its own path, or stops.
pub(super) fn follow(now: &Now, on: bool) {
    track::with(|e| e.live = on.then(|| now.path.clone()));
}

/// A band of a pane, and whether what is under it shows.
fn band(ui: &Ui, id: &str, words: &str, shut: &mut bool) -> bool {
    let mut open = !*shut;
    let shows = opens(ui, id, words, "", &mut open);
    *shut = !open;
    shows
}

impl CameraTrack {
    pub(super) fn point(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##track-point", |col| col.put(|_| {
            match now.on.and_then(|i| Some((i, now.points.get(i)?))) {
                Some((i, p)) => {
                    fact(ui, "track-which", "Point", "Its place, from straight down to straight up", &format!("{i} of {}", now.points.len()));
                    // Its own fields: what is typed in one never lands in the
                    // next point's.
                    let name = format!("track-pitch-{i}");
                    let tip = Tip::new("Pitch", "The camera is here while it looks this far up. Every point's is more than the one before").note("-90 to 90");
                    let mut v = p.pitch().to_degrees();
                    Property { id: &name, tip, ..Property::default() }.show(ui, |w, _| {
                        if Number::new(&name, tip, w).step(1.0, 1).unit("\u{b0} up").ends([-90.0, 90.0]).show(ui, &mut v) {
                            self.hold(cx.app, &PointEdit::One { index: i, position: None, pitch: Some(v), orientation: None });
                        }
                    });
                    for (axis, (id, name, does)) in AXES.into_iter().enumerate() {
                        let id = format!("track-{id}-{i}");
                        let tip = Tip::new(name, does).note("World units");
                        let mut position = p.position;
                        Property { id: &id, tip, ..Property::default() }.show(ui, |w, _| {
                            if Number::new(&id, tip, w).step(0.01, 3).unit("units").show(ui, &mut position[axis]) {
                                self.hold(cx.app, &PointEdit::One { index: i, position: Some(position), pitch: None, orientation: None });
                            }
                        });
                    }
                }
                None => words_in(ui, "Press a point in the picture or in the list to change its values"),
            }
            if !band(ui, "track-camera", "The camera now", &mut self.side.shut[0]) {
                return;
            }
            if let Some(at) = track::sample(&now.points, now.pitch) {
                let turned = format!("{:.1}\u{b0} up", now.pitch);
                fact(ui, "track-now-pitch", "Pitch", "Which way it looks: the number under the picture turns it", &turned);
                for (v, (id, name, does)) in at.into_iter().zip(AXES) {
                    fact(ui, &format!("track-now-{id}"), name, does, &format!("{v:.3}"));
                }
            }
        }));
    }

    /// `edit` while its value is dragged or typed: one step once it is let
    /// go.
    fn hold(&mut self, app: &mut App, edit: &PointEdit) {
        if let Err(why) = app.camera_track_hold(edit) {
            app.error(format!("Camera track: {why}"));
        } else {
            self.holding = true;
        }
    }

    pub(super) fn track(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##track-own", |col| col.put(|_| {
            if let Some(said) = &now.said {
                says(ui, Level::Info, said);
            }
            fact(ui, "track-path", "Path", "What a unit or a seat names it by", &now.path);
            fact(ui, "track-package", "Package", "Every change is written to it as it is made", package_label(&now.package));
            if band(ui, "track-level", "In the level", &mut self.side.shut[1]) {
                let shown = now.anchor.is_some();
                let words = if shown { "Ride on what is picked now" } else { "Show it in the level" };
                let off = no_ride(cx.app);
                if button(ui, Button::new("track-ride-on", words, RIDES).icon(Icon::Level).off(off)) {
                    ride(cx.app, true);
                }
                if shown && button(ui, Button::new("track-hide", "Hide it", "Takes it out of the level's picture")) {
                    ride(cx.app, false);
                }
            }
            if NO_GAME.is_none() && band(ui, "track-game", "On the game", &mut self.side.shut[2]) {
                self.game(ui, now);
            }
        }));
    }

    /// The running game's track that this one is followed on.
    fn game(&mut self, ui: &Ui, now: &Now) {
        let tip = Tip::new("Follow it", LIVE);
        let mut on = now.live.is_some();
        Property { id: "track-follow", tip, ..Property::default() }.show(ui, |_, _| {
            if toggle(ui, "track-follow", &tip, &mut on, false, None) {
                follow(now, on);
            }
        });
        let Some(onto) = &now.live else {
            self.side.wrong = None;
            return;
        };
        let tip = Tip::new("Game's track", "The track of the game that takes the changes, by its path. It needs as many points as this one");
        Property { id: "track-onto", tip, ..Property::default() }.show(ui, |width, _| {
            let Some(typed) = self.side.typed.show(ui, "track-onto", &Boxed { tip, width, ..Boxed::default() }, &now.path, onto) else { return };
            match track::key_of(typed.trim()) {
                Ok(key) => {
                    self.side.wrong = None;
                    track::with(|e| e.live = Some(key.path));
                }
                Err(why) => self.side.wrong = Some(why),
            }
        });
        if let Some(why) = &self.side.wrong {
            says(ui, Level::Error, why);
        }
    }
}
