//! Apply converted single-weapon recordings with Halo 2's unit control
//! function. Only the recording player's call (0x1fb630) can enter here.

use guest_layout::DatumHandle;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::datum::{DatumArray, bitmap_bytes, flags, layout};
use guest_layout::points::{RECORDINGS_ALLOCATE, UNIT_APPLY_CONTROL};
use guest_layout::view::objects;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};
use map::recording;

pub const GUEST_CALLS: &[u32] = &[
    UNIT_APPLY_CONTROL.base,
    UNIT_ACTION,
];

const PLAYBACK_RETURN: u32 = 0x001f_b635;

/// Recorded-animation playbacks that can run at once. Retail Halo 2 keeps
/// one (`0x1fb318`), so a second `recording_play` answers false while the
/// first plays (`0x1fb360` finds no free slot). Halo 1 flies several at
/// once: b30's two insertion Pelicans start theirs on the same tick, and
/// the second hovered where it was placed. Halo 2's own scripts never run
/// two, so the extra slots change nothing there.
pub const PLAYBACKS: i32 = 16;
/// The playback array's pointer, its name and its element size.
const PLAYBACK_POOL: u32 = 0x004f_5724;
const PLAYBACK_NAME: u32 = 0x0045_61d0;
const PLAYBACK_SIZE: i32 = 0xa0;
/// The game-state allocator; its vtable's first slot allocates `(bytes)`.
const ALLOCATOR: u32 = 0x0051_0c2c;

/// The bytes a contiguous array of `count` playbacks takes: the header,
/// the elements and the bitmap (`0xf0` for retail's one).
pub fn playback_bytes(count: i32) -> u32 {
    layout::HEADER_SIZE + (count * PLAYBACK_SIZE) as u32 + bitmap_bytes(count)
}

/// `0x1fb2f0` with [`PLAYBACKS`] slots: the allocation, `0x16b5f0`'s layout
/// and the contiguous flag, as the original does for one.
async fn allocate(cx: Cx) -> EntryResult {
    let (allocator, alloc) = cx.read(|m| {
        let allocator = m.u32(ALLOCATOR)?;
        Ok::<_, MemFault>((allocator, m.u32(m.u32(allocator)?)?))
    })?;
    let array = cx
        .call(GuestCall::new(alloc).ecx(allocator).args([playback_bytes(PLAYBACKS)]))
        .await?
        .eax;
    cx.write(|m| {
        if array != 0 {
            let a = DatumArray { addr: array };
            a.initialize_contiguous(m, PLAYBACK_NAME, PLAYBACKS, PLAYBACK_SIZE, 0, allocator)?;
            let f = m.u8(array.wrapping_add(layout::FLAGS))?;
            m.set_u8(array.wrapping_add(layout::FLAGS), f | flags::CONTIGUOUS)?;
        }
        m.set_u32(PLAYBACK_POOL, array)
    })?;
    Ok(Ret::new(array, 0))
}
const UNIT_ACTION: u32 = 0x000e_68c0;
const THROW_GRENADE: u32 = 1 << 26;
const CONTROL_SIZE: usize = 0x7c; // 31 words zeroed at 0xc6ef5

/// Prepare the control packet the native leaf consumes. Keep the playback datum's
/// decoded state separately, so releasing an override restores its latest
/// recorded mode and facing even if both changed while it was held.
fn native_control(
    m: &dyn GuestMemory,
    body: objects::Body,
    kind: u8,
    bytes: &mut [u8; CONTROL_SIZE],
) -> Result<u32, MemFault> {
    let flags = u32::from_le_bytes(bytes[0x10..0x14].try_into().unwrap());
    let mode = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    let mode = if flags & recording::FORCE_ALERT != 0 {
        recording::COMBAT
    } else {
        recording::expand_mode(mode)
    };
    bytes[..4].copy_from_slice(&mode.to_le_bytes());
    bytes[0x10..0x14].copy_from_slice(&(flags & !recording::HINTS).to_le_bytes());
    // H1 0x3b3d3 treats -1 as no slot request. H2 0xc6e2b writes
    // both requested slots on generation equality. Keep the other hand.
    let generation = m.u16(body.addr.wrapping_add(0x214))?;
    let generation = if bytes[8] == 0xff {
        !generation
    } else {
        generation
    };
    bytes[6..8].copy_from_slice(&generation.to_le_bytes());
    bytes[9] = m.u8(body.addr.wrapping_add(0x217))?;
    if kind == objects::BIPED && flags & recording::HOLD_FACING != 0 {
        // The biped compares control facing (+0x150) to object forward
        // (+0x70) at 0xe02de..0xe0494. Its aiming/looking stay independent.
        m.read(
            body.addr.wrapping_add(objects::Body::FORWARD),
            &mut bytes[0x28..0x34],
        )?;
    }
    Ok(flags)
}

