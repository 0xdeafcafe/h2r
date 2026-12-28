//! The open level's names at the places the rules grammar can use them.

use std::borrow::Cow;

use script_names::{Index, Name};

use super::model::{DefKind, Model};
use super::scan::{self, K, Tk};
use super::{
    CompletionItem, Diagnostic, Fix, Markup, PLAIN_TEXT, TextEdit, complete, fix, info, kind,
    severity,
};
use crate::caps;
use crate::ir::{LabelKind, MAX_TEXT_BYTES};
use crate::labels::{self, Class};
use crate::lang::ast::ExprKind;
use crate::lang::lex::{self, Tok};
use crate::lang::parse::KEYWORDS;
use crate::lang::types::{Handle, Type};

const LABELS: &str = "rules:label";
const TEXT_KEYS: [&str; 2] = ["rules:text_key", "string_id"];
const MAX_ROWS: usize = 100;

#[derive(Clone, Copy)]
enum Slot {
    Tag(Handle),
    Label(LabelKind),
    LabelName(Option<LabelKind>),
    Squad,
    Order,
    Cinematic,
    Line,
    LanguageName,
    Text,
}

impl Slot {
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Tag(Handle::Weapon) => &["tag:weap"],
            Self::Tag(Handle::Sound) => &["tag:snd!"],
            Self::Tag(Handle::Music) => &["tag:lsnd"],
            Self::Tag(_) => &["rules:tag"],
            Self::Label(LabelKind::Zone) | Self::LabelName(Some(LabelKind::Zone)) => {
                &["rules:label:zone"]
            }
            Self::Label(LabelKind::Object) | Self::LabelName(Some(LabelKind::Object)) => {
                &["rules:label:object"]
            }
            Self::Label(LabelKind::Spawn) | Self::LabelName(Some(LabelKind::Spawn)) => {
                &["rules:label:spawn"]
            }
            Self::Label(LabelKind::Path) | Self::LabelName(Some(LabelKind::Path)) => {
                &["rules:label:path"]
            }
            Self::LabelName(None) => &[LABELS],
            Self::Squad => &["rules:squad"],
            Self::Order => &["rules:order"],
            Self::Cinematic => &["rules:cinematic"],
            Self::Line => &["rules:voice_line"],
            Self::LanguageName => &[],
            Self::Text => &TEXT_KEYS,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Tag(Handle::Weapon) => "weapon tag",
            Self::Tag(Handle::Sound) => "sound tag",
            Self::Tag(Handle::Music) => "looping sound tag",
            Self::Tag(_) => "object tag",
            Self::Label(LabelKind::Zone) => "zone label",
            Self::Label(LabelKind::Object) => "object label",
            Self::Label(LabelKind::Spawn) => "spawn label",
            Self::Label(LabelKind::Path) => "path label",
            Self::LabelName(_) => "label",
            Self::Squad => "squad",
            Self::Order => "AI order",
            Self::Cinematic => "cinematic",
            Self::Line => "AI line",
            Self::LanguageName => "language name",
            Self::Text => "text key",
        }
    }

    fn for_type(ty: Type) -> Option<Self> {
        match ty {
            Type::Text => Some(Self::Text),
            Type::H(h @ (Handle::Tag | Handle::Weapon | Handle::Sound | Handle::Music), _) => {
                Some(Self::Tag(h))
            }
            _ => None,
        }
    }

    fn lookup(self, names: &Index, value: &str) -> Option<Name> {
        self.keys()
            .iter()
            .find_map(|key| names.get(key, value))
            .cloned()
    }
}

fn label_kind(word: &str) -> Option<LabelKind> {
    Some(match word {
        "zone" | "zones" => LabelKind::Zone,
        "object" | "objects" => LabelKind::Object,
        "spawns" => LabelKind::Spawn,
        "path" => LabelKind::Path,
        _ => return None,
    })
}

fn first_on_line(m: &Model, i: usize, off: usize) -> usize {
    m.ci(m.li.line_start(m.li.line_of(off))).min(i)
}

