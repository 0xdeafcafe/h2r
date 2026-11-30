//! Several dedicated-host matches in one container
//! (docs/live/live-server/dedicated-host/dedicated-host.md#packed-hosts).
//!
//! A pack is one container (or one local supervisor process) running up to
//! [`Limits::max_matches`] matches, each a separate `h2 host run` child with
//! its own guest state. The module and maps are memory-mapped and shared.
//!
//! Three pure pieces live here so the Worker, native Live and the in-container
//! supervisor agree on them:
//!
//! - [`admit`]: the supervisor's admission check from measured load, and
//!   [`admit_class`] over it for matches that take a whole pack
//!   ([`SlotClass`]).
//! - [`Pool`]: which pack a new lease goes to, and which pack stops when its
//!   last lease ends.
//! - The supervisor's control wire ([`AddMatch`], [`Added`], [`PackStatus`])
//!   and its minimal HTTP/1.1 framing ([`http`]).

pub mod memory;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One game tick at 30 Hz, in milliseconds.
pub const TICK_MS: f64 = 1000.0 / 30.0;
/// The dedicated host's late-tick threshold.
pub const LATE_TICK_MS: u64 = 36;
/// Matches per container unless configured.
pub const DEFAULT_MAX_MATCHES: usize = 5;
/// Maximum blast radius of a large pack.
pub const MAX_PACK_MATCHES: usize = 10;
/// Share of each vCPU's tick the summed matches may use.
pub const DEFAULT_CPU_BUDGET: f64 = 0.70;
/// Admission estimates before the pack has measured the lease's map.
pub const DEFAULT_MS_PER_TICK: f64 = 10.0;
pub const DEFAULT_RSS_MIB: u64 = 340;
/// Kept free for the supervisor, the kernel and short spikes.
pub const DEFAULT_RESERVE_MIB: u64 = 256;

/// The supervisor's private control port inside a container.
pub const CONTROL_PORT: u16 = 31099;
/// Slot 0's first XNet UDP port. Each slot takes [`UDP_WIDTH`] ports.
pub const BASE_PORT: u16 = 31000;
pub const UDP_WIDTH: u16 = 7;
/// Slot 0's WebSocket tunnel port. Slot n listens on `TUNNEL_PORT + n`.
pub const TUNNEL_PORT: u16 = 31100;
/// Slot 0's private diagnostic agent port. Slot n uses `AGENT_PORT + n`.
pub const AGENT_PORT: u16 = 14720;

pub const STATUS_PATH: &str = "/v1/pack";
/// Refresh the idle deadline of an empty supervisor.
pub const WARM_PATH: &str = "/v1/pack/warm";
pub const LINGER_MS: i64 = 60_000;
/// One speculative start and two more warm grants before a new match arrives.
const MAX_WARM_GRANTS_WITHOUT_ARRIVAL: u8 = 3;
pub const MATCHES_PATH: &str = "/v1/pack/matches";

/// What one pack may run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub max_matches: usize,
    pub vcpus: f64,
    /// The container's memory limit.
    pub memory_mib: u64,
    /// Fraction of `TICK_MS × vcpus` the summed match cost may reach.
    pub cpu_budget: f64,
    pub reserve_mib: u64,
    /// Cost assumed for the match being admitted and for unmeasured ones.
    pub new_ms_per_tick: f64,
    pub new_rss_mib: u64,
}

impl Limits {
    pub fn new(max_matches: usize, vcpus: f64, memory_mib: u64) -> Self {
        Self {
            max_matches,
            vcpus,
            memory_mib,
            cpu_budget: DEFAULT_CPU_BUDGET,
            reserve_mib: DEFAULT_RESERVE_MIB,
            new_ms_per_tick: DEFAULT_MS_PER_TICK,
            new_rss_mib: DEFAULT_RSS_MIB,
        }
    }

    /// Summed per-tick CPU the pack may commit, in milliseconds.
    pub fn tick_budget_ms(&self) -> f64 {
        TICK_MS * self.cpu_budget * self.vcpus.max(0.0)
    }

