//! `model.*` on the Pogo kit's invented map (`content_kit::fixture`, no game
//! data): the kit's weapons listed and read, a look with its first-person
//! block taken out found by `model.check` and refused by a first-person
//! render (the check that catches a weapon whose first-person view goes
//! black), the view the kit copies from the fixture pistol checked, and a
//! weapon held in its own model checked and drawn. Renders skip
//! their pictures where there is no GPU; refusals answer on any machine.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use map::{Map, TagId};
use map::build::{Block, TagPayload, TagSet};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{Api, Reply};
use crate::App;
use crate::app::Action;

/// Writes `bytes` to `path` and opens it as the source (a lone map).
pub(crate) fn open_court(app: &mut App, path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    app.dispatch(Action::OpenSource(path.to_path_buf()));
}

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-model-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with `bytes` open as `court.map`.
fn court(tag: &str, bytes: &[u8]) -> (Dir, App, Api) {
    let d = Dir::new(tag);
    let mut app = App::new();
    app.set_data_root(d.path("data"));
    open_court(&mut app, &d.path("court.map"), bytes);
    (d, app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn refusal(r: Reply) -> (i64, Value) {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => (e.code, e.data.unwrap_or(Value::Null)),
    }
}

fn unsc_fixture(edit: impl FnOnce(&mut TagSet, content_kit::kit::Tags)) -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(content_kit::fixture::fixture(0))).unwrap();
    let facts =
        content_kit::kit::Facts::read_with_class(&mut map, content_kit::fixture::fixture_class())
            .unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let looks = content_kit::kit::install_all_with(&mut set, &facts, Some(&content_kit::fixture::atlas())).unwrap();
    let unsc = looks[content_kit::Style::Unsc.index()];
    edit(&mut set, unsc);
    set.build().unwrap().0
}

/// The kit's invented map with the UNSC look's first-person block replaced
/// by `elements` (the model of each, no animations); none leaves it empty.
fn unsc_first_person(models: impl Fn(&content_kit::kit::Tags) -> Vec<TagId>) -> Vec<u8> {
    unsc_fixture(|set, unsc| {
        let models = models(&unsc);
        let entry = set.tag_mut(unsc.weapon).expect("the weap");
        let TagPayload::Built(weap) = &mut entry.payload else {
            panic!("the kit builds its weap");
        };
        weap.fixups.retain(|f| f.offset != 0x2a8);
        if !models.is_empty() {
            let mut block = Block::zeroed(0x10 * models.len());
            for (i, model) in models.iter().enumerate() {
                block.tag_ref(0x10 * i as u32, *model);
            }
            weap.block(0x2a8, models.len() as u32, block);
        }
    })
}

/// The UNSC look held in its own render model: one that loads.
pub(crate) fn with_first_person() -> Vec<u8> {
    unsc_first_person(|unsc| vec![unsc.render])
}

/// The kit's invented map with a second weapon that has the UNSC look's
/// model.
pub(crate) fn with_another() -> Vec<u8> {
    unsc_fixture(|set, unsc| {
        let payload = set.tag(unsc.weapon).unwrap().payload.clone();
        set.add_tag(map::FourCC(*b"weap"), r"objects\weapons\multiplayer\pogo\unsc\pogo_worn", payload).unwrap();
    })
}

/// The UNSC look with a model of its own in the player's hands: a copy of
/// the other.
pub(crate) fn with_two_models() -> Vec<u8> {
    region_budget_fixture(1, true).0
}

/// The UNSC look with nothing for the first person, and one who fights with
/// it: by what he is as a character and by what his body carries.
pub(crate) fn with_a_holder() -> Vec<u8> {
    unsc_fixture(|set, unsc| {
        let TagPayload::Built(weap) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
            panic!("the kit builds its weap");
        };
        weap.fixups.retain(|f| f.offset != 0x2a8);
        let [bipd, unit, obje, char] = [b"bipd", b"unit", b"obje", b"char"].map(|g| map::FourCC(*g));
        set.add_group(bipd, Some(unit), Some(obje));
        set.add_group(char, None, None);
        let mut carried = Block::zeroed(8);
        carried.tag_ref(0, unsc.weapon);
        let mut body = Block::zeroed(0x340);
        body.block(0x1c0, 1, carried);
        let body = set.add_tag(bipd, r"objects\characters\brute\brute_tartarus", TagPayload::Built(body)).unwrap();
        let mut fights = Block::zeroed(0xcc);
        fights.tag_ref(4, unsc.weapon);
        let mut who = Block::zeroed(0xec);
        who.tag_ref(0xc, body);
        who.block(0xcc, 1, fights);
        set.add_tag(char, r"objects\characters\brute\ai\tartarus", TagPayload::Built(who)).unwrap();
    })
}

fn region_budget_fixture(count: usize, first_person_only: bool) -> (Vec<u8>, String) {
    let mut name = String::new();
    let bytes = unsc_fixture(|set, unsc| {
        let TagPayload::Built(mut root) = set.tag(unsc.render).unwrap().payload.clone() else {
            panic!("kit model is built");
        };
        let region = root
            .fixups
            .iter_mut()
            .find(|fixup| fixup.offset == 0x1c)
            .unwrap();
        let map::build::FixupKind::Block {
            count: original,
            child,
        } = &mut region.kind
        else {
            panic!("regions block");
        };
        assert_eq!(*original, 1);
        let row = child.clone();
        let stride = row.bytes.len();
        let mut rows = Block::zeroed(count * stride);
        for i in 0..count {
            let at = i * stride;
            rows.bytes[at..at + stride].copy_from_slice(&row.bytes);
            for mut fixup in row.fixups.clone() {
                fixup.offset += at as u32;
                rows.fixups.push(fixup);
            }
            if i != 0 {
                rows.fixups.retain(|fixup| fixup.offset != at as u32);
                rows.string_id(at as u32, &format!("invented-region-{i}"));
            }
        }
        *original = count as u32;
        *child = rows;
        let mode = if first_person_only {
            let mode = set.add_tag(
                map::FourCC(*b"mode"),
                "invented\\fp_regions",
                TagPayload::Built(root),
            )
            .unwrap();
            // This fixture creates a second model identity, so its copied
            // section metadata must name that identity as resource owner.
            fn rebind_owner(block: &mut Block, old: TagId, new: TagId) {
                use map::build::FixupKind;
                for fixup in &mut block.fixups {
                    match &mut fixup.kind {
                        FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => rebind_owner(child, old, new),
                        FixupKind::TagId(id) | FixupKind::TagRef(id) if *id == old => *id = new,
                        _ => {}
                    }
                }
            }
            let TagPayload::Built(root) = &mut set.tag_mut(mode).unwrap().payload else {
                panic!("cloned fixture model is built");
            };
            rebind_owner(root, unsc.render, mode);
            mode
        } else {
            set.tag_mut(unsc.render).unwrap().payload = TagPayload::Built(root);
            unsc.render
        };
        name = format!("mode:{}", set.slots[mode.index()].name.as_deref().unwrap());
        let TagPayload::Built(weapon) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
            panic!("kit weapon is built");
        };
        weapon.fixups.retain(|fixup| fixup.offset != 0x2a8);
        let mut first_person = Block::zeroed(0x10);
        first_person.tag_ref(0, mode);
        weapon.block(0x2a8, 1, first_person);
    });
    (bytes, name)
}

