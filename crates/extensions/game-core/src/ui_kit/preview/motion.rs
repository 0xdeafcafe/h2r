//! How one of the game's screens moves (docs/formats/tags/ui.md, "Animations
//! and transitions"): which track each of its pieces plays when the screen
//! opens, closes, is left for the next, is come back to or waits, and which
//! a list's rows play as another is picked; and where a piece stands at a
//! moment of it. The tracks are in the map's shared UI globals and in its
//! list skins, so one is played by every piece that names it.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use tags::ui::{self as tui, AnimationRef, Keyframe};

use super::{Disc, Retail, RetailEdits};
use crate::ui_kit::animation::row_index;
use crate::ui_kit::spec::ListPlace;
use crate::ui_kit::view::View;

/// The piece that is the whole pane: all the others move with it.
pub const WHOLE: &str = "pane";

/// What sets a screen going.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Going {
    /// It comes in (transition kind 0).
    Open,
    /// It goes for good (kind 2).
    Close,
    /// It gives way to a screen that is opened from it (kind 3).
    Leave,
    /// That one is gone and it is there again (kind 1).
    Return,
    /// It is there and nothing is pressed (kind 4).
    Wait,
    /// Another row of a list is picked.
    Pick,
}

/// Which of an animation's three tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Track {
    Primary,
    Secondary,
    Ambient,
}

/// Where a track is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// Track `track` of animation `index` of the shared UI globals.
    Shared { index: usize, track: Track },
    /// Item animation `item` of list skin `skin`.
    Skin { skin: i16, item: usize },
}

/// What a track does at its end (the engine's playback modes, which the
/// ambient loop style picks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Round {
    /// It stays at its last key.
    #[default]
    Once,
    /// It starts over.
    Again,
    /// It goes back the way it came, and on.
    ThereAndBack,
}

/// Where a piece stands beside its place at rest: how much of it shows and
/// how far it is moved, right and up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub alpha: f32,
    pub shift: [f32; 2],
}

impl Pose {
    pub const REST: Self = Self { alpha: 1.0, shift: [0.0; 2] };
}

/// The poses of the pieces that are not at rest, by their ids.
pub type Poses = BTreeMap<String, Pose>;

/// A piece and the track it plays. Times are in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves {
    /// [`WHOLE`], a piece as [`Disc::retail_view`] names it, or `list.0.lit`
    /// and `list.0.rest`: the row that is picked, and the others.
    pub piece: String,
    pub place: Place,
    /// How long it waits first.
    pub delay: f32,
    pub period: f32,
    pub backwards: bool,
    pub round: Round,
    /// Evenly spaced over the period.
    pub keys: Vec<Keyframe>,
}

impl Moves {
    /// When it is over; of one that goes on, when it has been through once.
    pub fn end(&self) -> f32 {
        let once = self.delay + self.period;
        if self.round == Round::ThereAndBack { once + self.period } else { once }
    }

    /// When key `n` is reached the first time.
    pub fn time(&self, n: usize) -> f32 {
        let last = self.keys.len().saturating_sub(1);
        let n = n.min(last);
        let along = if self.backwards { last - n } else { n };
        self.delay + self.period * along as f32 / last.max(1) as f32
    }

    /// Where it stands `ms` in.
    pub fn at(&self, ms: f32) -> Pose {
        let Some(last) = self.keys.len().checked_sub(1) else { return Pose::REST };
        let gone = (ms - self.delay).max(0.0) / self.period.max(1.0);
        let along = match self.round {
            Round::Once => gone.min(1.0),
            Round::Again => gone.fract(),
            Round::ThereAndBack => 1.0 - (gone % 2.0 - 1.0).abs(),
        };
        let along = if self.backwards { 1.0 - along } else { along } * last as f32;
        let from = (along.floor() as usize).min(last);
        let (a, b) = (&self.keys[from], &self.keys[(from + 1).min(last)]);
        let part = along - from as f32;
        let mix = |a: f32, b: f32| a + (b - a) * part;
        Pose { alpha: mix(a.alpha, b.alpha), shift: [mix(a.offset[0], b.offset[0]), mix(a.offset[1], b.offset[1])] }
    }
}

/// Where everything stands `ms` in; `alone` is the one piece that moves, if
/// only one does.
pub fn poses(all: &[Moves], ms: f32, alone: Option<&str>) -> Poses {
    all.iter().filter(|m| alone.is_none_or(|id| id == m.piece)).map(|m| (m.piece.clone(), m.at(ms))).collect()
}

