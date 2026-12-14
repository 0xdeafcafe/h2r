use super::*;

#[test]
fn a_plain_name_is_its_base() {
    let n = parse("Concrete Floor");
    assert_eq!(n.base, "concrete floor");
    assert_eq!(n.special, None);
    assert!(n.symbols.is_empty() && n.lightmap.is_empty());
    assert!(n.drawn() && n.collides() && !n.two_sided());
}

#[test]
fn the_duplicate_suffix_goes() {
    assert_eq!(parse("metal.001").base, "metal");
    assert_eq!(parse("metal.01").base, "metal.01");
    assert_eq!(parse("metal.0012").base, "metal.0012");
}

#[test]
fn lightmap_parameters_are_taken_off_either_end() {
    let n = parse("floor lm:2.5");
    assert_eq!(n.base, "floor");
    assert_eq!(n.lightmap, vec![("lm".to_string(), 2.5)]);
    let n = parse("hl:1 ds:3 floor lp:0.5");
    assert_eq!(n.base, "floor");
    assert_eq!(n.lightmap.len(), 3);
    assert_eq!(n.lightmap[2], ("lp".to_string(), 0.5));
    assert_eq!(parse("lm:x floor").base, "lm:x floor");
}

#[test]
fn skies_are_read_with_their_number() {
    assert_eq!(parse("+sky").special, Some(Special::Sky(None)));
    assert_eq!(parse("+sky1").special, Some(Special::Sky(Some(1))));
    assert_eq!(parse("+skyline").special, None);
    let sky = parse("+sky");
    assert!(!sky.drawn() && sky.collides());
}

#[test]
fn specials_draw_and_collide_by_kind() {
    assert_eq!(parse("+portal").special, Some(Special::Portal));
    for (n, collides) in [("+portal", false), ("+weatherpoly", false), ("+media", false), ("+unused", false), ("+seamsealer", true)] {
        let n = parse(n);
        assert!(!n.drawn());
        assert_eq!(n.collides(), collides);
    }
}

#[test]
fn symbols_are_collected_in_order() {
    let n = parse("wall!@");
    assert_eq!(n.base, "wall");
    assert_eq!(n.symbols, vec!['!', '@']);
    assert!(!n.drawn() && !n.collides());
    assert_eq!(parse("a%%?").symbols, vec!['%', '?']);
}

#[test]
fn two_sided_symbols() {
    let n = parse("glass%");
    assert_eq!(n.base, "glass");
    assert!(n.two_sided() && n.drawn() && n.collides());
    assert!(parse("glass?").two_sided());
}

#[test]
fn at_draws_nothing_and_bang_collides_nothing() {
    let at = parse("clip@");
    assert!(!at.drawn() && at.collides());
    let bang = parse("deco!");
    assert!(bang.drawn() && !bang.collides());
    for s in ["fog$", "gone.", "gone;"] {
        let n = parse(s);
        assert!(!n.drawn() && !n.collides(), "{s}");
    }
    assert!(!parse("lit*").drawn() && parse("lit*").collides());
}

#[test]
fn inert_symbols_are_listed() {
    assert_eq!(parse("a#^").inert(), vec!['#', '^']);
    assert_eq!(parse("a%!@").inert(), Vec::<char>::new());
    assert_eq!(parse("a*").inert(), vec!['*']);
}

#[test]
fn the_suffix_comes_off_before_the_symbols() {
    let n = parse("Glass%.001 lm:2");
    assert_eq!(n.base, "glass");
    assert_eq!(n.symbols, vec!['%']);
    assert_eq!(n.lightmap.len(), 1);
}
