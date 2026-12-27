//! Levels whose bytes come later, over invented files.

use std::cell::Cell;
use std::sync::Arc;

use h2_web::on_demand::read_parts;
use hostfs::{Fs, MemFs, Overlay, ReadOnly, portable};
use skybox::library;

use super::*;
use crate::app::art_reads::is_reading;

/// The disc as its worker has it.
struct Worker(Vec<(String, Arc<dyn ReadOnly>)>);

impl Worker {
    /// Answers all that is asked for. How many asks there were.
    fn serve(&self, bytes: &DiscBytes) -> usize {
        let asks = bytes.take_asks();
        for ask in &asks {
            let file = |name: &str| self.0.iter().find(|(n, _)| n == name).map(|(_, f)| Arc::clone(f));
            let runs = ask.files.iter().map(|f| (f.name.clone(), file(&f.name).expect("a file of the disc"), f.runs.clone()));
            let answer = read_parts(runs.collect());
            bytes.landed(ask.id, answer.as_deref().map_err(Clone::clone));
        }
        asks.len()
    }
}

/// A disc whose levels are no levels, and the files a page has of it.
fn disc() -> (Worker, DiscBytes, Arc<dyn Fs>) {
    let files: Vec<(String, Arc<dyn ReadOnly>)> =
        ["Yard.map", "pier.map"].into_iter().map(|n| (n.to_owned(), Arc::new(vec![7u8; 4096]) as Arc<dyn ReadOnly>)).collect();
    let bytes = DiscBytes::new(files.iter().map(|(n, _)| (n.clone(), 4096, None)).collect(), 1 << 20);
    let mut fs = Overlay::new(Arc::new(MemFs::new()));
    for (name, file) in bytes.files() {
        fs.add(&maps_path(name), file).unwrap();
    }
    (Worker(files), bytes, Arc::new(fs))
}

fn asked(parts: &mut Parts, map: &str) -> Result<usize, String> {
    let work = |cutter: &mut Cutter, sources: &mut dyn Sources| library::of_map(cutter, sources, map);
    parts.with(&mut Cutter::default(), &Files::default(), &work).map(|all| all.len()).map_err(|e| e.to_string())
}

#[test]
fn a_level_is_being_read_until_its_bytes_are_here_and_then_says_what_it_is() {
    let (worker, bytes, fs) = disc();
    let mut parts = Parts::new(bytes.clone());
    portable::scoped(fs, || {
        let why = asked(&mut parts, "yard").unwrap_err();
        assert!(is_reading(&why) && parts.landed == 0, "{why}");
        assert!((0..8).any(|_| {
            worker.serve(&bytes);
            !is_reading(&asked(&mut parts, "yard").unwrap_err())
        }));
        let why = asked(&mut parts, "YARD").unwrap_err();
        assert!(why.starts_with("YARD: ") && !why.contains("yard: "), "it says once which it is: {why}");
        assert_eq!((parts.landed, worker.serve(&bytes)), (1, 0), "and is not asked for again");
        parts.again();
        assert!(!is_reading(&why) && parts.landed == 2, "until somebody does");
    });
}

#[test]
fn a_level_the_disc_does_not_have_is_said_at_once() {
    let (_, bytes, fs) = disc();
    let mut parts = Parts::new(bytes);
    portable::scoped(fs, || {
        assert_eq!(asked(&mut parts, "tower").unwrap_err(), "tower: the open disc has no such level");
        assert_eq!(parts.landed, 0);
    });
}

#[test]
fn work_that_needs_no_level_is_done_once() {
    let (_, bytes, fs) = disc();
    let ran = Cell::new(0);
    let work = |_: &mut Cutter, _: &mut dyn Sources| ran.set(ran.get() + 1);
    portable::scoped(fs, || Parts::new(bytes).with(&mut Cutter::default(), &Files::default(), &work));
    assert_eq!(ran.get(), 1);
}

#[test]
fn another_level_of_the_same_disc_is_read_through_its_own_files() {
    let (_, bytes, _) = disc();
    let mut parts = Parts::new(bytes.clone());
    parts.follow(&bytes);
    assert_eq!(parts.landed, 0, "they are the same");
    let (_, other, _) = disc();
    parts.follow(&other);
    assert!(parts.landed == 1 && parts.bytes.is(&other));
}
