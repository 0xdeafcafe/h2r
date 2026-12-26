//! Per-point verification: what a hook point expects to find at its
//! address in the user's image, checked when the plan is installed, so a
//! wrong address fails with the point's name instead of hooking the
//! middle of some other function (docs/hooking/hooks/feature-engine.md,
//! "Point shapes").
//!
//! A shape is a few encoding facts about x86 code, never the image's
//! bytes: "a return or padding comes right before it" (a function start),
//! "it is a call", "it opens a stack frame". The check reads the user's
//! image at run time.
//!
//! By default every function point (any signature but [`Sig::Site`]) must
//! start a function, and a site is not checked. [`DECLARED`] overrides
//! that per point: stronger shapes for sites that are calls, and the
//! function points that do not follow a return or padding in the image
//! (entries reached by falling through or after a call that does not
//! return), with what they do have.
//! `crates/engine/engine/tests/point_shapes.rs` checks every point
//! against the user's XBE.

use crate::points::{self, Point, Sig, ui_render};

/// One fact about the code at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// The byte before is a `ret`, `int3` or `nop`, or the three before
    /// are a `ret imm16`: the address starts a function.
    Boundary,
    /// Saves two callee-saved registers after the preceding tail jump.
    SaveEbxEsi,
    SaveEsiEdi,
    /// It opens a stack frame: `push ebp; mov ebp, esp`.
    Frame,
    /// A two-byte alignment no-op: `mov edi, edi`.
    MovEdiEdi,
    /// It is a `call rel32`.
    DirectCall,
    /// It is a `call r/m32` (`FF /2`).
    IndirectCall,
}

const RET: u8 = 0xc3;
const RET_IMM16: u8 = 0xc2;
const INT3: u8 = 0xcc;
const NOP: u8 = 0x90;
const PUSH_EBP: u8 = 0x55;
const MOV_R32_RM32: u8 = 0x8b;
/// `mod 11, reg ebp, rm esp`: the ModR/M byte of `mov ebp, esp`.
const MODRM_EBP_ESP: u8 = 0xec;
/// `mod 11, reg edi, rm edi`.
const MODRM_EDI_EDI: u8 = 0xff;
const CALL_REL32: u8 = 0xe8;
const GROUP_5: u8 = 0xff;

/// Bytes read before and from the address.
pub const BEFORE: usize = 3;
pub const AT: usize = 3;

impl Check {
    pub fn describe(self) -> &'static str {
        match self {
            Check::Boundary => "a function start (a return or padding before it)",
            Check::SaveEbxEsi => "push ebx; push esi",
            Check::SaveEsiEdi => "push esi; push edi",
            Check::Frame => "a frame prologue (push ebp; mov ebp, esp)",
            Check::MovEdiEdi => "a two-byte alignment instruction (mov edi, edi)",
            Check::DirectCall => "a call rel32",
            Check::IndirectCall => "an indirect call",
        }
    }

    /// Whether it holds, given the [`BEFORE`] bytes before the address and
    /// the [`AT`] bytes from it.
    pub fn holds(self, before: &[u8; BEFORE], at: &[u8; AT]) -> bool {
        match self {
            Check::Boundary => {
                matches!(before[BEFORE - 1], RET | INT3 | NOP) || before[0] == RET_IMM16
            }
            Check::SaveEbxEsi => at[..2] == [0x53, 0x56],
            Check::SaveEsiEdi => at[..2] == [0x56, 0x57],
            Check::Frame => *at == [PUSH_EBP, MOV_R32_RM32, MODRM_EBP_ESP],
            Check::MovEdiEdi => at[..2] == [MOV_R32_RM32, MODRM_EDI_EDI],
            Check::DirectCall => at[0] == CALL_REL32,
            Check::IndirectCall => at[0] == GROUP_5 && (at[1] >> 3) & 7 == 2,
        }
    }
}

use Check::{Boundary, DirectCall, Frame, IndirectCall};

