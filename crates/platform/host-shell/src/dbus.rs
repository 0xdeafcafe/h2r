//! The D-Bus messages Linux's desktops are asked with, as bytes: writing the
//! types that are sent, and reading any message that comes back. Little
//! endian on both sides, as every desktop's bus is.

/// A value of a message. What is only read has no writer of its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Byte(u8),
    Bool(bool),
    U32(u32),
    I32(i32),
    F64(f64),
    Str(String),
    Path(String),
    Signature(String),
    Strs(Vec<String>),
    /// `a{sv}`.
    Dict(Vec<(&'static str, Value)>),
    Variant(Box<Value>),
    /// Any array that was read.
    List(Vec<Value>),
    /// A struct, or a pair of a dictionary, that was read.
    Struct(Vec<Value>),
    /// A number that nothing here asks for.
    Wide,
}

impl Value {
    pub(crate) fn str(s: impl Into<String>) -> Self {
        Value::Str(s.into())
    }

    fn signature(&self) -> &'static str {
        match self {
            Value::Byte(_) => "y",
            Value::Bool(_) => "b",
            Value::U32(_) => "u",
            Value::I32(_) => "i",
            Value::F64(_) => "d",
            Value::Str(_) => "s",
            Value::Path(_) => "o",
            Value::Signature(_) => "g",
            Value::Strs(_) => "as",
            Value::Dict(_) => "a{sv}",
            Value::Variant(_) => "v",
            Value::List(_) | Value::Struct(_) | Value::Wide => "",
        }
    }

    /// What is in it, however many variants it is wrapped in.
    pub(crate) fn bare(&self) -> &Value {
        match self {
            Value::Variant(inside) => inside.bare(),
            other => other,
        }
    }
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    fn u32(&mut self, n: u32) {
        self.align(4);
        self.0.extend(n.to_le_bytes());
    }

    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }

    fn signature(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }

    /// An array: its length counts what follows the padding of its first.
    fn array(&mut self, element: usize, write: impl FnOnce(&mut Self)) {
        self.u32(0);
        let len = self.0.len() - 4;
        self.align(element);
        let from = self.0.len();
        write(self);
        let bytes = (self.0.len() - from) as u32;
        self.0[len..len + 4].copy_from_slice(&bytes.to_le_bytes());
    }

    fn variant(&mut self, value: &Value) {
        self.signature(value.signature());
        self.value(value);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Byte(b) => self.0.push(*b),
            Value::Bool(b) => self.u32(u32::from(*b)),
            Value::U32(n) => self.u32(*n),
            Value::I32(n) => self.u32(n.cast_unsigned()),
            Value::F64(n) => {
                self.align(8);
                self.0.extend(n.to_le_bytes());
            }
            Value::Str(s) | Value::Path(s) => self.str(s),
            Value::Signature(s) => self.signature(s),
            Value::Strs(all) => self.array(4, |out| all.iter().for_each(|s| out.str(s))),
            Value::Dict(all) => self.array(8, |out| {
                for (key, value) in all {
                    out.align(8);
                    out.str(key);
                    out.variant(value);
                }
            }),
            Value::Variant(inside) => self.variant(inside),
            Value::List(_) | Value::Struct(_) | Value::Wide => unreachable!("only read"),
        }
    }
}

/// Who a call is to, or what a signal is of.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// "" for a signal, which is to everyone.
    pub to: &'static str,
    pub path: &'static str,
    pub interface: &'static str,
}

const CALL: u8 = 1;
pub(crate) const REPLY: u8 = 2;
pub(crate) const ERROR: u8 = 3;
pub(crate) const SIGNAL: u8 = 4;

/// The bytes of a call of `member`, or of a signal when `place` is to no one.
pub(crate) fn message(serial: u32, place: Place, path: Option<&str>, member: &str, body: &[Value]) -> Vec<u8> {
    let mut inside = Out::default();
    body.iter().for_each(|v| inside.value(v));
    let kind = if place.to.is_empty() { SIGNAL } else { CALL };
    let mut out = Out(vec![b'l', kind, 0, 1]);
    out.u32(inside.0.len() as u32);
    out.u32(serial);
    let signature: String = body.iter().map(Value::signature).collect();
    let fields = [
        (1, Value::Path(path.unwrap_or(place.path).to_owned())),
        (2, Value::str(place.interface)),
        (3, Value::str(member)),
        (6, Value::str(place.to)),
        (8, Value::Signature(signature)),
    ];
    out.array(8, |out| {
        for (code, value) in &fields {
            if matches!(value, Value::Str(s) | Value::Signature(s) if s.is_empty()) {
                continue;
            }
            out.align(8);
            out.0.push(*code);
            out.variant(value);
        }
    });
    out.align(8);
    out.0.extend(inside.0);
    out.0
}

