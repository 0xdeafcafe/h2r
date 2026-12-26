//! The transform gizmo as an `editor.marks` entry
//! (docs/apps/studio/game-view.md, "The gizmo is the game's"): Studio keeps
//! ImGuizmo's hit-testing and drag on the Game panel's picture, and sends
//! the game the gizmo's frame, size and the handle under the pointer (hot) or
//! held (active). The game draws the handles in world space in the same
//! present as the level, so they cannot run ahead of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_proto::editor::{GizmoHandle, GizmoTool, MarkGizmo};
use dear_imguizmo::{MoveType, Operation};
use scenario_edit::geometry::{self, Vec3};
use timeline::host_clock::Instant;

use crate::viewport::gizmo_look::{GIZMO_POINTS, RING_FACTOR};

/// A published gizmo older than this is not one the panel still draws.
const FRESH: Duration = Duration::from_millis(250);

/// The gizmo as the panel drew its last frame, for [`MarkGizmo`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GizmoMark {
    pub origin: Vec3,
    pub axes: [Vec3; 3],
    pub tool: GizmoTool,
    pub size: f32,
    pub hot: Option<GizmoHandle>,
    pub active: Option<GizmoHandle>,
    /// The one handle the operation has (a facing-only placement turns about
    /// z; a uniform scale is one cube).
    pub only: Option<GizmoHandle>,
}

impl GizmoMark {
    pub(crate) fn wire(&self) -> MarkGizmo {
        MarkGizmo {
            origin: self.origin,
            axes: self.axes,
            tool: self.tool,
            size: self.size,
            hot: self.hot,
            active: self.active,
            handles: self.only.map(|handle| vec![handle]),
        }
    }
}

/// The handle ImGuizmo's `MoveType` names, as the game's mark does.
pub(crate) fn handle_of(t: MoveType) -> Option<GizmoHandle> {
    Some(match t {
        MoveType::MOVE_X | MoveType::ROTATE_X | MoveType::SCALE_X => GizmoHandle::X,
        MoveType::MOVE_Y | MoveType::ROTATE_Y | MoveType::SCALE_Y => GizmoHandle::Y,
        MoveType::MOVE_Z | MoveType::ROTATE_Z | MoveType::SCALE_Z => GizmoHandle::Z,
        MoveType::MOVE_YZ => GizmoHandle::Yz,
        MoveType::MOVE_ZX => GizmoHandle::Zx,
        MoveType::MOVE_XY => GizmoHandle::Xy,
        MoveType::MOVE_SCREEN | MoveType::ROTATE_SCREEN | MoveType::SCALE_XYZ => GizmoHandle::Screen,
        _ => return None,
    })
}

/// What one frame of ImGuizmo says of a gizmo.
pub(crate) struct Frame<'a> {
    /// The matrix ImGuizmo operates, column-major: the gizmo's frame.
    pub model: &'a [f32; 16],
    pub operation: Operation,
    pub local: bool,
    /// The handle under the pointer, or the one being dragged while `using`.
    pub handle: MoveType,
    pub using: bool,
    /// How many points one world unit spans at the gizmo's centre.
    pub points_per_unit: f32,
}

fn column(m: &[f32; 16], k: usize) -> Vec3 {
    [m[4 * k], m[4 * k + 1], m[4 * k + 2]]
}

/// The game's gizmo for `frame`: the world's axes or, in local mode, the
/// matrix's, at the on-screen size ImGuizmo draws (`GIZMO_POINTS` an axis).
pub(crate) fn build(frame: &Frame<'_>) -> Option<GizmoMark> {
    if !(frame.points_per_unit.is_finite() && frame.points_per_unit > 0.0) {
        return None;
    }
    let origin = column(frame.model, 3);
    let axes = if frame.local {
        let axes: [Vec3; 3] = std::array::from_fn(|k| geometry::normalize(column(frame.model, k)));
        if !axes.iter().flatten().all(|n| n.is_finite()) || axes.iter().any(|a| geometry::dot(*a, *a) < 0.5) {
            return None;
        }
        axes
    } else {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    };
    let op = frame.operation;
    let (tool, only) = if op.intersects(Operation::ROTATE) {
        (GizmoTool::Rotate, (op == Operation::ROTATE_Z).then_some(GizmoHandle::Z))
    } else if op.intersects(Operation::SCALE | Operation::SCALE_UNIFORM) {
        (GizmoTool::Scale, (op == Operation::SCALE_UNIFORM).then_some(GizmoHandle::Screen))
    } else {
        (GizmoTool::Translate, None)
    };
    let rings = if tool == GizmoTool::Rotate { RING_FACTOR } else { 1.0 };
    let named = handle_of(frame.handle);
    Some(GizmoMark {
        origin,
        axes,
        tool,
        size: GIZMO_POINTS * rings / frame.points_per_unit,
        hot: named.filter(|_| !frame.using),
        active: named.filter(|_| frame.using),
        only,
    })
}

/// Where the panel leaves the gizmo it drew for `play::presence`, and what
/// presence tells the panel: whether the game draws it.
#[derive(Debug, Default)]
pub(crate) struct Published {
    seen: Option<(Instant, GizmoMark)>,
    by_game: AtomicBool,
}

impl Published {
    /// The panel drew `mark` this frame.
    pub(crate) fn show(&mut self, mark: GizmoMark, now: Instant) {
        self.seen = Some((now, mark));
    }

    /// The gizmo the panel is drawing at `now`, if any.
    pub(crate) fn current(&self, now: Instant) -> Option<GizmoMark> {
        self.seen
            .filter(|(at, _)| now.saturating_duration_since(*at) < FRESH)
            .map(|(_, mark)| mark)
    }

