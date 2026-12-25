//! Havok's output streams, the buffered writer under them, the named-object
//! base and the monitor stream. Virtual and direct calls stay guest calls.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, R, Step};

mod monitor;
mod ostream;
mod serializable;
mod writer;

#[cfg(test)]
mod tests;

/// The allocator global.
const MEMORY: u32 = 0x48_0118;
/// The vtable every referenced object ends with.
const DESTROYED_VTABLE: u32 = 0x45_2c30;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 25] = [
    (0x27_9740, 0),
    (0x2d_7120, 0xc),
    (0x2d_7180, 8),
    (0x2d_7270, 0),
    (0x2d_8c90, 0),
    (0x2d_8ca0, 0),
    (0x2d_8d60, 0),
    (0x2d_8d80, 0),
    (0x2d_8db0, 0),
    (0x2d_8de0, 0),
    (0x2d_8e10, 0),
    (0x2d_9240, 0),
    (0x2d_9260, 4),
    (0x2d_9280, 8),
    (0x2d_92a0, 4),
    (0x2d_92d0, 8),
    (0x2d_92f0, 8),
    (0x2d_9370, 4),
    (0x2d_93b0, 4),
    (0x2d_9470, 0),
    (0x2d_94b0, 0),
    (0x2d_9750, 0x20),
    (0x2d_9ce0, 0),
    (0x2d_9f00, 0xc),
    (0x32_0fb4, 0),
];

/// The unwind handlers and the exit callback one initialiser registers.
pub(crate) const REFERENCES: [u32; 8] = [
    0x37_3b98, 0x37_3bc3, 0x37_3bdb, 0x37_3d08, 0x37_3d28, 0x37_3d53, 0x37_3d88, 0x37_98e0,
];

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

/// In address order.
#[rustfmt::skip]
pub(crate) static SITES: [Site; 31] = [
    site(0x2d_70f0, 5, 0x0111_3b3b_81f7_81da, body!(serializable::release_entries), &[]),
    site(0x2d_7120, 87, 0x7c0b_71f5_6106_71ea, body!(serializable::object_name), &[0x2d_7131, 0x2d_7140, 0x2d_7150, 0x2d_7162, 0x2d_7168]),
    site(0x2d_7180, 139, 0x80e8_b73a_631d_a14c, body!(serializable::set_object_name), &[0x2d_7192, 0x2d_71a1, 0x2d_71b1, 0x2d_71bd, 0x2d_71cb, 0x2d_71d7, 0x2d_71e5, 0x2d_71f9, 0x2d_7205]),
    site(0x2d_7210, 36, 0x54ac_34d0_2449_7f4d, body!(serializable::name), &[0x2d_722c]),
    site(0x2d_7240, 43, 0xed1f_b9eb_837c_26dd, body!(serializable::set_name), &[0x2d_7255]),
    site(0x2d_7270, 75, 0xf0d9_054f_aa74_7cde, body!(serializable::construct_pool), &[0x2d_72a9]),
    site(0x2d_72f0, 167, 0xe993_3343_21bc_41b8, body!(serializable::destroy_pool), &[0x2d_7329, 0x2d_7338, 0x2d_7348, 0x2d_7354, 0x2d_735c, 0x2d_736b, 0x2d_737f]),
    site(0x2d_73a0, 76, 0x6b5e_c7b3_0d82_49ae, body!(serializable::create_pool), &[0x2d_73c5, 0x2d_73dd]),
    site(0x2d_8890, 11, 0xa185_b438_b66f_5350, body!(monitor::rewind), &[]),
    site(0x2d_88a0, 107, 0x0e83_89dc_7e44_9b02, body!(monitor::destroy), &[0x2d_88dc]),
    site(0x2d_8910, 74, 0x5772_6135_1436_0e31, body!(monitor::reserve), &[0x2d_8932, 0x2d_893f]),
    site(0x2d_8990, 60, 0x5038_583a_182b_98eb, body!(monitor::create), &[0x2d_899f]),
    site(0x2d_8e70, 114, 0x7d44_5350_e34e_0999, body!(ostream::destroy), &[0x2d_8eb4, 0x2d_8ecb]),
    site(0x2d_8ef0, 24, 0x0c9e_1f63_4d5b_a8ae, body!(ostream::put_byte), &[0x2d_8f02]),
    site(0x2d_8f10, 66, 0xbb90_7890_7e13_4102, body!(ostream::put_string), &[0x2d_8f29, 0x2d_8f33, 0x2d_8f4a]),
    site(0x2d_8f60, 79, 0xda1a_fcdf_20da_41d9, body!(ostream::put_signed), &[0x2d_8f84, 0x2d_8f93, 0x2d_8fa1]),
    site(0x2d_8fb0, 79, 0xac5b_5568_4508_929c, body!(ostream::put_unsigned), &[0x2d_8fd4, 0x2d_8fe3, 0x2d_8ff1]),
    site(0x2d_9000, 81, 0x6e36_7829_c14e_8aab, body!(ostream::print), &[0x2d_9024, 0x2d_903a, 0x2d_9048]),
    site(0x2d_9060, 8, 0x7393_79de_8d0e_c518, body!(ostream::flush_tail), &[]),
    site(0x2d_9070, 17, 0x11a0_3dc9_6a67_1b54, body!(ostream::flush), &[0x2d_907d]),
    site(0x2d_9090, 22, 0xb711_46a9_be49_9f8d, body!(ostream::wrap), &[]),
    site(0x2d_90e0, 120, 0x6ec8_3485_40f3_625b, body!(ostream::construct_buffered), &[0x2d_911c, 0x2d_9141]),
    site(0x2d_9ce0, 67, 0xe79b_3003_9cd1_f629, body!(writer::flush_buffer), &[0x2d_9d08]),
    site(0x2d_9d30, 189, 0x188e_46ce_1379_d37a, body!(writer::write), &[0x2d_9d60, 0x2d_9d95, 0x2d_9dca]),
    site(0x2d_9e00, 61, 0xbd85_101b_43e5_17d9, body!(writer::is_ok), &[0x2d_9e14]),
    site(0x2d_9e40, 141, 0xe787_fa13_b0c0_272c, body!(writer::destroy), &[0x2d_9e71, 0x2d_9e89, 0x2d_9ea0, 0x2d_9eb6]),
    site(0x2d_9f00, 122, 0xc4a0_c33d_7468_da87, body!(writer::construct_over), &[0x2d_9f61]),
    site(0x2d_9f80, 128, 0xca6d_437b_9570_6e98, body!(writer::construct), &[0x2d_9fde]),
    site(0x37_8aa0, 42, 0x25c1_af7c_b30f_d502, body!(serializable::initialise_pool), &[0x37_8abe, 0x37_8ac8]),
    site(0x37_8ad0, 21, 0x1eec_61c5_1a73_d574, body!(serializable::register_pool), &[]),
    site(0x37_8b10, 21, 0x5f66_52fb_1572_2acc, body!(monitor::register), &[]),
];

