//! The Rig screen in a page: whose step Undo takes while it is in front,
//! and the files of clips that are matched to the character
//! (docs/apps/studio/design/rig.md, "In the browser").

use std::path::Path;

use super::App;
use super::pose::{RigBench, RigPane};
use super::shell::{Doc, LinkPage, Page};
use crate::web::start::Ask;

/// The files a clip is brought in.
const CLIPS: &str = ".glb,.gltf";
/// Where the ones opened are, among the page's files. It is not kept.
const FOLDER: &str = "/matched";

impl App {
    /// A character is in front on the Rig screen.
    pub(super) fn rig_in_front(&self) -> bool {
        self.front_page() == Page::Link(LinkPage::Pose) && self.pose.character.is_some()
    }

    /// He is posed there, and not changed or matched.
    pub(crate) fn pose_in_front(&self) -> bool {
        self.rig_in_front() && self.pose.bench == RigBench::Pose
    }

    /// Whether what is done to him can be undone, and redone: a pose is a
    /// document of his graph, and a change of his bones is the map's.
    pub(super) fn rig_can(&self) -> (bool, bool) {
        match (self.pose.bench, &self.pose.character) {
            (RigBench::Pose, Some(c)) => self.doc_can(Doc::Tag(c.graph)),
            (RigBench::Bones, _) => self.map_can(),
            // What is picked for a bone is kept, no step.
            _ => (false, false),
        }
    }

    pub(super) fn step_rig(&mut self, undo: bool) {
        match (self.pose.bench, self.pose.character.as_ref().map(|c| c.graph)) {
            (RigBench::Pose, Some(graph)) => self.step_doc(Doc::Tag(graph), undo),
            (RigBench::Bones, _) if self.map_step(undo) => {}
            _ => self.edit_nothing(undo),
        }
    }

    /// The pose in front is kept: its name takes the keys. Whether one is in
    /// front.
    pub(crate) fn save_pose(&mut self) -> bool {
        let front = self.pose_in_front();
        if front {
            self.pose.asked = Some(RigPane::Poses);
            self.pose.save_asked = true;
        }
        front
    }

    /// Shows the picker for a file of clips to match to him.
    pub(crate) fn ask_match(&mut self) {
        self.start.ask(Ask::Text(CLIPS));
    }

    /// Whether the file `name` is one to match to him.
    pub(crate) fn takes_match(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        CLIPS.split(',').any(|end| name.ends_with(end)) && self.rig_in_front() && self.pose.bench == RigBench::Match
    }

    /// It is opened, and those that are offered no more are let go of.
    pub(crate) fn match_came(&mut self, name: &str, bytes: &[u8]) {
        let path = Path::new(FOLDER).join(name.rsplit(['/', '\\']).next().unwrap_or(name));
        let put = hostfs::create_dir_all(FOLDER).and_then(|()| hostfs::write(&path, bytes));
        let done = put.map_err(|e| format!("{name}: {e}")).and_then(|()| self.match_open(&path));
        for entry in hostfs::read_dir(FOLDER).into_iter().flatten().flatten() {
            if !self.pose.matching.files.contains(&entry.path()) {
                let _ = hostfs::remove_file(entry.path());
            }
        }
        self.pose.said = done.err().map(Err);
    }
}
