//! The Font editor's document over invented fonts (no disc): listing a
//! folder with its font table, the grid's rows, unit ranges, painting a
//! glyph through its box, metrics, kerning, italic, a TTF import (the
//! bundled Inter), undo, the sample, and Save's refusals.
use std::path::PathBuf;

use font::KernPair;
use font::encode::encode_pixels;

use super::*;

/// A font of ascent 8, descent 2, leading 1: record 0 blank (the space and
/// every unmapped unit), `A` a 3 by 8 block whose top is at the ascent,
/// `B` a 2 by 2 block on the baseline. Kerning `A` then `B` is -1.
pub(crate) fn invented() -> Vec<u8> {
    struct G {
        unit: u16,
        advance: i16,
        x: i16,
        y: i16,
        w: u16,
        h: u16,
    }
    let glyphs = [
        G { unit: 0x20, advance: 3, x: 0, y: 8, w: 0, h: 0 },
        G { unit: u16::from(b'A'), advance: 4, x: 0, y: 8, w: 3, h: 8 },
        G { unit: u16::from(b'B'), advance: 3, x: 0, y: 2, w: 2, h: 2 },
    ];
    let mut f = vec![0u8; font::RECORDS_OFFSET + glyphs.len() * font::RECORD_LEN];
    let p16 = |f: &mut Vec<u8>, o: usize, v: u16| f[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let p32 = |f: &mut Vec<u8>, o: usize, v: u32| f[o..o + 4].copy_from_slice(&v.to_le_bytes());
    let h = font::HEADER_OFFSET;
    p32(&mut f, h, font::MAGIC);
    p16(&mut f, h + 4, 8);
    p16(&mut f, h + 6, 2);
    p16(&mut f, h + 8, 1);
    p32(&mut f, h + 0xc, glyphs.len() as u32);
    p32(&mut f, h + 0x20, 1);
    f[h + 0x24] = b'A';
    f[h + 0x25] = b'B';
    p16(&mut f, h + 0x26, (-1i16) as u16);
    p32(&mut f, h + 0x1a4 + usize::from(b'A' >> 5) * 4, 1 << (b'A' & 31));
    let mut data = Vec::new();
    let mut at = f.len();
    for (i, g) in glyphs.iter().enumerate() {
        let stream = encode_pixels(&vec![0xffffu16; usize::from(g.w) * usize::from(g.h)]);
        p32(&mut f, font::CHARMAP_OFFSET + usize::from(g.unit) * 4, i as u32);
        let o = font::RECORDS_OFFSET + i * font::RECORD_LEN;
        p16(&mut f, o, g.advance as u16);
        p16(&mut f, o + 2, stream.len() as u16);
        p16(&mut f, o + 4, g.w);
        p16(&mut f, o + 6, g.h);
        p16(&mut f, o + 8, g.x as u16);
        p16(&mut f, o + 10, g.y as u16);
        p32(&mut f, o + 12, at as u32);
        at += stream.len();
        data.extend_from_slice(&stream);
    }
    p32(&mut f, h + 0x18, data.len() as u32);
    f.extend_from_slice(&data);
    font::Font::parse(&f).unwrap().validate().unwrap();
    f
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-font-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open() -> OpenFont {
    OpenFont::new("invented-8".into(), Origin::File(PathBuf::from("invented-8")), invented()).unwrap()
}

const A: u16 = b'A' as u16;
const B: u16 = b'B' as u16;

#[test]
fn a_folder_lists_its_fonts_with_their_table_lines() {
    let t = Temp::new("list");
    std::fs::write(t.0.join("conduit-8"), invented()).unwrap();
    std::fs::write(t.0.join("other-8"), invented()).unwrap();
    std::fs::write(t.0.join("font_table.txt"), "other-8\r\nconduit-8\r\nconduit-8").unwrap();
    let l = list(&Origin::Folder(t.0.clone())).unwrap();
    let names: Vec<&str> = l.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["conduit-8", "other-8"], "the table is not a font");
    assert_eq!(l[0].slots, [1, 2]);
    assert_eq!(l[1].slots, [0]);
    let mut fe = FontEdit::default();
    fe.set_origin(Some(Origin::Folder(t.0.clone())));
    fe.open_font("CONDUIT-8", false).unwrap();
    assert_eq!(fe.open.as_ref().unwrap().name, "conduit-8");
    assert!(fe.open_font("nope", false).is_err());
    // A path is a folder, a font file or else a disc image.
    assert_eq!(Origin::of(&t.0), Origin::Folder(t.0.clone()));
    assert_eq!(Origin::of(&t.0.join("conduit-8")), Origin::File(t.0.join("conduit-8")));
    assert!(matches!(Origin::of(&t.0.join("font_table.txt")), Origin::Disc(_)));
}

#[test]
fn the_grid_has_the_drawn_units_and_ranges_read() {
    let o = open();
    let units: Vec<u16> = o.rows.iter().map(|r| r.unit).collect();
    assert_eq!(units, [0x20, A, B]);
    assert_eq!(parse_units("A-C", &o.rows).unwrap(), [A, B, u16::from(b'C')]);
    assert_eq!(parse_units("U+0041, 0x42,A", &o.rows).unwrap(), [A, B]);
    assert_eq!(parse_units("all", &o.rows).unwrap(), units);
    assert_eq!(parse_units("U+002D", &o.rows).unwrap(), [0x2d]);
    assert!(parse_units("Z-A", &o.rows).is_err());
    assert!(parse_units("AB", &o.rows).is_err());
    assert!(parse_units(" ", &o.rows).is_err());
}

#[test]
fn a_glyph_comes_back_from_its_box_unchanged() {
    let o = open();
    for u in [A, B] {
        let bx = EditBox::of(&o.font(), u).unwrap();
        let r = bx.replacement(&bx.rgba);
        let g = o.font().glyph(u).unwrap();
        assert_eq!((r.width, r.height), (g.record.width, g.record.height), "{u}");
        assert_eq!(r.x_offset, g.record.x_offset);
        assert_eq!(r.y_offset, Some(g.record.y_offset));
        assert_eq!(r.advance, g.record.advance);
        assert_eq!(r.pixels, g.pixels);
    }
    // The box is the line's height with the baseline 8 rows down.
    let bx = EditBox::of(&o.font(), B).unwrap();
    assert_eq!((bx.top, bx.height), (-8, 10));
}

#[test]
fn painting_writes_the_glyph_and_undo_takes_it_back() {
    let mut fe = FontEdit { open: Some(open()), unit: Some(B), ..FontEdit::default() };
    let brush = Brush { size: 1.0, hardness: 1.0, ..Brush::default() };
    {
        let p = fe.painting().unwrap();
        // One pixel two right of B's ink, on the row above the baseline.
        let (x, y) = ((3 - p.bx.left) as f32 + 0.5, (-1 - p.bx.top) as f32 + 0.5);
        p.stroke.get_or_insert_with(Stroke::new).to(&mut p.canvas, &brush, x, y);
    }
    fe.end_stroke().unwrap();
    let o = fe.open.as_mut().unwrap();
    let g = o.font().glyph(B).unwrap();
    assert_eq!((g.record.width, g.record.height), (4, 2), "the ink grew right");
    assert_eq!(g.record.x_offset + g.record.advance, 3, "the pen step is kept");
    assert!(o.edited());
    assert_eq!(o.step(false).as_deref(), Some("U+0042 'B' painted"));
    assert_eq!(o.font().glyph(B).unwrap().record.width, 2);
    assert!(!o.edited());
    assert!(o.step(true).is_some());
    assert_eq!(o.font().glyph(B).unwrap().record.width, 4);
}

#[test]
fn paint_inside_a_glyph_with_clear_edges_keeps_its_size_and_place() {
    let mut o = open();
    // Four by six with one white pixel, five above the baseline.
    let mut pixels = vec![0x0fff; 24];
    pixels[5] = 0xffff;
    let place = Metrics { advance: 4, x_offset: 0, y_offset: 5 };
    o.set_pixels(B, 4, 6, pixels, Some(place)).unwrap();
    let mut fe = FontEdit { open: Some(o), unit: Some(B), ..FontEdit::default() };
    let brush = Brush { size: 1.0, hardness: 1.0, ..Brush::default() };
    let was = {
        let p = fe.painting().unwrap();
        let (x, y) = ((2 - p.bx.left) as f32 + 0.5, (-3 - p.bx.top) as f32 + 0.5);
        p.stroke.get_or_insert_with(Stroke::new).to(&mut p.canvas, &brush, x, y);
        (p.bx.left, p.bx.top, p.bx.width, p.bx.height)
    };
    fe.end_stroke().unwrap();
    let r = fe.open.as_ref().unwrap().font().glyph(B).unwrap().record;
    assert_eq!((r.width, r.height, r.advance, r.x_offset, r.y_offset), (4, 6, 4, 0, 5));
    let p = fe.painting().unwrap();
    assert_eq!((p.bx.left, p.bx.top, p.bx.width, p.bx.height), was, "the canvas stays under the brush");
}

#[test]
fn metrics_and_kerning_edit_as_steps() {
    let mut o = open();
    o.set_metrics(A, Some(6), None, Some(7)).unwrap();
    let r = o.font().glyph(A).unwrap().record;
    assert_eq!((r.advance, r.x_offset, r.y_offset), (6, 0, 7));
    o.set_kerning(&[KernPair { first: b'B', second: b'A', amount: 2 }]).unwrap();
    assert_eq!(o.font().kerning(B, A), 2);
    assert_eq!(o.font().kerning(A, B), 0);
    o.step(false);
    assert_eq!(o.font().kerning(A, B), -1);
    // Record 0 (the space) has no pixels to give a record of its own.
    assert!(o.set_metrics(0x20, Some(9), None, None).is_err());
}

#[test]
fn a_drag_of_one_value_is_one_step() {
    let mut o = open();
    for advance in [5, 6, 7] {
        o.joined(Some(3), |o| o.set_metrics(A, Some(advance), None, None)).unwrap();
    }
    // Another glyph, and the same one in the next drag, are steps of their own.
    o.joined(Some(3), |o| o.set_metrics(B, Some(9), None, None)).unwrap();
    o.joined(Some(4), |o| o.set_metrics(B, Some(8), None, None)).unwrap();
    assert_eq!(o.changes, 2);
    let advance = |o: &OpenFont, unit| o.font().glyph(unit).unwrap().record.advance;
    o.step(false);
    assert_eq!(advance(&o, B), 9);
    o.step(false);
    assert_eq!((advance(&o, A), advance(&o, B)), (7, 3));
    o.step(false);
    assert_eq!(advance(&o, A), 4, "the whole drag");
    assert!(!o.can_undo());
    assert_eq!(advance(&o, A), o.was().glyph(A).unwrap().record.advance);
    // An edit with no number never joins.
    o.set_metrics(A, Some(6), None, None).unwrap();
    o.set_metrics(A, Some(7), None, None).unwrap();
    o.step(false);
    assert_eq!(advance(&o, A), 6);
    o.joined(Some(5), |o| o.set_metrics(A, Some(8), None, None)).unwrap();
    o.step(false);
    o.joined(Some(5), |o| o.set_metrics(A, Some(9), None, None)).unwrap();
    o.step(false);
    assert_eq!(advance(&o, A), 6, "a step that was undone is not joined");
}

#[test]
fn italic_slants_a_range_and_keeps_the_pen() {
    let mut o = open();
    let n = o.italic(&parse_units("A-B", &o.rows).unwrap(), SLANT).unwrap();
    assert_eq!(n, 2);
    let r = o.font().glyph(A).unwrap().record;
    assert!(r.width > 3, "A leans past its width: {}", r.width);
    assert_eq!(r.x_offset + r.advance, 4);
    assert!(o.italic(&[0x20], SLANT).is_err(), "the space has nothing to slant");
}

#[test]
fn a_ttf_imports_at_a_size_upright_and_italic() {
    let ttf = crate::theme::INTER_REGULAR;
    let mut o = open();
    let units = parse_units("C-E", &o.rows).unwrap();
    let (done, left) = o.import(ttf, 24.0, &units, 0.0).unwrap();
    assert_eq!(done, units);
    assert!(left.is_empty(), "{left:?}");
    let c = o.font().glyph(u16::from(b'C')).unwrap();
    assert!(c.record.height >= 15 && c.record.height <= 22, "{:?}", c.record);
    assert!(c.record.y_offset >= c.record.height as i16 - 1, "C sits on the baseline");
    assert!(c.pixels.iter().any(|p| p >> 12 == 15));
    let upright = c.record.width;
    let (_, _) = o.import(ttf, 24.0, &[u16::from(b'C')], SLANT).unwrap();
    assert!(o.font().glyph(u16::from(b'C')).unwrap().record.width > upright);
    // A unit the face lacks is left out with why.
    let (_, left) = rasterise(ttf, 12.0, &[0xe000], 0.0).unwrap();
    assert_eq!(left[0].0, 0xe000);
    assert!(rasterise(b"not a font", 12.0, &[A], 0.0).is_err());
    assert!(rasterise(ttf, 400.0, &[A], 0.0).is_err());
}

#[test]
fn the_sample_and_the_sheet_draw() {
    let o = open();
    let s = o.sample("AB A").unwrap();
    assert!(s.width >= 9 && s.height == 11, "{}x{}", s.width, s.height);
    assert!(s.rgba.chunks_exact(4).any(|p| p[3] == 255));
    // A cell is a line of ten and the widest glyph, five at the least, with
    // a pixel round it. Both stand on the ninth row, A eight tall.
    assert_eq!(o.cell(), [7, 12]);
    let cells = o.cells(&[A, B], [7, 12], 2);
    assert_eq!((cells.width, cells.height), (14, 12));
    let ink = |x: u32, y: u32| cells.rgba[((y * 14 + x) * 4 + 3) as usize] == 255;
    assert!(ink(2, 1) && ink(4, 8) && !ink(2, 0) && !ink(2, 9) && !ink(5, 8));
    assert!(ink(9, 7) && ink(10, 8) && !ink(9, 6) && !ink(9, 9));
    let sheet = o.sheet(&[A, B], 12, 16);
    assert_eq!((sheet.width, sheet.height), (192, 12));
    assert!(sheet.rgba.chunks_exact(4).filter(|p| p[3] == 255).count() >= 3 * 8 + 4);
}

#[test]
fn save_writes_outside_git_and_refuses_inside() {
    let t = Temp::new("save");
    let mut o = open();
    o.set_metrics(A, Some(5), None, None).unwrap();
    let out = t.0.join("out").join("conduit-8");
    o.save(&out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), o.bytes);
    assert_eq!(o.saved.as_deref(), Some(out.as_path()));
    std::fs::create_dir_all(t.0.join("repo").join(".git")).unwrap();
    let err = o.save(&t.0.join("repo").join("conduit-8")).unwrap_err();
    assert!(err.contains("Git checkout"), "{err}");
    o.origin = Origin::Disc(out.clone());
    assert!(o.save(&out).unwrap_err().contains("disc image"));
}

