//! An operation of the Geometry tool being tried in the picture
//! (docs/apps/studio/bsp-editing.md, "The operations"): its number follows
//! the pointer while that is over the picture, or is typed; X, Y and Z
//! keep it to an axis; Return or a click keeps it and a right click puts
//! it back. Escape is the shell's own step out (`App::step_out`).
//!
//! Each change is a `BspAction::BuildTools`, which tries the operation
//! again: the pane's fields send the same one, so the pointer goes on from
//! a number typed there.

use dear_imgui_rs::{DrawListMut, Key, MouseButton, Ui};
use geometry_edit::mesh_edit::ModalView;
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::seal::Seal;
use geometry_edit::{Health, Target};
use scenario_edit::geometry::Camera;

use super::StageAction;
use super::bsp_area::{CHIP_FILL, CHIP_TEXT};
use super::desk::Desk;
use super::stage::Stage;
use crate::app::bsp_build::{BuildOp, BuildTools, Trying, Way};
use crate::app::bsp_edit::BspAction;
use crate::ui::kit::marks::Arms;

pub(super) const PULL_WAYS: [Way; 3] = [Way::X, Way::Y, Way::Up];

/// Keep the handles at the start of the pull while its preview changes.
pub(crate) fn pull_arrows(centre: Vec3, camera: &Camera, size: [f32; 2]) -> Option<Arms> {
    let at = camera.project(centre, size[0] / size[1].max(1.0))?;
    let [_, right, up] = camera.basis();
    let directions = [0, 1, 2].map(|k| [right[k], -up[k]]);
    Some(Arms::projected(at, size, directions))
}

/// Pixels along a cut's edge for all of its length.
const CUT_PIXELS: f32 = 200.0;
/// An axis this near the line of sight is dragged up and down instead.
const END_ON: f32 = 0.25;
/// An edge the edits opened, and why something cannot be done.
const OPENED: [f32; 4] = [0.95, 0.30, 0.25, 1.0];
/// The plane a slice, a mirror or a copied half works across.
const PLANE: [f32; 4] = [0.95, 0.75, 0.25, 0.9];
/// The most opened edges drawn: past it the level is a mess anyway.
const OPENED_LIMIT: usize = 4_000;
/// The chip stands this far from the pointer, in pixels.
const BESIDE: [f32; 2] = [18.0, 14.0];

/// Where the pointer took the number up.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Taken {
    op: BuildOp,
    at: [f32; 2],
    amount: f32,
}

/// What the pointer and the keys have done to the number so far.
#[derive(Debug, Default)]
pub(super) struct Follow {
    from: Option<Taken>,
    typed: String,
    /// The number as this last left it: another is one the pane or a call
    /// has set, and the pointer goes on from there.
    left: Option<f32>,
}

/// What ends a try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Keep,
    PutBack,
}

/// The pointer over the picture this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Over {
    pub mouse: [f32; 2],
    /// It is on the picture, and nothing lies over it there.
    pub on: bool,
    pub view: ModalView,
}

/// The world direction `op`'s number goes along, with the selected faces
/// facing `out`.
fn along(op: BuildOp, tools: &BuildTools, out: Vec3) -> Option<Vec3> {
    if op == BuildOp::Pull {
        return Some(tools.way.axis().unwrap_or(out));
    }
    op.has_plane().then(|| {
        let mut n = [0.0; 3];
        n[tools.plane.axis.min(2)] = 1.0;
        n
    })
}

/// How much a pixel of the pointer to the right, and down, adds.
fn a_pixel(op: BuildOp, axis: Option<Vec3>, view: &ModalView) -> [f32; 2] {
    let units = view.units_per_px;
    let Some(n) = axis else {
        return if op.is_share() { [1.0 / CUT_PIXELS, 0.0] } else { [units, 0.0] };
    };
    let on = [math::dot(n, view.right), -math::dot(n, view.up)];
    let len = on[0].hypot(on[1]);
    if len < END_ON { [0.0, -units] } else { on.map(|c| c * units / (len * len)) }
}

/// The number as it is typed: a cut's in hundredths.
fn typed(words: &str, op: BuildOp) -> Option<f32> {
    let v: f32 = words.parse().ok().filter(|v: &f32| v.is_finite())?;
    Some(if op.is_share() { v / 100.0 } else { v })
}

