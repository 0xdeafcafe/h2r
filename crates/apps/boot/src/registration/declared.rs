//! The library entries the host answers without a hook point: the
//! `declared` set of the lift's library cuts (docs/recompiler/emit/lift-pruning.md,
//! "Library cuts"). Each address counts only while its library (XOnline,
//! XNet) is cut, so the set changes nothing for a library that stays.
//!
//! Audited against the prune report's `inbound` rows for XOnline and XNet:
//! with these answered, the only rows left are edges between the two
//! libraries and a D3D body, which go once those are cut.


/// Words in the `.XTLID` section, the XDK's library table: it lists XNet
/// API entries for the certification tools, and no title code reads it, so
/// each word is no entry into XNet.
pub(super) const XTLID_WORDS: [u32; 21] = [
    0x003c_d0aa, 0x003c_d0b5, 0x003c_d125, 0x003c_d13c, 0x003c_d1f7, 0x003c_d206, 0x003c_d21c, 0x003c_d245,
    0x003c_d263, 0x003c_d316, 0x003c_d370, 0x003c_d5a8, 0x003c_e01e, 0x003c_f8ae, 0x003c_f8fc, 0x003c_f9d6,
    0x003c_fa8d, 0x003c_fb30, 0x003c_fbdc, 0x003c_fc76, 0x003c_fce0,
];

/// Functions of XOnline and XNet that a data word lands in by coincidence:
/// the word sits in a table of numbers (hash and S-box constants and sample
/// data in `.rdata`, DOLBY, WMADEC and BINK; the `0x..fffe` series in
/// XON_RD) and equals an instruction address in the function. Each is the
/// owner of the interior address the word names. No code reads those words
/// as pointers.
pub(super) const COINCIDENT_OWNERS: [u32; 15] = [
    0x003b_3525, 0x003b_699d, 0x003b_71e4, 0x003b_7e92, 0x003c_002a, 0x003c_8c26, 0x003d_14be, 0x003d_c62c,
    0x003b_fe71, 0x003c_02af, 0x003c_04ed, 0x003d_00de, 0x003c_ff82, 0x003d_0003, 0x003d_ffcc,
];

/// The code pointers in `XON_RD` (`0x56ade0`, 8,616 bytes), XOnline's own
/// read-only data: the message and handler tables its functions index. Each
/// word lands on a function of XOnline. The words are read only by XOnline
/// code: no code outside the library names an address in the section (the
/// five `.text` byte runs that hold one are the displacement of a `call`,
/// not an operand), and the 51 `.data` words that point into it lie in
/// `0x4653c0..0x466d50`, which only XOnline names. They cannot be marked as
/// the section's own (`Library::data`) for that reason; they are declared
/// instead, and count only while XOnline is cut.
pub(super) const XON_RD_WORDS: [u32; 21] = [
    0x003b_c2e1, 0x003b_c77a, 0x003b_c8a6, 0x003b_caa1, 0x003b_d2c8, 0x003b_d402, 0x003b_d5bc, 0x003b_d60e,
    0x003b_d660, 0x003b_d6b2, 0x003b_d973, 0x003b_da51, 0x003b_db6c, 0x003b_dcef, 0x003b_df6b, 0x003b_e3d9,
    0x003b_e58d, 0x003b_e9ed, 0x003b_ebd8, 0x003b_ebf2, 0x003b_ec3c,
];

#[cfg(test)]
use std::collections::BTreeSet;

/// Every entry address the host answers, for [`emit::pruned::Replaced::declared`]:
///
/// - each `live_hle::entries::ENTRIES` address and each
///   `live_hle::LIBRARY_ANSWERS` address: the Live boundary installs a
///   runtime override there (`live_hle::register_entries`, in every boot),
///   so a call lands in Rust;
/// - the `.XTLID` words, the `XON_RD` words and the coincident data words
///   above, which no call reaches.
#[cfg(test)]
pub(super) fn declared() -> BTreeSet<u32> {
    live_hle::entries::ENTRIES
        .iter()
        .map(|e| e.va)
        .chain(live_hle::LIBRARY_ANSWERS.iter().map(|&(va, _)| va))
        .chain(XTLID_WORDS)
        .chain(XON_RD_WORDS)
        .chain(COINCIDENT_OWNERS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_live_entry_is_declared() {
        let declared = declared();
        for e in live_hle::entries::ENTRIES {
            assert!(declared.contains(&e.va), "{} ({:#010x})", e.name, e.va);
        }
        for &(va, name) in live_hle::LIBRARY_ANSWERS {
            assert!(declared.contains(&va), "{name} ({va:#010x})");
        }
    }

    #[test]
    fn the_data_lists_name_library_code() {
        // XOnline starts at `0x3a0620`, XNet ends at `0x3e0400`.
        for a in XTLID_WORDS.iter().chain(&COINCIDENT_OWNERS).chain(&XON_RD_WORDS) {
            assert!((0x003a_0620..0x003e_0400).contains(a), "{a:#010x}");
        }
    }
}
