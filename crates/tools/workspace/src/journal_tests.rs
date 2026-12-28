//! A package's journal: the rows two patch lists differ by, the names, the
//! file, renaming, file rows with their bytes kept, and reverting.
use std::path::PathBuf;

use content::package::{Kind, Manifest, MapScope, Maps};

use crate::edit::{BlockLine, Op as BlockOp, SetLine};
use crate::journal::back::{Holds, State, unwind, wrote_since};
use crate::journal::{self, FieldRow, Journal, Note, Op, Row, diff_patches, name_of, plan_revert};
use crate::patches::Patch;

const BR: &str = "weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle";
const MAG: &str = "weap:objects\\weapons\\pistol\\magnum\\magnum";
const ROF: &str = "barrels[0].rounds_per_second.upper";

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("workspace-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn line(path: &str, from: f64, value: f64) -> SetLine {
    SetLine { path: path.into(), from: Some(from.into()), value: value.into() }
}

fn set(id: &str, tag: &str, lines: &[SetLine]) -> Patch {
    let mut p = Patch::set(id, tag, Maps::Scope(MapScope::All), lines[0].clone());
    p.set = lines.to_vec();
    p
}

fn no_files(_: &str) -> Option<String> {
    None
}

/// Record the rows `before` → `after` differ by, as a Save does.
fn save(dir: &std::path::Path, before: &[Patch], after: &[Patch]) -> journal::Change {
    journal::record(dir, "owner", "2026-12-16T14:02:00Z", Note::default(), diff_patches(before, after))
        .unwrap()
        .expect("rows")
}

#[test]
fn a_new_set_patch_is_field_rows_with_the_disc_and_no_before() {
    let after = [set("p-0001", BR, &[line(ROF, 8.0, 10.0)])];
    let rows = diff_patches(&[], &after);
    assert_eq!(
        rows,
        vec![Row::Field(FieldRow {
            patch: "p-0001".into(),
            key: BR.into(),
            field: ROF.into(),
            maps: Maps::Scope(MapScope::All),
            disc: Some(8.0.into()),
            before: None,
            after: Some(10.0.into()),
        })]
    );
    assert_eq!(name_of(&rows), format!("battle_rifle · {ROF} 8.0 → 10.0"));
}

#[test]
fn a_changed_line_has_its_before_and_an_unchanged_one_no_row() {
    let before = [set("p-0001", BR, &[line(ROF, 8.0, 10.0), line("spread", 0.5, 0.3)])];
    let after = [set("p-0001", BR, &[line(ROF, 8.0, 12.0), line("spread", 0.5, 0.3), line("zoom", 2.0, 3.0)])];
    let rows = diff_patches(&before, &after);
    assert_eq!(rows.len(), 2, "{rows:?}");
    let Row::Field(f) = &rows[0] else { panic!("{rows:?}") };
    assert_eq!((f.before.clone(), f.after.clone()), (Some(10.0.into()), Some(12.0.into())));
    assert_eq!(name_of(&rows), "battle_rifle · 2 fields");
}

#[test]
fn several_tags_are_counted_and_a_taken_out_line_has_no_after() {
    let before = [set("p-0001", BR, &[line(ROF, 8.0, 10.0)])];
    let after = [set("p-0002", MAG, &[line("ammo", 12.0, 24.0), line("zoom", 1.0, 2.0)])];
    let rows = diff_patches(&before, &after);
    assert_eq!(rows.len(), 3);
    let Row::Field(gone) = &rows[2] else { panic!() };
    assert_eq!((gone.patch.as_str(), gone.after.clone()), ("p-0001", None));
    assert_eq!(name_of(&rows), "2 tags · 3 fields");
}

#[test]
fn a_toggle_and_a_block_patch_are_whole_patch_rows() {
    let on = set("p-0001", BR, &[line(ROF, 8.0, 10.0)]);
    let mut off = on.clone();
    off.on = false;
    let rows = diff_patches(std::slice::from_ref(&on), std::slice::from_ref(&off));
    assert!(matches!(&rows[..], [Row::Patch(p)] if p.op == Op::Replace), "{rows:?}");
    assert_eq!(name_of(&rows), "battle_rifle · turned off");

    let block = Patch {
        block: vec![BlockLine { path: "barrels".into(), op: BlockOp::Add, like: Some(0), index: None, to: None }],
        set: Vec::new(),
        ..on.clone()
    };
    let rows = diff_patches(&[], &[block]);
    assert!(matches!(&rows[..], [Row::Patch(p)] if p.op == Op::Add));
    assert_eq!(name_of(&rows), "battle_rifle · block added");
}

