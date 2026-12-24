//! `111650 (unit, request) -> al`: the unit animation state. It picks the
//! unit's two animation names, A and B, against the animation block's
//! (`+0x70`, `+0x7c`), starts them when they change, and steps the three
//! channels of the channels block ([`crate::anim_channels`]).
//!
//! The body is retail's code block by block, written as the values it
//! computes. String ids the public source must not carry are read from the
//! `imm32` of the instruction that holds them ([`AnimHost::read32`] at the
//! operand's address: `insn + k`, written as the sum). `request` is the
//! guest address of the request record the caller gives: its words `+0`
//! and `+4` name A and B (unless `-1` or `0`), its bytes `+8` and `+9` go
//! with them.
//!
//! Each async host method documents its retail address. The live host's
//! table (`sim_bridge::sim_units::anim`) lists the registers each reads.
//! The manager and channel accessors share the code at `1c6440`.

use guest_layout::{Datum, View};

use super::{UnitHost, rec, rec_mut};
use crate::anim_channels::{Channel, LIMITS_CHANNELS, NONE, block};
use crate::biped::state_steps::StateBlock;
use crate::kinds::biped::tail;
use crate::unit_slots::Pose;
use crate::unit_part::UnitPart;
use sim_tags::generated::layout::{Bipd, JmadAnimations, Unit, Vehi, VehiSeats};
use crate::{ObjectCore, ObjectRecord};

guest_layout::layout! {
    /// The caller's request prefix read by `111650`.
    struct Request: 0xa {
        STATE state @ 0: u32,
        OVERLAY overlay @ 4: u32,
        OVERLAY_BYTE overlay_byte @ 8: u8,
        DEFAULT_STATE_BYTE default_state_byte @ 9: u8,
    }
}

/// What the state update reads of the seat a unit sits in, as the host's
/// chain of callees answers it: the seat frame's position (`b8bd0`'s
/// pointer, `+0x28`) and the local vector the chain left, both as the
/// float bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeatFrame {
    pub position: [u32; 3],
    pub local: [u32; 3],
}

/// What the state update needs beyond the object table.
#[allow(async_fn_in_trait)]
pub trait AnimHost: UnitHost {
    // Reads of memory the table does not hold: the image's immediates, the
    // definitions, the request record.
    fn read32(&self, addr: u32) -> u32;
    fn read16(&self, addr: u32) -> u16;
    fn read8(&self, addr: u32) -> u8;
    /// Resolve the definition once. Fields remain live across callouts.
    fn tag_view<V: View>(&self, def: Datum) -> V;
    /// The weapon refresh's tick counter (`[0x55e70c]`), incremented: the
    /// new value.
    fn tick_counter(&mut self) -> u32;
    /// The three words the pointer at `[0x4687a4]` points at.
    fn zero_vector(&self) -> [u32; 3];

