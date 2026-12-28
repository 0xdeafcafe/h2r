//! Invented scripts, taken from one set of tables to another by a document.
use super::*;

const VOID: u16 = 4;
const BOOL: u16 = 5;
const SHORT: u16 = 7;
const VOLUME: u16 = hs::type_names::TRIGGER_VOLUME;
const AI_NAME: u16 = hs::casts::types::AI;

/// No name of a level is known.
fn nothing(_: &str, _: &str) -> Option<u32> {
    None
}

/// The door is volume 2.
fn door(ty: &str, name: &str) -> Option<u32> {
    (ty == "trigger_volume" && name == "door").then_some(2)
}

fn empty() -> Scenario {
    Scenario::from_tables(&[], Vec::new(), &[], &[], &[]).unwrap()
}

/// The functions an executable would say, two of them called by no script
/// of the map.
fn functions(on: &Scenario) -> Catalog {
    let mut all = Catalog::of_map(on).unwrap();
    for (index, name, returns, takes) in [
        (300, "invented_pair", VOID, vec![SHORT, SHORT]),
        (301, "invented_inside", BOOL, vec![VOLUME]),
        (302, "invented_order", VOID, vec![AI_NAME]),
    ] {
        let name = name.to_owned();
        all.teach(&Signature { index, name, returns, takes: Some(takes) }).unwrap();
    }
    all
}

fn with(on: &Scenario, source: &str, find: Find<'_>) -> Scenario {
    let resolve = |_: u16, ty: &str, token: &[u8]| find(ty, std::str::from_utf8(token).ok()?);
    let options = Options {
        resolve: Some(&resolve),
        ..Options::default()
    };
    hs::compile(on, &functions(on), source, &options).unwrap().scenario
}

