//! The editor lease as a sample of world-space lines.
#![cfg(feature = "gpu")]

use std::sync::Arc;
use timeline::host_clock::Instant;

use agent::editor::{EditorLink, Emphasis, MarkFrame};
use agent_proto::editor::MarkStyle;
use guest_layout::GuestMemory;
use gfx::world_lines::{Glow, ImageMarks, ImageValidity, LineStyle, WorldLine};

pub fn capture(link: &EditorLink, guest: &dyn GuestMemory) -> Option<Arc<dyn ImageMarks>> {
    let frame = link.capture_marks(guest, Instant::now)?;
    Some(Arc::new(EditorSample { link: link.clone(), frame }))
}

#[derive(Debug)]
struct EditorSample {
    link: EditorLink,
    frame: MarkFrame,
}

impl ImageMarks for EditorSample {
    fn validity(&self, now: &dyn Fn() -> Instant) -> Option<ImageValidity> {
        let expires = self.link.frame_mark_deadline(&self.frame, now)?;
        Some(ImageValidity::Lease {
            expires,
            generation: self.frame.generation(),
        })
    }

    fn lines(&self, visitor: &mut dyn FnMut(WorldLine<'_>)) {
        for shape in &self.frame.shapes {
            visitor(WorldLine {
                edges: &shape.edges,
                anchor: shape.anchor,
                color: shape.color,
                dashed: shape.style == Some(MarkStyle::Candidate),
                label: shape.label.as_deref(),
                style: line_style(shape.emphasis),
            });
        }
    }
}

/// How a shape is drawn: a selection mark as a thin line, the gizmo's
/// handles heavier, a hot or active one heavier still and haloed.
fn line_style(emphasis: Emphasis) -> LineStyle {
    let (width, glow) = match emphasis {
        Emphasis::Plain => return LineStyle::default(),
        Emphasis::Gizmo => (2.5, None),
        Emphasis::Hot => (3.5, Some(Glow { width: 2.0, alpha: 0.3 })),
        Emphasis::Active => (4.0, Some(Glow { width: 3.0, alpha: 0.4 })),
    };
    LineStyle { width, glow, ..LineStyle::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gizmo_handle_is_heavier_when_hot_and_heavier_again_when_held() {
        assert_eq!(line_style(Emphasis::Plain), LineStyle::default());
        let [rest, hot, held] = [Emphasis::Gizmo, Emphasis::Hot, Emphasis::Active].map(line_style);
        assert!(rest.width > LineStyle::default().width);
        assert!(hot.width > rest.width && held.width > hot.width);
        assert!(rest.glow.is_none() && hot.glow.is_some() && held.glow.is_some());
    }
}
