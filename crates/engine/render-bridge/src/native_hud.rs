//! Native UI and HUD hooks, on with the native renderer
//! (`impl.render.native`, on by default).
//! Producers may skip emission after a complete native reservation. The UI
//! walk keeps the game's order, state setup and layout callbacks.

pub mod charge;
pub mod damage_glow;
pub mod definitions;
pub mod fade;
pub mod grenades;
pub mod hud_inputs;
pub mod hud_overlay;
pub mod kept;
pub mod loading;
mod loading_lifecycle;
pub use loading_lifecycle::CampaignLoading;
mod loading_progress;
pub mod modal_blur;
mod screen_draw;
pub mod seam;
pub mod sensor;
pub mod strings;
mod ui;
pub mod ui_overlay;
pub mod walk;
pub mod zoom;

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use guest_layout::points;
use runtime::abi::TransferAbi;
use scene_extract::hud::walk::Kind;
use sim_tags::generated::layout::Unic;
use timeline::native::{Metric, Stage, Ui};

use hooks::{BuildError, Builder, Feature, Flow, Manifest};

use crate::native_post;

pub const ID: &str = "native-hud";

/// The language index is -1 until the lookup first picks one (`0x1a0188`).
const LANGUAGE: u32 = 0x0047_ff38;
const RANGE_BYTES: u32 = Unic::JAPANESE_START.offset - Unic::ENGLISH_START.offset;

pub use hud_overlay::HudTagQuad;
pub use ui::UiScope;
pub(crate) use ui::hud_scope;
pub use screen_draw::{place_part, screen_rect};
pub use ui_overlay::MenuRefusal;
pub use walk::{WalkQuad, WalkText, WalkWidget};

/// Whether the native UI and HUD are on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub use points::scene_effects::HUD_QUAD_SETUP;

const HUD_QUAD_TAIL: u32 = 0x0022_a854;
const HUD_QUAD_LOCAL_BYTES: u32 = 0x70;
const HUD_QUAD_VERTEX_BYTES: u32 = 0x1c;

/// The four vertices after the guest resolves the engine bitmap and
/// multiplies the texture coordinates by its live dimensions.
pub type HudVertices = [[(u8, [f32; 4]); 3]; 4];

fn vertices(mem: &dyn GuestMemory, frame: u32, colour: u32) -> Option<HudVertices> {
    // The helper writes white to register 9 before the vertex loop.
    if colour != u32::MAX {
        return None;
    }
    let base = frame.checked_sub(HUD_QUAD_LOCAL_BYTES)?;
    let mut vertices = [[(0, [0.0; 4]); 3]; 4];
    for (i, vertex) in vertices.iter_mut().enumerate() {
        let at = base.checked_add(i as u32 * HUD_QUAD_VERTEX_BYTES)?;
        let read = |o| {
            let v = f32::from_bits(mem.u32(at.checked_add(o)?).ok()?);
            (v == 0.0 || v.is_normal()).then_some(v)
        };
        *vertex = [
            (9, [1.0; 4]),
            (3, [read(16)?, read(20)?, 0.0, 1.0]),
            (0, [read(0)?, read(4)?, read(8)?, read(12)?]),
        ];
    }
    Some(vertices)
}

/// The quad's texture coordinates as the overlay samples them: the guest
/// gives a texel-unit image (a linear Xbox texture, image flag `0x10`) its
/// coordinates multiplied by its size, and the overlay's textures take
/// normalised ones, so they are divided back. Left as they are when the
/// quad's bitmap or image does not read.
fn normalise_uv(mem: &dyn GuestMemory, at: &HudTagQuad, vertices: &mut HudVertices) {
    use scene_extract::hud::{GuestBitmap, walk::Bitmap as _};
    if at.bitmap == u32::MAX {
        return;
    }
    let Some(bitmap) = GuestBitmap::from_tag(mem, at.bitmap) else { return };
    let Some(image) = bitmap.image(i32::from(at.image)) else { return };
    for vertex in vertices.iter_mut() {
        if let [_, (3, uv), _] = vertex {
            let [u, v] = scene_extract::hud::walk::normalise_uv([uv[0], uv[1]], &image);
            (uv[0], uv[1]) = (u, v);
        }
    }
}

