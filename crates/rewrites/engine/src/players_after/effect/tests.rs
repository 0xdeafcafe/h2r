use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const OBJ_HDR: u32 = 0x0061_0000;
const OBJ_DATA: u32 = 0x0061_1000;
const OBJ: u32 = 0x0062_0000;
const PARENT: u32 = 0x0062_1000;
const VECS: u32 = 0x0063_0000;
const STACK: u32 = 0x0070_0000;
const REC: u32 = STACK - 0x200;

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x0045_d000, 0x1000)
        .map(0x0046_8000, 0x1000)
        .map(0x004e_0000, 0x1000);
    g.map(OBJ_HDR, 0x2000)
        .map(OBJ, 0x2000)
        .map(VECS, 0x100)
        .map(STACK - 0x1000, 0x2000);
    g.put_f32(ONE, 1.0)
        .put_u32(crate::players_phases::OBJECTS, OBJ_HDR)
        .put_u32(OBJ_HDR + 0x44, OBJ_DATA);
    g.put_u32(OBJ_DATA + 8, OBJ)
        .put_u32(OBJ_DATA + 12 + 8, PARENT);
    g.put_u32(OBJ + 0x14, u32::MAX)
        .put_f32(OBJ + 0x64, 1.0)
        .put_f32(OBJ + 0x68, 2.0)
        .put_f32(OBJ + 0x6c, 3.0);
    g.put_u32(FORWARD, VECS).put_u32(UP, VECS + 0x10);
    for i in 0..3 {
        g.put_u32(VECS + 4 * i, 0xf0 + i)
            .put_u32(VECS + 0x10 + 4 * i, 0xe0 + i);
    }
    g
}

#[test]
fn the_record_is_retail_s() {
    let mut g = guest();
    for i in 0..0x2a {
        g.put_u32(REC + 4 * i, 0xcccc_cccc);
    }
    let e = Effect {
        object: 0x8000_0000,
        at: 0,
        scale: 0x3f00_0000,
        args: [0x1234_5678, 7, 8, 9],
    };
    build(&mut g, e, REC).unwrap();
    let want: [(u32, u32); 18] = [
        (0, 5),
        (4, 0x1234_5678),
        (8, 0x8000_0000),
        (0xc, u32::MAX),
        (0x10, u32::MAX),
        (0x14, 0x0000_ffff),
        (0x18, 0x0000_ffff),
        (0x1c, 0),
        (0x20, REC + 0x6c),
        (0x24, 2),
        (0x40, 0x3f00_0000),
        (0x44, 7),
        (0x48, 8),
        (0x4c, 9),
        (0x54, 0xff80_8080),
        (0x58, 0xff80_8080),
        (0x5c, 0),
        (0x60, 1.0f32.to_bits()),
    ];
    for (off, v) in want {
        assert_eq!(g.u32(REC + off).unwrap(), v, "+{off:#x}");
    }
    // The rows: the position and the forward vector, kind 0x070000c0;
    // the position and the up vector, kind 0x020000ca.
    assert_eq!(g.f32(REC + 0x6c + 8).unwrap(), 3.0);
    assert_eq!(g.u32(REC + 0x6c + 0xc).unwrap(), 0xf0);
    assert_eq!(g.u32(REC + 0x6c + 0x18).unwrap(), 0x0700_00c0);
    assert_eq!(g.f32(REC + 0x6c + 0x1c).unwrap(), 1.0);
    assert_eq!(g.u32(REC + 0x6c + 0x30).unwrap(), 0xe2);
    assert_eq!(g.u32(REC + 0x6c + 0x34).unwrap(), 0x0200_00ca);
    // The record ends at `+0xa4`.
    assert_eq!(g.u32(REC + 0xa0).unwrap(), 0x0200_00ca);
    assert_eq!(g.u32(REC + 0xa4).unwrap(), 0xcccc_cccc);
}

#[test]
fn a_location_overrides_the_three_words() {
    let mut g = guest();
    g.put_u32(VECS + 0x40, 1)
        .put_u32(VECS + 0x44, 2)
        .put_u32(VECS + 0x48, 3);
    let e = Effect {
        object: 0x8000_0000,
        at: VECS + 0x40,
        scale: 0,
        args: [0; 4],
    };
    build(&mut g, e, REC).unwrap();
    assert_eq!(
        (
            g.u32(REC + 0xc).unwrap(),
            g.u32(REC + 0x10).unwrap(),
            g.u32(REC + 0x14).unwrap()
        ),
        (1, 2, 3)
    );
}

#[test]
fn a_child_s_position_goes_through_its_parent_node() {
    let mut g = guest();
    // Object 0 on node 1 of object 1; the node has scale 2, axes swapped
    // (forward is y, left is x, up is z) and sits at (10, 20, 30).
    g.put_u32(OBJ + 0x14, 0x8000_0001)
        .put_u8(OBJ + 0x18, 1)
        .put_u16(PARENT + 0x116, 0x100);
    let n = PARENT + 0x100 + 0x34;
    let m = [
        2.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 10.0, 20.0, 30.0,
    ];
    for (i, x) in m.into_iter().enumerate() {
        g.put_f32(n + 4 * i as u32, x);
    }
    assert_eq!(
        world_position(&mut g, 0x8000_0000, VECS + 0x80).unwrap(),
        VECS + 0x80
    );
    // (1, 2, 3) scaled to (2, 4, 6): x = 4 (left) + 10, y = 2 (forward) + 20, z = 6 + 30.
    assert_eq!(
        [
            g.f32(VECS + 0x80).unwrap(),
            g.f32(VECS + 0x84).unwrap(),
            g.f32(VECS + 0x88).unwrap()
        ],
        [14.0, 22.0, 36.0]
    );
}

#[test]
fn run_hands_the_record_to_the_creation() {
    let g = guest();
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let e = Effect {
                object: 0x8000_0000,
                at: 0,
                scale: 0,
                args: [1, 0, 0, 0],
            };
            run(&cx, e, REC, |t| GuestCall::new(t).reserve(0x200)).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let r = entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        |_, _| Regs::default(),
    );
    assert!(r.result.is_ok());
    assert_eq!(r.calls.len(), 1);
    assert_eq!(
        (r.calls[0].target, r.calls[0].args.clone()),
        (CREATE, vec![REC])
    );
    assert_eq!(r.guest.u32(REC + 4).unwrap(), 1);
}
