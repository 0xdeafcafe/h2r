//! The own game renders at the picture pane's pixel size
//! (docs/apps/studio/game-view.md, "The picture's size").
//!
//! The panel reports the pixels it has for the picture each frame
//! ([`Fit::want`]). Once the size has held for [`SETTLE`] it is sent to the
//! game as `host.window.resize` ([`Fit::step`]), so a resize drag sends one
//! call, not one a frame. Until a frame of the new size arrives the panel
//! fills the pane with the old one's centre at the pane's aspect
//! ([`cover`]): square pixels, no bars, never stretched.

use std::time::{Duration, Instant};

use agent_proto::host_window::{MAX_SIDE, MIN_SIDE, method};
use serde_json::json;

use serde_json::Value;

use super::Play;
use super::link::Purpose;
use super::stage::Link;
use crate::App;

/// How long the pane keeps one size before the game is asked for it.
pub const SETTLE: Duration = Duration::from_millis(300);

/// The whole picture as a rectangle, `[left, top, right, bottom]` in
/// fractions of it: what a pick through a picture with no margin covers.
pub const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

mod margin;

/// The hidden game's window rounds odd dimensions up. Ask for even
/// dimensions so host.window.resize can acknowledge the exact result.
pub(crate) fn padded(px: [u32; 2], scale: f32) -> [u32; 2] {
    px.map(|side| (((side as f32 * scale).round() as u32).clamp(MIN_SIDE, 8192) + 1) & !1)
}

/// Only Studio's own docked editor camera can send a wider lens. A
/// connected game, a pinned shot and captured play keep their own lens.
pub(crate) fn overscan(app: &App) -> bool {
    app.pairing.pane.initial_scale().is_some()
        && app.pairing.view.mode() == super::camera::Mode::Editor
        && !app.game_window.popped()
        && !app.pairing.input.captured()
        && app.pairing.picture.as_ref().and_then(|p| p.frame()).is_some_and(|f| f.surface.is_some())
}

/// What the pane wants and what the game was told.
#[derive(Debug, Default)]
pub struct Fit {
    /// Run the unpadded control in the same Studio benchmark binary.
    #[cfg(test)]
    pub(crate) unpadded: bool,
    pub(crate) margin: margin::Margin,
    /// Full-frame coordinates of the last pane, including any old lens
    /// still on screen while a resize is in flight.
    pub(crate) rect: Option<[f32; 4]>,
    wanted: Option<[u32; 2]>,
    since: Option<Instant>,
    /// The pairing and size the game was last asked for.
    sent: Option<(u64, [u32; 2])>,
}

impl Fit {
    pub(super) fn initial_scale(&self) -> Option<f32> {
        #[cfg(test)]
        if self.unpadded {
            return None;
        }
        super::picture::wants_surface().then_some(margin::MIN)
    }

    pub(super) fn launch_size(&self, size: [u32; 2]) -> [u32; 2] {
        self.initial_scale().map_or(size, |scale| padded(size, scale))
    }

    /// An own game can already be drawing at the requested size. Only
    /// seed the first request. An old frame cannot cancel a resize in flight.
    fn initial_frame(&mut self, pairing: u64, frame: [u32; 2]) {
        if self.wanted == Some(frame) && self.sent.is_none_or(|(id, _)| id != pairing) {
            self.sent = Some((pairing, frame));
        }
    }

    /// The pane's size in pixels this frame, or `None` while no picture is
    /// drawn. A size outside what the window takes is clamped.
    pub fn want(&mut self, px: Option<[u32; 2]>, now: Instant) {
        let px = px.map(|[w, h]| [w.clamp(MIN_SIDE, MAX_SIDE), h.clamp(MIN_SIDE, MAX_SIDE)]);
        if px != self.wanted {
            self.wanted = px;
            self.since = px.map(|_| now);
        }
    }

    /// The size the game is to render at, once it has held: the call, if
    /// one is due.
    pub fn due(&self, pairing: u64, now: Instant) -> Option<[u32; 2]> {
        let (px, since) = (self.wanted?, self.since?);
        (now.saturating_duration_since(since) >= SETTLE && self.sent != Some((pairing, px))).then_some(px)
    }

    /// Sends the size when it is due. Whether a call went.
    pub fn step(&mut self, game: &mut dyn Link, pairing: u64, now: Instant) -> Result<bool, String> {
        let Some([width, height]) = self.due(pairing, now) else {
            return Ok(false);
        };
        game.call(method::RESIZE, json!({"width": width, "height": height}))?;
        self.sent = Some((pairing, [width, height]));
        Ok(true)
    }

    /// The game is gone: the next one is told the size.
    pub fn forget(&mut self) {
        self.sent = None;
        self.margin = Default::default();
        self.rect = None;
    }
}

/// The largest rectangle of the frame's shape inside `avail`: its aspect is
/// the frame's, whatever the pane's.
pub fn letterbox(avail: [f32; 2], frame: [u32; 2]) -> [f32; 2] {
    let aspect = frame[0].max(1) as f32 / frame[1].max(1) as f32;
    let wide = avail[0].min(avail[1] * aspect).max(1.0);
    let high = wide / aspect;
    // A frame of the pane's own shape fills it to the pixel, not to the
    // rounding of the division.
    let snap = |v: f32, to: f32| if (v - to).abs() < 1e-3 { to } else { v };
    [snap(wide, avail[0]), snap(high, avail[1])]
}