/// `poses` of pieces that are one within the other: what shows of the
/// innermost, and how far it is moved.
pub fn within(poses: &Poses, ids: &[&str]) -> (u8, [i16; 2]) {
    let mut to = Pose::REST;
    for pose in ids.iter().filter_map(|id| poses.get(*id)) {
        to.alpha *= pose.alpha;
        to.shift = [to.shift[0] + pose.shift[0], to.shift[1] + pose.shift[1]];
    }
    ((to.alpha.clamp(0.0, 1.0) * 255.0).round() as u8, to.shift.map(|v| v.round() as i16))
}

/// Puts the rows of `view` where the poses of list `list` have them.
pub fn pose_rows(view: &mut View, list: &str, poses: &Poses) {
    if poses.is_empty() {
        return;
    }
    let lit = view.focus.as_deref().and_then(row_index);
    let [picked, others] = [format!("{list}.lit"), format!("{list}.rest")];
    for w in &mut view.widgets {
        let Some(row) = row_index(&w.id) else { continue };
        let of = if Some(row) == lit { &picked } else { &others };
        let (alpha, [x, y]) = within(poses, &[WHOLE, list, of]);
        let [top, left, bottom, right] = w.rect;
        w.rect = [top.saturating_add(y), left.saturating_add(x), bottom.saturating_add(y), right.saturating_add(x)];
        w.alpha = (u16::from(w.alpha) * u16::from(alpha) / 255) as u8;
    }
}

impl Going {
    /// The track an animation plays for it, whether from its end, and what
    /// it does once there.
    fn track(self, of: &tui::AnimationCollection) -> Option<(Track, bool, Round)> {
        Some(match self {
            Self::Open => (Track::Primary, false, Round::Once),
            Self::Close => (Track::Primary, true, Round::Once),
            Self::Leave => (Track::Secondary, false, Round::Once),
            Self::Return => (Track::Secondary, true, Round::Once),
            Self::Wait => {
                let round = match of.ambient_loop {
                    1 => Round::ThereAndBack,
                    2 => Round::Again,
                    _ => Round::Once,
                };
                (Track::Ambient, false, round)
            }
            Self::Pick => return None,
        })
    }
}

fn track_of(of: &tui::AnimationCollection, track: Track) -> &tui::Animation {
    match track {
        Track::Primary => &of.primary,
        Track::Secondary => &of.secondary,
        Track::Ambient => &of.ambient,
    }
}

impl Disc {
    /// What each piece of screen `r`, as `edits` leave it, plays. The delay a
    /// piece has in its tag is of its coming in.
    pub fn motion(&self, r: &Retail<'_>, edits: &RetailEdits, going: Going) -> Result<Vec<Moves>> {
        let parts = self.retail_parts(r.tag)?;
        let mut pane = parts.screen.panes.get(r.pane).with_context(|| format!("{} has no pane {}", r.tag, r.pane))?.clone();
        edits.apply(&mut pane, parts.screen.header.0);
        if going == Going::Pick {
            return Ok(pane.lists.iter().enumerate().flat_map(|(i, l)| self.row_moves(l.skin, &format!("list.{i}"), edits)).collect());
        }
        let mut named: Vec<(String, AnimationRef, i32)> = vec![(WHOLE.to_owned(), pane.animation, 0)];
        named.extend(pane.bitmaps.iter().enumerate().map(|(i, b)| (format!("bitmap.{i}"), b.animation, i32::from(b.unknown_06 as i16))));
        named.extend(pane.buttons.iter().enumerate().map(|(i, b)| (format!("button.{i}"), b.animation, i32::from(b.unknown_06 as i16))));
        named.extend(pane.text_blocks.iter().enumerate().map(|(i, t)| (format!("text.{i}"), t.animation, i32::from(t.unknown_06))));
        named.extend(pane.lists.iter().enumerate().map(|(i, l)| (format!("list.{i}"), l.animation, i32::from(l.item_value))));
        let all = named.into_iter().filter_map(|(piece, animation, delay)| {
            let index = animation.index()?;
            let of = self.shared.animation(animation)?;
            let (track, backwards, round) = going.track(of)?;
            let place = Place::Shared { index, track };
            let delay = if going == Going::Open { delay.max(0) as f32 } else { 0.0 };
            moves(piece, place, track_of(of, track), edits, delay, backwards, round)
        });
        Ok(all.collect())
    }

