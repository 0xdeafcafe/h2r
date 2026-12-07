//! What one typed edit needs to show in a running game: its field found in
//! the tag definitions (`tags::defs`) by the game's path syntax, when the
//! game reads it (`applies=`, [`Effect`]) and the rung that takes it there
//! (docs/apps/studio/agent-api/agent-api-live.md, "Rungs").

use map::FourCC;
use tags::defs::{Defs, FieldDef, Kind, StructDef};

use crate::play::tag_sync::Effect;

/// Rung 0: the game reads the field where it lies; the write shows by itself.
pub const IN_PLACE: u8 = 0;
/// Rung 1: a host copy of the tag is decoded again from the write's
/// `TagWrite` notice (docs/apps/studio/realtime-edits.md, "Tag-write notices").
pub const REDECODE: u8 = 1;
/// Rung 2: the objects made from the tag are made again
/// (`world.object.respawn {definition}`).
pub const RESPAWN: u8 = 2;
/// Rung 5: the map loads again, from a build that holds the edit.
pub const RELOAD: u8 = 5;

/// The object groups: `world.object.respawn {definition}` takes their tags.
const OBJECT_GROUPS: [&[u8; 4]; 13] = [
    b"bipd", b"vehi", b"weap", b"eqip", b"garb", b"proj", b"scen", b"mach", b"ctrl", b"lifi", b"ssce", b"bloc",
    b"crea",
];

/// The groups a host copy decodes again from a `TagWrite`: the native
/// programs (`shad`, `stem`, `spas`, `vrtx`; `render_bridge::native_edits`),
/// models and images, the animation clip store (`jmad`), the HUD kit
/// (`nhdt`), aim assist (`matg`, `weap`) and the simulation's tag store
/// (`sim_tags::generated::SIM_GROUPS`).
const HOST_COPY_GROUPS: [&[u8; 4]; 14] = [
    b"shad", b"stem", b"spas", b"vrtx", b"mode", b"bitm", b"jmad", b"nhdt", b"matg", b"bipd", b"eqip", b"proj",
    b"vehi", b"weap",
];

/// The loaded structure BSP and its lightmap: the write lands in guest
/// memory and the native world's copy of the level rebuilds from its
/// `TagWrite` notice (docs/apps/studio/realtime-edits.md, "The native
/// refresh").
const STRUCTURE_GROUPS: [&[u8; 4]; 2] = [b"sbsp", b"ltmp"];
/// Collision and physics models: read in place by collision queries and
/// copied into an object's physics when it is made, so a field with no
/// recorded timing shows on the next creation.
const CREATION_GROUPS: [&[u8; 4]; 2] = [b"coll", b"phmo"];

/// Whether `world.object.respawn {definition}` remakes objects of `group`.
pub fn respawns(group: FourCC) -> bool {
    OBJECT_GROUPS.contains(&&group.0)
}

/// One edit's plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub effect: Effect,
    /// The rung the edit needs to show.
    pub rung: u8,
    pub why: String,
    /// The path as an edit file names it (each embedded struct named);
    /// `None` for a raw path (`+0x10:f32`), which no edit line takes.
    pub file_path: Option<String>,
    /// Why the edit is refused whatever the refresh.
    pub refused: Option<String>,
}

