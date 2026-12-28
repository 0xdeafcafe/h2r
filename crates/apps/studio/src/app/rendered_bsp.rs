//! The current structure and the paired game's separate read-back.
//! See docs/apps/studio/bsp-editing.md, "The rendered BSP".
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
use map::TagId;

use super::App;

mod list;
pub(crate) mod pictures;
mod follow;
pub use list::ScenarioBsp;

/// How long a switch may take to show in the game's status.
pub const SWITCH_WAIT: Duration = Duration::from_secs(60);

/// Who asked for a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Picked,
    Camera,
    Game,
    Cinematic,
    Selected,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Self::Picked => "picked", Self::Camera => "camera", Self::Game => "game",
            Self::Cinematic => "cinematic", Self::Selected => "selected",
        }
    }
}

/// A switch on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Waiting for the Play pump to send it.
    Queued { to: u16, why: Why },
    /// The game has stored it; waiting for its status to read `to`.
    Loading { to: u16, why: Why, since: Instant },
}

impl Switch {
    pub fn to(self) -> u16 {
        match self {
            Self::Queued { to, .. } | Self::Loading { to, .. } => to,
        }
    }
    pub fn why(self) -> Why {
        match self {
            Self::Queued { why, .. } | Self::Loading { why, .. } => why,
        }
    }
}

/// What the paired game says, set by the Play pump each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// The game runs the open level (paired, loaded, the same map).
    pub on_level: bool,
    /// Its active BSP (`at.bsp`).
    pub bsp: Option<u16>,
    /// Why a switch can't be sent now; `None` when it can.
    pub refusal: Option<String>,
    /// The game is held at rest (`--editor-hold`, not released).
    pub held: bool,
    /// An incompatible or read-only game, as opposed to a load still in progress.
    pub blocked: bool,
}

/// The rendered BSP's state. It survives edits (the World revision):
/// the list is keyed by its own revision.
pub struct RenderedBsp {
    list: Option<(u64, Arc<Vec<ScenarioBsp>>)>,
    has_collision: bool,
    pub current: Option<u16>,
    pub why: Option<Why>,
    pub pinned: Option<u16>,
    tracking: follow::Follow,
    pub live: Live,
    pub switch: Option<Switch>,
    pub open_menu: Option<bool>,
    pub(crate) pictures: pictures::Pictures,
    pub hover: Option<u16>,
    pub only: bool,
    pub follow: bool,
    pub failed: Option<(u16, String)>,
    pub awaiting_frame: Option<(u64, u64)>,
}

impl Default for RenderedBsp {
    fn default() -> Self {
        Self {
            pictures: Default::default(),
            only: false, hover: None, open_menu: None, current: None, why: None, pinned: None,
            tracking: Default::default(), list: None, has_collision: false, live: Live::default(),
            switch: None, follow: true, awaiting_frame: None, failed: None,
        }
    }
}

impl RenderedBsp {
    /// The list as last read (the palette reads it without opening the map).
    pub fn cached(&self) -> Option<&Arc<Vec<ScenarioBsp>>> {
        self.list.as_ref().map(|(_, l)| l)
    }

    /// Why a switch can't be sent now (no game on the level, or what
    /// the Play pump found).
    pub fn refusal(&self) -> Option<String> {
        if !self.live.on_level {
            return Some(self.live.refusal.clone().unwrap_or_else(|| "no game runs this level".to_owned()));
        }
        self.live.refusal.clone()
    }

    /// The BSP the game renders, by its own status.
    pub fn shown(&self) -> Option<u16> {
        self.live.on_level.then_some(self.live.bsp).flatten()
    }

    /// A BSP's name in the list, else its index.
    pub fn name_of(&self, index: u16) -> String {
        self.cached()
            .and_then(|l| l.iter().find(|b| b.index == index))
            .map_or_else(|| format!("BSP {index}"), ScenarioBsp::plain)
    }

    pub fn label(&self) -> String {
        self.current.map_or_else(|| "Structure".into(), |i| self.name_of(i))
    }

    /// One line on where the game stands, for the menu and Level details.
    pub fn status_line(&self) -> String {
        match (self.switch, self.shown()) {
            (Some(s), _) => format!("The game is loading {}", self.name_of(s.to())),
            (None, Some(i)) => format!("The game renders {} (its active BSP, read back)", self.name_of(i)),
            (None, None) if self.live.on_level => "The game has not said which BSP it renders".to_owned(),
            (None, None) => "Studio draws the whole level".to_owned(),
        }
    }