/// The part of a `frame` that fills a `pane` with square pixels: the
/// frame's centre at the pane's aspect, as texture coordinates
/// `[u0, v0, u1, v1]`. A frame of the pane's shape is whole.
pub fn cover(pane: [f32; 2], frame: [u32; 2]) -> [f32; 4] {
    let pane_aspect = pane[0].max(1.0) / pane[1].max(1.0);
    let frame_aspect = frame[0].max(1) as f32 / frame[1].max(1) as f32;
    let ratio = pane_aspect / frame_aspect;
    if (ratio - 1.0).abs() < 1e-3 {
        [0.0, 0.0, 1.0, 1.0]
    } else if ratio < 1.0 {
        // A narrower pane: the frame's middle columns.
        let cut = (1.0 - ratio) * 0.5;
        [cut, 0.0, 1.0 - cut, 1.0]
    } else {
        let cut = (1.0 - ratio.recip()) * 0.5;
        [0.0, cut, 1.0, 1.0 - cut]
    }
}

/// The World's picture as last drawn, in pixels: the pane's size, the
/// frame's (Studio's target in Edit, the game's in Render) and the
/// rectangle the frame was shown in. `view.stats`' `picture`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub pane: [u32; 2],
    pub frame: [u32; 2],
    pub shown: [u32; 2],
}

impl Drawn {
    /// A `frame` shown in a `pane`: it fills the pane; `shown` is the part
    /// of the frame on show, in the frame's pixels ([`cover`]).
    pub fn of(pane: [u32; 2], frame: [u32; 2]) -> Self {
        Self::cropped(pane, frame, cover(pane.map(|n| n as f32), frame))
    }

    pub(crate) fn cropped(pane: [u32; 2], frame: [u32; 2], [u0, v0, u1, v1]: [f32; 4]) -> Self {
        let shown = [((u1 - u0) * frame[0] as f32).round() as u32, ((v1 - v0) * frame[1] as f32).round() as u32];
        Self { pane, frame, shown }
    }

    /// Whether the frame has the pane's shape (within a pixel's rounding):
    /// it is shown whole.
    pub fn fits(&self) -> bool {
        self.shown == self.frame
    }

    pub fn json(&self) -> Value {
        let aspect = |s: [u32; 2]| f64::from(s[0]) / f64::from(s[1].max(1));
        json!({
            "pane": self.pane,
            "frame": self.frame,
            "shown": self.shown,
            "pane_aspect": aspect(self.pane),
            "frame_aspect": aspect(self.frame),
            // A frame of another shape fills the pane cropped, never
            // stretched, until the game draws at the pane's size.
            "cropped": !self.fits(),
        })
    }
}

/// The actual tangent ratio stays on the old margin while the new
/// lens is travelling to the display. An unpadded frame uses 1.
pub(crate) fn drawn_scale(fov: f32, half_y: f32) -> f32 {
    let scale = (fov * 0.5).tan() / half_y;
    if scale.is_finite() { scale.clamp(1., margin::MAX) } else { 1. }
}

/// Use the same centre for a static draw, the rays through the warp
/// grid and the tools' projection, also during a resize.
pub(crate) fn crop(pane: [f32; 2], frame: [u32; 2], scale: f32) -> [f32; 4] {
    let uv = cover(pane, frame);
    if scale > 1. { uv.map(|s| 0.5 + (s - 0.5) / scale) } else { uv }
}

/// Editor tools keep pane coordinates. Only the RPC crosses into the
/// game's larger viewport, where (0,0) is the edge of the margin.
pub(crate) fn pick_rect(app: &App) -> [f32; 4] {
    app.pairing.pane.rect
        .filter(|_| overscan(app) && app.pairing.view.drawn().is_some())
        .unwrap_or([0., 0., 1., 1.])
}

pub(crate) fn in_frame([x, y, r, b]: [f32; 4], uv: [f32; 2]) -> [f32; 2] {
    [x + uv[0] * (r - x), y + uv[1] * (b - y)]
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for.
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params, Purpose::Control("size"));
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the pane's size, asked of the own game when it is a
    /// game Studio started that can resize its window.
    pub(super) fn drive_pane_size(&mut self, app: &mut App) {
        let up = self.is_paired()
            && self.child_endpoint.is_some()
            && self.endpoint() == self.child_endpoint.as_ref()
            && self.own_game.as_ref().is_some_and(|(_, editor)| *editor)
            && self.has_method(method::RESIZE);
        if !up {
            app.pairing.pane.forget();
            return;
        }
        if let Some(f) = app.pairing.picture.as_ref().and_then(|p| p.frame()) {
            app.pairing.pane.initial_frame(self.pairing_id, [f.width, f.height]);
        }
        if let Err(why) = app.pairing.pane.step(&mut Queued(self), self.pairing_id, Instant::now()) {
            app.error(why);
        }
    }
}

#[cfg(test)]
mod tests;
