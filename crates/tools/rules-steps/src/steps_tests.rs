use super::*;

const TEXT: &str = "rules \"T\" 1
type slayer

fn home(o: object) {
    o.moved = false
    reset_objective(o)
}

fn half(n: int) -> int = n / 2

on pickup(p, o) {
    if is_objective(o) and not o.gone {
        let mine = o.team == p.team
        // A comment.
        if mine and o.moved { home(o) } else if o.away >= 5s {
            score(p, 1)
        } else {
            hud_text(banner, \"FLAG TAKEN\")
        }
    }
    for each objectives f where not f.gone and
        f.team != none {
        f.away = f.away + 1t
    }
    if let who = o.carrier and who.alive { give(who, \"objects/weapons/rifle/br\") }
}
";

/// A step as one line: a place is in square brackets, a new line is `/`.
fn line(step: &Step) -> String {
    let pieces: Vec<String> = step.pieces.iter().map(|p| match p {
        Piece::Words(w) => w.clone(),
        Piece::Slot(s) => format!("[{}]", s.asks.map_or_else(|| s.text.clone(), str::to_owned)),
        Piece::Break => "/".to_owned(),
    }).collect();
    format!("{}{}: {}", "  ".repeat(step.depth), step.verb.title(), pieces.join(" ")).trim_end().to_owned()
}

fn block(text: &str, at: &str) -> Block {
    read(text, text.find(at).unwrap()).unwrap()
}

fn lines(b: &Block) -> Vec<String> {
    b.steps.iter().map(line).collect()
}

#[test]
fn a_handler_reads_as_when_if_else_each_set_and_do() {
    let b = block(TEXT, "is_objective");
    assert_eq!(b.head.name, "on pickup");
    assert_eq!(lines(&b), [
        "When: a player picks something up / p is the player, o is what it is",
        "  If: [o] is a flag, a bomb or a ball / and [o.gone] is false",
        "    Set: mine to whether [o.team] is [p.team]",
        "    If: [mine] is true / and [o.moved] is true",
        "      Do: home [o]",
        "    Else: if [o.away] is at least [5s]",
        "      Do: give [p] points: [1]",
        "    Else:",
        "      Do: write on [banner] the words [FLAG TAKEN]",
        "  For each: [objectives] called f / where [f.gone] is false / and [f.team] is not [none]",
        "    Set: [f.away] to [f.away + 1t]",
        "  If: there is [o.carrier] , called who / and [who.alive] is true",
        "    Do: give [who] the weapon [objects/weapons/rifle/br]",
    ]);
}

#[test]
fn a_function_says_what_it_is_given() {
    let b = block(TEXT, "o.moved = false");
    assert_eq!(lines(&b), ["When: another part of the script calls it with o", "  Set: [o.moved] to [false]", "  Do: send [o] back to its stand"]);
    assert_eq!(heads(TEXT).iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["home", "on pickup"]);
}

#[test]
fn a_place_with_no_steps_says_why() {
    let why = |text: &str, at: &str| read(text, text.find(at).unwrap()).unwrap_err();
    assert!(why(TEXT, "type").contains("cursor"));
    assert_eq!(why(TEXT, "n / 2"), "half works out one value and has no steps");
    assert_eq!(why("on tick {\n    a = 1\n", "a ="), "on tick has a bracket that is not closed");
    assert!(read("", 0).is_err());
    assert!(read(TEXT, TEXT.len() + 9).is_err());
}

#[test]
fn a_place_is_changed_in_the_text_and_nothing_else_is() {
    let b = block(TEXT, "is_objective");
    let words = b.steps[8].slots().nth(1).unwrap();
    assert_eq!(words.kind, SlotKind::Words);
    assert_eq!(put(words, "SO \"BIG\"").apply(TEXT), TEXT.replace("FLAG TAKEN", "SO \\\"BIG\\\""));
    let time = b.steps[5].slots().nth(1).unwrap();
    assert_eq!((time.kind, put(time, " 10s ").apply(TEXT)), (SlotKind::Time, TEXT.replace("5s", "10s")));
    assert_eq!(b.steps[12].slots().nth(1).unwrap().kind, SlotKind::Tag);
    assert_eq!(b.steps[10].slots().nth(1).unwrap().kind, SlotKind::Code);
}

const SMALL: &str = "on tick {\n    a = 1 // one\n    if b { c = 2 } else { d = 3 }\n}\n";

#[test]
fn an_added_step_goes_inside_or_after_and_has_its_gaps() {
    let b = block(SMALL, "a =");
    let add = |n, inside, new| b.add(SMALL, n, inside, new).apply(SMALL);
    assert_eq!(add(0, false, NewKind::Set), SMALL.replace("{\n    a", "{\n    <name> = <value>\n    a"));
    assert_eq!(add(1, true, NewKind::Score), SMALL.replace("// one", "// one\n    score(<player>, 1)"));
    let inside = add(2, true, NewKind::Call);
    assert_eq!(inside, SMALL.replace("{ c = 2 }", "{\n        <call>\n        c = 2 }"));
    let after = add(2, false, NewKind::If);
    assert_eq!(after, SMALL.replace("d = 3 }", "d = 3 }\n    if <test> {\n    }"));
    assert_eq!(gaps(&after).len(), 1);
    assert_eq!(gaps(SMALL), []);
    assert_eq!(lines(&block(&after, "a =")).last().unwrap(), "  If: [Pick what to ask]");
    let each = add(0, true, NewKind::Players);
    assert!(each.contains("for each players p {\n    }\n    a = 1"), "{each}");
    let twice = block(&each, "a =").add(&each, 1, true, NewKind::Players).apply(&each);
    assert!(twice.contains("    for each players p {\n        for each players q {\n        }\n    }"), "{twice}");
    let empty = "on init { }";
    assert_eq!(block(empty, "on").add(empty, 0, true, NewKind::Call).apply(empty), "on init {\n    <call>\n}");
}

#[test]
fn a_filled_gap_reads_as_what_was_picked() {
    let text = "on tick {\n    <name> = <value>\n    score(<player>, 1)\n}\n";
    let b = block(text, "<name>");
    assert_eq!(lines(&b)[1..], ["  Set: [Pick what to change] to [Pick a value]", "  Do: give [Pick a player] points: [1]"]);
    let first = b.steps[1].slots().next().unwrap();
    assert!(first.empty());
    assert_eq!(gaps(&put(first, "a").apply(text)).len(), 2);
}

#[test]
fn a_step_taken_out_takes_what_it_holds() {
    let b = block(SMALL, "a =");
    let gone = |n: usize| b.remove(SMALL, n).map(|e| e.apply(SMALL));
    assert_eq!(gone(0), None, "what starts it stays");
    assert_eq!(gone(2).unwrap(), "on tick {\n    a = 1 // one\n}\n");
    assert_eq!(gone(4).unwrap(), SMALL.replace("else { d = 3 }", ""));
    let block = block(TEXT, "is_objective");
    assert!(!block.remove(TEXT, 6).unwrap().apply(TEXT).contains("score("));
}

#[test]
fn a_match_reads_as_one_if_for_each_arm() {
    let text = "on tick {\n    match role {\n        Role.vip, Role.guard { a = 1 }\n        else { b = 1 }\n    }\n    c = 1\n}\n";
    assert_eq!(lines(&block(text, "match"))[1..], [
        "  If: it goes by what [role] is",
        "    If: it is [Role.vip] or [Role.guard]",
        "      Set: [a] to [1]",
        "    Else:",
        "      Set: [b] to [1]",
        "  Set: [c] to [1]",
    ]);
}

#[test]
fn a_statement_ends_with_its_line_unless_it_goes_on() {
    let text = "on tick {\n    a = b +\n        1; c = 2\n    d = (1\n        + 2)\n    e = x\n        or y\n    f(1)\n}\n";
    assert_eq!(lines(&block(text, "a =")).len(), 6);
}

#[test]
fn the_step_a_byte_is_in_is_the_deepest_that_has_it() {
    let b = block(TEXT, "is_objective");
    assert_eq!(b.at(TEXT.find("score(").unwrap()), 6);
    assert_eq!(b.at(TEXT.find("on pickup").unwrap()), 0);
    assert_eq!(b.at(TEXT.find("// A comment").unwrap()), 1);
}

#[test]
fn every_built_in_reads_and_its_ranges_are_its_own() {
    for text in [rules::builtin::SLAYER, rules::builtin::ODDBALL, rules::builtin::KING] {
        for head in heads(text) {
            let b = read(text, head.range.start).unwrap();
            assert!(b.steps.len() > 1, "{}", head.name);
            for step in &b.steps {
                assert!(step.whole.start <= step.range.start && step.range.end <= step.whole.end);
                for slot in step.slots() {
                    let same = text[slot.range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
                    assert_eq!(slot.text, same);
                }
            }
        }
    }
}
