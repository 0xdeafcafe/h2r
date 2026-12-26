//! Saving the Pose page's pose as an animation
//! (docs/apps/studio/pose-studio.md, "Save as animation"): a base clip that
//! holds the pose for a length, a new animation of the character's graph in
//! a package.
//!
//! The clip is one of the graph's drafts, so the Animation window opens it
//! and its save is that window's ([`App::anim_save`]). The page writes the
//! draft without an undo step ([`App::anim_hold`]): Undo on the page stays
//! the pose's. Saving under the same name writes the pose into the same
//! draft and the same package item, unless the draft was edited elsewhere
//! since ([`PoseClips`]).

use std::collections::HashMap;

use map::TagId;

use super::App;
use super::anim::{AnimError, DraftPlacement, SavedAnimation};
use super::assets::CopyRefusal;

/// The length offered: a second at the game's 30 frames a second.
pub const FRAMES: usize = 30;

/// The longest clip the page saves: ten minutes.
pub const MAX_FRAMES: usize = 18_000;

/// The drafts the page made, by map, graph and clip name: the document,
/// and its revision as the page left it. Another revision is somebody's
/// edit.
pub type PoseClips = HashMap<(Option<String>, TagId, String), (u64, u64)>;

/// What [`App::pose_save_animation`] wrote.
pub struct SavedClip {
    /// The draft, as `anim.*` numbers it.
    pub doc: u64,
    pub saved: SavedAnimation,
    pub action: String,
    pub frames: usize,
    /// How many bones the clip poses; the others keep the model's rest.
    pub bones: usize,
    /// The page's mouth was open: the clip has the bones alone.
    pub mouth_left_out: bool,
}

impl SavedClip {
    /// The page's stat line.
    pub fn line(&self, name: &str) -> String {
        let bones = if self.bones == 1 { "1 bone".to_owned() } else { format!("{} bones", self.bones) };
        let mouth = if self.mouth_left_out { "; the open mouth is not in it" } else { "" };
        format!("Saved {name} to {}: {bones} held for {} frames, action {}{mouth}", self.saved.package, self.frames, self.action)
    }
}

/// The action a clip `name` plays as when none is given: the name in lower
/// case, each run of anything but letters and digits one `_`.
pub fn action_for(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_")
}

fn refusal(e: AnimError) -> CopyRefusal {
    match e {
        AnimError::Refused(why) => CopyRefusal::Refused(why),
        AnimError::Failed(why) => CopyRefusal::Failed(why),
    }
}

impl App {
    /// Save the pose as base clip `name`, held for `frames` frames, a new
    /// animation of the character's graph in `package`. An empty action in
    /// `placement` is the name's ([`action_for`]), an empty mode, class or
    /// weapon type `any`. Refused with nothing
    /// posed, for a name another draft or an animation of the graph has,
    /// and for one whose draft was edited since the page saved it.
    pub fn pose_save_animation(
        &mut self,
        name: &str,
        frames: usize,
        placement: &DraftPlacement,
        package: &str,
    ) -> Result<SavedClip, CopyRefusal> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CopyRefusal::Params("the animation needs a name".into()));
        }
        if !(1..=MAX_FRAMES).contains(&frames) {
            return Err(CopyRefusal::Params(format!("the length is 1 to {MAX_FRAMES} frames")));
        }
        let mut placement = placement.clone();
        if placement.action.trim().is_empty() {
            placement.action = action_for(name);
        }
        if placement.action.is_empty() {
            return Err(CopyRefusal::Params(format!("{name:?} makes no action name: give the action")));
        }
        for field in [&mut placement.mode, &mut placement.class, &mut placement.weapon_type] {
            if field.trim().is_empty() {
                "any".clone_into(field);
            }
        }
        let c = self.pose_character().map_err(refusal)?;
        let (pose, graph, map) = (c.doc, c.graph, c.map.clone());
        // The pose's graph is on the map the Tags tool shows.
        self.anim_doc_tag(pose).map_err(refusal)?;
        let keyed: std::collections::BTreeSet<usize> = self.anim_doc(pose).map_err(refusal)?.channels().map(|(node, ..)| node).collect();
        if keyed.is_empty() {
            return Err(CopyRefusal::Refused("nothing is posed: the clip would hold the model's rest".into()));
        }
        let key = (map, graph, name.to_owned());
        let into = match self.pose.clips.get(&key).copied() {
            Some((doc, left)) => {
                if self.anim_doc(doc).map_err(refusal)?.revision() != left {
                    return Err(CopyRefusal::Refused(format!(
                        "{name} was edited in the Animation window since the page saved it: save under another name"
                    )));
                }
                Some(doc)
            }
            None => {
                let taken = self.anim_docs(graph).into_iter().any(|d| self.anim_doc(d).is_ok_and(|clip| clip.name() == name));
                if taken || self.anim_has_clip(graph, name).map_err(refusal)? {
                    let what = if taken { "a draft" } else { "an animation" };
                    return Err(CopyRefusal::Refused(format!("the graph has {what} named {name}: save under another name")));
                }
                None
            }
        };
        let doc = self.anim_hold(pose, name, frames, into).map_err(refusal)?;
        let revision = self.anim_doc(doc).map_err(refusal)?.revision();
        let saved = match self.anim_save(doc, package, placement.as_placement()) {
            Ok(saved) => saved,
            Err(why) => {
                if into.is_none() {
                    self.anim_drop_newest(doc);
                } else {
                    // The draft holds the pose, unsaved: the next save
                    // writes it again.
                    self.pose.clips.insert(key, (doc, revision));
                }
                return Err(why);
            }
        };
        self.pose.clips.insert(key, (doc, revision));
        Ok(SavedClip { doc, saved, action: placement.action, frames, bones: keyed.len(), mouth_left_out: self.pose.mouth.weight > 0.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_is_the_name_in_lower_case_words() {
        assert_eq!(action_for("Wave Hello"), "wave_hello");
        assert_eq!(action_for("  salute-2 "), "salute_2");
        assert_eq!(action_for("!?"), "");
    }
}
