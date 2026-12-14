use super::*;
use map::FourCC;
use tags::defs::{default_record, encode};
use tags::repo::{Region, TagKey, TagSource};

fn graph() -> TagKey {
    TagKey::new(
        FourCC(*b"jmad"),
        r"halo3\objects\characters\masterchief\masterchief",
    )
}

fn text(label: &str) -> Val {
    Val::String(Str::Text(label.into()))
}

#[test]
fn campaign_rider_keeps_existing_slots_and_rebases_shared_and_cyclic_clips() {
    let def = def_of(graph().group).unwrap();
    let make = |path| default_record(def.child(path).unwrap());
    let mut dest = default_record(def);
    let mut source = default_record(def);
    let mut clip = make("animations");
    clip.set("static_pose", Val::Int(-1)).unwrap();
    clip.set("linked_animation_a", Val::Int(-1)).unwrap();
    clip.set("linked_animation_b", Val::Int(-1)).unwrap();
    clip.set("name", text("original")).unwrap();
    rows(&mut dest, "animations").unwrap().push(clip.clone());
    for (g, n) in [(&mut dest, "first"), (&mut source, "second")] {
        let mut screen = make("blend_screens");
        screen.set("name", text(n)).unwrap();
        rows(g, "blend_screens").unwrap().push(screen);
        let mut resource = make("data_resources");
        resource
            .set("load_flag", Val::Int(if n == "first" { 1 } else { 2 }))
            .unwrap();
        rows(g, "data_resources").unwrap().push(resource);
    }
    for (name, linked) in [("idle", 1), ("enter", 0), ("unused", -1)] {
        let mut a = clip.clone();
        a.set("name", text(name)).unwrap();
        a.set("linked_animation_b", Val::Int(linked)).unwrap();
        rows(&mut source, "animations").unwrap().push(a);
    }
    for label in ["driver", "other"] {
        let mut mode = make("modes");
        mode.set("name", text(label)).unwrap();
        let mut class = make("modes.classes");
        let mut ty = make("modes.classes.types");
        let mut action = make("modes.classes.types.actions");
        action.set("graph_index", Val::Int(-1)).unwrap();
        ty.set("actions", Val::Block(vec![action.clone(), action]))
            .unwrap();
        class.set("types", Val::Block(vec![ty])).unwrap();
        mode.set("classes", Val::Block(vec![class])).unwrap();
        rows(&mut source, "modes").unwrap().push(mode);
    }
    let mut wanted = BTreeSet::from(["driver".into()]);
    supplement(&mut dest, &source, &mut wanted).unwrap();
    assert!(wanted.is_empty());
    let tag = encode(def, graph(), &dest, Region::Metadata).unwrap();
    let reread = decode(def, &tag).unwrap();
    assert_eq!(block(&reread, "modes").unwrap().len(), 1);
    assert_eq!(block(&reread, "animations").unwrap().len(), 3);
    assert_eq!(reread.at("animations[0].name"), Some(&text("original")));
    for action in 0..2 {
        assert_eq!(
            reread.at(&format!(
                "modes[0].classes[0].types[0].actions[{action}].animation_index"
            )),
            Some(&Val::Int(1))
        );
    }
    assert_eq!(
        reread.at("animations[1].linked_animation_b"),
        Some(&Val::Int(2))
    );
    assert_eq!(
        reread.at("animations[2].linked_animation_b"),
        Some(&Val::Int(1))
    );
    assert_eq!(
        reread.at("animations[1].resource_index"),
        Some(&Val::Int(1))
    );
    assert_eq!(reread.bytes("animations[2].@0x12", 1), Some(vec![1]));
}

#[test]
#[ignore = "reads Sierra 117 and an installed Warthog graph under H2_TAGS"]
fn campaign_rider_can_drive_with_the_sierra_graph_and_retains_its_pelican_modes() {
    let root = std::path::PathBuf::from(std::env::var_os("H2_TAGS").unwrap());
    let mut repo = TagRepo::open(&root).unwrap();
    let level = level_store::LevelEntry::read_in(Game::Halo3, &root, "010_jungle")
        .unwrap()
        .unwrap();
    let mut tag = level_store::View::new(&mut repo, &level.variants)
        .read(&graph())
        .unwrap()
        .unwrap();
    let def = def_of(tag.key.group).unwrap();
    let old = decode(def, &tag).unwrap();
    complete(
        &root,
        &mut tag,
        BTreeSet::from(["warthog_d".into(), "warthog_p".into(), "warthog_g".into()]),
    )
    .unwrap();
    let build = decode(def, &tag).unwrap();
    let modes = block(&build, "modes").unwrap();
    let clips = block(&build, "animations").unwrap();
    for table in ["modes", "animations", "data_resources", "nodes"] {
        let before = block(&old, table).unwrap();
        assert_eq!(before, &block(&build, table).unwrap()[..before.len()]);
    }
    for label in [
        "warthog_d",
        "warthog_p",
        "warthog_g",
        "pelican_p_l05",
        "pelican_p_r05",
    ] {
        let mode = modes
            .iter()
            .find(|r| r.get("name") == Some(&text(label)))
            .unwrap_or_else(|| panic!("missing {label}"));
        let mut found = 0;
        for class in block(mode, "classes").unwrap() {
            for ty in block(class, "types").unwrap() {
                for action in block(ty, "actions").unwrap() {
                    let Some(Val::Int(i)) = action.get("animation_index") else {
                        panic!()
                    };
                    if *i < 0 {
                        continue;
                    }
                    let Some(Val::Int(index)) = clips[*i as usize].get("resource_index") else {
                        panic!()
                    };
                    let resource = &block(&build, "data_resources").unwrap()[*index as usize];
                    let Some(Val::Raw(tags::defs::RawVal::Res(raw))) = resource.get("data") else {
                        panic!()
                    };
                    assert!(repo.has_raw(raw), "{label} clip {i} resource {index}");
                    found += 1;
                }
            }
        }
        assert!(found > 0, "{label} has no playable actions");
    }
}
