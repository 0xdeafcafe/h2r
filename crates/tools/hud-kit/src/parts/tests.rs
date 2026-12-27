use super::*;

const FILE: &str = "\
# The top.
name: tried
elements:
  # The number of things.
  - id: t.things
    kind: banner
    longest: \"THINGS\"
";

fn read(yaml: &str) -> Hud {
    data::parse(yaml).unwrap_or_else(|e| panic!("{e}\n{yaml}"))
}

fn at(x: i16, y: i16) -> At {
    At { anchor: None, full: (x, y), half: Some((x, y)), quarter: None }
}

fn full(hud: &Hud, id: &str) -> (i16, i16) {
    hud.element(id).unwrap_or_else(|| panic!("no {id}")).at.full
}

/// The files are as the kit writes them, and each part's first piece is at
/// its corner in every mode.
#[test]
fn the_kits_parts_read_and_are_written_as_they_are() {
    for ((name, yaml), part) in FILES.iter().zip(builtin()) {
        assert_eq!(part.to_yaml(), *yaml, "{name}");
        for mode in Mode::ALL {
            let at = part.hud.elements[0].at.offset(mode);
            assert!(at.is_none_or(|at| at == (0, 0)), "{name}: {at:?}");
        }
    }
}

/// A piece written on its own lines is the piece it was, for every piece of
/// every HUD that a part can have.
#[test]
fn a_piece_is_written_whole() {
    let mut seen = 0;
    for (name, yaml) in data::BUILTIN {
        for e in read(yaml).elements.iter().filter(|e| e.kind.world().is_none()) {
            let text: String = written(e, None).lines().map(|l| format!("  {l}\n")).collect();
            assert_eq!(read(&format!("name: x\nelements:\n{text}")).elements, [e.clone()], "{name}\n{text}");
            seen += 1;
        }
    }
    assert!(seen > 60, "{seen}");
}

#[test]
fn a_part_is_put_in_and_moved() {
    let parts = builtin();
    let counter = named(parts, "counter").unwrap();
    let (one, id) = put(FILE, 0, counter, "t.left", Some(&at(30, 0))).unwrap();
    assert_eq!(id, "t.left");
    let hud = read(&one);
    assert_eq!(hud.elements.iter().map(|e| e.id).collect::<Vec<_>>(), ["t.left.pill", "t.left.pill.end", "t.left.count", "t.things"]);
    assert_eq!((full(&hud, "t.left.pill"), full(&hud, "t.left.pill.end")), ((30, 0), (50, 0)));
    let count = hud.element("t.left.count").unwrap();
    assert_eq!((count.over, count.at.half, count.at.quarter), (Some("t.left.pill"), Some((30, 0)), None));
    assert!(one.contains("  # The number of things.\n  - id: t.things"), "{one}");

    // A taken name gets a number, and the first is left as it was.
    let (two, id) = put(&one, 99, counter, "t.left", Some(&at(60, 0))).unwrap();
    assert_eq!(id, "t.left-2");
    let hud = read(&two);
    assert_eq!((full(&hud, "t.left.count"), full(&hud, "t.left-2.count")), ((30, 0), (60, 0)));

    let u = &uses(&hud, parts)[0];
    let hud = read(&moved(&two, u, Mode::Full, (5, -2)).unwrap());
    assert_eq!((full(&hud, "t.left.pill.end"), full(&hud, "t.left.count")), ((55, -2), (35, -2)));
    assert_eq!(hud.element("t.left.count").unwrap().at.half, Some((30, 0)), "the other modes stay");
}

/// A line runs away from the corner it is put in; what the game places has
/// no place of ours.
#[test]
fn a_part_goes_where_it_can() {
    let parts = builtin();
    let line = named(parts, "line").unwrap();
    for (anchor, runs) in [(Anchor::BottomLeft, Justify::Start), (Anchor::TopRight, Justify::End), (Anchor::Centre, Justify::Centre)] {
        let (made, id) = put(FILE, 99, line, "t.words", Some(&At { anchor: Some(anchor), ..at(0, -58) })).unwrap();
        let hud = read(&made);
        let e = hud.element(&id).unwrap();
        assert_eq!(e.at.anchor, anchor);
        assert!(matches!(e.kind, Kind::Text { justify, .. } if justify == runs), "{:?}", e.kind);
    }
    let refused = |part: &str, at: At| put(FILE, 0, named(parts, part).unwrap(), "t.x", Some(&at)).unwrap_err();
    assert!(refused("message", at(1, 1)).contains("leave its place out"));
    assert!(refused("counter", At { anchor: Some(Anchor::TopLeft), ..at(0, 0) }).contains("grenade row"));
    assert!(put(FILE, 0, named(parts, "message").unwrap(), "t.x", None).is_ok());
}

