//! What a line is given of a take: how open the mouth is at every tick, and,
//! when a person says which facial pose is which, a face track beside it. Both
//! go into the sound's own document as one step, so Save writes them and Undo
//! on this page or on Lips takes them back.

use std::sync::Arc;

use ::mocap::face::{self, Channel, PoseBinding, Tracks};
use sound_edit::words::Word;

use super::super::App;
use super::super::lips::Showing;
use super::{NO_TAKE, Voice};

/// The frames of a facial pose animation a line can name.
pub const FRAMES: u8 = 24;

/// Whether the game could read a face track of `binding`.
pub(super) fn check(binding: &[PoseBinding]) -> Result<(), String> {
    for (n, one) in binding.iter().enumerate() {
        if one.frame >= FRAMES {
            return Err(format!("A pose is one of the first {FRAMES}, counted from 0"));
        }
        if binding[..n].iter().any(|b| b.frame == one.frame) {
            return Err(format!("Pose {} has two controls. Give one of them another pose", one.frame));
        }
        if Channel::HEAD.contains(&one.channel) {
            return Err("A line does not turn a head. The turn goes into an animation".to_owned());
        }
        if !one.gain.is_finite() || one.gain == 0.0 || one.gain.abs() > 4.0 {
            return Err("How much is between -4 and 4, and not 0".to_owned());
        }
    }
    Ok(())
}

impl App {
    /// Why the take in front cannot go into the line.
    pub fn faces_put_off(&mut self) -> Option<String> {
        let line = match self.faces_line() {
            Ok(line) => line,
            Err(why) => return Some(why),
        };
        if self.faces.busy() {
            return Some("Stop the recording first".to_owned());
        }
        if self.faces.taken().is_none() {
            return Some(NO_TAKE.to_owned());
        }
        if let Some(why) = &line.why {
            return Some(why.clone());
        }
        let edits = self.faces.doc()?.edits.now();
        if edits.voice == Voice::Yours {
            return Some("Your own voice does not go into the line from here yet. Under The voice, keep the line's".to_owned());
        }
        if !edits.only_open && edits.binding.is_empty() {
            return Some("Say which facial pose is which first, or choose Only how open the mouth is".to_owned());
        }
        self.faces_made().err()
    }

    /// What the line would play: the take in front at the line's pace.
    pub fn faces_for_line(&mut self, line: &Showing) -> Result<Tracks, String> {
        let made = self.faces_made()?;
        let pairs = self.faces_pairs(line);
        Ok(face_desk::fit_to(&made, &pairs, line.ticks()))
    }

    /// Which tick of the line each part of the take goes to.
    fn faces_pairs(&mut self, line: &Showing) -> Vec<[f64; 2]> {
        let mine: Arc<[Word]> = self.faces_words();
        let ticks = self.faces.taken().map_or(0, |t| t.ticks());
        face_desk::timed(&mine, &line.sheet.words, [ticks, line.ticks()])
    }

