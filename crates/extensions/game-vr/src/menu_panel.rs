//! The menu panel: in VR a menu is a flat panel standing in the world,
//! showing the menu frame, with a laser pointer from a controller
//! (docs/extensions/game/vr-menu-panel.md).
//!
//! The panel is placed once from the head's pose when a menu opens, and again
//! when the headset recentres (its epoch changes). It lives in the headset's
//! LOCAL space, the space the hands and the head are posted in. The headset
//! draws the panel with the menu frame as its texture where the host says
//! (the `x-h2-panel` answer header, [`header`]) and draws the laser and its
//! dot from its own controller poses. The host does the hit test: the ray's
//! hit is the pointer's position in the frame (0..1 from the top left), fed
//! through `input::pointer` as a hand sample, the same path the PC cursor
//! takes; the trigger is the click, and the stick keeps navigating through
//! the pad.
//!
//! Tuning: `frame_types::vr_tuning::Menu`.

use std::sync::Mutex;

use frame_types::vr_tuning::{self, Menu};
use input::hands::Hand;
use input::pointer::{HANDS, HandSample};

/// The aspect (width over height) of a frame whose size is not known yet.
pub const DEFAULT_ASPECT: f32 = 16.0 / 9.0;

/// A quaternion `q` (x y z w) applied to `v`.
pub fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let u = [q[0], q[1], q[2]];
    let w = q[3];
    let uv = cross(u, v);
    let uuv = cross(u, uv);
    std::array::from_fn(|i| v[i] + 2.0 * (w * uv[i] + uuv[i]))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The panel: its centre and orientation in LOCAL (the panel's +Z faces the
/// viewer, +X is its right, +Y its up) and its size in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub pos: [f32; 3],
    pub quat: [f32; 4],
    pub width: f32,
    pub height: f32,
}

impl Panel {
    /// The panel for a menu opened with the head at (`head_p`, `head_q`):
    /// `menu.distance_m` ahead along the head's level heading, `menu.drop_m`
    /// below the eye, facing back at it, upright. `aspect` is the frame's
    /// width over its height.
    pub fn place(head_p: [f32; 3], head_q: [f32; 4], aspect: f32, menu: &Menu) -> Self {
        let fwd = rotate(head_q, [0.0, 0.0, -1.0]);
        let mut level = [fwd[0], 0.0, fwd[2]];
        if level[0].hypot(level[2]) < 1e-3 {
            // Looking straight up or down: the head's up points back or
            // ahead along the level heading.
            let up = rotate(head_q, [0.0, 1.0, 0.0]);
            let s = if fwd[1] < 0.0 { 1.0 } else { -1.0 };
            level = [up[0] * s, 0.0, up[2] * s];
        }
        let len = level[0].hypot(level[2]);
        let level = if len > 1e-6 { [level[0] / len, 0.0, level[2] / len] } else { [0.0, 0.0, -1.0] };
        // A turn of `yaw` about +Y takes +Z to (sin, 0, cos); the panel's
        // normal is the way back to the head.
        let yaw = (-level[0]).atan2(-level[2]) + 0.0; // no negative zero in the header
        let (s, c) = (yaw * 0.5).sin_cos();
        Self {
            pos: [
                head_p[0] + level[0] * menu.distance_m,
                head_p[1] - menu.drop_m,
                head_p[2] + level[2] * menu.distance_m,
            ],
            quat: [0.0, s, 0.0, c],
            width: menu.width_m,
            height: menu.width_m / aspect.max(1e-3),
        }
    }

