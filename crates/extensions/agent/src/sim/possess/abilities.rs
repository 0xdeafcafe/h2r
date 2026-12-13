//! Possession commands use the same entry points as the game's script
//! evaluators. No edits to shared biped tags or the player's profile.
use super::*;
use guest_layout::entry::GuestCall;

pub const CAMO: u32 = 0x0011_a830;
pub const BERSERK: u32 = 0x0027_5b20;
pub const VELOCITY: u32 = 0x0010_b010;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Cloak(bool),
    Berserk(bool),
    Charge,
    DodgeLeft,
    DodgeRight,
    Flee,
    Leap,
    Rise,
    Dive,
}

impl Power {
    pub fn info(self) -> wire::Ability {
        let (id, label) = match self {
            Self::Cloak(true) => ("cloak", "Active camouflage"),
            Self::Cloak(false) => ("uncloak", "Disable camouflage"),
            Self::Berserk(true) => ("berserk", "Berserk"),
            Self::Berserk(false) => ("calm", "End berserk"),
            Self::Charge => ("charge", "Charge forward"),
            Self::DodgeLeft => ("dodge_left", "Dodge left"),
            Self::DodgeRight => ("dodge_right", "Dodge right"),
            Self::Flee => ("flee", "Retreat"),
            Self::Leap => ("leap", "Leap forward"),
            Self::Rise => ("rise", "Ascend"),
            Self::Dive => ("dive", "Dive"),
        };
        wire::Ability {
            id: id.into(),
            label: label.into(),
        }
    }

    // A separate action to leave camouflage is always available.
    pub fn recovery(self) -> u64 {
        match self {
            Self::Cloak(_) => 0,
            Self::Berserk(_) => 0,
            Self::Charge | Self::Leap => 30,
            Self::Rise | Self::Dive => 6,
            _ => 15,
        }
    }

    /// Calling conventions from sim-script's natives/guest_calls.rs
    /// (unit_set_active_camo, ai_berserk and object_set_velocity).
    pub fn call(self, unit: u32, actor: u32) -> GuestCall {
        let motion = |forward: f32, left: f32, up: f32| {
            GuestCall::new(VELOCITY)
                .esi(unit)
                .xmm(6, forward.to_bits().into())
                .args([left.to_bits(), up.to_bits()])
        };
        match self {
            Self::Cloak(on) => GuestCall::new(CAMO)
                .eax(unit)
                .xmm1(0.4_f32.to_bits().into())
                .args([u32::from(on)]),
            // The AI reference encoding used by ai_get_object's inverse
            // in sim-script::natives::ai. Never pass a whole squad here.
            Self::Berserk(on) => GuestCall::new(BERSERK)
                .ecx(0x8000_0000 | (actor & 0xffff))
                .ebx(u32::from(on)),
            Self::Charge => motion(6.0, 0.0, 0.6),
            Self::DodgeLeft => motion(0.0, 4.0, 0.9),
            Self::DodgeRight => motion(0.0, -4.0, 0.9),
            Self::Flee => motion(-3.5, 0.0, 1.0),
            Self::Leap => motion(5.0, 0.0, 4.0),
            Self::Rise => motion(0.0, 0.0, 3.5),
            Self::Dive => motion(2.0, 0.0, -3.5),
        }
    }
}

/// Match complete components of the resolved biped path. A display name,
/// a squad name or a similarly named prop never grants an ability.
pub(super) fn powers(path: &str, cloaked: bool, berserk: bool) -> Vec<Power> {
    use Power::*;
    let path = path.to_ascii_lowercase();
    for part in path.rsplit(['/', '\\']) {
        let key = part.strip_suffix(".bipd").unwrap_or(part);
        match key {
            "elite" | "elite_mp" | "elite_specops" | "arbiter" | "dervish" => {
                return vec![Cloak(!cloaked), DodgeLeft, DodgeRight];
            }
            "brute" | "brute_chieftain" => return vec![Berserk(!berserk), Charge],
            "hunter" => return vec![Charge],
            "jackal" | "jackal_sniper" => return vec![DodgeLeft, DodgeRight],
            "grunt" => return vec![Flee, DodgeLeft, DodgeRight],
            "drone" | "bugger" | "sentinel" | "sentinel_aggressor" | "sentinel_enforcer"
            | "enforcer" | "prophet" | "engineer" => return vec![Rise, Dive],
            "floodcombat_elite" | "floodcombat_human" | "floodcombat" | "flood_infection"
            | "floodinfection" | "flood_combat_elite" | "flood_combat_human" => return vec![Leap],
            _ => {}
        }
    }
    Vec::new()
}

