//! Tests on hand-built instruction words. No game data.

use crate::alu::{Alu, RETAIN_PREV};
use crate::cf::{self, AllocKind, Cf, Exec, Gate, Raw};
use crate::container::Container;
use crate::fetch::Fetch;
use crate::{Error, Program, ShaderKind};

fn cf_raw(opcode: u32, lo: u32, hi_low: u32) -> Raw {
    Raw {
        lo,
        hi: (opcode << 12) | (hi_low & 0xfff),
    }
}

fn exec(opcode: u32, address: u32, count: u32, sequence: u32) -> Raw {
    cf_raw(opcode, address | (count << 12) | (sequence << 16), 0)
}

fn alloc(kind: u32) -> Raw {
    cf_raw(cf::op::ALLOC, 0, kind << 9)
}

fn cf_text(c: Cf, kind: ShaderKind) -> String {
    let mut s = String::new();
    c.write(&mut s, kind).unwrap();
    s
}

fn alu_text(a: Alu, kind: ShaderKind) -> String {
    let mut s = String::new();
    a.write(&mut s, kind, "").unwrap();
    s.trim_end().to_owned()
}

fn fetch_text(f: Fetch) -> String {
    let mut s = String::new();
    f.write(&mut s, "").unwrap();
    s.trim_end().to_owned()
}

/// A source swizzle field that reads `comps` (component indices) in order:
/// each slot is stored relative to its own position.
fn swz(comps: [u32; 4]) -> u32 {
    (0..4)
        .map(|i| ((comps[i] + 4 - i as u32) & 3) << (2 * i))
        .sum()
}

/// ALU words: vector op `vop` to `r{vdst}` with mask `vmask`, scalar op
/// `sop` to `r{sdst}` with `smask`, sources `(reg, is_temp, swizzle)`.
fn alu(
    vop: u32,
    vdst: u32,
    vmask: u32,
    sop: u32,
    sdst: u32,
    smask: u32,
    srcs: [(u32, bool, u32); 3],
) -> [u32; 3] {
    let w0 = vdst | (sdst << 8) | (vmask << 16) | (smask << 20) | (sop << 26);
    let w1 = srcs[2].2 | (srcs[1].2 << 8) | (srcs[0].2 << 16);
    let sel = |b: bool| b as u32;
    let w2 = srcs[2].0
        | (srcs[1].0 << 8)
        | (srcs[0].0 << 16)
        | (vop << 24)
        | (sel(srcs[2].1) << 29)
        | (sel(srcs[1].1) << 30)
        | (sel(srcs[0].1) << 31);
    [w0, w1, w2]
}

const ID: u32 = 0; // the identity swizzle is all zeros

#[test]
fn control_flow_packs_two_to_three_words() {
    let a = exec(cf::op::EXEC_END, 5, 3, 0b10_01_00);
    let b = alloc(2);
    let w = cf::pack(a, b);
    assert_eq!(cf::unpack(w), [a, b]);
    // The second instruction's low half straddles words 1 and 2.
    let c = Raw {
        lo: 0xdead_beef,
        hi: 0xa123,
    };
    assert_eq!(cf::unpack(cf::pack(b, c))[1], c);
}

#[test]
fn exec_decodes_address_count_sequence_and_end() {
    let Cf::Exec(e) = exec(cf::op::EXEC_END, 5, 3, 0b10_01_00).decode() else {
        panic!()
    };
    assert_eq!(
        e,
        Exec {
            address: 5,
            count: 3,
            sequence: 0b10_01_00,
            is_yield: false,
            end: true,
            gate: Gate::Always,
            predicate_clean: false
        }
    );
    assert!(!e.is_fetch(0) && e.is_fetch(1) && !e.is_fetch(2));
    assert!(e.is_serialized(2) && !e.is_serialized(1));
    assert_eq!(cf_text(Cf::Exec(e), ShaderKind::Pixel), "exece @5 x3");
}

#[test]
fn exec_gates_read_bool_constant_and_predicate() {
    let c = cf_raw(cf::op::COND_EXEC, 2 | (1 << 12), (7 << 2) | (1 << 10)).decode();
    assert_eq!(
        c.exec().unwrap().gate,
        Gate::Bool {
            index: 7,
            cond: true
        }
    );
    assert_eq!(cf_text(c, ShaderKind::Pixel), "exec b7 @2 x1");
    let c = cf_raw(cf::op::COND_EXEC_PRED_END, 2 | (1 << 12), 1 << 9).decode();
    assert_eq!(c.exec().unwrap().gate, Gate::Predicate { cond: false });
    assert_eq!(cf_text(c, ShaderKind::Pixel), "exece !p0 @2 x1");
}