    /// Memory the matches may use, in MiB.
    pub fn memory_budget_mib(&self) -> u64 {
        self.memory_mib.saturating_sub(self.reserve_mib)
    }
}

/// The same admission envelope on both homes. Cloudflare provisions at
/// least 3 GiB per vCPU on its capped, default scheduling policy.
pub fn class_limits(class: &crate::hosts::HostClass, configured_matches: Option<usize>) -> Limits {
    let (cap, vcpus, memory_mib) = match class {
        crate::hosts::HostClass::Small => (DEFAULT_MAX_MATCHES, 1.0, 1536),
        crate::hosts::HostClass::Large => (MAX_PACK_MATCHES, 2.0, 3072),
    };
    Limits::new(configured_matches.unwrap_or(cap).clamp(1, cap), vcpus, memory_mib)
}

/// One running match's measured cost. `None` until the supervisor has
/// enough samples; admission then assumes the configured default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchLoad {
    /// CPU time of the match's processes per 33 ms of wall time.
    pub ms_per_tick: Option<f64>,
    /// Proportional resident memory of the match's processes.
    pub rss_mib: Option<u64>,
    /// Whole match process group on Linux, game process on other platforms.
    pub cpu_seconds: Option<f64>,
    /// Linux process-group smaps counters, in bytes. Shared counts include
    /// each process's mappings. Pss apportions the shared pages.
    pub pss_bytes: Option<u64>,
    pub peak_pss_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
    pub shared_bytes: Option<u64>,
    pub private_dirty_bytes: Option<u64>,
    pub shared_clean_bytes: Option<u64>,
    /// Game tick intervals over the last 30 s of multiplayer gameplay.
    pub wall_ms_per_tick_p99: Option<f64>,
    pub late_ticks: Option<u64>,
}

/// Why a pack refused a match. The router tries another pack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "refused", rename_all = "snake_case")]
pub enum Refusal {
    #[error("the pack already runs {running} of {max} matches")]
    Full { running: usize, max: usize },
    #[error("tick deadline: wall p99 of {wall_ms_per_tick_p99:.1} ms exceeds 36 ms")]
    Late { wall_ms_per_tick_p99: f64 },
    #[error("CPU: {projected_ms:.1} ms per tick would exceed the {budget_ms:.1} ms budget")]
    Cpu { projected_ms: f64, budget_ms: f64 },
    #[error("memory: {projected_mib} MiB would exceed the {budget_mib} MiB budget")]
    Memory { projected_mib: u64, budget_mib: u64 },
    #[error("the pack is shutting down")]
    Draining,
    /// A Firefight match starts only in an empty pack.
    #[error("a Firefight match takes a whole pack; this one runs {running} matches")]
    WholeNeedsEmpty { running: usize },
    /// The pack runs a Firefight match, which takes it whole.
    #[error("the pack runs a Firefight match, which takes it whole")]
    TakenWhole,
}

/// How much of a pack a match takes. Live and the supervisor read it from
/// the lease ([`SlotClass::of`], [`SlotClass::of_lease_json`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotClass {
    /// One slot beside the pack's other shared matches.
    #[default]
    Shared,
    /// The whole pack: a Firefight match runs every actor's AI on the host
    /// (docs/live/actor-net/ai-networking.md, "CPU on the host"), so it starts only
    /// in an empty pack and the pack admits nothing beside it. On a small
    /// pack that is one whole vCPU.
    Whole,
}

impl SlotClass {
    /// A Firefight lease takes a whole pack; every other a shared slot.
    pub fn of(lease: &crate::hosts::HostLease) -> Self {
        if lease.firefight.is_some() { Self::Whole } else { Self::Shared }
    }

    /// [`Self::of`] over the lease JSON the supervisor receives
    /// ([`AddMatch::lease_json`]): a non-null `firefight` takes the whole pack.
    pub fn of_lease_json(lease: &serde_json::Value) -> Self {
        if lease.get("firefight").is_some_and(|f| !f.is_null()) {
            Self::Whole
        } else {
            Self::Shared
        }
    }
}

