//! Display names for tags, list elements and placements. Paths and datums
//! remain the identifiers used for navigation and for serialised edits.
use map::{FourCC, TagId};
use scenario_edit::{BlockKind, Scenario};
use tags::registry::{Field, Kind, Layout, Registry, Title};

use super::{TagDoc, le};

/// A map with stripped names uses `#<index>`. Some imports use a decimal
/// index or hex datum instead. Never treat those as authored names.
fn readable(text: &str) -> Option<&str> {
    let text = text.trim();
    let digits = text.trim_start_matches('#');
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    (!text.is_empty()
        && !text.chars().any(char::is_control)
        && !digits.bytes().all(|b| b.is_ascii_digit())
        && !hex.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())))
    .then_some(text)
}

/// A block's API name: `netgame_flags`.
pub fn block_name(kind: BlockKind) -> String {
    let mut out = String::new();
    for (i, c) in format!("{kind:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The tag the `bytes` of a field of `kind` name, when it is one that names
/// a tag.
pub(crate) fn reference_target(kind: &Kind, bytes: &[u8]) -> Option<TagId> {
    let datum = match kind {
        Kind::TagRef { .. } => bytes.get(4..8)?,
        Kind::Datum { .. } => bytes.get(..4)?,
        _ => return None,
    };
    Some(TagId(u32::from_le_bytes(datum.try_into().ok()?)))
}

/// The last named path component, excluding stripped-name placeholders.
pub fn path_leaf(path: &str) -> Option<&str> {
    readable(
        path.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()?,
    )
}

fn type_name(registry: &Registry, group: FourCC) -> String {
    if let Some(Title::Text(title)) = registry.group(group).and_then(|l| l.title.as_ref()) {
        return title.clone();
    }
    // These are tag classes, unlike the browser's broader content kinds.
    let name = match &group.0 {
        b"scnr" => "Level",
        b"matg" => "Globals",
        b"bitm" => "Bitmap",
        b"weap" => "Weapon",
        b"vehi" => "Vehicle",
        b"bipd" => "Biped",
        b"eqip" => "Equipment",
        b"proj" => "Projectile",
        b"scen" => "Scenery",
        b"bloc" => "Crate",
        b"itmc" => "Item collection",
        b"vehc" => "Vehicle collection",
        b"hlmt" => "Model",
        b"mode" => "Render model",
        b"coll" => "Collision model",
        b"sbsp" => "Structure BSP",
        b"ltmp" => "Lightmap",
        b"sky " => "Sky",
        b"shad" => "Shader",
        b"snd!" => "Sound",
        b"lsnd" => "Looping sound",
        b"jmad" => "Animation graph",
        b"effe" => "Effect",
        b"ligh" => "Light",
        _ => return format!("{} tag", crate::app::kinds::group_id(group)),
    };
    name.to_owned()
}

/// The catalogue's label when the tag's fields are unavailable.
pub fn path_name(path: &str, group: FourCC) -> String {
    path_leaf(path)
        .map(str::to_owned)
        .unwrap_or_else(|| type_name(Registry::builtin(), group))
}

/// The tag's own path takes priority over its payload's label. IDs used
/// for selection are kept separate, including when several names coincide.
pub fn display_name(doc: &TagDoc, id: TagId) -> String {
    let Some(tag) = doc.tag(id) else {
        return if id == TagId::NULL {
            "No tag"
        } else {
            "Missing tag"
        }
        .into();
    };
    path_leaf(&tag.name)
        .map(str::to_owned)
        .or_else(|| {
            let layout = doc.layout(id)?;
            if tag.size < layout.size {
                return None;
            }
            own_name(doc, id, tag.address, layout)
                .or_else(|| payload_name(doc, id, tag.address, layout))
        })
        .unwrap_or_else(|| format!("{} {}", type_name(doc.registry(), tag.group), id.index()))
}

fn field_name(doc: &TagDoc, tag: TagId, at: u32, field: &Field) -> Option<String> {
    let at = at.checked_add(field.offset)?;
    let text = match &field.kind {
        Kind::StringId => {
            let b = doc.read(tag, at, 4)?;
            readable(doc.string(le(&b) as u32)?)?.to_owned()
        }
        Kind::Text { len } => {
            let b = doc.read(tag, at, *len)?;
            readable(&tags::registry::text(&b))?.to_owned()
        }
        Kind::Int { count: 1, .. } | Kind::Float { count: 1, .. }
            if field.name != "name" && field.name != "display_name" =>
        {
            let value = super::value(doc, tag, at.checked_sub(field.offset)?, field);
            let number = value.as_number()?;
            format!("{} {number}", crate::fields::row::label(field))
        }
        Kind::Enum { values, bytes } => {
            let b = doc.read(tag, at, u32::from(*bytes))?;
            readable(values.get(le(&b) as usize)?.as_str())
                .filter(|s| *s != "_")?
                .to_owned()
        }
        Kind::TagRef { .. } | Kind::Datum { .. } => {
            let b = doc.read(tag, at, field.kind.width())?;
            let id = TagId(le(&b[b.len() - 4..]) as u32);
            // Follow only the path here. Unnamed tags can reference themselves.
            path_leaf(&doc.tag(id)?.name)?.to_owned()
        }
        _ => return None,
    };
    Some(text)
}

fn payload_name(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> Option<String> {
    let from = |field: &Field| field_name(doc, tag, at, field);
    let mut title = layout
        .fields
        .iter()
        .filter(|f| matches!(&layout.title, Some(Title::Field(name)) if name == &f.name));
    title.find_map(from).or_else(|| {
        layout
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::StringId))
            .find_map(from)
    })
}

/// Follow a scenario placement's name and palette indices using its actual
/// root block layout. Both indices are signed and may be absent.
fn scenario_entry_name(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    index_field: &str,
) -> Option<String> {
    let entry = doc.tag(tag)?;
    if entry.group != FourCC(*b"scnr") {
        return None;
    }
    let index = layout.fields.iter().find(|f| f.name == index_field)?;
    let bytes: [u8; 2] = doc
        .read(tag, at.checked_add(index.offset)?, 2)?
        .try_into()
        .ok()?;
    let index = u32::try_from(i16::from_le_bytes(bytes)).ok()?;
    let root = doc.layout(tag)?;
    let source = root
        .fields
        .iter()
        .find(|f| matches!(&f.kind, Kind::Block(child) if std::ptr::eq(child.as_ref(), layout)))?;
    let block = if index_field == "name_index" {
        root.fields.iter().find(|f| f.name == "object_names")?
    } else {
        let def = scenario_edit::layout::BLOCKS
            .iter()
            .find(|def| def.offset == source.offset)?;
        root.field_at(def.palette.as_ref()?.offset)?
    };
    let Kind::Block(child) = &block.kind else {
        return None;
    };
    let (count, first) = doc.block(tag, entry.address.checked_add(block.offset)?, child)?;
    if index >= count {
        return None;
    }
    let target = first.checked_add(index.checked_mul(child.size)?)?;
    child
        .fields
        .iter()
        .filter(|f| f.name == "name" || matches!(f.kind, Kind::TagRef { .. }))
        .find_map(|f| field_name(doc, tag, target, f))
}

fn own_name(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> Option<String> {
    layout
        .fields
        .iter()
        .filter(|f| f.name == "name" || f.name == "display_name")
        .find_map(|f| field_name(doc, tag, at, f))
}

/// A block element's name, from its own fields, its palette, or its type.
pub fn element_name(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> String {
    own_name(doc, tag, at, layout)
        .or_else(|| scenario_entry_name(doc, tag, at, layout, "name_index"))
        .or_else(|| payload_name(doc, tag, at, layout))
        .or_else(|| {
            layout
                .fields
                .iter()
                .filter(|f| matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. }))
                .find_map(|f| field_name(doc, tag, at, f))
        })
        .or_else(|| scenario_entry_name(doc, tag, at, layout, "palette_index"))
        .unwrap_or_else(|| {
            let kind = layout
                .name
                .rsplit('.')
                .next()
                .and_then(readable)
                .unwrap_or("List item");
            crate::fields::row::words(kind)
        })
}

/// The script name of a placement, from its name index or the names
/// targeting it. A device group's row holds its own.
pub fn placement_name(scenario: &Scenario, kind: BlockKind, index: usize) -> Option<&str> {
    if kind == BlockKind::DeviceGroups {
        return scenario.device_group_name(index).and_then(readable);
    }
    let def = scenario.block(kind).def;
    def
        .field("name index")
        .and_then(|field| scenario.get(kind, index, field.name).ok())
        .and_then(|v| v.as_int())
        .and_then(|slot| usize::try_from(slot).ok())
        .and_then(|slot| scenario.names.name(slot))
        .and_then(readable)
        .or_else(|| {
            scenario
                .names_of(kind, index)
                .into_iter()
                .find_map(|slot| scenario.names.name(slot).and_then(readable))
        })
}

/// The outliner and its search results use the same words. The slot stays
/// visible to distinguish placements with the same object or script name.
pub fn placement_label(scenario: &Scenario, kind: BlockKind, index: usize) -> String {
    let source_name = placement_name(scenario, kind, index);
    let def = scenario.block(kind).def;
    let palette = scenario
        .object_tag(kind, index)
        .and_then(|r| scenario.tag_name(r.id))
        .and_then(path_leaf);
    let name = source_name.or(palette).unwrap_or(def.label);
    format!("{index}: {name}")
}

/// The placement `target` names by its `block` and `index`, if the open level
/// has it.
pub fn placement_at(app: &crate::App, target: &serde_json::Value) -> Option<(BlockKind, usize)> {
    let block = target["block"].as_str()?;
    let index = usize::try_from(target["index"].as_u64()?).ok()?;
    let kind = scenario_edit::layout::BLOCKS.iter().map(|def| def.kind).find(|kind| block_name(*kind) == block)?;
    (index < app.session.scenario()?.block(kind).len()).then_some((kind, index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::build::{Block, TagPayload, TagSet};
    use std::io::Cursor;

    fn load(bytes: Vec<u8>, registry: &'static Registry) -> TagDoc {
        let mut doc = TagDoc::new(registry);
        doc.load(&mut map::Map::from_reader(Cursor::new(bytes)).unwrap())
            .unwrap();
        doc
    }

    #[test]
    fn path_then_name_then_string_id_then_type() {
        let group = FourCC(*b"demo");
        let schema = tags::schema::Schema::parse("group demo 0xc align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "group demo 0xc title=\"Display\"\n  0x0 string key\n  0x4 char[8] name\n",
        )
        .unwrap();
        let registry = Box::leak(Box::new(Registry::build(&schema, &defs)));
        let mut set = TagSet::new(map::CacheType::Multiplayer, "test", "test");
        set.add_group(group, None, None);
        let mut add = |path, name: &[u8], key: Option<&str>| {
            let mut block = Block::zeroed(12);
            block.bytes[4..4 + name.len()].copy_from_slice(name);
            if let Some(key) = key {
                set.intern(key).unwrap();
                block.string_id(0, key);
            } else {
                block.put_u32(0, u32::MAX);
            }
            set.add_tag(group, path, TagPayload::Built(block)).unwrap()
        };
        let leaf = add("ui/menu/pause", b"Overlay", Some("hud"));
        let field = add("#123", b"Overlay", Some("hud"));
        let string = add("0xe1000002", b"", Some("hud"));
        let unnamed = add("123", b"", None);
        let doc = load(set.build().unwrap().0, registry);
        assert_eq!(display_name(&doc, leaf), "pause");
        assert_eq!(display_name(&doc, field), "Overlay");
        assert_eq!(display_name(&doc, string), "hud");
        assert_eq!(
            display_name(&doc, unnamed),
            format!("Display {}", unnamed.index())
        );
        assert_eq!(display_name(&doc, TagId::NULL), "No tag");
        assert_eq!(display_name(&doc, TagId(0xcafebabe)), "Missing tag");
    }

    #[test]
    fn scenario_elements_follow_the_object_name_then_their_palette() {
        use scenario_edit::fixture::{self, WEAPONS_AT};
        let mut bytes = fixture::fixture();
        let start = fixture::sfile(WEAPONS_AT);
        bytes[start + 2..start + 4].copy_from_slice(&2i16.to_le_bytes());
        let other = start + 0x54;
        bytes[other + 2..other + 4].copy_from_slice(&(-1i16).to_le_bytes());
        // The fixture's name 0 targets weapon 1; unlink it so weapon 1 has
        // no object name and falls to its palette entry.
        let unlinked = fixture::sfile(fixture::NAMES_AT) + 0x22;
        bytes[unlinked..unlinked + 2].copy_from_slice(&(-1i16).to_le_bytes());
        let mut map = map::Map::from_reader(Cursor::new(bytes.clone())).unwrap();
        let scenario = Scenario::read(&mut map).unwrap();
        assert_eq!(placement_label(&scenario, BlockKind::Weapons, 0), "0: nm");
        assert_eq!(
            placement_label(&scenario, BlockKind::Weapons, 1),
            "1: blaster"
        );
        assert_ne!(
            placement_label(&scenario, BlockKind::StartingLocations, 0),
            "0"
        );
        let doc = load(bytes, Registry::builtin());
        let id = fixture::id(1);
        let steps = |path| {
            super::super::element_steps(&doc, id, path)
                .unwrap()
                .pop()
                .unwrap()
        };
        let named = steps("weapons[0]");
        let palette = steps("weapons[1]");
        assert_eq!(element_name(&doc, id, named.at, &named.layout), "nm");
        assert_eq!(
            element_name(&doc, id, palette.at, &palette.layout),
            "blaster"
        );
    }

    #[test]
    fn placeholders_and_both_path_separators() {
        for path in ["#24", "24", "  ", "0x1234", "0X1234"] {
            assert_eq!(path_name(path, FourCC(*b"weap")), "Weapon");
        }
        assert_eq!(
            path_name("objects\\weapons/online_24", FourCC(*b"weap")),
            "online_24"
        );
    }
}

/// Only explicit names. Animation keys, pickup prompts and variant names
/// describe something else, even when they are the first string in a tag.
pub(crate) fn authored_name(doc: &TagDoc, id: TagId) -> Option<String> {
    let tag = doc.tag(id)?;
    let layout = doc.layout(id)?;
    layout.fields.iter()
        .filter(|f| matches!(f.name.as_str(), "name" | "display_name"))
        .filter(|f| matches!(f.kind, Kind::StringId | Kind::Text { .. }))
        .find_map(|f| field_name(doc, id, tag.address, f))
}