/// The shader quad at [`HUD_QUAD_SETUP`] (`0x0022a7b3`, jumped to from
/// `0x0022a664`): drawn from its shader's Rust material, or a gap
/// ([`crate::gap`]) that draws nothing. Past this site the guest's setup runs the shader draw
/// `0x0001bbf0` > `0x00016b90`, whose helpers read the D3D device
/// `[0x00407488]`, which is never made: the push-buffer reservation
/// `0x00018d70` (with the push size `[0x00408648]`), the shader draw state
/// `0x00017420` > `0x00017b60` and `0x0001a170`, the pixel-shader prologue
/// `0x0001b050`, the state block `0x00018ee0`, and the target select
/// `0x00018a90` > `0x00019530` (which reads a shadow target's size,
/// `0x004b5130`). So no quad continues into it. This site is the running
/// frame's only way into `0x0001bbf0` (its other caller, the gels'
/// `0x00016610`, sits under the cut object shadows `0x000335e0`), and the
/// guest's own draw after it never runs.
fn setup_quad(mem: &mut dyn GuestMemory, frame: u32, colour: u32) {
    // A menu shader bitmap's quad (type 9) is predicted as a HUD one is.
    let Some(at) = hud_overlay::tag_quad(mem, frame).or_else(|| hud_overlay::menu_shader_quad(mem, frame)) else {
        let caller = frame.checked_add(4).and_then(|at| mem.u32(at).ok()).unwrap_or(0);
        crate::gap::once(format_args!("hud: a shader quad from {caller:#x} has no Rust material"));
        return;
    };
    let Some(mut vertices) = vertices(mem, frame, colour) else {
        crate::gap::once(format_args!("hud: a shader quad's vertices do not read (shader {:#x})", at.shader));
        return;
    };
    normalise_uv(mem, &at, &mut vertices);
    let Some(host) = host() else {
        crate::gap::once(format_args!("hud: a shader quad has no host (shader {:#x})", at.shader));
        return;
    };
    if !host.rust_hud_quad(mem, &at, &vertices) {
        crate::gap::once(format_args!("hud: the host did not draw a shader quad (shader {:#x})", at.shader));
        return;
    }
    if at.widget {
        Ui::OverlayHudRustDrawn.count();
    } else {
        Ui::OverlayMenuShaderQuads.count();
    }
    Stage::Ui.count(Metric::BuildsSkipped, 1);
    ui::record(true);
}

/// What the screen draws become: boot's glue over the GPU and the device.
pub trait Host: Send + Sync {
    /// A map-native HUD and battery reading for a matching weapon slot.
    fn weapon_hud(&self, _user: u32) -> Option<definitions::WeaponHud> {
        None
    }

    /// The host supplies a compact panel in place of the focused menu.
    /// Retain the list for navigation but omit its widgets and backdrop.
    fn replaces_menu(&self) -> bool {
        false
    }

    /// A local view's alternative unit HUD definition, such as the
    /// parked biped's while the player flies their Forge monitor.
    fn hud_unit_definition(&self, _mem: &dyn GuestMemory, _user: u32) -> Option<u32> {
        None
    }

    /// A HUD widget's quad before its shader setup ([`HUD_QUAD_SETUP`]):
    /// true when the host drew it from its shader's Rust material, so the
    /// setup and the draw are left out. Every shader's quad is drawn here
    /// (a menu shader bitmap's too); what cannot be drawn panics by name.
    fn rust_hud_quad(&self, _mem: &mut dyn GuestMemory, _at: &HudTagQuad, _vertices: &HudVertices) -> bool {
        false
    }

    /// A proven bitmap widget laid out in Rust ([`walk`]): true when the
    /// host drew every quad of it from the shader's Rust material at the
    /// widget's anchor, so the guest's draw is left out. The host writes
    /// each quad's globals before it reads the quad's material. False:
    /// nothing was drawn, and the guest draws the widget.
    fn rust_hud_widget(&self, _mem: &mut dyn GuestMemory, _widget: &WalkWidget) -> bool {
        false
    }

    /// A proven text widget laid out in Rust ([`walk`]): true when the
    /// host drew every glyph quad of it through the shader's Rust
    /// material over its own glyph pages at the widget's anchor, so the
    /// guest's draw is left out. The host writes the widget's globals
    /// before it reads the material. False: nothing was drawn.
    fn rust_hud_text(&self, _mem: &mut dyn GuestMemory, _text: &WalkText) -> bool {
        false
    }

    /// A proven string of the string draw laid out in Rust ([`strings`]):
    /// true when the host drew every glyph quad of it as text runs over
    /// its own glyph pages, so the string draw is left out. False:
    /// nothing was drawn, and the guest draws the string.
    fn rust_string(&self, _mem: &mut dyn GuestMemory, _run: &strings::StringRun) -> bool {
        false
    }

    fn draw_quad(&self, _mem: &mut dyn GuestMemory, _vertices: &HudVertices) -> bool {
        false
    }