#[test]
fn switching_fonts_checks_changes_after_save_and_keeps_history() {
    let t = Temp::new("switch-after-save");
    for name in ["one-8", "two-8"] {
        std::fs::write(t.0.join(name), invented()).unwrap();
    }
    let mut fe = FontEdit::default();
    fe.set_origin(Some(Origin::Folder(t.0.clone())));
    fe.open_font("one-8", false).unwrap();
    let first = fe.open.as_mut().unwrap();
    first.set_metrics(A, Some(6), None, None).unwrap();
    first.save(&t.0.join("saved/one-8")).unwrap();
    assert!(first.edited());
    assert!(!first.unsaved());
    first.set_metrics(A, Some(9), None, None).unwrap();
    assert!(fe.open_font("two-8", false).unwrap_err().contains("unsaved"));
    let first = fe.open.as_mut().unwrap();
    assert_eq!(first.name, "one-8");
    first.step(false);
    assert!(!first.unsaved());
    first.step(false);
    assert!(first.unsaved(), "the original differs from the saved copy");
    first.step(true);
    fe.save_path = "saved/one-8".into();
    fe.open_font("two-8", false).unwrap();
    assert!(fe.save_path.is_empty());
    assert_eq!(fe.open.as_ref().unwrap().name, "two-8");
}

