//! Before and now side by side in the World while many colours change.
//!
//! ```text
//!  the panes open ─ the camera rests ─> a still of the level as it was
//!  the camera moves ─ it rests again ─> a still of now over everything
//!                                       the level as it was, for one still
//!                                       the level as it is to be again
//! ```
//!
//! The World draws one level, so what it was is a still picture of it, true
//! for one place of the camera. Taking another puts everything back for as
//! long as that takes, with a still of now in front so that nobody sees it.

use std::sync::Arc;
use std::time::Duration;

use agent_proto::picture::PictureCamera;
use timeline::host_clock::Instant;

use super::together::Hidden;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::ui::kit::colour::many::{self, Shows};

/// How long the camera is still before it rests.
const RESTS: Duration = Duration::from_millis(350);
/// How long a change takes to reach the renderer's process at least.
const SENT: Duration = Duration::from_millis(250);
/// How long a still is waited for.
const LONG: Duration = Duration::from_secs(8);

/// Where the level is seen from, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    camera: PictureCamera,
    size: [u32; 2],
}

/// The level as it looked once.
struct Still {
    view: View,
    picture: Arc<Picture>,
}

#[derive(Default)]
enum Stage {
    #[default]
    Rests,
    /// The level is as it was, for its still.
    AsItWas { since: Instant, hidden: Hidden },
    /// It is on its way to what it is to be.
    Again { since: Instant },
}

/// What the World lays over its picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Over {
    /// The level as it was, from where the camera is.
    pub before: Option<Arc<Picture>>,
    /// A still of now, over the picture while that is of something else.
    pub now: Option<Arc<Picture>>,
}

#[derive(Default)]
pub(crate) struct Compare {
    stage: Stage,
    /// Where the camera is, and since when.
    at: Option<(View, Instant)>,
    before: Option<Still>,
    now: Option<Still>,
    /// When it was last told to be something else.
    told: Option<Instant>,
    /// It took too long from here: it is not tried again until the camera
    /// moves.
    gave_up: Option<View>,
}

impl Compare {
    /// What to draw over the World's picture.
    pub(crate) fn over(&self) -> Over {
        let here = self.at.map(|(view, _)| view);
        let of = |still: &Option<Still>| still.as_ref().filter(|s| Some(s.view) == here).map(|s| s.picture.clone());
        Over { before: of(&self.before), now: of(&self.now) }
    }

    /// The level is told to be something else.
    pub(super) fn told(&mut self) {
        self.told = Some(Instant::now());
    }

    /// The camera is at `view` now. Whether it moved.
    fn sees(&mut self, view: View, now: Instant) -> bool {
        let same = self.at.is_some_and(|(at, _)| at == view);
        if !same {
            self.at = Some((view, now));
        }
        !same
    }

    fn rested(&self, now: Instant) -> bool {
        self.at.is_some_and(|(_, since)| now.saturating_duration_since(since) >= RESTS)
            && self.told.is_none_or(|told| now.saturating_duration_since(told) >= SENT)
    }

    /// Whether what the level was has to be seen again from here.
    fn wants(&self, changed: bool, shows: Shows) -> bool {
        let here = self.at.map(|(view, _)| view);
        let has = self.before.as_ref().is_some_and(|s| Some(s.view) == here);
        // With nothing changed the level is what it was: it costs nothing.
        !has && (!changed || shows != Shows::Now && self.gave_up != here)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn colours_over(&self) -> Over {
        self.colours.compare.over()
    }

    /// Why the World does not show the level as Studio draws it, whose
    /// colours follow as they are changed.
    pub(crate) fn colours_no_picture(&self) -> Option<&'static str> {
        let shows = self.pairing.level_view.shows(self.session.world_rev());
        (!shows).then_some("Studio's own picture of the level is not up yet")
    }