fn map() -> Scenario {
    let source = "(global short count 0)
        (script static void opening (sleep 30))
        (script static void kept (print \"here\"))";
    with(&empty(), source, &nothing)
}

#[test]
fn the_changed_scripts_are_said_and_made_again() {
    let was = map();
    let (none, same) = said(&was, &was, &functions(&was), &nothing).unwrap();
    assert_eq!((none, same.table_bytes()), (None, was.table_bytes()));
    let first = with(&was, "(script static void opening (begin (sleep 5) (invented_pair 1 2)))", &nothing);
    let now = with(
        &first,
        "(global short more 4)
         (script static void extra (begin (opening) (if (invented_inside door) (print \"in\"))))",
        &door,
    );
    let (doc, made) = said(&was, &now, &functions(&now), &door).unwrap();
    let doc = doc.unwrap();
    let defines: Vec<_> = doc.defines.iter().map(|d| (d.kind.as_str(), d.name.as_str(), d.was.is_some())).collect();
    assert_eq!(defines, [(GLOBAL, "more", false), (SCRIPT, "opening", true), (SCRIPT, "extra", false)]);
    let calls: Vec<_> = doc.calls.iter().map(|c| (c.index, c.returns.as_str())).collect();
    assert_eq!(calls, [(300, "void"), (301, "boolean")]);
    assert_eq!(doc.calls[1].takes, Some(vec!["trigger_volume".to_owned()]));

    made.verify_written().unwrap();
    assert_eq!(made.table_bytes(), compile(&was, &doc, &door).unwrap().table_bytes(), "the build makes the same");
    // Said again of what was made, it is the same document and tables.
    let (again, tables) = said(&was, &made, &functions(&now), &door).unwrap();
    assert_eq!((again, tables.table_bytes()), (Some(doc), made.table_bytes()));
}

/// What the author left of the map's own script is counted, and only that
/// makes the document the disc's in part.
#[test]
fn a_changed_script_says_how_much_of_the_maps_is_in_it() {
    let was = with(&empty(), "(script static void opening (begin (sleep 30) (print \"here\")))", &nothing);
    let of = |source: &str| {
        let now = with(&was, source, &nothing);
        said(&was, &now, &functions(&now), &nothing).unwrap().0.unwrap()
    };
    let changed = of("(script static void opening (begin (sleep 30) (print \"there\")))");
    assert_eq!((changed.defines[0].kept, changed.of_the_disc()), (1, true));
    let copied = of("(script static void again (begin (sleep 30) (print \"here\")))");
    assert_eq!((copied.defines[0].kept, copied.of_the_disc()), (2, true));
    let over = of("(script static void opening (begin (sleep 5) (print \"there\")))");
    assert_eq!((over.defines[0].kept, over.of_the_disc()), (0, false));
}

#[test]
fn a_script_that_does_not_compile_says_which_and_why() {
    let was = map();
    let now = with(&was, "(script static void opening\n (if (invented_inside door) (sleep 1)))", &door);
    // The level has no such volume: the editor says so when it is made.
    let why = said(&was, &now, &functions(&now), &nothing).unwrap_err();
    assert!(why.starts_with("the script opening does not compile:"), "{why}");
    assert!(why.contains("door"), "{why}");

    let mut doc = said(&was, &now, &functions(&now), &door).unwrap().0.unwrap();
    doc.calls.clear();
    let why = compile(&was, &doc, &door).unwrap_err();
    assert!(why.contains("invented_inside"), "{why}");
}

#[test]
fn scripts_edited_over_another_map_are_refused() {
    let was = map();
    let now = with(&was, "(script static void opening (sleep 5)) (script static void extra (opening))", &nothing);
    let doc = said(&was, &now, &functions(&now), &nothing).unwrap().0.unwrap();
    let on = |source: &str| compile(&with(&empty(), source, &nothing), &doc, &nothing).unwrap_err();
    let why = on("(script static void opening (sleep 31))");
    assert!(why.contains("the map's script opening is not the one"), "{why}");
    let why = on("(script static void other (sleep 30))");
    assert!(why.contains("has no script opening"), "{why}");
    let why = on("(script static void opening (sleep 30)) (script static void extra (sleep 1))");
    assert!(why.contains("has a script extra already"), "{why}");
}

#[test]
fn a_script_and_a_global_given_other_names_are_the_same_ones_when_made_again() {
    let empty = with(&empty(), "(global short count 0)", &nothing);
    let was = with(&empty, "(script static void opening (sleep 30))
        (script static void kept (begin (opening) (print \"here\")))
        (script static void after (set count 2))", &nothing);
    let at = |s: &Scenario, name: &str| s.scripts().iter().position(|d| d.name().unwrap() == name).unwrap();
    let (now, _) = was.with_definition_named(Item::Script(at(&was, "opening")), "first").unwrap();
    // The name the first let go is the second's now.
    let (now, _) = now.with_definition_named(Item::Script(at(&was, "after")), "opening").unwrap();
    let (now, _) = now.with_definition_named(Item::Global(0), "waves").unwrap();
    let catalog = functions(&now);
    let (doc, made) = said(&was, &now, &catalog, &nothing).unwrap();
    let doc = doc.unwrap();
    let sources = |s: &Scenario| definitions(s, &catalog).unwrap().into_iter().map(|d| d.source).collect::<Vec<_>>();
    assert_eq!(sources(&made), sources(&now), "{doc:?}");
    assert_eq!(sources(&compile(&was, &doc, &nothing).unwrap()), sources(&now));
    assert_eq!((made.scripts().len(), made.globals().len()), (3, 1), "no old one is left beside it");
    let waves = doc.defines.iter().find(|d| d.name == "waves").unwrap();
    assert_eq!((waves.from.as_deref(), waves.was.is_some()), (Some("count"), true));
}

/// Two that have each other's names, and a new one under a name the map's own
/// let go.
#[test]
fn scripts_take_names_from_each_other() {
    let was = map();
    let at = |s: &Scenario, name: &str| s.scripts().iter().position(|d| d.name().unwrap() == name).unwrap();
    let (opening, kept) = (Item::Script(at(&was, "opening")), Item::Script(at(&was, "kept")));
    let named = |s: &Scenario, item, name: &str| s.with_definition_named(item, name).unwrap().0;
    let swapped = named(&named(&named(&was, opening, "spare"), kept, "opening"), opening, "kept");
    let let_go = with(&named(&was, opening, "first"), "(script static void opening (first))", &nothing);
    for (now, count) in [(swapped, 2), (let_go, 3)] {
        let catalog = functions(&now);
        let (doc, made) = said(&was, &now, &catalog, &nothing).unwrap();
        let sources = |s: &Scenario| definitions(s, &catalog).unwrap().into_iter().map(|d| (d.item, d.source)).collect::<Vec<_>>();
        assert_eq!(sources(&made), sources(&now));
        assert_eq!(sources(&compile(&was, &doc.unwrap(), &nothing).unwrap()), sources(&now));
        assert_eq!(made.scripts().len(), count);
    }
}

/// A squad's new name goes with the scripts that name its starting
/// locations, though the level says nothing of what a script calls one.
#[test]
fn a_squad_with_another_name_keeps_its_starts_in_the_scripts() {
    const LEAD: u32 = 0xc003_0001;
    let old = |ty: &str, name: &str| (ty == "ai" && name == "marines/lead").then_some(LEAD);
    let was = with(&empty(), "(script static void opening (invented_order marines/lead))", &old);
    let catalog = functions(&was);
    let spellings = definitions(&was, &catalog)
        .unwrap()
        .iter()
        .flat_map(|d| &d.tokens)
        .filter(|t| was.word_of(t.datum).unwrap() == Some("marines/lead"))
        .map(|t| (t.datum, "crew/lead".to_owned()))
        .collect();
    let now = was.with_symbol_spellings(&spellings).unwrap();
    // The level knows its squads, and none of their starts.
    let squads = |ty: &str, name: &str| (ty == "ai" && name == "crew").then_some(3);
    let (doc, made) = said(&was, &now, &catalog, &squads).unwrap();
    let doc = doc.expect("the script says another name");
    assert!(doc.defines[0].source.contains("(invented_order crew/lead)"), "{}", doc.defines[0].source);
    let words = squad_starts(&made, &definitions(&made, &catalog).unwrap(), &catalog);
    assert_eq!(words, [(3, "lead".to_owned(), LEAD)]);
    assert_eq!(made.table_bytes(), compile(&was, &doc, &squads).unwrap().table_bytes(), "the build makes the same");

    // A start of another squad is not taken for it.
    let other = |ty: &str, name: &str| (ty == "ai" && name == "crew").then_some(4);
    assert!(said(&was, &now, &catalog, &other).unwrap_err().contains("crew/lead"));
}
