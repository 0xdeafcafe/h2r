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

/// The button that shapes a mouth says what it waits for, and a row of a
/// shape nothing has set yet sets it alone.
#[test]
fn a_mouth_waits_for_somebody_to_say_something() {
    let mut doc = Document::new("Lake", "example");
    let cast = acts::cast(&doc.to_timeline(), "miranda", [0.0; 3], 0.0).unwrap();
    let says = |speaker: Option<&str>| What::Dialogue(Line { sound: "d\\line".into(), speaker: speaker.map(str::to_owned), subtitle: String::new() });
    let face = Face { mouth: None, expression: Some("angry".into()) };
    let mut put = line::put(None, "face", 0, 30, What::Face(face.clone()));
    if let Change::AddClip { actor, .. } = &mut put {
        *actor = Some("miranda".into());
    }
    let made = line::change(&mut doc, &[cast, line::put(None, "line", 40, 20, says(None)), put]).unwrap();
    let id = *made.last().unwrap();
    let line = doc.to_timeline();
    let said = line::clips(&line, Kind::Dialogue)[0].clone();
    assert_eq!(mute(&line, &said), Some("Pick who says it first"));
    assert!(mute(&line, line.main.clip(id).unwrap()).unwrap().contains("nothing while its bar lasts"));
    let theirs = vec![acts::with(said.id, says(Some("miranda"))), Change::MoveClips { clips: vec![said.id], by: -20, to: None, ripple: Ripple::Off }];
    line::change(&mut doc, &theirs).unwrap();
    let line = doc.to_timeline();
    assert_eq!(mute(&line, line.main.clip(said.id).unwrap()), None);
    assert_eq!(mute(&line, line.main.clip(id).unwrap()), None);

    let open = shaped(&face, Shape::Open, 0.4).unwrap();
    assert_eq!(open.expression, face.expression);
    let both = shaped(&open, Shape::Wide, 1.0).unwrap().mouth.unwrap();
    assert_eq!((both.get(Shape::Open), both.get(Shape::Wide)), (Some(&Keyed::Fixed(0.4)), Some(&Keyed::Fixed(1.0))));
    assert_eq!(both.get(Shape::Round), None);
}

/// A line with a Face clip over it says whose mouth it is, and so does the
/// clip. Without an animation for the clip to be laid over, it is the
/// sound's.
#[test]
fn the_pane_says_which_mouth_has_the_say() {
    let mut doc = Document::new("Lake", "example");
    let cast = acts::cast(&doc.to_timeline(), "miranda", [0.0; 3], 0.0).unwrap();
    let theirs = |mut put: Change| {
        if let Change::AddClip { actor, .. } = &mut put {
            *actor = Some("miranda".into());
        }
        put
    };
    let says = What::Dialogue(Line { sound: "line".into(), speaker: Some("miranda".into()), subtitle: String::new() });
    let face = shaped(&Face { mouth: None, expression: None }, Shape::Open, 0.5).unwrap();
    let changes = [cast, line::put(None, "line", 0, 60, says), theirs(line::put(None, "talks", 0, 30, What::Face(face)))];
    line::change(&mut doc, &changes).unwrap();
    let told = |doc: &Document, kind: Kind| {
        let line = doc.to_timeline();
        let clip = line::clips(&line, kind)[0].clone();
        who_says(doc, &line, &clip).unwrap()
    };
    for kind in [Kind::Dialogue, Kind::Face] {
        let words = told(&doc, kind);
        assert!(words.starts_with("The sound's own mouth has the say"), "{words}");
    }
    let body = What::Body(Body::Animation { graph: "graph".into(), animation: "idle".into(), looped: true, anchor: None });
    line::change(&mut doc, &[theirs(line::put(None, "stands", 0, 60, body))]).unwrap();
    let words = told(&doc, Kind::Dialogue);
    assert!(words.starts_with("The Face clip \"talks\" has the say") && words.ends_with("shut for 1.0 s of the line"), "{words}");
    assert!(told(&doc, Kind::Face).starts_with("This has the say"));
    let line = doc.to_timeline();
    assert_eq!(who_says(&doc, &line, line::clips(&line, Kind::Body)[0]), None);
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