#[test]
fn ids_count_up_and_a_package_with_no_journal_has_no_history() {
    let dir = temp("ids");
    assert!(journal::read(&dir).unwrap().changes.is_empty());
    let a = [set("p-0001", BR, &[line(ROF, 8.0, 10.0)])];
    let b = [set("p-0001", BR, &[line(ROF, 8.0, 11.0)])];
    assert_eq!(save(&dir, &[], &a).id, "c-0001");
    assert_eq!(save(&dir, &a, &b).id, "c-0002");
    assert!(journal::record(&dir, "owner", "t", Note::default(), Vec::new()).unwrap().is_none());
    let j = journal::read(&dir).unwrap();
    assert_eq!((j.format, j.changes.len()), (journal::FORMAT, 2));
    // Round trip: the file reads back to the same changes.
    let text = std::fs::read_to_string(journal::path(&dir)).unwrap();
    assert_eq!(journal::parse(&text).unwrap().changes, j.changes);
    let renamed = journal::rename(&dir, "c-0002", "  BR faster  ").unwrap();
    assert_eq!(renamed.name, "BR faster");
    assert_eq!(journal::read(&dir).unwrap().changes[1].name, "BR faster");
    assert!(journal::rename(&dir, "c-0009", "x").unwrap_err().contains("no change"));
    assert!(journal::rename(&dir, "c-0001", " ").is_err());
}

#[test]
fn a_later_format_is_refused() {
    let e = journal::parse("format: 2\nchanges: []\n").unwrap_err();
    assert!(e.contains("format 2"), "{e}");
}

#[test]
fn revert_puts_the_before_values_back_and_refuses_a_field_a_later_change_wrote() {
    let dir = temp("revert");
    let v0 = vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0)])];
    let v1 = vec![set("p-0001", BR, &[line(ROF, 8.0, 12.0)]), set("p-0002", MAG, &[line("ammo", 12.0, 24.0)])];
    save(&dir, &[], &v0);
    let c2 = save(&dir, &v0, &v1);
    let j = journal::read(&dir).unwrap();
    // c-0001 made the line c-0002 changed: refused, naming c-0002.
    let e = plan_revert(&j, "c-0001", &v1, &no_files).unwrap_err();
    assert!(e.contains("c-0002") && e.contains("revert c-0002 first"), "{e}");
    // c-0002 is the last: its rows go back to before.
    let plan = plan_revert(&j, &c2.id, &v1, &no_files).unwrap();
    assert_eq!(plan.name, format!("Reverted \"{}\"", c2.name));
    let back = plan.patches.unwrap();
    assert_eq!(patch_text(&back), patch_text(&v0), "the magnum patch goes, the BR line is 10 again");
    // The revert is a change of its own; reverting it again is redo.
    let r = journal::record(
        &dir,
        "owner",
        "t",
        Note { name: Some(plan.name), reverts: Some(c2.id.clone()), ..Note::default() },
        diff_patches(&v1, &back),
    )
    .unwrap()
    .unwrap();
    assert_eq!((r.id.as_str(), r.reverts.as_deref()), ("c-0003", Some("c-0002")));
    let j = journal::read(&dir).unwrap();
    assert!(plan_revert(&j, "c-0002", &back, &no_files).unwrap_err().contains("c-0003"));
    let redo = plan_revert(&j, "c-0003", &back, &no_files).unwrap().patches.unwrap();
    assert_eq!(patch_text(&redo), patch_text(&v1));
}

#[test]
fn revert_refuses_a_field_changed_outside_the_journal() {
    let dir = temp("outside");
    let v0 = vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0)])];
    save(&dir, &[], &v0);
    let now = vec![set("p-0001", BR, &[line(ROF, 8.0, 99.0)])];
    let e = plan_revert(&journal::read(&dir).unwrap(), "c-0001", &now, &no_files).unwrap_err();
    assert!(e.contains("outside the journal"), "{e}");
}

