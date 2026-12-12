//! A start entry's request record read into the table's
//! [`Request`] (docs/engine/sim-sound/sound-instances.md, "Admission").
//!
//! The record and the four arguments are the ones `0x126000` reads: the
//! tag, a channel byte, the record, a promotion rule. Field by field the
//! reads are `0x126000`'s own, in its order. The
//! callback table at `+0x58` (flag bit 5) is classified into an
//! [`Owner`]: the unit, script line and announcer tables by their finish slot, the
//! start layer's two tables by address. A table that is none of them
//! refuses the request.

use guest_layout::memory::GuestMemory;
use sim_sound::instances::{Attach, Handle, Request, SourceParams, TagIndex};
use sim_sound::owners::{Own, Owner};
use sim_sound::starts::{STARTED_TABLE, SOUND_TABLE};

/// Finish slot (`+0x10`) of the unit dialogue table: `0x18c8c0`.
pub const UNIT_FINISH: u32 = 0x0018_c8c0;
/// Finish slot of the script line table: `0x18c910`.
pub const SCRIPT_LINE_FINISH: u32 = 0x0018_c910;
/// Finish slot of the announcer's table `0x444b7c`: `0x23f120`.
pub const ANNOUNCER_FINISH: u32 = 0x0023_f120;
const NONE: u32 = u32::MAX;

/// Why a record is not a request the table admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    /// A read faulted at this address.
    Unreadable(u32),
    /// The callback table's finish is not one of the known tables
    /// (`sound.refused_unknown_owner`).
    UnknownOwner { table: u32, finish: u32 },
}

/// The record's fields in the order and widths the admission reads them.
pub fn read(m: &dyn GuestMemory, args: [u32; 4]) -> Result<Request, RequestError> {
    let [tag, channel, record, rule] = args;
    let u32_at = |a: u32| m.u32(a).map_err(|_| RequestError::Unreadable(a));
    let u16_at = |a: u32| m.u16(a).map_err(|_| RequestError::Unreadable(a));
    let u8_at = |a: u32| m.u8(a).map_err(|_| RequestError::Unreadable(a));
    let flags = u32_at(record)?;
    let has = |bit: u32| flags & (1 << bit) != 0;
    let mut source = SourceParams::default();
    for (i, word) in source.0.iter_mut().enumerate() {
        *word = u32_at(record.wrapping_add(12 + 4 * i as u32))?;
    }
    let source = source.canonical();
    // Flag bit 3: `0x189fe0` copied a sound object (source `+0x48`) to
    // `+0x50`; clear, the sound has none (-1). A script line built by
    // `0x189cd0` with no object has bit 3 clear and the payload at
    // `+0x5c` uncopied (stack garbage), so the object never comes from
    // the payload.
    let object = if has(3) { u32_at(record.wrapping_add(OBJECT_AT))? } else { NONE };
    let owner = if has(5) { owner(m, u32_at(record.wrapping_add(0x58))?, record, object)? } else { Owner::None };
    // `0x189fe0` copies the caller's marker payload (source `+0x50`, `0x28`
    // bytes) to `+0x5c` and sets the size word `+0x8c`; with none the size
    // is 0 and `+0x5c` holds the frame's stale words, which no behaviour
    // can be kept for.
    let attach = if matches!(owner, Owner::Unit(_) | Owner::ScriptLine(Some(_)))
        && has(3)
        && u16_at(record.wrapping_add(PAYLOAD_SIZE_AT))? == PAYLOAD_SIZE
    {
        let at = record.wrapping_add(PAYLOAD_AT);
        let vec3 = |o: u32| -> Result<[u32; 3], RequestError> {
            Ok([u32_at(at.wrapping_add(o))?, u32_at(at.wrapping_add(o + 4))?, u32_at(at.wrapping_add(o + 8))?])
        };
        Some(Attach { node: u8_at(at)?, position: vec3(4)?, forward: vec3(0x10)? })
    } else {
        None
    };
    Ok(Request {
        tag: TagIndex(tag),
        channel: channel as u8,
        rule: rule as i32,
        word_04: u16_at(record.wrapping_add(4))?,
        flags_08: if has(1) { Some(u32_at(record.wrapping_add(8))?) } else { None },
        source,
        attach,
        owner,
        object: if object != NONE { Some(object) } else { None },
        track: None,
        follows: None,
        gain_base: if has(7) { Some(f32::from_bits(u32_at(record.wrapping_add(0x94))?)) } else { None },
        selection: if has(10) {
            Some((u16_at(record.wrapping_add(0x9c))?, u16_at(record.wrapping_add(0x9e))?))
        } else {
            None
        },
        extra_8e: if has(6) { Some(u16_at(record.wrapping_add(0x8e))?) } else { None },
        extra_90: if has(9) { Some(u8_at(record.wrapping_add(0x90))?) } else { None },
        extra_98: if has(8) { Some(u32_at(record.wrapping_add(0x98))?) } else { None },
        level: 0.0,
        detail: false,
    })
}

