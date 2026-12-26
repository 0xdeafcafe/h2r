//! The rendered BSP (docs/apps/studio/bsp-editing.md, "The rendered BSP"):
//! which of the level's structure BSPs the paired game draws, and the
//! switch to another. The game holds one structure BSP at a time (its
//! active BSP, changed in retail by switch volumes and the scripts'
//! `switch_bsp`); Studio's own drawing holds them all. Area selection
//! ([`super::bsp_areas`]) only picks what Studio edits and frames.
//!
//! ```text
//!  pick bsp_03 ──> Queued ──(Play pump: sim.bsp.switch {bsp, queue})──> Loading
//!                                                                         │
//!         the game's status reads at.bsp == 3 <───────────────────────────┘
//!                 │
//!                 └──> frame the camera on bsp_03 (a pick, not the camera's own switch)
//! ```
//!
//! What the game renders is its status's `at.bsp`, read back every poll
//! (`Play::pump_rendered_bsp`), never Studio's guess. In a held game the
//! editor camera crossing into another BSP's bounds switches it
//! ([`camera_bsp`]); while the game plays, its own switch volumes do, and
//! the World offers the switch instead.

use std::sync::Arc;
use std::time::{Duration, Instant};

use map::TagId;

use super::App;

/// How long a switch may take to show in the game's status.
pub const SWITCH_WAIT: Duration = Duration::from_secs(60);
/// The least time between two of the camera's own switches.
const FOLLOW_GAP: Duration = Duration::from_secs(2);

/// One of the scenario's structure BSPs, in block order: the index is the
/// game's.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioBsp {
    pub index: u16,
    pub tag: TagId,
    /// `bsp_02`: the tag name's last part.
    pub name: String,
    /// The bounds of its clusters and instanced geometry, when read.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

/// Who asked for a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The menu, the palette, Level details or `area.render`: the camera
    /// frames the BSP once the game has it.
    Picked,
    /// The editor camera went into the BSP's bounds: it stays where it is.
    Camera,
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
        Self { list: None, live: Live::default(), switch: None, follow: true, offer: None, followed: None, failed: None }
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

/// Whether `p` is inside the bounds, with a margin.
pub(crate) fn inside((min, max): ([f32; 3], [f32; 3]), p: [f32; 3]) -> bool {
    const SLACK: f32 = 0.5;
    (0..3).all(|k| p[k] >= min[k] - SLACK && p[k] <= max[k] + SLACK)
}

/// The BSP the camera at `eye` has gone into: one whose bounds hold it
/// while the rendered one's do not (BSPs overlap where they meet; the
/// rendered one keeps the camera there).
pub fn camera_bsp(list: &[ScenarioBsp], rendered: u16, eye: [f32; 3]) -> Option<u16> {
    let holds = |b: &ScenarioBsp| b.bounds.is_some_and(|bounds| inside(bounds, eye));
    if list.iter().find(|b| b.index == rendered).is_some_and(holds) {
        return None;
    }
    list.iter().find(|b| b.index != rendered && holds(b)).map(|b| b.index)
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
        let list = Arc::new(self.read_scenario_bsps());
        self.areas.rendered.list = Some((rev, list.clone()));
        list
    }

    fn read_scenario_bsps(&mut self) -> Vec<ScenarioBsp> {
        if self.loaded_halo1().is_some() {
            return Vec::new();
        }
        let Some(source) = self.session.source().cloned() else {
            return Vec::new();
        };
        let Ok(mut map) = source.open() else {
            return Vec::new();
        };
        let Ok(tags) = scenario_edit::geometry::scenario_bsps(&mut map) else {
            return Vec::new();
        };
        let named: Vec<(TagId, String)> = tags
            .iter()
            .map(|&tag| {
                let name = map.tag(tag).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("{:08x}", tag.0));
                (tag, geometry_edit::areas::short_name(&name).to_owned())
            })
            .collect();
        let geoms = if named.len() > 1 { self.areas.geoms(&self.session) } else { Arc::default() };
        named
            .into_iter()
            .enumerate()
            .map(|(i, (tag, name))| {
                let bounds = geoms.iter().filter(|g| g.target.tag == tag && g.min[0] <= g.max[0]).fold(None, |acc: Option<([f32; 3], [f32; 3])>, g| {
                    Some(match acc {
                        None => (g.min, g.max),
                        Some((lo, hi)) => (std::array::from_fn(|k| lo[k].min(g.min[k])), std::array::from_fn(|k| hi[k].max(g.max[k]))),
                    })
                });
                ScenarioBsp { index: i as u16, tag, name, bounds }
            })
            .collect()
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
        let name = bsp.name.clone();
        let r = &mut self.areas.rendered;
        r.offer = None;
        if r.shown() == Some(index) && r.switch.is_none() {
            if why == Why::Picked {
                self.frame_bsp(index);
            }
            return;
        }
        if let Some(why_not) = r.refusal() {
            if why == Why::Picked {
                self.frame_bsp(index);
                self.info(format!("Framed {name}; the game can't switch to it: {why_not}"));
            }
            return;
        }
        r.switch = Some(Switch::Queued { to: index, why });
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
        self.areas.rendered.live = live;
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
        let list = self.scenario_bsps();
        let r = &mut self.areas.rendered;
        let into = camera_bsp(&list, rendered, eye).filter(|i| r.failed != Some(*i));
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
    fn the_camera_goes_into_another_bsp_only_once_it_leaves_the_rendered_ones_bounds() {
        let list = [bsp(0, 0.0, 100.0), bsp(1, 90.0, 200.0), bsp(2, 190.0, 300.0)];
        // Inside the rendered BSP, the overlap included: it keeps the camera.
        assert_eq!(camera_bsp(&list, 0, [50.0, 5.0, 5.0]), None);
        assert_eq!(camera_bsp(&list, 0, [95.0, 5.0, 5.0]), None);
        assert_eq!(camera_bsp(&list, 0, [150.0, 5.0, 5.0]), Some(1));
        assert_eq!(camera_bsp(&list, 0, [250.0, 5.0, 5.0]), Some(2));
        // Outside every BSP: no switch.
        assert_eq!(camera_bsp(&list, 0, [500.0, 5.0, 5.0]), None);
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