fn label_line(m: &Model, first: usize, i: usize) -> Option<Slot> {
    if i < first + 1 || !m.is_word(first, "label") {
        return None;
    }
    if i == first + 1 {
        let kind = m.is_punct(i + 1, ":").then(|| m.code.get(i + 2)).flatten();
        return Some(Slot::LabelName(kind.and_then(|t| label_kind(m.text(t)))));
    }
    if m.is_punct(first + 2, ":") && m.is_punct(i - 1, "=") {
        let kind = label_kind(m.text(m.code.get(first + 3)?))?;
        return Some(Slot::Label(kind));
    }
    None
}

/// The `[` of a top-level palette is preceded by its name and `=`. A
/// grant's `palette "name"` is handled by the script-local completion.
fn palette_tags(m: &Model, i: usize) -> bool {
    for j in (0..i).rev() {
        if m.is_punct(j, "[") {
            return j >= 3
                && m.is_punct(j - 1, "=")
                && m.code[j - 2].k == K::Str
                && m.is_word(j - 3, "palette");
        }
        if m.code[j].k != K::Str && !m.is_punct(j, ",") {
            break;
        }
    }
    false
}

fn call_slot(m: &Model, name: &str, arg: usize) -> Option<Slot> {
    if m.top_kind(name, DefKind::Fn).is_some() {
        return None;
    }
    if name == "message" && arg == 1 {
        return Some(Slot::Text);
    }
    let entry = caps::entry_named(name)?;
    if caps::ai_name_arg(entry.id) == Some(arg) {
        return Some(if entry.id == caps::id::LEVEL_SQUAD {
            Slot::Squad
        } else {
            Slot::Order
        });
    }
    if arg == 1 && crate::fields::is_read(entry.id) {
        return Some(Slot::LanguageName);
    }
    match (entry.id, arg) {
        (caps::id::PLAY_CINEMATIC, 0) => Some(Slot::Cinematic),
        (caps::id::SAY, 1) => Some(Slot::Line),
        (caps::id::ANNOUNCE, 0) => Some(Slot::LanguageName),
        _ => None,
    }
}

/// Read a table cell's declared type even when the row is unfinished.
fn table_slot(m: &Model, i: usize) -> Option<Slot> {
    let mut at = i;
    let mut column = 0;
    let mut row = None;
    for _ in 0..256 {
        at = at.checked_sub(1)?;
        match m.text(&m.code[at]) {
            "," => column += 1,
            ")" | "]" => at = m.partner(at)?,
            "(" => {
                row = Some(at);
                break;
            }
            "[" | ";" | "}" | "{" => return None,
            _ => {}
        }
    }
    let mut at = row?.checked_sub(1)?;
    while m.is_punct(at, ",") {
        let close = at.checked_sub(1).filter(|&j| m.is_punct(j, ")"))?;
        at = m.partner(close)?.checked_sub(1)?;
    }
    let close = at.checked_sub(2)?;
    if !m.is_punct(at, "[") || !m.is_punct(at - 1, "=") || !m.is_punct(close, ")") {
        return None;
    }
    let open = m.partner(close)?;
    if !open.checked_sub(3).is_some_and(|j| m.is_word(j, "table")) {
        return None;
    }
    let colon = (open..close).filter(|&i| m.is_punct(i, ":")).nth(column)?;
    Type::named(m.text(m.code.get(colon + 1)?), false, &m.enum_names).and_then(Slot::for_type)
}

fn value_slot(m: &Model, i: usize) -> Option<Slot> {
    if i > 0 && m.is_word(i - 1, "text") {
        return Some(Slot::Text);
    }
    if palette_tags(m, i) {
        return Some(Slot::Tag(Handle::Tag));
    }
    if let Some((name, arg)) = info::enclosing_call(m, i)
        && let Some(slot) = call_slot(m, m.text(&m.code[name]), arg as usize)
    {
        return Some(slot);
    }
    if let Some(slot) = complete::wanted(m, i).and_then(Slot::for_type) {
        return Some(slot);
    }
    annotated_slot(m, i).or_else(|| table_slot(m, i))
}

fn annotated_slot(m: &Model, i: usize) -> Option<Slot> {
    let mut ty = i.checked_sub(2).filter(|_| m.is_punct(i - 1, "="))?;
    if m.is_punct(ty, "?") {
        ty = ty.checked_sub(1)?;
    }
    ty.checked_sub(1).filter(|&j| m.is_punct(j, ":"))?;
    Type::named(m.text(&m.code[ty]), false, &m.enum_names).and_then(Slot::for_type)
}