/// Plans an edit of `path` in a tag of `group`.
pub fn plan(group: FourCC, path: &str) -> Planned {
    let refused = |why: String| Planned {
        effect: Effect::NotKnown,
        rung: RELOAD,
        why: why.clone(),
        file_path: None,
        refused: Some(why),
    };
    let Some(def) = Defs::builtin().group(group) else {
        return Planned {
            effect: Effect::NotKnown,
            rung: RELOAD,
            why: format!(
                "{} has no definition: when the game reads the field is not known",
                tags::defs::fourcc_text(group)
            ),
            file_path: None,
            refused: None,
        };
    };
    let found = match resolve(def, path) {
        Ok(f) => f,
        Err(why) => return refused(why),
    };
    let Some(field) = found.field else {
        return Planned {
            effect: Effect::NotKnown,
            rung: RELOAD,
            why: "a raw field: when the game reads it is not known".into(),
            file_path: None,
            refused: None,
        };
    };
    match &field.kind {
        Kind::Raw | Kind::RawSize { .. } | Kind::Bsp => {
            return refused(format!(
                "{} is resource storage: resource edits are not live here (Studio's geometry and texture tools send them as raw edits)",
                field.name
            ));
        }
        Kind::Block(_) | Kind::Data { .. } => {
            return refused(format!(
                "{} is a block or data reference: its layout is not a value (name a field of an element)",
                field.name
            ));
        }
        Kind::Struct(_) => return refused(format!("{} is a struct: name one of its fields", field.name)),
        _ => {}
    }
    let mut planned = Planned {
        effect: Effect::NotKnown,
        rung: RELOAD,
        why: String::new(),
        file_path: found.file_path,
        refused: None,
    };
    if STRUCTURE_GROUPS.contains(&&group.0) {
        planned.effect = Effect::Now;
        planned.rung = REDECODE;
        planned.why = "written to the loaded BSP; the game's native copy of the level rebuilds from the write".into();
        return planned;
    }
    planned.effect = match Effect::of_applies(found.applies) {
        Effect::NotKnown if CREATION_GROUPS.contains(&&group.0) => Effect::NextSpawn,
        e => e,
    };
    let copied = HOST_COPY_GROUPS.contains(&&group.0);
    (planned.rung, planned.why) = match planned.effect {
        Effect::Now | Effect::NextUse if copied => (
            REDECODE,
            format!(
                "{}; the game's copy of the {} tag is decoded again from the write",
                if planned.effect == Effect::Now { "read on the next frame" } else { "read on the next use" },
                tags::defs::fourcc_text(group)
            ),
        ),
        Effect::Now => (IN_PLACE, "read on the next frame".into()),
        Effect::NextUse => (IN_PLACE, "read on the next use".into()),
        Effect::NextSpawn if respawns(group) => {
            (RESPAWN, "read when the object is made: its objects are made again".into())
        }
        Effect::NextSpawn => (
            RESPAWN,
            "read when an object using this tag is made: respawn names object tags, so it shows on their next creation".into(),
        ),
        Effect::Reload | Effect::NotKnown => {
            (RELOAD, "no definition says when the game reads this field: a reload makes sure".into())
        }
    };
    planned
}

/// Where a path ends in the definitions.
struct Found<'d> {
    /// `None` for a raw path.
    field: Option<&'d FieldDef>,
    /// The field's `applies=`, else the nearest declared above it.
    applies: Option<&'static str>,
    file_path: Option<String>,
}

/// Follows `path` in the game's syntax (docs/extensions/agent/agent-api-edit.md;
/// `hot_tags::path`): `name`, `name[i]` (a block element or a component),
/// embedded structs looked through, and raw segments (`+0x10:f32`), which
/// end the walk with no field. `applies=` is inherited as
/// `tags::registry` does: the field's own, else its struct's or block's
/// header, else the line that embeds it, outward.
fn resolve<'d>(root: &'d StructDef, path: &str) -> Result<Found<'d>, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("the path names the tag's root element: name a field".into());
    }
    let segments: Vec<&str> = path.split('.').collect();
    let mut cur = root;
    let mut here = root.applies;
    let mut named: Vec<String> = Vec::new();
    for (i, &seg) in segments.iter().enumerate() {
        if seg.starts_with('+') {
            return Ok(Found { field: None, applies: None, file_path: None });
        }
        let name = seg.split('[').next().unwrap_or(seg);
        let (through, field) = find(cur, name).ok_or_else(|| {
            format!(
                "{}: no field {name:?} in {path:?} (fields: {})",
                cur.name,
                cur.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")
            )
        })?;
        for s in through {
            named.push(s.name.clone());
            here = s.applies.or(here);
            if let Kind::Struct(sub) = &s.kind {
                here = sub.applies.or(here);
            }
        }
        named.push(seg.to_owned());
        if i + 1 == segments.len() {
            return Ok(Found {
                field: Some(field),
                applies: field.applies.or(here),
                file_path: Some(named.join(".")),
            });
        }
        match &field.kind {
            Kind::Block(child) | Kind::Struct(child) => {
                here = child.applies.or(field.applies.or(here));
                cur = child;
            }
            _ => return Err(format!("{name} in {path:?} is not a block or struct: nothing follows it")),
        }
    }
    Err("an empty path".into())
}

