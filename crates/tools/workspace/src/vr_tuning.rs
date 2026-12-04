//! The `vr-tuning` builder: the numbers that tune the VR session
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! A `vr-tuning` item adds no tag and changes no map. The source must read as
//! a [`frame_types::vr_tuning::VrTuning`] (every field known, by YAML path)
//! and pass its checks; the game installs it at a map load.
use frame_types::vr_tuning::VrTuning;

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
    fn set_fields_adds_a_missing_key_and_section_and_refuses_a_bad_value() {
        let out = set_fields("format: 1\nhand_aim:\n  beta: 3.0\n", &[("hand_aim", "min_cutoff", "2.5".into())]).unwrap();
        assert_eq!(VrTuning::parse(&out).unwrap().hand_aim.min_cutoff, 2.5);
        let out = set_fields("format: 1\n", &[("snap", "cone_deg", "7.0".into())]).unwrap();
        assert_eq!(VrTuning::parse(&out).unwrap().snap.cone_deg, 7.0);
        assert!(set_fields(ITEM, &[("hand_aim", "min_cutoff", "-1.0".into())]).is_err());
        assert!(set_fields(ITEM, &[("hand_aim", "no_such", "1.0".into())]).is_err());
    }
}