#[test]
fn a_line_that_says_nothing_is_told_from_one_that_is_not_there() {
    let dir = temp("null");
    let null = SetLine { path: "sound".into(), from: None, value: serde_yaml_ng::Value::Null };
    let v0 = vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0), SetLine { value: "a".into(), ..null.clone() }])];
    let v1 = vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0), null])];
    save(&dir, &v0, &v1);
    let j = journal::read(&dir).unwrap();
    assert!(matches!(&j.changes[0].rows[..], [Row::Field(f)] if f.after == Some(serde_yaml_ng::Value::Null)), "{:?}", j.changes[0].rows);
    let plan = plan_revert(&j, "c-0001", &v1, &no_files).unwrap();
    assert_eq!(patch_text(&plan.patches.unwrap()), patch_text(&v0));
    // And one that said nothing before is that again.
    save(&dir, &v1, &v0);
    let plan = plan_revert(&journal::read(&dir).unwrap(), "c-0002", &v0, &no_files).unwrap();
    assert_eq!(patch_text(&plan.patches.unwrap()), patch_text(&v1));
}

#[test]
fn a_change_that_was_reverted_is_in_no_ones_way() {
    let change = |id: &str, reverts: Option<&str>| journal::Change {
        id: id.into(),
        name: id.into(),
        at: String::new(),
        by: String::new(),
        reverts: reverts.map(str::to_owned),
        moved_from: None,
        moved_to: None,
        rows: Vec::new(),
    };
    let left = |changes: &[(&str, Option<&str>)], id: &str| {
        let j = Journal { changes: changes.iter().map(|(id, reverts)| change(id, *reverts)).collect(), ..Journal::default() };
        journal::standing(&j, id).changes.into_iter().map(|c| c.id).collect::<Vec<_>>()
    };
    let undone = [("a", None), ("b", None), ("c", Some("b"))];
    assert_eq!(left(&undone, "a"), ["a"]);
    assert_eq!(left(&undone, "c"), ["a", "b", "c"], "the one to revert stays, and what it reverted");
    // Reverting the revert is redo.
    assert_eq!(left(&[undone[0], undone[1], undone[2], ("d", Some("c"))], "a"), ["a", "b"]);
}

#[test]
fn a_removed_patch_comes_back_where_it_was() {
    let dir = temp("removed");
    let a = set("p-0001", BR, &[line(ROF, 8.0, 10.0)]);
    let mut b = set("p-0002", MAG, &[line("ammo", 12.0, 24.0)]);
    b.label = Some("HUD".into());
    let c = set("p-0003", BR, &[line("spread", 0.5, 0.3)]);
    let full = vec![a.clone(), b.clone(), c.clone()];
    let rows = diff_patches(&full, &[a.clone(), c.clone()]);
    assert!(matches!(&rows[..], [Row::Patch(p)] if p.op == Op::Remove), "a labelled patch is kept whole");
    save(&dir, &full, &[a.clone(), c.clone()]);
    let plan = plan_revert(&journal::read(&dir).unwrap(), "c-0001", &[a, c], &no_files).unwrap();
    assert_eq!(patch_text(&plan.patches.unwrap()), patch_text(&full));
}

