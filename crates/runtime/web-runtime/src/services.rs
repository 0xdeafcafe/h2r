//! The HLE services on the browser's machine (docs/runtime/web-runtime.md,
//! "Services"): what the host's boot installs around the kernel
//! (`crates/apps/boot`, `crates/extensions/game`'s `xapi_glue`,
//! `dsound_glue` and `render_glue`), for one worker thread with no clock,
//! no thread and no device.
//!
//! - **XAPI** (`xapi::register`) over the kernel's VFS, with an
//!   `InputManager` whose one backend is `input::backend::page::PagePads`:
//!   the page sets each port's Xbox report once a frame (`set_pad`,
//!   `h2rt_pad`), and `service` carries it into the guest's XInput.
//! - **DirectSound** (`dsound::register`, the native WMA codec, the
//!   completion DPC) on a 48 kHz mixer with logical pacing. `service`
//!   brings audio time up to the kernel's logical clock; the rendered
//!   stereo samples wait in a ring for the page (`take_samples`,
//!   `h2rt_audio_take`), which an AudioWorklet plays.
//! - **Movies** (`bink_hle::register_skip`): every movie skipped at the
//!   engine's movie-start wrapper, as on a host with no movie source.
//! - **D3D**: the guest's Direct3D entries (`render_bridge::guest_entries`),
//!   the frame wait and the 60 Hz vblank (`render_bridge::frame_wait`), and
//!   a feature plan with the boot's every-run render rows and the frame step
//!   (`render_bridge::render_frame`, `scene_step`), and the resource
//!   caches' flushes and waits without the GPU kick (`CacheFlush`, the
//!   host's `sim_bridge::cache_flush`). Each `Swap` raises the
//!   machine's `PresentSignal`, so the step that saw it ends there and
//!   hands its presenter the frame; with feature `draw`, `draw::PageDraw`
//!   is that presenter and draws the sealed scene on the canvas.
//!
//! [`attach`] is the one call `WebMachine::init` makes. Without feature
//! `services` it does nothing.

#[cfg(not(feature = "services"))]
use crate::machine::WebMachine;

#[cfg(feature = "services")]
pub use enabled::*;

/// Without feature `services`: nothing to attach.
#[cfg(not(feature = "services"))]
pub fn attach(_web: &WebMachine, _xbe: &[u8]) -> Result<(), String> {
    Ok(())
}

#[cfg(feature = "services")]
mod enabled {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    use guest_layout::memory::{GuestMemory, MemFault};
    use input::backend::page::PagePads;
    use runtime::Runtime;

    use crate::machine::{PresentSignal, WebMachine};

    /// The mixer's rate: the host's DirectSound install's.
    pub const AUDIO_RATE: u32 = 48_000;
    /// Samples the ring keeps for the page: one second of stereo. Older
    /// samples go first when the page does not take them.
    pub const PCM_CAPACITY: usize = 2 * AUDIO_RATE as usize;

    pub type SharedXapi = Arc<Mutex<xapi::Xapi<xapi::VfsStorage>>>;

    /// What [`attach`] installed, kept for [`service`] and the exports.
    pub struct Services {
        runtime: Arc<Runtime>,
        kernel: Arc<kernel::Kernel>,
        xapi: SharedXapi,
        pads: PagePads,
        audio: Audio,
        /// The feature plan's hooks, installed for the machine's life.
        _plan: hooks::Installed,
        /// `xapi::service_input` calls that failed.
        input_errors: u64,
    }

    /// DirectSound and its output.
    pub struct Audio {
        pub hle: Arc<dsound::Hle>,
        pub output: dsound::Output,
        pub wma: Arc<dsound::xwma::WmaHle>,
        pub completion_dpc: u32,
        pub pcm: Pcm,
    }

    thread_local! {
        static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
    }

