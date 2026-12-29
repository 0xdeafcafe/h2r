//! The checked-in list of faults an importer is known to have, each with
//! its reason.

use serde::Deserialize;

/// One known fault.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The part whose tests meet it (`structure`, `whole`).
    pub part: String,
    /// The maps it is met on. Each of them must still have it.
    pub maps: Vec<String>,
    /// The fault's text, `*` standing for anything.
    pub fault: String,
    /// Why it is there and accepted.
    pub reason: String,
}

/// A crate's list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    #[serde(default, rename = "known")]
    pub entries: Vec<Entry>,
}

/// One part of one map's faults against the list.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Judged {
    /// Faults no entry names.
    pub new: Vec<String>,
    /// Faults an entry names, each with the entry's reason.
    pub known: Vec<(String, String)>,
    /// Entries that name this part and map and no fault of it.
    pub gone: Vec<String>,
}

impl Known {
    /// The list in `text`. An entry with no reason or no map is refused.
    pub fn parse(text: &str) -> Result<Self, String> {
        let known: Known = toml::from_str(text).map_err(|e| e.to_string())?;
        for e in &known.entries {
            if e.reason.trim().is_empty() {
                return Err(format!("{:?} has no reason", e.fault));
            }
            if e.maps.is_empty() {
                return Err(format!("{:?} names no map", e.fault));
            }
        }
        Ok(known)
    }

    /// `faults`, met in `part` of `map`, against the list.
    pub fn judge(&self, part: &str, map: &str, faults: &[String]) -> Judged {
        let mine: Vec<&Entry> = self.entries.iter().filter(|e| e.part == part && e.maps.iter().any(|m| m == map)).collect();
        let mut met = vec![false; mine.len()];
        let mut out = Judged::default();
        for fault in faults {
            let Some(i) = mine.iter().position(|e| fits(&e.fault, fault)) else {
                out.new.push(fault.clone());
                continue;
            };
            met[i] = true;
            out.known.push((fault.clone(), mine[i].reason.clone()));
        }
        out.gone = mine.iter().zip(met).filter(|(_, met)| !met).map(|(e, _)| e.fault.clone()).collect();
        out
    }
}

/// Whether `text` is `pattern`, each `*` of it standing for anything.
pub fn fits(pattern: &str, text: &str) -> bool {
    let mut pieces = pattern.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let pieces: Vec<&str> = pieces.collect();
    let Some((last, middle)) = pieces.split_last() else { return rest.is_empty() };
    for piece in middle {
        let Some(at) = rest.find(piece) else { return false };
        rest = &rest[at + piece.len()..];
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"
        [[known]]
        part = "sounds"
        maps = ["005_intro", "010_jungle"]
        fault = 'halo3\sound\*marine*: *'
        reason = "other maps hold the name with another codec"
    "#;

    #[test]
    fn a_star_stands_for_anything() {
        assert!(fits("a", "a") && !fits("a", "ab") && !fits("a", ""));
        assert!(fits("a*", "a") && fits("a*c", "abc") && fits("*", ""));
        assert!(fits("*b*d", "abcd") && !fits("*b*d", "adcb"));
        assert!(!fits("ab*b", "ab"), "the two ends do not share a letter");
    }

    #[test]
    fn a_fault_is_known_only_in_its_part_and_maps() {
        let known = Known::parse(LIST).unwrap();
        let faults = [r"halo3\sound\marine_1.snd!: no samples".to_owned()];
        let j = known.judge("sounds", "005_intro", &faults);
        assert!(j.new.is_empty() && j.gone.is_empty() && j.known.len() == 1);
        assert_eq!(known.judge("sounds", "guardian", &faults).new, faults);
        assert_eq!(known.judge("bitmaps", "005_intro", &faults).new, faults);
        assert_eq!(known.judge("sounds", "010_jungle", &[]).gone, [r"halo3\sound\*marine*: *"]);
    }

    #[test]
    fn an_entry_needs_a_reason_and_a_map() {
        assert!(Known::parse(&LIST.replace("other maps hold the name with another codec", " ")).is_err());
        assert!(Known::parse(&LIST.replace(r#""005_intro", "010_jungle""#, "")).is_err());
        assert!(Known::parse(&LIST.replace("reason", "why")).is_err());
        assert_eq!(Known::parse("").unwrap(), Known::default());
    }
}
