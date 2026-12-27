//! The screen shown at a moment of it: opening or closing, as another row is
//! picked, or with a row lit that the walk through the menus is on. The
//! picture at rest ([`UiScreens::shot`]) stays as it is.

use anyhow::Context as _;

use super::{Pick, Shot, UiScreens, edit};
use crate::app::screen_kit::ui_kit::animation::{AnimatedView, Phase, Transition};
use crate::app::screen_kit::ui_kit::preview::motion::{Going, Moves, Poses};
use crate::app::screen_kit::ui_kit::preview::{self, Disc, RetailEdits};

/// How it stands beside how it is at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    /// Of a screen of ours, which the kit moves.
    pub phase: Phase,
    /// The pieces that are not where they are at rest.
    pub poses: Poses,
    /// The row that is lit of one of the game's, by its list.
    pub lit: Option<(usize, usize)>,
}

impl Default for Stand {
    fn default() -> Self {
        Self { phase: Phase::Rest, poses: Poses::new(), lit: None }
    }
}

impl UiScreens {
    /// The screen shown as `stand` has it.
    pub fn posed(&mut self, stand: &Stand) -> Option<&Shot> {
        let of = self.shot()?.rev;
        let pick = self.pick.clone()?;
        let still = match &pick {
            Pick::Native { .. } => stand.phase == self.animation && stand.poses.is_empty(),
            Pick::Retail { .. } => stand.poses.is_empty() && stand.lit.is_none(),
        };
        if still {
            return self.shot();
        }
        if self.posed.as_ref().is_none_or(|(at, was, _)| *at != of || was != stand) {
            self.rev += 1;
            let drawn = match &pick {
                Pick::Native { state, .. } => {
                    let resting = std::mem::replace(&mut self.animation, stand.phase);
                    self.poses = stand.poses.clone();
                    let drawn = self.drawn(("a screen that moves", 0), |s| s.draw_native(state));
                    self.animation = resting;
                    self.poses.clear();
                    drawn
                }
                Pick::Retail { tag, sample } => self.drawn(("a screen that moves", 0), |s| {
                    let edits = RetailEdits { poses: stand.poses.clone(), lit: stand.lit, ..s.edit.retail_edits(tag) };
                    s.draw_retail_with(tag, sample.as_deref(), &edits)
                }),
            };
            match drawn {
                Some(Ok(shot)) => self.posed = Some((of, stand.clone(), shot)),
                // The moment before it stays until this one is here.
                None if self.posed.as_ref().is_some_and(|(at, ..)| *at == of) => {}
                None => return self.shot(),
                Some(Err(e)) => {
                    self.last = Some(format!("draw failed: {e:#}"));
                    self.posed = None;
                }
            }
        }
        self.posed.as_ref().map(|(_, _, shot)| shot)
    }

    /// What the pieces of the screen shown play as `going` sets it going, in
    /// the tracks as they are edited. Of a screen of ours only its rows play
    /// tracks of the game's. Nothing while its bytes are on their way.
    pub fn moves(&mut self, going: Going) -> Option<Result<Vec<Moves>, String>> {
        let pick = self.pick.clone()?;
        let read = self.drawn(("how a screen moves", 0), |s| match &pick {
            Pick::Retail { tag, sample } => {
                let mut edits = s.edit.retail_edits(tag);
                edits.tracks = s.edit.tracks.clone();
                let disc = s.disc_of(tag).context("retail screens need the disc")?;
                disc.motion(&edit::retail_pick(tag, sample.as_deref()), &edits, going)
            }
            Pick::Native { .. } if going != Going::Pick => Ok(Vec::new()),
            Pick::Native { .. } => {
                let docs = s.shown_docs();
                let spec = edit::ours::with_docs(&docs, || s.spec()).context("no page")?;
                Ok(s.disc().map(|disc| disc.list_moves(spec.list)).unwrap_or_default())
            }
        });
        read.map(|moves| moves.map_err(|e| format!("{e:#}")))
    }

    /// How much shows of each part of our screen shown at every tick of
    /// `way`. Nothing for one of the game's.
    pub fn sampled(&mut self, way: Transition) -> Option<Vec<(String, Vec<u8>)>> {
        let Some(Pick::Native { state, .. }) = self.pick.clone() else { return None };
        let read = self.drawn(("how a screen of ours moves", 0), |s| {
            let docs = s.shown_docs();
            let spec = edit::ours::with_docs(&docs, || s.spec()).context("no page")?;
            let from = match s.disc() {
                Some(d) => preview::From::Disc(d),
                None => preview::From::Synthetic,
            };
            let view = edit::ours::with_docs(&docs, || from.view(&spec, &state))?;
            Ok(AnimatedView::new(view, spec.animation, spec.dialog.is_some()).sampled(way))
        });
        read?.ok()
    }

    /// The tag of list skin `skin`, by the name it has in the map of the
    /// screen shown.
    pub(super) fn skin_name(&mut self, skin: i16) -> Option<String> {
        self.shown_disc()?.skin_name(skin)
    }

    pub(super) fn skin_count(&mut self) -> i16 {
        self.shown_disc().map_or(0, Disc::skin_count)
    }

    /// The names of the sounds the menus make.
    pub fn sound_names(&mut self) -> Vec<Option<String>> {
        self.disc().map(Disc::ui_sounds).unwrap_or_default()
    }
}
