//! `world.pools` (docs/extensions/agent/agent-api.md, "world.pools"): how many
//! actors, decals and particles the game has live, read from the headers of
//! their data arrays. Cheap enough to poll every present, which the
//! watermark's `full` level does.

use guest_layout::{GuestMemory, datum::{SIGNATURE, layout}};
use serde_json::{Value, json};

use crate::{Access, Agent};

/// Where the game keeps the decal pool's header pointer.
const DECAL_POOL: u32 = 0x004e_a950;
/// Where the game keeps the particle pool's header pointer.
const PARTICLE_POOL: u32 = 0x0051_ec84;

/// The live count of the data array whose header pointer is at `global`:
/// `None` while there is no array, its signature is wrong, or the count is
/// not within its capacity.
fn live(m: &dyn GuestMemory, global: u32) -> Option<i32> {
    counts(m, global).map(|(live, _)| live)
}

/// [`live`] and the array's capacity.
fn counts(m: &dyn GuestMemory, global: u32) -> Option<(i32, i32)> {
    let header = m.u32(global).ok()?;
    if header == 0 || m.u32(header.checked_add(layout::SIGNATURE)?).ok()? != SIGNATURE {
        return None;
    }
    let live = m.i32(header.checked_add(layout::ACTIVE_COUNT)?).ok()?;
    let capacity = m.i32(header.checked_add(layout::MAXIMUM_COUNT)?).ok()?;
    (0..=capacity).contains(&live).then_some((live, capacity))
}

/// `{actors, decals, particles, capacity: {decals, particles}}`; a pool that cannot be read is `null`.
fn pools(m: &dyn GuestMemory) -> Value {
    json!({
        "actors": crate::ai::actor_count(m).ok(),
        "decals": live(m, DECAL_POOL),
        "particles": live(m, PARTICLE_POOL),
        "capacity": {
            "decals": counts(m, DECAL_POOL).map(|c| c.1),
            "particles": counts(m, PARTICLE_POOL).map(|c| c.1),
        },
    })
}

/// `world.effect_parts`'s answer: the effect parts entered since the map
/// load, per effect definition datum and part group.
fn effect_parts(
    rows: &[(u32, u32, u64)],
    at: impl serde::Serialize,
    name: impl Fn(u32) -> Option<String>,
) -> Value {
    let group = |g: u32| String::from_utf8_lossy(&g.to_be_bytes()).into_owned();
    json!({
        "at": at,
        "parts": rows.iter().map(|&(effect, g, n)| json!({
            "effect": format!("{effect:08x}"), "tag_name": name(effect), "group": group(g), "entered": n,
        })).collect::<Vec<_>>(),
    })
}

/// Registers `world.pools`, `world.effect_parts`, `world.effect_systems` and `object.markers`.
pub fn install(agent: &Agent) {
    agent.add_game_method("world.pools", Access::Read, |_, ctx| {
        let mut counts = ctx.with_guest(|m| Ok(pools(m)))?;
        counts["at"] = json!(ctx.at);
        Ok(counts)
    });
    agent.add_game_method("world.effect_parts", Access::Read, |_, ctx| {
        let rows = sim_bridge::sim_effects_parts::tally();
        Ok(effect_parts(&rows, ctx.at.clone(), sim_bridge::tag_names::path_of))
    });
    agent.add_game_method("world.effect_systems", Access::Read, |_, ctx| {
        let mut v = ctx.with_guest(|m| {
            crate::effect_systems::effect_systems_with(m, &sim_bridge::tag_names::path_of, &engine::sim_anim::markers::seen::rows())
                .map_err(|e| agent_proto::RpcError::new(agent_proto::code::UNAVAILABLE, format!("reading effects at {:#x}", e.addr)))
        })?;
        v["at"] = json!(ctx.at);
        v["marker_lookups"] = crate::effect_systems::lookups(&engine::sim_anim::markers::seen::rows());
        v["location_changes"] = crate::effect_systems::location_changes(&engine::sim_anim::markers::seen::changes());
        Ok(v)
    });
    agent.add_game_method("object.markers", Access::Read, |p, ctx| {
        let bad = |why: &str| agent_proto::RpcError::new(agent_proto::code::INVALID_PARAMS, format!("object.markers: {why}"));
        let object = match p.get("object") {
            Some(Value::String(s)) => u32::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|_| bad("object is a hex handle"))?,
            Some(Value::Number(n)) => n.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| bad("object is a handle"))?,
            _ => return Err(bad("takes {object, name?}")),
        };
        let name = p.get("name").and_then(Value::as_str).map(str::to_owned);
        let mut v = ctx.with_guest(|m| {
            let named = name.as_deref().map(|text| crate::object_markers::Name { text, id: sim_bridge::step_structure::string_id(m, text) });
            crate::object_markers::markers(m, object, named, &sim_bridge::tag_names::path_of)
                .map_err(|e| agent_proto::RpcError::new(agent_proto::code::UNAVAILABLE, format!("reading the object at {:#x}", e.addr)))
        })?;
        v["at"] = json!(ctx.at);
        Ok(v)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn array(m: &mut FakeGuest, global: u32, header: u32, live: u32, capacity: u32) {
        m.put_u32(global, header)
            .put_u32(header + layout::SIGNATURE, SIGNATURE)
            .put_u32(header + layout::ACTIVE_COUNT, live)
            .put_u32(header + layout::MAXIMUM_COUNT, capacity);
    }

    #[test]
    fn a_pool_reads_its_live_count_only_when_valid() {
        let mut m = FakeGuest::new();
        assert_eq!(live(&m, DECAL_POOL), None);
        array(&mut m, DECAL_POOL, 0x10000, 4, 10);
        assert_eq!(live(&m, DECAL_POOL), Some(4));
        m.put_u32(0x10000 + layout::ACTIVE_COUNT, 11);
        assert_eq!(live(&m, DECAL_POOL), None);
        m.put_u32(0x10000 + layout::ACTIVE_COUNT, 3)
            .put_u32(0x10000 + layout::SIGNATURE, 0);
        assert_eq!(live(&m, DECAL_POOL), None);
    }

    #[test]
    fn the_answer_names_each_pool_and_nulls_the_unreadable() {
        let mut m = FakeGuest::new();
        array(&mut m, PARTICLE_POOL, 0x20000, 130, 1024);
        let v = pools(&m);
        assert_eq!(v["particles"], 130);
        assert!(v["decals"].is_null());
        assert_eq!(v["capacity"]["particles"], 1024);
        assert!(v["capacity"]["decals"].is_null());
    }

    #[test]
    fn effect_parts_name_the_group_and_the_effect() {
        let v = effect_parts(&[(0xe100_0007, u32::from_be_bytes(*b"deca"), 3)], 5, |d| (d == 0xe100_0007).then(|| "fx\\hit".into()));
        assert_eq!(v["parts"][0], json!({"effect": "e1000007", "tag_name": "fx\\hit", "group": "deca", "entered": 3}));
    }
}