    /// The switch reached the game's status: what to do next.
    fn landed(&mut self) -> Option<Switch> {
        let s = self.switch?;
        (self.shown() == Some(s.to())).then(|| {
            self.switch = None;
            s
        })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The scenario's structure BSPs in the game's order, with the bounds
    /// of their areas, read once a World revision.
    pub fn scenario_bsps(&mut self) -> Arc<Vec<ScenarioBsp>> {
        let rev = self.session.world_rev();
        let ready = self.session.collision().is_some();
        if let Some((at, list)) = &self.areas.rendered.list && *at == rev {
            if self.areas.rendered.has_collision == ready {
                return list.clone();
            }
            // The late bounds belong to this same level. Keep pins and follow.
        } else {
            self.areas.rendered = RenderedBsp::default();
        }
        let list = Arc::new(self.read_structures());
        self.areas.rendered.has_collision = ready;
        self.areas.rendered.list = Some((rev, list.clone()));
        list
    }

    fn read_structures(&self) -> Vec<ScenarioBsp> {
        let Some(scenario) = self.session.scenario() else { return Vec::new() };
        let bounds_of = |n: usize| self.session.collision()?.structure_bounds(n);
        let tags = scenario.structure_bsps().unwrap_or_default();
        let multi = tags.len() > 1;
        let listed = tags.into_iter().enumerate().filter_map(|(n, tag)| {
            let name = scenario.tag_name(tag).map_or_else(|| format!("{:08x}", tag.0), str::to_owned);
            let name = geometry_edit::areas::short_name(&name).to_owned();
            Some(ScenarioBsp { index: u16::try_from(n).ok()?, tag, name, bounds: if multi { bounds_of(n) } else { None } })
        });
        listed.collect()
    }

    /// Frame and hold immediately. The Play pump follows independently.
    pub(super) fn render_bsp(&mut self, index: u16, why: Why) {
        let list = self.scenario_bsps();
        let Some(bsp) = list.iter().find(|b| b.index == index) else {
            self.error(format!("Rendered BSP: the level has {} structure BSPs; there is no BSP {index}", list.len()));
            return;
        };
        let index = bsp.index;
        if why == Why::Picked {
            if self.areas.rendered.live.on_level && !self.areas.rendered.live.held {
                return;
            }
            self.frame_bsp(index);
            let r = &mut self.areas.rendered;
            r.pinned = Some(index);
            r.follow = false;
            r.current = Some(index);
            r.why = Some(why);
            self.session.set_current_bsp(Some(usize::from(index)));
        }
        let r = &mut self.areas.rendered;
        if r.live.held && r.refusal().is_none() && r.shown() != Some(index) && r.switch.is_none() {
            r.switch = Some(Switch::Queued { to: index, why });
        }
    }

    /// Enter at the standing point on the structure's floor. Structures with
    /// no navigable floor still have their original framing.
    pub fn frame_bsp(&mut self, index: u16) -> bool {
        let list = self.scenario_bsps();
        if list.len() > 1 {
            if self.areas.rendered.pictures.pending {
                self.areas.rendered.pictures.entry = Some((index, self.session.camera().eye()));
                return false;
            }
            self.prepare_bsp_map();
            if let Some(part) = self.bsp_atlas().and_then(|a| a.parts.get(usize::from(index)))
                && part.mask.iter().any(|&v| v != 0)
            {
                let (eye, [x, y, z]) = (part.eye, part.forward);
                let camera = self.session.camera_mut();
                camera.exact = None;
                camera.ortho = None;
                camera.yaw = (-y).atan2(-x);
                camera.pitch = (-z).atan2(x.hypot(y));
                camera.distance = 2.;
                camera.target = std::array::from_fn(|k| eye[k] + camera.forward()[k] * camera.distance);
                return true;
            }
        }
        let Some((min, max)) = list.iter().find(|b| b.index == index).and_then(|b| b.bounds) else {
            return false;
        };
        let (centre, distance) = super::bsp_areas::framing(min, max);
        let camera = self.session.camera_mut();
        camera.exact = None;
        camera.target = centre;
        camera.distance = distance;
        true
    }

    /// A later pick supersedes a queued switch. A sent switch must finish
    /// before the next one is sent, even when the eye returns to its start.
    pub(crate) fn rendered_bsp_tick(&mut self, live: Live, now: Instant) {
        self.scenario_bsps();
        self.areas.rendered.live = live;
        self.update_bsp();
        self.areas.rendered.sync_game(now);
    }

    pub(crate) fn rendered_bsp_refused(&mut self, to: u16, why: &str) {
        let r = &mut self.areas.rendered;
        if r.switch.is_some_and(|s| s.to() == to) {
            r.failed = Some((to, why.to_owned()));
            r.switch = None;
        }
    }
}

impl RenderedBsp {
    fn distinguishes_bsps(&self) -> bool {
        (!self.live.on_level || self.live.held) && self.cached().is_some_and(|l| l.len() > 1)
    }

    /// The hover is a preview only. Even in isolation it must be visible.
    pub(crate) fn bsp_look(&self) -> Option<level_picture::BspLook> {
        if !self.distinguishes_bsps() { return None; }
        let here = self.current?;
        let mut look = level_picture::BspLook::default();
        for b in self.cached()?.iter() {
            let i = usize::from(b.index);
            if Some(b.index) == self.hover {
                look.highlight = Some(i);
            } else if b.index == here {
                look.full.push(i);
            } else if !self.only {
                look.faded.push(i);
            }
        }
        Some(look)
    }

