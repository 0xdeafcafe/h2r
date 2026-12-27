//! A fixed-size picture's framing in its pane (docs/apps/studio/design-standards.md,
//! "Picture framing"): the HUD preview. **Fit** shows the
//! picture whole, as large as the room under the toolbar allows; **100%**
//! and the zoom bar show it at a pixel scale. Either way it is centred
//! while it is smaller than the room and scrolls when it is larger. The
//! zoom bar's number is the scale shown, so both editors read it in the
//! same place.
use dear_imgui_rs::{Ui, WindowFlags};

use super::{ActionGroup, segmented_tips, segmented_width};
use crate::theme::{self, ValueBar};
use crate::ui::kit::tips;

/// How a picture is framed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Framing {
    /// Whole, as large as the room allows.
    #[default]
    Fit,
    /// At this scale: 1 is 100%, a picture pixel to a point.
    Scale(f32),
}

/// The scales the zoom bar runs between.
pub const ZOOM_LO: f32 = 0.25;
pub const ZOOM_HI: f32 = 3.0;
/// The zoom bar's width.
const ZOOM_W: f32 = 120.0;
/// The framing's segments.
const MODES: [&str; 2] = ["Fit", "100%"];

impl Framing {
    /// The scale a `picture` points big is drawn at in `room`.
    pub fn scale(self, room: [f32; 2], picture: [f32; 2]) -> f32 {
        match self {
            Framing::Fit => (room[0] / picture[0].max(1.0)).min(room[1] / picture[1].max(1.0)).max(0.05),
            Framing::Scale(s) => s,
        }
    }

    /// The segment lit: Fit, 100%, or none for another scale.
    fn segment(self) -> usize {
        match self {
            Framing::Fit => 0,
            Framing::Scale(s) if (s - 1.0).abs() < 1e-3 => 1,
            Framing::Scale(_) => usize::MAX,
        }
    }
}

/// Where a picture `size` big starts in `room` (from the room's top left):
/// centred on each axis it is smaller on, at the edge on one it overflows.
pub fn centred(room: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    [((room[0] - size[0]) * 0.5).max(0.0).floor(), ((room[1] - size[1]) * 0.5).max(0.0).floor()]
}

/// The framing's items in a toolbar row: **Fit | 100%**, then the zoom bar
/// whose number is `shown`, the scale the picture was last drawn at. A
/// drag on the bar sets that scale. Whether `framing` changed.
pub fn framing_items(row: &mut ActionGroup<'_>, id: &str, framing: &mut Framing, shown: f32) -> bool {
    let ui = row.ui();
    let modes: Vec<String> = MODES.iter().map(|m| (*m).to_owned()).collect();
    let mut changed = false;
    if let Some(i) = row.item(segmented_width(ui, &modes), |ui| segmented_tips(ui, &MODES, &["Shows the whole picture, as large as it fits", "Shows a pixel of the picture as one here"], &format!("{id}-framing"), framing.segment())) {
        *framing = if i == 0 { Framing::Fit } else { Framing::Scale(1.0) };
        changed = true;
    }
    let mut zoom = shown.clamp(ZOOM_LO, ZOOM_HI);
    let bar = ValueBar { label: "Zoom", lo: ZOOM_LO, hi: ZOOM_HI, decimals: 2, unit: "" };
    let words = percent(shown);
    let zoomed = row.labelled_bar(&format!("{id}-zoom"), &mut zoom, ZOOM_W, bar, Some(&words));
    tips::says(ui, "How large the picture is drawn, as a share of its own size");
    if zoomed {
        *framing = Framing::Scale(zoom);
        changed = true;
    }
    tips::says(ui, "The scale the picture is drawn at: drag for another, or pick Fit or 100%");
    changed
}

/// A scale as the zoom bar says it: `75%`.
fn percent(scale: f32) -> String {
    format!("{:.0}%", scale * 100.0)
}

/// The flags of the pane a framed picture scrolls in: none to scroll with
/// Fit, whose picture always fits (a scrollbar would shrink the room and
/// the picture with it, frame after frame); both ways at a pixel scale.
pub fn framing_flags(framing: Framing) -> WindowFlags {
    match framing {
        Framing::Fit => WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        Framing::Scale(_) => WindowFlags::HORIZONTAL_SCROLLBAR,
    }
}

/// The room a framed picture takes: what is left of the pane under the
/// toolbar, at least a control high.
pub fn picture_room(ui: &Ui) -> [f32; 2] {
    let [w, h] = ui.content_region_avail();
    [w.max(1.0), h.max(theme::control_h())]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: [f32; 2] = [640.0, 480.0];

    #[test]
    fn fit_shows_the_whole_picture_and_keeps_its_aspect() {
        // A 900-point window's preview: narrower than the picture.
        assert_eq!(Framing::Fit.scale([480.0, 600.0], PICTURE), 0.75);
        // A 1920-point window's: the height decides.
        assert_eq!(Framing::Fit.scale([1300.0, 720.0], PICTURE), 1.5);
        assert_eq!(Framing::Scale(1.0).scale([100.0, 100.0], PICTURE), 1.0);
    }

    #[test]
    fn a_picture_is_centred_where_it_is_smaller_and_scrolls_where_larger() {
        assert_eq!(centred([1300.0, 720.0], [960.0, 720.0]), [170.0, 0.0]);
        assert_eq!(centred([400.0, 900.0], [640.0, 480.0]), [0.0, 210.0]);
    }

    #[test]
    fn the_segments_light_fit_or_100_and_nothing_for_another_scale() {
        assert_eq!(Framing::Fit.segment(), 0);
        assert_eq!(Framing::Scale(1.0).segment(), 1);
        assert_eq!(Framing::Scale(1.5).segment(), usize::MAX);
        assert_eq!(percent(0.754), "75%");
    }
}
