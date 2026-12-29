//! The HLE services on the browser's machine (docs/apps/web-runtime/web-runtime.md,
//! "Services"): what the host's boot installs around the kernel
//! (`crates/apps/boot`, `crates/extensions/game`'s `xapi_glue`,
//! `dsound_glue` and `render_glue`), for one worker thread with no clock,
//! no thread and no device.
//!
//! - **XAPI** (`xapi::register`) over the kernel's VFS, with the host
//!   app's input: an `InputManager` whose one backend is
//!   `input::backend::fallback::KeyboardFallback`, the keyboard and mouse
//!   (`input::backend::keyboard::KeyboardMouse`, the default bindings) over
//!   the page's pads (`input::backend::page::PagePads`). The page sets each
//!   port's Xbox report once a frame (`set_pad`, `h2rt_pad`) and forwards
//!   key, mouse button and pointer-lock motion events (`key`,
//!   `mouse_button`, `mouse_motion`; `h2rt_key`, `h2rt_mouse_button`,
//!   `h2rt_mouse_motion`) while the game has focus; `release_input`
//!   (`h2rt_input_release`) lets go of all of them when it loses it.
//!   Forge's monitor is offered them first (`forge_input`).
//!   `service` carries the merged pads into the guest's XInput.
//! - **DirectSound** (`dsound::register`, the native WMA codec, the
//!   completion DPC) on a 48 kHz mixer with logical pacing. `service`
//!   brings audio time up to the kernel's logical clock; the rendered
//!   stereo samples wait in a ring for the page (`take_samples`,
//!   `h2rt_audio_take`), which an AudioWorklet plays.
//! - **Movies** (`game::movies_glue::install_from_disc`): the disc's
//!   `.bik` files decoded in Rust a frame at a time, read through the
//!   page's disc reader (the VFS's `vfs::FileSource::Stream`), their sound
//!   in the DirectSound mixer and their picture on the native renderer's
//!   overlay; skip mode when the disc has none. In playback the plan has
//!   the idle timer's guard (`game::attract`), as boot's has.
//! - **D3D and the renderer**: boot's install (`game::render_glue`): the
//!   guest's Direct3D entries, the frame wait and the 60 Hz vblank, and
//!   with feature `draw` and the page's device the renderer and every
//!   native stage's glue (`render_glue::install_game`). Each `Swap` counts
//!   the game's present and raises the machine's `PresentSignal`, so the
//!   step that saw it ends there and hands its presenter the frame;
//!   `draw::PageDraw` is that presenter and draws the sealed frame on the
//!   canvas.
//! - **The feature plan**: the one boot builds, from the same functions
//!   (`game::plan::register_game`), with the page's services in place of
//!   the host's.
//! - **The network**: the worker's synchronous requests and WebSockets as
//!   `live_net::page`'s transport (`crate::net::install`), for every Live
//!   client. With the page's `live` option the plan's Live HLE is signed
//!   in to that server ([`install_live`]); without it there is none.
//!
//! - **The agent API**, when the page asks for it (option `agent=1`, the
//!   dev server on localhost; [`want_agent`]): the plan's agent with no
//!   listener, its connections relayed by the worker (`agent::relay`,
//!   [`agent`]) and answered at the game's ticks and between steps, the
//!   browser's methods only (`crate::agent::browser_gate`).
//!
//! [`attach`] is the one call `WebMachine::init` makes. Without feature
//! `services` it does nothing.

#[cfg(not(feature = "services"))]
use crate::machine::WebMachine;

#[cfg(feature = "services")]
pub use enabled::*;

/// Without feature `services`: no agent to install.
#[cfg(not(feature = "services"))]
pub fn want_agent(_on: bool) {}

/// Without feature `services`: nothing to attach.
#[cfg(not(feature = "services"))]
pub fn attach(_web: &WebMachine, _xbe: &[u8], _live: Option<&crate::options::Live>) -> Result<(), String> {
    Ok(())
}

#[cfg(feature = "services")]
mod enabled {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    use guest_layout::memory::{GuestMemory, MemFault};
    use input::backend::keyboard::KeyboardMouse;
    use input::backend::page::PagePads;
    use runtime::Runtime;

    use crate::machine::{PresentSignal, WebMachine};

    /// The mixer's rate: the host's DirectSound install's.
    pub const AUDIO_RATE: u32 = 48_000;
    /// Samples the ring keeps for the page: one second of stereo. Older
    /// samples go first when the page does not take them.
    pub const PCM_CAPACITY: usize = 2 * AUDIO_RATE as usize;

    const GAMES: &[&dyn game::GameFeatures] = &[&h1_runtime::Halo1];

    pub type SharedXapi = Arc<Mutex<xapi::Xapi<xapi::VfsStorage>>>;

    /// What [`attach`] installed, kept for [`service`] and the exports.
    pub struct Services {
        runtime: Arc<Runtime>,
        kernel: Arc<kernel::Kernel>,
        xapi: SharedXapi,
        pads: PagePads,
        keyboard: KeyboardMouse,
        audio: Audio,
        /// What `game::render_glue` installed, when no `draw::PageDraw`
        /// holds it.
        _render: Option<game::render_glue::Installed>,
        /// The feature plan's hooks, installed for the machine's life.
        _plan: hooks::Installed,
        /// What the plan's rows hold (telemetry, skulls, the bots, the
        /// harness, the agent), kept as long.
        game: game::plan::Game,
        /// The worker's relayed agent connections, when the plan has the
        /// agent ([`want_agent`]).
        agent: Option<agent::relay::Relay>,
        /// The Live client, when the page gave a server.
        live: Option<Arc<live_hle::Hle>>,
        /// What works out where the bots can walk, while a round has any.
        _nav: Option<bots::autonav::RunningWorker>,
        /// `xapi::service_input` calls that failed.
        input_errors: u64,
    }

    /// DirectSound and its output.
    pub struct Audio {
        pub hle: Arc<dsound::Hle>,
        /// The mixer DirectSound renders: the movies' sound plays in it too.
        pub mixer: Arc<Mutex<audio::Mixer>>,
        pub output: dsound::Output,
        pub wma: Arc<dsound::xwma::WmaHle>,
        pub completion_dpc: u32,
        pub pcm: Pcm,
    }

    thread_local! {
        static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
        /// The page's keyboard and the button icons that follow it, made
        /// once: the disc's rewrite ([`content_disc`]) needs them before
        /// [`attach`], which installs them.
        /// The page asked for the agent API (option `agent`), for the
        /// next [`attach`].
        static AGENT_WANTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static PAGE_INPUT: (KeyboardMouse, Arc<game::icons::Icons>) = {
            let keyboard = KeyboardMouse::new(input::bindings::Bindings::default());
            let icons = game::icons::Icons::new(
                game::icons::IconOptions::auto(true),
                Some(&keyboard),
            );
            (keyboard, Arc::new(icons))
        };
    }

    /// Whether the next [`attach`] puts the agent API in the plan: the
    /// page's option `agent`, which it gives only on localhost with the dev
    /// server's relay answering (docs/extensions/agent/agent-api.md, "The
    /// browser game").
    pub fn want_agent(on: bool) {
        AGENT_WANTED.with(|w| w.set(on));
    }

    /// The page's keyboard (the default bindings).
    fn page_keyboard() -> KeyboardMouse {
        PAGE_INPUT.with(|(k, _)| k.clone())
    }

    /// The button icons for the device in use (`docs/platform/input/button-icons.md`,
    /// `auto`): keyboard and mouse, or the pad by its kind.
    fn page_icons() -> Arc<game::icons::Icons> {
        PAGE_INPUT.with(|(_, i)| Arc::clone(i))
    }

    /// The plan's switches: boot's profile over the defaults, no light
    /// host. The content set reads its features from the same ones.
    fn page_switches() -> hooks::Switches {
        game::registration::profile_switches(hooks::Switches::defaults(), false)
    }

    /// One selection for map assembly and the DVD rewrite.
    pub fn content_set() -> crate::content::Packages {
        let switches = page_switches();
        crate::content::Packages::from_set(crate::content::set(&|name| switches.feature(name, true)))
    }

