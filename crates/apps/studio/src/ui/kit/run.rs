//! A move, a turn or a size that a key began (docs/apps/studio/
//! component-kit.md, "A run"): the World, the Rig, the Clip and a model's
//! Wrap have the same keys for it. G, R or S begins one at the pointer. It
//! then follows the pointer with no button held: X, Y and Z keep it to an
//! axis and the same key frees it, a number is exact, another of G, R and S
//! goes over to that, Return or a click keeps it, and Escape or the right
//! button takes it back.
//!
//! [`Run`] reads the keys over the value of `mesh_edit`'s `Modal`; what it
//! moves is its screen's. [`Carry`] is one on something that stands in a
//! picture with a camera, such as a bone.

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::mesh_edit::{Constraint, Modal, ModalKind, ModalView};
use scenario_edit::geometry::{self, Camera, Mat4, Vec3};

/// The key each begins with.
pub(crate) const KEYS: [(Key, ModalKind); 3] = [(Key::G, ModalKind::Move), (Key::R, ModalKind::Rotate), (Key::S, ModalKind::Scale)];
/// The axes, in their order.
pub(crate) const AXES: [Key; 3] = [Key::X, Key::Y, Key::Z];
/// What the foot of the window says while one goes on.
pub(crate) const HOW: &str = "X, Y or Z keeps it to an axis, and a number is exact. Return or a click keeps it, Escape or the right button takes it back.";

const DIGITS: [(Key, Key, char); 12] = [
    (Key::Key0, Key::Keypad0, '0'),
    (Key::Key1, Key::Keypad1, '1'),
    (Key::Key2, Key::Keypad2, '2'),
    (Key::Key3, Key::Keypad3, '3'),
    (Key::Key4, Key::Keypad4, '4'),
    (Key::Key5, Key::Keypad5, '5'),
    (Key::Key6, Key::Keypad6, '6'),
    (Key::Key7, Key::Keypad7, '7'),
    (Key::Key8, Key::Keypad8, '8'),
    (Key::Key9, Key::Keypad9, '9'),
    (Key::Period, Key::KeypadDecimal, '.'),
    (Key::Minus, Key::KeypadSubtract, '-'),
];

fn hit(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// The name of what `kind` does, as the tools have it.
pub(crate) fn name(kind: ModalKind) -> &'static str {
    match kind {
        ModalKind::Move => "Move",
        ModalKind::Rotate => "Turn",
        ModalKind::Scale => "Size",
    }
}

/// The digits of a number, and what takes the last one away.
pub(crate) fn typed(ui: &Ui, modal: &mut Modal) {
    for (key, pad, c) in DIGITS {
        if hit(ui, key) || hit(ui, pad) {
            modal.type_char(c);
        }
    }
    if ui.is_key_pressed(Key::Backspace) {
        modal.backspace();
    }
}

/// The first `count` of X, Y and Z, with Shift for all but that one when
/// it takes `planes`.
pub(crate) fn axes(ui: &Ui, modal: &mut Modal, count: usize, planes: bool) {
    for (axis, key) in AXES.into_iter().take(count).enumerate() {
        if hit(ui, key) {
            modal.axis_key(axis, planes && ui.io().key_shift());
        }
    }
}

/// Which keys a run has, besides those that end it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Takes {
    /// How many of X, Y and Z.
    pub axes: usize,
    /// Shift with one of them leaves that one alone.
    pub planes: bool,
    /// A number, and G, R and S.
    pub amount: bool,
    /// A click keeps it.
    pub click: bool,
}

impl Takes {
    /// On something that stands in a scene.
    pub(crate) const SCENE: Self = Self { axes: 3, planes: true, amount: true, click: true };
}

/// What became of a run in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Went {
    On,
    /// The key of another was pressed: [`Run::becomes`] goes over to it.
    Over(ModalKind),
    Kept,
    Back,
}

/// One that is under way.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub modal: Modal,
    /// Where the pointer was when it began.
    from: Option<[f32; 2]>,
    /// The keys and the click that began it are not for it.
    fresh: bool,
    /// The button went down since.
    down: bool,
}

impl Run {
    /// Seen along `toward`, and kept to `axis` when that was asked for.
    pub(crate) fn new(kind: ModalKind, pivot: Vec3, toward: Vec3, axis: Option<usize>) -> Self {
        let mut modal = Modal::new(kind, pivot, toward);
        if let Some(axis) = axis {
            modal.axis_key(axis, false);
        }
        Self { modal, from: None, fresh: true, down: false }
    }

