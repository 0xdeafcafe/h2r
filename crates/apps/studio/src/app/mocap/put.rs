//! The take in the game: the character's clip, in place of one it has or
//! beside them all, in the package that is saved to.

use std::sync::Arc;

use crate::app::App;
use crate::app::anim::{AnimSummary, AnimationPlacement, DraftPlacement};
use crate::app::into_package::words;

/// Where the clip goes.
#[derive(Clone, Debug, Default)]
pub struct Put {
    /// The clip of the character's it takes the place of, by its number.
    /// None: it is a new one.
    pub over: Option<usize>,
    /// What is typed over the list of clips.
    pub find: String,
    /// His clips, read once for each character.
    clips: Option<((u64, u32), Result<Arc<[AnimSummary]>, String>)>,
    /// Where it was written last.
    pub done: Option<String>,
}

impl App {
    /// The clips the character has, for the list. What goes over a body that
    /// is moving already, and a grid of aims, are no clips to act out.
    pub(crate) fn mocap_clips(&mut self) -> Result<Arc<[AnimSummary]>, String> {
        let c = self.pose_character().map_err(|_| "Choose who you become first".to_owned())?;
        let (graph, of) = (c.graph, (c.doc, c.object.0));
        if let Some((_, clips)) = self.mocap.put.clips.as_ref().filter(|(k, _)| *k == of) {
            return clips.clone();
        }
        let clips = self.anim_info(graph).map_err(|e| e.to_string()).map(|info| info.animations.into_iter().filter(|a| a.kind == "base" && !a.aim_grid).collect());
        // Another character has other clips: none of his is picked.
        if self.mocap.put.clips.is_some() {
            self.mocap.put.over = None;
        }
        self.mocap.put.clips = Some((of, clips));
        self.mocap.put.clips.as_ref().map_or(Err(String::new()), |(_, c)| c.clone())
    }

    /// Frames of the clip as it is now.
    pub(crate) fn mocap_frames(&mut self) -> Option<usize> {
        self.mocap_solved().map(|s| s.rotations.len())
    }

    /// Why it cannot be written now.
    pub(crate) fn mocap_put_off(&self) -> Option<&'static str> {
        if self.mocap.busy() {
            Some("Stop the recording first")
        } else if self.mocap.taken().is_none() {
            Some("Record a take first")
        } else if self.pose.character.is_none() {
            Some("Choose who you become first")
        } else {
            None
        }
    }

    /// Write the clip into the package that is saved to.
    pub(super) fn mocap_put(&mut self) -> Result<String, String> {
        if let Some(why) = self.mocap_put_off() {
            return Err(why.to_owned());
        }
        let rig = self.mocap_rig()?;
        if rig.map.bones.is_empty() {
            return Err("None of his bones is one of a person's, so he cannot be acted out".to_owned());
        }
        let solved = self.mocap_solved_now()?;
        let frames = solved.rotations.len();
        let clip = anim_edit::to_clip(&solved, &rig.skeleton)?;
        let on = self.pose_character().map_err(|e| e.to_string())?;
        let (doc, graph) = (on.doc, on.graph);
        let package = self.save_package(None)?;
        let done = match self.mocap.put.over {
            Some(index) => {
                let into = self.anim_open(graph, index).map_err(|e| e.to_string())?;
                let was = self.anim_doc(into).map_err(|e| e.to_string())?;
                let (name, long) = (was.name().to_owned(), was.frames());
                self.anim_put(doc, clip, Some(into)).map_err(|e| e.to_string())?;
                let saved = self.anim_save(into, &package, AnimationPlacement::default()).map_err(words)?;
                format!("{name} is yours in {}: {frames} frames, was {long}", saved.package)
            }
            None => {
                let name = self.mocap.name.clone();
                let clip = clip.duplicate(name.clone())?;
                let placement = Self::clip_place(&name, frames, &DraftPlacement::default()).map_err(words)?;
                let (_, saved) = self.clip_keep(doc, clip, &placement, &package, |pose| &mut pose.mocap).map_err(words)?;
                format!("{name} is a clip of his in {}: {frames} frames", saved.package)
            }
        };
        self.mocap.put.done = Some(done.clone());
        Ok(done)
    }

    /// File > Save on the page: the clip on the last part. The takes are
    /// kept as they are made.
    pub(crate) fn mocap_save(&mut self) {
        let _said = self.mocap_act(&super::Act::Put {});
    }
}
