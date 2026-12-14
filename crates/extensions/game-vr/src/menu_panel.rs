//! The menu panel: in VR a menu is a flat panel standing in the world,
//! showing the menu frame, with a laser pointer from a controller
//! (docs/extensions/game/vr-menu-panel.md).
//!
//! The panel is placed in the head's gaze (its level heading, its eye height)
//! when a menu opens and when the headset recentres (its epoch changes). A
//! panel that stays out of view for `menu.follow_delay_s` glides back in front
//! of the head over `menu.follow_glide_s`. A cutscene plays on the same kind of
//! screen, `menu.cinema_distance_m` ahead, with the same follow rule and no
//! laser ([`Screen`]). The panel lives in the headset's
//! LOCAL space, the space the hands and the head are posted in. The headset
//! draws the panel with the menu frame as its texture where the host says
//! (the `x-h2-panel` answer header, [`header`]) and draws the laser and its
//! dot from its own controller poses. The host does the hit test: the ray's
//! hit is the pointer's position in the frame (0..1 from the top left), fed
//! through `input::pointer` as a hand sample, the same path the PC cursor
//! takes; the trigger is the click, and the stick keeps navigating through
//! the pad.
//!
//! Tuning: `vr_tuning::Menu`.

use std::sync::Mutex;

use ::vr_tuning::{self, Menu};
use input_hands::hands::Hand;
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
        Self::place_at(head_p, head_q, aspect, menu.distance_m, menu.drop_m, menu.width_m)
    }

    /// A cutscene's screen: `menu.cinema_distance_m` ahead at eye height,
    /// `menu.cinema_width_m` wide.
    pub fn place_cinema(head_p: [f32; 3], head_q: [f32; 4], aspect: f32, menu: &Menu) -> Self {
        Self::place_at(head_p, head_q, aspect, menu.cinema_distance_m, 0.0, menu.cinema_width_m)
    }

    fn place_at(head_p: [f32; 3], head_q: [f32; 4], aspect: f32, distance: f32, drop: f32, width: f32) -> Self {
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
                head_p[0] + level[0] * distance,
                head_p[1] - drop,
                head_p[2] + level[2] * distance,
            ],
            quat: [0.0, s, 0.0, c],
            width,
            height: width / aspect.max(1e-3),
        }
    }

    /// The panel's heading about +Y (radians).
    fn yaw(&self) -> f32 {
        2.0 * self.quat[1].atan2(self.quat[3])
    }

    /// `t` of the way from `self` to `to`, eased at both ends: the centre in
    /// a line, the heading the short way round, the size `to`'s.
    pub fn glide(&self, to: &Panel, t: f32) -> Panel {
        let t = t.clamp(0.0, 1.0);
        let e = t * t * (3.0 - 2.0 * t);
        let pi = std::f32::consts::PI;
        let mut d = (to.yaw() - self.yaw()) % (2.0 * pi);
        if d > pi {
            d -= 2.0 * pi;
        } else if d < -pi {
            d += 2.0 * pi;
        }
        let (s, c) = ((self.yaw() + d * e) * 0.5).sin_cos();
        Panel {
            pos: std::array::from_fn(|i| self.pos[i] + (to.pos[i] - self.pos[i]) * e),
            quat: [0.0, s, 0.0, c],
            width: to.width,
            height: to.height,
        }
    }

    /// Whether the panel's centre is within `half_deg` of where the head faces.
    pub fn in_view(&self, head_p: [f32; 3], head_q: [f32; 4], half_deg: f32) -> bool {
        let fwd = rotate(head_q, [0.0, 0.0, -1.0]);
        let to = [self.pos[0] - head_p[0], self.pos[1] - head_p[1], self.pos[2] - head_p[2]];
        let len = dot(to, to).sqrt();
        if len < 1e-6 {
            return true;
        }
        dot(fwd, to) / len >= half_deg.to_radians().cos()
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

/// What the panel shows: a menu (with the laser) or a cutscene (a screen,
/// no laser).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Menu,
    Cinema,
}