    /// Where a ray from `origin` along `dir` meets the panel, as a position
    /// in the frame (0..1 from the top left); `None` for a ray that points
    /// away from the panel's front, is parallel to it, or lands outside it.
    pub fn hit(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<[f32; 2]> {
        let normal = rotate(self.quat, [0.0, 0.0, 1.0]);
        let denom = dot(dir, normal);
        if !denom.is_finite() || denom >= -1e-6 {
            return None;
        }
        let to = [self.pos[0] - origin[0], self.pos[1] - origin[1], self.pos[2] - origin[2]];
        let t = dot(to, normal) / denom;
        if !t.is_finite() || t <= 0.0 {
            return None;
        }
        let at = [
            origin[0] + dir[0] * t - self.pos[0],
            origin[1] + dir[1] * t - self.pos[1],
            origin[2] + dir[2] * t - self.pos[2],
        ];
        let u = 0.5 + dot(at, rotate(self.quat, [1.0, 0.0, 0.0])) / self.width;
        let v = 0.5 - dot(at, rotate(self.quat, [0.0, 1.0, 0.0])) / self.height;
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([u, v])
    }
}

/// The hand's aim ray: its origin and direction in LOCAL.
fn aim_ray(hand: &Hand) -> ([f32; 3], [f32; 3]) {
    (hand.aim.p, rotate(hand.aim.q, [0.0, 0.0, -1.0]))
}

/// The panel and the trigger's state, kept across samples.
#[derive(Default)]
pub struct MenuPanel {
    placed: Option<(Panel, u32)>,
    down: [bool; HANDS],
}

impl MenuPanel {
    /// The index of the controller the laser comes from.
    pub fn dominant(menu: &Menu) -> usize {
        usize::from(!menu.dominant_left)
    }

    /// One headset sample. With no menu up the panel is dropped. A menu that
    /// has just opened, or a recentre (a new `epoch`), places the panel from
    /// the head. The answer is each hand's ray as a hand sample: the
    /// dominant hand's hit and trigger, nothing for the other.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        menu_up: bool,
        epoch: u32,
        head: ([f32; 3], [f32; 4]),
        aspect: f32,
        hands: Option<&[Hand; 2]>,
        triggers: [f32; 2],
        menu: &Menu,
    ) -> [HandSample; HANDS] {
        if !menu_up {
            *self = Self::default();
            return Default::default();
        }
        if self.placed.is_none_or(|(_, e)| e != epoch) {
            self.placed = Some((Panel::place(head.0, head.1, aspect, menu), epoch));
        }
        // A frame of another shape or a live width edit resizes the panel
        // where it stands.
        let (panel, _) = self.placed.as_mut().expect("placed above");
        panel.width = menu.width_m;
        panel.height = menu.width_m / aspect.max(1e-3);
        let panel = *panel;
        let mut rose = [false; HANDS];
        for i in 0..HANDS {
            let was = self.down[i];
            self.down[i] = if was { triggers[i] > menu.trigger_release } else { triggers[i] >= menu.trigger_press };
            rose[i] = self.down[i] && !was;
        }
        let mut out = [HandSample::default(); HANDS];
        let d = Self::dominant(menu);
        if let Some(hand) = hands.map(|h| &h[d]).filter(|h| h.ok == 3) {
            let (origin, dir) = aim_ray(hand);
            out[d] = HandSample { pos: panel.hit(origin, dir), down: self.down[d], pressed: rose[d] };
        }
        out
    }

    /// The panel in force.
    pub fn panel(&self) -> Option<Panel> {
        self.placed.map(|(p, _)| p)
    }
}

static STATE: Mutex<Option<MenuPanel>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<MenuPanel>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// One headset sample through the process's panel ([`MenuPanel::step`]),
/// with the tuning in force. `extent` is the headset's per-eye size, whose
/// shape the menu frame is drawn in.
pub fn drive(
    menu_up: bool,
    epoch: u32,
    head: ([f32; 3], [f32; 4]),
    extent: [u32; 2],
    hands: Option<&[Hand; 2]>,
    triggers: [f32; 2],
) -> [HandSample; HANDS] {
    let aspect = if extent[0] > 0 && extent[1] > 0 { extent[0] as f32 / extent[1] as f32 } else { DEFAULT_ASPECT };
    state().get_or_insert_with(MenuPanel::default).step(menu_up, epoch, head, aspect, hands, triggers, &vr_tuning::get().menu)
}

/// The panel in force; `None` with no menu up.
pub fn current() -> Option<Panel> {
    state().as_ref().and_then(MenuPanel::panel)
}

