//! The store, porting, the merged list and the Live refresh, on invented
//! files, fake guest memory and fake Live answers. The bundles are real
//! format 2 files (`variants::portable`) with compiled scripts.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use content_hash::Sha256;
use variants::ext::{Mode, Script};
use variants::portable::Bundle;
use variants::save::{RUNTIME_KEY, SaveStore, encode_file, encode_meta};
use variants::{GameType, GameVariant, SettingId};

use super::inject;
use super::port::{self, PortScript};
use super::store::{Origin, Store};
use crate::community_variants::{self as cv, Group, Mem, NewEntry};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("h2-game-variants-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn prefix(h: &Sha256) -> [u8; 8] {
    let mut p = [0; 8];
    p.copy_from_slice(&h.0[..8]);
    p
}

/// A Slayer script of its own, scoring `k` a kill.
fn ir(k: u32) -> Vec<u8> {
    let src = format!(
        "rules \"Score {k}\" 1\ntype slayer\n\non kill(victim, killer) {{ if killer != none {{ score(killer, {k}) }} }}\n"
    );
    ::rules::compile(&src).unwrap().encode()
}

/// A Slayer record named `name` with score `score`.
fn record(name: &str, score: i32) -> GameVariant {
    let mut v = GameVariant::blank(GameType::Slayer);
    v.set_name(name).unwrap();
    v.set(SettingId(2), score).unwrap();
    v
}

/// `record(name, score)` as a bundle, carrying `blob` when given.
fn bundle(name: &str, score: i32, blob: Option<Vec<u8>>) -> Bundle {
    let script = blob.map_or(PortScript::Builtin, PortScript::Ir);
    variants::portable::port(&record(name, score), None, Some("Made by a player"), script).unwrap()
}

/// `v` with its block naming script `h`.
fn naming(mut v: GameVariant, h: &Sha256) -> GameVariant {
    let mut e = v.ext();
    e.script = Script {
        mode: Mode::Rules,
        prefix: prefix(h),
        options: 0,
    };
    v.set_ext(&e).unwrap();
    v
}

#[test]
fn the_store_reads_its_folders_and_indexes_scripts_by_prefix() {
    let root = tmp("open");
    let (ir_a, ir_b) = (ir(1), ir(2));
    let (ha, hb) = (Sha256::of(&ir_a), Sha256::of(&ir_b));
    let a = bundle("Imported", 10, Some(ir_a.clone()));
    std::fs::write(root.join("a.h2variant"), a.canonical()).unwrap();
    std::fs::write(root.join("junk.h2variant"), "not json").unwrap();
    // A Live game type's folder, by its hash and the position it was
    // fetched at; its presets carry their IR.
    let live = root.join(format!("live/{hb}-3"));
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("00-Pro.h2variant"), bundle("Pro", 20, Some(ir_b.clone())).canonical()).unwrap();
    // A file loose in live/ and a folder put_live was writing are not read.
    std::fs::write(root.join("live/old.h2variant"), bundle("Old", 5, None).canonical()).unwrap();
    std::fs::create_dir_all(root.join(format!("live/{hb}-4.part"))).unwrap();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join(format!("scripts/{ha}.ir")), b"tampered").unwrap();

    let (s, lines) = Store::open(&root);
    assert_eq!(s.entries().len(), 2, "{lines:?}");
    assert_eq!(s.entries()[0].origin, Origin::Imported);
    assert_eq!(s.entries()[1].origin, Origin::Live);
    assert_eq!(s.live_position(&hb), Some(3));
    assert_eq!(s.live_position(&ha), None);
    assert!(lines.iter().any(|l| l.contains("junk.h2variant")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("not its name")), "{lines:?}");
    assert_eq!(s.script(prefix(&ha)), Some(ir_a.as_slice()));
    assert_eq!(s.script(prefix(&hb)), Some(ir_b.as_slice()));
    assert_eq!(s.entries()[1].hash, Some(hb));
    assert_eq!(s.script([0; 8]), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_live_folder_holding_another_script_is_not_held_whole() {
    let root = tmp("open-other");
    let (ir_a, ir_b) = (ir(1), ir(2));
    let hb = Sha256::of(&ir_b);
    let live = root.join(format!("live/{hb}-3"));
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("00-Pro.h2variant"), bundle("Pro", 20, Some(ir_b)).canonical()).unwrap();
    std::fs::write(live.join("01-Other.h2variant"), bundle("Other", 20, Some(ir_a)).canonical()).unwrap();
    let (s, lines) = Store::open(&root);
    assert_eq!(s.entries().len(), 1);
    assert!(lines.iter().any(|l| l.contains("01-Other") && l.contains("not game type")), "{lines:?}");
    // The next refresh fetches it again.
    assert_eq!(s.live_position(&hb), None);
    let _ = std::fs::remove_dir_all(&root);
}

/// A save directory as the game writes one, holding `v`.
fn write_save(saves: &std::path::Path, dir: &str, v: &GameVariant) -> PathBuf {
    let d = saves.join(dir);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("SaveMeta.xbx"), encode_meta(&format!("Slayer: {}", v.name()))).unwrap();
    let file = d.join("Slayer");
    std::fs::write(&file, encode_file(v, &RUNTIME_KEY)).unwrap();
    file
}