/// The chip beside the pointer: `Pull out 0.50`, or as it is typed.
pub(super) fn label(op: BuildOp, tools: &BuildTools, follow: &Follow) -> String {
    let amount = tools.amount(op).unwrap_or_default();
    let (amount, unit) = if op.is_share() { (amount * 100.0, "%") } else { (amount, "") };
    let number = if follow.typed.is_empty() {
        if op.is_share() { format!("{amount:.0}") } else { format!("{amount:.2}") }
    } else {
        follow.typed.clone()
    };
    let name = match (op, tools.way) {
        (BuildOp::Pull, Way::X) => "X",
        (BuildOp::Pull, Way::Y) => "Y",
        (BuildOp::Pull, Way::Up) => "Up",
        _ => op.name(),
    };
    let across = match op {
        _ if op.has_plane() => format!(" across {}", ["X", "Y", "Z"][tools.plane.axis.min(2)]),
        _ => String::new(),
    };
    format!("{name}{across} {number}{unit}")
}

/// X, Y or Z: the pull or the plane kept to that axis, and the same key
/// again lets a pull go straight out.
fn axis_key(op: BuildOp, k: usize, tools: &mut BuildTools) {
    if op.has_plane() {
        tools.plane.axis = k;
    } else if op == BuildOp::Pull {
        let way = PULL_WAYS[k];
        tools.way = if tools.way == way { Way::Out } else { way };
    }
}

impl Follow {
    /// One frame of `trying`: the number moved to where the pointer or the
    /// keys have it. What ends it, when something did.
    pub(super) fn run(&mut self, ui: &Ui, stage: &mut dyn Stage, trying: &Trying, over: &Over, arrow: Option<usize>) -> Option<End> {
        let op = trying.op;
        let now = stage.desk().bsp.build;
        let mut tools = now;
        if self.left.is_some() && self.left != now.amount(op) {
            *self = Follow::default();
        }
        let keys = !ui.io().want_text_input();
        let pressed = |k: Key| keys && ui.is_key_pressed_with_repeat(k, false);
        let click = |b: MouseButton| over.on && !ui.io().key_alt() && ui.is_mouse_clicked(b);
        let picked = arrow.filter(|_| click(MouseButton::Left));
        let keyed = [Key::X, Key::Y, Key::Z].into_iter().position(pressed);
        if let Some(k) = picked.or(keyed) {
            axis_key(op, k, &mut tools);
            self.from = None;
        }
        if keys {
            self.type_keys(ui);
        }

        // The camera is being moved, or the pointer is elsewhere: the
        // number stays, and goes on from there.
        let moves = over.on && picked.is_none() && ![MouseButton::Middle, MouseButton::Right].into_iter().any(|b| ui.is_mouse_down(b)) && !ui.io().key_alt();
        let amount = now.amount(op).unwrap_or_default();
        let from = match self.from {
            Some(from) if from.op == op && moves => from,
            _ => *self.from.insert(Taken { op, at: over.mouse, amount }),
        };
        if let Some(v) = typed(&self.typed, op) {
            tools.set_amount(op, v);
        } else if self.typed.is_empty() && moves {
            let axis = along(op, &tools, stage.desk().whole_frame().0);
            let per = a_pixel(op, axis, &over.view);
            let by = (over.mouse[0] - from.at[0]) * per[0] + (over.mouse[1] - from.at[1]) * per[1];
            if by != 0.0 {
                tools.set_amount(op, ((from.amount + by) * 100.0).round() / 100.0);
            }
        }
        self.left = tools.amount(op);
        if tools != now {
            // Why it cannot be done is the try's own (`Trying::error`).
            let _ = stage.perform(StageAction::Bsp(BspAction::BuildTools(tools)));
        }

        // Alt and a drag turns the camera round, and keeps nothing.
        if click(MouseButton::Right) {
            return Some(End::PutBack);
        }
        let done = pressed(Key::Enter) || pressed(Key::KeypadEnter) || (picked.is_none() && click(MouseButton::Left));
        let can = stage.desk().whole_trying().is_some_and(|t| t.error.is_none());
        (done && can).then_some(End::Keep)
    }