    /// Why there is no level as it was to show, or none yet.
    pub(crate) fn colours_compare_why(&self) -> Option<&'static str> {
        let c = &self.colours.compare;
        if let Some(why) = self.colours_no_picture() {
            return Some(why);
        }
        let here = c.at.map(|(view, _)| view);
        if c.over().before.is_some() {
            None
        } else if here.is_some() && c.gave_up == here {
            Some("The level as it was could not be taken from here. Move the camera to try again")
        } else {
            Some("Taking the level as it was")
        }
    }

    /// The renderer's picture as it is now, with its pixels.
    fn colours_still(&mut self, view: View) -> Option<Still> {
        let frame = self.pairing.level_view.picture_mut()?.snapshot(std::time::Instant::now())?;
        if frame.camera != Some(view.camera) || [frame.width, frame.height] != view.size || frame.rgba.is_empty() {
            return None;
        }
        let mut rgba = frame.rgba.clone();
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        Some(Still { view, picture: Arc::new(Picture { width: frame.width, height: frame.height, rgba }) })
    }

    /// Once a frame, while the level's colours are changed.
    pub(super) fn colours_compare(&mut self) {
        if !self.level_colours_open() {
            return;
        }
        let now = Instant::now();
        let world = self.session.world_rev();
        let level = &self.pairing.level_view;
        let frame = level.picture().and_then(|p| p.frame()).filter(|_| level.shows(world));
        let Some(view) = frame.and_then(|f| Some(View { camera: f.camera?, size: [f.width, f.height] })) else {
            self.colours_compare_leave();
            return;
        };
        let moved = self.colours.compare.sees(view, now);
        let still = level_rests(self, world);
        let changed = many::changed();
        let shows = many::shows();
        match &self.colours.compare.stage {
            Stage::Rests => {
                let c = &self.colours.compare;
                if !c.wants(changed, shows) {
                    return;
                }
                if !c.rested(now) || !still {
                    // Finish caching the unedited view even if the user
                    // leaves Shows on Now before making the first change.
                    if shows != Shows::Now || still {
                        crate::perf::keep_drawing("before and now");
                    }
                    return;
                }
                if !changed {
                    self.colours.compare.before = self.colours_still(view);
                    return;
                }
                let Some(shown) = self.colours_still(view) else { return };
                self.colours.compare.now = Some(shown);
                match self.colours_hide() {
                    Ok(Some(hidden)) => self.colours.compare.stage = Stage::AsItWas { since: now, hidden },
                    Ok(None) => self.colours.compare.now = None,
                    Err(why) => {
                        (self.colours.compare.now, self.colours.compare.gave_up) = (None, Some(view));
                        self.error(why);
                    }
                }
            }
            Stage::AsItWas { since, .. } => {
                crate::perf::keep_drawing("before and now");
                let waited = now.saturating_duration_since(*since);
                if waited >= SENT && still && !moved {
                    self.colours.compare.before = self.colours_still(view);
                    // One that cannot be read here will not be next time.
                    if self.colours.compare.before.is_none() {
                        self.colours.compare.gave_up = Some(view);
                    }
                } else if waited >= LONG {
                    self.colours.compare.gave_up = Some(view);
                } else if !moved {
                    return;
                }
                self.colours_compare_leave();
            }
            Stage::Again { since } => {
                crate::perf::keep_drawing("before and now");
                let waited = now.saturating_duration_since(*since);
                if moved || waited >= LONG || waited >= SENT && still {
                    (self.colours.compare.stage, self.colours.compare.now) = (Stage::Rests, None);
                }
            }
        }
    }

    /// The level is to be what it is to be again, if it is not.
    pub(super) fn colours_compare_leave(&mut self) {
        if !matches!(self.colours.compare.stage, Stage::AsItWas { .. }) {
            return;
        }
        let again = Stage::Again { since: Instant::now() };
        if let Stage::AsItWas { hidden, .. } = std::mem::replace(&mut self.colours.compare.stage, again)
            && let Err(why) = self.colours_again(hidden)
        {
            self.error(why);
        }
    }
}

/// Whether the renderer has drawn every change there is.
fn level_rests(app: &App, world: u64) -> bool {
    app.pairing.level_view.ready_for_capture(world) && !app.colours.pictures.behind()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(x: f32) -> View {
        let camera = PictureCamera { position: [x, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0, near: 0.1, far: 100.0 };
        View { camera, size: [4, 4] }
    }

    fn still(view: View) -> Option<Still> {
        Some(Still { view, picture: Arc::new(Picture { width: 1, height: 1, rgba: vec![0; 4] }) })
    }

    #[test]
    fn a_still_is_only_true_from_where_it_was_taken() {
        let mut c = Compare { before: still(view(0.0)), ..Compare::default() };
        let start = Instant::now();
        assert!(c.sees(view(0.0), start) && c.over().before.is_some());
        assert!(!c.sees(view(0.0), start));
        assert!(!c.rested(start) && c.rested(start + RESTS));
        assert!(c.sees(view(1.0), start) && c.over().before.is_none());
    }

    /// What the level was is had for nothing before the first change, and
    /// after that only when somebody looks at it.
    #[test]
    fn the_level_is_only_put_back_for_somebody_who_looks() {
        let mut c = Compare::default();
        c.sees(view(0.0), Instant::now());
        assert!(c.wants(false, Shows::Now));
        assert!(!c.wants(true, Shows::Now) && c.wants(true, Shows::Both));
        c.gave_up = Some(view(0.0));
        assert!(!c.wants(true, Shows::Both), "not again from here");
        c.before = still(view(0.0));
        assert!(!c.wants(false, Shows::Both));
    }
}