// These USB entries follow jumps rather than returns or padding.
pub const XID_CLEAR_INPUT_STALL_COMPLETE: Point = Point::new(
    "xid_clearinputstallcomplete",
    0x0040_a353,
    Sig::Opaque,
    "docs/recompiler/emit/retired-xbox.md",
);
pub const XID_OUTPUT_COMPLETE: Point = Point::new(
    "xid_foutputcomplete1",
    0x0040_a453,
    Sig::Opaque,
    "docs/recompiler/emit/retired-xbox.md",
);
pub const USB_FIND_CHILD: Point = Point::new(
    "findchild",
    0x0040_b395,
    Sig::Opaque,
    "docs/recompiler/emit/retired-xbox.md",
);
pub const USB_REMOVE_COMPLETE: Point = Point::new(
    "remove_complete",
    0x0040_c4e6,
    Sig::Opaque,
    "docs/recompiler/emit/retired-xbox.md",
);

/// Points whose shape is not the default. An empty list means unchecked:
/// the point is not where the default says, and nothing stronger holds.
pub static DECLARED: &[(&Point, &[Check])] = &[
    (&XID_CLEAR_INPUT_STALL_COMPLETE, &[Check::SaveEbxEsi]),
    (&XID_OUTPUT_COMPLETE, &[Check::SaveEsiEdi]),
    (&USB_FIND_CHILD, &[Check::DirectCall]),
    (&USB_REMOVE_COMPLETE, &[Check::SaveEbxEsi]),
    // The alternate record loop entry shares the sphere query's live frame.
    (&points::COLLISION_SPHERE_RECORDS, &[Check::MovEdiEdi]),
    // Function points the image does not reach from a return or padding.
    (&points::CONTROLS_ROW_CHOSEN, &[Frame]),
    (&points::LOBBY_START_STATE, &[Frame]),
    // Directly called at 0x232ccc and 0x25125c, after the preceding
    // function ends in a tail jump at 0x199e37.
    (&points::PARTY_LEAVE, &[Frame]),
    (&points::CAMPAIGN_CHECKPOINT_POLL, &[Frame]),
    (&points::AI_DIALOGUE_ENQUEUE, &[]),
    (&points::AI_SPAWN_AT_SQUAD_START, &[]),
    (&points::LIGHT_EXTRA_CASTER, &[]),
    (&points::CRT_FMOD, &[]),
    (&points::MAP_SCREEN_FREE, &[]),
    (&points::PLAYER_PICKUP_SCAN, &[]),
    (&points::LOBBY_MODE_SET, &[]),
    // After the preceding function's jump table (its last entry's address
    // bytes come right before).
    (&points::SIM_EVENT_GENERATE, &[]),
    (&points::GAME_SETUP_EVENT, &[]),
    (&points::WEAPON_UPDATE, &[]),
    // `272020`'s jump table (0x2726e4..0x272700, seven entries) comes right before.
    (&points::AI_PATH_RECORD_AT, &[]),
    // 0xd50e0..0xd50d8, 0x211773..0x21179e and 0x35875..0x35881 are the
    // last entries of the previous functions' jump tables.
    (&points::DAMAGE_BLOCK_ELEMENT, &[]),
    (&points::OBJECT_FILTER, &[]),
    (&points::SWIZZLE_PAIR, &[]),
    // `ui_language` (`mov eax, [0x47ff38]`) follows the preceding function's
    // jump table (its last entries, 0x11caa5..0x11cadc, come right before).
    (&points::UI_LANGUAGE, &[]),
    // `hud_seats_update` follows the previous function's tail jump at
    // 0x1391e8 (`jmp 0x13ac30`); it opens with `push ebx; push esi; push edi`.
    (&points::HUD_SEATS_UPDATE, &[]),
    // The creature query after-step (`mov ecx, [0x4e0300]`) follows the previous
    // function's jump table (0x1195ac..0x1195c0, five entries).
    (&points::CREATURE_QUERY_AFTER, &[]),
    // After the previous function's tail jump at 0x2c521f (`jmp 0x22e391`).
    (&points::UI_LOADING_WIDGET_INIT, &[Frame]),
    // After the previous function's tail jump at 0x2c52e2 (`jmp 0x28950`).
    (&points::UI_LOADING_PROGRESS, &[Frame]),
    // After a `jmp $` (eb fe).
    (&points::UI_ATTRACT_TIMER, &[Frame]),
    // A vtable slot body (0x45c948 +0x48) right after the previous
    // function's tail jump at 0x2c022b; it opens with push ecx.
    (&points::TERRITORIES_TICK, &[]),
    // Sites that are calls.
    (&points::OBJECT_RECORD_APPEND, &[DirectCall]),
    (&points::TRANSPARENT_GEOMETRY_ENTRY, &[DirectCall]),
    (&ui_render::MODEL_VIEW_CALL, &[DirectCall]),
    (&ui_render::MODEL_GEOMETRY_CALL, &[DirectCall]),
    (&ui_render::ITEM_CALL, &[IndirectCall]),
];

