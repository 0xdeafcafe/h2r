//! The seam with the WebAssembly lifter backend: the helpers a lifted
//! module imports, in slot order, and the shape of its handlers.
//!
//! This is the fast tier's `h2clif_imports` table (`crates/recompiler/clif/src/abi.rs`):
//! the eight bridge callbacks, the 35 x87 helpers in
//! `emit::host::X87_BRIDGE_SYMBOLS` order, then the SSE helper. The test
//! below pins it to clif's. When the backend's shared ABI crate lands, this
//! module re-exports its table instead; nothing else here names a slot.
//!
//! In wasm32's C ABI a pointer is an `i32` and a `u64` an `i64`, so the
//! imports keep the signatures `runtime::ffi` gives them, with `i32` for
//! every pointer (the fast tier's `i64` context and CPU pointers become
//! `i32`). A handler is `runtime::GuestFn`,
//! `(cpu, ctx, start) -> TransferAbi`; the 28-byte `TransferAbi` comes
//! back through a hidden first argument, so its wasm type is
//! `(i32 out, i32 cpu, i32 ctx, i32 start) -> ()`. The page puts each
//! handler in this module's function table (`__indirect_function_table`,
//! grown), and the [`crate::table`] row names it by that table index, which
//! is what a function pointer is on wasm32.

/// The bridge callbacks, in `H2BootBridge` slot order.
pub const CORE: [&str; 8] = [
    "h2abi_v1_read",
    "h2abi_v1_write",
    "h2shim_v1_event",
    "h2shim_v1_unsupported",
    "h2shim_v1_rdtsc",
    "h2abi_v1_atomic_rmw",
    "h2abi_v1_xchg",
    "h2abi_v1_cmpxchg",
];

/// `crates/recompiler/x87`'s helpers, in `h2x87bridge_install` order.
pub const X87: [&str; 35] = [
    "h2x87_v1_ld_f32",
    "h2x87_v1_ld_f64",
    "h2x87_v1_ld_f80",
    "h2x87_v1_ld_i16",
    "h2x87_v1_ld_i32",
    "h2x87_v1_ld_i64",
    "h2x87_v1_ld_bcd",
    "h2x87_v1_ld_const",
    "h2x87_v1_ld_st",
    "h2x87_v1_st_f32",
    "h2x87_v1_st_f64",
    "h2x87_v1_st_f80",
    "h2x87_v1_st_i16",
    "h2x87_v1_st_i32",
    "h2x87_v1_st_i64",
    "h2x87_v1_st_bcd",
    "h2x87_v1_st_i32_trunc",
    "h2x87_v1_store_commit",
    "h2x87_v1_st_st",
    "h2x87_v1_ftol2",
    "h2x87_v1_arith",
    "h2x87_v1_unary",
    "h2x87_v1_cmp",
    "h2x87_v1_xam",
    "h2x87_v1_xch",
    "h2x87_v1_free",
    "h2x87_v1_adj_top",
    "h2x87_v1_cmov",
    "h2x87_v1_ldcw",
    "h2x87_v1_wait",
    "h2x87_v1_clex",
    "h2x87_v1_init",
    "h2x87_v1_save_image",
    "h2x87_v1_save_commit",
    "h2x87_v1_load_env",
];

/// The SSE helper (`ir::interp::sse_helper`).
pub const SSE: &str = "h2clif_sse";

pub const X87_SLOT: usize = CORE.len();
pub const SSE_SLOT: usize = X87_SLOT + X87.len();
/// How many slots the table has.
pub const SLOTS: usize = SSE_SLOT + 1;

/// The import in slot `slot`.
pub fn name(slot: usize) -> Option<&'static str> {
    match slot {
        s if s < X87_SLOT => Some(CORE[s]),
        s if s < SSE_SLOT => Some(X87[s - X87_SLOT]),
        s if s == SSE_SLOT => Some(SSE),
        _ => None,
    }
}

/// The slot of the import `name`.
pub fn slot(name: &str) -> Option<usize> {
    (0..SLOTS).find(|&s| self::name(s) == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_are_the_fast_tiers() {
        assert_eq!(CORE, clif::abi::CORE);
        assert_eq!((X87_SLOT, X87.len()), (clif::abi::X87_SLOT, clif::abi::X87_COUNT));
        assert_eq!((SSE_SLOT, SSE, SLOTS), (clif::abi::SSE_SLOT, clif::abi::SSE, clif::abi::SLOTS));
        for s in 0..SLOTS {
            let n = name(s).unwrap();
            assert_eq!(clif::abi::slot(n), Some(s), "{n}");
            assert_eq!(slot(n), Some(s));
        }
        assert_eq!(name(SLOTS), None);
        assert_eq!(slot("h2abi_v1_charge"), None);
    }
}