    /// Whether the game has drawn the gizmo it was sent: the panel then
    /// leaves the handles to it and keeps the hit-test, the readout and the
    /// hover name.
    pub(crate) fn drawn_by_game(&self) -> bool {
        self.by_game.load(Ordering::Relaxed)
    }

    pub(crate) fn set_drawn_by_game(&self, drawn: bool) {
        self.by_game.store(drawn, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [f32; 16] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 4., 5., 6., 1.];

    fn frame(operation: Operation) -> Frame<'static> {
        Frame {
            model: &IDENTITY,
            operation,
            local: false,
            handle: MoveType::NONE,
            using: false,
            points_per_unit: 38.0,
        }
    }

    #[test]
    fn the_gizmo_keeps_its_on_screen_size_whatever_the_distance() {
        let near = build(&Frame { points_per_unit: 76.0, ..frame(Operation::TRANSLATE) }).unwrap();
        let far = build(&Frame { points_per_unit: 7.6, ..frame(Operation::TRANSLATE) }).unwrap();
        assert_eq!(near.size, 1.0);
        assert_eq!(far.size, 10.0);
        assert_eq!(near.origin, [4.0, 5.0, 6.0]);
    }

    #[test]
    fn rings_are_wider_than_arrows_as_imguizmo_draws_them() {
        let arrows = build(&frame(Operation::TRANSLATE)).unwrap();
        let rings = build(&frame(Operation::ROTATE)).unwrap();
        assert_eq!(rings.tool, GizmoTool::Rotate);
        assert!((rings.size / arrows.size - RING_FACTOR).abs() < 1e-5);
    }

    #[test]
    fn the_operation_names_the_tool_and_a_single_handle() {
        assert_eq!(build(&frame(Operation::TRANSLATE)).unwrap().tool, GizmoTool::Translate);
        assert_eq!(build(&frame(Operation::SCALE)).unwrap().tool, GizmoTool::Scale);
        let z = build(&frame(Operation::ROTATE_Z)).unwrap();
        assert_eq!((z.tool, z.only), (GizmoTool::Rotate, Some(GizmoHandle::Z)));
        assert_eq!(build(&frame(Operation::ROTATE)).unwrap().only, None);
        let uniform = build(&frame(Operation::SCALE_UNIFORM)).unwrap();
        assert_eq!((uniform.tool, uniform.only), (GizmoTool::Scale, Some(GizmoHandle::Screen)));
        assert_eq!(uniform.wire().handles, Some(vec![GizmoHandle::Screen]));
    }

    #[test]
    fn a_handle_under_the_pointer_is_hot_and_a_held_one_is_active() {
        let hover = build(&Frame { handle: MoveType::MOVE_XY, ..frame(Operation::TRANSLATE) }).unwrap();
        assert_eq!((hover.hot, hover.active), (Some(GizmoHandle::Xy), None));
        let drag = build(&Frame { handle: MoveType::ROTATE_Y, using: true, ..frame(Operation::ROTATE) }).unwrap();
        assert_eq!((drag.hot, drag.active), (None, Some(GizmoHandle::Y)));
        let none = build(&frame(Operation::TRANSLATE)).unwrap();
        assert_eq!((none.hot, none.active), (None, None));
    }

    #[test]
    fn every_handle_imguizmo_names_has_a_game_handle() {
        use GizmoHandle::*;
        let pairs = [
            (MoveType::MOVE_X, X), (MoveType::MOVE_Y, Y), (MoveType::MOVE_Z, Z),
            (MoveType::MOVE_YZ, Yz), (MoveType::MOVE_ZX, Zx), (MoveType::MOVE_XY, Xy),
            (MoveType::MOVE_SCREEN, Screen),
            (MoveType::ROTATE_X, X), (MoveType::ROTATE_Y, Y), (MoveType::ROTATE_Z, Z),
            (MoveType::ROTATE_SCREEN, Screen),
            (MoveType::SCALE_X, X), (MoveType::SCALE_Y, Y), (MoveType::SCALE_Z, Z),
            (MoveType::SCALE_XYZ, Screen),
        ];
        for (move_type, handle) in pairs {
            assert_eq!(handle_of(move_type), Some(handle));
        }
        assert_eq!(handle_of(MoveType::NONE), None);
    }

    #[test]
    fn local_mode_sends_the_matrixs_axes_and_world_mode_the_worlds() {
        // Turned a quarter about z, and scaled: the axes are still unit.
        let turned = [0., 2., 0., 0., -2., 0., 0., 0., 0., 0., 2., 0., 1., 2., 3., 1.];
        let world = build(&Frame { model: &turned, ..frame(Operation::TRANSLATE) }).unwrap();
        assert_eq!(world.axes, [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        let local = build(&Frame { model: &turned, local: true, ..frame(Operation::TRANSLATE) }).unwrap();
        assert_eq!(local.axes, [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]]);
        let flat = [0.0; 16];
        assert!(build(&Frame { model: &flat, local: true, ..frame(Operation::TRANSLATE) }).is_none());
    }

    #[test]
    fn a_bad_scale_on_screen_builds_no_gizmo() {
        for ppu in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(build(&Frame { points_per_unit: ppu, ..frame(Operation::TRANSLATE) }).is_none());
        }
    }

    #[test]
    fn a_published_gizmo_goes_stale_when_the_panel_stops_drawing_it() {
        let mut published = Published::default();
        let mark = build(&frame(Operation::TRANSLATE)).unwrap();
        let now = Instant::now();
        assert!(published.current(now).is_none());
        published.show(mark, now);
        assert_eq!(published.current(now + FRESH / 2), Some(mark));
        assert!(published.current(now + FRESH).is_none());
        assert!(!published.drawn_by_game());
        published.set_drawn_by_game(true);
        assert!(published.drawn_by_game());
    }
}