fn parsed_literal(m: &Model, i: usize) -> Option<Slot> {
    let token = m.code.get(i).filter(|t| t.k == K::Str)?;
    let mut slot = None;
    fix::walk_items(m.script, &mut |expr| {
        if matches!(expr.kind, ExprKind::Str(_)) && m.byte(expr.pos) == token.s {
            slot = m.checked.ty(expr).and_then(Slot::for_type);
        }
    });
    slot
}

fn unquote(src: &str, t: &Tk) -> Option<String> {
    let mut tokens = lex::lex(src.get(t.s..t.e)?).ok()?.into_iter();
    match tokens.next()?.tok {
        Tok::Str(text) => Some(text),
        _ => None,
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn contents(src: &str, t: &Tk) -> (usize, usize) {
    (t.s + 1, t.e - usize::from(scan::closed(src, t)))
}

fn query_text(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let (tokens, _) = lex::lex_tolerant(&format!("\"{text}"));
    match tokens.into_iter().next().map(|t| t.tok) {
        Some(Tok::Str(value)) => Cow::Owned(value),
        _ => Cow::Borrowed(text),
    }
}

fn nearby<'s>(m: &Model<'s>, i: usize) -> Vec<Cow<'s, str>> {
    let end = m.code.len();
    (1..=64)
        .flat_map(|d| [i.checked_sub(d), i.checked_add(d).filter(|x| *x < end)])
        .flatten()
        .filter_map(|j| {
            let t = &m.code[j];
            match t.k {
                K::Ident => Some(Cow::Borrowed(m.text(t))),
                K::Str => unquote(m.src, t).map(Cow::Owned),
                _ => None,
            }
        })
        .collect()
}

