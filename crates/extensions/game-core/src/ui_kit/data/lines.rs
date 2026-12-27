//! Which line of a doc's file an error is on, and keys written twice, which
//! YAML would let the last win. A doc is block YAML with one key a line, as
//! `super::emit` writes it.

/// A line's indent and key, for a line that starts one.
fn key_of(line: &str) -> Option<(usize, &str)> {
    let body = line.trim_start();
    if body.is_empty() || body.starts_with('#') || body.starts_with('-') {
        return None;
    }
    let indent = line.len() - body.len();
    let key = match body.strip_prefix('"') {
        Some(rest) => {
            let (key, after) = rest.split_once('"')?;
            after.starts_with(':').then_some(key)?
        }
        None => {
            let end = body.find(": ").or_else(|| body.trim_end().strip_suffix(':').map(str::len))?;
            &body[..end]
        }
    };
    Some((indent, key))
}

/// The line, from one, of the key path `at` (`widgets.panel.0.at`; an id
/// may hold dots), or of the deepest part of it that is written.
pub fn line_of(text: &str, at: &str) -> Option<usize> {
    let mut rest = at;
    let mut found = None;
    // The indent of the block being searched, and of the key it is under.
    let (mut parent, mut block): (Option<usize>, Option<usize>) = (None, None);
    for (i, line) in text.lines().enumerate() {
        let Some((indent, key)) = key_of(line) else { continue };
        if parent.is_some_and(|p| indent <= p) {
            break;
        }
        if indent != *block.get_or_insert(indent) {
            continue;
        }
        let Some(after) = rest.strip_prefix(key) else { continue };
        if after.is_empty() {
            return Some(i + 1);
        }
        let Some(after) = after.strip_prefix('.') else { continue };
        found = Some(i + 1);
        rest = after;
        parent = Some(indent);
        block = None;
    }
    found
}

/// The first key written twice in one block: its path, its line and the
/// line it was first on.
pub fn written_twice(text: &str) -> Option<(String, usize, usize)> {
    struct Block {
        indent: usize,
        path: String,
        keys: Vec<(String, usize)>,
    }
    let mut open: Vec<Block> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let body = line.trim_start();
        if body.starts_with('-') {
            // A list's item is a block of its own.
            let indent = line.len() - body.len();
            open.retain(|b| b.indent <= indent);
            continue;
        }
        let Some((indent, key)) = key_of(line) else { continue };
        open.retain(|b| b.indent <= indent);
        if open.last().is_none_or(|b| b.indent < indent) {
            let path = open
                .last()
                .and_then(|b| {
                    let (key, _) = b.keys.last()?;
                    Some(format!("{}{key}.", b.path))
                })
                .unwrap_or_default();
            open.push(Block { indent, path, keys: Vec::new() });
        }
        let b = open.last_mut()?;
        if let Some((_, first)) = b.keys.iter().find(|(k, _)| k == key) {
            return Some((format!("{}{key}", b.path), i + 1, *first));
        }
        b.keys.push((key.to_string(), i + 1));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "screen: t\nview: list\nwidgets:\n  title:\n    text: \"A: b\"\n  panel.0:\n    text: \"x\"\n    at: [1, 2]\nrows:\n  row.0:\n    text: \"y\"\n";

    #[test]
    fn an_error_finds_its_line_through_ids_with_dots() {
        assert_eq!(line_of(DOC, "view"), Some(2));
        assert_eq!(line_of(DOC, "widgets.panel.0.at"), Some(8));
        assert_eq!(line_of(DOC, "rows.row.0.text"), Some(11));
        assert_eq!(line_of(DOC, "widgets.legend.prompts"), Some(3), "the block it is missing from");
        assert_eq!(line_of(DOC, "options.place"), None);
        assert_eq!(line_of(DOC, ""), None);
    }

    #[test]
    fn a_key_written_twice_in_one_block_is_found() {
        assert_eq!(written_twice(DOC), None);
        let twice = format!("{DOC}  row.0:\n    text: \"z\"\n");
        assert_eq!(written_twice(&twice), Some(("rows.row.0".into(), 12, 10)));
    }
}
