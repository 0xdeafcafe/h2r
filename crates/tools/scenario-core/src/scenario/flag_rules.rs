//! A netgame flag's flags: which settings of its game type take it
//! ([`crate::layout::flag_rules`]; docs/tools/scenario-edit/scenario-editor.md,
//! "Netgame flags").
//!
//! The game skips a flag spawn, a bomb spawn or a goal with none of the bits
//! its kind needs, so a step that changes a flag's type or team changes its
//! flags with it ([`Scenario::with_flag_rules`]). A map read with such a
//! flag keeps it as it is; [`Scenario::left_out_flags`] finds it.
use super::*;
use crate::edit::{Op, SetField};
use crate::layout::flag_rules;

const FLAGS: BlockKind = BlockKind::NetgameFlags;

/// The field that holds the flags.
pub const FIELD: &str = "flags";

/// A flag's type, team and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind {
    ty: u16,
    team: u16,
    flags: u16,
}

impl Kind {
    fn of(entry: &[u8]) -> Self {
        let def = layout::block(FLAGS);
        let int = |name: &str| {
            def.field(name)
                .and_then(|f| read_field(entry, f).as_int())
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(0)
        };
        Self { ty: int("type"), team: int("team"), flags: int(FIELD) }
    }
}

/// A flag while a step's operations are read: its kind so far, and where
/// the step's own set of its flags is.
struct Row {
    kind: Kind,
    followed: Option<usize>,
}

/// Write the flags the type and team of new netgame flag `entry` need.
pub(super) fn give(entry: &mut [u8]) {
    let kind = Kind::of(entry);
    let at = flag_rules::FLAGS as usize;
    entry[at..at + 2].copy_from_slice(&flag_rules::needed(kind.ty, kind.team).to_le_bytes());
}

impl Scenario {
    /// The netgame flags the game leaves out whatever the game type's flag
    /// or bomb count is, by index.
    pub fn left_out_flags(&self) -> Vec<usize> {
        self.block(FLAGS)
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let k = Kind::of(e);
                flag_rules::left_out(k.ty, k.team, k.flags)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The sets that give each of [`Self::left_out_flags`] the flags its
    /// type and team need.
    pub fn left_out_flag_fixes(&self) -> Vec<Op> {
        self.left_out_flags()
            .into_iter()
            .filter_map(|index| {
                let k = Kind::of(self.block(FLAGS).entry(index)?);
                Some(set(index, flag_rules::needed(k.ty, k.team)))
            })
            .collect()
    }

    /// `ops` with a set of a netgame flag's flags after each set of its type
    /// or team that asks for others ([`flag_rules::follow`]). Flags somebody
    /// chose, and every other operation, stay as they are.
    pub(crate) fn with_flag_rules(&self, ops: Vec<Op>) -> Vec<Op> {
        let of_kind = |op: &Op| {
            matches!(op, Op::Set(s) if s.block == FLAGS && matches!(s.field, "type" | "team"))
        };
        if !ops.iter().any(of_kind) {
            return ops;
        }
        let row = |entry: &[u8]| Row { kind: Kind::of(entry), followed: None };
        let mut rows: Vec<Row> = self.block(FLAGS).entries.iter().map(|e| row(e)).collect();
        let stride = layout::block(FLAGS).stride as usize;
        let mut out = Vec::with_capacity(ops.len() + 1);
        for op in ops {
            // An operation that does not fit is passed on: the step is
            // refused where it is applied.
            let mut follow = None;
            match &op {
                Op::Add { block: FLAGS, entry } if entry.len() == stride => rows.push(row(entry)),
                Op::Remove { block: FLAGS, index } if *index < rows.len() => {
                    rows.swap_remove(*index);
                }
                Op::Set(s) if s.block == FLAGS => {
                    let value = s.value.as_int().and_then(|v| u16::try_from(v).ok());
                    if let (Some(row), Some(v)) = (rows.get_mut(s.index), value) {
                        let was = row.kind;
                        match s.field {
                            "type" => row.kind.ty = v,
                            "team" => row.kind.team = v,
                            FIELD => {
                                row.kind.flags = v;
                                row.followed = None;
                            }
                            _ => {}
                        }
                        if of_kind(&op) {
                            let now = row.kind;
                            let flags = flag_rules::follow(was.flags, (was.ty, was.team), (now.ty, now.team));
                            if flags != was.flags {
                                row.kind.flags = flags;
                                follow = Some((s.index, flags));
                            }
                        }
                    }
                }
                _ => {}
            }
            out.push(op);
            if let Some((index, flags)) = follow {
                // One set for a flag whose type and team both change: a
                // drag's later steps replace it by its flag and field.
                match rows[index].followed {
                    Some(at) => {
                        if let Op::Set(s) = &mut out[at] {
                            s.value = Value::Int(flags.into());
                        }
                    }
                    None => {
                        rows[index].followed = Some(out.len());
                        out.push(set(index, flags));
                    }
                }
            }
        }
        out
    }
}

fn set(index: usize, flags: u16) -> Op {
    Op::Set(SetField {
        block: FLAGS,
        index,
        field: FIELD,
        value: Value::Int(flags.into()),
    })
}
