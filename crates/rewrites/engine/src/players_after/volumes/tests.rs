use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const SCN: u32 = 0x0060_0000;
const VOLS: u32 = 0x0060_1000;
const NAMES: u32 = 0x0060_2000;
const TAG_ROWS: u32 = 0x0060_3000;
const DEF: u32 = 0x0060_4000;
const MODEL: u32 = 0x0060_5000;
const NODES: u32 = 0x0060_6000;
const OBJ_HDR: u32 = 0x0061_0000;
const OBJ_DATA: u32 = 0x0061_1000;
const OBJ: u32 = 0x0062_0000;
const OUT: u32 = 0x0063_0000;
const PT: u32 = 0x0063_0100;

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    for page in [
        0x0045_d000,
        0x0046_8000,
        0x004d_e000,
        0x004e_0000,
        0x004e_3000,
        0x004e_6000,
        0x004e_8000,
        0x0050_2000,
        0x0051_0000,
        0x0054_7000,
    ] {
        g.map(page, 0x1000);
    }
    g.map(SCN, 0x8000)
        .map(OBJ_HDR, 0x2000)
        .map(OBJ, 0x1000)
        .map(OUT, 0x1000);
    g.put_f32(ONE, 1.0)
        .put_u32(SCENARIO, SCN)
        .put_u32(SCN + 0x10c, VOLS)
        .put_u32(OBJECT_NAMES, NAMES);
    g.put_u32(TAGS, TAG_ROWS)
        .put_u32(crate::players_phases::OBJECTS, OBJ_HDR)
        .put_u32(OBJ_HDR + 0x44, OBJ_DATA);
    g.put_u32(OBJ_DATA + 8, OBJ);
    // Volume 1: forward x, up z, at (10, 0, 0), extents (4, 2, 3), no object.
    let v = VOLS + 0x44;
    g.put_u16(v + 4, 0xffff)
        .put_f32(v + 0xc, 1.0)
        .put_f32(v + 0x20, 1.0)
        .put_f32(v + 0x24, 10.0);
    g.put_f32(v + 0x30, 4.0)
        .put_f32(v + 0x34, 2.0)
        .put_f32(v + 0x38, 3.0);
    g
}

fn vec(g: &mut FakeGuest, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        g.put_f32(at + 4 * i as u32, x);
    }
}

fn matrix(g: &FakeGuest, at: u32) -> Vec<f32> {
    (0..13).map(|i| g.f32(at + 4 * i).unwrap()).collect()
}

#[test]
fn a_volume_without_an_object_is_its_own_box() {
    let mut g = guest();
    assert!(volume_matrix(&mut g, 1, OUT).unwrap());
    assert_eq!(
        matrix(&g, OUT),
        [
            1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 10.0, 0.0, 0.0
        ]
    );
    // (12, 1, 2) is (2, 1, 2) into the box: inside.
    for (p, want) in [
        ([12.0, 1.0, 2.0], true),
        ([9.0, 1.0, 2.0], false),
        ([12.0, 1.0, 3.5], false),
        ([12.0, 0.0, 2.0], false),
    ] {
        vec(&mut g, PT, p);
        assert_eq!(inside(&mut g, 1, PT, OUT).unwrap(), want, "{p:?}");
    }
}

#[test]
fn basis_crosses_forward_and_up() {
    let mut g = guest();
    vec(&mut g, PT, [0.0, 1.0, 0.0]);
    vec(&mut g, PT + 0x10, [0.0, 0.0, 1.0]);
    vec(&mut g, PT + 0x20, [1.0, 2.0, 3.0]);
    basis(&mut g, PT + 0x10, PT, OUT, PT + 0x20).unwrap();
    // Forward y, up z: left is (-1, 0, 0).
    assert_eq!(
        matrix(&g, OUT),
        [
            1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0
        ]
    );
}

/// Object name 2 is object 0, whose model's node 1 has scale 2 at (1, 2, 3).
fn on_a_node(g: &mut FakeGuest) {
    let v = VOLS + 0x44;
    g.put_u16(v + 4, 2)
        .put_u32(v + 8, 0xabcd)
        .put_u32(NAMES + 8, 0x8000_0000);
    g.put_u32(OBJ, 0x0000_0003)
        .put_u32(TAG_ROWS + 3 * 16 + 8, DEF)
        .put_u32(DEF + 0x38, 0x0000_0004);
    g.put_u32(TAG_ROWS + 4 * 16 + 8, MODEL)
        .put_u32(MODEL + 0x78, 2)
        .put_u32(MODEL + 0x7c, NODES);
    g.put_u32(NODES, 0x1111).put_u32(NODES + 0x5c, 0xabcd);
    g.put_u16(OBJ + 0x116, 0x200);
    let a = OBJ + 0x200 + 0x34;
    let m = [
        2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0,
    ];
    for (i, x) in m.into_iter().enumerate() {
        g.put_f32(a + 4 * i as u32, x);
    }
}

#[test]
fn a_volume_on_a_node_moves_with_it() {
    let mut g = guest();
    on_a_node(&mut g);
    assert!(volume_matrix(&mut g, 1, OUT).unwrap());
    // Scale 2; the position (10, 0, 0) scaled and moved to (21, 2, 3).
    assert_eq!(
        matrix(&g, OUT),
        [
            2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 21.0, 2.0, 3.0
        ]
    );
    // (25, 3, 5) is (4, 1, 2) from the origin, halved: (2, 0.5, 1), inside.
    vec(&mut g, PT, [25.0, 3.0, 5.0]);
    assert!(inside(&mut g, 1, PT, OUT).unwrap());
    vec(&mut g, PT, [25.0, 8.0, 5.0]);
    assert!(!inside(&mut g, 1, PT, OUT).unwrap());
}

