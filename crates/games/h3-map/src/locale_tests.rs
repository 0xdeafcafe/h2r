//! The language tables and string lists on invented bytes, laid out as
//! salvation.map lays them out (docs/games/h3/notes/2026-12-14-locale-layout.md).

use crate::locale::{LANGUAGES, LanguageTable, MATG_TABLES, Row, TABLE_LEN, UNIC_LEN, UNIC_RANGES, ranges, rows, select, tables};

fn put(b: &mut [u8], at: usize, w: u32) {
    b[at..at + 4].copy_from_slice(&w.to_be_bytes());
}

/// An index and data for `rows`, as the locale section holds one language.
fn language(rows: &[(u32, &str)]) -> (Vec<u8>, Vec<u8>) {
    let (mut index, mut data) = (Vec::new(), Vec::new());
    for (id, text) in rows {
        index.extend(id.to_be_bytes());
        index.extend((data.len() as u32).to_be_bytes());
        data.extend(text.as_bytes());
        data.push(0);
    }
    (index, data)
}

#[test]
fn a_two_language_table_reads_back() {
    let en = [(0x7af, "Hold \u{e445} to drive Mongoose"), (0x7bd, "Hold \u{e445} to flip Mongoose")];
    let ja = [(0x7af, "\u{e445} を押し続けてマングースを運転")];
    let (en_index, en_data) = language(&en);
    let (ja_index, ja_data) = language(&ja);
    let mut matg = vec![0u8; 0x554];
    // English at the locale section's start, its data 0x6000 on; Japanese
    // after, as retail spaces them.
    let words = [(0, 2, en_data.len(), 0x0412_d000, 0x0413_3000), (1, 1, ja_data.len(), 0x0414_7000, 0x0414_d000)];
    for (lang, count, size, index, data) in words {
        let at = MATG_TABLES + TABLE_LEN * lang;
        put(&mut matg, at + 8, count);
        put(&mut matg, at + 0xc, size as u32);
        put(&mut matg, at + 0x10, index);
        put(&mut matg, at + 0x14, data);
    }
    let t = tables(&matg).unwrap();
    assert_eq!(t[0], LanguageTable { count: 2, data_size: en_data.len() as u32, index: 0x0412_d000, data: 0x0413_3000 });
    assert_eq!(t[1].count, 1);
    assert_eq!(t[2], LanguageTable::default());
    assert_eq!(LANGUAGES[..2], ["en", "ja"]);

    let read = rows(&en_index, &en_data).unwrap();
    assert_eq!(read, en.iter().map(|(id, t)| Row { id: *id, text: (*t).to_owned() }).collect::<Vec<_>>());
    let read = rows(&ja_index, &ja_data).unwrap();
    assert_eq!(read[0].text, ja[0].1);
    // A row past the text, or a part row, is refused.
    assert!(rows(&en_index[..12], &en_data).is_err());
    let mut bad = en_index.clone();
    put(&mut bad, 4, en_data.len() as u32);
    assert!(rows(&bad, &en_data).is_err());
    assert!(tables(&matg[..MATG_TABLES + TABLE_LEN]).is_err());
}

#[test]
fn a_string_list_selects_its_rows_in_each_language() {
    let mut unic = vec![0u8; UNIC_LEN];
    // English rows 1..3, Japanese row 0..1, Simplified Chinese none at (3, 0).
    for (lang, first, count) in [(0usize, 1u16, 2u16), (1, 0, 1), (9, 3, 0)] {
        let at = UNIC_RANGES + 4 * lang;
        unic[at..at + 2].copy_from_slice(&first.to_be_bytes());
        unic[at + 2..at + 4].copy_from_slice(&count.to_be_bytes());
    }
    let r = ranges(&unic).unwrap();
    assert_eq!((r[0], r[1], r[9], r[11]), ((1, 2), (0, 1), (3, 0), (0, 0)));
    let all: Vec<Row> = (0..3).map(|i| Row { id: i, text: format!("row {i}") }).collect();
    assert_eq!(select(&all, r[0]).unwrap(), &all[1..3]);
    assert!(select(&[], r[9]).unwrap().is_empty());
    assert!(select(&all, (2, 2)).is_err());
    assert!(ranges(&unic[..UNIC_LEN - 1]).is_err());
}
