//! A script's options and settings as a form: what each is, and the edit to
//! the source that changes one. Studio's Game types screen and its socket
//! methods draw and change them here. An edit replaces only the value it is
//! asked for, so comments, spacing and order stay, and an edit that would
//! stop the script compiling is refused. See
//! `docs/apps/studio/design/game-types.md`.

use serde::Serialize;

use crate::Ir;
use crate::ide::scan::{K, Tk, scan};
use crate::lang::check::SECONDS_SUFFIX;
use crate::settings;
use crate::ty::Ty;

/// The rows of [`settings::TABLE`] that say what light a match plays under:
/// its hour, whether the sun moves, and how long a day lasts.
pub const LIGHT: [&str; 3] = ["time_of_day", "day_night", "day_length"];

/// What an option holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    Number,
    /// Whole seconds.
    Time,
    Switch,
    /// One of [`Declared::names`], by value from [`Declared::lo`].
    Choice,
}

/// One option a script declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Declared {
    pub name: String,
    /// What a player reads; its name when it gives none.
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    pub holds: Holds,
    pub lo: i32,
    pub hi: i32,
    pub default: i32,
    /// A choice's names, by value from `lo`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

impl Declared {
    /// What the number counts, as a field shows it after the number.
    pub fn unit(&self) -> &'static str {
        if self.holds == Holds::Time { "s" } else { "" }
    }

    /// A value in words: "On", "30 s", "likely".
    pub fn words(&self, value: i32) -> String {
        match self.holds {
            Holds::Number => value.to_string(),
            Holds::Time => format!("{value} s"),
            Holds::Switch => (if value != 0 { "On" } else { "Off" }).to_owned(),
            Holds::Choice => self.name_of(value).map_or_else(|| value.to_string(), str::to_owned),
        }
    }

    fn name_of(&self, value: i32) -> Option<&str> {
        let at = usize::try_from(value.checked_sub(self.lo)?).ok()?;
        self.names.get(at).map(String::as_str)
    }
}

/// The options `ir` declares, in order.
pub fn declared(ir: &Ir) -> Vec<Declared> {
    let text = |i: u16| ir.strings.get(i as usize).map_or("", String::as_str);
    ir.options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let label = text(o.label);
            let time = o.ty == Ty::Int && label.ends_with(SECONDS_SUFFIX);
            Declared {
                name: ir.option_name(i).to_owned(),
                label: label.strip_suffix(SECONDS_SUFFIX).filter(|_| time).unwrap_or(label).to_owned(),
                about: o.description.map_or("", text).to_owned(),
                holds: match o.ty {
                    Ty::Bool => Holds::Switch,
                    Ty::Enum(_) => Holds::Choice,
                    _ if time => Holds::Time,
                    _ => Holds::Number,
                },
                lo: o.lo,
                hi: o.hi,
                default: o.default,
                names: ir.option_values(i).into_iter().map(str::to_owned).collect(),
            }
        })
        .collect()
}

/// `src` with the option `name` declared to start at `value`.
pub fn set_default(src: &str, name: &str, value: i32) -> Result<String, String> {
    let ir = crate::compile(src).map_err(|e| format!("the script does not compile: {e}"))?;
    let options = declared(&ir);
    let o = options.iter().find(|o| o.name == name).ok_or_else(|| format!("the script declares no option `{name}`"))?;
    if !(o.lo..=o.hi).contains(&value) {
        return Err(format!("{} takes {} to {}, not {value}", o.label, o.words(o.lo), o.words(o.hi)));
    }
    let code = code(src);
    let (ty, at) = option_default(src, &code, name).ok_or_else(|| format!("option `{name}` is declared in another file"))?;
    let text = match o.holds {
        Holds::Number => value.to_string(),
        Holds::Time => format!("{value}s"),
        Holds::Switch => (value != 0).to_string(),
        Holds::Choice => {
            let to = o.name_of(value).ok_or_else(|| format!("`{name}` has no value {value}"))?;
            format!("{ty}.{to}")
        }
    };
    checked(splice(src, at, &text))
}

/// The value `ir` sets for the settings row `name`; `None` when it leaves
/// the row alone.
pub fn setting(ir: &Ir, name: &str) -> Option<i32> {
    let (index, _) = settings::named(name)?;
    ir.settings.iter().find(|s| s.index == index).map(|s| s.value)
}

