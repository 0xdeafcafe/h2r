//! The row model on the invented weapon of `app/tag_tests.rs` (no game
//! data).
use super::*;
use crate::app::tag_api::set_field;
use crate::app::tag_doc::SCENARIO_OWNED;
use crate::app::{Action, tag_tests};
use scenario_edit::fixture;

fn context(link: Link) -> Context<'static> {
    Context {
        link,
        issues: IssueIndex::empty(),
        prefix: "",
    }
}

#[test]
fn derived_labels_read_as_words() {
    assert_eq!(words("speed"), "Speed");
    assert_eq!(words("lod_offset"), "LOD offset");
    assert_eq!(words("base_map"), "Base map");
    assert_eq!(words("ai_fov_id"), "AI FOV ID");
    assert_eq!(words("hud_uv_bsp"), "HUD UV BSP");
    assert_eq!(words("_trailing__gap_"), "Trailing gap");
    assert_eq!(words("n1st_hit_melee_damage"), "1st hit melee damage");
    assert_eq!(words("n3rd_hit_melee_response"), "3rd hit melee response");
    assert_eq!(words("n2_blend"), "N2 blend");
}

#[test]
fn every_kind_has_its_type_words() {
    use map::FourCC;
    use std::sync::Arc;
    use tags::registry::Layout;
    let float = |hint| Kind::Float { count: 1, hint };
    let block = Kind::Block(Arc::new(Layout {
        name: "test".into(),
        size: 4,
        align: 4,
        fields: Vec::new(),
        title: None,
        section_titles: Default::default(),
        section_notes: Default::default(),
    }));
    for (kind, words) in [
        (
            Kind::Int {
                bytes: 2,
                signed: false,
                count: 1,
            },
            "Whole number",
        ),
        (float(Hint::Plain), "Decimal number"),
        (float(Hint::Angle), "Angle"),
        (float(Hint::Colour), "Colour"),
        (float(Hint::Bounds), "Range"),
        (
            Kind::Enum {
                bytes: 2,
                values: Vec::new(),
            },
            "Choice",
        ),
        (
            Kind::Flags {
                bytes: 2,
                bits: Vec::new(),
            },
            "Switches",
        ),
        (Kind::Text { len: 32 }, "Text"),
        (Kind::StringId, "Name"),
        (
            Kind::TagRef {
                groups: vec![FourCC(*b"itmc")],
            },
            "Tag reference",
        ),
        (Kind::Datum { groups: Vec::new() }, "Tag reference"),
        (block, "List"),
        (Kind::Data, "Bytes"),
        (Kind::Raw, "Internal value"),
        (Kind::Bsp, "Internal value"),
        (Kind::Word, "Internal value"),
        (Kind::Unknown { len: 4 }, "Unnamed value"),
        (Kind::Pad { len: 8 }, "Padding"),
    ] {
        assert_eq!(type_words(&kind), words, "{kind:?}");
    }
}

#[test]
fn read_only_rows_say_why_in_a_sentence() {
    let plain = Kind::Unknown { len: 4 };
    assert_eq!(reason(&plain, false, None), None);
    assert_eq!(reason(&Kind::Raw, false, None), Some(STRUCTURAL));
    assert_eq!(
        STRUCTURAL,
        "Set by the editor. Add or remove list items to change it."
    );
    assert_eq!(reason(&Kind::Pad { len: 4 }, false, None), Some(PADDING));
    assert_eq!(reason(&plain, false, Some("refused")), Some("refused"));
    assert_eq!(reason(&plain, true, Some("refused")), Some(EDITED_IN_SCENE));
    // Data and lists are edited (as hex; by add and remove).
    assert_eq!(reason(&Kind::Data, false, None), None);
}

