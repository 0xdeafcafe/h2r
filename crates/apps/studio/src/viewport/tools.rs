//! The viewport's editing tools, driven by a pointer on any picture of
//! the level: Studio's viewport and the Game panel's picture of the game
//! (docs/apps/studio/game-view.md, "Editing in the panel"). Each surface turns
//! its mouse into a [`Pointer`] (the camera its picture was drawn from
//! and the ray under the cursor) and a [`Press`], and hands both to
//! [`ViewportView::tool_input`]: select, place an entry or a ground label
//! where the cursor meets the level, place the armed Forge palette item
//! there ([`super::stage::Stage::forge_place`]), or draw a trigger
//! volume there. A click on open sky in the viewport picks the sky or
//! the clouds (`app::sky_pick`). The
//! edits are actions on the document, so the paired game's sync carries
//! them live. While a Modeling target is in edit mode the same pointer
//! selects its vertices, edges and faces instead ([`super::mesh_tool`]).

use std::collections::BTreeSet;

use scenario_edit::volumes::Frame;
use scenario_edit::{BlockKind, geometry};

use super::{GizmoSurface, StageAction, ViewportView, pick_click, snap_to_grid};
use super::stage::Stage;
use super::placing::Placed;

/// A press fixes the landing point. Only the turn changes until release.
#[derive(Clone, Copy)]
pub(super) struct PieceDrag {
    world: u64,
    x: f32,
    start: Placed,
    pub(super) current: Placed,
}

/// Where a picture's cursor points: the camera the picture was drawn
/// from (its yaw faces a new ground label) and the ray under the cursor.
#[derive(Clone, Copy, Debug)]
pub struct Pointer {
    pub camera: geometry::Camera,
    pub ray: geometry::Ray,
    /// Where the cursor is on the picture (0..1, x right, y down; outside
    /// that when it is off the picture), and the picture's aspect.
    pub uv: [f32; 2],
    pub aspect: f32,
}

impl Pointer {
    /// The pointer at `uv` (0..1, x right, y down) on a picture `camera`
    /// drew at `aspect`.
    pub fn at(camera: geometry::Camera, uv: [f32; 2], aspect: f32) -> Self {
        let ray = camera.ray(uv[0], uv[1], aspect);
        Self {
            camera,
            ray,
            uv,
            aspect,
        }
    }
}

/// The left button on a picture this frame, as the tools read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Press {
    /// Pressed on the picture, off any gizmo or handle, without Alt.
    pub pressed: bool,
    /// Released, anywhere: a volume drawn on this picture ends.
    pub released: bool,
    /// Ctrl/Cmd extends the selection or keeps the Forge palette item armed.
    pub extend: bool,
    /// Escape: an armed tool goes back to select.
    pub cancel: bool,
    /// The press is the second of a double-click: in edit mode it selects
    /// the loop through the edge under the cursor.
    pub double: bool,
}

impl Press {
    /// A click: pressed and released in one go.
    pub fn click(extend: bool) -> Self {
        Self {
            pressed: true,
            released: true,
            extend,
            cancel: false,
            double: false,
        }
    }
}

/// The blocks the toolbar's Place menu offers, with its names for them.
pub const PLACEABLE: [(BlockKind, &str); 10] = [
    (BlockKind::StartingLocations, "Spawn point"),
    (BlockKind::NetgameFlags, "Netgame flag"),
    (BlockKind::NetgameEquipment, "Netgame equipment"),
    (BlockKind::Weapons, "Weapon"),
    (BlockKind::Equipment, "Equipment"),
    (BlockKind::Vehicles, "Vehicle"),
    (BlockKind::Scenery, "Scenery"),
    (BlockKind::Machines, "Machine"),
    (BlockKind::Crates, "Crate"),
    (BlockKind::Creatures, "Creature"),
];

/// The smallest side of a drawn trigger volume's footprint; a click
/// without a drag draws [`CLICKED_SIDE`] square.
const MIN_SIDE: f32 = 0.25;
const CLICKED_SIDE: f32 = 2.0;
/// A drawn volume's height above the lower of its two corners.
const DRAWN_HEIGHT: f32 = 2.0;