/// `src` with the `settings` line `name` set to `value`, or taken out when
/// `value` is `None`. A script with no block gets one after its header.
pub fn set_setting(src: &str, name: &str, value: Option<i32>) -> Result<String, String> {
    let (_, row) = settings::named(name).ok_or_else(|| match settings::nearest(name) {
        Some(near) => format!("no setting is called `{name}`; `{near}` is the nearest"),
        None => format!("no setting is called `{name}`"),
    })?;
    if let Some(v) = value
        && !row.in_range(v)
    {
        let (lo, hi) = row.kind.range();
        return Err(format!("{} takes {lo} to {hi}, not {v}", row.label));
    }
    crate::compile(src).map_err(|e| format!("the script does not compile: {e}"))?;
    let code = code(src);
    let text = value.map(|v| crate::preset::source_value(row, v));
    let block = settings_block(src, &code);
    let out = match (block, text) {
        (None, None) => return Ok(src.to_owned()),
        (None, Some(text)) => add_block(src, &code, name, &text),
        (Some((open, close)), text) => {
            let found = entries(src, &code, open, close).into_iter().find(|e| tk(src, code[e.name]) == name);
            match (found, text) {
                (Some(e), Some(text)) => splice(src, (code[e.first].s, code[e.last].e), &text),
                (Some(e), None) => remove_entry(src, &code, &e),
                (None, None) => return Ok(src.to_owned()),
                (None, Some(text)) => add_line(src, code[open].e, code[close].s, name, &text),
            }
        }
    };
    checked(out)
}

fn checked(out: String) -> Result<String, String> {
    match crate::compile(&out) {
        Ok(_) => Ok(out),
        Err(e) => Err(format!("the script does not take that: {e}")),
    }
}

fn code(src: &str) -> Vec<Tk> {
    scan(src).into_iter().filter(|t| t.k != K::Comment).collect()
}

fn tk(src: &str, t: Tk) -> &str {
    &src[t.s..t.e]
}

/// `src` with the bytes `at` replaced.
fn splice(src: &str, at: (usize, usize), text: &str) -> String {
    format!("{}{text}{}", &src[..at.0], &src[at.1..])
}

/// Whether token `i` starts a line.
fn new_line(src: &str, code: &[Tk], i: usize) -> bool {
    i == 0 || src[code[i - 1].e..code[i].s].contains('\n')
}

/// The tokens outside every brace, by index.
fn top(src: &str, code: &[Tk]) -> Vec<usize> {
    let mut depth = 0usize;
    let mut out = Vec::new();
    for (i, t) in code.iter().enumerate() {
        match tk(src, *t) {
            "{" => {
                if depth == 0 {
                    out.push(i);
                }
                depth += 1;
            }
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(i);
                }
            }
            _ if depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

/// The option's type name, and its default's bytes.
fn option_default<'a>(src: &'a str, code: &[Tk], name: &str) -> Option<(&'a str, (usize, usize))> {
    let at = top(src, code).into_iter().find(|&i| {
        tk(src, code[i]) == "option" && code.get(i + 1).is_some_and(|t| t.k == K::Ident && tk(src, *t) == name)
    })?;
    let ty = tk(src, *code.get(at + 3)?);
    let eq = (at + 3..code.len()).find(|&i| tk(src, code[i]) == "=")?;
    let first = eq + 1;
    let start = code.get(first)?.s;
    let mut last = first;
    while let Some(t) = code.get(last + 1)
        && t.k != K::Str
        && tk(src, *t) != ";"
        && !new_line(src, code, last + 1)
    {
        last += 1;
    }
    Some((ty, (start, code[last].e)))
}

/// The settings block's `{` and `}`.
fn settings_block(src: &str, code: &[Tk]) -> Option<(usize, usize)> {
    let top = top(src, code);
    let at = top.iter().position(|&i| tk(src, code[i]) == "settings" && code.get(i + 1).is_some_and(|t| tk(src, *t) == "{"))?;
    let open = *top.get(at + 1)?;
    let close = *top.get(at + 2)?;
    (tk(src, code[close]) == "}").then_some((open, close))
}

/// One `name = value` line: its name's token and its value's first and last.
#[derive(Clone, Copy, Debug)]
struct Entry {
    name: usize,
    first: usize,
    last: usize,
}

