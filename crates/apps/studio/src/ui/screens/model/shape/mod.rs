//! The Shape bench (docs/apps/studio/design/model.md, "Shape"): one part's
//! points, edges and faces, worked on where they are in the picture
//! ([`hand`]) and by operations with their numbers ([`ops`], [`side`]).
//!
//! It works on the mesh that is in edit mode: every edit is the `MeshOp`s
//! the level's own mesh tools and the agent API apply
//! (`ModelAction::Apply`), each a step of the map's Undo.

mod hand;
mod ops;
mod side;

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{EdgeId, Mesh, MeshOp, SelectMode};
use geometry_edit::{Check, Target, TargetKind};
use map::TagId;

use self::ops::{Numbers, Op, Seed, Slot};
use super::parts::{Draft, thousands};
use super::{Desk, Facts};
use crate::app::art_reads::is_reading;
use crate::app::frame;
use crate::app::mesh_tool::{self, Dispatch, ToolKey, ToolParams};
use crate::app::model_view::{SetupEdit, ShapeTool as Hand};
use crate::app::model_view::shape::{Copies, copy_of};
use crate::app::modeling::{self, ModelAction};
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cell, Cx};

pub(super) use self::hand::{ARM, Eye};

impl Hand {
    fn brushes(self) -> bool {
        matches!(self, Self::Raise | Self::Flatten | Self::Smooth)
    }
}

/// What a turn or a size goes about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum About {
    #[default]
    Middle,
    Lowest,
    Model,
}

const ABOUT: [(&str, &str); 3] = [
    ("Middle", "The middle of what is picked"),
    ("Its foot", "The middle of what is picked, at its lowest"),
    ("The model", "Where the model stands: nought"),
];
const OPTION_W: f32 = size::MODEL_OPTION;

/// The part in hand this frame.
struct Now {
    target: Target,
    mesh: Arc<Mesh>,
    part: String,
    version: String,
    /// What draws it, nearest first, and which of them is in hand.
    sections: Vec<usize>,
    copy: usize,
}

/// Why there is nothing in hand.
struct Not {
    icon: Icon,
    words: &'static str,
    hint: String,
}

fn not(icon: Icon, words: &'static str, hint: &str) -> Not {
    Not { icon, words, hint: hint.to_owned() }
}

/// What the mesh editor says of an edited part, and the edit it said it of.
type Checked = ((Target, u64), Option<Check>);

pub(super) struct Shape {
    hand: Hand,
    about: About,
    /// Goes in steps, and does the other side of the model along.
    steps: bool,
    both: bool,
    /// How wide a brush is and how much it does, 0 to 1.
    wide: f32,
    strong: f32,
    numbers: Numbers,
    /// The operation whose numbers are shown, and what the last one was
    /// done to.
    op: Op,
    did: Option<(Op, Seed)>,
    drag: Option<hand::Drag>,
    /// The edge under the pointer.
    near: Option<EdgeId>,
    measured: Vec<Vec3>,
    /// Which copy, by distance, and of which part.
    copy: usize,
    copy_of: Option<(String, String)>,
    now: Option<Result<Rc<Now>, Rc<Not>>>,
    copies: Option<((u64, TagId), Rc<Vec<Copies>>)>,
    /// Which sections are in the level's own file.
    local: Option<((u64, TagId), BTreeMap<u32, bool>)>,
    checked: Option<Checked>,
    /// For a model made of a file, why its shape can't go back in that.
    own: Option<((u64, TagId), Option<Result<(), String>>)>,
    /// The part the numbers were last fitted to, and the one asked for.
    fitted: Option<Target>,
    asked: Option<Target>,
    /// Why the last thing asked was not done.
    why: Option<String>,
    side: side::State,
    /// The material whose picture the Wrap bench is opened on, once.
    pub(super) opens: Option<u16>,
    draft: Draft,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            hand: Hand::Select,
            about: About::Middle,
            steps: false,
            both: false,
            wide: 0.1,
            strong: 0.5,
            numbers: Numbers::for_size(1.0),
            op: Op::Pull,
            did: None,
            drag: None,
            near: None,
            measured: Vec::new(),
            copy: 0,
            copy_of: None,
            now: None,
            copies: None,
            local: None,
            checked: None,
            own: None,
            fitted: None,
            asked: None,
            why: None,
            side: side::State::default(),
            opens: None,
            draft: Draft::default(),
        }
    }
}

