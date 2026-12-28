use super::*;

pub(crate) struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("device-link-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn places(&self) -> Places {
        Places {
            content: self.0.join("content"),
            data: self.0.join("data"),
            module: None,
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `blocks` blocks of a file, each of its own.
pub(crate) fn bytes(blocks: u8) -> Vec<u8> {
    (0..blocks)
        .flat_map(|n| vec![n + 1; BLOCK as usize])
        .chain([9, 9, 9])
        .collect()
}

pub(crate) fn want(path: &str, bytes: &[u8]) -> (Want, Vec<Id>) {
    let (size, blocks) = cut(bytes, |_| true).unwrap();
    (
        Want {
            path: path.into(),
            size,
            id: of_blocks(size, &blocks),
        },
        blocks,
    )
}

/// Sends `bytes` as `path`; how many blocks went over.
fn send(store: &Store, path: &str, bytes: &[u8]) -> usize {
    let (file, blocks) = want(path, bytes);
    let mut part = store.begin(&file, blocks).unwrap();
    let needs = part.needs.clone();
    for n in &needs {
        part.take(
            *n,
            &block(&mut io::Cursor::new(bytes), file.size, *n).unwrap(),
        )
        .unwrap();
    }
    part.finish().unwrap();
    needs.len()
}

#[test]
fn only_what_changed_goes_over() {
    let temp = Temp::new("changed");
    let store = Store::new(temp.places());
    let mut map = bytes(5);
    let (file, _) = want("maps/a.map", &map);
    assert_eq!(
        store.lacks(Set::Disc, std::slice::from_ref(&file)).unwrap(),
        ["maps/a.map"]
    );
    assert_eq!(send(&store, "maps/a.map", &map), 6);
    store
        .commit(Set::Disc, std::slice::from_ref(&file), false)
        .unwrap();
    assert!(
        store.lacks(Set::Disc, &[file]).unwrap().is_empty(),
        "it is there"
    );

    map[BLOCK as usize * 3 + 100] = 77;
    let (file, _) = want("maps/a.map", &map);
    assert_eq!(
        send(&store, "maps/a.map", &map),
        1,
        "one block of the disc's map"
    );
    // The level that is played is another file that is mostly the disc's.
    let (play, _) = want("a.map", &map);
    assert_eq!(
        fs::read(temp.0.join("content/disc/maps/a.map")).unwrap()[BLOCK as usize * 3 + 100],
        4,
        "not before the commit"
    );
    store.commit(Set::Disc, &[file], false).unwrap();
    assert_eq!(send(&store, "a.map", &map), 0);
    store.commit(Set::Play, &[play], true).unwrap();
    assert_eq!(fs::read(temp.0.join("content/play/a.map")).unwrap(), map);
}

#[test]
fn a_copy_that_stopped_goes_on() {
    let temp = Temp::new("stopped");
    let store = Store::new(temp.places());
    let map = bytes(4);
    let (file, blocks) = want("a.map", &map);
    let mut part = store.begin(&file, blocks.clone()).unwrap();
    for n in [0, 2] {
        part.take(n, &block(&mut io::Cursor::new(&map), file.size, n).unwrap())
            .unwrap();
    }
    assert!(part.take(1, &[0; 5]).is_err(), "a block that is not it");
    drop(part);
    assert!(
        store
            .commit(Set::Play, std::slice::from_ref(&file), false)
            .is_err(),
        "half a file takes no place"
    );
    // Another run of the app.
    let store = Store::new(temp.places());
    assert_eq!(store.begin(&file, blocks.clone()).unwrap().needs, [1, 3, 4]);
    assert_eq!(send(&store, "a.map", &map), 3);
    assert!(
        store.begin(&file, blocks).unwrap().needs.is_empty(),
        "whole, and not committed yet"
    );
    store.commit(Set::Play, &[file], false).unwrap();
}

#[test]
fn a_set_holds_only_what_it_should_and_the_players_own_is_left() {
    let temp = Temp::new("only");
    let store = Store::new(temp.places());
    let (one, two) = (bytes(1), bytes(2));
    let all = [
        want("x/one", &one).0,
        want("again", &one).0,
        want("two", &two).0,
    ];
    send(&store, "x/one", &one);
    send(&store, "two", &two);
    store.commit(Set::Seed, &all, true).unwrap();
    let names = |set| {
        store
            .files(set)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(Set::Seed),
        ["again", "two", "x/one"],
        "the same file in two places came once"
    );
    store.commit(Set::Seed, &all[..1], true).unwrap();
    assert_eq!(names(Set::Seed), ["x/one"]);
    assert!(store.commit(Set::Saves, &[], true).is_err());
    assert!(store.commit(Set::Maps, &[], true).is_err());
}

#[test]
fn a_file_that_changed_there_is_not_taken_for_the_one_that_was_sent() {
    let temp = Temp::new("touched");
    let store = Store::new(temp.places());
    let map = bytes(1);
    let (file, _) = want("m/a.map", &map);
    send(&store, "m/a.map", &map);
    store
        .commit(Set::Maps, std::slice::from_ref(&file), false)
        .unwrap();
    let at = temp.0.join("data/maps/m/a.map");
    let mut other = map.clone();
    other[7] = 200;
    fs::write(&at, &other).unwrap();
    // A second later, as a clock with no finer steps has it.
    File::open(&at)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1))
        .unwrap();
    assert_eq!(store.files(Set::Maps).unwrap()[0].id, None);
    assert_eq!(store.lacks(Set::Maps, &[file]).unwrap(), ["m/a.map"]);
    assert_eq!(send(&store, "m/a.map", &map), 1);
    store.remove(Set::Maps, &["m".into()]).unwrap();
    assert!(store.files(Set::Maps).unwrap().is_empty());
}

#[test]
fn nothing_leaves_its_folder() {
    let temp = Temp::new("within");
    let store = Store::new(temp.places());
    for bad in ["", "../a", "/etc/a", "a/../../b", "a\\b", "."] {
        assert!(within(&temp.0, bad).is_err(), "{bad}");
        assert!(store.open(Set::Saves, bad).is_err(), "{bad}");
        assert!(store.remove(Set::Saves, &[bad.into()]).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", temp.0.join("out")).unwrap();
        assert!(within(&temp.0, "out/hosts").is_err(), "through a link");
    }
    assert!(
        store.files(Set::Module).is_err(),
        "Apple's devices have no module apart"
    );
}
