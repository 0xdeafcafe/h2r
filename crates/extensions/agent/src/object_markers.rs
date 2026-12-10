//! `object.markers` (docs/extensions/agent/agent-api-world.md): what the
//! marker lookup `0xb8d30` (`engine::sim_native::marker`) reads for an
//! object, and what it would answer for a name.
//!
//! The lookup resolves the object that owns the model (`b8ca0`: a child
//! whose definition inherits hands it to its parent, `body +0x14`; an
//! attached weapon, equipment or garbage object to the object at `body
//! +0x154`), takes the definition's model tag (`def +0x38`), its render
//! model (`+4` of that tag's data), the first group named `name`, and the
//! instances whose region byte is `0xff` or whose permutation byte matches
//! the object's byte for that region (`sim_anim::markers::select`). This
//! reads the same bytes and reports each step and each instance; it writes
//! nothing and calls nothing.

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{OBJECTS, TAG_ENTRIES};
use serde_json::{Value, json};

/// The resolver's depth bound; a longer chain is reported as one.
const CHAIN: usize = 64;
/// Groups and instances listed at most.
const GROUPS: u32 = 128;
const INSTANCES: u32 = 32;
/// A marker instance, `0x24` bytes.
const INSTANCE: u32 = 0x24;
/// A marker group, 12 bytes: name, instance count, instance pointer.
const GROUP: u32 = 12;

