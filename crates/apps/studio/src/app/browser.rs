//! The browser build's `app`: the parts of the native one that the level
//! and the new shell are made of, and an [`App`] that holds the open level
//! and nothing else (docs/apps/studio-web/viewport-desk.md, "The shell").
//!
//! A module here is the native build's own file. What this file writes
//! itself is what the native `App` does through documents the browser does
//! not have; each keeps the native name, so a screen written against `App`
//! builds here as far as it asks for these. A command the browser runs is a
//! variant of [`Action`]; one it does not have is not a variant, so a screen
//! that uses it does not build, and says which.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use scenario_edit::layers::Layers;
use scenario_edit::marker_view::game_markers::Area;
use scenario_edit::nav_view::NavPick;
use scenario_edit::session::{SlideOffsets, SlideOpts};
use scenario_edit::volumes::Frame;
use scenario_edit::{BlockKind, LabelKind, Session, geometry};

use crate::viewport::StageAction;
use crate::viewport::desk::{Desk, DeskMut};
use crate::viewport::placing::ToolOptions;
use crate::viewport::stage::Stage;

mod editing;
pub mod log;
pub mod mesh_tool;
pub mod panes;
pub mod shortcuts;
pub mod world_tool;

/// The window's pages, by the native build's names.
pub mod shell {
    pub(crate) mod page;
    pub use page::{Doc, LinkPage, Page};
}

/// What the window's frame keeps, as far as the browser has it: the native
/// build's names (`app::frame::Frame`), for `ui::shell`.
pub mod frame {
    use super::panes::Panes;

    #[derive(Default)]
    pub struct Frame {
        pub panes: Panes,
        pub widths: Widths,
        pub panel: Panel,
        pub library: Library,
    }

    #[derive(Default)]
    pub struct Widths {
        /// How tall the panes at the foot were dragged.
        pub drawer: Option<f32>,
    }

    /// Nothing locks the layout here.
    #[derive(Default)]
    pub struct Panel {
        pub locked: bool,
    }

    /// There is no tag library beside a level here.
    #[derive(Default)]
    pub struct Library {
        pub focus: bool,
        pub inside: bool,
        pub overlay: bool,
    }

    impl Library {
        pub fn fold(&mut self) {
            self.overlay = false;
        }
    }
}

/// What a picture for the GPU is made of.
pub mod map_pack {
    /// A picture as RGBA, top row first.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Picture {
        pub width: u32,
        pub height: u32,
        pub rgba: Vec<u8>,
    }
}

use log::{Log, LogLine};
use shell::{Doc, LinkPage, Page};

/// One command. Each does what the native build's of its name does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Undo,
    Redo,
    Select(Option<(BlockKind, usize)>),
    ToggleSelect((BlockKind, usize)),
    SelectVolume(Option<usize>),
    SelectSurface(Option<usize>),
    SelectNav(Option<NavPick>),
    SelectStructure(Option<u32>),
    FocusSelected,
    FrameAll,
    GestureSet { position: [f32; 3], ypr: [f32; 3] },
    GestureSlide { ray: geometry::Ray, grab: [f32; 2], offsets: SlideOffsets, opts: SlideOpts },
    GestureScale(f32),
    VolumeGesture(Frame),
    EndGesture,
    SetArea { index: usize, area: Option<Area>, merge: Option<u64> },
    SealEdit,
    AddVolume { frame: Option<Frame>, kill: bool },
    PlaceAt(BlockKind, Option<usize>, [f32; 3]),
    PlaceLabelAt { kind: LabelKind, at: [f32; 3], facing: f32, team: u8, phase: u16 },
    Delete,
    Duplicate,
    SetFlySpeed(f32),
    SetLayers(Layers),
}

/// Why [`App::perform`] did not do what was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// It ran and failed; the log's error lines.
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The number the next level opened gets.
static LEVELS: AtomicU64 = AtomicU64::new(1);

/// The open level and the state of the window that shows it.
pub struct App {
    /// Which level this is: no two opened share one.
    pub level: u64,
    pub session: Session,
    pub layers: Layers,
    /// How new entries land, and the footer's readout.
    pub tool_options: ToolOptions,
    /// The tool in hand over the level.
    pub world: world_tool::WorldState,
    /// Where the panes round the level are.
    pub frame: frame::Frame,
    pub(crate) highlighted: BTreeSet<(BlockKind, usize)>,
    log: Log,
    fly_speed: f32,
    page: Page,
}

impl App {
    /// The window on the level `session` has open.
    pub fn on(session: Session) -> Self {
        Self {
            level: LEVELS.fetch_add(1, Ordering::Relaxed),
            session,
            layers: Layers::default(),
            tool_options: ToolOptions::default(),
            world: Default::default(),
            frame: Default::default(),
            highlighted: BTreeSet::new(),
            log: Log::default(),
            fly_speed: crate::camera::DEFAULT_SPEED,
            page: Page::World,
        }
    }

    pub fn front_page(&self) -> Page {
        self.page
    }

    pub fn show_page(&mut self, page: Page) {
        self.page = page;
    }

    /// Leave tool `page` for the level.
    pub fn close_tool_page(&mut self, page: LinkPage) {
        if self.page == Page::Link(page) {
            self.page = Page::World;
        }
    }

    pub fn log(&self) -> &[LogLine] {
        self.log.lines()
    }

