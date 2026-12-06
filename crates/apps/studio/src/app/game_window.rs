//! Where the Game panel's picture shows: docked in the level's surface or
//! popped out into an OS window of its own (docs/apps/studio/game-view.md,
//! "Pop out").
//!
//! This is the UI-free half: the placement, what was asked for, the
//! window's remembered frame and which surface feeds the input capture.
//! The window itself is `h2-editor`'s (`main.rs`, `GameWin`): once a frame
//! it takes [`GameWindow::take_request`], opens or closes the OS window and
//! answers with [`GameWindow::opened`], [`GameWindow::open_failed`] or
//! [`GameWindow::closed`]. A window-less Studio (`--serve`, the headless
//! frames) never hosts one, so a pop-out is refused there.
//!
//! Moving between the dock and the window changes the surface only: the
//! session, its camera, pause, the one `render.picture` subscription
//! (`Bridge.picture`) and the input capture stay as they are.

use serde_json::{Value, json};

/// Where the picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// In the level's surface (the Game view of the dock).
    #[default]
    Docked,
    /// In Studio's Game window.
    Window,
}

impl Placement {
    pub fn name(self) -> &'static str {
        match self {
            Self::Docked => "docked",
            Self::Window => "window",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "docked" => Some(Self::Docked),
            "window" => Some(Self::Window),
            _ => None,
        }
    }
}

/// A surface that can show the picture and play the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The docked Game view in the level's surface.
    Panel,
    /// The popped-out Game window.
    Window,
}

/// The window's frame in logical points: its top-left corner (none until
/// the OS placed it) and its inner size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub pos: Option<[f64; 2]>,
    pub size: [f64; 2],
}

/// A first pop-out's size, before any was remembered.
pub const DEFAULT_SIZE: [f64; 2] = [1280.0, 720.0];
/// The smallest window the bar and a picture fit in.
pub const MIN_SIZE: [f64; 2] = [360.0, 240.0];

/// Why a pop-out is refused without Studio's window.
pub const NO_WINDOW: &str = "the Game window needs Studio's window: a window-less editor (h2-editor --serve) has none";

impl Default for Rect {
    fn default() -> Self {
        Self { pos: None, size: DEFAULT_SIZE }
    }
}

impl Rect {
    /// A frame no smaller than [`MIN_SIZE`] (a remembered one may come from
    /// a hand-edited file).
    fn clamped(self) -> Self {
        Self {
            pos: self.pos.filter(|p| p.iter().all(|v| v.is_finite())),
            size: [
                finite_or(self.size[0], DEFAULT_SIZE[0]).max(MIN_SIZE[0]),
                finite_or(self.size[1], DEFAULT_SIZE[1]).max(MIN_SIZE[1]),
            ],
        }
    }

    fn json(self) -> Value {
        json!({"pos": self.pos, "size": self.size})
    }

    fn from_json(v: &Value) -> Option<Self> {
        let pair = |v: &Value| -> Option<[f64; 2]> {
            let a = v.as_array()?;
            Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
        };
        Some(Self { pos: pair(&v["pos"]), size: pair(&v["size"])? }.clamped())
    }
}

fn finite_or(v: f64, or: f64) -> f64 {
    if v.is_finite() { v } else { or }
}

/// The placement and the window's state.
#[derive(Debug, Default)]
pub struct GameWindow {
    placement: Placement,
    /// Asked for and not yet done by the host.
    want: Option<Placement>,
    /// The window's frame, as last opened, moved or resized.
    rect: Option<Rect>,
    /// A window exists to host the pop-out (`h2-editor` with a window).
    hosted: bool,
    /// The Game window has the OS focus.
    focused: bool,
    /// Bring the Game window to the front (F5, Play) at the next frame.
    raise: bool,
}

impl GameWindow {
    /// Where the picture shows now.
    pub fn placement(&self) -> Placement {
        self.placement
    }

    /// The picture is in the Game window.
    pub fn popped(&self) -> bool {
        self.placement == Placement::Window
    }

    /// What was asked for and not yet done.
    pub fn pending(&self) -> Option<Placement> {
        self.want
    }

    /// A Studio window can host the pop-out.
    pub fn hosted(&self) -> bool {
        self.hosted
    }

    /// Set by `h2-editor` once its window is up.
    pub fn set_hosted(&mut self, hosted: bool) {
        self.hosted = hosted;
    }

