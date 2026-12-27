//! The edit lines a package's patch is made of, for `app::edit_lines`: the
//! browser reads a tag's changes with the native build's walk and writes no
//! package, so these hold what the walk says and nothing reads them back.
//! `h2studio` has the ones that are saved (the `workspace` crate).

use serde_json::Value;

#[derive(Clone, Debug)]
pub struct SetLine {
    pub path: String,
    pub from: Option<Value>,
    pub value: Value,
}

impl SetLine {
    pub fn from_json(path: &str, value: &Value) -> Result<Self, String> {
        Ok(Self { path: path.to_owned(), from: None, value: value.clone() })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Remove,
    Move,
}

#[derive(Clone, Debug)]
pub struct BlockLine {
    pub path: String,
    pub op: Op,
    pub like: Option<usize>,
    pub index: Option<usize>,
    pub to: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct TagEdit {
    pub tag: String,
    pub was: Option<String>,
    pub block: Vec<BlockLine>,
    pub set: Vec<SetLine>,
}

pub fn hex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