/// A glide back in front of the head, from `from` to `to`, begun at `start`.
#[derive(Clone, Copy)]
struct Glide {
    from: Panel,
    to: Panel,
    start: f64,
}

#[derive(Clone, Copy)]
struct Placed {
    panel: Panel,
    epoch: u32,
    screen: Screen,
    /// Since when the panel's centre has been out of view.
    out_since: Option<f64>,
    glide: Option<Glide>,
}

/// The panel and the trigger's state, kept across samples.
#[derive(Default)]
pub struct MenuPanel {
    placed: Option<Placed>,
    down: [bool; HANDS],
}

impl MenuPanel {
    /// The index of the controller the laser comes from.
    pub fn dominant(menu: &Menu) -> usize {
        usize::from(!menu.dominant_left)
    }

    /// One headset sample at `now_s` seconds. With nothing to show the panel
    /// is dropped. A screen that has just come up, or a recentre (a new
    /// `epoch`), places the panel in the head's gaze; a panel out of view for
    /// `menu.follow_delay_s` glides back there over `menu.follow_glide_s`.
    /// The answer is each hand's ray as a hand sample: on a menu the
    /// dominant hand's hit and trigger, nothing for the other, and nothing
    /// at all on a cutscene.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        screen: Option<Screen>,
        epoch: u32,
        head: ([f32; 3], [f32; 4]),
        aspect: f32,
        hands: Option<&[Hand; 2]>,
        triggers: [f32; 2],
        menu: &Menu,
        now_s: f64,
    ) -> [HandSample; HANDS] {
        let Some(screen) = screen else {
            *self = Self::default();
            return Default::default();
        };
        let place = |head: ([f32; 3], [f32; 4])| match screen {
            Screen::Menu => Panel::place(head.0, head.1, aspect, menu),
            Screen::Cinema => Panel::place_cinema(head.0, head.1, aspect, menu),
        };
        let width = match screen {
            Screen::Menu => menu.width_m,
            Screen::Cinema => menu.cinema_width_m,
        };
        match self.placed.as_mut() {
            Some(p) if p.epoch == epoch && p.screen == screen => {
                if let Some(g) = p.glide {
                    let t = ((now_s - g.start) / f64::from(menu.follow_glide_s.max(1e-3))) as f32;
                    if t >= 1.0 {
                        p.panel = g.to;
                        p.glide = None;
                    } else {
                        p.panel = g.from.glide(&g.to, t);
                    }
                } else if p.panel.in_view(head.0, head.1, menu.follow_view_deg) {
                    p.out_since = None;
                } else {
                    let since = *p.out_since.get_or_insert(now_s);
                    if now_s - since >= f64::from(menu.follow_delay_s) {
                        p.out_since = None;
                        p.glide = Some(Glide { from: p.panel, to: place(head), start: now_s });
                    }
                }
                // A frame of another shape or a live width edit resizes the
                // panel where it stands.
                p.panel.width = width;
                p.panel.height = width / aspect.max(1e-3);
            }
            _ => {
                self.placed = Some(Placed { panel: place(head), epoch, screen, out_since: None, glide: None });
            }
        }
        let panel = self.placed.expect("placed above").panel;
        if screen == Screen::Cinema {
            self.down = [false; HANDS];
            return Default::default();
        }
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
        self.placed.map(|p| p.panel)
    }

    /// What the panel in force shows.
    pub fn screen(&self) -> Option<Screen> {
        self.placed.map(|p| p.screen)
    }
}

static STATE: Mutex<Option<MenuPanel>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<MenuPanel>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a sample shows: a menu when one is up, else a cutscene when one
/// plays, else nothing.
pub fn screen_of(menu_up: bool, cinematic: bool) -> Option<Screen> {
    if menu_up {
        Some(Screen::Menu)
    } else if cinematic {
        Some(Screen::Cinema)
    } else {
        None
    }
}