/// [`admit`] for a match of `class` beside `running`, each with its class.
/// A pack running a [`SlotClass::Whole`] match admits nothing more, and a
/// whole match needs an empty pack; otherwise the measured-load check
/// decides.
pub fn admit_class(
    limits: &Limits,
    running: &[(SlotClass, MatchLoad)],
    class: SlotClass,
    container_mib: Option<u64>,
) -> Result<(), Refusal> {
    if running.iter().any(|(c, _)| *c == SlotClass::Whole) {
        return Err(Refusal::TakenWhole);
    }
    if class == SlotClass::Whole && !running.is_empty() {
        return Err(Refusal::WholeNeedsEmpty { running: running.len() });
    }
    let loads: Vec<MatchLoad> = running.iter().map(|(_, load)| *load).collect();
    admit(limits, &loads, container_mib)
}

/// Admit one more match next to `running`, or say why not.
///
/// `container_mib` is the container's measured non-reclaimable memory
/// (cgroup `memory.current` less inactive file pages). Without it, the
/// matches' own measurements (or the default for unmeasured ones) are
/// summed; per-process RSS counts shared pages in each, so that sum
/// overstates use and errs towards refusing.
pub fn admit(
    limits: &Limits,
    running: &[MatchLoad],
    container_mib: Option<u64>,
) -> Result<(), Refusal> {
    if running.len() >= limits.max_matches {
        return Err(Refusal::Full {
            running: running.len(),
            max: limits.max_matches,
        });
    }
    if let Some(late) = running.iter().filter_map(|m| m.wall_ms_per_tick_p99)
        .filter(|&p99| p99 > LATE_TICK_MS as f64).max_by(f64::total_cmp)
    {
        return Err(Refusal::Late { wall_ms_per_tick_p99: late });
    }
    let budget_ms = limits.tick_budget_ms();
    let projected_ms = running
        .iter()
        .map(|m| m.ms_per_tick.unwrap_or(limits.new_ms_per_tick).max(0.0))
        .sum::<f64>()
        + limits.new_ms_per_tick;
    if projected_ms > budget_ms {
        return Err(Refusal::Cpu {
            projected_ms,
            budget_ms,
        });
    }
    let used = container_mib.unwrap_or_else(|| {
        running
            .iter()
            .map(|m| m.rss_mib.unwrap_or(limits.new_rss_mib))
            .sum()
    });
    let projected_mib = used.saturating_add(limits.new_rss_mib);
    let budget_mib = limits.memory_budget_mib();
    if projected_mib > budget_mib {
        return Err(Refusal::Memory {
            projected_mib,
            budget_mib,
        });
    }
    Ok(())
}

/// Ports one slot of a pack uses, from the pack's bases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotPorts {
    pub base_port: u16,
    pub tunnel_port: u16,
    pub agent_port: u16,
}

impl SlotPorts {
    /// `None` when a port would pass 65535 or a base is zero.
    pub fn for_slot(base_port: u16, tunnel_port: u16, agent_port: u16, slot: u16) -> Option<Self> {
        if base_port == 0 || tunnel_port == 0 || agent_port == 0 {
            return None;
        }
        let base = u32::from(base_port) + u32::from(slot) * u32::from(UDP_WIDTH);
        let last = base + u32::from(UDP_WIDTH) - 1;
        let tunnel = u32::from(tunnel_port) + u32::from(slot);
        let agent = u32::from(agent_port) + u32::from(slot);
        (last <= 65535 && tunnel <= 65535 && agent <= 65535).then_some(Self {
            base_port: base as u16,
            tunnel_port: tunnel as u16,
            agent_port: agent as u16,
        })
    }
}

// -- Routing and teardown ----------------------------------------------------

/// Where a lease should go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// A running pack with room, or the pack already holding this lease.
    Existing(String),
    /// No pack has room: start this new one.
    New(String),
}