#[test]
fn one_row_per_field_with_labels_types_and_paths() {
    let t = crate::play::testing::Temp::new("field-rows-model");
    let (app, _, _) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let layout = app.tags.layout(weap).unwrap().clone();
    let root = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Off),
    );
    assert_eq!(root.len(), layout.fields.len());
    let seen: Vec<_> = root
        .iter()
        .map(|r| (r.label.as_str(), r.type_words, r.path.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("Speed", "Decimal number", "speed"),
            ("Flags", "Switches", "flags"),
            ("Mode", "Choice", "mode"),
            ("Parts", "List", "parts"),
        ]
    );
    assert!(root.iter().all(|r| r.read_only.is_none() && !r.edited));
    let parts = &root[3];
    assert_eq!(parts.list.map(|l| l.count), Some(2));
    assert_eq!(parts.summary.as_deref(), Some("2 items"));
    let json = parts.json(&app.tags, weap, tag_tests::WEAP);
    assert_eq!(json["value"], 2);
    assert_eq!(json["count"], 2);
    let flags = root[1].json(&app.tags, weap, tag_tests::WEAP);
    assert_eq!(
        flags["bits"],
        serde_json::json!([{"bit": 0, "name": "loud"}, {"bit": 1, "name": "quiet"}])
    );
    let mode = root[2].json(&app.tags, weap, tag_tests::WEAP);
    assert_eq!(
        mode["choices"][2],
        serde_json::json!({"value": 2, "name": "auto"})
    );
    assert_eq!(mode["value"], "auto");

    // A list element's rows carry their path from the root.
    let (at, child) = crate::app::tag_api::field_element(&app.tags, weap, "parts[1]").unwrap();
    let cx = Context {
        prefix: "parts[1].",
        ..context(Link::Off)
    };
    let nested = rows(&app.tags, weap, at, &child, &cx);
    let seen: Vec<_> = nested
        .iter()
        .map(|r| (r.label.as_str(), r.type_words, r.path.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("Item", "Tag reference", "parts[1].item"),
            ("Value", "Whole number", "parts[1].value"),
        ]
    );
    let item = nested[0].json(&app.tags, weap, at);
    assert_eq!(item["groups"], serde_json::json!(["itmc"]));

    // The scenario tag's rows are read-only with the Tags tool's reason.
    let scenario = fixture::id(1);
    let layout = app.tags.layout(scenario).unwrap().clone();
    let address = app.tags.tag(scenario).unwrap().address;
    let owned = rows(&app.tags, scenario, address, &layout, &context(Link::Off));
    assert!(!owned.is_empty());
    assert!(owned.iter().all(|r| r.read_only == Some(SCENARIO_OWNED)));
    assert!(
        owned
            .iter()
            .all(|r| !r.field.named && r.label.contains(" at +0x"))
    );
}

#[test]
fn a_changed_row_has_its_file_value_and_chips_need_a_game() {
    let t = crate::play::testing::Temp::new("field-rows-edited");
    let (mut app, _, _) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let edit = set_field(&app.tags, weap, "speed", &serde_json::json!(3.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    let layout = app.tags.layout(weap).unwrap().clone();

    let off = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Off),
    );
    let speed = &off[0];
    assert!(speed.edited);
    assert!(!off[1].edited);
    let json = speed.json(&app.tags, weap, tag_tests::WEAP);
    assert_eq!(
        (json["value"].as_f64(), json["file_value"].as_f64()),
        (Some(3.0), Some(2.5))
    );
    assert_eq!(json["effect"]["id"], "not_known");
    assert!(off.iter().all(|r| r.chip.is_none()), "no chip with no game");

    let viewing = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Viewing),
    );
    let chips: Vec<_> = viewing.iter().map(|r| r.chip).collect();
    // Viewing, a changed field waits in Pending; an unchanged field or
    // list has no chip, whatever its effect.
    assert_eq!(chips, [Some("Waiting"), None, None, None]);
    assert_eq!(viewing[0].sending, Some(Sending::Waiting));
    let editing = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Editing),
    );
    assert_eq!(editing[0].chip, Some("Sent · Not known"));
    assert_eq!(
        editing[0].json(&app.tags, weap, tag_tests::WEAP)["sending"],
        "sent"
    );
    assert_eq!(editing[1].sending, None, "unchanged");
    assert_eq!(
        chip(Link::Editing, Effect::Now, false, true),
        None,
        "read-only"
    );
    assert_eq!(chip(Link::Editing, Effect::Now, false, false), None, "unchanged: no chip on every row");
    assert_eq!(chip(Link::Editing, Effect::Now, true, false), Some("Now"));
}

