//! The plants document (docs/tools/scenario-edit/plants-document.md): the
//! plants a level's author laid, in a package. A `plants` item names one,
//! `levels/<map>.plants.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
//!
//! [[set]]
//! tag = 'DECR:scenarios\decorators\reeds'
//! plants = [
//!   [1.5, 2.0, 0.25, 0.0, 0.0, 1.0, 3.14, 0.5, 0.0],
//! ]
//! ```
//!
//! A plant is nine numbers ([`PlantRow`]). It says where it stands and
//! nothing of the game's: which of the set's pictures it shows, and the
//! light it takes, are worked out when the map is built.
use std::fmt::Write as _;
use std::sync::Arc;

use serde::Deserialize;

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a plants document's file name ends in.
pub const SUFFIX: &str = ".plants.toml";
/// How a set's tag starts.
pub const SET: &str = "DECR:";
/// The most plants one level takes.
pub const MOST: usize = 100_000;

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

/// One plant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantRow {
    pub at: [f32; 3],
    /// The surface's normal there.
    pub up: [f32; 3],
    /// The turn about it, in radians.
    pub turn: f32,
    /// 0 the least size its set gives it, 1 the greatest.
    pub size: f32,
    /// 0 the first of its set's two tints, 1 the second.
    pub tint: f32,
}

impl PlantRow {
    /// The plant as the file keeps it: places to a millimetre or so, and
    /// the rest to what the game's own words hold.
    #[must_use]
    pub fn rounded(self) -> Self {
        let to = |v: f32, by: f32| (v * by).round() / by + 0.0;
        Self {
            at: self.at.map(|v| to(v, 1000.0)),
            up: self.up.map(|v| to(v, 1000.0)),
            turn: to(self.turn, 1000.0),
            size: to(self.size, 100.0),
            tint: to(self.tint, 100.0),
        }
    }

    fn numbers(&self) -> [f32; 9] {
        let ([x, y, z], [i, j, k]) = (self.at, self.up);
        [x, y, z, i, j, k, self.turn, self.size, self.tint]
    }

    fn of([x, y, z, i, j, k, turn, size, tint]: [f32; 9]) -> Self {
        Self {
            at: [x, y, z],
            up: [i, j, k],
            turn,
            size,
            tint,
        }
    }

    fn problem(&self) -> Option<&'static str> {
        if !self.numbers().iter().all(|v| v.is_finite()) {
            return Some("holds something that is no number");
        }
        let long = self.up.iter().map(|v| v * v).sum::<f32>();
        if !(0.9..1.1).contains(&long) {
            return Some("stands on a surface that faces nowhere");
        }
        if ![self.size, self.tint].iter().all(|v| (0.0..=1.0).contains(v)) {
            return Some("has a size or tint outside 0 to 1");
        }
        None
    }
}

/// The plants of one decorator set. Sets nothing was laid of since share
/// their rows with an earlier copy.
#[derive(Clone, Debug)]
pub struct Stand {
    /// The set, `DECR:<tag path>`.
    pub set: String,
    pub plants: Arc<Vec<PlantRow>>,
}

impl PartialEq for Stand {
    /// Shared rows are the same with no look at them: the editor asks every
    /// frame whether the level's plants are the saved ones.
    fn eq(&self, other: &Self) -> bool {
        self.set == other.set && (Arc::ptr_eq(&self.plants, &other.plants) || self.plants == other.plants)
    }
}

/// Every plant laid in a level, a set at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plants(pub Vec<Stand>);

impl Plants {
    pub fn count(&self) -> usize {
        self.0.iter().map(|s| s.plants.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// These with `rows` of `set` as well.
    #[must_use]
    pub fn with(&self, set: &str, rows: &[PlantRow]) -> Self {
        let mut out = self.clone();
        let rows = rows.iter().map(|r| r.rounded());
        match out.0.iter_mut().find(|s| s.set.eq_ignore_ascii_case(set)) {
            Some(s) => Arc::make_mut(&mut s.plants).extend(rows),
            None => out.0.push(Stand {
                set: set.to_owned(),
                plants: Arc::new(rows.collect()),
            }),
        }
        out.0.retain(|s| !s.plants.is_empty());
        out
    }

    /// These without the ones `gone` takes, by set and place.
    #[must_use]
    pub fn without(&self, gone: impl Fn(&str, [f32; 3]) -> bool) -> Self {
        let mut out = self.clone();
        for s in &mut out.0 {
            if s.plants.iter().any(|p| gone(&s.set, p.at)) {
                Arc::make_mut(&mut s.plants).retain(|p| !gone(&s.set, p.at));
            }
        }
        out.0.retain(|s| !s.plants.is_empty());
        out
    }

    /// Why they cannot be laid, in words for the author.
    pub fn problem(&self) -> Option<String> {
        if self.count() > MOST {
            return Some(format!(
                "the level has {} plants, and takes {MOST} at most",
                self.count()
            ));
        }
        for (i, s) in self.0.iter().enumerate() {
            if !s.set.starts_with(SET) || s.set.len() == SET.len() {
                return Some(format!("{:?} is no decorator set: {SET}<path>", s.set));
            }
            if self.0[..i].iter().any(|o| o.set.eq_ignore_ascii_case(&s.set)) {
                return Some(format!("{} is listed twice", s.set));
            }
            let mut rows = s.plants.iter().enumerate();
            if let Some((n, why)) = rows.find_map(|(n, p)| Some((n, p.problem()?))) {
                return Some(format!("plant {n} of {} {why}", s.set));
            }
        }
        None
    }
}

/// A plants document.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantsDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// The map's scenario, `scnr:<tag path>`.
    pub scenario: String,
    pub plants: Plants,
    /// They are all the plants the map has: a build takes off any other. For a
    /// map made here, which has none but its author's.
    pub whole: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    version: u32,
    map: String,
    scenario: String,
    #[serde(default)]
    whole: bool,
    #[serde(default)]
    set: Vec<ReadSet>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadSet {
    tag: String,
    plants: Vec<[f32; 9]>,
}

impl PlantsDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the plants document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Read = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        debug_assert_eq!(read.version, found.version);
        let stands = read.set.into_iter().map(|s| Stand {
            set: s.tag,
            plants: Arc::new(s.plants.into_iter().map(PlantRow::of).collect()),
        });
        let plants = Plants(stands.collect());
        match plants.problem() {
            Some(why) => Err(why),
            None => Ok(Self {
                map: read.map,
                scenario: read.scenario,
                plants,
                whole: read.whole,
            }),
        }
    }

