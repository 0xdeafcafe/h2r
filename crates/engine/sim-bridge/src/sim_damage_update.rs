//! The object damage update `d5de0` as typed Rust over typed guest
//! callouts (docs/engine/sim-objects/object-update.md, "Typed guest callouts"); its
//! event recorders are `engine::sim_objects::damage`.
//!
//! The kernel is `sim_objects::damage_update::update`, `async` over
//! [`DamageHost`]. [`DamageCalls`] is the live host: it reads the body, the
//! damage information, the sections and the game's globals through the
//! entry's [`Cx`] and makes each callout one awaited guest call
//! ([`crate::callouts`]). The section decay's `fistp` runs on the `x87`
//! crate's state at the control word `0x027f`, the one the guest runs
//! under; the typed entry leaves the guest's x87 stack and registers as it
//! found them.
//!
//! The retail frame is `0x80` bytes under the entry's `ESP` (`sub esp, 70`
//! and four pushes; `S` below). The callees that take pointers get the
//! addresses retail's frame had: the block `da110` reads at `S+28` (the
//! body's words `+c4` and `+c8`, then its half-word `+c2`), the damage
//! owner at `S+34` (a pending kill) and `S+40` (the recharge effect), and
//! `da110`'s `0x34`-byte result record at `S+4c`, zeroed before the call
//! as retail's `rep stosd` does; every callee runs beneath the frame.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `d9f70` section check | the Rust kernel `section::state_check`, entered below the frame: `eax` index, `ecx` kind, `edx` information; stack: object | `al` |
//! | `da110` section damage | the Rust kernel `section::state`, entered below the frame: `eax` kind; stack: information, object, `S+28`, index, `S+4c` | the record at `S+4c` |
//! | `dbc80` section effects | `ebx` index, `esi` kind, `edi` entry ESP; stack: object, word `S+78`, word `S+7a` | none |
//! | `d6bc0` section destroyed | stack: object | none |
//! | `1e4a10` actor | `ecx` the actor table entry's `+54` | `eax` |
//! | `d66d0` damage owner | stack: object, `S+34` or `S+40` | the owner block |
//! | `d6800` depletion | stack: object, `S+34`, 1, 0 | `eax` (its high bytes reach `dbfb0`'s words) |
//! | `dbfb0` pending damage | `edi` object, `esi` 0; stack: two flag words, 0 | none |
//! | `1588b0` player rate | `ecx` player; stack: the game mode | `xmm0` |
//! | `14de90` overshield owner | `eax` object | `eax` |
//! | `a7a30` replicate | `eax` object; stack: bits | none |
//! | `1e9720` team rate | `eax` 3, `ecx` team | `xmm0` |
//! | `ba7f0` shield effect | stack: object, all ones, 2, 0 | none |
//! | `176780` recharge effect | `edx` object, `ebx` `S+40`, `xmm0` 0; stack: effect, 0, 0, 0 | none |
//! | `138880` stun hold | none | `al` |
//! | `d8b50` recent damage | `eax` (`al`) flag, `edx` actor, `esi` count byte, `ebx` pending float, `edi` running sum; stack: flag word | `eax` |
//!
//! The overshield drain's HUD step `13a6e8` calls nothing: the kernel runs
//! it (`damage_update::tick_hud_shield`) over the player's row and the
//! user's HUD row.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000d5.c` (the
//! caller) and the shards of the callees. `dbfb0`'s and `d8b50`'s flag
//! words carry leftovers of retail's frame in their high bytes; the kernel
//! starts `d8b50`'s from the stack's own leftover ([`DamageHost::frame_word`])
//! and reproduces `dbfb0`'s from its own history, and the callees read a
//! byte.

use guest_layout::{Player, RecordImage};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::damage::section;
use sim_objects::damage_update::{
    self, ActorRecord, Constants, DamageBody, DamageHost, DamageInfo, DamageSection, HudUser, Owner,
    Recent, SectionDefinition, SectionOut, actor, at, info,
};
use x87::abi as fp;

use crate::callouts::{Scratch, call};
use crate::sim_damage_appliers::callees::Rt;
use crate::sim_damage_appliers::sections::entered_below;

/// The label of the entry.
pub const LABEL: &str = "damage update: typed";

