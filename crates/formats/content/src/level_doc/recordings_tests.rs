//! Invented recordings, changed, written and read back.
use super::*;

fn recording(name: &str, stream: Vec<u8>) -> Recording {
    Recording { name: name.into(), version: 4, control_version: 3, ticks: 40, stream }
}

/// Bytes with no long run in them twice.
fn bytes(n: u32) -> Vec<u8> {
    (0..n).flat_map(|i| i.wrapping_mul(0x9e37_79b1).to_le_bytes()).collect()
}

fn map() -> Vec<Recording> {
    vec![recording("arrive", bytes(60)), recording("leave", bytes(8)), recording("empty", Vec::new())]
}

fn numbered(rows: Vec<Recording>) -> Vec<(u32, Recording)> {
    (0..).zip(rows).collect()
}

/// `now` said over `was` in a level's document, and read back.
fn round(was: &[Recording], now: &[(u32, Recording)]) -> RecordingsDoc {
    let mut doc = LevelDoc::blank("example", "scnr:scenarios\\example", 0);
    doc.recordings = RecordingsDoc::of(was, now).unwrap();
    assert!(!doc.is_empty());
    let text = doc.to_toml().unwrap();
    let read = LevelDoc::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(read, doc, "{text}");
    let said = read.recordings.unwrap();
    said.check_source(was).unwrap();
    assert_eq!(said.apply(was).unwrap(), now, "{text}");
    let names: Vec<_> = now.iter().map(|(_, r)| r.name.as_str()).collect();
    assert_eq!(said.names(was.iter().map(|r| r.name.as_str()).collect()).unwrap(), names);
    said
}

#[test]
fn a_changed_stream_is_said_by_what_changed_of_it() {
    let was = map();
    assert_eq!(RecordingsDoc::of(&was, &numbered(was.clone())).unwrap(), None);
    let mut now = numbered(was.clone());
    let r = &mut now[0].1;
    r.ticks = 42;
    r.stream[20] ^= 0xff;
    r.stream.splice(100..100, [1, 2, 3]);
    r.stream.drain(200..204);
    let said = round(&was, &now);
    let [r] = said.changed.as_slice() else { panic!("{said:?}") };
    assert_eq!((r.at, r.name.as_str(), r.ticks, r.version), (0, "arrive", Some(42), None));
    assert_eq!((said.order, r.stream.len()), (None, 3));
    let put: usize = r.stream.iter().map(|s| splice_of(s).unwrap().1.len()).sum();
    assert!(put < 16, "the rest of the stream stays the map's: {:?}", r.stream);
}

#[test]
fn a_take_over_one_recording_and_one_gone_come_back() {
    let was = map();
    let mut take = recording("fresh", vec![9; 300]);
    take.control_version = 1;
    let said = round(&was, &[(1, take), (2, was[2].clone())]);
    assert_eq!(said.order.as_deref(), Some("1-2"));
    assert_eq!(said.changed[0].renamed.as_deref(), Some("fresh"));
    // A stream that starts as nothing, and one that ends as nothing.
    round(&was, &[(0, recording("arrive", Vec::new())), (1, was[1].clone()), (2, recording("empty", vec![1, 2]))]);
    let none = round(&was, &[]);
    assert_eq!((none.order.as_deref(), none.changed.len()), (Some(""), 0));
}

#[test]
fn streams_of_every_shape_read_back() {
    let long = bytes(80);
    let shapes = [
        vec![],
        vec![0; 5],
        vec![0; 40],
        vec![0; 41],
        long.clone(),
        long[4..].to_vec(),
        long[..316].to_vec(),
        [&long[..160], &long[150..]].concat(),
        [&long[200..], &long[..200]].concat(),
    ];
    for a in &shapes {
        for b in &shapes {
            let (was, now) = (recording("one", a.clone()), recording("one", b.clone()));
            let doc = RecordingDoc::of(0, &was, &now);
            doc.check().unwrap();
            assert_eq!(doc.apply(&was).unwrap(), now, "{:?}", doc.stream);
        }
    }
}

#[test]
fn what_does_not_fit_the_map_is_refused() {
    let was = map();
    let mut now = numbered(was.clone());
    now[0].1.stream[3] ^= 1;
    let said = RecordingsDoc::of(&was, &now).unwrap().unwrap();
    let mut other = was.clone();
    other[1].stream[0] ^= 1;
    assert!(said.check_source(&other).is_err());
    assert!(said.check_source(&was[..2]).is_err());
    other[0] = recording("arrive", vec![0; 2]);
    assert!(said.apply(&other).unwrap_err().contains("not in its stream"));
    other[0].name = "depart".into();
    assert!(said.apply(&other).unwrap_err().contains("no recording arrive"));

    let with = |change: &dyn Fn(&mut RecordingsDoc)| {
        let mut doc = said.clone();
        change(&mut doc);
        doc.check()
    };
    assert!(with(&|_| ()).is_ok());
    assert!(with(&|d| d.changed.clear()).is_err(), "it says nothing");
    assert!(with(&|d| d.changed[0].at = 3).is_err());
    assert!(with(&|d| d.changed.push(d.changed[0].clone())).is_err());
    assert!(with(&|d| d.order = Some("0-3".into())).is_err());
    assert!(with(&|d| d.changed[0].renamed = Some("x".repeat(32))).is_err());
    for stream in [&["4"][..], &["4 0"], &["4 1 zz"], &["4 1 00 0"], &["9 1 00", "4 1 00"], &["4 2", "5 1"]] {
        let stream: Vec<String> = stream.iter().map(|s| (*s).to_owned()).collect();
        assert!(with(&|d| d.changed[0].stream = stream.clone()).is_err(), "{stream:?}");
    }
    let mut added = said;
    added.order = Some("0-2 +1".into());
    assert!(added.apply(&was).unwrap_err().contains("adds no recording"));
}
