//! The sound manager's outside entries as Rust bodies over the table
//! (docs/engine/sim-sound/sound-instances.md, "Entries", "The sound phase",
//! "Counters").
//!
//! [`ENTRIES`] is the doc's table: one [`Entry`] per guest function a
//! caller outside the sound code reaches, each with its [`Body`].
//! [`SoundTable`] installs every body on every run, and nothing behind
//! them is reached: the starts read the request
//! record ([`super::request::read`]) and admit into [`Sounds`], the start
//! layer runs its rows ([`start_layer`]), the stop
//! and the stop-all walk end sounds in the table, the chooser entries run
//! [`Chooser`](sim_sound::chooser::Chooser) and [`chooser::pick`], and the create and drop bodies
//! are [`super::lifecycle`], which leaves the pool and channel globals 0,
//! so a guest function that still reads the pool faults with its address.
//!
//! A body whose guest state is not in the table yet refuses by name
//! ([`Body::refusal`]): it returns its empty answer and counts
//! `sound.refused_entry.<address>`. The tick's 30th phase is [`phase`],
//! run by `crate::tick` after the 29.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use timeline::host_clock::Instant;

use guest_layout::entry::{Cx, EntryError, EntryResult, Ret};
#[cfg(test)]
use guest_layout::entry::GuestCall;
use guest_layout::points::{self, Point};
use crate::sim_sound::clock::system_time;
use crate::sim_sound::units;
use guest_layout::{GuestMemory, MemFault};
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use sim_sound::chooser;
use sim_sound::events::TableEvent;
use sim_sound::feed::{NullTableHost, Scene, TableHost};
use sim_sound::impulse::Selection;
use sim_sound::instances::{Handle, Levels, Rejected, Request, Rng, SoundTag, SoundTags, Sounds, SourceParams, TagIndex};
use sim_sound::looping::{LoopError, seconds_to_ticks};
use sim_sound::owners::{NullOwners, Owner, Reason};
use sim_sound::schedule::duration_ticks;

use super::guest_tags::{self, Snapshot};
use super::levels::GuestLevels;
use super::follow::{self, Job, Placed};
use super::owner_host::{GuestUnits, OwnerCounters, UnitCall};
use super::request::RequestError;

pub mod map_state;
pub mod start_layer;

const ID: &str = "sim-sound-table";

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("sim_bridge::sim_sound::lifecycle", super::lifecycle::GUEST_CALLS),
    ("sim_bridge::sim_sound::listeners", super::listeners::GUEST_CALLS),
    ("sim_bridge::sim_sound::follow", super::follow::GUEST_CALLS),
    ("sim_bridge::sim_sound::entries::map_state", map_state::GUEST_CALLS),
    ("sim_bridge::unit_mouth", crate::unit_mouth::GUEST_CALLS),
];

const NONE: u32 = u32::MAX;
/// The seconds the mouth is told a line has run (`0x12a5c6`): the
/// playback ratio of the channel's format times the run's wall-clock
/// step (`[[0x4e6380] + 0x1e0]`, which retail's sound update sets from the wall clock). The sim has no wall-clock
/// step, so it is the sim time elapsed (`ticks` of the game's tick length `[[0x510c54] + 4]`), the engine's value at
/// ratio 1.
fn line_seconds(tick_length: f32, ticks: u32) -> f32 {
    ticks as f32 * tick_length
}
/// The game's tick length, `[[0x510c54] + 4]` (the game time record's float `+4`).
fn tick_length(m: &dyn GuestMemory) -> Result<f32, MemFault> {
    let record = m.u32(points::GAME_TIME.base)?;
    Ok(f32::from_bits(m.u32(record.wrapping_add(4))?))
}
/// `[0x4e6378]`: the channel array the create body leaves 0.
pub const CHANNELS: u32 = 0x004e_6378;
/// `0x18c6a0(owner, payload, tag, range, permutation, seconds)`: the unit's
/// mouth, ported in [`crate::unit_mouth`]. It tests the unit itself and
/// reads no payload.
pub const UNIT_MOUTH: u32 = crate::sim_sound::mouth::UNIT_MOUTH;
/// The stop's fade (`0x1263e5`: 300 ms at instance `+0xb4`).
pub const STOP_FADE_MS: u32 = 300;
/// Sound globals: sound on (`+0x78`, `+0x79`, `+0x7a`), paused (`+0x7b`),
/// busy (`+0x7d`), the pause time (`+0x80`), listeners (`+0x88`, `0x48`
/// a user, active byte `+6`), the environment (`+0x1f8` to `+0x204`).
mod sg {
    pub const ON: [u32; 3] = [0x78, 0x79, 0x7a];
    pub const PAUSED: u32 = 0x7b;
    pub const BUSY: u32 = 0x7d;
    /// Set by the object and dialogue sound passes (`0x18c121`, `0x22f843`, `0x248500`), cleared by the frame (`0x125d0e`): a pass that could reach loops ran.
    pub const PASS: u32 = 0x7e;
    pub const PAUSE_TIME: u32 = 0x80;
    pub const LISTENERS: u32 = 0x88;
    pub const LISTENER: u32 = 0x48;
    pub const LISTENER_ACTIVE: u32 = 6;
    pub const ENV: u32 = 0x1f8;
    pub const ENV_PREVIOUS: u32 = 0x1fc;
    pub const ENV_NEXT: u32 = 0x200;
    pub const ENV_BLEND: u32 = 0x204;
}
use guest_tags::GESTALT;

/// What one body does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// `0x1253d0`: [`super::lifecycle::create`] (the pool and channel
    /// globals 0), then a fresh table.
    Create,
    /// `0x125600`: the table dropped, then [`super::lifecycle::dispose`].
    Drop,
    /// `0x1257b0`: the map's sounds fade and end, the loops and companions
    /// deleted ([`map_state::map_dispose`]).
    MapDispose,
    /// `0x125920`: a structure BSP loaded; every spatial sound and listener
    /// finds its location again ([`map_state::bsp_loaded`]).
    BspLoaded,
    /// `0x125b40`: the outbox handed to the host; no sim work.
    Service,
    /// `0x125f10`: the first permutation of the sound's first range, read
    /// ahead by the host ([`Table::prefetch`]); nothing in the table changes.
    Prefetch,
    /// `0x21d110`: a start row for the sound's effect, the gate
    /// ([`crate::sim_sound::gate::start_gate`]) and the rule,
    /// [`super::request::read`] and `admit`, then the row's `Mode::Start`
    /// ([`start_layer::start_record`]).
    StartRecord,
    /// `0x21d390`: the start rows' walk ([`start_layer::starts_update`]).
    StartsUpdate,
    /// `0x21d2c0`: a tag's start ([`start_layer::tag_start`]).
    StartLayerNew,
    /// `0x21d360`: a start's stop ([`start_layer::stop_start`]).
    StartLayerPlay,
    /// `0x21d630`: a start's components in a mode ([`start_layer::run_start`]).
    StartLayerRun,
    /// `0x126360`: `stopping`, then the 300 ms fade.
    Stop,
    /// `0x126400`: every sound finished with [`Reason::Cleared`].
    StopAll,
    /// `0x1264c0`: the save and revert callback ([`map_state::stop_sounds`]).
    StopFlags,
    /// `0x126660`: the blend of the two background ambience slots (sound
    /// globals `+0x1a8`, `0x1c` bytes each) toward the candidates
    /// ([`crate::sim_sound::ambience::blend`]); the listener update reads
    /// the slots.
    Ambience,
    /// `0x1272c0`: the environment words of the sound globals.
    Environment,
    /// `0x125360`: the first mapped user's listener.
    FirstListener,
    /// `0x125a90`: the pause flag; the channels are the host's.
    Paused,
    /// `0x125d60`: nothing; the host mixes on its own thread.
    LoadPump,
    /// `0x127400`: the listener update ([`super::listeners::update`]); the
    /// unit, attachment and BSP reads stay guest calls.
    Listeners,
    /// `0x21a250`: find or start the loop of a tag on an owner, give it the
    /// source and the sequence, or stop it ([`LoopCall`]).
    LoopUpdate,
    /// `0x219c30`: nothing; the owner's listener distances it caches are
    /// read by [`GuestLevels`] at each admission.
    LoopSource,
    /// `0x219070`: [`Chooser::choose`](sim_sound::chooser::Chooser::choose) over the gestalt's rows.
    Choose,
    /// `0x219110`: [`chooser::pick`] over the gestalt's rows.
    Pick,
    /// `0x219430`: the range row's word `+6` when the tag's class sets
    /// flag bit 5, else -1: tag data, no history.
    HistoryLast,
    /// `0x2194a0`: the tag's promotion bank row.
    PromotionBank,
}