#[test]
fn summaries_count_items_and_room() {
    assert_eq!(items(0, 0), "Empty");
    assert_eq!(items(1, 1), "1 item");
    assert_eq!(items(2, 4), "2 items, room for 4");
    assert_eq!(bytes(1), "1 byte");
    assert_eq!(bytes(16), "16 bytes");
}

fn field(offset: u32, kind: Kind) -> Field {
    Field {
        offset,
        name: format!("+{offset:#x}"),
        section: String::new(),
        named: false,
        kind,
        meaning: String::new(),
        doc: None,
        applies: None,
        label: None,
        unit: None,
        reserved: false,
        axes: Vec::new(),
        view: None,
        range: None,
    }
}

fn bare(f: &Field) -> Row<'_> {
    Row {
        field: f,
        address: 0x100 + f.offset,
        label: label(f),
        type_words: type_words(&f.kind),
        unit: None,
        edited: false,
        read_only: None,
        reserved_zero: false,
        effect: Effect::NotKnown,
        why: "",
        chip: None,
        live: None,
        path: f.name.clone(),
        summary: None,
        list: None,
        data: None,
        script_list: None,
        sending: None,
        saved_edited: false,
    }
}

/// Padding and reserved rows stay behind the card foot, in offset order,
/// even on a section containing nothing else.
#[test]
fn the_unnamed_group_counts_what_it_holds_and_folds_padding() {
    use map::FourCC;
    let fields = [
        field(0x0, Kind::Unknown { len: 4 }),
        field(0x4, Kind::Pad { len: 8 }),
        field(
            0xc,
            Kind::TagRef {
                groups: vec![FourCC(*b"itmc")],
            },
        ),
        field(0x14, Kind::Unknown { len: 2 }),
        field(0x16, Kind::Pad { len: 2 }),
    ];
    assert_eq!(
        summary(&fields),
        "1 tag reference, 2 values, 10 bytes of padding"
    );
    assert_eq!(summary(&fields[..1]), "1 value");
    assert_eq!(group_label(5), "Unnamed fields (5)");
    let labels: Vec<_> = fields.iter().map(label).collect();
    assert_eq!(
        labels,
        [
            "Value at +0x0",
            "Padding, 8 bytes at +0x4",
            "Tag reference at +0xc",
            "Value at +0x14",
            "Padding, 2 bytes at +0x16",
        ]
    );

    let mut speed = field(0x18, Kind::Unknown { len: 4 });
    speed.named = true;
    speed.name = "speed".into();
    let mut mixed: Vec<Row> = fields.iter().map(bare).collect();
    mixed.insert(2, bare(&speed));
    let (shown, group) = split(&mixed);
    assert_eq!(shown.len(), 1);
    let order: Vec<_> = group.iter().map(|r| r.field.offset).collect();
    assert_eq!(order, [0x0, 0x4, 0xc, 0x14, 0x16], "offset order");
    assert!(!opens(&[group[1], group[4]], false, true, None));
    assert!(opens(&[group[1], group[4]], true, true, None));
    // A reserved field, named or not, sits in the group.
    let mut cache = field(0x1c, Kind::Unknown { len: 4 });
    cache.named = true;
    cache.name = "cache".into();
    cache.reserved = true;
    let with_cache = [bare(&speed), bare(&cache)];
    let (named, held) = split(&with_cache);
    assert_eq!((named.len(), held.len()), (1, 1));
    assert_eq!(held[0].field.name, "cache");

    let mut zero = bare(&fields[2]);
    zero.reserved_zero = true;
    zero.read_only = Some("Read-only tag");
    assert!(storage(&zero));
    assert!(!opens(&[&zero], false, true, None));

    // Folded unless the toggle, no names, a change, a mark or the focus.
    assert!(!opens(&group, false, false, None));
    assert!(opens(&group, true, false, None));
    assert!(opens(&group, false, true, None));
    assert!(opens(&group, false, false, Some(0x100 + 0x14)));
    assert!(!opens(&group, false, false, Some(0x100 + 0x18)));
    let mut changed = bare(&fields[3]);
    changed.edited = true;
    assert!(opens(&[&changed], false, false, None));
    let mut marked = bare(&fields[0]);
    marked.live = Some(Live {
        kind: "refused",
        text: "invented".into(),
    });
    assert!(opens(&[&marked], false, false, None));
}

