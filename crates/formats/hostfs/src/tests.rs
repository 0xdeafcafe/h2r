use crate::portable as fs;
use crate::{Fs, MemFs, OpenFlags, move_new, scoped};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

fn on_memory(f: impl FnOnce()) {
    scoped(Arc::new(MemFs::new()), f);
}

#[test]
fn a_written_file_reads_back_and_seeks() {
    on_memory(|| {
        fs::create_dir_all("/data/maps").unwrap();
        fs::write("/data/maps/a.map", b"hello world").unwrap();
        assert_eq!(fs::read("/data/maps/a.map").unwrap(), b"hello world");
        assert_eq!(
            fs::read_to_string("data/maps/../maps/a.map").unwrap(),
            "hello world"
        );
        let mut f = fs::File::open("/data/maps/a.map").unwrap();
        f.seek(SeekFrom::Start(6)).unwrap();
        let mut rest = String::new();
        f.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "world");
        assert_eq!(f.metadata().unwrap().len(), 11);
        assert!(f.write_all(b"x").is_err(), "opened to read only");
    });
}

#[test]
fn writing_past_the_end_zero_fills_and_append_goes_last() {
    on_memory(|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .open("/f")
            .unwrap();
        f.seek(SeekFrom::Start(3)).unwrap();
        f.write_all(b"ab").unwrap();
        assert_eq!(fs::read("/f").unwrap(), [0, 0, 0, b'a', b'b']);
        let mut a = fs::OpenOptions::new().append(true).open("/f").unwrap();
        a.write_all(b"c").unwrap();
        assert_eq!(fs::read("/f").unwrap().last(), Some(&b'c'));
        f.set_len(1).unwrap();
        assert_eq!(fs::metadata("/f").unwrap().len(), 1);
    });
}

#[test]
fn create_truncates_and_create_new_refuses_an_existing_file() {
    on_memory(|| {
        fs::write("/f", b"long contents").unwrap();
        fs::write("/f", b"x").unwrap();
        assert_eq!(fs::read("/f").unwrap(), b"x");
        let e = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open("/f")
            .unwrap_err();
        assert_eq!(e.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            fs::File::open("/missing").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            fs::write("/no/such/dir/f", b"x").unwrap_err().kind(),
            ErrorKind::NotFound
        );
    });
}

#[test]
fn directories_list_rename_and_remove() {
    on_memory(|| {
        fs::create_dir_all("/d/e/f").unwrap();
        fs::create_dir_all("/d/e/f").unwrap();
        fs::write("/d/e/one", b"1").unwrap();
        fs::write("/d/two", b"22").unwrap();
        let mut names: Vec<String> = fs::read_dir("/d")
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["e", "two"]);
        let e = fs::read_dir("/d")
            .unwrap()
            .map(Result::unwrap)
            .find(|e| e.file_name() == "two")
            .unwrap();
        assert_eq!(e.path(), Path::new("/d/two"));
        assert_eq!(e.metadata().unwrap().len(), 2);
        assert!(
            fs::read_dir("/d")
                .unwrap()
                .map(Result::unwrap)
                .any(|e| e.file_type().unwrap().is_dir())
        );

        fs::rename("/d/two", "/d/e/three").unwrap();
        assert!(!fs::exists("/d/two").unwrap() && fs::exists("/d/e/three").unwrap());
        assert_eq!(
            fs::remove_dir("/d/e").unwrap_err().kind(),
            ErrorKind::DirectoryNotEmpty
        );
        assert_eq!(
            fs::rename("/d", "/d/e/in").unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(fs::copy("/d/e/three", "/copy").unwrap(), 2);
        fs::remove_dir_all("/d").unwrap();
        assert!(!fs::exists("/d").unwrap());
        assert_eq!(fs::read("/copy").unwrap(), b"22");
    });
}

#[test]
fn a_file_is_in_the_way_of_a_directory() {
    on_memory(|| {
        fs::write("/f", b"x").unwrap();
        assert!(fs::create_dir_all("/f/sub").is_err());
        assert!(fs::File::open("/").is_err(), "the root is a directory");
        assert!(fs::metadata("/").unwrap().is_dir());
    });
}

#[test]
fn a_clone_shares_the_bytes_with_its_own_cursor() {
    on_memory(|| {
        let mut f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open("/f")
            .unwrap();
        f.write_all(b"abcdef").unwrap();
        let mut g = f.try_clone().unwrap();
        g.seek(SeekFrom::Start(2)).unwrap();
        let mut b = [0u8; 2];
        g.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"cd");
        assert_eq!(f.stream_position().unwrap(), 6);
    });
}

#[test]
fn the_path_helpers_and_canonicalize_see_the_memory_system() {
    on_memory(|| {
        fs::create_dir_all("a/b").unwrap();
        fs::write("a/b/c", b"").unwrap();
        assert_eq!(
            fs::canonicalize("a/./b/../b/c").unwrap(),
            Path::new("/a/b/c")
        );
        assert!(fs::is_dir(Path::new("/a/b")) && fs::is_file(Path::new("/a/b/c")));
        assert!(!fs::is_file(Path::new("/a/b")) && !fs::is_dir(Path::new("/nope")));
        assert!(fs::canonicalize("/nope").is_err());
    });
}

#[test]
fn memfs_counts_its_bytes_through_the_trait() {
    let m = MemFs::new();
    let flags = OpenFlags {
        write: true,
        create: true,
        ..Default::default()
    };
    m.open(Path::new("a"), flags)
        .unwrap()
        .write(&[0u8; 10])
        .unwrap();
    m.create_dir(Path::new("d")).unwrap();
    m.open(Path::new("d/b"), flags)
        .unwrap()
        .write(&[0u8; 5])
        .unwrap();
    assert_eq!(m.bytes(), 15);
}