/// The trigger volume a drag from `from` to `to` on the level draws: an
/// upright box whose footprint spans the two points (a click draws a
/// small square round the point), [`DRAWN_HEIGHT`] tall over the lower.
pub fn drawn_volume(from: geometry::Vec3, to: geometry::Vec3) -> Option<Frame> {
    let d = [(to[0] - from[0]).abs(), (to[1] - from[1]).abs()];
    let clicked = d[0] < MIN_SIDE && d[1] < MIN_SIDE;
    let side = |d: f32| if clicked { CLICKED_SIDE } else { d.max(MIN_SIDE) };
    let size = [side(d[0]), side(d[1]), DRAWN_HEIGHT + (to[2] - from[2]).abs()];
    let centre = [0.5 * (from[0] + to[0]), 0.5 * (from[1] + to[1])];
    let frame = Frame {
        origin: [
            centre[0] - 0.5 * size[0],
            centre[1] - 0.5 * size[1],
            from[2].min(to[2]),
        ],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        size,
    };
    frame.axes().map(|_| frame)
}

impl ViewportView {
    /// Whether a tool other than select is armed: the next press places
    /// or draws.
    pub fn tool_armed(&self) -> bool {
        self.placing.is_some() || self.placing_label.is_some() || self.placing_tag.is_some() || self.placing_text.is_some() || self.drawing_volume
    }

    /// Back to select.
    pub fn disarm(&mut self) {
        self.placing = None;
        self.placing_label = None;
        self.placing_tag = None;
        self.turning_piece = None;
        self.placing_text = None;
        self.drawing_volume = false;
        self.volume_from = None;
    }

    /// Arm the Draw trigger volume tool.
    pub fn arm_volume(&mut self) {
        self.disarm();
        self.drawing_volume = true;
    }

    /// Arm placing a new entry of `kind` (a copy of `like`, when given).
    pub fn arm_place(&mut self, kind: BlockKind, like: Option<usize>) {
        self.disarm();
        self.placing = Some((kind, like));
    }

    /// Arm placing the tag `asset` (`tag:<class>:<path>`), one at every
    /// click.
    pub fn arm_tag(&mut self, asset: String) {
        self.disarm();
        self.placing_tag = Some(asset);
    }

    pub(crate) fn arm_map_text(&mut self, stage: &dyn Stage) {
        self.disarm();
        self.placing_text = Some(stage.desk().session.world_rev());
    }

    /// The hint for the armed tool, or `None` for select.
    pub fn tool_hint(&self) -> Option<String> {
        if let Some(run) = self.modal_hint() {
            return Some(run);
        }
        if self.placing_text.is_some() {
            return Some("Click a surface to place map text · Esc cancels".into());
        }
        if self.drawing_volume {
            return Some("Drag on the level to draw a trigger volume · Esc cancels".into());
        }
        if self.placing_tag.is_some() {
            return Some("Click places one. Drag turns it. Shift click keeps its height. Esc puts the tool away.".into());
        }
        match (self.placing, self.placing_label) {
            (Some((kind, _)), _) => Some(format!("Click the level to place {} · Esc cancels", scenario_edit::layout::block(kind).label.to_lowercase())),
            (None, Some(label)) => Some(format!("Click the level to place {} · Esc cancels", label.text())),
            (None, None) => None,
        }
    }

    /// Where `pointer` meets the shown level, on the grid when snapping.
    fn level_at(&self, stage: &dyn Stage, pointer: &Pointer) -> Option<geometry::Vec3> {
        self.level_hit(stage, pointer).map(|hit| hit.point)
    }

    /// [`Self::level_at`] with the way the surface faces there.
    pub(super) fn level_hit(&self, stage: &dyn Stage, pointer: &Pointer) -> Option<super::placing::Hit> {
        if !stage.desk().layers.visible(scenario_edit::layers::LayerId::Structure) {
            return None;
        }
        let mut hit = super::placing::surface_hit(stage.desk().session.world().0, &pointer.ray)?;
        if self.snap.grid {
            hit.point = snap_to_grid(hit.point, self.snap.grid_step);
        }
        Some(hit)
    }

    /// The actions that place a new entry of `kind` (a copy of `like`, when
    /// given) where the cursor met the level at `hit`: the tool options
    /// decide where it rests and how it is turned
    /// ([`super::placing::resolve`]). The armed placing tool and the add
    /// menu both place through this; the entry is selected by the add.
    pub(crate) fn place_at_hit(&self, stage: &mut dyn Stage, kind: BlockKind, like: Option<usize>, hit: super::placing::Hit) -> Vec<StageAction> {
        super::placing::place_actions(kind, like, self.placed_at(stage, hit))
    }