/// The `x-h2-panel` answer header line the headset draws the panel from:
/// centre (3), orientation x y z w (4), width and height (metres), the laser's
/// thickness and its dot's diameter (metres), and the laser's hand (0 left,
/// 1 right). Empty with no panel; the headset then shows its own screen.
pub fn header() -> String {
    let Some(p) = current() else { return String::new() };
    let menu = vr_tuning::get().menu;
    let v = [
        p.pos[0], p.pos[1], p.pos[2], p.quat[0], p.quat[1], p.quat[2], p.quat[3], p.width, p.height,
        menu.ray_width_m, menu.dot_m, MenuPanel::dominant(&menu) as f32,
    ];
    let v: Vec<String> = v.iter().map(|x| format!("{x:.5}")).collect();
    format!("x-h2-panel: {}\r\n", v.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::hands::Pose;

    const FORWARD: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const WIDE: f32 = 16.0 / 9.0;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    fn yaw(rad: f32) -> [f32; 4] {
        [0.0, (rad / 2.0).sin(), 0.0, (rad / 2.0).cos()]
    }

    fn pitch(rad: f32) -> [f32; 4] {
        [(rad / 2.0).sin(), 0.0, 0.0, (rad / 2.0).cos()]
    }

    fn hand(p: [f32; 3]) -> Hand {
        Hand { aim: Pose { q: FORWARD, p }, ok: 3, ..Hand::untracked() }
    }

    #[test]
    fn a_panel_stands_ahead_of_the_head_at_eye_height_facing_it() {
        let m = Menu::default();
        let p = Panel::place([0.5, 1.6, 0.0], FORWARD, WIDE, &m);
        assert!(near(p.pos, [0.5, 1.6, -2.0]), "{:?}", p.pos);
        assert!(near(rotate(p.quat, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]), "faces back at the head");
        assert!((p.width - 1.6).abs() < 1e-6 && (p.height - 0.9).abs() < 1e-4);
        // A quarter turn left: ahead is -X, and the panel faces +X.
        let p = Panel::place([0.0, 1.5, 0.0], yaw(std::f32::consts::FRAC_PI_2), WIDE, &m);
        assert!(near(p.pos, [-2.0, 1.5, 0.0]), "{:?}", p.pos);
        assert!(near(rotate(p.quat, [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]));
        assert!(near(rotate(p.quat, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]), "upright");
    }

    #[test]
    fn a_pitched_head_places_the_panel_level_and_a_drop_lowers_it() {
        let m = Menu { drop_m: 0.2, ..Menu::default() };
        let p = Panel::place([0.0, 1.6, 0.0], pitch(-30f32.to_radians()), WIDE, &m);
        assert!(near(p.pos, [0.0, 1.4, -2.0]), "{:?}", p.pos);
        let p = Panel::place([0.0, 1.6, 0.0], pitch(-std::f32::consts::FRAC_PI_2), WIDE, &m);
        assert!(near(p.pos, [0.0, 1.4, -2.0]), "straight down keeps the heading: {:?}", p.pos);
    }

    #[test]
    fn a_ray_hits_the_panel_at_its_position_in_the_frame() {
        let p = Panel::place([0.0, 1.6, 0.0], FORWARD, WIDE, &Menu::default());
        let c = p.hit([0.0, 1.6, 0.0], [0.0, 0.0, -1.0]).unwrap();
        assert!((c[0] - 0.5).abs() < 1e-5 && (c[1] - 0.5).abs() < 1e-5);
        // 0.4 m right and 0.225 m up of the centre, from 1 m back: three
        // quarters across and a quarter down from the top.
        let origin = [0.0, 1.6, 1.0];
        let target = [0.4, 1.6 + 0.225, -2.0];
        let dir = [target[0] - origin[0], target[1] - origin[1], target[2] - origin[2]];
        let h = p.hit(origin, dir).unwrap();
        assert!((h[0] - 0.75).abs() < 1e-4 && (h[1] - 0.25).abs() < 1e-4, "{h:?}");
        let corner = p.hit([-0.79, 1.6 + 0.44, 0.0], [0.0, 0.0, -1.0]).unwrap();
        assert!(corner[0] < 0.01 && corner[1] < 0.02, "{corner:?}");
        assert!(p.hit([-0.9, 1.6, 0.0], [0.0, 0.0, -1.0]).is_none(), "outside");
    }

    #[test]
    fn a_ray_that_points_away_or_along_the_panel_hits_nothing() {
        let p = Panel::place([0.0, 1.6, 0.0], FORWARD, WIDE, &Menu::default());
        assert!(p.hit([0.0, 1.6, 0.0], [0.0, 0.0, 1.0]).is_none(), "away");
        assert!(p.hit([0.0, 1.6, 0.0], [1.0, 0.0, 0.0]).is_none(), "along");
        assert!(p.hit([0.0, 1.6, -3.0], [0.0, 0.0, -1.0]).is_none(), "from behind it");
    }

    #[test]
    fn the_right_hand_drives_the_pointer_and_its_trigger_clicks_once() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        let hands = [hand([-0.2, 1.2, -0.2]), hand([0.0, 1.6, 0.0])];
        let mut step = |up, rt| panel.step(up, 1, head, WIDE, Some(&hands), [1.0, rt], &m);
        let s = step(true, 0.0);
        let at = s[1].pos.unwrap();
        assert!((at[0] - 0.5).abs() < 1e-4 && !s[1].down && !s[1].pressed);
        assert_eq!(s[0], HandSample::default(), "the left hand is silent, whatever its trigger");
        let s = step(true, 0.9);
        assert!(s[1].down && s[1].pressed);
        let s = step(true, 0.5);
        assert!(s[1].down && !s[1].pressed, "held between release and press");
        let s = step(true, 0.3);
        assert!(!s[1].down);
        assert_eq!(step(false, 0.0), [HandSample::default(); 2], "a closed menu has no rays");
        assert!(panel.panel().is_none());
    }

    #[test]
    fn the_left_hand_drives_it_for_a_left_handed_player() {
        let m = Menu { dominant_left: true, ..Menu::default() };
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        let mut hands = [hand([0.0, 1.6, 0.0]), hand([0.0, 1.6, 0.0])];
        let s = panel.step(true, 1, head, WIDE, Some(&hands), [0.9, 0.9], &m);
        assert!(s[0].pos.is_some() && s[0].pressed);
        assert_eq!(s[1], HandSample::default());
        hands[0].ok = 0;
        let s = panel.step(true, 1, head, WIDE, Some(&hands), [0.9, 0.0], &m);
        assert_eq!(s, [HandSample::default(); 2], "an untracked dominant hand has no ray");
    }

    #[test]
    fn the_panel_stays_put_until_the_menu_reopens_or_the_headset_recentres() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let ahead = ([0.0, 1.6, 0.0], FORWARD);
        let turned = ([0.0, 1.6, 0.0], yaw(std::f32::consts::FRAC_PI_2));
        panel.step(true, 1, ahead, WIDE, None, [0.0; 2], &m);
        let first = panel.panel().unwrap();
        panel.step(true, 1, turned, WIDE, None, [0.0; 2], &m);
        assert_eq!(panel.panel().unwrap(), first, "a head turn does not move it");
        panel.step(true, 2, turned, WIDE, None, [0.0; 2], &m);
        assert!(near(panel.panel().unwrap().pos, [-2.0, 1.6, 0.0]), "a recentre places it where the head looks");
        panel.step(false, 2, ahead, WIDE, None, [0.0; 2], &m);
        panel.step(true, 2, ahead, WIDE, None, [0.0; 2], &m);
        assert!(near(panel.panel().unwrap().pos, [0.0, 1.6, -2.0]), "a menu that opens again places it afresh");
    }

    #[test]
    fn a_frame_of_another_shape_resizes_the_panel_in_place() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        panel.step(true, 1, head, WIDE, None, [0.0; 2], &m);
        let pos = panel.panel().unwrap().pos;
        panel.step(true, 1, head, 4.0 / 3.0, None, [0.0; 2], &m);
        let p = panel.panel().unwrap();
        assert_eq!(p.pos, pos);
        assert!((p.height - 1.2).abs() < 1e-5);
    }
}
