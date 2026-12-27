//! Studio's own source as the tests that hold it to a rule read it ("a fold
//! is `theme::fold`", "a colour is a token"). They look for a call by its
//! words, and those stand in other places too: in a comment, in the samples
//! a scan is tested on, in the list of what it looks for. [`code`] has the
//! calls alone, each where it is in the file.

/// `text` with its comments, and what its texts and characters say, as
/// spaces. Lines and places stay: byte `n` of it is byte `n` of `text`.
pub(crate) fn code(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = b.to_vec();
    let mut at = 0;
    while at < b.len() {
        let rest = &b[at..];
        // What is words, from `at`, and how long the whole of it is.
        let (words, end) = if rest.starts_with(b"//") {
            let end = rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
            (0..end, end)
        } else if rest.starts_with(b"/*") {
            let end = comment(rest);
            (0..end, end)
        } else if let Some(marks) = raw(b, at) {
            // From its first `#` or quote, to as many `#` after the last.
            let mut close = vec![b'"'];
            close.resize(marks + 1, b'#');
            let from = marks + 1;
            let len = rest[from..].windows(close.len()).position(|w| w == close).unwrap_or(rest.len() - from);
            (from..from + len, (from + len + close.len()).min(rest.len()))
        } else if rest[0] == b'"' {
            quoted(rest, b'"')
        } else if letter(rest) {
            quoted(rest, b'\'')
        } else {
            (0..0, 1)
        };
        for c in &mut out[at + words.start..at + words.end] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
        at += end;
    }
    String::from_utf8(out).expect("a character is blanked whole")
}

/// [`code`] of a file but for the module of tests at its end.
pub(crate) fn shipped(text: &str) -> String {
    let tests = ["#[cfg(test)]\nmod ", "#[cfg(all(test, feature = \"native\"))]\nmod "];
    let end = tests.iter().filter_map(|t| text.find(t)).min().unwrap_or(text.len());
    code(&text[..end])
}

/// How long the comment `b` starts with is, with those in it.
fn comment(b: &[u8]) -> usize {
    let (mut at, mut deep) = (0, 0);
    while at < b.len() {
        let (opens, closes) = (b[at..].starts_with(b"/*"), b[at..].starts_with(b"*/"));
        deep += i32::from(opens) - i32::from(closes);
        at += if opens || closes { 2 } else { 1 };
        if deep == 0 {
            break;
        }
    }
    at
}

/// What is between the quote `b` starts with and the next `close`, and how
/// long it is with both.
fn quoted(b: &[u8], close: u8) -> (std::ops::Range<usize>, usize) {
    let mut at = 1;
    while at < b.len() && b[at] != close {
        at += if b[at] == b'\\' { 2 } else { 1 };
    }
    let end = at.min(b.len());
    (1..end, (end + 1).min(b.len()))
}

/// Where `b[at..]` is the `#` or the quote after a raw text's `r`, how many
/// `#` it has.
fn raw(b: &[u8], at: usize) -> Option<usize> {
    let marks = b[at..].iter().take_while(|c| **c == b'#').count();
    let before = &b[..at];
    let r = before.strip_suffix(b"r")?;
    let r = r.strip_suffix(b"b").or_else(|| r.strip_suffix(b"c")).unwrap_or(r);
    let word = r.last().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
    (!word && b.get(at + marks) == Some(&b'"')).then_some(marks)
}

/// Whether `b` starts with a character in its quotes, and not a lifetime.
fn letter(b: &[u8]) -> bool {
    let Some(rest) = b.strip_prefix(b"'") else { return false };
    let Some(first) = rest.first() else { return false };
    // As long as the character that starts with that byte.
    let long = match *first {
        b'\\' => return true,
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    };
    rest.get(long) == Some(&b'\'')
}

#[test]
fn a_call_in_words_is_none() {
    let has = |text: &str| code(text).contains("ui.button(");
    assert!(has("if ui.button(\"Go\") {}"));
    for words in [
        "// ui.button(\"Go\")",
        "/* one /* in */ another ui.button( */",
        "assert_eq!(n(\"ui.button(\\\"b\\\"); ui.button(\"), 1);",
        "let s = r#\"a \"quoted\" ui.button( \"#;",
        "let s = br\"\\\"; let t = \"ui.button(\";",
    ] {
        assert!(!has(words), "{words}");
    }
    // What comes after the words is code again.
    for text in ["f(\"\\\\\"); ui.button(", "f('\"'); ui.button(", "f('\\''); ui.button(", "fn f<'a>(s: &'a str) { ui.button(", "/* a */ ui.button(", "r#type; ui.button(", "f(\"http://x\"); ui.button("] {
        assert!(has(text), "{text}");
    }
}

#[test]
fn code_stays_where_it_is() {
    let text = "a(\"\u{e9}\n(\", '\u{2026}'); // \u{e9}\nb();\n";
    let code = code(text);
    assert_eq!(code.len(), text.len());
    assert_eq!(code.find("b()"), text.find("b()"));
    assert_eq!(code.lines().count(), text.lines().count());
    assert_eq!(code.matches('(').count(), 2, "{code}");
}

#[test]
fn the_tests_at_a_files_end_are_not_shipped() {
    assert_eq!(shipped("fn a() {}\n#[cfg(test)]\nmod tests { fn b() {} }\n"), "fn a() {}\n");
    assert!(shipped("#[cfg(test)]\nuse x;\nfn a() {}\n").contains("fn a"));
}