/// A Studio over a folder of the invented fonts `names`, its origin pinned.
fn app_over(t: &Temp, names: &[&str]) -> crate::app::App {
    for name in names {
        std::fs::write(t.0.join(name), invented()).unwrap();
    }
    let mut app = crate::app::App::new();
    app.set_data_root(t.0.join("data"));
    app.font_edit.set_origin(Some(Origin::Folder(t.0.clone())));
    app.font_edit.pinned = true;
    app
}

fn open_name(app: &crate::app::App) -> Option<&str> {
    app.font_edit.open.as_ref().map(|o| o.name.as_str())
}

#[test]
fn a_missing_font_says_where_and_leaves_the_open_one() {
    // No source: nothing to list, nothing to open.
    let mut fe = FontEdit::default();
    assert!(fe.list.is_err());
    assert!(fe.open_font("conduit-8", false).unwrap_err().contains("no fonts are open"));
    // A folder that is gone lists as an error naming it.
    let t = Temp::new("missing");
    fe.set_origin(Some(Origin::Folder(t.0.join("gone"))));
    assert!(fe.list.as_ref().unwrap_err().contains("gone"));
    // A listed font whose file went since: the read names the path, and the
    // font that was open stays open.
    let mut app = app_over(&t, &["one-8", "two-8"]);
    app.dispatch(crate::app::Action::OpenFont("one-8".into()));
    assert_eq!(open_name(&app), Some("one-8"));
    std::fs::remove_file(t.0.join("two-8")).unwrap();
    app.dispatch(crate::app::Action::OpenFont("two-8".into()));
    assert_eq!(open_name(&app), Some("one-8"));
    let why = app.font_edit.status.clone().unwrap().unwrap_err();
    assert!(why.contains("two-8"), "{why}");
    // A name the folder never had.
    assert!(app.font_edit.open_font("nope", false).unwrap_err().contains("no font \"nope\""));
}

