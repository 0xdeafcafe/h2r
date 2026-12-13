//! Unread floating-point flags from image to C
//! (docs/recompiler/emit/fp-unread-flags.md): the image's census decides each
//! group, the C takes the forms that skip a group's flags only when no
//! live code reads them, and the registry declares the forms it took.

use crate::{Codegen, FpForms};

const BASE: u32 = 0x10000;
const TEXT: u32 = 0x11000;
const RDATA: u32 = 0x12000;

/// A minimal retail XBE: `.text` at 0x11000 holding `code` (the entry
/// point), and `.rdata` holding a kernel thunk table that imports
/// KeBugCheck. The same layout as analyze's test image.
fn image(code: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 0x1200];
    let put = |d: &mut Vec<u8>, o: usize, v: u32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    d[..4].copy_from_slice(b"XBEH");
    put(&mut d, 0x104, BASE);
    put(&mut d, 0x108, 0x1000);
    put(&mut d, 0x10C, 0x3000);
    put(&mut d, 0x118, BASE + 0x400);
    put(&mut d, 0x11C, 2);
    put(&mut d, 0x120, BASE + 0x200);
    put(&mut d, 0x128, TEXT ^ 0xA8FC_57AB);
    put(&mut d, 0x158, RDATA ^ 0x5B6D_40B6);
    put(&mut d, 0x200, 0x06);
    put(&mut d, 0x204, TEXT);
    put(&mut d, 0x208, 0x100);
    put(&mut d, 0x20C, 0x1000);
    put(&mut d, 0x210, 0x100);
    put(&mut d, 0x214, BASE + 0x280);
    d[0x280..0x286].copy_from_slice(b".text\0");
    put(&mut d, 0x238, 0x02);
    put(&mut d, 0x23C, RDATA);
    put(&mut d, 0x240, 0x100);
    put(&mut d, 0x244, 0x1100);
    put(&mut d, 0x248, 0x100);
    put(&mut d, 0x24C, BASE + 0x290);
    d[0x290..0x297].copy_from_slice(b".rdata\0");
    d[0x1000..0x1100].fill(0xCC);
    d[0x1000..0x1000 + code.len()].copy_from_slice(code);
    put(&mut d, 0x1100, 0x8000_0000 | 95);
    d
}

/// Analyse, decide and emit `code` as an image: the forms chosen and every
/// generated `.c` file, concatenated.
fn emit_image(code: &[u8], tag: &str) -> (FpForms, String) {
    let data = image(code);
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let facts = analyze::fpfacts::fp_facts(&x, &a).unwrap();
    let codegen = Codegen::accesses(true).for_image(&facts);
    let owners = crate::plan_image(&a, &x, opt::Passes::ALL, None).unwrap();
    let dir = std::env::temp_dir().join(format!("h2-fp-unread-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    crate::write_module_with(&owners, &dir, codegen).unwrap();
    let mut c = String::new();
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    names.sort();
    for path in names.iter().filter(|p| p.extension().is_some_and(|e| e == "c")) {
        c.push_str(&std::fs::read_to_string(path).unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    (codegen.fp, c)
}

#[test]
fn sse_arithmetic_skips_pe_only_where_nothing_reads_mxcsr() {
    #[rustfmt::skip]
    let (fp, c) = emit_image(&[
        0xF3, 0x0F, 0x58, 0xC1, // addss xmm0, xmm1
        0xC3,                   // ret
    ], "sse-unread");
    assert_eq!(fp, FpForms { sse: true, x87: true });
    assert!(c.contains("H2_SSE_RUN_NF("), "{c}");
    assert!(c.contains("H2GEN_FEATURE_SSE_FLAGS_UNREAD"), "{c}");

    // The same add, then MXCSR handed back to the caller in EAX.
    #[rustfmt::skip]
    let (fp, c) = emit_image(&[
        0xF3, 0x0F, 0x58, 0xC1, // addss xmm0, xmm1
        0x51,                   // push ecx
        0x0F, 0xAE, 0x1C, 0x24, // stmxcsr [esp]
        0x58,                   // pop eax
        0xC3,                   // ret
    ], "sse-read");
    assert_eq!(fp, FpForms { sse: false, x87: true });
    assert!(!c.contains("H2_SSE_RUN_NF("), "{c}");
    assert!(c.contains("H2_SSE_RUN(") || c.contains("h2i_sse_addss("), "{c}");
    assert!(!c.contains("SSE_FLAGS_UNREAD"), "{c}");
}

#[test]
fn x87_arithmetic_skips_pe_and_c1_only_where_nothing_reads_them() {
    #[rustfmt::skip]
    let (fp, c) = emit_image(&[
        0xD9, 0xE8, // fld1
        0xD8, 0xC0, // fadd st0, st0
        0xD9, 0xFA, // fsqrt
        0xDD, 0xD8, // fstp st0
        0xC3,       // ret
    ], "x87-unread");
    assert_eq!(fp, FpForms { sse: true, x87: true });
    assert!(c.contains("arith_nf"), "{c}");
    assert!(c.contains("h2x87n_unary_nf("), "{c}");
    assert!(c.contains("H2GEN_FEATURE_X87_FLAGS_UNREAD"), "{c}");

    // The add's PE, read through the status word and returned.
    #[rustfmt::skip]
    let (fp, c) = emit_image(&[
        0xD9, 0xE8,             // fld1
        0xD8, 0xC0,             // fadd st0, st0
        0xD9, 0xFA,             // fsqrt
        0xDF, 0xE0,             // fnstsw ax
        0x66, 0x25, 0x20, 0x00, // and ax, 20h
        0xDD, 0xD8,             // fstp st0
        0xC3,                   // ret
    ], "x87-read");
    assert_eq!(fp, FpForms { sse: true, x87: false });
    assert!(!c.contains("arith_nf") && !c.contains("unary_nf"), "{c}");
    assert!(c.contains("arith") && c.contains("h2x87n_unary("), "{c}");
    assert!(!c.contains("X87_FLAGS_UNREAD"), "{c}");
}

/// `H2_FP_DEAD_FLAGS=0`: every flag exact, whatever the census says.
#[test]
fn the_switch_keeps_every_flag() {
    let data = image(&[0xF3, 0x0F, 0x58, 0xC1, 0xC3]);
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let facts = analyze::fpfacts::fp_facts(&x, &a).unwrap();
    assert!(facts.mxcsr_flags_unread() && facts.x87_flags_unread());
    let off = Codegen { fp_dead_flags: false, ..Codegen::accesses(true) };
    assert_eq!(off.for_image(&facts).fp, FpForms::default());
}