impl Body {
    /// Why a body refuses every call, naming the state the table lacks
    /// ([`REFUSING`]).
    pub fn refusal(self) -> Option<&'static str> {
        REFUSING.iter().find(|(b, _)| *b == self).map(|(_, why)| *why)
    }
}

/// The bodies that refuse every call, with the state the table lacks: none
/// today.
pub static REFUSING: &[(Body, &str)] = &[];

/// One outside entry.
pub struct Entry {
    pub point: &'static Point,
    pub body: Body,
}

const fn e(point: &'static Point, body: Body) -> Entry {
    Entry { point, body }
}

/// The doc's "Entries" table, row by row.
pub static ENTRIES: &[Entry] = &[
    e(&points::SOUND_MANAGER_CREATE, Body::Create),
    e(&points::SOUND_MANAGER_DISPOSE, Body::Drop),
    e(&points::SOUND_MAP_DISPOSE, Body::MapDispose),
    e(&points::SOUND_BSP_LOADED, Body::BspLoaded),
    e(&points::SOUND_UPDATE, Body::Service),
    e(&points::SOUND_PREFETCH, Body::Prefetch),
    e(&points::SOUND_START_RECORD, Body::StartRecord),
    e(&points::SOUND_STARTS_UPDATE, Body::StartsUpdate),
    e(&points::SOUND_START_LAYER_RUN, Body::StartLayerRun),
    e(&points::SOUND_START_LAYER_NEW, Body::StartLayerNew),
    e(&points::SOUND_START_LAYER_PLAY, Body::StartLayerPlay),
    e(&points::SOUND_STOP_INSTANCE, Body::Stop),
    e(&points::SOUND_STOP_ALL, Body::StopAll),
    e(&points::SOUND_STOP_FLAGS, Body::StopFlags),
    e(&points::SOUND_AMBIENCE_SELECT, Body::Ambience),
    e(&points::SOUND_ENVIRONMENT_SET, Body::Environment),
    e(&points::SOUND_FIRST_LISTENER, Body::FirstListener),
    e(&points::SOUND_SET_PAUSED, Body::Paused),
    e(&points::SOUND_LOAD_PUMP, Body::LoadPump),
    e(&points::SOUND_LISTENERS_UPDATE, Body::Listeners),
    e(&points::SOUND_LOOP_UPDATE, Body::LoopUpdate),
    e(&points::SOUND_LOOP_SOURCE, Body::LoopSource),
    e(&points::SOUND_CHOOSE, Body::Choose),
    e(&points::SOUND_PICK, Body::Pick),
    e(&points::SOUND_HISTORY_LAST, Body::HistoryLast),
    e(&points::SOUND_PROMOTION_BANK, Body::PromotionBank),
];

/// The body of an address, if the table has one.
pub fn body(addr: u32) -> Option<Body> {
    ENTRIES.iter().find(|e| e.point.base == addr).map(|e| e.body)
}

/// The doc's counters (`sound.*`), read by `sim.ledger`. Not saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoundLedger {
    /// RNG draws the table took (`sound.draws`).
    pub draws: u64,
    pub owner: OwnerCounters,
    /// Our reads of the guest pool: none, the table holds every instance.
    pub pool_reads: u64,
    /// An entry reached with no body: a hooked address [`body`] does not
    /// know (never, while the hooks come from [`ENTRIES`]).
    pub unported_entries: u64,
    pub refused_unknown_owner: u64,
    pub refused_unknown_tag: u64,
    pub refused_unreadable: u64,
    /// A start refused because [`Levels::refused`] names its source.
    pub refused_no_level: u64,
    /// Levels a guest read fault left at the floor (`GuestLevels::faults`).
    pub level_faults: u64,
    /// The admission refused past the slot (`NoScale`, `NoPromotion`,
    /// `Choose`), or a chooser entry could not choose.
    pub refused_choose: u64,
    /// Named refusals ([`Body::refusal`]) by entry address.
    pub refused_entry: BTreeMap<u32, u64>,
    /// Guest calls the bodies make: the sound cache's and the driver's
    /// create and dispose, and the listener update's unit and BSP reads.
    pub entry_guest_calls: u64,
    /// Loop starts the full loop pool refused (`sound.loops_full`).
    pub loops_full: u64,
    /// `0x21a250` calls with a tag (`sound.loop_calls`), the loops they
    /// started (`sound.loop_starts`), the loops the stale test freed
    /// because no owner reached them (`sound.loops_freed_stale`) and the
    /// loops a map's dispose deleted (`sound.loops_deleted`).
    /// The loop stops `load.fast-fade` shortened ([`Table::hasten_stop`],
    /// `sound.loop_stops_hastened`).
    pub loop_calls: u64,
    pub loop_starts: u64,
    pub loops_freed_stale: u64,
    pub loops_deleted: u64,
    pub loop_stops_hastened: u64,
    /// Mouth calls made (`0x18c6a0`), one a tick per running owned sound.
    pub mouth_calls: u64,
    /// Events handed to the host by the service.
    pub service_events: u64,
    /// Started sounds whose custom playback (filter, LFOs, DSP effect) a
    /// guest read fault left unread (`sound.playback_faults`): the voice
    /// plays dry.
    pub playback_faults: u64,
    /// Runs of the sound phase, and their time on the monotonic clock.
    pub phase_runs: u64,
    pub phase_ns: u64,
    /// The start path's refusals before the admission (`sound.start.*`).
    pub starts: StartCounters,
    /// The last [`REQUESTS`] start requests and what became of each,
    /// oldest first (`audio.requests`).
    pub requests: VecDeque<RequestNote>,
}

/// How many requests [`SoundLedger::requests`] keeps.
pub const REQUESTS: usize = 256;

/// One start request and its outcome, for `audio.requests`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestNote {
    /// The sound tick the request came on.
    pub tick: u32,
    /// The requested tag's datum.
    pub tag: u32,
    /// The owner's kind (`Owner::kind_name`), `unknown` for a callback
    /// table the table does not know, `unreadable` for a record that
    /// faulted.
    pub owner: &'static str,
    /// The owner's object, if it has one.
    pub object: Option<u32>,
    /// `admitted`, or the refusal's name: the `refused.*` names of
    /// `audio.voices`' `starts`, then `rejected_silent` and `rejected_full`.
    pub outcome: &'static str,
}

impl SoundLedger {
    /// Keep one request, dropping the oldest past [`REQUESTS`].
    pub fn note_request(&mut self, note: RequestNote) {
        if self.requests.len() == REQUESTS {
            self.requests.pop_front();
        }
        self.requests.push_back(note);
    }
}

/// What the start path (`0x21d110`, [`start_layer::gate_and_admit`]) did
/// with each request before the admission: retail answers -1 for each
/// refusal and keeps no count, so a start that never reaches
/// [`Sounds::admit`] is named here (`sound.start.*`, `audio.voices`'
/// `starts`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartCounters {
    /// Requests that reached the gate's first test.
    pub requested: u64,
    /// The sound system off (globals `+0x78`, `+0x79`, `+0x7a`, `0x21d110`'s test).
    pub sound_off: u64,
    /// The gate `0x126c30`: off (reason 5), the skip draw (reason 1), no
    /// listener (`0x127d00` answered -1, reason 4), or inaudible (the class
    /// does not play, or the level is under the floor, reason 4).
    pub gate_off: u64,
    pub gate_skipped: u64,
    pub gate_no_listener: u64,
    pub gate_inaudible: u64,
    /// The rule `0x126ec0` refused (a promotion's cooldown).
    pub rule_refused: u64,
    /// The source promotion refused (Halo 1 `0x24ea0`).
    pub promotion_refused: u64,
}

impl StartCounters {
    /// Count the gate's answer when it refused; `true` when it let the
    /// start through.
    pub fn gate(&mut self, gate: &crate::sim_sound::gate::Gate) -> bool {
        match Self::gate_refusal(gate) {
            None => return true,
            Some("gate_off") => self.gate_off += 1,
            Some("gate_skipped") => self.gate_skipped += 1,
            Some("gate_no_listener") => self.gate_no_listener += 1,
            Some(_) => self.gate_inaudible += 1,
        }
        false
    }