impl Placement {
    pub fn pack(&self) -> &str {
        match self {
            Self::Existing(pack) | Self::New(pack) => pack,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct PackEntry {
    /// Lease ID → its hard deadline (Unix ms).
    leases: BTreeMap<String, i64>,
    /// Deadline to discard an empty supervisor after a release or demand pulse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle_until_ms: Option<i64>,
    /// The lease count when the pack last refused. It has no room until
    /// it drops below this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full_at: Option<usize>,
}

impl PackEntry {
    fn has_room(&self, max_matches: usize) -> bool {
        let n = self.leases.len();
        n < max_matches && self.full_at.is_none_or(|full| n < full)
    }
}

/// Live tickets and active leases for this region and class. Available is
/// bounded by the remaining lease cap and monthly budget at the hub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarmDemand {
    pub searchers: usize,
    pub leases: usize,
    pub available: usize,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct WarmPlan {
    pub refresh: Vec<String>,
    pub start: Option<String>,
}

/// Every pack of one class and region and the leases each runs. The Worker
/// keeps this in a Durable Object's storage; native Live keeps it in memory.
///
/// The pool is the optimistic router. Each pack's supervisor has the final
/// word from measured load: a refusal marks the pack full until one of its
/// leases ends.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pool {
    packs: BTreeMap<String, PackEntry>,
    /// Pack names are never reused, so a late call to a stopped pack
    /// cannot land on a new one.
    next: u64,
    /// Pool-wide so that retiring the last empty pack cannot restore credit.
    #[serde(default)]
    grants_without_arrival: u8,
    /// Replayed or out-of-order grants cannot purchase a later deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_warm_until_ms: Option<i64>,
    /// Lease arrivals grouped by second, covering the last five minutes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    arrivals: BTreeMap<i64, usize>,
    /// Last 31 observed cold start durations from spawn to control readiness.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cold_ms: Vec<u64>,
}

impl Pool {
    /// Choose a pack for `lease`. A lease already placed keeps its pack.
    /// Otherwise the fullest pack with room wins, so lightly used packs
    /// drain and stop; ties go to the oldest name. With no room anywhere,
    /// name a new pack. Nothing is recorded until [`Pool::admitted`].
    pub fn place(&mut self, lease: &str, max_matches: usize) -> Placement {
        if let Some(pack) = self.pack_of(lease) {
            return Placement::Existing(pack.to_owned());
        }
        let best = self
            .packs
            .iter()
            .filter(|(_, p)| p.has_room(max_matches))
            .max_by(|(a_name, a), (b_name, b)| {
                a.leases
                    .len()
                    .cmp(&b.leases.len())
                    // Prefer the older (smaller-numbered) pack on a tie.
                    .then_with(|| pack_order(b_name).cmp(&pack_order(a_name)))
            })
            .map(|(name, _)| name.clone());
        match best {
            Some(pack) => Placement::Existing(pack),
            None => {
                Placement::New(self.next_pack())
            }
        }
    }

    fn next_pack(&mut self) -> String {
        let name = format!("pack-{}", self.next);
        self.next += 1;
        name
    }

    /// Routable slots, including empty supervisors still inside their hold.
    pub fn free_slots(&self, max_matches: usize) -> usize {
        self.packs.values().map(|p| {
            p.full_at.unwrap_or(max_matches).min(max_matches).saturating_sub(p.leases.len())
        }).sum()
    }

    /// Refresh only the empty packs needed beyond spare slots in occupied
    /// packs. Plan at most one cold start per reconciliation, then remeasure.
    pub fn warm_plan(&mut self, demand: WarmDemand, max_matches: usize, now_ms: i64) -> WarmPlan {
        let mut plan = WarmPlan::default();
        if max_matches == 0 || demand.available == 0 || (demand.searchers == 0 && demand.leases == 0)
            || self.grants_without_arrival >= MAX_WARM_GRANTS_WITHOUT_ARRIVAL
        {
            return plan;
        }
        let second = now_ms.div_euclid(1000);
        self.arrivals.retain(|&t, _| t <= second && second.saturating_sub(t) < 300);
        let arrivals: usize = self.arrivals.values().sum();
        let mut times = self.cold_ms.clone();
        times.sort_unstable();
        let median = match times.len() {
            0 => 0,
            n => times[(n - 1) / 2].midpoint(times[n / 2]),
        };
        let forecast = (arrivals as u128 * u128::from(median) * 2).div_ceil(300_000);
        let wanted = demand.available.min(usize::try_from(forecast).unwrap_or(usize::MAX)
            .max(usize::from(demand.searchers > 0)));
        let mut free = self.packs.values().filter(|p| !p.leases.is_empty())
            .map(|p| p.full_at.unwrap_or(max_matches).min(max_matches).saturating_sub(p.leases.len()))
            .sum::<usize>();
        for (name, entry) in &self.packs {
            if free >= wanted {
                break;
            }
            if entry.leases.is_empty() && entry.idle_until_ms.is_some_and(|until| until > now_ms) {
                // A refresh every 20 s keeps a 60 s hold across slow requests.
                if entry.idle_until_ms.unwrap() <= now_ms.saturating_add(2 * LINGER_MS / 3) {
                    plan.refresh.push(name.clone());
                }
                free += max_matches;
            }
        }
        if free < wanted {
            plan.start = Some(self.next_pack());
        }
        plan
    }

    /// Claim a single pulse before acting on it. Every funded pack in the
    /// same pulse shares its deadline. An unknown result still spends the
    /// attempt, so failed starts or lost replies cannot keep a pool alive.
    pub fn reserve_warm(&mut self, plan: &WarmPlan, until_ms: i64) -> bool {
        if (plan.start.is_none() && plan.refresh.is_empty())
            || self.grants_without_arrival >= MAX_WARM_GRANTS_WITHOUT_ARRIVAL
            || self.last_warm_until_ms.is_some_and(|last| until_ms <= last)
        {
            return false;
        }
        self.grants_without_arrival += 1;
        self.last_warm_until_ms = Some(until_ms);
        true
    }

    pub fn warmed(&mut self, pack: &str, now_ms: i64, cold_start_ms: Option<u64>) {
        let entry = self.packs.entry(pack.to_owned()).or_default();
        if entry.leases.is_empty() {
            entry.idle_until_ms = Some(now_ms.saturating_add(LINGER_MS));
        }
        if let Some(elapsed) = cold_start_ms {
            if self.cold_ms.len() >= 31 {
                self.cold_ms.remove(0);
            }
            self.cold_ms.push(elapsed);
        }
    }

    pub fn admitted_at(&mut self, pack: &str, lease: &str, deadline_ms: i64, now_ms: i64) {
        if self.pack_of(lease).is_none() {
            self.grants_without_arrival = 0;
            let second = now_ms.div_euclid(1000);
            self.arrivals.retain(|&t, _| t <= second && second.saturating_sub(t) < 300);
            *self.arrivals.entry(second).or_default() += 1;
        }
        self.admitted(pack, lease, deadline_ms);
    }

    /// Reports the release that transitions a pack from occupied to lingering.
    pub fn release_at(&mut self, lease: &str, now_ms: i64) -> crate::hosts::PackRelease {
        if let Some(pack) = self.release(lease) {
            self.warmed(&pack, now_ms, None);
            crate::hosts::PackRelease::Linger { released_ms: now_ms }
        } else {
            crate::hosts::PackRelease::NoLinger
        }
    }

    /// Record that `pack` now runs `lease` until `deadline_ms`.
    pub fn admitted(&mut self, pack: &str, lease: &str, deadline_ms: i64) {
        // A pack named elsewhere (restored state, another router) still
        // claims its number, so a later new pack never reuses it.
        if let (n, _) = pack_order(pack)
            && n != u64::MAX
        {
            self.next = self.next.max(n + 1);
        }
        let entry = self.packs.entry(pack.to_owned()).or_default();
        entry.idle_until_ms = None;
        entry.leases.insert(lease.to_owned(), deadline_ms);
    }

    /// `pack` refused a lease. Returns true when the pack runs nothing and
    /// should stop (a new pack whose first match failed to start).
    pub fn refused(&mut self, pack: &str) -> bool {
        let Some(entry) = self.packs.get_mut(pack) else {
            return true;
        };
        if !entry.leases.is_empty() {
            entry.full_at = Some(entry.leases.len());
            return false;
        }
        self.packs.remove(pack);
        true
    }

    /// `lease` ended. Returns its pack when that was the pack's last lease;
    /// the pack is forgotten and the caller stops it.
    pub fn release(&mut self, lease: &str) -> Option<String> {
        let pack = self.pack_of(lease)?.to_owned();
        let entry = self.packs.get_mut(&pack)?;
        entry.leases.remove(lease);
        if entry.full_at.is_some_and(|full| entry.leases.len() < full) {
            entry.full_at = None;
        }
        if entry.leases.is_empty() {
            self.packs.remove(&pack);
            return Some(pack);
        }
        None
    }

    /// Drop leases past their hard deadline (a lost stop). Returns the
    /// packs left empty, which the caller stops.
    pub fn expire(&mut self, now_ms: i64) -> Vec<String> {
        let expired: Vec<String> = self
            .packs
            .values()
            .flat_map(|p| p.leases.iter())
            .filter(|(_, deadline)| **deadline <= now_ms)
            .map(|(lease, _)| lease.clone())
            .collect();
        let mut stopped: Vec<_> = expired.iter().filter_map(|lease| self.release(lease)).collect();
        self.packs.retain(|name, p| {
            if p.idle_until_ms.is_some_and(|until| until <= now_ms) {
                stopped.push(name.clone());
                return false;
            }
            true
        });
        stopped
    }

    /// Forget a pack whose container is gone, with all its leases.
    pub fn forget(&mut self, pack: &str) -> Vec<String> {
        self.packs
            .remove(pack)
            .map(|p| p.leases.into_keys().collect())
            .unwrap_or_default()
    }

    pub fn pack_of(&self, lease: &str) -> Option<&str> {
        self.packs
            .iter()
            .find(|(_, p)| p.leases.contains_key(lease))
            .map(|(name, _)| name.as_str())
    }

    /// Leases on `pack`.
    pub fn leases(&self, pack: &str) -> usize {
        self.packs.get(pack).map_or(0, |p| p.leases.len())
    }

    /// Running packs.
    pub fn packs(&self) -> impl Iterator<Item = &str> {
        self.packs.keys().map(String::as_str)
    }

    /// The latest lease deadline on `pack`, for its inactivity timeout and alarm.
    pub fn deadline(&self, pack: &str) -> Option<i64> {
        self.packs.get(pack)?.leases.values().copied().max()
    }

    /// The earliest lease deadline in the pool, for its expiry alarm.
    pub fn next_deadline(&self) -> Option<i64> {
        self.packs
            .values()
            .flat_map(|p| p.leases.values().copied().chain(p.idle_until_ms))
            .min()
    }

    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }
}

fn pack_order(name: &str) -> (u64, &str) {
    let n = name
        .strip_prefix("pack-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX);
    (n, name)
}

/// A valid pack name from [`Pool::place`].
pub fn valid_pack(name: &str) -> bool {
    name.strip_prefix("pack-")
        .is_some_and(|n| !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit()))
}

// -- Supervisor control wire --------------------------------------------------

/// Start one match on a pack. Carries the lease credential and the signed
/// bundle URL, so it has no Debug and is never stored.
#[derive(Clone, Serialize, Deserialize)]
pub struct AddMatch {
    pub lease: String,
    /// The complete lease, as `H2_HOST_LEASE_JSON`.
    pub lease_json: String,
    pub live: String,
    pub token: String,
    pub data_url: String,
    pub data_sha: String,
    /// Each lease selects its own recording and stats upload mode.
    #[serde(default)]
    pub archive: crate::hosts::HostArchive,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

/// A match the pack accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub slot: u16,
    pub ports: SlotPorts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchStatus {
    pub lease: String,
    pub slot: u16,
    /// False once its `h2 host run` exited or is being stopped.
    pub alive: bool,
    pub load: MatchLoad,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackStatus {
    pub limits: Limits,
    pub matches: Vec<MatchStatus>,
    pub container_mib: Option<u64>,
    pub draining: bool,
}

/// The few HTTP/1.1 bytes the supervisor and native Live exchange over a
/// private loopback or container port. One request per connection, JSON
/// bodies with a Content-Length, no chunking.
pub mod http {
    pub const MAX_HEAD: usize = 16 * 1024;
    pub const MAX_BODY: usize = 64 * 1024;

    #[derive(Debug, PartialEq, Eq)]
    pub struct Request {
        pub method: String,
        pub path: String,
        pub body: Vec<u8>,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum Parse<T> {
        /// Read more bytes.
        Partial,
        Done(T),
        Invalid(&'static str),
    }

    fn split_head(buf: &[u8]) -> Option<(&str, &[u8])> {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&buf[..end]).ok()?;
        Some((head, &buf[end + 4..]))
    }

    fn content_length(head: &str) -> Result<usize, &'static str> {
        let mut length = None;
        for line in head.split("\r\n").skip(1) {
            let Some((name, value)) = line.split_once(':') else {
                return Err("malformed header");
            };
            if name.trim().eq_ignore_ascii_case("transfer-encoding") {
                return Err("chunked bodies are not supported");
            }
            if name.trim().eq_ignore_ascii_case("content-length") {
                if length.is_some() {
                    return Err("duplicate content-length");
                }
                length = Some(value.trim().parse().map_err(|_| "bad content-length")?);
            }
        }
        let length = length.unwrap_or(0);
        if length > MAX_BODY {
            return Err("body too large");
        }
        Ok(length)
    }

    /// Parse a request from everything read so far.
    pub fn parse_request(buf: &[u8]) -> Parse<Request> {
        let Some((head, rest)) = split_head(buf) else {
            return if buf.len() > MAX_HEAD {
                Parse::Invalid("head too large")
            } else {
                Parse::Partial
            };
        };
        if head.len() > MAX_HEAD {
            return Parse::Invalid("head too large");
        }
        // Control callers are native processes or private Worker subrequests.
        // A browser must never drive the local supervisor.
        if head.split("\r\n").skip(1).any(|line| {
            line.split_once(':').is_some_and(|(name, _)| {
                name.trim().eq_ignore_ascii_case("origin")
                    || name.trim().eq_ignore_ascii_case("sec-fetch-site")
            })
        }) {
            return Parse::Invalid("browser requests are forbidden");
        }
        let mut words = head.split("\r\n").next().unwrap_or("").split(' ');
        let (Some(method), Some(path), Some(version), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Parse::Invalid("malformed request line");
        };
        if !version.starts_with("HTTP/1.") || !path.starts_with('/') {
            return Parse::Invalid("malformed request line");
        }
        let length = match content_length(head) {
            Ok(n) => n,
            Err(e) => return Parse::Invalid(e),
        };
        if rest.len() < length {
            return Parse::Partial;
        }
        Parse::Done(Request {
            method: method.to_owned(),
            path: path.to_owned(),
            body: rest[..length].to_vec(),
        })
    }

    /// Parse a response: its status and body.
    pub fn parse_response(buf: &[u8]) -> Parse<(u16, Vec<u8>)> {
        let Some((head, rest)) = split_head(buf) else {
            return if buf.len() > MAX_HEAD {
                Parse::Invalid("head too large")
            } else {
                Parse::Partial
            };
        };
        let status = head
            .split("\r\n")
            .next()
            .and_then(|line| line.split(' ').nth(1))
            .and_then(|code| code.parse().ok());
        let Some(status) = status else {
            return Parse::Invalid("malformed status line");
        };
        let length = match content_length(head) {
            Ok(n) => n,
            Err(e) => return Parse::Invalid(e),
        };
        if rest.len() < length {
            return Parse::Partial;
        }
        Parse::Done((status, rest[..length].to_vec()))
    }

    pub fn request(method: &str, path: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "{method} {path} HTTP/1.1\r\nhost: pack\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    pub fn response(status: u16, body: &[u8]) -> Vec<u8> {
        let reason = match status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            _ => "Error",
        };
        let mut out = format!(
            "HTTP/1.1 {status} {reason}\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }
}

#[cfg(test)]
#[path = "host_pack_tests.rs"]
mod tests;