    /// The motion sensor's call of `HUD_SENSOR_DRAW` worked out in Rust
    /// ([`sensor`]): true when the host drew its target, blips and
    /// composite, so the guest's draw is left out.
    fn motion_sensor(&self, _mem: &mut dyn GuestMemory, _draw: &sensor::Draw) -> bool {
        false
    }

    /// A full-frame HUD piece Rust made (the directional damage glow,
    /// [`damage_glow`]): true when the host placed it on the HUD pass.
    fn hud_piece(&self, _mem: &mut dyn GuestMemory, _piece: frame_scene::Overlay) -> bool {
        false
    }

    fn inline_ui_quad(&self, _mem: &mut dyn GuestMemory, _primitive: u32, _bytes: Vec<u8>) -> bool {
        false
    }

    /// The UI walk is about to draw `widget` (a validated sorted item):
    /// true when the host has drawn it itself, in order, so the game's
    /// draw is skipped (the Skulls page's model picture,
    /// docs/extensions/game/skulls.md "The model picture").
    fn replace_widget(&self, _mem: &mut dyn GuestMemory, _widget: u32) -> bool {
        false
    }

    /// A model widget's view has been read at its item call, with its
    /// bounds (`left, top, right, bottom`, canvas pixels) and the camera
    /// and objects it draws (`ui_overlay::model::view`). The overlay draws
    /// the widget; the host may queue a pass of its own beside it (the
    /// Forge monitor on the Appearance page,
    /// docs/extensions/forge/forge-monitor-appearance.md, ML4b).
    fn model_view(
        &self,
        _mem: &mut dyn GuestMemory,
        _bounds: [u16; 4],
        _view: &frame_scene::OverlayModelView,
    ) {
    }

    /// A screen's sorted widget list is ready ([`ui_overlay`]): whether the
    /// host may place overlay passes in it now. `None`: the host does not
    /// draw menus. `Some(false)`: not now (counted as `Pass`); the game
    /// draws the list.
    fn ui_overlay(&self, _mem: &mut dyn GuestMemory) -> Option<bool> {
        None
    }

    /// Whether the host has its own sorted-draw replacement for this widget.
    fn ui_custom_widget(&self, _mem: &dyn GuestMemory, _widget: u32) -> bool {
        false
    }

    /// Adjust a plain bitmap widget before batching it with its neighbours.
    /// The host can keep the guest's placement and fade with a different image.
    fn ui_bitmap(&self, _mem: &dyn GuestMemory, _widget: u32, _part: &mut frame_scene::Overlay) {}

    /// The loaded map's menu font layout and shared overlay glyph pages.
    fn ui_text(&self, _mem: &dyn GuestMemory) -> Option<Box<dyn ui_overlay::UiText>> {
        None
    }

    /// Draws `part`, the items of a run of a list's widgets, from the
    /// overlay stage, placed at this point in the frame. True: placed, and
    /// the run's widget draws are left out; false: the game draws them.
    fn ui_pass(&self, _mem: &mut dyn GuestMemory, _part: &Arc<frame_scene::Overlay>) -> bool {
        false
    }

    /// The blur under a dialog is about to run (`modal_blur`): true when
    /// the host has armed its draws to be left out and `call.blur` drawn
    /// from the overlay in their place at the wrapper's return.
    fn modal_blur(&self, _mem: &mut dyn GuestMemory, _call: &modal_blur::ModalBlur) -> bool {
        false
    }

    /// The armed blur's wrapper returned (`esp` its return slot): true when
    /// the overlay's blur replaced its draws; false when the game's draws
    /// were given back.
    fn finish_modal_blur(&self, _mem: &mut dyn GuestMemory, _esp: u32) -> bool {
        false
    }

    fn enter_ui(&self, _mem: &mut dyn GuestMemory, _scope: UiScope, _stack: u32, _eligible: bool) {}