#[test]
fn saved_variants_port_once_and_the_saves_are_left_alone() {
    let root = tmp("port");
    let saves_root = root.join("UDATA");
    let store_root = root.join("game-variants");
    let a = write_save(&saves_root, "AAAA", &record("Fast", 25));
    let b = write_save(&saves_root, "BBBB", &record("Faster", 50));
    // A record naming a script whose IR the save does not have.
    let scripted = naming(record("Scripted", 5), &Sha256::of(b"x"));
    write_save(&saves_root, "CCCC", &scripted);
    let before = (std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    let saves = SaveStore::new(&saves_root, None);

    let (mut s, _) = Store::open(&store_root);
    let report = port::port_saves(&mut s, &saves, &PortScript::Builtin);
    assert_eq!(report.ported, 2, "{report:?}");
    assert_eq!(report.skipped, 0);
    assert_eq!(report.refused.len(), 1, "{report:?}");
    assert_eq!(report.refused[0].0, "Scripted");
    assert!(report.line().contains("ported 2"), "{}", report.line());
    assert_eq!(s.entries().len(), 2);
    assert!(s.entries().iter().all(|e| e.origin == Origin::Ported));
    // The sources are only read.
    assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), before);

    // The next boot: the bundles are on disk, nothing is ported again.
    let (mut again, _) = Store::open(&store_root);
    assert_eq!(again.entries().len(), 2);
    let report = port::port_saves(&mut again, &saves, &PortScript::Builtin);
    assert_eq!((report.ported, report.skipped), (0, 2), "{report:?}");

    // A save edited since is a new source.
    write_save(&saves_root, "AAAA", &record("Fast", 30));
    let report = port::port_saves(&mut again, &saves, &PortScript::Builtin);
    assert_eq!((report.ported, report.skipped), (1, 1), "{report:?}");

    // `builtin` attaches the engine's built-in script.
    let (mut fresh, _) = Store::open(&root.join("other"));
    let report = port::port_saves(&mut fresh, &saves, &PortScript::Builtin);
    assert!(report.ported >= 2, "{report:?}");
    let slayer = crate::rules_builtins::builtins()
        .iter()
        .find(|b| b.engine == 2)
        .unwrap();
    assert!(fresh.entries().iter().all(|e| e.hash == Some(slayer.id)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn newly_created_and_legacy_script_saves_keep_their_settings_through_port_and_reopen() {
    use variants::save::{CONTENT_TYPES, XbeNames};
    let root = tmp("script-save");
    let names = XbeNames {
        file_names: (0..CONTENT_TYPES).map(|i| format!("type{i}")).collect(),
        labels: (0..CONTENT_TYPES).map(|i| format!("Label {i}")).collect(),
    };
    let saves = SaveStore::new(root.join("saves"), Some(names));
    let ir = ::rules::compile(::rules::builtin::SLAYER).unwrap();
    let options = [("kill_points".into(), ::rules::ir::OptionValue::Int(3))];
    let mut made = variants::portable::record_for_named(&ir, "My rules", &options).unwrap();
    assert_eq!(made.game_type(), GameType::Script);
    made.set(SettingId(2), 35).unwrap();
    made.set_ext(&variants::ext::Ext { gravity: 75, ..made.ext() }).unwrap();
    saves.create(&made).unwrap();

    let mut legacy = GameVariant::stock(GameType::Slayer).unwrap();
    legacy.set_name("Old rules").unwrap();
    legacy.set_ext(&made.ext()).unwrap();
    saves.create(&legacy).unwrap();

    let store_root = root.join("game-variants");
    let (mut store, _) = Store::open(&store_root);
    let report = port::port_saves(&mut store, &saves, &PortScript::Builtin);
    assert_eq!(report.ported, 2, "{report:?}");
    let (reopened, lines) = Store::open(&store_root);
    assert!(lines.is_empty(), "{lines:?}");
    for saved in [&made, &legacy] {
        let entry = reopened.entries().iter().find(|e| e.bundle.name == saved.name()).unwrap();
        assert_eq!(entry.bundle.engine, saved.game_type().engine());
        assert_eq!(entry.bundle.game_type, ir.header.game_type.row().label);
        assert_eq!(entry.record, *saved.bytes());
        assert_eq!(entry.bundle.ir().unwrap(), Some(ir.encode()));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Sparse little-endian memory; unwritten bytes read as missing.
#[derive(Default)]
struct Fake(HashMap<u32, u8>);
impl Mem for Fake {
    fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
        for (i, b) in out.iter_mut().enumerate() {
            match self.0.get(&(addr + i as u32)) {
                Some(v) => *b = *v,
                None => return false,
            }
        }
        true
    }
    fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
        for (i, b) in data.iter().enumerate() {
            self.0.insert(addr + i as u32, *b);
        }
        true
    }
}

const GOOF: u32 = 0x8000_0000;
const OLD: u32 = 0x8000_1000;
/// `goof +0x28`: the built-ins' count and address.
const BUILTINS: u32 = 0x28;
const ENTRIES: u32 = cv::DATA_BASE + 0x2000;
const OPTIONS: u32 = 0x8100_0000;

/// A goof tag with `n` invented retail entries.
fn world(n: u32) -> Fake {
    let mut m = Fake::default();
    m.wr(GOOF, &[0; 0x100]);
    for i in 0..n {
        let e: Vec<u8> = [0x0100_0000 + i, i % 7, 0, 0, i]
            .iter()
            .flat_map(|w: &u32| w.to_le_bytes())
            .collect();
        m.wr(OLD + i * 0x14, &e);
    }
    m.set_u32(GOOF + BUILTINS, n);
    m.set_u32(GOOF + BUILTINS + 4, OLD);
    m
}

fn store_of(names: &[&str]) -> Store {
    let mut s = Store::in_memory();
    for (k, name) in names.iter().enumerate() {
        s.add(Origin::Live, bundle(name, 10, Some(ir(k as u32 + 1)))).unwrap();
    }
    s
}

/// The listing is process-wide, so checks that depend on changing it are here.
#[test]
fn the_merged_block_holds_retail_community_and_store_entries() {
    // A community entry for each listed script, as `cv::entries` makes them.
    let listed = ::rules::builtin::LISTED.len();
    let community: Vec<NewEntry> = (0..listed)
        .map(|i| NewEntry {
            name_id: cv::name_id(i),
            list_type: 0,
            pairs: vec![(2, 25)],
            description: cv::DESCRIPTION_BASE + i as u32,
        })
        .collect();
    let offered: HashMap<u32, Vec<i32>> = [(2, vec![10, 25])].into_iter().collect();

    // A value the editor does not offer leaves the variant out, by name.
    let mut s = store_of(&["Tag", "Hunt"]);
    s.add(Origin::Imported, bundle("Odd", 7, None)).unwrap();
    let (stored, lines) = inject::entries(&s, &offered, 101, []);
    assert_eq!(stored.len(), 2);
    assert!(lines.iter().any(|l| l.contains("Odd") && l.contains("does not offer")), "{lines:?}");
    assert_eq!(stored[0].name_id, inject::name_id(0));
    assert_eq!(stored[1].name_id, inject::name_id(1));
    assert_eq!(stored[0].pairs, [(2, 10)]);
    assert_eq!(stored[0].list_type, 0, "Slayer is list type 0");
    assert_eq!(stored[0].description, inject::DESCRIPTION_BASE);

    let mut m = world(39);
    let groups = [
        Group {
            entries: &community,
            start: cv::DATA_BASE,
            end: ENTRIES,
        },
        Group {
            entries: &stored,
            start: super::PAIRS_BASE,
            end: super::PAIRS_BASE + super::PAIRS_SIZE,
        },
    ];
    let merged = cv::extend_with(&mut m, GOOF, &groups, ENTRIES).unwrap();
    assert_eq!(merged.added, [listed, 2]);
    assert_eq!(merged.over, 0);
    let n = m.u32(GOOF + BUILTINS).unwrap() as usize;
    assert_eq!(n, 39 + listed + 2);
    assert_eq!(m.u32(GOOF + BUILTINS + 4), Some(ENTRIES));
    let at = |i: usize| ENTRIES + i as u32 * 0x14;
    assert_eq!(m.u32(at(0)), Some(0x0100_0000), "retail first, unchanged");
    assert_eq!(m.u32(at(39)), Some(cv::name_id(0)), "then the community's");
    let first = at(39 + listed);
    assert_eq!(m.u32(first), Some(inject::name_id(0)), "then the store's");
    assert_eq!(m.u32(first + 12), Some(super::PAIRS_BASE));
    assert_eq!(m.u32(super::PAIRS_BASE), Some(2));
    assert_eq!(m.u32(super::PAIRS_BASE + 4), Some(10));
    // Again: already merged.
    assert_eq!(cv::extend_with(&mut m, GOOF, &groups, ENTRIES), Some(cv::Merged::default()));

    // The strings and the description numbers.
    assert_eq!(inject::text(inject::name_id(0)).as_deref(), Some("Tag \u{e007}"));
    assert_eq!(inject::text(inject::description_id(1)).as_deref(), Some("Made by a player"));
    assert_eq!(inject::text(inject::name_id(5)), None);
    assert_eq!(inject::description_for(inject::DESCRIPTION_BASE + 1), Some(inject::description_id(1)));
    assert_eq!(inject::description_for(93), None, "the community's last");
    assert!(inject::text(inject::description_for(100).unwrap()).is_some());
    assert_eq!(cv::description_answer(0x002c_a1fd, 95), Some(inject::description_id(1)));

    // At the start: a variant built from the "Tag" entry gets its block.
    let mut built = GameVariant::blank(GameType::Slayer);
    built.set_name("Tag \u{e007}").unwrap();
    built.set(SettingId(2), 10).unwrap();
    let rec = OPTIONS + crate::variant_ext::OPTIONS_VARIANT;
    m.wr(rec, built.bytes());
    let line = inject::apply_block(&mut m, OPTIONS).expect("ours");
    assert!(line.contains("Tag"), "{line}");
    let mut block = [0u8; variants::ext::LEN];
    assert!(m.rd(rec + variants::ext::AT as u32, &mut block));
    let want: [u8; variants::ext::LEN] = s.entries()[0].record
        [variants::ext::AT..variants::ext::AT + variants::ext::LEN]
        .try_into()
        .unwrap();
    assert_eq!(block, want);
    assert_eq!(variants::ext::Ext::in_effect(&block).script.mode, Mode::Rules);
    assert_eq!(inject::apply_block(&mut m, OPTIONS), None, "already there");
    // Another variant of the same name on another engine is not ours.
    let mut other = built.clone();
    other.set_game_type(GameType::King);
    m.wr(rec, other.bytes());
    assert_eq!(inject::apply_block(&mut m, OPTIONS), None);

    // Both records share a goof loader. Their menu names still select
    // distinct records, even when the name fills the UTF-16 field.
    let long = "Long shared store variant name!";
    let src = format!("rules \"{long}\" 1\ntype slayer\nuses slayer\nsettings {{ score_limit = 10 }}\n");
    let ir = ::rules::compile(&src).unwrap();
    let source = variants::portable::from_script(&ir, None, &[]).unwrap();
    let script = source.variant().unwrap();
    assert_eq!(script.game_type(), GameType::Script);
    let retail = Bundle::new(&record(long, 10), long, "", None).unwrap();
    let mut both = Store::in_memory();
    both.add(Origin::Imported, retail).unwrap();
    both.add(Origin::Imported, variants::portable::read(&source.canonical()).unwrap()).unwrap();
    let (rows, omitted) = inject::entries(&both, &offered, 2, []);
    assert!(omitted.is_empty(), "{omitted:?}");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].list_type, rows[1].list_type);
    let display = inject::text(rows[1].name_id).unwrap();
    assert!(display.ends_with(&format!(" 2 {}", inject::ICON)));
    let mut template = GameVariant::stock(GameType::Slayer).unwrap();
    template.set_name(&display).unwrap();
    template.set(SettingId(2), 10).unwrap();
    let mut mem = guest_layout::memory::FlatMemory::new(0, variants::record::RECORD_SIZE);
    guest_layout::GuestMemory::write(&mut mem, 0, template.bytes()).unwrap();
    assert!(inject::restore_listed(&mut mem, 0).unwrap());
    assert!(!inject::restore_listed(&mut mem, 0).unwrap());
    let mut restored = template.to_bytes();
    guest_layout::GuestMemory::read(&mem, 0, &mut restored).unwrap();
    assert!(restored[variants::record::TYPE_AREA].iter().all(|&b| b == 0));
    let restored = GameVariant::from_bytes(&restored).unwrap();
    assert_eq!(restored.game_type(), GameType::Script);
    assert_eq!(restored.ext_block(), script.ext_block());
    assert_eq!(restored.get(SettingId(2)), Some(10));
    assert_eq!(restored.name(), display);

    // 101 built-ins at most: the store's past it are left out.
    let names: Vec<String> = (0..60).map(|i| format!("V{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let many = store_of(&names);
    let (stored, _) = inject::entries(&many, &offered, 101, []);
    assert_eq!(stored.len(), 60);
    let mut m = world(39);
    let groups = [
        Group {
            entries: &community,
            start: cv::DATA_BASE,
            end: ENTRIES,
        },
        Group {
            entries: &stored,
            start: super::PAIRS_BASE,
            end: super::PAIRS_BASE + super::PAIRS_SIZE,
        },
    ];
    let merged = cv::extend_with(&mut m, GOOF, &groups, ENTRIES).unwrap();
    assert_eq!(merged.added, [listed, 101 - 39 - listed]);
    assert_eq!(merged.over, 60 - (101 - 39 - listed));
    assert_eq!(m.u32(GOOF + BUILTINS), Some(101));

    // After sign-in: the store's new variant is staged for the loader in
    // place, numbered after the listed ones; the listed ones are not
    // staged again.
    const LIST: u32 = 0x8200_0000;
    let (_, _) = inject::entries(&s, &offered, 101, []);
    let mut m = world(39);
    let groups = [Group { entries: &stored[..2], start: super::PAIRS_BASE, end: super::PAIRS_BASE + super::PAIRS_SIZE }];
    cv::extend_with(&mut m, GOOF, &groups, ENTRIES).unwrap();
    m.set_u32(crate::tweakers::BUILTIN_LIST, LIST);
    m.set_u32(LIST, 41);
    let store = crate::game_variants::store::Store::in_memory();
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &store, &offered).is_none(), "an empty store adds nothing");
    let mut late = store_of(&["Tag", "Hunt"]);
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &late, &offered).is_none(), "both are listed");
    assert!(cv::plan_append(&mut m, OLD, ENTRIES, &late, &offered).is_none(), "a goof the load did not extend");
    late.add(Origin::Live, bundle("Late", 10, Some(self::ir(9)))).unwrap();
    let plan = cv::plan_append(&mut m, GOOF, ENTRIES, &late, &offered).expect("Late is new");
    assert_eq!(plan.entries, 1);
    assert_eq!(plan.listed[0].display, "Late \u{e007}");
    // The stand-in goof: the loaded header, its built-ins just Late's.
    assert_eq!(m.u32(plan.goof + BUILTINS), Some(1));
    let entry = m.u32(plan.goof + BUILTINS + 4).unwrap();
    assert_eq!(m.u32(entry), Some(inject::name_id(2)), "after Tag and Hunt");
    assert_eq!(m.u32(entry + 16), Some(inject::DESCRIPTION_BASE + 2));
    assert_eq!(m.u32(entry + 12), Some(cv::APPEND_BASE));
    assert_eq!((m.u32(cv::APPEND_BASE), m.u32(cv::APPEND_BASE + 4)), (Some(2), Some(10)));
    assert_eq!(m.u32(GOOF + BUILTINS + 4), Some(ENTRIES), "the loaded goof is untouched");
    assert_eq!(inject::text(inject::name_id(2)), None, "not listed until committed");
    inject::commit_more(plan.listed);
    assert_eq!(inject::text(inject::name_id(2)).as_deref(), Some("Late \u{e007}"));
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &late, &offered).is_none(), "listed now");
    // A full content list takes none.
    late.add(Origin::Live, bundle("Later", 10, Some(self::ir(10)))).unwrap();
    m.set_u32(LIST, 101);
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &late, &offered).is_none());

    // A store variant is listed by its bundle's id, not its name: "Rush
    // Pro", with Rush's engine and block, is not Rush, and is appended.
    let rush = store_of(&["Rush"]);
    let (_, _) = inject::entries(&rush, &offered, 101, []);
    let mut both = store_of(&["Rush"]);
    both.add(Origin::Live, bundle("Rush Pro", 10, Some(self::ir(1)))).unwrap();
    let (a, b) = (both.entries()[0].record, both.entries()[1].record);
    let (a, b) = (GameVariant::from_bytes(&a).unwrap(), GameVariant::from_bytes(&b).unwrap());
    assert_eq!((a.game_type(), a.ext_block()), (b.game_type(), b.ext_block()), "same engine and block");
    m.set_u32(LIST, 41);
    let plan = cv::plan_append(&mut m, GOOF, ENTRIES, &both, &offered).expect("Rush Pro is new");
    assert_eq!(plan.entries, 1);
    assert_eq!(plan.listed[0].display, "Rush Pro \u{e007}");
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &rush, &offered).is_none(), "Rush itself is listed");
}

