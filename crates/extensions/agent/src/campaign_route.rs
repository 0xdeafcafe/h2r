//! `campaign.route`: the loaded campaign level's default waypoints, from
//! its scripts (docs/extensions/agent/agent-api-sim.md, "`campaign.route`:
//! the level's waypoints"), and the waypoints `player.bot`'s route names
//! (`{"trigger": ...}`, `{"flag": ...}`) found in the scenario.
//!
//! The route is the trigger volumes the scripts test against the player:
//! the first argument of a `volume_test_object(s)` call whose other
//! arguments name the player (`players`, `player0`..`player3`, or a script
//! whose body does). The order is the scripts': the startup scripts walked
//! depth first in source order, a `wake` or a call of another script
//! walked where it stands (once), then every script not reached, in table
//! order. With `saves`, a volume tested beside a `game_save` call (in the
//! sibling before or after it) joins the route even when it is not tested
//! against the player. Each volume appears once, where it is first met.
//!
//! The reader works on the compiled tables (`hs::Scenario`), which retail
//! Halo 2 levels and converted Halo 1 levels (`h1_campaign::scripts`)
//! share; a volume's name is the token the scripts spell it with, and its
//! value bits are its block index. The boxes are the scenario's trigger
//! volume block (`scnr+0x108`, stride `0x44`: forward `+0xc`, up `+0x18`,
//! origin corner `+0x24`, full extents `+0x30`, parent object `+0x4`; as
//! `game_core::coop_players::volumes` reads it) and the cutscene flags
//! `scnr+0x1e0`, stride `0x38`: name `+0x4`, position `+0x24`.

use std::collections::HashSet;

use agent_proto::campaign::{self as wire, RouteEntry, RouteParams, RouteReply};
use agent_proto::player_bot::{NameOrIndex, Waypoint};
use agent_proto::{RpcError, code};
use guest_layout::{GuestMemory, points};
use hs::{Datum, Expression, Literal, Scenario};
use serde_json::Value as Json;

use crate::{Access, Agent};

/// BSP switch trigger volumes: `(count, address)` at `scnr+0x130`, stride
/// `0xe`: the volume, source BSP and destination BSP (`i16`s).
const BSP_SWITCHES: u32 = 0x130;
const BSP_SWITCH_STRIDE: u32 = 0xe;
/// Trigger volumes: `(count, address)` at `scnr+0x108`, stride `0x44`.
pub const TRIGGER_VOLUMES: u32 = 0x108;
pub const VOLUME_STRIDE: u32 = 0x44;
const VOLUME_PARENT: u32 = 4;
const VOLUME_FORWARD: u32 = 0xc;
const VOLUME_UP: u32 = 0x18;
const VOLUME_ORIGIN: u32 = 0x24;
const VOLUME_SIZE: u32 = 0x30;
/// Cutscene flags: `(count, address)` at `scnr+0x1e0`, stride `0x38`.
pub const CUTSCENE_FLAGS: u32 = 0x1e0;
pub const FLAG_STRIDE: u32 = 0x38;
const FLAG_NAME: u32 = 4;
const FLAG_POSITION: u32 = 0x24;
/// More entries than any level has; a bad count reads no further.
const MAX_ENTRIES: u32 = 1024;
/// The script kind the walk starts from.
pub const STARTUP: u16 = 0;
/// Deepest expression the walk follows.
const MAX_DEPTH: usize = 256;

/// The builtins that name the player in a test's other arguments.
const PLAYER_CALLS: &[&str] = &["players", "player0", "player1", "player2", "player3"];

pub fn install(agent: &Agent) {
    checkpoint::install(agent);
    waits::install(agent);
    agent.add_game_method(wire::ROUTE, Access::Read, |params, ctx| {
        let p: RouteParams = if params.is_null() {
            RouteParams::default()
        } else {
            serde_json::from_value(params)
                .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{}: {e}", wire::ROUTE)))?
        };
        ctx.with_guest(|m| route(m, p.saves.unwrap_or(true)).map_err(unavailable))
    });
}

mod checkpoint;
pub mod waits;
pub(crate) use checkpoint::install_revert;

fn unavailable(message: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, message)
}

