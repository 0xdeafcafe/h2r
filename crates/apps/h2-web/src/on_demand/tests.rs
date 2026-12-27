//! Reads whose bytes come later, over invented files.

use std::io::{Read, Seek, SeekFrom};

use hostfs::{Fs, MemFs, Overlay, portable};

use super::*;

const MIB: u64 = 1 << 20;

/// A file whose every byte says where it is.
fn bytes(len: u64) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// The disc, as the worker has it.
struct Worker(Vec<(String, Arc<dyn ReadOnly>)>);

impl Worker {
    fn answer(&self, ask: &Ask) -> Result<Vec<u8>, String> {
        let files = ask
            .files
            .iter()
            .map(|f| {
                let file = self.0.iter().find(|(n, _)| *n == f.name).expect("a file of the disc");
                (f.name.clone(), Arc::clone(&file.1), f.runs.clone())
            })
            .collect();
        read_parts(files)
    }

    /// Answers everything `disc` asks for. How many asks there were.
    fn serve(&self, disc: &DiscBytes) -> usize {
        let asks = disc.take_asks();
        for ask in &asks {
            let answer = self.answer(ask);
            disc.landed(ask.id, answer.as_deref().map_err(Clone::clone));
        }
        asks.len()
    }
}

/// Two files of the disc, of which `sent` bytes of the first are here.
fn disc(len: u64, sent: u64, most: u64) -> (Worker, DiscBytes) {
    let (own, shared) = (bytes(len), bytes(len / 2));
    let mut ranges = Ranges { len, end: len, ..Ranges::default() };
    ranges.keep(0, &own[..sent as usize]);
    let files = vec![
        ("own.map".to_owned(), len, Some(SentMap::new(ranges).unwrap())),
        ("shared.map".to_owned(), len / 2, None),
    ];
    let worker = Worker(vec![("own.map".into(), Arc::new(own)), ("shared.map".into(), Arc::new(shared))]);
    (worker, DiscBytes::new(files, most))
}

fn fs(disc: &DiscBytes) -> Arc<dyn Fs> {
    let mut fs = Overlay::new(Arc::new(MemFs::new()));
    for (name, file) in disc.files() {
        fs.add(&scenario::maps_path(name), file).unwrap();
    }
    Arc::new(fs)
}

/// `len` bytes at `offset` of the file `name`, as a native reader has them.
fn part(fs: &Arc<dyn Fs>, name: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut file = portable::scoped(Arc::clone(fs), || portable::File::open(scenario::maps_path(name)))?;
    file.seek(SeekFrom::Start(offset))?;
    let mut out = vec![0; len];
    file.read_exact(&mut out)?;
    Ok(out)
}

#[test]
fn a_read_runs_again_when_its_bytes_are_here() {
    let (worker, disc) = disc(4 * MIB, 4096, MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    // Across the end of what was sent, over three parts.
    let mut read = || disc.read(&mut wait, || part(&fs, "own.map", 4000, 150_000).unwrap());
    assert_eq!(read(), None, "its bytes are on their way");
    assert_eq!(read(), None, "and it is not run while they are");
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(), Some(Ok(bytes(4 * MIB)[4000..154_000].to_vec())));
    assert_eq!(worker.serve(&disc), 0);
    assert_eq!(read(), Some(Ok(bytes(4 * MIB)[4000..154_000].to_vec())), "what is kept is not asked for again");
}

