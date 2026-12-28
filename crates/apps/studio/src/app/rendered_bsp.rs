//! The current structure and the paired game's separate read-back.
//! See docs/apps/studio/bsp-editing.md, "The rendered BSP".
use std::sync::Arc;
use std::time::{Duration, Instant};

use map::TagId;

use super::App;

mod list;
mod follow;
pub use list::ScenarioBsp;

/// How long a switch may take to show in the game's status.
pub const SWITCH_WAIT: Duration = Duration::from_secs(60);
/// The least time between two of the camera's own switches.
const FOLLOW_GAP: Duration = Duration::from_secs(2);

/// Who asked for a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The menu, the palette, Level details or `area.render`: the camera
    /// frames the BSP once the game has it.
    Picked,
    /// The editor camera went into the BSP's bounds: it stays where it is.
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
    /// The eye the game's picture is drawn from (`render.view`), when
    /// Studio drives it.
    pub eye: Option<[f32; 3]>,
}

/// The rendered BSP's state. It survives edits (the World revision):
/// the list is keyed by its own revision.
pub struct RenderedBsp {
    list: Option<(u64, Arc<Vec<ScenarioBsp>>)>,
    pub current: Option<u16>,
    pub why: Option<Why>,
    pub pinned: Option<u16>,
    tracking: follow::Follow,
    pub live: Live,
    pub switch: Option<Switch>,
    /// In a held game, switch to the BSP the editor camera goes into.
    pub follow: bool,
    /// Another BSP holds the camera while the game plays: the World
    /// offers to render it.
    pub offer: Option<u16>,
    /// The camera's last own switch, and a BSP it failed to switch to,
    /// so it neither repeats nor retries.
    followed: Option<Instant>,
    failed: Option<u16>,
}

impl Default for RenderedBsp {
    fn default() -> Self {
        Self { current: None, why: None, pinned: None, tracking: Default::default(), list: None, live: Live::default(), switch: None, follow: true, offer: None, followed: None, failed: None }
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
            .map_or_else(|| format!("BSP {index}"), |b| b.name.clone())
    }

    /// The toolbar's words: the switch under way, else what the game
    /// renders, read back.
    pub fn label(&self) -> String {
        match self.switch {
            Some(s) => format!("Loading {}\u{2026}", self.name_of(s.to())),
            None => match self.shown() {
                Some(i) => format!("Rendered BSP: {}", self.name_of(i)),
                None if self.live.on_level => "Rendered BSP: not read".to_owned(),
                None => "Rendered BSP: no game".to_owned(),
            },
        }
    }