#[test]
fn model_native_region_limit_checks_world_first_person_and_standalone_models() {
    let limit = tags::model::NATIVE_OBJECT_REGION_LIMIT;
    for (count, first_person_only) in [
        (limit, false),
        (limit + 1, false),
        (limit, true),
        (limit + 1, true),
    ] {
        let (bytes, mode) = region_budget_fixture(count, first_person_only);
        let (_d, mut app, mut api) = court(&format!("regions-{count}-{first_person_only}"), &bytes);
        for target in ["pogo_unsc", mode.as_str()] {
            let checked = call(
                &mut api,
                &mut app,
                m::MODEL_CHECK,
                json!({"map":"court","tag":target}),
            );
            let budget = finding(&checked, "native_region_limit");
            assert_eq!(budget.is_some(), count > limit, "{target}: {checked}");
            if let Some(budget) = budget {
                assert_eq!(budget["severity"], "error");
                assert_eq!(budget["tag"], mode);
                assert_eq!(budget["path"], "regions");
            }
            for code in [
                "model_fails",
                "render_model_unreadable",
                "first_person_model_fails",
            ] {
                assert!(
                    finding(&checked, code).is_none(),
                    "a valid oversized model remains inspectable: {checked}"
                );
            }
        }
        let checked = call(
            &mut api,
            &mut app,
            m::CHECK_RUN,
            json!({"what":"models","target":mode}),
        );
        assert_eq!(
            finding(&checked, "model.native_region_limit").is_some(),
            count > limit,
            "{checked}"
        );
    }
}

#[test]
fn model_native_region_limit_checks_installed_source_snapshots() {
    for (environment, oversized) in [
        ("CAMPAIGN_EVOLVED_REGION_LIMIT_BAD_MAP", true),
        ("CAMPAIGN_EVOLVED_REGION_LIMIT_GOOD_MAP", false),
    ] {
        let Some(path) = std::env::var_os(environment) else {
            continue;
        };
        let bytes = std::fs::read(path).unwrap();
        let (_d, mut app, mut api) = court(environment, &bytes);
        let checked = call(
            &mut api,
            &mut app,
            m::MODEL_CHECK,
            json!({"map":"court","tag":"bipd:campaign-evolved\\objects\\characters\\spartans\\spartans"}),
        );
        assert_eq!(
            finding(&checked, "native_region_limit").is_some(),
            oversized,
            "{environment}: {checked}"
        );
        for code in ["model_fails", "render_model_unreadable"] {
            assert!(
                finding(&checked, code).is_none(),
                "{environment}: {checked}"
            );
        }
    }
}