// ---- the scripts ----

/// Why a volume is on the route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Tested against the player(s).
    Player,
    /// Tested beside a `game_save` call.
    Save,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::Player => "player",
            Why::Save => "save",
        }
    }
}

/// A volume the scripts wait on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its block index (the atom's value bits).
    pub volume: u16,
    /// Its name as the scripts spell it.
    pub name: String,
    /// The script that tests it first.
    pub script: String,
    pub why: Why,
}

fn is_volume_test(name: &str) -> bool {
    name.starts_with("volume_test_object")
}

fn is_save(name: &str) -> bool {
    name.starts_with("game_save")
}

struct Walk<'a> {
    s: &'a Scenario,
    saves: bool,
    visited: Vec<bool>,
    /// Per script: whether its body names the player (`None`: not yet
    /// known; in progress counts as no).
    names_player: Vec<Option<bool>>,
    seen: HashSet<u16>,
    out: Vec<Found>,
}

impl<'a> Walk<'a> {
    fn script_index(&self, name: &str) -> Option<usize> {
        self.s
            .scripts()
            .iter()
            .position(|sc| sc.name().is_ok_and(|n| n.eq_ignore_ascii_case(name)))
    }

    fn visit(&mut self, index: usize, depth: usize) {
        if self.visited.get(index).copied() != Some(false) || depth > MAX_DEPTH {
            return;
        }
        self.visited[index] = true;
        let s = self.s;
        let script = &s.scripts()[index];
        let name = script.name().unwrap_or_default().to_owned();
        self.walk(script.root(), &name, false, depth + 1);
    }

    /// Walks the expression at `d` in evaluation order. `beside_save`: a
    /// sibling of this expression is a `game_save` call.
    fn walk(&mut self, d: Datum, script: &str, beside_save: bool, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let s = self.s;
        let Ok(e) = s.expression(d) else {
            return;
        };
        match e {
            Expression::Call { name, children, .. } => {
                let kids: Vec<Datum> = children.filter_map(Result::ok).collect();
                if is_volume_test(name) {
                    self.test(&kids, script, beside_save, depth);
                }
                if name.eq_ignore_ascii_case("wake") {
                    for k in &kids {
                        if let Some(i) = self.named_script(*k) {
                            self.visit(i, depth);
                        }
                    }
                }
                let saves: Vec<bool> = kids.iter().map(|k| self.is_save_call(*k)).collect();
                for (i, k) in kids.iter().enumerate() {
                    let near =
                        (i > 0 && saves[i - 1]) || saves.get(i + 1).copied().unwrap_or(false);
                    self.walk(*k, script, beside_save || near, depth + 1);
                }
            }
            Expression::ScriptCall {
                index, children, ..
            } => {
                let kids: Vec<Datum> = children.filter_map(Result::ok).collect();
                for k in kids {
                    self.walk(k, script, beside_save, depth + 1);
                }
                self.visit(index as usize, depth);
            }
            Expression::Atom { .. } | Expression::Global { .. } => {}
        }
    }

    /// A `volume_test_object(s)` call's arguments.
    fn test(&mut self, kids: &[Datum], script: &str, beside_save: bool, depth: usize) {
        let Some((&first, rest)) = kids.split_first() else {
            return;
        };
        let Some((volume, name)) = symbol(self.s, first) else {
            return;
        };
        let why = if rest.iter().any(|k| self.mentions_player(*k, depth)) {
            Why::Player
        } else if self.saves && beside_save {
            Why::Save
        } else {
            return;
        };
        if self.seen.insert(volume) {
            self.out.push(Found {
                volume,
                name,
                script: script.to_owned(),
                why,
            });
        }
    }

    fn is_save_call(&self, d: Datum) -> bool {
        matches!(self.s.expression(d), Ok(Expression::Call { name, .. }) if is_save(name))
    }

    /// The script a `wake` argument names: a symbol spelled as a script.
    fn named_script(&self, d: Datum) -> Option<usize> {
        match self.s.expression(d).ok()? {
            Expression::Atom {
                literal: Literal::Symbol { spelling, .. },
                ..
            } => self.script_index(spelling),
            Expression::Atom {
                literal: Literal::FunctionName(n),
                ..
            } => self.script_index(n),
            _ => None,
        }
    }