#[test]
fn an_empty_glyph_opens_paints_and_counts_as_a_change() {
    let mut fe = FontEdit { open: Some(open()), unit: Some(0x20), ..FontEdit::default() };
    let o = fe.open.as_ref().unwrap();
    // The space has no pixels: no bitmap, a clear cell, a box the pen wide.
    assert_eq!(o.glyph_rgba(0x20), None);
    assert!(o.sheet(&[0x20], 12, 16).rgba.chunks_exact(4).all(|p| p[3] == 0));
    let bx = EditBox::of(&o.font(), 0x20).unwrap();
    assert!(bx.rgba.chunks_exact(4).all(|p| p[3] == 0));
    let r = bx.replacement(&bx.rgba);
    assert_eq!((r.width, r.height, r.advance), (1, 1, 3), "unpainted: a clear pixel that keeps the pen");
    // A unit the font lacks is an empty box too, and no grid cell.
    assert!(EditBox::of(&o.font(), u16::from(b'C')).is_ok());
    assert!(search_units(&o.rows, "C").is_empty());
    assert_eq!(o.changes, 0);
    let brush = Brush { size: 1.0, hardness: 1.0, ..Brush::default() };
    {
        let p = fe.painting().unwrap();
        let (x, y) = ((-p.bx.left) as f32 + 0.5, (-1 - p.bx.top) as f32 + 0.5);
        p.stroke.get_or_insert_with(Stroke::new).to(&mut p.canvas, &brush, x, y);
    }
    fe.end_stroke().unwrap();
    let o = fe.open.as_ref().unwrap();
    assert!(o.glyph_rgba(0x20).is_some(), "the space has ink now");
    assert_eq!(o.font().glyph(0x20).unwrap().record.x_offset + o.font().glyph(0x20).unwrap().record.advance, 3);
    assert_eq!(o.changes, 1);
}

