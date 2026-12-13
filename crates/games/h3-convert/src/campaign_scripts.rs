//! Lower the selected Sierra startup branches to H2 HaloScript expressions.
//! Script, global and expression IDs below still identify source records.
//! A partial branch, unsupported argument or unbound volume blocks emission
//! of its enclosing expression. The direct crater export separately selects
//! the verified display transition in scenario/campaign_fade.rs.
//! See docs/games/h3/import.md, "Campaign reader".

use std::collections::BTreeMap;

use h3_map::TagId;
use h3_map::campaign::scripts::{CheckpointCall, Dependencies, Expr, Kind, OpeningScripts};

use crate::{Result, invalid};

#[cfg(test)]
mod tests;

/// A translated operation. The ordered operands are in [Node::args].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op<'a> {
    Begin,
    If,
    Set,
    And,
    Or,
    Not,
    Equal,
    Greater,
    AtLeast,
    AtMost,
    Sleep,
    SleepUntil,
    Wake,
    Print,
    Players,
    ListCount,
    IsCooperative,
    Difficulty,
    RealDifficulty,
    DifficultyValue(&'a str),
    Void,
    FadeIn,
    FadeOut,
    CinematicStop,
    CameraControl,
    /// H2 tests the volume against a fresh (players) list on every poll.
    VolumeTestObjects,
    Save,
    SaveImmediate,
    Boolean(bool),
    Short(i16),
    RealBits(u32),
    String(&'a str),
    /// Index into the destination scenario's trigger volumes.
    Volume(u16),
    /// Source global to be linked by name.
    Global(usize),
    /// Source script reference, e.g. the operand of wake.
    Script(usize),
    /// Direct invocation of a source script.
    Call(usize),
    /// The reader deliberately stopped at an argument boundary.
    Boundary,
    /// No verified translation for this signature or literal.
    Unsupported,
    /// No unique destination trigger under the source name.
    UnboundVolume,
}

/// One expression in its original control-flow context. Source names,
/// signed line numbers and salted datums remain available for diagnostics.
#[derive(Debug)]
pub struct Node<'a> {
    pub source: &'a Expr,
    pub op: Op<'a>,
    pub args: Vec<Node<'a>>,
}

/// Roots by original table index. Script order here is table order only.
/// Startup scheduling stays on the source definitions. The independent
/// continuous threads are outside the opening dependency closure.
#[derive(Debug)]
pub struct Lowered<'a> {
    pub opening: &'a OpeningScripts,
    pub scripts: BTreeMap<usize, Node<'a>>,
    pub globals: BTreeMap<usize, Node<'a>>,
    volumes: BTreeMap<&'a str, u16>,
}

/// Lower the opening against the names in the destination trigger block,
/// in destination order. No source trigger index is copied across.
pub fn lower<'a>(opening: &'a OpeningScripts, triggers: &[&str]) -> Lowered<'a> {
    let selected = &opening.opening;
    let mut volumes = BTreeMap::new();
    let mut translate = |root: &'a Expr| node(root, selected, triggers, &mut volumes);
    let scripts = selected
        .scripts
        .iter()
        .map(|&i| (i, translate(&opening.program.scripts[i].root)))
        .collect();
    let globals = selected
        .globals
        .iter()
        .map(|&i| (i, translate(&opening.program.globals[i].root)))
        .collect();
    Lowered {
        opening,
        scripts,
        globals,
        volumes,
    }
}

// In both games the difficulty enum uses this order. H3 stores the
// index in the upper half of a big-endian word. H2 type 44 reads the low
// half, with 0xffff in the upper half of a retail enum literal.
const DIFFICULTIES: [&str; 4] = ["easy", "normal", "heroic", "legendary"];

/// Lower one source body without following script calls or imposing a
/// dependency boundary. Callers validate the statements they can schedule.
pub(crate) fn lower_body<'a>(root: &'a Expr, triggers: &[&str]) -> Node<'a> {
    let mut selected = Dependencies::default();
    selected.expressions.extend(root.walk().map(|expr| expr.id));
    node(root, &selected, triggers, &mut BTreeMap::new())
}