fn first_person_node_budget_fixture(
    world_count: usize,
    first_person_count: usize,
    graph_count: Option<usize>,
) -> (Vec<u8>, String, String) {
    fn extend_nodes(root: &mut Block, offset: u32, count: usize) {
        use map::build::FixupKind;
        let fixup = root
            .fixups
            .iter_mut()
            .find(|fixup| fixup.offset == offset)
            .unwrap();
        let FixupKind::Block {
            count: original,
            child,
        } = &mut fixup.kind
        else {
            panic!("node block");
        };
        assert!(count >= *original as usize && *original >= 2);
        let old = child.clone();
        let stride = old.bytes.len() / *original as usize;
        let leaf = (*original as usize - 1) * stride;
        child.bytes.resize(count * stride, 0);
        for i in *original as usize..count {
            let at = i * stride;
            child.bytes[at..at + stride].copy_from_slice(&old.bytes[leaf..leaf + stride]);
            for mut fixup in old
                .fixups
                .iter()
                .filter(|fixup| (leaf..leaf + stride).contains(&(fixup.offset as usize)))
                .cloned()
            {
                fixup.offset += (at - leaf) as u32;
                child.fixups.push(fixup);
            }
            child.fixups.retain(|fixup| fixup.offset != at as u32);
            child.string_id(at as u32, &format!("invented-node-{i}"));
        }
        for i in 1..count {
            let at = i * stride;
            child.put_u16(at + 4, 0);
            child.put_u16(at + 6, u16::MAX);
            child.put_u16(
                at + 8,
                if i + 1 == count {
                    u16::MAX
                } else {
                    (i + 1) as u16
                },
            );
        }
        *original = count as u32;
    }
    fn rebind_owner(block: &mut Block, old: TagId, new: TagId) {
        use map::build::FixupKind;
        for fixup in &mut block.fixups {
            match &mut fixup.kind {
                FixupKind::Block { child, .. }
                | FixupKind::Data(child)
                | FixupKind::Pointer(child) => rebind_owner(child, old, new),
                FixupKind::TagId(id) | FixupKind::TagRef(id) if *id == old => *id = new,
                _ => {}
            }
        }
    }
    let mut world_name = String::new();
    let first_person_name = "mode:invented\\fp_node_budget".to_owned();
    let bytes = unsc_fixture(|set, unsc| {
        let TagPayload::Built(original) = set.tag(unsc.render).unwrap().payload.clone() else {
            panic!("kit model");
        };
        let mut world = original.clone();
        extend_nodes(&mut world, 0x48, world_count);
        set.tag_mut(unsc.render).unwrap().payload = TagPayload::Built(world);
        let TagPayload::Built(model) = &mut set.tag_mut(unsc.model).unwrap().payload else {
            panic!("kit hlmt");
        };
        extend_nodes(model, 0x78, world_count);
        world_name = format!(
            "mode:{}",
            set.slots[unsc.render.index()].name.as_deref().unwrap()
        );

        let mut first_person = original;
        extend_nodes(&mut first_person, 0x48, first_person_count);
        let first_person = set
            .add_tag(
                map::FourCC(*b"mode"),
                "invented\\fp_node_budget",
                TagPayload::Built(first_person),
            )
            .unwrap();
        let TagPayload::Built(model) = &mut set.tag_mut(first_person).unwrap().payload else {
            panic!("kit fp mode");
        };
        rebind_owner(model, unsc.render, first_person);
        let graph = graph_count.map(|count| {
            let mut root = Block::zeroed(tags::anim::HEADER_SIZE);
            root.tag_ref(0, TagId::NULL);
            let mut nodes = Block::zeroed(count * tags::anim::NODE_SIZE);
            for i in 0..count {
                let at = i * tags::anim::NODE_SIZE;
                nodes.string_id(at as u32, &format!("invented-node-{i}"));
                nodes.put_u16(
                    at + 4,
                    if i == 0 || i + 1 == count {
                        u16::MAX
                    } else {
                        (i + 1) as u16
                    },
                );
                nodes.put_u16(at + 6, if i == 0 && count > 1 { 1 } else { u16::MAX });
                nodes.put_u16(at + 8, if i == 0 { u16::MAX } else { 0 });
            }
            root.block(tags::anim::hdr::NODES as u32, count as u32, nodes);
            set.add_group(map::FourCC(*b"jmad"), None, None);
            set.add_tag(
                map::FourCC(*b"jmad"),
                "invented\\fp_node_budget_graph",
                TagPayload::Built(root),
            )
            .unwrap()
        });
        let TagPayload::Built(weapon) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
            panic!("kit weapon");
        };
        weapon.fixups.retain(|fixup| fixup.offset != 0x2a8);
        let mut rows = Block::zeroed(0x10);
        rows.tag_ref(0, first_person);
        if let Some(graph) = graph {
            rows.tag_ref(8, graph);
        }
        weapon.block(0x2a8, 1, rows);
    });
    (bytes, world_name, first_person_name)
}

#[test]
fn model_native_first_person_node_limit_checks_64_65_and_allows_122_world_nodes() {
    let limit = tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT;
    for (first_person_count, graph_count) in
        [(limit, None), (limit + 1, None), (limit, Some(limit + 1))]
    {
        let oversized =
            first_person_count > limit || graph_count.is_some_and(|count| count > limit);
        let (bytes, world, first_person) =
            first_person_node_budget_fixture(122, first_person_count, graph_count);
        let expected_tag = if graph_count.is_some() {
            "jmad:invented\\fp_node_budget_graph"
        } else {
            first_person.as_str()
        };
        let (_d, mut app, mut api) = court(
            &format!("fp-node-budget-{first_person_count}-{graph_count:?}"),
            &bytes,
        );
        for target in ["pogo_unsc", first_person.as_str()] {
            let checked = call(
                &mut api,
                &mut app,
                m::MODEL_CHECK,
                json!({"map":"court","tag":target}),
            );
            let budget = finding(&checked, "native_first_person_node_limit");
            assert_eq!(budget.is_some(), oversized, "{target}: {checked}");
            if let Some(budget) = budget {
                assert_eq!(budget["severity"], "error");
                assert_eq!(budget["tag"], expected_tag);
                assert_eq!(budget["path"], "nodes");
            }
            for code in [
                "model_fails",
                "render_model_unreadable",
                "first_person_model_fails",
                "node_count_mismatch",
            ] {
                assert!(
                    finding(&checked, code).is_none(),
                    "valid geometry remains inspectable: {checked}"
                );
            }
        }
        let checked = call(
            &mut api,
            &mut app,
            m::MODEL_CHECK,
            json!({"map":"court","tag":world}),
        );
        assert!(
            finding(&checked, "native_first_person_node_limit").is_none(),
            "122 world nodes use dynamic storage: {checked}"
        );
        assert!(finding(&checked, "model_fails").is_none(), "{checked}");
        let checked = call(
            &mut api,
            &mut app,
            m::CHECK_RUN,
            json!({"what":"models","target":first_person}),
        );
        assert_eq!(
            finding(&checked, "model.native_first_person_node_limit").is_some(),
            oversized,
            "{checked}"
        );
    }
}

#[test]
fn model_native_first_person_node_limit_checks_installed_source_snapshots() {
    for (environment, oversized) in [
        ("CAMPAIGN_EVOLVED_FP_NODE_LIMIT_BAD_MAP", true),
        ("CAMPAIGN_EVOLVED_FP_NODE_LIMIT_GOOD_MAP", false),
    ] {
        let Some(path) = std::env::var_os(environment) else {
            continue;
        };
        let bytes = std::fs::read(path).unwrap();
        let (_d, mut app, mut api) = court(environment, &bytes);
        let checked = call(
            &mut api,
            &mut app,
            m::MODEL_CHECK,
            json!({"map":"court","tag":"weap:campaign-evolved\\objects\\weapons\\rifle\\assault_rifle\\assault_rifle"}),
        );
        assert_eq!(
            finding(&checked, "native_first_person_node_limit").is_some(),
            oversized,
            "{environment}: {checked}"
        );
        for code in [
            "model_fails",
            "render_model_unreadable",
            "first_person_model_fails",
        ] {
            assert!(
                finding(&checked, code).is_none(),
                "{environment}: {checked}"
            );
        }
    }
}
/// The UNSC look with no first-person block: the black first-person
/// screen. (The kit itself copies the fixture pistol's view onto the
/// stick.)
pub(crate) fn without_first_person() -> Vec<u8> {
    unsc_first_person(|_| Vec::new())
}