    /// The disc as the game reads it: through the content set's rewrite,
    /// its kits on the page's button icons (`crate::content::mount`), as
    /// boot's `packages::at_boot` serves it.
    pub fn content_disc<B: vfs::Backend + 'static>(
        disc: B,
        packages: crate::content::Packages,
        menu: Option<&crate::levels::Menu>,
    ) -> vfs::RewriteBackend<B, workspace::PackageRewrite> {
        crate::content::mount(disc, packages, page_icons(), menu)
    }

    /// The machine whose swaps [`swapped`] raises: `frame_wait::on_swap`
    /// takes a plain `fn()`, set once per process.
    static SIGNAL: Mutex<Option<PresentSignal>> = Mutex::new(None);

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The browser follows the display's rate: the Frame Rate row
    /// (`graphics.fps`) starts at uncapped, so the frame owner's
    /// display-rate loop, which `render_glue::frame_rate` reads from the
    /// store as natively, has a frame between ticks due at every animation
    /// frame of a 60 or 120 Hz display (at most `frame_scene::pace::MAX_REPLAY_HZ`).
    /// The page's animation frames are the cap. Only the default moves: a
    /// row the page kept (`crate::page_settings`) stays, and a row the
    /// page sets later replaces it.
    pub fn browser_frame_rate(settings: &game::plan::Settings) {
        let fps = &game::setting_defs::FPS;
        let defaulted = settings.state(fps.key).is_some_and(|s| s.source == settings::Source::Default);
        if !defaulted {
            return;
        }
        if let Ok(uncapped) = fps.parse("uncapped") {
            let _ = settings.set(fps.key, uncapped);
        }
    }

    /// Install every service on `web`'s runtime and kernel, after its VFS
    /// is attached. `xbe` is the image (the WMA codec's tables come from
    /// it). `live` signs the game in to the page's Live server
    /// ([`install_live`]). A later call replaces the services kept for
    /// [`service`].
    pub fn attach(
        web: &WebMachine,
        xbe: &[u8],
        options: &crate::options::Options,
        menu: Option<crate::levels::Menu>,
        play: Option<game::level_boot::Request>,
        played_size: u64,
    ) -> Result<(), String> {
        let live = options.live.as_ref();
        let level = match play {
            Some(play) => Some(play),
            None => options.level.as_deref()
                .map(|name| menu.as_ref().ok_or_else(|| format!("level {name:?}: no installed levels"))?.request(name))
                .transpose()?,
        };
        // Studio holds this game: its level starts with no loading screen,
        // and at rest when it asks (`level_boot::set_editor`).
        if let Some(play) = &options.play {
            game::level_boot::set_editor(play.hold);
            if play.hold {
                game::level_boot::set_holder(Arc::new(|| {
                    game::sim_mount::set_mounted(false);
                }));
            }
        }
        let runtime = Arc::clone(web.runtime());
        let kernel = Arc::clone(web.kernel());
        // The network every Live client sends through: the worker's
        // requests and WebSockets (`crate::net`), before anything that
        // could open one.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        crate::net::install();
        // One settings store for the plan and the renderer: the page's
        // kept settings.toml text (`crate::page_settings`), its Frame Rate
        // row uncapped unless the page kept one ([`browser_frame_rate`]).
        let settings = crate::page_settings::store(|line| {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            crate::host::log_line(line);
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            let _ = line;
        });
        browser_frame_rate(&settings);
        // The boot's order: the D3D overrides, the renderer and vblank,
        // DirectSound, XAPI, then the feature plan over them
        // (crates/apps/boot/src/lib.rs).
        let render = install_d3d(&runtime, &kernel, web.present_signal(), &settings)?;
        // The host shows frames on the page's canvas. A `draw` build given
        // no device (`draw::prepare`) shows none, so the frame step, whose
        // stages need the renderer's glue, stays out of its plan.
        let presents = !cfg!(feature = "draw") || render.has_renderer();
        let audio = install_dsound(&runtime, &kernel, xbe)?;
        let (xapi, pads, keyboard) = install_xapi(&runtime, &kernel)?;
        let attract = install_movies(&runtime, &kernel, Arc::clone(&audio.mixer));
        // The canvas the UI fits to, with the renderer's layout sink
        // (`game::plan::register_view`, boot's render aspect).
        #[cfg(feature = "draw")]
        let view = render.has_renderer().then(|| game::plan::View { size: draw::output(), ui_layout: render.ui_layout.clone() });
        #[cfg(not(feature = "draw"))]
        let view = None;
        let bots = options.play.as_ref().map(bots_asked).transpose()?.flatten();
        let live = match (&bots, live) {
            (Some((_, seed)), _) => install_lobby(&runtime, &kernel, *seed)?,
            (None, Some(live)) => install_live(&runtime, &kernel, live)?,
            (None, None) => None,
        };
        let bots = bots.map(|(request, _)| request);
        let agent = AGENT_WANTED.with(std::cell::Cell::get);
        let (plan, game) = install_plan(web, &xapi, settings, presents, view, live.clone(), agent, menu, level, played_size, bots, attract)?;
        let nav = bots.and_then(|_| {
            let first = options.play.as_ref().map(|play| play.stem.clone());
            game::bots_nav_auto::start(std::path::Path::new(""), kernel.vfs()?, first)
        });
        let agent = game.late.agent.as_ref().map(|glue| agent::relay::Relay::new(glue.agent.clone()));
        // The localized-string lookup's providers and the variant list's
        // additions, as boot installs them after its plan: our strings
        // (the keyboard's title prompt, game::title_prompt; the variants'
        // names, the matchmaking status, the layout pages' texts) are
        // answered only through this hook on 0x1a0180.
        game::community_variants::install_with_live(&runtime, live.clone())
            .map_err(|e| format!("community variants and strings: {e:#}"))?;
        // The prompts follow the device in use, as boot's do.
        game::icons::install(&runtime, page_icons()).map_err(|e| format!("icons: {e}"))?;
        // With a renderer, the page's `draw::PageDraw` keeps what installed it.
        #[cfg(feature = "draw")]
        let render = draw::ready(render)?;
        #[cfg(not(feature = "draw"))]
        let render = Some(render);
        SERVICES.with(|s| {
            *s.borrow_mut() = Some(Services {
                runtime,
                kernel,
                xapi,
                pads,
                keyboard,
                audio,
                _render: render,
                _plan: plan,
                game,
                agent,
                live,
                _nav: nav,
                input_errors: 0,
            })
        });
        Ok(())
    }

    /// Between steps, with no guest memory guard held: the page's pads
    /// into XInput (with XAPI's insert and remove signals), then audio
    /// time up to the kernel's logical time. Returns the stereo samples
    /// waiting for the page.
    pub fn service() -> Result<usize, String> {
        SERVICES.with(|s| -> Result<usize, String> {
            let mut s = s.borrow_mut();
            let s = s.as_mut().ok_or("services: not attached")?;
            let mut events = XapiEvents(Arc::clone(&s.kernel));
            if xapi::service_input(&s.runtime, &s.xapi, &mut events).is_err() {
                s.input_errors += 1;
            }
            // The Live worker's heartbeat, run with the next step's
            // background work.
            if let Some(live) = &s.live {
                live.tick();
            }
            s.audio
                .output
                .advance_to(s.kernel.clock().counter())
                .map_err(|e| format!("dsound: {e:?}"))?;
            Ok(s.audio.pcm.len())
        })
    }

    /// The title launch the guest asked for (XLaunchNewImageA), taken from
    /// XAPI: `WebMachine::step` asks when a thread stops, and ends the
    /// machine with it (`StepOutcome::Launch`). `None` before [`attach`].
    pub fn take_launch() -> Option<crate::machine::Launch> {
        SERVICES.with(|s| {
            let s = s.borrow();
            let request = lock(&s.as_ref()?.xapi).take_launch_request()?;
            Some(crate::machine::Launch { path: request.path })
        })
    }

    /// Port `port`'s report for the next [`service`]; `None` unplugs it.
    pub fn set_pad(port: usize, pad: Option<input::Gamepad>) -> Result<(), String> {
        SERVICES.with(|s| -> Result<(), String> {
            let s = s.borrow();
            s.as_ref().ok_or("services: not attached")?.pads.set(port, pad);
            Ok(())
        })
    }

    /// Port `port`'s pad's name, the browser's `Gamepad.id` (`None`:
    /// `page pad N`): its kind picks the button icons
    /// (`input::active::pad_kind`).
    pub fn set_pad_name(port: usize, name: Option<String>) -> Result<(), String> {
        SERVICES.with(|s| -> Result<(), String> {
            s.borrow().as_ref().ok_or("services: not attached")?.pads.set_name(port, name);
            Ok(())
        })
    }

    /// The page's keyboard: a key by its DOM `KeyboardEvent.code`
    /// (`KeyW`, `Space`, `ShiftLeft`; `input::bindings::canonical_key`).
    /// `Ok(false)` for a key the bindings do not know.
    pub fn key(code: &str, down: bool) -> Result<bool, String> {
        // Forge's monitor first. A release still reaches the bindings, so a
        // key held from before the monitor was up is not left down.
        if crate::forge_input::key(code, down) {
            return if down { Ok(true) } else { with_keyboard(|k| k.key_up(code)) };
        }
        with_keyboard(|k| if down { k.key_down(code) } else { k.key_up(code) })
    }

    /// A mouse button by its DOM `MouseEvent.button` (0 left, 1 middle,
    /// 2 right, 3 back, 4 forward); others are ignored.
    pub fn mouse_button(button: u32, down: bool) -> Result<(), String> {
        use input::bindings::MouseButton;
        if crate::forge_input::mouse_button(button, down) && down {
            return Ok(());
        }
        let b = match button {
            0 => MouseButton::Left,
            1 => MouseButton::Middle,
            2 => MouseButton::Right,
            3 => MouseButton::Back,
            4 => MouseButton::Forward,
            _ => return Ok(()),
        };
        with_keyboard(|k| k.mouse_button(b, down))
    }

    /// Pointer-lock motion in CSS pixels (+y down): the right stick, as the
    /// host's mouse look turns it.
    pub fn mouse_motion(dx: f64, dy: f64) -> Result<(), String> {
        if crate::forge_input::mouse_look(dx, dy) {
            return Ok(());
        }
        with_keyboard(|k| k.mouse_motion(dx, dy))
    }

    /// The game lost focus: every key and mouse button let go.
    pub fn release_input() -> Result<(), String> {
        crate::forge_input::release();
        with_keyboard(KeyboardMouse::release_all)
    }

    fn with_keyboard<R>(f: impl FnOnce(&KeyboardMouse) -> R) -> Result<R, String> {
        SERVICES.with(|s| Ok(f(&s.borrow().as_ref().ok_or("services: not attached")?.keyboard)))
    }

    /// Moves the oldest waiting stereo samples (interleaved, at
    /// [`AUDIO_RATE`]) into `out`; returns how many, a whole number of
    /// frames.
    pub fn take_samples(out: &mut [f32]) -> usize {
        SERVICES.with(|s| s.borrow().as_ref().map_or(0, |s| s.audio.pcm.take(out)))
    }

    /// `xapi::service_input` calls that failed so far.
    pub fn input_errors() -> u64 {
        SERVICES.with(|s| s.borrow().as_ref().map_or(0, |s| s.input_errors))
    }

    /// The rendered samples for the page: the output's sample tap pushes,
    /// the page takes. Bounded at [`PCM_CAPACITY`], oldest first out.
    #[derive(Clone, Default)]
    pub struct Pcm(Arc<Mutex<VecDeque<f32>>>);

    impl Pcm {
        /// Appends stereo samples, dropping the oldest frames past the
        /// capacity.
        pub fn push(&self, samples: &[f32]) {
            let mut q = lock(&self.0);
            q.extend(samples.iter().map(|v| v.clamp(-1.0, 1.0)));
            let over = q.len().saturating_sub(PCM_CAPACITY);
            q.drain(..over);
        }

        /// Moves up to `out.len()` samples (rounded down to whole stereo
        /// frames) out; returns how many.
        pub fn take(&self, out: &mut [f32]) -> usize {
            let mut q = lock(&self.0);
            let n = out.len().min(q.len()) & !1;
            for (o, s) in out.iter_mut().zip(q.drain(..n)) {
                *o = s;
            }
            n
        }

        pub fn len(&self) -> usize {
            lock(&self.0).len()
        }

        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }

    /// A port's report from `h2rt_pad`'s words: `buttons` is
    /// `XINPUT_GAMEPAD::wButtons`; `analog_lo` and `analog_hi` the eight
    /// analog bytes (A, B, X, Y, Black, White, left and right trigger),
    /// little-endian; `left` and `right` a stick each, x in the low 16 bits
    /// and y (up) in the high.
    pub fn gamepad_from_words(buttons: u32, analog_lo: u32, analog_hi: u32, left: u32, right: u32) -> input::Gamepad {
        let mut analog = [0u8; 8];
        analog[..4].copy_from_slice(&analog_lo.to_le_bytes());
        analog[4..].copy_from_slice(&analog_hi.to_le_bytes());
        input::Gamepad {
            buttons: input::Buttons(buttons as u16),
            analog,
            thumb_lx: left as u16 as i16,
            thumb_ly: (left >> 16) as u16 as i16,
            thumb_rx: right as u16 as i16,
            thumb_ry: (right >> 16) as u16 as i16,
        }
    }

    /// Guest memory between steps, through the runtime's own translation
    /// (the virtual addresses the lifted code uses, over the guest RAM
    /// block `WebMachine::ram_region` places in linear memory): for what
    /// the page reads without a guest call. Reads only; a write faults.
    /// The frame step does not use it: it reads the guest from inside its
    /// hooks, as on the host. Wrap it as a `scene_extract::GuestRead` to
    /// read scene records with it.
    pub struct GuestRam(pub Arc<Runtime>);

    impl GuestMemory for GuestRam {
        fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
            let len = buf.len() as u32;
            self.0
                .memory()
                .read_bytes(addr, buf, 1)
                .map_err(|_| MemFault { addr, len, write: false })
        }

        fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
            Err(MemFault {
                addr,
                len: data.len() as u32,
                write: true,
            })
        }
    }

    /// XAPI's input signals as kernel events, with no guard held.
    struct XapiEvents(Arc<kernel::Kernel>);

    impl xapi::Events for XapiEvents {
        fn signal(&mut self, guest_handle: u32) -> xapi::Result<()> {
            self.0
                .signal_event(guest_handle)
                .map(|_| ())
                // ERROR_INVALID_HANDLE, as the host's glue answers.
                .map_err(|_| xapi::Error::Win32(6))
        }
    }

    /// DirectSound's completion events as kernel events, pinned while a
    /// packet waits (the host's `dsound_glue::KernelEvents`).
    struct SoundEvents(Arc<kernel::Kernel>);

    struct Pin(kernel::DispatcherReference);

    impl dsound::EventRef for Pin {
        fn signal(&mut self) -> Result<(), String> {
            self.0.signal_event().map(drop).map_err(|e| e.to_string())
        }
        fn address(&self) -> Option<u32> {
            Some(self.0.address())
        }
        fn forget(self: Box<Self>) {
            let Pin(pin) = *self;
            pin.forget();
        }
    }

    impl dsound::Events for SoundEvents {
        fn signal(&mut self, handle: u32) -> Result<(), String> {
            self.0.signal_event(handle).map(drop).map_err(|e| e.to_string())
        }
        fn reference(&mut self, handle: u32) -> Option<Result<Box<dyn dsound::EventRef>, String>> {
            Some(
                self.0
                    .reference_dispatcher(handle)
                    .map(|r| Box::new(Pin(r)) as Box<dyn dsound::EventRef>)
                    .map_err(|e| e.to_string()),
            )
        }
        fn adopt(&mut self, address: u32) -> Option<Result<Box<dyn dsound::EventRef>, String>> {
            Some(
                self.0
                    .adopt_reference(address)
                    .map(|r| Box::new(Pin(r)) as Box<dyn dsound::EventRef>)
                    .map_err(|e| e.to_string()),
            )
        }
    }

    /// A `Swap`: the game's present (`game::presents::present`, which the
    /// render's glue keys its frames on), then the attached machine's
    /// [`PresentSignal`], which ends the step.
    fn swapped() {
        game::presents::present();
        if let Some(signal) = lock(&SIGNAL).as_ref() {
            signal.presented();
        }
    }

    /// The render's install, boot's (`game::render_glue`): the guest's D3D
    /// entries and frame wait, and with feature `draw` and a device the
    /// page gave (`draw::prepare`) the renderer and its glue
    /// (`render_glue::install_game`), else none
    /// (`render_glue::install_headless`). Its vblank goes on the 60 Hz
    /// logical clock, as boot adds it.
    fn install_d3d(
        rt: &Runtime,
        k: &kernel::Kernel,
        signal: PresentSignal,
        settings: &game::plan::Settings,
    ) -> Result<game::render_glue::Installed, String> {
        *lock(&SIGNAL) = Some(signal);
        // Before render_glue's `presents::install`: the swap callback is set
        // once, so this one, which also counts the present, is the one kept.
        render_bridge::frame_wait::on_swap(swapped);
        // The present history's wall times are `std::time::Instant`, which
        // the page's worker does not have (a host service, the clock).
        #[cfg(target_arch = "wasm32")]
        game::presents::keep_present_history(false);
        #[cfg(feature = "draw")]
        let installed = draw::install(rt, settings)?;
        #[cfg(not(feature = "draw"))]
        let installed = {
            let _ = settings;
            game::render_glue::install_headless(rt).map_err(|e| format!("render: {e:#}"))?
        };
        let mut installed = installed;
        if let Some(handler) = installed.vblank.take() {
            k.add_periodic(kernel::periodic::Source {
                name: "vblank",
                rate: kernel::periodic::Rate::HZ_60,
                max_catch_up: 4,
                handler,
            })
            .map_err(|e| format!("vblank source: {e:?}"))?;
        }
        Ok(installed)
    }

    /// DirectSound with the native WMA codec on a 48 kHz mixer, logically
    /// paced from the kernel's clock, its samples tapped into a [`Pcm`]
    /// ring, and the completion DPC on the output's grid (the host's
    /// `dsound_glue::install_parts`). On the web no output thread starts
    /// and the sink is never opened: the tap is the output.
    fn install_dsound(rt: &Arc<Runtime>, k: &Arc<kernel::Kernel>, xbe: &[u8]) -> Result<Audio, String> {
        let mixer = Arc::new(Mutex::new(audio::Mixer::new(AUDIO_RATE)));
        let hle = dsound::Hle::new(
            dsound::DirectSound::new(Arc::clone(&mixer), dsound::Layout::default()),
            Box::new(SoundEvents(Arc::clone(k))),
        );
        let mut registered = None;
        rt.edit_dispatch(|d| registered = Some(dsound::register(d, &hle)));
        registered
            .expect("edit_dispatch runs its closure")
            .map_err(|e| format!("dsound::register: {e:?}"))?;
        let wma = dsound::xwma::WmaHle::from_xbe(xbe).map_err(|e| format!("dsound::xwma: {e:?}"))?;
        let mut registered = None;
        rt.edit_dispatch(|d| registered = Some(dsound::xwma::register(d, &wma)));
        registered
            .expect("edit_dispatch runs its closure")
            .map_err(|e| format!("dsound::xwma::register: {e:?}"))?;
        let origin = k.clock().counter();
        let mut output = hle
            .spawn_output(
                Arc::clone(rt),
                || audio::NullSink::new(AUDIO_RATE, AUDIO_RATE as usize / 4),
                dsound::OutputConfig {
                    period: std::time::Duration::from_millis(5),
                    pacing: dsound::Pacing::Logical {
                        origin,
                        max_queued: std::time::Duration::from_millis(250),
                        playout: None,
                    },
                    halt_when: None,
                    side: None,
                },
            )
            .map_err(|e| format!("dsound output: {e:?}"))?;
        let pcm = Pcm::default();
        let tap = pcm.clone();
        output.tap_samples(move |samples: &[f32]| {
            tap.push(samples);
            game::mixer_meter::feed(samples);
        });
        audible(&mixer);
        let completion_dpc = k
            .add_periodic(kernel::periodic::Source {
                name: "dsound completions",
                rate: kernel::periodic::Rate {
                    num: u64::from(AUDIO_RATE),
                    den: dsound::output::QUANTUM,
                },
                // One drain clears a debt: a period with nothing queued calls nothing.
                max_catch_up: 64,
                handler: Box::new(hle.completion_dpc()),
            })
            .map_err(|e| format!("dsound completion DPC: {e:?}"))?;
        Ok(Audio {
            hle,
            mixer,
            output,
            wma,
            completion_dpc,
            pcm,
        })
    }

    /// The audible mixer's setup, boot's (`game::plan::setup_audible_mixer`):
    /// the page's audio switches (HRTF, distance reverb), the medal
    /// announcer, the Pogo Stick's sounds and the meter on `mixer`.
    fn audible(mixer: &Arc<Mutex<audio::Mixer>>) {
        game::plan::setup_audible_mixer(mixer, &page_switches());
    }

    /// XAPI over the kernel's VFS with the page's keyboard, mouse and pads
    /// (the host's `xapi_glue::register_with`, with the desktop app's
    /// player one: the keyboard merged over the first pad, the others on
    /// the next ports).
    fn install_xapi(rt: &Runtime, k: &kernel::Kernel) -> Result<(SharedXapi, PagePads, KeyboardMouse), String> {
        let vfs = k.vfs().ok_or("xapi: the kernel has no VFS")?;
        let pads = PagePads::new();
        let keyboard = page_keyboard();
        let convert = input::host::ConvertConfig::default();
        let mut input = input::InputManager::new(convert).map_err(|e| format!("input: {e}"))?;
        input.add_backend(Box::new(input::backend::fallback::KeyboardFallback::new(
            keyboard.clone(),
            Some(Box::new(pads.clone())),
            convert,
        )));
        // Forge's controls take the pads and the keyboard first, as boot's do.
        if game::forge_glue::enabled(&page_switches()) {
            input.add_gate(Box::new(game::forge_controls::gate()));
        }
        // `render.flycam`: while the free camera is on, the pads fly it and
        // the game sees neutral ones, as boot's do.
        #[cfg(feature = "draw")]
        input.add_gate(Box::new(game::agent_flycam::gate()));
        let mut config = xapi::Config::for_gamepad(xapi::register::addr::XDEVICE_TYPE_GAMEPAD);
        config.devices.voice = Some(xapi::VoiceTypes::RETAIL);
        let x = xapi::Xapi::new(config, input, xapi::VfsStorage::new(vfs)).map_err(|e| format!("xapi: {e}"))?;
        let x = Arc::new(Mutex::new(x));
        let mut registered = None;
        rt.edit_dispatch(|d| registered = Some(xapi::register(d, &x, xapi::GuestLayout::default())));
        registered
            .expect("edit_dispatch runs its closure")
            .map_err(|e| format!("xapi::register: {e}"))?;
        Ok((x, pads, keyboard))
    }

    /// The disc's movies (`game::movies_glue::install_from_disc`, the
    /// native hosts' player): each `.bik` the kernel's VFS serves from the
    /// page's disc, read a frame at a time through the shared disc reader
    /// and decoded in Rust, with its sound in `mixer`. The movie's draw
    /// (`0x00156960`) is the player's native draw, so the retail
    /// screen-quad batch through the D3D device `[0x00407488]`, which no
    /// one makes (a read of address 0 at `0x00035c51`), never runs. A disc
    /// without the movies gets skip mode: the movie-start wrapper
    /// (`0x00156090`) starts nothing and the Bink API answers as with no
    /// movie. In playback it returns the guard of the menu's idle movie for
    /// the feature plan.
    fn install_movies(
        rt: &Runtime,
        k: &kernel::Kernel,
        mixer: Arc<Mutex<audio::Mixer>>,
    ) -> Option<game::attract::Attract> {
        let files = k
            .vfs()
            .map(|vfs| game::movies_glue::disc_files(&mut lock(&vfs)))
            .unwrap_or_default();
        let (mode, _, attract) = game::movies_glue::install_from_disc(rt, &files, Some(mixer));
        (mode == bink_hle::Mode::Playback).then_some(attract)
    }

    /// The game's Live client, as `h2 play --live` makes it
    /// (`game::live_glue::install_configured`): signed in to `live.server`
    /// as the page's accounts, held in memory (`crate::page_accounts`),
    /// over the page's network (`crate::net`), at 127.0.0.1:3074 as a
    /// native host with no LAN address is. Sign-in lists "New Account"
    /// beside them, as the app builds do: an account made or recovered
    /// there goes back to the page (`h2rt_live_account`). The XNet random
    /// source is the page's seed.
    fn install_live(
        rt: &Arc<Runtime>,
        k: &kernel::Kernel,
        live: &crate::options::Live,
    ) -> Result<Option<Arc<live_hle::Hle>>, String> {
        live_hle::seed_random(live.seed);
        let config = live_hle::LiveConfig {
            enabled: true,
            accounts_path: None,
            accounts_json: Some(crate::page_accounts::accounts(&live.accounts)),
            server_url: Some(live.server.clone()),
            offer_new_account: true,
        };
        let network = live_hle::NetworkConfig::new(std::net::SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 3074));
        game::live_glue::install_configured(rt, k, &config, Some(network), None, None).map_err(|e| format!("live: {e:#}"))
    }

    /// The bots a level starts with, and the seed of their lobby's keys.
    fn bots_asked(play: &crate::options::Play) -> Result<Option<(game::editor_bots::Request, [u8; 32])>, String> {
        let (Some(count), Some(seed)) = (play.bots, play.seed) else { return Ok(None) };
        let difficulty = play.skill.as_deref().map(game::editor_bots::Difficulty::parse).transpose()?.unwrap_or_default();
        Ok(Some((game::editor_bots::Request::new(count, difficulty)?, seed)))
    }

    /// The network of a level played with bots, as boot gives Studio's own
    /// game with bots: System Link on loopback, with no server and no
    /// account. The sockets are the page's in-memory ones, which reach
    /// nothing outside it (`live_hle`'s `host_memory`), so any port block
    /// is free.
    fn install_lobby(rt: &Arc<Runtime>, k: &kernel::Kernel, seed: [u8; 32]) -> Result<Option<Arc<live_hle::Hle>>, String> {
        live_hle::seed_random(seed);
        let here = std::net::SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 24000);
        let mut network = live_hle::NetworkConfig::new(here);
        network.loopback_peers.push(here);
        let config = live_hle::LiveConfig { enabled: true, ..Default::default() };
        game::live_glue::install_with_network(rt, k, &config, network, None).map_err(|e| format!("the bots' lobby: {e:#}"))
    }

    /// The feature plan: a player's game from the functions boot builds
    /// its plan with (`game::plan::register_game` over
    /// `game::registration`'s `register_core` and `register_late`, the
    /// render stream, Forge and the simulation), with the page's services:
    /// the kernel's VFS for files, XAPI with the page's pads, settings
    /// from the page's kept text (`crate::page_settings`), the data root
    /// when serving installed levels, the Live HLE when the page gives `live`
    /// ([`install_live`]; its worker and the plan's Live features run
    /// between steps: docs/apps/web-runtime/web-runtime.md, "The
    /// network"), no telemetry transport and the canvas as the presenter
    /// (`presents`). The sim's clock is the page's
    /// (`PageClock::install_host_clock`, before the machine).
    fn install_plan(
        web: &WebMachine,
        xapi: &SharedXapi,
        settings: game::plan::Settings,
        presents: bool,
        #[cfg(feature = "draw")] view: Option<game::plan::View>,
        #[cfg(not(feature = "draw"))] view: Option<std::convert::Infallible>,
        live: Option<Arc<live_hle::Hle>>,
        agent: bool,
        menu: Option<crate::levels::Menu>,
        level: Option<game::level_boot::Request>,
        played_size: u64,
        bots: Option<game::editor_bots::Request>,
        attract: Option<game::attract::Attract>,
    ) -> Result<(hooks::Installed, game::plan::Game), String> {
        let rt = web.runtime();
        let k = web.kernel();
        let mut features = hooks::Registry::new(page_switches());
        if let Some(menu) = &menu {
            let extra = menu.configure_cache(&mut features, rt)?;
            web.grow_caches(extra);
        } else if played_size > 0 {
            // A level the page built may be larger than the disc's own: its
            // cache slot is sized as an installed level's is.
            let mut cfg = vfs::Config::new(std::path::Path::new(""), mappack_layout::HALO2_TITLE);
            let large = played_size > u64::from(map::writer::NATIVE_MULTIPLAYER_FILE_LIMIT);
            game::campaign_cache::configure(&mut features, rt, &mut cfg, &[], large, None, false)
                .map_err(|e| format!("map cache: {e:#}"))?;
            web.grow_caches(cfg.extra_cache_bytes);
        }
        // With bots the level goes to the lobby's host, not to the level boot.
        let (level, hosted) = if bots.is_some() { (None, level) } else { (level, None) };
        let nowhere = std::path::Path::new("");
        let served = menu.as_ref().map(|m| m.data.as_path()).unwrap_or(nowhere);
        // First-person and world objects sample the active map through
        // the same VFS that serves the disc and the installed levels.
        if let Some(vfs) = k.vfs() {
            game::hot_glue::install_lightmap_files(Arc::clone(&vfs));
            // A map Forge's worker built is listed while the game runs.
            game::map_select::on_vfs_rescan(Box::new(move || lock(&vfs).rescan_maps()));
        }
        // The games and their health and HUD models, which the served
        // level's words resolve through, as boot registers them
        // (docs/dev/game-capabilities.md, "Health and HUD models").
        crate::content::register_games();
        // Forge loads the map its session built again, from the page's file.
        crate::forge_copy::install(rt).map_err(|e| format!("Forge: {e}"))?;
        let game = game::plan::register_game(
            &mut features,
            game::plan::Host {
                games: GAMES,
                level_water: Some(browser_water(served, k.vfs())),
                rt,
                vfs: k.vfs(),
                settings: Some(settings.clone()),
                data_root: served,
                campaigns: menu.as_ref().map(|m| Arc::clone(&m.campaigns)),
                level,
                packages: nowhere,
                disc: nowhere,
                live,
                telemetry: Err("the browser has no telemetry transport".to_owned()),
                xa: Some(xapi),
                presents,
                agent,
            },
        )
        .map_err(|e| format!("feature plan: {e:#}"))?;
        // The idle menu's movie is ready before the music fades for it.
        if let Some(attract) = &attract {
            attract
                .install(&mut features, game.late.agent.as_ref().map(|glue| &glue.agent))
                .map_err(|e| format!("feature plan: {e}"))?;
        }
        #[cfg(feature = "draw")]
        if let Some(view) = view {
            game::plan::register_view(&mut features, Some(&settings), view).map_err(|e| format!("feature plan: {e:#}"))?;
            features.add(&game::return_to_menu::ReturnToMenu(Arc::new(draw::returning)))
                .map_err(|e| format!("feature plan: {e}"))?;
        }
        #[cfg(not(feature = "draw"))]
        let _ = view;
        if let (Some(request), Some(level)) = (bots, hosted) {
            game::editor_bots::request(request)?;
            game::editor_bots::host::install(&mut features, level, request).map_err(|e| format!("{e:#}"))?;
        }
        let plan = features.build(&hooks::Base).map_err(|conflicts| {
            let c: Vec<String> = conflicts.iter().map(ToString::to_string).collect();
            format!("feature plan refused: {}", c.join("; "))
        })?;
        let installed = plan.install(rt).map_err(|e| format!("installing the feature plan: {e}"))?;
        if let Some(glue) = &game.late.agent {
            agent::configure(glue, &game, &plan, &installed, rt, k.vfs());
        }
        Ok((installed, game))
    }

    /// The agent API on the page's game (docs/extensions/agent/agent-api.md,
    /// "The browser game"): the worker carries each connection the dev
    /// server relays (`web/src/halo2/agentLink.ts`) to these, between steps.
    pub mod agent {
        use std::sync::Arc;

        pub use ::agent::relay;

        /// After the plan's install, as boot does for its agent: the plan
        /// for `features.list`, the runtime's counters (`profile.trips`,
        /// `profile.faults`), the menu stack for `ui.stack`, `game.menu`,
        /// between-slices answers only when the plan left the tick observer
        /// out, and the browser's gate.
        pub(super) fn configure(
            glue: &game::agent_glue::AgentGlue,
            game: &game::plan::Game,
            plan: &hooks::Plan,
            installed: &hooks::Installed,
            rt: &Arc<runtime::Runtime>,
            vfs: Option<Arc<std::sync::Mutex<vfs::Vfs>>>,
        ) {
            glue.set_plan(plan, installed);
            game::agent_methods::add_runtime_methods(&glue.agent, rt);
            game::ui_stack::install(&glue.agent, Arc::clone(&game.core.ui_navigation));
            game::game_menu::install(&glue.agent, glue.sim.as_ref().and_then(|s| s.calls()));
            game::ui_open::install(&glue.agent, glue.sim.as_ref().and_then(|s| s.calls()));
            if installed.off_reason("agent").is_some() {
                glue.agent.set_no_tick_hook();
            }
            // `edit.*`, `render.sun`, `render.environment` and tag names for
            // `sim.give`, `sim.spawn` and `world.*`, as boot adds them. Maps
            // are read as the VFS serves them: no host files here.
            let sources = || {
                vfs.clone().map(|vfs| -> game::hot_glue::MapSourceLocator {
                    Box::new(move |guest| {
                        let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
                        game::map_override::active_map_bytes(&mut v, guest)
                    })
                })
            };
            let arena = game::hot_glue::install(&glue.agent, rt, None, sources(), vfs.clone(), false, false);
            if let Some(sim) = &glue.sim {
                sim.set_tags(Box::new(game::hot_glue::map_tags(rt, sources())));
                if let Some(calls) = sim.calls() {
                    ::agent::sim::calls::lock(&calls).set_arena(arena);
                    game::hot_glue::install_collision_activation(&glue.agent, calls);
                }
            }
            glue.agent.set_tag_names(Box::new(game::hot_glue::map_tags(rt, sources())));
            // `sim.mount`: the simulation at rest or running, Studio's Pause.
            game::sim_mount::install_method(&glue.agent);
            glue.agent.set_gate(crate::agent::browser_gate);
        }

        fn with<R>(f: impl FnOnce(&super::Services, &mut relay::Relay) -> R) -> Result<R, String> {
            super::SERVICES.with(|s| {
                let mut s = s.borrow_mut();
                let s = s.as_mut().ok_or("services: not attached")?;
                let mut relay = s.agent.take().ok_or("agent: the page did not ask for it (option agent=1)")?;
                let r = f(s, &mut relay);
                s.agent = Some(relay);
                Ok(r)
            })
        }

        /// The dev server opened connection `id` for a client.
        pub fn open(id: u32) -> Result<(), String> {
            with(|_, r| r.open(id))
        }

        /// A line from connection `id`'s client.
        pub fn line(id: u32, line: &str) -> Result<(), String> {
            with(|_, r| r.line(id, line))
        }

        /// Connection `id`'s client went.
        pub fn close(id: u32) -> Result<(), String> {
            with(|_, r| r.close(id))
        }

        /// Between steps: what doesn't need a tick answered (all of it while
        /// the game isn't ticking, as boot's loop does between slices), then
        /// every line waiting, as `crate::agent::encode` writes them.
        pub fn serve() -> Result<String, String> {
            with(|s, r| {
                if let Some(glue) = &s.game.late.agent {
                    glue.after_slice(&s.runtime, game::presents::presents());
                }
                let out = r.take();
                crate::agent::encode(out.iter().map(|o| match o {
                    relay::Out::Line(id, line) => (*id, Some(line.as_str())),
                    relay::Out::Closed(id) => (*id, None),
                }))
            })
        }
    }

    /// The page's entry points for the services (wasm32 only), beside
    /// `h2rt_step`: the worker calls `h2rt_service` after each step, sets
    /// its pads with `h2rt_pad` before it, and moves samples to its
    /// AudioWorklet with `h2rt_audio_take`.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    mod exports {
        use crate::host::log_line as log;

        /// After `h2rt_step`: pads in, audio time up to the kernel's.
        /// Returns the stereo samples waiting, or `u32::MAX` on an error
        /// (logged).
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_service() -> u32 {
            match super::service() {
                Ok(n) => n as u32,
                Err(e) => {
                    log(&format!("h2rt_service: {e}"));
                    u32::MAX
                }
            }
        }

        /// Port `port`'s pad for the next service: `connected` 0 unplugs
        /// it; the other words as `gamepad_from_words` reads them. Returns
        /// 0, or 1 before init.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_pad(port: u32, connected: u32, buttons: u32, analog_lo: u32, analog_hi: u32, left: u32, right: u32) -> u32 {
            let pad = (connected != 0).then(|| super::gamepad_from_words(buttons, analog_lo, analog_hi, left, right));
            match super::set_pad(port as usize, pad) {
                Ok(()) => 0,
                Err(e) => {
                    log(&format!("h2rt_pad: {e}"));
                    1
                }
            }
        }

        /// The page's key event: the DOM `KeyboardEvent.code` (UTF-8 at
        /// `code`, `len` bytes) and `down` 1 or 0. Returns 0, 2 for a key
        /// the bindings do not know, or 1 before init.
        ///
        /// # Safety
        /// `code..code+len` is readable.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn h2rt_key(code: *const u8, len: u32, down: u32) -> u32 {
            // SAFETY: the caller's contract.
            let bytes = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(code, len as usize) } };
            let Ok(code) = std::str::from_utf8(bytes) else { return 2 };
            match super::key(code, down != 0) {
                Ok(true) => 0,
                Ok(false) => 2,
                Err(_) => 1,
            }
        }

        /// Port `port`'s pad's name (UTF-8 at `name`, `len` bytes; 0 bytes
        /// for none), the browser's `Gamepad.id`. Returns 0, or 1 before
        /// init.
        ///
        /// # Safety
        /// `name..name+len` is readable.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn h2rt_pad_name(port: u32, name: *const u8, len: u32) -> u32 {
            // SAFETY: the caller's contract.
            let bytes = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(name, len as usize) } };
            let name = (!bytes.is_empty()).then(|| String::from_utf8_lossy(bytes).into_owned());
            u32::from(super::set_pad_name(port as usize, name).is_err())
        }

        /// A mouse button (`MouseEvent.button`) pressed (`down` 1) or let go.
        /// Returns 0, or 1 before init.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_mouse_button(button: u32, down: u32) -> u32 {
            u32::from(super::mouse_button(button, down != 0).is_err())
        }

        /// Pointer-lock motion since the last call, in CSS pixels (+y down).
        /// Returns 0, or 1 before init.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_mouse_motion(dx: f64, dy: f64) -> u32 {
            u32::from(super::mouse_motion(dx, dy).is_err())
        }

        /// The wheel turned `notches`, up for more: Forge's monitor only.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_mouse_wheel(notches: f64) {
            crate::forge_input::mouse_wheel(notches);
        }

        /// Focus left the game: every key and button let go. Returns 0, or
        /// 1 before init.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_input_release() -> u32 {
            u32::from(super::release_input().is_err())
        }

        /// Moves up to `max` waiting samples (interleaved stereo, f32, at
        /// `h2rt_audio_rate`) to `out`; returns how many.
        ///
        /// # Safety
        /// `out..out+max` is a writable block of `f32`s.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn h2rt_audio_take(out: *mut f32, max: u32) -> u32 {
            if max == 0 {
                return 0;
            }
            // SAFETY: the caller's contract.
            let out = unsafe { std::slice::from_raw_parts_mut(out, max as usize) };
            super::take_samples(out) as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_audio_rate() -> u32 {
            super::AUDIO_RATE
        }

        /// The agent API's relayed connections (`super::agent`): each
        /// returns 0, or 1 (logged) when the page did not ask for the
        /// agent.
        fn agent(what: &str, r: Result<(), String>) -> u32 {
            match r {
                Ok(()) => 0,
                Err(e) => {
                    log(&format!("{what}: {e}"));
                    1
                }
            }
        }

        /// The dev server opened connection `id`.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_agent_open(id: u32) -> u32 {
            agent("h2rt_agent_open", super::agent::open(id))
        }

        /// A line (UTF-8 at `ptr`, `len` bytes) from connection `id`.
        ///
        /// # Safety
        /// `ptr..ptr+len` is readable.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn h2rt_agent_line(id: u32, ptr: *const u8, len: u32) -> u32 {
            // SAFETY: the caller's contract.
            let bytes = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(ptr, len as usize) } };
            agent("h2rt_agent_line", super::agent::line(id, &String::from_utf8_lossy(bytes)))
        }

        /// Connection `id`'s client went.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_agent_close(id: u32) -> u32 {
            agent("h2rt_agent_close", super::agent::close(id))
        }

        /// Between steps: answers what is due and leaves every line waiting
        /// in the result buffer (`crate::agent::encode`). Returns 0, or 1
        /// with the error there.
        #[unsafe(no_mangle)]
        pub extern "C" fn h2rt_agent_serve() -> u32 {
            let (code, text) = match super::agent::serve() {
                Ok(text) => (0, text),
                Err(e) => (1, e),
            };
            crate::exports::set_result(text.into_bytes());
            code
        }
    }

    /// The frame step's scenes drawn on the page's canvas (feature `draw`),
    /// by the renderer boot installs (`game::render_glue::install_game`)
    /// and its glue: the seal observer with the world marks, captures and
    /// probes, and the world, objects, decals, particles, first-person,
    /// world layers, targets, flare, fog and cinematic producers.
    ///
    /// The page gives its device before the machine starts, so the render
    /// installs in boot's order, before the feature plan:
    ///
    /// 1. Once the canvas is up: `gfx::options::set(GfxOptions::web())`,
    ///    `GfxContext::for_offscreen_canvas(canvas).await`,
    ///    `gfx::Presenter::new(&ctx, surface, size)`, then
    ///    [`prepare`]`(ctx, presenter, size, options)`.
    /// 2. `WebMachine::init`: `services::attach` calls `install_game` on
    ///    them.
    /// 3. [`take`] the [`PageDraw`] and hand it to
    ///    `WebMachine::set_presenter`.
    ///
    /// [`resize`] and [`set_options`] carry the canvas's size and the
    /// page's options between steps; the in-game Graphics rows of the
    /// plan's settings store lie over the page's options at each frame
    /// (`render_glue::graphics_rows`), as boot's lie over its launch
    /// options. The frame owner is the host service:
    /// on wasm32 `install_game` hands it to the page
    /// (`render_glue::take_page_frames`) and [`PageDraw`] draws each sealed
    /// frame in the step that saw its `Swap`; natively (the host tests) it
    /// is the owner's own thread, which draws the same frames from the
    /// same mailbox, and [`PageDraw`] only counts them.
    #[cfg(feature = "draw")]
    pub mod draw {
        use std::cell::RefCell;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};

        use game::render_glue::Installed;
        use runtime::Runtime;

        use super::lock;
        use crate::machine::{Presented, Presenter};

        /// The canvas's size in device pixels and the Graphics rows: what
        /// the renderer draws at and with, read at each frame.
        #[derive(Clone, Copy, Debug, PartialEq)]
        struct View {
            size: (u32, u32),
            options: native_render::RenderOptions,
        }

        static VIEW: Mutex<Option<View>> = Mutex::new(None);

        /// The game is on its way from a match to the main menu
        /// (`game::return_to_menu`): the canvas is black until the menu's own
        /// frames.
        static RETURNING: AtomicBool = AtomicBool::new(false);

        pub(super) fn returning(on: bool) {
            RETURNING.store(on, Ordering::Relaxed);
        }

        /// The settings store's Graphics rows over the page's options
        /// (`render_glue::graphics_rows`), once `install` has the store.
        type Rows = Box<dyn Fn(native_render::RenderOptions) -> native_render::RenderOptions + Send>;
        static ROWS: Mutex<Option<Rows>> = Mutex::new(None);

        /// What the renderer draws with: the page's options ([`prepare`],
        /// [`set_options`]) under the in-game Graphics rows, read live, as
        /// boot lays the rows over its launch options.
        fn options() -> native_render::RenderOptions {
            let page = view().map(|v| v.options).unwrap_or_default();
            match lock(&ROWS).as_ref() {
                Some(rows) => rows(page),
                None => page,
            }
        }

        thread_local! {
            /// The page's device and presenter, until `attach` installs the
            /// renderer on them.
            static DEVICE: RefCell<Option<(gfx::GfxContext, gfx::Presenter)>> = const { RefCell::new(None) };
            /// The presenter `attach` made, until the page takes it.
            static READY: RefCell<Option<PageDraw>> = const { RefCell::new(None) };
        }

        /// The page's device and its canvas's presenter at `size`, drawn
        /// with `options`, for the next `WebMachine::init`. Without it a
        /// `draw` build installs no renderer and its plan has no frame
        /// step.
        pub fn prepare(ctx: gfx::GfxContext, presenter: gfx::Presenter, size: (u32, u32), options: native_render::RenderOptions) {
            *lock(&VIEW) = Some(View { size, options });
            DEVICE.with(|d| *d.borrow_mut() = Some((ctx, presenter)));
        }

        /// The canvas's new size in device pixels, from the next frame;
        /// the renderer ignores zero sizes.
        pub fn resize(size: (u32, u32)) {
            if let Some(view) = lock(&VIEW).as_mut() {
                view.size = size;
            }
        }

        /// The page's options under the Graphics rows, from the next frame.
        pub fn set_options(options: native_render::RenderOptions) {
            if let Some(view) = lock(&VIEW).as_mut() {
                view.options = options;
            }
        }

        fn view() -> Option<View> {
            *lock(&VIEW)
        }

        /// The canvas's size, read live: the renderer's output and the
        /// UI's fit (`game::plan::View`).
        pub(super) fn output() -> game::run_opts::NativeSize {
            Arc::new(|| view().map_or((0, 0), |v| v.size))
        }

        /// The presenter the last `WebMachine::init` made, once; `None`
        /// when it was given no device.
        pub fn take() -> Option<PageDraw> {
            READY.with(|r| r.borrow_mut().take())
        }

        /// The render's install for `attach`: boot's
        /// `render_glue::install_game` on the device [`prepare`] gave, or
        /// `install_headless` without one.
        ///
        /// - output and options: the canvas's size ([`resize`]) and the
        ///   settings store's Graphics rows over the page's options
        ///   ([`set_options`]), read live, as boot's window size and
        ///   Graphics rows are.
        /// - fps: the Frame Rate row of the plan's settings store
        ///   (`render_glue::frame_rate`), for the native frame owner's
        ///   display frames between scenes, which the page draws through
        ///   `PageFrames` (uncapped in the browser, [`browser_frame_rate`]).
        /// - `loading_screen: true`, as a played window; the host's loading
        ///   screen thread is native only, and [`PageDraw`] draws the same
        ///   frames between steps.
        /// - profile: `run_plan::compiled_render_hooks()`, which is
        ///   `film::RenderHooks::Gpu` in the `gpu` build `draw` turns on,
        ///   as boot passes it with no film: every native stage's glue.
        pub(super) fn install(rt: &Runtime, settings: &game::plan::Settings) -> Result<Installed, String> {
            let device = DEVICE.with(|d| d.borrow_mut().take());
            let (Some((ctx, presenter)), Some(_)) = (device, view()) else {
                return game::render_glue::install_headless(rt).map_err(|e| format!("render: {e:#}"));
            };
            let output = output();
            game::graphics_options::install(settings);
            game::render_glue::install_soft_flashes(settings);
            *lock(&ROWS) = Some(Box::new(game::render_glue::graphics_rows(settings)));
            let options: game::render_glue::LiveOptions = Box::new(options);
            game::render_glue::install_game(
                rt,
                ctx,
                presenter,
                output,
                game::render_glue::frame_rate(Some(settings)),
                options,
                true,
                game::run_plan::compiled_render_hooks(),
            )
            .map_err(|e| format!("render: {e:#}"))
        }

        /// After the plan: with a renderer, the [`PageDraw`] that keeps
        /// `installed` is held for [`take`]; without one `installed` goes
        /// back to `attach`.
        pub(super) fn ready(installed: Installed) -> Result<Option<Installed>, String> {
            if !installed.has_renderer() {
                return Ok(Some(installed));
            }
            #[cfg(target_arch = "wasm32")]
            let frames = game::render_glue::take_page_frames().ok_or("render: install_game left the page no frames")?;
            let draw = PageDraw {
                #[cfg(target_arch = "wasm32")]
                frames,
                #[cfg(target_arch = "wasm32")]
                own: OwnFrames::default(),
                _installed: installed,
                drawn: 0,
            };
            READY.with(|r| *r.borrow_mut() = Some(draw));
            Ok(None)
        }

        /// The machine's presenter on the page, over what
        /// `render_glue::install_game` installed. On wasm32, in the step
        /// that saw a `Swap`: the canvas's size and rows applied, then the
        /// newest sealed frame (or the blend toward it) drawn on the canvas
        /// and presented (`native_render::PageFrames::frame`); at a page
        /// frame with no present, the display frame between ticks that is
        /// due (`PageFrames::idle`). Natively the frame owner's thread
        /// draws both.
        pub struct PageDraw {
            #[cfg(target_arch = "wasm32")]
            frames: native_render::PageFrames,
            #[cfg(target_arch = "wasm32")]
            own: OwnFrames,
            /// The renderer's install (its UI layout, the native owner's
            /// thread), kept for the machine's life.
            _installed: Installed,
            drawn: u64,
        }

        /// What the page draws while the game draws nothing, the native
        /// window's two loading pictures: the loading screen moving on
        /// through a level's load (`game::loading_host`), and black on the way
        /// back to the menu ([`RETURNING`]).
        #[cfg(target_arch = "wasm32")]
        #[derive(Default)]
        struct OwnFrames {
            host: game::loading_host::Host,
            /// When the loading screen was last asked for.
            looked: Option<timeline::host_clock::Instant>,
            /// The canvas is black already.
            black: bool,
        }

        #[cfg(target_arch = "wasm32")]
        impl OwnFrames {
            /// The one due between two steps.
            fn between(&mut self) -> Option<native_render::Frame> {
                if RETURNING.load(Ordering::Relaxed) {
                    return if std::mem::replace(&mut self.black, true) { None } else { self.host.black() };
                }
                self.black = false;
                let now = timeline::host_clock::Instant::now();
                if self.looked.is_some_and(|at| now.saturating_duration_since(at) < game::loading_host::POLL) {
                    return None;
                }
                self.looked = Some(now);
                self.host.loading()
            }

            /// The one that takes the place of the frame the game just made:
            /// black, for the match's last frames and the menu's unready ones.
            fn over(&mut self) -> Option<native_render::Frame> {
                self.black = RETURNING.load(Ordering::Relaxed);
                self.black.then(|| self.host.black()).flatten()
            }
        }

        impl PageDraw {
            /// On wasm32 the frames drawn and shown so far; natively the
            /// presents handed to the frame owner's thread.
            pub fn drawn(&self) -> u64 {
                self.drawn
            }
        }

        #[cfg(target_arch = "wasm32")]
        impl PageDraw {
            /// The canvas's size and rows, applied before either draw.
            fn follow_view(&mut self) {
                if let Some(view) = view() {
                    self.frames.resize(view.size);
                    self.frames.set_options(options());
                }
            }
        }

        impl Presenter for PageDraw {
            #[cfg(target_arch = "wasm32")]
            fn present(&mut self, _frame: Presented) {
                self.follow_view();
                if let Some(frame) = self.own.over() {
                    game::render_glue::publish_host(frame);
                }
                if self.frames.frame() {
                    self.drawn += 1;
                }
            }

            /// The page's own frame when one is due ([`OwnFrames`]), or else
            /// the display frame between ticks that is due now
            /// (`native_render::PageFrames::idle`, the owner's loop on the
            /// page's clock).
            #[cfg(target_arch = "wasm32")]
            fn between(&mut self) -> bool {
                self.follow_view();
                let own = self.own.between().is_some_and(game::render_glue::publish_host);
                // Between ticks of the match there is nothing to show over black.
                let drawn = if own { self.frames.frame() } else { !self.own.black && self.frames.idle(timeline::host_clock::Instant::now()) };
                self.drawn += u64::from(drawn);
                drawn
            }

            #[cfg(not(target_arch = "wasm32"))]
            fn present(&mut self, _frame: Presented) {
                self.drawn += 1;
            }
        }
    }


    fn browser_water(root: &std::path::Path, vfs: Option<Arc<Mutex<vfs::Vfs>>>) -> game::registration::LevelWater {
        let root = (!root.as_os_str().is_empty()).then(|| root.to_owned());
        game::registration::LevelWater::with_file(game::map_slots::active_file_of, move |bsp, file| {
            let playing = h3_game::level_water::Playing { map: bsp.map_name(), bsp: bsp.index, checksum: bsp.checksum };
            root.as_deref().map_or_else(Default::default, |root| {
                h3_game::level_water::load(root, playing, || {
                    game::map_override::level_files(vfs.as_deref()?, playing.map, file.as_deref())
                })
            })
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use game::plan::{Host, memory_settings, register_game};
        use runtime::guest::Permissions;
        use runtime::{Dispatch, Guest};
        use std::path::Path;

        #[test]
        fn the_ring_keeps_the_newest_second_in_whole_frames() {
            let pcm = Pcm::default();
            pcm.push(&[0.5, -0.5, 2.0, -2.0]);
            let mut out = [0.0; 3];
            // Three slots take one whole frame.
            assert_eq!(pcm.take(&mut out), 2);
            assert_eq!(out[..2], [0.5, -0.5]);
            let mut out = [0.0; 8];
            // Clamped as the output clamps.
            assert_eq!(pcm.take(&mut out), 2);
            assert_eq!(out[..2], [1.0, -1.0]);
            assert!(pcm.is_empty());
            let second = vec![0.25; PCM_CAPACITY];
            pcm.push(&[1.0, 1.0]);
            pcm.push(&second);
            assert_eq!(pcm.len(), PCM_CAPACITY);
            let mut out = [0.0; 2];
            pcm.take(&mut out);
            assert_eq!(out, [0.25, 0.25], "the oldest frame went first");
        }

        /// The browser's DirectSound install sets its mixer up as boot's
        /// audible path does: the page's switches reach it.
        #[test]
        fn the_page_mixer_takes_the_audible_setup() {
            let mixer = Arc::new(Mutex::new(audio::Mixer::new(AUDIO_RATE)));
            mixer.lock().unwrap().set_distance_reverb(!page_switches().distance_reverb());
            audible(&mixer);
            assert_eq!(mixer.lock().unwrap().distance_reverb(), page_switches().distance_reverb());
        }

        // As in h2rt_init, install the tag definitions and the baked UI
        // documents before registration asks for the first screen.
        fn page_registry() -> hooks::Registry {
            tags::defs::install(tag_defs_data::FILES);
            crate::content::register_games();
            let switches = page_switches();
            let _ = crate::content::set(&|name| switches.feature(name, true));
            hooks::Registry::new(switches)
        }

        /// The browser's plan (`web_runtime::services::install_plan`): the
        /// page's switches, no data root, packages or disc, no telemetry, and
        /// a Live HLE signed in to a server. It registers, and the features
        /// Live turns on keep off the filesystem with no data root.
        #[test]
        fn the_browser_plan_registers_with_live_and_no_data_root() {
            let rt = Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
            let live = live_hle::Hle::new(live_hle::LiveConfig {
                enabled: true,
                server_url: Some("https://live.example".into()),
                ..Default::default()
            })
            .unwrap();
            let mut features = page_registry();
            let nowhere = Path::new("");
            let game = register_game(
                &mut features,
                Host {
                    games: GAMES,
                    level_water: Some(browser_water(nowhere, None)),
                    rt: &rt,
                    vfs: None,
                    settings: Some(memory_settings()),
                    campaigns: None,
                    level: None,
                    data_root: nowhere,
                    packages: nowhere,
                    disc: nowhere,
                    live: Some(live),
                    telemetry: Err("the browser has no telemetry transport".to_owned()),
                    xa: None,
                    presents: false,
                    agent: false,
                },
            );
            assert!(game.is_ok(), "{:#}", game.err().unwrap());
            let store = game::game_variants::store();
            assert!(store.lock().unwrap().root().is_none(), "the game variant store is in memory");
        }

        /// The browser's plan on the dev server (`agent=1`): the agent and its
        /// tick observer are in it.
        #[test]
        fn the_browser_plan_with_the_agent_has_its_tick_observer() {
            let rt = Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
            let mut features = page_registry();
            let nowhere = Path::new("");
            let game = register_game(
                &mut features,
                Host {
                    games: GAMES,
                    level_water: Some(browser_water(nowhere, None)),
                    rt: &rt,
                    vfs: None,
                    settings: Some(memory_settings()),
                    campaigns: None,
                    level: None,
                    data_root: nowhere,
                    packages: nowhere,
                    disc: nowhere,
                    live: None,
                    telemetry: Err("the browser has no telemetry transport".to_owned()),
                    xa: None,
                    presents: false,
                    agent: true,
                },
            )
            .unwrap();
            assert!(game.late.agent.is_some(), "the agent is in the plan");
            let plan = features.build(&hooks::Base).map_err(|c| format!("{c:?}")).unwrap();
            assert!(plan.is_on("agent"), "the tick observer is planned");
            for id in ["h1-recordings", "campaign-squad-pools", "h1-ai-control", "h1-hud-text", "h1-scope-zoom", "level-water", "video-screen"] {
                assert!(plan.is_on(id), "missing browser feature {id}");
            }
        }

        /// The browser's Frame Rate row starts uncapped (natively 30), so the
        /// display-rate loop draws between ticks at the display's rate; a
        /// row the page kept stays as it was.
        #[test]
        fn the_browser_frame_rate_follows_the_display() {
            let settings = game::plan::memory_settings();
            let fps = settings.handle::<u32>(game::setting_defs::FPS.key);
            assert_eq!(fps.get(), 30);
            browser_frame_rate(&settings);
            assert_eq!(fps.get(), 0, "uncapped");

            let (kept, problems) = game::plan::text_settings("[graphics]\nfps = 60\n");
            assert!(problems.is_empty(), "{problems:?}");
            browser_frame_rate(&kept);
            assert_eq!(kept.handle::<u32>(game::setting_defs::FPS.key).get(), 60, "the page's row wins");
        }

        #[test]
        fn pad_words_are_the_xinput_report() {
            let g = gamepad_from_words(0x0011, 0x0403_02ff, 0x0807_0605, 0x8000_7fff, 0x0001_ffff);
            assert_eq!(g.buttons, input::Buttons(0x0011));
            assert_eq!(g.analog, [0xff, 2, 3, 4, 5, 6, 7, 8]);
            assert_eq!((g.thumb_lx, g.thumb_ly), (i16::MAX, i16::MIN));
            assert_eq!((g.thumb_rx, g.thumb_ry), (-1, 1));
        }

        #[test]
        fn a_disc_without_movies_skips_them_at_the_wrapper_and_the_bink_api() {
            let rt = Runtime::new(Guest::new(), Dispatch::default());
            let (mode, _, _) = game::movies_glue::install_from_disc(&rt, &[], None);
            assert_eq!(mode, bink_hle::Mode::Skip);
            rt.read_dispatch(|d| {
                assert_eq!(d.override_name(bink_hle::addr::MOVIE_START), Some("bink_hle::movie_start_skip"));
                assert_eq!(d.override_name(bink_hle::addr::BINK_OPEN), Some("bink_hle::BinkOpen (no movie)"));
            });
        }

        /// The disc's movie read through the page's disc reader, as the
        /// VFS serves it (`vfs::FileSource::Stream`): playback mode, the
        /// Bink API the player's.
        #[test]
        fn the_discs_movies_play_through_the_shared_disc_reader() {
            // A Bink 1 header and index: one 32 x 16 frame at 52, no sound.
            let mut bik = b"BIKi".to_vec();
            for v in [52u32, 1, 8, 1, 32, 16, 2997, 100, 0, 0, 52 | 1, 60] {
                bik.extend(v.to_le_bytes());
            }
            bik.resize(60, 0);
            let mut image = vec![0u8; 100];
            image.extend(&bik);
            let reader: Arc<dyn vfs::ReadAt + Send + Sync> =
                Arc::new(crate::storage::SharedDisc::new(crate::disc::BytesDisc(image)));
            let file = vfs::FileSource::Stream(vfs::StreamFile { reader, offset: 100, len: 60 });
            let rt = Runtime::new(Guest::new(), Dispatch::default());
            let files = [("intro_60".to_owned(), file.clone()), ("attract_60".to_owned(), file)];
            let (mode, hle, attract) = game::movies_glue::install_from_disc(&rt, &files, None);
            assert_eq!(mode, bink_hle::Mode::Playback);
            assert!(hle.has_source());
            assert!(matches!(attract.asset(), game::movies_glue::AssetStatus::Ready));
            // The idle timer's guard goes into the page's plan.
            let mut features = page_registry();
            attract.install(&mut features, None).unwrap();
            let plan = features.build(&hooks::Base).map_err(|c| format!("{c:?}")).unwrap();
            assert!(plan.is_on("attract"));
            rt.read_dispatch(|d| {
                assert_eq!(d.override_name(bink_hle::addr::BINK_OPEN), Some("bink_hle::BinkOpen"));
            });
            // The header opens through the reader, as BinkOpen would.
            hle.prepare("intro_60").map(drop).or_else(|e| match e {
                // The made-up frame decodes or not; the header must open.
                bink_hle::MovieOpenError::FirstFrame => Ok(()),
                other => Err(other),
            }).expect("the header opens through the disc reader");
        }

        #[test]
        fn guest_ram_reads_through_the_runtime_and_refuses_writes() {
            let mut memory = Guest::new();
            memory.map_zeroed(0x10000, 0x1000, Permissions::RW).unwrap();
            let rt = Runtime::new(memory, Dispatch::default());
            rt.memory().set_u32(0x10010, 0xfeed_f00d).unwrap();
            let mut ram = GuestRam(Arc::clone(&rt));
            assert_eq!(ram.u32(0x10010), Ok(0xfeed_f00d));
            assert!(ram.u32(0x5000_0000).is_err());
            assert!(ram.set_u32(0x10010, 0).is_err());
            assert_eq!(rt.memory().u32(0x10010).unwrap(), 0xfeed_f00d);
        }
    }
}
