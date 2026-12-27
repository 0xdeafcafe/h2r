//! A glTF file as one `.glb` that stands alone, with a note of our own in it
//! (docs/apps/studio/structure-import.md, "A model of its own"): what a
//! package keeps a model brought in as.

use std::path::Path;

use serde_json::{Value, json};

use super::{array, load_buffers, load_uri, read_err, split};
use crate::Result;

/// Where the note is, in the file's `asset.extras`.
const NOTE: &str = "h2recomp";

/// `bytes` with every buffer and picture it names in its own binary chunk,
/// and `note` in it. `dir` is the folder the files it names are read from.
pub fn pack(bytes: &[u8], dir: Option<&Path>, note: &Value) -> Result<Vec<u8>> {
    let (mut json, bin) = split(bytes)?;
    let buffers = load_buffers(&json, bin, dir)?;
    let mut all: Vec<u8> = Vec::new();
    let mut starts = Vec::new();
    for b in &buffers {
        all.resize(all.len().next_multiple_of(4), 0);
        starts.push(all.len());
        all.extend_from_slice(b);
    }
    let mut views = array(&json, "bufferViews").to_vec();
    for v in &mut views {
        let of = v.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
        let start = starts.get(of).ok_or_else(|| read_err(format!("a buffer view names buffer {of}, which does not exist")))?;
        let at = v.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        v["byteOffset"] = json!(start + at);
        v["buffer"] = json!(0);
    }
    let mut images = array(&json, "images").to_vec();
    for (i, image) in images.iter_mut().enumerate() {
        let Some(uri) = image.get("uri").and_then(Value::as_str).map(str::to_owned) else { continue };
        // A picture that is not there is left as it is: the reader notes it.
        let Ok(data) = load_uri(&uri, dir, &format!("image {i}")) else { continue };
        all.resize(all.len().next_multiple_of(4), 0);
        views.push(json!({ "buffer": 0, "byteOffset": all.len(), "byteLength": data.len() }));
        let kind = if data.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        all.extend(data);
        let Some(image) = image.as_object_mut() else { continue };
        image.remove("uri");
        if !uri.starts_with("data:") && !image.contains_key("name") {
            let stem = Path::new(&uri).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            image.insert("name".into(), json!(stem));
        }
        image.insert("bufferView".into(), json!(views.len() - 1));
        image.insert("mimeType".into(), json!(kind));
    }
    all.resize(all.len().next_multiple_of(4), 0);
    if !all.is_empty() {
        json["buffers"] = json!([{ "byteLength": all.len() }]);
        json["bufferViews"] = json!(views);
    }
    if !images.is_empty() {
        json["images"] = json!(images);
    }
    if !json["asset"].is_object() {
        json["asset"] = json!({ "version": "2.0" });
    }
    if !json["asset"]["extras"].is_object() {
        json["asset"]["extras"] = json!({});
    }
    json["asset"]["extras"][NOTE] = note.clone();
    let mut text = serde_json::to_vec(&json).map_err(|e| crate::Error::Write(e.to_string()))?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut chunks = vec![(0x4E4F_534Au32, text)];
    if !all.is_empty() {
        chunks.push((0x004E_4942, all));
    }
    let len = 12 + chunks.iter().map(|(_, c)| 8 + c.len()).sum::<usize>();
    let word = |n: usize| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| crate::Error::Write("the file is over 4 GB".into()));
    let mut out = Vec::with_capacity(len);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(word(len)?);
    for (kind, chunk) in chunks {
        out.extend(word(chunk.len())?);
        out.extend(kind.to_le_bytes());
        out.extend(chunk);
    }
    Ok(out)
}

/// The note [`pack`] put in the file; null when it has none.
pub fn settings(bytes: &[u8]) -> Result<Value> {
    Ok(split(bytes)?.0["asset"]["extras"][NOTE].clone())
}