    /// The keys of one frame.
    pub(crate) fn keys(&mut self, ui: &Ui, takes: Takes) -> Went {
        if std::mem::take(&mut self.fresh) {
            return Went::On;
        }
        if hit(ui, Key::Escape) || ui.is_mouse_clicked(MouseButton::Right) {
            return Went::Back;
        }
        // It is over when the button comes up, so what is under the pointer
        // is not picked as well.
        self.down |= takes.click && ui.is_mouse_clicked(MouseButton::Left);
        let let_go = self.down && ui.is_mouse_released(MouseButton::Left);
        if let_go || hit(ui, Key::Enter) || hit(ui, Key::KeypadEnter) {
            return Went::Kept;
        }
        let io = ui.io();
        if io.key_super() || io.key_ctrl() {
            return Went::On;
        }
        axes(ui, &mut self.modal, takes.axes, takes.planes);
        if !takes.amount {
            return Went::On;
        }
        typed(ui, &mut self.modal);
        let over = KEYS.into_iter().find(|(key, kind)| *kind != self.modal.kind && hit(ui, *key));
        over.map_or(Went::On, |(_, kind)| Went::Over(kind))
    }

    /// Goes over to another of the three, from where the pointer began.
    pub(crate) fn becomes(&mut self, kind: ModalKind) {
        self.modal.becomes(kind);
    }

    /// Where the pointer was when it began, when it is at `now`.
    pub(crate) fn began(&mut self, now: [f32; 2]) -> [f32; 2] {
        *self.from.get_or_insert(now)
    }

    /// The one axis it keeps to.
    pub(crate) fn axis(&self) -> Option<usize> {
        match self.modal.constraint {
            Constraint::Axis(k) => Some(k),
            _ => None,
        }
    }

    /// What it does and by how much: `Move along X: 0.250`.
    pub(crate) fn words(&self) -> String {
        const NAMES: [&str; 3] = ["X", "Y", "Z"];
        let kind = self.modal.kind;
        let turns = kind == ModalKind::Rotate;
        let along = match self.modal.constraint {
            Constraint::Free => String::new(),
            Constraint::Axis(k) | Constraint::Plane(k) if turns => format!(" about {}", NAMES[k]),
            Constraint::Axis(k) => format!(" along {}", NAMES[k]),
            Constraint::Plane(k) => format!(" without {}", NAMES[k]),
        };
        let unit = ["", "\u{b0}", "\u{d7}"][kind as usize];
        let number = self.modal.typed_text();
        let rows = self.modal.affine().rows;
        let by = match (kind, self.modal.constraint) {
            _ if !number.is_empty() => number.to_owned(),
            (ModalKind::Move, Constraint::Axis(k)) => format!("{:.3}", rows[k][3]),
            (ModalKind::Move, _) => format!("{:.3}, {:.3}, {:.3}", rows[0][3], rows[1][3], rows[2][3]),
            (ModalKind::Rotate, _) => format!("{:.1}", self.modal.degrees()),
            (ModalKind::Scale, Constraint::Axis(k)) => format!("{:.2}", rows[k][k]),
            (ModalKind::Scale, Constraint::Plane(0)) => format!("{:.2}", rows[1][1]),
            (ModalKind::Scale, _) => format!("{:.2}", rows[0][0]),
        };
        format!("{}{along}: {by}{unit}", name(kind))
    }
}

/// How `camera` sees `pivot` in a picture `height` points high.
pub(crate) fn seen(camera: &Camera, pivot: Vec3, height: f32) -> ModalView {
    let [ahead, right, up] = camera.basis();
    let depth = geometry::dot(geometry::sub(pivot, camera.eye()), ahead).max(0.01);
    ModalView { right, up, toward: geometry::scale(ahead, -1.0), units_per_px: 2.0 * depth * (camera.fov_y * 0.5).tan() / height.max(1.0) }
}

/// A run on something that stands in a picture with a camera, about where
/// it stands.
#[derive(Clone, Debug)]
pub(crate) struct Carry {
    pub run: Run,
    /// Where it stood, in columns.
    world: Mat4,
    /// Which ways X, Y and Z are.
    ways: [Vec3; 3],
    /// Where it was last taken.
    last: Option<[f32; 16]>,
}