#[test]
fn append_skips_a_listed_builtin_only_when_name_and_full_script_hash_match() {
    const LIST: u32 = 0x8200_0000;
    let offered = HashMap::new();
    let (mut community, _) = cv::entries(&offered);
    community.retain(|entry| cv::text(entry.name_id).as_deref() == Some("Gun Game \u{e006}"));
    assert_eq!(community.len(), 1);
    let mut m = world(0);
    assert_eq!(cv::extend_builtins(&mut m, GOOF, &community, cv::DATA_BASE, ENTRIES), Some(true));
    m.set_u32(crate::tweakers::BUILTIN_LIST, LIST);
    m.set_u32(LIST, 1);

    let source = ::rules::builtin::GUN_GAME;
    let gun_game = ::rules::compile(source).unwrap();
    let builtin = cv::listed_named("Gun Game").unwrap();
    assert_eq!(builtin.script_hash, Some(gun_game.id()));
    let copy = variants::portable::from_script(&gun_game, Some(source), &[]).unwrap();
    let mut store = Store::in_memory();
    assert!(store.add(Origin::Live, copy).unwrap());
    assert!(cv::plan_append(&mut m, GOOF, ENTRIES, &store, &offered).is_none());
    assert_eq!(m.u32(LIST), Some(1));

    let revised_source = source.replace("suicide_demotes: bool = true", "suicide_demotes: bool = false");
    let revised = ::rules::compile(&revised_source).unwrap();
    assert_ne!(gun_game.id(), revised.id());
    let different_script = variants::portable::from_script(&revised, Some(&revised_source), &[]).unwrap();
    assert!(store.add(Origin::Live, different_script).unwrap());
    let plan = cv::plan_append(&mut m, GOOF, ENTRIES, &store, &offered).unwrap();
    assert_eq!(plan.entries, 1);
    assert_eq!(plan.listed[0].display, "Gun Game \u{e007}");
    assert_eq!(m.u32(LIST).unwrap() as usize + plan.entries, 2);

    let preset_source = format!("{source}\npreset \"Gun Game Pro\" {{\n    suicide_demotes = false\n}}\n");
    let presets = ::rules::lang::diagnose(&preset_source).presets;
    let preset = variants::game_type::from_preset(&gun_game, Some(&preset_source), &presets[0]).unwrap();
    assert!(store.add(Origin::Live, preset).unwrap());
    let plan = cv::plan_append(&mut m, GOOF, ENTRIES, &store, &offered).unwrap();
    assert_eq!(plan.entries, 2);
    assert_eq!(plan.listed[1].display, "Gun Game Pro \u{e007}");
}

