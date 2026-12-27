//! What the pane at the right makes of what is typed and picked in it.
use super::*;
use ::workspace::cinematic::timeline::Track;

/// A clip on a track of `kind`, by itself.
fn clip(what: What, at: u32, len: u32) -> (Document, u64) {
    let mut doc = Document::new("Lake", "example");
    let made = line::change(&mut doc, &[line::put(None, "one", at, len, what)]).unwrap();
    (doc, *made.last().unwrap())
}

fn edited(doc: &Document, whose: &Words, words: &str) -> Option<Vec<Change>> {
    match wrote(doc, &doc.to_timeline(), whose, words)? {
        Edit::Line(changes) => Some(changes),
        _ => None,
    }
}

#[test]
fn words_go_where_they_belong_and_a_name_is_never_empty() {
    let (mut doc, id) = clip(What::Title(TitleCard { title: "title".into(), text: "The lake".into() }), 30, 60);
    let changes = edited(&doc, &Words::Card(id), " Delta Halo ").unwrap();
    line::change(&mut doc, &changes).unwrap();
    let line = doc.to_timeline();
    let What::Title(card) = &line.main.clip(id).unwrap().what else { panic!("still a title") };
    assert_eq!((card.title.as_str(), card.text.as_str()), ("title", "Delta Halo"));

    let changes = edited(&doc, &Words::Clip(id), "Where we are").unwrap();
    line::change(&mut doc, &changes).unwrap();
    assert_eq!(doc.to_timeline().main.clip(id).unwrap().name, "Where we are");
    assert_eq!(edited(&doc, &Words::Clip(id), "  "), None);
    assert_eq!(edited(&doc, &Words::Subtitle(id), "Cortana?"), None, "a title has no subtitle");
    assert_eq!(edited(&doc, &Words::Clip(id + 100), "gone"), None);

    assert_eq!(wrote(&doc, &line, &Words::Title, "Lake"), None, "it is called that already");
    assert_eq!(wrote(&doc, &line, &Words::Title, ""), None);
    let Some(Edit::About { title, .. }) = wrote(&doc, &line, &Words::Title, "The arrival") else { panic!("a new name") };
    assert_eq!(title.as_deref(), Some("The arrival"));
}

#[test]
fn a_part_that_gets_another_name_keeps_its_tracks() {
    let mut doc = Document::new("Lake", "example");
    let line = doc.to_timeline();
    let cast = acts::cast(&line, "miranda", [1.0, 2.0, 3.0], 0.0).unwrap();
    line::change(&mut doc, &[cast]).unwrap();
    let was = doc.to_timeline().cast[0].name.clone();
    let changes = edited(&doc, &Words::Actor(was.clone()), "keyes").unwrap();
    line::change(&mut doc, &changes).unwrap();
    let line = doc.to_timeline();
    assert_eq!((line.cast[0].name.as_str(), line.cast[0].object.as_str()), ("keyes", "miranda"));
    let theirs = |t: &&Track| t.actor.as_deref() == Some(was.as_str());
    assert_eq!(line.main.tracks.iter().filter(theirs).count(), 0, "no track is still called {was}'s");
}

#[test]
fn the_fields_show_the_playhead_inside_a_bar_and_where_it_has_come_in_outside() {
    let (doc, id) = clip(What::Fade(Colour { colour: [0.0; 3], amount: Keyed::Fixed(1.0) }), 30, 60);
    let line = doc.to_timeline();
    let mut c = line.main.clip(id).unwrap().clone();
    assert_eq!((inside(&c, 40), inside(&c, 30), inside(&c, 90), inside(&c, 0)), (40, 30, 30, 30));
    c.fade_in.ticks = 15;
    assert_eq!(inside(&c, 0), 45);
    c.fade_in.ticks = 60;
    assert_eq!(inside(&c, 0), 89, "still inside");
}

/// Each value the timeline can have keys on says what it is, in a unit a
/// person knows.
#[test]
fn every_value_says_what_it_is_in_a_unit_a_person_knows() {
    for (prop, _) in PROPS {
        assert_ne!(about(prop), about(""), "{prop} says what it is");
        let (by, words, speed, _) = unit(prop);
        assert!(by > 0.0 && speed > 0.0, "{prop}: {by} {speed}");
        assert!(!(by != 1.0 && words.is_empty()), "{prop} is not in the document's unit, and says so");
        if let Some([lo, hi]) = ends(prop) {
            assert!(lo < hi, "{prop}: {lo} to {hi}");
        }
    }
}