/// `ops` on `target`, one step of Undo.
fn step(cx: &mut Cx<'_, '_>, target: Target, ops: Vec<MeshOp>) {
    if !ops.is_empty() {
        cx.actions.extend(modeling::step(target, ops).map(Action::Model));
    }
}

/// How many of the kind that is picked there are, and are picked.
fn picked(mesh: &Mesh) -> (usize, usize, &'static str, &'static str) {
    let s = mesh.stats();
    match mesh.selection().mode() {
        SelectMode::Vert => (s.selected_verts, s.verts, "point", "points"),
        SelectMode::Edge => (s.selected_edges, s.edges, "edge", "edges"),
        SelectMode::Face => (s.selected_faces, s.faces, "face", "faces"),
    }
}

/// What the parts are called in Seen from.
fn seen_words(copy: usize, of: usize) -> String {
    match copy {
        0 => "Near".to_owned(),
        n if n + 1 == of => "Farthest".to_owned(),
        n => format!("Further, {n}"),
    }
}

impl Shape {
    /// What is in hand this frame: the version of the part the picture
    /// shows, from the distance asked for. It is put in edit mode.
    pub(super) fn look(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        if let Some(tool) = cx.app.model_view.state.shape_tool_request.take() {
            self.take(tool);
        }
        let now = self.find(cx, f, desk).map(Rc::new).map_err(Rc::new);
        if now.is_err() {
            self.drag = None;
            self.near = None;
        }
        self.now = Some(now);
    }

    /// The bench is not shown.
    pub(super) fn leave(&mut self, app: &mut App) {
        self.now = None;
        self.drag = None;
        app.model_view.state.far = None;
    }

    fn find(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) -> Result<Now, Not> {
        if cx.app.browsing().is_some() || !cx.app.session.is_open() {
            cx.app.model_view.state.far = None;
            return Err(not(Icon::Mesh, "Open a level that has it", "Its shape is changed in a level that is open to edit"));
        }
        let mode = f.setup.target.mode;
        let copies = self.copies(cx.app, mode).map_err(|why| not(Icon::Warning, "Its parts could not be read", &why))?;
        if let Some(t) = cx.app.shape_asked(mode)
            && let Some((c, copy)) = copy_of(&copies, t.index as usize)
        {
            desk.pick(Some(c.part.clone()));
            (self.copy, self.copy_of) = (copy, Some((c.part.clone(), c.version.clone())));
            // What is shown changes with the next frame.
            if f.setup.regions.iter().any(|r| r.name == c.part && r.picked.as_deref() != Some(&c.version)) {
                desk.edit(cx.app, f, SetupEdit::Pick { region: c.part.clone(), permutation: Some(c.version.clone()) });
                return Err(not(Icon::Mesh, "One moment", "The part is being shown"));
            }
        }
        if desk.part.as_ref().is_none_or(|p| !f.setup.regions.iter().any(|r| r.name == *p)) {
            // The part edit mode is on, while the picture shows it: the bench
            // comes back to what was in hand.
            let on = cx.app.modeling.session.active.filter(|t| t.kind == TargetKind::ModeSection && t.tag == mode);
            let on = on.and_then(|t| copy_of(&copies, t.index as usize));
            let on = on.filter(|(c, _)| f.setup.regions.iter().any(|r| r.name == c.part && r.picked.as_deref() == Some(&c.version)));
            if let Some((c, copy)) = &on {
                (self.copy, self.copy_of) = (*copy, Some((c.part.clone(), c.version.clone())));
            }
            let shown = || f.setup.regions.iter().find(|r| r.picked.is_some()).map(|r| r.name.clone());
            let first = on.map(|(c, _)| c.part.clone()).or_else(shown);
            desk.part = Some(first.ok_or_else(|| not(Icon::Show, "Nothing of it is shown", "Show a part at the left to work on its shape"))?);
        }
        let part = desk.part.clone().unwrap_or_default();
        let version = f.setup.regions.iter().find(|r| r.name == part).and_then(|r| r.picked.clone());
        let version = version.ok_or_else(|| not(Icon::Show, "The part is hidden", "Show it, or pick a version of it, to work on its shape"))?;
        let sections = copies.iter().find(|c| c.part == part && c.version == version).map(|c| c.sections.clone()).unwrap_or_default();
        let key = (part.clone(), version.clone());
        if self.copy_of.as_ref() != Some(&key) {
            (self.copy, self.copy_of) = (0, Some(key));
        }
        self.copy = self.copy.min(sections.len().saturating_sub(1));
        let Some(&section) = sections.get(self.copy) else {
            cx.app.model_view.state.far = None;
            return Err(not(Icon::Mesh, "This version has no shape", "It draws nothing. Pick another version of the part"));
        };
        cx.app.model_view.state.far = (self.copy > 0).then(|| (sections[0], section));
        let target = Target::new(TargetKind::ModeSection, mode, section as u32);
        if cx.app.modeling.session.active == Some(target) {
            self.asked = None;
        } else if self.asked != Some(target) {
            self.asked = Some(target);
            cx.actions.push(Action::Model(ModelAction::Open(target)));
        }
        let holds = self.drag.is_some();
        cx.app.shape_in_hand(target, holds);
        let Some(mesh) = cx.app.modeling.session.mesh(target).cloned() else {
            return Err(not(Icon::Mesh, "The part is being read", "If it can't be, the line at the foot of the window says why"));
        };
        if self.fitted != Some(target) {
            self.fitted = Some(target);
            let long = whole(&mesh).map_or(1.0, |(lo, hi)| math::length(math::sub(hi, lo)));
            self.numbers = Numbers::for_size(long);
            self.wide = long * 0.08;
            (self.did, self.drag, self.why) = (None, None, None);
            self.measured.clear();
        }
        Ok(Now { target, mesh, part, version, sections, copy: self.copy })
    }

