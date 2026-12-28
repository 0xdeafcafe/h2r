use script_names::{Builder, Index, Name, Target};

use crate::ide::{self, Position, Range, TextEdit};
use crate::labels::Class;

const HEADER: &str = "rules \"Test\" 1\ntype slayer\n";

fn fixture() -> Index {
    let mut b = Builder::default();
    let mut add = |group: &str, name: &str, kind: &str| {
        b.declare(group);
        b.add(
            group,
            Name {
                name: name.into(),
                kind: kind.into(),
                detail: format!("Test {kind}"),
                target: Some(Target::Level {
                    block: kind.into(),
                    indices: vec![0],
                }),
                value: None,
            },
        );
    };
    for group in ["rules:label", "rules:label:zone", "rules:label:object"] {
        add(group, "north_gate", "volume");
    }
    for group in ["rules:label", "rules:label:spawn"] {
        add(group, "north.spawn", "spawn");
    }
    add("tag:weap", "dusk_rifle", "weapon");
    add("tag:weap", "rifle_day", "weapon");
    add("rules:tag", "rifle_stand", "scenery");
    add("rules:squad", "hall_squad", "squad");
    add("rules:order", "hold_hall", "order");
    add("tag:snd!", "bell_sound", "sound");
    add("rules:text_key", "hud.start", "text key");
    add("string_id", "start_now", "string ID");
    b.finish()
}

fn at(src: &str, word: &str) -> Position {
    let byte = src.rfind(word).unwrap() + word.len();
    let start = src[..byte].rfind('\n').map_or(0, |p| p + 1);
    Position::new(
        src[..byte].matches('\n').count() as u32,
        src[start..byte].encode_utf16().count() as u32,
    )
}

fn apply(src: &str, edits: &[TextEdit]) -> String {
    let mut edited = src.to_owned();
    for edit in edits.iter().rev() {
        let start = ide::offset(src, edit.range.start);
        let end = ide::offset(src, edit.range.end);
        edited.replace_range(start..end, &edit.new_text);
    }
    edited
}

#[test]
fn tag_completion_filters_by_group_promotes_nearby_uses_and_replaces_the_whole_path() {
    let src = format!(
        "{HEADER}requires player.weapons\non spawn(p) {{\n    give(p, \"dusk_rifle\")\n    give(p, \"rif_old\")\n}}\n"
    );
    let names = fixture();
    let all = ide::complete_with_names(&src, at(&src, "\"rif"), &names);
    assert_eq!(
        all.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["dusk_rifle", "rifle_day"]
    );
    assert_eq!(all[0].map_name.as_ref().unwrap().kind, "weapon");
    assert!(all[0].map_name.as_ref().unwrap().target.is_some());
    let edit = all[0].text_edit.clone().unwrap();
    assert!(apply(&src, &[edit]).contains("give(p, \"dusk_rifle\")\n}"));
}

#[test]
fn aliases_only_offer_labels_the_declared_kind_can_bind() {
    let src = format!("{HEADER}label entry: spawns = \"north\"\n");
    let names = fixture();
    let all = ide::complete_with_names(&src, at(&src, "\"north"), &names);
    assert_eq!(
        all.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["north.spawn"]
    );
    let fresh = format!("{HEADER}label north\n");
    let all = ide::complete_with_names(&fresh, at(&fresh, "label north"), &names);
    assert!(
        all.iter()
            .any(|c| c.insert_text == "north_spawn: spawns = \"north.spawn\"")
    );
}

#[test]
fn missing_map_names_have_typed_fixes_and_navigation() {
    let src = format!(
        "{HEADER}requires player.weapons\nlabel entry: zone = \"north_gat\"\nlabel optional: zone?\non spawn(p) {{ give(p, \"rifle_dy\") }}\n"
    );
    let names = fixture();
    let problems = ide::diagnostics_with_names(&src, &names);
    let map_problems: Vec<_> = problems
        .iter()
        .filter(|d| d.code.starts_with("map."))
        .collect();
    assert_eq!(
        map_problems.iter().map(|d| d.code).collect::<Vec<_>>(),
        ["map.label", "map.label", "map.tag"]
    );
    assert_eq!(map_problems[1].severity, ide::severity::WARNING);
    let range = Range {
        start: Position::new(0, 0),
        end: at(&src, "}"),
    };
    let actions: Vec<_> = ide::actions_with_names(&src, range, &names)
        .into_iter()
        .filter(|a| a.diagnostic.code.starts_with("map."))
        .collect();
    let edits: Vec<_> = actions.into_iter().flat_map(|a| a.edits).collect();
    let fixed = apply(&src, &edits);
    assert!(fixed.contains("entry: zone = \"north_gate\""));
    assert!(fixed.contains("give(p, \"rifle_day\")"));
    assert_eq!(
        ide::map_name_at(&fixed, at(&fixed, "entr"), &names)
            .unwrap()
            .kind,
        "volume"
    );
    assert_eq!(
        ide::map_name_at(&fixed, at(&fixed, "rifle_day"), &names)
            .unwrap()
            .kind,
        "weapon"
    );
}

