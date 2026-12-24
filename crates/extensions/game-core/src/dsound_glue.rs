//! Installs crates/platform/dsound through `dsound::register` (docs/platform/dsound/dsound.md "Boot
//! integration") with a headless mixer. Completion events go through the
//! kernel, pinned with `Kernel::reference_dispatcher` so a closed handle
//! still gets its signal. The game's WMA codec runs natively
//! (`dsound::xwma`). Audio time is logical (docs/platform/dsound/dsound.md "Boot
//! integration"): an output thread with `Pacing::Logical` into a
//! `NullSink`, which the runner drives with [`advance`] between slices, so
//! a run stays deterministic. A played session (`h2 play`) renders on the
//! output's own real-time clock instead ([`AudioClock::Realtime`],
//! `Pacing::Realtime`), so a slow frame never runs the device dry. When
//! every guest thread waits and only audio is still due to finish
//! something, [`wake_idle`] moves logical time on to the next audio
//! quantum instead of reporting a deadlock.

use std::sync::{Arc, Mutex};

use dsound::{DirectSound, Hle, Layout};

pub use crate::audio_loop_agent::{install as add_loop_agent_method, install_for_plan as add_loop_agent_feature};

/// Read-only routing view for comparing one emitter at several distances.
#[cfg(feature = "local-io")]
pub fn add_agent_methods(agent: &agent::Agent, mixer: Arc<Mutex<audio::Mixer>>) {
    crate::bot_glue::audio::add_agent_method(agent);
    agent.add_method(
        agent_proto::method::AUDIO_VOICES,
        agent::Access::Read,
        move |params| voice_levels(&mixer, params),
    );
    agent.add_method(agent_proto::method::AUDIO_REQUESTS, agent::Access::Read, |params| {
        requests_json(&sim_bridge::sim_sound::entries::recent_requests(), params, &tag_name)
    });
}

/// The loaded map's path for a tag datum, `None` when the map does not name it.
#[cfg(feature = "local-io")]
fn tag_name(datum: u32) -> Option<String> {
    sim_bridge::tag_names::path_of(datum)
}

