//! The assistant's panel is laid out as it is drawn
//! (docs/apps/studio/assistant.md, "The panel"): at the drawing's width, in
//! each state it shows, every part is held to the numbers the drawing has.
//! Those were read out of the drawing itself in a browser, whose panel is 396
//! wide and 600 tall. The window here is another height, so a conversation,
//! which begins at the top, counts from the top of its room, and the box from
//! the panel's foot. What is shown before anything is said stands in the
//! middle of the room over the box, and counts from there.
//!
//! Nothing here is drawn on a graphics card and nobody is asked anything:
//! the conversations are the tour's.

use super::*;
use crate::api::tour_state::assistant::moments::{Moment, moment};
use crate::app::App;
use crate::app::panes::{ASSISTANT, Place};
use crate::ui::kit::talk::placed;

/// The panel of the drawing, without the line round it at the foot.
const DRAWN: [f32; 2] = [396.0, 599.0];
/// Where the rooms over the box begin in the drawing: the conversation, the
/// list under its search, and who can answer.
const ROOMS: [(&str, f32); 3] = [("##assistant-said", 53.0), ("##assistant-list", 93.0), ("##assistant-nobody", 53.0)];
/// The parts that stand at the foot, whatever is over them.
const FOOT: [&str; 7] = ["composer", "typed", "go", "label", "picture", "waits", "newest"];
/// The middle of the drawing's room over the box, which is 53 to 439.
const MIDDLE: f32 = 246.0;
/// A number the drawing does not have, as something else is over the part.
const ANY: f32 = f32::NAN;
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

    /// The parts of one frame, each where it would be in the drawing's panel.
    fn parts(&mut self) -> Vec<Part> {
        placed::take();
        self.h.frames(&mut self.app, 1).unwrap();
        let [left, _, _, foot] = self.panel();
        let window = |name: &str| self.h.scene.windows.iter().find(|w| w.name.contains(name)).map(|w| w.rect);
        let room = match window("##assistant-first") {
            Some([_, top, _, end]) => MIDDLE - (top + end) * 0.5,
            None => ROOMS.iter().find_map(|&(name, drawn)| Some(drawn - window(name)?[1])).unwrap_or_default(),
        };
        placed::take()
            .into_iter()
            .map(|(name, at, size)| {
                let down = if FOOT.contains(&name) { DRAWN[1] - foot } else { room };
                (name, [at[0] - left, at[1] + down], size)
            })
            .collect()
    }
}

/// The parts called `name` against those of the drawing, in order. [`ANY`]
/// is far from nothing.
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

/// What is the same in nearly every state: the box, its labels, and Send or
/// Stop.
const BOX: [f32; 4] = [9.0, 447.0, 378.0, 124.0];
const TYPED: [f32; 4] = [10.0, 474.0, 376.0, 64.0];
const GO: [f32; 4] = [354.0, 542.0, 28.0, 24.0];
const LABELS: [[f32; 4]; 2] = [[16.0, 454.0, 94.2, 20.0], [114.2, 454.0, 77.3, 20.0]];