    /// Whether the expression at `d` names the player.
    fn mentions_player(&mut self, d: Datum, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let s = self.s;
        let Ok(e) = s.expression(d) else {
            return false;
        };
        match e {
            Expression::Call { name, children, .. } => {
                if PLAYER_CALLS.iter().any(|p| name.eq_ignore_ascii_case(p)) {
                    return true;
                }
                let kids: Vec<Datum> = children.filter_map(Result::ok).collect();
                kids.into_iter().any(|k| self.mentions_player(k, depth + 1))
            }
            Expression::ScriptCall {
                index,
                script,
                children,
                ..
            } => {
                if script
                    .name()
                    .is_ok_and(|n| n.to_ascii_lowercase().starts_with("player"))
                {
                    return true;
                }
                let kids: Vec<Datum> = children.filter_map(Result::ok).collect();
                kids.into_iter().any(|k| self.mentions_player(k, depth + 1))
                    || self.script_names_player(index as usize, depth)
            }
            Expression::Global { name, .. } => {
                let n = name.to_ascii_lowercase();
                n == "player" || n.starts_with("player_") || PLAYER_CALLS.contains(&n.as_str())
            }
            Expression::Atom { .. } => false,
        }
    }

    fn script_names_player(&mut self, index: usize, depth: usize) -> bool {
        match self.names_player.get(index).copied() {
            Some(Some(known)) => known,
            Some(None) => {
                // In progress counts as no, so a recursive script ends.
                self.names_player[index] = Some(false);
                let s = self.s;
                let root = s.scripts()[index].root();
                let yes = self.mentions_player(root, depth + 1);
                self.names_player[index] = Some(yes);
                yes
            }
            None => false,
        }
    }
}

/// A symbol atom's value bits (as a block index) and spelling.
fn symbol(s: &Scenario, d: Datum) -> Option<(u16, String)> {
    match s.expression(d).ok()? {
        Expression::Atom {
            literal: Literal::Symbol { bits, spelling, .. },
            ..
        } => Some((bits as u16, spelling.to_owned())),
        _ => None,
    }
}

/// The volumes the scripts wait on, in script order (see the module docs).
pub fn derive(s: &Scenario, saves: bool) -> Vec<Found> {
    let n = s.scripts().len();
    let mut w = Walk {
        s,
        saves,
        visited: vec![false; n],
        names_player: vec![None; n],
        seen: HashSet::new(),
        out: Vec::new(),
    };
    for i in 0..n {
        if s.scripts()[i].kind() == STARTUP {
            w.visit(i, 0);
        }
    }
    for i in 0..n {
        w.visit(i, 0);
    }
    w.out
}

/// Every volume the scripts name, by the first argument of a `volume_*`
/// call: its block index and spelling.
pub fn volume_names(s: &Scenario) -> Vec<(u16, String)> {
    let mut out: Vec<(u16, String)> = Vec::new();
    for (i, n) in s.nodes().iter().enumerate() {
        if n.atom() || n.salt() == 0 {
            continue;
        }
        let d = Datum((u32::from(n.salt()) << 16) | i as u32);
        let Ok(Expression::Call {
            name, mut children, ..
        }) = s.expression(d)
        else {
            continue;
        };
        if !name.starts_with("volume_") {
            continue;
        }
        if let Some(Ok(first)) = children.next()
            && let Some(v) = symbol(s, first)
            && !out.iter().any(|(i, _)| *i == v.0)
        {
            out.push(v);
        }
    }
    out
}

// ---- the scenario's boxes and flags ----

/// A trigger volume's box: the origin corner, its forward, left and up
/// axes (unit length) and the full size along each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeBox {
    pub origin: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub size: [f32; 3],
}

fn cross([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-6 && len.is_finite()).then(|| v.map(|x| x / len))
}

