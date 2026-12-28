//! Picking a BSP area (docs/tools/mesh-edit/modeling.md, "Picking an area"): which
//! cluster or instanced geometry definition the viewport edits, hovers and
//! frames. The pure parts (names, the list, the hover pick, the outline)
//! are `geometry_edit::areas`; this is the state, the mode and the
//! commands the viewport, the Inspector and the agent API
//! (`area.*`) share.
//!
//! One mode says what a click does: [`AreaMode::Objects`] picks and moves
//! placements; [`AreaMode::Geometry`] picks the area under the cursor and
//! opens it in edit mode. Hover and selection are outlined in the viewport
//! only in the geometry mode.

use std::sync::Arc;

use geometry_edit::areas::{self, AreaGeom, BspGroup};
use geometry_edit::{Target, TargetKind};
use map::TagId;
use scenario_edit::Session;
#[cfg(feature = "native")]
use scenario_edit::geometry::RawFiles;

use super::App;
use super::modeling::ModelAction;
#[cfg(feature = "native")]
use super::modeling::structure_targets;

/// What the viewport's click does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaMode {
    /// Pick and move placements, volumes and markers.
    #[default]
    Objects,
    /// Pick the BSP area under the cursor and edit its geometry.
    Geometry,
}

impl AreaMode {
    pub const ALL: [Self; 2] = [Self::Objects, Self::Geometry];

    /// The name the agent API uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Objects => "objects",
            Self::Geometry => "geometry",
        }
    }

    /// The toolbar's button.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Objects => "Move objects",
            Self::Geometry => "Edit geometry",
        }
    }

    /// What the toolbar says a click does.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Objects => "Move objects: click picks a placement and the gizmo moves it",
            Self::Geometry => "Edit geometry: click picks the BSP area under the cursor and opens it for editing",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// One area command.
#[derive(Clone, Debug, PartialEq)]
pub enum AreaAction {
    /// Set what a click does. Leaving geometry mode leaves edit mode;
    /// entering it opens the selected area.
    Mode(AreaMode),
    /// Select an area (`None` clears), frame the camera on it and, in
    /// geometry mode, open it in edit mode.
    Select(Option<Target>),
    /// Enter geometry editing at this area in one operation.
    Edit(Target),
    /// Frame and hold this part of the level. A held game follows it.
    Render(u16),
    /// Resume automatic selection, or hold the current structure.
    Follow(bool),
}

/// What the picker keeps.
#[derive(Default)]
pub struct BspAreas {
    pub mode: AreaMode,
    /// The area under the cursor (geometry mode, nothing open).
    pub hover: Option<Target>,
    /// The area under the pointer in the picker's grid, with the frame
    /// it was hovered on: the viewport outlines it for that frame and
    /// the next, so the outline goes when the pointer leaves the grid.
    pub list_hover: Option<(Target, usize)>,
    /// A box a hovered tool would add (the collision box round the
    /// selection), with the frame it was hovered on, drawn the same way.
    pub box_preview: Option<([f32; 3], [f32; 3], usize)>,
    pub selected: Option<Target>,
    /// The BSP the paired game renders, and the switch to another; kept
    /// across World revisions.
    pub rendered: super::rendered_bsp::RenderedBsp,
    /// The `World rev` the state below is for.
    rev: Option<u64>,
    groups: Option<Arc<Vec<BspGroup>>>,
    geoms: Option<Arc<Vec<AreaGeom>>>,
}

impl BspAreas {
    /// The area hovered in the picker's grid, while `frame` is the
    /// frame it was hovered on or the one after.
    pub fn list_hover_at(&self, frame: usize) -> Option<Target> {
        self.list_hover.filter(|(_, at)| frame.saturating_sub(*at) <= 1).map(|(t, _)| t)
    }

    /// The previewed box's corners, fresh in the same way.
    pub fn box_preview_at(&self, frame: usize) -> Option<([f32; 3], [f32; 3])> {
        self.box_preview.filter(|(_, _, at)| frame.saturating_sub(*at) <= 1).map(|(lo, hi, _)| (lo, hi))
    }

    /// The triangles read so far, for the viewport's outline.
    pub fn cached_geoms(&self) -> Option<&Arc<Vec<AreaGeom>>> {
        self.geoms.as_ref()
    }

    /// The cluster's triangles, if read.
    pub fn geom(&self, t: Target) -> Option<&AreaGeom> {
        self.geoms.as_ref()?.iter().find(|g| g.target == t)
    }

    /// The area's one-line chip, `Cluster 12 · BSP foundation_a`, once
    /// the BSP list has been read.
    pub fn chip(&self, t: Target) -> Option<String> {
        let g = self.groups.as_ref()?.iter().find(|g| g.tag == t.tag)?;
        Some(areas::chip(&t, &g.name))
    }