#[test]
fn the_glyph_search_takes_ranges_characters_and_codes() {
    let o = open();
    assert_eq!(search_units(&o.rows, ""), [0x20, A, B]);
    assert_eq!(search_units(&o.rows, "B"), [B]);
    assert_eq!(search_units(&o.rows, "A-Z"), [A, B]);
    assert_eq!(search_units(&o.rows, "U+0041"), [A]);
    assert_eq!(search_units(&o.rows, "u+004"), [A, B], "a label's part, case aside");
    assert!(search_units(&o.rows, "zz").is_empty());
}

#[test]
fn the_write_chip_counts_what_differs_from_the_file() {
    let mut o = open();
    o.set_metrics(A, Some(6), None, None).unwrap();
    assert_eq!(o.changes, 1);
    o.set_metrics(A, Some(7), None, None).unwrap();
    assert_eq!(o.changes, 1, "one glyph, however many steps");
    o.set_kerning(&[]).unwrap();
    assert_eq!(o.changes, 2);
    let c = o.changed.unwrap();
    assert_eq!((c.characters, c.kerning, c.line), (1, true, false));
    assert_eq!(c.pairs, font::Font::parse(&invented()).unwrap().header.kerning.len(), "every pair is gone");
    assert!(c.words().starts_with("1 character, "), "{}", c.words());
    o.step(false);
    o.step(false);
    o.step(false);
    assert_eq!(o.changed.unwrap(), Changes::default());
    assert_eq!(o.changes, 0, "undone back to the file");
    assert_eq!(count_changes(&o.bytes, &invented()), 0);
}

