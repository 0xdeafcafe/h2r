use super::*;
use crate::app::map_cards_tests::Temp;

const ORDER: [&str; 4] = ["shared", "ascension", "lockout", "zanzibar"];

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

fn open(app: &App) -> bool {
    app.strip_pages().contains(&Page::Link(LinkPage::GettingReady))
}

fn ready_in_front(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::GettingReady)
}

#[test]
fn the_tab_comes_with_the_reading_and_goes_with_it() {
    let t = Temp::new("ready-comes");
    let mut app = app(&t);
    app.tick_getting_ready();
    assert!(!open(&app), "nothing is being read");
    app.hold_reading(&ORDER, 1);
    app.tick_getting_ready();
    assert!(ready_in_front(&app));
    // One of four, and 55 hundredths of the next.
    assert_eq!(app.page_title(app.front_page()), "Getting ready 38%");
    let reading = app.reading().unwrap();
    let states = ORDER.map(|stem| reading.level(stem));
    assert_eq!(states, [Level::Read, Level::Now(Some(0.55)), Level::Waiting, Level::Waiting]);
    assert_eq!(reading.level("mymap"), Level::Read, "one the reader does not have needs none");

    app.end_held_index(Ok(Default::default()));
    app.poll_index();
    app.tick_getting_ready();
    assert!(!open(&app) && app.home_front(), "it closes by itself, and Home is in front");
    app.tick_getting_ready();
    assert!(!open(&app), "the library is there");
}

#[test]
fn a_held_reading_never_has_its_library_ready() {
    let t = Temp::new("ready-row");
    let mut app = app(&t);
    app.hold_reading(&ORDER, 1);
    let tags = |app: &App| app.ready_work.rows().into_iter().find(|row| row.key == "tags").expect("the tag library's row");
    let row = tags(&app);
    assert!(row.is_left() && (row.done, row.of) == (1, 4), "it is at the level the page is at");
    app.let_reading_go();
    assert!(!tags(&app).is_left());
}

#[test]
fn a_tab_that_is_closed_stays_closed_and_the_reading_goes_on() {
    let t = Temp::new("ready-closed");
    let mut app = app(&t);
    app.hold_reading(&ORDER, 1);
    app.tick_getting_ready();
    app.close_link_page(LinkPage::GettingReady);
    app.tick_getting_ready();
    assert!(!open(&app) && app.reading().is_some());
    app.show_getting_ready();
    assert!(ready_in_front(&app), "the Library's bar brings it back");
}

#[test]
fn it_opens_behind_what_the_person_has_in_front() {
    let t = Temp::new("ready-behind");
    let mut app = app(&t);
    app.open_page("guide").unwrap();
    app.hold_reading(&ORDER, 1);
    app.tick_getting_ready();
    assert!(open(&app) && !ready_in_front(&app));
    app.end_held_index(Ok(Default::default()));
    app.poll_index();
    app.tick_getting_ready();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Guide), "what is in front stays there");
}

#[test]
fn a_reading_that_fails_says_why_and_is_tried_again() {
    let t = Temp::new("ready-fails");
    let mut app = app(&t);
    app.hold_reading(&ORDER, 1);
    app.tick_getting_ready();
    app.end_held_index(Err("lockout.txt: the file ends too soon".to_owned()));
    app.poll_index();
    app.tick_getting_ready();
    assert!(ready_in_front(&app));
    assert_eq!(app.reading_failed().map(|f| f.why.as_str()), Some("lockout.txt: the file ends too soon"));
    app.read_again();
    assert!(app.reading_failed().is_none() && app.index_error().is_none());
}

#[test]
fn both_readings_are_one_bar() {
    let of = |stage, done| Reading { stage, order: Arc::from([]), done, of: 4, part: None, first: true, both: true };
    let shares = [of(Stage::Disc, 0), of(Stage::Disc, 2), of(Stage::Tags, 0), of(Stage::Tags, 4)].map(|r| r.share());
    assert_eq!(shares, [Some(0.0), Some(0.25), Some(0.5), Some(1.0)]);
    assert_eq!(of(Stage::Tags, 4).percent(), Some(99), "not all of it until it is over");
    assert_eq!((of(Stage::Disc, 2).levels_read(), of(Stage::Tags, 1).levels_read()), (2, 4));
    let uncounted = Reading { of: 0, ..of(Stage::Disc, 0) };
    assert_eq!((uncounted.share(), uncounted.level("lockout")), (None, Level::Waiting));
}
