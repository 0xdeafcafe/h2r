//! Native open-kit calls, exclusively on the private game tick.
use super::*;
use crate::{
    actor_net::squads::Placement,
    firefight::{
        feature::AgentSource,
        guest::{self, KitLayout},
        runtime::TestPhase,
    },
};
use guest_layout::entry::GuestCall;

fn no_waves() -> Result<(), String> {
    let source = AgentSource::installed()
        .0
        .ok_or("Firefight kit runtime unavailable")?;
    let rt = source.lock();
    if rt.running().is_some() || rt.test_phase() != TestPhase::Off {
        return Err("native Incursion cannot share squad slots with waves".into());
    }
    Ok(())
}

pub(super) fn active(m: &dyn GuestMemory) -> Result<(), String> {
    no_waves()?;
    if !guest::ai_globals(m)
        .map_err(|e| format!("{e:?}"))?
        .is_some_and(|g| g.initialised && g.on)
    {
        return Err("the native AI update is off or uninitialised".into());
    }
    Ok(())
}

fn kit(m: &dyn GuestMemory) -> Result<KitLayout, String> {
    let kit = guest::read_kit(m)
        .map_err(|e| format!("reading the local squad kit: {e:?}"))?
        .ok_or("the Incursion starter has no open squad kit")?;
    if !kit.zones.is_empty() || !kit.bases.is_empty() {
        return Err("Incursion requires an open kit".into());
    }
    Ok(kit)
}

fn class(m: &dyn GuestMemory, k: &KitLayout) -> Result<(u16, u16), String> {
    let root = m
        .u32(guest_layout::points::SCENARIO.base)
        .map_err(|e| format!("{e:?}"))?;
    let rows =
        guest::block(m, root, guest::scenario::CHARACTER_PALETTE).map_err(|e| format!("{e:?}"))?;
    for (_, row) in &k.classes {
        // Only a class that permits explicit team assignment can fill both roles.
        if k.placement_team(*row, 0).ok() != Some(0)
            || k.placement_team(*row, 1).ok() != Some(1)
            || guest::character_ready(m, *row).is_err()
        {
            continue;
        }
        let entry = rows
            .get(usize::from(*row))
            .ok_or("missing class palette entry")?;
        let datum = m.u32(*entry + 4).map_err(|e| format!("{e:?}"))?;
        return Ok((*row, datum as u16));
    }
    Err("open kit has no ready local class permitting both teams".into())
}

pub(in super::super) fn ready(m: &dyn GuestMemory) -> Result<(), String> {
    local_team(m)?;
    no_waves()?;
    if !guest::ai_globals(m)
        .map_err(|e| format!("{e:?}"))?
        .is_some_and(|g| g.initialised)
    {
        return Err("native AI was not initialised at map load".into());
    }
    let k = kit(m)?;
    class(m, &k)?;
    let records = agent::sim::ai::squads(m).map_err(|e| format!("{e:?}"))?;
    for slot in 0..8 {
        let n = guest::squad_index(&k, slot).map_err(|e| e.to_string())?;
        let row = &records.get(usize::from(n)).ok_or("missing native slot")?.0;
        if row.starts == 0
            || row.name != format!("ff_slot_{slot:02}")
            || records.iter().filter(|(r, _)| r.name == row.name).count() != 1
        {
            return Err(format!("invalid or duplicate open-kit slot {slot}"));
        }
    }
    Ok(())
}

// The engine's own team relation, also used by native perception. See
// sim-ai/src/x/game.rs::f1df560. Do not synthesize contact or change relations.
async fn opposed(cx: &Cx, a: u8, b: u8) -> Result<bool, String> {
    let call = GuestCall::new(calls::INCURSION_TEAM_TEST)
        .ecx(a.into())
        .esi(b.into());
    guest::call(cx, call)
        .await
        .map(|r| r.eax as u8 != 0)
        .map_err(|e| e.to_string())
}