/// The parts our own HUDs have, none of them out of place.
#[test]
fn our_huds_have_the_parts() {
    let mut found = Vec::new();
    for (name, yaml) in data::BUILTIN {
        for u in uses(&read(yaml), builtin()) {
            assert_eq!(u.drift, [], "{name}: {} is not as {} has it", u.id, u.part);
            if u.pieces.len() > 1 {
                found.push(format!("{} {}", u.id, u.part));
            }
        }
    }
    found.sort();
    assert_eq!(found, ["ff.lives icon-text", "forge.budget counter-wide", "forge.enemies counter", "forge.rebuild counter"]);
}

#[test]
fn a_piece_that_moved_is_found() {
    let forge = data::BUILTIN.iter().find(|(name, _)| *name == "forge").unwrap().1;
    let off = pieces::set(forge, "forge.enemies.count", "at.half", "[63, 1]").unwrap();
    let hud = read(&off);
    let all = uses(&hud, builtin());
    let u = all.iter().find(|u| u.id == "forge.enemies").unwrap();
    assert_eq!(u.part, "counter");
    assert_eq!(u.drift, [Drift { piece: "forge.enemies.count", mode: Mode::Half, by: (3, 1) }]);
}

/// Pieces picked in a HUD are a part that puts them back as they lay.
#[test]
fn a_part_is_made_from_picked_pieces() {
    let forge = data::BUILTIN.iter().find(|(name, _)| *name == "forge").unwrap().1;
    let own = |ids: &[&str]| ids.iter().map(|id| (*id).to_string()).collect::<Vec<_>>();
    let ids = own(&["forge.budget.pill", "forge.budget.pill.end", "forge.budget.count", "forge.budget.meter"]);
    let part = part_from(forge, &ids, "budget", "Budget", "what is left, and a strip of it").unwrap();
    assert_eq!(part.hud.elements.iter().map(|e| e.id).collect::<Vec<_>>(), ["budget.pill", "budget.pill.end", "budget.count", "budget.meter"]);
    assert_eq!(Part::parse("budget", &part.to_yaml()).unwrap(), part);
    let mut parts = builtin().to_vec();
    parts.push(part);
    let found = uses(&read(forge), &parts);
    assert!(found.iter().any(|u| u.id == "forge.budget" && u.part == "budget" && u.drift.is_empty()), "{found:?}");

    let wrong = |ids: &[&str], why: &str| {
        let e = part_from(forge, &own(ids), "p", "P", "p").unwrap_err();
        assert!(e.contains(why), "{e}");
    };
    wrong(&["forge.budget.count"], "pick that too");
    wrong(&["forge.nav.target"], "stands in the world");
    wrong(&["forge.budget.meter", "forge.tool"], "another corner");
    wrong(&["forge.prompt", "forge.tool"], "placed by the game");
    wrong(&[], "pick a piece first");
}