fn entries(src: &str, code: &[Tk], open: usize, close: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut i = open + 1;
    while i < close {
        if tk(src, code[i]) == ";" || code.get(i + 1).is_none_or(|t| tk(src, *t) != "=") {
            i += 1;
            continue;
        }
        let first = i + 2;
        let mut last = first;
        while last + 1 < close && tk(src, code[last + 1]) != ";" && !new_line(src, code, last + 1) {
            last += 1;
        }
        if first < close {
            out.push(Entry { name: i, first, last });
        }
        i = last + 1;
    }
    out
}

/// The entry alone on its line takes the line with it, and its comment;
/// one of several takes the `;` after it.
fn remove_entry(src: &str, code: &[Tk], e: &Entry) -> String {
    let (from, mut to) = (code[e.name].s, code[e.last].e);
    let line = src[..from].rfind('\n').map_or(0, |n| n + 1);
    let end = src[to..].find('\n').map_or(src.len(), |n| to + n + 1);
    let alone = src[line..from].trim().is_empty() && {
        let after = src[to..end].trim();
        after.is_empty() || after == ";" || after.starts_with("//")
    };
    if alone {
        return splice(src, (line, end), "");
    }
    if let Some(next) = code.get(e.last + 1)
        && tk(src, *next) == ";"
    {
        to = next.e;
    }
    let to = to + src[to..].len() - src[to..].trim_start_matches(' ').len();
    splice(src, (from, to), "")
}

/// A line added at the end of a block whose brace opens before `inside` and
/// closes at `close`.
fn add_line(src: &str, inside: usize, close: usize, name: &str, text: &str) -> String {
    let body = &src[inside..close];
    if let Some(n) = body.rfind('\n')
        && body[n..].trim().is_empty()
    {
        let at = inside + n + 1;
        return splice(src, (at, at), &format!("    {name} = {text}\n"));
    }
    let kept = body.trim();
    let lines = if kept.is_empty() { String::new() } else { format!("    {kept}\n") };
    splice(src, (inside, close), &format!("\n{lines}    {name} = {text}\n"))
}

/// The words a header line starts with.
const HEADER: [&str; 9] = ["rules", "type", "teams", "points", "uses", "about", "quick", "requires", "use"];

