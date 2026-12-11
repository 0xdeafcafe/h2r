//! Visibility in Rust (docs/engine/native-render/world/native-visibility.md; slice R4 of
//! docs/graphics/retire-d3d.md): the main view's and the lights' visible
//! clusters and object lists, and the main view's records, computed from
//! the structure's portal graph, the observer camera and the sim's object
//! references.
//!
//! - [`graph`] decodes the structure's clusters, portals and potentially
//!   visible set once into Rust-owned arrays ([`GraphCache`]).
//! - [`view`] reads the lens `0x0002fb70` takes; the main view's records
//!   are `engine::view_records`'s.
//! - [`flood`] is the portal flood (mode 0) and the visible-set row
//!   (mode 2), [`pvs`] a row computed at run time, [`sphere`] the sphere
//!   mode (1).
//! - [`frusta`] builds the windows' frusta mode 0 tests objects against.
//! - [`objects`] is the object set over [`objects::ObjectWorld`], the
//!   references and spheres [`guest`] reads.
//! - [`object_rows`] is the guest's object list rows over those sets: its
//!   flags, clip masks, stamps and the main view's light candidates.
//! - [`light`] is a light view's sets against its struct's lists.
//! - [`parity`] compares sets with the guest's lists, and
//!   [`frusta::compare`] the window frusta with the guest's
//!   ([`guest::window_frusta`]).
//!
//! The one frame runs [`GraphCache::game_sections`] for a game view from
//! the Rust view record's start cluster and mode; a view whose
//! computation refuses stops the frame by name. Nothing here writes guest
//! memory, so the sim's hashes cannot move.

pub mod flood;
pub mod frusta;
pub mod graph;
pub mod guest;
pub mod light;
mod light_frusta;
pub mod object_rows;
pub mod objects;
pub mod parity;
mod placements;
pub mod pvs;
mod read;
pub mod sphere;
pub mod view;

pub use parity::{Mismatch, Parity, VisibilitySets, compare};

use frame_scene::RenderCamera;

use crate::GuestRead;
use engine::render_loop::occlusion::guest::MAIN_VIS;
use graph::PortalGraph;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadSite {
    Address(u32),
    Field(&'static str),
}

impl std::fmt::Display for Decline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unread(ReadSite::Address(addr)) => write!(f, "unread at {addr:#010x}"),
            Self::Unread(ReadSite::Field(field)) => write!(f, "unread {field}"),
            _ => f.write_str(self.name()),
        }
    }
}

/// Why the Rust visibility made no sets for a view. The view keeps the
/// guest's, and `render.scene` counts the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decline {
    /// Guest memory it needs did not read.
    Unread(ReadSite),
    /// A count, index or link out of the bounds the guest's arrays have.
    Layout,
    /// A visibility mode it does not port.
    Mode,
    /// An unsupported frustum shape or count.
    Frusta,
    /// The camera does not make a lens.
    Camera,
    /// The active visibility struct is not the main view's.
    NotMain,
}

/// Where the last [`Decline::layout`] was raised on this thread.
static LAST_LAYOUT: std::sync::Mutex<Option<&'static std::panic::Location<'static>>> = std::sync::Mutex::new(None);

impl Decline {
    pub fn field(name: &'static str) -> Self {
        Self::Unread(ReadSite::Field(name))
    }

    /// [`Decline::Layout`], recording the check that raised it for
    /// [`Decline::layout_site`].
    #[track_caller]
    pub fn layout() -> Self {
        *LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::panic::Location::caller());
        Self::Layout
    }

    /// The source line of the last layout check that failed.
    pub fn layout_site() -> String {
        LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()).map_or_else(|| "?".into(), |l| l.to_string())
    }

    pub const ALL: [Decline; 6] = [
        Self::Unread(ReadSite::Field("guest memory")),
        Self::Layout,
        Self::Mode,
        Self::Frusta,
        Self::Camera,
        Self::NotMain,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Unread(_) => "unread",
            Self::Layout => "layout",
            Self::Mode => "mode",
            Self::Frusta => "frusta",
            Self::Camera => "camera",
            Self::NotMain => "not_main",
        }
    }
}