fn body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let slots = m.u32(m.u32(OBJECTS.base)?.wrapping_add(0x44))?;
    m.u32(slots.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

fn tag_data(m: &dyn GuestMemory, datum: u32) -> Result<u32, MemFault> {
    m.u32(m.u32(TAG_ENTRIES.base)?.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
}

fn hex(v: u32) -> String {
    format!("{v:08x}")
}

/// `name`'s string ID, when the caller gave one and the map holds it.
pub struct Name<'a> {
    pub text: &'a str,
    /// `None`: the map's strings cannot be read; `Some(None)`: no such string.
    pub id: Option<Option<u32>>,
}

/// The answer for the object `object` (a full handle).
pub fn markers(
    m: &dyn GuestMemory,
    object: u32,
    name: Option<Name<'_>>,
    path: &dyn Fn(u32) -> Option<String>,
) -> Result<Value, MemFault> {
    // `b8ca0`.
    let mut steps = Vec::new();
    let mut at = object;
    let mut owner = None;
    for _ in 0..CHAIN {
        let b = body(m, at)?;
        if b == 0 {
            steps.push(json!({"object": hex(at), "error": "no body"}));
            break;
        }
        let (def, flags4, kind, parent, attached_to) = (m.u32(b)?, m.u32(b.wrapping_add(4))?, m.u8(b.wrapping_add(0xaa))?, m.u32(b.wrapping_add(0x14))?, m.u32(b.wrapping_add(0x154))?);
        let def_data = tag_data(m, def)?;
        let inherits = parent != u32::MAX && (m.u8(def_data.wrapping_add(2))? >> 4) & 1 != 0;
        let attached_flags = m.u8(b.wrapping_add(0x12c))?;
        let attached = attached_flags & 1 != 0 && (attached_flags >> 1) & 1 == 0;
        let via_attachment = flags4 & 1 != 0 && (1u32.wrapping_shl(u32::from(kind)) as u8) & 0x1c != 0 && attached;
        steps.push(json!({
            "object": hex(at), "definition": hex(def), "definition_name": path(def),
            "kind": kind, "body_flags": hex(flags4), "attach_flags": attached_flags,
            "parent": hex(parent), "attached_to": hex(attached_to),
            "next": if inherits { "parent" } else if via_attachment { "attached_to" } else { "self" },
        }));
        if inherits {
            at = parent;
        } else if via_attachment {
            at = attached_to;
        } else {
            owner = Some(at);
            break;
        }
    }
    let mut out = json!({"object": hex(object), "resolution": steps, "owner": owner.map(hex)});
    let Some(owner) = owner else { return Ok(out) };
    let b = body(m, owner)?;
    let def_data = tag_data(m, m.u32(b)?)?;
    let model = m.u32(def_data.wrapping_add(0x38))?;
    out["model"] = json!({"tag": hex(model), "tag_name": path(model)});
    if model == u32::MAX {
        out["note"] = json!("the definition has no model: the lookup answers the object's root frame");
        return Ok(out);
    }
    let model_data = tag_data(m, model)?;
    let render = m.u32(model_data.wrapping_add(4))?;
    let render_data = if render == u32::MAX { 0 } else { tag_data(m, render)? };
    out["render_model"] = json!({"tag": hex(render), "tag_name": path(render)});
    // `0x1d8f50`'s filter window: the 256 bytes around the node array.
    let nodes_at = b.wrapping_add(m.u16(b.wrapping_add(0x11a))? as i16 as u32);
    let mut window = [0u8; 256];
    let readable = nodes_at != 0 && m.read(nodes_at.wrapping_sub(128), &mut window).is_ok();
    out["node_array"] = json!({
        "at": hex(nodes_at),
        "readable": readable,
        // Byte `128 + region` is the object's permutation for `region`.
        "region_bytes": window[128..136].to_vec(),
    });
    if render_data == 0 {
        out["note"] = json!("the model names no render model");
        return Ok(out);
    }
    let (count, array) = (m.u32(render_data.wrapping_add(0x58))?, m.u32(render_data.wrapping_add(0x5c))?);
    let want = name.as_ref().and_then(|n| n.id).flatten();
    if let Some(n) = &name {
        out["name"] = json!({"text": n.text, "id": want.map(hex), "in_string_table": n.id.map(|i| i.is_some())});
    }
    let mut groups = Vec::new();
    for i in 0..count.min(GROUPS) {
        let g = array.wrapping_add(i * GROUP);
        let (id, n, first) = (m.u32(g)?, m.u32(g.wrapping_add(4))?, m.u32(g.wrapping_add(8))?);
        let matches = want == Some(id);
        let mut row = json!({"name_id": hex(id), "instances": n, "matches": matches});
        if matches {
            let mut list = Vec::new();
            for k in 0..n.min(INSTANCES) {
                let e = first.wrapping_add(k * INSTANCE);
                let (region, permutation, node) = (m.u8(e)?, m.u8(e.wrapping_add(1))?, m.u8(e.wrapping_add(2))?);
                let wanted = window[(128 + i32::from(region as i8)) as usize];
                let passes = !readable || region == 0xff || wanted == permutation;
                list.push(json!({
                    "region": region, "permutation": permutation, "node": node,
                    "object_permutation_for_region": (region != 0xff && readable).then_some(wanted),
                    "passes": passes,
                }));
            }
            row["list"] = json!(list);
        }
        groups.push(row);
    }
    out["groups"] = json!(groups);
    out["group_count"] = json!(count);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HEADER: u32 = 0x1_0000;
    const SLOTS: u32 = 0x1_1000;
    const BODY: u32 = 0x1_2000;
    const TAGS: u32 = 0x2_0000;
    const DEF: u32 = 0x2_1000;
    const MODEL: u32 = 0x2_2000;
    const RENDER: u32 = 0x2_3000;
    const GROUPS_AT: u32 = 0x2_4000;
    const INSTANCES_AT: u32 = 0x2_5000;
    const PRIMARY: u32 = 0x0b00_0123;
    const OBJECT: u32 = 0xe28a_0001;

    /// One weapon object (slot 1) whose render model has one group with two
    /// instances: region 0 permutation 0, and region 0xff.
    fn world(permutation_byte: u8, attached: bool) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(OBJECTS.base, HEADER).put_u32(HEADER + 0x44, SLOTS);
        g.put_u32(SLOTS + 12 + 8, BODY).put_u32(SLOTS + 12 * 2 + 8, BODY + 0x1000);
        g.put_u32(TAG_ENTRIES.base, TAGS);
        g.put_u32(TAGS + 8, DEF).put_u32(TAGS + 16 + 8, MODEL).put_u32(TAGS + 32 + 8, RENDER);
        // The body: definition datum 0, no parent, node array at +0x200.
        g.put_u32(BODY, 0).put_u32(BODY + 0x14, u32::MAX).put_u16(BODY + 0x11a, 0x200);
        g.put_u8(BODY + 0xaa, 2);
        if attached {
            g.put_u32(BODY + 4, 1).put_u8(BODY + 0x12c, 1).put_u32(BODY + 0x154, 0xe28a_0002);
            g.put_u32(BODY + 0x1000, 0).put_u32(BODY + 0x1000 + 0x14, u32::MAX).put_u16(BODY + 0x1000 + 0x11a, 0x200);
        }
        g.put_u32(DEF + 0x38, 1);
        // The model tag (datum 1): its render model is datum 2.
        g.put_u32(MODEL + 4, 2);
        g.put_u32(RENDER + 0x58, 1).put_u32(RENDER + 0x5c, GROUPS_AT);
        g.put_u32(GROUPS_AT, PRIMARY).put_u32(GROUPS_AT + 4, 2).put_u32(GROUPS_AT + 8, INSTANCES_AT);
        g.put_u8(INSTANCES_AT, 0).put_u8(INSTANCES_AT + 1, 0).put_u8(INSTANCES_AT + 2, 0);
        g.put_u8(INSTANCES_AT + INSTANCE, 0xff).put_u8(INSTANCES_AT + INSTANCE + 1, 0xff).put_u8(INSTANCES_AT + INSTANCE + 2, 3);
        g.put_u8(BODY + 0x200, permutation_byte);
        g
    }

    fn name() -> Option<Name<'static>> {
        Some(Name { text: "primary trigger", id: Some(Some(PRIMARY)) })
    }

    fn no_path(_: u32) -> Option<String> {
        None
    }

    #[test]
    fn an_instance_passes_when_its_region_is_any_or_the_objects_permutation_matches() {
        let v = markers(&world(0xff, false), OBJECT, name(), &no_path).unwrap();
        let list = &v["groups"][0]["list"];
        assert_eq!(v["owner"], hex(OBJECT));
        assert_eq!(list[0]["passes"], false);
        assert_eq!(list[0]["object_permutation_for_region"], 255);
        assert_eq!(list[1]["passes"], true);
        let v = markers(&world(0, false), OBJECT, name(), &no_path).unwrap();
        assert_eq!(v["groups"][0]["list"][0]["passes"], true);
    }

    #[test]
    fn an_attached_weapon_resolves_to_the_object_it_is_attached_to() {
        let v = markers(&world(0, true), OBJECT, name(), &no_path).unwrap();
        assert_eq!(v["resolution"][0]["next"], "attached_to");
        assert_eq!(v["owner"], "e28a0002");
    }

    #[test]
    fn without_a_name_groups_are_listed_with_no_instances() {
        let v = markers(&world(0, false), OBJECT, None, &no_path).unwrap();
        assert_eq!(v["group_count"], 1);
        assert_eq!(v["groups"][0]["instances"], 2);
        assert!(v["groups"][0].get("list").is_none());
        assert_eq!(v["render_model"]["tag"], "00000002");
    }
}