    /// A target went into edit mode: that is the geometry mode, on that
    /// area.
    pub(crate) fn note_open(&mut self, t: Target) {
        if matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) {
            self.mode = AreaMode::Geometry;
            self.selected = Some(t);
            self.hover = None;
        }
    }
}

/// Where the camera goes to frame bounds: their centre, and far enough
/// back to hold them (never nearer than 5).
pub fn framing(min: [f32; 3], max: [f32; 3]) -> ([f32; 3], f32) {
    let centre = std::array::from_fn(|k| 0.5 * (min[k] + max[k]));
    let d: [f32; 3] = std::array::from_fn(|k| max[k] - min[k]);
    let radius = 0.5 * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    (centre, (radius * 2.2).max(5.0))
}

/// Every cluster's triangles, read from the open map.
#[cfg(feature = "native")]
fn read_geoms(session: &Session) -> Vec<AreaGeom> {
    let Some(source) = session.source().cloned() else {
        return Vec::new();
    };
    let (Ok(mut map), Ok(mut raw)) = (source.open(), RawFiles::open(&source)) else {
        return Vec::new();
    };
    areas::read_areas(&mut map, &mut raw)
}

/// What is read from the open map, once a map.
impl BspAreas {
    /// Forget the picker's state, its mode too, when another map opens. To
    /// be called before the mode is set: the first read of a map's areas
    /// does it otherwise.
    pub(super) fn sync(&mut self, session: &Session) {
        let rev = Some(session.world_rev());
        if self.rev != rev {
            let rendered = std::mem::take(&mut self.rendered);
            *self = BspAreas {
                rev,
                rendered,
                ..BspAreas::default()
            };
        }
    }

    /// Whether the areas of the open map are read.
    #[cfg(not(feature = "native"))]
    pub(crate) fn have(&self, session: &Session) -> bool {
        self.rev == Some(session.world_rev()) && self.geoms.is_some()
    }

    /// What a page read of the open map (`super::side_reads`). Until then
    /// the map has no area.
    #[cfg(not(feature = "native"))]
    pub(super) fn keep(&mut self, session: &Session, groups: Vec<BspGroup>, geoms: Vec<AreaGeom>) {
        self.sync(session);
        self.groups = Some(Arc::new(groups));
        self.geoms = Some(Arc::new(geoms));
    }

    /// The open map's BSPs with their clusters and instanced definitions.
    pub fn groups(&mut self, session: &Session) -> Arc<Vec<BspGroup>> {
        self.groups_read(session).unwrap_or_default()
    }

    /// [`BspAreas::groups`], or why they could not be read. A read that failed
    /// is not kept: the level would have no geometry for as long as it is open.
    pub(super) fn groups_read(&mut self, session: &Session) -> Result<Arc<Vec<BspGroup>>, String> {
        self.sync(session);
        #[cfg(feature = "native")]
        if self.groups.is_none() {
            let list = structure_targets(session)?;
            self.groups = Some(Arc::new(areas::groups(&list)));
        }
        Ok(self.groups.clone().unwrap_or_default())
    }

    /// Every cluster's triangles, read the first time a hover needs them.
    pub fn geoms(&mut self, session: &Session) -> Arc<Vec<AreaGeom>> {
        self.sync(session);
        #[cfg(feature = "native")]
        if self.geoms.is_none() {
            self.geoms = Some(Arc::new(read_geoms(session)));
        }
        self.geoms.clone().unwrap_or_default()
    }

    /// The area under the ray, which becomes the hover (`None` clears it).
    pub fn hover_at(&mut self, session: &Session, origin: [f32; 3], dir: [f32; 3]) -> Option<(Target, f32)> {
        self.groups(session);
        let geoms = self.geoms(session);
        let hit = areas::pick_area(&geoms, origin, dir);
        self.hover = hit.map(|h| h.0);
        hit
    }
}

impl App {
    /// [`BspAreas::groups`] of the open map.
    pub fn bsp_groups(&mut self) -> Arc<Vec<BspGroup>> {
        self.areas.groups(&self.session)
    }

    /// The BSP tag's name as the map has it.
    pub fn bsp_name(&mut self, bsp: TagId) -> String {
        let groups = self.bsp_groups();
        groups
            .iter()
            .find(|g| g.tag == bsp)
            .map_or_else(|| format!("{:08x}", bsp.0), |g| g.name.clone())
    }

    /// The area's one-line chip, `Cluster 12 · BSP foundation_a`.
    pub fn area_chip(&mut self, t: Target) -> String {
        let name = self.bsp_name(t.tag);
        areas::chip(&t, &name)
    }