    /// The counter's name for the gate's refusal, `None` when it let the
    /// start through.
    pub fn gate_refusal(gate: &crate::sim_sound::gate::Gate) -> Option<&'static str> {
        use crate::sim_sound::gate::Refusal;
        match (gate.refused, gate.listener) {
            (None, Some(_)) => None,
            (Some(Refusal::Off), _) => Some("gate_off"),
            (Some(Refusal::Skipped), _) => Some("gate_skipped"),
            (Some(Refusal::Inaudible), Some(NONE)) | (None, None) => Some("gate_no_listener"),
            (Some(Refusal::Inaudible), _) => Some("gate_inaudible"),
        }
    }

    /// Every counter by its `sound.start.*` name.
    pub fn named(&self) -> [(&'static str, u64); 8] {
        [
            ("sound.start.requested", self.requested),
            ("sound.start.sound_off", self.sound_off),
            ("sound.start.gate_off", self.gate_off),
            ("sound.start.gate_skipped", self.gate_skipped),
            ("sound.start.gate_no_listener", self.gate_no_listener),
            ("sound.start.gate_inaudible", self.gate_inaudible),
            ("sound.start.rule_refused", self.rule_refused),
            ("sound.start.promotion_refused", self.promotion_refused),
        ]
    }
}

/// The start path from the request to the mixer, for `audio.voices`'
/// `starts`: where a script's or an object's sound stops short.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartPath {
    pub counters: StartCounters,
    /// [`Sounds::admit`]'s answers: admitted, under the level floor
    /// (`0x126060`), the pool full.
    pub admitted: u64,
    pub rejected_silent: u64,
    pub rejected_full: u64,
    /// The bridge's own refusals (`sound.refused_*`).
    pub refused_unreadable: u64,
    pub refused_unknown_tag: u64,
    pub refused_unknown_owner: u64,
    pub refused_no_level: u64,
    pub refused_choose: u64,
    /// Admissions with no permutation length (ended on their start tick)
    /// and with a length under half a tick (played out on their first step).
    pub refused_no_length: u64,
    pub zero_length: u64,
    /// Sounds in the table now, and events handed to the host.
    pub playing: u64,
    pub service_events: u64,
    /// The table's finishes by [`Reason::name`]: which end empties it.
    pub ended: BTreeMap<&'static str, u64>,
    /// The last finishes, oldest first: `(tag datum, owner kind, owner
    /// object, reason, end tick, ticks run, ticks meant)`.
    pub recent_ends: Vec<(u32, &'static str, Option<u32>, &'static str, u32, u32, Option<u32>)>,
    /// Looping sounds live now, and `0x21a250`'s calls, starts, the stale
    /// test's frees (`0x21b0e0`) and a dispose's deletes.
    pub loops: u64,
    pub loop_calls: u64,
    pub loop_starts: u64,
    pub loops_freed_stale: u64,
    pub loops_deleted: u64,
    /// The host's own counters (`feed.*` for the mixer feed): the voices it
    /// made from the events and the clips it dropped, refused or failed.
    pub host: BTreeMap<&'static str, u64>,
    /// Whether boot gave the table the mixer ([`set_host`]); without it
    /// the table's sounds go to [`NullTableHost`] and nothing is heard.
    pub host_connected: bool,
}

/// The table, its tag data and levels, its counters and the events
/// waiting for the host.
pub struct Table {
    pub sounds: Sounds,
    /// Fixed tag data and levels (tests); `None` reads them from the map
    /// in guest memory at each call ([`Snapshot`], [`GuestLevels`]).
    tags: Option<Arc<dyn SoundTags + Send + Sync>>,
    levels: Option<Arc<dyn Levels + Send + Sync>>,
    pub ledger: SoundLedger,
    outbox: Vec<TableEvent>,
    last_phase: Option<u32>,
    /// What the tick's owner callbacks placed, by sound handle, for the step
    /// to apply in its walk ([`super::follow`]).
    placed: BTreeMap<u32, Placed>,
    /// Hears the outbox and the scene once a frame: [`NullTableHost`]
    /// until boot gives it the mixer ([`set_host`]).
    host: Box<dyn TableHost>,
    host_connected: bool,
    skip_null_scene: bool,
    /// A stop the host shortens ([`Table::hasten_stop`]).
    hastened: Option<Hastened>,
}

/// The next stop of `tag`'s loop with no fade of its own fades over
/// `fade_ticks` instead of its tracks' fade-outs, if it comes within
/// [`HASTEN_TICKS`] of `armed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hastened {
    tag: TagIndex,
    fade_ticks: u32,
    armed: u32,
}

/// How long a hastened stop stays armed past the call that armed it,
/// ticks; the loading widget arms it again every frame it waits.
const HASTEN_TICKS: u32 = 15;

pub type Shared = Arc<Mutex<Table>>;

impl Table {
    pub fn new(tags: Arc<dyn SoundTags + Send + Sync>, levels: Arc<dyn Levels + Send + Sync>) -> Self {
        Self { tags: Some(tags), levels: Some(levels), ..Self::guest() }
    }

    /// The map's tags and the guest levels, read from guest memory: the
    /// table boot installs.
    pub fn guest() -> Self {
        Self {
            sounds: Sounds::new(),
            tags: None,
            levels: None,
            ledger: SoundLedger::default(),
            outbox: Vec::new(),
            last_phase: None,
            placed: BTreeMap::new(),
            host: Box::new(NullTableHost),
            host_connected: false,
            skip_null_scene: false,
            hastened: None,
        }
    }

    /// Arm the next stop of `tag`'s playing loop with no fade of its own
    /// (`0x21a250` mode 2, fade 0) to fade every sound of the loop over
    /// `fade_ticks` ([`Sounds::loop_fade_out`]) instead of playing its
    /// tracks' outs and fade-outs ([`Sounds::loop_stop`]), if it comes
    /// within [`HASTEN_TICKS`] of `tick`. `load.fast-fade`'s menu music
    /// stop. Armed only while a loop of the tag plays and is not stopping;
    /// false, and disarmed, otherwise.
    pub fn hasten_stop(&mut self, tag: TagIndex, fade_ticks: u32, tick: u32) -> bool {
        let playing = self.sounds.loops().iter().any(|(_, l)| l.tag == tag && !l.stopping);
        self.hastened = playing.then_some(Hastened { tag, fade_ticks, armed: tick });
        playing
    }

    /// The host that hears the table: the mixer feed at boot.
    pub fn set_host(&mut self, host: Box<dyn TableHost>) {
        self.host = host;
        self.host_connected = true;
    }

    /// The start path's counts ([`StartPath`]).
    pub fn start_path(&self) -> StartPath {
        let c = self.sounds.counters();
        let l = &self.ledger;
        StartPath {
            counters: l.starts.clone(),
            admitted: c.admitted,
            rejected_silent: c.rejected_silent,
            rejected_full: c.rejected_full,
            refused_unreadable: l.refused_unreadable,
            refused_unknown_tag: l.refused_unknown_tag,
            refused_unknown_owner: l.refused_unknown_owner,
            refused_no_level: l.refused_no_level,
            refused_choose: l.refused_choose,
            refused_no_length: c.refused_no_length,
            zero_length: c.zero_length,
            playing: u64::from(self.sounds.instances().len()),
            service_events: l.service_events,
            ended: Reason::ALL.iter().map(|&r| (r.name(), c.ended(r))).collect(),
            recent_ends: self
                .sounds
                .recent_ends()
                .map(|e| (e.tag.0, e.owner, e.object, e.reason.name(), e.tick, e.ran, e.length))
                .collect(),
            loops: u64::from(self.sounds.loops().len()),
            loop_calls: l.loop_calls,
            loop_starts: l.loop_starts,
            loops_freed_stale: l.loops_freed_stale,
            loops_deleted: l.loops_deleted,
            host: self.host.counters().into_iter().collect(),
            host_connected: self.host_connected,
        }
    }

    /// `0x21f290`'s other half. The driver the guest flushes is our mixer,
    /// and the feed's streams never went through it, so a stop that flushes
    /// clears the host as well: every voice and its stream goes with the
    /// sounds the stop ended, in the same call — a voice whose sound is
    /// already gone (a track that played out over a load) included.
    fn flush_host(&mut self) {
        // finish_except collected starts still awaiting the sound phase. The
        // next service must not reopen any pre-flush clip on the new map.
        self.outbox.clear();
        self.host.clear();
    }

    /// No instance, loop or start: nothing holds a tick stamp.
    pub fn is_silent(&self) -> bool {
        self.sounds.instances().iter().next().is_none()
            && self.sounds.loops().iter().next().is_none()
            && self.sounds.starts().iter().next().is_none()
    }

    /// A restored world's sounds ([`crate::world::SoundStore`]): the
    /// events not yet heard and the host's voices belong to the run that
    /// was left, and the phase runs again on the restored tick.
    pub fn restore(&mut self, sounds: Sounds) {
        self.sounds = sounds;
        self.outbox.clear();
        self.last_phase = None;
        self.host.clear();
    }

