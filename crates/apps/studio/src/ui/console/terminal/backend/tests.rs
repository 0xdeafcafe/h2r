use super::{KeyStroke, TerminalBackend, fallback};
use std::sync::mpsc::{self, Receiver};
use vt100::Color;

const ARROW_UP: KeyStroke<'static> = KeyStroke {
    keycode: Some(126),
    plain: None,
    text: "",
    shift: false,
    alt: false,
    ctrl: false,
    repeat: false,
};

fn screen_contract(mut terminal: Box<dyn TerminalBackend>, replies: Receiver<Vec<u8>>) {
    // PTY reads can end in the middle of both control and Unicode sequences.
    for byte in "\x1b[38;2;42;52;62;4m界e\u{301}\x1b[?1h\x1b[?2004h\x1b[6n".bytes() {
        terminal.feed(&[byte]);
    }
    let view = terminal.view();
    assert_eq!((view.rows, view.cols), (2, 8));
    let first = view.cell(0, 0).unwrap();
    assert_eq!(first.text.as_str(), "界");
    assert_eq!(first.fg, Color::Rgb(42, 52, 62));
    assert!(first.underline);
    assert!(view.cell(0, 1).unwrap().wide_continuation);
    assert_eq!(view.cell(0, 2).unwrap().text.as_str(), "e\u{301}");
    assert_eq!(view.cursor, Some((0, 3)));
    assert!(view.application_cursor && view.bracketed_paste);
    assert_eq!(replies.try_recv().unwrap(), b"\x1b[1;4R");

    terminal.feed(b"\r\ntwo\r\nthree\x1b[?25l");
    assert_eq!(terminal.view().cursor, None);
    terminal.scroll(1);
    assert_eq!(terminal.view().cell(0, 0).unwrap().text.as_str(), "界");
    terminal.scroll_to_bottom();
    assert_eq!(terminal.view().cell(1, 0).unwrap().text.as_str(), "t");
    terminal.resize(3, 10);
    let view = terminal.view();
    assert_eq!((view.rows, view.cols), (3, 10));
    assert!(view.cell(3, 0).is_none());
    assert!(view.cell(0, 10).is_none());
}

#[test]
fn vt100_terminal_contract() {
    let (tx, rx) = mpsc::sync_channel(4);
    let mut backend = fallback::Backend::new(2, 8, tx);
    assert!(backend.encode_key(ARROW_UP).is_none());
    screen_contract(Box::new(backend), rx);
}

#[cfg(feature = "decline")]
#[test]
fn decline_terminal_contract() {
    let (tx, rx) = mpsc::sync_channel(4);
    let mut backend = super::decline::Backend::new(2, 8, tx);
    #[cfg(target_os = "macos")]
    for (mode, expected) in [(b'l', b"\x1b[A"), (b'h', b"\x1bOA")] {
        backend.feed(&[0x1b, b'[', b'?', b'1', mode]);
        let bytes = backend.encode_key(ARROW_UP).unwrap();
        assert_eq!(bytes, expected);
    }
    #[cfg(not(target_os = "macos"))]
    assert!(backend.encode_key(ARROW_UP).is_none());
    screen_contract(Box::new(backend), rx);
}

#[test]
fn fallback_copies_wrapped_text_and_both_columns_of_a_wide_cell() {
    let (send, _) = mpsc::sync_channel(1);
    let mut terminal = fallback::Backend::new(4, 5, send);
    terminal.feed("A界 BCD\r\nend".as_bytes());
    terminal.begin_selection((1, 1));
    terminal.extend_selection((0, 2));
    terminal.end_selection();
    assert_eq!(terminal.view().selected_cols(0), 1..5);
    assert_eq!(terminal.view().selected_cols(1), 0..2);
    assert_eq!(terminal.copy_text(), "界 BCD");
    terminal.begin_selection((1, 0));
    terminal.end_selection();
    assert_eq!(terminal.view().selected_cols(0), 0..0);
    assert_eq!(terminal.copy_text(), "A界 BCD\nend");
}