#[test]
fn loops_calls_jumps_and_allocs_decode() {
    assert_eq!(
        cf_raw(cf::op::LOOP_START, 9 | (3 << 16), 0).decode(),
        Cf::LoopStart {
            id: 3,
            address: 9,
            repeat: false
        }
    );
    let end = cf_raw(cf::op::LOOP_END, 4 | (3 << 16) | (1 << 21), 1 << 10).decode();
    assert_eq!(cf_text(end, ShaderKind::Vertex), "(p0) endloop i3, L4");
    let jmp = cf_raw(cf::op::COND_JMP, 6 | (1 << 13), 0).decode();
    assert_eq!(
        jmp,
        Cf::Jump {
            address: 6,
            gate: Gate::Always,
            backward: false
        }
    );
    let call = cf_raw(cf::op::COND_CALL, 8, 2 << 2).decode();
    assert_eq!(cf_text(call, ShaderKind::Vertex), "call !b2 L8");
    assert_eq!(cf_raw(cf::op::RETURN, 0, 0).decode(), Cf::Return);
    assert_eq!(
        alloc(2).decode(),
        Cf::Alloc {
            kind: AllocKind::InterpolatorsOrColors,
            size: 0,
            unserialized: false
        }
    );
    assert_eq!(
        cf_text(alloc(2).decode(), ShaderKind::Pixel),
        "alloc colors"
    );
    assert_eq!(
        cf_text(alloc(2).decode(), ShaderKind::Vertex),
        "alloc interpolators"
    );
    assert_eq!(
        cf_text(alloc(1).decode(), ShaderKind::Vertex),
        "alloc position"
    );
}

#[test]
fn swizzles_are_stored_relative_to_their_component() {
    assert_eq!(swz([0, 1, 2, 3]), 0);
    // Every slot reading x: 0, 3, 2, 1.
    assert_eq!(swz([0, 0, 0, 0]), 0b01_10_11_00);
    let a = Alu(alu(
        1,
        1,
        0b0111,
        RETAIN_PREV,
        0,
        0,
        [(2, true, swz([0, 0, 0, 0])), (3, false, ID), (0, false, ID)],
    ));
    assert_eq!(alu_text(a, ShaderKind::Pixel), "mul r1.xyz_, r2.xxxx, c3");
}

#[test]
fn a_co_issued_pair_prints_both_halves() {
    // mad r0, r1, c4, r2 + adds r5.x, r6.wy (adds reads src 3's w then x slot).
    let a = Alu(alu(
        11,
        0,
        0xf,
        0,
        5,
        0b0001,
        [(1, true, ID), (4, false, ID), (6, true, swz([1, 1, 2, 3]))],
    ));
    assert_eq!(
        alu_text(a, ShaderKind::Pixel),
        "mad r0, r1, c4, r6.yyzw\n  + adds r5.x___, r6.wy"
    );
}

#[test]
fn negate_absolute_and_addressing_read_from_their_bits() {
    let mut w = alu(
        0,
        2,
        0xf,
        RETAIN_PREV,
        0,
        0,
        [(0x80 | 3, true, ID), (5, false, ID), (0, false, ID)],
    );
    w[1] |= 1 << 25; // negate source 2
    w[1] |= 1 << 31; // first constant source is addressed ...
    w[1] |= 1 << 29; // ... by a0
    w[0] |= 1 << 24; // saturate the vector result
    // src1 is a temporary, so src2 (the first constant) uses the const0 bit.
    assert_eq!(
        alu_text(Alu(w), ShaderKind::Pixel),
        "add_sat r2, |r3|, -c[5+a0]"
    );
    let mut w = alu(
        0,
        2,
        0xf,
        RETAIN_PREV,
        0,
        0,
        [(1, false, ID), (5, false, ID), (0, false, ID)],
    );
    w[1] |= 1 << 30; // second constant source addressed by aL
    assert_eq!(alu_text(Alu(w), ShaderKind::Pixel), "add r2, c1, c[5+aL]");
}

#[test]
fn a_constant_and_temporary_scalar_op_rebuilds_the_register() {
    // mulsc: constant c9 (src 3, w slot), temporary from opcode bit 0,
    // sel3 and swizzle bits 2..6.
    let sw = (2 << 6) | (0b0101 << 2) | 1; // w slot (2 + 3) & 3 = y; register bits 0b0101 << 2; x slot y
    let w = alu(
        2,
        0,
        0,
        43,
        4,
        0b0010,
        [(0, false, ID), (0, false, ID), (9, true, sw)],
    );
    // register = 1 (opcode 43 & 1) | sel3 << 1 (2) | 0b010100 (20) = 23
    assert_eq!(
        alu_text(Alu(w), ShaderKind::Vertex),
        "mulsc r4._y__, c9.y, r23.y"
    );
}