/// The kit's weapons in a `model.list` reply.
fn pogo_weapons(r: &Value) -> Vec<&Value> {
    r["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["name"].as_str().is_some_and(|n| n.contains("pogo")))
        .collect()
}

fn finding<'a>(r: &'a Value, code: &str) -> Option<&'a Value> {
    r["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["code"] == code)
}

#[test]
fn only_unheld_vehicle_components_can_omit_both_models() {
    // Use the same invented tag name in every case. Ownership and authored
    // links determine whether an independent presentation is required.
    for (label, held, first_person, optional) in [
        ("mount-empty", false, None, true),
        ("mount-null", false, Some(false), true),
        ("mount-held", true, Some(false), false),
        ("mount-partial", false, Some(true), false),
    ] {
        let bytes = unsc_fixture(|set, unsc| {
            let TagPayload::Built(weap) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
                panic!("expected a built object");
            };
            weap.fixups.retain(|f| !matches!(f.offset, 0x34 | 0x2a8));
            weap.tag_ref(0x34, TagId::NULL);
            if let Some(has_model) = first_person {
                let mut view = Block::zeroed(0x10);
                view.tag_ref(0, if has_model { unsc.render } else { TagId::NULL });
                view.tag_ref(8, TagId::NULL);
                weap.block(0x2a8, 1, view);
            }
            for group in [b"vehi", b"bipd"] {
                if group == b"bipd" && !held {
                    continue;
                }
                let group = map::FourCC(*group);
                let mut owner = Block::zeroed(0x300);
                let mut slot = Block::zeroed(8);
                slot.tag_ref(0, unsc.weapon);
                owner.block(0x1c0, 1, slot);
                set.add_group(group, Some(map::FourCC(*b"unit")), Some(map::FourCC(*b"obje")));
                set.add_tag(group, "fixture_owner", TagPayload::Built(owner)).unwrap();
            }
        });
        let (_d, mut app, mut api) = court(label, &bytes);
        let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
        assert_eq!(finding(&r, "no_model").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "first_person_no_animations").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "first_person_no_model").is_some(), held, "{label}: {r}");
        assert!(finding(&r, "no_first_person").is_none(), "{label}: {r}");
    }
}

#[test]
fn imported_profile_requires_a_fixed_mount_and_no_starting_slot() {
    for (label, class, kind, starting, optional) in [
        ("profile-only", "fixed", "gun", false, true),
        ("profile-other", "rifle", "gun", false, false),
        ("profile-class", "fixed", "other", false, false),
        ("profile-start", "fixed", "gun", true, false),
    ] {
        let bytes = unsc_fixture(|set, unsc| {
            let TagPayload::Built(weap) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
                panic!("expected a built object");
            };
            weap.fixups.retain(|f| !matches!(f.offset, 0x34 | 0x288 | 0x28c | 0x2a8));
            weap.tag_ref(0x34, TagId::NULL);
            weap.string_id(0x288, class).string_id(0x28c, kind);
            let mut row = Block::zeroed(0xcc);
            row.tag_ref(4, unsc.weapon);
            let mut profile = Block::zeroed(0xec);
            profile.block(0xcc, 1, row);
            let group = map::FourCC(*b"char");
            set.add_group(group, None, None);
            set.add_tag(group, "profile", TagPayload::Built(profile)).unwrap();
            if starting {
                let mut slots = Block::zeroed(15 * 8);
                slots.tag_ref(14 * 8, unsc.weapon);
                let mut universal = Block::zeroed(0x70);
                universal.block(0x68, 15, slots);
                let mut globals = Block::zeroed(0x10);
                globals.block(8, 1, universal);
                let group = map::FourCC(*b"mulg");
                set.add_group(group, None, None);
                set.add_tag(group, "starting", TagPayload::Built(globals)).unwrap();
            }
        });
        let (_dir, mut app, mut api) = court(label, &bytes);
        let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
        assert_eq!(finding(&r, "no_model").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "no_first_person").is_none(), optional, "{label}: {r}");
    }
}