async fn apply(cx: Cx) -> EntryResult {
    let regs = cx.entry();
    let Some((kind, body)) = cx.read(|m| objects::get(m, DatumHandle(regs.eax)))? else {
        return Ok(Ret::new(0, 0));
    };
    let mut native = [0; CONTROL_SIZE];
    let flags = cx.read(|m| {
        m.read(regs.ecx, &mut native)?;
        native_control(m, body, kind, &mut native)
    })?;
    // Pass a private copy on this guest call's stack. GuestCall pushes the
    // argument words immediately below ESP, then the return address. ECX
    // addresses the first word. The leaf ignores stack arguments and the
    // entry adapter restores ESP on return. The decoder's state stays intact.
    let packet = regs.esp.wrapping_sub(CONTROL_SIZE as u32);
    let words = native
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes);
    let applied = cx
        .call(
            GuestCall::new(UNIT_APPLY_CONTROL.base)
                .eax(regs.eax)
                .ecx(packet)
                .args(words),
        )
        .await?;
    if flags & THROW_GRENADE != 0 {
        // The player path at 0x14fe58 sends a zeroed type-22 action. The
        // recording bypasses that path. 0xe68c0 constructs the same action.
        cx.call(GuestCall::new(UNIT_ACTION).ecx(0x16).args([regs.eax]))
            .await?;
    }
    if flags & recording::EXIT_SEAT != 0 && cx.read(|m| body.parent(m))?.is_some() {
        // Normal seat exit request, as on the host at 0x14fb55.
        cx.call(GuestCall::new(UNIT_ACTION).ecx(0x1d).args([regs.eax]))
            .await?;
    }
    Ok(Ret::new(applied.eax, 0))
}

pub struct Playback;

