//! `vr.body`: the VR own body as the newest first-person extract posed and
//! drew it (docs/extensions/agent/agent-api-input.md, "`vr.body`"). The
//! extract keeps its record (`native_render::hand_pose::body::report`);
//! this reads it and recomputes nothing.

use agent_proto_vr::VrBodyReply;
#[cfg(feature = "gpu")]
use agent_proto_vr::{VrBodyLoad, VrBodyNode, VrBodyPart};

#[cfg(feature = "gpu")]
fn part_name(part: native_render::hand_pose::body::BodyPart) -> &'static str {
    use native_render::hand_pose::body::BodyPart;
    match part {
        BodyPart::Head => "head",
        BodyPart::Neck => "neck",
        BodyPart::Arm { left: true } => "left_arm",
        BodyPart::Arm { left: false } => "right_arm",
        BodyPart::Leg => "leg",
        BodyPart::Torso => "torso",
    }
}

/// The wire form of an extract's report.
#[cfg(feature = "gpu")]
pub fn from_report(r: native_render::hand_pose::body::Report) -> VrBodyReply {
    VrBodyReply {
        seen: true,
        outcome: r.outcome.to_owned(),
        detail: r.detail,
        row: r.row.map(str::to_owned),
        row_index: r.row_index,
        model: r.model,
        model_nodes: r.model_nodes,
        rig_nodes: r.rig_nodes,
        unit_nodes: r.unit_nodes,
        unit_flags: r.unit_flags,
        facing: r.facing,
        eye: r.eye,
        heading: r.heading,
        neck_pivot: r.neck_pivot,
        eye_from_neck: r.eye_from_neck,
        camera_height: r.camera_height,
        neck_pivot_eye: r.neck_pivot_eye,
        sternum_eye: r.sternum_eye,
        sternum_angle: r.sternum_angle,
        torso_back: r.torso_back,
        shoulders: r.shoulders,
        shoulder_sources: r.shoulder_sources.map(|s| s.map(str::to_owned)),
        torso_down: r.torso_down,
        chest_cut: r.chest_cut,
        draw_arms_tp: r.draw_arms_tp,
        upper_arm: r.upper_arm,
        clipped: r.clipped,
        nearest: r.nearest,
        nearest_drawn: r.nearest_drawn,
        moved: r.moved.as_ref().map(crate::vr_rig::wire_frame),
        nodes: r
            .nodes
            .iter()
            .enumerate()
            .map(|(index, n)| VrBodyNode {
                index,
                part: n.part.map(|p| part_name(p).to_owned()),
                parent: n.parent,
                folded: n.folded,
                unit: n.unit,
                unit_scale: n.unit_scale,
                drawn: n.drawn,
            })
            .collect(),
        skin_min: r.skin_min,
        skin_max: r.skin_max,
        skin_count: r.skin_count,
        drawn_parts: r.drawn_parts.iter().map(|&(section, part)| [section, u16::from(part)]).collect(),
        instance_posed: r.instance_posed,
        sections: r.sections,
        parts: r
            .parts
            .into_iter()
            .map(|p| VrBodyPart {
                section: p.section,
                part: p.part,
                region: p.region,
                permutation: p.permutation,
                folded: p.folded,
                drawn: p.drawn,
                eye_min: p.eye_min,
                eye_max: p.eye_max,
                vertices: p.vertices,
                clipped: p.clipped,
                kept: p.kept,
                facing: p.facing,
                why: p.why,
            })
            .collect(),
        load: r.load.map(|l| VrBodyLoad {
            asked: l.asked,
            tried: l.tried,
            sends: l.sends,
            loaded: l.loaded,
            pending: l.pending,
            failed: l.failed,
            worker: l.worker,
            phase: l.phase,
            tag: l.tag,
        }),
    }
}