#[test]
fn level_renames_keep_script_aliases_and_touch_only_typed_squad_references() {
    let src = format!(
        "{HEADER}requires hud.message\nlabel north_gate: zone; // keep the comment\non init {{ message(all, \"hall_squad\") }}\non tick {{ let s = level_squad(\"Hall_Squad\") }}\n"
    );
    let labels = ide::rename_level_label(&src, "north_gate", "west_gate", Class::Volume);
    assert_eq!(labels.len(), 1);
    let renamed = apply(&src, &labels);
    assert!(renamed.contains("label north_gate: zone = \"west_gate\"; // keep the comment"));
    let squads = ide::rename_level_squad(&src, "hall_squad", "stairs_squad");
    assert_eq!(squads.len(), 1);
    let renamed = apply(&src, &squads);
    assert!(renamed.contains("level_squad(\"stairs_squad\")"));
    assert!(renamed.contains("message(all, \"hall_squad\")"));
}

#[test]
fn typed_level_calls_use_their_own_names_and_free_text_stays_permissive() {
    let src = format!(
        "{HEADER}requires hud.message\non init {{\n    message(all, \"Waiting for players\")\n    let s = level_squad(\"hall_squa\")\n}}\n"
    );
    let names = fixture();
    let c = ide::complete_with_names(&src, at(&src, "\"hall_squa"), &names);
    assert_eq!(c[0].label, "hall_squad");
    let errors: Vec<_> = ide::diagnostics_with_names(&src, &names)
        .into_iter()
        .filter(|d| d.code.starts_with("map."))
        .collect();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("hall_squa"));
    assert_eq!(errors[0].fixes[0].edits[0].new_text, "hall_squad");
    let text = src.replace("Waiting for players", "start");
    let c = ide::complete_with_names(&text, at(&text, "\"start"), &names);
    assert_eq!(
        c.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["start_now", "hud.start"]
    );
}

#[test]
fn the_completion_menu_keeps_the_expected_names_first() {
    let src = format!("{HEADER}on init {{\n    let s = level_squad(\"hall\")\n}}\n");
    let names = fixture();
    let caret = at(&src, "\"hall");
    let rows = ide::level_completion_menu(&src, caret, &names);
    assert_eq!(rows.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["hall_squad", "hold_hall"]);
    assert!(rows[0].secondary.is_none());
    assert!(rows[1].secondary.is_some());
    assert_eq!(ide::complete_with_names(&src, caret, &names).len(), 1);
}

#[test]
fn a_partial_table_row_completes_the_declared_column_type() {
    let src = format!(
        "{HEADER}table weapons: (price: int, weapon: weapon) = [(1, \"dusk_rifle\"), (2, \"rif\n"
    );
    let names = fixture();
    let c = ide::complete_with_names(&src, at(&src, "\"rif"), &names);
    assert_eq!(
        c.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["dusk_rifle", "rifle_day"]
    );
}

#[test]
fn a_hud_place_lists_the_scripts_names_then_the_levels_under_one_heading() {
    let src = format!("{HEADER}requires hud.widgets\nhud hall_row: text at ctf.red\nglobal var hall_held: int = 0\non tick {{\n    hud_text(hall");
    let rows = |names: &Index| ide::level_completion_menu(&src, at(&src, "hall"), names);
    let named = rows(&fixture().of_level("Coagulation"));
    let heading = |label: &str| named.iter().find(|r| r.label == label).unwrap_or_else(|| panic!("{label}")).secondary.clone();
    assert_eq!(heading("hall_row"), None);
    assert_eq!(heading("hall_held").as_deref(), Some("Also in this game type and on Coagulation"));
    assert_eq!(heading("hall_squad"), heading("hall_held"));
    let squad = named.iter().find(|r| r.label == "hall_squad").unwrap();
    assert!(apply(&src, &[squad.text_edit.clone().unwrap()]).ends_with("hud_text(\"hall_squad\""));
    let unnamed = rows(&fixture());
    assert!(unnamed.iter().any(|r| r.secondary.as_deref() == Some("Also in this game type and on this level")));
}