    fn type_keys(&mut self, ui: &Ui) {
        const DIGITS: [(Key, Key); 10] = [
            (Key::Key0, Key::Keypad0),
            (Key::Key1, Key::Keypad1),
            (Key::Key2, Key::Keypad2),
            (Key::Key3, Key::Keypad3),
            (Key::Key4, Key::Keypad4),
            (Key::Key5, Key::Keypad5),
            (Key::Key6, Key::Keypad6),
            (Key::Key7, Key::Keypad7),
            (Key::Key8, Key::Keypad8),
            (Key::Key9, Key::Keypad9),
        ];
        for (d, (key, pad)) in DIGITS.into_iter().enumerate() {
            if ui.is_key_pressed(key) || ui.is_key_pressed(pad) {
                self.typed.push(char::from(b'0' + d as u8));
            }
        }
        if (ui.is_key_pressed(Key::Period) || ui.is_key_pressed(Key::KeypadDecimal)) && !self.typed.contains('.') {
            self.typed.push('.');
        }
        if ui.is_key_pressed_with_repeat(Key::Minus, false) || ui.is_key_pressed_with_repeat(Key::KeypadSubtract, false) {
            match self.typed.strip_prefix('-') {
                Some(rest) => self.typed = rest.to_owned(),
                None => self.typed.insert(0, '-'),
            }
        }
        if ui.is_key_pressed(Key::Backspace) && self.typed.pop().is_some() && self.typed.is_empty() {
            // The pointer has it again, from the number as it is.
            self.from = None;
        }
    }
}

/// The edges the edits opened, red, through whatever stands before them:
/// a hole is to be found.
pub(super) fn draw_opened(list: &DrawListMut<'_>, seal: &Seal, px: &impl Fn(Vec3) -> Option<[f32; 2]>) {
    for [a, b] in seal.open.iter().chain(&seal.non_manifold).take(OPENED_LIMIT) {
        if let (Some(a), Some(b)) = (px(*a), px(*b)) {
            list.add_line(a, b, OPENED).thickness(3.0).build();
        }
    }
}

/// Why the game would not take the level, beside what it is about: the
/// first opened edge in the picture, and each room or placed piece a save
/// would refuse.
fn notes(health: &Health, middle: impl Fn(Target) -> Option<Vec3>, px: &impl Fn(Vec3) -> Option<[f32; 2]>) -> Vec<([f32; 2], String)> {
    let edges = || health.seal.open.iter().chain(&health.seal.non_manifold);
    let mut notes = Vec::new();
    if let Some(at) = edges().take(OPENED_LIMIT).find_map(|[a, b]| px(math::scale(math::add(*a, *b), 0.5))) {
        let n = edges().count();
        notes.push((at, format!("Not sealed: {n} open {}", if n == 1 { "edge" } else { "edges" })));
    }
    for (target, why) in &health.refused {
        if let Some(at) = middle(*target).and_then(px) {
            notes.push((at, format!("The game would refuse this: {why}")));
        }
    }
    notes
}

/// [`notes`], drawn.
pub(super) fn draw_notes(ui: &Ui, list: &DrawListMut<'_>, desk: &Desk<'_>, health: &Health, px: &impl Fn(Vec3) -> Option<[f32; 2]>) {
    let middle = |t: Target| {
        let mesh = desk.modeling.session.mesh(t)?;
        let points: Vec<Vec3> = mesh.vert_ids().map(|v| mesh.position(v)).collect();
        (!points.is_empty()).then(|| math::centroid(&points))
    };
    for (at, text) in notes(health, middle, px) {
        chip(ui, list, [at[0] + BESIDE[0], at[1] + BESIDE[1]], &text, OPENED);
    }
}

/// A line of words on a dark ground. How tall it is.
fn chip(ui: &Ui, list: &DrawListMut<'_>, at: [f32; 2], text: &str, colour: [f32; 4]) -> f32 {
    let [w, h] = ui.calc_text_size(text);
    list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
    list.add_text(at, colour, text);
    crate::ui::kit::overlay::record_overlay(text, at, [w, h]);
    h
}

/// The plane `trying` works across, as a square round the selection.
pub(super) fn draw_plane(list: &DrawListMut<'_>, tools: &BuildTools, trying: &Trying, px: &impl Fn(Vec3) -> Option<[f32; 2]>) {
    if !trying.op.has_plane() {
        return;
    }
    let (centre, reach) = trying.about;
    let (at, _) = tools.plane_at(Some(centre));
    let k = tools.plane.axis.min(2);
    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
    // Through the level's middle it still stands beside the selection.
    let mut middle = centre;
    middle[k] = at[k];
    let r = (reach * 1.15).max(0.1);
    let corner = |a: f32, b: f32| {
        let mut p = middle;
        p[u] += a * r;
        p[v] += b * r;
        px(p)
    };
    let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    for i in 0..4 {
        if let (Some(a), Some(b)) = (corners[i], corners[(i + 1) % 4]) {
            list.add_line(a, b, PLANE).thickness(1.5).build();
        }
    }
}