#[test]
fn a_partly_named_weapon_puts_its_gap_in_the_group() {
    let t = crate::play::testing::Temp::new("field-rows-partial");
    let (app, _, _) = tag_tests::app_partial(&t.0);
    let weap = tag_tests::weap_id();
    let layout = app.tags.layout(weap).unwrap().clone();
    let all = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Off),
    );
    let (shown, group) = split(&all);
    let paths: Vec<_> = shown.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["speed", "flags", "parts"]);
    let gap: Vec<_> = group
        .iter()
        .map(|r| (r.label.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(gap, [("Value at +0x6", "+0x6")]);
    assert_eq!(summary(group.iter().map(|r| r.field)), "1 value");
}

/// Choices, switches and references say what they hold on their line: the
/// value's name, how many switches are on, the tag's kind and name.
#[test]
fn choice_switch_and_reference_rows_summarise_their_value() {
    let t = crate::play::testing::Temp::new("field-rows-summaries");
    let (app, _, _) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let layout = app.tags.layout(weap).unwrap().clone();
    let root = rows(
        &app.tags,
        weap,
        tag_tests::WEAP,
        &layout,
        &context(Link::Off),
    );
    let shown = |path: &str| {
        root.iter()
            .find(|r| r.path == path)
            .unwrap()
            .summary
            .clone()
    };
    assert_eq!(shown("mode").as_deref(), Some("Auto"));
    assert_eq!(shown("flags").as_deref(), Some("1 of 2 on: Loud"));
    let Kind::Block(part) = &layout.fields[3].kind else {
        panic!("parts is a list")
    };
    let first = rows(&app.tags, weap, tag_tests::PARTS, part, &context(Link::Off));
    assert_eq!(first[0].summary.as_deref(), Some("itmc  kit"));
    let second = rows(
        &app.tags,
        weap,
        tag_tests::PARTS + part.size,
        part,
        &context(Link::Off),
    );
    assert_eq!(second[0].summary.as_deref(), Some("No tag"));

    let names: Vec<String> = ["off", "_", "on"].map(String::from).into();
    assert_eq!(choice_text(&names, 2), "On");
    assert_eq!(choice_text(&names, 1), "Value 1 (not named)");
    assert_eq!(choice_text(&names, 7), "Value 7 (not named)");
    assert_eq!(switches_text(&names, 0, 8), "0 of 2 on");
    assert_eq!(switches_text(&names, 0b110, 8), "1 of 2 on: Bit 1, On");
    assert_eq!(switches_text(&[], 0b1001, 4), "2 of 4 on: Bit 0, Bit 3");
    assert_eq!(flag_chip_texts(&names, 0b110, 8), ["Bit 1", "On"]);
    assert!(flag_chip_texts(&names, 0, 8).is_empty());
    assert_eq!(flag_chip_texts(&[], 0b1100, 4), ["Bit 2", "Bit 3"]);
    assert_eq!(reference_text(&app.tags, u32::MAX), "No tag");
    assert_eq!(
        reference_text(&app.tags, 0x7777_0000),
        "Missing tag 0x77770000"
    );
}

/// A changed field's state: none with no game, unchanged or read-only;
/// not sent when the game refused it; waiting while viewing, or for a
/// reload; else sent, with when the game reads it.
#[test]
fn a_changed_field_says_whether_it_was_sent() {
    use Sending as S;
    let editing = |refused, reloading, effect| {
        sending(Link::Editing, true, false, effect, refused, reloading)
    };
    assert_eq!(
        sending(Link::Off, true, false, Effect::Now, false, false),
        None
    );
    assert_eq!(
        sending(Link::Editing, false, false, Effect::Now, false, false),
        None
    );
    assert_eq!(
        sending(Link::Editing, true, true, Effect::Now, false, false),
        None
    );
    assert_eq!(
        sending(Link::Viewing, true, false, Effect::Now, false, false),
        Some(S::Waiting)
    );
    assert_eq!(editing(true, false, Effect::Now), Some(S::NotSent));
    assert_eq!(
        editing(false, true, Effect::Reload),
        Some(S::WaitingForReload)
    );
    assert_eq!(editing(false, true, Effect::Now), Some(S::Sent));
    assert_eq!(S::Sent.chip(Effect::NextUse), "Sent · Next use");
    assert_eq!(S::Sent.chip(Effect::NotKnown), "Sent · Not known");
    assert_eq!(S::NotSent.chip(Effect::Now), "Not sent");
    assert_eq!(S::WaitingForReload.id(), "waiting_for_reload");
}

/// A section rule reads the struct's title, else its last step in words.
#[test]
fn section_rules_use_the_definitions_titles() {
    let mut layout = Layout {
        name: "weap".into(),
        size: 0,
        align: 4,
        fields: Vec::new(),
        title: None,
        section_titles: Default::default(),
        section_notes: Default::default(),
    };
    layout
        .section_titles
        .insert("unit.obje".into(), "Object".into());
    assert_eq!(section_title(&layout, "unit.obje"), "Object");
    assert_eq!(section_title(&layout, "unit"), "Unit");
    assert_eq!(section_title(&layout, "unit.weapon_hud"), "Weapon HUD");
}

#[test]
fn component_labels_prefer_declared_axes_and_bound_their_indices() {
    let mut f = field(0, Kind::Float { count: 2, hint: Hint::Bounds });
    assert_eq!([axis(&f, 0), axis(&f, 1), axis(&f, 2)], [Some("min"), Some("max"), None]);
    f.axes = vec!["base".into(), "variance".into()];
    assert_eq!([axis(&f, 0), axis(&f, 1)], [Some("base"), Some("variance")]);
}

#[test]
fn reserved_storage_is_readable_but_refuses_edits_and_reset() {
    static REGISTRY: std::sync::OnceLock<tags::registry::Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group weap 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("test", "group weap 0x10\n  0x0 f32 speed\n  0x4 u32 handle reserved=1\n  0x8 pad 8\n").unwrap();
        tags::registry::Registry::build(&schema, &defs)
    });
    let t = crate::play::testing::Temp::new("reserved-field");
    let (app, _, _) = tag_tests::app_with_registry(&t.0, tag_tests::map(), registry);
    let id = tag_tests::weap_id();
    let layout = app.tags.layout(id).unwrap().clone();
    let all = rows(&app.tags, id, tag_tests::WEAP, &layout, &context(Link::Off));
    let handle = all.iter().find(|r| r.path == "handle").unwrap();
    let why = handle.read_only.unwrap();
    assert!(why.contains("Reserved"));
    assert_eq!(crate::app::tag_api::value(&app.tags, id, tag_tests::WEAP, handle.field), 0x20001);
    assert!(set_field(&app.tags, id, "handle", &serde_json::json!(0)).is_err_and(|e| e.contains(why)));
    assert!(crate::app::tag_api::reset(&app.tags, id, "handle").is_err_and(|e| e.contains(why)));
    assert!(set_field(&app.tags, id, "speed", &serde_json::json!(2.0)).is_ok());
}

