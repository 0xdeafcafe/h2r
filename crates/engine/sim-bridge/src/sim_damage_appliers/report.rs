//! `d9640`, the damage report's application to one object, as a typed entry
//! over `sim_objects::damage::report` (docs/engine/sim-objects/object-update.md). The
//! frame is retail's: `sub esp, 3c` and three pushes, so the four vectors
//! lie where the callees saw them: the normalised direction at `+18`, the
//! doubled-and-lifted impulse at `+24`, the first at `+30`, the raw one at
//! `+3c`. `edi` (the report) is set on every callout, as it is live through the
//! whole function; `ebp` (the body) is callee-saved and no callee reads it.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `badc0` lookup | `eax` source; stack: 3 | `eax` |
//! | `cbd50` owner | `eax` source, `cx` the source's owner word (`ecx`'s high half the body's address) | `eax` |
//! | `101c80` notify | `eax` owner; stack: object | none |
//! | `30bf0` normalise | `eax` `&v` | `v` |
//! | `de620` | `ebx` kind mask; stack: object, `&v` | none |
//! | `b7880` | stack: object, word, point, `&v`, 0 | none |
//! | `10cf80` | `eax` `&v`; stack: object, the flag dword | none |
//! | `fa820` | `ebx` object, `esi` `&v` | none |
//! | `119020` | `esi` `&v`; stack: object | none |
//! | `162030` | second call: `ecx` word `+14` | `eax`, `ecx` |
//! | `1e9fa0` | `eax`, `ecx` from `162030`, preserved `esi`; stack: list, object, `+c`, word `+14`, byte `+0` | none |
//! | `16bae0` | `eax` handle, `esi` the table | `eax` |
//! | `1e8fa0` | `eax` and `ebx` handle, `dl` byte `+0`, `ecx` object, `esi` the table | none |
//! | `ca0b0` | `esi` object; stack: object, report | none |
//! | `d6bc0` | stack: object | none |
//! | `a80f0` | `esi` report; stack: object | `eax` |

use sim_objects::damage::report::{self, Report, ReportHost, ReportTuning, body};

use super::*;

const LOOKUP: u32 = 0x000b_adc0;
const OWNER: u32 = 0x000c_bd50;
const NOTIFY_OWNER: u32 = 0x0010_1c80;
const NORMALIZE: u32 = 0x0003_0bf0;
const IMPULSE_0: u32 = 0x000d_e620;
const IMPULSE_1: u32 = 0x000b_7880;
const IMPULSE_2: u32 = 0x0010_cf80;
const IMPULSE_3: u32 = 0x000f_a820;
const IMPULSE_4: u32 = 0x0011_9020;
const EVENT_LIST: u32 = 0x0016_2030;
const EVENT: u32 = 0x001e_9fa0;
const TABLE_HAS: u32 = 0x0016_bae0;
const TABLE_APPLY: u32 = 0x001e_8fa0;
const CONTACT: u32 = 0x000c_a0b0;
const DESTROYED: u32 = 0x000d_6bc0;
const FINISH: u32 = 0x000a_80f0;
/// The proximity table's pointer, `esi` for the table calls.
const TABLE: u32 = 0x004e_8c24;
/// The two settings bytes.
const SETTING_E4: u32 = 0x004f_55e4;
const SETTING_E6: u32 = 0x004f_55e6;
/// Retail's frame below the entry's `ESP` (`sub esp, 3c` and three pushes)
/// and where its vectors lie in it.
const REPORT_FRAME: u32 = 0x48;
const DIRECTION: u32 = 0x18;
const SECOND: u32 = 0x24;
const FIRST: u32 = 0x30;
const DIRECT: u32 = 0x3c;