    fn copies(&mut self, app: &App, mode: TagId) -> Result<Rc<Vec<Copies>>, String> {
        let key = (app.shown_tags().rev(), mode);
        if let Some((at, copies)) = &self.copies
            && *at == key
        {
            return Ok(copies.clone());
        }
        let copies = Rc::new(app.model_copies(mode)?);
        self.copies = Some((key, copies.clone()));
        Ok(copies)
    }

    /// Whether `t` is in the level's own file, so an edit of it can be saved.
    fn is_local(&mut self, app: &mut App, t: Target) -> bool {
        let key = (app.session.world_rev(), t.tag);
        if self.local.as_ref().is_none_or(|(at, _)| *at != key) {
            let list = match app.modeling_targets(Some(t.tag)) {
                Err(why) if is_reading(&why) => return true,
                list => list.unwrap_or_default(),
            };
            self.local = Some((key, list.iter().map(|i| (i.target.index, i.local)).collect()));
        }
        // One that was not listed is not called shared.
        self.local.as_ref().and_then(|(_, all)| all.get(&t.index)).copied().unwrap_or(true)
    }

    /// What a save makes of the part, worked out once an edit.
    fn check(&mut self, app: &App, t: Target) -> Option<&Check> {
        let key = (t, app.modeling.session.rev());
        if self.checked.as_ref().is_none_or(|(at, _)| *at != key) {
            self.checked = Some((key, app.modeling.session.check(Some(t)).into_iter().next()));
        }
        self.checked.as_ref()?.1.as_ref()
    }

    /// Whether the model is made of a file, which a save writes again, or
    /// why it can't be ([`App::own_file`]).
    fn own(&mut self, app: &App, t: Target) -> Option<&Result<(), String>> {
        let key = (app.session.world_rev(), t.tag);
        if self.own.as_ref().is_none_or(|(at, _)| *at != key) {
            self.own = Some((key, app.own_file(t.tag)));
        }
        self.own.as_ref()?.1.as_ref()
    }

    fn now(&self) -> Option<Rc<Now>> {
        self.now.as_ref()?.as_ref().ok().cloned()
    }

    /// Why nothing is in hand.
    fn not(&self) -> Option<Rc<Not>> {
        self.now.as_ref()?.as_ref().err().cloned()
    }

    /// A drag has the pointer and the keys.
    pub(super) fn has_keys(&self) -> bool {
        self.drag.is_some()
    }

