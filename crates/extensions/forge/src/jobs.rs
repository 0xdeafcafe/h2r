//! A build the editor asks of another place
//! (docs/apps/web-runtime/web-forge.md, "The builds of a session"): the
//! words the game and the browser's worker say to each other. The builds are
//! [`crate::GroundBuilder`]'s and [`crate::NavBuilder`]'s, and the play copy
//! of **Rebuild map**; the map of a [`Made::Ground`] or [`Made::Copy`], and
//! the mesh of a [`Made::Nav`], come beside the words, as bytes.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{GroundClass, GroundReport, NavReport};
use forge_doc::MapRef;

/// What is asked. A document is its canonical JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "make")]
pub enum Work {
    /// The donor of each enemy class, from the disc's maps.
    Donors { classes: Vec<String> },
    /// The map of `document` with its AI ground.
    Ground { document: String },
    /// The map of `document`.
    Copy { document: String },
    /// The bots' mesh of the map of `document`. `base` is how many entries
    /// each block, by name, has without the document.
    Nav { document: String, base: BTreeMap<String, u32> },
}

/// What was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "made")]
pub enum Made {
    Donors { classes: Vec<Donor> },
    Ground { report: GroundReport },
    Copy,
    Nav { report: NavReport },
}

/// A [`GroundClass`] in words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Donor {
    pub name: String,
    pub donor: MapRef,
}

impl From<GroundClass> for Donor {
    fn from(class: GroundClass) -> Self {
        Self { name: class.name, donor: class.donor }
    }
}

impl From<Donor> for GroundClass {
    fn from(class: Donor) -> Self {
        Self { name: class.name, donor: class.donor }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NavLine, NavProblem};
    use forge_doc::Sha256;

    #[test]
    fn the_words_read_back_as_they_were_said() {
        let work = Work::Nav { document: "{}".into(), base: BTreeMap::from([("scenery".into(), 4)]) };
        let text = serde_json::to_string(&work).unwrap();
        assert_eq!(text, r#"{"make":"nav","document":"{}","base":{"scenery":4}}"#);
        assert_eq!(serde_json::from_str::<Work>(&text).unwrap(), work);

        let made = Made::Nav {
            report: NavReport {
                sectors: 3,
                links: BTreeMap::from([("jump".into(), 2)]),
                out_of_map: 1,
                solids: 5,
                problems: vec![NavProblem { kind: "start_off_mesh".into(), what: "start 0".into(), position: [1., 2., 3.5], reason: "no floor".into() }],
                lines: vec![NavLine { kind: "sector".into(), a: [0.; 3], b: [1.; 3] }],
            },
        };
        let text = serde_json::to_string(&made).unwrap();
        assert!(text.contains(r#""made":"nav""#) && text.contains(r#""outOfMap":1"#), "{text}");
        assert_eq!(serde_json::from_str::<Made>(&text).unwrap(), made);
        assert_eq!(serde_json::to_string(&Made::Copy).unwrap(), r#"{"made":"copy"}"#);

        let donor = Donor { name: "grunt".into(), donor: MapRef { map: "03a_oldmombasa".into(), sha256: Sha256::of(b"a map") } };
        let class = GroundClass::from(donor.clone());
        assert_eq!(Donor::from(class), donor);
        let text = serde_json::to_string(&donor).unwrap();
        assert_eq!(serde_json::from_str::<Donor>(&text).unwrap(), donor);
    }
}
