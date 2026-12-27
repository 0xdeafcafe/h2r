//! The cutscene camera points a level's author moved or turned, in the level
//! document.
//!
//! ```toml
//! [cameras]
//! rows = 12                     # the map's own points, counted
//! hash = "0f1e2d3c4b5a6978"     # and hashed
//!
//! [[cameras.point]]
//! at = 3
//! name = "opening_1"
//! position = [1.0, 2.0, 3.0]
//! orientation = [0.5, 0.0, 0.0] # yaw, pitch and roll, radians
//! ```
//!
//! A map's points are neither added to nor taken from, and their names stay:
//! the scripts name them.
use super::*;

/// Where the scenario's root has the points, and the bytes of one: its name
/// at `+4`, its position at [`PLACE`], then its orientation.
pub const POINTS: (u32, u32) = (0x1e8, 0x40);
/// Where a point has its position and orientation, six floats to its end.
pub const PLACE: usize = 0x28;
const TURN: usize = 0x34;

/// The camera points that are not where the map has them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CamerasDoc {
    /// The map's own points, counted and hashed.
    pub rows: u32,
    pub hash: String,
    #[serde(default, rename = "point")]
    pub points: Vec<PointDoc>,
}

/// One point: what of it changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointDoc {
    pub at: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// Yaw, pitch and roll, radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<[f64; 3]>,
}

fn name(row: &[u8]) -> String {
    let text = &row[4..PLACE - 4];
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    String::from_utf8_lossy(&text[..end]).into_owned()
}

/// The three floats at `at` of `now`, when they are not those of `was`.
fn moved(was: &[u8], now: &[u8], at: usize) -> Option<[f64; 3]> {
    let three = at..at + 12;
    (was[three.clone()] != now[three.clone()]).then(|| {
        let mut words = now[three].chunks_exact(4);
        std::array::from_fn(|_| words.next().map_or(0.0, |b| wide(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))))
    })
}

impl PointDoc {
    fn check(&self) -> Result<(), String> {
        let fits = |v: &f64| (*v as f32).is_finite();
        if self.position.iter().chain(&self.orientation).flatten().all(fits) {
            Ok(())
        } else {
            Err(format!("camera point {} is at no place there is", self.name))
        }
    }
}

impl CamerasDoc {
    /// What took the points `was` to `now`; none when nothing did. An error
    /// says what of it no document holds.
    pub fn of(was: &[Vec<u8>], now: &[Vec<u8>]) -> Result<Option<Self>, String> {
        let same = |(a, b): (&Vec<u8>, &Vec<u8>)| a.len() == b.len() && a[..PLACE] == b[..PLACE];
        if was.len() != now.len() || !was.iter().zip(now).all(same) {
            return Err("more changed of the camera points than where they are".into());
        }
        let mut points = Vec::new();
        for (at, (was, now)) in was.iter().zip(now).enumerate().filter(|(_, (was, now))| was != now) {
            let point = PointDoc {
                at: at as u32,
                name: name(now),
                position: moved(was, now, PLACE),
                orientation: moved(was, now, TURN),
            };
            point.check()?;
            points.push(point);
        }
        Ok((!points.is_empty()).then(|| Self { rows: was.len() as u32, hash: short_hash(&was.concat()), points }))
    }

    /// Whether `was` has the points the document was made over.
    pub fn check_source(&self, was: &[Vec<u8>]) -> Result<(), String> {
        if was.len() != self.rows as usize || short_hash(&was.concat()) != self.hash {
            return Err("the cutscene camera points are not those of the map the level was saved for".into());
        }
        Ok(())
    }

    /// The points `was` with the document's where it says.
    pub fn apply(&self, was: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, String> {
        let mut now = was.to_vec();
        for p in &self.points {
            p.check()?;
            let row = now
                .get_mut(p.at as usize)
                .filter(|row| row.len() == POINTS.1 as usize && name(row) == p.name)
                .ok_or_else(|| format!("the map has no camera point {} at {}", p.name, p.at))?;
            for (at, three) in [(PLACE, &p.position), (TURN, &p.orientation)] {
                for (i, v) in three.iter().flatten().enumerate() {
                    row[at + 4 * i..at + 4 * i + 4].copy_from_slice(&(*v as f32).to_le_bytes());
                }
            }
        }
        Ok(now)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        if self.points.is_empty() {
            return Err("the level's camera points are all where the map has them".into());
        }
        for p in &self.points {
            p.check()?;
            if p.at >= self.rows || !seen.insert(p.at) {
                return Err(format!("camera point {} is not one of the map's {}, or is there twice", p.at, self.rows));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str, place: [f32; 6]) -> Vec<u8> {
        let mut row = vec![0; POINTS.1 as usize];
        row[4..4 + name.len()].copy_from_slice(name.as_bytes());
        for (i, v) in place.iter().enumerate() {
            row[PLACE + 4 * i..PLACE + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        row
    }

    #[test]
    fn a_moved_point_is_written_and_read_back() {
        // One of the map's own floats is no number: a move leaves it.
        let was = vec![
            point("cam_a", [1.0, 2.0, 3.0, 0.1, 0.2, 0.3]),
            point("cam_b", [4.0, 5.0, 6.0, f32::NAN, 0.0, 0.0]),
        ];
        assert_eq!(CamerasDoc::of(&was, &was).unwrap(), None);
        let now = vec![was[0].clone(), point("cam_b", [0.1, -0.0, 1e-7, f32::NAN, 0.0, 0.0])];
        let mut doc = LevelDoc::blank("example", "scnr:scenarios\\example", 0);
        doc.cameras = CamerasDoc::of(&was, &now).unwrap();
        assert!(!doc.is_empty());
        let text = doc.to_toml().unwrap();
        let read = LevelDoc::parse(&text).unwrap();
        assert_eq!(read, doc, "{text}");
        let cameras = read.cameras.unwrap();
        assert_eq!((cameras.points.len(), cameras.points[0].orientation), (1, None));
        cameras.check_source(&was).unwrap();
        assert_eq!(cameras.apply(&was).unwrap(), now, "byte for byte");
        assert!(cameras.check_source(&now).is_err());
        assert!(cameras.apply(&was[..1]).unwrap_err().contains("cam_b"));
    }

    #[test]
    fn what_no_document_holds_is_said() {
        let was = vec![point("cam_a", [0.0; 6])];
        assert!(CamerasDoc::of(&was, &[point("cam_z", [0.0; 6])]).is_err());
        assert!(CamerasDoc::of(&was, &[]).is_err());
        assert!(CamerasDoc::of(&was, &[point("cam_a", [f32::INFINITY, 0.0, 0.0, 0.0, 0.0, 0.0])]).is_err());
        let mut doc = CamerasDoc::of(&was, &[point("cam_a", [1.0; 6])]).unwrap().unwrap();
        doc.points.push(doc.points[0].clone());
        assert!(doc.check().is_err(), "twice");
    }
}