#[test]
fn an_append_that_does_not_fit_its_page_writes_nothing() {
    const PAGE: u32 = 0x8300_0000;
    let entry = |n: usize| NewEntry {
        name_id: inject::name_id(0),
        list_type: 1,
        pairs: (0..n as u32).map(|s| (s, 1)).collect(),
        description: inject::DESCRIPTION_BASE,
    };
    // Two entries of 0x80 bytes of pairs each, a page of 0x100: the pairs
    // fit, their entries and the header do not.
    let batch = [entry(16), entry(16)];
    let mut m = world(1);
    let before = m.0.clone();
    assert_eq!(cv::stage_append(&mut m, GOOF, &batch, PAGE, 0x100), None);
    assert_eq!(m.0, before, "nothing written, not even the pairs that fit");
    // Pairs past the page on their own: nothing either.
    assert_eq!(cv::stage_append(&mut m, GOOF, &[entry(64)], PAGE, 0x100), None);
    assert_eq!(m.0, before);
    // Room for all of it: written, the header last, inside the page.
    let head = cv::stage_append(&mut m, GOOF, &batch, PAGE, 0x200).expect("fits");
    assert!(head + 0x30 <= PAGE + 0x200);
    assert_eq!(m.u32(head + BUILTINS), Some(2));
    assert_eq!(m.u32(PAGE + 0x80), Some(0), "the second entry's pairs, setting 0 first");
}