    /// One line on where the game stands, for the menu and Level details.
    pub fn status_line(&self) -> String {
        match (self.switch, self.shown()) {
            (Some(s), _) => format!("The game is loading {}", self.name_of(s.to())),
            (None, Some(i)) => format!("The game renders {} (its active BSP, read back)", self.name_of(i)),
            (None, None) if self.live.on_level => "The game has not said which BSP it renders".to_owned(),
            (None, None) => "No game runs this level: ick draws every BSP".to_owned(),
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

impl App {
    /// The scenario's structure BSPs in the game's order, with the bounds
    /// of their areas, read once a World revision.
    pub fn scenario_bsps(&mut self) -> Arc<Vec<ScenarioBsp>> {
        let rev = self.session.world_rev();
        if let Some((at, list)) = &self.areas.rendered.list
            && *at == rev
        {
            return list.clone();
        }
        self.areas.rendered = RenderedBsp::default();
        let list = Arc::new(self.read_structures());
        self.areas.rendered.list = Some((rev, list.clone()));
        list
    }

    fn read_structures(&self) -> Vec<ScenarioBsp> {
        let Some(scenario) = self.session.scenario() else { return Vec::new() };
        let bounds_of = |n: usize| {
            let surfaces = self.session.collision()?.surfaces.iter().filter(|s| s.bsp == n);
            surfaces.flat_map(|s| &s.ring).fold(None, |all: Option<([f32; 3], [f32; 3])>, p| {
                let (min, max) = all.unwrap_or((*p, *p));
                Some((std::array::from_fn(|k| min[k].min(p[k])), std::array::from_fn(|k| max[k].max(p[k]))))
            })
        };
        let tags = scenario.structure_bsps().unwrap_or_default();
        let multi = tags.len() > 1;
        let listed = tags.into_iter().enumerate().filter_map(|(n, tag)| {
            let name = scenario.tag_name(tag).map_or_else(|| format!("{:08x}", tag.0), str::to_owned);
            let name = geometry_edit::areas::short_name(&name).to_owned();
            Some(ScenarioBsp { index: u16::try_from(n).ok()?, tag, name, bounds: if multi { bounds_of(n) } else { None } })
        });
        listed.collect()
    }

    /// Render BSP `index` in the paired game (`AreaAction::Render`): the
    /// Play pump sends the switch and, once the game's status reads it,
    /// the camera frames it. With no game on the level, the camera frames
    /// it and the line says the game is not there to switch.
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
        }
        let r = &mut self.areas.rendered;
        if r.live.held && r.refusal().is_none() && r.shown() != Some(index) && r.switch.is_none() {
            r.switch = Some(Switch::Queued { to: index, why });
        }
    }

    /// Bring the camera round to a BSP's bounds. Returns whether it had
    /// bounds to frame.
    pub fn frame_bsp(&mut self, index: u16) -> bool {
        let list = self.scenario_bsps();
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

    /// The Play pump's frame: the game's read-back is in `live`. A
    /// switch the status shows is done (a pick frames the camera); one
    /// that never shows fails; and the camera in another BSP's bounds
    /// switches a held game or makes the World's offer.
    pub(crate) fn rendered_bsp_tick(&mut self, live: Live, now: Instant) {
        self.scenario_bsps();
        self.areas.rendered.live = live;
        self.update_bsp();
        let r = &mut self.areas.rendered;
        if !r.live.on_level {
            // The game left the level (or was never on it): nothing waits.
            r.switch = None;
            r.offer = None;
            return;
        }
        if let Some(done) = r.landed() {
            let name = r.name_of(done.to());
            if done.why() == Why::Picked {
                self.frame_bsp(done.to());
                self.info(format!("The game renders {name}"));
            }
            return;
        }
        if let Some(Switch::Loading { to, why, since }) = r.switch
            && now.saturating_duration_since(since) >= SWITCH_WAIT
        {
            r.switch = None;
            if why == Why::Camera {
                r.failed = Some(to);
            }
            let name = r.name_of(to);
            self.error(format!(
                "Rendered BSP: the game did not switch to {name} within {} s (its switch point did not come)",
                SWITCH_WAIT.as_secs()
            ));
            return;
        }
        if r.switch.is_some() {
            return;
        }
        let (Some(rendered), Some(eye)) = (r.live.bsp, r.live.eye) else {
            r.offer = None;
            return;
        };
        let into = self.session.collision().and_then(|c| c.locate(eye, Some(usize::from(rendered))))
            .and_then(|at| u16::try_from(at.bsp).ok());
        let r = &mut self.areas.rendered;
        let into = into.filter(|&i| i != rendered && r.failed != Some(i));
        if into.is_none() {
            r.failed = None;
        }
        let auto = r.follow && r.live.held && r.live.refusal.is_none();
        match into {
            Some(i) if auto => {
                r.offer = None;
                if r.followed.is_none_or(|at| now.saturating_duration_since(at) >= FOLLOW_GAP) {
                    r.followed = Some(now);
                    r.switch = Some(Switch::Queued { to: i, why: Why::Camera });
                }
            }
            other => r.offer = other,
        }
    }

    /// The game refused or failed the switch (`sim.bsp.switch`'s error).
    pub(crate) fn rendered_bsp_refused(&mut self, to: u16, why: &str) {
        let r = &mut self.areas.rendered;
        if r.switch.is_some_and(|s| s.to() == to) {
            if r.switch.is_some_and(|s| s.why() == Why::Camera) {
                r.failed = Some(to);
            }
            r.switch = None;
        }
        let name = r.name_of(to);
        self.error(format!("Rendered BSP: the game refused {name}: {why}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bsp(index: u16, lo: f32, hi: f32) -> ScenarioBsp {
        ScenarioBsp { index, tag: TagId(0xe000_0000 + u32::from(index)), name: format!("bsp_0{index}"), bounds: Some(([lo, 0.0, 0.0], [hi, 10.0, 10.0])) }
    }

    #[test]
    fn the_label_reads_what_the_game_renders_and_the_load_under_way() {
        let mut r = RenderedBsp { list: Some((0, Arc::new(vec![bsp(0, 0.0, 1.0), bsp(2, 1.0, 2.0)]))), ..RenderedBsp::default() };
        assert_eq!(r.label(), "Rendered BSP: no game");
        r.live = Live { on_level: true, ..Live::default() };
        assert_eq!(r.label(), "Rendered BSP: not read");
        r.live.bsp = Some(2);
        assert_eq!(r.label(), "Rendered BSP: bsp_02");
        assert!(r.status_line().contains("read back"), "{}", r.status_line());
        r.switch = Some(Switch::Queued { to: 0, why: Why::Picked });
        assert_eq!(r.label(), "Loading bsp_00\u{2026}");
        // The status reads the BSP asked for: the switch is done.
        assert_eq!(r.landed(), None);
        r.live.bsp = Some(0);
        assert_eq!(r.landed(), Some(Switch::Queued { to: 0, why: Why::Picked }));
        assert_eq!(r.label(), "Rendered BSP: bsp_00");
    }
}

#[cfg(test)]
impl RenderedBsp {
    /// A state with this list read, for the menu's tests.
    pub(crate) fn with_list(list: Vec<ScenarioBsp>, live: Live) -> Self {
        Self { list: Some((0, Arc::new(list))), live, ..Self::default() }
    }
}
