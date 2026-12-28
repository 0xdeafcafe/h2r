//! The Fonts page as a person works it, over a folder of invented fonts (no
//! game data).

use font::KernPair;

use super::*;
use crate::app::font_edit::tests::invented;
use crate::app::shell_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};

const PAGE: &str = "screen-fonts>";
const LIST: &str = "pane-fonts-fonts>";
const YOURS: &str = "pane-fonts-line>";
const SIDE: &str = "pane-fonts-about>";
const TOOLS: &str = "tools-fonts>";
const A: u16 = b'A' as u16;
const B: u16 = b'B' as u16;

fn step(h: &mut Headless, app: &mut App, step: Step) {
    let said = format!("{step:?}");
    h.step(app, &step).unwrap_or_else(|e| panic!("{said}: {e}"));
    h.frames(app, 3).unwrap();
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    step(h, app, Step::Click(part.to_owned(), Mouse::Left));
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    step(h, app, Step::Key(key, 1));
}

/// `test` on the page over two fonts, of which the game calls `title` first.
fn page(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("fonts-page");
    for name in ["small", "title"] {
        std::fs::write(t.0.join(name), invented()).unwrap();
    }
    std::fs::write(t.0.join("font_table.txt"), b"title\r\nsmall\r\n").unwrap();
    let mut app = App::new();
    app.font_edit.set_origin(Some(Origin::Folder(t.0.clone())));
    app.font_edit.pinned = true;
    app.open_page("fonts").unwrap();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 5).unwrap();
    test(&mut h, &mut app);
}

fn open(app: &App) -> &font_edit::OpenFont {
    app.font_edit.open.as_ref().expect("a font is open")
}

fn pairs(app: &App) -> Vec<KernPair> {
    open(app).font().header.kerning.clone()
}

#[test]
fn a_font_is_open_at_once_and_the_list_opens_the_others() {
    page(|h, app| {
        assert_eq!(open(app).name, "title", "the one the game calls first");
        assert_eq!(app.font_edit.unit, Some(A));
        assert!(h.scene.find(&format!("{PAGE}###fonts-cells")).is_ok());
        press(h, app, &format!("{LIST}###font-row-small"));
        assert_eq!(open(app).name, "small");
        assert_eq!(app.font_edit.unit, Some(A));
        key(h, app, Key::DownArrow);
        assert_eq!(open(app).name, "title", "the list has the arrows");
    });
}

#[test]
fn the_sheet_and_a_character_are_worked_by_keys_alone() {
    page(|h, app| {
        press(h, app, &format!("{PAGE}###fonts-cells"));
        key(h, app, Key::Home);
        assert_eq!(app.font_edit.unit, Some(0x20));
        key(h, app, Key::End);
        assert_eq!(app.font_edit.unit, Some(B));
        key(h, app, Key::Enter);
        assert!(h.scene.find(&format!("{PAGE}###font-glyph")).is_ok(), "Return shows it large");
        assert!(h.scene.find(&format!("{PAGE}###fonts-inset-cells")).is_ok());
        key(h, app, Key::Comma);
        assert_eq!(app.font_edit.unit, Some(A));
        // The first press puts the mark in the middle. The letter is on its
        // left.
        for _ in 0..3 {
            key(h, app, Key::LeftArrow);
        }
        assert!(!open(app).unsaved());
        key(h, app, Key::Delete);
        assert!(open(app).unsaved(), "Delete clears the pixel under the mark");
        assert!(h.scene.find(&format!("{PAGE}###fonts-inset-cells")).is_ok());
        assert!(h.scene.find(&format!("{YOURS}##fonts-text")).is_ok());
        app.font_step(false);
        assert!(!open(app).unsaved(), "it is one step");
        key(h, app, Key::Escape);
        assert!(h.scene.find(&format!("{PAGE}###fonts-cells")).is_ok());
    });
}

