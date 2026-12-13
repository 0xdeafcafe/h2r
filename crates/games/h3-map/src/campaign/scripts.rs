//! Source expression trees for campaign scenarios. Script opcodes, indices and
//! datums belong to the cache. Nothing here executes or renumbers them.
use super::{Error, Mission, Opening, Result, Struct, TagId, expression, fields, value};
use std::collections::{BTreeMap, HashSet};

pub mod ark;
pub mod cortana;
pub mod covenant;
pub mod crows_nest;
pub mod halo;
mod insertion;
mod opening;
mod progression;
pub mod storm;
/// Insertion zero in the damaged elevator on Tsavo Highway.
pub mod tsavo;
pub(super) use opening::{objectives, player_wait, wait};
pub use opening::{Dependencies, GruntCamp, JungleRoute, Objective, OpeningScripts, Wait, sierra_117_scripts};
pub use progression::{EncounterStage, MissionRoute, ScriptSite, ZoneAction, ZoneTrigger};

/// An objective in the upper Jungle Walk encounter after its first placements.
#[derive(Debug)]
pub struct JungleObjective {
    /// Salted datum of the sleep_until expression.
    pub expression: TagId,
    /// Name and source index of each alternative player volume, in order.
    /// Entering either volume suffices for a two-volume gate.
    pub volumes: Vec<(String, usize)>,
    /// Explicit polling interval, or None when the source omits it.
    pub interval: Option<i16>,
    /// Authored short assigned to this encounter’s objective control.
    pub value: i16,
    /// Whether a direct game_save follows the assignment.
    pub save: bool,
}

/// A resolved expression. Calls own their ordered arguments, so nested
/// conditions and calls in different branches remain distinguishable.
#[derive(Debug)]
pub struct Expr {
    /// Salted script expression datum.
    pub id: TagId,
    /// Source file line number, or zero for compiler-generated nodes.
    pub line: i16,
    /// Source opcode. Overloads of the same name can have different opcodes.
    pub opcode: u16,
    /// The scenario definition's name for the expression's value type.
    pub ty: &'static str,
    /// Verified name for calls and bindings, optional token for literals.
    pub name: Option<String>,
    /// Interpretation of the expression word and flag bits.
    pub kind: Kind,
    /// Direct arguments in the sibling chain, empty on primitives.
    pub args: Vec<Expr>,
}

/// Save and revert operations observed in Sierra's source scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointCall {
    /// Request a regular save.
    Save,
    /// Request a save immediately.
    Immediate,
    /// Request a cinematic-skip save.
    CinematicSkip,
    /// Cancel a pending save.
    Cancel,
    /// Query whether a save is in progress.
    Saving,
    /// Request a revert.
    Revert,
    /// Query whether the game reverted.
    Reverted,
}

impl CheckpointCall {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "game_save" => Self::Save,
            "game_save_immediate" => Self::Immediate,
            "game_save_cinematic_skip" => Self::CinematicSkip,
            "game_save_cancel" => Self::Cancel,
            "game_saving" => Self::Saving,
            "game_revert" => Self::Revert,
            "game_reverted" => Self::Reverted,
            _ => return None,
        })
    }
}

impl Expr {
    /// Recognize checkpoint builtins independently of any script or literal
    /// with the same spelling.
    pub fn checkpoint_call(&self) -> Option<CheckpointCall> {
        if self.kind != Kind::Builtin {
            return None;
        }
        CheckpointCall::named(self.name.as_deref()?)
    }

    /// Preorder within this expression. Resolve script calls separately
    /// through the program to keep recursive and concurrent calls finite.
    pub fn walk(&self) -> impl Iterator<Item = &Expr> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let node = stack.pop()?;
            stack.extend(node.args.iter().rev());
            Some(node)
        })
    }
}

/// Call targets and operand storage in the source map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Engine function, including control flow.
    Builtin,
    /// Direct script invocation by script table index.
    Call(usize),
    /// A script or command script passed as an argument, including to wake.
    Script(usize),
    /// Scenario global index.
    Global(usize),
    /// Engine-owned variable encoded with a negative index.
    External(i32),
    /// Index in the enclosing script's parameter block.
    Parameter(usize),
    /// Raw big-endian expression word. A short occupies its high half.
    Literal(u32),
}