    /// The picture waits: what changes in it now changes again in the next
    /// frame.
    pub(super) fn holds(&self) -> bool {
        self.side.placing() || self.drag.as_ref().is_some_and(hand::Drag::edits)
    }

    /// The operation that was done last can be done again with other
    /// numbers: nothing else has changed since.
    fn again(&self, app: &App, t: Target) -> Option<(Op, Seed)> {
        let last = app.modeling.tool.last.as_ref()?;
        self.did.filter(|_| last.target == t && last.rev == app.modeling.session.rev())
    }

    /// Does `op` to what is picked. Whether it could be.
    fn run(&mut self, cx: &mut Cx<'_, '_>, now: &Now, op: Op) -> bool {
        self.op = op;
        self.why = op.off(&now.mesh, self.near).map(str::to_owned);
        if self.why.is_some() {
            return false;
        }
        let seed = Seed::of(&now.mesh, self.near);
        step(cx, now.target, op.build(&self.numbers, &seed));
        self.did = Some((op, seed));
        true
    }

    /// A number of the operation shown is `v`: what it was done to last gets
    /// it, else what it is done to next.
    fn number(&mut self, cx: &mut Cx<'_, '_>, t: Target, op: Op, slot: Slot, v: f32) {
        self.numbers.set(slot, v);
        if let Some((done, seed)) = self.again(cx.app, t)
            && done == op
        {
            cx.actions.push(Action::Model(ModelAction::RedoLast { ops: op.build(&self.numbers, &seed) }));
        }
    }

    /// Something with no numbers of its own, as its key does it.
    fn plain(&mut self, cx: &mut Cx<'_, '_>, now: &Now, key: ToolKey) {
        match mesh_tool::key_ops(key, &ToolParams::default(), &now.mesh, self.near) {
            Ok(Dispatch::Ops(ops)) => {
                self.why = None;
                step(cx, now.target, ops);
            }
            Ok(Dispatch::Gizmo(_)) => {}
            Err(why) => self.why = Some(why),
        }
    }

    // ---- The bars ----

