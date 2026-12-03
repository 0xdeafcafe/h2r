//! The `vr-grip` builder: how the right hand holds one weapon in VR
//! (docs/extensions/game/vr-head-look.md, "Editing the grip live").
//!
//! A `vr-grip` item adds no tag and changes no map. The source must read as
//! an [`agent_proto::VrGripDoc`] (every field known, by YAML path) and pass
//! its checks. [`grips`] is what Studio reads from a set; [`render`] is what
//! it writes back, keeping the file's leading comment.
use agent_proto::VrGripDoc;
use content::package::Kind;

use crate::build::{Cx, Failure, Loaded};
use crate::builders::Job;

/// Parses one `vr-grip` source.
pub fn parse(text: &str) -> Result<VrGripDoc, String> {
    let doc: VrGripDoc = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    doc.check()?;
    Ok(doc)
}

fn read(job: &Job<'_>) -> Result<VrGripDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a vr-grip item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game draws with the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// The grips of `packages`' `vr-grip` items: package id, the item's source
/// path inside the package, and the doc. A later grip of the same weapon
/// replaces an earlier one; an item that does not read is left out
/// (`check_package` names it).
pub fn grips(packages: &[Loaded]) -> Vec<(String, String, VrGripDoc)> {
    let mut out: Vec<(String, String, VrGripDoc)> = Vec::new();
    for loaded in packages {
        let manifest = &loaded.package.manifest;
        for item in manifest.items.iter().filter(|i| i.kind == Kind::VrGrip) {
            let Some(source) = item.source.as_ref() else {
                continue;
            };
            let Some(bytes) = loaded.files.get(source) else {
                continue;
            };
            let job = Job {
                item,
                source: bytes,
                files: &loaded.files,
            };
            if let Ok(doc) = read(&job) {
                out.retain(|(_, _, d)| !d.weapon.eq_ignore_ascii_case(&doc.weapon));
                out.push((manifest.package.id.clone(), source.clone(), doc));
            }
        }
    }
    out
}

/// `doc` as the file's text, under the comment lines `previous` opens with.
pub fn render(doc: &VrGripDoc, previous: &str) -> Result<String, String> {
    doc.check()?;
    let mut out = String::new();
    for line in previous.lines().take_while(|l| l.starts_with('#')) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&serde_yaml_ng::to_string(doc).map_err(|e| e.to_string())?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOTGUN: &str = include_str!("../../../../content/vr/grips/shotgun.grip.yaml");

    #[test]
    fn the_packaged_shotgun_item_reads_and_renders_back_to_the_same_doc() {
        let doc = parse(SHOTGUN).unwrap();
        assert_eq!(doc.weapon, r"objects\weapons\rifle\shotgun\shotgun");
        let text = render(&doc, SHOTGUN).unwrap();
        assert!(
            text.starts_with("# The shotgun's grip"),
            "the leading comment stays:\n{text}"
        );
        let back = parse(&text).unwrap();
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        assert_eq!(
            bits(back.grip.p),
            bits(doc.grip.p),
            "the contact survives the text"
        );
        assert_eq!(back, doc);
    }

    #[test]
    fn a_doc_that_cannot_be_a_grip_is_refused_by_name() {
        assert!(
            parse(&SHOTGUN.replace("format: 1", "format: 2"))
                .unwrap_err()
                .contains("format 2")
        );
        assert!(parse(&SHOTGUN.replace("animation: locked", "animation: loose")).is_err());
        assert!(
            parse(&SHOTGUN.replace("  axis:\n  - 1.0\n  - 0.0\n  - 0.0", "  axis:\n  - 0.0\n  - 0.0\n  - 0.0"))
                .unwrap_err()
                .contains("axis")
        );
        assert!(
            parse(&format!("{SHOTGUN}extra: 1\n")).is_err(),
            "unknown keys are refused"
        );
    }
}
