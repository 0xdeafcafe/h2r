//! `105a80` against the lifted body. Its callees (`1665c2`, `1685a6`,
//! `105fa0`) are stubs; the slot record is compared whole.

use super::*;
use sim_objects::weapon_fire::slot::callee::{CODE_SELECTOR, NOTIFY, SELECTOR_TIME};
use sim_objects::weapon_fire::slot::global::CLOCK;

const RECORDS: u32 = 0x0062_5000;
const CLOCK_RECORD: u32 = 0x0062_5800;

fn install_slot_fn(cx: Cx) -> EntryFuture {
    Box::pin(slot_install(cx))
}

static TIMES: [Answer; 2] = [TIME, HANDLE];
const TIME: Answer = Answer { eax: 0x0001_1234, effect: None };
const HANDLE: Answer = Answer { eax: 0x0002_5678, effect: None };

#[test]
fn install_slot_matches() {
    // Selectors 0 to 6 (the table), and the junk above the low word.
    for selector in [0u32, 1, 2, 3, 4, 5, 6, 0xabcd_0001, 0xabcd_0003] {
        for slot in [0u32, 1, 0xffff_0001] {
            for armed in [0u16, 1, 0x8000] {
                for rate in [0u16, 30, 0xffff] {
                    for scale in [0.0f32, 0.5, 1.5, 2.5, -2.5, 1.0e10, f32::NAN] {
                        let mut w = world([0; 3]);
                        let index = u32::from(slot as u16 as i16 as u16);
                        put(&mut w, def(1) + 0x2c4, RECORDS);
                        put(&mut w, CLOCK, CLOCK_RECORD);
                        put16(&mut w, CLOCK_RECORD + 2, rate);
                        put16(&mut w, body(1) + 0x224 + 0x10 * index + 8, armed);
                        w.push((RECORDS + 0x5c * index + 0x18, scale.to_bits().to_le_bytes().to_vec()));
                        let stubs = [
                            Stub::new(CODE_SELECTOR, 0, 0, 0x0900_0004),
                            Stub { script: &TIMES, ..Stub::new(SELECTOR_TIME, 2, 8, 0) },
                            Stub::new(NOTIFY, 1, 4, 0),
                        ];
                        let case = Case {
                            point: points::WEAPON_SLOT_INSTALL.base,
                            writes: &w,
                            regs: regs(selector),
                            stack: &[WEAPON, slot],
                            stubs: &stubs,
                            watch: &[(body(1) + 0x224 + 0x10 * index, 16)],
                        };
                        // `eax` is the last callee's; no caller reads it.
                        let name = format!("105a80 {selector:#x} {slot:#x} {armed:#x} {rate} {scale}");
                        if !check_masked(&name, &case, &install_slot_fn, 0) {
                            return;
                        }
                    }
                }
            }
        }
    }
}