/// The graph of the structure last decoded. A new map (`epoch`), another
/// structure, or a structure whose cluster or portal count changed decodes
/// again; a structure that declined for its layout is not decoded again.
#[derive(Debug, Default)]
pub struct GraphCache {
    key: Option<(u64, u32, [u32; 2])>,
    graph: Option<Result<PortalGraph, Decline>>,
    placements: Option<placements::Index>,
}

/// The world and object stages share the same portal windows.
pub struct GameSections {
    pub start: u16,
    pub clusters: Vec<u16>,
    pub placements: Vec<u16>,
    pub objects: Vec<u32>,
    pub clip: objects::Clip,
    /// Mode 0's frustum of the whole view ([`frusta::Frustum::screen_rect`]
    /// of the screen): what the decorator grid walk culls its cells by.
    /// `None` in modes 1 and 2, and for a view with no start cluster.
    pub view: Option<frusta::Frustum>,
    /// The objects the clusters referenced and the view did not list
    /// ([`objects::object_set_explained`]).
    pub rejected: Vec<objects::Rejection>,
    /// What the object walk read of the view, for `render.object`.
    pub facts: ObjectFacts,
}

/// What the view's object walk read besides the lists: the view's flags,
/// the clip's mode, how many clusters it walked and the list's capacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObjectFacts {
    /// The cluster the view's walk started from (`0xffff` for none).
    pub start: u16,
    pub view_flags: u32,
    pub capacity: usize,
    /// 0 portal windows, 1 sphere, 2 not clipped.
    pub clip_mode: u8,
    pub clusters: usize,
}

impl GraphCache {
    pub fn graph(
        &mut self,
        mem: &dyn GuestRead,
        epoch: u64,
        structure: u32,
    ) -> Result<&PortalGraph, Decline> {
        let count = |offset| {
            let addr = structure.checked_add(offset).ok_or_else(|| Decline::layout())?;
            mem.read_u32(addr).ok_or(Decline::Unread(ReadSite::Address(addr)))
        };
        let clusters = count(graph::layout::CLUSTER_COUNT)?;
        let portals = count(graph::layout::PORTAL_COUNT)?;
        let key = (epoch, structure, [clusters, portals]);
        if self.key != Some(key) || self.graph.is_none() {
            let read = graph::read(mem, structure);
            if let Err(why @ Decline::Unread(_)) = read {
                self.forget();
                return Err(why);
            }
            self.placements = None;
            self.key = Some(key);
            self.graph = Some(read);
        }
        match self.graph.as_ref() {
            Some(Ok(graph)) => Ok(graph),
            Some(Err(why)) => Err(*why),
            None => Err(Decline::field("BSP graph")),
        }
    }

    /// The view's sections walked directly from its record (the start
    /// cluster and mode of `view`), before any guest visibility list
    /// exists. Mode 0 floods the portals and keeps rigid placements admitted
    /// through any portal window; mode 1 takes the sphere's clusters and
    /// mode 2 the potentially visible set, whose objects and placements are
    /// not clipped by windows.
    pub fn game_sections(
        &mut self, mem: &dyn GuestRead, epoch: u64, camera: &RenderCamera,
        view: &guest::ViewInputs,
    ) -> Result<GameSections, Decline> {
        self.game_sections_with(mem, epoch, camera, view, flood::Limits::RETAIL)
    }