/// The callees, for the lift's keep list.
pub(super) const CALLS: &[u32] = &[
    LOOKUP,
    OWNER,
    NOTIFY_OWNER,
    NORMALIZE,
    IMPULSE_0,
    IMPULSE_1,
    IMPULSE_2,
    IMPULSE_3,
    IMPULSE_4,
    EVENT_LIST,
    EVENT,
    TABLE_HAS,
    TABLE_APPLY,
    CONTACT,
    DESTROYED,
    FINISH,
];

struct ReportCalls {
    cx: Cx,
    record: u32,
    body: u32,
    scratch: Scratch,
    body_def: u32,
    effect_def: u32,
    event_esi: Option<u32>,
    list_ecx: Option<u32>,
}

impl ReportCalls {
    fn f32_at(&self, at: u32) -> f32 {
        f32::from_bits(word_of(&self.cx, at))
    }

    fn u8_at(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn u16_at(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }

    fn put(&self, at: u32, bytes: &[u8]) {
        fault("write", at, self.cx.write(|m| m.write(at, bytes)));
    }

    fn put_vec(&self, at: u32, v: [f32; 3]) {
        let mut b = [0u8; 12];
        for (i, f) in v.iter().enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&f.to_bits().to_le_bytes());
        }
        self.put(at, &b);
    }

    fn definition(&self, tag: u32) -> u32 {
        let entries = word_of(&self.cx, points::TAG_ENTRIES.base);
        word_of(&self.cx, entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }

    async fn go(&mut self, what: &str, c: GuestCall) -> u32 {
        let c = c.edi(self.record);
        call(&self.cx, what, self.scratch.below(c)).await.eax
    }
}

impl ReportHost for ReportCalls {
    fn report(&self) -> Report {
        let r = self.record;
        let at = |o: u32| r.wrapping_add(o);
        Report {
            byte0: self.u8_at(r),
            param: word_of(&self.cx, at(0x0c)),
            source: Datum(word_of(&self.cx, at(0x10))),
            word14: self.u16_at(at(0x14)),
            direction: [self.f32_at(at(0x18)), self.f32_at(at(0x1c)), self.f32_at(at(0x20))],
            f34: self.f32_at(at(0x34)),
            word40: self.u16_at(at(0x40)) as i16,
            f44: self.f32_at(at(0x44)),
            f48: self.f32_at(at(0x48)),
        }
    }

    fn flags(&self) -> u32 {
        word_of(&self.cx, self.record.wrapping_add(4))
    }

    fn body_u8(&self, at: u32) -> u8 {
        self.u8_at(self.body.wrapping_add(at))
    }

    fn body_u16(&self, at: u32) -> u16 {
        self.u16_at(self.body.wrapping_add(at))
    }

    fn body_u32(&self, at: u32) -> u32 {
        word_of(&self.cx, self.body.wrapping_add(at))
    }

    fn body_f32(&self, at: u32) -> f32 {
        self.f32_at(self.body.wrapping_add(at))
    }

    fn set_body_u8(&mut self, at: u32, v: u8) {
        self.put(self.body.wrapping_add(at), &[v]);
    }

    fn set_body_u16(&mut self, at: u32, v: u16) {
        self.put(self.body.wrapping_add(at), &v.to_le_bytes());
    }

    fn set_body_u32(&mut self, at: u32, v: u32) {
        // All unit kinds reaching d9877 write SOURCE_A at d988f.
        // ESI retains the sign-extended kind even when the impulse stops.
        if at == body::SOURCE_A {
            self.event_esi = None;
        }
        self.put(self.body.wrapping_add(at), &v.to_le_bytes());
    }

    fn set_body_f32(&mut self, at: u32, v: f32) {
        self.put(self.body.wrapping_add(at), &v.to_bits().to_le_bytes());
    }

    fn body_scale(&self) -> f32 {
        self.f32_at(self.body_def.wrapping_add(0x14))
    }

    fn effect_scale(&self) -> f32 {
        self.f32_at(self.effect_def.wrapping_add(0x40))
    }