/// The checks `point` must pass at its address.
pub fn expected(point: &Point) -> &'static [Check] {
    if let Some((_, checks)) = DECLARED
        .iter()
        .find(|(p, _)| p.name == point.name && p.base == point.base)
    {
        return checks;
    }
    match point.sig {
        Sig::Site => &[],
        Sig::Opaque | Sig::Fn { .. } => &[Boundary],
    }
}

/// What the image has at a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to check.
    Unchecked,
    Holds,
    /// The bytes did not read (not an image, or not mapped readable).
    Unreadable,
    /// A check failed: the point's name, its address, what was expected
    /// and what is there.
    Mismatch(String),
}

/// Checks `point` at `addr` (its address in this image) with `read`,
/// which fills a buffer from guest memory and says whether it could.
pub fn verify(point: &Point, addr: u32, read: &dyn Fn(u32, &mut [u8]) -> bool) -> Verdict {
    let checks = expected(point);
    if checks.is_empty() {
        return Verdict::Unchecked;
    }
    let mut before = [0u8; BEFORE];
    let mut at = [0u8; AT];
    if !read(addr.wrapping_sub(BEFORE as u32), &mut before) || !read(addr, &mut at) {
        return Verdict::Unreadable;
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|c| !c.holds(&before, &at))
        .map(|c| c.describe())
        .collect();
    if failed.is_empty() {
        return Verdict::Holds;
    }
    Verdict::Mismatch(format!(
        "{} ({addr:#010x}) is not {}: the image has {before:02x?} before it and {at:02x?} at it",
        point.name,
        failed.join(" or ")
    ))
}

/// Bytes read before an address to find a call that ends there: the
/// longest call, `FF /2` with a SIB byte and a 32-bit displacement.
pub const CALL_BEFORE: usize = 7;

/// Length of an `FF /2` call whose ModR/M byte is `modrm` and whose SIB
/// byte, when it has one, is `sib`.
fn indirect_call_len(modrm: u8, sib: Option<u8>) -> Option<usize> {
    let (md, rm) = (modrm >> 6, modrm & 7);
    let sib_base = || sib.map(|s| s & 7);
    Some(match (md, rm) {
        (3, _) => 2,
        (0, 4) if sib_base()? == 5 => 7,
        (0, 4) => 3,
        (0, 5) => 6,
        (0, _) => 2,
        (1, 4) => 4,
        (1, _) => 3,
        (2, 4) => 7,
        _ => 6,
    })
}

/// Whether a call instruction ends exactly where `before` (the
/// [`CALL_BEFORE`] bytes before an address) ends: a `call rel32` (`E8`) or
/// a `call r/m32` (`FF /2`) of any addressing form. The address is then
/// the call's continuation, if the bytes are one instruction; the caller
/// pairs this with the image's resume table, which holds every call's
/// continuation, so bytes that only look like a call are not enough.
pub fn call_ends_at(before: &[u8; CALL_BEFORE]) -> bool {
    if before[CALL_BEFORE - 5] == CALL_REL32 {
        return true;
    }
    [2usize, 3, 4, 6, 7].into_iter().any(|len| {
        let at = CALL_BEFORE - len;
        let modrm = before[at + 1];
        before[at] == GROUP_5
            && (modrm >> 3) & 7 == 2
            && indirect_call_len(modrm, before.get(at + 2).copied()) == Some(len)
    })
}

