//! A value nothing changes is plain words (docs/apps/studio/component-kit.md,
//! "Checks"): [`Shown`](super::field::Shown) and a
//! [`TagField`](super::field::TagField) that is off draw no box and no mark.
//! This finds the fields of the screens that could never be changed: a combo
//! whose list is empty, and a field whose reason to be off is always there.
//! A field that is off for now, with a reason that comes and goes, keeps its
//! box.

use std::path::Path;

use crate::source_scan;

/// The fields that take a value.
const FIELDS: [&str; 8] = ["Combo::new(", "Number::new(", "TextField::new(", "Slider::new(", "Search::new(", "Vector {", "StringField {", "ColourField::new("];

/// The end of the calls made on the field that begins at `at`: the first `;`,
/// or the first bracket closed that it did not open.
fn whole(code: &str, at: usize) -> &str {
    let mut deep = 0;
    for (n, c) in code[at..].char_indices() {
        match c {
            '(' | '[' | '{' => deep += 1,
            ')' | ']' | '}' if deep == 0 => return &code[at..at + n],
            ')' | ']' | '}' => deep -= 1,
            ';' if deep == 0 => return &code[at..at + n],
            _ => {}
        }
    }
    &code[at..]
}

/// `code` without what is inside a closure: what a list holds is not the
/// field's.
fn calls(code: &str) -> &str {
    code.split(".list(").next().unwrap_or(code)
}

/// Whether `tight` has a reason after `lead` that is always there: a text, or
/// a constant.
fn always(tight: &str, lead: &str) -> bool {
    tight.match_indices(lead).any(|(at, _)| {
        let why = &tight[at + lead.len()..];
        why.starts_with('"')
            || why.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().is_some_and(|w| w.len() > 1 && !w.chars().any(|c| c.is_ascii_lowercase()))
    })
}

/// The lines of `text`, from 1, with a field that can never be changed.
fn never(text: &str) -> Vec<usize> {
    let code = source_scan::shipped(text);
    let mut out = Vec::new();
    for field in FIELDS {
        for (at, _) in code.match_indices(field) {
            let of = whole(&code, at);
            let tight: String = of.split_whitespace().collect();
            if tight.contains(".list(ui,||{})") || always(calls(&tight), ".off(Some(") || always(calls(&tight), "off:Some(") {
                out.push(code[..at].matches('\n').count() + 1);
            }
        }
    }
    out.sort_unstable();
    out
}

fn all(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn a_value_nothing_changes_is_plain_words() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    all(&src, &mut files);
    let mut found = Vec::new();
    for path in files {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if super::raw::screen(&name) {
            found.extend(never(&std::fs::read_to_string(&path).unwrap()).into_iter().map(|line| format!("{name}:{line}")));
        }
    }
    assert!(found.is_empty(), "nothing ever changes these: draw each with field::Shown, and say why in its tip: {found:#?}");
}

#[test]
fn a_field_that_is_off_for_now_is_let_be() {
    let n = |s: &str| never(s).len();
    assert_eq!(n("Combo::new(\"a\", tip, now, w).off(Some(\"It is made with the clip\")).list(ui, || {});"), 1);
    assert_eq!(n("Combo::new(\"a\", tip, now, w).list(ui, || {});"), 1);
    assert_eq!(n("Number::new(\"a\", tip, w).off(Some(MADE_WITH_IT)).show(ui, &mut v);"), 1);
    assert_eq!(n("let x = Number::new(\"a\", tip, w)\n    .off(Some(\"No\"))\n    .show(ui, &mut v);"), 1);
    assert_eq!(n("Vector { id, tip, off: Some(\"No\"), width }.show(ui, &mut v);"), 1);
    assert_eq!(n("Number::new(\"a\", tip, w).off(off).show(ui, &mut v);"), 0);
    assert_eq!(n("Number::new(\"a\", tip, w).off(Some(why)).show(ui, &mut v);"), 0);
    assert_eq!(n("Number::new(\"a\", tip, w).off(missing.then_some(\"No\")).show(ui, &mut v);"), 0);
    // A row of its list may be off, and so may the button after it.
    assert_eq!(n("Combo::new(\"a\", tip, now, w).list(ui, || { MenuRow::new(\"b\", \"None\").off(Some(\"No\")).show(ui); });"), 0);
    assert_eq!(n("f(Combo::new(\"a\", tip, now, w).show(ui)); Button::new(\"b\", \"Go\", \"Goes\").off(Some(\"No\")).show(ui);"), 0);
    assert_eq!(n("// Combo::new(\"a\", tip, now, w).list(ui, || {});"), 0);
}