    fn effect_flags(&self) -> u8 {
        self.u8_at(self.effect_def.wrapping_add(0x14))
    }

    fn peer_slot(&self, peer: u32) -> u32 {
        word_of(&self.cx, peer.wrapping_add(body::PEER_SLOT))
    }

    fn peer_bonus(&self, peer: u32) -> f32 {
        self.f32_at(peer.wrapping_add(body::PEER_BONUS))
    }

    fn set_peer_bonus(&mut self, peer: u32, v: f32) {
        self.put(peer.wrapping_add(body::PEER_BONUS), &v.to_bits().to_le_bytes());
    }

    fn mode_word(&self) -> u32 {
        word_of(&self.cx, word_of(&self.cx, MODE).wrapping_add(8))
    }

    fn mode_byte(&self) -> u8 {
        self.u8_at(word_of(&self.cx, MODE).wrapping_add(0x0c))
    }

    fn setting_e4(&self) -> bool {
        self.u8_at(SETTING_E4) != 0
    }

    fn setting_e6(&self) -> bool {
        self.u8_at(SETTING_E6) != 0
    }

    async fn lookup(&mut self, source: Datum) -> u32 {
        let peer = self.go("damage report lookup badc0", GuestCall::new(LOOKUP).eax(source.raw()).args([3])).await;
        self.event_esi = Some(peer); // d970d, including a failed lookup
        peer
    }

    async fn owner_of(&mut self, source: Datum) -> u32 {
        let source_body = body_of(&self.cx, source.raw());
        let cx = u32::from(self.u8_at(source_body.wrapping_add(body::OWNER_WORD)) as i8 as i16 as u16);
        let ecx = (source_body & 0xffff_0000) | cx;
        self.go("damage report owner cbd50", GuestCall::new(OWNER).eax(source.raw()).ecx(ecx)).await
    }

    async fn notify_owner(&mut self, owner: u32, object: Datum) {
        self.go("damage report notify 101c80", GuestCall::new(NOTIFY_OWNER).eax(owner).args([object.raw()])).await;
    }

    async fn normalize(&mut self, v: [f32; 3]) -> [f32; 3] {
        let at = self.scratch.at(DIRECTION);
        self.put_vec(at, v);
        self.go("damage report normalise 30bf0", GuestCall::new(NORMALIZE).eax(at)).await;
        [self.f32_at(at), self.f32_at(at + 4), self.f32_at(at + 8)]
    }

    async fn impulse_0(&mut self, object: Datum, v: [f32; 3]) {
        let at = self.scratch.at(SECOND);
        self.put_vec(at, v);
        // d9885 sets EBX to 1 << kind. Only kind zero reaches d9a67.
        self.go("damage report impulse de620", GuestCall::new(IMPULSE_0).ebx(1).args([object.raw(), at])).await;
    }

    async fn impulse_1(&mut self, object: Datum, arg: i32, v: [f32; 3]) {
        let at = self.scratch.at(if arg == -1 { FIRST } else { DIRECT });
        self.put_vec(at, v);
        let point = self.record.wrapping_add(0x24);
        let c = GuestCall::new(IMPULSE_1).args([object.raw(), arg as u32, point, at, 0]);
        self.go("damage report impulse b7880", c).await;
    }

    async fn impulse_2(&mut self, object: Datum, v: [f32; 3], test: bool) {
        let at = self.scratch.at(SECOND);
        self.put_vec(at, v);
        let flag = (self.body_def & 0xffff_ff00) | u32::from(test);
        let c = GuestCall::new(IMPULSE_2).eax(at).args([object.raw(), flag]);
        self.go("damage report impulse 10cf80", c).await;
    }

    async fn impulse_3(&mut self, object: Datum, v: [f32; 3]) {
        let at = self.scratch.at(SECOND);
        self.put_vec(at, v);
        self.go("damage report impulse fa820", GuestCall::new(IMPULSE_3).ebx(object.raw()).esi(at)).await;
    }