    /// Where the line is, in seconds, when the take is at `at`.
    pub(super) fn faces_line_at(&mut self, line: &Showing, at: f32) -> f32 {
        let pairs: Vec<[f64; 2]> = self.faces_pairs(line);
        let tick = f64::from(at) * face_desk::HZ;
        let n = pairs.windows(2).position(|p| tick < p[1][0]).unwrap_or(pairs.len().saturating_sub(2));
        let Some([a, b]) = pairs.get(n..n + 2).and_then(|p| <[[f64; 2]; 2]>::try_from(p).ok()) else { return at };
        let part = ((tick - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0);
        ((a[1] + part * (b[1] - a[1])) / face_desk::HZ) as f32
    }

    /// Give the line the take in front.
    pub(super) fn faces_put(&mut self, line: &Arc<Showing>) -> Result<String, String> {
        if let Some(why) = self.faces_put_off() {
            return Err(why);
        }
        let id = self.faces.taken().ok_or(NO_TAKE)?.id;
        let edits = self.faces.doc().ok_or(NO_TAKE)?.edits.now();
        let binding = if edits.only_open { Vec::new() } else { edits.binding.clone() };
        let tracks = self.faces_for_line(line)?;
        let facial = tracks.facial(&binding)?;
        let track = !facial.is_empty();
        let mut sheet = (*line.sheet).clone();
        sheet.capture(tracks, binding);
        self.lips_use_face(line, sheet, track.then(|| facial.into()))?;
        let step = self.sound_mouth_step(line.id);
        self.faces_edit(&format!("Put take {id} in the line"), None, |e| e.put = step)?;
        self.faces_keep()?;
        let what = if track { "how open the mouth is, and a face track. The track is not tried in the game yet" } else { "how open the mouth is" };
        Ok(format!("The line has take {id}: {what}. Save writes it to {}", self.write_target_name()))
    }

    /// Put the turn of the head on one node of an animation that is open, from
    /// frame `first`: the only place a turn has, as a line carries none.
    pub(super) fn faces_key_head(
        &mut self,
        document: u64,
        node: usize,
        first: usize,
        model: Option<&str>,
    ) -> Result<usize, String> {
        use anim_edit::{Interp, Key};
        use tags::anim_keys::Kind::Rotation;

        let tracks = self.faces_made()?;
        if !tracks.samples.iter().any(|sample| sample.confidence[6] > 0.0) {
            return Err("The face take has no measured head turn.".into());
        }
        let turns = tracks.head();
        let clip = self.anim_doc(document).map_err(|why| why.to_string())?;
        let end = first.checked_add(turns.len()).filter(|&end| end <= clip.frames())
            .ok_or("The head turn does not fit in the animation from that frame.")?;
        if node >= clip.nodes().len() {
            return Err("Choose a head node in this animation.".into());
        }
        let overlay = self.anim_doc_overlay(document).map_err(|why| why.to_string())?;
        // No turn at all.
        let identity = std::array::from_fn(|n| f32::from(n == 3));
        let rest = if !overlay && clip.keys(node, Rotation).is_empty() {
            self.anim_rest(document, model).map_err(|why| why.to_string())?
                .and_then(|(_, nodes)| nodes.get(node).map(|node| node.rotation))
                .ok_or("Choose a model with a rest pose for this head node.")?
        } else {
            identity
        };
        let clip = self.anim_doc_mut(document).map_err(|why| why.to_string())?;
        let mut keys = clip.keys(node, Rotation).to_vec();
        keys.retain(|key| key.frame < first || key.frame >= end);
        let base = |frame| clip.value_at(node, Rotation, frame as f32).unwrap_or(rest);
        let key = |frame, value| Key { frame, value, interp: Interp::Linear, tangent: [0.0; 4] };
        for boundary in [first.checked_sub(1), (end < clip.frames()).then_some(end)].into_iter().flatten() {
            if clip.key(node, Rotation, boundary).is_none() {
                keys.push(key(boundary, base(boundary)));
            }
        }
        keys.extend(turns.into_iter().enumerate().map(|(i, turn)| {
            let frame = first + i;
            key(frame, face::head_rotation(base(frame), turn))
        }));
        keys.sort_unstable_by_key(|key| key.frame);
        let since = clip.step_serial();
        clip.replace_keys(node, Rotation, keys, None)?;
        clip.name_step(since, "Use captured head turn");
        Ok(end - first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_has_one_control_and_no_head() {
        let one = |frame, channel, gain| PoseBinding { frame, channel, gain };
        assert_eq!(check(&[one(0, Channel::Wide, 1.0), one(1, Channel::LookX, -1.0)]), Ok(()));
        for bad in [vec![one(24, Channel::Wide, 1.0)], vec![one(2, Channel::Yaw, 1.0)], vec![one(2, Channel::Wide, 0.0)], vec![one(2, Channel::Wide, 1.0), one(2, Channel::Teeth, 1.0)]] {
            assert!(check(&bad).is_err(), "{bad:?}");
        }
    }
}