/// The Black Eye skull's byte.
const BLACK_EYE: u32 = 0x004f_55e4;
/// The pointer to the local users' HUD rows ([`HudUser`]).
const HUD_USERS: u32 = 0x0051_0c4c;
/// Image constants, read where retail reads them.
const ONE: u32 = 0x0045_dbc0;
const THRESHOLD: u32 = 0x0045_dbd8;
const RATE_SCALE: u32 = 0x0045_dc0c;
const MAX_OVERSHIELD: u32 = 0x0045_dbd4;
const DRAIN_SCALE: u32 = 0x0045_e320;
const BYTE_SCALE: u32 = 0x0045_dc38;
/// The x87 control word the guest runs under.
const CONTROL: u16 = 0x027f;

const SECTION_EFFECTS: u32 = 0x000d_bc80;
const SECTION_DESTROYED: u32 = 0x000d_6bc0;
const ACTOR: u32 = 0x001e_4a10;
const OWNER: u32 = 0x000d_66d0;
const DEPLETE: u32 = 0x000d_6800;
const PENDING: u32 = 0x000d_bfb0;
const PLAYER_RATE: u32 = 0x0015_88b0;
const OVERSHIELD_OWNER: u32 = 0x0014_de90;
const REPLICATE: u32 = 0x000a_7a30;
const TEAM_RATE: u32 = 0x001e_9720;
const SHIELD_EFFECT: u32 = 0x000b_a7f0;
const RECHARGE_EFFECT: u32 = 0x0017_6780;
const STUN_HOLD: u32 = 0x0013_8880;
const RECENT_DAMAGE: u32 = 0x000d_8b50;

/// Retail's frame under the entry's `ESP`, and where it keeps what the
/// callees read and fill.
const FRAME: u32 = 0x80;
const BLOCK: u32 = 0x28;
const KILL_OWNER: u32 = 0x34;
const RECHARGE_OWNER: u32 = 0x40;
const RECORD: u32 = 0x4c;
const RECORD_SIZE: usize = 0x34;
/// Offsets in `da110`'s record.
const RECORD_EFFECTS: u32 = 0x2c;
const RECORD_TAIL: u32 = 0x2e;
const RECORD_FLAGS: u32 = 0x30;
/// The section definitions' size.
const DEFINITION_SIZE: u32 = 0x38;

/// The live host: the object, and its body, read through the entry's `Cx`.
pub struct DamageCalls {
    pub cx: Cx,
    pub object: u32,
    pub body: u32,
    section_regs: (u32, u32),
}

