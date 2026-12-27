//! The `vr-tuning` builder: the numbers that tune the VR session
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! A `vr-tuning` item adds no tag and changes no map. The source must read as
//! a [`vr_tuning::VrTuning`] (every field known, by YAML path)
//! and pass its checks; the game installs it at a map load.
use ::vr_tuning::VrTuning;
/// The stream's pacing, its rows for a form, and the whole tuning's reader:
/// what Studio's VR page edits.
pub use ::vr_tuning::controls::{Act, Controls, Input, Keys, Own, Place};
pub use ::vr_tuning::pacing::{Pacing, Row as PacingRow};
pub use ::vr_tuning::{Hud, WalkBy};
/// A whole `vr-tuning` document.
pub use ::vr_tuning::VrTuning as Tuning;

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<VrTuning, Failure> {
    if job.item.tag.is_some() {
        return Err("a vr-tuning item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    VrTuning::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game reads the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// `text` with the named values set, every other line and comment kept:
/// each edit is `(section, key, value)` with `value` as YAML (`0.08`,
/// `[-0.03, 0.065, -0.085]`). A key the file leaves out is added under its
/// section, a section it leaves out at the end. The result is read back as a
/// [`VrTuning`], so a value a reader cannot run on is refused and nothing is
/// written. Studio's VR bench saves through it (docs/apps/studio/game-view.md,
/// "VR bench").
pub fn set_fields(text: &str, edits: &[(&str, &str, String)]) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for (section, key, value) in edits {
        let header = format!("{section}:");
        let at = lines.iter().position(|l| {
            l.strip_prefix(header.as_str())
                .is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with('#'))
        });
        let Some(at) = at else {
            lines.push(String::new());
            lines.push(header);
            lines.push(format!("  {key}: {value}"));
            continue;
        };
        let end = lines[at + 1..]
            .iter()
            .position(|l| l.chars().next().is_some_and(|c| !c.is_whitespace() && c != '#'))
            .map_or(lines.len(), |n| at + 1 + n);
        let own = format!("  {key}:");
        match (at + 1..end).find(|&i| lines[i].starts_with(&own)) {
            Some(i) => {
                let rest = &lines[i][own.len()..];
                let comment = rest.find(" #").map(|c| rest[c..].to_owned()).unwrap_or_default();
                lines[i] = format!("{own} {value}{comment}");
            }
            None => lines.insert(at + 1, format!("  {key}: {value}")),
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    VrTuning::parse(&out)?;
    Ok(out)
}

/// A tuning file's text as the game's `vr.tuning` gives it.
pub fn json(text: &str) -> Result<serde_json::Value, String> {
    VrTuning::parse(text).and_then(|t| serde_json::to_value(t).map_err(|e| e.to_string()))
}

/// The `pacing` section of a tuning file's text.
pub fn pacing(text: &str) -> Result<Pacing, String> {
    VrTuning::parse(text).map(|t| t.pacing)
}

/// `text` with its `controls` as `to` has them, the rest and every comment
/// outside them kept.
pub fn set_controls(text: &str, to: &Controls) -> Result<String, String> {
    if VrTuning::parse(text)?.controls == *to {
        return Ok(text.to_owned());
    }
    let foot: Vec<String> = Act::ALL.iter().map(|a| format!("    {}: {}", a.id(), to.foot.get(*a).id())).collect();
    let mut block = vec!["controls:".to_owned(), "  foot:".to_owned()];
    block.extend(foot);
    for (name, own) in [("vehicle", &to.vehicle), ("dual", &to.dual)] {
        let has: Vec<String> = Act::ALL.iter().filter_map(|a| Some(format!("    {}: {}", a.id(), own.get(*a)?.id()))).collect();
        block.push(if has.is_empty() { format!("  {name}: {{}}") } else { format!("  {name}:") });
        block.extend(has);
    }
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let is_header = |l: &String| l.strip_prefix("controls:").is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with(['#', '{']));
    match lines.iter().position(is_header) {
        Some(at) => {
            let end = lines[at + 1..].iter().position(|l| l.is_empty() || l.starts_with(|c: char| !c.is_whitespace()));
            let end = end.map_or(lines.len(), |n| at + 1 + n);
            lines.splice(at..end, block);
        }
        None => lines.extend(block),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    if VrTuning::parse(&out)?.controls != *to {
        return Err("the controls do not read back as they were written".into());
    }
    Ok(out)
}

/// `text` with the rows of `to` that differ from the file's own, the rest and
/// every comment kept.
pub fn set_pacing(text: &str, to: &Pacing) -> Result<String, String> {
    to.check()?;
    let was = pacing(text)?;
    let edits: Vec<(&str, &str, String)> = Pacing::ROWS
        .iter()
        .filter_map(|r| {
            let v = to.value(r.key).filter(|v| was.value(r.key) != Some(*v))?;
            Some(("pacing", r.key, if r.whole { format!("{v:.0}") } else { format!("{v:?}") }))
        })
        .collect();
    if edits.is_empty() { Ok(text.to_owned()) } else { set_fields(text, &edits) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: &str = include_str!("../../../../content/vr/tuning.vr.yaml");

    #[test]
    fn set_fields_changes_the_value_and_keeps_every_comment() {
        let out = set_fields(
            ITEM,
            &[
                ("hand_aim", "fore_grip_in_m", "0.1".into()),
                ("arm_ik", "shoulder_in_head", "[-0.04, 0.07, -0.09]".into()),
                ("cull", "latency_ms", "120.0".into()),
            ],
        )
        .unwrap();
        let t = VrTuning::parse(&out).unwrap();
        assert_eq!(t.hand_aim.fore_grip_in_m, 0.1);
        assert_eq!(t.arm_ik.shoulder_in_head, [-0.04, 0.07, -0.09]);
        assert_eq!(t.cull.latency_ms, 120.0);
        assert!(out.contains("120.0 # the headset's 100 ms and one 33 ms sim tick"));
        let comments = |s: &str| s.lines().filter(|l| l.trim_start().starts_with('#')).count();
        assert_eq!(comments(&out), comments(ITEM));
        assert_eq!(out.lines().count(), ITEM.lines().count());
    }

    #[test]
    fn pacing_is_read_and_only_what_changed_is_written() {
        let was = pacing(ITEM).unwrap();
        assert_eq!(set_pacing(ITEM, &was).unwrap(), ITEM);
        let to = was.with("window", 3.0).unwrap().with("calm_s", 2.0).unwrap();
        let out = set_pacing(ITEM, &to).unwrap();
        assert_eq!(pacing(&out).unwrap(), to);
        assert_eq!(out.lines().count(), ITEM.lines().count());
        assert!(out.lines().any(|l| l.starts_with("  calm_s: 2.0")), "a number that is not whole keeps its point");
        // A file with no section gets one.
        let out = set_pacing("format: 1\n", &to).unwrap();
        assert_eq!(pacing(&out).unwrap(), to);
    }

    #[test]
    fn the_controls_are_written_in_their_place_and_nothing_else_moves() {
        let was = VrTuning::parse(ITEM).unwrap().controls;
        assert_eq!(was, Controls::default());
        assert_eq!(set_controls(ITEM, &was).unwrap(), ITEM);
        let mut to = was;
        to.swap(Place::Foot, Act::Fire, Input::RightTrigger);
        to.put(Place::Vehicle, Act::SwitchGrenades, Input::Nothing);
        let out = set_controls(ITEM, &to).unwrap();
        assert_eq!(VrTuning::parse(&out).unwrap(), VrTuning { controls: to, ..VrTuning::parse(ITEM).unwrap() });
        assert_eq!(set_controls(&out, &was).unwrap(), ITEM);
        // In the middle of a file, and in one without them.
        let out = set_controls("format: 1\ncontrols: {}\n\n# the HUD\nhud:\n  distance_m: 0.7\n", &to).unwrap();
        assert!(out.ends_with("\n\n# the HUD\nhud:\n  distance_m: 0.7\n") && VrTuning::parse(&out).unwrap().controls == to, "{out}");
        assert_eq!(VrTuning::parse(&set_controls("format: 1\n", &to).unwrap()).unwrap().controls, to);
    }

    #[test]
    fn set_fields_adds_a_missing_key_and_section_and_refuses_a_bad_value() {
        let out = set_fields("format: 1\nhand_aim:\n  beta: 3.0\n", &[("hand_aim", "min_cutoff", "2.5".into())]).unwrap();
        assert_eq!(VrTuning::parse(&out).unwrap().hand_aim.min_cutoff, 2.5);
        let out = set_fields("format: 1\n", &[("snap", "cone_deg", "7.0".into())]).unwrap();
        assert_eq!(VrTuning::parse(&out).unwrap().snap.cone_deg, 7.0);
        assert!(set_fields(ITEM, &[("hand_aim", "min_cutoff", "-1.0".into())]).is_err());
        assert!(set_fields(ITEM, &[("hand_aim", "no_such", "1.0".into())]).is_err());
    }
}
