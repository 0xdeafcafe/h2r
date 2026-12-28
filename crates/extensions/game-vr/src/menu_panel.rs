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
//! cursor from one filtered hit. It posts that same point with the panel
//! generation. Clients without a cursor field use the host ray. Both feed
//! input::pointer and the normal menu pad tap.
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

fn unit(q: [f32; 4]) -> Option<[f32; 4]> {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length.is_finite() && length > 1e-3).then(|| q.map(|v| v / length))
}

fn aspect_or(aspect: f32, fallback: f32) -> f32 {
    if aspect.is_finite() && aspect > 1e-3 { aspect } else { fallback }
}

fn turn(from: f32, to: f32) -> f32 {
    let d = to - from;
    d.sin().atan2(d.cos())
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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
        if level[0].hypot(level[2]) < 0.1 {
            // Within six degrees of vertical, small tracking errors can
            // reverse the projected gaze. Use the head's up axis instead.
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
            height: width / aspect_or(aspect, DEFAULT_ASPECT),
        }
    }

    /// The panel's heading about +Y (radians).
    fn yaw(&self) -> f32 {
        2.0 * self.quat[1].atan2(self.quat[3])
    }

    /// `t` of the way from `self` to `to`, eased at both ends: the centre in
    /// a line, the heading the short way round, the size `to`'s.
    pub fn glide(&self, to: &Panel, t: f32) -> Panel {
        let e = ease(t);
        let d = turn(self.yaw(), to.yaw());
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
        // Walking through the panel leaves its centre in the gaze cone
        // when the player turns to look back, but the back cannot be hit.
        if dot(to, rotate(self.quat, [0.0, 0.0, 1.0])) >= -1e-6 {
            return false;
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
fn aim_ray(hand: &Hand) -> Option<([f32; 3], [f32; 3])> {
    if hand.ok != 3 || !hand.aim.p.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some((hand.aim.p, rotate(unit(hand.aim.q)?, [0.0, 0.0, -1.0])))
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
    viewer: [f32; 3],
    start: f64,
}

impl Glide {
    /// A turn through 180 degrees must not take the screen through the
    /// viewer's eyes. Ease distance and bearing around the head position
    /// at the start of the glide, keeping a fixed destination.
    fn at(self, t: f32) -> Panel {
        let polar = |p: Panel| {
            let x = self.viewer[0] - p.pos[0];
            let z = self.viewer[2] - p.pos[2];
            (x.hypot(z), x.atan2(z))
        };
        let (r0, a0) = polar(self.from);
        let (r1, a1) = polar(self.to);
        let e = ease(t);
        let radius = r0 + (r1 - r0) * e;
        let mut panel = self.from.glide(&self.to, t);
        // A half-turn's two shortest arcs tie. A rounding difference in
        // quaternion vs position must not send them in opposite directions.
        let arc = turn(a0, a1);
        let arc = if (arc.abs() - std::f32::consts::PI).abs() < 1e-5 {
            arc.abs().copysign(turn(self.from.yaw(), self.to.yaw()))
        } else {
            arc
        };
        let (s, c) = (a0 + arc * e).sin_cos();
        panel.pos[0] = self.viewer[0] - radius * s;
        panel.pos[2] = self.viewer[2] - radius * c;
        panel
    }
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

/// A Quest pointer names the interactive panel it was drawn against.
/// Generation zero explicitly means no interaction, even with live hands.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Posted {
    pub generation: u32,
    pub pointers: [HandSample; HANDS],
    pub press_id: u64,
}

fn next_generation() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).max(1)
}