impl Job {
    pub(super) async fn place(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        let k = cx.read(|m| {
            self.authorize(m, true)?;
            ready(m)?;
            kit(m)
        })?;
        let (row, character) = cx.read(|m| class(m, &k))?;
        let slots = slots(self.index);
        let away = if self.home == 0 { 1 } else { 0 };
        if opposed(cx, self.home, self.home).await?
            || !opposed(cx, self.home, away).await?
            || !opposed(cx, away, self.home).await?
        {
            return Err("game allegiance did not confirm both native sides".into());
        }
        let starts = [self.intent.start, self.intent.deck];
        for (i, &slot) in slots.iter().enumerate() {
            let team = [self.home, away][i];
            let squad = guest::squad_index(&k, slot).map_err(|e| e.to_string())?;
            let [x, y, z] = starts[i];
            let ground = guest::ground(cx, scratch, [x, y], z + 0.25, z - 0.25)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("no live floor for native slot {slot}"))?;
            if (ground - z).abs() > 0.125 {
                return Err(format!("wrong live floor for native slot {slot}"));
            }
            let point = [x, y, ground];
            let spot = ::firefight::Spot::from_world(
                point,
                Some(0.),
                Some(if i == 0 { 0. } else { std::f32::consts::PI }),
            )
            .map_err(|e| e.to_string())?;
            let p = Placement {
                slot,
                character: row,
                count: 1,
                zone: ::firefight::NO_ZONE,
                team,
                weapon_tier: 0,
                at: Some(spot),
            };
            cx.write(|m| -> Result<(), String> {
                self.authorize(m, true)?;
                no_waves()?;
                if !body(m, None).is_some_and(|p| distance2(p.at, point) > 9.0) {
                    return Err("native start occupied by or too near local player".into());
                }
                if actors(m)?
                    .iter()
                    .any(|a| a.squad == squad || distance2(a.position, point) < 2.25)
                {
                    return Err(format!("native slot {slot} or its start is occupied"));
                }
                guest::switch_ai_on(m).map_err(|e| format!("{e:?}"))?;
                active(m)
            })?;
            let result = guest::place_squad_around(cx, &k, p, spot, scratch).await;
            // Reconcile even when the team call failed after creating a unit.
            let rows = cx.read(actors)?;
            let added: Vec<_> = rows.iter().filter(|a| a.squad == squad).collect();
            for a in &added {
                self.members().push(Member {
                    role: ["crew", "defender"][i],
                    slot,
                    squad,
                    actor: a.datum,
                    unit: a.unit,
                    team,
                    position: a.position,
                    alive: true,
                    class_row: row,
                    character,
                    opposed_to_player: i == 1,
                });
            }
            result.map_err(|e| format!("native slot {slot}: {e}"))?;
            let [a] = added.as_slice() else {
                return Err(format!(
                    "native slot {slot} produced {} actors",
                    added.len()
                ));
            };
            if a.character != character || a.team != team || !(distance2(a.position, point) <= 0.25)
            {
                return Err(format!(
                    "native slot {slot} class, allegiance or placement mismatch"
                ));
            }
        }
        Ok(())
    }

    pub(super) async fn erase(&self, cx: &Cx) -> Result<(), String> {
        let k = cx.read(|m| {
            self.authorize(m, false)?;
            no_waves()?;
            kit(m)
        })?;
        let members = self.members().clone();
        for slot in slots(self.index) {
            let squad = guest::squad_index(&k, slot).map_err(|e| e.to_string())?;
            let owned: Vec<_> = members.iter().filter(|a| a.slot == slot).collect();
            if owned.is_empty() {
                continue;
            }
            if owned.iter().any(|a| a.squad != squad) {
                return Err("native slot mapping changed".into());
            }
            let rows = cx.read(actors)?;
            let current: Vec<_> = rows.iter().filter(|a| a.squad == squad).collect();
            if current.is_empty() {
                continue;
            }
            if current.iter().any(|a| !owned.iter().any(|o| o.owns(a))) {
                return Err(format!("refusing to erase foreign members of slot {slot}"));
            }
            cx.read(|m| self.authorize(m, false))?;
            guest::erase_squad(cx, &k, slot)
                .await
                .map_err(|e| e.to_string())?;
            if cx.read(actors)?.iter().any(|a| a.squad == squad) {
                return Err(format!("native slot {slot} was not retired"));
            }
        }
        Ok(())
    }
}