impl DamageCalls {
    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("damage update: read {addr:#x}: {e:?}"))
    }

    fn u16_at(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("damage update: read {addr:#x}: {e:?}"))
    }

    fn u8_at(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("damage update: read {addr:#x}: {e:?}"))
    }

    fn f32_at(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32_at(addr))
    }

    fn bytes_at(&self, addr: u32, len: usize) -> Vec<u8> {
        self.cx
            .read(|m| m.bytes(addr, len))
            .unwrap_or_else(|e| panic!("damage update: read {addr:#x}+{len:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("damage update: write {addr:#x}: {e:?}"));
    }

    /// Retail's frame, the block the callees' pointers lie in.
    fn frame(&self) -> Scratch {
        Scratch { base: self.cx.entry().esp.wrapping_sub(FRAME), bytes: FRAME }
    }

    fn time(&self) -> u32 {
        self.u32_at(points::GAME_TIME.base)
    }

    fn globals(&self) -> u32 {
        self.u32_at(points::GAME_GLOBALS.base)
    }

    /// The first section's address: the body plus its signed offset.
    fn sections_base(&self) -> u32 {
        let offset = self.u16_at(self.body + at::BODY + 0x3e) as i16 as i32 as u32;
        self.body.wrapping_add(offset)
    }

    /// The address of `user`'s HUD row.
    fn hud_user(&self, user: i16) -> u32 {
        self.u32_at(HUD_USERS).wrapping_add((i32::from(user) as u32).wrapping_mul(HudUser::SIZE))
    }

    /// A callout's `xmm0`, the low float.
    fn float(r: &guest_layout::entry::Regs) -> f32 {
        f32::from_bits(r.xmm0 as u32)
    }

    fn set_u16(&self, offset: u32, v: u16) {
        self.put(self.body + offset, &v.to_le_bytes());
    }

    fn set_f32(&self, offset: u32, v: f32) {
        self.put(self.body + offset, &v.to_bits().to_le_bytes());
    }
}

/// The x87 state a sequence starts from: empty, under the guest's control
/// word.
fn fpu() -> fp::X87Abi {
    fp::X87Abi { control: CONTROL, ..Default::default() }
}

impl DamageHost for DamageCalls {
    fn object(&self) -> u32 {
        self.object
    }

    fn body_address(&self) -> u32 {
        self.body
    }

    fn kind(&self) -> u8 {
        self.u8_at(self.body + at::KIND)
    }

    fn body(&self) -> DamageBody {
        DamageBody::from_retail(&self.bytes_at(self.body + at::BODY, DamageBody::SIZE))
    }

    fn info_record(&self, information: u32) -> DamageInfo {
        DamageInfo::from_retail(&self.bytes_at(information + info::RECORD, DamageInfo::SIZE))
    }

    fn actor_record(&self, record: u32) -> ActorRecord {
        ActorRecord::from_retail(&self.bytes_at(record + actor::RECORD, ActorRecord::SIZE))
    }

    fn actor_slot(&self, datum: u32) -> u32 {
        let table = self.u32_at(points::ACTORS.base);
        let data = self.u32_at(table.wrapping_add(DATA));
        let entry = (datum & 0xffff).wrapping_mul(actor::SIZE);
        self.u32_at(data.wrapping_add(entry).wrapping_add(actor::SLOT))
    }

    fn section(&self, index: i32) -> DamageSection {
        let at = self.sections_base().wrapping_add((index as u32).wrapping_mul(DamageSection::SIZE as u32));
        DamageSection::from_retail(&self.bytes_at(at, DamageSection::SIZE))
    }

    fn definition(&self, sections: u32, index: u32) -> SectionDefinition {
        let at = sections.wrapping_add(index.wrapping_mul(DEFINITION_SIZE));
        SectionDefinition::from_retail(&self.bytes_at(at, SectionDefinition::SIZE))
    }

    fn game_mode(&self) -> u32 {
        self.u32_at(self.globals().wrapping_add(8))
    }

    fn network_mode(&self) -> u8 {
        self.u8_at(self.globals().wrapping_add(0xc))
    }

    fn black_eye(&self) -> bool {
        self.u8_at(BLACK_EYE) != 0
    }

    fn constants(&self) -> Constants {
        Constants {
            one: self.f32_at(ONE),
            threshold: self.f32_at(THRESHOLD),
            rate_scale: self.f32_at(RATE_SCALE),
            max_overshield: self.f32_at(MAX_OVERSHIELD),
            drain_scale: self.f32_at(DRAIN_SCALE),
            byte_scale: self.f32_at(BYTE_SCALE),
        }
    }

    fn ticks(&self) -> i16 {
        self.u16_at(self.time().wrapping_add(2)) as i16
    }

    fn dt(&self) -> f32 {
        self.f32_at(self.time().wrapping_add(4))
    }

    /// `fld dword; fistp dword`: the integer the x87 stores under the
    /// guest's control word.
    fn round(&self, v: f32) -> i32 {
        let mut x = fpu();
        fp::ld_f32(&mut x, v.to_bits());
        let (_, stored) = fp::st_i32(&x, 0);
        stored.value
    }

    fn local_user(&self, player: u32) -> i16 {
        let rows = self.u32_at(self.u32_at(points::PLAYERS.base).wrapping_add(DATA));
        let row = rows.wrapping_add((player & 0xffff).wrapping_mul(Player::SIZE));
        self.u16_at(Player::LOCAL_USER.at(row)) as i16
    }

    fn hud_shield(&self, user: i16) -> f32 {
        self.f32_at(HudUser::SHIELD.at(self.hud_user(user)))
    }

    fn set_stun(&mut self, v: u16) {
        self.set_u16(0x104, v);
    }

    fn set_regen_stun(&mut self, v: u16) {
        self.set_u16(0x106, v);
    }

    fn set_flags(&mut self, v: u16) {
        self.set_u16(0x10a, v);
    }

    fn set_shield(&mut self, v: f32) {
        self.set_f32(0xf0, v);
    }

    fn set_vitality(&mut self, v: f32) {
        self.set_f32(0xec, v);
    }

    fn set_shield_sum(&mut self, v: f32) {
        self.set_f32(0xf4, v);
    }

    fn set_shield_count(&mut self, v: u8) {
        self.put(self.body + 0x108, &[v]);
    }

    fn set_section(&mut self, index: i32, section: &DamageSection) {
        let at = self.sections_base().wrapping_add((index as u32).wrapping_mul(DamageSection::SIZE as u32));
        self.put(at, &section.to_retail());
    }

    fn set_hud_shield(&mut self, user: i16, v: f32) {
        self.put(HudUser::SHIELD.at(self.hud_user(user)), &v.to_bits().to_le_bytes());
    }

    async fn damage_info(&mut self, object: u32) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, object)
    }

    async fn section_check(&mut self, object: u32, information: u32, index: u32, kind: u32) -> bool {
        // `d9f70` runs as Rust, entered below the frame as its call would.
        let base = self.frame().base;
        let mut rt = Rt::new(&self.cx, base);
        section::state_check(&mut rt, entered_below(base, 1), index, kind, information, object).await
    }

    async fn section_damage(&mut self, object: u32, information: u32, index: u32, kind: u32) -> SectionOut {
        self.section_regs = (index, kind);
        let frame = self.frame();
        // The block retail copied from the body, and the zeroed record.
        let words = [self.u32_at(self.body + 0xc4), self.u32_at(self.body + 0xc8)];
        let half = self.u16_at(self.body + 0xc2);
        self.put(frame.at(BLOCK), &words[0].to_le_bytes());
        self.put(frame.at(BLOCK + 4), &words[1].to_le_bytes());
        self.put(frame.at(BLOCK + 8), &half.to_le_bytes());
        self.put(frame.at(RECORD), &[0; RECORD_SIZE]);
        // `da110` runs as Rust, entered below the frame as its call would.
        let mut rt = Rt::new(&self.cx, frame.base);
        let e = entered_below(frame.base, 5);
        section::state(&mut rt, e, kind, information, object, frame.at(BLOCK), index, frame.at(RECORD)).await;
        SectionOut {
            effects: self.u32_at(frame.at(RECORD + RECORD_EFFECTS)),
            tail: self.u32_at(frame.at(RECORD + RECORD_TAIL)),
            flags: self.u8_at(frame.at(RECORD + RECORD_FLAGS)),
        }
    }

    async fn section_effects(&mut self, object: u32, out: &SectionOut) {
        call(
            &self.cx,
            "damage section effects dbc80",
            // d5f3d leaves edi just past the zeroed record, at the entry ESP.
            self.frame().below(GuestCall::new(SECTION_EFFECTS)
                .ebx(self.section_regs.0).esi(self.section_regs.1).edi(self.cx.entry().esp)
                .args([object, out.effects, out.tail])),
        )
        .await;
    }

    async fn section_destroyed(&mut self, object: u32) {
        call(
            &self.cx,
            "damage section destroyed d6bc0",
            self.frame().below(GuestCall::new(SECTION_DESTROYED).args([object])),
        )
        .await;
    }

    async fn actor(&mut self, slot: u32) -> u32 {
        call(&self.cx, "damage actor 1e4a10", self.frame().below(GuestCall::new(ACTOR).ecx(slot))).await.eax
    }

    async fn owner(&mut self, object: u32, owner: Owner) {
        let frame = self.frame();
        let block = match owner {
            Owner::Kill => KILL_OWNER,
            Owner::Recharge => RECHARGE_OWNER,
        };
        call(&self.cx, "damage owner d66d0", frame.below(GuestCall::new(OWNER).args([object, frame.at(block)]))).await;
    }

    async fn deplete(&mut self, object: u32) -> u32 {
        let frame = self.frame();
        call(
            &self.cx,
            "damage deplete d6800",
            frame.below(GuestCall::new(DEPLETE).args([object, frame.at(KILL_OWNER), 1, 0])),
        )
        .await
        .eax
    }

    async fn pending(&mut self, object: u32, a: u32, b: u32) {
        call(
            &self.cx,
            "damage pending dbfb0",
            self.frame().below(GuestCall::new(PENDING).edi(object).esi(0).args([a, b, 0])),
        )
        .await;
    }

    async fn player_rate(&mut self, player: u32, mode: u32) -> f32 {
        let r = call(
            &self.cx,
            "damage player rate 1588b0",
            self.frame().below(GuestCall::new(PLAYER_RATE).ecx(player).args([mode])),
        )
        .await;
        Self::float(&r)
    }

    async fn overshield_owner(&mut self, object: u32) -> u32 {
        call(
            &self.cx,
            "damage overshield owner 14de90",
            self.frame().below(GuestCall::new(OVERSHIELD_OWNER).eax(object)),
        )
        .await
        .eax
    }

    async fn replicate(&mut self, object: u32, bits: u32) {
        call(
            &self.cx,
            "damage replicate a7a30",
            self.frame().below(GuestCall::new(REPLICATE).eax(object).args([bits])),
        )
        .await;
    }

    async fn team_rate(&mut self, team: u16) -> f32 {
        let r = call(
            &self.cx,
            "damage team rate 1e9720",
            self.frame().below(GuestCall::new(TEAM_RATE).eax(3).ecx(u32::from(team))),
        )
        .await;
        Self::float(&r)
    }

    async fn shield_effect(&mut self, object: u32) {
        call(
            &self.cx,
            "damage shield effect ba7f0",
            self.frame().below(GuestCall::new(SHIELD_EFFECT).args([object, u32::MAX, 2, 0])),
        )
        .await;
    }

    async fn recharge_effect(&mut self, object: u32, effect: u32) {
        let frame = self.frame();
        call(
            &self.cx,
            "damage recharge effect 176780",
            frame.below(
                GuestCall::new(RECHARGE_EFFECT)
                    .edx(object)
                    .ebx(frame.at(RECHARGE_OWNER))
                    .xmm0(0)
                    .args([effect, 0, 0, 0]),
            ),
        )
        .await;
    }

    async fn stun_holds(&mut self) -> bool {
        call(&self.cx, "damage stun hold 138880", self.frame().below(GuestCall::new(STUN_HOLD))).await.eax as u8 != 0
    }

    fn frame_word(&self) -> u32 {
        // The entry's frame is the guest stack below its `ESP`, so the
        // word there is the leftover retail's `d5de0` would find.
        self.u32_at(self.frame().at(0x24))
    }

    async fn recent_damage(&mut self, c: Recent) -> u32 {
        call(
            &self.cx,
            "damage recent d8b50",
            self.frame().below(
                GuestCall::new(RECENT_DAMAGE)
                    .eax(u32::from(c.flag))
                    .edx(c.actor)
                    .esi(c.count)
                    .ebx(c.pending)
                    .edi(c.sum)
                    .args([c.word]),
            ),
        )
        .await
        .eax
    }
}

/// `d5de0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let body = cx.read(|m| -> Result<u32, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = DamageCalls { cx: cx.clone(), object, body, section_regs: (0, 0) };
    let eax = damage_update::update(&mut host).await;
    Ok(Ret::new(eax, 4))
}

/// The guest functions the entry calls, declared so the lift keeps them:
/// with `d5de0` replaced, a callee only it called would be pruned.
pub const GUEST_CALLS: &[u32] = &[
    ACTOR,
    DEPLETE,
    OVERSHIELD_OWNER,
    OWNER,
    PENDING,
    PLAYER_RATE,
    RECENT_DAMAGE,
    RECHARGE_EFFECT,
    REPLICATE,
    SECTION_DESTROYED,
    SECTION_EFFECTS,
    SHIELD_EFFECT,
    STUN_HOLD,
    TEAM_RATE,
];

/// The points this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::OBJECT_DAMAGE_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // The entry never transfers to the guest body (docs/recompiler/emit/lift-pruning.md,
    // "The replaced list"). Another feature's `before` and `after` on the
    // point (the Halo 1 health model's) run around it in the point's chain.
    b.raw()
        .implement_async(&points::OBJECT_DAMAGE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
