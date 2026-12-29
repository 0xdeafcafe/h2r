use super::super::super::testing::Temp;
use super::*;

/// The editor on the invented map, with an edit no placement shows.
fn edited(t: &Temp) -> App {
    let mut app = super::super::super::testing::editor(t);
    app.session.set_tag_strings(vec!["a new name".into()]).unwrap();
    app
}

/// Steps until the copy is written or refused.
fn finish(edits: &mut Edits, app: &mut App, files: &Path, now: Instant) -> Option<Job> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let mut wanted = Wanted::default();
        edits.step(app, &Status::default(), false, files, now, &mut wanted);
        if let Some((_, job)) = wanted.open {
            return Some(job);
        }
        if !edits.waiting() {
            return None;
        }
        assert!(Instant::now() < end, "no copy");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_edit_is_copied_once_it_settles_and_once_only() {
    let t = Temp::new("level-edits-copy");
    let mut app = edited(&t);
    let (mut edits, now) = (Edits::default(), Instant::now());
    let step = |edits: &mut Edits, app: &mut App, reading, now| {
        let mut wanted = Wanted::default();
        edits.step(app, &Status::default(), reading, &t.0, now, &mut wanted);
        assert!(wanted.open.is_none());
    };
    step(&mut edits, &mut app, false, now);
    assert!(edits.waiting() && edits.writing.is_none(), "it may go on");
    app.session.set_tag_strings(vec!["another name".into()]).unwrap();
    step(&mut edits, &mut app, false, now + SETTLE);
    assert!(edits.writing.is_none(), "it went on");
    step(&mut edits, &mut app, true, now + SETTLE * 2);
    assert!(edits.waiting() && edits.writing.is_none(), "the process still reads");
    step(&mut edits, &mut app, false, now + SETTLE * 2);
    assert!(edits.writing.is_some());

    let job = finish(&mut edits, &mut app, &t.0, now).expect("a copy");
    assert!(job.params.keep && job.params.store.is_none() && job.params.region.is_none());
    assert_eq!(job.params.name, "example");
    let shared = job.params.shared.expect("where the shared maps are");
    assert_eq!(Some(shared.as_path()), app.session.source().and_then(|s| s.path.parent()));
    let source = std::fs::read(&app.session.source().unwrap().path).unwrap();
    assert_ne!(std::fs::read(&job.params.map).unwrap(), source, "the edit is in it");
    assert!(app.session.is_dirty(), "the document is as it was");
    assert_eq!((edits.handed(), edits.why()), (1, None));

    assert!(finish(&mut edits, &mut app, &t.0, now + SETTLE * 9).is_none(), "nothing changed since");
}

#[test]
fn a_copy_that_cannot_be_written_says_why_until_the_next_edit() {
    let t = Temp::new("level-edits-refused");
    let mut app = edited(&t);
    // No byte of the map is at address 1.
    app.session.set_tag_patches(vec![(1, vec![0; 4])]).unwrap();
    let (mut edits, now) = (Edits::default(), Instant::now());
    let mut wanted = Wanted::default();
    edits.step(&mut app, &Status::default(), false, &t.0, now, &mut wanted);
    assert!(finish(&mut edits, &mut app, &t.0, now + SETTLE).is_none());
    assert!(edits.why().is_some());
    assert_eq!(edits.handed(), 0);

    app.session.set_tag_patches(Vec::new()).unwrap();
    edits.step(&mut app, &Status::default(), false, &t.0, now, &mut wanted);
    assert!(finish(&mut edits, &mut app, &t.0, now + SETTLE).is_some());
    assert_eq!(edits.why(), None);
}

/// The process names a placed object it has no model of: one copy brings
/// the model, and its name leaving the status asks for no other.
#[test]
fn an_unread_object_asks_for_one_copy() {
    let t = Temp::new("level-edits-object");
    let app = super::super::super::testing::editor(&t);
    let mut edits = Edits::default();
    let status = Status { unread: vec![7], ..Default::default() };
    let asked = edits.mark(&app, &status);
    assert_ne!(asked, edits.sent);
    edits.sent = asked.clone();
    assert_eq!(edits.mark(&app, &Status::default()), asked);
}

/// What the level places and its map lacks is in the copy, and the placements
/// are told by the numbers the copy has for it.
#[test]
fn a_copy_has_the_tags_the_map_lacks_under_numbers_of_its_own() {
    use crate::app::{Action, own_tags::tests as rifles};

    let t = Temp::new("level-edits-brought");
    let file = t.map("example");
    std::fs::write(&file, rifles::level()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(file));
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    let (mut edits, now) = (Edits::default(), Instant::now());
    edits.see_brought(&app);
    assert_eq!(edits.mark(&app, &Status::default()).own_tags, None, "it has all it places");

    rifles::one_rifle(&mut app);
    let placed = app.brought_placed();
    assert_eq!(placed.len(), 1, "the rifle that has its own model");
    let rifle = placed.first().unwrap().0;
    let mut wanted = Wanted::default();
    edits.step(&mut app, &Status::default(), false, &t.0, now, &mut wanted);
    let copy = finish(&mut edits, &mut app, &t.0, now + SETTLE).expect("a copy");
    assert_eq!(edits.why(), None);
    let number = copy.numbers[&rifle];
    let map = ::map::Map::open(&copy.params.map).unwrap();
    let there = map.tags().iter().find(|tag| tag.id.0 == number).expect("the number is one of the copy's tags");
    assert_eq!(there.name, app.tags.tag(TagId(rifle)).map(|tag| tag.name.clone()));

    let said = super::super::Said { numbers: copy.numbers, ..Default::default() };
    assert_eq!((said.number(rifle), said.number(7)), (number, 7), "and the map's own keep theirs");
}