    /// What the rows of a list on skin `skin`, called `list`, play as another
    /// is picked: the list code gives the one under the highlight the skin's
    /// first item animation and the others its third (`0x0022e78a`).
    fn row_moves(&self, skin: i16, list: &str, edits: &RetailEdits) -> Vec<Moves> {
        let Some(of) = self.skins.get(&skin) else { return Vec::new() };
        let rows = [("lit", 0), ("rest", 2)].into_iter().filter_map(|(name, item)| {
            let animation = &of.item_animations.get(item)?.animation;
            moves(format!("{list}.{name}"), Place::Skin { skin, item }, animation, edits, 0.0, false, Round::Once)
        });
        rows.collect()
    }

    /// The same for the list of a screen of ours, which is `list.0`.
    pub fn list_moves(&self, place: ListPlace) -> Vec<Moves> {
        let Ok((.., skin)) = self.skin(place) else { return Vec::new() };
        self.row_moves(skin, "list.0", &RetailEdits::default())
    }

    /// The tag that has list skin `skin`.
    pub fn skin_name(&self, skin: i16) -> Option<String> {
        self.tag_name(*self.shared.skins.get(usize::try_from(skin).ok()?)?)
    }

    /// How many list skins the map has.
    pub fn skin_count(&self) -> i16 {
        i16::try_from(self.shared.skins.len()).unwrap_or(i16::MAX)
    }

    /// The names of the sounds the game's menus make, by the number its code
    /// asks for them by.
    pub fn ui_sounds(&self) -> Vec<Option<String>> {
        self.shared.sounds.iter().map(|r| self.tag_name(*r)).collect()
    }
}

/// `piece` on the track at `place`, as `edits` have it; none for one with
/// nothing on it.
fn moves(piece: String, place: Place, track: &tui::Animation, edits: &RetailEdits, delay: f32, backwards: bool, round: Round) -> Option<Moves> {
    let track = edits.tracks.get(&place).unwrap_or(track);
    (!track.keyframes.is_empty()).then(|| Moves { piece, place, delay, period: track.period_ms as f32, backwards, round, keys: track.keyframes.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(alpha: f32, x: f32) -> Keyframe {
        Keyframe { unknown_00: 0, alpha, offset: [x, 0.0, 0.0] }
    }

    fn fades(round: Round, backwards: bool) -> Moves {
        let place = Place::Shared { index: 0, track: Track::Primary };
        Moves { piece: "text.0".into(), place, delay: 100.0, period: 200.0, backwards, round, keys: vec![key(0.0, -20.0), key(0.5, -4.0), key(1.0, 0.0)] }
    }

    #[test]
    fn a_track_goes_from_key_to_key_after_its_delay() {
        let m = fades(Round::Once, false);
        assert_eq!(m.at(0.0), Pose { alpha: 0.0, shift: [-20.0, 0.0] });
        assert_eq!(m.at(200.0), Pose { alpha: 0.5, shift: [-4.0, 0.0] });
        assert_eq!(m.at(250.0), Pose { alpha: 0.75, shift: [-2.0, 0.0] });
        assert_eq!(m.at(9000.0), Pose::REST, "it stays");
        assert_eq!((m.time(1), m.end()), (200.0, 300.0));
        let back = fades(Round::Once, true);
        assert_eq!(back.at(0.0), Pose::REST);
        assert_eq!(back.at(300.0).alpha, 0.0);
        assert_eq!((back.time(0), back.time(2)), (300.0, 100.0));
    }

    #[test]
    fn an_ambient_track_goes_round_or_there_and_back() {
        assert_eq!(fades(Round::Again, false).at(350.0).alpha, 0.25);
        let m = fades(Round::ThereAndBack, false);
        assert_eq!((m.at(300.0).alpha, m.at(400.0).alpha, m.at(500.0).alpha), (1.0, 0.5, 0.0));
        assert_eq!(m.end(), 500.0);
    }

    #[test]
    fn a_piece_moves_with_what_it_is_in() {
        let all = [Moves { piece: WHOLE.into(), ..fades(Round::Once, false) }, fades(Round::Once, false)];
        let at = poses(&all, 200.0, None);
        assert_eq!(within(&at, &[WHOLE, "text.0"]), (64, [-8, 0]));
        assert_eq!(within(&at, &[WHOLE, "text.1"]), (128, [-4, 0]));
        let alone = poses(&all, 200.0, Some("text.0"));
        assert_eq!(within(&alone, &[WHOLE, "text.1"]), (255, [0, 0]));
    }
}