    async fn impulse_4(&mut self, object: Datum, v: [f32; 3]) {
        let at = self.scratch.at(SECOND);
        self.put_vec(at, v);
        self.go("damage report impulse 119020", GuestCall::new(IMPULSE_4).esi(at).args([object.raw()])).await;
    }

    async fn event_list(&mut self) -> u32 {
        let mut c = GuestCall::new(EVENT_LIST).edi(self.record);
        if self.list_ecx.is_some() {
            // d9ab8 sets ECX before the second call. 162030 overwrites
            // it with the globals pointer, which survives until d9aca.
            c = c.ecx(u32::from(self.u16_at(self.record.wrapping_add(0x14))));
        }
        let regs = call(&self.cx, "damage report event list 162030", self.scratch.below(c)).await;
        self.list_ecx = Some(regs.ecx);
        regs.eax
    }

    async fn event(&mut self, list: u32, object: Datum, r: &Report) {
        let esi = match self.event_esi {
            None => self.body_u8(body::KIND) as i8 as u32,
            // d9846 loads direction.y before either impulse rejection at d9868.
            Some(_) if self.flags() & report::flag::IMPULSE != 0
                && self.body_scale() > ReportTuning::RETAIL.threshold => r.direction[1].to_bits(),
            Some(saved) => saved,
        };
        let c = GuestCall::new(EVENT)
            .eax(list)
            .ecx(self.list_ecx.expect("event follows the list lookup"))
            .esi(esi)
            .args([list, object.raw(), r.param, u32::from(r.word14), u32::from(r.byte0)]);
        self.go("damage report event 1e9fa0", c).await;
    }

    async fn table_has(&mut self, handle: u32) -> u32 {
        let table = word_of(&self.cx, TABLE);
        self.go("damage report table 16bae0", GuestCall::new(TABLE_HAS).eax(handle).esi(table)).await
    }

    async fn table_apply(&mut self, handle: u32, byte0: u8, object: Datum) {
        let table = word_of(&self.cx, TABLE);
        // 1e8fa0 reads only `dl` (`mov bl,dl`, then it reuses `edx`).
        let c = GuestCall::new(TABLE_APPLY).eax(handle).ebx(handle).edx(u32::from(byte0)).ecx(object.raw()).esi(table);
        self.go("damage report table 1e8fa0", c).await;
    }

    async fn contact(&mut self, object: Datum) {
        let c = GuestCall::new(CONTACT).esi(object.raw()).args([object.raw(), self.record]);
        self.go("damage report contact ca0b0", c).await;
    }

    async fn destroyed(&mut self, object: Datum) {
        self.go("damage report destroyed d6bc0", GuestCall::new(DESTROYED).esi(object.raw()).args([object.raw()])).await;
    }

    async fn finish(&mut self, object: Datum) -> u32 {
        let c = GuestCall::new(FINISH).esi(self.record).args([object.raw()]);
        self.go("damage report finish a80f0", c).await
    }
}

/// `d9640 (report: edi; object: stack 0) -> eax`; `ret 4`.
pub(super) async fn entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let record = cx.entry().edi;
    let esp = cx.entry().esp;
    let body = body_of(&cx, object);
    let scratch = Scratch { base: esp.wrapping_sub(REPORT_FRAME), bytes: REPORT_FRAME };
    let mut host = ReportCalls {
        cx: cx.clone(), record, body, scratch, body_def: 0, effect_def: 0,
        event_esi: Some(cx.entry().esi), list_ecx: None,
    };
    host.body_def = host.definition(word_of(&cx, body));
    host.effect_def = host.definition(word_of(&cx, record.wrapping_add(8)));
    let eax = report::report(&mut host, &ReportTuning::RETAIL, Datum(object)).await;
    Ok(Ret::new(eax, 4))
}

#[cfg(test)]
mod tests;
