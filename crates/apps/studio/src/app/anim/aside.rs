//! The animations of somebody in a scene and of the character on the Rig
//! screen, read beside the window (docs/apps/studio/loading.md, "What a
//! click may cost"). A window that is drawn has them read on a thread and
//! says [`READING`](crate::app::art_reads::READING) until they are in; an
//! agent's call and a run without a window read them here and now, and the
//! browser once their bytes are here.

use map::TagId;

use super::player::Chain;
use super::AnimError;
use crate::app::App;

#[cfg(feature = "native")]
pub(super) use native::Aside;

impl App {
    /// Graph `graph` and those it inherits from, or that they are on their
    /// way. Whoever asks keeps it: it is given once.
    pub(in crate::app) fn chain_read(&mut self, graph: TagId) -> Result<Chain, String> {
        #[cfg(feature = "native")]
        if self.reads_kept_aside() {
            return self.chain_aside(graph);
        }
        self.disc().read(("cast graphs", u64::from(graph.0)), || Chain::read(self, graph).map_err(|e| e.to_string()))
    }

    /// [`Self::face_graph`], or that it is on its way.
    pub(in crate::app) fn face_graph_read(&mut self, object: TagId) -> Result<TagId, AnimError> {
        #[cfg(feature = "native")]
        if self.reads_kept_aside() {
            return self.face_graph_aside(object);
        }
        self.face_graph(object)
    }
}

#[cfg(feature = "native")]
mod native {
    use std::collections::HashMap;

    use super::*;
    use crate::app::anim::{GraphKey, face};
    use crate::app::art_reads::{READING, Reads};

    /// Which tag, with its edits, and the count of the document's: a graph
    /// it inherits from can be another too.
    type Which = (GraphKey, u64);

    /// What is on its way, and what did not read.
    #[derive(Default)]
    pub(in crate::app::anim) struct Aside {
        chains: Reads<Which, Chain>,
        graphs: Reads<Which, Result<TagId, AnimError>>,
        /// Asked again once something is edited, not in every frame.
        failed: HashMap<Which, AnimError>,
    }

    impl App {
        fn which(&self, tag: TagId) -> Which {
            (self.anim_graph_key(tag), self.shown_tags().rev())
        }

        pub(super) fn chain_aside(&mut self, graph: TagId) -> Result<Chain, String> {
            let at = self.which(graph);
            let mut reads = std::mem::take(&mut self.anim.aside.chains);
            let got = reads.get(&at, true, || {
                let (shown, draft, key) = (self.unedited_map()?, self.shown_tags().draft_space(), at.0.clone());
                Ok(move || {
                    let (map, _) = shown.open()?;
                    Chain::of_map(map, draft, key).map_err(|e| e.to_string())
                })
            });
            self.anim.aside.chains = reads;
            got.unwrap_or_else(|| Err(READING.to_owned())).map(|chain| chain.placed(self))
        }

        pub(super) fn face_graph_aside(&mut self, object: TagId) -> Result<TagId, AnimError> {
            let at = self.which(object);
            if let Some(found) = self.anim.face_graphs.get(&at.0) {
                return found.clone();
            }
            if let Some(why) = self.anim.aside.failed.get(&at) {
                return Err(why.clone());
            }
            let mut reads = std::mem::take(&mut self.anim.aside.graphs);
            let got = reads.get(&at, true, || {
                let shown = self.unedited_map()?;
                Ok(move || Ok(face::graph_of(shown.open()?.0, object)))
            });
            self.anim.aside.graphs = reads;
            let found = match got {
                None => return Err(AnimError::Failed(READING.to_owned())),
                Some(Ok(found)) => found,
                Some(Err(why)) => Err(AnimError::Failed(format!("the map: {why}"))),
            };
            match &found {
                Err(why @ AnimError::Failed(_)) => drop(self.anim.aside.failed.insert(at, why.clone())),
                _ => drop(self.anim.face_graphs.insert(at.0, found.clone())),
            }
            found
        }
    }
}