    fn reset(&mut self) {
        self.sounds = Sounds::new();
        self.outbox.clear();
        self.last_phase = None;
        self.host.clear();
    }

    /// `0x125b40`'s body: the events since the last frame to the host in
    /// the table's order, then the scene. Nothing here changes the table.
    pub fn service(&mut self, m: &mut dyn GuestMemory, tick: u32, ears: [Option<sim_sound::feed::Ear>; 4]) {
        // The clock and class transitions write to the guest even when no
        // speaker consumes the scene. Fixed tables supply their own levels.
        let master = if self.levels.is_none() {
            match super::levels::mix_frame(m) {
                Ok(master) => master,
                Err(_) => {
                    self.ledger.refused_unreadable += 1;
                    None
                }
            }
        } else {
            None
        };
        if self.skip_null_scene && !self.host_connected {
            self.ledger.service_events += self.outbox.len() as u64;
            self.outbox.clear();
            return;
        }
        let sources = self.sounds.sources();
        let mut gains = Vec::new();
        if self.levels.is_none() {
            let reader = GuestLevels::new(m);
            let unreadable = &mut self.ledger.refused_unreadable;
            let mut mix = |tag, selection, source: &SourceParams, gain, pitch| {
                master.and_then(|master| match reader.channel_mix(master, tag, selection, source, gain, pitch) {
                    Ok(db) => Some(db),
                    Err(_) => {
                        *unreadable += 1;
                        None
                    }
                })
            };
            for (handle, source) in &sources {
                let sound = self.sounds.get(*handle).expect("source belongs to a live sound");
                gains.push((*handle, mix(sound.tag, sound.selection, source, sound.gain, sound.pitch)));
            }
            // A start and a played-out end can arrive in the same batch.
            for event in &self.outbox {
                if let TableEvent::Started { handle, tag, selection, source, gain, pitch, .. } = *event {
                    if self.sounds.get(handle).is_none() {
                        gains.push((handle, mix(tag, selection, &source, gain, pitch)));
                    }
                }
            }
        }
        let events = std::mem::take(&mut self.outbox);
        self.ledger.service_events += events.len() as u64;
        for e in &events {
            self.host.event(e);
            // 0x2201f0 runs as the voice starts: its filter, LFOs and DSP
            // effect come from the sound's playback rows.
            if let TableEvent::Started { handle, tag, custom, seed, .. } = *e {
                match super::voice_fx::playback_fx(m, tag.0, custom, seed) {
                    Ok(Some(fx)) => self.host.playback(handle, &fx),
                    Ok(None) => {}
                    Err(_) => self.ledger.playback_faults += 1,
                }
            }
        }
        if let Ok(Some(reverb)) = super::reverb::environment(m) {
            self.host.environment(reverb);
        }
        // Unreadable rows leave no local player: every sound plays on main.
        let (local_objects, local_players) = super::scene::locals(m).unwrap_or_default();
        let scene = Scene { tick, ears, sources, gains, local_objects, local_players };
        self.host.submit(scene);
    }

    /// `0x125f10`: `tag`'s first permutation of its first range is wanted
    /// soon, and the host reads it ahead. Retail's request is the same
    /// permutation (the first range's `+8` word, its first permutation) and
    /// is skipped for no tag, a sound with no range or a range with no
    /// permutation. The table does not change; `snapshot` is the tag's rows
    /// when the table reads them from the map.
    pub fn prefetch(&mut self, tag: TagIndex, snapshot: Option<&Snapshot>) {
        if tag.0 == NONE {
            return;
        }
        let tags: &dyn SoundTags = match (&self.tags, snapshot) {
            (Some(t), _) => &**t,
            (None, Some(s)) => s,
            (None, None) => return,
        };
        let wanted = tags.sound(tag).is_some_and(|sound| {
            sound.range_count != 0 && tags.range(sound.first_range as u16).is_some_and(|range| range.count != 0)
        });
        if wanted {
            self.host.prefetch(tag, 0, 0);
        }
    }

    fn refuse(&mut self, addr: u32) {
        *self.ledger.refused_entry.entry(addr).or_default() += 1;
    }

    /// Every counter by its `sound.*` name.
    pub fn counters(&self) -> BTreeMap<String, u64> {
        let c = self.sounds.counters();
        let l = &self.ledger;
        let mut out: BTreeMap<String, u64> = [
            ("sound.admitted", c.admitted),
            ("sound.rejected_silent", c.rejected_silent),
            ("sound.rejected_full", c.rejected_full),
            ("sound.refused_no_length", c.refused_no_length),
            ("sound.zero_length", c.zero_length),
            ("sound.draws", l.draws),
            ("sound.owner_guest_writes", l.owner.guest_writes),
            ("sound.pool_reads", l.pool_reads),
            ("sound.unported_entries", l.unported_entries),
            ("sound.refused_unknown_owner", l.refused_unknown_owner),
            ("sound.refused_unknown_tag", l.refused_unknown_tag),
            ("sound.refused_unreadable", l.refused_unreadable),
            ("sound.refused_no_level", l.refused_no_level),
            ("sound.refused_choose", l.refused_choose),
            ("sound.refused_entry", l.refused_entry.values().sum()),
            ("sound.entry_guest_calls", l.entry_guest_calls),
            ("sound.mouth_calls", l.mouth_calls),
            ("sound.loops_full", l.loops_full),
            ("sound.loop_calls", l.loop_calls),
            ("sound.loop_starts", l.loop_starts),
            ("sound.loops_freed_stale", l.loops_freed_stale),
            ("sound.loops_deleted", l.loops_deleted),
            ("sound.loop_stops_hastened", l.loop_stops_hastened),
            ("sound.level_faults", l.level_faults),
            ("sound.service_events", l.service_events),
            ("sound.playback_faults", l.playback_faults),
            ("sound.phase_runs", l.phase_runs),
            ("sound.phase_ns", l.phase_ns),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        for (name, n) in l.starts.named() {
            out.insert(name.to_owned(), n);
        }
        for reason in Reason::ALL {
            out.insert(format!("sound.ended.{}", reason.name()), c.ended(reason));
        }
        for (addr, n) in &l.refused_entry {
            out.insert(format!("sound.refused_entry.{addr:#x}"), *n);
        }
        for (name, n) in self.host.counters() {
            out.insert(name.to_owned(), n);
        }
        out
    }
}

/// The process's table: the one the hooks and the tick's phase share.
pub static SHARED: LazyLock<Shared> = LazyLock::new(|| Arc::new(Mutex::new(Table::guest())));

pub fn lock(t: &Mutex<Table>) -> MutexGuard<'_, Table> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clock-only simulation can drain events without constructing a mixer scene.
/// Connecting a host always takes precedence.
pub fn skip_null_scene(skip: bool) {
    lock(&SHARED).skip_null_scene = skip;
}

/// Give the process's table its host: boot's mixer feed, once the audio
/// is up.
pub fn set_host(host: Box<dyn TableHost>) {
    lock(&SHARED).set_host(host);
}

/// Release the boot's mixer and join its workers outside the table lock.
pub fn disconnect_host() {
    let mut table = lock(&SHARED);
    table.host_connected = false;
    let host = std::mem::replace(&mut table.host, Box::new(NullTableHost));
    drop(table);
    drop(host);
}

/// [`Table::hasten_stop`] on the process's table at the current sound
/// tick: the next stop of the loop of `tag` (a datum) fades over
/// `fade_ms`. False when no loop of the tag is playing or the tick is
/// unreadable.
pub fn hasten_loop_stop(m: &dyn GuestMemory, tag: u32, fade_ms: u32) -> bool {
    let Ok(tick) = tick_of(m) else { return false };
    lock(&SHARED).hasten_stop(TagIndex(tag), duration_ticks(fade_ms), tick)
}

/// The table's sounds the mixer plays, for
/// `audio.voices`.
pub fn feed_voices() -> Vec<sim_sound::feed::FeedVoice> {
    lock(&SHARED).host.voices()
}

/// The process table's start path, for `audio.voices`' `starts`.
pub fn start_path() -> StartPath {
    lock(&SHARED).start_path()
}

/// The process table's counters, for `sim.ledger`. Empty with the table
/// off and no run.
pub fn counters() -> BTreeMap<String, u64> {
    let t = lock(&SHARED);
    if t.ledger == SoundLedger::default() && *t.sounds.counters() == Default::default() {
        return BTreeMap::new();
    }
    t.counters()
}

/// The last [`REQUESTS`] start requests, oldest first (`audio.requests`).
pub fn recent_requests() -> Vec<RequestNote> {
    lock(&SHARED).ledger.requests.iter().copied().collect()
}

/// The sound tick: the game's tick number plus the frame clock's offset,
/// nonzero only in frames outside running game time
/// ([`super::frame_clock`]).
fn tick_of(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    Ok(m.u32(m.u32(points::GAME_TIME.base)?.wrapping_add(8))?.wrapping_add(super::frame_clock::offset()))
}

/// The game's seed word: `[RANDOM_SEEDS] + 4`.
fn seed_at(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    Ok(m.u32(points::RANDOM_SEEDS.base)?.wrapping_add(4))
}

/// Draws from `before` to `after` (one step each), at most 1024.
fn draws_between(before: u32, after: u32) -> u64 {
    let mut rng = Rng::new(before);
    for n in 0..1024u64 {
        if rng.state() == after {
            return n;
        }
        rng.next_u32();
    }
    1024
}

/// Whether a sound pass ran since the last check, clearing the flag the
/// replaced frame (`0x125d0e`) would. An unreadable flag counts as a pass.
fn take_sound_pass(m: &mut dyn GuestMemory) -> bool {
    let Some(at) = m.u32(points::SOUND_GLOBALS.base).ok().filter(|&g| g != 0).map(|g| g.wrapping_add(sg::PASS)) else {
        return true;
    };
    match m.u8(at) {
        Ok(0) => false,
        Ok(_) => {
            let _ = m.set_u8(at, 0);
            true
        }
        Err(_) => true,
    }
}

fn sound_on(m: &dyn GuestMemory) -> bool {
    m.u32(points::SOUND_GLOBALS.base)
        .ok()
        .filter(|&g| g != 0)
        .is_some_and(|g| sg::ON.iter().all(|&o| m.u8(g.wrapping_add(o)).is_ok_and(|b| b != 0)))
}

/// An object's datum no longer names a live object (`[OBJECTS]`: count
/// `+0x38`, size `+0x24`, data `+0x44`, the salt at `+0`).
fn object_gone(m: &dyn GuestMemory, datum: u32) -> bool {
    let live = || -> Result<bool, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let index = datum & 0xffff;
        if index >= m.u32(array.wrapping_add(0x38))? {
            return Ok(false);
        }
        let at = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
        let salt = m.u16(at)?;
        Ok(salt != 0 && u32::from(salt) == datum >> 16)
    };
    !live().unwrap_or(false)
}

