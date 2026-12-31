//! The generated source as a tree, so a statement that has nothing left to
//! do can be taken out before it is written.

use std::fmt;

/// One expression of the source the compiler reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// Nothing to run: a statement that was dropped.
    Nothing,
    /// A number, `true`, a global's name or a quoted name, as written.
    Atom(String),
    Call(String, Vec<Node>),
}

impl Node {
    pub fn call(name: &str, args: impl IntoIterator<Item = Node>) -> Self {
        Self::Call(name.to_owned(), args.into_iter().collect())
    }

    pub fn atom(text: impl Into<String>) -> Self {
        Self::Atom(text.into())
    }

    /// A name of something in the level, or a line of text.
    pub fn name(text: &str) -> Self {
        Self::Atom(quoted(text))
    }

    pub fn is_nothing(&self) -> bool {
        *self == Self::Nothing
    }

    /// Statements in order. Those with nothing to do are left out, and a
    /// `begin` within becomes part of this one.
    pub fn begin(statements: impl IntoIterator<Item = Node>) -> Self {
        let mut kept = Vec::new();
        for s in statements {
            match s {
                Self::Nothing => {}
                Self::Call(name, inner) if name == "begin" => kept.extend(inner),
                s => kept.push(s),
            }
        }
        match kept.len() {
            0 => Self::Nothing,
            1 => kept.remove(0),
            _ => Self::Call("begin".into(), kept),
        }
    }

    /// `(if test then)`, or nothing when there is nothing to do.
    pub fn when(test: Node, then: Node) -> Self {
        if then.is_nothing() {
            return Self::Nothing;
        }
        Self::call("if", [test, then])
    }

    /// Whether running it changes nothing, so its answer can be left unread.
    pub fn only_reads(&self) -> bool {
        match self {
            Self::Nothing | Self::Atom(_) => true,
            Self::Call(name, args) => READS.contains(&name.as_str()) && args.iter().all(Node::only_reads),
        }
    }
}

/// The builtins a test can hold whose work is only their answer.
const READS: &[&str] = &[
    "and", "or", "not", "=", ">", "<", ">=", "<=", "+", "-", "*", "/", "min", "max", "if", "unit",
    "players", "list_get", "list_count", "list_count_not_dead", "volume_test_object",
    "volume_test_objects", "volume_test_objects_all", "game_difficulty_get", "game_difficulty_get_real",
    "game_is_cooperative", "ai_living_count", "ai_nonswarm_count", "ai_swarm_count", "ai_spawn_count",
    "ai_fighting_count", "ai_strength", "ai_combat_status", "ai_actors", "ai_get_object", "ai_get_unit",
    "ai_vehicle_get", "ai_vehicle_get_from_starting_location", "object_get_ai", "object_get_health",
    "object_get_shield", "unit_get_health", "unit_get_shield", "unit_in_vehicle", "vehicle_driver",
    "vehicle_gunner", "vehicle_test_seat", "vehicle_test_seat_list", "device_get_position",
    "device_group_get", "structure_bsp_index", "objects_distance_to_flag", "objects_distance_to_object",
    "objects_can_see_flag", "objects_can_see_object", "cs_command_script_queued", "cs_command_script_running",
    "game_safe_to_save", "game_saving", "game_reverted",
];

/// Text in the compiler's quoted form, its escapes as `hs` reads them.
pub fn quoted(text: &str) -> String {
    use fmt::Write;
    let mut out = String::from("\"");
    for b in text.bytes() {
        match b {
            b'"' | b'\\' => {
                out.push('\\');
                out.push(char::from(b));
            }
            32..=126 => out.push(char::from(b)),
            _ => write!(out, "\\x{b:02x}").expect("a string takes any text"),
        }
    }
    out.push('"');
    out
}

impl fmt::Display for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("none"),
            Self::Atom(text) => f.write_str(text),
            Self::Call(name, args) => {
                write!(f, "({name}")?;
                for a in args {
                    write!(f, " {a}")?;
                }
                f.write_str(")")
            }
        }
    }
}