#[test]
fn switching_fonts_with_unsaved_edits_waits_on_the_one_list() {
    use crate::app::pending_edits::PendingEdit;
    use crate::app::{Action, Answer};
    let t = Temp::new("switch-list");
    let mut app = app_over(&t, &["one-8", "two-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    app.font_edit.open.as_mut().unwrap().set_metrics(A, Some(6), None, None).unwrap();
    let row = PendingEdit::font("one-8");

    // Cancel keeps the font and its edits.
    app.dispatch(Action::OpenFont("two-8".into()));
    assert_eq!(app.pending(), Some(&Action::OpenFont("two-8".into())));
    assert_eq!(app.pending_list().unwrap().edits, [row.clone()]);
    app.resolve(Answer::Cancel);
    assert!(app.pending().is_none());
    assert_eq!(open_name(&app), Some("one-8"));
    assert!(app.font_edit.open.as_ref().unwrap().unsaved());

    // Save all with no output file: the row stays and says why.
    app.dispatch(Action::OpenFont("two-8".into()));
    app.resolve(Answer::Save);
    let why = app.pending_list().unwrap().failure(&row).unwrap().to_owned();
    assert!(why.contains("output file"), "{why}");
    assert_eq!(open_name(&app), Some("one-8"));
    app.resolve(Answer::Cancel);

    // Save all with one writes it, then opens the other font.
    let out = t.0.join("out").join("one-8");
    app.font_edit.save_path = out.display().to_string();
    let edited = app.font_edit.open.as_ref().unwrap().bytes.clone();
    app.dispatch(Action::OpenFont("two-8".into()));
    app.resolve(Answer::Save);
    assert!(app.pending().is_none());
    assert_eq!(open_name(&app), Some("two-8"));
    assert_eq!(std::fs::read(&out).unwrap(), edited);

    // Discard drops the edits and opens the other font.
    app.font_edit.open.as_mut().unwrap().set_metrics(B, Some(5), None, None).unwrap();
    app.dispatch(Action::OpenFont("one-8".into()));
    assert_eq!(app.pending_list().unwrap().edits, [PendingEdit::font("two-8")]);
    app.resolve(Answer::Discard);
    assert_eq!(open_name(&app), Some("one-8"));
    assert!(!app.font_edit.open.as_ref().unwrap().unsaved());
    assert_eq!(std::fs::read(t.0.join("two-8")).unwrap(), invented(), "the source was never written");

    // Nothing unsaved: it opens at once.
    app.dispatch(Action::OpenFont("two-8".into()));
    assert!(app.pending().is_none());
    assert_eq!(open_name(&app), Some("two-8"));
}

#[test]
fn a_font_row_reviews_on_the_fonts_page_and_saves_on_its_own() {
    use crate::app::Action;
    use crate::app::pending_edits::PendingEdit;
    use crate::app::shell::{LinkPage, Page};
    let t = Temp::new("row-review");
    let mut app = app_over(&t, &["one-8", "two-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    app.font_edit.open.as_mut().unwrap().set_metrics(A, Some(6), None, None).unwrap();
    let row = PendingEdit::font("one-8");
    assert!(row.saves_here(), "Save all and the row's Save are offered");

    // Review: the Fonts page on the edited font, the other font not opened.
    app.dispatch(Action::OpenFont("two-8".into()));
    app.review_pending(&row);
    assert!(app.pending().is_none());
    assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
    assert_eq!(open_name(&app), Some("one-8"));
    assert!(app.font_edit.open.as_ref().unwrap().unsaved());

    // The row's own Save writes it; nothing is left, so the other opens.
    let out = t.0.join("one-8-out");
    app.font_edit.save_path = out.display().to_string();
    app.dispatch(Action::OpenFont("two-8".into()));
    app.save_pending_row(&row);
    assert!(app.pending().is_none());
    assert_eq!(open_name(&app), Some("two-8"));
    assert!(out.exists());
}

#[test]
fn a_saved_font_reopens_as_it_was_saved() {
    use crate::app::Action;
    let t = Temp::new("save-reopen");
    let mut app = app_over(&t, &["one-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    let o = app.font_edit.open.as_mut().unwrap();
    o.set_metrics(A, Some(6), None, Some(7)).unwrap();
    o.set_kerning(&[KernPair { first: b'B', second: b'A', amount: 2 }]).unwrap();
    assert_eq!(o.changes, 2);
    let out_dir = t.0.join("out");
    app.font_edit.save_path = out_dir.join("one-8").display().to_string();
    app.save_font_draft().unwrap();
    let o = app.font_edit.open.as_ref().unwrap();
    assert_eq!((o.changes, o.unsaved(), o.edited()), (0, false, true));
    let saved = o.bytes.clone();
    assert!(app.font_draft().is_none(), "nothing for the list to ask about");

    // The saved folder, opened as the origin: the same font, clean.
    app.font_edit.set_origin(Some(Origin::Folder(out_dir.clone())));
    app.dispatch(Action::OpenFont("one-8".into()));
    assert!(app.pending().is_none());
    let o = app.font_edit.open.as_ref().unwrap();
    assert_eq!(o.origin, Origin::Folder(out_dir));
    assert_eq!(o.bytes, saved);
    assert_eq!((o.changes, o.unsaved(), o.edited()), (0, false, false));
    let r = o.font().glyph(A).unwrap().record;
    assert_eq!((r.advance, r.y_offset), (6, 7));
    assert_eq!(o.font().kerning(B, A), 2);
    assert_eq!(count_changes(&o.bytes, &invented()), 2, "against the original: A and the kerning");
}

#[test]
fn the_keys_save_and_step_the_open_font_on_the_fonts_page() {
    use crate::app::Action;
    use crate::app::edit_owner::EditOwner;
    let t = Temp::new("keys");
    let mut app = app_over(&t, &["one-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    app.open_page("fonts").unwrap();
    // No output file yet: File > Save and Cmd+S are off, and say why.
    assert_eq!(app.save_action(), Err(super::NO_OUTPUT_HERE));
    // Nothing to undo: off, and never a step of an editor behind the page.
    assert_eq!(app.edit_owner(true), None);
    app.font_edit.open.as_mut().unwrap().set_metrics(A, Some(6), None, None).unwrap();
    assert_eq!(app.edit_owner(true), Some(EditOwner::Font));
    app.dispatch(Action::Undo);
    let o = app.font_edit.open.as_ref().unwrap();
    assert!(!o.can_undo() && o.can_redo(), "Cmd+Z took the glyph's step");
    assert_eq!(app.edit_owner(false), Some(EditOwner::Font));
    app.dispatch(Action::Redo);
    assert!(app.font_edit.open.as_ref().unwrap().unsaved());
    // With an output, Save writes the font.
    let out = t.0.join("one-8-out");
    app.font_edit.save_path = out.display().to_string();
    assert_eq!(app.save_action(), Ok(Action::SaveFont));
    app.dispatch(Action::SaveFont);
    assert!(out.exists());
    assert!(!app.font_edit.open.as_ref().unwrap().unsaved());
}

#[test]
fn a_same_name_font_of_another_source_is_another_font() {
    use crate::app::Action;
    let a = Temp::new("source-a");
    let b = Temp::new("source-b");
    std::fs::write(b.0.join("one-8"), invented()).unwrap();
    let mut app = app_over(&a, &["one-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    app.font_edit.open.as_mut().unwrap().set_metrics(A, Some(6), None, None).unwrap();
    app.font_edit.save_path = a.0.join("one-8-out").display().to_string();
    // The source moves to B: the open font is still A's, and picking B's
    // font of the same name asks about A's edits first.
    app.font_edit.set_origin(Some(Origin::Folder(b.0.clone())));
    assert!(app.font_switch_drops("one-8"));
    app.dispatch(Action::OpenFont("one-8".into()));
    assert!(app.pending().is_some(), "A's unsaved edits wait on the list");
    assert_eq!(app.font_edit.open.as_ref().unwrap().origin, Origin::Folder(a.0.clone()));
    app.resolve(crate::app::Answer::Discard);
    // Opened: B's font, with B's output, not A's.
    let o = app.font_edit.open.as_ref().unwrap();
    assert_eq!((o.name.as_str(), &o.origin), ("one-8", &Origin::Folder(b.0.clone())));
    assert!(app.font_edit.save_path.is_empty(), "the output is bound to the new font");
}

/// A draft with no output file is never stranded: the list's row says
/// where to name one (Save font as… or Saves to), and Save font as… names
/// it and writes the font, after which the held quit saves and goes on.
#[test]
fn a_draft_with_no_output_file_says_how_to_name_one_and_save_as_does() {
    use crate::app::pending_edits::PendingEdit;
    use crate::app::{Action, Answer};
    let t = Temp::new("save-as");
    let mut app = app_over(&t, &["one-8"]);
    app.dispatch(Action::OpenFont("one-8".into()));
    app.font_edit.open.as_mut().unwrap().set_metrics(A, Some(6), None, None).unwrap();
    assert!(app.font_edit.save_path.is_empty());
    app.dispatch(Action::Quit);
    let row = PendingEdit::font("one-8");
    assert!(app.pending_list().is_some_and(|l| l.edits.contains(&row)));
    app.save_pending_row(&row);
    let why = app.pending_list().and_then(|l| l.failure(&row)).expect("the row says why").to_owned();
    assert!(why.contains("Save font as") && why.contains("Saves to"), "{why}");
    assert!(!app.should_quit());

    // Saved in a folder inside a Git checkout it is refused and names nothing.
    std::fs::create_dir_all(t.0.join("repo").join(".git")).unwrap();
    assert!(app.save_font_draft_as(&t.0.join("repo").join("one-8")).is_err());
    assert!(app.font_edit.save_path.is_empty());

    let out = t.0.join("out").join("one-8");
    app.save_font_draft_as(&out).unwrap();
    assert_eq!(app.font_edit.save_path, out.display().to_string());
    assert!(!app.font_edit.open.as_ref().unwrap().unsaved());
    assert_eq!(std::fs::read(&out).unwrap(), app.font_edit.open.as_ref().unwrap().bytes);
    app.resolve(Answer::Save);
    assert!(app.should_quit(), "nothing is left unsaved");
}