impl Feature for Playback {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "h1-recordings",
            "Apply converted campaign recording controls",
        )
        .doc("docs/games/h1/campaign/campaign.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        b.raw().before(&RECORDINGS_ALLOCATE, "room for several recorded animations", |c| {
            c.answer_async(|cx| -> EntryFuture { Box::pin(allocate(cx)) })
        });
        b.raw()
            .before(&UNIT_APPLY_CONTROL, "apply a recorded unit control", |c| {
                {
                    let m = c.ctx.runtime().memory();
                    if m.u32(c.cpu.esp)? != PLAYBACK_RETURN
                        || m.u16(c.cpu.ecx.wrapping_add(6))? != recording::WEAPON_SET
                        || m.u8(c.cpu.ecx.wrapping_add(9))? != recording::SECOND_WEAPON
                    {
                        return Ok(Flow::Continue);
                    }
                }
                c.answer_async(|cx| -> EntryFuture { Box::pin(apply(cx)) })
            });
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{Regs, testing::run};
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;

    #[test]
    fn converted_packet_reaches_the_native_unit_and_action_readers() {
        const BODY: u32 = 0x5000;
        const CONTROL: u32 = 0x7000;
        const STACK: u32 = 0x9000;
        let forward = [0x55; 12];
        let mode = (recording::FLEE as i8 as i32) as u32;
        let native_flags = THROW_GRENADE | (1 << 16);
        for (held, kind) in [
            (true, objects::BIPED),
            (true, objects::VEHICLE),
            (false, objects::BIPED),
        ] {
            let mut source = [0xab; CONTROL_SIZE];
            source[..4].copy_from_slice(&mode.to_le_bytes());
            source[6..8].copy_from_slice(&recording::WEAPON_SET.to_le_bytes());
            source[8] = if held { 1 } else { 0xff };
            source[9] = recording::SECOND_WEAPON;
            let flags = if held {
                recording::HINTS | native_flags
            } else {
                0
            };
            source[0x10..0x14].copy_from_slice(&flags.to_le_bytes());
            let mut guest = FakeGuest::new();
            let headers = fake::datums::<objects::Header>(&mut guest, 0x3000, 1);
            let (unit, header) = fake::push(&mut guest, &headers);
            header.set_kind(&mut guest, kind).unwrap();
            header.set_body(&mut guest, BODY).unwrap();
            let seated = kind == objects::BIPED;
            guest
                .put_u32(guest_layout::points::OBJECTS.base, 0x3000)
                .put(CONTROL, &source)
                .put(BODY + 0x70, &forward)
                .put_u32(BODY + 0x14, if seated { 1 } else { u32::MAX })
                .put_u16(BODY + 0x214, 17)
                .put_u8(BODY + 0x217, 2);
            let regs = Regs {
                eax: unit.raw(),
                ecx: CONTROL,
                esp: STACK,
                ..Regs::default()
            };
            let played = run(&|cx| Box::pin(apply(cx)), guest, regs, |call, _| Regs {
                eax: call.target,
                ..Regs::default()
            });
            assert_eq!(played.result, Ok(Ret::new(UNIT_APPLY_CONTROL.base, 0)));
            let copy = &played.calls[0];
            assert_eq!(copy.target, UNIT_APPLY_CONTROL.base);
            assert_eq!(copy.eax, Some(unit.raw()));
            assert_eq!(copy.ecx, Some(STACK - CONTROL_SIZE as u32));
            let packet: Vec<u8> = copy.args.iter().flat_map(|w| w.to_le_bytes()).collect();
            let mut expected = source;
            let pose = if held {
                recording::COMBAT
            } else {
                recording::FLEE
            };
            expected[..4].copy_from_slice(&pose.to_le_bytes());
            let generation = if held { 17u16 } else { !17u16 };
            expected[6..8].copy_from_slice(&generation.to_le_bytes());
            expected[9] = 2;
            expected[0x10..0x14]
                .copy_from_slice(&(if held { native_flags } else { 0 }).to_le_bytes());
            if held && kind == objects::BIPED {
                expected[0x28..0x34].copy_from_slice(&forward);
            }
            assert_eq!(packet[..], expected[..]);
            let actions: Vec<_> = played.calls[1..]
                .iter()
                .map(|call| {
                    assert_eq!(call.target, UNIT_ACTION);
                    assert_eq!(call.args, [unit.raw()]);
                    call.ecx.unwrap()
                })
                .collect();
            let expected_actions: &[u32] = match (held, seated) {
                (true, true) => &[0x16, 0x1d],
                (true, false) => &[0x16],
                _ => &[],
            };
            assert_eq!(actions.as_slice(), expected_actions);
            let mut decoder_state = [0; CONTROL_SIZE];
            played.guest.read(CONTROL, &mut decoder_state).unwrap();
            assert_eq!(decoder_state, source);
        }
    }
}

#[cfg(test)]
mod pool_tests {
    use super::*;
    use guest_layout::entry::{EntryFuture, Regs, testing::run};
    use guest_layout::testing::FakeGuest;

    #[test]
    fn retail_size_is_one_playback() {
        assert_eq!(playback_bytes(1), 0xf0);
    }

    #[test]
    fn the_playback_array_has_room_for_several() {
        let (allocator, vtable, alloc, array) = (0x80_0000, 0x80_1000, 0x81_0000, 0x82_0000);
        let mut g = FakeGuest::new();
        g.put_u32(ALLOCATOR, allocator)
            .put_u32(allocator, vtable)
            .put_u32(vtable, alloc)
            .map(PLAYBACK_POOL, 4)
            .map(array, playback_bytes(PLAYBACKS))
            .put(PLAYBACK_NAME, b"recorded animations\0");
        let r = run(
            &|cx| -> EntryFuture { Box::pin(allocate(cx)) },
            g,
            Regs::default(),
            |call, _| {
                assert_eq!((call.target, call.ecx), (alloc, Some(allocator)));
                assert_eq!(call.args, [playback_bytes(PLAYBACKS)]);
                Regs { eax: array, ..Default::default() }
            },
        );
        assert!(r.result.is_ok());
        let m = &r.guest;
        assert_eq!(m.u32(PLAYBACK_POOL).unwrap(), array);
        let a = DatumArray { addr: array };
        let h = a.header(m).unwrap();
        assert_eq!((h.maximum_count, h.element_size), (PLAYBACKS, PLAYBACK_SIZE));
        assert_ne!(h.flags & flags::CONTIGUOUS, 0);
        assert_eq!(h.data, array + layout::HEADER_SIZE);
    }
}
