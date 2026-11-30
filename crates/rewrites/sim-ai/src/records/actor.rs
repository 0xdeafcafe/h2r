//! One actor datum (`[0x4f55f0]`, stored at `1dfb22`).
//!
//! Blocks: `meta` `0x000..0x090`, `stack` `..0x1c4`, `impulses` `..0x200`,
//! `state` and `target` `..0x4c0`, `look` `..0x640`, `movement` `..0x700`,
//! `firing` `..0x800`, `control` and `script` `..0x888`. Lane 1 owns `meta`
//! and `control`; each other lane adds its block's fields here, at the retail
//! offset, named for what they do when it is known and `o<offset>` when the
//! function that reads one does not say.

use guest_layout::RecordImage;

/// Where the behaviour layers start in the record.
pub const STACK: usize = 0x90;
/// Bytes of one behaviour layer.
pub const LAYER: usize = 0x40;

guest_layout::record! {
    /// One actor datum, `0x888` bytes with the salt word.
    pub struct Actor: 0x888, storage = bytes, salt_bytes = 2 {
        o4 @ 0x4: i16,
        /// Set while the actor takes the full update this tick (`1e35f0`, `1e34e0`).
        updating @ 0x6: u8,
        /// Read by `1e35f0` with `other` (`+0x1c`): both set sends the actor to the other-object path.
        o7 @ 0x7: u8,
        /// Set by the teardown, cleared by the unit control (`1e4390`).
        o8 @ 0x8: u8,
        /// The actor is active; `1e46c0` passes over a clear actor.
        active @ 0x9: u8,
        /// A flag `1e1a00` picks its release by.
        oa @ 0xa: u8,
        /// Set: the unit-less path of `1e2f50`.
        flag_d @ 0xd: u8,
        /// The game tick the actor went inactive (`1e35f0`).
        inactive_since @ 0x10: u32,
        /// The driven unit (object handle).
        unit @ 0x18: u32,
        /// A second object handle `1e2f50` uses when `unit` is none (a swarm).
        other @ 0x1c: u32,
        /// Team index.
        team @ 0x24: i16,
        /// Squad handle.
        squad @ 0x30: u32,
        /// The squad handle the actor kept (`1e35f0` copies `+0x30`).
        squad_kept @ 0x34: u32,
        /// Compared with `[0x4686c4]` (`1e35f0`).
        o3e @ 0x3e: i16,
        /// Result of `26c120` (`1e3790`).
        notice_a @ 0x40: u8,
        /// Ticks counted up by `1e3790`.
        counter_a @ 0x42: i16,
        /// Second result of `1e3790`.
        notice_b @ 0x44: u8,
        /// Second counter of `1e3790`.
        counter_b @ 0x46: i16,
        /// Picked for the full update this tick.
        selected @ 0x48: u8,
        /// The character tag datum.
        character @ 0x54: u32,
        /// The first of the actor's prop references, none when it has none (`1e1a00`).
        prop_refs @ 0x58: u32,
        /// The eight slots of prop references the actor keeps (`25c570`).
        slots_5c @ 0x5c: [u32; 8],
        /// The clump handle (`1e2a90` counts on it).
        clump @ 0x7c: u32,
        /// The next actor of the actor's clump, none at the end (`1c89b0`).
        next_in_clump @ 0x80: u32,
        /// Positive: the actor gets the full update.
        update_level @ 0x84: i16,
        /// A level beside `update_level` (`1e2a90` wants 3 or more).
        level2 @ 0x86: i16,
        /// The dword `1e4500` clears beside the level.
        o88 @ 0x88: u32,
        /// The top behaviour layer; layers are `STACK + LAYER * i`.
        stack_top @ 0x190: i16,
        /// The first of the actor's joint references: four of twelve bytes, a flag word, a slot
        /// word and a joint handle (`1e1a00`).
        joint_refs @ 0x194: [u8; 0x30],
        /// A byte `25bcb0` and `25bcf0` clear.
        o223 @ 0x223: u8,
        o225 @ 0x225: u8,
        /// The actor's position (`1ca2d0`).
        o238 @ 0x238: [f32; 3],
        /// The location `1e1500` finds for the actor: leaf (none), cluster, bsp.
        o250 @ 0x250: u32,
        o254 @ 0x254: i16,
        o256 @ 0x256: i16,
        o265 @ 0x265: u8,
        o266 @ 0x266: u8,
        /// A byte `25da40` tests.
        o267 @ 0x267: u8,
        o268 @ 0x268: u8,
        /// A byte `265d30` tests: the actor's target is held by a reference (`+0x26c`).
        o269 @ 0x269: u8,
        /// The target prop reference (`1e2570` tests it for none).
        o26c @ 0x26c: u32,
        o274 @ 0x274: u32,
        o278 @ 0x278: u8,
        o28c @ 0x28c: u32,
        facing_a @ 0x290: [f32; 3],
        facing_b @ 0x29c: [f32; 3],
        facing_c @ 0x2a8: [f32; 3],
        o2e8 @ 0x2e8: u32,
        o2ec @ 0x2ec: i16,
        o2ee @ 0x2ee: i16,
        o2f0 @ 0x2f0: u8,
        o2f2 @ 0x2f2: u16,
        o2f4 @ 0x2f4: u16,
        o300 @ 0x300: u32,
        o304 @ 0x304: u16,
        o306 @ 0x306: i16,
        /// The tick `1e2570` last told the unit of damage.
        o308 @ 0x308: u32,
        /// `264940`: whether a unit's driver faces the actor (`+0x30c`), a word it clears (`+0x30e`) and
        /// the player slot index it found (`+0x310`).
        o30c @ 0x30c: u8,
        o30e @ 0x30e: u16,
        o310 @ 0x310: u16,
        /// The damage `1e2570` has added up.
        o318 @ 0x318: f32,
        /// The player slot `1e2570` last noted, none (-1) or a slot index.
        o31c @ 0x31c: i16,
        /// Ticks `1e2570` adds when it notes a player.
        o31e @ 0x31e: i16,
        o32c @ 0x32c: u32,
        o338 @ 0x338: u32,
        o344 @ 0x344: u32,
        /// A byte `265d30` tests for the target's bonus.
        o354 @ 0x354: u8,
        o358 @ 0x358: u16,
        o35a @ 0x35a: u16,
        o35c @ 0x35c: u8,
        o35e @ 0x35e: u8,
        /// The object `265050` reports.
        o360 @ 0x360: u32,
        /// The object that holds the reported object (`265050`), none when it has none.
        o364 @ 0x364: u32,
        o368 @ 0x368: u32,
        /// The bits of the definition's float `265050` kept.
        o36c @ 0x36c: u32,
        /// A float `265050` compares a reference's `+0x28` with.
        o394 @ 0x394: f32,
        o3b0 @ 0x3b0: i16,
        o3b4 @ 0x3b4: u32,
        o3b8 @ 0x3b8: u8,
        o3cc @ 0x3cc: u32,
        o3f4 @ 0x3f4: u32,
        o3f8 @ 0x3f8: u32,
        o3fc @ 0x3fc: u16,
        o402 @ 0x402: [u8; 24],
        o41c @ 0x41c: [u8; 0x34],
        o450 @ 0x450: u32,
        o454 @ 0x454: u16,
        o456 @ 0x456: [u8; 0x56],
        o4ac @ 0x4ac: u16,
        /// A handle at `+0x4b8`; its high half is the word `1e22d0` tests bit 15 of.
        o4b8 @ 0x4b8: u32,
        o4c8 @ 0x4c8: u32,
        o4e4 @ 0x4e4: u32,
        o4fc @ 0x4fc: u32,
        o504 @ 0x504: u16,
        o506 @ 0x506: u8,
        o50c @ 0x50c: u8,
        o5ac @ 0x5ac: u32,
        o5b0 @ 0x5b0: i16,
        o5b4 @ 0x5b4: u16,
        o5b6 @ 0x5b6: u16,
        o684 @ 0x684: i16,
        o686 @ 0x686: i16,
        o688 @ 0x688: u16,
        o68c @ 0x68c: u32,
        o6a0 @ 0x6a0: u16,
        o6a4 @ 0x6a4: u32,
        o6b0 @ 0x6b0: u16,
        o6b4 @ 0x6b4: u32,
        /// The ticks the damage pulse `1e2570` started runs for.
        o6ce @ 0x6ce: u16,
        /// A word `1ca2d0` tests for zero.
        o6fe @ 0x6fe: i16,
        o722 @ 0x722: i16,
        o724 @ 0x724: u32,
        o764 @ 0x764: f32,
        o7e0 @ 0x7e0: u32,
        /// Set from a notice's bit 8 (`1e4570`, lane 9).
        o224 @ 0x224: u8,
        /// Cleared when `o225` is written (`1e4650`).
        o226 @ 0x226: u8,
        /// Cleared by `1e4570`.
        o227 @ 0x227: u8,
        /// Tested by `1e3920` and `1e4290` for the target.
        o229 @ 0x229: u8,
        /// Cleared by `1e17d0` with the target reference's `+0x266`.
        o270 @ 0x270: u16,
        /// A reference `1e17d0` lets go of.
        o348 @ 0x348: u32,
        /// A float `1e3920` answers when it is not zero.
        o4cc @ 0x4cc: f32,
        /// A position record `1e3370` reads when `o50c` is set (`+0x4ec`, with a word at `+0xc`).
        o4ec @ 0x4ec: [f32; 4],
        /// Tested by `1e3370`.
        o5d0 @ 0x5d0: u8,
        /// A position `1e3370` hands out when `o5d0` is set.
        o5ec @ 0x5ec: [f32; 3],
        /// Set by `1e4220`; bit 27 of `o810` follows it.
        o6d0 @ 0x6d0: u8,
        /// A vector `1e1e50` hands out.
        o758 @ 0x758: [f32; 3],
        /// A reference `1e17d0` lets go of.
        o7e4 @ 0x7e4: u32,
        /// The tick the unit command `1e4310` last got taken.
        o7c8 @ 0x7c8: u32,
        /// A word `1e1de0` compares with 2.
        o328 @ 0x328: i16,
        /// The amount `1e28b0` set (`o3b8` is its flag).
        o3bc @ 0x3bc: f32,
        /// The direction `1e28b0` set, normalised.
        o3c0 @ 0x3c0: [f32; 3],
        /// The animation mode the unit control hands the unit (`1e4390`).
        animation_mode @ 0x7fc: u32,
        o800 @ 0x800: u32,
        o80c @ 0x80c: u16,
        o810 @ 0x810: u32,
        o814 @ 0x814: [f32; 3],
        o820 @ 0x820: f32,
        o824 @ 0x824: f32,
        control_a @ 0x828: [f32; 3],
        control_b @ 0x834: [f32; 3],
        control_c @ 0x840: [f32; 3],
        control_d @ 0x84c: [f32; 3],
        /// The command script the actor runs (`272a00`), a datum or -1.
        command_script @ 0x858: u32,
    }
}

impl Actor {
    /// The behaviour index of layer `i` (its first word).
    pub fn layer_behaviour(&self, i: i16) -> i16 {
        let at = STACK + LAYER * i as usize;
        i16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }
}
