//! `d6800`, the object's depletion (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
//! slice K), as a typed kernel. Read at its address with `h2 disasm`: the
//! stack holds the object (`+0`), the damage's owner pointer (`+1`, the
//! word `[0x467420]` for the destruction), the notify byte (`+2`) and the
//! record byte (`+3`); `ret 10h`. Nothing is left in `eax`.
//!
//! In order: the object's flag byte `+10a` bit 2 ends it when set, else is
//! set; `b8b70` (`esi` the object); the `0x34`-byte record zeroed, its flag
//! dword (`+30`) bit 10 set to the record byte's truth; the object's attach
//! word (`+d4`) told to `b58c0(word, 1)` unless it is `-1`; unless the game
//! mode (`[[0x4e6948] + 0xc]`) is 4, the damage information (`d5b60`)'s
//! sections (count `+bc`, `0x38` bytes apiece at `+c0`) whose flag byte `+4`
//! has bit 1 set each get `dae60(info, object, owner, index, record)`; unless
//! mode 4, for a body whose type byte (`+aa`) is 1 each child on its
//! sibling chain (`+10`, then `+0c`) of type 0 and with a word `+1fc` other
//! than `0xffff` gets `dbfb0` (`esi` the owner, `edi` the child, three zero
//! words); `d6a70` (the shield step) always; then, unless mode 4, for a
//! notify byte set, a parent (`+14`) whose flags word bit 12 is set and whose
//! type is 1 (bit 1 of `1 << type`): the parent's child iterator (`d0620`,
//! then `d0690` till it ends) clears a local (set to 1, in the stack slot of
//! the record byte) when an entry has a word `+14` other than `0xffff` and
//! an owner `+10` other than the object, and if the local survives the
//! parent's byte `+10b` gets bit 5 and `b7360` (`eax` the parent) runs; the
//! record's dwords `+2c` and `+2e`, if either's low half is set, go to
//! `dbc80(object, +2c, +2e)`; and when the record's byte `+30` has bit 2
//! set, outside mode 4, `b8540(object)`.
//!
//! The per-handle reads re-resolve the object table each time as retail
//! does; the body address retail kept across `b8b70` is read by handle.

use std::future::Future;

use guest_layout::Datum;

/// The game mode (`[[0x4e6948] + 0xc]`) in which no effect plays: the
/// retail value, in one place.
pub const MODE_SILENT: u8 = 4;
/// The body's flag byte `+10a`: the depletion has run (bit 2).
pub const DEPLETED: u8 = 4;
/// The section flag (`+4`) that starts the section's effect.
pub const SECTION_DEPLETES: u8 = 2;
/// The body type that owns children to tell (a unit's seat holder).
const KIND_PARENT_OWNER: u8 = 1;
/// The type test the parent must pass: `1 << type` against this mask.
const PARENT_KINDS: u32 = 2;
/// The parent's flag word bit 12, and the byte `+10b` bit set when all
/// its entries are this object.
const PARENT_FLAG_BIT: u32 = 12;
const PARENT_DONE: u8 = 0x20;
/// The record flag dword `+30`: bit 10 (the record byte), bit 2 (finish).
const RECORD_FLAG: u32 = 0x400;
const RECORD_FINISH: u8 = 4;
/// The word an unset child word holds.
const UNSET_WORD: u16 = 0xffff;