    pub fn needs_drawing(&self) -> bool {
        self.live.held && self.live.on_level && (self.distinguishes_bsps() || self.switch.is_some()
            || self.awaiting_frame.is_some() || self.current.is_some() && self.current != self.shown())
    }

    fn sync_game(&mut self, now: Instant) {
        if !self.live.on_level || !self.live.held {
            self.switch = None;
            self.failed = None;
            self.awaiting_frame = None;
            return;
        }
        self.landed();
        if let Some(Switch::Loading { to, since, .. }) = self.switch {
            if now.saturating_duration_since(since) < SWITCH_WAIT { return; }
            self.switch = None;
            self.failed = Some((to, "The game took more than a minute".into()));
        }
        self.switch = None;
        if let (Some(to), Some(reason)) = (self.current, &self.live.refusal)
            && self.shown().is_some_and(|from| from != to)
            && self.live.blocked
        {
            self.failed = Some((to, reason.clone()));
        }
        if self.failed.as_ref().is_some_and(|(to, _)| Some(*to) != self.current || self.current == self.shown()) {
            self.failed = None;
        }
        if self.failed.is_none() && self.live.refusal.is_none()
            && let (Some(to), Some(from), Some(why)) = (self.current, self.shown(), self.why)
            && to != from
        {
            self.switch = Some(Switch::Queued { to, why });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_held_game_switches_and_timeout_needs_a_retry() {
        let mut r = RenderedBsp { current: Some(2), why: Some(Why::Selected), ..Default::default() };
        r.live = Live { on_level: true, bsp: Some(0), ..Default::default() };
        let now = Instant::now();
        r.sync_game(now);
        assert!(r.switch.is_none() && !r.needs_drawing());
        r.live.held = true;
        r.sync_game(now);
        assert!(r.switch.is_some() && r.needs_drawing());
        r.switch = Some(Switch::Loading { to: 2, why: Why::Selected, since: now });
        r.sync_game(now + SWITCH_WAIT);
        assert!(r.failed.is_some() && r.switch.is_none() && r.needs_drawing());
        r.failed = None;
        r.sync_game(now + SWITCH_WAIT);
        assert!(r.switch.is_some());
        r.live.held = false;
        r.sync_game(now + SWITCH_WAIT);
        assert!(r.switch.is_none());
    }

    fn bsp(index: u16, lo: f32, hi: f32) -> ScenarioBsp {
        ScenarioBsp { index, tag: TagId(0xe000_0000 + u32::from(index)), name: format!("bsp_0{index}"), bounds: Some(([lo, 0.0, 0.0], [hi, 10.0, 10.0])) }
    }

    #[test]
    fn bsp_look_preserves_single_levels_and_play_and_previews_isolation() {
        let mut r = RenderedBsp::with_list(vec![bsp(0, 0., 1.)], Live::default());
        r.current = Some(0);
        assert!(r.bsp_look().is_none());
        r.list = Some((1, Arc::new(vec![bsp(0, 0., 1.), bsp(2, 1., 2.)])));
        let look = r.bsp_look().unwrap();
        assert_eq!((look.full, look.faded), (vec![0], vec![2]));
        r.only = true;
        assert!(r.bsp_look().unwrap().faded.is_empty());
        r.hover = Some(2);
        assert_eq!(r.bsp_look().unwrap().highlight, Some(2));
        assert_eq!(r.current, Some(0));
        r.live.on_level = true;
        assert!(r.bsp_look().is_none());
        r.live.held = true;
        assert!(r.needs_drawing());
    }

    #[test]
    fn the_label_follows_studio_while_the_game_catches_up() {
        let mut r = RenderedBsp { list: Some((0, Arc::new(vec![bsp(0, 0.0, 1.0), bsp(2, 1.0, 2.0)]))), ..RenderedBsp::default() };
        r.current = Some(0);
        r.live = Live { on_level: true, bsp: Some(2), ..Live::default() };
        assert_eq!(r.label(), "BSP 00");
        assert!(r.status_line().contains("read back"), "{}", r.status_line());
        r.switch = Some(Switch::Queued { to: 0, why: Why::Picked });
        assert_eq!(r.label(), "BSP 00");
        // The status reads the BSP asked for: the switch is done.
        assert_eq!(r.landed(), None);
        r.live.bsp = Some(0);
        assert_eq!(r.landed(), Some(Switch::Queued { to: 0, why: Why::Picked }));
        assert_eq!(r.label(), "BSP 00");
    }
}

#[cfg(test)]
impl RenderedBsp {
    /// A state with this list read, for the menu's tests.
    pub(crate) fn with_list(list: Vec<ScenarioBsp>, live: Live) -> Self {
        Self { list: Some((0, Arc::new(list))), live, ..Self::default() }
    }
}
