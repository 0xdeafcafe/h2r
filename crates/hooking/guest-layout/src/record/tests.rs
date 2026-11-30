//! `record!` in both storages (docs/rewrites/sim-world/sim-world-design.md, "`record!`").

use sim_world::{Reader, Record, Writer};

use crate::{Datum, RecordImage};

crate::record! {
    /// A record with untyped bytes, in `bytes` storage.
    pub struct ByteThing: 0x20, storage = bytes {
        flags @ 0x02: u16,
        handle @ 0x04: Datum,
        position @ 0x08: [f32; 3],
        team @ 0x14: i8,
    }
}

crate::record! {
    /// A record with every byte named, in `bytes` storage.
    pub struct ByteFull: 0x10, storage = bytes {
        flags @ 0x00: u16,
        pad @ 0x02: [u8; 2],
        handle @ 0x04: Datum,
        position @ 0x08: [f32; 2],
    }
}

crate::record! {
    /// [`ByteFull`], flipped to `fields` storage by changing one word.
    pub struct FieldFull: 0x10, storage = fields {
        flags @ 0x00: u16,
        pad @ 0x02: [u8; 2],
        handle @ 0x04: Datum,
        position @ 0x08: [f32; 2],
    }
}

crate::record! {
    /// A datum array's element: the pool owns the first two bytes.
    pub struct Salted: 0x10, storage = bytes, salt_bytes = 2 {
        flags @ 0x02: u8,
        owner @ 0x04: u32,
    }
}

/// A fixed spread of bytes, so no two offsets agree.
fn image(n: usize, seed: u8) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(37).wrapping_add(seed))
        .collect()
}

fn saved<R: Record>(r: &R) -> Vec<u8> {
    let mut w = Writer::new();
    r.write(&mut w);
    w.finish()
}

#[test]
fn a_record_round_trips_any_bytes_in_bytes_storage() {
    for seed in [0u8, 1, 0x5a, 0xff] {
        let img = image(0x20, seed);
        let r = ByteThing::from_retail(&img);
        assert_eq!(r.to_retail(), img, "the untyped bytes ride along");
        assert_eq!(r.bytes[..], img[..]);
        let bytes = saved(&r);
        assert_eq!(bytes, img, "the save is the bytes");
        assert_eq!(ByteThing::read(&mut Reader::new(&bytes)).unwrap(), r);
    }
    // A setter writes the field's bytes and nothing else.
    let mut r = ByteThing::default();
    r.set_handle(Datum(0x8001_0002));
    r.set_position([1.0, -2.0, 0.5]);
    r.set_team(-3);
    assert_eq!(r.handle(), Datum(0x8001_0002));
    assert_eq!(r.position(), [1.0, -2.0, 0.5]);
    assert_eq!(r.team(), -3);
    assert_eq!(r.bytes[0x04..0x08], 0x8001_0002u32.to_le_bytes());
    assert_eq!(r.bytes[0x15..], [0u8; 0xb]);
}

#[test]
fn the_salt_prefix_is_the_pools() {
    let img = image(0x10, 9);
    let r = Salted::from_retail(&img);
    assert_eq!(r.bytes[..2], [0, 0], "the salt word is not held");
    assert_eq!(r.bytes[2..], img[2..]);
    assert_eq!(saved(&r), img[2..], "and not saved");
    assert_eq!(Salted::UNTYPED, 0x10 - 2 - 1 - 4);
    assert_eq!(Salted::SALT_BYTES, 2);
}

#[test]
fn both_storages_give_equal_getters() {
    for seed in [0u8, 3, 0x80, 0xfe] {
        let img = image(0x10, seed);
        let (mut b, mut f) = (ByteFull::from_retail(&img), FieldFull::from_retail(&img));
        assert_eq!(b.flags(), f.flags());
        assert_eq!(b.pad(), f.pad());
        assert_eq!(b.handle(), f.handle());
        assert_eq!(
            b.position().map(f32::to_bits),
            f.position().map(f32::to_bits)
        );
        assert_eq!(
            f.to_retail(),
            img,
            "every byte is named, so nothing is lost"
        );
        // Setters agree too.
        b.set_flags(0xbeef);
        f.set_flags(0xbeef);
        b.set_handle(Datum::NONE);
        f.set_handle(Datum::NONE);
        assert_eq!(b.to_retail(), f.to_retail());
        assert_eq!(b.flags(), f.flags());
        assert_eq!(b.handle(), f.handle());
    }
    assert_eq!(ByteFull::FIELDS, FieldFull::FIELDS);
    assert_eq!((ByteFull::UNTYPED, FieldFull::UNTYPED), (0, 0));
    assert_eq!(FieldFull::FLAGS.offset, 0);
}

#[test]
fn fields_storage_saves_its_fields_and_reads_them_back() {
    let f = FieldFull::from_retail(&image(0x10, 7));
    let bytes = saved(&f);
    assert_eq!(
        bytes,
        f.to_retail(),
        "declared in offset order, so the save is the image"
    );
    // Compared as images: a float field's bits may be a NaN.
    assert_eq!(
        FieldFull::read(&mut Reader::new(&bytes))
            .unwrap()
            .to_retail(),
        f.to_retail()
    );
    assert!(FieldFull::read(&mut Reader::new(&bytes[..9])).is_err());
}

#[test]
fn untyped_counts_the_bytes_no_field_names() {
    assert_eq!(ByteThing::UNTYPED, 0x20 - 2 - 4 - 12 - 1);
    assert_eq!(<ByteThing as RecordImage>::NAME, "ByteThing");
    assert_eq!(ByteThing::FIELDS.len(), 4);
}