/// A reader can tell zeroes from the disc's bytes while it runs.
#[test]
fn a_run_knows_that_it_lacks_bytes() {
    let (worker, disc) = disc(4 * MIB, 4096, MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    let lacked = std::cell::Cell::new(false);
    let mut read = || {
        disc.read(&mut wait, || {
            part(&fs, "own.map", 0, 8).unwrap();
            assert!(!disc.lacks(), "what was sent is here");
            part(&fs, "own.map", MIB, 8).unwrap();
            lacked.set(disc.lacks());
        })
    };
    assert_eq!(read(), None);
    assert!(lacked.get());
    assert!(!disc.lacks(), "no read runs");
    worker.serve(&disc);
    assert_eq!(read(), Some(Ok(())));
    assert!(!lacked.get());
}

/// Bytes that are not here give zeroes to the first run alone, so it goes on
/// to the reader's other files and both come at once.
#[test]
fn one_run_finds_what_every_file_lacks() {
    let (worker, disc) = disc(4 * MIB, 16, MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    let both = || (part(&fs, "own.map", MIB, 8).unwrap(), part(&fs, "shared.map", MIB, 8).unwrap());
    assert_eq!(disc.read(&mut wait, both), None);
    let asks = disc.take_asks();
    assert_eq!(asks.len(), 1);
    let named: Vec<_> = asks[0].files.iter().map(|f| (f.name.as_str(), f.runs.as_slice())).collect();
    assert_eq!(named, [("own.map", &[(MIB, PART)][..]), ("shared.map", &[(MIB, PART)][..])]);
    disc.landed(asks[0].id, worker.answer(&asks[0]).as_deref().map_err(Clone::clone));
    let want = bytes(4 * MIB)[MIB as usize..][..8].to_vec();
    assert_eq!(disc.read(&mut wait, both), Some(Ok((want.clone(), want))));
}

/// A read whose second place is written at its first takes two asks.
#[test]
fn a_read_that_follows_what_it_read_asks_twice() {
    let mut own = bytes(4 * MIB);
    own[MIB as usize..][..8].copy_from_slice(&(3 * MIB).to_le_bytes());
    let worker = Worker(vec![("own.map".into(), Arc::new(own))]);
    let disc = DiscBytes::new(vec![("own.map".into(), 4 * MIB, None)], MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    let mut read = || {
        disc.read(&mut wait, || {
            let at = part(&fs, "own.map", MIB, 8).unwrap();
            part(&fs, "own.map", u64::from_le_bytes(at.try_into().unwrap()), 4).unwrap()
        })
    };
    assert_eq!(read(), None);
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(), None);
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(), Some(Ok(bytes(4 * MIB)[3 * MIB as usize..][..4].to_vec())));
}

#[test]
fn a_read_outside_is_an_error_and_not_zeroes() {
    let (_, disc) = disc(MIB, 4096, MIB);
    let fs = fs(&disc);
    let why = part(&fs, "own.map", 0x8000, 4).unwrap_err().to_string();
    assert!(why.contains("0x8000: not among the bytes"), "{why}");
    assert!(part(&fs, "own.map", 0, 4096).is_ok());
    assert!(disc.take_asks().is_empty(), "nothing is asked for it");
    let end = fs.stat(&scenario::maps_path("shared.map")).unwrap().len;
    assert_eq!(end, MIB / 2, "a file nothing was sent of has its size");
}

#[test]
fn the_oldest_parts_go_and_none_that_is_waited_for() {
    let (worker, disc) = disc(8 * MIB, 16, 4 * PART);
    let fs = fs(&disc);
    let read = |wait: &mut Wait, at: u64| disc.read(wait, || part(&fs, "own.map", at * PART, 3 * PART as usize).unwrap());
    let (mut a, mut b) = (Wait::default(), Wait::default());
    assert_eq!(read(&mut a, 1), None);
    assert_eq!(read(&mut b, 10), None, "it waits for room as well as for its bytes");
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(&mut b, 10), None);
    assert_eq!(worker.serve(&disc), 0, "the first has not taken its own yet");
    assert!(matches!(read(&mut a, 1), Some(Ok(_))));
    assert_eq!(read(&mut b, 10), None, "there is room, and it asks");
    assert_eq!(worker.serve(&disc), 1);
    assert!(matches!(read(&mut b, 10), Some(Ok(_))));
    assert!(disc.held() <= 4 * PART, "{}", disc.held());
    // One that is given up leaves its room.
    assert_eq!(read(&mut a, 20), None);
    drop(a);
    disc.take_asks();
    assert_eq!(read(&mut b, 30), None);
    assert_eq!(disc.take_asks().len(), 1);
}