    fn leave_ui(&self, _mem: &mut dyn GuestMemory, _scope: UiScope, _stack: u32) {}
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot). Without one nothing is planned or answered.
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub(crate) fn host() -> Option<Arc<dyn Host>> {
    // HOST is only held to clone the host: never across its calls.
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn menu_host() -> Option<Arc<dyn Host>> {
    host().filter(|host| !host.replaces_menu())
}

pub(crate) fn place_model_view(mem: &mut dyn GuestMemory, part: frame_scene::Overlay) {
    let part = Arc::new(part);
    if let Some(host) = host() {
        if !host.ui_pass(mem, &part) {
            // A gap: the model widget draws as nothing.
            crate::gap::once("one_frame: the graph did not take the model widget overlay stage");
            return;
        }
    }
    crate::scene_step::with_overlay(|o| o.append(&part))
        .expect("one_frame: model widget outside a scene")
        .expect("one_frame: model widget overlay size");
}

/// The objects of `part`'s model views, in view and name order, each once:
/// the roots the object light sampler runs over before the host plans them.
pub(crate) fn model_view_objects(part: &frame_scene::Overlay) -> Vec<u32> {
    let mut handles: Vec<u32> = Vec::new();
    for handle in part.model_views.iter().flat_map(|view| view.objects.iter().copied()) {
        if !handles.contains(&handle) {
            handles.push(handle);
        }
    }
    handles
}

/// The light samples of a run's model-view objects (`0x0003dfe0`, as the
/// game view's `one_frame::game::sample_lighting` makes them for the
/// objects it draws), made natively before the host plans the objects:
/// the object setup refuses a root whose sample is due and no pass ran
/// (`LightingRefusal::SampleDue`). The frame sits below the hook's stack;
/// no guest call runs.
fn sample_model_views(cpu: &runtime::CpuAbi, mem: &mut runtime::Guest, part: &frame_scene::Overlay) {
    let handles = model_view_objects(part);
    if handles.is_empty() {
        return;
    }
    let esp = cpu.esp.wrapping_sub(crate::native_scene_lists::SAMPLE_FRAME_DEPTH);
    crate::native_scene_lists::sample_roots(mem, cpu, &handles, esp)
        .unwrap_or_else(|why| panic!("ui model: object light samples: {why}"));
}

/// A screen's sorted list at [`ui_overlay::LIST_READY`]: its claim, when
/// the host draws menus, or why the game draws it.
///
/// With no host (a run with no renderer: `h2 run`, `h2 serve`) nothing
/// draws, so every drawn entry is claimed with nothing to draw and its
/// guest draw left out, as a refused list's are, but not a gap. The
/// guest's draws have no device: a bitmap widget's (`0x00235e5e` >
/// `0x0023675a`) reaches the D3D screen quad `0x00052040` once the
/// texture cache has its bitmap, and `D3D_MakeRequestedSpace` there
/// panics.
fn menu_list(mem: &mut dyn GuestMemory, ebp: u32, edi: u32) {
    let Some(host) = menu_host() else {
        let Some(list) = ui_overlay::at_list(&*mem, ebp, edi) else { return ui_overlay::unlisted(&*mem, ebp) };
        if !ui_overlay::open(ui_overlay::claim_nothing(&list)).is_empty() {
            left_open();
        }
        return;
    };
    // A host that will not place the overlay, or a viewport that is not
    // the full screen, leaves the whole list a gap: its guest draws are
    // left out and nothing is drawn (`MenuRefusal::gap`).
    let whole = match host.ui_overlay(mem) {
        Some(true) => ui_overlay::check_frame(mem).err(),
        Some(false) => Some(MenuRefusal::Pass),
        None => return,
    };
    let _extract = timeline::native::Timer::start(Stage::Ui, Metric::ExtractNs);
    let Some(list) = ui_overlay::at_list(&*mem, ebp, edi) else { return ui_overlay::unlisted(&*mem, ebp) };
    let claim = match whole {
        Some(why) => {
            why.gap();
            ui_overlay::claim_nothing(&list)
        }
        None => {
            let claim = ui_overlay::claim_list(mem, &list, host.as_ref());
            Ui::OverlayMenuClaimed.count_n(u64::from(claim.claimed()));
            claim
        }
    };
    // A list at this frame left open is closed (and checked) first.
    if !ui_overlay::open(claim).is_empty() {
        left_open();
    }
}

/// A claim whose left-out draws are not its claimed ones: a gap, logged
/// once and counted, not a stop.
fn left_open() {
    crate::gap::hit("menus: a list's skipped draws are not its claimed ones", Ui::OverlayMenuMismatch);
}

/// The sorted widget call (`points::ui_render::ITEM_CALL`, the argument
/// pushed, `stack` above it) of a claimed entry: the run's pass placed at
/// its first, then the draw left out, resuming after the call as a
/// host-drawn widget does.
pub(crate) fn menu_item(c: &mut hooks::Call<'_>, mem: &mut runtime::Guest, stack: u32, loading_model: bool) -> Option<TransferAbi> {
    use guest_layout::points::ui_render::ITEM_CONTINUATION;
    use ui_overlay::Item;
    let (frame, ordinal) = (c.cpu.ebp, c.cpu.ebx);
    match ui_overlay::at_item(frame, ordinal) {
        Item::Game if !loading_model => return None,
        Item::Game | Item::Skip => {}
        Item::Place(run) if loading_model => ui_overlay::placed(frame, run, true),
        Item::Place(run) => {
            let part = {
                let _extract = timeline::native::Timer::start(Stage::Ui, Metric::ExtractNs);
                ui_overlay::run_part(frame, run, mem)
            };
            // A run that does not list is a gap: it draws nothing.
            let part = part.unwrap_or_else(|why| {
                why.gap();
                ui_overlay::empty_part()
            });
            // A run of containers has nothing to draw: it needs no pass.
            // The pass and the scene's overlay share the run's items.
            let part = Arc::new(part);
            // The run's model views' objects take their light samples
            // before the host plans them (`model_view_objects`).
            sample_model_views(c.cpu, mem, &part);
            let placed = part.is_empty() || host().is_some_and(|host| host.ui_pass(mem, &part));
            // A pass the host did not place is a gap: the run's draws are
            // left out all the same.
            if !placed {
                MenuRefusal::Pass.gap();
            }
            ui_overlay::placed(frame, run, true);
            if placed && !part.is_empty() {
                Ui::OverlayMenuPasses.count();
                if crate::scene_step::with_overlay(|o| o.append(&part).is_ok()) == Some(false) {
                    logging::warn!(target: "ui_overlay", "the scene's overlay refused a menu run's items");
                }
            }
        }
    }
    // The guest state the left-out draw would have written.
    ui_overlay::left_out(mem, frame, ordinal);
    Ui::OverlayMenuSkipped.count();
    Stage::Ui.count(Metric::BuildsSkipped, 1);
    c.cpu.esp = stack;
    Some(TransferAbi::resume(ITEM_CONTINUATION))
}

/// A widget's draw: the host's quads, then the globals the guest's draw
/// would leave. A host that does not draw it panics.
fn own_widget(mem: &mut dyn GuestMemory, widget: &WalkWidget, last: &[(u32, u32)]) {
    let drawn = host().is_some_and(|host| host.rust_hud_widget(mem, widget));
    walk::owned(drawn);
    if !drawn {
        crate::gap::once(format_args!("hud walk: the host did not draw a bitmap widget (shader {:#x})", widget.shader));
    }
    for &(at, word) in last {
        if mem.write(at, &word.to_le_bytes()).is_err() {
            logging::warn!(target: "hud_walk", "a widget's global at {at:#x} did not take its word");
        }
    }
    Ui::OverlayHudRustDrawn.count_n(widget.quads.len() as u64);
    Stage::Ui.count(Metric::BuildsSkipped, widget.quads.len() as u64);
    ui::record(true);
}

/// A text widget's draw: the host's glyph quads. A host that does not
/// draw it panics.
fn own_text(mem: &mut dyn GuestMemory, text: &WalkText) {
    let drawn = host().is_some_and(|host| host.rust_hud_text(mem, text));
    walk::owned_text(drawn);
    if !drawn {
        crate::gap::once(format_args!("hud walk: the host did not draw a text widget (shader {:#x})", text.shader));
    }
    Ui::OverlayHudTextQuads.count_n(text.quads.len() as u64);
    Stage::Ui.count(Metric::BuildsSkipped, text.quads.len() as u64);
    ui::record(true);
}

/// A string's draw: the host's text runs. One it does not draw panics.
fn own_string(mem: &mut dyn GuestMemory, run: &strings::StringRun) {
    if run.quads.is_empty() {
        return;
    }
    if !host().is_some_and(|host| host.rust_string(mem, run)) {
        crate::gap::once(format_args!("strings: the host did not draw a string of font {}", run.font));
    }
    Stage::Ui.count(Metric::BuildsSkipped, run.quads.len() as u64);
    ui::record(true);
}

/// The string draw `0x0001f070` in Rust ([`strings`]): its early returns,
/// the layout and the host's draw, `ret 0x1c`.
fn string_call(cpu: &mut runtime::CpuAbi, ctx: &mut runtime::ExecCtx, _: u32) -> Result<TransferAbi, runtime::GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    let fonts = host().and_then(|host| host.ui_text(&*mem));
    match strings::enter(&mut *mem, cpu.esp, cpu.eax, cpu.ecx, fonts.as_deref()) {
        Ok(strings::Entry::Draw(run)) => own_string(&mut *mem, &run),
        Ok(strings::Entry::Off | strings::Entry::Nothing) => {}
        Err(cause) => {
            crate::gap::once(format_args!("strings: {cause}"));
        }
    }
    let ret = mem.u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4 + strings::ARGUMENT_BYTES);
    Ok(TransferAbi::ret(ret))
}

