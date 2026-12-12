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

use std::sync::OnceLock;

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