    /// The option bar, after the benches.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let off = self.not().map(|n| n.words);
        if self.hand.brushes() {
            bar::word(ui, "Size");
            let tip = Tip::new("Size", "How far the brush reaches from its middle");
            let long = (self.wide * 0.01).max(0.0005);
            bar::centred(ui, size::FIELD, || Number::new("shape-brush-size", tip, size::VALUE_ROW_INLINE).step(long, 3).ends([0.001, 100.0]).off(off).show(ui, &mut self.wide));
            bar::gap(ui);
            bar::word(ui, "Strength");
            let mut share = self.strong * 100.0;
            let tip = Tip::new("Strength", "How much a stroke does");
            if bar::centred(ui, size::FIELD, || Number::new("shape-brush-strength", tip, size::VALUE_ROW_INLINE).step(0.5, 0).unit("%").ends([1.0, 100.0]).off(off).show(ui, &mut share)) {
                self.strong = share / 100.0;
            }
        } else {
            bar::word(ui, "Turn about");
            let tip = Tip::new("Turn about", "What stays where it is while the rest is turned or sized");
            let words = ABOUT.map(|a| a.0);
            if let Some(n) = Combo::new("shape-about", tip, words[self.about as usize], OPTION_W).bar().off(off).choose(ui, &words, self.about as usize) {
                self.about = [About::Middle, About::Lowest, About::Model][n];
            }
        }
        bar::next(ui);
        let does = "Moves go by a hundredth, turns by 5 degrees and sizes by a tenth. A number typed is as typed";
        if Tool::new("shape-steps", Icon::Snap, "In steps", does).switch(self.steps).off(off).show(ui) {
            self.steps = !self.steps;
        }
        bar::next(ui);
        let does = "What is moved, turned, sized or brushed on one side is done on the other too";
        if Tool::new("shape-both", Icon::Mirror, "Both sides", does).switch(self.both).off(off).show(ui) {
            self.both = !self.both;
        }
        bar::next(ui);
        bar::word(ui, "Seen from");
        self.seen_from(cx, "shape-seen", OPTION_W, true);
    }

    /// Which copy, by distance, is in hand.
    pub(super) fn seen_from(&mut self, cx: &mut Cx<'_, '_>, id: &str, width: f32, on_bar: bool) {
        let now = self.now();
        let of = now.as_ref().map_or(0, |n| n.sections.len());
        let names: Vec<String> = (0..of).map(|n| seen_words(n, of)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let off = match of {
            0 => Some("Nothing is in hand"),
            1 => Some("It is drawn the same from everywhere"),
            _ => None,
        };
        let tip = Tip::new("Seen from", "Which copy you change, near or far");
        let combo = Combo::new(id, tip, names.get(self.copy).copied().unwrap_or("Near"), width).off(off);
        let combo = if on_bar { combo.bar() } else { combo };
        if let Some(n) = combo.choose(cx.ui, &names, self.copy) {
            self.copy = n;
        }
    }

    /// The tools at the picture's left.
    pub(super) fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let now = self.now();
        let off = self.not().map(|n| n.words);
        for (hand, id, icon, name, does, key) in [
            (Hand::Select, "shape-select", Icon::Select, "Select", "A click picks, a drag picks all in its box. Shift adds", "Q"),
            (Hand::Move, "shape-move", Icon::Move, "Move", "Arrows move what is picked. Shift pulls new faces out of it", "G"),
            (Hand::Turn, "shape-turn", Icon::Rotate, "Turn", "Rings turn what is picked", "R"),
            (Hand::Size, "shape-size", Icon::Scale, "Size", "Arms make what is picked larger or smaller", "S"),
        ] {
            self.hand_tool(ui, hand, id, icon, name, does, key, off);
        }
        bar::strip_gap(ui);
        let mode = now.as_ref().map(|n| n.mesh.selection().mode());
        for (key, of, id, icon, name, bound) in [
            (ToolKey::Vert, SelectMode::Vert, "shape-points", Icon::Point, "Points", "Shift+1"),
            (ToolKey::Edge, SelectMode::Edge, "shape-edges", Icon::Edge, "Edges", "Shift+2"),
            (ToolKey::Face, SelectMode::Face, "shape-faces", Icon::Face, "Faces", "Shift+3"),
        ] {
            let does = format!("Picks {}", name.to_lowercase());
            if Tool::new(id, icon, name, &does).key(Bound::Own(bound)).on(mode == Some(of)).off(off).show(ui)
                && let Some(now) = &now
            {
                self.plain(cx, now, key);
            }
        }
        bar::strip_gap(ui);
        for (op, id, icon) in [(Op::Pull, "shape-pull", Icon::Extrude), (Op::Bevel, "shape-bevel", Icon::Bevel), (Op::Join, "shape-join", Icon::Bridge), (Op::Cut, "shape-cut", Icon::Loop)] {
            let none = now.as_ref().and_then(|n| op.off(&n.mesh, None));
            let tool = Tool::new(id, icon, op.words(), op.does()).off(off.or(none));
            if op.key().map_or(tool, |k| tool.key(Bound::Own(k))).show(ui)
                && let Some(now) = &now
            {
                self.near = None;
                self.run(cx, now, op);
            }
        }
        bar::strip_gap(ui);
        for (hand, id, icon, name, does) in [
            (Hand::Raise, "shape-raise", Icon::Raise, "Raise", "A brush that lifts the surface. Shift pushes it in"),
            (Hand::Flatten, "shape-flatten", Icon::Flatten, "Flatten", "A brush that makes the surface level with where it starts"),
            (Hand::Smooth, "shape-smooth", Icon::Smooth, "Smooth", "A brush that evens the surface out"),
        ] {
            self.hand_tool(ui, hand, id, icon, name, does, "", off);
        }
        bar::strip_gap(ui);
        self.hand_tool(ui, Hand::Measure, "shape-measure", Icon::Measure, "Measure", "Click two places to see how far apart they are", "", off);
        self.hand_tool(ui, Hand::Take, "shape-take", Icon::Eyedrop, "Take a material", "Gives the faces picked the material of the face you click", "", off);
    }

    #[allow(clippy::too_many_arguments)]
    fn hand_tool(&mut self, ui: &Ui, hand: Hand, id: &str, icon: Icon, name: &str, does: &str, key: &'static str, off: Option<&str>) {
        let bound = if key.is_empty() { Bound::None } else { Bound::Own(key) };
        if Tool::new(id, icon, name, does).key(bound).on(self.hand == hand).off(off).show(ui) {
            self.take(hand);
        }
    }

    fn take(&mut self, hand: Hand) {
        self.hand = hand;
        self.why = None;
        self.measured.clear();
    }

    // ---- What the status bar and the picture say ----

    pub(super) fn title(&self) -> Option<String> {
        let now = self.now()?;
        let (n, _, one, many) = picked(&now.mesh);
        Some(if n == 0 { now.part.clone() } else { frame::plural(n, one, many) })
    }

    pub(super) fn cells(&self, f: &Facts, cells: &mut Vec<Cell>) {
        let Some(now) = self.now() else { return };
        let (n, of, _, many) = picked(&now.mesh);
        cells.push(Cell { id: "picked", words: format!("{} of {} {many}", thousands(n), thousands(of)), does: "How much of the part is picked", acts: false });
        let parts = f.setup.regions.len();
        cells.push(Cell { id: "part", words: format!("One of {}", frame::plural(parts, "part", "parts")), does: "How many parts the model has", acts: false });
    }

    pub(super) fn hint(&self) -> String {
        if let Some(not) = self.not() {
            return not.hint.clone();
        }
        if let Some(why) = &self.why {
            return why.clone();
        }
        if let Some(drag) = &self.drag {
            return drag.hint().to_owned();
        }
        let Some(now) = self.now() else { return String::new() };
        let none = now.mesh.selection().is_empty();
        match self.hand {
            Hand::Select => "Click to pick, or drag a box. A double click picks all the way round. Option and drag turns the picture.",
            Hand::Move | Hand::Turn | Hand::Size if none => "Pick something first. Points, edges and faces are at the left.",
            Hand::Move => "Drag an arrow to move what is picked. Shift pulls new faces out of it.",
            Hand::Turn => "Drag a ring to turn what is picked.",
            Hand::Size => "Drag an arm to size what is picked along it. S sizes it all ways.",
            Hand::Raise => "Drag over the part to lift it. Shift pushes it in.",
            Hand::Flatten | Hand::Smooth => "Drag over the part. Strength is in the bar above.",
            Hand::Measure => "Click two places. A point nearby is taken exactly.",
            Hand::Take if none => "Pick the faces first, then click a face with the material.",
            Hand::Take => "Click a face with the material the ones picked should have.",
        }
        .to_owned()
    }

    /// What is picked, for the foot of the picture.
    pub(super) fn facts(&self) -> Option<(String, String)> {
        let now = self.now()?;
        let (lo, hi) = ops::extent(&now.mesh)?;
        let what = self.title()?;
        let of = if now.mesh.selection().is_empty() { now.version.clone() } else { format!("{}, {}", now.part, now.version) };
        Some((what, format!("{of}{}{}", bar::FACTS, ops::across(lo, hi))))
    }

    /// The part in hand.
    pub(super) fn part(&self) -> Option<String> {
        self.now().map(|n| n.part.clone())
    }

    /// Something of the part is picked: that has the outline, and not the
    /// whole part.
    pub(super) fn picks(&self) -> bool {
        self.now().is_some_and(|n| !n.mesh.selection().is_empty())
    }

    /// The right-click menu of the picture. The part to go to, when that is
    /// asked.
    fn menu(&mut self, cx: &mut Cx<'_, '_>, now: &Now, on: &crate::ui::kit::touch::Touch) {
        let ui = cx.ui;
        let Some(_list) = menu::context(ui, "shape-menu", on) else { return };
        let mut asked = None;
        for op in Op::ALL {
            let row = MenuRow::new(op.words(), op.words()).does(op.does()).off(op.off(&now.mesh, self.near));
            if op.key().map_or(row, |k| row.key(Bound::Own(k))).show(ui) {
                asked = Some(op);
            }
            if op == Op::Merge {
                menu::rule(ui);
            }
        }
        menu::rule(ui);
        let mut plain = None;
        let none = now.mesh.selection().is_empty().then_some("Nothing is picked");
        for (key, words, does, bound) in PLAIN {
            if MenuRow::new(words, words).does(does).key(Bound::Own(bound)).off(none).show(ui) {
                plain = Some(key);
            }
        }
        menu::rule(ui);
        for (key, words, does, bound) in PICKS {
            if MenuRow::new(words, words).does(does).key(Bound::Own(bound)).show(ui) {
                plain = Some(key);
            }
        }
        if let Some(op) = asked {
            self.run(cx, now, op);
        }
        if let Some(key) = plain {
            self.plain(cx, now, key);
        }
    }
}