    pub(super) fn piece_input(&mut self, ui: &dear_imgui_rs::Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, actions: &mut Vec<StageAction>) -> bool {
        use dear_imgui_rs::MouseButton;
        let x = ui.io().mouse_pos()[0];
        let world = stage.desk().session.world_rev();
        if press.pressed {
            let Some(hit) = self.level_hit(stage, pointer) else {
                stage.desk_mut().error("Place it on the level: nothing is under the cursor");
                return true;
            };
            let desk = stage.desk_mut();
            let start = desk.tool_options.piece(desk.session.world().0, desk.session.markers(), hit, ui.io().key_shift());
            self.turning_piece = Some(PieceDrag { world, x, start, current: start });
        }
        let Some(mut drag) = self.turning_piece.take() else { return false };
        if drag.world != world || !x.is_finite() {
            return true;
        }
        let delta = x - drag.x;
        drag.current = drag.start;
        if delta.abs() >= 3.0 {
            let mut degrees = delta;
            if self.snap.angle && self.snap.angle_step > 0.0 {
                degrees = (degrees / self.snap.angle_step).round() * self.snap.angle_step;
            }
            drag.current.ypr[0] += degrees.to_radians();
            drag.current.turned = true;
        }
        if press.released {
            if let Some(asset) = self.placing_tag.clone() {
                actions.push(StageAction::PlacePiece(asset, drag.current));
            }
        } else if ui.is_mouse_down(MouseButton::Left) {
            self.turning_piece = Some(drag);
        }
        true
    }

    /// One of the tag `asset` where the cursor meets the level: as a drop of
    /// it there, turned as a new entry is. It stays armed.
    fn place_tag(&self, stage: &mut dyn Stage, asset: String, pointer: &Pointer, actions: &mut Vec<StageAction>) {
        let Some(hit) = self.level_hit(stage, pointer) else {
            stage.desk_mut().error("Place it on the level: nothing is under the cursor");
            return;
        };
        let desk = stage.desk_mut();
        let placed = desk.tool_options.piece(desk.session.world().0, desk.session.markers(), hit, false);
        actions.push(StageAction::PlacePiece(asset, placed));
    }

    /// Where the tool options rest a new entry that met the level at `hit`,
    /// and how they turn it.
    fn placed_at(&self, stage: &mut dyn Stage, hit: super::placing::Hit) -> super::placing::Placed {
        let desk = stage.desk_mut();
        let jitter = desk.tool_options.jitter();
        super::placing::resolve(desk.tool_options, desk.session.world().0, desk.session.markers(), hit, jitter)
    }

