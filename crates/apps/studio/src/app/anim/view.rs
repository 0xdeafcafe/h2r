//! What an animation view keeps on screen while the graph and its clips
//! are edited under it. The Clip screen draws from these answers, so
//! any other view of a graph shows the same clip at the same frame.

use anim_edit::AnimDoc;

use super::{AnimInfo, AnimSummary, GraphKey, Transport};
use crate::app::App;

/// The clip a view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    /// The graph's own, by its place in the graph.
    Retail(usize),
    /// A document of no clip of the graph yet.
    Draft(u64),
}

/// What a view shows of a graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub clip: Clip,
    /// The model posed, by its place in [`AnimInfo::users`].
    pub model: usize,
    /// The clip an overlay is drawn over.
    pub base: Option<usize>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What stays on screen when a graph is read again: the same document,
    /// the same clip by name, the same model and base. `None` when the view
    /// has moved to another graph or its clip is gone, and it opens on the
    /// graph's first clip.
    pub(crate) fn anim_still_shown(
        &self,
        was: (&GraphKey, &AnimInfo),
        now: (&GraphKey, &AnimInfo),
        shown: Shown,
    ) -> Option<Shown> {
        if was.0.clone().place() != now.0.clone().place() {
            return None;
        }
        let clip = match shown.clip {
            Clip::Retail(at) => Clip::Retail(moved(&was.1.animations, &now.1.animations, at)?),
            Clip::Draft(doc) => {
                self.anim_doc(doc).ok()?;
                Clip::Draft(doc)
            }
        };
        let object = was.1.users.get(shown.model).map(|m| m.object);
        Some(Shown {
            clip,
            model: now
                .1
                .users
                .iter()
                .position(|m| Some(m.object) == object)
                .unwrap_or(0),
            base: shown
                .base
                .and_then(|at| moved(&was.1.animations, &now.1.animations, at)),
        })
    }

    /// How many frames the timeline runs over: the open document's, which a
    /// trim or a retime changes, else the graph's clip's. The head is held
    /// inside them.
    pub fn anim_timeline(
        &self,
        doc: Option<u64>,
        clip: &AnimSummary,
        head: &mut Transport,
    ) -> usize {
        let frames = doc
            .and_then(|d| self.anim_doc(d).ok())
            .map_or(clip.frames, AnimDoc::frames);
        head.frame = head.frame.min(frames.saturating_sub(1) as f32);
        frames
    }
}

/// Where the clip at `at` went: its own place when that still has its name,
/// else the first of the name.
fn moved(was: &[AnimSummary], now: &[AnimSummary], at: usize) -> Option<usize> {
    let name = &was.get(at)?.name;
    let same = |i: &usize| now.get(*i).is_some_and(|a| a.name == *name);
    Some(at).filter(same).or_else(|| (0..now.len()).find(same))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips(names: &[&str]) -> Vec<AnimSummary> {
        let one = |(index, name): (usize, &&str)| AnimSummary {
            index,
            name: (*name).to_owned(),
            kind: "base",
            frames: 10,
            codecs: [None, None],
            aim_grid: false,
            error: None,
        };
        names.iter().enumerate().map(one).collect()
    }

    #[test]
    fn a_clip_is_followed_by_name() {
        let was = clips(&["idle", "walk", "idle"]);
        assert_eq!(moved(&was, &was, 2), Some(2), "its own place first");
        assert_eq!(moved(&was, &clips(&["idle", "run", "walk"]), 1), Some(2));
        assert_eq!(moved(&was, &clips(&["idle"]), 1), None);
        assert_eq!(moved(&was, &was, 9), None);
    }
}