#[derive(Clone, Copy)]
pub(super) struct Body {
    pub unit: u32,
    pub definition: u32,
    pub owner: Option<u32>,
    pub actor: Option<u32>,
    pub cloaked: bool,
    pub berserk: bool,
    pub team: i16,
    pub position: [f32; 3],
    pub on_foot: bool,
}

pub(super) fn body(m: &dyn GuestMemory, unit: u32) -> Result<Body, RpcError> {
    let gone = || RpcError::new(code::GONE, format!("Unit {unit:08x} is no longer alive"));
    let o = sim_state::object(m, sim_state::ObjectId(unit))
        .map_err(fault)?
        .ok_or_else(gone)?;
    if o.flags().map_err(fault)?.deleting || o.vitality().map_err(fault)?.depleted() {
        return Err(gone());
    }
    let u = o
        .as_unit()
        .map_err(fault)?
        .ok_or_else(|| invalid("Expected a biped or vehicle"))?;
    let actor = u.actor().map_err(fault)?.map(|d| d.raw());
    let parent = o.parent().map_err(fault)?;
    let position = if parent.is_some() {
        o.bounding_sphere().map_err(fault)?.center
    } else {
        o.transform().map_err(fault)?.position
    };
    let flags = o.body().as_unit().flags(m).map_err(fault)?;
    Ok(Body {
        unit,
        actor,
        position,
        definition: o.definition().map_err(fault)?.raw(),
        owner: u.player().map_err(fault)?.map(|d| d.raw()),
        team: u.team().map_err(fault)?,
        cloaked: flags & (1 << 3) != 0,
        berserk: flags & (1 << 5) != 0,
        on_foot: parent.is_none() && o.kind().map_err(fault)? == Some(sim_state::ObjectKind::Biped),
    })
}

fn path(sim: &SimHandle, def: u32) -> String {
    sim.probe_tag(&format!("{def:#010x}"), "bipd")
        .ok()
        .and_then(|t| t.name)
        .unwrap_or_default()
}

fn available(body: Body, path: &str) -> Vec<Power> {
    if body.actor.is_none() || !body.on_foot {
        return vec![];
    }
    powers(path, body.cloaked, body.berserk)
}

fn list(body: Body, path: &str) -> Vec<wire::Ability> {
    available(body, path).into_iter().map(Power::info).collect()
}