impl M<'_> {
    /// The five instructions at `entry` that link an unwind frame: state -1,
    /// the handler and `fs:[0]`.
    pub(super) fn link_unwind(&mut self, entry: u32, handler: u32) -> R {
        self.push(entry, u32::MAX)?;
        self.push(entry + 2, handler)?;
        self.c.eax = self.r32(entry + 7, self.c.fs_base)?;
        self.push(entry + 0xd, self.c.eax)?;
        self.w32(entry + 0xe, self.c.fs_base, self.c.esp)
    }

    /// `inc word [at]` and `dec word [at]`, returning nothing but flags.
    pub(super) fn step_word(&mut self, pc: u32, at: u32, up: bool) -> R {
        let old = self.r16(pc, at)?;
        let new = self.step16(old, up);
        self.w16(pc, at, new)
    }

    /// `or byte [at], imm` and `and byte [at], imm`.
    fn mask_byte(&mut self, pc: u32, at: u32, keep: u8, set: u8) -> R {
        let value = self.r8(pc, at)? & keep | set;
        self.w8(pc, at, value)?;
        self.test8(value);
        Ok(())
    }
}

/// Drops the reference ESI holds, from the `dec word` at `pc`. `None` when
/// others remain; otherwise the last-reference check is called.
fn release(m: &mut M, pc: u32) -> R<Option<runtime::TransferAbi>> {
    let count = m.c.esi.wrapping_add(6);
    m.step_word(pc, count, false)?;
    let left = m.r16(pc + 4, count)?;
    m.cmp16(left, 0);
    if !m.zero_flag() {
        return Ok(None);
    }
    m.push(pc + 0xb, m.c.esi)?;
    m.call(pc + 0xc, 0x27_9740, pc + 0x11).map(Some)
}

/// After the check, from its `add esp, 4` at `pc`: keep a shared object alive
/// or call its deleting destructor, which returns to `pc + 17h`.
fn released(m: &mut M, pc: u32) -> R<Option<runtime::TransferAbi>> {
    m.c.esp = m.add(m.c.esp, 4);
    if m.test8(m.c.eax as u8) {
        m.w16(pc + 7, m.c.esi.wrapping_add(6), 1)?;
        return Ok(None);
    }
    m.c.eax = m.r32(pc + 0xf, m.c.esi)?;
    m.push(pc + 0x11, 1)?;
    m.c.ecx = m.c.esi;
    m.call_slot(pc + 0x15, m.c.eax, 0, pc + 0x17).map(Some)
}
