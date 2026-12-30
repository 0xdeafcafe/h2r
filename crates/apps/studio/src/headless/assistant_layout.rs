//! The assistant's panel is laid out as it is drawn
//! (docs/apps/studio/assistant.md, "The panel"): at the drawing's width, in
//! each state it shows, every part is held to the numbers the drawing has.
//! Those were read out of the drawing itself in a browser, whose panel is 396
//! wide and 776 tall. Down the page they count from the panel's foot, as a
//! conversation stands on the box and the window here is another height. What
//! is shown before anything is said stands in the middle of the room over the
//! box, and counts from there.
//!
//! Nothing here is drawn on a graphics card and nobody is asked anything:
//! the conversations are the tour's.

use super::*;
use crate::api::tour_state::assistant::moments::{Moment, moment};
use crate::app::App;
use crate::app::panes::{ASSISTANT, Place};
use crate::ui::kit::talk::placed;

/// The panel of the drawing.
const DRAWN: [f32; 2] = [396.0, 776.0];
/// How much higher the box stands than in the drawing of the panel: the line
/// of usage under it, less the edge it takes the place of.
const UNDER: f32 = 28.0 - 9.0;
/// The drawing's box holds two lines and this one three: all over the row of
/// Send stands so much higher.
const TALLER: f32 = 22.0;
/// The parts whose place is given as they are, and not as they are drawn.
const FOOT: [&str; 4] = ["composer", "typed", "go", "label"];
/// The middle of the drawing's room over the box, which is 53 to 655.
const MIDDLE: f32 = 354.0;
/// The parts that stand in the middle of that room.
const CENTRED: [&str; 4] = ["his place", "title", "under title", "suggestion"];
/// How far a part may be from where it is drawn, and how much wider or
/// narrower what hugs its words may be: a browser sets the same letters at
/// fractions of a point.
const NEAR: f32 = 1.01;
const HUGS: f32 = 3.0;

