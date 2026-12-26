//! The placements' markers as an `editor.marks` entry
//! (docs/apps/studio/game-view.md, "The placements' markers are the game's").
//! They are world geometry (`viewport::placed`) with no camera in it, so
//! they change only when the placements, the layers, the selection or the
//! palette do. The viewport makes them (`viewport::picture_marks`) and
//! leaves them in [`Published`]; `play::presence` sends them with a
//! revision, the geometry once and the revision alone after, and the game
//! draws them in the same present as the level, with the frame's camera.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_proto::editor::{Mark, MarkGeometry, MarkPlacements};
use timeline::host_clock::Instant;

pub(crate) use crate::viewport::placed::Placed;

/// Published geometry older than this is not what the panel still draws.
const FRESH: Duration = Duration::from_millis(250);

/// The `editor.marks` entry for revision `rev`: with `geometry` it carries
/// the geometry, without it the revision alone, for a game that holds it.
pub(crate) fn mark(rev: u64, geometry: Option<&Placed>) -> Mark {
    Mark {
        geometry: MarkGeometry::Placements(MarkPlacements {
            rev,
            geometry: geometry.map(|placed| placed.geometry.clone()),
        }),
        // Not used: the geometry carries its own colours.
        color: [1.0; 3],
        style: None,
        label: None,
        xray: None,
    }
}

/// Where the panel leaves the placements' markers it made for
/// `play::presence`, and what presence tells the panel: whether the game
/// draws them.
#[derive(Debug, Default)]
pub(crate) struct Published {
    seen: Option<(Instant, Arc<Placed>)>,
    by_game: AtomicBool,
}

impl Published {
    /// The panel made `placed` and drew this frame.
    pub(crate) fn show(&mut self, placed: &Arc<Placed>, now: Instant) {
        self.seen = Some((now, placed.clone()));
    }

    /// The markers the panel is drawing at `now`, if any.
    pub(crate) fn current(&self, now: Instant) -> Option<Arc<Placed>> {
        self.seen
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < FRESH)
            .map(|(_, placed)| placed.clone())
    }

    /// Whether the game has the markers it was sent: the panel then draws
    /// none of them over the picture, and keeps the hit-test and the
    /// selection's caption.
    pub(crate) fn drawn_by_game(&self) -> bool {
        self.by_game.load(Ordering::Relaxed)
    }

    pub(crate) fn set_drawn_by_game(&self, drawn: bool) {
        self.by_game.store(drawn, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use agent_proto::editor::PlacementGeometry;

    use super::*;

    #[test]
    fn the_mark_carries_the_geometry_once_and_the_revision_after() {
        let placed = Placed { rev: 5, geometry: PlacementGeometry::default() };
        let full = serde_json::to_value(mark(5, Some(&placed))).unwrap();
        assert_eq!(full["placements"]["rev"], 5);
        assert!(full["placements"].get("geometry").is_some());
        let bare = serde_json::to_value(mark(5, None)).unwrap();
        assert_eq!(bare["placements"]["rev"], 5);
        assert!(bare["placements"].get("geometry").is_none());
    }

    #[test]
    fn published_markers_go_stale_when_the_panel_stops_drawing_them() {
        let mut published = Published::default();
        let placed = Arc::new(Placed { rev: 1, geometry: PlacementGeometry::default() });
        let now = Instant::now();
        assert!(published.current(now).is_none());
        published.show(&placed, now);
        assert_eq!(published.current(now + FRESH / 2).map(|p| p.rev), Some(1));
        assert!(published.current(now + FRESH).is_none());
        assert!(!published.drawn_by_game());
        published.set_drawn_by_game(true);
        assert!(published.drawn_by_game());
    }
}