pub(super) fn targets(
    sim: &SimHandle,
    st: &Shared,
    v: Value,
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let p: ReleaseParams = params(v)?;
    let held = current(st, ctx);
    let index = player_index(p.player.as_deref())?;
    let (origin, candidates) = ctx.with_guest(|m| {
        let origin = body(m, state::unit_handle(m, index)?)?;
        let mut candidates = Vec::new();
        sim_state::visit_ai_units(m, false, |a| {
            if let Ok(b) = body(m, a.unit)
                && b.on_foot
                && b.owner.is_none()
                && b.actor == Some(a.datum)
                && b.unit != origin.unit
                && !held.as_ref().is_some_and(|h| h.own == b.unit)
            {
                candidates.push(b);
            }
        })
        .map_err(fault)?;
        Ok((origin, candidates))
    })?;
    // MapTags enters the guest. Resolve once per definition, after ending
    // the pool read, so neither a nested borrow nor a scan per actor occurs.
    let mut names = std::collections::BTreeMap::new();
    let mut targets = Vec::new();
    for b in candidates {
        let distance = (0..3)
            .map(|i| (origin.position[i] - b.position[i]).powi(2))
            .sum::<f32>()
            .sqrt();
        if !distance.is_finite() {
            continue;
        }
        let path = names
            .entry(b.definition)
            .or_insert_with(|| path(sim, b.definition));
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .filter(|n| !n.is_empty())
            .map(|n| n.replace('_', " "))
            .unwrap_or_else(|| format!("Unit {:08x}", b.unit));
        targets.push(wire::Target {
            unit: hex(b.unit),
            name,
            team: b.team,
            distance,
            abilities: list(b, path),
        });
    }
    targets.sort_by(|a, b| a.distance.total_cmp(&b.distance).then(a.unit.cmp(&b.unit)));
    let abilities = if held
        .as_ref()
        .is_some_and(|h| h.unit == origin.unit && h.actor == origin.actor)
    {
        list(origin, &path(sim, origin.definition))
    } else {
        vec![]
    };
    Ok(json!(wire::Targets {
        targets,
        possessed: held.as_ref().map(possessed),
        abilities
    }))
}

pub(super) fn perform(
    sim: &SimHandle,
    st: &Shared,
    v: Value,
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let p: wire::AbilityParams = params(v)?;
    let check = admission(sim, ctx)?;
    let held = current(st, ctx).ok_or_else(|| refused("Possess an actor first"))?;
    if p.unit.is_some_and(|s| {
        !s.trim_start_matches("0x")
            .eq_ignore_ascii_case(&hex(held.unit))
    }) {
        return Err(refused("The controlled actor changed"));
    }
    let actor = held
        .actor
        .ok_or_else(|| refused("This unit has no actor"))?;
    let b = ctx.with_guest(|m| body(m, held.unit))?;
    let power = available(b, &path(sim, b.definition))
        .into_iter()
        .find(|a| a.info().id == p.id)
        .ok_or_else(|| invalid("That ability is unavailable for this unit"))?;
    if power.recovery() != 0 && ctx.at.ticks < held.ready {
        return Err(refused(format!(
            "Recovering for {} more ticks",
            held.ready - ctx.at.ticks
        )));
    }
    let guard = begin(st)?;
    let unit = held.unit;
    let ticket = calls::queue_edit(
        &queue(sim)?,
        Call::UnitAbility { unit, actor, power },
        Box::new(move |m| {
            check(m)?;
            let now = body(m, unit)?;
            if !owns(m, &held)
                || now.owner != Some(held.player)
                || now.actor != Some(actor)
                || !now.on_foot
                || now.definition != b.definition
                || matches!(power, Power::Cloak(on) if now.cloaked == on)
                || matches!(power, Power::Berserk(on) if now.berserk == on)
            {
                return Err(refused("The controlled actor or its ability changed"));
            }
            let actors = guest_layout::view::Datums::<guest_layout::actor::Actor>::from_global(
                m,
                guest_layout::global::ACTORS.base,
            )
            .map_err(fault)?
            .ok_or_else(|| refused("No actors"))?;
            let a = actors
                .get(m, DatumHandle(actor))
                .map_err(fault)?
                .ok_or_else(|| refused("That actor is gone"))?;
            if a.unit(m).map_err(fault)?.map(|u| u.raw()) != Some(unit) {
                return Err(refused("That actor changed units"));
            }
            Ok(())
        }),
    )?;
    ctx.defer(
        CALL_TICKS,
        Box::new(move |ctx| {
            let out = ticket.outcome()?;
            Some(out.map(|_| {
                if let Some(h) = &mut lock(&guard.0).possessed
                    && h.unit == unit
                {
                    h.ready = ctx.at.ticks.saturating_add(power.recovery());
                }
                json!({"unit":hex(unit), "id":p.id})
            }))
        }),
    );
    Ok(Value::Null)
}