/// An angle's row and `tag.data` agree (finding 15): the row's box
/// shows the stored radians in degrees, `tag.data` answers the same
/// degrees with the radians as `raw`, and `tag.set` takes degrees back to
/// the same radians.
#[test]
fn an_angle_row_and_tag_fields_agree_in_degrees() {
    use serde_json::json;
    static REGISTRY: std::sync::OnceLock<tags::registry::Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group weap 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("test", "group weap 0x10\n  0x0 f32 speed\n  0x4 f32 turn_angle\n  0x8 pad 8\n").unwrap();
        tags::registry::Registry::build(&schema, &defs)
    });
    let t = crate::play::testing::Temp::new("angle-row");
    let (mut app, _, _) = tag_tests::app_with_registry(&t.0, tag_tests::map(), registry);
    let id = tag_tests::weap_id();
    let quarter = std::f32::consts::FRAC_PI_2;
    let edit = set_field(&app.tags, id, "turn_angle", &json!(quarter)).unwrap();
    app.dispatch(Action::Tag(edit));
    let layout = app.tags.layout(id).unwrap().clone();
    let all = rows(&app.tags, id, tag_tests::WEAP, &layout, &context(Link::Off));
    let angle = all.iter().find(|r| r.path == "turn_angle").unwrap();
    assert!(is_angle(angle.field));
    let row = angle.json(&app.tags, id, tag_tests::WEAP);
    assert_eq!(row["value"], json!(90.0));
    assert_eq!(row["raw_unit"], "radians");
    assert!((row["raw"].as_f64().unwrap() - f64::from(quarter)).abs() < 1e-6, "{row}");
    // The row's box: the stored radians in degrees, to two places.
    assert_eq!(format!("{:.2}", quarter.to_degrees()), format!("{:.2}", row["value"].as_f64().unwrap()));
    assert_eq!(value_text(&app.tags, id, tag_tests::WEAP, angle.field), "90.0");
    let back = radians_json(&json!(90.0)).as_f64().unwrap();
    assert!((back - f64::from(quarter)).abs() < 1e-6, "{back}");
    assert_eq!(degrees_json(&json!([quarter, 0.0])), json!([90.0, 0.0]));
    // Speed is no angle: its value is as stored, with no raw.
    let speed = all.iter().find(|r| r.path == "speed").unwrap().json(&app.tags, id, tag_tests::WEAP);
    assert!(speed.get("raw").is_none() && speed.get("raw_unit").is_none(), "{speed}");
}

