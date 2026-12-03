//! `sim.ai.squads` and `sim.ai.place`: the loaded scenario's AI squads, and
//! actors of one placed around a point through the game's own squad
//! placement, for stress tests (docs/extensions/agent/agent-api-sim.md,
//! "AI squads").
//!
//! A placement is a call at the next tick ([`super::calls::Call::AiPlace`]):
//! for each point, the squad's starting location `i % starts` is moved to
//! it (world frame), and `AI_SQUAD_PLACE` places one actor there, forced
//! past the location's availability check. The starting locations are put
//! back afterwards, so the level's own `ai_place` of the squad is as
//! before. The squad keeps its character, zone and vehicle; `team` then
//! goes through `AI_SET_TEAM`.

use agent_proto::sim::{AI_PLACE_MAX, AI_PLACE_SPREAD, AiPlaceParams, AiSquad, SquadRef};
use agent_proto::{RpcError, code};
use guest_layout::{GuestMemory, MemFault};
use serde_json::{Value, json};

use super::calls::{self, Call};
use super::{CALL_TICKS, R, Sim, invalid, params, unavailable};
use crate::exec::GameCtx;

/// The scenario's AI blocks, as `firefight::guest::scenario` reads them
/// (`game` crate; the engine's readers are named there).
pub mod scenario {
    /// Squads: `0x201539` indexes `+0x164` by `0x74`.
    pub const SQUADS: (u32, u32) = (0x160, 0x74);
    /// Character palette, a `char` reference each (`+0x17c + 8i + 4`).
    pub const CHARACTER_PALETTE: (u32, u32) = (0x178, 0x8);
    /// Squad name: 32 characters at `+0`.
    pub const NAME_LEN: usize = 32;
    /// Squad: team, `u16`.
    pub const SQUAD_TEAM: u32 = 0x24;
    /// Squad: character palette index, `i16`.
    pub const SQUAD_CHARACTER: u32 = 0x36;
    /// Squad: starting locations (`0x2016c7`).
    pub const SQUAD_STARTS: (u32, u32) = (0x48, 0x64);
    /// Starting location: position, then the reference frame `i16`.
    pub const START_POSITION: u32 = 0x04;
    pub const START_REFERENCE_FRAME: u32 = 0x10;
}

/// A block's elements' addresses.
pub fn block(m: &dyn GuestMemory, owner: u32, (field, size): (u32, u32)) -> Result<Vec<u32>, MemFault> {
    let count = m.u32(owner + field)?;
    let at = m.u32(owner + field + 4)?;
    if at == 0 {
        return Ok(Vec::new());
    }
    Ok((0..count.min(0x7fff)).map(|i| at.wrapping_add(i.wrapping_mul(size))).collect())
}

