//! The transform gizmo as an `editor.marks` entry
//! (docs/apps/studio/game-view.md, "The gizmo is the game's"): Studio keeps
//! ImGuizmo's hit-testing and drag on the Game panel's picture, and sends
//! the game the gizmo's frame, size and the handle under the pointer (hot) or
//! held (active). The game draws the handles in world space in the same
//! present as the level, so they cannot run ahead of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use timeline::host_clock::Instant;

pub(crate) use crate::viewport::gizmo_mark::GizmoMark;

/// A published gizmo older than this is not one the panel still draws.
const FRESH: Duration = Duration::from_millis(250);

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
    use agent_proto::editor::GizmoTool;

    use super::*;

    #[test]
    fn a_published_gizmo_goes_stale_when_the_panel_stops_drawing_it() {
        let mut published = Published::default();
        let mark = GizmoMark {
            origin: [4.0, 5.0, 6.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            tool: GizmoTool::Translate,
            size: 1.0,
            hot: None,
            active: None,
            only: None,
        };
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