/// The permutation row a selection names (`0x18c6a0`'s fifth argument).
fn permutation_at(m: &dyn GuestMemory, tag: TagIndex, selection: Selection) -> Result<u32, MemFault> {
    let def = guest_tags::definition(m, tag.0)?;
    let gestalt = m.u32(GESTALT)?;
    let range = i32::from(m.u16(def.wrapping_add(8))? as i16) + i32::from(selection.range);
    let row = m.u32(gestalt.wrapping_add(0x24))?.wrapping_add(12u32.wrapping_mul(range as u32));
    let permutation = i32::from(m.u16(row.wrapping_add(8))? as i16) + i32::from(selection.permutation);
    Ok(m.u32(gestalt.wrapping_add(0x2c))?.wrapping_add(16u32.wrapping_mul(permutation as u32)))
}

/// Make the unit calls the step queued, in its order: a line's end
/// through `0x18c8c0`'s gate and unit test ([`units::line_end`]), a mouth
/// through `0x18c6a0` ([`crate::unit_mouth`]).
async fn unit_calls(cx: &Cx, table: &Shared, calls: Vec<UnitCall>) -> Result<(), guest_layout::entry::EntryError> {
    for call in calls {
        match call {
            UnitCall::LineEnded { object, tag } => {
                if cx.write(|m| units::line_end(m, object, tag.0)).is_err() {
                    lock(table).ledger.refused_unreadable += 1;
                }
            }
            UnitCall::Mouth { object, tag, selection, ticks } => {
                let Ok(permutation) = cx.read(|m| permutation_at(m, tag, selection)) else {
                    lock(table).ledger.refused_unreadable += 1;
                    continue;
                };
                let Ok(length) = cx.read(tick_length) else {
                    lock(table).ledger.refused_unreadable += 1;
                    continue;
                };
                let seconds = line_seconds(length, ticks).to_bits();
                let range = i32::from(selection.range) as u32;
                crate::unit_mouth::run(cx, [object, 0, tag.0, range, permutation, seconds]).await?;
                lock(table).ledger.mouth_calls += 1;
            }
        }
    }
    Ok(())
}

/// The finishes of a step or walk inside guest memory: the host reads the
/// gone objects, the table steps, and the queued unit calls come back.
fn with_units<T>(
    cx: &Cx,
    table: &Shared,
    f: impl FnOnce(&mut Table, &mut GuestUnits<'_>, u32) -> T,
) -> Result<(T, Vec<UnitCall>), MemFault> {
    cx.write(|m| {
        let tick = tick_of(m)?;
        let mut t = lock(table);
        let reads: &dyn GuestMemory = &*m;
        let gone = t
            .sounds
            .instances()
            .iter()
            .filter_map(|(_, i)| i.owner.unit())
            .filter(|&o| object_gone(reads, o))
            .collect();
        let mut host = GuestUnits::new(m);
        host.gone = gone;
        host.placed = std::mem::take(&mut t.placed);
        let out = f(&mut t, &mut host, tick);
        let (calls, counters) = (std::mem::take(&mut host.calls), host.counters);
        t.ledger.owner.guest_writes += counters.guest_writes;
        Ok((out, calls))
    })
}

/// The sound phase, the tick's 30th: once per tick number, `step_loops`
/// then `step` in slot order, the events to the outbox, then the unit
/// calls the step queued.
pub async fn phase(cx: &Cx, table: &Shared) -> EntryResult {
    let started = Instant::now();
    let tick = cx.read(|m| tick_of(m))?;
    {
        let mut t = lock(table);
        if t.last_phase == Some(tick) {
            return Ok(Ret::new(0, 0));
        }
        t.last_phase = Some(tick);
    }
    // `0x18c250` for each object's sound: where it is now, before the walk.
    let jobs: Vec<(Handle, Job)> = lock(table)
        .sounds
        .instances()
        .iter()
        .filter_map(|(handle, i)| match i.owner {
            Owner::Unit(object) => Some((handle, Job { tag: i.tag, object: Some(object), attach: i.attach, source: i.source })),
            Owner::ScriptLine(object) => Some((handle, Job { tag: i.tag, object, attach: i.attach, source: i.source })),
            _ => None,
        })
        .collect();
    let mut placed = BTreeMap::new();
    for (handle, job) in jobs {
        match follow::run(cx, &job).await {
            Ok(answer) => {
                placed.insert(handle.raw(), answer);
            }
            Err(EntryError::Fault(_)) => lock(table).ledger.refused_unreadable += 1,
            Err(e) => return Err(e),
        }
    }
    lock(table).placed = placed;
    let (_, calls) = with_units(cx, table, |t, host, tick| t.step_phase(host, tick))?;
    unit_calls(cx, table, calls).await?;
    start_layer::drain_stops(cx, table).await?;
    let mut t = lock(table);
    t.ledger.phase_runs += 1;
    t.ledger.phase_ns += started.elapsed().as_nanos() as u64;
    Ok(Ret::new(0, 0))
}

impl Table {
    /// `step_loops`, then `step`, with the guest's seed word as the RNG.
    fn step_phase(&mut self, host: &mut GuestUnits<'_>, tick: u32) {
        let pass = take_sound_pass(host.memory());
        let mem: &dyn GuestMemory = host.memory();
        let Ok((at, before)) = seed_at(mem).and_then(|at| Ok((at, mem.u32(at)?))) else {
            self.ledger.refused_unreadable += 1;
            return;
        };
        let mut rng = Rng::new(before);
        // A guest table's tags: every live loop's tag and its sounds.
        let mut loops = Snapshot::default();
        if self.tags.is_none() {
            let playing: Vec<TagIndex> = self.sounds.loops().iter().map(|(_, l)| l.tag).collect();
            for tag in playing {
                if loops.read_loop(mem, tag).is_err() {
                    self.ledger.refused_unreadable += 1;
                }
            }
        }
        let (fixed_tags, fixed_levels) = (self.tags.clone(), self.levels.clone());
        let tags: &dyn SoundTags = match &fixed_tags {
            Some(t) => &**t,
            None => &loops,
        };
        let guest_levels = GuestLevels::new(mem);
        let levels: &dyn Levels = match &fixed_levels {
            Some(l) => &**l,
            None => &guest_levels,
        };
        if levels.refused().is_none() {
            // Retail frees stale loops only in a frame an object or dialogue
            // sound pass ran (`0x125c30` passes `+0x7e` to `0x21b0e0`, whose
            // test is at `0x21b14d`), and only then moves the frame stamp on
            // (`0x125cfa`). Without a pass nothing could have reached a loop,
            // so none is stale: a menu, a pause or a cinematic that runs no
            // pass keeps its music.
            if pass {
                self.ledger.loops_freed_stale += self.sounds.free_unrefreshed_loops().len() as u64;
            }
            self.sounds.step_loops(&mut rng, tags, levels, tick);
        }
        self.ledger.level_faults += guest_levels.faults.get();
        let events = self.sounds.step(tick, host);
        self.outbox.extend(events);
        if rng.state() != before {
            self.ledger.draws += draws_between(before, rng.state());
            let _ = host.memory().set_u32(at, rng.state());
        }
    }

    /// Admit a read request on `tick` with the guest's seed: the sound's handle, or
    /// the name of the refusal ([`RequestNote::outcome`]).
    fn admit(&mut self, m: &mut dyn GuestMemory, request: Result<Request, RequestError>, tick: u32) -> Result<u32, &'static str> {
        let mut request = match request {
            Ok(r) => r,
            Err(RequestError::UnknownOwner { .. }) => {
                self.ledger.refused_unknown_owner += 1;
                return Err("unknown_owner");
            }
            Err(RequestError::Unreadable(_)) => {
                self.ledger.refused_unreadable += 1;
                return Err("unreadable");
            }
        };
        let snapshot = match &self.tags {
            Some(_) => None,
            None => match Snapshot::of_tag(&*m, request.tag, request.rule) {
                Ok(s) => Some(s),
                Err(_) => {
                    self.ledger.refused_unreadable += 1;
                    return Err("unreadable");
                }
            },
        };
        let fixed = self.tags.clone();
        let tags: &dyn SoundTags = match (&fixed, &snapshot) {
            (Some(t), _) => &**t,
            (None, Some(s)) => s,
            (None, None) => unreachable!("read above"),
        };
        if tags.sound(request.tag).is_none() {
            self.ledger.refused_unknown_tag += 1;
            return Err("unknown_tag");
        }
        request.level = match &self.levels {
            Some(l) if l.refused().is_some() => {
                self.ledger.refused_no_level += 1;
                return Err("no_level");
            }
            Some(l) => l.level(request.tag, &request.source),
            None => {
                let l = GuestLevels::new(&*m);
                let level = l.level(request.tag, &request.source);
                self.ledger.level_faults += l.faults.get();
                level
            }
        };
        let Ok(at) = seed_at(m) else {
            self.ledger.refused_unreadable += 1;
            return Err("unreadable");
        };
        let Ok(before) = m.u32(at) else {
            self.ledger.refused_unreadable += 1;
            return Err("unreadable");
        };
        let mut rng = Rng::new(before);
        let result = self.sounds.admit(&mut rng, tags, request, tick);
        self.ledger.draws += draws_between(before, rng.state());
        let _ = m.set_u32(at, rng.state());
        match result {
            Ok(h) => Ok(h.raw()),
            Err(Rejected::Silent) => Err("rejected_silent"),
            Err(Rejected::Full) => Err("rejected_full"),
            Err(Rejected::UnknownTag(_)) => {
                self.ledger.refused_unknown_tag += 1;
                Err("unknown_tag")
            }
            Err(Rejected::NoScale(_) | Rejected::NoPromotion { .. } | Rejected::Choose(_)) => {
                self.ledger.refused_choose += 1;
                Err("choose")
            }
        }
    }
}