fn node<'a>(
    source: &'a Expr,
    selected: &Dependencies,
    triggers: &[&str],
    volumes: &mut BTreeMap<&'a str, u16>,
) -> Node<'a> {
    let args: Vec<_> = source
        .args
        .iter()
        .take_while(|a| selected.expressions.contains(&a.id))
        .map(|a| node(a, selected, triggers, volumes))
        .collect();
    let op = if args.len() != source.args.len() {
        Op::Boundary
    } else {
        match (source.kind, source.ty) {
            (Kind::Literal(raw), "boolean") if raw >> 24 <= 1 => Op::Boolean(raw >> 24 != 0),
            (Kind::Literal(0), "void") => Op::Void,
            (Kind::Literal(raw), "game_difficulty") => {
                match DIFFICULTIES.get((raw >> 16) as usize) {
                    Some(&name) if source.name.as_deref() == Some(name) => {
                        Op::DifficultyValue(name)
                    }
                    _ => Op::Unsupported,
                }
            }
            (Kind::Literal(raw), "real") => Op::RealBits(raw),
            (Kind::Literal(raw), "short") => Op::Short((raw >> 16) as i16),
            (Kind::Literal(_), "string") if source.name.is_some() => {
                Op::String(source.name.as_deref().unwrap())
            }
            (Kind::Literal(_), "trigger_volume") => {
                let target = source.name.as_deref().and_then(|name| {
                    let mut matches = triggers.iter().enumerate().filter(|(_, s)| **s == name);
                    let (index, _) = matches.next()?;
                    if name.is_empty() || matches.next().is_some() || index > i16::MAX as usize {
                        return None;
                    }
                    volumes.insert(name, index as u16);
                    Some(index as u16)
                });
                target.map_or(Op::UnboundVolume, Op::Volume)
            }
            (Kind::Global(i), "boolean" | "short") => Op::Global(i),
            (Kind::Script(i), "script") => Op::Script(i),
            (Kind::Call(i), "void" | "short" | "boolean") if args.is_empty() => Op::Call(i),
            (Kind::Builtin, _) => builtin(source),
            _ => Op::Unsupported,
        }
    };
    Node { source, op, args }
}

fn builtin(e: &Expr) -> Op<'_> {
    use Op::*;
    let args = e.args.as_slice();
    let boolean = |e: &Expr| e.ty == "boolean";
    let short = |e: &Expr| e.ty == "short";
    match (e.name.as_deref().unwrap_or_default(), e.ty, args) {
        ("begin", _, [.., last]) if last.ty == e.ty => Begin,
        ("if", "void", [c, yes] | [c, yes, Expr { ty: "void", .. }])
            if boolean(c) && yes.ty == "void" =>
        {
            If
        }
        ("set", "void", [g, v])
            if matches!(g.kind, Kind::Global(_)) && (short(g) || boolean(g)) && g.ty == v.ty =>
        {
            Set
        }
        ("and", "boolean", [_, _, ..]) if args.iter().all(boolean) => And,
        ("or", "boolean", [_, _, ..]) if args.iter().all(boolean) => Or,
        ("not", "boolean", [v]) if boolean(v) => Not,
        ("=", "boolean", [l, r])
            if l.ty == r.ty && (boolean(l) || short(l) || l.ty == "game_difficulty") =>
        {
            Equal
        }
        (">", "boolean", [l, r]) if short(l) && short(r) => Greater,
        (">=", "boolean", [l, r]) if short(l) && short(r) => AtLeast,
        ("<=", "boolean", [l, r]) if l.ty == r.ty && (short(l) || l.ty == "game_difficulty") => {
            AtMost
        }
        ("sleep", "void", [ticks]) if short(ticks) => Sleep,
        ("sleep_until", "void", [test, period]) if boolean(test) && short(period) => SleepUntil,
        ("wake", "void", [s]) if matches!(s.kind, Kind::Script(_)) && s.ty == "script" => Wake,
        ("print", "void", [s]) if s.ty == "string" => Print,
        ("players", "object_list", []) => Players,
        ("game_is_cooperative", "boolean", []) => IsCooperative,
        ("cinematic_stop", "void", []) => CinematicStop,
        ("camera_control", "void", [on]) if boolean(on) => CameraControl,
        ("game_difficulty_get", "game_difficulty", []) => Difficulty,
        ("game_difficulty_get_real", "game_difficulty", []) => RealDifficulty,
        (name @ ("fade_in" | "fade_out"), "void", [r, g, b, ticks])
            if [r, g, b].iter().all(|c| c.ty == "real") && short(ticks) =>
        {
            if name == "fade_in" {
                FadeIn
            } else {
                FadeOut
            }
        }
        ("list_count", "short", [s]) if s.ty == "object_list" => ListCount,
        ("volume_test_players", "boolean", [v]) if v.ty == "trigger_volume" => VolumeTestObjects,
        (_, "void", []) => match e.checkpoint_call() {
            Some(CheckpointCall::Save) => Save,
            Some(CheckpointCall::Immediate) => SaveImmediate,
            _ => Unsupported,
        },
        _ => Unsupported,
    }
}

/// Restrict unquoted references to script and global identifiers. Strings
/// and trigger names go through the compiler's quoted byte grammar.
fn valid_identifier(s: &str) -> bool {
    !s.is_empty() && s.len() < 32 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn identifier(e: &Expr) -> Result<&str> {
    e.name
        .as_deref()
        .filter(|s| valid_identifier(s))
        .ok_or_else(|| invalid(format!("invalid H2 identifier at {:?}", e.id)))
}

fn quoted(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            32..=126 => out.push(b as char),
            _ => write!(out, "\\x{b:02x}").unwrap(),
        }
    }
    out.push('"');
    out
}