fn place_strings(b: &mut Builder) {
    b.raw().implement(&points::STRING_DRAW, "native_ui_string", string_call).context_only().replaces_guest();
    b.raw()
        .before(&points::HUD_TEXT_MEASURE, "a chapter title's letters are the host's", |c| {
            let Some(site) = strings::title_waits(&*c.ctx.memory(), c.cpu.esp) else {
                return Ok(Flow::Continue);
            };
            // `al` 1, `ret 4`.
            c.cpu.eax = c.cpu.eax & !0xff | 1;
            c.cpu.esp = c.cpu.esp.wrapping_add(8);
            Ok(Flow::Return(TransferAbi::ret(site)))
        })
        .after_feature("h1-hud-text")
        .context_only();
}

/// The screen-quad batch (`0x00035b90` begin, `0x000363a0` one quad,
/// and the end's state reset `0x0001e930`;
/// docs/engine/native-render/ui/native-ui-producers.md). Their callers are the string
/// draw ([`place_strings`]) and the movie's draw (`0x00156960`,
/// `bink_hle`), both Rust's, so these bodies and the state helpers below
/// them (`0x000142f0`, `0x00015180`, `0x0001ef70`, `0x0001cf50`,
/// `0x000222d0`, `0x00014bc0`, `0x0001c590`, `0x0001c710`) never run from
/// here: a call is a caller not yet ported.
fn place_screen_quads(b: &mut Builder) {
    fn caller(cpu: &runtime::CpuAbi, ctx: &mut runtime::ExecCtx) -> u32 {
        GuestMemory::u32(&*ctx.memory(), cpu.esp).unwrap_or(0)
    }
    b.raw().implement(&points::SCREEN_QUADS_BEGIN, "native_screen_quads_begin", |cpu, ctx, _| {
        unimplemented!("screen quads: a batch begun from {:#x}", caller(cpu, ctx))
    }).context_only().replaces_guest();
    b.raw().implement(&points::SCREEN_QUAD, "native_screen_quad", |cpu, ctx, _| {
        unimplemented!("screen quads: a quad from {:#x}", caller(cpu, ctx))
    }).context_only().replaces_guest();
    b.raw().implement(&points::SCREEN_STATE_RESET, "native_screen_state_reset", |cpu, ctx, _| {
        unimplemented!("screen quads: the state reset from {:#x}", caller(cpu, ctx))
    }).context_only().replaces_guest();
}