impl VolumeBox {
    /// The box from the stored frame; `None` when degenerate.
    pub fn new(
        origin: [f32; 3],
        forward: [f32; 3],
        up: [f32; 3],
        size: [f32; 3],
    ) -> Option<VolumeBox> {
        if !size.iter().all(|v| *v > 0.0 && v.is_finite()) || !origin.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let forward = unit(forward)?;
        let left = unit(cross(unit(up)?, forward))?;
        Some(VolumeBox {
            origin,
            axes: [forward, left, cross(forward, left)],
            size,
        })
    }

    pub fn centre(&self) -> [f32; 3] {
        let mut c = self.origin;
        for (axis, len) in self.axes.iter().zip(self.size) {
            for k in 0..3 {
                c[k] += axis[k] * len / 2.0;
            }
        }
        c
    }

    /// The middle of its floor, raised at most half a unit (half its
    /// height when lower): a point to walk to rather than one in the air.
    pub fn floor(&self) -> [f32; 3] {
        let mut c = self.origin;
        let up = self.size[2].min(1.0) / 2.0;
        for (k, v) in c.iter_mut().enumerate() {
            *v += self.axes[0][k] * self.size[0] / 2.0
                + self.axes[1][k] * self.size[1] / 2.0
                + self.axes[2][k] * up;
        }
        c
    }

    pub fn contains(&self, p: [f32; 3]) -> bool {
        let d = [
            p[0] - self.origin[0],
            p[1] - self.origin[1],
            p[2] - self.origin[2],
        ];
        self.axes
            .iter()
            .zip(self.size)
            .all(|(&axis, len)| (0.0..=len).contains(&dot(d, axis)))
    }
}

fn scenario_base(m: &dyn GuestMemory) -> Result<u32, String> {
    match m.u32(points::SCENARIO.base) {
        Ok(0) | Err(_) => Err("no scenario is loaded".into()),
        Ok(s) => Ok(s),
    }
}

fn block(m: &dyn GuestMemory, s: u32, at: u32) -> Result<(u32, u32), String> {
    let n = m
        .i32(s.wrapping_add(at))
        .map_err(|e| format!("scenario block {at:#x} unreadable at {:#010x}", e.addr))?;
    let base = m
        .u32(s.wrapping_add(at + 4))
        .map_err(|e| format!("scenario block {at:#x} unreadable at {:#010x}", e.addr))?;
    Ok(((n.max(0) as u32).min(MAX_ENTRIES), base))
}

/// The scenario's trigger volumes by index: `None` for one parented to
/// an object (its frame is not in world space) or degenerate.
pub fn trigger_volumes(m: &dyn GuestMemory) -> Result<Vec<Option<VolumeBox>>, String> {
    let s = scenario_base(m)?;
    let (n, base) = block(m, s, TRIGGER_VOLUMES)?;
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        let at = base.wrapping_add(i * VOLUME_STRIDE);
        let read = || -> Result<Option<VolumeBox>, guest_layout::MemFault> {
            if (m.u16(at + VOLUME_PARENT)? as i16) >= 0 {
                return Ok(None);
            }
            Ok(VolumeBox::new(
                m.vec3(at + VOLUME_ORIGIN)?,
                m.vec3(at + VOLUME_FORWARD)?,
                m.vec3(at + VOLUME_UP)?,
                m.vec3(at + VOLUME_SIZE)?,
            ))
        };
        out.push(read().map_err(|e| format!("trigger volume {i} unreadable at {:#010x}", e.addr))?);
    }
    Ok(out)
}

/// The scenario's BSP switch trigger volumes (`scnr+0x130`, stride `0xe`):
/// each `(volume, source BSP, destination BSP)`, as `0x14e61c` and the BSP
/// switch (`0x11c1b0`) read them.
pub fn bsp_switches(m: &dyn GuestMemory) -> Result<Vec<(u16, i16, i16)>, String> {
    let scenario = scenario_base(m)?;
    let (count, base) = block(m, scenario, BSP_SWITCHES)?;
    (0..count)
        .map(|i| {
            let at = base.wrapping_add(i * BSP_SWITCH_STRIDE);
            let read = || -> Result<_, guest_layout::MemFault> {
                Ok((m.u16(at)?, m.u16(at.wrapping_add(2))? as i16, m.u16(at.wrapping_add(4))? as i16))
            };
            read().map_err(|e| format!("BSP switch {i} unreadable at {:#010x}", e.addr))
        })
        .collect()
}