impl Node<'_> {
    /// One H2 compiler expression. References are symbolic until the
    /// enclosing scripts and globals are compiled together.
    pub fn expression(&self) -> Result<String> {
        use Op::*;
        let name = match self.op {
            Boolean(b) => return Ok(b.to_string()),
            Void => return Ok("none".into()),
            DifficultyValue(name) => return Ok(name.to_owned()),
            Short(n) => return Ok(n.to_string()),
            RealBits(bits) => return Ok(format!("#real-bits:{bits:08x}")),
            String(s) => return Ok(quoted(s)),
            Volume(_) => return Ok(quoted(self.source.name.as_deref().unwrap())),
            Script(_) | Global(_) => return Ok(identifier(self.source)?.to_owned()),
            Call(_) => identifier(self.source)?,
            Begin => "begin",
            If => "if",
            Set => "set",
            And => "and",
            Or => "or",
            Not => "not",
            Equal => "=",
            Greater => ">",
            AtLeast => ">=",
            AtMost => "<=",
            Sleep => "sleep",
            SleepUntil => "sleep_until",
            Wake => "wake",
            Print => "print",
            Players => "players",
            IsCooperative => "game_is_cooperative",
            Difficulty => "game_difficulty_get",
            RealDifficulty => "game_difficulty_get_real",
            CinematicStop => "cinematic_stop",
            CameraControl => "camera_control",
            FadeIn => "fade_in",
            FadeOut => "fade_out",
            ListCount => "list_count",
            VolumeTestObjects => "volume_test_objects",
            Save => "game_save",
            SaveImmediate => "game_save_immediate",
            Boundary | Unsupported | UnboundVolume => {
                return Err(invalid(format!(
                    "cannot emit {:?} {:?} at {:?} line {}",
                    self.op, self.source.name, self.source.id, self.source.line
                )));
            }
        };
        let mut text = format!("({name}");
        for arg in &self.args {
            text.push(' ');
            text.push_str(&arg.expression()?);
        }
        if self.op == VolumeTestObjects {
            text.push_str(" (players)");
        }
        text.push(')');
        Ok(text)
    }
}

fn resolve_symbol(volumes: &BTreeMap<&str, u16>, ty: &str, token: &[u8]) -> Option<u32> {
    match ty {
        "trigger_volume" => volumes
            .get(std::str::from_utf8(token).ok()?)
            .copied()
            .map(u32::from),
        "game_difficulty" => DIFFICULTIES
            .iter()
            .position(|name| name.as_bytes() == token)
            .map(|index| 0xffff_0000 | index as u32),
        _ => None,
    }
}

impl Lowered<'_> {
    /// Resolve the H2 compiler's symbolic trigger and difficulty operands.
    pub fn resolve(&self, ty: &str, token: &[u8]) -> Option<u32> {
        resolve_symbol(&self.volumes, ty, token)
    }

    /// A complete, parameterless static definition, callable only from its
    /// original callers. References still need linking with the other definitions.
    pub fn static_definition(&self, index: usize) -> Result<String> {
        let body = self
            .scripts
            .get(&index)
            .ok_or_else(|| invalid(format!("unselected script {index}")))?;
        let definition = &self.opening.program.scripts[index];
        let name = &definition.name;
        let ty = definition.root.ty;
        if definition.schedule != Some("static")
            || !definition.parameters.is_empty()
            || !matches!(ty, "void" | "boolean" | "short")
            || !valid_identifier(name)
        {
            return Err(invalid(format!("unsupported static definition {name}")));
        }
        Ok(format!(
            "(script static {ty} {name} {})",
            body.expression()?
        ))
    }

    /// The contiguous authored statements from the first crater wait
    /// through the next wait, including any intervening conditional.
    /// Never turn this partial body into a startup or independent thread.
    pub fn checkpoint_body(&self) -> Result<String> {
        let rows = &self.scripts[&self.opening.encounter].args;
        checkpoint(
            rows,
            self.opening.before.expression,
            self.opening.save,
            self.opening.resume.expression,
        )
    }
}

fn checkpoint(rows: &[Node<'_>], before: TagId, save: TagId, resume: TagId) -> Result<String> {
    let at = |id| {
        rows.iter()
            .position(|n| n.source.id == id)
            .ok_or_else(|| invalid(format!("missing crater expression {id:?}")))
    };
    let first = at(before)?;
    let save = at(save)?;
    let last = at(resume)?;
    if first >= save
        || last != save + 1
        || rows[save].op != Op::Save
        || rows[first].op != Op::SleepUntil
        || rows[last].op != Op::SleepUntil
    {
        return Err(invalid("invalid crater save continuation"));
    }
    Ok(rows[first..=last]
        .iter()
        .map(Node::expression)
        .collect::<Result<Vec<_>>>()?
        .join("\n"))
}