#[test]
fn names_fit_the_record_and_end_with_the_icon() {
    let long = inject::display_name("A very long game variant name indeed, too long");
    assert!(long.ends_with(" \u{e007}"));
    assert!(long.encode_utf16().count() <= variants::record::MAX_NAME_UNITS);
    let field = inject::name_field("Tag \u{e007}");
    assert_eq!(&field[..2], &[b'T', 0]);
    assert_eq!(&field[8..10], &0xe007u16.to_le_bytes());
    assert!(field[10..].iter().all(|b| *b == 0));
}

/// Game type `blob` as Live lists it, published at `position` with
/// `presets`. Read from JSON, as the server sends it.
fn game_type(name: &str, blob: &[u8], position: u64, presets: &[&str]) -> live_proto::rules::ScriptSummary {
    serde_json::from_value(serde_json::json!({
        "hash": Sha256::of(blob).to_string(),
        "name": name,
        "version": 1,
        "author": "9000000000000001",
        "gamertag": "Alex",
        "saved_at": "2026-12-16T00:00:00Z",
        "position": position,
        "presets": presets,
        "visibility": "public",
    }))
    .unwrap()
}

/// Live's preset files: by game type hash and preset name, a record of
/// that name carrying `blob`.
fn preset_files(blob: &[u8], presets: &[(&str, i32)]) -> HashMap<(String, String), Vec<u8>> {
    let h = Sha256::of(blob).to_string();
    presets
        .iter()
        .map(|(name, score)| {
            let file = bundle(name, *score, Some(blob.to_vec())).canonical().into_bytes();
            ((h.clone(), name.to_string()), file)
        })
        .collect()
}