#[test]
fn a_file_row_keeps_both_byte_sets_and_reverts_to_the_old_ones() {
    let dir = temp("files");
    let item = content::package::Item {
        kind: Kind::Rules,
        source: Some("rules/slayer.rules".into()),
        inputs: Vec::new(),
        tag: None,
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let added = journal::file_row(&dir, "rules/slayer.rules", Some(item.clone()), None, Some(b"v1")).unwrap().unwrap();
    let c1 = journal::record(&dir, "agent", "t", Note::default(), vec![added]).unwrap().unwrap();
    assert_eq!(c1.name, "Added rules/slayer.rules");
    let saved = journal::file_row(&dir, "rules/slayer.rules", None, Some(b"v1"), Some(b"v2")).unwrap().unwrap();
    assert!(journal::file_row(&dir, "x", None, Some(b"same"), Some(b"same")).unwrap().is_none());
    let c2 = journal::record(&dir, "agent", "t", Note::default(), vec![saved]).unwrap().unwrap();
    assert_eq!((c2.name.as_str(), c2.by.as_str()), ("Saved rules/slayer.rules", "agent"));
    let j = journal::read(&dir).unwrap();
    let v2 = content_hash::Sha256::of(b"v2").to_string();
    let sha = |f: &str| (f == "rules/slayer.rules").then(|| v2.clone());
    let plan = plan_revert(&j, "c-0002", &[], &sha).unwrap();
    assert!(plan.patches.is_none());
    let undo = &plan.files[0];
    assert_eq!(journal::blob(&dir, undo.sha.as_deref().unwrap()).unwrap(), b"v1");
    let Row::File(row) = &undo.row else { panic!() };
    assert_eq!((row.op, row.size_before, row.size_after), (Op::Replace, Some(2), Some(2)));
    // The add, reverted, takes the file and its item out.
    assert!(plan_revert(&j, "c-0001", &[], &sha).unwrap_err().contains("c-0002"));
    let j1 = Journal { changes: j.changes[..1].to_vec(), ..j.clone() };
    let v1 = content_hash::Sha256::of(b"v1").to_string();
    let plan = plan_revert(&j1, "c-0001", &[], &|_| Some(v1.clone())).unwrap();
    assert_eq!((plan.files[0].sha.clone(), plan.files[0].item.clone()), (None, Some(item)));
}

#[test]
fn utc_reads_unix_seconds_as_a_civil_time() {
    assert_eq!(journal::utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(journal::utc(1_797_430_920), "2026-12-16T14:22:00Z");
    assert_eq!(journal::utc(951_782_400), "2000-02-29T00:00:00Z");
}

fn patch_text(list: &[Patch]) -> String {
    crate::patches::text(list).unwrap()
}

fn manifest(items: &str) -> Manifest {
    Manifest::from_toml(&format!(
        "[package]\nformat = {}\nid = \"br\"\nname = \"BR\"\n\n[credit]\nrelease = \"1\"\n{items}",
        content::package::PACKAGE_FORMAT
    ))
    .unwrap()
}

const SHOT: &str = "\n[[item]]\nkind = \"sound\"\nsource = \"shot.wav\"\nmaps = [\"lockout\"]\n";
const RULES: &str = "\n[[item]]\nkind = \"rules\"\nsource = \"a.rules\"\n";

#[test]
fn a_manifest_edit_is_header_and_item_rows_that_name_themselves() {
    let before = manifest(SHOT);
    let mut after = before.clone();
    after.credit.release = Some("2".into());
    let rows = journal::diff_manifest(&before, &after).unwrap();
    assert!(matches!(&rows[..], [Row::Header(h)] if h.field == "credit.release"), "{rows:?}");
    assert_eq!(name_of(&rows), "package · credit.release 1 → 2");
    after.credit.release = None;
    assert_eq!(name_of(&journal::diff_manifest(&before, &after).unwrap()), "package · credit.release taken out");

    // An item put before another is one row, not two.
    let rows = journal::diff_manifest(&before, &manifest(&format!("{RULES}{SHOT}"))).unwrap();
    assert!(matches!(&rows[..], [Row::Item(i)] if i.op == Op::Add && i.at == 0), "{rows:?}");
    assert_eq!(name_of(&rows), "a.rules · item added");
    let moved = SHOT.replace("lockout", "midship");
    let rows = journal::diff_manifest(&before, &manifest(&moved)).unwrap();
    assert!(matches!(&rows[..], [Row::Item(i)] if i.op == Op::Replace), "{rows:?}");
    assert_eq!(name_of(&rows), "shot.wav · item changed");
    // What a patch lowers to is the patch's row, not the manifest's.
    let lowered = "\n[[item]]\nkind = \"edits\"\nsource = \"patches/p-0001.yaml\"\n";
    assert!(journal::diff_manifest(&before, &manifest(&format!("{SHOT}{lowered}"))).unwrap().is_empty());
}

#[test]
fn manifest_rows_read_back_from_the_file_and_are_put_back() {
    let dir = temp("manifest");
    let before = manifest(&format!("{SHOT}{RULES}"));
    let mut after = manifest(RULES);
    after.package.name = "Reach BR".into();
    after.package.requires = vec!["base".into()];
    let rows = journal::diff_manifest(&before, &after).unwrap();
    assert_eq!(name_of(&rows), "1 item · 2 package fields");
    journal::record(&dir, "owner", "2026-12-16T14:02:00Z", Note::default(), rows.clone()).unwrap();
    let j = journal::read(&dir).unwrap();
    assert_eq!(j.changes[0].rows, rows);

    let plan = plan_revert(&j, "c-0001", &[], &no_files).unwrap();
    assert!(plan.patches.is_none() && plan.files.is_empty());
    let (back, undone) = journal::undo_manifest("c-0001", &plan.manifest, &after).unwrap();
    assert_eq!(back, before, "the sound is back in its place, the header as it was");
    assert_eq!(undone.len(), rows.len());
    // The manifest does not hold what the change left: refused.
    let mut other = after.clone();
    other.package.name = "Another".into();
    let why = journal::undo_manifest("c-0001", &plan.manifest, &other).unwrap_err();
    assert!(why.contains("package name"), "{why}");
    assert!(journal::undo_manifest("c-0001", &plan.manifest, &before).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_item_changed_after_its_file_was_added_is_reverted_first() {
    let dir = temp("item-order");
    let before = manifest(RULES);
    let item = before.items[0].clone();
    let file = journal::file_row(&dir, "a.rules", Some(item), None, Some(b"rules a {}\n")).unwrap().unwrap();
    journal::record(&dir, "owner", "2026-12-16T14:02:00Z", Note::default(), vec![file]).unwrap();
    let mut after = before.clone();
    after.items[0].maps = Maps::Names(vec!["lockout".into()]);
    let rows = journal::diff_manifest(&before, &after).unwrap();
    journal::record(&dir, "owner", "2026-12-16T14:03:00Z", Note::default(), rows).unwrap();
    let j = journal::read(&dir).unwrap();
    let why = plan_revert(&j, "c-0001", &[], &no_files).unwrap_err();
    assert!(why.starts_with("c-0002") && why.contains("item a.rules"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn change(id: &str, before: &[Patch], after: &[Patch]) -> journal::Change {
    let rows = diff_patches(before, after);
    journal::Change { id: id.into(), name: id.into(), at: String::new(), by: "owner".into(), reverts: None, moved_from: None, moved_to: None, rows }
}

/// Three saves of one patch list, the last of them over the first's line.
fn three() -> (Journal, [Vec<Patch>; 4]) {
    let states = [
        Vec::new(),
        vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0)])],
        vec![set("p-0001", BR, &[line(ROF, 8.0, 10.0), line("zoom", 2.0, 3.0)])],
        vec![set("p-0001", BR, &[line(ROF, 8.0, 12.0), line("zoom", 2.0, 3.0)])],
    ];
    let changes = (1..4).map(|n| change(&format!("c-000{n}"), &states[n - 1], &states[n])).collect();
    (Journal { format: journal::FORMAT, changes }, states)
}

fn json(list: &[Patch]) -> String {
    serde_json::to_string(list).unwrap()
}

#[test]
fn a_package_goes_back_to_how_it_was_after_any_of_its_changes() {
    let (j, states) = three();
    for to in 0..3 {
        let now = State::new(states[3].clone(), manifest(""));
        let (then, left) = unwind(&j, now, |c| c.id.as_str() > format!("c-000{to}").as_str());
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(json(&then.patches), json(&states[to]), "after {to}");
    }
}

#[test]
fn a_place_that_changed_again_says_so_and_goes_back_when_it_is_told_to() {
    let (j, states) = three();
    let mut state = State::new(states[3].clone(), manifest(""));
    let (first, second) = (&j.changes[0].rows[0], &j.changes[1].rows[0]);
    assert_eq!((state.holds(first, &no_files), state.holds(second, &no_files)), (Holds::Other, Holds::After));
    assert_eq!(wrote_since(&j, "c-0001", first).map(|c| c.id.as_str()), Some("c-0003"));
    assert!(wrote_since(&j, "c-0002", second).is_none());
    state.put_back(first).unwrap();
    assert_eq!(state.holds(first, &no_files), Holds::Before);
    assert_eq!(json(&state.patches), json(&[set("p-0001", BR, &[line("zoom", 2.0, 3.0)])]), "the other line stays");
    state.put_back(second).unwrap();
    assert!(state.patches.is_empty(), "a patch that says nothing goes");
}

#[test]
fn a_file_goes_back_with_the_item_that_names_it() {
    let dir = temp("back-file");
    let item = manifest(RULES).items[0].clone();
    let row = journal::file_row(&dir, "a.rules", Some(item.clone()), None, Some(b"new")).unwrap().unwrap();
    let mut with = manifest("");
    with.items.push(item);
    let sha = content_hash::Sha256::of(b"new").to_string();
    let now = |_: &str| Some(sha.clone());
    let mut state = State::new(Vec::new(), with);
    assert_eq!(state.holds(&row, &now), Holds::After);
    state.put_back(&row).unwrap();
    assert_eq!(state.holds(&row, &now), Holds::Before);
    assert!(state.manifest.items.is_empty());
    let undo = state.files_to_write(&|_| Some((sha.clone(), 3)), &|_| None);
    assert!(matches!(&undo[..], [f] if f.sha.is_none() && matches!(&f.row, Row::File(r) if r.op == Op::Remove && r.size_before == Some(3))));
}
