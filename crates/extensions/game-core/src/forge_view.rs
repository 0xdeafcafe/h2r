//! What the rules and the Forge read of each other without naming each
//! other (docs/dev/crate-structure.md, "The `game` split"): whether the
//! local player flies a Forge monitor, which local user the monitor's HUD
//! is for, and the bodies a film's monitor records give. The Forge and
//! Theater put their answers in at registration
//! (`crate::registration::register_mode_hooks`); core and the Firefight
//! runtime read them here.
//!
//! No answer put in is the true answer where there is no Forge or no
//! Theater film: no monitor, no film, no bodies. It is not a gap.

use std::sync::{Arc, Mutex, OnceLock};

use forge::look::body::{Bodies, Draw};

/// The local user the monitor's HUD and notices are for.
pub const USER: u32 = 0;

/// The bodies a film's monitor records give at the film tick Theater plays,
/// with `rgb` reading a palette index from the loaded map.
pub type FilmDraws = fn(&Bodies, &dyn Fn(u8) -> [u8; 3]) -> Vec<Draw>;

/// What Theater gives the Forge of the film it plays
/// (`crate::theater::forge_film`).
#[derive(Clone, Copy)]
pub struct Film {
    /// Whether the film has named any monitor seat's look yet: whether
    /// there are bodies to draw.
    pub active: fn() -> bool,
    pub draws: FilmDraws,
}

/// A palette object's proposed pose. A carried object names its live body
/// so the object stage can replace that draw with the preview.
#[cfg(any(feature = "gpu", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementGhost {
    pub definition: u32,
    pub place: game_markers::Place,
    pub handle: Option<u32>,
}

/// What the native renderer's HUD and object stages read of the Forge,
/// put in at registration: `crate::forge_controls::{hud_biped, parked}`,
/// `crate::monitor_model::gpu::appearance_view`,
/// `crate::forge_glue::{dev_view::dev_model_path, placement_ghost}`.
#[cfg(feature = "gpu")]
#[derive(Clone, Copy)]
pub struct Render {
    pub hud_biped: fn(u32) -> Option<u32>,
    pub parked: fn() -> Option<u32>,
    pub appearance_view: fn(&mut dyn guest_layout::GuestMemory, [u16; 4], &frame_scene::OverlayModelView),
    pub dev_model_path: fn(&str) -> Option<String>,
    pub placement_ghost: fn() -> Option<PlacementGhost>,
}

#[cfg(feature = "gpu")]
static RENDER: OnceLock<Render> = OnceLock::new();

/// What the markers' world-line source draws of the Forge's Block-out
/// pieces (`crate::forge_glue::pieces_world::{active, published}`).
#[derive(Clone, Copy)]
pub struct Pieces {
    pub active: fn() -> bool,
    pub published: fn() -> Vec<crate::markers_world::Group>,
}

static MONITOR: OnceLock<fn() -> bool> = OnceLock::new();
static PIECES: OnceLock<Pieces> = OnceLock::new();
static FILM: OnceLock<Film> = OnceLock::new();

/// Puts in whether the local player flies their Forge body
/// (`crate::forge_controls::monitor`).
pub fn set_monitor(f: fn() -> bool) {
    let _ = MONITOR.set(f);
}

/// Puts in the Forge's Block-out pieces.
pub fn set_pieces(p: Pieces) {
    let _ = PIECES.set(p);
}

/// Puts in what Theater gives of its film.
pub fn set_film(f: Film) {
    let _ = FILM.set(f);
}

/// A unit test has no install: it puts the answers in as boot does.
#[cfg(any(test, feature = "testing"))]
fn installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(crate::register_leaf_screens);
}

/// Whether the local player flies their Forge body: false with no Forge.
pub fn monitor() -> bool {
    #[cfg(any(test, feature = "testing"))]
    installed();
    MONITOR.get().is_some_and(|f| f())
}

/// The editing seat keeps its HUD, but views the world directly from
/// the tool camera. Private cameras (no seat) and split-screen partners
/// keep their own viewmodels.
pub fn editing(player: u8) -> bool {
    u32::from(player) == USER && monitor()
}

/// Whether any Block-out piece is drawn: false with no Forge.
pub fn pieces_active() -> bool {
    #[cfg(any(test, feature = "testing"))]
    installed();
    PIECES.get().is_some_and(|p| (p.active)())
}