/// One walk of a definition ([`walk::enter`]): each widget shown is laid
/// out and drawn in the guest's order, after the widgets before it. A
/// screen-effect widget's call is made in Rust ([`screen_call`]).
fn own_walk(mem: &mut dyn GuestMemory, fp: walk::Fp, stack: u32, walked: &walk::Walk) {
    for &(kind, widget, inputs) in &walked.shown {
        match kind {
            Kind::Screen => {
                if let Some(draw) = walk::screen(&*mem, walked, widget, &inputs) {
                    screen_call(mem, fp, stack, &draw);
                }
            }
            Kind::Bitmap => {
                if let Some((laid, last)) = walk::bitmap(&*mem, fp, walked, widget, &inputs) {
                    own_widget(mem, &laid, &last);
                }
            }
            Kind::Text => {
                let fonts = host().and_then(|host| host.ui_text(&*mem));
                if let Some(text) = walk::text(&*mem, fp, fonts.as_deref(), walked, widget, &inputs) {
                    own_text(mem, &text);
                }
            }
        }
    }
    walk::looped();
}

/// A screen-effect widget's call, made as the guest's body makes it:
/// the globals, then `0x0002d140`'s body ([`native_post::screen_effect`])
/// on a frame under `stack`, the stack pointer of the hook the walk runs
/// in (free stack below it). Returns the call's result (EAX).
fn screen_call(mem: &mut dyn GuestMemory, fp: walk::Fp, stack: u32, draw: &walk::ScreenDraw) -> u32 {
    let top = stack.wrapping_sub(0x100);
    let Some(esp) = walk::call_frame(mem, top, draw) else {
        unimplemented!("hud: a screen effect's frame at {top:#x} does not write")
    };
    native_post::screen_effect(mem, draw.effect, esp, native_post::Fp { mxcsr: fp.mxcsr, x87_control: fp.control })
}

