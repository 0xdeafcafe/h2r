//! A weapon's scope as a sight, read and written for Studio
//! (docs/apps/studio/design/vr.md, "Weapons"). The file is
//! `content/vr/sights/<weapon>.sight.yaml`; the renderer is built with it, so
//! an edit is in the game from the next build.
use vr_grip::sight::VrSightDoc;

/// Parses one `.sight.yaml`.
pub fn parse(text: &str) -> Result<VrSightDoc, String> {
    let doc: VrSightDoc = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    doc.check()?;
    Ok(doc)
}

/// `doc` as the file's text, under the comment lines `previous` opens with.
pub fn render(doc: &VrSightDoc, previous: &str) -> Result<String, String> {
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

    const RIFLE: &str = include_str!("../../../../content/vr/sights/battle_rifle.sight.yaml");

    #[test]
    fn a_sight_reads_and_renders_back_to_the_same_doc_under_its_comment() {
        let mut doc = parse(RIFLE).unwrap();
        assert_eq!(doc.zoom, 2.0);
        doc.eyepiece.p = [0.01, 0.0, 0.0625];
        let text = render(&doc, RIFLE).unwrap();
        assert!(text.starts_with("# The battle_rifle's scope as a sight"), "{text}");
        assert_eq!(parse(&text).unwrap(), doc);
    }

    #[test]
    fn a_sight_the_renderer_would_refuse_is_refused_here() {
        let doc = parse(RIFLE).unwrap();
        for bad in [
            VrSightDoc { zoom: 1.0, ..doc.clone() },
            VrSightDoc { engage_m: 0.3, ..doc.clone() },
            VrSightDoc { format: 2, ..doc.clone() },
        ] {
            assert!(render(&bad, RIFLE).is_err(), "{bad:?}");
        }
        assert!(parse(&format!("{RIFLE}extra: 1\n")).is_err());
    }
}