    /// A plant to a line, so two versions of a level compare plant by
    /// plant.
    pub fn to_toml(&self) -> Result<String, String> {
        if let Some(why) = self.plants.problem() {
            return Err(why);
        }
        let text = |s: &str| toml::Value::String(s.to_owned()).to_string();
        let mut out = format!(
            "version = {VERSION}\nmap = {}\nscenario = {}\n",
            text(&self.map),
            text(&self.scenario)
        );
        if self.whole {
            out.push_str("whole = true\n");
        }
        for s in &self.plants.0 {
            write!(out, "\n[[set]]\ntag = {}\nplants = [\n", text(&s.set)).expect("a string");
            for p in s.plants.iter() {
                // `{:?}` keeps the point, and reads back to the same bits.
                let row: Vec<_> = p.numbers().iter().map(|v| format!("{v:?}")).collect();
                writeln!(out, "  [{}],", row.join(", ")).expect("a string");
            }
            out.push_str("]\n");
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(x: f32) -> PlantRow {
        PlantRow {
            at: [x, 1.0 / 3.0, -2.0],
            up: [0.0, 0.0, 1.0],
            turn: 1.0,
            size: 0.25,
            tint: 0.0,
        }
    }

    fn doc(plants: Plants) -> PlantsDoc {
        PlantsDoc {
            map: "example".into(),
            scenario: r"scnr:scenarios\test\example".into(),
            plants,
            whole: false,
        }
    }

    #[test]
    fn a_level_with_plants_reads_back_as_it_was_saved() {
        let plants = Plants::default()
            .with(r"DECR:decorators\reeds", &[row(0.1), row(1.0e-3)])
            .with(r"DECR:decorators\moss", &[row(-120.25)])
            .with(r"decr:DECORATORS\reeds", &[row(7.0)]);
        assert_eq!((plants.0.len(), plants.count()), (2, 4), "a set is one by its path");
        let doc = doc(plants);
        let text = doc.to_toml().unwrap();
        assert_eq!(PlantsDoc::parse(&text).unwrap(), doc);
        assert!(text.contains("\n  [0.1, 0.333, -2.0, 0.0, 0.0, 1.0, 1.0, 0.25, 0.0],\n"), "{text}");
        // Whole numbers a person typed are numbers too.
        let typed = text.replace("[0.1, 0.333, -2.0, 0.0, 0.0, 1.0,", "[0.1, 0.333, -2, 0, 0, 1,");
        assert_eq!(PlantsDoc::parse(&typed).unwrap(), doc);
        let none = PlantsDoc { plants: Plants::default(), whole: true, ..doc };
        assert_eq!(PlantsDoc::parse(&none.to_toml().unwrap()).unwrap(), none);
    }

    #[test]
    fn taking_plants_off_leaves_the_other_sets_shared() {
        let was = Plants::default()
            .with(r"DECR:reeds", &[row(0.0), row(5.0)])
            .with(r"DECR:moss", &[row(50.0)]);
        let now = was.without(|_, at| at[0] < 3.0);
        assert_eq!(now.count(), 2);
        assert!(Arc::ptr_eq(&was.0[1].plants, &now.0[1].plants));
        let now = now.without(|set, _| set == r"DECR:reeds");
        assert_eq!(now.0.len(), 1, "a set with none left is not listed");
        assert_eq!(was.count(), 3);
    }

    #[test]
    fn what_cannot_be_laid_is_refused_by_name() {
        let refuse = |text: &str, why: &str| {
            let said = PlantsDoc::parse(text).unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        let good = doc(Plants::default().with("DECR:reeds", &[row(1.0)])).to_toml().unwrap();
        refuse(&good.replace("version = 1", "version = 2"), "reads up to 1");
        refuse(&good.replace("DECR:", "bloc:"), "no decorator set");
        refuse(&good.replace("0.0, 0.0, 1.0,", "0.0, 0.0, 0.0,"), "faces nowhere");
        refuse(&good.replace("0.25,", "1.5,"), "outside 0 to 1");
        refuse(&good.replace("0.25,", "nan,"), "no number");
        let twice = good.split_once("\n[[set]]").unwrap().1;
        refuse(&format!("{good}\n[[set]]{twice}"), "listed twice");
        assert!(PlantsDoc::parse(&good.replace("plants = [", "plants = [[1.0],")).is_err());
    }
}