    /// The machine whose swaps [`swapped`] raises: `frame_wait::on_swap`
    /// takes a plain `fn()`, set once per process.
    static SIGNAL: Mutex<Option<PresentSignal>> = Mutex::new(None);

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Install every service on `web`'s runtime and kernel, after its VFS
    /// is attached. `xbe` is the image (the WMA codec's tables come from
    /// it). A later call replaces the services kept for [`service`].
    pub fn attach(web: &WebMachine, xbe: &[u8]) -> Result<(), String> {
        let runtime = Arc::clone(web.runtime());
        let kernel = Arc::clone(web.kernel());
        // The boot's order: the D3D overrides and vblank, DirectSound,
        // XAPI, then the feature plan over them (crates/apps/boot/src/lib.rs).
        install_d3d(&runtime, &kernel, web.present_signal())?;
        let audio = install_dsound(&runtime, &kernel, xbe)?;
        let (xapi, pads) = install_xapi(&runtime, &kernel)?;
        install_movies(&runtime);
        let plan = install_plan(&runtime)?;
        SERVICES.with(|s| {
            *s.borrow_mut() = Some(Services {
                runtime,
                kernel,
                xapi,
                pads,
                audio,
                _plan: plan,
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
            s.audio
                .output
                .advance_to(s.kernel.clock().counter())
                .map_err(|e| format!("dsound: {e:?}"))?;
            Ok(s.audio.pcm.len())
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

    /// Raises the attached machine's [`PresentSignal`]: a `Swap`.
    fn swapped() {
        if let Some(signal) = lock(&SIGNAL).as_ref() {
            signal.presented();
        }
    }

    /// The guest's D3D entries and frame wait, the vblank on the 60 Hz
    /// logical clock, and each `Swap` as a present (the host's
    /// `render_glue::install_headless` and `presents::install`).
    fn install_d3d(rt: &Runtime, k: &kernel::Kernel, signal: PresentSignal) -> Result<(), String> {
        rt.edit_dispatch(|d| {
            render_bridge::guest_entries::register(d);
            render_bridge::frame_wait::register(d);
        });
        *lock(&SIGNAL) = Some(signal);
        render_bridge::frame_wait::on_swap(swapped);
        k.add_periodic(kernel::periodic::Source {
            name: "vblank",
            rate: kernel::periodic::Rate::HZ_60,
            max_catch_up: 4,
            handler: Box::new(render_bridge::frame_wait::clocked_vblanks()),
        })
        .map(drop)
        .map_err(|e| format!("vblank source: {e:?}"))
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
        output.tap_samples(move |samples: &[f32]| tap.push(samples));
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
            output,
            wma,
            completion_dpc,
            pcm,
        })
    }

    /// XAPI over the kernel's VFS with the page's pads (the host's
    /// `xapi_glue::register_with`).
    fn install_xapi(rt: &Runtime, k: &kernel::Kernel) -> Result<(SharedXapi, PagePads), String> {
        let vfs = k.vfs().ok_or("xapi: the kernel has no VFS")?;
        let pads = PagePads::new();
        let mut input = input::InputManager::new(input::host::ConvertConfig::default()).map_err(|e| format!("input: {e}"))?;
        input.add_backend(Box::new(pads.clone()));
        let mut config = xapi::Config::for_gamepad(xapi::register::addr::XDEVICE_TYPE_GAMEPAD);
        config.devices.voice = Some(xapi::VoiceTypes::RETAIL);
        let x = xapi::Xapi::new(config, input, xapi::VfsStorage::new(vfs)).map_err(|e| format!("xapi: {e}"))?;
        let x = Arc::new(Mutex::new(x));
        let mut registered = None;
        rt.edit_dispatch(|d| registered = Some(xapi::register(d, &x, xapi::GuestLayout::default())));
        registered
            .expect("edit_dispatch runs its closure")
            .map_err(|e| format!("xapi::register: {e}"))?;
        Ok((x, pads))
    }

    /// Every movie skipped: `bink_hle`'s skip mode, the engine's movie-start
    /// wrapper (`0x00156090`) starting nothing and the Bink API answered as
    /// with no movie (the host's `movies_glue::install` with no movie
    /// source). Without it the retail player opens `intro_60.bik` and the
    /// movie's draw (`0x00156960`) begins its screen-quad batch through the
    /// D3D device `[0x00407488]`, which no one makes: a read of address 0 at
    /// `0x00035c51`.
    fn install_movies(rt: &Runtime) {
        let hle = bink_hle::BinkHle::skip_only();
        rt.edit_dispatch(|d| {
            bink_hle::register_skip(d, &hle);
        });
    }

    /// The resource caches' flushes and blocking waits without the GPU kick
    /// and fence peek (docs/graphics/d3d-nv2a.md, "NV2A register window"):
    /// the part of the host's `sim_bridge::sim_native::SimNative` that is
    /// `sim_bridge::cache_flush`, over the same tables
    /// (`engine::native_cache_flush::TABLE`,
    /// `guest_layout::points::cache_wait::WAITS`), with the same labels.
    /// Retail opens each flush and wait with `mov edx,[0x407488]`,
    /// `CDevice_KickOff` and a read of `[edx+0x934]`; the D3D device is
    /// never made, so the lifted flush `0x12d0a0`, reached from the frame
    /// loop when the main menu starts a game, faults at `0x12d0cf`.
    /// `SimNative`'s other rows (the object, animation, collision, effect
    /// and seat ports) stay out with the tick driver they run beside.
    struct CacheFlush;

    impl CacheFlush {
        /// The body labels, as `sim_bridge::cache_flush` installs them.
        const LABEL: &'static str = "cache flush";
        const WAIT_LABEL: &'static str = "cache wait";
    }

    /// The guest's own code at `pc`: an entry, or a resume `site` (the
    /// host's `sim_bridge::sim_objects::original`).
    fn original(
        cpu: &mut runtime::CpuAbi,
        ctx: &mut runtime::ExecCtx,
        pc: u32,
        site: bool,
    ) -> Result<runtime::TransferAbi, runtime::GuestFault> {
        let original = if site {
            ctx.runtime().resolve_original_resume(pc)
        } else {
            ctx.runtime().resolve_original(pc).map(|h| (h, pc))
        };
        let (handler, selector) = original.ok_or(runtime::GuestFault {
            addr: pc,
            len: 1,
            access: runtime::guest::Access::Execute,
            reason: runtime::guest::FaultReason::Unmapped,
        })?;
        Ok(handler.invoke(cpu, ctx, selector))
    }

    impl hooks::Feature for CacheFlush {
        fn manifest(&self) -> hooks::Manifest {
            hooks::Manifest::new("cache-flush", "Resource cache flushes and waits without the GPU kick")
                .always_on()
                .doc("docs/graphics/d3d-nv2a.md")
        }

        fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
            for &body in engine::native_cache_flush::TABLE.bodies() {
                let point = body.point;
                b.raw()
                    .implement(point, Self::LABEL, move |cpu, ctx, pc| {
                        let site = pc != point.base && body.sites.contains(&pc);
                        if pc != point.base && !site {
                            return original(cpu, ctx, pc, false);
                        }
                        let mut mem = ctx.memory();
                        body.segment(cpu, &mut mem, pc)
                    })
                    .resumes(body.sites)
                    .context_only();
            }
            // The wait yields the host thread (a no-op on wasm32; the
            // kernel's preempt switches guest threads) and resumes after the
            // guest's `SwitchToThread`, leaving the retries to retail.
            for wait in &guest_layout::points::cache_wait::WAITS {
                b.raw()
                    .before(&wait.site, Self::WAIT_LABEL, move |_| {
                        std::thread::yield_now();
                        Ok(hooks::Flow::Return(runtime::TransferAbi::resume(wait.resume)))
                    })
                    .context_only();
            }
            Ok(())
        }
    }

    /// The feature plan: the boot's every-run rows that need neither the
    /// game crate nor a clock (`crates/apps/boot/src/registration.rs`,
    /// `register_core`), the frame step a windowed run adds, and the cache
    /// flushes of `SimNative` ([`CacheFlush`]). Left out: the simulation
    /// rows (`sim_bridge`'s tick driver, sound table, World, physics, and
    /// `SimNative`'s ports), whose tick ledger reads `Instant`
    /// (`engine::sim_tick`), so the lifted tick runs; and every row of the
    /// game crate (agent, HUD, UI kit, the native stages' glue).
    fn install_plan(rt: &Runtime) -> Result<hooks::Installed, String> {
        let mut features = hooks::Registry::new(hooks::Switches::defaults());
        let leaves = hooks::leaves::EngineLeaves;
        let cache_flush = CacheFlush;
        let rasterizer = render_bridge::rasterizer::Rasterizer;
        let decal_pool = render_bridge::decal_pool::DecalPool;
        let cache_flush = render_bridge::cache_flush::CacheFlush;
        let timing = render_bridge::render_timing::RenderTiming::new();
        let display = render_bridge::display::Display;
        let loading = render_bridge::native_hud::CampaignLoading;
        let map_work = render_bridge::native_map_work::NativeMapWork;
        let scene = render_bridge::scene_step::FrameSceneStep::default();
        let frame = render_bridge::render_frame::RenderFrame::default();
        let rows: [&dyn hooks::Feature; 10] = [
            &leaves,
            &cache_flush,
            &rasterizer,
            &decal_pool,
            &cache_flush,
            &timing,
            &display,
            &loading,
            &map_work,
            &scene,
            &frame,
        ];
        for row in rows {
            features.add(row).map_err(|e| format!("feature plan: {e}"))?;
        }
        let plan = features.build(&hooks::Base).map_err(|conflicts| {
            let c: Vec<String> = conflicts.iter().map(ToString::to_string).collect();
            format!("feature plan refused: {}", c.join("; "))
        })?;
        plan.install(rt).map_err(|e| format!("installing the feature plan: {e}"))
    }

    /// The page's entry points for the services (wasm32 only), beside
    /// `h2rt_step`: the worker calls `h2rt_service` after each step, sets
    /// its pads with `h2rt_pad` before it, and moves samples to its
    /// AudioWorklet with `h2rt_audio_take`.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    mod exports {
        fn log(line: &str) {
            // SAFETY: a readable UTF-8 slice for the call.
            unsafe { crate::host::log(line.as_ptr(), line.len() as u32) };
        }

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
    }

    /// The frame step's scenes drawn on the page's canvas (feature `draw`).
    #[cfg(feature = "draw")]
    pub mod draw {
        use std::sync::{Arc, Mutex};

        use frame_scene::mailbox::{self, Mode, Publisher};

        use super::lock;
        use crate::machine::{Presented, Presenter};

        /// Where sealed frames go: the newest [`PageDraw`]'s mailbox.
        static FRAMES: Mutex<Option<Publisher<native_render::Frame>>> = Mutex::new(None);

        /// The machine's presenter on the page: in the step that saw a
        /// `Swap`, the frame step's newest sealed frame drawn whole on the
        /// canvas and presented (`native_render::PageFrames::frame`).
        ///
        /// The worker makes it once the canvas is up:
        /// `gfx::options::set(GfxOptions::web())`,
        /// `GfxContext::for_offscreen_canvas(canvas).await`,
        /// `gfx::Presenter::new(&ctx, surface, size)` and
        /// `native_render::Renderer::with_options(ctx, size, options)`, then
        /// `WebMachine::set_presenter(Box::new(PageDraw::new(renderer, presenter)))`.
        pub struct PageDraw {
            frames: native_render::PageFrames,
            drawn: u64,
        }

        impl PageDraw {
            /// Opens a paced mailbox and points the frame step's seal at it.
            pub fn new(renderer: native_render::Renderer, presenter: gfx::Presenter) -> Self {
                let (publisher, receiver) = mailbox::channel(Mode::Paced);
                *lock(&FRAMES) = Some(publisher);
                render_bridge::scene_step::set_seal_observer(Some(render_bridge::scene_step::SealObserver { sealed, reset }));
                Self {
                    frames: native_render::PageFrames::new(renderer, presenter, receiver),
                    drawn: 0,
                }
            }

            /// The page's resize and options (`PageFrames::resize`,
            /// `set_options`), between steps.
            pub fn frames(&mut self) -> &mut native_render::PageFrames {
                &mut self.frames
            }

            /// Frames drawn and shown so far.
            pub fn drawn(&self) -> u64 {
                self.drawn
            }
        }

        impl Presenter for PageDraw {
            fn present(&mut self, _frame: Presented) {
                if self.frames.frame() {
                    self.drawn += 1;
                }
            }
        }

        /// The frame step sealed `scene`: its frame, with the ops its stages
        /// pushed, goes to the page (the host's `render_glue::sealed`, with
        /// no world marks, captures or probes).
        fn sealed(_: u64, scene: Arc<frame_scene::FrameScene>) {
            let present = gfx::present_camera::Present::Guest {
                image: None,
                reference: false,
            };
            let frame = native_render::frame_builder().seal(scene, present);
            if let Some(frames) = lock(&FRAMES).as_ref() {
                let _ = frames.publish(frame);
            }
        }

        /// The scene timeline was cut: the frame being built is dropped.
        fn reset() {
            native_render::frame_builder().discard();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use runtime::guest::Permissions;
        use runtime::{Dispatch, Guest};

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

        #[test]
        fn pad_words_are_the_xinput_report() {
            let g = gamepad_from_words(0x0011, 0x0403_02ff, 0x0807_0605, 0x8000_7fff, 0x0001_ffff);
            assert_eq!(g.buttons, input::Buttons(0x0011));
            assert_eq!(g.analog, [0xff, 2, 3, 4, 5, 6, 7, 8]);
            assert_eq!((g.thumb_lx, g.thumb_ly), (i16::MAX, i16::MIN));
            assert_eq!((g.thumb_rx, g.thumb_ry), (-1, 1));
        }

        #[test]
        fn movies_are_skipped_at_the_wrapper_and_the_bink_api() {
            let rt = Runtime::new(Guest::new(), Dispatch::default());
            install_movies(&rt);
            rt.read_dispatch(|d| {
                assert_eq!(d.override_name(bink_hle::addr::MOVIE_START), Some("bink_hle::movie_start_skip"));
                assert_eq!(d.override_name(bink_hle::addr::BINK_OPEN), Some("bink_hle::BinkOpen (no movie)"));
            });
        }

        /// The host's `sim_bridge::cache_flush` test, over the web's row:
        /// each flush is Rust at its entry with its return sites.
        #[test]
        fn every_cache_flush_installs_with_its_sites() {
            let mut registry = hooks::Registry::new(hooks::Switches::defaults());
            registry.add(&CacheFlush).unwrap();
            let plan = registry.build(&hooks::Base).unwrap();
            for body in engine::native_cache_flush::TABLE.bodies() {
                let implement = plan.chains[&body.point.base].implement.as_ref().unwrap();
                assert_eq!(implement.label, CacheFlush::LABEL, "{}", body.point.name);
                assert_eq!(implement.continuation_sites().0, body.sites, "{}", body.point.name);
            }
            for wait in &guest_layout::points::cache_wait::WAITS {
                let chain = &plan.chains[&wait.site.base];
                assert!(chain.before.iter().any(|h| h.label == CacheFlush::WAIT_LABEL), "{}", wait.site.name);
            }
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
