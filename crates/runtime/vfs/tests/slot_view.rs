//! A cache slot file served as a view of its source (`Vfs::bind_slot_view`,
//! docs/runtime/cache-slots.md, "Slot views").

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use vfs::*;

const SOURCE: &str = r"\Device\Harddisk0\Partition2\src.map";
const SLOT: &str = r"\Device\Harddisk0\Partition3\cache000.map";
const CACHE: &str = r"\Device\Harddisk0\Partition3";
const CAPACITY: u64 = 0x10000;
const SOURCE_LEN: usize = 0x3000;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let path = base.join(format!("h2-slot-view-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open(vfs: &mut Vfs, name: &str, disposition: CreateDisposition) -> Handle {
    vfs.open(name, OpenOptions { access: Access::ALL, disposition, ..Default::default() }).unwrap().handle
}

fn source_bytes() -> Vec<u8> {
    (0..SOURCE_LEN as u32).map(|i| (i * 31 + 7) as u8).collect()
}

/// Storage with the source map written on Partition2 and an empty slot
/// file on Partition3, the slot bound to the source; the slot's handle and
/// its host file.
fn bound() -> (TempDir, Vfs, Handle, PathBuf) {
    let temp = TempDir::new();
    let mut vfs = Vfs::with_storage(Config::new(&temp.0, 0x4D530064)).unwrap();
    let source = open(&mut vfs, SOURCE, CreateDisposition::Create);
    assert_eq!(vfs.write(source, Offset::Absolute(0), &source_bytes()), Ok(SOURCE_LEN));
    vfs.close(source).unwrap();
    let slot = open(&mut vfs, SLOT, CreateDisposition::Create);
    let host = vfs.host_file(SLOT).expect("the slot is a host file").path;
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    vfs.bind_slot_view(slot, source, CAPACITY).unwrap();
    vfs.close(source).unwrap();
    (temp, vfs, slot, host)
}

fn read(vfs: &mut Vfs, slot: Handle, at: u64, len: usize) -> Vec<u8> {
    let mut buf = vec![0xCC; len];
    let n = vfs.read(slot, Offset::Absolute(at), &mut buf).unwrap();
    buf.truncate(n);
    buf
}

#[test]
fn the_header_round_trips_through_the_overlay() {
    let (_temp, mut vfs, slot, host) = bound();
    // Bound with a zeroed header, the source's bytes past it.
    let source = source_bytes();
    let edge = read(&mut vfs, slot, 0x7f0, 0x20);
    assert_eq!(&edge[..0x10], &[0; 0x10]);
    assert_eq!(&edge[0x10..], &source[0x800..0x810]);
    // The map's header written last, as the copy does.
    let header: Vec<u8> = (0..SLOT_HEADER_LEN as u32).map(|i| (i ^ 0x5a) as u8).collect();
    assert_eq!(vfs.write(slot, Offset::Absolute(0), &header), Ok(SLOT_HEADER_LEN));
    assert_eq!(read(&mut vfs, slot, 0, SLOT_HEADER_LEN), header);
    // A handle opened later sees it too: the binding is the path's.
    let again = open(&mut vfs, SLOT, CreateDisposition::Open);
    assert_eq!(read(&mut vfs, again, 0x10, 0x10), header[0x10..0x20]);
    vfs.close(again).unwrap();
    // The slot's host file is never written.
    assert_eq!(fs::metadata(&host).unwrap().len(), 0);
    let view = vfs.unbind_slot_view(slot).expect("bound");
    assert_eq!(&view.header()[..], &header[..]);
    assert_eq!(vfs.query_information(slot).unwrap().metadata.end_of_file, 0);
}

#[test]
fn the_slot_is_as_long_as_its_capacity() {
    let (_temp, mut vfs, slot, _host) = bound();
    assert_eq!(vfs.query_information(slot).unwrap().metadata.end_of_file, CAPACITY);
    assert_eq!(vfs.query_path(SLOT).unwrap().end_of_file, CAPACITY);
    let listed = vfs.list_directory(CACHE).unwrap();
    let entry = listed.iter().find(|e| e.name.eq_ignore_ascii_case("cache000.map")).unwrap();
    assert_eq!(entry.metadata.end_of_file, CAPACITY);
    // The guest's own listing (the boot's slot pass sizes slots by it).
    let dir = vfs
        .open(CACHE, OpenOptions { directory: Some(true), ..Default::default() })
        .unwrap()
        .handle;
    let entry = vfs.query_directory(dir, Some("cache000.map"), false).unwrap();
    assert_eq!(entry.metadata.end_of_file, CAPACITY);
    vfs.close(dir).unwrap();
    // Zeros past the source, then the end.
    assert_eq!(read(&mut vfs, slot, CAPACITY - 0x10, 0x20), vec![0; 0x10]);
    let mut buf = [0u8; 4];
    assert_eq!(vfs.read(slot, Offset::Absolute(CAPACITY), &mut buf), Err(Error::EndOfFile));
    // Its length stays the capacity.
    assert_eq!(vfs.set_end_of_file(slot, CAPACITY), Ok(()));
    assert_eq!(vfs.set_end_of_file(slot, 0x100), Err(Error::MediaWriteProtected));
    assert!(matches!(vfs.slot_view(slot).unwrap().refused(), Some(SlotViewError::Resize { .. })));
}

#[test]
fn a_write_that_matches_the_source_is_accepted_and_discarded() {
    let (_temp, mut vfs, slot, host) = bound();
    let source = source_bytes();
    let payload = &source[SLOT_HEADER_LEN..];
    assert_eq!(vfs.write(slot, Offset::Absolute(SLOT_HEADER_LEN as u64), payload), Ok(payload.len()));
    // Past the source's end the view serves zeros, and zeros match.
    assert_eq!(vfs.write(slot, Offset::Absolute(SOURCE_LEN as u64), &[0; 0x100]), Ok(0x100));
    let view = vfs.slot_view(slot).unwrap();
    assert_eq!(view.discarded_bytes(), payload.len() as u64 + 0x100);
    assert!(view.refused().is_none());
    assert_eq!(fs::metadata(&host).unwrap().len(), 0);
}

#[test]
fn any_other_write_past_the_header_is_refused_and_named() {
    let (_temp, mut vfs, slot, _host) = bound();
    let source = source_bytes();
    let mut bad = source[0x1000..0x1010].to_vec();
    bad[4] ^= 0xff;
    assert_eq!(vfs.write(slot, Offset::Absolute(0x1000), &bad), Err(Error::MediaWriteProtected));
    let refused = vfs.slot_view(slot).unwrap().refused().cloned().expect("refused");
    assert!(matches!(refused, SlotViewError::Differs { offset: 0x1000, at: 0x1004, .. }), "{refused}");
    let text = refused.to_string();
    assert!(text.contains(SLOT) && text.contains("0x1000") && text.contains("0x1004"), "{text}");
    // Nothing of it applied; past the capacity is refused as well.
    assert_eq!(read(&mut vfs, slot, 0x1000, 0x10), source[0x1000..0x1010]);
    assert_eq!(vfs.write(slot, Offset::Absolute(CAPACITY - 4), &[0; 8]), Err(Error::MediaWriteProtected));
    assert!(matches!(vfs.slot_view(slot).unwrap().refused(), Some(SlotViewError::PastCapacity { .. })));
}

#[test]
fn a_changed_source_is_reported_until_bound_again() {
    let (_temp, mut vfs, slot, _host) = bound();
    assert!(vfs.check_slot_views().is_empty());
    let host = vfs.host_file(SOURCE).expect("the source is a host file").path;
    let mut grown = source_bytes();
    grown.extend_from_slice(&[1; 0x100]);
    fs::write(&host, &grown).unwrap();
    let changed = vfs.check_slot_views();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(matches!(&changed[0], SlotViewError::SourceChanged { slot: s, .. } if s.as_str() == SLOT), "{}", changed[0]);
    assert!(vfs.slot_view(slot).unwrap().changed().is_some());
    // Still reported, until the caller binds the slot again.
    assert_eq!(vfs.check_slot_views().len(), 1);
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    vfs.bind_slot_view(slot, source, CAPACITY).unwrap();
    vfs.close(source).unwrap();
    assert!(vfs.check_slot_views().is_empty());
    assert_eq!(vfs.slot_view(slot).unwrap().source_len(), grown.len() as u64);
}

#[test]
fn an_overwrite_or_a_format_ends_the_binding() {
    let (_temp, mut vfs, slot, _host) = bound();
    vfs.close(slot).unwrap();
    let slot = open(&mut vfs, SLOT, CreateDisposition::OverwriteIf);
    assert!(vfs.slot_view(slot).is_none());
    assert_eq!(vfs.query_information(slot).unwrap().metadata.end_of_file, 0);
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    vfs.bind_slot_view(slot, source, CAPACITY).unwrap();
    vfs.close(source).unwrap();
    vfs.close(slot).unwrap();
    vfs.format_device(CACHE).unwrap();
    assert!(vfs.check_slot_views().is_empty());
    let slot = open(&mut vfs, SLOT, CreateDisposition::OpenIf);
    assert!(vfs.slot_view(slot).is_none());
    vfs.close(slot).unwrap();
}

#[test]
fn a_source_longer_than_the_capacity_is_not_bound() {
    let (_temp, mut vfs, slot, _host) = bound();
    vfs.unbind_slot_view(slot);
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    assert_eq!(vfs.bind_slot_view(slot, source, SOURCE_LEN as u64 - 1), Err(Error::FileTooLarge));
    assert!(vfs.slot_view(slot).is_none());
    vfs.close(source).unwrap();
}

const RAISED: &str = r"\Device\Harddisk0\Partition3\cache004.map";
const HELD: u64 = 0x4000;

/// Storage with `cache004.map` raised past its host file
/// (`Config::raised_slots`), the source map on Partition2 longer than the
/// slot file holds, and the slot file open (empty); its handle and host file.
fn raised() -> (TempDir, Vfs, Handle, PathBuf) {
    let temp = TempDir::new();
    let mut config = Config::new(&temp.0, 0x4D530064);
    config.raised_slots = vec![RaisedSlot { file: "CACHE004.MAP".into(), held: HELD, capacity: CAPACITY }];
    let mut vfs = Vfs::with_storage(config).unwrap();
    let source = open(&mut vfs, SOURCE, CreateDisposition::Create);
    let bytes = vec![0x5au8; 0x6000];
    assert_eq!(vfs.write(source, Offset::Absolute(0), &bytes), Ok(bytes.len()));
    vfs.close(source).unwrap();
    let slot = open(&mut vfs, RAISED, CreateDisposition::Create);
    let host = vfs.host_file(RAISED).expect("the slot is a host file").path;
    (temp, vfs, slot, host)
}

/// The row's capacity past what the host file holds is answered with no
/// host bytes: the boot's slot pass sizes the slot to the capacity, the
/// host file takes `HELD`; bound to a source longer than `HELD`, the slot
/// reads as the source at the capacity and its host file stays at `HELD`.
#[test]
fn a_raised_slot_answers_its_capacity_with_no_host_bytes_behind_it() {
    let (_temp, mut vfs, slot, host) = raised();
    let len = |vfs: &mut Vfs| vfs.query_information(slot).unwrap().metadata.end_of_file;
    // Empty: its own length, which the boot's pass sees as the wrong size.
    assert_eq!(len(&mut vfs), 0);
    // Sized to the capacity, as `0x213970` does: the host file holds HELD.
    assert_eq!(vfs.set_end_of_file(slot, CAPACITY), Ok(()));
    assert_eq!(fs::metadata(&host).unwrap().len(), HELD);
    assert_eq!(len(&mut vfs), CAPACITY);
    assert_eq!(vfs.query_path(RAISED).unwrap().end_of_file, CAPACITY);
    let listed = vfs.list_directory(CACHE).unwrap();
    let entry = listed.iter().find(|e| e.name.eq_ignore_ascii_case("cache004.map")).unwrap();
    assert_eq!(entry.metadata.end_of_file, CAPACITY);
    // Zeros past the host file, up to the capacity, then the end.
    assert_eq!(read(&mut vfs, slot, HELD - 0x10, 0x20), vec![0; 0x20]);
    assert_eq!(read(&mut vfs, slot, CAPACITY - 0x10, 0x20), vec![0; 0x10]);
    let mut buf = [0u8; 4];
    assert_eq!(vfs.read(slot, Offset::Absolute(CAPACITY), &mut buf), Err(Error::EndOfFile));
    // Sized again: left as it is.
    assert_eq!(vfs.set_end_of_file(slot, CAPACITY), Ok(()));
    assert_eq!(fs::metadata(&host).unwrap().len(), HELD);

    // Bound to a source longer than the host file holds, at the capacity.
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    vfs.bind_slot_view(slot, source, CAPACITY).unwrap();
    vfs.close(source).unwrap();
    assert_eq!(len(&mut vfs), CAPACITY);
    assert_eq!(read(&mut vfs, slot, 0x5ff0, 0x20), [vec![0x5a; 0x10], vec![0; 0x10]].concat());
    let payload = vec![0x5au8; 0x6000 - SLOT_HEADER_LEN];
    assert_eq!(vfs.write(slot, Offset::Absolute(SLOT_HEADER_LEN as u64), &payload), Ok(payload.len()));
    assert_eq!(vfs.set_end_of_file(slot, CAPACITY), Ok(()));
    assert_eq!(fs::metadata(&host).unwrap().len(), HELD, "no host bytes for the payload");
    // Unbound, the host file again, still answered at the capacity.
    assert!(vfs.unbind_slot_view(slot).is_some());
    assert_eq!(len(&mut vfs), CAPACITY);
    // Any other length is the host file's own.
    assert_eq!(vfs.set_end_of_file(slot, 0x100), Ok(()));
    assert_eq!(fs::metadata(&host).unwrap().len(), 0x100);
    assert_eq!(len(&mut vfs), 0x100);
    vfs.close(slot).unwrap();
    // A slot file not raised keeps its own length.
    let other = open(&mut vfs, r"\Device\Harddisk0\Partition3\cache003.map", CreateDisposition::Create);
    assert_eq!(vfs.set_end_of_file(other, HELD), Ok(()));
    assert_eq!(vfs.query_information(other).unwrap().metadata.end_of_file, HELD);
    vfs.close(other).unwrap();
}

/// Storage that keeps N: and may bind `cache000.map` and `cache001.map`
/// back at `CAPACITY` (`Config::keep_cache_slots`, `bindable_slots`).
fn kept(temp: &TempDir) -> Vfs {
    let mut config = Config::new(&temp.0, 0x4D530064);
    config.keep_cache_slots = true;
    config.bindable_slots = vec![("cache000.map".into(), CAPACITY), ("CACHE001.MAP".into(), CAPACITY)];
    Vfs::with_storage(config).unwrap()
}

/// The header the game writes at publish, into the view's overlay.
fn published() -> Vec<u8> {
    (0..SLOT_HEADER_LEN as u32).map(|i| (i * 7 + 3) as u8).collect()
}

/// In a kept storage: the source on Partition2, `slot` bound to it with the
/// published header written; every handle closed.
fn bind_published(vfs: &mut Vfs, slot: &str) {
    let source = open(vfs, SOURCE, CreateDisposition::OpenIf);
    if vfs.query_information(source).unwrap().metadata.end_of_file == 0 {
        assert_eq!(vfs.write(source, Offset::Absolute(0), &source_bytes()), Ok(SOURCE_LEN));
        vfs.flush(source).unwrap();
    }
    let h = open(vfs, slot, CreateDisposition::OpenIf);
    vfs.bind_slot_view(h, source, CAPACITY).unwrap();
    assert_eq!(vfs.write(h, Offset::Absolute(0), &published()), Ok(SLOT_HEADER_LEN));
    vfs.close(h).unwrap();
    vfs.close(source).unwrap();
}

/// A new process finds the binding's record: the slot comes back bound as
/// it is opened, its published header and the source's bytes served, and
/// nothing was copied into its host file.
#[test]
fn a_bound_slot_comes_back_bound_after_a_relaunch() {
    let temp = TempDir::new();
    let host = {
        let mut vfs = kept(&temp);
        bind_published(&mut vfs, SLOT);
        assert!(vfs.host_file(SLOT).is_none(), "bound: no host file served");
        temp.0.join("disk").join("Partition3").join("cache000.map")
    };
    let mut vfs = kept(&temp);
    let slot = open(&mut vfs, SLOT, CreateDisposition::OpenIf);
    assert!(vfs.slot_view(slot).is_some(), "bound again");
    assert_eq!(read(&mut vfs, slot, 0, SLOT_HEADER_LEN), published());
    assert_eq!(read(&mut vfs, slot, 0x800, 0x100), source_bytes()[0x800..0x900]);
    assert_eq!(vfs.query_information(slot).unwrap().metadata.end_of_file, CAPACITY);
    assert_eq!(fs::metadata(&host).unwrap().len(), 0, "nothing copied");
    vfs.close(slot).unwrap();
}

/// A source that changed since the binding drops its record: the slot is
/// its host file (an empty one, so the game copies it), and binds again.
#[test]
fn a_changed_source_drops_the_binding_and_the_slot_is_copied_again() {
    let temp = TempDir::new();
    {
        let mut vfs = kept(&temp);
        bind_published(&mut vfs, SLOT);
    }
    let source_host = temp.0.join("disk").join("Partition2").join("src.map");
    let mut grown = source_bytes();
    grown.extend_from_slice(&[9; 0x100]);
    fs::write(&source_host, &grown).unwrap();
    let mut vfs = kept(&temp);
    let slot = open(&mut vfs, SLOT, CreateDisposition::OpenIf);
    assert!(vfs.slot_view(slot).is_none(), "not bound to a changed source");
    let mut buf = [0u8; 4];
    assert_eq!(vfs.read(slot, Offset::Absolute(0), &mut buf), Err(Error::EndOfFile), "an empty slot");
    let record = temp.0.join("metadata").join(SLOT_VIEWS).join("partition3").join("cache000.map");
    assert!(!record.exists(), "the record is gone");
    // The game copies it: bound again to the source as it is now.
    let source = open(&mut vfs, SOURCE, CreateDisposition::Open);
    vfs.bind_slot_view(slot, source, CAPACITY).unwrap();
    assert_eq!(vfs.slot_view(slot).unwrap().source_len(), grown.len() as u64);
    assert!(record.exists(), "recorded again");
    vfs.close(source).unwrap();
    vfs.close(slot).unwrap();
}

/// N:'s format at boot keeps a bound slot's file (judged by its record and
/// source, not its empty host file), keeps the slot below it at its size
/// with its header zeroed, and the slot is bound again when opened.
#[test]
fn the_cache_format_keeps_a_bound_slot_and_it_binds_again() {
    let temp = TempDir::new();
    {
        let mut vfs = kept(&temp);
        let below = open(&mut vfs, SLOT, CreateDisposition::OpenIf);
        assert_eq!(vfs.write(below, Offset::Absolute(0), &[5; 0x1000]), Ok(0x1000));
        vfs.close(below).unwrap();
        bind_published(&mut vfs, r"\Device\Harddisk0\Partition3\cache001.map");
    }
    let mut vfs = kept(&temp);
    assert_eq!(vfs.format_cache_device(CACHE).unwrap(), ["cache001.map"]);
    let slot = open(&mut vfs, r"\Device\Harddisk0\Partition3\cache001.map", CreateDisposition::OpenIf);
    assert!(vfs.slot_view(slot).is_some(), "bound again after the format");
    assert_eq!(read(&mut vfs, slot, 0, SLOT_HEADER_LEN), published());
    vfs.close(slot).unwrap();
    let below = open(&mut vfs, SLOT, CreateDisposition::Open);
    let bytes = read(&mut vfs, below, 0, 0x1000);
    assert!(bytes[..SLOT_HEADER_LEN].iter().all(|&b| b == 0), "the slot below is kept empty");
    assert!(bytes[SLOT_HEADER_LEN..].iter().all(|&b| b == 5));
    vfs.close(below).unwrap();
    // Without map-copy.keep nothing comes back, and the record goes.
    drop(vfs);
    let mut vfs = Vfs::with_storage(Config::new(&temp.0, 0x4D530064)).unwrap();
    assert!(vfs.format_cache_device(CACHE).unwrap().is_empty());
    assert!(!temp.0.join("metadata").join(SLOT_VIEWS).join("partition3").join("cache001.map").exists());
}

/// A source's whole-payload checksum stored by one process is read by the
/// next: the first copy there needs no read of the source for it.
#[test]
fn a_slot_checksum_outlives_its_process() {
    let temp = TempDir::new();
    let key = "v2 some-identity 0x800 0x123456";
    {
        let vfs = kept(&temp);
        assert_eq!(vfs.slot_checksum(key), None);
        vfs.set_slot_checksum(key, Some(0xdead_beef_0123_4567));
    }
    let vfs = kept(&temp);
    assert_eq!(vfs.slot_checksum(key), Some(0xdead_beef_0123_4567));
    assert_eq!(vfs.slot_checksum("v2 some-identity 0x800 0x123457"), None, "another range");
    vfs.set_slot_checksum(key, None);
    assert_eq!(vfs.slot_checksum(key), None);
}

/// A snapshot carries the slot's binding and header: a load after the
/// binding ended, in this VFS or a new process's, serves the bound
/// payload, not the host file.
#[test]
fn a_snapshot_restore_serves_the_bound_payload() {
    let temp = TempDir::new();
    let mut vfs = kept(&temp);
    bind_published(&mut vfs, SLOT);
    let rw = OpenOptions {
        access: Access::READ | Access::WRITE,
        disposition: CreateDisposition::Open,
        ..Default::default()
    };
    let slot = vfs.open(SLOT, rw).unwrap().handle;
    let state = vfs.state().unwrap();
    assert_eq!(state.views.len(), 1);
    assert!(vfs.unbind_slot_view(slot).is_some());
    vfs.restore_state(&state).unwrap();
    assert!(vfs.slot_view(slot).is_some(), "bound as saved");
    assert_eq!(read(&mut vfs, slot, 0, SLOT_HEADER_LEN), published());
    assert_eq!(read(&mut vfs, slot, 0x1000, 0x10), source_bytes()[0x1000..0x1010]);
    drop(vfs);
    // A new process, with no record kept.
    let mut fresh = Vfs::with_storage(Config::new(&temp.0, 0x4D530064)).unwrap();
    fresh.restore_state(&state).unwrap();
    assert!(fresh.slot_view(slot).is_some());
    assert_eq!(read(&mut fresh, slot, 0x1000, 0x10), source_bytes()[0x1000..0x1010]);
}
