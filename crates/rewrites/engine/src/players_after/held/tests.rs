use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const OBJ_HDR: u32 = 0x0061_0000;
const OBJ_DATA: u32 = 0x0061_1000;
const UNIT: u32 = 0x0062_0000;
const SEAT: u32 = 0x0062_1000;
const BODIES: u32 = 0x0063_0000;
const SHAPES: u32 = 0x0064_0000;
const PHANTOM: u32 = 0x0065_0000;
const SHAPE: u32 = 0x0066_0000;
const STACK: u32 = 0x0070_0000;
const V: u32 = STACK - 0x100;

/// Unit 0 rides in object 1 (its parent), which has rigid body 2 with
/// shape 1 of 2.
fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004e_0000, 0x1000).map(0x0051_e000, 0x1000);
    g.map(OBJ_HDR, 0x2000)
        .map(UNIT, 0x2000)
        .map(BODIES, 0x1000)
        .map(SHAPES, 0x1000);
    g.map(PHANTOM, 0x100)
        .map(SHAPE, 0x100)
        .map(STACK - 0x1000, 0x2000);
    g.put_u32(OBJECTS, OBJ_HDR)
        .put_u32(OBJ_HDR + 0x44, OBJ_DATA);
    g.put_u32(OBJ_DATA + 8, UNIT)
        .put_u32(OBJ_DATA + 12 + 8, SEAT);
    g.put_u32(UNIT + 0x14, 0x8000_0001)
        .put_u32(SEAT + 0x14, u32::MAX);
    g.put_u16(OBJ_DATA + 12 + 4, 0)
        .put_u8(OBJ_DATA + 12 + 2, 0x41);
    g.put_u8(SEAT + 0xc0, 0x40)
        .put_u32(SEAT + 0xb4, 0x0003_0002);
    g.put_u32(RIGID_BODIES, BODIES)
        .put_u32(BODIES + 0x44, BODIES + 0x100);
    let body = BODIES + 0x100 + 2 * 0xa0;
    g.put_u8(body + 0x18, 1)
        .put_u32(body + 0x74, 2)
        .put_u32(body + 0x70, SHAPES);
    g.put_u32(SHAPES + 0x60 + 0x40, PHANTOM)
        .put_u32(PHANTOM + 0x3c, SHAPE);
    g.put_f32(SHAPE + 0x70, 1.0)
        .put_f32(SHAPE + 0x74, 2.0)
        .put_f32(SHAPE + 0x78, 3.0);
    g
}

fn held(g: FakeGuest, shape_type: u32, query: u32) -> (entry::testing::Run, bool) {
    let out = std::sync::Arc::new(std::sync::Mutex::new(false));
    let o = out.clone();
    let f = move |cx: Cx| -> EntryFuture {
        let o = o.clone();
        Box::pin(async move {
            let h = run(&cx, 0x8000_0000, V, |t| GuestCall::new(t).reserve(0x200)).await?;
            *o.lock().unwrap() = h;
            Ok(Ret::new(0, 4))
        })
    };
    let r = entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        |c, _| Regs {
            eax: if c.target == SHAPE_TYPE {
                shape_type
            } else {
                query
            },
            ..Default::default()
        },
    );
    assert!(r.result.is_ok(), "{:?}", r.result);
    let h = *out.lock().unwrap();
    (r, h)
}

#[test]
fn the_top_parent_s_shape_is_queried() {
    let (r, h) = held(guest(), 0, 1);
    assert!(h);
    assert_eq!(r.calls.len(), 2);
    assert_eq!(
        (r.calls[0].target, r.calls[0].eax, r.calls[0].ecx),
        (SHAPE_TYPE, Some(1), Some(BODIES + 0x100 + 0x140))
    );
    assert_eq!(r.calls[1].target, QUERY);
    assert_eq!(
        r.calls[1].args,
        vec![QUERY_FLAGS, V, 0x8000_0001, 0x8000_0000]
    );
    assert_eq!(
        (r.guest.f32(V).unwrap(), r.guest.f32(V + 8).unwrap()),
        (1.0, 3.0)
    );
    // The query says no.
    assert!(!held(guest(), 0, 0x100).1);
}

#[test]
fn a_type_six_shape_is_not_held() {
    let (r, h) = held(guest(), 1, 1);
    assert!(!h);
    assert_eq!(r.calls.len(), 1);
}

#[test]
fn the_early_outs_call_nothing() {
    let cases: [fn(&mut FakeGuest); 6] = [
        |g| {
            g.put_u16(OBJ_DATA + 12 + 4, 0xffff);
        },
        |g| {
            g.put_u8(OBJ_DATA + 12 + 2, 0x40);
        },
        |g| {
            g.put_u8(SEAT + 0xc0, 0);
        },
        |g| {
            g.put_u32(SEAT + 0xb4, u32::MAX);
        },
        |g| {
            g.put_u8(BODIES + 0x100 + 0x140 + 0x18, 2);
        },
        |g| {
            g.put_u8(PHANTOM + 0x40, 1);
        },
    ];
    for (i, case) in cases.iter().enumerate() {
        let mut g = guest();
        case(&mut g);
        let (r, h) = held(g, 0, 1);
        assert!(!h, "case {i}");
        assert!(r.calls.is_empty(), "case {i}");
    }
}

#[test]
fn shape_index_is_signed_and_bounded() {
    let mut g = guest();
    let body = BODIES + 0x100 + 0x140;
    assert_eq!(shape_index(&g, body).unwrap(), 1);
    g.put_u8(body + 0x18, 0xff);
    assert_eq!(shape_index(&g, body).unwrap(), -1);
    g.put_u8(body + 0x18, 2);
    assert_eq!(shape_index(&g, body).unwrap(), -1);
}