/// The field `name` of `s`, or of a struct embedded in it (looked through,
/// as the game's paths do): the embedded struct fields passed through,
/// outermost first, and the field.
fn find<'d>(s: &'d StructDef, name: &str) -> Option<(Vec<&'d FieldDef>, &'d FieldDef)> {
    if let Some(f) = s.field(name) {
        return Some((Vec::new(), f));
    }
    s.fields.iter().find_map(|f| match &f.kind {
        Kind::Struct(inner) => find(inner, name).map(|(mut through, g)| {
            through.insert(0, f);
            (through, g)
        }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(s: &[u8; 4]) -> FourCC {
        FourCC(*s)
    }

    #[test]
    fn a_frame_field_is_in_place_and_a_decoded_groups_is_redecoded() {
        let p = plan(g(b"ligh"), "duration");
        assert_eq!((p.effect, p.rung, p.refused), (Effect::Now, IN_PLACE, None));
        assert_eq!(p.file_path.as_deref(), Some("duration"));
        let p = plan(g(b"proj"), "velocity_change_distance[1]");
        assert_eq!((p.effect, p.rung), (Effect::Now, REDECODE), "{p:?}");
    }

    #[test]
    fn a_creation_field_through_an_embedded_struct_respawns_and_names_the_struct() {
        let p = plan(g(b"scen"), "default_variant");
        assert_eq!((p.effect, p.rung), (Effect::NextSpawn, RESPAWN), "{p:?}");
        assert_eq!(p.file_path.as_deref(), Some("object.default_variant"));
        assert!(respawns(g(b"scen")) && !respawns(g(b"hlmt")));
    }

    #[test]
    fn unknown_timing_raw_paths_layouts_resources_and_structure_groups() {
        let p = plan(g(b"scen"), "bounding_radius");
        assert_eq!((p.effect, p.rung, p.refused), (Effect::NotKnown, RELOAD, None));
        let p = plan(g(b"scen"), "+0x10:f32");
        assert_eq!((p.effect, p.file_path), (Effect::NotKnown, None));
        assert!(plan(g(b"scen"), "functions").refused.is_some());
        assert!(plan(g(b"scen"), "no_such_field").refused.unwrap().contains("no field"));
        assert!(plan(g(b"ligh"), "duration.x").refused.is_some());
        let sbsp = Defs::builtin().group(g(b"sbsp")).unwrap();
        let leaf = sbsp
            .fields
            .iter()
            .find(|f| matches!(f.kind, Kind::Float { .. } | Kind::Int { .. }))
            .expect("sbsp has a plain field");
        let p = plan(g(b"sbsp"), &leaf.name);
        assert_eq!((p.effect, p.rung), (Effect::Now, REDECODE), "{p:?}");
        let p = plan(g(b"coll"), "regions[0].permutations[0].bsps[0].planes[0].distance");
        assert_eq!((p.effect, p.rung), (Effect::NextSpawn, RESPAWN), "{p:?}");
        let raw = Defs::builtin()
            .groups
            .iter()
            .find_map(|(group, d)| d.fields.iter().find(|f| matches!(f.kind, Kind::Raw)).map(|f| (*group, f.name.clone())));
        if let Some((group, name)) = raw {
            assert!(plan(group, &name).refused.unwrap().contains("resource"));
        }
    }
}