/// The HUD record's definitions (`HUD_DEFINITIONS`, `0x001394b9`, whose
/// one caller is the HUD draw `one_frame` makes in Rust): the record bound
/// into the UI globals, then each definition it names walked in the
/// guest's order by Rust's own walk ([`definitions`], [`walk`]). `stack`
/// is free stack a screen-effect widget's call builds its frame under
/// ([`screen_call`]).
pub(crate) fn walk_definitions(mem: &mut dyn GuestMemory, record: u32, user: u32, fp: walk::Fp, stack: u32) {
    let walks = definitions::walks(&*mem, record);
    // The body's first write (`0x001394bf`).
    if let Err(what) = definitions::bind(mem, record) {
        unimplemented!("hud definitions: {what} did not read for the record at {record:#x}");
    }
    let weapon = host().and_then(|host| host.weapon_hud(user));
    // The damage glow, under the widgets, for a HUD whose definitions hold
    // its marker.
    if let Some(piece) = damage_glow::overlay(&*mem, user, &walks) {
        let placed = host().is_some_and(|host| host.hud_piece(&mut *mem, piece));
        damage_glow::placed(user, placed);
        if !placed {
            crate::gap::once("hud: the damage glow has no host");
        }
    }
    for w in &walks {
        let binding = weapon.filter(|hud| hud.matches(w.datum, w.slot));
        let walked = walk::enter(&*mem, w.datum, user, record, w.slot, binding);
        own_walk(mem, fp, stack, &walked);
    }
}

/// The motion sensor ([`sensor`]): the call of `HUD_SENSOR_DRAW` is
/// Rust's, with its point and the draws it asks for worked out from the
/// guest's memory and handed to the host. The guest's body, its blip draws
/// and its composite never run. The Halo 1 HUD's hook on the call hides
/// the sensor first.
///
/// The hook always returns, and it is the only thing between the running
/// frame and the body's D3D device reads (`[0x00407488]`, never made): the
/// backdrop fans `0x001a2823` > `0x002548f0` > `0x00254b95` and
/// `0x001a2197` > `0x00254490` (push-buffer reservations with the push size
/// `[0x00408648]`, and the pixel-shader prologue `0x00015180` and state list
/// `0x000222d0` under them).
fn place_sensor(b: &mut Builder) {
    b.raw().before(&points::HUD_SENSOR_DRAW, "native_hud_sensor", |c| {
        let rt = Arc::clone(c.ctx.runtime());
        let mut mem = rt.memory();
        let scratch = c.cpu.esp.wrapping_sub(sensor::SCRATCH);
        match sensor::plan(&mut *mem, scratch, c.cpu.mxcsr, c.cpu.x87.control, c.cpu.ecx, c.cpu.eax) {
            Ok(None) => {}
            Ok(Some(draw)) => {
                if !host().is_some_and(|host| host.motion_sensor(&mut *mem, &draw)) {
                    crate::gap::once("hud: the motion sensor's draw has no host");
                }
            }
            Err(why) => {
                crate::gap::once(format_args!("hud: the motion sensor does not work out ({why})"));
            }
        }
        // `ret` pops the frame through guest memory: release it first.
        drop(mem);
        c.ret(0).map(Flow::Return)
    }).after_feature("h1-hud-text").context_only().optional();
}

pub struct NativeHud;

