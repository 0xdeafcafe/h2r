//! The page's cutting of a style level by level, with invented halls for
//! what a level gives.

use super::super::cuts::{Cuts, Cutting, News, Wants, goes_on, has_all};
use super::*;

/// A style of two levels, a hall in each. The second level's material comes
/// before the one both have.
fn two_levels() -> (Style, [Stock; 2]) {
    let level = |key: &str, bays: usize, materials: &[&str]| Stock {
        sources: vec![source(key, hall(bays))],
        materials: materials.iter().map(|name| Material::new(name, false)).collect(),
        colours: materials.iter().map(|_| Some([120, 130, 140])).collect(),
        notes: Vec::new(),
    };
    let style = Style::new("pair", "Pair", &["one", "two"], &[]);
    (style, [level("hall-1", 3, &["stone_wall"]), level("hall-2", 5, &["metal_floor", "stone_wall"])])
}

fn disc(n: u32) -> [PathBuf; 1] {
    [PathBuf::from(format!("disc/{n}"))]
}

fn cut_of(level: &str) -> Option<Wants> {
    Some(Wants::Cut(level.into()))
}

/// The style with its first level alone, and whole.
fn both() -> [Ready; 2] {
    let (style, levels) = two_levels();
    let [one, two] = levels.map(|stock| stock.to_bytes().unwrap());
    let mut cuts = Cuts::default();
    assert_eq!(cuts.wants(), None);
    cuts.go_on(&disc(1), &style);
    assert_eq!(cuts.wants(), cut_of("one"));
    assert_eq!(cuts.wants(), None, "one at a time");
    cuts.heard("one", "Finding its structures", 3, 12);
    let at = Progress { doing: "Level 1 of 2: finding its structures".into(), done: 3, of: 12 };
    assert_eq!(cuts.state(), Some(Cutting::Runs(at)));

    cuts.cut("two", Ok(&two));
    assert_eq!(cuts.wants(), None, "what was not asked for is left alone");
    cuts.cut("one", Ok(&one));
    assert_eq!(cuts.wants(), cut_of("two"), "the next is cut while this is measured");
    assert!(cuts.turn(&|| false).is_none(), "a frame with no time over does nothing");
    let Some(News::First(first)) = cuts.turn(&|| true) else { panic!("the first level is enough to begin with") };
    assert!(cuts.is_part());
    assert!(cuts.turn(&|| true).is_none());

    cuts.cut("two", Ok(&two));
    let Some(News::All(all)) = cuts.turn(&|| true) else { panic!("all of it is in") };
    assert!(!cuts.is_part());
    assert_eq!((cuts.state(), cuts.wants()), (None, None));
    [first, all]
}

#[test]
fn a_style_is_there_with_its_first_level_and_then_whole() {
    let [first, all] = both();
    assert!(goes_on(&first, &all) && !goes_on(&all, &first));
    assert_eq!(first.styled.hold(0, &[]).unwrap().mass, all.styled.hold(0, &[]).unwrap().mass);

    // It makes what the style read in one go does.
    let (style, [mut stock, two]) = two_levels();
    stock.add(two);
    let whole = Ready::of(&style, stock);
    let made = |ready: &Ready| ready.attempts(1, 48, &Wish::default(), 1).into_iter().filter_map(Result::ok).collect::<Vec<_>>();
    assert!(!made(&whole).is_empty());
    assert_eq!(made(&all), made(&whole));
}

#[test]
fn a_cut_is_stopped_and_gone_on_with() {
    let (style, [one, _]) = two_levels();
    let one = one.to_bytes().unwrap();
    let mut cuts = Cuts::default();
    cuts.go_on(&disc(1), &style);
    assert_eq!(cuts.wants(), cut_of("one"));
    cuts.stop();
    assert_eq!((cuts.wants(), cuts.wants()), (Some(Wants::Stop), None));
    cuts.cut("one", Ok(&one));
    assert_eq!(cuts.state(), Some(Cutting::Held([0, 2], None)), "that came too late");

    cuts.resume();
    assert_eq!(cuts.wants(), cut_of("one"));
    cuts.cut("one", Err("the disc is not open".into()));
    assert_eq!(cuts.problem(), Some("one: the disc is not open"));
    assert_eq!(cuts.wants(), None, "it does not try again by itself");
    cuts.go_on(&disc(1), &style);
    assert_eq!(cuts.problem(), None);
    assert_eq!(cuts.wants(), cut_of("one"));
    cuts.cut("one", Ok(&[1, 2, 3]));
    assert!(cuts.problem().unwrap().contains("does not read"));

    // Another disc's levels are cut from the start.
    cuts.go_on(&disc(1), &style);
    assert_eq!(cuts.wants(), cut_of("one"));
    assert!(!cuts.is_from(&disc(2)));
    cuts.go_on(&disc(2), &style);
    assert_eq!((cuts.wants(), cuts.wants()), (Some(Wants::Stop), cut_of("one")));
}