/// Why `point` cannot be hooked at `addr` when that address is a resume of
/// the image (`Dispatch::has_resume`) and a call ends there: a return is
/// routed to the resume table first, which resumes the caller's generated
/// code without consulting an override, so a hook on a call's
/// continuation never runs. `None` when no call ends at `addr`, or the
/// bytes do not read. Only [`Sig::Site`] points are asked: a function
/// entry that is also a continuation still runs its hooks when called.
pub fn continuation(point: &Point, addr: u32, read: &dyn Fn(u32, &mut [u8]) -> bool) -> Option<String> {
    if !matches!(point.sig, Sig::Site) {
        return None;
    }
    let mut before = [0u8; CALL_BEFORE];
    if !read(addr.wrapping_sub(CALL_BEFORE as u32), &mut before) || !call_ends_at(&before) {
        return None;
    }
    Some(format!(
        "{} ({addr:#010x}) is a call's continuation: a return resumes the caller's code there and never runs a hook; \
         move the site to the next instruction reached by falling through (docs/hooking/hooks/feature-engine.md, \"Version key\")",
        point.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic image: `code` at `base`, nothing else.
    fn reader(base: u32, code: &'static [u8]) -> impl Fn(u32, &mut [u8]) -> bool {
        move |addr: u32, buf: &mut [u8]| {
            let Some(off) = addr.checked_sub(base).map(|o| o as usize) else {
                return false;
            };
            match code.get(off..off + buf.len()) {
                Some(b) => {
                    buf.copy_from_slice(b);
                    true
                }
                None => false,
            }
        }
    }

    const FN_POINT: Point = Point::new("TEST_FN", 0x1003, Sig::Opaque, "docs/x.md");
    const SITE: Point = Point::new("TEST_SITE", 0x1003, Sig::Site, "docs/x.md");

    #[test]
    fn a_function_point_must_follow_a_return_or_padding() {
        // ret; push ebp; mov ebp, esp
        let image = reader(0x1000, &[0x00, 0x00, 0xc3, 0x55, 0x8b, 0xec]);
        assert_eq!(verify(&FN_POINT, 0x1003, &image), Verdict::Holds);
        // int3 padding
        let image = reader(0x1000, &[0xcc, 0xcc, 0xcc, 0x53, 0x56, 0x57]);
        assert_eq!(verify(&FN_POINT, 0x1003, &image), Verdict::Holds);
        // ret 8, then the function
        let image = reader(0x1000, &[0xc2, 0x08, 0x00, 0x53, 0x56, 0x57]);
        assert_eq!(verify(&FN_POINT, 0x1003, &image), Verdict::Holds);
        // The middle of an instruction stream: named, with what is there.
        let image = reader(0x1000, &[0x8b, 0x45, 0x08, 0x50, 0xe8, 0x00]);
        let Verdict::Mismatch(why) = verify(&FN_POINT, 0x1003, &image) else {
            panic!("a mid-function address passed");
        };
        assert!(why.starts_with("TEST_FN (0x00001003) is not a function start"), "{why}");
    }

    #[test]
    fn sites_are_unchecked_unless_declared_and_unreadable_code_is_not_a_mismatch() {
        let image = reader(0x1000, &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(verify(&SITE, 0x1003, &image), Verdict::Unchecked);
        let nothing = reader(0x9000, &[]);
        assert_eq!(verify(&FN_POINT, 0x1003, &nothing), Verdict::Unreadable);
    }

    #[test]
    fn call_shapes_read_the_opcode() {
        let at = |b: [u8; 3]| b;
        assert!(Check::DirectCall.holds(&[0; 3], &at([0xe8, 0x10, 0x00])));
        assert!(!Check::DirectCall.holds(&[0; 3], &at([0xff, 0x50, 0x10])));
        // call [eax+0x10] is FF /2; jmp [eax+0x10] is FF /4.
        assert!(Check::IndirectCall.holds(&[0; 3], &at([0xff, 0x50, 0x10])));
        assert!(!Check::IndirectCall.holds(&[0; 3], &at([0xff, 0x60, 0x10])));
        assert!(Check::Frame.holds(&[0; 3], &at([0x55, 0x8b, 0xec])));
    }

    #[test]
    fn a_call_ending_at_the_address_is_found_in_every_form() {
        // Padding first, then the call's bytes, ending at the address.
        let ends = |call: &[u8]| {
            let mut before = [0x90u8; CALL_BEFORE];
            before[CALL_BEFORE - call.len()..].copy_from_slice(call);
            call_ends_at(&before)
        };
        assert!(ends(&[0xe8, 0x10, 0x20, 0x30, 0x40])); // call rel32
        assert!(ends(&[0xff, 0xd0])); // call eax
        assert!(ends(&[0xff, 0x10])); // call [eax]
        assert!(ends(&[0xff, 0x50, 0x10])); // call [eax+0x10]
        assert!(ends(&[0xff, 0x14, 0x24])); // call [esp]
        assert!(ends(&[0xff, 0x54, 0x24, 0x08])); // call [esp+8]
        assert!(ends(&[0xff, 0x15, 0x10, 0x20, 0x30, 0x40])); // call [abs32]
        assert!(ends(&[0xff, 0x90, 0x10, 0x20, 0x30, 0x40])); // call [eax+disp32]
        assert!(ends(&[0xff, 0x94, 0x24, 0x10, 0x20, 0x30, 0x40])); // call [esp+disp32]
        assert!(ends(&[0xff, 0x14, 0x85, 0x10, 0x20, 0x30, 0x40])); // call [eax*4+disp32]

        assert!(!ends(&[0x8b, 0x44, 0x24, 0x08])); // mov eax, [esp+8]
        assert!(!ends(&[0xff, 0x60, 0x10])); // jmp [eax+0x10] is FF /4
        assert!(!ends(&[0xe9, 0x10, 0x20, 0x30, 0x40])); // jmp rel32
        // call [eax+0x10] whose last byte is not where the address is.
        assert!(!ends(&[0xff, 0x50, 0x10, 0x90]));
    }

    #[test]
    fn a_site_after_a_call_is_a_continuation_and_a_function_is_not() {
        // call rel32, then the site.
        let image = reader(0x0ffe, &[0x90, 0x90, 0xe8, 0x01, 0x02, 0x03, 0x04, 0x8b]);
        let why = continuation(&SITE, 0x1005, &image).expect("a site after a call");
        assert!(why.starts_with("TEST_SITE (0x00001005) is a call's continuation"), "{why}");
        assert_eq!(continuation(&FN_POINT, 0x1005, &image), None);
        // A mov ends at the site, not a call.
        let image = reader(0x0ffe, &[0x90, 0x90, 0x90, 0x90, 0x8b, 0x44, 0x24, 0x08]);
        assert_eq!(continuation(&SITE, 0x1006, &image), None);
        assert_eq!(continuation(&SITE, 0x1005, &reader(0x9000, &[])), None);
    }

    #[test]
    fn party_leave_entry_has_a_frame_after_a_tail_jump() {
        let addr = points::PARTY_LEAVE.base;
        // Synthetic jmp rel32, then push ebp; mov ebp, esp.
        let image = reader(addr - 5, &[0xe9, 0x11, 0x22, 0x33, 0x44, 0x55, 0x8b, 0xec]);
        assert_eq!(verify(&points::PARTY_LEAVE, addr, &image), Verdict::Holds);

        let image = reader(addr - 5, &[0xe9, 0x11, 0x22, 0x33, 0x44, 0x53, 0x56, 0x57]);
        assert!(matches!(verify(&points::PARTY_LEAVE, addr, &image), Verdict::Mismatch(_)));
    }

    #[test]
    fn sphere_records_enter_at_the_alignment_instruction() {
        let point = &points::COLLISION_SPHERE_RECORDS;
        let read = reader(point.base - 3, &[0x01, 0x02, 0x03, 0x8b, 0xff, 0x90]);
        assert_eq!(verify(point, point.base, &read), Verdict::Holds);
        let read = reader(point.base - 3, &[0x01, 0x02, 0x90, 0x8b, 0xfe, 0x90]);
        assert!(matches!(verify(point, point.base, &read), Verdict::Mismatch(_)));
    }

    #[test]
    fn declared_points_override_the_default() {
        assert_eq!(expected(&points::CRT_FMOD), &[] as &[Check]);
        assert_eq!(expected(&points::CONTROLS_ROW_CHOSEN), &[Frame]);
        assert_eq!(expected(&points::GAME_TICK), &[Boundary]);
        assert_eq!(expected(&ui_render::ITEM_CALL), &[IndirectCall]);
        assert_eq!(expected(&ui_render::ITEM_RETURN), &[] as &[Check]);
        for (p, _) in DECLARED {
            assert!(
                DECLARED.iter().filter(|(q, _)| q.name == p.name).count() == 1,
                "{} declared twice",
                p.name
            );
        }
    }
}