/// A message that came.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Came {
    pub kind: u8,
    /// The serial of the call it answers, or 0.
    pub answers: u32,
    pub interface: String,
    pub member: String,
    pub body: Vec<Value>,
}

/// The bytes a message begins with, which say how many follow.
pub(crate) const HEAD: usize = 16;
/// No answer that is asked for here is near this.
const MOST: usize = 1 << 20;

/// How many bytes follow `head`.
pub(crate) fn rest(head: &[u8; HEAD]) -> Option<usize> {
    if head[0] != b'l' {
        return None;
    }
    let n = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize;
    let (body, fields) = (n(4), n(12));
    let all = fields.checked_next_multiple_of(8)?.checked_add(body)?;
    (all <= MOST).then_some(all)
}

struct In<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> In<'a> {
    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let got = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(got)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn str(&mut self, len: usize) -> Option<String> {
        let text = std::str::from_utf8(self.take(len)?).ok()?.to_owned();
        self.take(1)?;
        Some(text)
    }

    /// The value the front of `signature` is of, and the rest of it.
    fn value<'s>(&mut self, signature: &'s str, depth: u8) -> Option<(Value, &'s str)> {
        if depth > 16 {
            return None;
        }
        let (kind, after) = signature.split_at_checked(1)?;
        let value = match kind {
            "y" => Value::Byte(self.take(1)?[0]),
            "b" => Value::Bool(self.u32()? != 0),
            "u" => Value::U32(self.u32()?),
            "i" => Value::I32(self.u32()?.cast_signed()),
            "n" | "q" => {
                self.align(2);
                self.take(2)?;
                Value::Wide
            }
            "x" | "t" => {
                self.align(8);
                self.take(8)?;
                Value::Wide
            }
            "d" => {
                self.align(8);
                Value::F64(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
            }
            "s" | "o" => {
                let len = self.u32()? as usize;
                let text = self.str(len)?;
                if kind == "s" { Value::Str(text) } else { Value::Path(text) }
            }
            "g" => {
                let len = usize::from(self.take(1)?[0]);
                Value::Signature(self.str(len)?)
            }
            "v" => {
                let len = usize::from(self.take(1)?[0]);
                let inside = self.str(len)?;
                Value::Variant(Box::new(self.value(&inside, depth + 1)?.0))
            }
            "a" => {
                let len = self.u32()? as usize;
                self.align(if after.starts_with(['(', '{', 'x', 't', 'd']) { 8 } else { 1 });
                let end = self.at.checked_add(len).filter(|end| *end <= self.bytes.len())?;
                let mut all = Vec::new();
                while self.at < end {
                    let from = self.at;
                    all.push(self.value(after, depth + 1)?.0);
                    if self.at == from {
                        return None;
                    }
                }
                return Some((Value::List(all), after.get(one(after)?..)?));
            }
            "(" | "{" => {
                self.align(8);
                let (mut all, mut left) = (Vec::new(), after);
                while !left.starts_with([')', '}']) {
                    let (value, more) = self.value(left, depth + 1)?;
                    all.push(value);
                    left = more;
                }
                return Some((Value::Struct(all), &left[1..]));
            }
            _ => return None,
        };
        Some((value, after))
    }
}

/// How much of `signature` its first whole type takes.
fn one(signature: &str) -> Option<usize> {
    let mut open = 0_usize;
    for (at, c) in signature.char_indices() {
        match c {
            'a' => continue,
            '(' | '{' => open += 1,
            ')' | '}' => open = open.checked_sub(1)?,
            _ => {}
        }
        if open == 0 {
            return Some(at + 1);
        }
    }
    None
}

