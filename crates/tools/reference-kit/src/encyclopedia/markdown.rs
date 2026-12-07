//! The markdown an article's body uses, read into blocks a page can draw:
//! `#` to `######` headings, paragraphs, `-`/`*`/`1.` lists, pipe tables,
//! fenced code, `> ` quotes (as paragraphs) and rules; inside text `**bold**`,
//! `*italic*`, `` `code` `` and the links `[[slug]]` and `[[slug|text]]`.

/// A run of text with one look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// The words; empty for a `[[slug]]` link, whose text is the article's
    /// title, which only the reader of the whole tree knows.
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// The article this run links to.
    pub link: Option<String>,
}

impl Span {
    /// What the run says without the tree: its text, else its slug.
    pub fn plain(&self) -> &str {
        if self.text.is_empty() { self.link.as_deref().unwrap_or("") } else { &self.text }
    }
}

/// A block of the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading { level: u8, spans: Vec<Span> },
    Para(Vec<Span>),
    List { ordered: bool, items: Vec<Vec<Span>> },
    Table { head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
    Code(String),
    Rule,
}

/// The spans of one line of text.
pub fn inline(s: &str) -> Vec<Span> {
    let c: Vec<char> = s.chars().collect();
    let mut out: Vec<Span> = Vec::new();
    let mut cur = String::new();
    let (mut bold, mut italic) = (false, false);
    let flush = |out: &mut Vec<Span>, cur: &mut String, bold: bool, italic: bool| {
        if !cur.is_empty() {
            out.push(Span { text: std::mem::take(cur), bold, italic, ..Span::default() });
        }
    };
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\\' if i + 1 < c.len() => {
                cur.push(c[i + 1]);
                i += 2;
            }
            '[' if c.get(i + 1) == Some(&'[') => {
                let close = (i + 2..c.len().saturating_sub(1)).find(|&j| c[j] == ']' && c[j + 1] == ']');
                let Some(close) = close else {
                    cur.push('[');
                    i += 1;
                    continue;
                };
                flush(&mut out, &mut cur, bold, italic);
                let inner: String = c[i + 2..close].iter().collect();
                let (slug, text) = match inner.split_once('|') {
                    Some((s, t)) => (s.trim(), t.trim()),
                    None => (inner.trim(), ""),
                };
                out.push(Span { text: text.to_owned(), bold, italic, code: false, link: Some(slug.to_owned()) });
                i = close + 2;
            }
            '*' if c.get(i + 1) == Some(&'*') => {
                flush(&mut out, &mut cur, bold, italic);
                bold = !bold;
                i += 2;
            }
            '*' => {
                flush(&mut out, &mut cur, bold, italic);
                italic = !italic;
                i += 1;
            }
            '`' => {
                let close = (i + 1..c.len()).find(|&j| c[j] == '`');
                let Some(close) = close else {
                    cur.push('`');
                    i += 1;
                    continue;
                };
                flush(&mut out, &mut cur, bold, italic);
                out.push(Span { text: c[i + 1..close].iter().collect(), bold, italic, code: true, link: None });
                i = close + 1;
            }
            ch => {
                cur.push(ch);
                i += 1;
            }
        }
    }
    flush(&mut out, &mut cur, bold, italic);
    out
}

/// The spans as one line of plain text.
pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(Span::plain).collect::<Vec<_>>().join("")
}

/// The article slugs a text links to, in order, with repeats.
pub fn links(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in md.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        for s in inline(line) {
            if let Some(l) = s.link {
                out.push(l);
            }
        }
    }
    out
}

fn list_marker(t: &str) -> Option<(bool, &str)> {
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(m) {
            return Some((false, rest));
        }
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = t[digits..].strip_prefix(". ")
    {
        return Some((true, rest));
    }
    None
}

fn is_rule(t: &str) -> bool {
    t.len() >= 3 && (t.bytes().all(|b| b == b'-') || t.bytes().all(|b| b == b'*') || t.bytes().all(|b| b == b'_'))
}

fn is_separator(t: &str) -> bool {
    t.contains('-') && t.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' '))
}