/// A changed part changes the HUDs that have it, and nothing else in them.
#[test]
fn a_changed_part_says_which_huds_it_changes() {
    let parts = builtin();
    let mut counter = named(parts, "counter").unwrap().clone();
    assert_eq!(changes(&data::BUILTIN, parts, &counter), []);
    counter.hud.elements[2].at.full = (0, 1);
    counter.hud.elements[2].at.half = Some((0, 1));
    let all = changes(&data::BUILTIN, parts, &counter);
    assert_eq!(all.iter().map(|c| c.hud.as_str()).collect::<Vec<_>>(), ["forge"]);
    assert_eq!(used_by(&data::BUILTIN, parts, "counter"), ["forge"]);
    let (before, after) = (read(&all[0].before), read(all[0].after.as_ref().unwrap()));
    let moved: Vec<_> = before.elements.iter().zip(&after.elements).filter(|(a, b)| a != b).map(|(a, b)| (a.id, b.at.full, b.at.quarter)).collect();
    assert_eq!(moved, [("forge.rebuild.count", (30, 1), Some((30, 0))), ("forge.enemies.count", (60, 1), Some((60, 0)))]);
    assert!(all[0].after.as_ref().unwrap().contains("# The enemies pill is the third place"));

    // A piece more, and a piece fewer.
    let mut end = counter.hud.elements.remove(1);
    end.id = "counter.cap";
    counter.hud.elements.push(end);
    let after = read(changes(&data::BUILTIN, parts, &counter)[0].after.as_ref().unwrap());
    assert!(after.element("forge.rebuild.pill.end").is_none());
    assert_eq!(full(&after, "forge.rebuild.cap"), (50, 0));
}

#[test]
fn what_is_no_part_is_refused() {
    let good = named(builtin(), "line").unwrap().to_yaml();
    let wrong = |yaml: &str, why: &str| {
        let e = Part::parse("line", yaml).unwrap_err();
        assert!(e.contains(why), "{e}");
    };
    wrong(&good.replacen("# Line: ", "", 1), "its first line");
    wrong(&good.replace("name: line", "name: words"), "write name: line");
    wrong(&good.replace("id: line", "id: words"), "line.words");
    wrong("# Line: none\nname: line\nelements: []\n", "a piece or more");
    assert!(Part::parse("A line", &good).is_err());
}

/// Rows of words are `spacing.hud_line` of the design file apart, or more.
/// Siege's are 14, as its file says: a block of four rows over the score plate.
#[test]
fn rows_of_words_are_a_line_apart() {
    let design = include_str!("../../../../../content/ui/design.yaml");
    let line: i16 = design.lines().find_map(|l| l.strip_prefix("  hud_line: ")).unwrap().parse().unwrap();
    let mut close = Vec::new();
    for (name, yaml) in data::BUILTIN {
        let hud = read(yaml);
        let rows: Vec<_> = hud
            .elements
            .iter()
            .filter_map(|e| match e.kind {
                Kind::Text { font: Font::Hud, justify, .. } => Some((e.at.anchor, justify, e.at.origin, e.at.full)),
                _ => None,
            })
            .collect();
        let near = |a: &(Anchor, Justify, Origin, (i16, i16)), b: &(Anchor, Justify, Origin, (i16, i16))| {
            let by = (a.3.1 - b.3.1).abs();
            (a.0, a.1, a.2, a.3.0) == (b.0, b.1, b.2, b.3.0) && by > 0 && by < line
        };
        if rows.iter().any(|a| rows.iter().any(|b| near(a, b))) {
            close.push(name);
        }
    }
    assert_eq!(close, ["siege"]);
}

#[test]
fn another_of_a_part_is_one_of_it_and_a_moved_piece_goes_back() {
    let parts = builtin();
    let (one, _) = put(FILE, 0, named(parts, "counter").unwrap(), "t.left", Some(&at(30, 0))).unwrap();
    let worded = pieces::set(&one, "t.left.count", "longest", "\"9\"").unwrap();
    let (two, id) = again(&worded, 3, &uses(&read(&worded), parts)[0]).unwrap();
    assert_eq!(id, "t.left-2");
    let hud = read(&two);
    let all = uses(&hud, parts);
    assert_eq!(all.iter().filter(|u| u.part == "counter").map(|u| u.id.as_str()).collect::<Vec<_>>(), ["t.left", "t.left-2"]);
    let (first, copy) = (hud.element("t.left.count").unwrap(), hud.element("t.left-2.count").unwrap());
    assert_eq!((copy.at, &copy.kind, copy.over), (first.at, &first.kind, Some("t.left-2.pill")));

    let moved = pieces::set(&one, "t.left.count", "at.full", "[33, 1]").unwrap();
    let drifted = uses(&read(&moved), parts).remove(0);
    assert_eq!(drifted.drift.len(), 1, "{:?}", drifted.drift);
    let back = read(&straight(&moved, &drifted).unwrap());
    assert_eq!(full(&back, "t.left.count"), (30, 0));
    assert!(uses(&back, parts)[0].drift.is_empty());
}
