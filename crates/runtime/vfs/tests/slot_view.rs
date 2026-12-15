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
