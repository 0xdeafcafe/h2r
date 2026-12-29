use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn an_enum_lists_its_named_values_and_search_narrows_them() {
    let all = names(&["off", "_", "on", "", "full_auto"]);
    let listed = values(&all, "");
    assert_eq!(
        listed,
        [
            Choice {
                value: 0,
                name: "Off".into()
            },
            Choice {
                value: 2,
                name: "On".into()
            },
            Choice {
                value: 4,
                name: "Full auto".into()
            },
        ]
    );
    let auto: Vec<u32> = values(&all, "AUTO full").iter().map(|c| c.value).collect();
    assert_eq!(auto, [4]);
    let by_number: Vec<u32> = values(&all, "2").iter().map(|c| c.value).collect();
    assert_eq!(by_number, [2]);
}

/// A sparse definition still fits four segments. Filtering the longer
/// list keeps both the displayed group name and its stored index.
#[test]
fn segment_and_dropdown_names_follow_the_row() {
    let mut list = names(&["none", "first", "_", "second", "_", "weap"]);
    let segments = values(&list, "");
    assert_eq!(segments.len(), 4);
    assert_eq!(segments[3].value, 5);
    assert_eq!(segments[3].name, row::choice_text(&list, 5));
    list.push("other".into());
    assert_eq!(values(&list, "").len(), 5);
    assert_eq!(values(&list, "weapon"), [segments[3].clone()]);
}

#[test]
fn switches_list_every_bit_named_or_not() {
    let all = bits(&names(&["loud", "_", "quiet"]), 8);
    assert_eq!(all.len(), 8);
    assert_eq!(all[0].name.as_deref(), Some("loud"));
    assert_eq!(all[0].label, "Loud");
    assert_eq!(
        (all[1].name.as_deref(), all[1].label.as_str()),
        (None, "Bit 1")
    );
    assert_eq!(all[7].label, "Bit 7");
}

#[test]
fn a_typed_number_must_fit_the_field() {
    assert_eq!(number("9", 2), Ok(9));
    assert_eq!(number(" 0xff ", 1), Ok(255));
    assert_eq!(number("65535", 2), Ok(65535));
    assert_eq!(
        number("65536", 2),
        Err("Type a whole number from 0 to 65535.".into())
    );
    assert!(number("-1", 2).is_err());
    assert!(number("auto", 4).is_err());
}

#[test]
fn decimal_is_offered_for_four_bytes_only() {
    assert_eq!(views(4), View::ALL);
    assert_eq!(views(2), [View::Int, View::Hex]);
}

/// 5,000 tags of one kind and one of another, in an invented map: the
/// reference list has every tag the kind allows, with no cap, and search
/// and the kind narrow it.
#[test]
fn a_reference_lists_every_allowed_tag_with_no_cap() {
    use map::{
        CacheType, Map,
        build::{Block, TagPayload, TagSet},
    };
    const COUNT: usize = 5_000;
    let demo = FourCC(*b"demo");
    let other = FourCC(*b"othr");
    let mut set = TagSet::new(CacheType::Multiplayer, "many_tags", "test");
    set.add_group(demo, None, None);
    set.add_group(other, None, None);
    for i in 0..COUNT {
        set.add_tag(
            demo,
            &format!("things\\thing_{i:04}"),
            TagPayload::Built(Block::zeroed(8)),
        )
        .unwrap();
    }
    set.add_tag(
        other,
        "things\\odd_one",
        TagPayload::Built(Block::zeroed(8)),
    )
    .unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut doc = TagDoc::default();
    doc.load(&mut Map::from_reader(std::io::Cursor::new(bytes)).unwrap())
        .unwrap();

    assert_eq!(tags(&doc, &[demo], None, "").len(), COUNT);
    // An empty field that takes both starts with the kind that is suggested.
    let mut rest = tags(&doc, &[], None, "");
    assert_eq!(link::by_kind(&mut rest, [other]), [(other, 1), (demo, COUNT)]);
    assert_eq!(rest[0].name, "things\\odd_one");
    assert_eq!(rest[1].name, "things\\thing_0000", "the others keep their order");
    assert_eq!(link::by_kind(&mut rest, []), [(other, 1), (demo, COUNT)], "with none suggested they stay as they are");
    // The kinds to press beside it: the suggested first, the others by name.
    let named = |group: FourCC| if group == demo { "Zebra".to_owned() } else { "ant".to_owned() };
    let listed = |suggested: &[FourCC]| link::kind_rows(&rest, suggested, named).into_iter().map(|(group, _, many)| (group, many)).collect::<Vec<_>>();
    assert_eq!(listed(&[]), [(other, 1), (demo, COUNT)]);
    assert_eq!(listed(&[demo]), [(demo, COUNT), (other, 1)]);
    assert_eq!(kinds(&doc, &[demo]), [demo]);
    assert_eq!(
        tags(&doc, &[], None, "").len(),
        COUNT + 1,
        "no groups: any tag"
    );
    assert_eq!(kinds(&doc, &[]), [demo, other]);
    assert_eq!(tags(&doc, &[], Some(other), "").len(), 1);
    let found: Vec<&str> = tags(&doc, &[demo], None, "thing 4999")
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(found, ["things\\thing_4999"]);
    assert!(tags(&doc, &[demo], None, "odd").is_empty());
    // A name that starts with the word comes before a hit on the folders
    // or the kind: `o` is in every `demo` tag's group, `odd_one` starts it.
    let o = tags(&doc, &[], None, "o");
    assert_eq!(o.len(), COUNT + 1);
    assert_eq!(o[0].name, "things\\odd_one");
    assert_eq!(o[1].name, "things\\thing_0000", "the rest in the map's order");
    // The Recent row: the visited tags the field takes, newest first.
    let odd = doc.tags().iter().find(|t| t.group == other).unwrap().id;
    let first = doc.tags().iter().find(|t| t.group == demo).unwrap().id;
    let visited = [odd, first, TagId(0xdead_beef)];
    let names = |list: Vec<&TagEntry>| list.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(recent(&doc, &visited, &[demo], None)), ["things\\thing_0000"]);
    assert_eq!(names(recent(&doc, &visited, &[], None)), ["things\\odd_one", "things\\thing_0000"]);
    assert_eq!(names(recent(&doc, &visited, &[], Some(other))), ["things\\odd_one"]);
}

#[test]
fn search_cursor_stays_in_results_and_never_clears_a_reference() {
    let mut cursor = None;
    let enter = SearchKeys { enter: true, ..Default::default() };
    assert_eq!(enter.step(&mut cursor, 3), None);
    let up = SearchKeys { up: true, ..Default::default() };
    up.step(&mut cursor, 3);
    assert_eq!(enter.step(&mut cursor, 3), Some(2));
    let edit = SearchKeys { changed: true, ..Default::default() };
    edit.step(&mut cursor, 2);
    assert_eq!(enter.step(&mut cursor, 2), Some(0));
    let down = SearchKeys { down: true, ..Default::default() };
    down.step(&mut cursor, 2);
    down.step(&mut cursor, 2);
    assert_eq!(enter.step(&mut cursor, 2), Some(1));
    assert_eq!(enter.step(&mut cursor, 0), None);
    assert_eq!(cursor, None);
}