/// Payload `+0x28` (record `+0x84`): the start a start layer table names.
pub const START_AT: u32 = 0x84;
/// Payload `+0x2c` (record `+0x88`): the table a start's sound had before
/// `0x21dc60` took it over, 0 for none.
pub const OWN_TABLE_AT: u32 = 0x88;

/// Record `+0x5c`: the owner callback's payload, `0x28` bytes, its size word
/// at `+0x8c`.
pub const PAYLOAD_AT: u32 = 0x5c;
pub const PAYLOAD_SIZE_AT: u32 = 0x8c;
pub const PAYLOAD_SIZE: u16 = 0x28;

/// Record `+0x50`: the sound's object, valid under flag bit 3
/// (`0x189fe0` stores source `+0x48` there and sets bit 3 when it is not -1).
pub const OBJECT_AT: u32 = 0x50;

/// The owner a callback table names. The owner callbacks (`0x18c250`,
/// `0x18c3b0`) take the sound's object: -1 is a script line with no
/// speaker, alive and placed at the camera.
fn owner(m: &dyn GuestMemory, table: u32, record: u32, object: u32) -> Result<Owner, RequestError> {
    let u32_at = |a: u32| m.u32(a).map_err(|_| RequestError::Unreadable(a));
    match table {
        STARTED_TABLE => return Ok(Owner::Started(Handle::from_raw(u32_at(record.wrapping_add(START_AT))?))),
        SOUND_TABLE => {
            let start = Handle::from_raw(u32_at(record.wrapping_add(START_AT))?);
            let own = match u32_at(record.wrapping_add(OWN_TABLE_AT))? {
                0 => Own::None,
                inner => match owner(m, inner, record, object)? {
                    Owner::Unit(object) => Own::Unit(object),
                    Owner::ScriptLine(object) => Own::ScriptLine(object),
                    Owner::Announcer => Own::Announcer,
                    _ => return Err(RequestError::UnknownOwner { table: inner, finish: 0 }),
                },
            };
            return Ok(Owner::Start { start, own });
        }
        _ => {}
    }
    let finish = u32_at(table.wrapping_add(0x10))?;
    match finish {
        UNIT_FINISH => Ok(Owner::Unit(object)),
        SCRIPT_LINE_FINISH => Ok(Owner::ScriptLine((object != NONE).then_some(object))),
        ANNOUNCER_FINISH => Ok(Owner::Announcer),
        _ => Err(RequestError::UnknownOwner { table, finish }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const RECORD: u32 = 0x0060_0000;
    const TABLE: u32 = 0x0060_1000;

    fn guest(flags: u32, finish: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(RECORD, 0x2000);
        g.put_u32(RECORD, flags).put_u16(RECORD + 4, 0x1234).put_u32(RECORD + 8, 0xdead_beef);
        for i in 0..17 {
            g.put_u32(RECORD + 12 + 4 * i, 0x100 + i);
        }
        // The object at `+0x50` (flag bit 3); the payload at `+0x5c` is residue
        // the owner never reads (`0x12613f`: instance `+0x10` from `+0x50`).
        g.put_u32(RECORD + 0x58, TABLE).put_u32(RECORD + OBJECT_AT, 0xe001_0007).put_u32(RECORD + 0x5c, 0xbad0_0bad);
        g.put_u16(RECORD + 0x8e, 0x80).put_u8(RECORD + 0x90, 9).put_u32(RECORD + 0x94, 2.5f32.to_bits());
        g.put_u32(RECORD + 0x98, 77).put_u16(RECORD + 0x9c, 1).put_u16(RECORD + 0x9e, 2);
        g.put_u32(TABLE + 0x10, finish);
        g
    }

    #[test]
    fn a_request_record_reads_into_a_request() {
        let all = (1 << 1) | (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10);
        let g = guest(all, UNIT_FINISH);
        let r = read(&g, [0xe100_0004, 0x1203, RECORD, 2]).unwrap();
        assert_eq!((r.tag, r.channel, r.rule, r.word_04), (TagIndex(0xe100_0004), 3, 2, 0x1234));
        assert_eq!(r.flags_08, Some(0xdead_beef));
        assert_eq!(r.source.0[11], 0x10b);
        assert_eq!(r.source.0[15..], [0, 0], "words nothing reads are zero");
        // Flags 0x100 set no distance bit and no column: words 12 to 14 are residue.
        assert_eq!(r.source.0[12..15], [0, 0, 0]);
        assert_eq!(r.owner, Owner::Unit(0xe001_0007));
        assert_eq!(r.gain_base, Some(2.5));
        assert_eq!(r.selection, Some((1, 2)));
        assert_eq!((r.extra_8e, r.extra_90, r.extra_98), (Some(0x80), Some(9), Some(77)));
        // No flags: every optional field absent, no owner.
        let r = read(&guest(0, 0), [1, 0, RECORD, u32::MAX]).unwrap();
        assert_eq!((r.rule, r.owner, r.flags_08, r.selection, r.gain_base), (-1, Owner::None, None, None, None));
        // A script line with no object: flag bit 3 clear, whatever `+0x50` holds.
        let g = guest(1 << 5, SCRIPT_LINE_FINISH);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::ScriptLine(None));
        // A unit owner with bit 3 clear has no object either (-1).
        let g = guest(1 << 5, UNIT_FINISH);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Unit(NONE));
    }

    #[test]
    fn unused_source_words_do_not_reach_the_table() {
        // The same request over two frames' residue in words 12 to 16 reads the same.
        let (mut a, mut b) = (guest(0, 0), guest(0, 0));
        for (i, g) in [&mut a, &mut b].into_iter().enumerate() {
            for w in 12..17 {
                g.put_u32(RECORD + 12 + 4 * w, 0xaa00 + i as u32 * 0x87 + w);
            }
        }
        let (ra, rb) = (read(&a, [1, 0, RECORD, 0]).unwrap(), read(&b, [1, 0, RECORD, 0]).unwrap());
        assert_eq!(ra.source, rb.source);
        // Words a flag reads stay: distance bits 2 and 3, and a world column.
        let mut g = guest(0, 0);
        g.put_u32(RECORD + 12, (1 << 24) | (1 << 16) | 0b1100);
        for w in 12..15 {
            g.put_u32(RECORD + 12 + 4 * w, 0x40 + w);
        }
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().source.0[12..15], [0x4c, 0x4d, 0x4e]);
    }

    #[test]
    fn the_start_layer_tables_name_a_start() {
        // `0x44a1e0`: a sound a start's component admitted.
        let mut g = guest((1 << 5) | (1 << 3), 0);
        g.put_u32(RECORD + 0x58, STARTED_TABLE).put_u32(RECORD + START_AT, 0xef73_0002);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Started(Handle::from_raw(0xef73_0002)));
        // `0x44a1c0`: a start's own sound, keeping the unit table it had.
        g.put_u32(RECORD + 0x58, SOUND_TABLE).put_u32(RECORD + OWN_TABLE_AT, TABLE).put_u32(TABLE + 0x10, UNIT_FINISH);
        let start = Handle::from_raw(0xef73_0002);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Start { start, own: Own::Unit(0xe001_0007) });
        // No table of its own.
        g.put_u32(RECORD + OWN_TABLE_AT, 0);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Start { start, own: Own::None });
        // A start layer table inside another is not a request's owner.
        g.put_u32(RECORD + OWN_TABLE_AT, STARTED_TABLE);
        assert_eq!(read(&g, [1, 0, RECORD, 0]), Err(RequestError::UnknownOwner { table: STARTED_TABLE, finish: 0 }));
    }

    #[test]
    fn the_announcer_table_is_an_owner_with_no_object() {
        // `0x189710`: table `0x444b7c`, finish `0x23f120`, object -1.
        let g = guest(1 << 5, ANNOUNCER_FINISH);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Announcer);
        // A start's announcer line keeps the table it had.
        let mut g = guest((1 << 5) | (1 << 3), ANNOUNCER_FINISH);
        g.put_u32(RECORD + 0x58, SOUND_TABLE).put_u32(RECORD + START_AT, 0xef73_0002).put_u32(RECORD + OWN_TABLE_AT, TABLE);
        let start = Handle::from_raw(0xef73_0002);
        assert_eq!(read(&g, [1, 0, RECORD, 0]).unwrap().owner, Owner::Start { start, own: Own::Announcer });
    }

    #[test]
    fn an_unknown_callback_table_refuses_the_request() {
        let g = guest(1 << 5, 0x0012_3456);
        assert_eq!(
            read(&g, [1, 0, RECORD, 0]),
            Err(RequestError::UnknownOwner { table: TABLE, finish: 0x0012_3456 })
        );
        assert_eq!(read(&g, [1, 0, 0x10, 0]), Err(RequestError::Unreadable(0x10)));
    }
}