#[test]
fn a_read_nobody_asks_for_any_more_leaves_its_room_and_can_come_back() {
    let (worker, disc) = disc(8 * MIB, 16, 4 * PART);
    let fs = fs(&disc);
    let read = |wait: &mut Wait, at: u64| disc.read(wait, || part(&fs, "own.map", at * PART, 3 * PART as usize).unwrap());
    let (mut left, mut next) = (Wait::default(), Wait::default());
    assert_eq!(read(&mut left, 1), None);
    assert_eq!(worker.serve(&disc), 1);
    // Its screen is gone, and its place is not.
    assert_eq!(read(&mut next, 10), None);
    for _ in 0..LEFT {
        assert_eq!(read(&mut next, 10), None, "the first may still be wanted");
        worker.serve(&disc);
    }
    assert_eq!(read(&mut next, 10), None, "there is room, and it asks");
    assert_eq!(worker.serve(&disc), 1);
    assert!(matches!(read(&mut next, 10), Some(Ok(_))));
    assert_eq!(read(&mut left, 1), None, "it asks anew");
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(&mut left, 1), Some(Ok(bytes(8 * MIB)[PART as usize..][..3 * PART as usize].to_vec())));
}

#[test]
fn what_cannot_come_says_why() {
    let (_, disc) = disc(8 * MIB, 16, MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    let big = disc.read(&mut wait, || part(&fs, "own.map", MIB, 2 * MIB as usize).unwrap());
    let why = big.unwrap().unwrap_err();
    assert!(why.contains("reads 2 MiB") && why.contains("keeps 1 MiB"), "{why}");
    let mut read = || disc.read(&mut wait, || part(&fs, "own.map", MIB, 4).unwrap());
    assert_eq!(read(), None);
    let asks = disc.take_asks();
    disc.landed(asks[0].id + 1000, Err("another map's".into()));
    assert_eq!(read(), None);
    disc.landed(asks[0].id, Err("the disc was taken out".into()));
    assert_eq!(read(), Some(Err("the disc was taken out".into())));
    disc.take_asks();
    assert_eq!(read(), None, "and the next call asks again");
    assert_eq!(disc.take_asks().len(), 1);
}

#[test]
fn only_so_many_reads_run_in_one_frame() {
    let (_, disc) = disc(MIB, MIB, MIB);
    let mut read = || disc.read(&mut Wait::default(), || 1);
    for _ in 0..RUNS {
        assert_eq!(read(), Some(Ok(1)));
    }
    assert_eq!(read(), None);
    disc.take_asks();
    assert_eq!(read(), Some(Ok(1)));
}

#[test]
fn a_read_inside_another_is_part_of_it() {
    let (worker, disc) = disc(4 * MIB, 16, MIB);
    let fs = fs(&disc);
    let mut wait = Wait::default();
    let mut read = || {
        disc.read(&mut wait, || {
            disc.read(&mut Wait::default(), || part(&fs, "own.map", MIB, 4).unwrap()).unwrap().unwrap()
        })
    };
    assert_eq!(read(), None);
    assert_eq!(worker.serve(&disc), 1);
    assert_eq!(read(), Some(Ok(bytes(4 * MIB)[MIB as usize..][..4].to_vec())));
}

#[test]
fn the_worker_reads_no_more_than_the_file() {
    let file: Arc<dyn ReadOnly> = Arc::new(bytes(100));
    let ask = |runs: Vec<(u64, u64)>| read_parts(vec![("own.map".into(), Arc::clone(&file), runs)]);
    let files = scenario::decode(&ask(vec![(10, 20), (90, 10)]).unwrap()).unwrap();
    assert_eq!((files[0].0.as_str(), files[0].1.held()), ("own.map", 30));
    assert!(ask(vec![(90, 11)]).unwrap_err().contains("past its end"));
    assert!(ask(vec![(u64::MAX, 2)]).unwrap_err().contains("past its end"));
    assert!(ask(vec![(0, u64::MAX)]).unwrap_err().contains("at once"));
}

#[test]
fn an_ask_is_the_json_the_page_reads() {
    let ask = Ask { id: 7, files: vec![AskFile { name: "own.map".into(), runs: vec![(65536, 131072)] }] };
    assert_eq!(ask.json(), r#"{"id":7,"files":[{"name":"own.map","runs":[[65536,131072]]}]}"#);
}