/// What is done with no numbers: the key, the words, what it does and its
/// keys.
const PLAIN: [(ToolKey, &str, &str, &str); 6] = [
    (ToolKey::Duplicate, "Copy", "Makes another of what is picked, in the same place", "Shift+D"),
    (ToolKey::Delete, "Delete", "Takes what is picked away", "X"),
    (ToolKey::Dissolve, "Take the edges out", "Joins the faces on either side of each edge", "Cmd+X"),
    (ToolKey::Triangulate, "Make triangles", "Cuts every face into triangles", "Cmd+T"),
    (ToolKey::Flip, "Turn inside out", "The faces are seen from their other side", "Alt+N"),
    (ToolKey::RecalcNormals, "Face outwards", "Turns every face the way its neighbours are, and shades them again", "Shift+N"),
];

const PICKS: [(ToolKey, &str, &str, &str); 6] = [
    (ToolKey::All, "Pick everything", "All of the part", "A"),
    (ToolKey::Deselect, "Pick nothing", "Lets go of what is picked", "Alt+A"),
    (ToolKey::Invert, "Pick the rest", "What is not picked, in place of what is", "Cmd+I"),
    (ToolKey::Linked, "Pick what hangs together", "All that is joined to what is picked", "Cmd+L"),
    (ToolKey::More, "Pick more", "What is next to it too", "Cmd+="),
    (ToolKey::Less, "Pick less", "Without its edge", "Cmd+-"),
];