    /// `113910(unit) -> al`.
    async fn unit_animation_update_interpolators(&mut self, unit: Datum) -> bool;
    /// `10eef0(eax unit, dl byte, stack 0) -> eax`: the unit's default name.
    async fn unit_animation_get_desired_seat(&mut self, unit: Datum, byte: u8) -> u32;
    /// `1cb710(esi block, stack: callback `bf600`, unit, shifted, near, far)`.
    async fn animation_manager_update_state_animation(&mut self, block: u32, args: [u32; 5]);
    /// `e6a20(eax subject, esi unit, stack: count, argument)`.
    async fn unit_action_animation_event(&mut self, unit: Datum, subject: u32, count: u32, argument: u32);
    /// `1c6440(ecx block) -> eax`: the pointer to the block's playing
    /// definition record.
    async fn c_1c6440(&mut self, block: u32) -> u32;
    /// `e6b00(ebx unit, stack: key, &A, &B)`: both answers start at
    /// `default`; `None` when the caller wants neither.
    async fn unit_action_animation_finished(&mut self, unit: Datum, key: u32, default: Option<u32>) -> (u32, u32);
    /// `bfc90(ecx unit) -> al`.
    async fn object_prevent_animation_cache_access(&mut self, unit: Datum) -> bool;
    /// The chain `1c7380`, `10eea0`, `10ee70`, `13e420`, `ba160`, `1c73a0`,
    /// `142570`, `b8bd0` for seat `seat`; `None` when `10eea0` answers 0.
    async fn seat_frame(&mut self, unit: Datum, block: u32, seat: i32) -> Option<SeatFrame>;
    /// `e5840(esi unit, ecx &vector, stack: restart)`.
    async fn biped_sentinel_physics_translate_origin(&mut self, unit: Datum, vector: [u32; 3], restart: bool);
    /// `e4300(eax unit)`.
    async fn biped_stop_landing(&mut self, unit: Datum);
    /// `11b710(eax unit, ecx source, stack: name)`. The mount path pushes
    /// the name from ECX. The channel path leaves its shifted flags there.
    async fn unit_stop_custom_animation(&mut self, unit: Datum, name: u32, source: u32);
    /// `10f5f0(eax unit) -> eax`.
    async fn unit_animation_get_state(&mut self, unit: Datum) -> u32;
    /// `a7670(eax unit) -> al`.
    async fn simulation_query_object_is_predicted(&mut self, unit: Datum) -> bool;
    /// `d6bc0(stack unit)`.
    async fn object_destroy(&mut self, unit: Datum);
    /// `111010(ecx unit) -> eax`, with the answer in AL.
    async fn unit_animation_state_loops(&mut self, unit: Datum) -> u32;
    /// `c7070(ecx unit, eax result of 111010) -> al`.
    async fn unit_is_in_entering_state(&mut self, unit: Datum, eax: u32) -> bool;
    /// `1103a0(stack: unit, B, byte) -> al`.
    async fn unit_animation_state_interruptable(&mut self, unit: Datum, b: u32, byte: u8) -> bool;
    /// `10f430(eax flags, stack: unit, A, k, k, B, 0, 0) -> al`.
    async fn unit_animation_set_seat_weapons_and_state(&mut self, unit: Datum, flags: u32, a: u32, b: u32, ks: [u32; 2]) -> bool;
    /// `1ccba0(eax block)`.
    async fn animation_manager_reset_state_channels(&mut self, block: u32);
    /// `10ee20(ecx block) -> al`.
    async fn state_channel_paused(&mut self, block: u32) -> bool;
    /// `1060a0(eax weapon, ecx unit)`.
    async fn weapon_precache_animations(&mut self, unit: Datum, weapon: Datum);
    /// `1ce180(ecx, edx, edi block, stack: name, 1, 1)`.
    async fn animation_manager_precache_goal(&mut self, block: u32, words: [u32; 3]);
    /// `1c68c0(eax channel, stack: block, k, unit)`.
    async fn animation_channel_update(&mut self, unit: Datum, channel: u32, block: u32, k: u32);
    /// `1c63f0(eax channel)`.
    async fn animation_channel_reset(&mut self, channel: u32);
    /// `114330(eax unit)`.
    async fn unit_animation_locate_constant_overlay(&mut self, unit: Datum);
    /// `110fc0(eax unit) -> al`.
    async fn unit_animation_action_loops(&mut self, unit: Datum) -> bool;
    /// `ba350(esi unit, stack: k)`.
    async fn object_start_interpolation(&mut self, unit: Datum, k: u32);
    /// `10dc70(eax unit) -> al`.
    async fn unit_update_lipsync_state(&mut self, unit: Datum) -> bool;
    /// `10eaf0(eax unit) -> al`.
    async fn unit_update_emotional_state(&mut self, unit: Datum) -> bool;
}

const WHO: &str = "unit_update::animation_state";

fn r<H: AnimHost>(h: &H, unit: Datum) -> &ObjectRecord {
    rec(h.table(), WHO, unit.raw())
}

fn rw<H: AnimHost>(h: &mut H, unit: Datum) -> &mut ObjectRecord {
    rec_mut(h.table_mut(), WHO, unit.raw())
}

