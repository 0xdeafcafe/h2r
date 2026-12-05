//! What `h2 ghidra export` reads from the repository's text: the structure
//! layouts the `record!` and `layout!` macros declare, the address constants
//! of `guest_layout`, and the docs headings that cite an address. The macros
//! build no registry at run time, so the sources are the one place every
//! layout is listed (docs/apps/cli/ghidra.md).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The guest addresses an image's sections hold: below is the header,
/// above is no code or static data of the retail image.
pub const IMAGE_VA: std::ops::Range<u32> = 0x1_0000..0x60_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    pub offset: u32,
    pub name: String,
    /// `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `f32`, `datum` (a salted
    /// handle, 4 bytes), `block` (a count and the address of that many
    /// elements of the struct named by `of`), `data` (a length and an
    /// address), `struct` (a struct named by `of`, embedded), `ref` (a tag
    /// reference: group word and datum), `bytes` (`size` bytes nobody
    /// reads by type).
    pub ty: String,
    /// Elements of `ty` in a row (1 for a scalar).
    pub count: u32,
    /// Bytes the field covers.
    pub size: u32,
    /// The struct `block` and `struct` fields name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// What the declaration says, for a reader of the JSON.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StructRow {
    pub name: String,
    pub size: u32,
    /// `crates/...rs:line`, or the tag group.
    pub source: String,
    pub fields: Vec<Field>,
}