    /// [`Self::game_sections`] with the flood's pools `limits`: a lens
    /// wider than retail's reaches more portals than retail's pools hold
    /// ([`flood::Limits::for_window`]).
    pub fn game_sections_with(
        &mut self, mem: &dyn GuestRead, epoch: u64, camera: &RenderCamera,
        view: &guest::ViewInputs, limits: flood::Limits,
    ) -> Result<GameSections, Decline> {
        let start = view.start;
        if view.mode == guest::MODE_OUTSIDE {
            return self.outside_sections(mem, epoch, view);
        }
        if start == u16::MAX {
            return Ok(GameSections {
                start, clusters: Vec::new(), placements: Vec::new(), objects: Vec::new(),
                clip: objects::Clip::Frusta(frusta::WindowFrusta::default()),
                view: None,
                rejected: Vec::new(),
                facts: ObjectFacts::default(),
            });
        }
        let bsp = view.structure;
        let graph = self.graph(mem, epoch, bsp)?;
        let mut view_frustum = None;
        let (reached, clip) = match view.mode {
            0 => {
                let lens = flood::Lens::new(camera).ok_or(Decline::Camera)?;
                let open = guest::open_portals(mem, graph.portals.len())?;
                let reached = flood::flood_with(graph, &lens, &guest::tuning(mem)?, &open, start, limits)?;
                // `0x000441b0`: the view record's clip plane, its forward and the
                // forward's dot with the position plus the near distance.
                let [fx, fy, fz] = camera.forward;
                let [px, py, pz] = camera.position;
                let distance = ((fz * pz + fy * py) + fx * px) + camera.near;
                let clip_plane = Some([fx, fy, fz, distance]);
                let inputs = guest::window_inputs(mem, camera.far, clip_plane)?;
                let windows = frusta::WindowFrusta::build(&reached.windows, &lens, &inputs);
                view_frustum = frusta::Frustum::screen_rect(lens.screen(), &lens, &inputs);
                (reached, objects::Clip::Frusta(windows))
            }
            1 => {
                let (centre, radius) = guest::view_sphere(mem, MAIN_VIS)?;
                let rows = guest::projection_rows(mem)?;
                let flood_min = guest::sphere_flood_min(mem)?;
                let clusters = sphere::view_clusters(graph, &rows, start, centre, radius, flood_min)?;
                (flood::Reached { clusters, ..flood::Reached::default() }, objects::Clip::Sphere { centre, radius })
            }
            2 => {
                let open = guest::open_portals(mem, graph.portals.len())?;
                (flood::potentially_visible(graph, start, &open)?, objects::Clip::All)
            }
            _ => return Err(Decline::Mode),
        };
        if self.placements.is_none() {
            self.placements = Some(placements::Index::read(mem, bsp)?);
        }
        let index = self.placements.as_ref().ok_or_else(|| Decline::layout())?;
        let placements = match &clip {
            objects::Clip::Frusta(windows) => index.visible(windows),
            _ => index.in_clusters(&reached.clusters),
        }
        .into_iter()
        .collect();
        let world = guest::object_world(mem, view, &reached.clusters)?;
        let (objects, rejected) = objects::object_set_explained(&world, &reached, &clip)?;
        let facts = ObjectFacts {
            start,
            view_flags: world.view_flags,
            capacity: world.capacity,
            clip_mode: view.mode as u8,
            clusters: reached.clusters.len(),
        };
        Ok(GameSections { start, clusters: reached.clusters, placements, objects, clip, view: view_frustum, rejected, facts })
    }

    /// The sections of an eye outside every BSP leaf: no cluster to flood
    /// from, so every cluster of the structure, objects and placements
    /// unclipped by windows (mode [`guest::MODE_OUTSIDE`]). The world draw
    /// culls its parts by the view frustum itself
    /// (`native_world_glue::display_section_parts`). It reads the structure
    /// only, never the camera or the previous frame's cluster.
    fn outside_sections(
        &mut self, mem: &dyn GuestRead, epoch: u64,
        view: &guest::ViewInputs,
    ) -> Result<GameSections, Decline> {
        let bsp = view.structure;
        let graph = self.graph(mem, epoch, bsp)?;
        let clusters: Vec<u16> = (0..graph.clusters.len() as u16).collect();
        let reached = flood::Reached { clusters, ..flood::Reached::default() };
        if self.placements.is_none() {
            self.placements = Some(placements::Index::read(mem, bsp)?);
        }
        let index = self.placements.as_ref().ok_or_else(|| Decline::layout())?;
        let placements = index.in_clusters(&reached.clusters).into_iter().collect();
        let clip = objects::Clip::All;
        let world = guest::object_world(mem, view, &reached.clusters)?;
        let (objects, rejected) = objects::object_set_explained(&world, &reached, &clip)?;
        let facts = ObjectFacts {
            start: u16::MAX,
            view_flags: world.view_flags,
            capacity: world.capacity,
            clip_mode: 2,
            clusters: reached.clusters.len(),
        };
        Ok(GameSections {
            start: u16::MAX, clusters: reached.clusters, placements, objects, clip,
            view: None, rejected, facts,
        })
    }

    /// The cluster count of the structure last walked (0 before any).
    pub fn cluster_total(&self) -> u32 {
        match &self.graph {
            Some(Ok(g)) => g.clusters.len() as u32,
            _ => 0,
        }
    }

    pub fn forget(&mut self) {
        self.placements = None;
        self.key = None;
        self.graph = None;
    }
}

#[cfg(test)]
mod tests;
