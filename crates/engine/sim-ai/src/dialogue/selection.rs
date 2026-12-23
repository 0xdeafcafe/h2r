//! The choice every speaker search makes (`20e460`, `20e580`, `20e720`, `20ea60`, `20ec80`,
//! `20eeb0`): each candidate unit is asked for the event's line ([`Line::hear`], `20d8c0`), one that
//! says a line of weight above 0 is scored, and the best score above 0 is kept ([`Best`]). The
//! search writes the kept line's four values to its [`SpeakerSearch`] whether or not it kept one
//! ([`Best::answer`]).
//!
//! The group searches score a line by its player weighting times its weight
//! ([`Best::consider`]); the search near the subject scales that by the candidate's distance
//! (`nearby::nearness`) and offers the score itself ([`Best::offer`]).

use super::{NONE, SpeakerSearch, dialogue_unit_can_vocalize, player_weighting};
use crate::cx::AiCx;

/// The vocalization word of no line.
pub(super) const NO_LINE: u16 = 0xffff;
/// `[0x45dbd8]`, `0.0`: the weight a line must be above to be weighed.
pub(super) const MIN_WEIGHT: f32 = 0.0;

/// The event a search asks each candidate to speak for: `20d8c0`'s inputs but the speaker.
pub(super) struct Line {
    pub(super) cause: u32,
    pub(super) vocalizations: u32,
    pub(super) pattern: u32,
    pub(super) subject: u32,
    pub(super) parent: u32,
}

/// What a candidate says (`20d8c0`) and its player weighting (`20e190`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heard {
    pub(super) vocalization: u16,
    pub(super) found: u32,
    pub(super) weight: f32,
    pub(super) player_weight: f32,
}

impl Heard {
    /// The line's score before any distance: the player weighting times the weight (`mulss`).
    pub(super) fn score(&self) -> f32 {
        self.player_weight * self.weight
    }
}

impl Line {
    /// The line `unit` says, none when it says none or its weight is not above [`MIN_WEIGHT`] (a
    /// NaN is not, as `comiss` and `jbe` take it); the player weighting is asked only of a unit
    /// that says one.
    pub(super) async fn hear(&self, cx: &mut AiCx<'_>, unit: u32) -> Option<Heard> {
        let mut said = SpeakerSearch::default();
        let vocalization = dialogue_unit_can_vocalize(
            cx,
            self.cause,
            self.vocalizations,
            self.pattern,
            unit,
            self.subject,
            self.parent,
            &mut said,
        )
        .await;
        if vocalization == NO_LINE || !(said.weight > MIN_WEIGHT) {
            return None;
        }
        let player_weight = player_weighting(cx, unit).await;
        Some(Heard { vocalization, found: said.found, weight: said.weight, player_weight })
    }
}

/// The best candidate so far, as the searches' locals hold it: none, no line, and 0 for the
/// weights and the score to beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Best {
    pub(super) unit: u32,
    pub(super) heard: Heard,
    pub(super) score: f32,
}

impl Best {
    pub(super) fn new() -> Self {
        Self { unit: NONE, heard: Heard { vocalization: NO_LINE, found: NONE, weight: 0.0, player_weight: 0.0 }, score: 0.0 }
    }

    /// Keeps `unit` when its score is above the best so far (a NaN never is), so the first of
    /// equal scores stays.
    pub(super) fn offer(&mut self, unit: u32, heard: Heard, score: f32) {
        if score > self.score {
            *self = Self { unit, heard, score };
        }
    }

    /// Asks `unit` for the line and offers what it says at [`Heard::score`], as the group searches
    /// (`20ea60`, `20ec80`, `20eeb0`) weigh their members.
    pub(super) async fn consider(&mut self, cx: &mut AiCx<'_>, line: &Line, unit: u32) {
        if let Some(heard) = line.hear(cx, unit).await {
            self.offer(unit, heard, heard.score());
        }
    }

    /// Writes the search's four values and answers the speaker. The vocalization is a word store:
    /// the high word of the search's value is left as it is.
    pub(super) fn answer(self, s: &mut SpeakerSearch) -> u32 {
        s.found = self.heard.found;
        s.vocalization = (s.vocalization & 0xffff_0000) | u32::from(self.heard.vocalization);
        s.weight = self.heard.weight;
        s.player_weight = self.heard.player_weight;
        self.unit
    }
}