/// A row's change bar: Unsaved over everything (Save changes it), then an
/// unnamed choice, then Edited (a package changes it); `tag.data` names
/// the same mark.
#[test]
fn a_rows_mark_puts_unsaved_first_then_an_unknown_choice() {
    assert_eq!(mark_of(false, false, false), Mark::None);
    assert_eq!(mark_of(false, true, false), Mark::Edited);
    assert_eq!(mark_of(false, true, true), Mark::Unknown);
    assert_eq!(mark_of(true, true, true), Mark::Unsaved);
    assert_eq!(unnamed_choice("Value 7 (not named)"), Some("7"));
    assert_eq!(unnamed_choice("Auto"), None);

    let f = field(0, Kind::Enum { bytes: 2, values: vec!["off".into(), "on".into()] });
    let mut r = bare(&f);
    r.summary = Some("Value 7 (not named)".into());
    assert_eq!(mark(&r), Mark::Unknown);
    r.edited = true;
    assert_eq!(mark(&r), Mark::Unsaved);
    r.summary = Some("On".into());
    r.edited = false;
    assert_eq!(mark(&r), Mark::None);
    r.saved_edited = true;
    assert_eq!(mark(&r), Mark::Edited);
    // An integer whose summary happens to read so is no choice.
    let int = field(0, Kind::Int { bytes: 4, signed: false, count: 1 });
    let mut r = bare(&int);
    r.summary = Some("Value 7 (not named)".into());
    assert_eq!(mark(&r), Mark::None);
}