fn valid_identifier(word: &str) -> bool {
    !word.is_empty()
        && !word.as_bytes()[0].is_ascii_digit()
        && !KEYWORDS.contains(&word)
        && word
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn label_declaration(names: &Index, text: &str) -> String {
    let ty = [
        (LabelKind::Zone, "zones"),
        (LabelKind::Spawn, "spawns"),
        (LabelKind::Object, "objects"),
        (LabelKind::Path, "path"),
    ]
    .iter()
    .find_map(|&(kind, ty)| names.get(Slot::Label(kind).keys()[0], text).map(|_| ty))
    .unwrap_or("objects");
    if valid_identifier(text) {
        return format!("{text}: {ty}");
    }
    let ident = text.replace(['-', '.'], "_");
    let ident = if valid_identifier(&ident) {
        ident
    } else {
        format!("map_{ident}")
    };
    format!("{ident}: {ty} = \"{text}\"")
}

/// The matching level names and the whole token to replace. `None` leaves
/// the slot to the ordinary language completion.
pub(crate) fn completions(m: &Model, off: usize, names: &Index, related: bool) -> Option<Vec<CompletionItem>> {
    if names.is_empty() {
        return None;
    }
    let after = m.ci(off);
    let at = after
        .checked_sub(1)
        .and_then(|i| m.code.get(i).map(|t| (i, t)));
    let string =
        at.filter(|(_, t)| t.k == K::Str && (off < t.e || off == t.e && !scan::closed(m.src, t)));
    let word = at.filter(|(_, t)| t.k == K::Ident && off <= t.e);
    let i = string.or(word).map_or(after, |(i, _)| i);
    let first = first_on_line(m, i, off);
    let slot = label_line(m, first, i)
        .or_else(|| value_slot(m, i))
        .or_else(|| string.and_then(|_| parsed_literal(m, i)))?;
    let (start, end) = match (slot, string, word) {
        (_, Some((_, t)), _) => contents(m.src, t),
        (Slot::LabelName(_), _, Some((_, t))) => (t.s, t.e),
        // A word outside quotes can be a local value. Keep its ordinary
        // completions instead of replacing it with a quoted asset name.
        (_, _, Some(_)) => return None,
        _ => (off, off),
    };
    if off < start || off > end {
        return None;
    }
    let query = query_text(&m.src[start..off]);
    let near = nearby(m, i);
    let near: Vec<&str> = near.iter().map(AsRef::as_ref).collect();
    let mut found: Vec<_> = slot
        .keys()
        .iter()
        .flat_map(|key| names.search(key, &query, &near, MAX_ROWS))
        .collect();
    if matches!(slot, Slot::Text) {
        let folded = query.to_lowercase();
        found.sort_by_cached_key(|name| {
            (
                near.iter()
                    .position(|word| name.name.eq_ignore_ascii_case(word))
                    .unwrap_or(usize::MAX),
                !name.name.to_lowercase().starts_with(&folded),
            )
        });
    }
    let mut out = Vec::new();
    for name in found {
        if matches!(slot, Slot::Text) && name.name.len() > MAX_TEXT_BYTES
            || out
                .iter()
                .any(|item: &CompletionItem| item.label == name.name)
        {
            continue;
        }
        let insert = match slot {
            Slot::LabelName(Some(_)) if valid_identifier(&name.name) => name.name.clone(),
            Slot::LabelName(Some(_)) => continue,
            Slot::LabelName(None) if m.is_punct(i + usize::from(word.is_some()), ":") => {
                continue;
            }
            Slot::LabelName(None) => label_declaration(names, &name.name),
            _ if string.is_some() => escape(&name.name),
            _ => format!("\"{}\"", escape(&name.name)),
        };
        out.push(CompletionItem {
            label: name.name.clone(),
            kind: kind::VALUE,
            detail: name.detail.clone(),
            documentation: Markup::markdown(name.detail.clone()),
            insert_text: insert.clone(),
            insert_text_format: PLAIN_TEXT,
            sort_text: format!("{:04}", out.len()),
            map_name: Some(name.clone()),
            secondary: None,
            text_edit: Some(TextEdit {
                range: m.li.range(start, end),
                new_text: insert,
            }),
        });
    }
    let listed = out.iter().map(|row| row.label.as_str()).collect::<Vec<_>>();
    let other = if related && !matches!(slot, Slot::LabelName(_)) {
        names.related(&query, slot.keys(), &listed)
    } else {
        Vec::new()
    };
    if out.is_empty() && other.is_empty() && !slot.keys().iter().any(|key| names.has_kind(key)) {
        return None;
    }
    out.truncate(MAX_ROWS);
    if string.is_none() && !matches!(slot, Slot::LabelName(_) | Slot::Label(_)) {
        // A value place can take a local or a call as well as a string.
        // Leave those source completions in the usual language order.
        out.extend(
            complete::complete(m, off, super::tags::stock())
                .into_iter()
                .map(|mut item| {
                    item.sort_text.insert(0, '1');
                    item
                }),
        );
    }
    let heading = format!("Also {}, outside the {} choices", names.on_level(), slot.word());
    for name in other.into_iter().filter(|name| name.name.len() <= MAX_TEXT_BYTES) {
        let insert = if string.is_some() { escape(&name.name) } else { format!("\"{}\"", escape(&name.name)) };
        out.push(CompletionItem {
            label: name.name.clone(),
            kind: kind::VALUE,
            detail: name.detail.clone(),
            documentation: Markup::markdown(name.detail.clone()),
            insert_text: insert.clone(),
            insert_text_format: PLAIN_TEXT,
            sort_text: format!("2{:04}", out.len()),
            map_name: Some(name.clone()),
            secondary: Some(heading.clone()),
            text_edit: Some(TextEdit { range: m.li.range(start, end), new_text: insert }),
        });
    }
    Some(out)
}

/// Puts what the level has by the word at `off` after the script's own
/// names, where the two stand under one heading: a place for a HUD or a
/// waypoint, which takes neither first.
pub(super) fn also(m: &Model, off: usize, names: &Index, rows: &mut Vec<CompletionItem>) {
    let here = complete::ALSO_HERE;
    if !rows.iter().any(|row| row.secondary.as_deref() == Some(here)) {
        return;
    }
    let start = m.src[..off].rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| {
        i + m.src[i..].chars().next().map_or(0, char::len_utf8)
    });
    let listed: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
    let found = names.related(&m.src[start..off], &[], &listed);
    let found: Vec<_> = found.into_iter().filter(|name| name.name.len() <= MAX_TEXT_BYTES).collect();
    if found.is_empty() {
        return;
    }
    let both = format!("{here} and {}", names.on_level());
    for row in rows.iter_mut().filter(|row| row.secondary.is_some()) {
        row.secondary = Some(both.clone());
    }
    for name in found {
        let insert = format!("\"{}\"", escape(&name.name));
        rows.push(CompletionItem {
            label: name.name.clone(),
            kind: kind::VALUE,
            detail: name.detail.clone(),
            documentation: Markup::markdown(name.detail.clone()),
            insert_text: insert.clone(),
            insert_text_format: PLAIN_TEXT,
            sort_text: format!("~{:04}", rows.len()),
            map_name: Some(name.clone()),
            secondary: Some(both.clone()),
            text_edit: Some(TextEdit { range: m.li.range(start, off), new_text: insert }),
        });
    }
}