/// The box round all of a mesh.
fn whole(mesh: &Mesh) -> Option<(Vec3, Vec3)> {
    let mut all = mesh.vert_ids().map(|v| mesh.position(v));
    let first = all.next()?;
    Some(all.fold((first, first), |(lo, hi), p| ([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i])))))
}

/// A button as wide as the pane's fields.
fn act(ui: &Ui, id: &str, words: &str, does: &str, off: Option<&str>) -> bool {
    Button::new(id, words, does).off(off).show(ui)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mesh_tool::KEYMAP;

    /// As the kit writes a chord of the mesh tools.
    fn written(key: ToolKey) -> String {
        let chord = mesh_tool::chord_of(key).unwrap();
        chord.label().replace("Ctrl+", "Cmd+")
    }

    #[test]
    fn the_rows_say_the_keys_that_do_them() {
        for (key, words, _, bound) in PLAIN.into_iter().chain(PICKS) {
            assert_eq!(written(key), bound, "{words}");
        }
        for (op, key) in [(Op::Pull, ToolKey::Extrude), (Op::Inset, ToolKey::Inset), (Op::Bevel, ToolKey::Bevel), (Op::Cut, ToolKey::LoopCut), (Op::Merge, ToolKey::Merge), (Op::Quads, ToolKey::TrisToQuads)] {
            assert_eq!(op.key(), Some(written(key).as_str()), "{op:?}");
        }
        for (chord, ours) in hand::OURS {
            assert!(crate::viewport::mesh_tool::imgui_key(chord.key).is_some(), "{chord:?} is never heard");
            if let hand::Ours::Op(op) = ours {
                assert_eq!(op.key(), Some(chord.label().as_str()), "{op:?}");
            }
        }
        // The benches have the plain numbers, and Fit has F.
        assert!(hand::OURS.iter().all(|(chord, _)| KEYMAP.iter().all(|(c, _)| c != chord)));
    }

    #[test]
    fn a_copy_is_called_by_how_far_it_is() {
        let words: Vec<String> = (0..4).map(|n| seen_words(n, 4)).collect();
        assert_eq!(words, ["Near", "Further, 1", "Further, 2", "Farthest"]);
        assert_eq!(seen_words(0, 1), "Near");
    }
}