/// What the game shows now: the menu state and the cinematic byte.
pub fn screen_now() -> Option<Screen> {
    #[cfg(feature = "gpu")]
    let cinematic = native_render::immersive::cinematic();
    #[cfg(not(feature = "gpu"))]
    let cinematic = false;
    screen_of(input::pointer::menu_up(), cinematic)
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<timeline::host_clock::Instant> = std::sync::OnceLock::new();
    START.get_or_init(timeline::host_clock::Instant::now).elapsed().as_secs_f64()
}

/// One headset sample through the process's panel ([`MenuPanel::step`]),
/// with the tuning in force. `extent` is the headset's per-eye size, whose
/// shape the frame is drawn in.
pub fn drive(
    screen: Option<Screen>,
    epoch: u32,
    head: ([f32; 3], [f32; 4]),
    extent: [u32; 2],
    hands: Option<&[Hand; 2]>,
    triggers: [f32; 2],
) -> [HandSample; HANDS] {
    let aspect = if extent[0] > 0 && extent[1] > 0 { extent[0] as f32 / extent[1] as f32 } else { DEFAULT_ASPECT };
    state().get_or_insert_with(MenuPanel::default).step(screen, epoch, head, aspect, hands, triggers, &vr_tuning::get().menu, clock())
}

/// The panel in force; `None` with nothing to show.
pub fn current() -> Option<Panel> {
    state().as_ref().and_then(MenuPanel::panel)
}

/// Drops the panel (the headset stopped or went away).
pub fn reset() {
    *state() = None;
}

/// The `x-h2-panel` answer header line the headset draws the panel from:
/// centre (3), orientation x y z w (4), width and height (metres), the laser's
/// thickness and its dot's diameter (metres; 0 and 0 for a cutscene's screen,
/// which has no laser), and the laser's hand (0 left, 1 right). Empty unless
/// the game shows a menu or a cutscene right now and the panel in force is
/// for it; the headset then shows its own screen.
pub fn header() -> String {
    header_for(screen_now())
}