#[test]
fn list_names_the_kits_weapons_and_their_first_person_entries() {
    let (_d, mut app, mut api) = court("list", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_LIST, json!({"map": "court", "group": "weap"}));
    assert_eq!(r["map"], "court");
    // The fixture's rifle and pistol, then the kit's three looks.
    let objects = r["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2 + 3, "{r}");
    for o in objects {
        assert_eq!(o["group"], "weap");
        assert_eq!(o.get("error"), None, "every weapon resolves: {o}");
    }
    let held = content_kit::fixture::FIXTURE_FIRST_PERSON.len();
    let kit = pogo_weapons(&r);
    assert_eq!(kit.len(), 3, "{r}");
    for o in kit {
        assert_eq!(o["first_person"], held, "the stick takes the pistol's first-person view: {o}");
        assert!(o["model"].as_str().is_some_and(|n| n.contains("pogo_")), "{o}");
        assert!(o["render_model"].as_str().is_some(), "{o}");
    }
    // The fixture's own weapons have a first-person view and no model.
    let pistol = objects
        .iter()
        .find(|o| o["name"].as_str().is_some_and(|n| n.ends_with("pistol")))
        .unwrap_or_else(|| panic!("{r}"));
    assert_eq!(pistol["first_person"], held);
    assert_eq!(pistol["model"], Value::Null);
    // The map came with the kit: its weapons are named, nothing was added.
    assert_eq!(r["pogo"]["weapons"].as_array().unwrap().len(), 3);
    assert_eq!(r["pogo"]["costs"], Value::Null);
    assert!(r["tag_memory"]["free"].as_i64().unwrap() > 0);
    // Bipeds by default: the invented map has none.
    let bipeds = call(&mut api, &mut app, m::MODEL_LIST, json!({}));
    assert_eq!(bipeds["objects"], json!([]));
}

/// The check that would have caught the black first-person screen.
#[test]
fn check_finds_the_missing_first_person_block() {
    let (_d, mut app, mut api) = court("check", &without_first_person());
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    let f = finding(&r, "no_first_person").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(f["severity"], "error");
    assert_eq!(f["path"], "first_person");
    let tag = f["tag"].as_str().unwrap();
    assert!(tag.starts_with("weap:") && tag.ends_with("pogo_unsc"), "{tag}");
    assert!(r["counts"]["error"].as_u64().unwrap() >= 1);
    let memory = finding(&r, "tag_memory").expect("the headroom is a finding");
    assert_eq!(memory["severity"], "note", "{memory}");
    // Nothing else is broken: every link resolves, the model loads.
    for code in ["unresolved_link", "no_model", "model_fails", "no_sections", "render_model_unreadable"] {
        assert!(finding(&r, code).is_none(), "{code}: {r}");
    }
}

/// Both pictures of the open map are of what is not saved in it: a move of
/// its faces on their picture, as `model.wrap.set` makes it, and a tag. A map
/// asked for by name is as it is on the disc.
#[test]
fn the_plain_picture_has_what_is_not_saved_in_the_open_map() {
    use crate::app::modeling::ModelAction;
    use geometry_edit::mesh_edit::MeshOp;
    use geometry_edit::{Target, TargetKind};

    let (_d, mut app, _) = court("unsaved", &crate::api::anim::tests::anim_map_solid());
    let mut models = super::Models::default();
    let mut look = |app: &mut App, p: Value| {
        let p = super::P(&p);
        models.ensure(app, &p).unwrap();
        let open = models.open.as_mut().unwrap();
        let drawn = open.read_drawn(app).unwrap();
        let object = super::find_tag(open.drawn(), r"bipd:invented\stickman").unwrap();
        let scene = open.scene(drawn, &p, object, "ground", [64, 48]).unwrap();
        let (piece, _) = &scene.pieces[0];
        let across: Vec<f32> = piece.model.model.vertices.iter().map(|v| v.uv[0]).collect();
        (piece.mode, across, scene.notes)
    };
    let (mode, was, notes) = look(&mut app, json!({}));
    assert!(!was.is_empty() && notes.is_empty(), "{notes:?}");

    let target = Target::new(TargetKind::ModeSection, mode, 0);
    let ops = vec![MeshOp::SelectAll, MeshOp::UvTransform { matrix: [[1.0, 0.0, 0.25], [0.0, 1.0, 0.0]] }];
    app.inline(|app| {
        app.dispatch(Action::Model(ModelAction::Open(target)));
        app.dispatch(Action::Model(ModelAction::Apply { target, ops, merge: None }));
    });
    assert!(!app.modeling.session.ops(target).is_empty(), "it was moved");
    let (_, moved, notes) = look(&mut app, json!({}));
    assert_eq!((moved.len(), notes), (was.len(), Vec::new()));
    let by: Vec<f32> = moved.iter().zip(&was).map(|(now, was)| now - was).collect();
    assert!(by.iter().any(|by| (by - 0.25).abs() < 1e-3), "{by:?}");
    assert!(by.iter().all(|by| by.abs() < 1e-3 || (by - 0.25).abs() < 1e-3), "{by:?}");

    app.inline(|app| app.dispatch(Action::Model(ModelAction::Undo)));
    assert_eq!(look(&mut app, json!({})).1, was, "taken back");
    app.inline(|app| app.dispatch(Action::Model(ModelAction::Redo)));
    assert_eq!(look(&mut app, json!({})).1, moved);
    assert_eq!(look(&mut app, json!({ "map": "court" })).1, was, "as it is on the disc");
}

/// A view that cannot be drawn says why, before any GPU is asked for.
#[test]
fn a_first_person_render_without_a_first_person_block_is_refused_with_its_reason() {
    let (d, mut app, mut api) = court("fp-refused", &without_first_person());
    let out = d.path("fp.png");
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "map": "court", "view": "first_person", "out": out.display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "no_first_person");
    assert_eq!(data["path"], "first_person");
    assert!(!out.exists(), "no empty picture");
    // No player biped in the invented globals: third person says so.
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "view": "third_person", "out": d.path("tp.png").display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "no_player_biped");
}

/// The kit holds the stick in the fixture pistol's first-person view; the
/// fixture's invented first-person models do not load, and both the check
/// and a first-person render say so at the element.
#[test]
fn the_kits_copied_first_person_view_is_checked_and_its_failure_named() {
    let (d, mut app, mut api) = court("fp-copied", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(finding(&r, "no_first_person").is_none(), "{r}");
    let f = finding(&r, "first_person_model_fails").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(f["path"], "first_person[0].model");
    assert!(finding(&r, "unresolved_link").is_none(), "{r}");
    let out = d.path("fp.png");
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "view": "first_person", "out": out.display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "first_person_model_fails");
    assert!(!out.exists());
}

#[test]
fn model_render_rejects_an_unknown_backdrop_before_using_a_gpu() {
    let (d, mut app, mut api) = court("bad-backdrop", &content_kit::fixture::kitted().bytes);
    let out = d.path("bad.png");
    let got = api.call(&mut app, m::MODEL_RENDER, json!({
        "tag": "pogo_unsc", "map": "court", "backdrop": "space", "out": out.display().to_string()
    })).unwrap_err();
    assert_eq!(got.code, code::INVALID_PARAMS);
    assert!(got.message.contains("backdrop"));
    assert!(!out.exists());
}

#[test]
#[ignore = "needs a Halo 2 disc and a GPU; set H2_DISC and optionally RUSH_KEEP"]
fn disc_warthog_grid_captures_wide_tall_and_small_panes() {
    let disc = std::env::var_os("H2_DISC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        PathBuf::from,
    );
    let temp = Dir::new("warthog-grid");
    let folder = std::env::var_os("RUSH_KEEP").map_or_else(|| temp.path("shots"), |p| PathBuf::from(p).join("preview-grid"));
    let mut app = App::new();
    app.set_data_root(temp.path("data"));
    app.dispatch(Action::OpenSource(disc));
    let mut api = Api::new();
    for (name, [w, h]) in [("wide", [1200, 480]), ("tall", [340, 720]), ("small", [184, 144])] {
        let out = folder.join(format!("warthog-{name}.png"));
        let r = call(&mut api, &mut app, m::MODEL_RENDER, json!({
            "tag": r"vehi:objects\vehicles\warthog\warthog", "map": "coagulation",
            "size": [w, h], "backdrop": "grid", "out": out.display().to_string()
        }));
        assert_eq!(r["backdrop"], "grid", "{r}");
        assert_eq!(r["plain"], Value::Null, "{r}");
        assert!(r["covered"].as_u64().unwrap_or(0) > 0, "{r}");
        let png = image::open(&out).unwrap();
        assert_eq!([png.width(), png.height()], [w, h]);
    }
}