/// A script or global in source table order.
#[derive(Debug)]
pub struct Definition {
    /// Name in the scenario.
    pub name: String,
    /// Script scheduling kind, or `None` for a global.
    pub schedule: Option<&'static str>,
    /// Ordered parameter names and declared types for script calls.
    pub parameters: Vec<(String, &'static str)>,
    /// Script body or global initializer.
    pub root: Expr,
}

/// Source program, including branches beyond the opening.
#[derive(Debug)]
pub struct Program {
    /// Script indices are stable across expressions.
    pub scripts: Vec<Definition>,
    /// Globals referenced by `Kind::Global`.
    pub globals: Vec<Definition>,
}

fn invalid(why: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("campaign scripts: {why}"))
}

struct Reader<'a> {
    scripts: &'a [Struct],
    globals: &'a [Struct],
    expressions: &'a [Struct],
    strings: &'a [u8],
    seen: HashSet<TagId>,
    builtins: BTreeMap<u16, &'a str>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, id: TagId) -> Result<&'a Struct> {
        if !self.seen.insert(id) {
            return Err(invalid(format!("repeated expression {id:?}")));
        }
        expression(self.expressions, id)
    }

    fn token(&self, row: &Struct) -> Option<&'a str> {
        let tail = self.strings.get(row.int("string_address")? as usize..)?;
        let end = tail.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&tail[..end])
            .ok()
            .filter(|s| !s.is_empty())
    }

    fn node(&mut self, id: TagId, params: &[Struct], depth: usize) -> Result<(Expr, TagId)> {
        // Bound recursion even for a chain of distinct, valid salted links.
        if depth > 64 {
            return Err(invalid(format!("expression nesting at {id:?}")));
        }
        let r = self.take(id)?;
        let f = fields(r);
        let ty = r
            .enum_name("value_type")
            .filter(|&t| t != "invalid")
            .ok_or_else(|| invalid(format!("unknown type at {id:?}")))?;
        let opcode = f.int("opcode")? as u16;
        let raw = value(r)?;
        let flags = f.u32("flags")?;
        let mut args = Vec::new();
        let binding = |rows: &[Struct], field: &str, i: usize, text: Option<&str>| -> Result<()> {
            let name = rows.get(i).and_then(|row| row.text(field));
            if name.is_none() || name.as_deref() != text {
                return Err(invalid(format!(
                    "{id:?} {field}[{i}] disagrees with {text:?}"
                )));
            }
            Ok(())
        };
        let (kind, name) = match flags {
            8 | 10 => {
                let head = self.take(TagId(raw))?;
                let h = fields(head);
                if h.u32("flags")? != 9
                    || head.enum_name("value_type") != Some("function_name")
                    || h.int("opcode")? != i64::from(opcode)
                {
                    return Err(invalid(format!("invalid call head at {id:?}")));
                }
                let name = self
                    .token(head)
                    .ok_or_else(|| invalid(format!("missing function at {id:?}")))?;
                let mut arg = TagId(h.u32("next_expression")?);
                while !arg.is_none() {
                    let (node, next) = self.node(arg, params, depth + 1)?;
                    args.push(node);
                    arg = next;
                }
                let kind = if flags == 10 {
                    let i = usize::from(opcode);
                    binding(self.scripts, "script_name", i, Some(name))?;
                    if fields(&self.scripts[i]).block("parameters")?.len() != args.len() {
                        return Err(invalid(format!("wrong arity for {name} at {id:?}")));
                    }
                    Kind::Call(i)
                } else {
                    if self
                        .builtins
                        .insert(opcode, name)
                        .is_some_and(|old| old != name)
                    {
                        return Err(invalid(format!("conflicting builtin {opcode} at {id:?}")));
                    }
                    if let Some(op) = CheckpointCall::named(name) {
                        let expected = match op {
                            CheckpointCall::Saving | CheckpointCall::Reverted => "boolean",
                            _ => "void",
                        };
                        if ty != expected || !args.is_empty() {
                            return Err(invalid(format!("invalid signature for {name} at {id:?}")));
                        }
                    }
                    if name == "wake"
                        && !matches!(
                            args.as_slice(),
                            [Expr {
                                kind: Kind::Script(_),
                                ty: "script",
                                ..
                            }]
                        )
                    {
                        return Err(invalid(format!("invalid wake at {id:?}")));
                    }
                    Kind::Builtin
                };
                (kind, Some(name))
            }
            9 if matches!(ty, "script" | "ai_command_script") => {
                let i = (raw >> 16) as usize;
                let name = self.token(r);
                binding(self.scripts, "script_name", i, name)?;
                (Kind::Script(i), name)
            }
            9 if ty != "function_name" => {
                // The string address of a scalar can be a source position
                // inside an unrelated string, even when it is in range.
                let name = match ty {
                    "boolean" | "short" | "long" | "real" | "void" => None,
                    _ => self.token(r),
                };
                (Kind::Literal(raw), name)
            }
            13 | 29 => {
                let name = self.token(r);
                let i = raw as usize;
                let kind = if flags == 29 {
                    binding(params, "name", i, name)?;
                    Kind::Parameter(i)
                } else if raw >> 16 == 0xffff && (raw as i16) < 0 {
                    if name.is_none() {
                        return Err(invalid(format!("unnamed external at {id:?}")));
                    }
                    Kind::External(raw as i32)
                } else {
                    binding(self.globals, "name", i, name)?;
                    Kind::Global(i)
                };
                (kind, name)
            }
            _ => {
                return Err(invalid(format!(
                    "unsupported flags {flags:#x} for {ty} at {id:?}"
                )));
            }
        };
        Ok((
            Expr {
                id,
                line: f.int("line_number")? as i16,
                opcode,
                ty,
                name: name.map(str::to_owned),
                kind,
                args,
            },
            TagId(f.u32("next_expression")?),
        ))
    }

    fn definition(&mut self, row: &Struct, is_script: bool) -> Result<Definition> {
        let (name, root, ty, params, schedule) = if is_script {
            (
                "script_name",
                "root_expression",
                "return_type",
                fields(row).block("parameters")?,
                Some(
                    row.enum_name("script_type")
                        .ok_or_else(|| invalid("unknown script kind"))?,
                ),
            )
        } else {
            ("name", "initialization_expression", "type", &[][..], None)
        };
        let name = row
            .text(name)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid("empty definition name"))?;
        let (root, next) = self
            .node(TagId(fields(row).u32(root)?), params, 0)
            .map_err(|e| invalid(format!("{name}: {e}")))?;
        if !next.is_none() || row.enum_name(ty) != Some(root.ty) {
            return Err(invalid(format!("invalid root for {name}")));
        }
        let parameters = params
            .iter()
            .map(|param| {
                let name = param
                    .text("name")
                    .ok_or_else(|| invalid("missing parameter name"))?;
                let ty = param
                    .enum_name("type")
                    .ok_or_else(|| invalid("unknown parameter type"))?;
                Ok((name, ty))
            })
            .collect::<Result<_>>()?;
        Ok(Definition {
            name,
            schedule,
            parameters,
            root,
        })
    }
}

impl Program {
    /// Decode the parsed retail campaign expression format.
    /// Walk only live roots. Free expression slots can contain invalid data.
    pub fn read(scenario: &Struct) -> Result<Self> {
        let s = fields(scenario);
        let scripts = s.block("scripts")?;
        let globals = s.block("globals")?;
        let mut reader = Reader {
            scripts,
            globals,
            expressions: s.block("script_expressions")?,
            strings: &scenario
                .data("script_strings")
                .ok_or_else(|| s.missing("script_strings"))?
                .data,
            seen: HashSet::new(),
            builtins: BTreeMap::new(),
        };
        Ok(Self {
            scripts: scripts
                .iter()
                .map(|r| reader.definition(r, true))
                .collect::<Result<_>>()?,
            globals: globals
                .iter()
                .map(|r| reader.definition(r, false))
                .collect::<Result<_>>()?,
        })
    }
}

#[cfg(test)]
mod tests;