/// Reads a whole message, its head included. `None` for one that is not whole.
pub(crate) fn read(bytes: &[u8]) -> Option<Came> {
    let body = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let mut came = Came { kind: *bytes.get(1)?, ..Came::default() };
    let mut head = In { bytes, at: 12 };
    let (Value::List(fields), _) = head.value("a(yv)", 0)? else { return None };
    let mut signature = String::new();
    for field in fields {
        let Value::Struct(pair) = field else { return None };
        let [Value::Byte(code), value] = &pair[..] else { return None };
        match (code, value.bare()) {
            (2, Value::Str(s)) => came.interface.clone_from(s),
            (3, Value::Str(s)) => came.member.clone_from(s),
            (5, Value::U32(n)) => came.answers = *n,
            (8, Value::Signature(s)) => signature.clone_from(s),
            _ => {}
        }
    }
    head.align(8);
    // A body's padding is counted from its own beginning.
    let mut inside = In { bytes: bytes.get(head.at..head.at.checked_add(body)?)?, at: 0 };
    let mut left = &signature[..];
    while !left.is_empty() {
        let (value, more) = inside.value(left, 0)?;
        came.body.push(value);
        left = more;
    }
    Some(came)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: Place = Place { to: "org.freedesktop.Notifications", path: "/org/freedesktop/Notifications", interface: "org.freedesktop.Notifications" };

    /// `Hello` as the specification lays it out, byte by byte.
    #[test]
    fn a_call_is_laid_out_as_the_bus_reads_it() {
        let bus = Place { to: "a.b", path: "/a", interface: "a.c" };
        let bytes = message(1, bus, None, "Hello", &[]);
        assert_eq!(bytes[..4], [b'l', 1, 0, 1]);
        assert_eq!(bytes[4..12], [0, 0, 0, 0, 1, 0, 0, 0]);
        // The path: code 1, the signature `o`, then the text at a fourth.
        assert_eq!(bytes[16..27], [1, 1, b'o', 0, 2, 0, 0, 0, b'/', b'a', 0]);
        assert_eq!(bytes[27..32], [0; 5], "the next field is at an eighth");
        assert_eq!(bytes[32..36], [2, 1, b's', 0]);
        assert_eq!(bytes.len() % 8, 0);
        let head: [u8; HEAD] = bytes[..HEAD].try_into().unwrap();
        assert_eq!(rest(&head), Some(bytes.len() - HEAD));
    }

    #[test]
    fn what_is_written_reads_back() {
        let body = [
            Value::str("ick"),
            Value::U32(0),
            Value::Strs(vec!["default".into(), "Open".into()]),
            Value::Dict(vec![("urgency", Value::Byte(1)), ("progress", Value::F64(0.5)), ("on", Value::Bool(true))]),
            Value::I32(-1),
        ];
        let came = read(&message(7, NOTES, None, "Notify", &body)).unwrap();
        assert_eq!((came.kind, &came.member[..], &came.interface[..]), (CALL, "Notify", NOTES.interface));
        let pair = |key: &str, value: Value| Value::Struct(vec![Value::str(key), Value::Variant(Box::new(value))]);
        let list = |all: &[&str]| Value::List(all.iter().map(|s| Value::str(*s)).collect());
        assert_eq!(
            came.body,
            [
                Value::str("ick"),
                Value::U32(0),
                list(&["default", "Open"]),
                Value::List(vec![pair("urgency", Value::Byte(1)), pair("progress", Value::F64(0.5)), pair("on", Value::Bool(true))]),
                Value::I32(-1),
            ]
        );
    }

    #[test]
    fn a_signal_is_to_no_one() {
        let place = Place { to: "", path: "/", interface: "com.canonical.Unity.LauncherEntry" };
        let came = read(&message(3, place, Some("/x"), "Update", &[Value::str("application://ick.desktop"), Value::Dict(Vec::new())])).unwrap();
        assert_eq!(came.kind, SIGNAL);
        assert_eq!(came.body[1], Value::List(Vec::new()));
    }

    #[test]
    fn a_message_cut_short_or_too_long_is_none() {
        let bytes = message(1, NOTES, None, "Notify", &[Value::str("ick")]);
        for cut in 0..bytes.len() {
            assert_eq!(read(&bytes[..cut]), None, "{cut}");
        }
        let mut head: [u8; HEAD] = bytes[..HEAD].try_into().unwrap();
        head[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(rest(&head), None);
        head[0] = b'B';
        assert_eq!(rest(&head), None);
    }

    #[test]
    fn a_type_ends_where_its_brackets_do() {
        assert_eq!([one("sv"), one("(ddd)u"), one("a{sv}i"), one("aa(yv)"), one("(d")], [Some(1), Some(5), Some(5), Some(6), None]);
    }
}