    /// The lines logged since the count of them was `mark`, and the count.
    pub(crate) fn log_since(&self, mark: u64) -> (u64, &[LogLine]) {
        (self.log.mark(), self.log.since(mark))
    }

    /// What the status bar says of the last command, while it is news.
    pub fn said(&self) -> Option<&str> {
        self.log.status_for(Some(Doc::Map)).map(|s| s.text())
    }

    pub fn info(&mut self, msg: impl Into<String>) {
        self.log_mut().info(msg);
    }

    pub fn error(&mut self, msg: impl Into<String>) {
        self.log_mut().error(msg);
    }

    fn log_mut(&mut self) -> &mut Log {
        self.log.front = Some(Doc::Map);
        &mut self.log
    }

    /// Logs an error; the caller logs success its own way.
    fn ok_or_log<T>(&mut self, r: scenario_edit::Result<T>) -> Option<T> {
        r.map_err(|e| self.error(e.to_string())).ok()
    }

    /// Changes what is selected with `pick`, or logs why it did nothing.
    /// There is no Back to keep a step for, and no sky to let go of.
    fn picking<T>(&mut self, _taken: bool, pick: impl FnOnce(&mut Session) -> scenario_edit::Result<T>) -> Option<T> {
        let made = pick(&mut self.session);
        self.ok_or_log(made)
    }

    fn set_highlighted_uses(&mut self, placements: Vec<(BlockKind, usize)>) {
        self.highlighted = placements.into_iter().collect();
    }

    pub fn fly_speed(&self) -> f32 {
        self.fly_speed
    }

    pub(crate) fn set_fly_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.fly_speed = speed.clamp(crate::camera::MIN_SPEED, crate::camera::MAX_SPEED);
        }
    }

    /// Runs one command. A failure is the log's.
    pub fn dispatch(&mut self, action: Action) {
        match action {
            Action::Undo => {
                if !self.session.undo() {
                    self.info("Nothing to undo");
                }
            }
            Action::Redo => {
                if !self.session.redo() {
                    self.info("Nothing to redo");
                }
            }
            Action::Select(entry) => self.pick_entry(entry),
            Action::ToggleSelect(entry) => self.toggle_entry(entry),
            Action::SelectVolume(index) => self.pick_volume(index),
            Action::SelectSurface(index) => self.pick_surface(index),
            Action::SelectNav(pick) => self.pick_nav(pick),
            Action::SelectStructure(id) => self.pick_structure(id),
            Action::FocusSelected => self.frame_selection(),
            Action::FrameAll => self.session.frame_all(),
            Action::GestureSet { position, ypr } => self.gesture(|s| s.gesture_set(position, ypr)),
            Action::GestureSlide { ray, grab, offsets, opts } => {
                self.gesture(|s| s.slide_selection(&ray, grab, &offsets, opts));
            }
            Action::GestureScale(scale) => self.gesture(|s| s.gesture_scale(scale)),
            Action::VolumeGesture(frame) => self.gesture(|s| s.volume_gesture(&frame)),
            Action::EndGesture => self.session.end_gesture(),
            Action::SetArea { index, area, merge } => self.set_area(index, area, merge),
            Action::SealEdit => self.session.seal(),
            Action::AddVolume { frame, kill } => self.add_volume(frame, kill),
            Action::PlaceAt(kind, like, at) => self.place_at(kind, like, at),
            Action::PlaceLabelAt { kind, at, facing, team, phase } => self.place_label_at(kind, at, facing, team, phase),
            Action::Delete => self.delete_picked(),
            Action::Duplicate => self.duplicate_picked(),
            Action::SetFlySpeed(speed) => self.set_fly_speed(speed),
            Action::SetLayers(layers) => self.layers = layers,
        }
    }

    /// [`Self::dispatch`], answering what it logged. `discard` is the
    /// native call's: nothing here waits on unsaved edits.
    pub fn perform(&mut self, action: Action, _discard: bool) -> Result<Vec<String>, Refused> {
        use editor_core::Status;
        let mark = self.log.mark();
        self.dispatch(action);
        let mut said = Vec::new();
        for line in self.log.since(mark) {
            match &line.status {
                // A notice reports a change that was made.
                Status::Error(why) if !line.notice => return Err(Refused::Failed(why.clone())),
                Status::Error(text) | Status::Info(text) => said.push(text.clone()),
            }
        }
        Ok(said)
    }

    pub(crate) fn desk(&self) -> Desk<'_> {
        Desk { session: &self.session, highlighted: &self.highlighted, layers: &self.layers, tool_options: &self.tool_options }
    }

    pub(crate) fn desk_mut(&mut self) -> DeskMut<'_> {
        self.log.front = Some(Doc::Map);
        DeskMut {
            session: &mut self.session,
            highlighted: &self.highlighted,
            layers: &self.layers,
            tool_options: &mut self.tool_options,
            log: &mut self.log,
        }
    }
}

impl Stage for App {
    fn desk(&self) -> Desk<'_> {
        App::desk(self)
    }

    fn desk_mut(&mut self) -> DeskMut<'_> {
        App::desk_mut(self)
    }

    fn dispatch(&mut self, action: StageAction) {
        self.stage_dispatch(action);
    }

    fn perform(&mut self, action: StageAction) -> Result<(), Refused> {
        self.stage_perform(action)
    }

    fn fly_speed(&self) -> f32 {
        App::fly_speed(self)
    }

    fn set_fly_speed(&mut self, speed: f32) {
        App::set_fly_speed(self, speed);
    }
}