/// `0x21a250`'s arguments: the tag, the owner key, the source record, the
/// mode (0 start, 1 keep, 2 stop), the flags (bit 0 the alternate) and the
/// stop's fade. Arguments 1 and 3 (record `+2`, the owner row's key) key
/// retail's per-owner rows, which the table does not keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopCall {
    pub tag: TagIndex,
    pub owner: u32,
    pub source: SourceParams,
    pub mode: u32,
    pub flags: u32,
    /// Seconds; 0 stops with the tracks' outs.
    pub fade: f32,
}

impl LoopCall {
    /// The call's eight stack words, the source read from its record.
    pub fn read(m: &dyn GuestMemory, args: [u32; 8]) -> Result<Self, MemFault> {
        let mut source = SourceParams::default();
        if args[0] != NONE {
            for (i, word) in source.0.iter_mut().enumerate() {
                *word = m.u32(args[4].wrapping_add(4 * i as u32))?;
            }
        }
        Ok(Self { tag: TagIndex(args[0]), owner: args[2], source: source.canonical(), mode: args[5], flags: args[6], fade: f32::from_bits(args[7]) })
    }

    /// The source's spatial type (word 0's byte 3, low half): a shared loop
    /// keys on its tag only with one.
    fn spatial(&self) -> bool {
        (self.source.0[0] >> 24) & 0xf != 0
    }

    /// Word 0 bit 1: the loop keeps the source it has.
    fn keeps_source(&self) -> bool {
        self.source.0[0] & 2 != 0
    }
}

impl Table {
    /// `0x21a250` over the table: 1 when the caller is done with the loop
    /// (no tag, or a stop with nothing left to stop), else 0.
    ///
    /// | Mode | Found | Does |
    /// |---|---|---|
    /// | 0, 1 | no | `loop_start` on the tag with flag bit 0 as the alternate |
    /// | 0, 1 | playing | the source (unless the source keeps its own), then `loop_set_alternate` |
    /// | 2 | no | 1 |
    /// | 2 | holds no sound | freed at once, 1 |
    /// | 2 | playing | `loop_stop` with a fade of 0, else `loop_fade_out` over it |
    /// | 2 | stopping | nothing |
    ///
    /// A loop of a tag with flag bit 7 and a source with a spatial type is
    /// keyed `tag | 0x6000`, one for every owner.
    pub fn loop_update(&mut self, m: &mut dyn GuestMemory, call: LoopCall, tick: u32) -> u32 {
        if call.tag.0 == NONE {
            return 1;
        }
        self.ledger.loop_calls += 1;
        let Ok(at) = seed_at(m) else {
            self.ledger.refused_unreadable += 1;
            return 0;
        };
        let Ok(before) = m.u32(at) else {
            self.ledger.refused_unreadable += 1;
            return 0;
        };
        let snapshot = match &self.tags {
            Some(_) => None,
            None => match Snapshot::of_loop(&*m, call.tag) {
                Ok(s) => Some(s),
                Err(_) => {
                    self.ledger.refused_unreadable += 1;
                    return 0;
                }
            },
        };
        let shared = match guest_tags::loop_shared(&*m, call.tag) {
            Ok(shared) => shared && call.spatial(),
            Err(_) if self.tags.is_some() => false,
            Err(_) => {
                self.ledger.refused_unreadable += 1;
                return 0;
            }
        };
        let owner = if shared { call.tag.0 | 0x6000 } else { call.owner };
        let mut rng = Rng::new(before);
        let done = {
            let reads: &dyn GuestMemory = &*m;
            let (fixed_tags, fixed_levels) = (self.tags.clone(), self.levels.clone());
            let tags: &dyn SoundTags = match (&fixed_tags, &snapshot) {
                (Some(t), _) => &**t,
                (None, Some(s)) => s,
                (None, None) => unreachable!("read above"),
            };
            let guest_levels = GuestLevels::new(reads);
            let levels: &dyn Levels = match &fixed_levels {
                Some(l) => &**l,
                None => &guest_levels,
            };
            let done = self.loop_call(&mut rng, tags, levels, call, owner, tick);
            self.ledger.level_faults += guest_levels.faults.get();
            done
        };
        if rng.state() != before {
            self.ledger.draws += draws_between(before, rng.state());
            let _ = m.set_u32(at, rng.state());
        }
        done
    }

