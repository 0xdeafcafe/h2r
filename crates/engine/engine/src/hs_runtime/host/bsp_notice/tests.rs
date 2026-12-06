use super::*;
use guest_layout::testing::FakeGuest;

const HUD: u32 = 0x10000;
const CONTROL: u32 = 0x20000;
const SCENARIO: u32 = 0x21000;
const TAG_TABLE: u32 = 0x22000;
const TAG_DATA: u32 = 0x23000;
const LOCALE: u32 = 0x24000;
const ROWS: u32 = 0x25000;
const BLOB: u32 = 0x26000;
const TIME: u32 = 0x27000;
const HANDLE: u32 = 0x5;

fn units(m: &dyn GuestMemory, slot: u32) -> Vec<u16> {
    (0..63).map(|i| m.u16(slot + 4 + 2 * i).unwrap()).take_while(|&u| u != 0).collect()
}

/// Language 1 with the `strings` as its rows 2.., and users below
/// `first_user` absent.
fn fixture(strings: &[(u32, &[u8])], first_user: u32) -> FakeGuest {
    let mut m = FakeGuest::new();
    m.map(HUD, 0x1500).map(CONTROL, 0x100).map(SCENARIO, 0x1000).map(TAG_TABLE, 0x100).map(TAG_DATA, 0x100);
    m.map(LOCALE, 0x200).map(ROWS, 0x100).map(BLOB, 0x400).map(TIME, 0x20);
    m.map(0x0047_ff00, 0x100).map(0x0051_0c00, 0x100).map(0x004e_0300, 0x100).map(0x004e_3b00, 0x100);
    m.map(0x0050_2300, 0x100).map(0x004e_8c00, 0x100).map(0x0043_e500, 0x100);
    m.put_u32(HUDS, HUD).put_u32(CONTROLS, CONTROL).put_u32(SCENARIO_HUD, SCENARIO);
    m.put_u32(SCENARIO + STRINGS, HANDLE).put_u32(LANGUAGE, 1).put_u32(TAGS, TAG_TABLE);
    m.put_u32(LOCALES, LOCALE).put_u32(GAME_TIME, TIME).put_u32(TIME + 8, 777);
    m.put_u32(TAG_TABLE + (HANDLE << 4) + 8, TAG_DATA);
    m.put_u16(TAG_DATA + 0x10 + 4, 2).put_u16(TAG_DATA + 0x12 + 4, strings.len() as u16);
    let table = LOCALE + 0xf * 0x1c;
    m.put_u32(table, ROWS).put_u32(table + 4, BLOB).put_u32(table + 8, 2 + strings.len() as u32);
    m.put_u8(table + 0x18, 1);
    let mut at = 0;
    for (i, (id, text)) in strings.iter().enumerate() {
        let row = ROWS + (2 + i as u32) * 8;
        m.put_u32(row, *id).put_u32(row + 4, at);
        for (j, &b) in text.iter().chain(&[0u8]).enumerate() {
            m.put_u8(BLOB + at + j as u32, b);
        }
        at += text.len() as u32 + 1;
    }
    for user in 0..4 {
        m.put_u32(CONTROL + 0xc + 4 * user, if user < first_user { u32::MAX } else { user });
    }
    m
}

#[test]
fn a_cancel_puts_its_text_in_the_first_users_first_free_slot() {
    let mut m = fixture(&[(0x1100_06a2, b"request"), (0x0f00_06a3, "can\u{e7}el".as_bytes())], 1);
    // The user's slot 0 is used, as is another user's: both are freed first.
    m.put_u8(HUD + 0x4e0 + 0x82, 1).put_u32(HUD + 0x4e0, 5);
    m.put_u8(HUD + 0x1385, 9).put_u8(HUD + 0x4e0 + 0x44e, 7);
    m.put_u8(HUD + 3 * 0x4e0 + 0x82, 1);
    send(&mut m, 0).unwrap();
    let slot = HUD + 0x4e0;
    assert_eq!(units(&m, slot), "can\u{e7}el".encode_utf16().collect::<Vec<_>>());
    assert_eq!(m.u32(slot).unwrap(), 777);
    assert_eq!((m.u8(slot + 0x82).unwrap(), m.u8(slot + 0x83).unwrap()), (1, 9));
    assert_eq!(m.u8(HUD + 0x1385).unwrap(), 10);
    assert_eq!(m.u8(slot + 0x44e).unwrap(), 0);
    assert_eq!(m.u8(HUD + 3 * 0x4e0 + 0x82).unwrap(), 0);
}

#[test]
fn a_request_uses_its_own_id() {
    let mut m = fixture(&[(0x1100_06a2, b"request"), (0x0f00_06a3, b"cancel")], 0);
    send(&mut m, 1).unwrap();
    assert_eq!(units(&m, HUD), "request".encode_utf16().collect::<Vec<_>>());
}

#[test]
fn a_full_list_gives_up_the_oldest_slot() {
    let mut m = fixture(&[(0x0f00_06a3, b"cancel")], 0);
    for (slot, tick) in [(0, 30), (1, 10), (2, 10), (3, 20)] {
        m.put_u32(HUD + slot * 0x88, tick).put_u8(HUD + slot * 0x88 + 0x82, 1);
    }
    assert_eq!(pick_slot(&mut m, HUD).unwrap(), HUD + 0x88);
    assert_eq!(m.u8(HUD + 0x88 + 0x82).unwrap(), 0);
}

#[test]
fn no_user_no_string_or_a_missing_table_sends_nothing() {
    let mut m = fixture(&[(0x0f00_06a3, b"cancel")], 4);
    send(&mut m, 0).unwrap();
    assert_eq!(m.u8(HUD + 0x82).unwrap(), 0);
    let mut m = fixture(&[(0x0f00_06a3, b"cancel")], 0);
    m.put_u8(LOCALE + 0xf * 0x1c + 0x18, 0);
    send(&mut m, 0).unwrap();
    assert_eq!(m.u8(HUD + 0x82).unwrap(), 0);
    // An id the language does not have reads the empty string.
    let mut m = fixture(&[(1, b"other")], 0);
    send(&mut m, 0).unwrap();
    assert_eq!(m.u8(HUD + 0x82).unwrap(), 0);
}

#[test]
fn decoding_follows_retail_and_the_insert_keeps_62_units() {
    let mut m = FakeGuest::new();
    m.map(BLOB, 0x400);
    let put = |m: &mut FakeGuest, bytes: &[u8]| {
        for (i, &b) in bytes.iter().chain(&[0u8]).enumerate() {
            m.put_u8(BLOB + i as u32, b);
        }
    };
    // A stray continuation byte and a bad sequence give no unit; a four
    // byte scalar keeps its low 16 bits.
    put(&mut m, &[b'a', 0x80, 0xc3, b'x', 0xe2, 0x82, 0xac, 0xf0, 0x9f, 0x98, 0x80]);
    assert_eq!(decode(&m, BLOB).unwrap(), vec![0x61, 0x78, 0x20ac, 0xf600]);
    put(&mut m, &[b'z'; 100]);
    assert_eq!(decode(&m, BLOB).unwrap().len(), UNITS);
}