/// The panel and the trigger's state, kept across samples.
#[derive(Default)]
pub struct MenuPanel {
    placed: Option<Placed>,
    /// Only a release from this tracked controller arms the next press.
    armed: Option<usize>,
    down: bool,
    last_sample: Option<f64>,
    generation: u32,
    receiver: u32,
    dominant_hand: usize,
    last_press: u64,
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
        self.step_posted(screen, epoch, head, aspect, hands, triggers, menu, now_s, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn step_posted(
        &mut self,
        screen: Option<Screen>,
        epoch: u32,
        head: ([f32; 3], [f32; 4]),
        aspect: f32,
        hands: Option<&[Hand; 2]>,
        triggers: [f32; 2],
        menu: &Menu,
        now_s: f64,
        posted: Option<Posted>,
    ) -> [HandSample; HANDS] {
        let Some(screen) = screen else {
            *self = Self::default();
            return Default::default();
        };
        let Some(q) = unit(head.1).filter(|_| head.0.iter().all(|v| v.is_finite())) else {
            *self = Self::default();
            return Default::default();
        };
        let head = (head.0, q);
        let aspect = aspect_or(aspect, self.placed.map_or(DEFAULT_ASPECT, |p| p.panel.width / p.panel.height));
        let recentred = self.placed.is_some_and(|p| p.epoch != epoch);
        let resumed = self.last_sample.replace(now_s).is_some_and(|last| {
            now_s - last > input_hands::hands::HELD_FOR.as_secs_f64()
        });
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
                        p.panel = g.at(t);
                    }
                } else if p.panel.in_view(head.0, head.1, menu.follow_view_deg) {
                    p.out_since = None;
                } else {
                    let since = *p.out_since.get_or_insert(now_s);
                    if now_s - since >= f64::from(menu.follow_delay_s) {
                        p.out_since = None;
                        p.glide = Some(Glide { from: p.panel, to: place(head), viewer: head.0, start: now_s });
                    }
                }
                // A frame of another shape or a live width edit resizes the
                // panel where it stands.
                p.panel.width = width;
                p.panel.height = width / aspect;
            }
            _ => {
                self.generation = 0;
                self.placed = Some(Placed { panel: place(head), epoch, screen, out_since: None, glide: None });
                self.disarm();
            }
        }
        let placed = self.placed.expect("placed above");
        let mut out = [HandSample::default(); HANDS];
        let d = Self::dominant(menu);
        let trigger = triggers[d];
        if screen == Screen::Cinema || placed.glide.is_some() {
            self.generation = 0;
            self.disarm();
            return out;
        }
        let receiver = crate::pointer_cursor::receiver_generation();
        if self.generation == 0 || resumed || self.receiver != receiver || self.dominant_hand != d {
            self.generation = next_generation();
            self.receiver = receiver;
            self.dominant_hand = d;
            self.last_press = 0;
            self.disarm();
        }
        if !(0.0..=1.0).contains(&trigger) {
            self.disarm();
            return out;
        }
        let Some((origin, dir)) = hands.and_then(|h| aim_ray(&h[d])) else {
            self.disarm();
            return out;
        };
        if let Some(post) = posted {
            self.disarm();
            if post.generation == self.generation {
                let mut point = post.pointers[d];
                if point.pos.is_some_and(|p| p.iter().all(|v| (0.0..=1.0).contains(v))) {
                    // A lost HTTP answer can put the same edge on a later pose.
                    point.pressed &= post.press_id > self.last_press;
                    if point.pressed {
                        self.last_press = post.press_id;
                    }
                    out[d] = point;
                }
            }
            return out;
        }
        if resumed || self.armed != Some(d) {
            self.disarm();
        }
        let hit = placed.panel.hit(origin, dir);
        let mut pressed = false;
        if trigger <= menu.trigger_release {
            self.armed = Some(d);
            self.down = false;
        } else if self.armed == Some(d) && (self.down || trigger >= menu.trigger_press) {
            if hit.is_some() {
                pressed = !self.down;
                self.down = true;
            } else {
                // A pull outside the panel cannot drag a click onto it.
                self.disarm();
            }
        }
        // An empty sample clears any queued press from the old space.
        if !recentred && !resumed {
            out[d] = HandSample { pos: hit, down: self.down, pressed };
        }
        out
    }

    fn disarm(&mut self) {
        self.armed = None;
        self.down = false;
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

/// A playing movie covers any underlying menu. The main menu itself
/// runs a cinematic director even before the cursor appears.
/// Prefer its mode over both flags, including when immersive menus are on:
/// never click through an invisible flat panel in that view.
fn view_screen(movie: bool, main_menu: bool, panel: bool, menu_up: bool, cinematic: bool) -> Option<Screen> {
    if movie {
        Some(Screen::Cinema)
    } else if main_menu {
        panel.then_some(Screen::Menu)
    } else {
        screen_of(menu_up, cinematic)
    }
}

/// What the game shows now: the main menu, other UI, or a held cinematic.
pub fn screen_now() -> Option<Screen> {
    #[cfg(feature = "gpu")]
    let (movie, main_menu, cinematic) = (
        native_render::immersive::movie(),
        native_render::immersive::main_menu(),
        native_render::immersive::cinematic(),
    );
    #[cfg(not(feature = "gpu"))]
    let (movie, main_menu, cinematic) = (false, false, false);
    view_screen(movie, main_menu, vr_tuning::get().menu.panel, input::pointer::menu_up(), cinematic)
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<timeline::host_clock::Instant> = std::sync::OnceLock::new();
    START.get_or_init(timeline::host_clock::Instant::now).elapsed().as_secs_f64()
}

/// One headset sample through the process's panel ([`MenuPanel::step`]),
/// with the tuning in force. `extent` is the headset's per-eye size, whose
/// shape the frame is drawn in.
pub(crate) fn drive(
    screen: Option<Screen>,
    epoch: u32,
    head: ([f32; 3], [f32; 4]),
    extent: [u32; 2],
    hands: Option<&[Hand; 2]>,
    triggers: [f32; 2],
    posted: Option<Posted>,
) -> [HandSample; HANDS] {
    // An omitted extent keeps the current shape during tracking recovery.
    let aspect = if extent[1] > 0 { extent[0] as f32 / extent[1] as f32 } else { 0.0 };
    let menu = vr_tuning::get().menu;
    let mut guard = state();
    let result = guard.get_or_insert_with(MenuPanel::default).step_posted(
        screen, epoch, head, aspect, hands, triggers, &menu, clock(), posted,
    );
    crate::pointer_cursor::set_panel_hand(
        (screen == Some(Screen::Menu)).then_some(MenuPanel::dominant(&menu) as u8),
    );
    result
}

/// The panel in force; `None` with nothing to show.
pub fn current() -> Option<Panel> {
    state().as_ref().and_then(MenuPanel::panel)
}

/// Drops the panel (the headset stopped or went away).
pub fn reset() {
    *state() = None;
    crate::pointer_cursor::set_panel_hand(None);
}

/// The `x-h2-panel` answer header line the headset draws the panel from:
/// centre (3), orientation x y z w (4), width and height (metres), the laser's
/// thickness and its dot's diameter (metres; 0 and 0 for a cutscene's screen,
/// which has no laser), and the laser's hand (0 left, 1 right). Empty unless
/// the game shows a menu or a cutscene right now and the panel in force is
/// for it; the headset then shows its own screen.
pub fn header() -> String {
    header_and_species().0
}

/// The artwork and x-h2-cursor must use the same profile sample. Release
/// the panel lock before the sender asks for any package pictures.
pub(crate) fn header_and_species() -> (String, Option<bool>) {
    let screen = screen_now();
    let guard = state();
    let Some(m) = guard.as_ref() else { return (String::new(), None) };
    let (Some(p), Some(shown)) = (m.panel(), m.screen()) else { return (String::new(), None) };
    if screen != Some(shown) {
        return (String::new(), None);
    }
    let menu = vr_tuning::get().menu;
    let (ray, dot) = if shown == Screen::Menu { (menu.ray_width_m, menu.dot_m) } else { (0.0, 0.0) };
    let v = [
        p.pos[0], p.pos[1], p.pos[2], p.quat[0], p.quat[1], p.quat[2], p.quat[3], p.width, p.height,
        ray, dot, MenuPanel::dominant(&menu) as f32,
    ];
    let v: Vec<String> = v.iter().map(|x| format!("{x:.5}")).collect();
    let mut answer = format!("x-h2-panel: {}\r\n", v.join(","));
    if shown == Screen::Menu && m.generation != 0 && m.dominant_hand == MenuPanel::dominant(&menu)
        && m.receiver == crate::pointer_cursor::receiver_generation() && input::pointer::menu_up()
    {
        let covenant = crate::pointer_cursor::covenant();
        answer.push_str(&format!(
            "x-h2-cursor: {},{},{},{},{},{},{},{},{},{}\r\n",
            m.generation, u8::from(covenant), menu.cursor_deg,
            menu.smooth_ms, menu.fast_dps, menu.press_hold_ms, menu.trigger_press,
            menu.trigger_release, menu.resume_deg, menu.stick_threshold,
        ));
        return (answer, Some(covenant));
    }
    (answer, None)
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
    fn only_the_drawn_point_of_the_current_hand_and_panel_can_click() {
        let mut panel = MenuPanel::default();
        let mut menu = Menu::default();
        let hands = [hand([0.0; 3]), hand([0.0; 3])];
        let head = ([0.0; 3], FORWARD);
        let point = HandSample { pos: Some([0.5, 0.41667]), pressed: true, down: false };
        let step = |p: &mut MenuPanel, m: &Menu, epoch, generation| {
            let post = Posted { generation, pointers: [point; 2], press_id: 7 };
            p.step_posted(M, epoch, head, WIDE, Some(&hands), [0.0; 2], m, 0.0, Some(post))
        };
        let empty = [HandSample::default(); 2];
        assert_eq!(step(&mut panel, &menu, 1, 0), empty);
        let id = panel.generation;
        assert_eq!(step(&mut panel, &menu, 1, id), [HandSample::default(), point]);
        assert!(!step(&mut panel, &menu, 1, id)[1].pressed);
        menu.dominant_left = true;
        assert_eq!(step(&mut panel, &menu, 1, id), empty);
        let left = panel.generation;
        assert_eq!(step(&mut panel, &menu, 1, left), [point, HandSample::default()]);
        assert_eq!(step(&mut panel, &menu, 2, left), empty);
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
        for angle in [-91.0f32, -89.0, 89.0, 91.0] {
            let p = Panel::place([0.0, 1.6, 0.0], pitch(angle.to_radians()), WIDE, &m);
            assert!(near(p.pos, [0.0, 1.4, -2.0]), "no reversal near vertical at {angle}");
        }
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
        panel.step(M, 1, head, WIDE, Some(&hands), [0.0; 2], &m, 0.0);
        let s = panel.step(M, 1, head, WIDE, Some(&hands), [0.9, 0.9], &m, 0.0);
        assert!(s[0].pos.is_some() && s[0].pressed);
        assert_eq!(s[1], HandSample::default());
        hands[0].ok = 0;
        let s = panel.step(M, 1, head, WIDE, Some(&hands), [0.9, 0.0], &m, 0.0);
        assert_eq!(s, [HandSample::default(); 2], "an untracked dominant hand has no ray");
    }

    #[test]
    fn a_held_trigger_cannot_cross_screens_or_a_recentering() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        let hands = [hand(head.0); 2];
        let mut step = |screen, epoch, rt| {
            panel.step(screen, epoch, head, WIDE, Some(&hands), [0.0, rt], &m, 0.0)[1]
        };
        for (screen, epoch) in [(None, 1), (C, 1), (M, 2)] {
            step(screen, epoch, 1.0);
            let hover = step(M, epoch, 1.0);
            assert!(hover.pos.is_some() && !hover.down && !hover.pressed);
            assert!(!step(M, epoch, 0.5).down, "release threshold is required");
            step(M, epoch, m.trigger_release);
            assert!(step(M, epoch, m.trigger_press).pressed);
            assert!(!step(M, epoch, 1.0).pressed);
        }
    }

    #[test]
    fn losing_a_hand_pad_or_ray_cancels_the_hold_until_a_tracked_release() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let head = ([0.0, 1.6, 0.0], FORWARD);
        let aim = hand(head.0);
        let off = hand([2.0, 1.6, 0.0]);
        let mut bad = aim;
        bad.aim.q = [0.0; 4];
        let mut step = |right, rt, time| {
            panel.step(M, 1, head, WIDE, Some(&[aim, right]), [0.0, rt], &m, time)[1]
        };
        for (right, rt) in [(Hand::untracked(), 0.0), (bad, 0.0), (aim, f32::NAN), (off, 1.0)] {
            step(aim, 0.0, 0.0);
            assert!(step(aim, 1.0, 0.0).pressed);
            assert_eq!(step(right, rt, 0.0), HandSample::default());
            let back = step(aim, 1.0, 0.0);
            assert!(back.pos.is_some() && !back.down && !back.pressed);
        }
        step(aim, 0.0, 0.0);
        assert_eq!(step(aim, 1.0, 1.1), HandSample::default(), "producer timed out");
        assert!(!step(aim, 1.0, 1.2).down);
        step(aim, 0.0, 1.3);
        assert!(step(aim, 1.0, 1.4).pressed);
    }

    #[test]
    fn switching_the_pointer_hand_requires_its_own_release() {
        let head = ([0.0, 1.6, 0.0], FORWARD);
        let hands = [hand(head.0); 2];
        let mut panel = MenuPanel::default();
        let mut step = |dominant_left, triggers| {
            let m = Menu { dominant_left, ..Menu::default() };
            panel.step(M, 1, head, WIDE, Some(&hands), triggers, &m, 0.0)
        };
        step(false, [0.0; 2]);
        assert!(step(false, [1.0; 2])[1].pressed);
        assert!(!step(true, [1.0; 2])[0].down);
        step(true, [0.0; 2]);
        assert!(step(true, [1.0; 2])[0].pressed);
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
        for missing in [0.0, f32::NAN, f32::INFINITY] {
            panel.step(M, 1, head, missing, None, [0.0; 2], &m, 0.0);
            assert!((panel.panel().unwrap().height - p.height).abs() < 1e-5);
        }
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
        assert!((mid.pos[0].hypot(mid.pos[2]) - m.distance_m).abs() < 1e-4, "stays clear of the viewer");
        let normal = rotate(mid.quat, [0.0, 0.0, 1.0]);
        assert!(dot(normal, mid.pos) < -1.99, "faces the viewer throughout a half-turn");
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
    fn a_recentering_cancels_the_glide_and_uses_the_new_coordinate_space() {
        let m = Menu::default();
        let mut panel = MenuPanel::default();
        let ahead = ([0.0, 1.6, 0.0], FORWARD);
        let behind = ([0.0, 1.6, 0.0], yaw(std::f32::consts::PI));
        let new = ([2.0, 1.7, 0.0], FORWARD);
        panel.step(M, 1, ahead, WIDE, None, [0.0; 2], &m, 0.0);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 0.1);
        panel.step(M, 1, behind, WIDE, None, [0.0; 2], &m, 1.7);
        assert!(panel.placed.unwrap().glide.is_some());
        for time in [1.8, 2.5] {
            panel.step(M, 2, new, WIDE, None, [0.0; 2], &m, time);
            assert!(near(panel.panel().unwrap().pos, [2.0, 1.7, -2.0]));
        }
        // Having walked past the panel, looking straight at its back
        // must also let it follow. The laser cannot hit that side.
        let p = panel.panel().unwrap();
        assert!(!p.in_view([2.0, 1.7, -3.0], behind.1, m.follow_view_deg));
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
        assert_eq!(view_screen(false, true, true, false, true), M, "menu director before a pointer");
        assert_eq!(view_screen(false, true, true, false, false), M);
        assert_eq!(view_screen(false, true, false, true, true), None, "no invisible panel in an immersive menu");
        assert_eq!(view_screen(false, false, false, true, true), M, "pause still has a panel");
        assert_eq!(view_screen(true, true, true, true, false), C, "attract movie over a menu");
        assert_eq!(view_screen(true, true, false, true, true), C, "movie over an immersive menu");
    }
}