impl Feature for NativeHud {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "The HUD's and the UI's screen draws met by the native GPU renderer",
        ).always_on()
        .doc("docs/engine/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        ui::place(b);
        modal_blur::place(b);
        place_strings(b);
        place_screen_quads(b);
        // The menus on the overlay (`ui_overlay`): a list's claim opens
        // when it is sorted and closes, checked, when its draws are done.
        // A claimed draw is left out by resuming after its call: without
        // that, the list panics by name.
        b.raw().before(&ui_overlay::LIST_READY, "native_ui_overlay_list", |c| {
            let rt = Arc::clone(c.ctx.runtime());
            // A claim needs every hook that settles it: the item call's
            // scope (`ui::enter`, which needs the item return), the resume
            // after a left-out draw and the list's end, which closes it.
            // Without one a claimed draw would not be left out, or the
            // claim would stay open to the next list at its frame: the
            // list panics by name rather than draw through the guest.
            use guest_layout::points::ui_render::{ITEM_CONTINUATION, ITEM_RETURN};
            if !rt.read_dispatch(|d| {
                d.has_resume(ITEM_CONTINUATION)
                    && d.has_generated(ITEM_RETURN.base)
                    && d.has_generated(ui_overlay::LIST_DONE.base)
            }) {
                unimplemented!("menus: a list's claim needs the item resume, the item return and the list end, and one has no site");
            }
            if c.cpu.x87.control & 0x0c00 != 0 || c.cpu.mxcsr & 0x6000 != 0 {
                unimplemented!("menus: rounding mode not to nearest");
            }
            let mut mem = rt.memory();
            menu_list(&mut *mem, c.cpu.ebp, c.cpu.edi);
            Ok(Flow::Continue)
        }).context_only().optional();
        b.raw().before(&ui_overlay::LIST_DONE, "native_ui_overlay_list_done", |c| {
            if !ui_overlay::close(c.cpu.ebp).is_empty() {
                left_open();
            }
            Ok(Flow::Continue)
        }).context_only().optional();
        // Every shader quad returns here: it is drawn ([`setup_quad`]) or
        // panics, and never continues into the guest's shader draw
        // `0x0001bbf0` > `0x00016b90` (D3D device reads, see
        // [`setup_quad`]).
        b.raw().before(&HUD_QUAD_SETUP, "native_hud_rust_quad", |c| {
            let rt = Arc::clone(c.ctx.runtime());
            if !rt.read_dispatch(|dispatch| dispatch.has_resume(HUD_QUAD_TAIL)) {
                unimplemented!("hud: the shader quad's tail {HUD_QUAD_TAIL:#x} has no resume");
            }
            setup_quad(&mut *rt.memory(), c.cpu.ebp, c.cpu.ebx);
            Ok(Flow::Return(TransferAbi::resume(HUD_QUAD_TAIL)))
        }).context_only().optional();
        place_sensor(b);
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod walk_tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    #[test]
    fn the_hud_walk_uses_the_live_corner_order_and_separate_uv_register() {
        let mut mem = FlatMemory::new(0x1000, 0x1000);
        let frame = 0x1800;
        for i in 0..4 {
            let at = frame - HUD_QUAD_LOCAL_BYTES + i * HUD_QUAD_VERTEX_BYTES;
            for (j, word) in [i as f32, -0.0, 0.5, 2.0, 10.0 + i as f32, 20.0].into_iter().enumerate() {
                mem.set_u32(at + 4 * j as u32, word.to_bits()).unwrap();
            }
        }
        let quad = vertices(&mem, frame, u32::MAX).unwrap();
        assert_eq!(quad[2][0], (9, [1.0; 4]));
        assert_eq!(quad[2][1], (3, [12.0, 20.0, 0.0, 1.0]));
        assert_eq!(quad[2][2].0, 0);
        assert_eq!(quad[2][2].1.map(f32::to_bits), [2.0, -0.0, 0.5, 2.0].map(f32::to_bits));
        assert!(vertices(&mem, frame, 0).is_none());
        mem.set_u32(frame - HUD_QUAD_LOCAL_BYTES, f32::NAN.to_bits()).unwrap();
        assert!(vertices(&mem, frame, u32::MAX).is_none());
    }

    /// A shader quad from a caller with no Rust material does not continue
    /// into the guest's shader draw (`0x0001bbf0` reads the D3D device): it
    /// is a gap, logged once by its caller, and draws nothing.
    #[test]
    fn a_shader_quad_with_no_rust_material_is_a_gap_not_a_panic() {
        let mut mem = FlatMemory::new(0x1000, 0x1000);
        let frame = 0x1800;
        mem.set_u32(frame + 4, 0x0001_2345).unwrap();
        setup_quad(&mut mem, frame, u32::MAX);
        // Nothing was written: the quad left no globals behind.
        assert_eq!(mem.u32(frame + 4).unwrap(), 0x0001_2345);
    }
}

#[cfg(test)]
mod model_view_tests {
    use super::*;
    use frame_scene::{ClipRect, Overlay, OverlayCamera, OverlayModelView};

    fn view(objects: &[u32]) -> OverlayModelView {
        let camera = OverlayCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov_y: 1.0,
            planes: [0.1, 100.0],
            projection: None,
        };
        OverlayModelView { camera, objects: objects.to_vec(), lights: Vec::new() }
    }

    /// The objects the light sampler runs over before the host plans them:
    /// each view's, in order, once.
    #[test]
    fn a_runs_model_view_objects_are_sampled_in_order_once() {
        let mut part = Overlay::new([640, 480]);
        let clip = ClipRect { x: 0, y: 0, width: 64, height: 64 };
        part.push_model_view(clip, view(&[0xe285_0016, 0xe285_0017])).unwrap();
        part.push_model_view(clip, view(&[0xe285_0017, 0xe285_0018])).unwrap();
        assert_eq!(model_view_objects(&part), [0xe285_0016, 0xe285_0017, 0xe285_0018]);
        assert!(model_view_objects(&Overlay::new([640, 480])).is_empty());
    }
}
