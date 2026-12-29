//! The record of how an output was made. It sits in the cache entry
//! (`provenance.json`) and, on accept, beside the asset
//! (`<asset>.prov.json`). It holds no key.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::AiError;

/// The Unix time, in seconds.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// One input of a run: its path, SHA-256 and origin.
#[derive(Clone, Debug, PartialEq)]
pub struct InputRecord {
    pub path: String,
    pub sha256: String,
    pub origin: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Provenance {
    pub kind: String,
    pub provider: String,
    pub model: String,
    pub version: String,
    pub prompt: String,
    pub revised_prompt: Option<String>,
    pub params: Value,
    pub seed: Option<u64>,
    pub inputs: Vec<InputRecord>,
    /// File names in the cache entry.
    pub outputs: Vec<String>,
    pub cost_usd: f64,
    pub seconds: f64,
    pub licence: Option<String>,
    pub parent: Option<u64>,
    pub created: u64,
    pub cache_key: String,
    /// The reference brief that steered the job: its digest and the index
    /// revision of the cards it was cut from.
    pub brief: Option<reference_kit::brief::Stamp>,
}

impl Provenance {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "provider": self.provider,
            "model": self.model,
            "version": self.version,
            "prompt": self.prompt,
            "revised_prompt": self.revised_prompt,
            "params": self.params,
            "seed": self.seed,
            "inputs": self.inputs.iter().map(|i| json!({
                "path": i.path, "sha256": i.sha256, "origin": i.origin,
            })).collect::<Vec<_>>(),
            "outputs": self.outputs,
            "cost_usd": self.cost_usd,
            "seconds": self.seconds,
            "licence": self.licence,
            "parent": self.parent,
            "created": self.created,
            "cache_key": self.cache_key,
            "brief": self.brief,
        })
    }

    pub fn from_json(v: &Value) -> Option<Provenance> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Some(Provenance {
            kind: s("kind")?,
            provider: s("provider")?,
            model: s("model")?,
            version: s("version").unwrap_or_default(),
            prompt: s("prompt").unwrap_or_default(),
            revised_prompt: s("revised_prompt"),
            params: v.get("params").cloned().unwrap_or(Value::Null),
            seed: v.get("seed").and_then(Value::as_u64),
            inputs: v
                .get("inputs")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|i| InputRecord {
                            path: i["path"].as_str().unwrap_or_default().to_owned(),
                            sha256: i["sha256"].as_str().unwrap_or_default().to_owned(),
                            origin: i["origin"].as_str().unwrap_or_default().to_owned(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            outputs: v
                .get("outputs")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
            cost_usd: v.get("cost_usd").and_then(Value::as_f64).unwrap_or(0.0),
            seconds: v.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
            licence: s("licence"),
            parent: v.get("parent").and_then(Value::as_u64),
            created: v.get("created").and_then(Value::as_u64).unwrap_or(0),
            cache_key: s("cache_key").unwrap_or_default(),
            brief: v.get("brief").and_then(|b| serde_json::from_value(b.clone()).ok()),
        })
    }
}

/// The record's path beside an asset: `<asset>.prov.json`.
pub fn beside(asset: &Path) -> PathBuf {
    let mut name: OsString = asset.as_os_str().to_owned();
    name.push(".prov.json");
    PathBuf::from(name)
}

/// Writes `record` beside `asset`.
pub fn write_beside(asset: &Path, record: &Value) -> Result<PathBuf, AiError> {
    let path = beside(asset);
    let text = serde_json::to_string_pretty(record)
        .map_err(|e| AiError::Failed(format!("provenance: {e}")))?;
    std::fs::write(&path, text)
        .map_err(|e| AiError::Failed(format!("{}: {e}", path.display())))?;
    Ok(path)
}

/// The record beside `asset`.
pub fn read_beside(asset: &Path) -> Result<Value, AiError> {
    let path = beside(asset);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| AiError::NotFound(format!("no provenance beside {}", asset.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| AiError::Failed(format!("{}: {e}", path.display())))
}
