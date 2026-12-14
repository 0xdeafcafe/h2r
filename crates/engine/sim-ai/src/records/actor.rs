//! One actor datum (`[0x4f55f0]`, stored at `1dfb22`).
//!
//! Blocks: `meta` `0x000..0x090`, `stack` `..0x1c4`, `impulses` `..0x200`,
//! `state` and `target` `..0x4c0`, `look` `..0x640`, `movement` `..0x700`,
//! `firing` `..0x800`, `control` and `script` `..0x888`. Lane 1 owns `meta`
//! and `control`; each other lane adds its block's fields here, at the retail
//! offset, named for what they do when it is known and `o<offset>` when the
//! function that reads one does not say.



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
        /// A byte `268c90` skips an actor without.
        oc @ 0xc: u8,
        /// Set: the unit-less path of `1e2f50`.
        flag_d @ 0xd: u8,
        /// The game tick the actor went inactive (`1e35f0`).
        inactive_since @ 0x10: u32,
        /// The game tick the squad hand-off (`1c7bb0`) put the actor on the detached list.
        detached_at @ 0x14: u32,
        /// The driven unit (object handle).
        unit @ 0x18: u32,
        /// A second object handle `1e2f50` uses when `unit` is none (a swarm).
        other @ 0x1c: u32,
        /// The next actor of the actor's squad, or of the detached list (`1c7bb0`, `1c8700`), none at the end.
        next_in_squad @ 0x20: u32,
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
        /// The best level of a prop reference `262ba0` found this tick: the next tick's floor for a reference's level.
        o50 @ 0x50: i16,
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
        /// Exclude behaviour 56 from this update.
        o222 @ 0x222: u8,
        /// Set by `1e0850` when the unit's held weapon has a word at `+0x2f4` other than none.
        o22a @ 0x22a: u8,
        o225 @ 0x225: u8,
        /// The point the actor looks from: the origin of `25f7b0`'s sight line.
        o22c @ 0x22c: [f32; 3],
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
        /// A float `267700` takes from `267370`'s number for the prop's actor or object.
        o2cc @ 0x2cc: f32,
        /// A word `266640` counts up while the player it picked faces the actor, and takes two from while it still does.
        o320 @ 0x320: i16,
        /// `266640`'s tallies over the actor's prop references (cleared with `+0x328` and `+0x32c` each pass); `266540` requires 2 or more.
        o324 @ 0x324: u8,
        o325 @ 0x325: u8,
        o326 @ 0x326: u8,
        o327 @ 0x327: u8,
        o32c @ 0x32c: u32,
        o338 @ 0x338: u32,
        /// Cleared by `266640` before it runs `2662f0`.
        o340 @ 0x340: u8,
        o344 @ 0x344: u32,
        /// A byte `262ba0` sets once the actor's prop reference `+0x338` has a track block at state 5 or above.
        o34c @ 0x34c: u8,
        /// How many ticks the reference `+0x338` has gone without reaching state 6 (`262ba0`), none when not counting.
        o350 @ 0x350: u32,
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
        /// The factor `1c8440` scales a damage by, when positive.
        o7c0 @ 0x7c0: f32,
        o7e0 @ 0x7e0: u32,
        /// Set from a notice's bit 8 (`1e4570`, lane 9).
        o224 @ 0x224: u8,
        /// Cleared when `o225` is written (`1e4650`).
        o226 @ 0x226: u8,
        /// Cleared by `1e4570`.
        o227 @ 0x227: u8,
        /// Tested by `1e3920` and `1e4290` for the target.
        o229 @ 0x229: u8,
        /// A byte `2605d0` tests: set, it puts `o3f2` up.
        o220 @ 0x220: u8,
        /// A byte `260670` tests before it counts a try (`o5e8`).
        o264 @ 0x264: u8,
        /// A byte `260670` copies into the path request it builds (`+4`).
        o3e4 @ 0x3e4: u8,
        /// A byte `261280` and `260670` test with `+0x418`: the actor holds a position.
        o3f0 @ 0x3f0: u8,
        /// Set by `2605d0`; `260670` clears it when the chosen candidate's byte `+0x5b` is clear and `o220` is.
        o3f2 @ 0x3f2: u8,
        /// The count word of the four position keys at `+0x402`; 3 when they are cleared (`260670`).
        o3fe @ 0x3fe: u16,
        /// A place `260670` aims a path request at when `o358` is positive (`+0x370`, with `+0x36c` and `+0x360`); the target's object position (`265680`).
        o370 @ 0x370: [f32; 3],
        /// The tries `260670` counts without a path, reset to 0 when it settles or gives up.
        o5e8 @ 0x5e8: u16,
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
        /// The state byte `2662f0` and `267c50` read (`264b50` and `25c9d0` test it for the actor's look).
        o228 @ 0x228: u8,
        /// A float `267c50` compares with the character's first thresholds (the target's closeness).
        o2d8 @ 0x2d8: f32,
        /// A float `267c50` compares with the character's second threshold.
        o2dc @ 0x2dc: f32,
        /// The target's object velocity (`265680`).
        o37c @ 0x37c: [f32; 3],
        /// The position the target is expected at: the object position plus 1.5 velocities (`265680`).
        o388 @ 0x388: [f32; 3],
        /// The square of the distance from `o3a0` to the actor's eye (`265680`).
        o398 @ 0x398: f32,
        /// The distance from the object position to `o3a0`, plus `o36c` (`265680`).
        o39c @ 0x39c: f32,
        /// The point half way between the object position and where it is expected (`265680`).
        o3a0 @ 0x3a0: [f32; 3],
        /// A word `265680` sets by the target's kind: the ticks until the target lets go, none when it has no end.
        o3ac @ 0x3ac: u16,
        /// The threat `267c50` takes from the globals' floats by the actor's level (`+0x328`).
        o3d4 @ 0x3d4: f32,
        /// `o3d4` smoothed over the seconds (`267c50`).
        o3d8 @ 0x3d8: f32,
        /// Bytes `267c50` sets when the actor's props are seen (`o3dc`), near (`o3dd`), listed (`o3de`) or ahead (`o3df`).
        o3dc @ 0x3dc: u8,
        o3dd @ 0x3dd: u8,
        o3de @ 0x3de: u8,
        o3df @ 0x3df: u8,
        /// Ticks `267c50` holds the bytes `o3dc` to `o3df` for.
        o3e0 @ 0x3e0: u16,
        /// Ticks `267c50` holds `o3dd` for.
        o3e2 @ 0x3e2: u16,
        /// A byte `2662f0` sets when the level reaches 7.
        o8c @ 0x8c: u8,
    }
}