fn label_end(m: &Model, def: usize) -> Option<usize> {
    let (_, end) = *m.items.get(m.defs[def].item?)?;
    let i = m.ci(end).checked_sub(1)?;
    Some(if m.is_punct(i, ";") {
        m.code[i.checked_sub(1)?].e
    } else {
        end
    })
}

/// The editable level label in a `label` declaration. An implicit label
/// is the declaration's name; the string after `=` overrides it.
fn label_alias(m: &Model, def: usize) -> Option<(usize, usize, bool)> {
    let d = m.defs.get(def)?;
    let l = m.label_decl(def)?;
    let span = m.items.get(d.item?)?;
    if l.text.is_none() {
        return Some((d.span.0, d.span.1, false));
    }
    let str = m.code[m.ci(d.span.1)..m.ci(span.1)]
        .iter()
        .find(|t| t.k == K::Str)?;
    let (start, end) = contents(m.src, str);
    Some((start, end, true))
}

fn label_target(m: &Model, def: usize, names: &Index) -> Option<Name> {
    let (_, label) = m.checked.label(&m.defs[def].name)?;
    let slot = Slot::Label(label.def.kind);
    let text = labels::reads(&label.def.text, |name| names.get(LABELS, name).is_some());
    slot.lookup(names, text)
}

pub(crate) fn at(m: &Model, off: usize, names: &Index) -> Option<Name> {
    if let Some(r) = m.ref_at(off)
        && m.defs[r.def].kind == DefKind::Label
    {
        return label_target(m, r.def, names);
    }
    let i = m.ci(off).checked_sub(1)?;
    let token = &m.code[i];
    if token.k != K::Str || off > token.e {
        return None;
    }
    let first = first_on_line(m, i, off);
    let slot = label_line(m, first, i)
        .or_else(|| value_slot(m, i))
        .or_else(|| parsed_literal(m, i))?;
    let value = unquote(m.src, token)?;
    if matches!(slot, Slot::Label(_)) {
        let value = labels::reads(&value, |name| names.get(LABELS, name).is_some());
        return slot.lookup(names, value);
    }
    slot.lookup(names, &value)
}

fn report(
    m: &Model,
    names: &Index,
    slot: Slot,
    value: &str,
    start: usize,
    end: usize,
) -> Option<Diagnostic> {
    let key = *slot.keys().first()?;
    if !names.has_kind(key) || names.get(key, value).is_some() {
        return None;
    }
    let code = match slot {
        Slot::Label(_) => "map.label",
        Slot::Tag(_) => "map.tag",
        _ => "map.name",
    };
    Some(info::diag(
        m.li.range(start, end),
        severity::ERROR,
        format!(
            "No {} named `{value}` is available on this level",
            slot.word()
        ),
        code,
    ))
}