/// The reads, writes and calls the depletion makes. `object`, `child` and
/// `parent` are typed handles; the guest's encoding is the host's.
pub trait DepleteHost {
    /// The mode is [`MODE_SILENT`], read at each place retail reads it.
    fn mode_is_silent(&self) -> bool;
    /// The body's address, the `eax` an already depleted body leaves.
    fn body_address(&self, object: Datum) -> u32;
    /// The body's flag byte `+10a`.
    fn flag_byte(&self, object: Datum) -> u8;
    /// The body's flag word `+10a`.
    fn flag_word(&self, object: Datum) -> u16;
    /// Sets bits in the body's flag byte `+10a`.
    fn or_flag_byte(&mut self, object: Datum, bits: u8);
    /// Sets bits in the body's byte `+10b`.
    fn or_flag_high(&mut self, object: Datum, bits: u8);
    /// The body's type byte `+aa`.
    fn kind(&self, object: Datum) -> u8;
    /// The body's attach word `+d4`.
    fn attach_word(&self, object: Datum) -> Datum;
    /// The body's `+10`: the first child.
    fn first_child(&self, object: Datum) -> Datum;
    /// The body's `+0c`: the next sibling.
    fn next_sibling(&self, object: Datum) -> Datum;
    /// The body's `+14`: the parent.
    fn parent(&self, object: Datum) -> Datum;
    /// The body's word `+1fc`.
    fn word_1fc(&self, object: Datum) -> u16;
    /// `d5b60(object)`: the damage information, 0 for none.
    fn info(&mut self) -> u32;
    /// The information's section count (`+bc`), read each time round.
    fn count(&self, info: u32) -> i32;
    /// Byte `+4` of the information's section `index`.
    fn section_flags(&self, info: u32, index: u32) -> u8;
    /// Zeroes the record `dae60` fills.
    fn clear_record(&mut self);
    /// The record's `0x34` bytes.
    fn record(&self) -> [u8; 0x34];
    /// Writes the record's flag dword `+30`.
    fn set_record_flags(&mut self, v: u32);
    /// The iterator's owner `+10` and word `+14` after `d0690`.
    fn iter_owner(&self) -> Datum;
    fn iter_word(&self) -> u16;
    /// `b8b70(esi: object)`.
    fn announce(&mut self) -> impl Future<Output = ()> + Send;
    /// `b58c0(word, 1)`.
    fn attach(&mut self, word: Datum) -> impl Future<Output = ()> + Send;
    /// `dae60(info, object, owner, index, record)`.
    fn section_effect(&mut self, info: u32, owner: u32, index: u32) -> impl Future<Output = ()> + Send;
    /// `dbfb0(esi: owner, edi: child; 0, 0, 0)`.
    fn child_effect(&mut self, child: Datum, owner: u32) -> impl Future<Output = ()> + Send;
    /// `d6a70(edi: object)`.
    fn shield_depleted(&mut self) -> impl Future<Output = ()> + Send;
    /// `d0620(eax: parent, ebx: iterator)`.
    fn iter_begin(&mut self, parent: Datum) -> impl Future<Output = ()> + Send;
    /// `d0690(edx: iterator)`: `al` nonzero while there is an entry.
    fn iter_next(&mut self) -> impl Future<Output = bool> + Send;
    /// `b7360(eax: parent)`.
    fn parent_notice(&mut self, parent: Datum) -> impl Future<Output = ()> + Send;
    /// `dbc80(object, a, b)`.
    fn record_effect(&mut self, a: u32, b: u32) -> impl Future<Output = u32> + Send;
    /// `b8540(object)`.
    fn finish(&mut self) -> impl Future<Output = u32> + Send;
}

fn u32_at(b: &[u8; 0x34], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `d6800 (object: stack 0, owner: stack 1, notify: stack 2, record: stack
/// 3)`; `ret 10h`.
pub async fn deplete<H: DepleteHost>(host: &mut H, object: Datum, owner: u32, notify: u8, record_flag: u8) -> u32 {
    if host.flag_byte(object) & DEPLETED != 0 {
        return host.body_address(object);
    }
    host.or_flag_byte(object, DEPLETED);
    host.announce().await;
    host.clear_record();
    let flags = u32_at(&host.record(), 0x30);
    host.set_record_flags(if record_flag != 0 { flags | RECORD_FLAG } else { flags & !RECORD_FLAG });
    let attach = host.attach_word(object);
    if !attach.is_none() {
        host.attach(attach).await;
    }
    if !host.mode_is_silent() {
        let info = host.info();
        if info != 0 && host.count(info) > 0 {
            let mut index = 0u32;
            loop {
                if host.section_flags(info, index) & SECTION_DEPLETES != 0 {
                    host.section_effect(info, owner, index).await;
                }
                index += 1;
                if (index as i32) >= host.count(info) {
                    break;
                }
            }
        }
    }
    if !host.mode_is_silent() && host.kind(object) == KIND_PARENT_OWNER {
        let mut child = host.first_child(object);
        while !child.is_none() {
            if host.kind(child) == 0 && host.word_1fc(child) != UNSET_WORD {
                host.child_effect(child, owner).await;
            }
            child = host.next_sibling(child);
        }
    }
    host.shield_depleted().await;
    if !host.mode_is_silent() {
        let parent = host.parent(object);
        if !parent.is_none()
            && notify != 0
            && host.flag_word(parent) >> PARENT_FLAG_BIT & 1 != 0
            && (1u32 << (host.kind(parent) & 31)) & PARENT_KINDS != 0
        {
            let mut clear = true;
            host.iter_begin(parent).await;
            while host.iter_next().await {
                if host.iter_word() != UNSET_WORD && host.iter_owner() != object {
                    clear = false;
                }
            }
            if clear {
                host.or_flag_high(parent, PARENT_DONE);
                let parent = host.parent(object);
                host.parent_notice(parent).await;
            }
        }
    }
    let rec = host.record();
    let (a, b) = (u32_at(&rec, 0x2c), u32_at(&rec, 0x2e));
    let mut eax = a;
    if a & 0xffff != 0 || b & 0xffff != 0 {
        eax = host.record_effect(a, b).await;
    }
    if rec[0x30] & RECORD_FINISH != 0 && !host.mode_is_silent() {
        eax = host.finish().await;
    }
    eax
}

#[cfg(test)]
mod tests;