#[test]
fn closing_the_inset_preserves_the_picked_character_and_the_line() {
    page(|h, app| {
        app.font_edit.show_glyph = Some((B, Some("ABBA".into()), 3));
        h.frames(app, 3).unwrap();
        let cells = format!("{PAGE}###fonts-inset-cells");
        assert!(h.scene.find(&cells).is_ok());
        assert_eq!(app.font_edit.unit, Some(B));
        press(h, app, &format!("{TOOLS}##fonts-pin"));
        assert!(h.scene.find(&cells).is_err());
        assert!(h.scene.find(&format!("{PAGE}###font-glyph")).is_ok());
        press(h, app, &format!("{TOOLS}##fonts-pin"));
        assert!(h.scene.find(&cells).is_ok());
        assert_eq!(app.font_edit.unit, Some(B));
        assert!(h.scene.find(&format!("{YOURS}##fonts-text")).is_ok());
        assert!(!open(app).unsaved());
    });
}

#[test]
fn kerning_is_taken_away_put_back_and_added() {
    page(|h, app| {
        let source = pairs(app);
        assert_eq!(source.len(), 1);
        press(h, app, &format!("{SIDE}##kern-cut-0"));
        assert!(pairs(app).is_empty());
        press(h, app, &format!("{SIDE}###kern-back"));
        assert_eq!(pairs(app), source);
        press(h, app, &format!("{SIDE}##kern-next"));
        step(h, app, Step::Type("A".into()));
        press(h, app, &format!("{SIDE}###kern-add"));
        assert_eq!(pairs(app)[1..], [KernPair { first: b'A', second: b'A', amount: -1 }]);
        assert_eq!(open(app).changes, 1);
    });
}

#[test]
fn your_line_is_typed_under_the_page_and_shown_on_the_games_screen() {
    page(|h, app| {
        press(h, app, &format!("{YOURS}##fonts-text"));
        step(h, app, Step::Type("AB".into()));
        press(h, app, &format!("{TOOLS}###fonts-lens-2"));
        assert!(h.scene.find(&format!("{PAGE}###font-screen")).is_ok());
        press(h, app, &format!("{TOOLS}##fonts-screen-own"));
        assert!(app.font_edit.status.is_none());
    });
}

#[test]
fn a_search_that_finds_nothing_says_so_and_gives_them_back() {
    page(|h, app| {
        press(h, app, &format!("{TOOLS}##fonts-find"));
        step(h, app, Step::Type("zzz".into()));
        press(h, app, &format!("{PAGE}###fonts-no-match"));
        assert!(h.scene.find(&format!("{PAGE}###fonts-cells")).is_ok());
    });
}

#[test]
fn the_page_starts_on_the_a_or_the_first_with_anything_to_see() {
    let row = |unit, width| GlyphRow { unit, index: 1, width, height: width, advance: 1, x_offset: 0, y_offset: 0 };
    assert_eq!(first(&[row(0x20, 0), row(0x30, 4), row(A, 4)]), Some(A));
    assert_eq!(first(&[row(0x20, 0), row(0x30, 4)]), Some(0x30));
    assert_eq!(first(&[row(0x20, 0)]), Some(0x20));
    assert_eq!(first(&[]), None);
}

#[test]
fn the_open_font_is_the_same_file_of_the_same_source() {
    let (disc, folder) = (Origin::Disc("/a.iso".into()), Origin::Folder("/fonts".into()));
    assert!(is_open(Some(("Small", &disc)), Some(&disc), "small"));
    assert!(!is_open(Some(("small", &disc)), Some(&folder), "small"), "another source's");
    assert!(!is_open(Some(("small", &disc)), Some(&disc), "title"));
    assert!(!is_open(None, Some(&disc), "small"));
}

#[test]
fn a_letter_of_a_pair_is_one_the_game_can_kern() {
    assert_eq!(kernable("V"), Ok(b'V'));
    assert_eq!(kernable("U+0041"), Ok(b'A'));
    assert!(kernable("AV").unwrap_err().contains("one character"));
    assert!(kernable("A-Z").unwrap_err().contains("one character"));
    assert!(kernable("U+E100").unwrap_err().contains("255"));
}

#[test]
fn a_character_goes_by_itself_and_its_code() {
    assert_eq!(named(A), "A  U+0041");
    assert!(named(0x20).contains("U+0020"));
    assert_eq!(file_name(" /a/b/small "), "small");
}