#[test]
fn the_live_refresh_keeps_each_game_types_presets_as_last_published() {
    use live_hle::game_variants::FetchError;
    use std::cell::RefCell;
    let root = tmp("live");
    let (a, b) = (ir(4), ir(5));
    let (ha, hb) = (Sha256::of(&a), Sha256::of(&b));
    let (s, _) = Store::open(&root);
    let s = Mutex::new(s);
    let mut files = preset_files(&a, &[("Pro", 10), ("Team Slayer", 20)]);
    // A file carrying another game type's script is left out.
    files.extend(
        preset_files(&ir(9), &[("Wrong", 30)])
            .into_values()
            .map(|f| ((ha.to_string(), "Wrong".to_string()), f)),
    );
    // A game type with no presets: its own variant, named by its script.
    let c = ir(7);
    let hc = Sha256::of(&c);
    files.insert((hc.to_string(), String::new()), bundle("Bare", 40, Some(c.clone())).canonical().into_bytes());
    let asked = RefCell::new(Vec::new());
    let fetch = |h: &str, name: Option<&str>, _: Duration| {
        asked.borrow_mut().push(name.unwrap_or("(own)").to_string());
        files.get(&(h.to_string(), name.unwrap_or("").to_string())).cloned().ok_or(FetchError::NotFound)
    };
    let listed = vec![
        game_type("Tag", &a, 5, &["Pro", "Team Slayer", "Wrong"]),
        // A preset Live no longer has is left out; its game type is kept.
        game_type("Plain", &b, 6, &["Gone"]),
        game_type("Bare", &c, 7, &[]),
    ];
    super::refresh_from(&s, |_| Ok(listed.clone()), fetch);
    assert_eq!(*asked.borrow(), ["Pro", "Team Slayer", "Wrong", "Gone", "(own)"]);
    {
        let s = s.lock().unwrap();
        assert_eq!(s.entries().len(), 3);
        assert!(s.entries().iter().all(|e| e.origin == Origin::Live));
        assert_eq!(s.entries().iter().filter(|e| e.hash == Some(ha)).count(), 2);
        assert!(s.entries().iter().any(|e| e.hash == Some(hc) && e.bundle.name == "Bare"));
        assert_eq!(s.script(prefix(&ha)), Some(a.as_slice()));
        assert_eq!((s.live_position(&ha), s.live_position(&hb)), (Some(5), Some(6)));
        assert_eq!(s.live_position(&hc), Some(7));
    }
    // Saved as whole format 2 files in the game type's folder: the next
    // boot has them offline.
    let text = std::fs::read_to_string(root.join(format!("live/{ha}-5/00-Pro.h2variant"))).unwrap();
    let back = variants::portable::read(&text).unwrap();
    assert_eq!(back.ir().unwrap().as_deref(), Some(a.as_slice()));
    assert!(root.join(format!("live/{hb}-6")).is_dir());
    let (again, _) = Store::open(&root);
    assert_eq!(again.entries().len(), 3);
    assert_eq!(again.live_position(&ha), Some(5));
    let s = Mutex::new(again);

    // The same positions again: nothing is fetched.
    asked.borrow_mut().clear();
    super::refresh_from(&s, |_| Ok(listed.clone()), fetch);
    assert!(asked.borrow().is_empty());
    assert_eq!(s.lock().unwrap().entries().len(), 3);

    // Republished with one preset, the other game type gone from the list:
    // the old folders and their presets leave, the new one takes their place.
    let listed = vec![game_type("Tag", &a, 9, &["Pro"])];
    super::refresh_from(&s, |_| Ok(listed.clone()), fetch);
    {
        let s = s.lock().unwrap();
        assert_eq!(s.entries().len(), 1);
        assert_eq!(s.entries()[0].bundle.name, "Pro");
        assert_eq!((s.live_position(&ha), s.live_position(&hb)), (Some(9), None));
        assert_eq!(s.live_position(&hc), None);
    }
    assert!(root.join(format!("live/{ha}-9/00-Pro.h2variant")).is_file());
    assert!(!root.join(format!("live/{ha}-5")).exists());
    assert!(!root.join(format!("live/{hb}-6")).exists());

    // A fetch that fails keeps the copy the store had, to fetch next time.
    let listed = vec![game_type("Tag", &a, 10, &["Pro"])];
    super::refresh_from(&s, |_| Ok(listed.clone()), |_, _, _| Err(FetchError::Server("down".into())));
    assert_eq!(s.lock().unwrap().entries().len(), 1);
    assert_eq!(s.lock().unwrap().live_position(&ha), Some(9));
    assert!(root.join(format!("live/{ha}-9")).is_dir());

    // Offline: the store keeps what it had.
    super::refresh_from(&s, |_| Err(FetchError::Offline), |_, _, _| Err(FetchError::NotFound));
    assert_eq!(s.lock().unwrap().entries().len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// The browser's refresh: reads that answer "not yet" are asked again at
/// the next step, never waited on, and the store ends as the blocking
/// refresh leaves it, in memory.
#[test]
fn a_stepped_live_refresh_asks_again_until_answered_and_fills_an_in_memory_store() {
    use live_hle::game_variants::FetchError;
    use std::cell::Cell;
    let blob = ir(6);
    let h = Sha256::of(&blob);
    let s = Mutex::new(Store::in_memory());
    let listed = vec![game_type("Tag", &blob, 3, &["Pro", "Team Slayer"])];
    let files = preset_files(&blob, &[("Pro", 10), ("Team Slayer", 20)]);
    let (lists, fetches) = (Cell::new(0), Cell::new(0));
    let list = |w: Duration| {
        assert!(w.is_zero(), "a step never waits");
        lists.set(lists.get() + 1);
        if lists.get() < 3 { Err(FetchError::Timeout(0)) } else { Ok(listed.clone()) }
    };
    let fetch = |h: &str, name: Option<&str>, w: Duration| {
        assert!(w.is_zero(), "a step never waits");
        fetches.set(fetches.get() + 1);
        if fetches.get() < 2 {
            Err(FetchError::Timeout(0))
        } else {
            files.get(&(h.to_string(), name.unwrap_or("").to_string())).cloned().ok_or(FetchError::NotFound)
        }
    };
    let mut r = super::Refresh::default();
    let mut steps = 0;
    while !r.step(&s, list, fetch) {
        steps += 1;
        assert!(steps < 10);
    }
    assert_eq!((lists.get(), fetches.get(), steps), (3, 3, 3));
    {
        let s = s.lock().unwrap();
        assert_eq!(s.entries().len(), 2);
        assert_eq!(s.script(prefix(&h)), Some(blob.as_slice()));
        assert_eq!(s.live_position(&h), Some(3));
    }

    // Again at the same position: listed, nothing fetched.
    let mut r = super::Refresh::default();
    while !r.step(&s, list, fetch) {}
    assert_eq!((lists.get(), fetches.get()), (4, 3));

    // Offline: done at once, nothing kept.
    let empty = Mutex::new(Store::in_memory());
    assert!(super::Refresh::default().step(&empty, |_| Err(FetchError::Offline), |_, _, _| Err(FetchError::NotFound)));
    assert!(empty.lock().unwrap().entries().is_empty());
}

#[test]
fn a_kept_game_variant_takes_its_map_suggestions_and_writes_them_to_its_file() {
    use super::suggest;
    use forge::files::variants::{Source, Suggestable};
    let castle = Suggestable {
        source: Source::Saved,
        map: "fixture".into(),
        file: "Castle".into(),
        name: "Castle".into(),
        base: Sha256::of(b"base"),
        id: Sha256::of(b"castle"),
    };
    let tower = Suggestable {
        name: "Tower".into(),
        file: "Tower".into(),
        id: Sha256::of(b"tower"),
        ..castle.clone()
    };
    let choices = [castle.clone(), tower.clone()];
    let ids = |list: &[&Suggestable]| list.iter().map(|c| c.id.to_string()).collect::<Vec<_>>();
    // A pick is the suggestions, in the order picked; an unknown id or too
    // many is refused by name.
    let picked = suggest::suggestions(&choices, &ids(&[&tower, &castle])).unwrap();
    assert_eq!(picked.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Tower", "Castle"]);
    assert_eq!(picked[0].base, castle.base.to_string());
    assert!(suggest::suggestions(&choices, &["0".repeat(64)]).unwrap_err().contains("no map variant"));
    assert!(suggest::suggestions(&choices, &vec![castle.id.to_string(); 9]).unwrap_err().contains("at most 8"));

    let root = tmp("suggest");
    let a = bundle("Imported", 10, None);
    std::fs::write(root.join("a.h2variant"), a.canonical()).unwrap();
    let live_ir = ir(7);
    let live = root.join(format!("live/{}-1", Sha256::of(&live_ir)));
    std::fs::create_dir_all(&live).unwrap();
    let from_live = bundle("From Live", 20, Some(live_ir));
    std::fs::write(live.join("00-From.h2variant"), from_live.canonical()).unwrap();
    let (mut s, lines) = Store::open(&root);
    assert_eq!(s.entries().len(), 2, "{lines:?}");
    let new = s.set_maps(&a.id(), picked.clone()).unwrap();
    assert_ne!(new, a.id());
    // The entry and its own file hold the suggestions, the record untouched.
    let entry = s.entries().iter().find(|e| e.bundle.id() == new).unwrap();
    assert_eq!(entry.bundle.maps, picked);
    assert_eq!(entry.bundle.record_hex, a.record_hex);
    let (again, _) = Store::open(&root);
    let back = again.entries().iter().find(|e| e.bundle.id() == new).unwrap();
    assert_eq!(back.bundle.maps, picked);
    assert_eq!(again.entries().len(), 2, "the file was rewritten, not copied");
    // The same suggestions again change nothing; none clears them.
    assert_eq!(s.set_maps(&new, picked.clone()).unwrap(), new);
    assert_eq!(s.set_maps(&new, Vec::new()).unwrap(), a.id());
    // A Live preset and an id not kept are refused by name.
    assert!(s.set_maps(&from_live.id(), picked.clone()).unwrap_err().contains("Live preset"));
    assert!(s.set_maps(&"0".repeat(64), picked).unwrap_err().contains("kept here"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_boots_install_binds_its_store_and_live_over_a_plan_registrys() {
    use std::sync::Arc;
    // The image build `h2 run` does first makes the lift's profile plans
    // (`boot::registration::profiles`): their install brings a Live client
    // that never signs in and no data root, before the boot's. A sign-in on
    // the boot's client used to fetch from the plan's (no session: "no
    // player is signed in to Live") into the plan's empty store.
    let live = || {
        live_hle::Hle::new(live_hle::LiveConfig {
            enabled: true,
            server_url: Some("https://live.example".into()),
            ..Default::default()
        })
        .unwrap()
    };
    let bound = super::Bound::new();
    let (plan, boot) = (live(), live());
    let plan_store = Arc::new(Mutex::new(Store::in_memory()));
    assert!(bound.bind(Arc::clone(&plan_store), Some(Arc::clone(&plan)), false));
    let root = tmp("bound");
    let boot_store = Arc::new(Mutex::new(Store::open(&root).0));
    assert!(bound.bind(Arc::clone(&boot_store), Some(Arc::clone(&boot)), true));
    assert!(Arc::ptr_eq(&bound.live().unwrap(), &boot), "the boot's Live is the one read");
    assert!(Arc::ptr_eq(&bound.store(), &boot_store), "the boot's store is the one filled");
    // A plan made after the boot changes neither.
    assert!(!bound.bind(Arc::new(Mutex::new(Store::in_memory())), Some(Arc::clone(&plan)), false));
    assert!(Arc::ptr_eq(&bound.live().unwrap(), &boot));
    assert!(Arc::ptr_eq(&bound.store(), &boot_store));
    // The browser's one install, with no data root, binds what it brings.
    let browser = super::Bound::new();
    assert!(browser.bind(Arc::clone(&plan_store), Some(Arc::clone(&boot)), false));
    assert!(Arc::ptr_eq(&browser.live().unwrap(), &boot));
    let _ = std::fs::remove_dir_all(root);
}
