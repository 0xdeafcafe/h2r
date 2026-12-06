//! The write retail makes of a value past its field's width: it logs the
//! value and writes the low bits (`0xb66f0` formats the message,
//! `0x195720` writes `value` in `n` bits, keeping the low `n`). The layer
//! does the same, and logs each field once where retail logs every time.

use std::sync::Mutex;

/// Fields already logged.
static LOGGED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// `value` as 32 bits to hand to `write_bits`. A value outside `0..limit`
/// (retail compares unsigned, so a negative one is past it) is logged the
/// first time its `field` goes out of range.
pub(crate) fn low_bits(field: &'static str, value: i64, limit: i64) -> u32 {
    if !(0..limit).contains(&value) {
        let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
        if !logged.contains(&field) {
            logged.push(field);
            eprintln!("sim-net: {field} is {value}, past its {limit}: the low bits go out");
        }
    }
    value as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_in_range_is_itself_and_one_past_keeps_its_low_bits() {
        assert_eq!(low_bits("test.in", 5, 8), 5);
        assert_eq!(low_bits("test.over", 9, 8), 9);
        assert_eq!(low_bits("test.negative", -1, 8), 0xffff_ffff);
    }
}