/// The groups of the Forge's Block-out pieces; none with no Forge.
pub fn pieces_published() -> Vec<crate::markers_world::Group> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    PIECES.get().map_or_else(Vec::new, |p| (p.published)())
}

/// Whether a film's monitor records give bodies to draw: false with no
/// film.
pub fn film_active() -> bool {
    #[cfg(any(test, feature = "testing"))]
    installed();
    FILM.get().is_some_and(|f| (f.active)())
}

/// The bodies a film's monitor records give now; none with no film.
pub fn film_draws(bodies: &Bodies, rgb: &dyn Fn(u8) -> [u8; 3]) -> Vec<Draw> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    FILM.get().map_or_else(Vec::new, |f| (f.draws)(bodies, rgb))
}

/// Puts in what the renderer reads of the Forge.
#[cfg(feature = "gpu")]
pub fn set_render(r: Render) {
    let _ = RENDER.set(r);
}

#[cfg(feature = "gpu")]
fn render() -> Option<&'static Render> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    RENDER.get()
}

/// The biped whose HUD kit widgets the Forge body `unit` uses; none with
/// no Forge.
#[cfg(feature = "gpu")]
pub fn hud_biped(unit: u32) -> Option<u32> {
    render().and_then(|r| (r.hud_biped)(unit))
}

/// The biped the Forge's park hides, while one is; none with no Forge.
#[cfg(feature = "gpu")]
pub fn parked() -> Option<u32> {
    render().and_then(|r| (r.parked)())
}

/// Queues the profile screen's monitor-look picture in a model widget; adds
/// nothing with no Forge.
#[cfg(feature = "gpu")]
pub fn appearance_view(
    mem: &mut dyn guest_layout::GuestMemory,
    bounds: [u16; 4],
    view: &frame_scene::OverlayModelView,
) {
    if let Some(r) = render() {
        (r.appearance_view)(mem, bounds, view);
    }
}

/// The shared dev twin of a block-out model path; none with no Forge.
#[cfg(feature = "gpu")]
pub fn dev_model_path(path: &str) -> Option<String> {
    render().and_then(|r| (r.dev_model_path)(path))
}

/// The palette object being placed; none with no Forge.
#[cfg(feature = "gpu")]
pub fn placement_ghost() -> Option<PlacementGhost> {
    render().and_then(|r| (r.placement_ghost)())
}

