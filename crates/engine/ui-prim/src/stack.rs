//! The native screen stack: the screens of ours on the native renderer,
//! bottom first, each a primitive doc with the values and behaviour a
//! feature gives it. The stack draws them bottom to top into one overlay
//! and ticks the top one; a press or a tick leaves a screen only as a
//! [`Transition`] (docs/extensions/game/adding-ui.md, "Decisions", row 3).

use frame_scene::Overlay;

use crate::doc::Primitive;
use crate::layout::{Bounds, Values};
use crate::lower::Host;

/// What a screen's tick asks of the stack.
pub enum Transition {
    Stay,
    /// Close this screen.
    Close,
    /// Open `screen` over this one.
    Open(Box<dyn Screen>),
    /// Close this screen and open `screen` in its place.
    Replace(Box<dyn Screen>),
}

/// One screen: its doc (the package's), its values this tick and its
/// behaviour (Rust, a feature's).
pub trait Screen {
    fn doc(&self) -> &Primitive;
    fn values(&self) -> &dyn Values;
    fn tick(&mut self) -> Transition {
        Transition::Stay
    }
}

#[derive(Default)]
pub struct Stack {
    screens: Vec<Box<dyn Screen>>,
}

impl Stack {
    pub fn new() -> Stack {
        Stack::default()
    }

    pub fn push(&mut self, screen: Box<dyn Screen>) {
        self.screens.push(screen);
    }

    pub fn pop(&mut self) -> Option<Box<dyn Screen>> {
        self.screens.pop()
    }

    pub fn len(&self) -> usize {
        self.screens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.screens.is_empty()
    }

    /// The docs' ids, bottom first.
    pub fn ids(&self) -> Vec<&str> {
        self.screens.iter().map(|s| s.doc().id.as_str()).collect()
    }

    /// Whether a screen of doc `id` is open.
    pub fn holds(&self, id: &str) -> bool {
        self.screens.iter().any(|s| s.doc().id == id)
    }

    /// Ticks the top screen and applies its transition.
    pub fn tick(&mut self) {
        let Some(top) = self.screens.last_mut() else {
            return;
        };
        match top.tick() {
            Transition::Stay => {}
            Transition::Close => {
                self.screens.pop();
            }
            Transition::Open(s) => self.screens.push(s),
            Transition::Replace(s) => {
                self.screens.pop();
                self.screens.push(s);
            }
        }
    }

    /// Every screen, bottom to top, laid out in `view` and lowered into
    /// one list over a target `size`. A screen that does not lay out is a
    /// gap and draws nothing; the others still draw.
    pub fn draw(&self, size: [u32; 2], view: Bounds, host: &mut dyn Host) -> Result<Overlay, frame_scene::OverlayError> {
        let mut list = Overlay::new(size);
        for s in &self.screens {
            crate::draw_into(s.doc(), view, s.values(), host, &mut list)?;
        }
        Ok(list)
    }
}