/// A body offset a body names by a signed distance: a negative one is a
/// body that is not a unit's.
fn place(who: &str, v: i16) -> usize {
    usize::try_from(v).unwrap_or_else(|_| panic!("{WHO}: the {who} offset {v} is negative"))
}

/// `111650`.
pub async fn animation_state<H: AnimHost>(h: &mut H, unit: Datum, request: u32) -> bool {
    let (base, def, ab, lim) = {
        let rc = r(h, unit);
        let ab = place("animation block", rc.field(ObjectCore::ANIMATION_MANAGER));
        let lim = place("channels block", rc.unit_field(UnitPart::CHANNELS_OFFSET));
        (rc.body_addr, h.tag_view::<Unit>(rc.field(ObjectCore::DEFINITION)), ab, lim)
    };
    let ab_addr = base.wrapping_add(ab as u32);
    let ch_addr = |c: Channel| base.wrapping_add(c.0 as u32);
    let imm = |h: &H, at: u32| h.read32(at);

    let mut a = imm(h, 0x1116a0 + 1);
    let mut b = a;
    let mut changed = false;
    let mut given = false;
    let mut bb = 0u8;
    let mut flags = 0u32;
    let mut result = h.unit_animation_update_interpolators(unit).await;

    let request = Request::at(request);
    let w = h.read32(request.addr_of(Request::STATE));
    if w != NONE && w != 0 {
        a = w;
    }
    let w = h.read32(request.addr_of(Request::OVERLAY));
    if w != NONE && w != 0 {
        b = w;
        bb = h.read8(request.addr_of(Request::OVERLAY_BYTE));
    }

    // With no parent: the names the unit falls back to.
    if r(h, unit).field(ObjectCore::PARENT).is_none() {
        let a_now = r(h, unit).body_u32(ab + block::NAME_A);
        if a_now == imm(h, 0x11171c + 1) {
            a = a_now;
        } else if (r(h, unit).field(ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0 {
            a = imm(h, 0x11173b + 4);
        } else {
            let rc = r(h, unit);
            let word = place("record", rc.unit_field(UnitPart::RECORD_OFFSET));
            if rc.body_u16(word + StateBlock::HALF_36.offset as usize) != 0 {
                b = imm(h, 0x111761 + 4);
            } else {
                if a == imm(h, 0x11176b + 4) {
                    let byte = h.read8(request.addr_of(Request::DEFAULT_STATE_BYTE));
                    a = h.unit_animation_get_desired_seat(unit, byte).await;
                }
                if r(h, unit).unit_field(UnitPart::DELAY_TICKS) != 0 {
                    a = imm(h, 0x11179b + 4);
                }
                let n = r(h, unit).body_u32(lim + Pose::STATE_OVERRIDE.offset as usize);
                if n != NONE {
                    a = n;
                }
            }
        }
    }

    let first = Channel(ab + block::CHANNELS[0]);
    'run: {
        if !first.named(r(h, unit)) {
            break 'run;
        }
        let rc = r(h, unit);
        let args = [
            imm(h, 0x1117f7 + 1),
            // The callback's object: the unit (`111650`'s first argument,
            // `[esp+98h]` at `1117ea`), not the request record.
            unit.raw(),
            (i32::from(rc.field(tail::ORIENTATION_BYTES) as i16) as u32) >> 5,
            base.wrapping_add(i32::from(rc.field(tail::ORIENTATION_OFFSET) as i16) as u32),
            base.wrapping_add(i32::from(rc.field(tail::NODE_WORD) as i16) as u32),
        ];
        h.animation_manager_update_state_animation(ab_addr, args).await;

        let rc = r(h, unit);
        let a_before = rc.body_u32(ab + block::NAME_A);
        let b_before = rc.body_u32(ab + block::NAME_B);
        let (count, argument) = first.notice(rc);
        if count != 0 {
            h.unit_action_animation_event(unit, b_before, u32::from(count), u32::from(argument)).await;
        }
        let rc = r(h, unit);
        if rc.body_u8(ab + block::FLAGS) & 1 != 0 || first.live_byte(rc) & 1 == 0 || first.flags_a(rc) & 9 != 0 {
            break 'run;
        }
        let clip = JmadAnimations::at(h.c_1c6440(ab_addr).await);
        if (h.read16(clip.addr_of(JmadAnimations::FRAME_COUNT)) as i16) <= 1 {
            break 'run;
        }
        result = true;
        let rc = r(h, unit);
        if first.flags_a(rc) & 0xa == 0 {
            break 'run;
        }
        let f = first.flags_b(rc);
        if f & 0x4000 != 0 && f & 2 != 0 {
            // `111883` clears the frame's change latch, not the channel's
            // flag byte: no body write on this break.
            break 'run;
        }
        if f & 0x4000 != 0 && rc.body_u8(lim + Pose::UPDATE_FLAGS.offset as usize) & 1 == 0 {
            let rc = rw(h, unit);
            let v = rc.body_u16(ab + block::FLAGS) | 1;
            rc.set_body_u16(ab + block::FLAGS, v);
            break 'run;
        }

        // The names the state asks for.
        let default = imm(h, 0x1118bd + 1);
        let (na, nb) = h.unit_action_animation_finished(unit, b_before, Some(default)).await;
        if na != imm(h, 0x1118d5 + 1) || nb != imm(h, 0x1118e0 + 2) {
            a = na;
            b = nb;
            given = true;
        }

        // The ladder over the state name before.
        let s = b_before as i32;
        let k = |h: &H, at: u32| h.read32(at) as i32;
        enum Case {
            Seat,
            Hold,
            Wake,
            Marks,
            Mount,
            Nothing,
        }
        let case = if s > k(h, 0x1118f5 + 2) {
            Case::Mount
        } else if s == k(h, 0x1118f5 + 2) {
            Case::Seat
        } else if s > k(h, 0x111903 + 2) {
            Case::Hold
        } else if s >= k(h, 0x11190f + 2) {
            Case::Wake
        } else if s < k(h, 0x11191b + 2) {
            Case::Nothing
        } else if s <= k(h, 0x111927 + 2) {
            Case::Marks
        } else if s != k(h, 0x111933 + 2) {
            Case::Nothing
        } else {
            Case::Seat
        };
        match case {
            Case::Seat => {
                let rc = r(h, unit);
                if rc.field(ObjectCore::BODY_KIND) == 0 && !h.object_prevent_animation_cache_access(unit).await {
                    let rc = r(h, unit);
                    let biped = h.tag_view::<Bipd>(rc.field(ObjectCore::DEFINITION));
                    let seat = i32::from(h.read16(biped.addr_of(Bipd::PELVIS_NODE_INDEX)) as i16);
                    if seat != -1 {
                        let vector = match h.seat_frame(unit, ab_addr, seat).await {
                            Some(f) => {
                                let sub = |p: u32, l: u32| (f32::from_bits(p) - f32::from_bits(l)).to_bits();
                                [sub(f.position[0], f.local[0]), sub(f.position[1], f.local[1]), sub(f.position[2], f.local[2])]
                            }
                            None => h.zero_vector(),
                        };
                        let a_before_now = a_before;
                        let restart = if b == b_before { a != a_before_now } else { true };
                        h.biped_sentinel_physics_translate_origin(unit, vector, restart).await;
                        changed = b != b_before;
                    }
                }
            }
            Case::Marks => {
                // Mark the three channels that play.
                let rc = rw(h, unit);
                for c in [2, 0, 1] {
                    let ch = Channel(ab + block::CHANNELS[c]);
                    if ch.named(rc) && ch.live_byte(rc) & 1 != 0 {
                        let v = ch.flags_a(rc) | 1;
                        ch.set_flags_a(rc, v);
                    }
                }
            }
            Case::Hold => {
                if s == k(h, 0x111aa3 + 2) {
                    changed = mark_hold(h, unit).await || changed;
                }
            }
            Case::Wake => {
                changed = mark_hold(h, unit).await || changed;
            }
            Case::Mount => {
                if s == k(h, 0x111b2e + 2) {
                    let mut kill = false;
                    if (h.read32(def.addr_of(Unit::UNIT_FLAGS)) >> 1) & 1 != 0 {
                        let word = h.unit_animation_get_state(unit).await;
                        kill = word != imm(h, 0x111b85 + 1) || r(h, unit).field(ObjectCore::PHYSICS_FLAGS_2) & 1 != 0;
                    }
                    if h.simulation_query_object_is_predicted(unit).await || !kill {
                        let rc = rw(h, unit);
                        let v = rc.body_u8(lim) | 4;
                        rc.set_body_u8(lim, v);
                        let v = rc.body_u8(ab + block::FLAGS) | 1;
                        rc.set_body_u8(ab + block::FLAGS, v);
                    } else {
                        h.object_destroy(unit).await;
                    }
                } else if s == k(h, 0x111b36 + 2) {
                    changed = false;
                } else if s == k(h, 0x111b3e + 2) {
                    h.unit_stop_custom_animation(unit, a, a).await;
                    given = true;
                }
            }
            Case::Nothing => {}
        }

        // The common close.
        let overlay = h.unit_animation_state_loops(unit).await;
        if overlay as u8 == 0 {
            changed = true;
            if b == imm(h, 0x111bcf + 4) {
                b = imm(h, 0x111bde + 4);
            }
        }
        let parent = r(h, unit).field(ObjectCore::PARENT);
        if !parent.is_none() && h.unit_is_in_entering_state(unit, overlay).await {
            let (pdef, seat) = {
                let pr = rec(h.table(), WHO, parent.raw());
                (pr.field(ObjectCore::DEFINITION), i32::from(r(h, unit).unit_field(UnitPart::SEAT)))
            };
            let vehicle = h.tag_view::<Vehi>(pdef);
            let seats = h.read32(vehicle.addr_of(Vehi::SEATS));
            let row = VehiSeats::at(seats.wrapping_add((seat as u32).wrapping_mul(VehiSeats::SIZE)));
            if (h.read32(row.addr_of(VehiSeats::FLAGS)) >> 11) & 1 != 0
                && h.read16(row.addr_of(VehiSeats::BOARDING_TARGET_SEAT)) != 0xffff
            {
                flags = 4;
                a = imm(h, 0x111c55 + 4);
                b = imm(h, 0x111c5d + 4);
            }
        }
    }

    // 111c69: the names against what the block plays, and the restart.
    let playing = first.named(r(h, unit));
    let mut restart = false;
    let mut mismatch = false;
    let (blk_a, blk_b) = {
        let rc = r(h, unit);
        (rc.body_u32(ab + block::NAME_A), rc.body_u32(ab + block::NAME_B))
    };
    if a != blk_a && a != imm(h, 0x111c8d + 2) {
        mismatch = true;
    }
    if b != blk_b && b != imm(h, 0x111ca0 + 2) {
        mismatch = true;
    }
    if changed || !playing {
        restart = true;
    }
    let go = if mismatch {
        given || h.unit_animation_state_interruptable(unit, b, bb).await || restart
    } else {
        restart
    };
    if go {
        let ks = [imm(h, 0x111cff + 1), imm(h, 0x111cfa + 1)];
        if !h.unit_animation_set_seat_weapons_and_state(unit, flags | 0x401, a, b, ks).await {
            let want = if b == imm(h, 0x111d14 + 2) {
                r(h, unit).body_u32(ab + block::NAME_B) == imm(h, 0x111d1c + 3)
            } else {
                b == imm(h, 0x111d27 + 2)
            };
            if want && r(h, unit).body_u8(ab + block::HELD) & 1 == 0 {
                h.animation_manager_reset_state_channels(ab_addr).await;
            }
        }
        let rc = r(h, unit);
        if rc.body_u32(ab + block::TICKS) != NONE && first.named(rc) && !h.state_channel_paused(ab_addr).await {
            result = true;
        }
    } else {
        // Once in sixteen ticks per unit: the held weapons' refresh.
        let n = h.tick_counter();
        if (n ^ unit.raw()) & 0xf == 0 {
            let rc = r(h, unit);
            if !(rc.body_u32(ab + block::TICKS) == NONE || rc.body_u8(ab + block::FLAGS) & 1 != 0) {
                let words = [rc.body_u32(ab + block::NAME_A), rc.body_u32(ab + block::WORD_74), rc.body_u32(ab + block::WORD_78)];
                h.animation_manager_precache_goal(ab_addr, words).await;
            }
            for i in 0..4 {
                let w = r(h, unit).unit_field(UnitPart::WEAPONS)[i];
                if !w.is_none() {
                    h.weapon_precache_animations(unit, w).await;
                }
            }
        }
    }

    // The channels block's three channels.
    'tail: {
        for (i, c) in LIMITS_CHANNELS.into_iter().enumerate() {
            let ch = Channel(lim + c);
            if r(h, unit).body_u8(ab + block::FLAGS) & 1 != 0 {
                break 'tail;
            }
            if !ch.named(r(h, unit)) {
                if i == 2 {
                    break 'tail;
                }
                continue;
            }
            let rc = r(h, unit);
            if !(rc.body_u32(ab + block::TICKS) == NONE || rc.body_u8(ab + block::FLAGS) & 1 != 0) {
                let k = imm(h, [0x111e0f, 0x111e97, 0x111fa3][i] + 1);
                h.animation_channel_update(unit, ch_addr(ch), ab_addr, k).await;
            }
            if i == 0 {
                let rc = r(h, unit);
                if ch.flags_a(rc) & 0xa != 0 && rc.body_u8(lim) >> 7 != 0 {
                    h.animation_channel_reset(ch_addr(ch)).await;
                    let rc = rw(h, unit);
                    let v = rc.body_u8(lim) & 0x7f;
                    rc.set_body_u8(lim, v);
                    h.unit_animation_locate_constant_overlay(unit).await;
                }
            } else {
                let rc = r(h, unit);
                let definition = ch.definition(rc);
                let (count, argument) = ch.notice(rc);
                if count != 0 {
                    h.unit_action_animation_event(unit, definition, u32::from(count), u32::from(argument)).await;
                }
                let rc = r(h, unit);
                if ch.flags_a(rc) & 0xe != 0 {
                    let f = ch.flags_b(rc);
                    if !(i == 1 && f & 0x4000 != 0 && f & 2 != 0) {
                        if i == 1 && (f >> 14) & 1 != 0 {
                            let n = rc.body_u32(ab + block::NAME_A);
                            h.unit_stop_custom_animation(unit, n, u32::from(f >> 14)).await;
                        }
                        h.unit_action_animation_finished(unit, definition, None).await;
                        if ch.definition(r(h, unit)) == definition && !h.unit_animation_action_loops(unit).await {
                            h.animation_channel_reset(ch_addr(ch)).await;
                            if r(h, unit).field(ObjectCore::BODY_KIND) != 1 {
                                let k = imm(h, [0, 0x111f38, 0x11200e][i] + 1);
                                h.object_start_interpolation(unit, k).await;
                            }
                        }
                    }
                }
            }
            if ch.plays(r(h, unit)) {
                result = true;
            }
        }
    }

    let held = h.unit_update_lipsync_state(unit).await;
    let more = h.unit_update_emotional_state(unit).await;
    result | held | more
}

/// `111aaf`: the hold state, for a unit whose body kind is zero: `e4300`,
/// and the changed byte rises.
async fn mark_hold<H: AnimHost>(h: &mut H, unit: Datum) -> bool {
    if r(h, unit).field(ObjectCore::BODY_KIND) != 0 {
        return false;
    }
    h.biped_stop_landing(unit).await;
    true
}