    fn loop_call(&mut self, rng: &mut Rng, tags: &dyn SoundTags, levels: &dyn Levels, call: LoopCall, owner: u32, tick: u32) -> u32 {
        let found = self.sounds.loop_find(call.tag, owner);
        let stopping = found.and_then(|h| self.sounds.loops().get(h)).is_some_and(|l| l.stopping);
        // Loop sounds are the table's own (`Owner::Loop`): no host is told.
        let owners = &mut NullOwners;
        match (call.mode, found) {
            (2.., None) => 1,
            (2, Some(_)) if stopping => 0,
            (2, Some(h)) => {
                if self.sounds.loop_free_silent(h) {
                    return 1;
                }
                let hastened = self.hastened.filter(|s| s.tag == call.tag && call.fade == 0.0);
                if let Some(stop) = hastened {
                    self.hastened = None;
                    if tick.wrapping_sub(stop.armed) <= HASTEN_TICKS {
                        self.ledger.loop_stops_hastened += 1;
                        self.sounds.loop_fade_out(h, tick, stop.fade_ticks, owners);
                        return 0;
                    }
                }
                if call.fade == 0.0 {
                    self.sounds.loop_stop(rng, tags, levels, h, tick, owners);
                } else {
                    self.sounds.loop_fade_out(h, tick, seconds_to_ticks(call.fade), owners);
                }
                0
            }
            (_, Some(h)) if !stopping => {
                self.sounds.loop_touch(h, call.flags & 2 != 0);
                if !call.keeps_source() {
                    self.sounds.loop_set_source(h, call.source);
                }
                self.sounds.loop_set_alternate(rng, tags, levels, h, call.flags & 1 != 0, tick, owners);
                0
            }
            (_, _) => {
                if levels.refused().is_some() {
                    self.ledger.refused_no_level += 1;
                    return 0;
                }
                match self.sounds.loop_start(rng, tags, levels, call.tag, owner, call.source, call.flags & 1 != 0, tick) {
                    Ok(h) => {
                        self.ledger.loop_starts += 1;
                        self.sounds.loop_touch(h, call.flags & 2 != 0);
                    }
                    Err(LoopError::UnknownTag(_)) => self.ledger.refused_unknown_tag += 1,
                    Err(LoopError::TooManyTracks(_)) => self.ledger.refused_unreadable += 1,
                    Err(LoopError::Full) => self.ledger.loops_full += 1,
                }
                0
            }
        }
    }
}

async fn choose(cx: &Cx, table: &Shared) -> EntryResult {
    let entry = cx.entry();
    let tag = entry.edi;
    let range = cx.arg(0)? as u16 as i16;
    let r = cx.write(|m| -> Result<Result<i32, ()>, MemFault> {
        let sound = SoundTag {
            first_range: m.u16(tag.wrapping_add(8))? as i16,
            range_count: m.u8(tag.wrapping_add(0xa))? as i8,
            class_flags: guest_tags::class_flags(m, tag)?,
            ..SoundTag::default()
        };
        let mut rows = Snapshot::default();
        rows.read_range(m, i32::from(sound.first_range) + i32::from(range))?;
        let at = seed_at(m)?;
        let before = m.u32(at)?;
        let mut rng = Rng::new(before);
        let mut t = lock(table);
        let chosen = t.sounds.chooser_mut().choose(&mut rng, &rows, &sound, range);
        t.ledger.draws += draws_between(before, rng.state());
        m.set_u32(at, rng.state())?;
        Ok(chosen.map_err(|_| ()))
    });
    let permutation = match r {
        Ok(Ok(p)) => p as u32 & 0xffff,
        _ => {
            lock(table).ledger.refused_choose += 1;
            0xffff
        }
    };
    Ok(Ret::new(permutation, 4))
}

async fn pick(cx: &Cx, table: &Shared) -> EntryResult {
    let entry = cx.entry();
    let (tag, range, used_at) = (entry.eax, entry.ecx as u16 as i16, entry.esi);
    let [last, seed, exhausted, invert] = [cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?];
    let r = cx.write(|m| -> Result<Result<chooser::Pick, ()>, MemFault> {
        let absolute = i32::from(m.u16(tag.wrapping_add(8))? as i16) + i32::from(range);
        let mut rows = Snapshot::default();
        rows.read_range(m, absolute)?;
        let row = rows.ranges[&(absolute as u16)];
        let used = m.u32(used_at)?;
        let before = m.u32(seed)?;
        let mut rng = Rng::new(before);
        let picked = chooser::pick(&mut rng, &rows, &row, absolute, i32::from(last as u16 as i16), used, invert as u8 != 0);
        lock(table).ledger.draws += draws_between(before, rng.state());
        m.set_u32(seed, rng.state())?;
        if let Ok(p) = picked {
            m.set_u32(used_at, p.used)?;
            if exhausted != 0 {
                m.set_u8(exhausted, u8::from(p.exhausted))?;
            }
        }
        Ok(picked.map_err(|_| ()))
    });
    let index = match r {
        Ok(Ok(p)) => p.index as u32,
        _ => {
            lock(table).ledger.refused_choose += 1;
            NONE
        }
    };
    Ok(Ret::new(index, 16))
}

async fn stop(cx: &Cx, table: &Shared) -> EntryResult {
    let handle = cx.entry().ebx;
    if handle != NONE {
        let fade = duration_ticks(STOP_FADE_MS);
        with_units(cx, table, |t, host, tick| t.sounds.stop(Handle::from_raw(handle), tick, fade, host))?;
        start_layer::drain_stops(cx, table).await?;
    }
    Ok(Ret::new(0, 0))
}

async fn stop_all(cx: &Cx, table: &Shared) -> EntryResult {
    let on = cx.read(|m| m.u32(points::SOUND_GLOBALS.base).and_then(|g| m.u8(g.wrapping_add(sg::ON[0])))).unwrap_or(0);
    if on != 0 {
        // `0x21d4d0` first, then each sound in state 0 (`0x12646b`).
        let (events, calls) = with_units(cx, table, |t, host, tick| {
            t.sounds.starts_free_all();
            t.sounds.finish_playing(Reason::Cleared, tick, host)
        })?;
        lock(table).outbox.extend(events);
        unit_calls(cx, table, calls).await?;
    }
    Ok(Ret::new(0, 0))
}

/// `0x1272c0`: a new environment becomes current; the one it replaces is
/// kept as previous with the blend at 0. Asking for the queued one makes
/// it current at once.
fn environment(m: &mut dyn GuestMemory, environment: u32) -> Result<(), MemFault> {
    let g = m.u32(points::SOUND_GLOBALS.base)?;
    let current = m.u32(g.wrapping_add(sg::ENV))?;
    if environment == current {
        return Ok(());
    }
    if environment != NONE && environment == m.u32(g.wrapping_add(sg::ENV_NEXT))? {
        let blend = m.u32(g.wrapping_add(sg::ENV_BLEND))?;
        m.set_u32(g.wrapping_add(sg::ENV), environment)?;
        m.set_u32(g.wrapping_add(sg::ENV_PREVIOUS), blend)?;
        m.set_f32(g.wrapping_add(sg::ENV_BLEND), 0.0)?;
        return Ok(());
    }
    m.set_u32(g.wrapping_add(sg::ENV_NEXT), current)?;
    m.set_u32(g.wrapping_add(sg::ENV), environment)?;
    m.set_f32(g.wrapping_add(sg::ENV_PREVIOUS), 0.0)?;
    m.set_f32(g.wrapping_add(sg::ENV_BLEND), 0.0)
}

/// `0x125360`: the listener of the first mapped local user (`[0x4e8c20] +
/// 0xc`, four slots), or 0 when none is mapped or it is inactive.
fn first_listener(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let users = m.u32(points::PLAYER_GLOBALS.base)?.wrapping_add(0xc);
    for user in 0..4u32 {
        if m.u32(users.wrapping_add(4 * user))? != NONE {
            let g = m.u32(points::SOUND_GLOBALS.base)?;
            let listener = g.wrapping_add(sg::LISTENERS).wrapping_add(sg::LISTENER * user);
            return Ok(if m.u8(listener.wrapping_add(sg::LISTENER_ACTIVE))? != 0 { listener } else { 0 });
        }
    }
    Ok(0)
}

/// `0x125a90`: the paused byte and, on a pause, the time it began
/// (`0x3314b0`, [`system_time`]). The channel calls are the host's and are
/// not made.
fn paused(cx: &Cx) -> EntryResult {
    let paused = cx.entry().eax;
    let g = cx.read(|m| m.u32(points::SOUND_GLOBALS.base))?;
    let flag = u8::from(paused == 0);
    if cx.read(|m| m.u8(g.wrapping_add(sg::PAUSED)))? == flag {
        return Ok(Ret::new(0, 0));
    }
    cx.write(|m| {
        m.set_u8(g.wrapping_add(sg::BUSY), 1)?;
        m.set_u8(g.wrapping_add(sg::PAUSED), flag)
    })?;
    if paused == 1 {
        cx.write(|m| {
            let now = system_time(&*m)?;
            m.set_u32(g.wrapping_add(sg::PAUSE_TIME), now)
        })?;
    }
    cx.write(|m| m.set_u8(g.wrapping_add(sg::BUSY), 0))?;
    Ok(Ret::new(0, 0))
}