#[test]
fn a_building_begun_with_the_first_level_stays_put_in_the_whole_style() {
    let [first, all] = both().map(Arc::new);
    let mut app = App::new();
    app.building_work(Of::Ready(first), "Opening", |ready, _| {
        let held = ready.styled.hold(0, &[]).unwrap();
        Ok(Done::Opened { hand: Box::new(InHand::new(ready, held)), name: "hall".into(), file: None, standing: None })
    })
    .unwrap();
    done(&mut app);
    app.building.set_ghost(Some(Stand { at: [10.0, 20.0, 1.0], turn: 37.0 }));
    app.building.carry(false);
    let far = |app: &App| {
        let hand = app.building.hand().unwrap();
        let end = hand.handles.iter().find(|h| h.id == "x-low").unwrap();
        app.building.ghost().unwrap().point(hand.grip(end).0)
    };
    let before = far(&app);

    let hand = app.building.hand().unwrap().clone();
    let handle = hand.handles.iter().find(|h| h.id == "x-high").unwrap().clone();
    app.building_work(Of::Ready(all), "Changing", move |ready, _| {
        let held = ready.styled.pull(&hand.held, &handle, 1).map_err(|e| e.to_string())?;
        Ok(Done::Changed(Box::new(InHand::new(ready, held))))
    })
    .unwrap();
    done(&mut app);
    assert!((long(&app) - 4.0 * BAY).abs() < 1e-3);
    let after = far(&app);
    assert!((0..3).all(|k| (before[k] - after[k]).abs() < 1e-2), "{before:?} {after:?}");
}

#[test]
fn a_saved_building_opens_with_its_own_levels_and_goes_on_in_the_style() {
    // The third level has the first one's hall too, under another name.
    let level = |name: &str, halls: &[(&str, usize)]| {
        let sources = halls.iter().map(|(key, bays)| {
            let mut source = source(key, hall(*bays));
            source.recipe.level = name.into();
            source
        });
        let stock = Stock {
            sources: sources.collect(),
            materials: vec![Material::new(&format!("{name}_wall"), false)],
            colours: vec![Some([120, 130, 140])],
            notes: Vec::new(),
        };
        (stock.clone(), stock.to_bytes().unwrap())
    };
    let (one, one_bytes) = level("one", &[("hall-1", 3)]);
    let (two, two_bytes) = level("two", &[("hall-2", 5)]);
    let (three, three_bytes) = level("three", &[("hall-3", 3), ("hall-4", 7)]);
    let style = Style::new("trio", "Trio", &["one", "two", "three"], &[]);
    let mut stock = one;
    stock.add(two);
    stock.add(three);
    let whole = Ready::of(&style, stock);
    let last = whole.styled.sources.iter().position(|s| s.key == "hall-4").unwrap();
    let form = whole.styled.form_of(&whole.styled.hold(last, &[]).unwrap(), "trio");

    let mut cuts = Cuts::default();
    cuts.go_on(&disc(1), &style);
    assert_eq!(cuts.wants(), cut_of("one"));
    cuts.put_first(&form);
    assert_eq!((cuts.wants(), cuts.wants()), (Some(Wants::Stop), cut_of("three")), "its own level is cut first");
    cuts.cut("three", Ok(&three_bytes));
    assert_eq!(cuts.wants(), cut_of("one"), "then the others, in their order");
    let Some(News::Own(own)) = cuts.turn(&|| true) else { panic!("its own level is enough to open it") };
    assert!(has_all(&own, &form));
    assert_eq!(own.styled.sources.len(), 1, "it takes from what its file names alone");
    assert_eq!(own.styled.hold_form(&form).unwrap().mass.skins.len(), hall(7).skins.len());

    cuts.cut("one", Ok(&one_bytes));
    let Some(News::First(first)) = cuts.turn(&|| true) else { panic!("the first level is in") };
    assert!(!has_all(&first, &form));
    assert_eq!(cuts.wants(), cut_of("two"));
    cuts.cut("two", Ok(&two_bytes));
    let Some(News::All(all)) = cuts.turn(&|| true) else { panic!("all of it is in") };
    let keys = |ready: &Ready| ready.styled.sources.iter().map(|s| s.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&all), keys(&whole), "whatever was cut first, the style is the same");
    assert!(has_all(&all, &form) && !goes_on(&own, &all));
    assert_eq!(all.styled.hold_form(&form).unwrap().mass, whole.styled.hold_form(&form).unwrap().mass);
}