/// What `1dfb90` takes from the world to set a new actor up.
#[derive(Clone, Copy, Debug)]
pub struct SpawnInit {
    /// The character tag.
    pub character: u32,
    /// The first dword of the character's block at `+0x34` (`1e4990`): bit 0 is the mounted flag, bit 1 another.
    pub flags: u32,
    /// The word at `+4` of that element.
    pub word4: i16,
    /// The game tick (`[[0x510c54]+8]`).
    pub time: u32,
    /// `[0x4686c4]`.
    pub word_4686c4: i16,
    /// `[0x470fa0]`.
    pub word_470fa0: u32,
}

impl Actor {
    fn put8(&mut self, at: usize, v: u8) {
        self.bytes[at] = v;
    }

    fn put16(&mut self, at: usize, v: u16) {
        self.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put_vec(&mut self, at: usize, v: [f32; 3]) {
        for (i, f) in v.iter().enumerate() {
            self.put32(at + 4 * i, f.to_bits());
        }
    }

    /// The stores of `1dfb90` from the actor's character to the call of `1a80e0`, in the order retail makes them.
    pub fn spawn_init_before_behaviour(&mut self, w: SpawnInit) {
        const NONE: u32 = u32::MAX;
        self.put32(0x54, w.character);
        self.put8(0x7, (w.flags & 1) as u8);
        self.put16(0x4, w.word4 as u16);
        for at in [0x18, 0x1c, 0x30, 0x28, 0x34] {
            self.put32(at, NONE);
        }
        self.put16(0x2c, 0xffff);
        self.put8(0x8, 1);
        self.put32(0x10, NONE);
        self.put32(0x14, NONE);
        for at in [0xa, 0x3c, 0x9, 0xc] {
            self.put8(at, 0);
        }
        self.put32(0x4c, w.time);
        self.put16(0x42, 0);
        self.put16(0x46, 0);
        self.put32(0x58, NONE);
        for at in (0x5c..=0x78).step_by(4) {
            self.put32(at, NONE);
        }
        self.put16(0x3e, w.word_4686c4 as u16);
        self.put32(0x7c, NONE);
        self.put32(0x32c, NONE);
        self.put32(0x418, w.word_470fa0);
        self.put8(0x3f2, 0);
        self.put32(0x3f4, NONE);
        self.put32(0x3f8, NONE);
        self.put16(0x3fc, 0xffff);
        self.put16(0x3fe, 3);
        for k in 0..4 {
            self.put32(0x402 + 6 * k, w.word_470fa0);
        }
        self.put16(0x84, 3);
        self.put16(0x86, 1);
        self.put32(0x88, 0);
        self.put8(0x220, 0);
        self.put8(0x221, 0);
        self.put8(0x229, (w.flags >> 1 & 1) as u8);
        for at in [0x227, 0x228, 0x222, 0x22a, 0x223, 0x225, 0x226, 0x224] {
            self.put8(at, 0);
        }
        self.bytes[STACK..STACK + 4 * LAYER].fill(0);
        for k in 0..4 {
            self.put16(STACK + LAYER * k, 0xffff);
            self.put32(STACK + 8 + LAYER * k, NONE);
        }
        self.put16(0x190, 0xffff);
    }

    /// The stores of `1dfb90` after the call of `1a80e0`. `rate` is the game time's ticks per second and `forward`
    /// and `zero` the vectors at `[0x4687a8]` and `[0x468788]`.
    pub fn spawn_init_after_behaviour(&mut self, rate: i16, forward: [f32; 3], zero: [f32; 3]) {
        const NONE: u32 = u32::MAX;
        for at in (0x1e8..=0x21c).step_by(4) {
            self.put32(at, NONE);
        }
        for k in 0..3 {
            self.put16(0x1c4 + 12 * k, 0xffff);
        }
        for k in 0..4 {
            self.put16(0x194 + 12 * k, 0xffff);
        }
        for at in [0x858, 0x85c, 0x28c, 0x26c, 0x274] {
            self.put32(at, NONE);
        }
        for at in [0x2e0, 0x266, 0x268, 0x267] {
            self.put8(at, 0);
        }
        self.put16(0x270, 0);
        self.bytes[0x3d4..0x3f0].fill(0);
        self.put32(0x3e8, NONE);
        self.put8(0x3e4, 0);
        self.put8(0x50c, 0);
        self.put32(0x5ac, NONE);
        self.put16(0x5b0, 0xffff);
        self.put16(0x5b4, 0);
        self.put16(0x5b6, 0);
        self.put16(0x4ac, 0);
        self.put16(0x504, 0);
        self.put16(0x6fe, 1);
        self.put8(0x714, 1);
        self.put8(0x5d0, 0);
        self.put8(0x5d1, 0);
        self.put32(0x634, NONE);
        self.put16(0x6fc, 0);
        self.put16(0x700, 0);
        self.put32(0x718, NONE);
        self.put32(0x71c, 0.0f32.to_bits());
        for at in [0x720, 0x702, 0x704, 0x706] {
            self.put16(at, 0);
        }
        self.put32(0x734, 0);
        self.put32(0x724, NONE);
        self.put16(0x7c4, 0);
        self.put32(0x7c8, NONE);
        self.put32(0x7e0, NONE);
        self.put8(0x7cc, 0);
        self.put32(0x7ac, 0.0f32.to_bits());
        self.put32(0x710, 1.0f32.to_bits());
        self.put8(0x6d0, 0);
        self.put16(0x686, 0);
        self.put8(0x6c0, 0);
        self.put32(0x6c4, NONE);
        self.put_vec(0x6e0, forward);
        self.put_vec(0x6d4, forward);
        self.put_vec(0x6ec, forward);
        self.put8(0x6f8, 1);
        self.put16(0x6fa, 0);
        self.put8(0x605, 0);
        self.put16(0x61e, 0);
        self.put32(0x6c8, 0);
        self.put8(0x6cc, 0);
        self.bytes[0x654..0x67c].fill(0);
        self.put8(0x5d8, 0);
        self.put16(0x5da, 0);
        self.put_vec(0x5dc, zero);
        self.put32(0x7f8, NONE);
        self.put16(0x5e8, 0);
        self.put8(0x604, 0);
        self.put32(0x338, NONE);
        self.put32(0x33c, 0);
        self.put8(0x340, 0);
        for at in [0x350, 0x344, 0x348] {
            self.put32(at, NONE);
        }
        self.put8(0x354, 0);
        self.put32(0x2e8, NONE);
        self.put16(0x2ec, 0xffff);
        self.put16(0x2ee, 0xffff);
        self.put8(0x2f0, 0);
        self.put16(0x2f4, (rate as u16).wrapping_mul(10));
        self.put16(0x2f2, 0xffff);
        self.put32(0x2f8, 0);
        self.put32(0x2fc, NONE);
        self.put32(0x300, NONE);
        self.put16(0x304, 0);
        self.put16(0x306, 0);
        self.put32(0x308, NONE);
        self.put8(0x30c, 0);
        self.put16(0x30e, 0);
        self.put16(0x310, 0xffff);
        self.put32(0x318, 0.0f32.to_bits());
        self.put16(0x31c, 0xffff);
        self.put16(0x31e, 0);
        self.put16(0x320, 0);
    }

    /// Shared by 1e22d0 and the two selectors that reset all four records.
    pub(crate) fn reset_behaviour_entries(&mut self, flag: bool) {
        let mut table = self.o402();
        for entry in table.chunks_exact_mut(6) {
            let second = u16::from_le_bytes([entry[2], entry[3]]);
            if !flag || second & 0x8000 != 0 {
                entry[0..4].copy_from_slice(&crate::actors::WORD_470FA0.to_le_bytes());
            }
        }
        self.set_o402(table);
    }

    /// Clear the target and its pending state on entry and on 1e23c0's reset.
    pub(crate) fn clear_behaviour_target(&mut self) {
        self.set_o50c(0);
        self.set_o5ac(u32::MAX);
        self.set_o5b0(-1);
        self.set_o5b4(0);
        self.set_o5b6(0);
        self.set_o4ac(0);
        self.set_o504(0);
    }

    pub(crate) fn layer(&self, layer: i16) -> &[u8] {
        let at = STACK + layer as usize * LAYER;
        &self.bytes[at..at + LAYER]
    }

    pub(crate) fn layer_mut(&mut self, layer: i16) -> &mut [u8] {
        let at = STACK + layer as usize * LAYER;
        &mut self.bytes[at..at + LAYER]
    }

    pub(crate) fn layer_state(&self, layer: i16) -> i16 {
        let at = STACK + layer as usize * LAYER + 2;
        i16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    /// The x86 walk also marks the failed destination -1 at actor +0x52.
    pub(crate) fn fail_layer(&mut self, layer: i16) {
        self.put16((STACK as i16 + layer * LAYER as i16 + 2) as usize, 2);
    }

    /// The behaviour index of layer `i` (its first word).
    pub fn layer_behaviour(&self, i: i16) -> i16 {
        let at = STACK + LAYER * i as usize;
        i16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }
}