/// What is being tried, beside the pointer, or why it cannot be.
pub(super) fn draw_chip(ui: &Ui, list: &DrawListMut<'_>, mouse: [f32; 2], says: &str, error: Option<&str>) {
    let mut at = [mouse[0] + BESIDE[0], mouse[1] + BESIDE[1]];
    let below = error.unwrap_or("Type a number, or move the pointer. Return keeps it.");
    for (text, colour) in [(says, CHIP_TEXT), (below, if error.is_some() { OPENED } else { CHIP_TEXT })] {
        at[1] += chip(ui, list, at, text, colour) + 6.0;
    }
}

#[cfg(test)]
mod tests {
    use geometry_edit::TargetKind;
    use map::TagId;

    use super::*;

    const VIEW: ModalView = ModalView { right: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], toward: [0.0, -1.0, 0.0], units_per_px: 0.01 };

    #[test]
    fn the_pointer_drags_along_the_axis_as_it_is_seen() {
        // Up in the world is up in the picture: a pixel up adds.
        let up = a_pixel(BuildOp::Pull, Some([0.0, 0.0, 1.0]), &VIEW);
        assert_eq!(up, [0.0, -0.01]);
        // Half turned away, a pixel along it is twice as far.
        let leaning = a_pixel(BuildOp::Pull, Some([0.5, 0.75f32.sqrt(), 0.0]), &VIEW);
        assert!((leaning[0] - 0.02).abs() < 1e-6 && leaning[1] == 0.0, "{leaning:?}");
        // Straight at the eye, up and down.
        assert_eq!(a_pixel(BuildOp::Pull, Some([0.0, -1.0, 0.0]), &VIEW), [0.0, -0.01]);
        // A width has no way to go: right makes it wider.
        assert_eq!(a_pixel(BuildOp::Bevel, None, &VIEW), [0.01, 0.0]);
        assert_eq!(a_pixel(BuildOp::Cut, None, &VIEW), [0.005, 0.0]);
    }

    #[test]
    fn an_axis_key_turns_the_pull_or_the_plane() {
        let mut t = BuildTools::default();
        axis_key(BuildOp::Pull, 2, &mut t);
        assert_eq!(along(BuildOp::Pull, &t, [1.0, 0.0, 0.0]), Some([0.0, 0.0, 1.0]));
        axis_key(BuildOp::Pull, 2, &mut t);
        assert_eq!(along(BuildOp::Pull, &t, [1.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]), "again: straight out");
        axis_key(BuildOp::Slice, 1, &mut t);
        assert_eq!((t.plane.axis, t.way), (1, Way::Out));
        assert_eq!(along(BuildOp::Inset, &t, [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn why_the_game_would_refuse_it_stands_beside_the_piece() {
        let room = Target::new(TargetKind::Cluster, TagId(4), 1);
        let gone = Target::new(TargetKind::Cluster, TagId(4), 2);
        let seal = Seal { open: vec![[[-9.0, 0.0, 0.0], [-9.0, 0.0, 2.0]], [[1.0, 0.0, 0.0], [3.0, 0.0, 0.0]]], ..Seal::default() };
        let refused = vec![(room, "it has too many corners".to_owned()), (gone, "it is flat".to_owned())];
        let health = Health { seal, refused, ..Health::default() };
        // What is behind the eye has no place in the picture.
        let px = |p: Vec3| (p[0] >= 0.0).then_some([p[0], p[1]]);
        let notes = notes(&health, |t| (t == room).then_some([5.0, 6.0, 0.0]), &px);
        assert_eq!(notes, [
            ([2.0, 0.0], "Not sealed: 2 open edges".to_owned()),
            ([5.0, 6.0], "The game would refuse this: it has too many corners".to_owned()),
        ]);
        assert!(super::notes(&Health::default(), |_| None, &px).is_empty());
    }

    #[test]
    fn the_chip_says_the_number_or_what_is_typed() {
        let mut t = BuildTools::default();
        let mut follow = Follow::default();
        assert_eq!(label(BuildOp::Pull, &t, &follow), "Pull out 0.50");
        t.way = Way::Up;
        assert_eq!(label(BuildOp::Pull, &t, &follow), "Up 0.50");
        t.way = Way::Out;
        assert_eq!(label(BuildOp::Cut, &t, &follow), "Cut 50%");
        t.plane.axis = 2;
        assert_eq!(label(BuildOp::Slice, &t, &follow), "Slice across Z 0.00");
        follow.typed = "-1.".into();
        assert_eq!(label(BuildOp::Pull, &t, &follow), "Pull out -1.");
        assert_eq!((typed("-1.", BuildOp::Pull), typed("25", BuildOp::Cut), typed("-", BuildOp::Pull)), (Some(-1.0), Some(0.25), None));
    }
}