/// Saved is the loaded file today (lane A's records fill the seam): an
/// unchanged field's Disc and Saved are one, and a draft edit shows as
/// the Draft only.
#[test]
fn a_fields_three_values_are_disc_saved_and_draft() {
    let t = crate::play::testing::Temp::new("field-values");
    let (mut app, _, _) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let layout = app.tags.layout(weap).unwrap().clone();
    let speed = layout.fields.iter().find(|f| f.name == "speed").unwrap().clone();
    let v = values(&app.tags, weap, tag_tests::WEAP, &speed).unwrap();
    assert_eq!((v.disc.as_deref(), v.saved.as_deref(), v.draft.as_deref()), (Some("2.5"), Some("2.5"), Some("2.5")));
    let edit = set_field(&app.tags, weap, "speed", &serde_json::json!(3.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    let v = values(&app.tags, weap, tag_tests::WEAP, &speed).unwrap();
    assert_eq!((v.disc.as_deref(), v.saved.as_deref(), v.draft.as_deref()), (Some("2.5"), Some("2.5"), Some("3.0")));
    assert!(!saved_differs(&app.tags, weap, tag_tests::WEAP, &speed));
    let parts = layout.fields.iter().find(|f| f.name == "parts").unwrap();
    assert_eq!(values(&app.tags, weap, tag_tests::WEAP, parts), None, "a list has no one value");

    // A change folded into the base (a package's, applied on open) is
    // Saved: Disc stays the map as shipped, read through `read_disc`, so
    // the two differ and Reset to disc has something to put back.
    app.tags.fold_base();
    let v = values(&app.tags, weap, tag_tests::WEAP, &speed).unwrap();
    assert_eq!((v.disc.as_deref(), v.saved.as_deref(), v.draft.as_deref()), (Some("2.5"), Some("3.0"), Some("3.0")));
    assert!(saved_differs(&app.tags, weap, tag_tests::WEAP, &speed));
    assert_eq!(disc_bytes(&app.tags, weap, tag_tests::WEAP, &speed), Some(2.5f32.to_le_bytes().to_vec()));
}

/// A single is written as one, not as the double nearest to it.
#[test]
fn a_float_is_written_as_the_tag_holds_it() {
    let line = |v: f32| json_line(&json!(f64::from(v)));
    assert_eq!((line(7.65), line(3.0), line(-0.1)), ("7.65".into(), "3.0".into(), "-0.1".into()));
    assert_eq!(json_line(&json!([f64::from(0.05f32), 2])), "[0.05,2]");
    assert_eq!(json_line(&json!(7.65)), "7.65", "one that is no single stays");
}

/// The help line's storage words and an integer's range come from the
/// storage type.
#[test]
fn storage_words_and_integer_ranges_follow_the_storage() {
    let int = |bytes, signed| Kind::Int { bytes, signed, count: 1 };
    assert_eq!(int_range(&int(1, false)), Some((0, 255)));
    assert_eq!(int_range(&int(2, true)), Some((-32768, 32767)));
    assert_eq!(int_range(&int(4, false)), Some((0, 0xffff_ffff)));
    assert_eq!(int_range(&Kind::StringId), None);
    assert_eq!(storage_words(&Kind::Int { bytes: 2, signed: true, count: 3 }), "2-byte signed integer ×3");
    assert_eq!(storage_words(&Kind::Float { count: 1, hint: Hint::Plain }), "4-byte float");
    assert_eq!(storage_words(&Kind::TagRef { groups: Vec::new() }), "group word and datum, 8 bytes");
}

/// The preview reads an object's model reference and a model's render
/// model (the preview indicator); nothing else.
#[test]
fn the_preview_feeds_on_an_objects_model_and_a_models_render_model() {
    use map::FourCC;
    let mut model = field(0, Kind::TagRef { groups: vec![FourCC(*b"hlmt")] });
    model.name = "model".into();
    assert!(fed_by(Some(FourCC(*b"weap")), &model));
    assert!(!fed_by(Some(FourCC(*b"bitm")), &model));
    assert!(!fed_by(None, &model));
    let render = field(0, Kind::TagRef { groups: vec![FourCC(*b"mode")] });
    assert!(fed_by(Some(FourCC(*b"hlmt")), &render));
    let speed = field(0, Kind::Float { count: 1, hint: Hint::Plain });
    assert!(!fed_by(Some(FourCC(*b"weap")), &speed));
}

/// `tag.set` refuses a fraction on a whole number field, as the row's box
/// does (`sheet::integer`): `2.75` is never stored as `2`.
#[test]
fn a_fraction_is_refused_on_a_whole_number_field() {
    let t = crate::play::testing::Temp::new("whole-number");
    let (app, _, _) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let refused = set_field(&app.tags, weap, "parts[0].value", &serde_json::json!(2.75));
    assert!(refused.is_err_and(|e| e.contains("2.75 is not a whole number")));
    assert!(set_field(&app.tags, weap, "parts[0].value", &serde_json::json!(3.0)).is_ok());
}

/// The definition decides whether a run is text, even when every byte
/// is zero. Editing keeps room for the terminator.
#[test]
fn a_fixed_text_field_reads_and_writes_as_text() {
    let kind = Kind::Text { len: 32 };
    assert_eq!(type_words(&kind), "Text");
    assert_eq!(storage_words(&kind), "NUL-terminated text, 32 bytes");
    assert_eq!(type_words(&Kind::Int { bytes: 1, signed: false, count: 32 }), "Whole number");
    let bytes = tags::registry::text_bytes("all", 32).unwrap();
    assert_eq!(tags::registry::text(&bytes), "all");
    assert_eq!(&bytes[3..], &[0; 29]);
    assert!(tags::registry::text_bytes(&"x".repeat(31), 32).is_ok());
    assert!(tags::registry::text_bytes(&"x".repeat(32), 32).is_err());
    assert!(tags::registry::text_bytes("café", 32).is_err());
}

#[test]
fn a_shortened_word_gets_its_apostrophe_back() {
    assert_eq!(words("doesn_t_count_toward_maximum"), "Doesn't count toward maximum");
    assert_eq!(words("can_t_be_picked_up"), "Can't be picked up");
    assert_eq!(words("bit_t"), "Bit t");
}

#[test]
fn copied_numbers_paste_in_box_units_without_losing_a_bit() {
    use crate::app::interact::{PasteTo, Source};
    static REGISTRY: std::sync::OnceLock<tags::registry::Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group weap 0x40 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "clipboard",
            "group weap 0x40
  0x0 f32 turn_angle
  0x4 f32[2] limits unit=degrees
  0xc f32[2] spin unit=degrees_per_second
  0x14 f32[2] chance unit=fraction
  0x1c f32[2] full unit=percent
  0x24 pad 28
",
        )
        .unwrap();
        tags::registry::Registry::build(&schema, &defs)
    });
    let t = crate::play::testing::Temp::new("clipboard-units");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), registry);
    let tag = tag_tests::weap_id();
    for (path, stored, shown) in [
        ("turn_angle", json!(std::f32::consts::FRAC_PI_2), 90.0),
        ("limits", json!([std::f32::consts::PI, 0.000000123_f32]), 180.0),
        ("spin", json!([-std::f32::consts::FRAC_PI_2, -0.12345678_f32]), -90.0),
        ("chance", json!([0.25, 0.12345678]), 0.25),
        ("full", json!([25.0, 12.345678]), 25.0),
    ] {
        let (at, _, f) = tag_api::resolve(&app.tags, tag, path).unwrap();
        let to = PasteTo::Field { tag, path: path.into() };
        let empty = if stored.is_array() { json!([0, 0]) } else { json!(0) };
        let write = |app: &mut crate::App, v| {
            let edit = set_field(&app.tags, tag, path, v).unwrap();
            app.dispatch(Action::Tag(edit));
        };
        write(&mut app, &stored);
        let before = app.tags.read(tag, at + f.offset, f.kind.width()).unwrap();
        let text = value_text(&app.tags, tag, at, &f);
        let numbers: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(numbers.get(0).unwrap_or(&numbers).as_f64(), Some(shown), "{path}");
        for source in [Source::Text(text), Source::Field { tag, path: path.into() }] {
            app.clip_copy(&source).unwrap();
            let system = app.take_clipboard_text().unwrap();
            write(&mut app, &empty);
            app.clip_paste(&to, Some(&system)).unwrap();
            assert_eq!(app.tags.read(tag, at + f.offset, f.kind.width()).unwrap(), before, "{path} {source:?}");
        }
    }
}
