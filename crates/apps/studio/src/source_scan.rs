//! Studio's own source as the tests that hold it to a rule read it ("a fold
//! is `kit::disclosure::fold`", "a colour is a token"). They look for a call by its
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

/// A raw widget call, including calls split across several lines.
fn raw_widgets(code: &str) -> impl Iterator<Item = (usize, &str)> {
    const METHODS: &[&str] = &[
        "button", "button_with_size", "small_button", "invisible_button", "invisible_button_flags",
        "arrow_button", "checkbox", "radio_button", "radio_button_bool",
        "input_text", "input_text_multiline", "input_text_imstr", "input_text_multiline_imstr",
        "input_int", "input_int_config", "input_float", "input_float_config", "input_float2",
        "input_float3", "input_float4", "input_double", "input_double_config", "input_scalar",
        "slider", "slider_config", "vertical_slider", "combo", "combo_simple_string",
        "begin_combo", "begin_combo_with_flags", "selectable", "selectable_config", "menu_item",
        "menu_item_config", "begin_menu", "begin_menu_with_enabled", "tab_bar", "tab_bar_with_flags",
        "tab_item", "tab_item_with_flags", "begin_table", "begin_table_with_flags",
        "begin_table_with_sizing", "color_button", "color_edit3", "color_edit3_config",
        "color_edit4", "color_edit4_config", "color_picker3", "color_picker4",
        "collapsing_header", "collapsing_header_with_close_button", "tree_node", "tree_node_config",
        "begin_modal_popup", "begin_modal_popup_config", "progress_bar", "text_link_open_url",
    ];

    fn word(end: &str) -> (&str, &str) {
        let start = end.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
        (start, &end[start.len()..])
    }

    // Dear ImGui's Ui::button and Drag::new each take one argument.
    // The kit's action group takes two and its selection sweep takes three.
    fn one_argument(args: &str) -> bool {
        let args = args.trim_start();
        if args.starts_with(')') {
            return false;
        }
        let mut depth = 0;
        for (at, c) in args.char_indices() {
            match c {
                ',' if depth == 0 => return args[at + 1..].trim_start().starts_with(')'),
                ')' if depth == 0 => return true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        false
    }

    code.match_indices('(').filter_map(|(open, _)| {
        let mut call = code[..open].trim_end();
        if let Some((head, _)) = call.strip_suffix('>').and_then(|call| call.rsplit_once("::<")) {
            call = head.trim_end();
        }
        let (before, method) = word(call);
        let before = before.trim_end();
        let receiver = before.strip_suffix('.').or_else(|| before.strip_suffix("::"));
        let ui = receiver.is_some_and(|receiver| matches!(word(receiver.trim_end()).1, "ui" | "Ui"));
        let method_call = before.ends_with('.') && (method != "button" || one_argument(&code[open + 1..]));
        let widget = METHODS.contains(&method) && (ui || method_call);
        let ffi = [
            "igButton", "igSmallButton", "igInvisibleButton", "igArrowButton", "igCheckbox", "igRadioButton",
            "igInputText", "igInputFloat", "igInputInt", "igInputScalar", "igSlider", "igVSlider",
            "igDragFloat", "igDragInt", "igDragScalar", "igBeginCombo", "igCombo", "igBeginMenu", "igMenuItem", "igBeginTabBar", "igBeginTabItem",
            "igBeginTable", "igSelectable", "igColorEdit", "igColorPicker", "igCollapsingHeader", "igTreeNode",
        ].iter().any(|prefix| method.starts_with(prefix));
        let owner = before.trim_end_matches(':');
        let owner = owner.strip_suffix('>').and_then(|owner| owner.rsplit_once("::<")).map_or(owner, |(owner, _)| owner);
        let builder = before.ends_with("::") && method == "new"
            && match word(owner).1 {
                "Drag" => one_argument(&code[open + 1..]),
                "Slider" => true,
                _ => false,
            };
        if !widget && !ffi && !builder {
            return None;
        }
        let line = code[..call.len() - method.len()].bytes().filter(|b| *b == b'\n').count() + 1;
        Some((line, method))
    })
}

/// Modules conditionally declared only for tests have their own source
/// files. Discover them from their declarations, just as inline test
/// modules are excluded by `without_test_items`.
pub(crate) fn test_modules(path: &std::path::Path, code: &str) -> Vec<std::path::PathBuf> {
    let parent = path.parent().unwrap();
    let module_dir = match path.file_stem().and_then(|name| name.to_str()) {
        Some("mod" | "lib" | "main") => parent.to_owned(),
        _ => path.with_extension(""),
    };
    let mut test_only = false;
    let mut modules = Vec::new();
    for line in code.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line == "#[cfg(test)]" || line.starts_with("#[cfg(all(test,") {
            test_only = true;
        } else if !line.starts_with("#[") {
            if test_only && let Some((_, name)) = line.split_once("mod ")
                && let Some(name) = name.strip_suffix(';')
            {
                let module = module_dir.join(name);
                modules.push(module.with_extension("rs"));
                modules.push(module);
            }
            test_only = false;
        }
    }
    modules
}

/// Blanks test items while keeping production code that follows them.
pub(crate) fn without_test_items(mut source: String) -> String {
    let mut ranges = Vec::new();
    for (at, _) in source.match_indices("#[") {
        let attr = &source[at..];
        if !attr.starts_with("#[test]") && !attr.starts_with("#[cfg(test)]")
            && !attr.starts_with("#[cfg(all(test,")
        {
            continue;
        }
        let Some(end) = attr.find(']') else { continue };
        let mut item = at + end + 1;
        loop {
            let tail = source[item..].trim_start();
            item = source.len() - tail.len();
            if !tail.starts_with("#[") {
                break;
            }
            let Some(end) = tail.find(']') else { break };
            item += end + 1;
        }
        let Some(end) = source[item..].find(['{', ';']) else { continue };
        let body = item + end;
        let mut depth = 0;
        let mut end = body;
        for byte in source.as_bytes()[body..].iter().copied() {
            end += 1;
            depth += i32::from(byte == b'{') - i32::from(byte == b'}');
            if depth == 0 {
                break;
            }
        }
        ranges.push(at..end);
    }
    for range in ranges.into_iter().rev() {
        let spaces: String = source[range.clone()].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
        source.replace_range(range, &spaces);
    }
    source
}

#[test]
fn the_widget_scan_distinguishes_a_value_drag_from_a_selection_sweep() {
    let source = r###"
        dear_imgui_rs::Drag::<f32, _>::new(format!("##axis-{i}")).build(ui, value);
        selection::Drag::new(ui, [start[0], start[1]], picked);
        ui.tab_item("Map");
        self.document_item(doc);
    "###;
    assert_eq!(raw_widgets(&code(source)).collect::<Vec<_>>(), [(2, "new"), (4, "tab_item")]);
}

#[test]
fn studio_widgets_draw_through_the_kit() {
    use std::path::{Path, PathBuf};

    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let ty = entry.file_type().unwrap();
            let path = entry.path();
            if ty.is_dir() {
                files(&path, out);
            } else if ty.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    files(&root, &mut paths);
    let sources: Vec<_> = paths.into_iter().map(|path| {
        let source = std::fs::read_to_string(&path).unwrap();
        (path, source)
    }).collect();
    let tests: Vec<_> = sources.iter().flat_map(|(path, source)| test_modules(path, &code(source))).collect();
    let kit = root.join("ui/kit");
    let mut found = Vec::new();
    for (path, source) in sources {
        if path.starts_with(&kit) || tests.iter().any(|test| path.starts_with(test)) {
            continue;
        }
        let code = without_test_items(code(&source));
        for (line, widget) in raw_widgets(&code) {
            found.push(format!("{}:{line}: {widget}", path.strip_prefix(&root).unwrap().display()));
        }
    }
    found.sort_unstable();
    assert!(found.is_empty(), "Draw widgets through ui::kit:\n{}", found.join("\n"));
}
