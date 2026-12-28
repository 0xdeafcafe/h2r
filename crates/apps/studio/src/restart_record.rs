//! Records shared by the desktop and browser restart paths.

use scenario_edit::geometry::{Camera, Exact, Ortho};
use scenario_edit::scenario::Block;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The checksum covers the exact payload bytes, independent of JSON map order.
pub fn seal(value: &Value) -> Value {
    let payload = value.to_string();
    json!({ "version": 1, "checksum": fingerprint(payload.as_bytes()), "payload": payload })
}

/// Decode a session record or the original, unwrapped workspace format.
pub fn open(value: Value) -> Result<Value, String> {
    if !value.is_object() {
        return Err("the session is not an object".into());
    }
    if value.get("version").is_none() {
        return Ok(value);
    }
    if value["version"].as_u64() != Some(1) {
        return Err("unknown session version".into());
    }
    let payload = value["payload"]
        .as_str()
        .ok_or("the session payload is missing")?;
    if value["checksum"].as_u64() != Some(fingerprint(payload.as_bytes())) {
        return Err("the session checksum did not match".into());
    }
    let decoded: Value = serde_json::from_str(payload).map_err(|why| why.to_string())?;
    if !decoded.is_object() {
        return Err("the session payload is not an object".into());
    }
    Ok(decoded)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CameraRecord {
    target: [f32; 3],
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_y: f32,
    exact: Option<ExactRecord>,
    ortho: Option<[f32; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ExactRecord {
    eye: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    near: f32,
    far: f32,
}

impl CameraRecord {
    pub fn from_camera(camera: &Camera) -> Self {
        Self {
            target: camera.target,
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            fov_y: camera.fov_y,
            exact: camera.exact.map(|p| ExactRecord {
                eye: p.eye,
                forward: p.forward,
                up: p.up,
                near: p.near,
                far: p.far,
            }),
            ortho: camera.ortho.map(|p| [p.span, p.near, p.far]),
        }
    }

    pub fn camera(&self) -> Option<Camera> {
        let finite = |v: &[f32]| v.iter().all(|n| n.is_finite());
        if !finite(&self.target)
            || !finite(&[self.yaw, self.pitch, self.distance, self.fov_y])
            || self.distance < 0.0
            || self.fov_y <= 0.0
            || self.fov_y >= std::f32::consts::PI
        {
            return None;
        }
        let exact = if let Some(p) = &self.exact {
            if !finite(&p.eye)
                || !finite(&p.forward)
                || !finite(&p.up)
                || !valid_planes(p.near, p.far)
                || basis_is_flat(p.forward, p.up)
            {
                return None;
            }
            Some(Exact {
                eye: p.eye,
                forward: p.forward,
                up: p.up,
                near: p.near,
                far: p.far,
            })
        } else {
            None
        };
        let ortho = if let Some([span, near, far]) = self.ortho {
            if !span.is_finite() || span <= 0.0 || !valid_planes(near, far) {
                return None;
            }
            Some(Ortho { span, near, far })
        } else {
            None
        };
        Some(Camera {
            target: self.target,
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            fov_y: self.fov_y,
            exact,
            ortho,
        })
    }
}

fn basis_is_flat(forward: [f32; 3], up: [f32; 3]) -> bool {
    use scenario_edit::geometry::{cross, dot};
    let across = cross(forward, up);
    let area = dot(across, across);
    !area.is_finite() || area < 1e-8
}

fn valid_planes(near: f32, far: f32) -> bool {
    near.is_finite() && far.is_finite() && near >= 0.0 && far > near
}

/// The object ID in the scenario row, or the fingerprint of a unique row
/// for blocks without object IDs (and older maps with duplicate IDs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementKey {
    Object(u32),
    Row(u64),
}

impl PlacementKey {
    pub fn capture(block: &Block, index: usize) -> Option<Self> {
        let row = block.entry(index)?;
        let identity = object_id(block, row).map(Self::Object);
        if let Some(identity) = identity
            && identity.resolve(block) == Some(index)
        {
            return Some(identity);
        }
        let identity = Self::Row(fingerprint(row));
        (identity.resolve(block) == Some(index)).then_some(identity)
    }

    pub fn resolve(&self, block: &Block) -> Option<usize> {
        let mut matches = (0..block.len()).filter(|&i| {
            block.entry(i).is_some_and(|row| match *self {
                Self::Object(id) => object_id(block, row) == Some(id),
                Self::Row(hash) => fingerprint(row) == hash,
            })
        });
        let index = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

fn object_id(block: &Block, row: &[u8]) -> Option<u32> {
    block.def.object_type?;
    // The scenario writer assigns this word in scenario::object_ids.
    let id = u32::from_le_bytes(row.get(0x28..0x2c)?.try_into().ok()?);
    (id != 0 && id != u32::MAX).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_records_open_and_a_damaged_payload_is_rejected() {
        let legacy = json!({"map": "lockout"});
        assert_eq!(open(legacy.clone()).unwrap(), legacy);
        let mut wrapped = seal(&legacy);
        assert_eq!(open(wrapped.clone()).unwrap(), legacy);
        wrapped["payload"] = json!(r#"{"map":"midship"}"#);
        assert!(open(wrapped).is_err());
    }
}