/// The scenario's cutscene flags: name and position.
pub fn cutscene_flags(m: &dyn GuestMemory) -> Result<Vec<(String, [f32; 3])>, String> {
    let s = scenario_base(m)?;
    let (n, base) = block(m, s, CUTSCENE_FLAGS)?;
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        let at = base.wrapping_add(i * FLAG_STRIDE);
        let read = || -> Result<(String, [f32; 3]), guest_layout::MemFault> {
            let raw = m.bytes(at + FLAG_NAME, 32)?;
            let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            Ok((
                String::from_utf8_lossy(&raw[..end]).into_owned(),
                m.vec3(at + FLAG_POSITION)?,
            ))
        };
        out.push(read().map_err(|e| format!("cutscene flag {i} unreadable at {:#010x}", e.addr))?);
    }
    Ok(out)
}

/// The loaded scenario's script tables.
pub fn scripts(m: &dyn GuestMemory) -> Result<Scenario, String> {
    let base = scenario_base(m)?;
    let read = |at: u32, len: usize| -> hs::Result<Vec<u8>> {
        let mut bytes = vec![0; len];
        m.read(at, &mut bytes)
            .map_err(|e| hs::Error::Invalid(format!("unreadable at {:#010x}", e.addr)))?;
        Ok(bytes)
    };
    Scenario::read_memory(base, &read)
        .map_err(|e| format!("the loaded map's scripts do not read: {e}"))
}

/// `campaign.route`'s reply from the running game.
pub fn route(m: &dyn GuestMemory, saves: bool) -> Result<Json, String> {
    let s = scripts(m)?;
    let boxes = trigger_volumes(m)?;
    let mut reply = route_reply(&s, &boxes, saves);
    reply.switches = automatic_switches(m, &boxes)?;
    Ok(serde_json::to_value(reply).expect("campaign.route serialises"))
}

// Automatic changes can use multiple boxes with the same name. Preserve
// the indices from the scenario instead of looking them up by script token.
fn automatic_switches(
    m: &dyn GuestMemory,
    boxes: &[Option<VolumeBox>],
) -> Result<Vec<wire::RouteSwitch>, String> {
    use map::scenario_layout::cluster_switch;
    let scenario = scenario_base(m)?;
    let switches = bsp_switches(m)?;
    let (_, volumes) = block(m, scenario, TRIGGER_VOLUMES)?;
    let mut out = Vec::with_capacity(switches.len());
    for (i, (volume, from, to)) in switches.into_iter().enumerate() {
        let read = || -> Result<_, guest_layout::MemFault> {
            let mut centre = boxes.get(usize::from(volume)).copied().flatten().map(|b| b.centre());
            let mut clusters = None;
            if usize::from(volume) < boxes.len() {
                let address = volumes.wrapping_add(u32::from(volume) * VOLUME_STRIDE);
                let record = m.bytes(address, cluster_switch::SIZE)?;
                if let Some(range) = cluster_switch::range(&record) {
                    clusters = Some([range.start, range.end]);
                    if !cluster_switch::is_transfer(&record) {
                        centre = None;
                    }
                }
            }
            Ok(wire::RouteSwitch {
                volume,
                from,
                to,
                centre,
                clusters,
            })
        };
        out.push(read().map_err(|e| format!("BSP switch {i}'s volume unreadable at {:#010x}", e.addr))?);
    }
    Ok(out)
}

/// The reply for scripts `s` over the volume boxes `boxes`.
pub fn route_reply(s: &Scenario, boxes: &[Option<VolumeBox>], saves: bool) -> RouteReply {
    let mut reply = RouteReply {
        volumes: boxes.len() as u32,
        scripts: s.scripts().len() as u32,
        ..RouteReply::default()
    };
    for f in derive(s, saves) {
        match boxes.get(f.volume as usize).copied().flatten() {
            Some(b) => reply.route.push(RouteEntry {
                trigger: f.name,
                index: f.volume,
                centre: b.centre(),
                corner: b.origin,
                axes: b.axes,
                size: b.size,
                script: f.script,
                why: f.why.name().into(),
            }),
            None => reply.left_out.push(f.name),
        }
    }
    reply
}