#[test]
fn exports_write_constants_and_name_their_register() {
    // Both masks set on w: the export writes 1 there.
    let mut w = alu(
        1,
        0,
        0b1111,
        RETAIN_PREV,
        0,
        0b1000,
        [(1, true, ID), (2, true, ID), (0, false, ID)],
    );
    w[0] |= 1 << 15;
    assert_eq!(alu_text(Alu(w), ShaderKind::Pixel), "mul oC0.xyz1, r1, r2");
    let mut w = alu(
        1,
        62,
        0xf,
        RETAIN_PREV,
        0,
        0,
        [(1, true, ID), (2, true, ID), (0, false, ID)],
    );
    w[0] |= 1 << 15;
    assert!(alu_text(Alu(w), ShaderKind::Vertex).starts_with("mul oPos,"));
    assert_eq!(
        Alu(w).unknown(ShaderKind::Pixel).as_deref(),
        Some("export register 62")
    );
}

#[test]
fn an_idle_pair_is_a_nop_and_predication_prints() {
    let mut w = alu(
        2,
        0,
        0,
        RETAIN_PREV,
        0,
        0,
        [(0, true, ID), (0, true, ID), (0, false, ID)],
    );
    assert_eq!(alu_text(Alu(w), ShaderKind::Pixel), "nop");
    w[1] |= 1 << 28; // predicated on !p0
    assert_eq!(alu_text(Alu(w), ShaderKind::Pixel), "(!p0) nop");
    // A kill with no write mask still does something.
    let w = alu(
        25,
        0,
        0,
        RETAIN_PREV,
        0,
        0,
        [(1, true, ID), (0, false, ID), (0, false, ID)],
    );
    assert_eq!(
        alu_text(Alu(w), ShaderKind::Pixel),
        "kill_gt r0.____, r1, c0"
    );
}

#[test]
fn unknown_alu_opcodes_are_reported_not_panicked() {
    let w = alu(30, 1, 0xf, RETAIN_PREV, 0, 0, [(0, true, ID); 3]);
    assert_eq!(
        Alu(w).unknown(ShaderKind::Pixel).as_deref(),
        Some("vector opcode 30")
    );
    assert!(alu_text(Alu(w), ShaderKind::Pixel).starts_with("vop30 r1"));
    let w = alu(2, 0, 0, 41, 1, 1, [(0, true, ID); 3]);
    assert_eq!(
        Alu(w).unknown(ShaderKind::Pixel).as_deref(),
        Some("scalar opcode 41")
    );
}

/// tfetch words: dimension, destination, source and its swizzle field,
/// texture constant, every filter "use the fetch constant".
fn tfetch(dim: u32, dst: u32, src: u32, src_swz: u32, tf: u32) -> [u32; 3] {
    let w0 = 1 | (src << 5) | (dst << 12) | (1 << 19) | (tf << 20) | (src_swz << 26);
    let dst_swz = 0 | (1 << 3) | (2 << 6) | (3 << 9);
    let w1 =
        dst_swz | (3 << 12) | (3 << 14) | (3 << 16) | (7 << 18) | (3 << 24) | (3 << 26) | (1 << 28);
    [w0, w1, dim << 14]
}

#[test]
fn texture_fetches_print_dimension_constant_and_overrides() {
    let f = Fetch(tfetch(1, 0, 1, 0b0100, 3));
    assert_eq!(fetch_text(f), "tfetch2D r0, r1.xy, tf3");
    assert_eq!(f.constant(), 3);
    let mut w = tfetch(3, 2, 4, 0b10_01_00, 7);
    w[1] = (w[1] & !(3 << 12)) | (1 << 12); // mag linear
    w[1] = (w[1] & !0xfff) | 0 | (1 << 3) | (2 << 6) | (5 << 9); // .xyz1
    w[2] |= ((-8i32 as u32) & 0x7f) << 2; // lod bias -0.5
    w[2] |= 2 << 16; // offset x +1
    assert_eq!(
        fetch_text(Fetch(w)),
        "tfetchCube r2.xyz1, r4.xyz, tf7, mag=linear, lod_bias=-0.5, offset_x=1"
    );
    let unknown = Fetch([5, 0, 0]);
    assert!(unknown.name().is_none());
}