#[test]
#[ignore = "needs a Halo 2 disc; set H2_DISC"]
fn disc_auto_exposure_lifts_dark_weapons_and_keeps_readable_objects_near_100() {
    use crate::app::object_light::read_auto_brightness;
    use tags::object::Context;

    let disc = std::env::var_os("H2_DISC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        PathBuf::from,
    );
    let temp = Dir::new("auto-exposure");
    let mut app = App::new();
    app.set_data_root(temp.path("data"));
    app.dispatch(Action::OpenSource(disc));
    let mut map = app.source().unwrap().open_map("coagulation").unwrap();
    let mut files = app.source_map_raw_files("coagulation").unwrap();
    let tags = Context::read(&mut map).unwrap();
    let cases = [
        (*b"weap", "sniper_rifle", 200.0..=300.0),
        (*b"weap", "battle_rifle", 200.0..=300.0),
        (*b"weap", "shotgun", 200.0..=300.0),
        (*b"weap", "rocket_launcher", 200.0..=300.0),
        (*b"vehi", "warthog", 100.0..=125.0),
        (*b"vehi", "ghost", 100.0..=125.0),
        (*b"bipd", "masterchief_mp", 100.0..=125.0),
        (*b"bipd", "elite_mp", 100.0..=125.0),
    ];
    let measured: Vec<_> = cases.into_iter().map(|(group, stem, want)| {
        let tag = tags.catalog.tags.values().find(|tag| {
            tag.group.0 == group && tag.name.as_deref().is_some_and(|path| path.rsplit('\\').next() == Some(stem))
        }).unwrap_or_else(|| panic!("coagulation is missing {stem}"));
        let percent = read_auto_brightness(&mut map, &mut files, &tags, tag.id);
        (stem, percent, want)
    }).collect();
    assert!(measured.iter().all(|(_, percent, want)| want.contains(percent)), "{measured:?}");
}

#[test]
fn a_render_is_refused_in_a_git_checkout() {
    let (d, mut app, mut api) = court("git", &content_kit::fixture::kitted().bytes);
    let repo = d.path("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let (c, _) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "map": "court", "out": repo.join("m.png").display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
}

#[test]
fn read_gives_the_model_its_markers_and_the_first_person_paths() {
    let (_d, mut app, mut api) = court("read", &with_first_person());
    let r = call(&mut api, &mut app, m::MODEL_READ, json!({"tag": "pogo_unsc", "map": "court"}));
    assert_eq!(r["group"], "weap");
    assert_eq!(r["nodes"], 2, "{r}");
    let markers: Vec<&str> = r["markers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|mk| mk["name"].as_str())
        .collect();
    for spec in &content_kit::source::manifest().markers {
        let name = spec.name.as_str();
        assert!(markers.contains(&name), "{name}: {markers:?}");
    }
    let fp = &r["first_person"][0];
    assert!(fp["model"].as_str().is_some_and(|n| n.ends_with("pogo_unsc")), "{fp}");
    assert_eq!(fp["animations"], Value::Null);
    assert_eq!(fp["paths"]["model"], "first_person[0].model");
    assert_eq!(r["paths"]["first_person"], "first_person");
}

#[test]
fn a_weapon_with_a_first_person_model_passes_and_draws() {
    let (d, mut app, mut api) = court("fp", &with_first_person());
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(finding(&r, "no_first_person").is_none(), "{r}");
    assert!(finding(&r, "first_person_model_fails").is_none(), "{r}");
    let f = finding(&r, "first_person_no_animations").expect("no animations named");
    assert_eq!(f["severity"], "warning");
    assert_eq!(f["path"], "first_person[0].animations");
    // The other looks keep the view the kit copied from the fixture's
    // pistol, whose invented models are not models.
    let other = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_covenant"}));
    assert!(finding(&other, "no_first_person").is_none(), "{other}");
    assert!(finding(&other, "first_person_model_fails").is_some(), "{other}");

    for view in ["ground", "first_person"] {
        let out = d.path(&format!("{view}.png"));
        let r = api.call(
            &mut app,
            m::MODEL_RENDER,
            json!({"tag": "pogo_unsc", "view": view, "size": [96, 64], "out": out.display().to_string()}),
        );
        let r = match r {
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{view}: {e}"),
            Ok(v) => v,
        };
        assert!(out.is_file(), "{view}");
        assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(96), Some(64)));
        assert_eq!(r["view"], view);
        let pieces = r["pieces"].as_array().unwrap();
        assert!(pieces[0]["triangles"].as_u64().unwrap() > 0, "{r}");
        if view == "ground" {
            assert!(r["covered"].as_u64().unwrap() > 0, "the stick is in the picture: {r}");
        }
    }
}

#[test]
fn first_person_pose_requires_a_graph_and_checks_a_standalone_mode() {
    let (d, mut app, mut api) = court("fp-graph", &with_first_person());
    let weapon = call(&mut api, &mut app, m::MODEL_READ, json!({"tag": "pogo_unsc", "map": "court"}));
    let mode = format!("mode:{}", weapon["first_person"][0]["model"].as_str().unwrap());
    let checked = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": mode}));
    assert_eq!(checked["group"], "mode");
    assert_eq!(checked["counts"]["error"], 0, "{checked}");

    let file = d.path("missing-animation.png");
    let (code, data) = refusal(api.call(&mut app, m::MODEL_RENDER, json!({
        "tag": "pogo_unsc", "view": "first_person", "hands": false,
        "animation": "first_person:idle", "out": file.display().to_string(),
    })));
    assert_eq!(code, code::REFUSED);
    assert_eq!(data["reason"], "no_animation_graph");
    assert!(!file.exists());
}