const SCENE: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Which ways X, Y and Z are of what stands at `world`: its `own`, unless
/// it is flat.
fn ways(world: &Mat4, own: bool) -> [Vec3; 3] {
    let stands = [0, 1, 2].map(|k| geometry::normalize([world[k][0], world[k][1], world[k][2]]));
    let whole = stands.iter().all(|w| (geometry::dot(*w, *w) - 1.0).abs() < 1e-3);
    if own && whole { stands } else { SCENE }
}

impl Carry {
    /// `own`: X, Y and Z are the ways it stands itself, not the scene's.
    pub(crate) fn new(kind: ModalKind, world: Mat4, own: bool, axis: Option<usize>) -> Self {
        Self { run: Run::new(kind, [0.0; 3], SCENE[2], axis), world, ways: ways(&world, own), last: None }
    }

    fn at(&self) -> Vec3 {
        [self.world[3][0], self.world[3][1], self.world[3][2]]
    }

    /// The pointer is at `mouse`, on a picture at `corner` of `room` points.
    /// With `step`, a turn goes by whole ones of so many degrees.
    pub(crate) fn follow(&mut self, camera: &Camera, [corner, room]: [[f32; 2]; 2], mouse: [f32; 2], step: Option<f32>) {
        let from = self.run.began(mouse);
        let at = self.at();
        let view = seen(camera, at, room[1]);
        let turned = |v: Vec3| self.ways.map(|way| geometry::dot(way, v));
        let view = ModalView { right: turned(view.right), up: turned(view.up), toward: turned(view.toward), ..view };
        let middle = camera.project(at, room[0] / room[1].max(1.0)).map_or(from, |p| [0, 1].map(|i| corner[i] + p[i] * room[i]));
        self.run.modal.step = step.filter(|_| self.run.modal.kind == ModalKind::Rotate);
        self.run.modal.pointer(&view, middle, from, mouse);
    }