// ---- player.bot's waypoints ----

/// A waypoint found in the scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// What it is: `point`, `trigger <name>`, `flag <name>`.
    pub label: String,
    pub at: [f32; 3],
    /// A trigger volume's box: inside it counts as reached.
    pub volume: Option<VolumeBox>,
}

/// The scenario parts waypoints are found in.
pub struct Places<'a> {
    pub boxes: &'a [Option<VolumeBox>],
    /// Volume names the scripts spell ([`volume_names`]).
    pub names: &'a [(u16, String)],
    pub flags: &'a [(String, [f32; 3])],
}

/// `ways` found among `p`.
pub fn resolve_in(p: &Places<'_>, ways: &[Waypoint]) -> Result<Vec<Resolved>, String> {
    ways.iter()
        .enumerate()
        .map(|(i, w)| {
            Ok(match w {
                Waypoint::Point(at) => {
                    if !at.iter().all(|v| v.is_finite()) {
                        return Err(format!("waypoint {i}: the point is not finite"));
                    }
                    Resolved {
                        label: "point".into(),
                        at: *at,
                        volume: None,
                    }
                }
                Waypoint::Trigger(t) => {
                    let (index, name) = match &t.trigger {
                        NameOrIndex::Index(n) => (
                            *n,
                            p.names
                                .iter()
                                .find(|(vi, _)| vi == n)
                                .map_or_else(|| format!("#{n}"), |(_, s)| s.clone()),
                        ),
                        NameOrIndex::Name(s) => {
                            let found = p.names.iter().find(|(_, n)| n.eq_ignore_ascii_case(s));
                            let Some((vi, vn)) = found else {
                                return Err(format!(
                                    "waypoint {i}: no trigger volume {s:?} among the {} the scripts name \
                                     (give its index: {{\"trigger\": N}})",
                                    p.names.len()
                                ));
                            };
                            (*vi, vn.clone())
                        }
                    };
                    let b = match p.boxes.get(index as usize) {
                        None => {
                            return Err(format!(
                                "waypoint {i}: trigger volume {index} is past the {} in the scenario",
                                p.boxes.len()
                            ));
                        }
                        Some(None) => {
                            return Err(format!(
                                "waypoint {i}: trigger volume {name} has no box in world space \
                                 (parented to an object, or degenerate)"
                            ));
                        }
                        Some(Some(b)) => *b,
                    };
                    Resolved {
                        label: format!("trigger {name}"),
                        at: b.centre(),
                        volume: Some(b),
                    }
                }
                Waypoint::Flag(f) => {
                    let Some((name, at)) = p.flags.iter().find(|(n, _)| n.eq_ignore_ascii_case(&f.flag)) else {
                        return Err(format!(
                            "waypoint {i}: no cutscene flag {:?} among the scenario's {}",
                            f.flag,
                            p.flags.len()
                        ));
                    };
                    Resolved {
                        label: format!("flag {name}"),
                        at: *at,
                        volume: None,
                    }
                }
            })
        })
        .collect()
}

/// `ways` found in the running game's scenario. Points need nothing read.
pub fn resolve(m: &dyn GuestMemory, ways: &[Waypoint]) -> Result<Vec<Resolved>, String> {
    let needs_volumes = ways.iter().any(|w| matches!(w, Waypoint::Trigger(_)));
    let needs_names = ways
        .iter()
        .any(|w| matches!(w, Waypoint::Trigger(t) if matches!(t.trigger, NameOrIndex::Name(_))));
    let needs_flags = ways.iter().any(|w| matches!(w, Waypoint::Flag(_)));
    let boxes = if needs_volumes {
        trigger_volumes(m)?
    } else {
        Vec::new()
    };
    let names = if needs_names {
        volume_names(&scripts(m)?)
    } else {
        Vec::new()
    };
    let flags = if needs_flags {
        cutscene_flags(m)?
    } else {
        Vec::new()
    };
    resolve_in(
        &Places {
            boxes: &boxes,
            names: &names,
            flags: &flags,
        },
        ways,
    )
}

#[cfg(test)]
mod tests;