    /// Ask for `to`; the host does it at its next frame. Popping out is
    /// refused with no window to host it ([`NO_WINDOW`]). Asking for where
    /// the picture already is cancels a request not yet done.
    pub fn request(&mut self, to: Placement) -> Result<(), &'static str> {
        if to == Placement::Window && !self.hosted {
            return Err(NO_WINDOW);
        }
        self.want = (to != self.placement).then_some(to);
        Ok(())
    }

    /// Pop out when docked, snap back when popped out (the menu item).
    pub fn toggle(&mut self) -> Result<(), &'static str> {
        let now = self.want.unwrap_or(self.placement);
        self.request(match now {
            Placement::Docked => Placement::Window,
            Placement::Window => Placement::Docked,
        })
    }

    /// The host's turn: what to do now, taken once.
    pub fn take_request(&mut self) -> Option<Placement> {
        self.want.take()
    }

    /// The frame to open the window at: the remembered one, else
    /// [`DEFAULT_SIZE`] where the OS puts it.
    pub fn rect(&self) -> Rect {
        self.rect.unwrap_or_default().clamped()
    }

    /// The host opened the Game window.
    pub fn opened(&mut self) {
        self.placement = Placement::Window;
        self.focused = true;
    }

    /// The host could not open it: the picture stays docked.
    pub fn open_failed(&mut self) {
        self.placement = Placement::Docked;
        self.focused = false;
    }

    /// The Game window closed, by Snap back, `game.placement` or its close
    /// button: the picture goes back to the dock, and the window's last
    /// frame is kept for the next pop-out.
    pub fn closed(&mut self, rect: Option<Rect>) {
        if let Some(rect) = rect {
            self.rect = Some(rect.clamped());
        }
        self.placement = Placement::Docked;
        self.want = None;
        self.focused = false;
        self.raise = false;
    }

    /// The Game window moved or resized.
    pub fn moved(&mut self, rect: Rect) {
        self.rect = Some(rect.clamped());
    }

    /// The Game window gained or lost the OS focus.
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused && self.popped();
    }

    /// Whether `surface` feeds the input capture: the one showing the
    /// picture, and the Game window only while it has the focus.
    pub fn feeds(&self, surface: Surface) -> bool {
        match (self.placement, surface) {
            (Placement::Docked, Surface::Panel) => true,
            (Placement::Window, Surface::Window) => self.focused,
            _ => false,
        }
    }

    /// The surface showing the picture: where F5 and Play go.
    pub fn showing(&self) -> Surface {
        match self.placement {
            Placement::Docked => Surface::Panel,
            Placement::Window => Surface::Window,
        }
    }

    /// Bring the Game window to the front at the next frame (F5, Play),
    /// when it is open.
    pub fn raise(&mut self) {
        self.raise = self.popped();
    }

    /// The host's turn: raise the window, taken once.
    pub fn take_raise(&mut self) -> bool {
        std::mem::take(&mut self.raise)
    }

    /// What `session.json` keeps: the placement and the frame.
    pub fn snapshot(&self) -> Value {
        json!({
            "placement": self.placement.name(),
            "rect": self.rect.map(Rect::json),
        })
    }

    /// Restore a [`Self::snapshot`]: the frame, and a pop-out asked for
    /// when Studio closed with the picture in its window (the host opens it
    /// at its first frame).
    pub fn restore(&mut self, v: &Value) {
        if let Some(rect) = Rect::from_json(&v["rect"]) {
            self.rect = Some(rect);
        }
        if v["placement"].as_str().and_then(Placement::parse) == Some(Placement::Window) {
            self.want = Some(Placement::Window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosted() -> GameWindow {
        let mut w = GameWindow::default();
        w.set_hosted(true);
        w
    }

    #[test]
    fn pop_out_then_snap_back() {
        let mut w = hosted();
        assert_eq!(w.placement(), Placement::Docked);
        w.request(Placement::Window).unwrap();
        // Asked, not done: the host has not opened the window yet.
        assert_eq!((w.placement(), w.pending()), (Placement::Docked, Some(Placement::Window)));
        assert_eq!(w.take_request(), Some(Placement::Window));
        assert_eq!(w.take_request(), None, "taken once");
        w.opened();
        assert!(w.popped());
        w.request(Placement::Docked).unwrap();
        assert_eq!(w.take_request(), Some(Placement::Docked));
        let rect = Rect { pos: Some([40.0, 60.0]), size: [800.0, 450.0] };
        w.closed(Some(rect));
        assert_eq!(w.placement(), Placement::Docked);
        assert_eq!(w.rect(), rect, "the next pop-out opens where this one was");
    }

    #[test]
    fn asking_for_where_it_is_cancels_the_request() {
        let mut w = hosted();
        w.request(Placement::Window).unwrap();
        w.request(Placement::Docked).unwrap();
        assert_eq!(w.take_request(), None);
        w.toggle().unwrap();
        assert_eq!(w.pending(), Some(Placement::Window));
        w.toggle().unwrap();
        assert_eq!(w.pending(), None, "a second toggle undoes the first before the host acts");
    }

    #[test]
    fn closing_the_window_snaps_back() {
        let mut w = hosted();
        w.request(Placement::Window).unwrap();
        w.take_request();
        w.opened();
        w.raise();
        // The OS close button: no request, the host reports the close.
        w.closed(Some(Rect { pos: Some([0.0, 0.0]), size: [640.0, 360.0] }));
        assert_eq!(w.placement(), Placement::Docked);
        assert_eq!(w.pending(), None);
        assert!(!w.take_raise(), "nothing left to raise");
        assert!(w.feeds(Surface::Panel));
    }

    #[test]
    fn a_failed_open_stays_docked() {
        let mut w = hosted();
        w.request(Placement::Window).unwrap();
        w.take_request();
        w.open_failed();
        assert_eq!(w.placement(), Placement::Docked);
        assert!(w.feeds(Surface::Panel));
    }

    #[test]
    fn without_a_window_pop_out_is_refused() {
        let mut w = GameWindow::default();
        assert_eq!(w.request(Placement::Window), Err(NO_WINDOW));
        assert_eq!(w.toggle(), Err(NO_WINDOW));
        assert_eq!(w.pending(), None);
        // Snapping back is always allowed (and here does nothing).
        assert_eq!(w.request(Placement::Docked), Ok(()));
        assert_eq!(w.placement(), Placement::Docked);
    }

    #[test]
    fn input_routes_to_the_focused_surface() {
        let mut w = hosted();
        assert!(w.feeds(Surface::Panel) && !w.feeds(Surface::Window));
        assert_eq!(w.showing(), Surface::Panel);
        w.request(Placement::Window).unwrap();
        w.take_request();
        w.opened();
        assert_eq!(w.showing(), Surface::Window);
        assert!(w.feeds(Surface::Window), "a new window has the focus");
        assert!(!w.feeds(Surface::Panel), "the dock no longer shows the picture");
        w.focus(false);
        assert!(!w.feeds(Surface::Window) && !w.feeds(Surface::Panel), "nobody holds the keys");
        w.focus(true);
        assert!(w.feeds(Surface::Window));
        w.closed(None);
        assert!(w.feeds(Surface::Panel) && !w.feeds(Surface::Window));
        w.focus(true);
        assert!(!w.feeds(Surface::Window), "a closed window takes no focus");
    }

    #[test]
    fn raise_only_while_popped_out() {
        let mut w = hosted();
        w.raise();
        assert!(!w.take_raise());
        w.request(Placement::Window).unwrap();
        w.take_request();
        w.opened();
        w.raise();
        assert!(w.take_raise());
        assert!(!w.take_raise(), "taken once");
    }

    #[test]
    fn session_json_restores_the_frame_and_the_pop_out() {
        let mut w = hosted();
        w.request(Placement::Window).unwrap();
        w.take_request();
        w.opened();
        let rect = Rect { pos: Some([100.0, 80.0]), size: [960.0, 540.0] };
        w.moved(rect);
        let saved = w.snapshot();
        assert_eq!(saved["placement"], "window");

        let mut next = GameWindow::default();
        next.restore(&saved);
        assert_eq!(next.rect(), rect);
        assert_eq!(next.placement(), Placement::Docked, "docked until the window opens it");
        assert_eq!(next.pending(), Some(Placement::Window));

        // Docked when saved: the frame comes back, no pop-out.
        let mut docked = hosted();
        docked.closed(Some(rect));
        let mut next = GameWindow::default();
        next.restore(&docked.snapshot());
        assert_eq!((next.rect(), next.pending()), (rect, None));
    }

    #[test]
    fn a_bad_saved_frame_is_clamped_or_ignored() {
        let mut w = GameWindow::default();
        w.restore(&json!({"placement": "sideways", "rect": {"pos": null, "size": [10.0, 5.0]}}));
        assert_eq!(w.rect(), Rect { pos: None, size: MIN_SIZE });
        assert_eq!(w.pending(), None);
        let mut w = GameWindow::default();
        w.restore(&json!({"rect": "nope"}));
        assert_eq!(w.rect(), Rect::default());
        w.restore(&Value::Null);
        assert_eq!(w.rect(), Rect::default());
    }
}