fn header_for(screen: Option<Screen>) -> String {
    let guard = state();
    let Some(m) = guard.as_ref() else { return String::new() };
    let (Some(p), Some(shown)) = (m.panel(), m.screen()) else { return String::new() };
    if screen != Some(shown) {
        return String::new();
    }
    let menu = vr_tuning::get().menu;
    let (ray, dot) = if shown == Screen::Menu { (menu.ray_width_m, menu.dot_m) } else { (0.0, 0.0) };
    let v = [
        p.pos[0], p.pos[1], p.pos[2], p.quat[0], p.quat[1], p.quat[2], p.quat[3], p.width, p.height,
        ray, dot, MenuPanel::dominant(&menu) as f32,
    ];
    let v: Vec<String> = v.iter().map(|x| format!("{x:.5}")).collect();
    format!("x-h2-panel: {}\r\n", v.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_hands::hands::Pose;

    const FORWARD: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const WIDE: f32 = 16.0 / 9.0;
    const M: Option<Screen> = Some(Screen::Menu);
    const C: Option<Screen> = Some(Screen::Cinema);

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

    /// The headset's laser maths (`xm_panel_ray`, ship/platform/quest
    /// `xrmath_test.c`) is tested on this same fixture: the dot it draws and
    /// the position the game hits are one place.
    #[test]
    fn the_headsets_laser_fixture_hits_where_the_dot_is_drawn() {
        let p = Panel { pos: [0.0, 1.6, -2.0], quat: [0.0, 0.0, 0.0, 1.0], width: 1.6, height: 0.9 };
        let h = p.hit([0.4, 1.8, 0.0], [0.0, 0.0, -1.0]).unwrap();
        assert!((h[0] - 0.75).abs() < 1e-5 && (h[1] - (0.5 - 0.2 / 0.9)).abs() < 1e-5, "{h:?}");
        assert!(p.hit([0.9, 1.6, 0.0], [0.0, 0.0, -1.0]).is_none(), "off the right edge");
        assert!(p.hit([0.0, 1.6, 0.0], rotate([0.0, 1.0, 0.0, 0.0], [0.0, 0.0, -1.0])).is_none(), "aimed away");
        let turned = Panel { pos: [-2.0, 1.6, 0.0], quat: yaw(std::f32::consts::FRAC_PI_2), ..p };
        let h = turned.hit([0.0, 1.6, 0.0], rotate(yaw(std::f32::consts::FRAC_PI_2), [0.0, 0.0, -1.0])).unwrap();
        assert!((h[0] - 0.5).abs() < 1e-4, "{h:?}");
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
        let mut step = |up: bool, rt| panel.step(up.then_some(Screen::Menu), 1, head, WIDE, Some(&hands), [1.0, rt], &m, 0.0);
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
        let s = panel.step(M, 1, head, WIDE, Some(&hands), [0.9, 0.9], &m, 0.0);
        assert!(s[0].pos.is_some() && s[0].pressed);
        assert_eq!(s[1], HandSample::default());
        hands[0].ok = 0;
        let s = panel.step(M, 1, head, WIDE, Some(&hands), [0.9, 0.0], &m, 0.0);
        assert_eq!(s, [HandSample::default(); 2], "an untracked dominant hand has no ray");
    }

    #[test]
    fn the_panel_stays_put_until_the_menu_reopens_or_the_headset_recentres() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let ahead = ([0.0, 1.6, 0.0], FORWARD);
        let turned = ([0.0, 1.6, 0.0], yaw(std::f32::consts::FRAC_PI_2));
        panel.step(M, 1, ahead, WIDE, None, [0.0; 2], &m, 0.0);
        let first = panel.panel().unwrap();
        panel.step(M, 1, turned, WIDE, None, [0.0; 2], &m, 0.0);
        assert_eq!(panel.panel().unwrap(), first, "a head turn does not move it");
        panel.step(M, 2, turned, WIDE, None, [0.0; 2], &m, 0.0);
        assert!(near(panel.panel().unwrap().pos, [-2.0, 1.6, 0.0]), "a recentre places it where the head looks");
        panel.step(None, 2, ahead, WIDE, None, [0.0; 2], &m, 0.0);
        panel.step(M, 2, ahead, WIDE, None, [0.0; 2], &m, 0.0);
        assert!(near(panel.panel().unwrap().pos, [0.0, 1.6, -2.0]), "a menu that opens again places it afresh");
    }

    #[test]
    fn a_frame_of_another_shape_resizes_the_panel_in_place() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        panel.step(M, 1, head, WIDE, None, [0.0; 2], &m, 0.0);
        let pos = panel.panel().unwrap().pos;
        panel.step(M, 1, head, 4.0 / 3.0, None, [0.0; 2], &m, 0.0);
        let p = panel.panel().unwrap();
        assert_eq!(p.pos, pos);
        assert!((p.height - 1.2).abs() < 1e-5);
    }

    #[test]
    fn a_menu_opens_where_the_head_looks_not_where_it_was() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let right = ([1.0, 1.7, 0.5], yaw(-std::f32::consts::FRAC_PI_2));
        panel.step(M, 1, right, WIDE, None, [0.0; 2], &m, 0.0);
        assert!(near(panel.panel().unwrap().pos, [3.0, 1.7, 0.5]), "{:?}", panel.panel().unwrap().pos);
    }

    #[test]
    fn a_panel_out_of_view_waits_then_glides_back_in_front() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let ahead = ([0.0, 1.6, 0.0], FORWARD);
        let behind = ([0.0, 1.6, 0.0], yaw(std::f32::consts::PI));
        panel.step(M, 1, ahead, WIDE, None, [0.0; 2], &m, 10.0);
        let first = panel.panel().unwrap();
        // Turned round: out of view, but not for long enough yet.
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 10.1);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 11.5);
        assert_eq!(panel.panel().unwrap(), first, "1.4 s out of view moves nothing");
        // A glance back in view restarts the wait.
        panel.step(M, 1, ahead, WIDE, None, [0.0; 2], &m, 11.6);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 11.7);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 13.1);
        assert_eq!(panel.panel().unwrap(), first, "the glance reset the clock");
        // 1.5 s out of view: the glide begins, eased over 0.4 s.
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 13.25);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 13.45);
        let mid = panel.panel().unwrap();
        assert!(mid != first, "the glide has begun");
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 13.8);
        assert!(near(panel.panel().unwrap().pos, [0.0, 1.6, 2.0]), "{:?}", panel.panel().unwrap().pos);
        assert!(near(rotate(panel.panel().unwrap().quat, [0.0, 0.0, 1.0]), [0.0, 0.0, -1.0]), "faces the head");
        assert!(panel.panel().unwrap().in_view(behind.0, behind.1, 35.0));
        // In view now: it stays.
        let landed = panel.panel().unwrap();
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 20.0);
        assert_eq!(panel.panel().unwrap(), landed);
    }

    #[test]
    fn a_glide_is_eased_and_turns_the_short_way() {
        let m = Menu::default();
        let a = Panel::place([0.0, 1.6, 0.0], yaw(0.1), WIDE, &m);
        let b = Panel::place([0.0, 1.6, 0.0], yaw(-0.1 + std::f32::consts::TAU - 0.0), WIDE, &m);
        assert!(near(a.glide(&b, 0.0).pos, a.pos));
        assert!(near(a.glide(&b, 1.0).pos, b.pos));
        let q = a.glide(&b, 0.25);
        let linear = [a.pos[0] + (b.pos[0] - a.pos[0]) * 0.25, a.pos[2] + (b.pos[2] - a.pos[2]) * 0.25];
        assert!((q.pos[0] - a.pos[0]).abs() < (linear[0] - a.pos[0]).abs() + 1e-6, "slow at the start");
        // Opposite yaws +-0.1 differ by 0.2 rad the short way.
        let mid = a.glide(&b, 0.5);
        assert!(mid.yaw().abs() < 1e-3, "{}", mid.yaw());
    }

    #[test]
    fn a_cutscene_plays_on_a_big_screen_ahead_at_eye_height_with_no_laser() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.5, 0.0], yaw(std::f32::consts::FRAC_PI_2));
        let hands = [hand([0.0, 1.0, 0.0]), hand([0.0, 1.5, 0.0])];
        let s = panel.step(C, 1, head, WIDE, Some(&hands), [1.0, 1.0], &m, 0.0);
        assert_eq!(s, [HandSample::default(); 2], "a cutscene has no pointer");
        let p = panel.panel().unwrap();
        assert!(near(p.pos, [-3.0, 1.5, 0.0]), "{:?}", p.pos);
        assert!((p.width - 5.0).abs() < 1e-6 && (p.height - 5.0 * 9.0 / 16.0).abs() < 1e-4);
        assert_eq!(panel.screen(), Some(Screen::Cinema));
        // A menu over the cutscene places a menu panel afresh, and it is
        // the other way round when the menu closes.
        panel.step(M, 1, head, WIDE, None, [0.0; 2], &m, 1.0);
        assert!(near(panel.panel().unwrap().pos, [-2.0, 1.5, 0.0]));
        panel.step(C, 1, head, WIDE, None, [0.0; 2], &m, 2.0);
        assert!(near(panel.panel().unwrap().pos, [-3.0, 1.5, 0.0]));
        // The cutscene screen follows the gaze by the same rule.
        let behind = ([0.0, 1.5, 0.0], yaw(-std::f32::consts::FRAC_PI_2));
        panel.step(C, 1, behind, WIDE, None, [0.0; 2], &m, 3.0);
        panel.step(C, 1, behind, WIDE, None, [0.0; 2], &m, 4.5);
        panel.step(C, 1, behind, WIDE, None, [0.0; 2], &m, 5.0);
        assert!(near(panel.panel().unwrap().pos, [3.0, 1.5, 0.0]), "{:?}", panel.panel().unwrap().pos);
    }

    #[test]
    fn the_screen_is_a_menu_first_then_a_cutscene_then_nothing() {
        assert_eq!(screen_of(true, true), Some(Screen::Menu));
        assert_eq!(screen_of(false, true), Some(Screen::Cinema));
        assert_eq!(screen_of(true, false), Some(Screen::Menu));
        assert_eq!(screen_of(false, false), None);
    }
}
