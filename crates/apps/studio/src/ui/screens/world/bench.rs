//! One tool of the World on a screen of its own, for the tests of the
//! tools: its bar, its panes and its line, with no picture.

use super::hand::Hand;
use crate::app::App;
use crate::app::shell::Page;
use crate::headless::Headless;
use crate::script::Step;
use crate::ui::shell::{Bars, Cx, Pane, Screen, Status};

struct Bench {
    hand: Box<dyn Hand>,
    taken: bool,
}

impl Screen for Bench {
    fn id(&self) -> &'static str {
        "world"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::World
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        if !std::mem::replace(&mut self.taken, true) {
            self.hand.taken(cx);
        }
        self.hand.frame(cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        self.hand.panes(app)
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.hand.pane(id, cx);
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.hand.options(cx);
    }

    fn status(&self, app: &App) -> Status {
        self.hand.status(app)
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.hand.pressed(id, cx);
    }
}

/// `app`'s window with `hand` in hand. Hold `headless::ONE_CONTEXT`.
pub(super) fn window(app: &mut App, hand: impl Hand + 'static) -> Headless {
    app.take_world_tool(hand.tool()).unwrap();
    let mut h = Headless::new([1600.0, 1000.0], 1.0).unwrap();
    h.studio.shell.add(Box::new(Bench { hand: Box::new(hand), taken: false }));
    h.step(app, &Step::Wait(4)).unwrap();
    h
}