    pub(super) fn run_area(&mut self, a: AreaAction) {
        self.areas.sync(&self.session);
        match a {
            AreaAction::Render(index) => self.render_bsp(index, super::rendered_bsp::Why::Picked),
            AreaAction::Follow(on) => {
                let r = &mut self.areas.rendered;
                r.follow = on;
                r.pinned = if on { None } else { r.current };
                self.update_bsp();
            }
            AreaAction::Mode(mode) => {
                self.areas.mode = mode;
                self.areas.hover = None;
                self.reads.forget(super::side_reads::Kind::Model);
                match (mode, self.areas.selected) {
                    (AreaMode::Objects, _) => {
                        // The Geometry tool goes down with its mode.
                        if self.bsp.whole.is_some() {
                            self.run(super::Action::Bsp(super::bsp_edit::BspAction::Whole(super::bsp_whole::WholeAction::Close)));
                        }
                        if let Some(open) = self.modeling.session.active {
                            self.run_model(ModelAction::Close(open));
                        }
                    }
                    (AreaMode::Geometry, Some(t)) => self.run_model(ModelAction::Open(t)),
                    (AreaMode::Geometry, None) => {}
                }
            }
            AreaAction::Select(None) => {
                self.reads.forget(super::side_reads::Kind::Model);
                self.areas.selected = None;
                if let Some(open) = self.modeling.session.active {
                    self.run_model(ModelAction::Close(open));
                }
            }
            AreaAction::Select(Some(t)) | AreaAction::Edit(t) => {
                #[cfg(not(feature = "native"))]
                if self.areas_wait(super::Action::Area(a.clone())) {
                    return;
                }
                let groups = self.bsp_groups();
                let row = groups.iter().flat_map(|group| group.clusters.iter().chain(&group.instances))
                    .find(|row| row.target == t);
                let Some(row) = row else {
                    self.error(format!("area: {} is not a cluster or instanced geometry of the open scenario", t.id()));
                    return;
                };
                if matches!(a, AreaAction::Edit(_)) {
                    self.bsp.whole = None;
                    if !row.local {
                        self.error("This BSP area belongs to a shared cache and cannot be saved here");
                        return;
                    }
                    self.areas.mode = AreaMode::Geometry;
                }
                self.areas.selected = Some(t);
                self.areas.hover = None;
                self.frame_area(t);
                if self.areas.mode == AreaMode::Geometry {
                    if let Some(open) = self.modeling.session.active.filter(|o| *o != t) {
                        self.run_model(ModelAction::Close(open));
                    }
                    self.run_model(ModelAction::Open(t));
                }
            }
        }
    }

    /// Bring the camera round to the area, keeping the way it looks.
    /// Returns whether the area has a picture to frame.
    pub fn frame_area(&mut self, t: Target) -> bool {
        self.areas.geoms(&self.session);
        let Some(g) = self.areas.geom(t) else {
            return false;
        };
        let (centre, distance) = framing(g.min, g.max);
        let camera = self.session.camera_mut();
        camera.exact = None;
        camera.target = centre;
        camera.distance = distance;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_frames_the_bounds_and_never_closer_than_five() {
        let (c, d) = framing([0.0, 0.0, 0.0], [2.0, 2.0, 0.0]);
        assert_eq!(c, [1.0, 1.0, 0.0]);
        assert_eq!(d, 5.0);
        let (c, d) = framing([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        assert_eq!(c, [0.0; 3]);
        assert!((d - 22.0).abs() < 1e-4, "{d}");
    }

    /// A list that could not be read is asked for again, and says why.
    #[cfg(feature = "native")]
    #[test]
    fn a_read_that_failed_is_not_kept_as_a_level_without_geometry() {
        let mut a = BspAreas::default();
        let nothing_open = Session::default();
        assert!(a.groups_read(&nothing_open).unwrap_err().contains("no level is open"));
        assert!(a.groups(&nothing_open).is_empty());
        assert!(a.groups.is_none());
    }

    #[test]
    fn the_modes_have_names_and_an_edit_makes_the_geometry_mode() {
        for m in AreaMode::ALL {
            assert_eq!(AreaMode::from_name(m.name()), Some(m));
            assert!(!m.label().is_empty() && !m.hint().is_empty());
        }
        assert_eq!(AreaMode::from_name("nope"), None);
        let mut a = BspAreas::default();
        assert_eq!(a.mode, AreaMode::Objects);
        let t = Target::new(TargetKind::Cluster, TagId(3), 2);
        a.note_open(t);
        assert_eq!((a.mode, a.selected), (AreaMode::Geometry, Some(t)));
        // A model section is not an area of the level.
        let mut b = BspAreas::default();
        b.note_open(Target::new(TargetKind::ModeSection, TagId(3), 0));
        assert_eq!((b.mode, b.selected), (AreaMode::Objects, None));
    }
}

impl App {
    /// Resolve a point without changing the selection or the camera.
    pub fn bsp_at(&self, point: [f32; 3]) -> Option<u16> {
        u16::try_from(self.session.collision()?.locate(point, self.bsp_now().map(usize::from))?.bsp).ok()
    }
}