#[test]
fn vertex_fetches_print_constant_format_and_stride() {
    // vfetch r3.xyz1, r0.x, vf7 (const 2, sel 1), 8_8_8_8, stride 4, offset 2, signed.
    let w0 = (0 << 5) | (3 << 12) | (1 << 19) | (2 << 20) | (1 << 25);
    let w1 = 0 | (1 << 3) | (2 << 6) | (5 << 9) | (1 << 12) | (6 << 16);
    let w2 = 4 | (2 << 8);
    assert_eq!(
        fetch_text(Fetch([w0, w1, w2])),
        "vfetch r3.xyz1, r0.x, vf7, format=8_8_8_8, stride=4, offset=2, signed"
    );
    let mini = Fetch([w0, w1 | (1 << 30), w2]);
    assert_eq!(
        fetch_text(mini),
        "vfetch_mini r3.xyz1, format=8_8_8_8, offset=2, signed"
    );
}

/// A pixel shader: alloc colors, exece over a fetch then an export.
fn tiny_pixel_shader() -> Vec<u32> {
    let mut words = Vec::new();
    words.extend(cf::pack(alloc(2), exec(cf::op::EXEC_END, 1, 2, 0b00_11)));
    words.extend(tfetch(1, 0, 0, 0b0100, 0));
    let mut out = alu(
        2,
        0,
        0xf,
        RETAIN_PREV,
        0,
        0,
        [(0, true, ID), (0, true, ID), (0, false, ID)],
    );
    out[0] |= 1 << 15;
    words.extend(out);
    words
}

#[test]
fn a_program_follows_its_clauses() {
    let p = Program::decode(&tiny_pixel_shader(), ShaderKind::Pixel).unwrap();
    assert_eq!(p.cf.len(), 2);
    assert_eq!(p.clauses.len(), 1);
    assert_eq!(p.clauses[0].instructions.len(), 2);
    assert!(p.unknowns().is_empty());
    assert_eq!(
        p.texture_constants().into_iter().collect::<Vec<_>>(),
        vec![0]
    );
    let text = p.to_string();
    let want = "\
; xenos pixel shader, 3 slots
   0.0  alloc colors
   0.1  exece @1 x2
         1 | tfetch2D r0, r0.xy, tf0
         2   max oC0, r0, r0
";
    assert_eq!(text, want);
}

#[test]
fn bad_programs_are_errors() {
    assert_eq!(
        Program::decode(&[], ShaderKind::Pixel),
        Err(Error::Length(0))
    );
    assert_eq!(
        Program::decode(&[0; 4], ShaderKind::Pixel),
        Err(Error::Length(4))
    );
    let mut w = tiny_pixel_shader();
    w[1..3].copy_from_slice(&cf::pack(alloc(2), exec(cf::op::EXEC_END, 1, 5, 0))[1..3]);
    assert_eq!(
        Program::decode(&w, ShaderKind::Pixel),
        Err(Error::ExecRange {
            cf: 1,
            end: 6,
            slots: 3
        })
    );
}

#[test]
fn a_container_names_literals_and_code() {
    let mut h = vec![0u8; 0x60];
    let put = |h: &mut Vec<u8>, o: usize, v: u32| h[o..o + 4].copy_from_slice(&v.to_be_bytes());
    put(&mut h, 0, 0x102a_1100);
    put(&mut h, 4, 0x60);
    put(&mut h, 8, 0x10 + 0x24);
    put(&mut h, 0x14, 0x20); // literal table
    put(&mut h, 0x20 + 0x10, 0x14);
    put(&mut h, 0x20 + 0x14, (0x1ff << 16) | 4); // c255 in the pixel stage, 4 floats
    put(&mut h, 0x18, 0x40); // code info
    put(&mut h, 0x40, 0x10);
    put(&mut h, 0x44, 0x24);
    let c = Container::parse(&h).unwrap();
    assert_eq!(
        (c.literal_bytes, c.code_bytes, c.literals),
        (0x10, 0x24, Some((0x1ff, 4)))
    );
    let mut data: Vec<u8> = [1.0f32, 0.5, 0.0, -1.0]
        .iter()
        .flat_map(|f| f.to_be_bytes())
        .collect();
    data.extend((0..9u32).flat_map(|w| w.to_be_bytes()));
    assert_eq!(
        c.literal_registers(&data, ShaderKind::Pixel),
        Some(vec![(255, [1.0, 0.5, 0.0, -1.0])])
    );
    assert_eq!(c.microcode(&data).unwrap(), (0..9).collect::<Vec<u32>>());
    assert!(Container::parse(&[0; 0x20]).is_err());
    put(&mut h, 0x44, 0x20);
    assert!(
        Container::parse(&h).is_err(),
        "literals + code must equal the data size"
    );
}