/// The other parts of each state, and whether each hugs its words.
fn drawn(at: Moment) -> Vec<(&'static str, bool, Vec<[f32; 4]>)> {
    let line = |y: f32| [15.0, y, 366.0, 22.0];
    let card = |y: f32, tall: f32| ("card", false, vec![[15.0, y, 366.0, tall]]);
    let asked = || ("message", true, vec![[71.0, 67.0, 310.0, 52.0]]);
    let none = |name: &'static str| (name, false, vec![]);
    match at {
        Moment::Empty => vec![
            ("his place", false, vec![[145.0, 103.0, 106.0, 106.0]]),
            ("title", false, vec![[41.0, 219.0, 314.0, 26.0]]),
            ("under title", false, vec![[41.0, 249.0, 314.0, 16.0]]),
            ("suggestion", false, [278.5, 316.5, 354.5].map(|y| [41.0, y, 314.0, 34.0]).to_vec()),
            none("message"),
        ],
        Moment::Writing => vec![none("title"), none("suggestion"), none("message")],
        // From one side of the panel to the other, where the drawing has a
        // line round it.
        Moment::Conversations => vec![
            ("chat", false, [113.0, 157.0, 201.0, 273.0, 317.0].map(|y| [0.0, y, 396.0, 44.0]).to_vec()),
            ("dot", false, [122.5, 210.5].map(|y| [13.0, y, 7.0, 7.0]).to_vec()),
        ],
        Moment::Starting => vec![asked(), ("work", false, vec![line(131.0)]), none("live"), none("act")],
        Moment::Working => vec![
            asked(),
            ("work", false, vec![line(131.0)]),
            ("live", false, [159.0, 179.0, 199.0].map(|y| [39.0, y, 342.0, 20.0]).to_vec()),
            ("waits", false, vec![[9.0, 417.0, 378.0, 26.0]]),
            none("change"),
            none("card"),
        ],
        Moment::Answering => vec![asked(), ("folded", false, vec![line(131.0)]), none("act"), none("live")],
        // All of it is taller than the drawing's room, where a browser pressed
        // the lines closer. Here each has the height it has in the others.
        Moment::Answered => vec![
            asked(),
            ("folded", false, vec![line(131.0)]),
            ("change", false, vec![[15.0, 215.0, 366.0, 210.0]]),
            none("head"),
            ("pair", false, vec![[15.0, 217.0, 366.0, 168.0]]),
            ("foot", false, vec![[15.0, 385.0, 366.0, 40.0]]),
            ("act", true, vec![[9.0, 431.0, 57.3, 22.0], [68.3, 431.0, 81.1, 22.0], [151.4, 431.0, 82.6, 22.0]]),
            none("work"),
        ],
        Moment::Further => vec![("newest", true, vec![[137.5, 407.0, 121.0, 24.0]])],
        Moment::Asking => vec![("message", true, vec![[217.0, 67.0, 164.0, 34.0]]), card(113.0, 92.0), none("work")],
        Moment::Question => vec![
            ("message", true, vec![[180.0, 67.0, 201.0, 34.0]]),
            ("folded", false, vec![line(113.0)]),
            card(147.0, 182.0),
            ("choice", false, [183.0, 221.0, 259.0].map(|y| [27.0, y, 342.0, 30.0]).to_vec()),
        ],
        // The drawing has no card of the change over this one.
        Moment::Stopped => vec![asked(), ("folded", false, vec![line(131.0)]), card(ANY, 68.0)],
        Moment::Lost => vec![asked(), ("folded", false, vec![line(131.0)]), card(165.0, 92.0)],
        Moment::UsedUp | Moment::SignedOut => vec![asked(), card(131.0, 92.0)],
        Moment::Nobody => vec![
            ("title", false, vec![[15.0, 97.0, 366.0, 26.0]]),
            ("who", false, [127.0, 179.0, 231.0, 283.0].map(|y| [15.0, y, 366.0, 48.0]).to_vec()),
            none("suggestion"),
        ],
        // These two are not in the drawing: what they share with the others.
        Moment::Opened => vec![
            // Scrolled a little way down its two messages.
            ("message", true, vec![[71.0, ANY, 310.0, 52.0], [217.0, ANY, 164.0, 34.0]]),
            card(ANY, 92.0),
        ],
        Moment::Failed => vec![none("work"), none("change"), card(ANY, 68.0)],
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
        match at {
            // With nobody to answer there is nothing to type in.
            Moment::Nobody => ["composer", "typed", "go", "label"].into_iter().for_each(|name| hold(at, &laid, name, &[], false, &mut wrong)),
            Moment::Writing => {
                hold(at, &laid, "composer", &[[9.0, 419.0, 378.0, 152.0]], false, &mut wrong);
                hold(at, &laid, "typed", &[TYPED], false, &mut wrong);
                hold(at, &laid, "go", &[GO], false, &mut wrong);
                hold(at, &laid, "picture", &[[16.0, 426.0, 72.0, 48.0]], false, &mut wrong);
                hold(at, &laid, "label", &[[92.0, 426.0, 94.2, 20.0], [190.2, 426.0, 77.3, 20.0]], true, &mut wrong);
            }
            _ => {
                hold(at, &laid, "composer", &[BOX], false, &mut wrong);
                hold(at, &laid, "typed", &[TYPED], false, &mut wrong);
                hold(at, &laid, "go", &[GO], false, &mut wrong);
                hold(at, &laid, "label", &LABELS, true, &mut wrong);
            }
        }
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
    const STACKED: [&str; 10] = ["message", "folded", "work", "live", "change", "card", "title", "suggestion", "chat", "who"];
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
    // The list has one at work, whose ring turns.
    let works = [Moment::Starting, Moment::Working, Moment::Answering, Moment::Conversations];
    for at in Moment::ALL.into_iter().filter(|at| !works.contains(at)) {
        let mut it = Laid::new(at);
        crate::theme::motion::force_reduced(Some(false));
        let mut quiet = 0;
        for _ in 0..400 {
            it.h.frames(&mut it.app, 1).unwrap();
            quiet = if it.h.studio.busy() == Some("assistant") { 0 } else { quiet + 1 };
            if quiet == 30 {
                break;
            }
        }
        assert_eq!(quiet, 30, "{at:?} still asks for frames");
    }
}