/// A table row's cells: split at `|` outside `[[ ]]`, the outer pipes
/// dropped.
fn cells(t: &str) -> Vec<String> {
    let t = t.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '[' && chars.get(i + 1) == Some(&'[') {
            depth += 1;
            cur.push_str("[[");
            i += 2;
            continue;
        }
        if ch == ']' && chars.get(i + 1) == Some(&']') && depth > 0 {
            depth -= 1;
            cur.push_str("]]");
            i += 2;
            continue;
        }
        if ch == '|' && depth == 0 {
            out.push(std::mem::take(&mut cur).trim().to_owned());
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    out.push(cur.trim().to_owned());
    out
}

/// The blocks of a markdown text.
pub fn parse(md: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut code: Option<Vec<String>> = None;
    let mut table: Vec<String> = Vec::new();
    let mut list: Option<(bool, Vec<String>)> = None;

    fn end_para(out: &mut Vec<Block>, para: &mut Vec<String>) {
        if !para.is_empty() {
            out.push(Block::Para(inline(&para.join(" "))));
            para.clear();
        }
    }
    fn end_list(out: &mut Vec<Block>, list: &mut Option<(bool, Vec<String>)>) {
        if let Some((ordered, items)) = list.take() {
            out.push(Block::List { ordered, items: items.iter().map(|i| inline(i)).collect() });
        }
    }
    fn end_table(out: &mut Vec<Block>, table: &mut Vec<String>) {
        if table.is_empty() {
            return;
        }
        let rows: Vec<&String> = table.iter().collect();
        let mut head = Vec::new();
        let mut body: Vec<Vec<Vec<Span>>> = Vec::new();
        let has_head = rows.get(1).is_some_and(|r| is_separator(r));
        for (n, r) in rows.iter().enumerate() {
            if is_separator(r) {
                continue;
            }
            let row: Vec<Vec<Span>> = cells(r).iter().map(|c| inline(c)).collect();
            if has_head && n == 0 {
                head = row;
            } else {
                body.push(row);
            }
        }
        out.push(Block::Table { head, rows: body });
        table.clear();
    }

    for line in md.lines() {
        let t = line.trim();
        if let Some(buf) = &mut code {
            if t.starts_with("```") {
                out.push(Block::Code(buf.join("\n")));
                code = None;
            } else {
                buf.push(line.to_owned());
            }
            continue;
        }
        if t.starts_with("```") {
            end_para(&mut out, &mut para);
            end_list(&mut out, &mut list);
            end_table(&mut out, &mut table);
            code = Some(Vec::new());
            continue;
        }
        if t.starts_with('|') {
            end_para(&mut out, &mut para);
            end_list(&mut out, &mut list);
            table.push(t.to_owned());
            continue;
        }
        end_table(&mut out, &mut table);
        if t.is_empty() {
            end_para(&mut out, &mut para);
            end_list(&mut out, &mut list);
            continue;
        }
        if t.starts_with('#') {
            let level = t.bytes().take_while(|&b| b == b'#').count();
            if level <= 6 && t[level..].starts_with(' ') {
                end_para(&mut out, &mut para);
                end_list(&mut out, &mut list);
                out.push(Block::Heading { level: level as u8, spans: inline(t[level..].trim()) });
                continue;
            }
        }
        if is_rule(t) {
            end_para(&mut out, &mut para);
            end_list(&mut out, &mut list);
            out.push(Block::Rule);
            continue;
        }
        if let Some((ordered, rest)) = list_marker(t) {
            end_para(&mut out, &mut para);
            match &mut list {
                Some((_, items)) => items.push(rest.trim().to_owned()),
                None => list = Some((ordered, vec![rest.trim().to_owned()])),
            }
            continue;
        }
        if let Some((_, items)) = &mut list
            && line.starts_with(' ')
        {
            if let Some(last) = items.last_mut() {
                last.push(' ');
                last.push_str(t);
            }
            continue;
        }
        end_list(&mut out, &mut list);
        para.push(t.strip_prefix('>').map_or(t, str::trim_start).to_owned());
    }
    if let Some(buf) = code {
        out.push(Block::Code(buf.join("\n")));
    }
    end_para(&mut out, &mut para);
    end_list(&mut out, &mut list);
    end_table(&mut out, &mut table);
    out
}

/// The body under the `##` heading named `name` (any case), up to the next
/// heading of its level or above; its `###` parts are in it.
pub fn section(md: &str, name: &str) -> Option<String> {
    let mut found = false;
    let mut out = String::new();
    let mut fenced = false;
    for line in md.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
        }
        let heading = !fenced && t.starts_with("##") && !t.starts_with("###") && t[2..].starts_with(' ');
        if heading {
            if found {
                break;
            }
            found = t[2..].trim().eq_ignore_ascii_case(name);
            continue;
        }
        if found {
            out.push_str(line);
            out.push('\n');
        }
    }
    found.then(|| out.trim().to_owned())
}

/// A block list as plain text lines: paragraphs as they are, list items
/// under `- `, table rows with ` | `, headings and code left out.
pub fn plain_lines(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    for b in parse(md) {
        match b {
            Block::Para(s) => out.push(plain(&s)),
            Block::List { items, .. } => out.extend(items.iter().map(|i| format!("- {}", plain(i)))),
            Block::Table { rows, .. } => {
                out.extend(rows.iter().map(|r| r.iter().map(|c| plain(c)).collect::<Vec<_>>().join(" | ")));
            }
            Block::Heading { .. } | Block::Code(_) | Block::Rule => {}
        }
    }
    out
}
