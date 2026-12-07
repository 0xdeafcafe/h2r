//! The small YAML an article's front matter uses: `key: value` lines, flow
//! lists `[a, b]` and maps `{k: v}`, block lists (`- item`, and `- key: v`
//! with the map's other keys indented under it), quoted text and `>`/`|`
//! block scalars. No anchors, no nesting beyond a list of maps.

/// A value.
#[derive(Clone, Debug, PartialEq)]
pub enum Y {
    S(String),
    L(Vec<Y>),
    M(Vec<(String, Y)>),
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn skip(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

fn is_dash(t: &str) -> bool {
    t == "-" || t.starts_with("- ")
}

/// `key: rest` at the first `: ` (or a final `:`), for a key with no quote
/// or bracket in it.
pub fn split_key(t: &str) -> Option<(String, &str)> {
    let t = t.trim();
    let bytes = t.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(b, b'"' | b'\'' | b'[' | b']' | b'{' | b'}' | b',') {
            return None;
        }
        if b == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            let key = t[..i].trim();
            if key.is_empty() {
                return None;
            }
            return Some((key.to_owned(), t[i + 1..].trim()));
        }
    }
    None
}

fn unquote(s: &str) -> Option<String> {
    let q = s.chars().next()?;
    if !(q == '"' || q == '\'') || s.len() < 2 || !s.ends_with(q) {
        return None;
    }
    let inner = &s[1..s.len() - 1];
    if q == '\'' {
        return Some(inner.replace("''", "'"));
    }
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// The parts of a flow collection's inside, split at top-level commas.
fn split_flow(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for c in inner.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                cur.push(c);
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '[' | '{' => {
                    depth += 1;
                    cur.push(c);
                }
                ']' | '}' => {
                    depth -= 1;
                    cur.push(c);
                }
                ',' if depth == 0 => parts.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            },
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts.into_iter().map(|p| p.trim().to_owned()).collect()
}

/// A value written on one line.
pub fn inline(s: &str) -> Y {
    let s = s.trim();
    if s.starts_with('[') && s.ends_with(']') {
        return Y::L(split_flow(&s[1..s.len() - 1]).iter().map(|p| inline(p)).collect());
    }
    if s.starts_with('{') && s.ends_with('}') {
        let pairs = split_flow(&s[1..s.len() - 1])
            .iter()
            .filter_map(|p| split_key(p).map(|(k, v)| (k, inline(v))))
            .collect();
        return Y::M(pairs);
    }
    if let Some(u) = unquote(s) {
        return Y::S(u);
    }
    let plain = s.split(" #").next().unwrap_or(s).trim();
    Y::S(plain.to_owned())
}

/// An item written after `- `.
fn item(rest: &str) -> Y {
    let rest = rest.trim();
    if rest.is_empty() {
        return Y::M(Vec::new());
    }
    let first = rest.chars().next().unwrap_or(' ');
    if matches!(first, '[' | '{' | '"' | '\'') {
        return inline(rest);
    }
    match split_key(rest) {
        Some((k, v)) => Y::M(vec![(k, inline(v))]),
        None => inline(rest),
    }
}

fn block_list(lines: &[&str]) -> Result<Y, String> {
    let mut items: Vec<Y> = Vec::new();
    let mut base: Option<usize> = None;
    for line in lines.iter().filter(|l| !skip(l)) {
        let t = line.trim();
        let at = indent(line);
        let base = *base.get_or_insert(at);
        if is_dash(t) && at <= base {
            items.push(item(t[1..].trim()));
            continue;
        }
        match items.last_mut() {
            Some(Y::M(pairs)) => match split_key(t) {
                Some((k, v)) => pairs.push((k, inline(v))),
                None => return Err(format!("expected `key: value`, found {t:?}")),
            },
            Some(Y::S(s)) => {
                s.push(' ');
                s.push_str(t);
            }
            _ => return Err(format!("expected a `- ` list item, found {t:?}")),
        }
    }
    Ok(Y::L(items))
}

fn block_scalar(style: char, lines: &[&str]) -> String {
    let rows: Vec<&str> = lines.iter().map(|l| l.trim()).collect();
    let text = if style == '|' {
        rows.join("\n")
    } else {
        let mut out = String::new();
        for r in &rows {
            if r.is_empty() {
                out.push('\n');
            } else {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push_str(r);
            }
        }
        out
    };
    text.trim().to_owned()
}

/// The front matter's top-level pairs, in order.
pub fn parse(text: &str) -> Result<Vec<(String, Y)>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if skip(line) {
            i += 1;
            continue;
        }
        if indent(line) > 0 {
            return Err(format!("line {}: unexpected indent", i + 1));
        }
        let Some((key, rest)) = split_key(line) else {
            return Err(format!("line {}: expected `key: value`, found {:?}", i + 1, line.trim()));
        };
        i += 1;
        let start = i;
        if rest.is_empty() {
            while i < lines.len() && (skip(lines[i]) || indent(lines[i]) > 0 || is_dash(lines[i].trim())) {
                i += 1;
            }
            let body = &lines[start..i];
            if body.iter().all(|l| skip(l)) {
                out.push((key, Y::S(String::new())));
            } else {
                let y = block_list(body).map_err(|e| format!("{key}: {e}"))?;
                out.push((key, y));
            }
        } else if let Some(style) = rest.chars().next().filter(|c| matches!(c, '>' | '|')) {
            while i < lines.len() && (lines[i].trim().is_empty() || indent(lines[i]) > 0) {
                i += 1;
            }
            out.push((key, Y::S(block_scalar(style, &lines[start..i]))));
        } else {
            out.push((key, inline(rest)));
        }
    }
    Ok(out)
}

/// Splits a document into its front matter and body: the text opens with a
/// `---` line and the front matter ends at the next `---` line.
pub fn split(text: &str) -> Result<(&str, &str), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim_end() != "---" {
        return Err("the file does not open with a `---` front matter".to_owned());
    }
    let start = first.len();
    let mut at = start;
    for line in lines {
        if line.trim_end() == "---" {
            return Ok((&text[start..at], &text[at + line.len()..]));
        }
        at += line.len();
    }
    Err("the front matter is not closed by a `---` line".to_owned())
}