    /// The tools' frame on one surface: the armed tool acts on `press` at
    /// `pointer`, else a press selects ([`pick_click`]). `linked` are the
    /// placements a live object stands for on this surface (none on the
    /// game's own picture, which draws every placement itself).
    pub(crate) fn tool_input(
        &mut self,
        stage: &mut dyn Stage,
        surface: GizmoSurface,
        pointer: &Pointer,
        press: Press,
        linked: &BTreeSet<(BlockKind, usize)>,
        actions: &mut Vec<StageAction>,
    ) {
        if press.cancel && stage.forge_armed() {
            stage.forge_disarm();
            return;
        }
        if press.cancel && self.tool_armed() {
            self.disarm();
            return;
        }
        if let Some(revision) = self.placing_text {
            if revision != stage.desk().session.world_rev() {
                self.disarm();
            } else if press.pressed {
                if let Some(at) = self.level_at(stage, pointer) {
                    // Nothing arms this in a build without map text.
                    #[cfg(feature = "native")]
                    actions.push(StageAction::PlaceMapTextAt(at));
                    #[cfg(not(feature = "native"))]
                    let _ = at;
                    self.disarm();
                } else {
                    stage.desk_mut().error("Click a visible surface to place map text");
                }
            }
            return;
        }
        // An armed Forge palette item: it goes where the cursor meets the
        // level, as a placing tool, on either surface.
        if press.pressed && stage.forge_armed() {
            let hit = self.level_at(stage, pointer);
            stage.forge_place(hit, press.extend);
            return;
        }
        if self.drawing_volume {
            self.volume_input(stage, surface, pointer, press, actions);
            return;
        }
        if self.geometry_takes(stage, surface, pointer, press, actions) {
            return;
        }
        if !press.pressed {
            return;
        }
        // Placing a label: the flag goes where the cursor meets the level,
        // facing the way the picture looks, as `scenario.add {block:
        // "label"}` does.
        if let Some(kind) = self.placing_label {
            match self.level_at(stage, pointer) {
                Some(at) => {
                    let (team, phase) = stage
                        .desk()
                        .session
                        .scenario()
                        .map_or((0, 0), |s| super::placing::next_team_phase(s, kind));
                    actions.push(StageAction::PlaceLabelAt {
                        kind,
                        at,
                        facing: pointer.camera.yaw,
                        team,
                        phase,
                    });
                    self.placing_label = None;
                }
                None => stage.desk_mut().error("place it on the level: nothing is under the cursor"),
            }
            return;
        }
        if let Some(asset) = self.placing_tag.clone() {
            self.place_tag(stage, asset, pointer, actions);
            return;
        }
        // Placing: the new entry goes where the cursor meets the level.
        if let Some((kind, like)) = self.placing {
            match self.level_hit(stage, pointer) {
                Some(hit) => {
                    actions.extend(self.place_at_hit(stage, kind, like, hit));
                    self.placing = None;
                }
                None => stage.desk_mut().error("place it on the level: nothing is under the cursor"),
            }
            return;
        }
        let skip = if press.extend { 0 } else { self.cycle_skip(&pointer.ray) };
        let before = actions.len();
        let projected = if surface == GizmoSurface::Viewport {
            Some(self.picture_marks.projected())
        } else {
            None
        };
        pick_click(&stage.desk(), stage.live(), &pointer.ray, press.extend, skip, linked, projected, actions);
        if press.double
            && !press.extend
            && matches!(&actions[before..], [StageAction::Select(None)])
            && let Some(action) = super::geometry_tool::area_at(stage, &pointer.ray)
        {
            actions.truncate(before);
            actions.push(action);
        }
        // The game's own things there, and the sky.
        if surface == GizmoSurface::Viewport && !press.extend {
            super::level_tools::after_pick(stage, pointer, skip, actions, before);
        }
    }

    /// Drawing a trigger volume: the press sets one corner on the level,
    /// the release on the same surface the other, and the box between
    /// them is added (and selected, so the gizmo's Scale resizes it).
    fn volume_input(
        &mut self,
        stage: &mut dyn Stage,
        surface: GizmoSurface,
        pointer: &Pointer,
        press: Press,
        actions: &mut Vec<StageAction>,
    ) {
        let hit = self.level_at(stage, pointer);
        if press.pressed {
            match hit {
                Some(at) => self.volume_from = Some((surface, at)),
                None => stage.desk_mut().error("draw it on the level: nothing is under the cursor"),
            }
        }
        if press.released
            && let Some((from_surface, from)) = self.volume_from
            && from_surface == surface
        {
            self.volume_from = None;
            let Some(to) = hit.filter(|_| pointer.uv.into_iter().all(|v| (0.0..1.0).contains(&v))) else {
                stage.desk_mut().info("Release on the level to place the other corner");
                return;
            };
            match drawn_volume(from, to) {
                Some(frame) => {
                    actions.push(StageAction::AddVolume {
                        frame: Some(frame),
                        kill: false,
                    });
                    self.drawing_volume = false;
                }
                None => stage.desk_mut().error("the drawn volume is not a box"),
            }
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_drag_draws_the_box_between_its_corners() {
        let f = drawn_volume([4.0, 1.0, 0.5], [1.0, 3.0, 0.5]).unwrap();
        assert_eq!(f.origin, [1.0, 1.0, 0.5]);
        assert_eq!(f.size, [3.0, 2.0, DRAWN_HEIGHT]);
    }

    #[test]
    fn a_click_without_a_drag_draws_a_small_square_round_the_point() {
        let f = drawn_volume([2.0, 2.0, 1.0], [2.05, 2.0, 1.0]).unwrap();
        assert_eq!(f.size[..2], [CLICKED_SIDE, CLICKED_SIDE]);
        let c = f.center().unwrap();
        assert!((c[0] - 2.025).abs() < 1e-5 && (c[1] - 2.0).abs() < 1e-5, "{c:?}");
    }
}
