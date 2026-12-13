//! `render.first_person`'s source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.first_person"): the newest first-person frame's record
//! (`render_bridge::native_first_person::last`) with each instance's object
//! definition and render model named by path, the loader's state for the
//! model, and for each part whether the host kept it and why not.

use agent_proto_render::{FirstPersonInstance, FirstPersonLayer, FirstPersonLoad, FirstPersonPalette, FirstPersonPart, RenderFirstPerson};
use render_bridge::native_first_person::{self as fp, Admission, Last, SeenInstance};

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_first_person_source(answer);
}

/// The answer from the live record, the loader and the map's tag names.
fn answer() -> RenderFirstPerson {
    of(&fp::last(), &|model| fp::model_load(model), &sim_bridge::tag_names::path_of)
}

fn load_of(l: native_render::hand_pose::body::ModelLoad) -> FirstPersonLoad {
    FirstPersonLoad {
        asked: l.asked,
        tried: l.tried,
        sends: l.sends,
        loaded: l.loaded,
        pending: l.pending,
        failed: l.failed,
        worker: l.worker,
        phase: l.phase,
        tag: l.tag,
    }
}

/// [`answer`] over `last`, the loader's state and the tag names.
fn of(
    last: &Option<Last>,
    load: &dyn Fn(u32) -> Option<native_render::hand_pose::body::ModelLoad>,
    path: &dyn Fn(u32) -> Option<String>,
) -> RenderFirstPerson {
    let Some(last) = last else {
        return RenderFirstPerson { outcome: "none".into(), ..Default::default() };
    };
    let instance = |i: &SeenInstance| {
        let load = load(i.model).map(load_of);
        let resident = load.as_ref().is_some_and(|l| l.loaded);
        let mut sections: Vec<u16> = i.parts.iter().map(|p| p.section).collect();
        sections.sort_unstable();
        sections.dedup();
        let parts: Vec<FirstPersonPart> = i
            .parts
            .iter()
            .map(|p| {
                let drawn = match p.admission {
                    Some(status) => status == Admission::Submitted,
                    None => last.drawn.contains(&(i.model, p.section, p.part, p.layer)),
                };
                let why = (!drawn).then(|| match (p.admission, resident, last.outcome.as_str()) {
                    (Some(Admission::MissingModel), _, _) | (None, false, _) =>
                        "its model is not resident (see load)".to_owned(),
                    (Some(Admission::MissingPart), _, _) =>
                        "its part is not resident in the material family pass".to_owned(),
                    (None, true, "drawn" | "nothing_drawn") => {
                        "planned, then left out: its pipeline was compiling past the wait or failed (a gap names it)".to_owned()
                    }
                    (_, _, why) => format!("the frame did not draw: {why}"),
                });
                FirstPersonPart {
                    section: p.section, part: p.part,
                    layer: p.admission.is_none().then_some(p.layer),
                    shader: p.shader, shader_path: path(p.shader),
                    auxiliary_depth: p.auxiliary_depth,
                    change_colours: p.change_colours,
                    palette: p.palette.as_ref().map(|pose| FirstPersonPalette {
                        matrices: pose.matrices, first: pose.first, min: pose.min,
                        max: pose.max, axis_lengths: pose.axis_lengths,
                    }),
                    drawn, why,
                }
            })
            .collect();
        FirstPersonInstance {
            family: i.family.into(),
            object: i.object,
            definition: i.definition,
            definition_path: path(i.definition),
            model: i.model,
            model_path: path(i.model),
            load,
            nodes: i.nodes,
            sections,
            parts_drawn: parts.iter().filter(|p| p.drawn).count() as u32,
            parts,
        }
    };
    RenderFirstPerson {
        seen: true,
        frame: last.frame,
        outcome: last.outcome.clone(),
        detail: last.detail.clone(),
        missing: last.missing.map(|model| FirstPersonInstance {
            model,
            model_path: path(model),
            load: load(model).map(load_of),
            ..Default::default()
        }),
        instances: last.instances.iter().map(instance).collect(),
        layers: last.layers.iter().map(|&(layer, items)| FirstPersonLayer { layer, items }).collect(),
        submitted: last.submitted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::hand_pose::body::ModelLoad;
    use render_bridge::native_first_person::SeenPart;

    fn arms() -> SeenInstance {
        SeenInstance {
            family: "translated",
            object: 0xe001_0007,
            definition: 0xe123_0001,
            model: 0xe123_0050,
            nodes: 20,
            parts: vec![
                SeenPart { section: 1, part: 0, layer: 3, shader: 0xe123_0060, ..SeenPart::default() },
                SeenPart { section: 0, part: 0, layer: 3, shader: 0xe123_0061, ..SeenPart::default() },
            ],
        }
    }

    fn path(datum: u32) -> Option<String> {
        (datum == 0xe123_0050).then(|| r"halo1\characters\elite\fp\fp".to_owned())
    }

    #[test]
    fn nothing_recorded_says_so() {
        let a = of(&None, &|_| None, &path);
        assert!(!a.seen);
        assert_eq!(a.outcome, "none");
    }

    #[test]
    fn an_instance_is_named_by_path_with_its_load_and_the_parts_the_host_kept() {
        let last = Last {
            frame: 9,
            outcome: "drawn".into(),
            instances: vec![arms()],
            layers: vec![(1, 2)],
            drawn: vec![(0xe123_0050, 1, 0, 3)],
            submitted: 3,
            ..Last::default()
        };
        let load = |_| Some(ModelLoad { loaded: true, asked: true, tried: true, sends: 1, ..ModelLoad::default() });
        let a = of(&Some(last), &load, &path);
        let i = &a.instances[0];
        assert_eq!(i.model_path.as_deref(), Some(r"halo1\characters\elite\fp\fp"));
        assert_eq!(i.definition_path, None);
        assert_eq!(i.sections, vec![0, 1]);
        assert!(i.load.as_ref().unwrap().loaded);
        assert_eq!((i.parts_drawn, i.parts[0].drawn, i.parts[1].drawn), (1, true, false));
        assert!(i.parts[1].why.as_ref().unwrap().contains("pipeline"));
        assert_eq!(a.layers[0].items, 2);
    }

    #[test]
    fn native_parts_report_their_own_admission_even_without_a_layer_list() {
        let mut native = arms();
        native.family = "halo3";
        native.parts[0].admission = Some(Admission::Submitted);
        native.parts[0].auxiliary_depth = true;
        native.parts[0].change_colours = Some([[1.0, 0.25, 0.0]; 4]);
        native.parts[0].palette = Some(fp::SeenPalette {
            matrices: 1,
            first: [[1.0, 0.0, 0.0, 3.0], [0.0, 1.0, 0.0, 4.0], [0.0, 0.0, 1.0, 5.0]],
            min: [3.0, 4.0, 5.0],
            max: [3.0, 4.0, 5.0],
            axis_lengths: [1.0, 1.0],
        });
        native.parts[1].admission = Some(Admission::MissingPart);
        let mut other = native.clone();
        other.object += 1;
        other.parts[0].admission = Some(Admission::MissingModel);
        let last = Last {
            outcome: "drawn".into(),
            submitted: 1,
            instances: vec![native, other],
            ..Last::default()
        };
        let a = of(&Some(last), &|_| None, &|datum| Some(format!("tag-{datum:x}")));
        assert_eq!(a.instances[0].family, "halo3");
        assert_eq!(a.instances[0].parts_drawn, 1);
        assert_eq!(a.instances[1].parts_drawn, 0);
        assert_ne!(a.instances[0].object, a.instances[1].object);
        assert!(a.instances[1].parts[0].why.as_ref().unwrap().contains("model"));
        assert!(a.instances[0].parts[1].why.as_ref().unwrap().contains("part"));
        let value = serde_json::to_value(&a).unwrap();
        let part = &value["instances"][0]["parts"][0];
        assert!(part.get("layer").is_none());
        assert_eq!(part["drawn"], true);
        assert_eq!(part["auxiliary_depth"], true);
        assert_eq!(part["shader_path"], "tag-e1230060");
        assert_eq!(part["change_colours"][0][1], 0.25);
        assert_eq!(part["palette"]["first"][1][3], 4.0);
        assert_eq!(serde_json::from_value::<RenderFirstPerson>(value).unwrap(), a);
    }

    #[test]
    fn a_model_that_is_not_loaded_is_why_its_parts_did_not_draw() {
        let last = Last {
            outcome: "unresident".into(),
            missing: Some(0xe123_0050),
            instances: vec![arms()],
            ..Last::default()
        };
        let load = |_| Some(ModelLoad { asked: true, tried: true, sends: 1, failed: Some("no such mode tag".into()), ..ModelLoad::default() });
        let a = of(&Some(last), &load, &path);
        assert_eq!(a.outcome, "unresident");
        assert_eq!(a.missing.as_ref().unwrap().load.as_ref().unwrap().failed.as_deref(), Some("no such mode tag"));
        assert!(a.instances[0].parts.iter().all(|p| p.why.as_ref().unwrap().contains("not resident")));
    }

    #[test]
    fn a_gather_that_found_no_model_names_its_gate() {
        let last = Last { outcome: "no_pose".into(), detail: Some("pose_zero_no_slot_on".into()), ..Last::default() };
        let a = of(&Some(last), &|_| None, &path);
        assert_eq!((a.outcome.as_str(), a.detail.as_deref()), ("no_pose", Some("pose_zero_no_slot_on")));
        assert!(a.instances.is_empty());
    }
}