#[test]
fn memfs_counts_what_changes_and_not_what_is_read() {
    let fs_ = Arc::new(MemFs::new());
    let mut was = fs_.changes();
    let mut moved = |what: &str, moves: bool, f: &dyn Fn()| {
        scoped(fs_.clone(), f);
        assert_eq!(fs_.changes() > was, moves, "{what}");
        was = fs_.changes();
    };
    moved("a folder", true, &|| fs::create_dir_all("/data").unwrap());
    moved("a file", true, &|| fs::write("/data/a", b"one").unwrap());
    moved("a read", false, &|| assert_eq!(fs::read("/data/a").unwrap(), b"one"));
    moved("a list", false, &|| assert_eq!(fs::read_dir("/data").unwrap().count(), 1));
    moved("a new name", true, &|| fs::rename("/data/a", "/data/b").unwrap());
    moved("a file gone", true, &|| fs::remove_file("/data/b").unwrap());
}

#[test]
fn the_host_facade_is_std_fs() {
    // Natively the facade is std's own: a real temp file through it.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::PathExt;
        let dir = std::env::temp_dir().join(format!("hostfs-test-{}", std::process::id()));
        crate::create_dir_all(&dir).unwrap();
        crate::write(dir.join("f"), b"x").unwrap();
        assert!(dir.join("f").fs_is_file() && dir.fs_is_dir() && dir.fs_exists());
        assert_eq!(dir.fs_canonicalize().unwrap(), dir.canonicalize().unwrap());
        crate::remove_dir_all(&dir).unwrap();
        assert!(!dir.fs_exists());
    }
}

fn overlay() -> crate::Overlay {
    let base = Arc::new(MemFs::new());
    scoped(base.clone(), || {
        fs::create_dir_all("/data/tags").unwrap();
        fs::write("/data/tags/a", b"a").unwrap();
    });
    let mut o = crate::Overlay::new(base);
    o.add(Path::new("/src/pc/one.map"), Arc::new(b"one".to_vec()))
        .unwrap();
    o.add(Path::new("src/pc/two.map"), Arc::new(b"second".to_vec()))
        .unwrap();
    o
}

#[test]
fn overlay_files_list_read_and_seek_beside_the_base() {
    scoped(Arc::new(overlay()), || {
        let names = |d: &str| -> Vec<String> {
            fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        assert_eq!(names("/"), ["data", "src"]);
        assert_eq!(names("/src/pc"), ["one.map", "two.map"]);
        assert!(fs::is_dir(Path::new("/src")) && fs::is_file(Path::new("/src/pc/one.map")));
        assert_eq!(fs::read("/src/pc/two.map").unwrap(), b"second");
        assert_eq!(fs::metadata("/src/pc/two.map").unwrap().len(), 6);
        let mut f = fs::File::open("/src/pc/two.map").unwrap();
        f.seek(SeekFrom::End(-4)).unwrap();
        let mut rest = String::new();
        f.try_clone().unwrap().read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "cond");
        assert_eq!(fs::read("/data/tags/a").unwrap(), b"a");
        assert_eq!(
            fs::read("/src/pc/three.map").unwrap_err().kind(),
            ErrorKind::NotFound
        );
    });
}

#[test]
fn overlay_refuses_writes_at_and_under_its_paths_only() {
    scoped(Arc::new(overlay()), || {
        let denied = |r: std::io::Result<()>| {
            assert_eq!(r.unwrap_err().kind(), ErrorKind::PermissionDenied)
        };
        denied(fs::write("/src/pc/one.map", b"x"));
        denied(fs::write("/src/pc/new.map", b"x"));
        denied(fs::write("/src/new", b"x"));
        denied(fs::create_dir("/src/pc/d"));
        denied(fs::remove_file("/src/pc/one.map"));
        denied(fs::remove_dir_all("/src"));
        denied(fs::rename("/data/tags/a", "/src/a"));
        let mut f = fs::File::open("/src/pc/one.map").unwrap();
        assert!(f.write_all(b"x").is_err() && f.set_len(0).is_err());
        fs::write("/data/tags/b", b"b").unwrap();
        fs::write("/other", b"o").unwrap();
        assert_eq!(fs::read("/data/tags/b").unwrap(), b"b");
    });
}

#[test]
fn overlay_refuses_a_file_where_it_has_a_folder() {
    let mut o = overlay();
    assert!(o.add(Path::new("/src/pc"), Arc::new(Vec::new())).is_err());
    assert!(o.add(Path::new("/src/pc/one.map/x"), Arc::new(Vec::new())).is_err());
    assert!(o.add(Path::new("/"), Arc::new(Vec::new())).is_err());
    // The same path again replaces the file.
    o.add(Path::new("/src/pc/one.map"), Arc::new(b"1".to_vec()))
        .unwrap();
    scoped(Arc::new(o), || assert_eq!(fs::read("/src/pc/one.map").unwrap(), b"1"));
}

#[test]
fn a_move_to_a_new_name_replaces_nothing() {
    on_memory(|| {
        fs::write("/a", b"one").unwrap();
        fs::write("/b", b"two").unwrap();
        let taken = move_new(Path::new("/a"), Path::new("/b")).unwrap_err();
        assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read("/b").unwrap(), b"two");
        move_new(Path::new("/a"), Path::new("/c")).unwrap();
        assert_eq!(fs::read("/c").unwrap(), b"one");
        assert!(!fs::exists("/a").unwrap());
    });
}