/// The script with a `settings` block of one line, before its first
/// declaration and the comment over it.
fn add_block(src: &str, code: &[Tk], name: &str, text: &str) -> String {
    let block = format!("settings {{\n    {name} = {text}\n}}\n");
    let first = top(src, code).into_iter().find(|&i| {
        new_line(src, code, i)
            && code[i].k == K::Ident
            && !HEADER.contains(&tk(src, code[i]))
            && (i == 0 || tk(src, code[i - 1]) != ",")
    });
    let Some(first) = first else {
        return format!("{}\n\n{block}", src.trim_end());
    };
    let mut at = src[..code[first].s].rfind('\n').map_or(0, |n| n + 1);
    while at > 0 {
        let line = src[..at - 1].rfind('\n').map_or(0, |n| n + 1);
        if !src[line..at].trim_start().starts_with("//") {
            break;
        }
        at = line;
    }
    splice(src, (at, at), &format!("{block}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"rules "T" 1
type slayer

// What a player picks.
enum Pace { slow, fast }
option points: int 1..5 = 1 "Kill points" "Points for each kill" // kept
option wait: time 0s..60s = 10s "Wait"
option pace: Pace = Pace.slow "Pace"
option loud: bool = false

on kill(victim, killer) {
    if killer != none and killer != victim { score(killer, points) }
}
"#;

    fn options(src: &str) -> Vec<Declared> {
        declared(&crate::compile(src).unwrap())
    }

    #[test]
    fn an_option_reads_with_its_label_its_unit_and_its_range() {
        let o = options(SRC);
        let names: Vec<(&str, &str, Holds)> = o.iter().map(|o| (o.name.as_str(), o.label.as_str(), o.holds)).collect();
        assert_eq!(names[0], ("points", "Kill points", Holds::Number));
        assert_eq!(names[1], ("wait", "Wait", Holds::Time));
        assert_eq!(names[2], ("pace", "Pace", Holds::Choice));
        assert_eq!((names[3].0, names[3].2), ("loud", Holds::Switch));
        assert_eq!((o[1].lo, o[1].hi, o[1].default, o[1].unit()), (0, 60, 10, "s"));
        assert_eq!(o[0].about, "Points for each kill");
        assert_eq!(o[2].names, ["slow", "fast"]);
        assert_eq!((o[1].words(10), o[2].words(o[2].hi), o[3].words(0)), ("10 s".into(), "fast".into(), "Off".into()));
    }

    #[test]
    fn a_default_changes_and_the_rest_of_the_line_stays() {
        let out = set_default(SRC, "points", 3).unwrap();
        assert!(out.contains(r#"int 1..5 = 3 "Kill points" "Points for each kill" // kept"#), "{out}");
        let out = set_default(&out, "wait", 45).unwrap();
        assert!(out.contains(r#"0s..60s = 45s "Wait""#), "{out}");
        let fast = options(SRC)[2].hi;
        let out = set_default(&out, "pace", fast).unwrap();
        assert!(out.contains(r#"Pace = Pace.fast "Pace""#), "{out}");
        let out = set_default(&out, "loud", 1).unwrap();
        assert!(out.contains("option loud: bool = true\n"), "{out}");
        assert_eq!(options(&out).iter().map(|o| o.default).collect::<Vec<_>>(), [3, 45, fast, 1]);
        assert_eq!(set_default(&out, "points", 3).unwrap(), out);
    }

    #[test]
    fn a_default_out_of_its_range_is_refused_in_the_options_own_words() {
        assert_eq!(set_default(SRC, "wait", 61).unwrap_err(), "Wait takes 0 s to 60 s, not 61");
        assert_eq!(set_default(SRC, "nope", 1).unwrap_err(), "the script declares no option `nope`");
        assert!(set_default("rules", "points", 1).unwrap_err().starts_with("the script does not compile"));
    }

    /// The first setting makes the block, after the header and over the
    /// comment of the first declaration.
    #[test]
    fn a_setting_is_added_changed_and_taken_out() {
        let noon = set_setting(SRC, "time_of_day", Some(12)).unwrap();
        assert!(noon.contains("type slayer\n\nsettings {\n    time_of_day = noon\n}\n\n// What a player picks.\n"), "{noon}");
        let ir = crate::compile(&noon).unwrap();
        assert_eq!((setting(&ir, "time_of_day"), setting(&ir, "day_night")), (Some(12), None));

        let moving = set_setting(&noon, "day_night", Some(1)).unwrap();
        assert!(moving.contains("    time_of_day = noon\n    day_night = true\n}"), "{moving}");
        let five = set_setting(&moving, "time_of_day", Some(17)).unwrap();
        assert!(five.contains("    time_of_day = 17\n    day_night = true\n"), "{five}");
        let gone = set_setting(&five, "time_of_day", None).unwrap();
        assert!(gone.contains("settings {\n    day_night = true\n}"), "{gone}");
        assert_eq!(set_setting(SRC, "time_of_day", None).unwrap(), SRC);
    }

    #[test]
    fn a_block_on_one_line_keeps_what_it_has() {
        let one = "rules \"T\" 1\ntype slayer\nuses slayer\nsettings { lives = 1; rounds = 2 }\n";
        let added = set_setting(one, "day_length", Some(24)).unwrap();
        let ir = crate::compile(&added).unwrap();
        assert_eq!((setting(&ir, "lives"), setting(&ir, "rounds"), setting(&ir, "day_length")), (Some(1), Some(2), Some(24)), "{added}");
        let gone = set_setting(one, "lives", None).unwrap();
        assert!(gone.contains("settings { rounds = 2 }"), "{gone}");
    }

    #[test]
    fn a_setting_no_row_has_or_out_of_its_range_is_refused() {
        assert!(set_setting(SRC, "time_of_dya", Some(1)).unwrap_err().contains("`time_of_day` is the nearest"));
        assert_eq!(set_setting(SRC, "time_of_day", Some(25)).unwrap_err(), "Time of Day takes 0 to 24, not 25");
    }

    /// Every option of every built-in takes its own default back unchanged,
    /// so the scan reads each way an option is written.
    #[test]
    fn every_builtin_option_and_the_light_settings_can_be_set() {
        for b in crate::builtin::ALL.iter().chain(crate::builtin::LISTED) {
            for o in options(b.source) {
                let out = set_default(b.source, &o.name, o.default).unwrap_or_else(|e| panic!("{} {}: {e}", b.name, o.name));
                let again = options(&out);
                assert_eq!(again, options(b.source), "{} {}", b.name, o.name);
            }
            for name in LIGHT {
                let out = set_setting(b.source, name, Some(1)).unwrap_or_else(|e| panic!("{} {name}: {e}", b.name));
                assert_eq!(setting(&crate::compile(&out).unwrap(), name), Some(1), "{} {name}", b.name);
            }
        }
    }
}