pub(crate) fn diagnostics(m: &Model, names: &Index) -> Vec<Diagnostic> {
    let mut out = info::diagnostics(m);
    if names.is_empty() {
        return out;
    }
    for &def in m.labels.values() {
        let Some((_, label)) = m.checked.label(&m.defs[def].name) else {
            continue;
        };
        let Some((start, end, quoted)) = label_alias(m, def) else {
            continue;
        };
        let slot = Slot::Label(label.def.kind);
        let text = labels::reads(&label.def.text, |name| names.get(LABELS, name).is_some());
        if let Some(mut diagnostic) = report(m, names, slot, text, start, end) {
            // These declarations can be absent on maps where they are optional.
            if label.def.min == 0 && names.get(LABELS, text).is_none() {
                diagnostic.severity = severity::WARNING;
            }
            if let Some(near) = names.nearest(slot.keys()[0], &label.def.text) {
                let (start, end, new_text) = if quoted {
                    (start, end, escape(&near.name))
                } else {
                    let Some(end) = label_end(m, def) else {
                        continue;
                    };
                    (end, end, format!(" = \"{}\"", escape(&near.name)))
                };
                diagnostic.fixes.push(Fix {
                    title: format!("Use level label `{}`", near.name),
                    edits: vec![TextEdit {
                        range: m.li.range(start, end),
                        new_text,
                    }],
                });
            }
            out.push(diagnostic);
        }
    }
    let mut missing = |token: &Tk, slot: Slot, value: &str| {
        if matches!(slot, Slot::Tag(Handle::Sound)) && value.starts_with(labels::ANNOUNCER) {
            return;
        }
        let (start, end) = contents(m.src, token);
        if let Some(mut diagnostic) = report(m, names, slot, value, start, end) {
            if let Some(near) = names.nearest(slot.keys()[0], value) {
                diagnostic.fixes.push(Fix {
                    title: format!("Change to `{}`", near.name),
                    edits: vec![TextEdit {
                        range: diagnostic.range,
                        new_text: escape(&near.name),
                    }],
                });
            }
            out.push(diagnostic);
        }
    };
    fix::walk_items(m.script, &mut |expr| {
        if let ExprKind::Str(value) = &expr.kind
            && let Some(slot @ Slot::Tag(_)) = m.checked.ty(expr).and_then(Slot::for_type)
            && let Some(token) = m.code.get(m.ci(m.byte(expr.pos))).filter(|t| t.k == K::Str)
        {
            missing(token, slot, value);
        }
    });
    named_uses(m, |token, slot, value| missing(token, slot, value));
    for (i, token) in m.code.iter().enumerate() {
        if token.k == K::Str
            && palette_tags(m, i)
            && let Some(value) = unquote(m.src, token)
        {
            missing(token, Slot::Tag(Handle::Tag), &value);
        }
    }
    out.sort_by_key(|d| d.range.start);
    out
}

pub(crate) fn rename_label(m: &Model, old: &str, new: &str, class: Class) -> Vec<TextEdit> {
    let (Some(old), Some(new)) = (labels::of_name(old), labels::of_name(new)) else {
        return Vec::new();
    };
    if old == new {
        return Vec::new();
    }
    let mut edits: Vec<_> = m
        .labels
        .values()
        .filter_map(|&def| {
            let d = &m.defs[def];
            let (_, label) = m.checked.label(&d.name)?;
            if !class.satisfies(label.def.kind) || label.def.text != old {
                return None;
            }
            let (s, e, quoted) = label_alias(m, def)?;
            let (s, e, new_text) = if quoted {
                (s, e, new.clone())
            } else {
                let end = label_end(m, def)?;
                (end, end, format!(" = \"{new}\""))
            };
            Some(TextEdit {
                range: m.li.range(s, e),
                new_text,
            })
        })
        .collect();
    edits.sort_by_key(|e| e.range.start);
    edits
}

fn named_uses(m: &Model, mut visit: impl FnMut(&Tk, Slot, &str)) {
    fix::walk_items(m.script, &mut |expr| {
        let ExprKind::Call(name, args) = &expr.kind else {
            return;
        };
        for (i, arg) in args.iter().enumerate() {
            if let Some(slot @ (Slot::Squad | Slot::Order | Slot::Cinematic | Slot::Line)) =
                call_slot(m, name, i)
                && let ExprKind::Str(value) = &arg.kind
                && let Some(token) = m.code.get(m.ci(m.byte(arg.pos))).filter(|t| t.k == K::Str)
            {
                visit(token, slot, value);
            }
        }
    });
}

pub(crate) fn rename_squad(m: &Model, old: &str, new: &str) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    if caps::ai_name_fault(new).is_some() {
        return edits;
    }
    named_uses(m, |t, slot, value| {
        if matches!(slot, Slot::Squad) && value.eq_ignore_ascii_case(old) {
            let (start, end) = contents(m.src, t);
            edits.push(TextEdit {
                range: m.li.range(start, end),
                new_text: escape(new),
            });
        }
    });
    edits.sort_by_key(|e| e.range.start);
    edits
}

#[cfg(test)]
#[path = "map_names_tests.rs"]
mod tests;