/// `audio.requests {since_tick?, max?}`: the requests from `since_tick` on,
/// the last `max` of them, oldest first, each with its tag's path.
#[cfg(feature = "local-io")]
fn requests_json(
    notes: &[sim_bridge::sim_sound::entries::RequestNote],
    params: serde_json::Value,
    name: &dyn Fn(u32) -> Option<String>,
) -> Result<serde_json::Value, agent_proto::RpcError> {
    use serde_json::json;
    let bad = |m: String| agent_proto::RpcError::new(agent_proto::code::INVALID_PARAMS, m);
    let mut since = 0u32;
    let mut max = notes.len();
    match &params {
        serde_json::Value::Null => {}
        serde_json::Value::Object(o) => {
            for (k, v) in o {
                let n = v.as_u64().ok_or_else(|| bad(format!("audio.requests {k}: a non-negative whole number")))?;
                match k.as_str() {
                    "since_tick" => since = u32::try_from(n).map_err(|_| bad("since_tick: past the tick range".into()))?,
                    "max" => max = usize::try_from(n).unwrap_or(usize::MAX),
                    _ => return Err(bad(format!("audio.requests takes since_tick and max, not {k}"))),
                }
            }
        }
        _ => return Err(bad("audio.requests takes an object".into())),
    }
    let from = notes.iter().filter(|n| n.tick >= since).count();
    let skip = from.saturating_sub(max);
    let rows = notes
        .iter()
        .filter(|n| n.tick >= since)
        .skip(skip)
        .map(|n| {
            json!({
                "tick": n.tick, "tag": format!("{:#010x}", n.tag), "name": name(n.tag),
                "owner": n.owner, "object": n.object.map(|o| format!("{o:#010x}")),
                "outcome": n.outcome,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "requests": rows, "kept": notes.len(), "capacity": sim_bridge::sim_sound::entries::REQUESTS,
    }))
}

#[cfg(feature = "local-io")]
fn voice_levels(
    mixer: &Mutex<audio::Mixer>,
    params: serde_json::Value,
) -> Result<serde_json::Value, agent_proto::RpcError> {
    use serde_json::json;
    if !(params.is_null() || params.as_object().is_some_and(|p| p.is_empty())) {
        return Err(agent_proto::RpcError::new(
            agent_proto::code::INVALID_PARAMS,
            "audio.voices takes no params",
        ));
    }
    let (rows, distance_reverb, reverb_active, objects) = {
        let m = mixer.lock().unwrap_or_else(|e| e.into_inner());
        (
            m.voice_levels(),
            m.distance_reverb(),
            m.reverb().is_some_and(|e| !e.is_silent()),
            m.object_assignments(),
        )
    };
    let feed = sim_bridge::sim_sound::entries::feed_voices();
    let sound_row = |f: &sim_sound::feed::FeedVoice| {
        json!({
            "handle": f.handle, "tag": f.tag, "name": tag_name(f.tag), "range": f.range, "permutation": f.permutation,
            "loop": f.looping.map(|(l, _)| l), "track": f.looping.map(|(_, t)| t),
            "silent": f.silent, "output": f.output,
            "plays": match f.kind {
                sim_sound::feed::FeedKind::Buffer => "buffer",
                sim_sound::feed::FeedKind::Stream => "stream",
                sim_sound::feed::FeedKind::Waiting => "waiting",
            },
        })
    };
    // Sounds whose clip is still decoding have no voice yet.
    let pending = feed.iter().filter(|f| f.voice.is_none()).map(&sound_row).collect::<Vec<_>>();
    let voices = rows.into_iter().map(|v| {
        // The table sounds this voice plays, or that this mix-in places:
        // their tag, the permutation drawn, and the loop and track if any.
        let sound = feed.iter().filter(|f| f.voice == Some(v.id) || f.bus == Some(v.id)).map(&sound_row).collect::<Vec<_>>();
        let bins = v.bins.map(|pairs| pairs.into_iter().map(|(bin, mb)| {
            let path_gain = if bin == audio::route::I3DL2 { v.room_gain } else { v.direct_gain };
            json!({ "bin": bin, "volume_mb": mb, "gain": audio::dsound::mb_to_gain(mb) * path_gain })
        }).collect::<Vec<_>>());
        // The level the voice's direct path leaves with: volume, headroom,
        // I3DL2 direct level and the 3D gain, before bin volumes and pan.
        let applied_gain = v.direct_gain * v.spatial.as_ref().map_or(1.0, |s| s.gain);
        let spatial = v.spatial.map(|s| {
            json!({
                "position": s.position, "relative": s.relative,
                "min_distance": finite(s.min_distance), "max_distance": finite(s.max_distance),
                "rolloff": s.rolloff, "distance_gain": s.distance_gain,
                "cone_gain": s.cone_gain, "gain": s.gain, "pan": s.pan,
                "front": s.front, "pitch": s.pitch
            })
        });
        json!({
            "id": v.id, "kind": v.kind, "input_bin": v.input_bin,
            "distance_units": v.distance_units, "spatial": spatial,
            "applied_gain": applied_gain, "sends_to": v.sends_to,
            "volume_mb": v.volume_mb, "bins": bins,
            "direct_gain": v.direct_gain, "room_gain": v.room_gain,
            "direct_hf_db": v.direct_hf_db, "room_hf_db": v.room_hf_db,
            "reference_hz": v.reference_hz,
            "sounds": sound
        })
    }).collect::<Vec<_>>();
    Ok(
        json!({
            "distance_reverb": distance_reverb, "reverb_active": reverb_active,
            "objects": objects, "voices": voices, "pending_sounds": pending,
            "starts": starts_json_named(&sim_bridge::sim_sound::entries::start_path(), &tag_name)
        }),
    )
}

/// `audio.voices`' `starts`: each step of the sound table's start path
/// (`0x21d110` to the mixer) with what it refused, so a silent run names
/// the step that dropped its sounds
/// ([sound-instances.md](../../../docs/engine/sim-sound/sound-instances.md#counters)).
#[cfg(all(test, feature = "local-io"))]
fn starts_json(p: &sim_bridge::sim_sound::entries::StartPath) -> serde_json::Value {
    starts_json_named(p, &tag_name)
}

/// [`starts_json`] with `name` resolving each sound's tag path.
#[cfg(feature = "local-io")]
fn starts_json_named(p: &sim_bridge::sim_sound::entries::StartPath, name: &dyn Fn(u32) -> Option<String>) -> serde_json::Value {
    let c = &p.counters;
    serde_json::json!({
        "requested": c.requested,
        "refused": {
            "sound_off": c.sound_off, "gate_off": c.gate_off, "gate_skipped": c.gate_skipped,
            "gate_no_listener": c.gate_no_listener, "gate_inaudible": c.gate_inaudible,
            "rule": c.rule_refused, "promotion": c.promotion_refused,
            "unreadable": p.refused_unreadable, "unknown_tag": p.refused_unknown_tag,
            "unknown_owner": p.refused_unknown_owner, "no_level": p.refused_no_level,
            "choose": p.refused_choose,
        },
        "admitted": p.admitted, "rejected_silent": p.rejected_silent, "rejected_full": p.rejected_full,
        "no_length": p.refused_no_length, "zero_length": p.zero_length,
        "playing": p.playing, "ended": p.ended,
        "recent_ends": p.recent_ends.iter().map(|(tag, owner, object, reason, tick, ran, length)| serde_json::json!({
            "tag": format!("{tag:#010x}"), "name": name(*tag), "owner": owner, "object": object.map(|o| format!("{o:#010x}")), "reason": reason, "tick": tick, "ran": ran, "length": length,
        })).collect::<Vec<_>>(),
        "loops": {
            "live": p.loops, "calls": p.loop_calls, "started": p.loop_starts,
            "freed_stale": p.loops_freed_stale, "deleted": p.loops_deleted,
        },
        "service_events": p.service_events, "host_connected": p.host_connected,
        "host": p.host.iter().map(|(k, v)| (k.strip_prefix("feed.").unwrap_or(k).to_owned(), serde_json::Value::from(*v))).collect::<serde_json::Map<_, _>>(),
    })
}

/// JSON has no infinity; Halo's `FLT_MAX` distances are finite and pass.
#[cfg(feature = "local-io")]
fn finite(v: f32) -> Option<f32> {
    v.is_finite().then_some(v)
}

struct KernelEvents(Arc<kernel::Kernel>);

/// A pinned kernel event; dropping it releases the pin.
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

impl dsound::Events for KernelEvents {
    fn signal(&mut self, handle: u32) -> Result<(), String> {
        self.0
            .signal_event(handle)
            .map(drop)
            .map_err(|e| e.to_string())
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

/// The DirectSound HLE and its logical-time output.
pub struct Audio {
    pub hle: Arc<Hle>,
    pub output: dsound::Output,
    /// The kernel periodic source that runs stream callbacks at DPC level
    /// every audio quantum ([`COMPLETION_RATE`]). Removing it brings back
    /// callbacks that wait for the game's next DirectSound call.
    pub completion_dpc: u32,
    /// The native WMA codec, when the image's tables loaded (a machine
    /// snapshot's `wma` section).
    pub wma: Option<Arc<dsound::xwma::WmaHle>>,
    mixer: Arc<Mutex<audio::Mixer>>,
    /// The controller-speaker sound index, while one runs.
    _pad_index: Option<crate::pad_speaker::PadIndex>,
    /// The output renders on its own clock ([`AudioClock::Realtime`]).
    realtime: bool,
}

/// The clock a played output's mixer renders on (docs/platform/dsound/dsound.md,
/// "Real-time output").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioClock {
    /// The kernel's logical time, rendered by [`advance`] between slices:
    /// guest-visible audio state is the same as a headless run's, and a
    /// frame slower than real time is heard as a dry device.
    Logical,
    /// The output thread's own clock (`dsound::Pacing::Realtime`): the
    /// device never waits on a frame, and packets complete on host time.
    Realtime,
}

impl AudioClock {
    /// Real time unless `H2_AUDIO_CLOCK=logical` (docs/runtime/switches.md).
    pub fn from_env() -> Self {
        Self::from_setting(std::env::var("H2_AUDIO_CLOCK").ok().as_deref())
    }

    fn from_setting(v: Option<&str>) -> Self {
        match v.map(str::trim) {
            Some("logical") => Self::Logical,
            _ => Self::Realtime,
        }
    }
}

/// The controller speaker for [`install_with_sinks`]: its settings (routes,
/// exclusive), its output and the on/off switch every router goes through.
pub struct PadSpeaker {
    pub config: dsound::padroute::PadSpeakerConfig,
    pub side: dsound::SideOutput,
    pub setting: Arc<crate::speaker_setting::SpeakerSetting>,
}

/// The mixer rate [`install`] uses.
const RATE: u64 = 48_000;
/// Logical ticks (100 ns) in which one more `dsound::output::QUANTUM` falls due.
pub const QUANTUM_TICKS: u64 = (dsound::output::QUANTUM * 10_000_000).div_ceil(RATE);
/// One audio quantum per period: the rate of the completion DPC, whose
/// deadlines fall on the output's grid (`Rate::ticks(n)` rounds up, so
/// quantum `n` is due at deadline `n`).
pub const COMPLETION_RATE: kernel::periodic::Rate = kernel::periodic::Rate {
    num: RATE,
    den: dsound::output::QUANTUM,
};
/// How much logical time [`wake_idle`] may add with no thread running in
/// between before the run is a deadlock after all: a looping buffer plays
/// for ever, and must not hide a real one.
pub const IDLE_LIMIT_TICKS: u64 = 10 * 10_000_000;

impl Audio {
    /// The mixer the output renders, for other sound that should go out
    /// with the game's (the movies' voices, movies_glue.rs).
    pub fn mixer(&self) -> Arc<Mutex<audio::Mixer>> {
        Arc::clone(&self.mixer)
    }

    /// Only device-paced playback can consume table frames asynchronously.
    pub fn realtime(&self) -> bool {
        self.realtime
    }

    /// Something in the mixer can still finish and signal: a playing buffer
    /// or a stream with queued packets.
    pub fn pending(&self) -> bool {
        self.mixer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_voices()
            > 0
    }
}

/// Guest-thread slices the machine has scheduled so far. [`wake_idle`]'s
/// budget is reset only when this moves: a slice that only delivered a
/// periodic callback (vblank) ends in `SliceLimit` too, and must not refill
/// the budget while every thread stays blocked.
pub fn guest_slices(m: &kernel::Machine) -> u64 {
    m.schedule().len() as u64 + m.dropped_schedule()
}

/// After `m.run(1)`: whether it ran a guest thread's slice, given
/// [`guest_slices`] from before it. A DPC (vblank, or the completion DPC
/// running a stream callback) is not one: a stream that refills itself from
/// its callback must not keep a deadlocked game looking alive.
pub fn ran_guest_thread(m: &kernel::Machine, before: u64) -> bool {
    guest_slices(m) != before && m.schedule().last() != Some(&kernel::threads::DPC_THREAD_ID)
}

/// The scheduler found no runnable thread and no timed wake. If audio is
/// pending (and `idle` logical ticks added this way since a thread last ran
/// are under [`IDLE_LIMIT_TICKS`]), advance logical time by one audio
/// quantum, render it (completing its packets and signalling their events)
/// and return true so the runner tries again. Between slices, with no
/// guest memory guard held.
pub fn wake_idle(
    a: &Audio,
    k: &kernel::Kernel,
    rt: &runtime::Runtime,
    idle: &mut u64,
) -> Result<bool, String> {
    if *idle >= IDLE_LIMIT_TICKS || !a.pending() {
        return Ok(false);
    }
    // The real-time output finishes things on host time: wait out the
    // quantum on the wall clock rather than spin logical time ahead.
    if a.realtime {
        std::thread::sleep(std::time::Duration::from_nanos(QUANTUM_TICKS * 100));
    }
    k.advance_time(rt, QUANTUM_TICKS)
        .map_err(|e| format!("advance_time: {e:?}"))?;
    *idle += QUANTUM_TICKS;
    advance(a, k)?;
    Ok(true)
}

/// Opens the sink the logical-time output plays into, on the output thread
/// (`audio::output::DeviceSink` is not `Send` on macOS).
pub type SinkOpener = Box<dyn FnOnce() -> Box<dyn audio::sink::AudioSink> + Send>;

/// A boxed sink, so [`SinkOpener`] can pick one at run time.
struct BoxedSink(Box<dyn audio::sink::AudioSink>);

impl audio::sink::AudioSink for BoxedSink {
    fn sample_rate(&self) -> u32 {
        self.0.sample_rate()
    }
    fn queued_frames(&self) -> usize {
        self.0.queued_frames()
    }
    fn free_frames(&self) -> usize {
        self.0.free_frames()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        self.0.write(samples)
    }
    fn stats(&self) -> audio::sink::SinkStats {
        self.0.stats()
    }
    fn object_slots(&self) -> usize {
        self.0.object_slots()
    }
    fn maintain(&mut self) {
        self.0.maintain()
    }
    fn connected(&self) -> bool {
        self.0.connected()
    }
}

#[cfg(feature = "local-io")]
pub fn install(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    xbe: &[u8],
) -> anyhow::Result<Audio> {
    install_with_sink(
        rt,
        k,
        xbe,
        Box::new(|| Box::new(audio::NullSink::new(RATE as u32, RATE as usize / 4))),
    )
}

/// [`install`] playing into the caller's sink (a host's audio device).
/// Pacing stays logical: audio time is the kernel's, so guest-visible audio
/// state is the same as a headless run; a host slower than real time is
/// heard as underruns, never as a different schedule.
#[cfg(feature = "local-io")]
pub fn install_with_sink(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    xbe: &[u8],
    open: SinkOpener,
) -> anyhow::Result<Audio> {
    install_with_sinks(rt, k, xbe, open, None, AudioClock::Logical)
}

/// [`install_with_sink`] with the controller speaker: a side output for the
/// routed sounds, and the sound index ([`crate::pad_speaker`]) built from
/// every map the game opens. With `pad` `None`, or its device absent, every
/// sound plays on `open`'s sink. `clock` picks who renders: the runner on
/// logical time, or the output on its own ([`AudioClock`]).
#[cfg(feature = "local-io")]
pub fn install_with_sinks(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    xbe: &[u8],
    open: SinkOpener,
    pad: Option<PadSpeaker>,
    clock: AudioClock,
) -> anyhow::Result<Audio> {
    install_parts(rt, k, Some(xbe), Some(open), pad, clock)
}

/// [`install_with_sink`] without the native WMA codec (it needs the retail
/// image's tables): the game's own codec would run. For tests of the audio
/// path that have no image.
#[cfg(feature = "local-io")]
pub fn install_without_wma(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    open: SinkOpener,
) -> anyhow::Result<Audio> {
    install_parts(rt, k, None, Some(open), None, AudioClock::Logical)
}

/// Installs the guest sound API and its logical completion clock.
pub fn install_clock_only(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    xbe: &[u8],
) -> anyhow::Result<Audio> {
    install_parts(rt, k, Some(xbe), None, None, AudioClock::Logical)
}

fn install_parts(
    rt: &Arc<runtime::Runtime>,
    k: &Arc<kernel::Kernel>,
    xbe: Option<&[u8]>,
    open: Option<SinkOpener>,
    pad: Option<PadSpeaker>,
    clock: AudioClock,
) -> anyhow::Result<Audio> {
    let mixer = Arc::new(Mutex::new(audio::Mixer::new(RATE as u32)));
    let hle = Hle::new(
        DirectSound::new(Arc::clone(&mixer), Layout::default()),
        Box::new(KernelEvents(Arc::clone(k))),
    );
    let mut r = None;
    rt.edit_dispatch(|d| r = Some(dsound::register(d, &hle)));
    r.unwrap()
        .map_err(|e| anyhow::anyhow!("dsound::register: {e:?}"))?;
    let wma = match xbe {
        Some(xbe) => {
            let wma = dsound::xwma::WmaHle::from_xbe(xbe)
                .map_err(|e| anyhow::anyhow!("dsound::xwma: {e:?}"))?;
            let mut r = None;
            rt.edit_dispatch(|d| r = Some(dsound::xwma::register(d, &wma)));
            r.unwrap()
                .map_err(|e| anyhow::anyhow!("dsound::xwma::register: {e:?}"))?;
            Some(wma)
        }
        None => None,
    };
    let (config, side, setting) = match pad {
        Some(p) => (Some(p.config), Some(p.side), Some(p.setting)),
        None => (None, None, None),
    };
    if let Some(s) = &setting {
        let hle = Arc::clone(&hle);
        s.attach_router_sink(move |router| hle.direct_sound().set_pad_router(router));
    }
    let origin = k.clock().counter();
    #[cfg(feature = "local-io")]
    let pacing = match (open.is_some(), clock) {
        (true, AudioClock::Realtime) => dsound::Pacing::Realtime {
            playout: playout_from_env(),
        },
        (true, AudioClock::Logical) => dsound::Pacing::Logical {
            origin,
            max_queued: std::time::Duration::from_millis(250),
            playout: Some(playout_from_env()),
        },
        (false, _) => dsound::Pacing::Completions { origin },
    };
    #[cfg(not(feature = "local-io"))]
    let pacing = dsound::Pacing::Completions { origin };
    let realtime = matches!(clock, AudioClock::Realtime) && open.is_some();
    let mut output = hle
        .spawn_output(
            Arc::clone(rt),
            move || BoxedSink(open.expect("playback opens a sink")()),
            dsound::OutputConfig {
                period: std::time::Duration::from_millis(5),
                pacing,
                halt_when: None,
                side,
            },
        )
        .map_err(|e| anyhow::anyhow!("dsound output: {e:?}"))?;
    // The sample half of each render runs on its own thread; `advance_to`
    // keeps the state half, so the guest sees what it always saw.
    // `H2_MIX_THREAD=0` mixes inline (docs/runtime/switches.md).
    if std::env::var_os("H2_MIX_THREAD").is_none_or(|v| v != "0") {
        output.enable_mix_thread();
    }
    // Stream callbacks at DPC level, on the output's grid: the completion
    // DPC's deadlines also stop the idle advance at every quantum, so a
    // callback runs within two quanta of its packet (docs/platform/dsound/dsound.md, "The
    // completion DPC").
    anyhow::ensure!(
        k.clock().counter() == origin,
        "logical time moved while the audio output started"
    );
    let completion_dpc = k
        .add_periodic(kernel::periodic::Source {
            name: "dsound completions",
            rate: COMPLETION_RATE,
            // One drain clears a debt: a period with nothing queued calls nothing.
            max_catch_up: 64,
            handler: Box::new(hle.completion_dpc()),
        })
        .map_err(|e| anyhow::anyhow!("dsound completion DPC: {e:?}"))?;
    let _pad_index = config
        .zip(setting)
        .and_then(|(c, s)| crate::pad_speaker::install(k, &c, s));
    Ok(Audio {
        hle,
        output,
        completion_dpc,
        wma,
        mixer,
        _pad_index,
        realtime,
    })
}

/// The jitter buffer a device plays through (or, on the real-time clock,
/// how far the output renders ahead of it): `dsound::Playout::default()`,
/// with `H2_AUDIO_LATENCY_MS` (10..=500) as the starting target.
#[cfg(feature = "local-io")]
pub fn playout_from_env() -> dsound::Playout {
    playout_from(std::env::var("H2_AUDIO_LATENCY_MS").ok().as_deref())
}

#[cfg(feature = "local-io")]
fn playout_from(latency_ms: Option<&str>) -> dsound::Playout {
    let mut p = dsound::Playout::default();
    match latency_ms.map(|v| v.trim().parse::<u32>()) {
        None => {}
        Some(Ok(ms)) if (10..=500).contains(&ms) => {
            p.target_ms = ms;
            p.max_target_ms = p.max_target_ms.max(ms + 2 * p.step_ms);
        }
        Some(_) => logging::info!(
            target: "audio", "H2_AUDIO_LATENCY_MS wants 10..=500; using {} ms",
            p.target_ms
        ),
    }
    p
}

/// `H2_AUDIO_STATS=1`: one line every [`AudioReport::EVERY`] on stderr with
/// what the audio path did in that window (docs/platform/dsound/dsound.md, "Audio stats").
#[cfg(feature = "local-io")]
pub struct AudioReport {
    last_at: timeline::host_clock::Instant,
    last: Option<(dsound::OutputStats, audio::StreamHealth)>,
    max_callbacks: usize,
}

#[cfg(feature = "local-io")]
impl AudioReport {
    pub const EVERY: std::time::Duration = std::time::Duration::from_secs(5);

    /// A reporter if `H2_AUDIO_STATS` is set (and not `0`).
    pub fn from_env() -> Option<Self> {
        std::env::var("H2_AUDIO_STATS")
            .is_ok_and(|v| v != "0" && !v.is_empty())
            .then(|| Self {
                last_at: timeline::host_clock::Instant::now(),
                last: None,
                max_callbacks: 0,
            })
    }

    /// Between slices: notes what only shows at a moment, and prints the
    /// line once a window is up.
    pub fn tick(&mut self, a: &Audio) {
        self.max_callbacks = self.max_callbacks.max(a.hle.pending_callbacks());
        let now = timeline::host_clock::Instant::now();
        let secs = now.duration_since(self.last_at).as_secs_f64();
        if secs < Self::EVERY.as_secs_f64() {
            return;
        }
        self.last_at = now;
        let out = a.output.take_window();
        let health = a
            .mixer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stream_health();
        eprintln!(
            "{}",
            audio_line(secs, &out, health, self.last.as_ref(), self.max_callbacks)
        );
        self.last = Some((out, health));
        self.max_callbacks = 0;
    }
}

/// One `H2_AUDIO_STATS` line: counters are what changed since `last`.
#[cfg(feature = "local-io")]
fn audio_line(
    secs: f64,
    out: &dsound::OutputStats,
    health: audio::StreamHealth,
    last: Option<&(dsound::OutputStats, audio::StreamHealth)>,
    max_callbacks: usize,
) -> String {
    let (po, ph) = last.copied().unwrap_or_default();
    let d = |now: u64, then: u64| now.saturating_sub(then);
    let p = out.playout.unwrap_or_default();
    let mut line = format!(
        "audio: {secs:.1}s fill {:.0}ms ({:.0}-{:.0}) target {:.0}ms trim {:+}ppm{} | dropouts +{} | dev underruns +{} ({} frames) | dropped +{} | late wakes +{} (max gap {:.1}ms) | stream starves +{} ({} frames) unrouted +{} frames | callbacks waiting max {} | rendered {:.0}% of real time",
        p.fill_ms,
        p.min_fill_ms,
        p.max_fill_ms,
        p.target_ms,
        p.trim_ppm,
        if p.primed { "" } else { " (buffering)" },
        d(p.starves, po.playout.unwrap_or_default().starves),
        d(out.sink.underruns, po.sink.underruns),
        d(out.sink.underrun_frames, po.sink.underrun_frames),
        d(out.dropped_frames, po.dropped_frames),
        d(out.late_wakes, po.late_wakes),
        out.max_wake_gap_us as f64 / 1000.0,
        d(health.starves, ph.starves),
        d(health.starve_frames, ph.starve_frames),
        d(health.unrouted_frames, ph.unrouted_frames),
        max_callbacks,
        100.0 * d(out.rendered_frames, po.rendered_frames) as f64 / (secs * RATE as f64),
    );
    if let Some(side) = out.side {
        let ps = po.side.unwrap_or_default();
        line.push_str(&format!(
            " | pad {} underruns +{} dropped +{}",
            if side.live { "live" } else { "off" },
            d(side.sink.underruns, ps.sink.underruns),
            d(side.dropped_frames, ps.dropped_frames),
        ));
    }
    line
}

/// Bring audio time up to the kernel's logical time. Between slices, with
/// no guest memory guard held.
pub fn advance(a: &Audio, k: &kernel::Kernel) -> Result<(), String> {
    a.output
        .advance_to(k.clock().counter())
        .map(drop)
        .map_err(|e| format!("{e:?}"))
}

pub fn describe(a: &Audio) -> String {
    let hle = &a.hle;
    format!(
        "dsound: pending callbacks {}; stops {:?}; signal failures {:?}; output {:?}",
        hle.pending_callbacks(),
        hle.take_stops(),
        hle.take_signal_failures(),
        a.output.stats()
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_audio_clock_is_real_time_unless_set_logical() {
        use super::AudioClock;
        assert_eq!(AudioClock::from_setting(None), AudioClock::Realtime);
        assert_eq!(AudioClock::from_setting(Some("logical")), AudioClock::Logical);
        assert_eq!(AudioClock::from_setting(Some(" logical ")), AudioClock::Logical);
        assert_eq!(AudioClock::from_setting(Some("realtime")), AudioClock::Realtime);
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn audio_voices_names_the_start_steps_refusals() {
        use sim_bridge::sim_sound::entries::{StartCounters, StartPath};
        let p = StartPath {
            counters: StartCounters { requested: 5, sound_off: 1, gate_no_listener: 2, ..StartCounters::default() },
            admitted: 2,
            host_connected: true,
            ..StartPath::default()
        };
        let v = super::starts_json(&p);
        assert_eq!(v["requested"], 5);
        assert_eq!(v["refused"]["sound_off"], 1);
        assert_eq!(v["refused"]["gate_no_listener"], 2);
        assert_eq!(v["refused"]["gate_inaudible"], 0);
        assert_eq!(v["admitted"], 2);
        assert_eq!(v["host_connected"], true);
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn audio_voices_names_where_admitted_sounds_end() {
        use sim_bridge::sim_sound::entries::StartPath;
        let p = StartPath {
            admitted: 11,
            zero_length: 1,
            ended: [("played_out", 3), ("owner_gone", 8)].into_iter().collect(),
            loops: 1,
            loop_calls: 40,
            loops_freed_stale: 2,
            host: [("feed.started", 9), ("feed.clip_pending_dropped", 4)].into_iter().collect(),
            ..StartPath::default()
        };
        let v = super::starts_json(&p);
        assert_eq!(v["zero_length"], 1);
        assert_eq!(v["ended"]["owner_gone"], 8);
        assert_eq!(v["loops"]["live"], 1);
        assert_eq!(v["loops"]["calls"], 40);
        assert_eq!(v["loops"]["freed_stale"], 2);
        assert_eq!(v["host"]["started"], 9);
        assert_eq!(v["host"]["clip_pending_dropped"], 4);
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn audio_voices_names_each_recent_end_by_its_tag_path() {
        use sim_bridge::sim_sound::entries::StartPath;
        let p = StartPath {
            recent_ends: vec![(0xf1f8_1084, "unit", Some(0xe000_0001), "played_out", 9, 4, Some(4))],
            ..StartPath::default()
        };
        let path = "sound\\sfx\\announcer\\shield_low";
        let named = |d: u32| (d == 0xf1f8_1084).then(|| path.to_string());
        let v = super::starts_json_named(&p, &named);
        assert_eq!(v["recent_ends"][0]["tag"], "0xf1f81084");
        assert_eq!(v["recent_ends"][0]["name"], path);
        // A tag the map does not name reads as null, not as a made-up path.
        let v = super::starts_json_named(&p, &|_| None);
        assert!(v["recent_ends"][0]["name"].is_null());
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn audio_requests_lists_outcomes_from_a_tick_with_a_cap() {
        use serde_json::json;
        use sim_bridge::sim_sound::entries::RequestNote;
        let note = |tick, tag, outcome| RequestNote { tick, tag, owner: "unit", object: Some(0xe000_0002), outcome };
        let notes = [note(1, 0xa, "admitted"), note(5, 0xb, "gate_no_listener"), note(9, 0xa, "rejected_full")];
        let name = |d: u32| (d == 0xa).then(|| "sound\\grenade".to_string());
        let all = super::requests_json(&notes, serde_json::Value::Null, &name).unwrap();
        assert_eq!(all["kept"], 3);
        let rows = all["requests"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["name"], "sound\\grenade");
        assert_eq!(rows[0]["tag"], "0x0000000a");
        assert_eq!(rows[0]["object"], "0xe0000002");
        assert_eq!(rows[0]["outcome"], "admitted");
        assert!(rows[1]["name"].is_null());
        assert_eq!(rows[1]["outcome"], "gate_no_listener");
        let late = super::requests_json(&notes, json!({ "since_tick": 5 }), &name).unwrap();
        assert_eq!(late["requests"].as_array().unwrap().len(), 2);
        // `max` keeps the newest, still oldest first.
        let last = super::requests_json(&notes, json!({ "max": 1 }), &name).unwrap();
        assert_eq!(last["requests"][0]["tick"], 9);
        assert_eq!(last["requests"].as_array().unwrap().len(), 1);
        assert!(super::requests_json(&notes, json!({ "since": 1 }), &name).is_err());
        assert!(super::requests_json(&notes, json!({ "max": -1 }), &name).is_err());
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn audio_voices_reports_the_positioned_bus_and_its_input_stream() {
        use super::voice_levels;
        use audio::dsound::{Source3d, Vec3};
        use serde_json::json;
        use std::sync::Mutex;
        let mut m = audio::Mixer::new(48_000);
        let format = audio::WaveFormat::pcm16(1, 48_000).unwrap();
        let mut bus = audio::MixIn::new(17);
        bus.set_source_3d(Some(Source3d {
            position: Vec3::new(0.0, 3.0, 4.0),
            ..Default::default()
        }));
        bus.set_mix_bins(Some(vec![(6, 0), (10, -1000)]));
        bus.play();
        m.add_mix_in(bus);
        let mut stream = audio::Stream::new(format).unwrap();
        stream.set_mix_bins(Some(vec![(17, -2000)]));
        stream.submit(&[0; 16]).unwrap();
        m.add_stream(stream);
        m.add_mix_in(audio::MixIn::new(18)); // stopped
        let m = Mutex::new(m);
        assert!(voice_levels(&m, json!({"id": 0})).is_err());
        let result = voice_levels(&m, json!({})).unwrap();
        let voices = result["voices"].as_array().unwrap();
        assert_eq!(voices.len(), 2);
        assert_eq!(result["distance_reverb"], false);
        assert_eq!(result["reverb_active"], false);
        assert_eq!(voices[0]["kind"], "stream");
        assert!(voices[0]["distance_units"].is_null());
        assert_eq!(voices[0]["bins"][0]["bin"], voices[1]["input_bin"]);
        assert_eq!(voices[1]["kind"], "mix_in");
        assert_eq!(voices[1]["distance_units"], 5.0);
        assert!((voices[1]["bins"][1]["gain"].as_f64().unwrap() - 10f64.powf(-0.5)).abs() < 1e-6);
        // The stream is 2D and feeds the bus; the bus carries the 3D terms.
        assert!(voices[0]["spatial"].is_null());
        assert_eq!(voices[0]["sends_to"], json!([voices[1]["id"]]));
        let spatial = &voices[1]["spatial"];
        assert_eq!(spatial["position"], json!([0.0, 3.0, 4.0]));
        assert_eq!(spatial["relative"], json!([0.0, 3.0, 4.0]));
        // Default min distance 1 and rolloff 1: 1 / (1 + 4) at 5 units.
        assert!((spatial["distance_gain"].as_f64().unwrap() - 0.2).abs() < 1e-6);
        assert_eq!(spatial["cone_gain"], 1.0);
        assert!((voices[1]["applied_gain"].as_f64().unwrap() - 0.2).abs() < 1e-6);
        // A stereo output has no object slots; on a spatial one the fed,
        // positioned bus holds the first.
        assert_eq!(result["objects"], json!([]));
        {
            let mut m = m.lock().unwrap();
            m.set_object_slots(2);
            let mut wide = vec![0.0; 2 * m.frame_width()];
            m.render_wide(&mut wide, None);
        }
        let result = voice_levels(&m, json!({})).unwrap();
        let bus = result["voices"][1]["id"].clone();
        assert_eq!(result["objects"], json!([bus, null]));
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn latency_override_sets_the_target_and_room_to_grow() {
        let d = dsound::Playout::default();
        assert_eq!(super::playout_from(None), d);
        let p = super::playout_from(Some("200"));
        assert_eq!(p.target_ms, 200);
        assert!(p.max_target_ms > 200);
        assert_eq!(super::playout_from(Some("5")), d, "out of range");
        assert_eq!(super::playout_from(Some("x")), d);
    }

    #[cfg(feature = "local-io")]
    #[test]
    fn the_stats_line_reports_the_window() {
        let mut then = dsound::OutputStats::default();
        then.sink.underruns = 4;
        let mut now = then;
        now.rendered_frames = 240_000;
        now.sink.underruns = 6;
        now.sink.underrun_frames = 512;
        now.late_wakes = 1;
        now.max_wake_gap_us = 21_500;
        now.playout = Some(dsound::PlayoutStats {
            fill_ms: 48.0,
            min_fill_ms: 30.0,
            max_fill_ms: 70.0,
            target_ms: 75.0,
            primed: true,
            starves: 1,
            trim_ppm: -1200,
        });
        let health = audio::StreamHealth {
            starves: 2,
            starve_frames: 900,
            unrouted_frames: 0,
        };
        let line = super::audio_line(5.0, &now, health, Some(&(then, Default::default())), 3);
        assert_eq!(
            line,
            "audio: 5.0s fill 48ms (30-70) target 75ms trim -1200ppm | dropouts +1 | dev underruns +2 (512 frames) | dropped +0 | late wakes +1 (max gap 21.5ms) | stream starves +2 (900 frames) unrouted +0 frames | callbacks waiting max 3 | rendered 100% of real time"
        );
    }

    #[test]
    fn completion_dpc_deadlines_fall_on_the_output_grid() {
        // kernel::periodic's deadline n: ceil(n * 1e7 * den / num) ticks
        // after the origin; the grid's due frames: floor(ticks * rate / 1e7).
        let r = super::COMPLETION_RATE;
        let q = dsound::output::QUANTUM;
        for n in [1u64, 2, 3, 187, 188, 1_000_003] {
            let ticks = (n * 10_000_000 * r.den).div_ceil(r.num);
            assert_eq!(
                ticks * super::RATE / 10_000_000 / q,
                n,
                "deadline {n} makes exactly quantum {n} due"
            );
        }
    }

    #[test]
    fn one_quantum_tick_step_makes_a_quantum_due() {
        // dsound's due_frames: floor(ticks * rate / 1e7).
        let due = |t: u64| t * super::RATE / 10_000_000;
        for now in [0u64, 1, 53_333, 1_234_567, 99_999_999] {
            assert!(
                due(now + super::QUANTUM_TICKS) >= due(now) + dsound::output::QUANTUM,
                "{now}"
            );
        }
    }
}
