//! Reading a call's params, with errors that say which param and why.

use agent_proto::RpcError;
use scenario_edit::BlockKind;
use serde_json::Value;
use studio_proto::code;

use super::err;
use crate::app::rules_edit::{self, Edit};
pub use crate::app::tag_api::block_name;

/// A call's params (always an object by the time a method sees them).
pub struct P<'a>(pub &'a Value);

fn bad(k: &str, want: &str, v: &Value) -> RpcError {
    err(
        code::INVALID_PARAMS,
        format!("{k}: expected {want}, not {v}"),
    )
}

impl P<'_> {
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }
    pub fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
    fn need(&self, k: &str) -> Result<&Value, RpcError> {
        self.get(k)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is required")))
    }
    pub fn str(&self, k: &str) -> Result<&str, RpcError> {
        let v = self.need(k)?;
        v.as_str().ok_or_else(|| bad(k, "a string", v))
    }
    pub fn opt_str(&self, k: &str) -> Result<Option<&str>, RpcError> {
        self.get(k)
            .map(|v| v.as_str().ok_or_else(|| bad(k, "a string", v)))
            .transpose()
    }
    pub fn u64(&self, k: &str) -> Result<u64, RpcError> {
        let v = self.need(k)?;
        v.as_u64()
            .ok_or_else(|| bad(k, "a whole number of 0 or more", v))
    }
    pub fn opt_u64(&self, k: &str) -> Result<Option<u64>, RpcError> {
        self.get(k)
            .map(|v| {
                v.as_u64()
                    .ok_or_else(|| bad(k, "a whole number of 0 or more", v))
            })
            .transpose()
    }
    pub fn usize(&self, k: &str) -> Result<usize, RpcError> {
        self.u64(k).map(|n| n as usize)
    }
    pub fn opt_usize(&self, k: &str) -> Result<Option<usize>, RpcError> {
        self.opt_u64(k).map(|n| n.map(|n| n as usize))
    }
    pub fn i64(&self, k: &str) -> Result<i64, RpcError> {
        let v = self.need(k)?;
        v.as_i64().ok_or_else(|| bad(k, "a whole number", v))
    }
    pub fn opt_f32(&self, k: &str) -> Result<Option<f32>, RpcError> {
        self.get(k)
            .map(|v| {
                v.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f as f32)
                    .ok_or_else(|| bad(k, "a number", v))
            })
            .transpose()
    }
    pub fn bool(&self, k: &str) -> Result<bool, RpcError> {
        match self.get(k) {
            None => Ok(false),
            Some(v) => v.as_bool().ok_or_else(|| bad(k, "true or false", v)),
        }
    }
    pub fn vec3(&self, k: &str) -> Result<[f32; 3], RpcError> {
        vec3(k, self.need(k)?)
    }
    pub fn opt_vec3(&self, k: &str) -> Result<Option<[f32; 3]>, RpcError> {
        self.get(k).map(|v| vec3(k, v)).transpose()
    }
    /// The `block` param as a placement block.
    pub fn block(&self) -> Result<BlockKind, RpcError> {
        block_kind(self.str("block")?)
    }
    /// The `block` and `index` params: an entry that exists.
    pub fn entry(&self, app: &crate::App) -> Result<(BlockKind, usize), RpcError> {
        let kind = self.block()?;
        let index = self.usize("index")?;
        let s = super::scenario::open(app)?;
        let n = s.block(kind).len();
        if index >= n {
            return Err(err(
                code::INVALID_PARAMS,
                format!("{} has {n} entries; no index {index}", block_name(kind)),
            ));
        }
        Ok((kind, index))
    }
}

/// A checked replacement in a source document. The optional old text
/// guards a caller's read against a newer edit in the same range.
pub(super) fn replace_text(text: &str, p: &P, source: &str) -> Result<Option<Edit>, RpcError> {
    let byte = |key: &str| {
        let n = p.u64(key)?;
        usize::try_from(n).map_err(|_| err(code::INVALID_PARAMS, format!("{key}: byte offset is too large")))
    };
    let start = byte("start")?;
    let end = byte("end")?;
    let old = text.get(start..end).ok_or_else(|| {
        err(code::INVALID_PARAMS, "start and end must be ordered UTF-8 byte boundaries in the text")
    })?;
    if source.contains('\0') {
        return Err(err(code::INVALID_PARAMS, "source cannot contain a NUL character"));
    }
    if p.opt_str("was")?.is_some_and(|was| was != old) {
        return Err(err(code::REFUSED, "The text in the range has changed. Read the script again"));
    }
    if source == old {
        return Ok(None);
    }
    let mut text = text.to_owned();
    text.replace_range(start..end, source);
    Ok(Some(Edit::to(text, start + source.len())))
}

/// The byte at a one-based line and UTF-16 column, clamped to text boundaries.
pub(super) fn text_byte(text: &str, p: &P) -> Result<usize, RpcError> {
    let from_one = |k: &str| {
        let n = p.u64(k)?;
        u32::try_from(n).ok().and_then(|n| n.checked_sub(1)).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("{k}: expected 1 or more, not {n}"))
        })
    };
    let position = ::rules::ide::Position { line: from_one("line")?, character: from_one("col")? };
    Ok(rules_edit::byte_at(text, position))
}

/// `[x, y, z]` of finite numbers.
pub fn vec3(k: &str, v: &Value) -> Result<[f32; 3], RpcError> {
    let a = v.as_array().filter(|a| a.len() == 3);
    let n: Option<Vec<f32>> = a.map(|a| {
        a.iter()
            .filter_map(|x| x.as_f64().filter(|f| f.is_finite()).map(|f| f as f32))
            .collect()
    });
    match n {
        Some(n) if n.len() == 3 => Ok([n[0], n[1], n[2]]),
        _ => Err(bad(k, "[x, y, z] of finite numbers", v)),
    }
}

/// A block by name, without case, spaces or underscores (`netgame_flags`,
/// `NetgameFlags`, `vehicles`).
pub fn block_kind(name: &str) -> Result<BlockKind, RpcError> {
    let want = squash(name);
    scenario_edit::layout::BLOCKS
        .iter()
        .map(|b| b.kind)
        .find(|k| squash(&format!("{k:?}")) == want)
        .ok_or_else(|| {
            let names: Vec<String> = scenario_edit::layout::BLOCKS
                .iter()
                .map(|b| block_name(b.kind))
                .collect();
            err(
                code::INVALID_PARAMS,
                format!("no block {name:?} (blocks: {})", names.join(", ")),
            )
        })
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}