/// An address constant of `guest_layout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Const {
    pub name: String,
    pub addr: u32,
    pub doc: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocRow {
    pub path: String,
    pub line: u32,
    pub heading: String,
    pub addrs: Vec<u32>,
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

/// The files under `root/sub` with extension `ext`, sorted, as paths relative
/// to `root` with `/` separators.
fn files(root: &Path, sub: &str, ext: &str) -> Vec<(PathBuf, String)> {
    let mut all = Vec::new();
    walk(&root.join(sub), ext, &mut all);
    let mut out: Vec<(PathBuf, String)> = all
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            (p, rel)
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// `text` with comments and string literals' contents blanked (newlines
/// kept), so offsets and line numbers still match the source.
pub fn blank_comments(text: &str) -> String {
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < b.len() {
        let c = b[i];
        if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == '/' && b.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if b[i] == '*' && b.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(b[i]));
                    i += 1;
                }
            }
        } else if c == '"' {
            out.push('"');
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' && i + 1 < b.len() {
                    out.push(' ');
                    i += 1;
                }
                out.push(blank(b[i]));
                i += 1;
            }
            if i < b.len() {
                out.push('"');
                i += 1;
            }
        } else if c == '\'' && b.get(i + 2) == Some(&'\'') {
            out.push_str("   ");
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn line_of(text: &str, at: usize) -> u32 {
    1 + text[..at].bytes().filter(|&b| b == b'\n').count() as u32
}

/// `0x1f`, `0x00_1f`, `31`.
pub fn parse_lit(s: &str) -> Option<u32> {
    let s: String = s.trim().chars().filter(|c| *c != '_').collect();
    let s = s.trim_end_matches("u32").trim_end_matches("usize");
    match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// An offset expression: terms (a literal, or what `term` makes of a
/// constant's name) joined by `+` and `-`, in parentheses or not:
/// `0x14`, `(field::FLAGS)`, `(0x348 - 0x12c)`.
fn eval(expr: &str, term: &dyn Fn(&str) -> Option<u32>) -> Option<u32> {
    let mut e = expr.trim();
    while e.starts_with('(') && close_of(e, 0) == Some(e.len()) {
        e = e[1..e.len() - 1].trim();
    }
    let (mut total, mut sign, mut start, mut depth) = (0i64, 1i64, 0, 0i32);
    let b = e.as_bytes();
    for i in 0..=b.len() {
        let c = b.get(i).copied();
        match c {
            Some(b'(') => depth += 1,
            Some(b')') => depth -= 1,
            _ => {}
        }
        if depth == 0 && (c.is_none() || ((c == Some(b'+') || c == Some(b'-')) && i > start)) {
            let t = e[start..i].trim();
            let v = parse_lit(t).or_else(|| if t.starts_with('(') { eval(t, term) } else { term(t) })?;
            total += sign * i64::from(v);
            sign = if c == Some(b'-') { -1 } else { 1 };
            start = i + 1;
        }
    }
    u32::try_from(total).ok()
}

/// The index of the byte after the bracket that closes the one at `open`.
fn close_of(text: &str, open: usize) -> Option<usize> {
    let b = text.as_bytes();
    let (o, c) = match b[open] {
        b'{' => (b'{', b'}'),
        b'[' => (b'[', b']'),
        b'(' => (b'(', b')'),
        _ => return None,
    };
    let mut depth = 0;
    for (i, &x) in b.iter().enumerate().skip(open) {
        if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// `const NAME: u32 = LITERAL;` in (comment-blanked) `text`.
fn consts_of(text: &str) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("const ") {
        let at = from + i + 6;
        from = at;
        let rest = &text[at..];
        let Some(end) = rest.find(';') else { break };
        let decl = &rest[..end];
        let Some((lhs, rhs)) = decl.split_once('=') else { continue };
        let Some((name, ty)) = lhs.split_once(':') else { continue };
        let (name, ty) = (name.trim(), ty.trim());
        if matches!(ty, "u32" | "usize")
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && let Some(v) = parse_lit(rhs)
        {
            out.insert(name.to_owned(), v);
        }
    }
    out
}

/// `const NAME: u32 = Type::FIELD.offset;` in (comment-blanked) `text`:
/// the constant's name, the struct `Type` names (through a `use ... as
/// Type` of the file) and the field, lower case.
fn offset_consts(text: &str) -> Vec<(String, String, String)> {
    let mut aliases = BTreeMap::new();
    for stmt in text.split(';') {
        let Some(u) = stmt.trim_start().strip_prefix("use ") else { continue };
        for part in u.split([',', '{', '}']) {
            if let Some((path, alias)) = part.split_once(" as ") {
                let real = path.trim().rsplit("::").next().unwrap_or_default();
                aliases.insert(alias.trim().to_owned(), real.to_owned());
            }
        }
    }
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("const ") {
        let at = from + i + 6;
        from = at;
        let rest = &text[at..];
        let Some(end) = rest.find(';') else { break };
        let Some((lhs, rhs)) = rest[..end].split_once('=') else { continue };
        let Some((name, ty)) = lhs.split_once(':') else { continue };
        let Some(path) = rhs.trim().strip_suffix(".offset") else { continue };
        let Some((owner, field)) = path.rsplit_once("::") else { continue };
        if !matches!(ty.trim(), "u32" | "usize") || !ident(name.trim()) || !ident(field) {
            continue;
        }
        let owner = owner.rsplit("::").next().unwrap_or(owner);
        let owner = aliases.get(owner).cloned().unwrap_or_else(|| owner.to_owned());
        out.push((name.trim().to_owned(), owner, field.to_ascii_lowercase()));
    }
    out
}

/// A scalar type's name and the elements in a row, or `None`.
fn scalar(ty: &str) -> Option<(&'static str, u32)> {
    let t: String = ty.split_whitespace().collect();
    let last = t.rsplit("::").next().unwrap_or(&t);
    Some(match last {
        "u8" => ("u8", 1),
        "i8" => ("i8", 1),
        "u16" => ("u16", 1),
        "i16" => ("i16", 1),
        "u32" => ("u32", 1),
        "i32" => ("i32", 1),
        "f32" => ("f32", 1),
        "Vec3" => ("f32", 3),
        "Datum" | "DatumHandle" | "Option<DatumHandle>" | "Option<handle::DatumHandle>" => ("datum", 1),
        _ => return None,
    })
}

fn width(ty: &str) -> u32 {
    match ty {
        "u8" | "i8" => 1,
        "u16" | "i16" => 2,
        _ => 4,
    }
}

/// The type text `[T; N]` or a scalar, as (type, count).
fn field_type(text: &str) -> Option<(&'static str, u32)> {
    let t = text.trim();
    if let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let (elem, n) = inner.rsplit_once(';')?;
        let (ty, per) = scalar(elem)?;
        return Some((ty, per * parse_lit(n)?));
    }
    scalar(t)
}

/// Splits at the commas outside brackets.
fn split_top(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let (mut depth, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'>' if i == 0 || b[i - 1] != b'-' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

/// Drops every leading `#[...]` of `s`.
fn strip_attrs(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if s.starts_with("#[") {
            match close_of(s, 1) {
                Some(end) => s = &s[end..],
                None => return s,
            }
        } else {
            return s;
        }
    }
}

/// Where a single `:` (not half of `::`) first stands.
fn single_colon(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len()).find(|&i| b[i] == b':' && b.get(i + 1) != Some(&b':') && (i == 0 || b[i - 1] != b':'))
}

fn ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

type Global = BTreeMap<String, Option<u32>>;

/// The structs one file declares with `record!` and `layout!`.
fn structs_of(rel: &str, text: &str, local: &BTreeMap<String, u32>, global: &Global) -> Vec<StructRow> {
    let clean = blank_comments(text);
    let mut out = Vec::new();
    for mac in ["record!", "layout!"] {
        let mut from = 0;
        while let Some(i) = clean[from..].find(mac) {
            let at = from + i;
            from = at + mac.len();
            let before = clean[..at].chars().next_back();
            if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let after = clean[from..].trim_start();
            let open = clean.len() - after.len();
            if !after.starts_with('{') {
                continue;
            }
            let Some(end) = close_of(&clean, open) else { continue };
            let body = &clean[open + 1..end - 1];
            if let Some(row) = one_struct(rel, line_of(&clean, at), body, local, global) {
                out.push(row);
            }
        }
    }
    out
}

/// The structs one source text declares, with offsets that are literals or
/// constants the text defines.
#[cfg(test)]
pub fn structs_in(rel: &str, text: &str) -> Vec<StructRow> {
    let local = consts_of(&blank_comments(text));
    structs_of(rel, text, &local, &Global::new())
}

fn one_struct(rel: &str, line: u32, body: &str, local: &BTreeMap<String, u32>, global: &Global) -> Option<StructRow> {
    let body = strip_attrs(body);
    let s = body.find("struct ")?;
    let rest = body[s + 7..].trim_start();
    let colon = rest.find(':')?;
    let name = rest[..colon].trim();
    if !ident(name) {
        return None;
    }
    let rest = &rest[colon + 1..];
    let open = rest.find('{')?;
    // `Name: SIZE, storage = bytes, ... {`: the size is before the options.
    let size = parse_lit(rest[..open].split(',').next().unwrap_or_default());
    let close = close_of(rest, open)?;
    let fields_text = &rest[open + 1..close - 1];
    let term = |t: &str| -> Option<u32> {
        let last = t.trim().rsplit("::").next()?;
        local.get(last).copied().or_else(|| global.get(last).copied().flatten())
    };
    let resolve = |expr: &str| eval(expr, &term);
    let mut fields = Vec::new();
    for chunk in split_top(fields_text) {
        let chunk = strip_attrs(chunk);
        let Some((lhs, rhs)) = chunk.split_once('@') else { continue };
        let Some(field) = lhs.split_whitespace().last().filter(|f| ident(f)) else { continue };
        let Some(c) = single_colon(rhs) else { continue };
        let (off, ty) = (rhs[..c].trim(), rhs[c + 1..].trim());
        let Some(offset) = resolve(off) else { continue };
        let (kind, count) = field_type(ty).unwrap_or(("bytes", 0));
        let size = if kind == "bytes" { 0 } else { width(kind) * count };
        fields.push(Field {
            offset,
            name: field.to_owned(),
            ty: kind.to_owned(),
            count: count.max(1),
            size,
            of: None,
            text: format!("{field} @ {off}: {}", ty.split_whitespace().collect::<Vec<_>>().join(" ")),
        });
    }
    fields.sort_by_key(|f| f.offset);
    let end = fields.iter().map(|f| f.offset + f.size).max().unwrap_or(0);
    // A field of a type not read by kind runs to the next field.
    let total = size.unwrap_or(end);
    for i in 0..fields.len() {
        if fields[i].ty == "bytes" {
            let next = fields.get(i + 1).map_or(total, |n| n.offset);
            fields[i].size = next.saturating_sub(fields[i].offset);
            fields[i].count = fields[i].size.max(1);
        }
    }
    fields.retain(|f| f.size > 0);
    Some(StructRow { name: name.to_owned(), size: total.max(end), source: format!("{rel}:{line}"), fields })
}

/// Every structure `record!` or `layout!` declares in `root/crates`, outside
/// tests, by name (a name a second file declares gets that file's stem).
pub fn scan_structs(root: &Path) -> Vec<StructRow> {
    let mut texts = Vec::new();
    for (p, rel) in files(root, "crates", "rs") {
        if rel.contains("/tests/") || rel.ends_with("/tests.rs") || rel.ends_with("_tests.rs") {
            continue;
        }
        if let Ok(t) = fs::read_to_string(&p) {
            texts.push((rel, t));
        }
    }
    // Constants by name across the tree, kept only while their value is one.
    let mut global: Global = BTreeMap::new();
    for (_, t) in &texts {
        for (k, v) in consts_of(&blank_comments(t)) {
            global
                .entry(k)
                .and_modify(|old| {
                    if *old != Some(v) {
                        *old = None;
                    }
                })
                .or_insert(Some(v));
        }
    }
    let declaring: Vec<&(String, String)> =
        texts.iter().filter(|(_, t)| t.contains("record!") || t.contains("layout!")).collect();
    // The fields the structs read with literal and constant offsets, by
    // struct and field name, for the constants that take a field's offset
    // (`Type::FIELD.offset`, [`offset_consts`]); kept while the offset is one.
    let mut field_at: BTreeMap<(String, String), Option<u32>> = BTreeMap::new();
    for (rel, t) in &declaring {
        for s in structs_of(rel, t, &consts_of(&blank_comments(t)), &global) {
            for f in &s.fields {
                field_at
                    .entry((s.name.clone(), f.name.clone()))
                    .and_modify(|old| {
                        if *old != Some(f.offset) {
                            *old = None;
                        }
                    })
                    .or_insert(Some(f.offset));
            }
        }
    }
    let mut out: Vec<StructRow> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (rel, t) in declaring {
        let clean = blank_comments(t);
        let mut local = consts_of(&clean);
        for (name, owner, field) in offset_consts(&clean) {
            if let Some(Some(v)) = field_at.get(&(owner, field)) {
                local.entry(name).or_insert(*v);
            }
        }
        for mut s in structs_of(rel, t, &local, &global) {
            if !seen.insert(s.name.clone()) {
                let stem = rel.rsplit('/').next().unwrap_or(rel).trim_end_matches(".rs");
                s.name = format!("{}_{stem}", s.name);
                if !seen.insert(s.name.clone()) {
                    continue;
                }
            }
            out.push(s);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The address constants of `guest_layout` that point into the image, named
/// with their module path.
pub fn scan_consts(root: &Path) -> Vec<Const> {
    scan_consts_in(root, "crates/hooking/guest-layout/src")
}

/// The `pub const NAME: u32 = 0x...` addresses of the image under `dir`
/// (`h2 graph` reads the sim-bridge's store addresses this way too).
pub fn scan_consts_in(root: &Path, dir: &str) -> Vec<Const> {
    let mut out = Vec::new();
    for (p, rel) in files(root, dir, "rs") {
        if rel.contains("/tests") || rel.ends_with("tests.rs") || rel.ends_with("testing.rs") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        let clean = blank_comments(&raw);
        // The module each line sits in: a brace stack from `mod NAME {`.
        let mut stack: Vec<(String, i32)> = Vec::new();
        let mut depth = 0i32;
        let raw_lines: Vec<&str> = raw.lines().collect();
        for (n, line) in clean.lines().enumerate() {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix("pub mod ").or_else(|| t.strip_prefix("mod "))
                && t.contains('{')
                && let Some(name) = rest.split_whitespace().next().map(|s| s.trim_end_matches('{'))
                && ident(name)
            {
                stack.push((name.to_owned(), depth));
            }
            if let Some(rest) = t.strip_prefix("pub const ")
                && let Some((name, tail)) = rest.split_once(':')
                && let Some((ty, val)) = tail.split_once('=')
                && ty.trim() == "u32"
                && ident(name.trim())
                && let Some(addr) = parse_lit(val.trim_end().trim_end_matches(';'))
                && IMAGE_VA.contains(&addr)
            {
                let mut doc = Vec::new();
                let mut k = n;
                while k > 0 && raw_lines[k - 1].trim_start().starts_with("///") {
                    k -= 1;
                    doc.push(raw_lines[k].trim_start().trim_start_matches('/').trim().to_owned());
                }
                doc.reverse();
                let mut label = String::new();
                for (m, _) in &stack {
                    label.push_str(&m.to_uppercase());
                    label.push('_');
                }
                label.push_str(name.trim());
                out.push(Const { name: label, addr, doc: doc.join(" "), source: format!("{rel}:{}", n + 1) });
            }
            for c in line.chars() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        while stack.last().is_some_and(|(_, d)| *d >= depth) {
                            stack.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out.sort_by(|a, b| (a.addr, &a.name).cmp(&(b.addr, &b.name)));
    out.dedup_by(|a, b| a.addr == b.addr && a.name == b.name);
    out
}

/// The backtick spans of `s` that are one address (`0x1d9d0`).
fn addresses_in(s: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for (i, span) in s.split('`').enumerate() {
        if i % 2 == 1 {
            let t = span.trim();
            if t.starts_with("0x")
                && t.len() > 2
                && t[2..].chars().all(|c| c.is_ascii_hexdigit() || c == '_')
                && let Some(a) = parse_lit(t)
                && IMAGE_VA.contains(&a)
            {
                out.push(a);
            }
        }
    }
    out
}

/// Every `docs/**/*.md` heading that cites an address in backticks.
pub fn scan_docs(root: &Path) -> Vec<DocRow> {
    let mut out = Vec::new();
    for (p, rel) in files(root, "docs", "md") {
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let mut fenced = false;
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if fenced || !line.starts_with('#') {
                continue;
            }
            let mut addrs = addresses_in(line);
            addrs.sort_unstable();
            addrs.dedup();
            if !addrs.is_empty() {
                out.push(DocRow {
                    path: rel.clone(),
                    line: n as u32 + 1,
                    heading: line.trim_start_matches('#').trim().to_owned(),
                    addrs,
                });
            }
        }
    }
    out
}