/// A part: its name, its corner from the panel's left and top, and its size.
type Part = (&'static str, [f32; 2], [f32; 2]);

struct Laid {
    h: Headless,
    app: App,
    _files: tempfile::TempDir,
    _root: tempfile::TempDir,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Laid {
    fn drop(&mut self) {
        crate::theme::motion::force_reduced(None);
    }
}

impl Laid {
    fn new(at: Moment) -> Self {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let root = tempfile::tempdir().unwrap();
        let mut app = App::default();
        app.no_window = true;
        app.set_data_root(root.path().to_owned());
        let (assistant, files) = moment(&mut app, at, None).unwrap();
        app.assistant = assistant;
        app.frame.assistant.out = true;
        crate::theme::motion::force_reduced(Some(true));
        let h = Headless::blind([1440.0, 900.0]).unwrap();
        let mut it = Self { h, app, _files: files, _root: root, _turn: turn };
        it.settle();
        it
    }

    /// Until it stands. The pictures of a change are read on a thread.
    fn settle(&mut self) {
        for _ in 0..30 {
            self.h.frames(&mut self.app, 1).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// The panel in its window.
    fn panel(&self) -> [f32; 4] {
        self.h.scene.windows.iter().find(|w| w.name.contains("##pane-assistant")).expect("the panel is out").rect
    }

    /// The parts of one frame, from the corner of a panel as tall as the
    /// drawing's that ends where this one does, or for what is [`CENTRED`] has
    /// its middle where this one has.
    fn parts(&mut self) -> Vec<Part> {
        placed::take();
        self.h.frames(&mut self.app, 1).unwrap();
        let [left, _, _, foot] = self.panel();
        let first = self.h.scene.windows.iter().find(|w| w.name.contains("##assistant-first")).map(|w| w.rect);
        placed::take()
            .into_iter()
            .map(|(name, at, size)| {
                let down = match first {
                    Some([_, top, _, end]) if CENTRED.contains(&name) => MIDDLE - (top + end) * 0.5,
                    _ if FOOT.contains(&name) => DRAWN[1] + UNDER - foot,
                    _ => DRAWN[1] + UNDER + TALLER - foot,
                };
                (name, [at[0] - left, at[1] + down], size)
            })
            .collect()
    }
}

/// The parts called `name` against those of the drawing, in order.
fn hold(at: Moment, laid: &[Part], name: &str, drawn: &[[f32; 4]], hugs: bool, wrong: &mut Vec<String>) {
    let mine: Vec<[f32; 4]> = laid.iter().filter(|p| p.0 == name).map(|(_, [x, y], [w, h])| [*x, *y, *w, *h]).collect();
    if mine.len() != drawn.len() {
        wrong.push(format!("{at:?}: {} of \"{name}\", drawn {}: {mine:?}", mine.len(), drawn.len()));
        return;
    }
    for (n, (is, as_drawn)) in mine.iter().zip(drawn).enumerate() {
        let by = if hugs { [HUGS, NEAR, HUGS, NEAR] } else { [NEAR; 4] };
        if (0..4).any(|i| (is[i] - as_drawn[i]).abs() > by[i]) {
            wrong.push(format!("{at:?}: \"{name}\" {n} is {is:?}, drawn {as_drawn:?}"));
        }
    }
}

/// What is the same in every state: the box, its labels, and Send or Stop.
const BOX: [f32; 4] = [9.0, 641.0, 378.0, 126.0];
const TYPED: [f32; 4] = [10.0, 668.0, 376.0, 66.0];
const GO: [f32; 4] = [354.0, 738.0, 28.0, 24.0];
const LABELS: [[f32; 4]; 2] = [[16.0, 648.0, 92.5, 20.0], [112.5, 648.0, 81.1, 20.0]];

/// The other parts of each state, and whether each hugs its words.
fn drawn(at: Moment) -> Vec<(&'static str, bool, Vec<[f32; 4]>)> {
    let line = |y: f32| [13.0, y, 370.0, 24.0];
    match at {
        Moment::Working => vec![
            ("message", true, vec![[172.7, 430.0, 210.3, 34.0], [83.0, 543.0, 300.0, 52.0]]),
            ("folded", false, vec![line(476.0)]),
            ("work", false, vec![[13.0, 607.0, 370.0, 28.0]]),
            ("bars", false, vec![[37.0, 635.0, 346.0, 8.0]]),
            ("change", false, vec![]),
            ("card", false, vec![]),
        ],
        Moment::Answered => vec![
            ("message", true, vec![[172.7, 70.0, 210.3, 34.0], [83.0, 183.0, 300.0, 52.0]]),
            ("folded", false, vec![line(116.0), line(247.0)]),
            ("change", false, vec![[13.0, 329.0, 370.0, 314.0]]),
            ("head", false, vec![[13.0, 331.0, 370.0, 32.0]]),
            ("pair", false, vec![[13.0, 363.0, 370.0, 236.0]]),
            ("foot", false, vec![[13.0, 599.0, 370.0, 44.0]]),
            ("work", false, vec![]),
        ],
        Moment::Opened => vec![
            ("message", true, vec![[83.0, 105.0, 300.0, 52.0], [218.6, 507.0, 164.4, 34.0]]),
            ("folded", false, vec![line(169.0), line(467.0)]),
            ("step", false, [195.0, 219.0, 309.0, 333.0, 357.0, 381.0].map(line).to_vec()),
            ("raw", false, vec![[37.0, 243.0, 346.0, 60.0]]),
            ("card", false, vec![[13.0, 553.0, 370.0, 90.0]]),
        ],
        // The drawing has it with the steps open. Shut, the foot is the same,
        // and the first line stands over the answer's two lines and its card.
        Moment::Asking => vec![
            ("folded", false, vec![line(385.0), line(467.0)]),
            ("step", false, vec![]),
            ("card", false, vec![[13.0, 553.0, 370.0, 90.0]]),
        ],
        // It is not in the drawing: only what every state has.
        Moment::Failed => vec![("work", false, vec![]), ("change", false, vec![])],
        Moment::Empty => vec![
            ("his place", false, vec![[146.0, 206.0, 104.0, 104.0]]),
            ("title", false, vec![[41.0, 324.0, 314.0, 26.0]]),
            ("under title", false, vec![[41.0, 354.0, 314.0, 16.0]]),
            ("suggestion", false, [392.0, 430.0, 468.0].map(|y| [41.0, y, 314.0, 34.0]).to_vec()),
            ("message", false, vec![]),
        ],
    }
}

#[test]
fn the_panel_is_laid_out_as_it_is_drawn() {
    let mut wrong = Vec::new();
    for at in Moment::ALL {
        let mut it = Laid::new(at);
        let [left, _, right, _] = it.panel();
        assert_eq!(right - left, DRAWN[0], "the panel is as wide as the drawing's");
        let laid = it.parts();
        hold(at, &laid, "composer", &[BOX], false, &mut wrong);
        hold(at, &laid, "typed", &[TYPED], false, &mut wrong);
        hold(at, &laid, "go", &[GO], false, &mut wrong);
        hold(at, &laid, "label", &LABELS, true, &mut wrong);
        for (name, hugs, parts) in drawn(at) {
            hold(at, &laid, name, &parts, hugs, &mut wrong);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Narrower and wider than it is drawn every part keeps to the panel, and no
/// two of a conversation lie over each other.
#[test]
fn the_panel_keeps_its_parts_at_every_width() {
    const STACKED: [&str; 7] = ["message", "folded", "work", "change", "card", "title", "suggestion"];
    for at in Moment::ALL {
        let mut it = Laid::new(at);
        for wide in [280.0, 600.0] {
            let page = it.app.frame.panes.screen;
            it.app.frame.panes.size_pane(page, ASSISTANT, Place::Right, Some(wide));
            it.settle();
            let [left, _, right, _] = it.panel();
            let room = right - left;
            assert!((room - wide).abs() < NEAR, "{at:?}: the panel is {room} wide, asked for {wide}");
            let laid = it.parts();
            for (name, at_, size) in &laid {
                assert!(at_[0] >= 0.0 && at_[0] + size[0] <= room + 0.1, "{at:?} at {wide}: \"{name}\" is {at_:?} {size:?}");
            }
            let mut foot = f32::MIN;
            for (name, at_, size) in laid.iter().filter(|p| STACKED.contains(&p.0)) {
                // A step that is open is under its line, and is no part here.
                assert!(at_[1] >= foot - 0.1, "{at:?} at {wide}: \"{name}\" at {at_:?} is over what ends at {foot}");
                foot = at_[1] + size[1];
            }
        }
    }
}

/// However tall the window is, a conversation at rest stands where it stood
/// the frame before: also where it only just fits, or only just does not.
#[test]
fn a_conversation_stands_still_at_every_height() {
    for at in [Moment::Answered, Moment::Opened] {
        let mut it = Laid::new(at);
        for tall in (880..=928).step_by(4) {
            it.h.resize([1440.0, tall as f32]);
            it.h.frames(&mut it.app, 6).unwrap();
            let (one, two) = (it.parts(), it.parts());
            assert_eq!(one, two, "{at:?} in a window {tall} tall");
        }
    }
}

/// At rest it asks for no frame, whatever it shows.
#[test]
fn a_panel_at_rest_asks_for_no_frame() {
    for at in [Moment::Answered, Moment::Opened, Moment::Asking, Moment::Failed, Moment::Empty] {
        let mut it = Laid::new(at);
        crate::theme::motion::force_reduced(Some(false));
        it.h.frames(&mut it.app, 400).unwrap();
        assert_ne!(it.h.studio.busy(), Some("assistant"), "{at:?} still asks for frames");
    }
}