/// The newest extract's own body; `seen: false` before any (or with no
/// renderer).
pub fn reply() -> VrBodyReply {
    #[cfg(feature = "gpu")]
    if let Some(r) = native_render::hand_pose::body::report() {
        return from_report(r);
    }
    VrBodyReply::default()
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use native_render::hand_pose::body::{BodyPart, ModelLoad, Report, ReportNode, ReportPart};

    #[test]
    fn the_report_goes_on_the_wire_as_the_extract_kept_it() {
        let report = Report {
            outcome: "drawn",
            row: Some("own"),
            row_index: Some(2),
            model: Some(0xe000_0002),
            model_nodes: Some(51),
            rig_nodes: 51,
            unit_nodes: Some(51),
            clipped: 12,
            nodes: vec![
                ReportNode { part: Some(BodyPart::Arm { left: true }), parent: Some(3), folded: true, unit: [1.0, 2.0, 3.0], unit_scale: 1.0, drawn: [4.0, 5.0, 6.0] },
                ReportNode { part: None, parent: None, folded: false, unit: [0.0; 3], unit_scale: 0.0, drawn: [0.0; 3] },
            ],
            skin_min: Some([-0.1, -0.2, -0.6]),
            skin_max: Some([0.1, 0.2, -0.07]),
            skin_count: 900,
            drawn_parts: vec![(3, 1)],
            instance_posed: Some(true),
            sections: vec!["body/base/0".into()],
            parts: vec![ReportPart {
                section: 3,
                part: 1,
                region: "legs".into(),
                permutation: "base".into(),
                folded: false,
                drawn: true,
                eye_min: Some([-0.1, -0.2, -0.6]),
                eye_max: Some([0.3, 0.2, -0.2]),
                vertices: 672,
                clipped: 4,
                kept: 300,
                facing: 140,
                why: Some("folded".into()),
            }],
            load: Some(ModelLoad {
                asked: true,
                tried: true,
                sends: 2,
                failed: Some("no such mode tag".into()),
                worker: true,
                phase: "lane".into(),
                tag: Some("mode 0xe0000002 objects/characters/masterchief/fp_body/fp_body".into()),
                ..ModelLoad::default()
            }),
            ..Report::default()
        };
        let r = from_report(report);
        assert!(r.seen);
        assert_eq!((r.outcome.as_str(), r.row.as_deref(), r.row_index), ("drawn", Some("own"), Some(2)));
        assert_eq!((r.model_nodes, r.rig_nodes, r.unit_nodes), (Some(51), 51, Some(51)));
        assert_eq!(r.nodes[0], VrBodyNode { index: 0, part: Some("left_arm".into()), parent: Some(3), folded: true, unit: [1.0, 2.0, 3.0], unit_scale: 1.0, drawn: [4.0, 5.0, 6.0] });
        assert_eq!((r.nodes[1].index, r.nodes[1].part.as_deref()), (1, None));
        assert_eq!((r.skin_count, r.drawn_parts.clone(), r.instance_posed), (900, vec![[3, 1]], Some(true)));
        assert_eq!(r.sections, vec!["body/base/0".to_owned()]);
        assert_eq!(
            r.parts,
            vec![VrBodyPart {
                section: 3,
                part: 1,
                region: "legs".into(),
                permutation: "base".into(),
                folded: false,
                drawn: true,
                eye_min: Some([-0.1, -0.2, -0.6]),
                eye_max: Some([0.3, 0.2, -0.2]),
                vertices: 672,
                clipped: 4,
                kept: 300,
                facing: 140,
                why: Some("folded".into()),
            }]
        );
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["nodes"][0]["part"], "left_arm");
        assert_eq!((json["parts"][0]["region"].as_str(), json["parts"][0]["drawn"].as_bool()), (Some("legs"), Some(true)));
        assert_eq!((json["clipped"].as_u64(), json["parts"][0]["clipped"].as_u64()), (Some(12), Some(4)));
        let load = r.load.unwrap();
        assert_eq!((load.asked, load.tried, load.sends, load.loaded, load.pending), (true, true, 2, false, false));
        assert_eq!((load.failed.as_deref(), load.worker, load.phase.as_str()), (Some("no such mode tag"), true, "lane"));
        assert_eq!(json["load"]["tag"], "mode 0xe0000002 objects/characters/masterchief/fp_body/fp_body");
    }
}