#[test]
fn a_volume_whose_node_or_object_is_gone_tests_false() {
    let mut g = guest();
    on_a_node(&mut g);
    vec(&mut g, PT, [25.0, 3.0, 5.0]);
    g.put_u32(NODES + 0x5c, 0x1234);
    assert!(!inside(&mut g, 1, PT, OUT).unwrap());
    g.put_u32(NODES + 0x5c, 0xabcd).put_u32(NAMES + 8, u32::MAX);
    assert!(!inside(&mut g, 1, PT, OUT).unwrap());
    g.put_u16(VOLS + 0x44 + 4, 0x280);
    assert!(!inside(&mut g, 1, PT, OUT).unwrap());
    assert_eq!(node_named(&g, u32::MAX, 0xabcd).unwrap(), u32::MAX);
}

#[test]
fn a_zero_scale_box_holds_nothing() {
    let mut g = guest();
    on_a_node(&mut g);
    g.put_f32(OBJ + 0x200 + 0x34, 0.0);
    vec(&mut g, PT, [1.0, 2.0, 3.0]);
    assert!(!inside(&mut g, 1, PT, OUT).unwrap());
}

#[test]
fn hud_clear_zeroes_four_bytes_per_user() {
    let mut g = guest();
    g.map(OUT + 0x1000, 0x2000).put_u32(HUD, OUT);
    for user in 0..4 {
        for j in 0..4 {
            g.put_u8(OUT + 0x82 + user * 0x4e0 + j * 0x88, 9);
        }
    }
    g.put_u8(OUT + 0x83, 9);
    hud_clear(&mut g).unwrap();
    for user in 0..4 {
        for j in 0..4 {
            assert_eq!(g.u8(OUT + 0x82 + user * 0x4e0 + j * 0x88).unwrap(), 0);
        }
    }
    assert_eq!(g.u8(OUT + 0x83).unwrap(), 9);
}

const ENG: u32 = 0x0064_0000;
const GLB: u32 = 0x0064_1000;
const UI: u32 = 0x0064_2000;
const STACK: u32 = 0x0070_0000;

fn switch_run(g: FakeGuest, bsp: u16) -> entry::testing::Run {
    let f = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            switch(&cx, bsp, STACK - 0x400, |t| {
                GuestCall::new(t).reserve(0x400)
            })
            .await?;
            Ok(Ret::new(0, 0))
        })
    };
    entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        |_, _| Regs::default(),
    )
}

fn switch_guest(mode: u32) -> FakeGuest {
    let mut g = guest();
    g.map(STACK - 0x1000, 0x2000)
        .map(ENG, 0x3000)
        .map(OUT + 0x1000, 0x2000);
    g.put_u32(SCN + 0x210, 3)
        .put_u16(KIND, 0xffff)
        .put_u32(ENGINE, ENG)
        .put_u32(ENG + 8, mode);
    g.put_u32(GLOBALS, GLB)
        .put_u32(UI_GLOBALS, UI)
        .put_u32(UI + 0x3fc, 0x0005_0006)
        .put_u32(HUD, OUT);
    for k in 0..4 {
        g.put_u32(GLB + 0xc + 4 * k, u32::MAX);
    }
    g.put_u32(GLB + 0xc + 8, 0x77);
    g
}

#[test]
fn a_switch_outside_a_campaign_sets_the_pending_bsp_only() {
    let r = switch_run(switch_guest(2), 2);
    assert!(r.calls.is_empty());
    assert_eq!(r.guest.u16(PENDING_BSP).unwrap(), 2);
    assert_eq!(r.guest.u8(PENDING_FLAG).unwrap(), 1);
    // Past the BSP count: nothing.
    let r = switch_run(switch_guest(2), 3);
    assert_eq!(r.guest.u8(PENDING_FLAG).unwrap(), 0);
}

#[test]
fn a_campaign_switch_shows_its_message_to_the_first_user() {
    let r = switch_run(switch_guest(1), 1);
    let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [STRING, MESSAGE]);
    assert_eq!(
        (r.calls[0].eax, r.calls[0].edi, r.calls[0].args.clone()),
        (Some(0x0005_0006), Some(TO_OTHER), vec![STACK - 0x400])
    );
    assert_eq!(
        (r.calls[1].eax, r.calls[1].args.clone()),
        (Some(2), vec![STACK - 0x400])
    );
    // The switch back to the kind word clears the flag it finds set.
    let mut g = switch_guest(1);
    g.put_u16(KIND, 1)
        .put_u8(PENDING_FLAG, 1)
        .put_u32(UI + 0x3fc, u32::MAX);
    let r = switch_run(g, 1);
    assert_eq!(
        r.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
        [MESSAGE]
    );
    assert_eq!(r.guest.u8(PENDING_FLAG).unwrap(), 0);
    // With the flag clear it does nothing.
    let mut g = switch_guest(1);
    g.put_u16(KIND, 1).put_u16(PENDING_BSP, 9);
    let r = switch_run(g, 1);
    assert!(r.calls.is_empty());
    assert_eq!(r.guest.u16(PENDING_BSP).unwrap(), 9);
}