/// The visible part of the game's focused Forge list. Guest list widgets
/// still handle navigation, stick repeat, confirmation and cancellation.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub screen: u32,
    pub title: String,
    /// The saved choice, independent of the highlighted row.
    pub current: Option<usize>,
    /// Left and right nudge a coordinate instead of switching tabs.
    pub nudge: bool,
    pub tab: Option<(&'static str, usize, usize)>,
    pub start: usize,
    pub focus: usize,
    pub total: usize,
    pub rows: Vec<PanelRow>,
    pub help: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAction {
    Select,
    Back,
    Left,
    Right,
}

/// Shared display and pointer geometry in a 720-line, aspect-correct frame.
impl Panel {
    pub const WIDTH: f32 = 338.;
    pub const MARGIN: f32 = 32.;
    pub const TOP: f32 = 84.;
    pub const HEADER: f32 = 68.;
    pub const ROW: f32 = 34.;
    pub const INSET: f32 = 7.;
    pub const FOOTER: f32 = 40.;
    pub const HELP: f32 = 72.;

    pub fn rows_end(&self) -> f32 {
        Self::TOP + Self::HEADER + Self::ROW * self.rows.len() as f32
    }

    pub fn has_help(&self) -> bool {
        !self.help.is_empty()
            || self.rows.iter().any(|r| {
                let value = r.value.as_deref().unwrap_or_default();
                r.label.chars().count() + value.chars().count() > 28 || value.chars().count() > 15
            })
    }

    pub fn footer(&self) -> f32 {
        self.rows_end() + if self.has_help() { Self::HELP } else { 6. }
    }

    pub fn selected(&self) -> Option<&PanelRow> {
        self.rows.get(self.focus.checked_sub(self.start)?)
    }

    /// Both agent endpoints report the actual presentation, including the
    /// viewport and the saved choice beneath a moving highlight.
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "title":self.title, "tab":self.tab.map(|(name, ..)| name),
            "focus":self.focus, "start":self.start, "current":self.current,
            "total":self.total, "help":self.help, "nudge":self.nudge,
            "rows":self.rows.iter().map(|r| serde_json::json!({
                "label":r.label, "value":r.value, "enabled":r.enabled, "opens":r.opens
            })).collect::<Vec<_>>()
        })
    }

    pub fn canvas((w, h): (u32, u32)) -> [u32; 2] {
        let width = (720. * w as f32 / h.max(1) as f32).round().max(640.);
        [width as u32, 720]
    }

    /// Visible footer commands with their exact hit rectangles, in panel
    /// coordinates (horizontal offset from the left edge, absolute y).
    pub fn commands(&self) -> impl Iterator<Item = (PanelAction, [f32; 4])> {
        let t = self.footer() + 3.;
        let b = self.footer() + Self::FOOTER - 3.;
        let selectable = self.selected().is_some_and(|row| row.enabled);
        let sideways = self.tab.is_some() || self.nudge;
        [
            selectable.then_some((PanelAction::Select, [10., t, 116., b])),
            Some((PanelAction::Back, [120., t, 211., b])),
            sideways.then_some((PanelAction::Left, [225., t, 274., b])),
            sideways.then_some((PanelAction::Right, [278., t, 327., b])),
        ]
        .into_iter()
        .flatten()
    }

    pub fn command_at(&self, pos: [f32; 2], output: (u32, u32)) -> Option<(PanelAction, [f32; 4])> {
        let [w, h] = Self::canvas(output).map(|n| n as f32);
        let left = w - Self::MARGIN - Self::WIDTH;
        let x = pos[0] * w - left;
        let y = pos[1] * h;
        self.commands().find_map(|(cmd, [l, t, r, b])| {
            ((l..r).contains(&x) && (t..b).contains(&y))
                .then_some((cmd, [(left + l) / w, t / h, (left + r) / w, b / h]))
        })
    }

    /// The hovered absolute row, including rows outside the original
    /// dialog's visible range. All coordinates are normalized to the frame.
    pub fn hit(&self, pos: [f32; 2], output: (u32, u32)) -> Option<(usize, [f32; 4])> {
        let [width, height] = Self::canvas(output).map(|n| n as f32);
        let right = 1. - (Self::MARGIN + Self::INSET) / width;
        let left = 1. - (Self::MARGIN + Self::WIDTH - Self::INSET) / width;
        let top = Self::TOP + Self::HEADER;
        if !(left..right).contains(&pos[0]) {
            return None;
        }
        let row = (pos[1] * height - top) / Self::ROW;
        if !(0.0..self.rows.len() as f32).contains(&row) {
            return None;
        }
        let y = top + row.floor() * Self::ROW;
        Some((
            self.start + row as usize,
            [left, y / height, right, (y + Self::ROW) / height],
        ))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelRow {
    pub label: String,
    pub value: Option<String>,
    pub enabled: bool,
    pub opens: bool,
}

/// Editing feedback in addition to the world anchors in the HUD kit.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub tool: &'static str,
    pub target: String,
    pub detail: Option<String>,
    pub testing_waves: bool,
    pub grid: f32,
    pub angle: f32,
    pub local: bool,
    pub fine: bool,
    pub dirty: bool,
    pub used: u32,
    pub limit: u32,
    pub actions: Vec<(String, &'static str)>,
}

static PANEL: Mutex<Option<Arc<Panel>>> = Mutex::new(None);
static MONITOR_HUD: Mutex<Option<Arc<Monitor>>> = Mutex::new(None);
static UI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn publish_ui(busy: bool, panel: Option<Panel>) {
    UI_BUSY.store(busy, std::sync::atomic::Ordering::Relaxed);
    let mut held = PANEL.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_deref() != panel.as_ref() {
        *held = panel.map(Arc::new);
    }
}

pub fn panel() -> Option<Arc<Panel>> {
    PANEL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn publish_hud(hud: Option<Monitor>) {
    let mut held = MONITOR_HUD.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_deref() != hud.as_ref() {
        *held = hud.map(Arc::new);
    }
}

/// Keep the tracker for combat and for wave testing, where actors are
/// live. Only the editing seat can have a published monitor strip.
pub fn hide_tracker(user: u32) -> bool {
    user == USER
        && MONITOR_HUD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|m| !m.testing_waves)
}

pub fn monitor_hud() -> Option<Arc<Monitor>> {
    if UI_BUSY.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    MONITOR_HUD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