fn name(m: &dyn GuestMemory, at: u32) -> Result<String, MemFault> {
    let bytes = m.bytes(at, scenario::NAME_LEN)?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

fn scenario_of(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let scnr = m.u32(guest_layout::points::SCENARIO.base)?;
    Ok((scnr != 0 && scnr != u32::MAX).then_some(scnr))
}

/// Each squad's live actors, by squad index.
pub fn actors_by_squad(m: &dyn GuestMemory) -> std::collections::BTreeMap<u16, u32> {
    let mut by = std::collections::BTreeMap::new();
    let _ = sim_state::visit_ai_units(m, false, |a| *by.entry(a.squad).or_insert(0) += 1);
    by
}

/// The scenario's squads, with each one's palette row's `char` datum.
pub fn squads(m: &dyn GuestMemory) -> Result<Vec<(AiSquad, Option<u32>)>, MemFault> {
    let Some(scnr) = scenario_of(m)? else {
        return Ok(Vec::new());
    };
    let palette = block(m, scnr, scenario::CHARACTER_PALETTE)?;
    let actors = actors_by_squad(m);
    let mut out = Vec::new();
    for (i, at) in block(m, scnr, scenario::SQUADS)?.into_iter().enumerate() {
        let index = i as u16;
        let character = m.u16(at + scenario::SQUAD_CHARACTER)? as i16;
        let datum = usize::try_from(character)
            .ok()
            .and_then(|r| palette.get(r))
            .map(|&e| m.u32(e + 4))
            .transpose()?
            .filter(|&d| d != u32::MAX);
        out.push((
            AiSquad {
                index,
                name: name(m, at)?,
                team: m.u16(at + scenario::SQUAD_TEAM)?,
                character,
                character_tag: datum.map(|d| format!("{d:#010x}")),
                character_name: None,
                starts: block(m, at, scenario::SQUAD_STARTS)?.len() as u16,
                actors: actors.get(&index).copied().unwrap_or(0),
            },
            datum,
        ));
    }
    Ok(out)
}

/// `n` points over a disc of radius `spread` about `pos`, evenly (a
/// sunflower spiral: point `i` at radius `spread * sqrt((i + 0.5) / n)`,
/// turned by the golden angle), all at `pos`'s height.
pub fn spread_points(pos: [f64; 3], spread: f64, n: u16) -> Vec<[f32; 3]> {
    const GOLDEN: f64 = 2.399_963_229_728_653;
    (0..n)
        .map(|i| {
            let r = spread * ((f64::from(i) + 0.5) / f64::from(n)).sqrt();
            let a = GOLDEN * f64::from(i);
            [(pos[0] + r * a.cos()) as f32, (pos[1] + r * a.sin()) as f32, pos[2] as f32]
        })
        .collect()
}

impl Sim {
    /// `sim.ai.squads`: every squad of the loaded scenario.
    pub(super) fn ai_squads(&mut self, _v: Value, ctx: &mut GameCtx<'_>) -> R {
        let rows = ctx.with_guest(|m| squads(m).map_err(|e| unavailable(format!("reading the squads faulted at {:#x}", e.addr))))?;
        let mut out = Vec::with_capacity(rows.len());
        for (mut row, datum) in rows {
            if let Some(d) = datum
                && let Ok(t) = self.find_tag(&format!("{d:#x}"), &["char"])
            {
                row.character_name = t.name;
            }
            out.push(row);
        }
        Ok(json!({ "squads": out }))
    }

    /// `sim.ai.place` ([`AiPlaceParams`]).
    pub(super) fn ai_place(&mut self, v: Value, ctx: &mut GameCtx<'_>) -> R {
        let p: AiPlaceParams = params(v)?;
        if p.count == 0 || p.count > AI_PLACE_MAX {
            return Err(invalid(format!("count: 1 to {AI_PLACE_MAX}")));
        }
        if !p.pos.iter().all(|v| v.is_finite() && v.abs() < 1e6) {
            return Err(invalid("pos: three finite world coordinates"));
        }
        let spread = p.spread.unwrap_or(AI_PLACE_SPREAD);
        if !(spread.is_finite() && (0.0..1e4).contains(&spread)) {
            return Err(invalid("spread: world units, 0 or more"));
        }
        let session = self.host_write(ctx)?;
        let q = self.calls()?;
        let rows = ctx.with_guest(|m| squads(m).map_err(|e| unavailable(format!("reading the squads faulted at {:#x}", e.addr))))?;
        let row = match &p.squad {
            SquadRef::Index(i) => rows.iter().find(|(r, _)| r.index == *i),
            SquadRef::Name(n) => rows.iter().find(|(r, _)| r.name == *n),
        }
        .map(|(r, _)| r.clone())
        .ok_or_else(|| {
            RpcError::new(code::GONE, format!("no squad {:?} in the loaded scenario (sim.ai.squads lists them)", p.squad))
        })?;
        if row.starts == 0 {
            return Err(invalid(format!("squad {} has no starting location to place at", row.name)));
        }
        let points = spread_points(p.pos, spread, p.count);
        let ticket = calls::submit(&q, Call::AiPlace { squad: row.index, points, team: p.team }).map_err(unavailable)?;
        ctx.defer(
            CALL_TICKS,
            Box::new(move |_: &mut GameCtx<'_>| {
                let out = ticket.outcome()?;
                Some(out.map(|mut made| {
                    made["name"] = json!(row.name);
                    made["session"] = serde_json::to_value(&session).unwrap_or(Value::Null);
                    made
                }))
            }),
        );
        Ok(Value::Null)
    }
}