#[test]
fn pogo_on_a_map_the_kit_cannot_go_into_is_refused_by_name() {
    // The bare invented map has no player animation graphs to take the
    // weapon class from.
    let (_d, mut app, mut api) = court("pogo", &content_kit::fixture::fixture(0));
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_LIST,
        json!({"map": "court", "pogo": true, "group": "weap"}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "pogo_refused");
    // Without the kit it reads the map as it is: the fixture's rifle and
    // pistol, each resolving (no model, null references), and no kit.
    let r = call(&mut api, &mut app, m::MODEL_LIST, json!({"map": "court", "pogo": false, "group": "weap"}));
    let objects = r["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2, "{r}");
    for o in objects {
        assert_eq!(o.get("error"), None, "{o}");
        assert_eq!(o["model"], Value::Null, "{o}");
    }
    assert!(pogo_weapons(&r).is_empty(), "{r}");
    assert_eq!(r["pogo"], Value::Null);
}

/// `model.parts` lists the stick's render model's drawn parts, each with
/// its shader and how the preview draws it; an unknown tag is invalid.
#[test]
fn parts_lists_each_drawn_part_with_its_shader_and_how_the_preview_draws_it() {
    let (_d, mut app, mut api) = court("parts", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_PARTS, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(r["render_model"].is_string(), "{r}");
    let parts = r["parts"].as_array().unwrap();
    assert!(!parts.is_empty(), "{r}");
    for p in parts {
        assert!(matches!(p["preview"].as_str(), Some("opaque" | "transparent" | "see_through")), "{p}");
        assert!(p["shader"].is_string() || p.get("error").is_some(), "a shader or why not: {p}");
        assert!(p["region"].is_string() || p["region"].is_null());
    }
    // The stick draws: some part of it is solid.
    assert!(parts.iter().any(|p| p["preview"] == "opaque"), "{r}");
    let (c, _) = refusal(api.call(&mut app, m::MODEL_PARTS, json!({"tag": "no_such_thing"})));
    assert_eq!(c, code::INVALID_PARAMS);
}

#[test]
fn an_unknown_tag_or_view_is_invalid() {
    let (_d, mut app, mut api) = court("bad", &content_kit::fixture::kitted().bytes);
    let (c, _) = refusal(api.call(&mut app, m::MODEL_READ, json!({"tag": "no_such_thing", "map": "court"})));
    assert_eq!(c, code::INVALID_PARAMS);
    // Five weapons answer to their group: give one.
    let (c, _) = refusal(api.call(&mut app, m::MODEL_READ, json!({"tag": "weap"})));
    assert_eq!(c, code::INVALID_PARAMS);
    let (c, _) = refusal(api.call(&mut app, m::MODEL_RENDER, json!({"tag": "pogo_unsc", "view": "side"})));
    assert_eq!(c, code::INVALID_PARAMS);
}

/// The VR grip's Draft: the weapon's own model, side and top, with the
/// grip's marks over it, written by `bench.stage` with no game; an edit
/// changes the picture and the model stays.
#[test]
fn the_vr_grip_draft_draws_the_weapon_model_and_an_edit_changes_it() {
    let (d, mut app, mut api) = court("grip-draft", &with_first_person());
    app.dispatch(Action::OpenAsset { asset: "item:vr:7".into(), map: None });
    let doc = app.front_doc().expect("the grip's tab");
    let mut grip = app.vr_grip(doc).expect("a grip").draft.clone();
    grip.weapon = "pogo_unsc".into();
    grip.barrel.tip = Some([0.25, 0.0, 0.0]);
    app.vr_grip_mut(doc).unwrap().edit(grip.clone(), false);

    let mut draw = |name: &str| -> Option<(Value, Vec<u8>)> {
        let out = d.path(name);
        let r = api.call(
            &mut app,
            m::BENCH_STAGE,
            json!({"view": "draft", "tool": "vr_grip", "map": "court", "out": out.display().to_string()}),
        );
        let r = match r {
            Err(e) if e.code == code::NO_GPU => return None,
            Err(e) => panic!("{e}"),
            Ok(v) => v,
        };
        assert_eq!((r["view"].as_str(), r["started"].as_bool()), (Some("draft"), Some(false)));
        let bytes = std::fs::read(r["draft"]["path"].as_str().unwrap()).unwrap();
        Some((r["draft"].clone(), bytes))
    };
    let Some((first, before)) = draw("before.png") else { return };
    assert_eq!(&before[1..4], b"PNG");
    assert_eq!(first["width"], 960);
    assert_eq!(first["height"], 360);
    assert!(first["model_pixels"].as_u64().unwrap() > 0, "the weapon's model is in the pictures: {first}");
    assert_eq!(draw("again.png").unwrap().1, before);

    grip.grip.p[0] += 0.03;
    // `draw` holds the app and the api: the edit goes between two draws.
    app.vr_grip_mut(doc).unwrap().edit(grip.clone(), false);
    let out = d.path("after.png");
    let r = call(
        &mut api,
        &mut app,
        m::BENCH_STAGE,
        json!({"view": "draft", "tool": "vr_grip", "map": "court", "out": out.display().to_string()}),
    );
    assert_ne!(std::fs::read(&out).unwrap(), before, "an edit changes the picture");
    assert_eq!(r["draft"]["model_pixels"], first["model_pixels"], "the model is the same");
}

#[test]
fn standalone_mode_is_checkable_and_missing_pose_is_refused() {
    let (d, mut app, mut api) = court("fp-graph", &with_first_person());
    let weapon = call(
        &mut api,
        &mut app,
        m::MODEL_READ,
        json!({"tag":"pogo_unsc","map":"court"}),
    );
    let mode = format!(
        "mode:{}",
        weapon["first_person"][0]["model"].as_str().unwrap()
    );
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag":mode}));
    assert_eq!(r["group"], "mode");
    assert_eq!(r["counts"]["error"], 0);
    let r = call(
        &mut api,
        &mut app,
        m::CHECK_RUN,
        json!({"what":"models","target":mode}),
    );
    assert!(r["skipped"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(r["counts"]["error"], 0);
    let (code, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({
            "tag":"pogo_unsc","view":"first_person","hands_model":mode,"animation":"idle","frame":0,
            "out": d.path("missing.png").display().to_string()
        }),
    ));
    assert_eq!(code, code::REFUSED);
    assert_eq!(data["reason"], "no_animation_graph");
}

/// A multiplayer game's Chief and Elite (representations 2 and 3) draw a
/// weapon's first-person entries 0 and 1, as the engine makes them in game
/// mode 2 (`weapon_model_index`), so the Elite's first person is read from
/// entry 1; the campaign's representations 0 and 1 are their own entries.
#[test]
fn a_multiplayer_representation_draws_the_entry_the_engine_gives_it() {
    assert_eq!([0, 1, 2, 3].map(super::weapon_entry), [0, 1, 0, 1]);
}

/// `model.parts` on the disc's containment door (04b_floodlab), the one
/// the Pose page's preview drew with a black slab: prints each part, its
/// shader, template and first-pass blend, and holds that the shield's own
/// shader (`...\shaders\door_tron_lg_containment_shield`) is left out of
/// the preview, not drawn solid.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_model_parts_of_the_containment_shield() {
    let disc = std::env::var_os("H2_DISC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        PathBuf::from,
    );
    let d = Dir::new("parts-disc");
    let mut app = App::new();
    app.set_data_root(d.path("data"));
    app.dispatch(Action::OpenSource(disc));
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::MODEL_PARTS, json!({"tag": "door_tron_lg_containment_shield", "map": "04b_floodlab"}));
    // The runner swallows what a passing test prints: the table goes to a
    // file too.
    let table = super::parts_table(&r);
    eprint!("{table}");
    let out = std::env::temp_dir().join("model-parts-containment-shield.txt");
    std::fs::write(&out, &table).unwrap();
    eprintln!("wrote {}", out.display());
    let shield: Vec<&Value> = r["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["shader_name"].as_str().is_some_and(|n| n.ends_with("shaders\\door_tron_lg_containment_shield")))
        .collect();
    assert!(!shield.is_empty(), "the shield's shader draws a part: {r}");
    assert!(shield.iter().all(|p| p["preview"] != "opaque"), "the shield is left out of the preview: {shield:?}");
}

/// Tartarus's hammer glows by itself: its material swings between two blues
/// and back every eight seconds. The game's picture of it shows that at the
/// time asked for, lit and not lit, and is the same picture one swing later.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_a_hammers_glow_moves_with_the_time_asked_for() {
    let disc = std::env::var_os("H2_DISC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        PathBuf::from,
    );
    let d = Dir::new("hammer-glow");
    let mut app = App::new();
    app.set_data_root(d.path("data"));
    app.dispatch(Action::OpenSource(disc));
    let mut api = Api::new();
    for lit in [true, false] {
        let mut at = |seconds: f64| -> Option<Vec<u8>> {
            let out = d.path(&format!("hammer-{lit}-{seconds}.png"));
            let r = match api.call(&mut app, m::MODEL_RENDER, json!({
                "tag": r"weap:objects\weapons\melee\gravity_hammer\gravity_hammer", "map": "08b_deltacontrol",
                "size": [640, 400], "lit": lit, "seconds": seconds, "out": out.display().to_string()
            })) {
                Err(e) if e.code == code::NO_GPU => {
                    eprintln!("skipped: the hammer's glow was not drawn, {e}");
                    return None;
                }
                r => r.unwrap_or_else(|e| panic!("{seconds} s: {e}")),
            };
            assert_eq!(r["plain"], Value::Null, "the game's renderer draws it: {r}");
            assert_eq!((&r["seconds"], &r["swing"]), (&json!(seconds), &json!(8.0)), "{r}");
            Some(image::open(&out).unwrap().to_rgba8().into_raw())
        };
        let Some(start) = at(0.0) else { return };
        // Pixels that are plainly another colour than at the start.
        let mut other = |seconds: f64| {
            let now = at(seconds).unwrap();
            now.chunks_exact(4).zip(start.chunks_exact(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count()
        };
        let moved = [2.0, 4.0, 6.0].map(&mut other);
        // Wherever in its swing it starts, it is there again once at most.
        assert!(moved.iter().filter(|n| **n > 50).count() >= 2, "lit {lit}: the glow swings: {moved:?}");
        assert_eq!(other(8.0), 0, "lit {lit}: it is back after its swing");
    }
}

#[test]
fn model_render_light_uses_its_own_backdrop_and_keeps_the_windows_settings() {
    use super::{Backdrop, Brightness, P, render_light};

    let mut app = App::new();
    app.model_view.backdrop = Backdrop::Grid;
    app.pick_object_light(Some("Studio")).unwrap();
    app.preview_light.brightness = Brightness::Manual(175.0);
    let (backdrop, (light, brightness)) = render_light(&mut app, &P(&json!({"backdrop": "level"})), "ground").unwrap();
    assert_eq!((backdrop, light.name.as_str(), brightness), (Backdrop::Level, "Daylight", Brightness::Auto));

    app.pick_object_light(Some("Daylight")).unwrap();
    let (_, (light, _)) = render_light(&mut app, &P(&json!({})), "ground").unwrap();
    assert_eq!(light.name, "Daylight");
    let (_, (light, brightness)) = render_light(&mut app, &P(&json!({"backdrop": "plain", "light": "studio", "brightness": 250})), "ground").unwrap();
    assert_eq!((light.name.as_str(), brightness), ("Studio", Brightness::Manual(250.0)));
    let (_, (light, brightness)) = render_light(&mut app, &P(&json!({"backdrop": "grid", "brightness": null})), "ground").unwrap();
    assert_eq!((light.name.as_str(), brightness), ("Studio", Brightness::Auto));
    for params in [json!({"light": "moon"}), json!({"light": false}), json!({"brightness": 401})] {
        let why = render_light(&mut app, &P(&params), "ground").unwrap_err();
        assert_eq!(why.code, code::INVALID_PARAMS);
    }
    assert_eq!(app.object_light().name, "Daylight");
    assert_eq!(app.preview_light.brightness, Brightness::Manual(175.0));
}
