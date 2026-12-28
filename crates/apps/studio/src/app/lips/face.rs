//! Facial keys for the Lips portrait, kept with the timing sheet.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sound_edit::lipsync::{self, Key};

use super::{App, Sheet, HZ};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceTrack {
    Brows,
    Blinks,
}

impl FaceTrack {
    pub(crate) const ALL: [Self; 2] = [Self::Brows, Self::Blinks];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Brows => "Brows",
            Self::Blinks => "Blinks",
        }
    }

    pub(crate) fn neutral(self) -> f32 {
        match self {
            Self::Brows => 0.5,
            Self::Blinks => 0.0,
        }
    }
}

impl Sheet {
    pub(crate) fn face_keys(&self, track: FaceTrack) -> &[Key] {
        match track {
            FaceTrack::Brows => &self.brows,
            FaceTrack::Blinks => &self.blinks,
        }
    }

    pub(super) fn face_keys_mut(&mut self, track: FaceTrack) -> &mut Vec<Key> {
        match track {
            FaceTrack::Brows => &mut self.brows,
            FaceTrack::Blinks => &mut self.blinks,
        }
    }

    pub(crate) fn face_at(&self, track: FaceTrack, at: f32) -> f32 {
        let keys = self.face_keys(track);
        let tick = at * HZ;
        let next = keys.partition_point(|key| key.tick as f32 <= tick);
        match (next.checked_sub(1).map(|i| keys[i]), keys.get(next)) {
            (Some(a), Some(b)) => {
                let part = (tick - a.tick as f32) / (b.tick - a.tick) as f32;
                a.value + (b.value - a.value) * part
            }
            (Some(key), None) => key.value,
            (None, _) => track.neutral(),
        }
    }
}

pub(super) fn check_keys(keys: &[Key], ticks: usize) -> Result<(), String> {
    if keys.is_empty() {
        return Ok(());
    }
    lipsync::curve_from_keys(keys, ticks).map(drop)
}

impl App {
    pub(super) fn lips_face_track(&mut self, track: FaceTrack) -> Result<(), String> {
        let rig = self.lips_face_rig()?;
        if rig.moves(track) {
            Ok(())
        } else {
            Err(match track {
                FaceTrack::Brows => "The speaker's rig has no brow bones",
                FaceTrack::Blinks => "The speaker's rig has no paired eyelid bones",
            }.to_owned())
        }
    }

    /// `actor` speaks `sound`, with a face that moves, as if one was read
    /// from its model.
    #[cfg(test)]
    pub(crate) fn lips_speaker_stand_in(&mut self, sound: map::TagId, actor: map::TagId) {
        self.lipsync_choose_actor(sound, Some(actor)).unwrap();
        let rig = super::super::anim::face::FaceRig::stand_in();
        self.lips.face_rig = Some((self.anim_graph_key(actor), Arc::new(rig)));
    }

    pub(crate) fn lips_face_rig(&mut self) -> Result<Arc<super::super::anim::face::FaceRig>, String> {
        let (actor, _) = self.lips_speaker().ok_or("Choose a speaker first")?;
        let key = self.anim_graph_key(actor);
        if let Some((last, rig)) = &self.lips.face_rig
            && *last == key
        {
            return Ok(rig.clone());
        }
        let rig = Arc::new(self.face_rig(actor).map_err(|why| why.to_string())?);
        self.lips.face_rig = Some((key, rig.clone()));
        Ok(rig)
    }
}