    /// Where it stands by now, in columns.
    fn now(&self) -> [f32; 16] {
        let rows = self.run.modal.affine().rows;
        let mut out = self.world;
        let turned = |v: Vec3| {
            let v = self.ways.map(|way| geometry::dot(way, v));
            let v = rows.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]);
            self.out(v)
        };
        for column in &mut out[..3] {
            let [x, y, z] = turned([column[0], column[1], column[2]]);
            (column[0], column[1], column[2]) = (x, y, z);
        }
        let by = self.out(rows.map(|r| r[3]));
        for (place, by) in out[3].iter_mut().zip(by) {
            *place += by;
        }
        geometry::flat(&out)
    }

    /// `v` along its ways, in the scene.
    fn out(&self, v: Vec3) -> Vec3 {
        [0, 1, 2].map(|i| (0..3).map(|k| self.ways[k][i] * v[k]).sum())
    }

    /// Where to put it, when that is not where it was last.
    pub(crate) fn moved(&mut self) -> Option<[f32; 16]> {
        let now = self.now();
        let last = self.last.unwrap_or_else(|| geometry::flat(&self.world));
        let same = now.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-6);
        if same {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }

    /// Goes over to another of the three, along its `own` ways or the
    /// scene's. What it did is taken back first.
    pub(crate) fn becomes(&mut self, kind: ModalKind, own: bool) {
        self.run.becomes(kind);
        (self.ways, self.last) = (ways(&self.world, own), None);
    }

    /// The line it keeps to, in the picture of `camera`, 0 to 1.
    pub(crate) fn line(&self, camera: &Camera, room: [f32; 2]) -> Option<[Option<[f32; 2]>; 2]> {
        let (way, at) = (self.ways[self.run.axis()?], self.at());
        let far = camera.distance * 0.5;
        let ends = [far, -far].map(|by| geometry::add(at, geometry::scale(way, by)));
        Some(ends.map(|p| camera.project(p, room[0] / room[1].max(1.0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNER: [f32; 2] = [100.0, 50.0];
    const ROOM: [f32; 2] = [800.0, 600.0];

    /// Stands at (1, 2, 3), its X along the scene's Y.
    const WORLD: Mat4 = [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 2.0, 3.0, 1.0]];

    fn camera() -> Camera {
        Camera { target: [1.0, 2.0, 3.0], distance: 4.0, ..Camera::default() }
    }

    fn number(carry: &mut Carry, number: &str) {
        for c in number.chars() {
            assert!(carry.run.modal.type_char(c));
        }
    }

    fn place(m: [f32; 16]) -> Vec3 {
        [m[12], m[13], m[14]]
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn its_own_ways_and_the_scenes_are_two_things() {
        for (own, to) in [(true, [1.0, 2.5, 3.0]), (false, [1.5, 2.0, 3.0])] {
            let mut carry = Carry::new(ModalKind::Move, WORLD, own, Some(0));
            number(&mut carry, "0.5");
            assert!(near(place(carry.moved().unwrap()), to), "own: {own}");
            assert_eq!(carry.moved(), None, "it is there already");
        }
    }

    #[test]
    fn a_turn_and_a_size_leave_it_where_it_stands() {
        let mut turn = Carry::new(ModalKind::Rotate, WORLD, true, Some(2));
        number(&mut turn, "90");
        let m = turn.moved().unwrap();
        assert!(near(place(m), [1.0, 2.0, 3.0]));
        assert!(near([m[0], m[1], m[2]], [-1.0, 0.0, 0.0]), "its X went a quarter round its Z: {m:?}");
        assert_eq!(turn.run.words(), "Turn about Z: 90\u{b0}");
        let mut size = Carry::new(ModalKind::Scale, WORLD, true, Some(0));
        number(&mut size, "2");
        let m = size.moved().unwrap();
        assert!(near([m[0], m[1], m[2]], [0.0, 2.0, 0.0]) && near([m[4], m[5], m[6]], [-1.0, 0.0, 0.0]), "{m:?}");
        assert_eq!(size.run.words(), "Size along X: 2\u{d7}");
    }

    #[test]
    fn it_goes_with_the_pointer_from_where_that_was() {
        let camera = camera();
        let mut carry = Carry::new(ModalKind::Move, WORLD, true, None);
        carry.follow(&camera, [CORNER, ROOM], [300.0, 200.0], None);
        assert!(carry.moved().is_none(), "wherever it begins, nothing jumps");
        carry.follow(&camera, [CORNER, ROOM], [360.0, 170.0], None);
        let to = place(carry.moved().unwrap());
        let [was, now] = [[1.0, 2.0, 3.0], to].map(|p| camera.project(p, ROOM[0] / ROOM[1]).unwrap());
        assert!(((now[0] - was[0]) * ROOM[0] - 60.0).abs() < 0.5 && ((now[1] - was[1]) * ROOM[1] + 30.0).abs() < 0.5, "{was:?} {now:?}");
    }

    #[test]
    fn a_turn_goes_by_whole_steps_when_asked() {
        let camera = camera();
        let mut carry = Carry::new(ModalKind::Rotate, WORLD, false, Some(2));
        let middle = [CORNER[0] + ROOM[0] * 0.5, CORNER[1] + ROOM[1] * 0.5];
        carry.follow(&camera, [CORNER, ROOM], [middle[0] + 100.0, middle[1]], Some(5.0));
        carry.follow(&camera, [CORNER, ROOM], [middle[0] + 100.0, middle[1] - 21.0], Some(5.0));
        assert!((carry.run.modal.degrees() - 10.0).abs() < 1e-3, "{}", carry.run.modal.degrees());
    }

    #[test]
    fn another_key_keeps_the_axis_and_drops_the_number() {
        let mut carry = Carry::new(ModalKind::Rotate, WORLD, true, Some(1));
        number(&mut carry, "45");
        assert!(carry.moved().is_some());
        carry.becomes(ModalKind::Move, false);
        assert!(carry.moved().is_none(), "it is where it stood");
        assert_eq!((carry.run.axis(), carry.run.modal.typed_text()), (Some(1), ""));
        assert_eq!(carry.run.words(), "Move along Y: 0.000");
    }

    #[test]
    fn the_line_goes_through_where_it_stands() {
        let camera = camera();
        assert_eq!(Carry::new(ModalKind::Move, WORLD, false, None).line(&camera, ROOM), None);
        let line = Carry::new(ModalKind::Move, WORLD, false, Some(2)).line(&camera, ROOM).unwrap();
        let [Some(a), Some(b)] = line else { panic!("both ends are in front: {line:?}") };
        assert!((a[0] - b[0]).abs() < 1e-3 && a[1] < 0.5 && b[1] > 0.5, "up the picture: {a:?} {b:?}");
    }
}
