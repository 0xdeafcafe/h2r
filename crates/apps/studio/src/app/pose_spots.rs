//! Where the Pose stage's Level background stands the character
//! (docs/apps/studio/pose-studio.md, "Level"): a spot of the level, one of
//! its scenario's own points (each player starting location, each cutscene
//! camera point), the World view's target, or one the user saved
//! ([`SPOTS_FILE`]: map, name, position, facing).
//!
//! ```text
//!  scenario starting_locations ─┐
//!  cutscene camera points ──────┼─► Spot { name, kind, position, facing }
//!  World view's target ─────────┤      └─ dropped to the floor under it
//!  pose-spots.json (this map's) ┘         (app::pose_level)
//! ```

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::App;

/// Where saved spots are kept, under the data root.
pub const SPOTS_FILE: &str = "studio/pose-spots.json";

/// What a spot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotKind {
    /// A player starting location.
    Start,
    /// A cutscene camera point.
    Camera,
    /// The World view's target.
    World,
    /// One the user saved.
    Saved,
}

impl SpotKind {
    pub fn name(self) -> &'static str {
        match self {
            SpotKind::Start => "start",
            SpotKind::Camera => "camera",
            SpotKind::World => "world",
            SpotKind::Saved => "saved",
        }
    }
}

/// One place to stand: its position in the level and its facing (degrees
/// about up, 0 along +x).
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: String,
    pub kind: SpotKind,
    pub position: [f32; 3],
    pub facing: f32,
}

impl Spot {
    pub fn json(&self) -> Value {
        json!({"name": self.name, "kind": self.kind.name(), "position": self.position, "facing": self.facing})
    }
}

/// A spot as [`SPOTS_FILE`] keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSpot {
    pub map: String,
    pub name: String,
    pub position: [f32; 3],
    pub facing: f32,
}

/// Degrees about up of a forward vector.
fn yaw_of(forward: [f32; 3]) -> f32 {
    forward[1].atan2(forward[0]).to_degrees()
}

/// The scenario's own spots of `map`: each player starting location
/// (`Start 1`, ...), then each cutscene camera point by its name. A block
/// that does not read gives none.
pub fn level_spots<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>) -> Vec<Spot> {
    let mut out = Vec::new();
    if let Ok(scenario) = scenario_edit::Scenario::read(map) {
        let starts = scenario_edit::geometry::markers(&scenario).into_iter().filter(|m| m.block == scenario_edit::BlockKind::StartingLocations);
        for (i, m) in starts.enumerate() {
            out.push(Spot { name: format!("Start {}", i + 1), kind: SpotKind::Start, position: m.position, facing: yaw_of(m.axes[0]) });
        }
    }
    if let Ok(level) = super::cinematics::read(map) {
        for p in &level.points {
            out.push(Spot { name: p.name.clone(), kind: SpotKind::Camera, position: p.position, facing: p.orientation[0].to_degrees() });
        }
    }
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The saved spots' file under the data root. A test that set no data
    /// root gets one of its own under the temp folder.
    fn spots_path(&self) -> std::path::PathBuf {
        if cfg!(test) && self.data_root.is_none() {
            let root = std::env::temp_dir().join(format!("h2studio-test-data-{}", std::process::id()));
            return root.join(SPOTS_FILE);
        }
        self.data_root().join(SPOTS_FILE)
    }

    /// Every saved spot, of every map. None when the file is not there.
    pub fn pose_spots_saved(&self) -> Result<Vec<SavedSpot>, String> {
        let path = self.spots_path();
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// The saved spots of `map`, as spots.
    pub fn pose_map_spots_saved(&self, map: &str) -> Vec<Spot> {
        self.pose_spots_saved()
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.map.eq_ignore_ascii_case(map))
            .map(|s| Spot { name: s.name, kind: SpotKind::Saved, position: s.position, facing: s.facing })
            .collect()
    }

    /// Keep `spot` of `map` as `name` (one of that name on that map, any
    /// case, is replaced) and write the file. The page then stands on it.
    pub fn pose_spot_save(&mut self, map: &str, spot: &Spot, name: &str) -> Result<std::path::PathBuf, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a spot needs a name".into());
        }
        let mut saved = self.pose_spots_saved()?;
        saved.retain(|s| !(s.map.eq_ignore_ascii_case(map) && s.name.eq_ignore_ascii_case(name)));
        saved.push(SavedSpot { map: map.to_owned(), name: name.to_owned(), position: spot.position, facing: spot.facing });
        saved.sort_by(|a, b| (a.map.to_lowercase(), a.name.to_lowercase()).cmp(&(b.map.to_lowercase(), b.name.to_lowercase())));
        let path = self.spots_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.pose.spot = Some(Spot { name: name.to_owned(), kind: SpotKind::Saved, ..spot.clone() });
        Ok(path)
    }

    /// The spots of `map`'s level as the Level card lists them, before the
    /// level loads (each where the scenario puts it, not yet on the floor):
    /// the scenario's own ([`level_spots`]), then the saved ones.
    pub fn pose_level_spots(&self, map: &str) -> Result<Vec<Spot>, String> {
        let mut native = self.source_native_map(map)?;
        let mut spots = level_spots(&mut native);
        spots.extend(self.pose_map_spots_saved(map));
        Ok(spots)
    }

    /// The World view's target as a spot of `map`, facing the World view's

    /// eye: refused when the World view shows another map.
    pub fn pose_world_spot(&self, map: &str) -> Result<Spot, String> {
        let shown = super::disc::open_map_name(self).ok_or("the World view shows no map")?;
        if !shown.eq_ignore_ascii_case(map) {
            return Err(format!("the World view shows {shown}, not {map}"));
        }
        let camera = self.session.camera();
        let (target, eye) = (camera.target, camera.eye());
        let facing = (eye[1] - target[1]).atan2(eye[0] - target[0]).to_degrees();
        Ok(Spot { name: "From the World view".to_owned(), kind: SpotKind::World, position: target, facing })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved spot reads back as written.
    #[test]
    fn a_saved_spot_round_trips() {
        let s = SavedSpot { map: "lockout".into(), name: "Tower".into(), position: [1.0, 2.0, 3.0], facing: 90.0 };
        let text = serde_json::to_string(&vec![s.clone()]).unwrap();
        assert_eq!(serde_json::from_str::<Vec<SavedSpot>>(&text).unwrap(), vec![s]);
        assert_eq!(yaw_of([0.0, 1.0, 0.0]), 90.0);
    }
}