/// `0x219430`: with the tag's class flag bit 5, the range row's `u16` at
/// `+6` (`0xffff` as -1); else -1.
fn range_word(m: &dyn GuestMemory, range: u32, tag: u32) -> Result<u32, MemFault> {
    if guest_tags::class_flags(m, tag)? & (1 << 5) == 0 {
        return Ok(NONE);
    }
    Ok(match m.u16(range.wrapping_add(6))? {
        0xffff => NONE,
        w => u32::from(w),
    })
}

/// The entry's empty answer: its return value and argument bytes.
fn empty(point: &Point) -> Ret {
    let (ret, pop) = match point.sig {
        points::Sig::Fn { ret, pop, .. } => (ret, pop),
        _ => (None, 0),
    };
    Ret::new(if ret.is_some() { if matches!(ret, Some(points::Loc::Al)) { 0 } else { NONE } } else { 0 }, pop)
}

/// One entry's body.
pub async fn run(cx: Cx, table: Shared, entry: &'static Entry) -> EntryResult {
    if entry.body.refusal().is_some() {
        lock(&table).refuse(entry.point.base);
        return Ok(empty(entry.point));
    }
    match entry.body {
        Body::Create => {
            let calls = super::lifecycle::create(&cx).await?;
            let mut t = lock(&table);
            t.ledger.entry_guest_calls += calls;
            t.reset();
            Ok(Ret::new(0, 0))
        }
        Body::Drop => {
            lock(&table).reset();
            let calls = super::lifecycle::dispose(&cx).await?;
            lock(&table).ledger.entry_guest_calls += calls;
            Ok(Ret::new(0, 0))
        }
        Body::MapDispose => {
            let calls = map_state::map_dispose(&cx, &table).await?;
            lock(&table).ledger.entry_guest_calls += calls;
            Ok(Ret::new(0, 0))
        }
        Body::StopFlags => {
            let flags = cx.arg(0)?;
            let calls = map_state::stop_sounds(&cx, &table, flags).await?;
            lock(&table).ledger.entry_guest_calls += calls;
            Ok(Ret::new(0, 4))
        }
        Body::BspLoaded => {
            let calls = map_state::bsp_loaded(&cx, &table).await?;
            lock(&table).ledger.entry_guest_calls += calls;
            Ok(Ret::new(0, 0))
        }
        Body::Listeners => {
            let environment = cx.arg(0)? & 0xff != 0;
            super::listeners::update(&cx, environment).await?;
            Ok(Ret::new(0, 4))
        }
        Body::Ambience => {
            let candidates = cx.entry().eax;
            cx.write(|m| crate::sim_sound::ambience::blend(m, candidates))?;
            Ok(Ret::new(0, 0))
        }
        Body::Service => {
            let _service = timeline::sim_loop::work("sound_service");
            // 0x125c1e refreshes the cameras even on a frame without an
            // object/effect tick (0x18c07f supplies the other refresh).
            if cx.read(sound_on) {
                super::listeners::update(&cx, true).await?;
            }
            // Retail steps the loops and the ends in this frame
            // (`0x125c34`, `0x125c39`); outside running game time no tick
            // does, so the frame runs the phase.
            let silent = lock(&table).is_silent();
            if cx.read(sound_on) && cx.read(|m| super::frame_clock::frame(m, silent)).unwrap_or(false) {
                phase(&cx, &table).await?;
            }
            let (tick, ears) = cx.read(|m| (tick_of(m).unwrap_or(0), super::scene::ears(m).unwrap_or_default()));
            cx.write(|m| lock(&table).service(m, tick, ears));
            Ok(Ret::new(0, 0))
        }
        Body::Prefetch => {
            let tag = TagIndex(cx.entry().edx);
            let fixed = lock(&table).tags.clone();
            let snapshot = match fixed {
                Some(_) => None,
                None => cx.read(|m| Snapshot::of_tag(m, tag, -1)).ok(),
            };
            lock(&table).prefetch(tag, snapshot.as_ref());
            Ok(Ret::new(0, 0))
        }
        Body::LoadPump => Ok(Ret::new(0, 0)),
        Body::StartRecord => Ok(Ret::new(start_layer::start_record(&cx, &table).await?, 4)),
        Body::StartLayerNew => Ok(Ret::new(start_layer::tag_start(&cx, &table).await?, 4)),
        Body::StartLayerPlay => {
            let start = Handle::from_raw(cx.entry().ecx);
            start_layer::stop_start(&cx, &table, start).await?;
            Ok(Ret::new(0, 0))
        }
        Body::StartLayerRun => {
            let (start, mode) = (Handle::from_raw(cx.arg(0)?), cx.arg(1)?);
            start_layer::run_entry(&cx, &table, start, mode).await?;
            Ok(Ret::new(0, 8))
        }
        Body::StartsUpdate => {
            start_layer::starts_update(&cx, &table).await?;
            Ok(Ret::new(0, 0))
        }
        Body::Stop => stop(&cx, &table).await,
        Body::StopAll => stop_all(&cx, &table).await,
        Body::Environment => {
            let ecx = cx.entry().ecx;
            cx.write(|m| environment(m, ecx))?;
            Ok(Ret::new(0, 0))
        }
        Body::FirstListener => Ok(Ret::new(cx.read(first_listener)?, 0)),
        Body::Paused => paused(&cx),
        Body::Choose => choose(&cx, &table).await,
        Body::Pick => pick(&cx, &table).await,
        Body::PromotionBank => {
            let tag = cx.entry().eax;
            Ok(Ret::new(cx.read(|m| crate::sim_sound::playback::bank_row(m, tag))?, 0))
        }
        Body::LoopUpdate => {
            let args = [cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?, cx.arg(5)?, cx.arg(6)?, cx.arg(7)?];
            let done = cx.write(|m| {
                let tick = tick_of(m).unwrap_or(0);
                let mut t = lock(&table);
                match LoopCall::read(&*m, args) {
                    Ok(call) => t.loop_update(m, call, tick),
                    Err(_) => {
                        t.ledger.refused_unreadable += 1;
                        0
                    }
                }
            });
            Ok(Ret::new(done, 32))
        }
        Body::LoopSource => Ok(Ret::new(0, 4)),
        Body::HistoryLast => {
            let (range, tag) = (cx.arg(0)?, cx.arg(1)?);
            Ok(Ret::new(cx.read(|m| range_word(m, range, tag))?, 8))
        }
    }
}

/// The table's hooks, on every run: every entry in
/// [`ENTRIES`]. Each is an implementation. The
/// tick's phase is `crate::tick`'s.
pub struct SoundTable {
    table: Shared,
}

impl SoundTable {
    pub fn new(table: Shared) -> Self {
        Self { table }
    }

    /// The process's table ([`SHARED`]), the one the tick's phase steps.
    pub fn process() -> Self {
        Self::new(Arc::clone(&SHARED))
    }
}

impl Feature for SoundTable {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Sound table: the sound entries over the Rust table")
            .always_on()
            .doc("docs/engine/sim-sound/sound-instances.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The table's sounds are the world's sound store, saved in the
        // world's section (`crate::world::SimWorld`).
        b.snapshot(SnapshotPolicy::Stateless);
        for entry in ENTRIES {
            let table = Arc::clone(&self.table);
            b.raw().implement_async(entry.point, "sound table", move |cx| Box::pin(run(cx, Arc::clone(&table), entry)))
                .replaces_guest();
        }
        // Only the guest loop and start managers construct records with
        // these callback tables. Their Rust replacements carry an Owner
        // instead. No guest code dispatches through the slots. Boot checks
        // all four tables and their readers against the image.
        for (addr, name) in [
            (0x21bf00, "track_loop_track_sound"),
            (0x21ac30, "looping_sound_in_channel"),
            (0x21acc0, "looping_sound_update_output_properties"),
            (0x21adb0, "looping_sound_stop"),
            (0x21bfb0, "track_loop_detail_impulse_sound"),
            (0x21c140, "are_detail_sounds_equivalent"),
            (0x21d9f0, "sound_effect_track_origin_sound"),
            (0x21da30, "sound_effect_notify_origin_in_channel"),
            (0x21da50, "sound_effect_notify_origin_sound"),
            (0x21da70, "sound_effect_update_origin_sound_output_properties"),
            (0x21da90, "sound_effect_on_origin_sound_stop"),
            (0x21db30, "sound_effect_on_origin_sound_scripted_stop"),
            (0x21d970, "sound_effect_track_component_sound"),
        ] {
            b.replaces_guest_at(addr, name);
        }
        for &(_, calls) in GUEST_CALL_LISTS {
            b.calls_guest_slice(calls);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
